use super::{Event, EventLog, Result, read_event};
use crate::persistence::err;
use chrono::{DateTime, Days, Local, Months, NaiveDate};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

const BATCH: usize = 256;
pub(crate) const DAY_MS: i64 = 86_400_000;

pub(crate) fn report_day(timestamp: i64) -> NaiveDate {
    DateTime::from_timestamp_millis(timestamp)
        .map(|time| time.with_timezone(&Local).date_naive())
        .unwrap_or_else(|| Local::now().date_naive())
}

pub(super) fn daily_cutoff(timestamp: i64) -> NaiveDate {
    report_day(timestamp) - Months::new(18)
}

#[derive(Default)]
struct Session {
    start: Option<i64>,
    day: Option<String>,
    duration: Option<i64>,
    ended: Option<String>,
    played: Option<i64>,
    estimated: bool,
    manual: bool,
}

impl Session {
    fn qualified(&self) -> bool {
        let threshold = self
            .duration
            .map_or(30_000, |ms| 30_000.min((ms * 40 + 99) / 100));
        self.ended.is_some()
            && self.ended.as_deref() != Some("error")
            && !self.estimated
            && self.played.is_some_and(|ms| ms >= threshold)
    }

    fn metrics(&self) -> [i64; 7] {
        if self.start.is_none() {
            return [0; 7];
        }
        let completed = !self.estimated && self.ended.as_deref() == Some("completed");
        let skipped = !self.estimated && self.manual && self.ended.as_deref() == Some("skipped");
        [
            1,
            self.played.unwrap_or(0),
            completed.into(),
            skipped.into(),
            (self.ended.as_deref() == Some("error")).into(),
            (completed || skipped).into(),
            self.qualified().into(),
        ]
    }

    fn outcome(&self) -> i64 {
        if self.estimated {
            return 0;
        }
        match (self.ended.as_deref(), self.manual, self.played) {
            (Some("completed"), _, _) => 1,
            (Some("skipped"), true, Some(played)) => {
                if self
                    .duration
                    .is_some_and(|ms| played >= (ms * 80 + 99) / 100)
                {
                    1
                } else if played >= self.duration.map_or(60_000, |ms| 60_000.min((ms + 1) / 2)) {
                    0
                } else {
                    -1
                }
            }
            _ => 0,
        }
    }
}

const STATS_UPDATE: &str = "play_starts=play_starts+excluded.play_starts,
    listened_ms=listened_ms+excluded.listened_ms, natural_completions=natural_completions+excluded.natural_completions,
    manual_skips=manual_skips+excluded.manual_skips, failed_sessions=failed_sessions+excluded.failed_sessions,
    evaluable_sessions=evaluable_sessions+excluded.evaluable_sessions, qualified_plays=qualified_plays+excluded.qualified_plays,
    last_played_at=max(last_played_at,excluded.last_played_at)";

#[cfg(test)]
#[test]
fn manual_next_obeys_inclusive_listening_thresholds() {
    for (duration, played, expected) in [
        (Some(90_000), 44_999, -1),
        (Some(90_000), 45_000, 0),
        (Some(90_000), 71_999, 0),
        (Some(90_000), 72_000, 1),
        (Some(300_000), 59_999, -1),
        (Some(300_000), 60_000, 0),
        (Some(300_000), 239_999, 0),
        (Some(300_000), 240_000, 1),
        (None, 59_999, -1),
        (None, 60_000, 0),
        (None, 900_000, 0),
    ] {
        let mut session = Session {
            duration,
            ended: Some("skipped".into()),
            played: Some(played),
            manual: true,
            ..Default::default()
        };
        assert_eq!(session.outcome(), expected, "{duration:?} at {played}");
        session.estimated = true;
        assert_eq!(session.outcome(), 0);
    }
}

fn apply_session(db: &Connection, event: &Event, id: &str, daily_cutoff: &str) -> Result<()> {
    let data = &event.payload;
    let (Some(session_id), Some(queue), Some(entry)) = (
        data["playbackSessionId"].as_str(),
        data["queueId"].as_str(),
        data["queueEntryId"].as_str(),
    ) else {
        return Ok(());
    };
    if event.event_type == "playback_skip" && data["reason"].as_str() != Some("manual_next") {
        return Ok(());
    }
    db.execute(
        "INSERT OR IGNORE INTO playback_session_state(session_id,youtube_id,queue_id,entry_id)
                VALUES(?1,?2,?3,?4)",
        params![session_id, id, queue, entry],
    )
    .map_err(err)?;
    let Some(mut session) = db.prepare_cached("SELECT start_at,report_day,duration_ms,ended,played_ms,estimated,manual_skip
              FROM playback_session_state WHERE session_id=?1 AND youtube_id=?2 AND queue_id=?3 AND entry_id=?4")
        .map_err(err)?.query_row(params![session_id,id,queue,entry], |r| Ok(Session {
            start:r.get(0)?,day:r.get(1)?,duration:r.get(2)?,ended:r.get(3)?,played:r.get(4)?,estimated:r.get(5)?,manual:r.get(6)?,
        })).optional().map_err(err)? else { return Ok(()); };
    let before = session.metrics();
    match event.event_type.as_str() {
        "playback_start" if session.start.is_none() => {
            session.start = Some(event.occurred_at);
            session.day = Some(report_day(event.occurred_at).to_string());
            session.duration = data["durationMs"]
                .as_i64()
                .filter(|ms| (1..=9_007_199_254_740_991).contains(ms));
            db.execute("UPDATE playback_session_state SET start_at=?2,start_seq=?3,report_day=?4,duration_ms=?5 WHERE session_id=?1",
                       params![session_id,session.start,event.sequence,session.day,session.duration]).map_err(err)?;
        }
        "playback_end"
            if session.ended.is_none()
                || (session.estimated && data["positionEstimated"].as_bool() != Some(true)) =>
        {
            session.ended = data["reason"].as_str().map(str::to_owned);
            session.played = data["playedMs"].as_i64().filter(|ms| *ms >= 0);
            session.estimated = data["positionEstimated"].as_bool() == Some(true);
            db.execute("UPDATE playback_session_state SET end_at=?2,ended=?3,played_ms=?4,estimated=?5 WHERE session_id=?1",
                       params![session_id,event.occurred_at,session.ended,session.played,session.estimated]).map_err(err)?;
        }
        "playback_skip" if !session.manual => {
            session.manual = true;
            db.execute(
                "UPDATE playback_session_state SET manual_skip=1 WHERE session_id=?1",
                [session_id],
            )
            .map_err(err)?;
        }
        _ => return Ok(()),
    }
    let outcome = session.outcome();
    db.execute(
        "UPDATE playback_session_state SET outcome=?2 WHERE session_id=?1",
        params![session_id, outcome],
    )
    .map_err(err)?;
    let Some(start) = session.start else {
        return Ok(());
    };
    let after = session.metrics();
    let delta: [i64; 7] = std::array::from_fn(|i| after[i] - before[i]);
    if delta.iter().any(|&value| value != 0) {
        db.prepare_cached(&format!(
            "INSERT INTO track_stats_lifetime VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
            ON CONFLICT(youtube_id) DO UPDATE SET {STATS_UPDATE}"
        ))
        .map_err(err)?
        .execute(params![
            id, delta[0], delta[1], delta[2], delta[3], delta[4], delta[5], delta[6], start
        ])
        .map_err(err)?;
        if let Some(day) = session.day.as_deref().filter(|&day| day >= daily_cutoff) {
            db.prepare_cached(&format!(
                "INSERT INTO track_stats_daily VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                ON CONFLICT(report_day,youtube_id) DO UPDATE SET {STATS_UPDATE}"
            ))
            .map_err(err)?
            .execute(params![
                day, id, delta[0], delta[1], delta[2], delta[3], delta[4], delta[5], delta[6],
                start
            ])
            .map_err(err)?;
        }
    }
    if after[6] != 0 {
        db.execute("UPDATE track_queue_summary SET weight=max(weight,1) WHERE youtube_id=?1 AND queue_id=?2
            AND EXISTS(SELECT 1 FROM queued_autoplay WHERE youtube_id=?1 AND queue_id=?2 AND entry_id=?3)",
            params![id,queue,entry]).map_err(err)?;
    }
    Ok(())
}

fn queue_add(db: &Connection, event: &Event, id: &str) -> Result<()> {
    let data = &event.payload;
    let Some(queue) = data["queueId"].as_str() else {
        return Ok(());
    };
    if event.origin == "undo" {
        return Ok(());
    }
    let intent = data["intent"].as_str();
    let weight = match intent {
        Some("single") => 6,
        Some("suggestion") => 3,
        _ => 0,
    };
    db.execute("INSERT INTO track_queue_summary VALUES(?1,?2,?3,?4,?5)
        ON CONFLICT(youtube_id,queue_id) DO UPDATE SET weight=max(weight,excluded.weight),
        sequence=CASE WHEN (excluded.added_at,excluded.sequence)>(added_at,sequence) THEN excluded.sequence ELSE sequence END,
        added_at=max(added_at,excluded.added_at)", params![id,queue,event.occurred_at,event.sequence,weight]).map_err(err)?;
    if let (Some("autoplay"), Some(entry)) = (intent, data["queueEntryId"].as_str()) {
        db.execute(
            "INSERT OR IGNORE INTO queued_autoplay VALUES(?1,?2,?3,?4)",
            params![id, queue, entry, event.occurred_at],
        )
        .map_err(err)?;
        db.execute("UPDATE track_queue_summary SET weight=max(weight,1) WHERE youtube_id=?1 AND queue_id=?2
            AND EXISTS(SELECT 1 FROM playback_session_state WHERE youtube_id=?1 AND queue_id=?2 AND entry_id=?3
            AND start_at IS NOT NULL AND ended IS NOT NULL AND ended<>'error' AND estimated=0
            AND played_ms>=min(30000,coalesce((duration_ms*40+99)/100,30000)))",params![id,queue,entry]).map_err(err)?;
    }
    db.execute("DELETE FROM track_queue_summary WHERE youtube_id=?1 AND queue_id IN
        (SELECT queue_id FROM track_queue_summary WHERE youtube_id=?1 ORDER BY added_at DESC,sequence DESC LIMIT -1 OFFSET 10)",
        [id]).map_err(err)?;
    Ok(())
}

fn apply(db: &Connection, event: &Event, daily: &str) -> Result<()> {
    let Some(id) = event.payload["youtubeId"].as_str() else {
        return Ok(());
    };
    match event.event_type.as_str() {
        "playback_start" | "playback_end" | "playback_skip" => apply_session(db, event, id, daily),
        "queue_add" => queue_add(db, event, id),
        "collection_add" | "collection_remove" | "favorite_add" | "favorite_remove"
        | "playlist_add" | "playlist_remove" => {
            let (scope, operation) = event
                .event_type
                .split_once('_')
                .expect("known membership event");
            let reference = event.payload["playlistId"].as_str().unwrap_or("");
            if event.origin == "undo" {
                if let Some(action) = event.payload["undoOfActionId"].as_str() {
                    db.execute("DELETE FROM track_transitions WHERE action_id=?1 AND youtube_id=?2 AND scope=?3 AND reference=?4",
                               params![action,id,scope,reference]).map_err(err)?;
                }
            } else if matches!(event.origin.as_str(), "user" | "cascade") {
                db.execute(
                    "INSERT INTO track_transitions VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![
                        id,
                        scope,
                        reference,
                        event.sequence,
                        event.action_id,
                        event.occurred_at,
                        if operation == "add" { 1 } else { -1 }
                    ],
                )
                .map_err(err)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

impl EventLog {
    pub(super) fn aggregate(&self) -> Result<bool> {
        let mut db = self.connect()?;
        aggregate_batch(&mut db)
    }
}

pub(super) fn aggregate_batch(db: &mut Connection) -> Result<bool> {
    aggregate_batch_through(db, i64::MAX)
}

pub(super) fn aggregate_pending(db: &mut Connection) -> Result<()> {
    let watermark = db
        .query_row("SELECT coalesce(max(sequence),0) FROM events", [], |row| {
            row.get(0)
        })
        .map_err(err)?;
    while aggregate_batch_through(db, watermark)? {}
    Ok(())
}

fn aggregate_batch_through(db: &mut Connection, watermark: i64) -> Result<bool> {
    let pending: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM events
        WHERE sequence>(SELECT cursor FROM aggregation_state) AND sequence<=?1)",
            [watermark],
            |row| row.get(0),
        )
        .map_err(err)?;
    if !pending {
        return Ok(false);
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let (cursor, daily): (i64, String) = tx
        .query_row(
            "SELECT cursor,daily_pruned_before FROM aggregation_state",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(err)?;
    let rows = tx.prepare("SELECT sequence,event_id,action_id,event_type,origin,occurred_at,payload,schema_version
        FROM events WHERE sequence>?1 AND sequence<=?2 ORDER BY sequence LIMIT ?3").map_err(err)?
        .query_map(params![cursor,watermark,BATCH as i64], |row| {
            if let Ok(event) = read_event(row) { return Ok((event.sequence, Some(event))); }
            // Pre-versioned logs may contain an invalid payload. Advance past those rows.
            Ok((row.get::<_,i64>(0)?, None))
        }).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
    if let Some((last, _)) = rows.last() {
        for (_, event) in &rows {
            if let Some(event) = event {
                apply(&tx, event, &daily)?;
            }
        }
        tx.execute("UPDATE aggregation_state SET cursor=?1", [last])
            .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(rows.len() == BATCH)
}

pub(crate) fn recent_days(timestamp: i64, count: u64) -> NaiveDate {
    report_day(timestamp) - Days::new(count - 1)
}
