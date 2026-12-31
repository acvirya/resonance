use super::{Event, EventLog, Result, read_event};
use crate::persistence::err;
use chrono::{DateTime, Days, Months, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

const BATCH: usize = 256;
pub(crate) const DAY_MS: i64 = 86_400_000;

pub(crate) fn report_day(timestamp: i64) -> NaiveDate {
    DateTime::from_timestamp_millis(timestamp)
        .map(|time| time.with_timezone(&Utc).date_naive())
        .unwrap_or_else(|| Utc::now().date_naive())
}

pub(super) fn daily_cutoff(timestamp: i64) -> NaiveDate {
    report_day(timestamp) - Months::new(18)
}

#[derive(Default)]
struct Session {
    start: Option<i64>,
    start_seq: Option<i64>,
    day: Option<String>,
    duration: Option<i64>,
    end: Option<i64>,
    ended: Option<String>,
    played: Option<i64>,
    estimated: bool,
    manual: bool,
}

impl Session {
    fn apply_terminal_event(&mut self, event: &Event) -> bool {
        let data = &event.payload;
        match event.event_type.as_str() {
            "playback_end" => {
                let Some(reason) = data["reason"].as_str() else {
                    return false;
                };
                let estimated = data["positionEstimated"].as_bool() == Some(true);
                if self.ended.is_some() && (!self.estimated || estimated) {
                    return false;
                }
                self.end = Some(event.occurred_at);
                self.ended = Some(reason.to_owned());
                self.played = data["playedMs"].as_i64().filter(|ms| *ms >= 0);
                self.estimated = estimated;
                true
            }
            "playback_skip" if !self.manual && data["reason"].as_str() == Some("manual_next") => {
                self.manual = true;
                true
            }
            _ => false,
        }
    }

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
    let existing = db.prepare_cached("SELECT youtube_id,queue_id,entry_id,start_at,start_seq,report_day,duration_ms,
        end_at,ended,played_ms,estimated,manual_skip FROM playback_session_state WHERE session_id=?1 AND start_at IS NOT NULL")
        .map_err(err)?.query_row([session_id], |r| Ok((
            r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, Session {
                start:r.get(3)?,start_seq:r.get(4)?,day:r.get(5)?,duration:r.get(6)?,
                end:r.get(7)?,ended:r.get(8)?,played:r.get(9)?,estimated:r.get(10)?,manual:r.get(11)?,
            },
        ))).optional().map_err(err)?;
    let (before, session) = match existing {
        Some((track, saved_queue, saved_entry, mut session))
            if (track.as_str(), saved_queue.as_str(), saved_entry.as_str())
                == (id, queue, entry) =>
        {
            let before = session.metrics();
            if !session.apply_terminal_event(event) {
                return Ok(());
            }
            (before, session)
        }
        None if event.event_type == "playback_start" => {
            let mut session = Session {
                start: Some(event.occurred_at),
                start_seq: Some(event.sequence),
                day: Some(report_day(event.occurred_at).to_string()),
                duration: data["durationMs"]
                    .as_i64()
                    .filter(|ms| (1..=9_007_199_254_740_991).contains(ms)),
                ..Default::default()
            };
            // An end or skip can be published ahead of its start. Only the
            // start defines the tuple that owns those events.
            let mut query = db.prepare_cached("SELECT sequence,event_id,action_id,event_type,origin,occurred_at,payload,schema_version
                FROM events WHERE playback_session_id=?1 AND sequence<?2 AND youtube_id=?3 ORDER BY sequence").map_err(err)?;
            let mut rows = query
                .query(params![session_id, event.sequence, id])
                .map_err(err)?;
            while let Some(row) = rows.next().map_err(err)? {
                let pending = read_event(row).map_err(err)?;
                if pending.payload["queueId"].as_str() == Some(queue)
                    && pending.payload["queueEntryId"].as_str() == Some(entry)
                {
                    session.apply_terminal_event(&pending);
                }
            }
            ([0; 7], session)
        }
        _ => return Ok(()),
    };
    db.prepare_cached("INSERT INTO playback_session_state(session_id,youtube_id,queue_id,entry_id,start_at,start_seq,
        report_day,duration_ms,end_at,ended,played_ms,estimated,manual_skip,outcome)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
        ON CONFLICT(session_id) DO UPDATE SET youtube_id=excluded.youtube_id,queue_id=excluded.queue_id,
        entry_id=excluded.entry_id,start_at=excluded.start_at,start_seq=excluded.start_seq,report_day=excluded.report_day,
        duration_ms=excluded.duration_ms,end_at=excluded.end_at,ended=excluded.ended,played_ms=excluded.played_ms,
        estimated=excluded.estimated,manual_skip=excluded.manual_skip,outcome=excluded.outcome")
        .map_err(err)?.execute(params![session_id,id,queue,entry,session.start,session.start_seq,session.day,
            session.duration,session.end,session.ended,session.played,session.estimated,session.manual,session.outcome()]).map_err(err)?;
    let start = session.start.expect("only started sessions are projected");
    let after = session.metrics();
    let delta: [i64; 7] = std::array::from_fn(|i| after[i] - before[i]);
    if event.event_type == "playback_start" {
        db.execute(
            "INSERT OR IGNORE INTO remote_sessions SELECT ?1 WHERE EXISTS(
            SELECT 1 FROM event_sources WHERE event_id=?2)",
            params![session_id, event.event_id],
        )
        .map_err(err)?;
    }
    // Imported sessions feed recent signals. Only their owner publishes the counters.
    if delta.iter().any(|&value| value != 0)
        && !db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM remote_sessions WHERE session_id=?1)",
                [session_id],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
    {
        db.execute("UPDATE local_revision SET value=value+1", [])
            .map_err(err)?;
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
                    // A Drive retry may deliver the Undo before its original action.
                    // Match only that track, membership scope and playlist.
                    "INSERT INTO track_transitions
                     SELECT ?1,?2,?3,?4,?5,?6,?7 WHERE NOT EXISTS (
                       SELECT 1 FROM events WHERE youtube_id=?1 AND origin='undo' AND sequence<?4
                       AND event_type IN (?2||'_add',?2||'_remove')
                       AND coalesce(json_extract(payload,'$.playlistId'),'')=?3
                       AND json_extract(payload,'$.undoOfActionId')=?5
                     )",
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

pub(super) fn repair_legacy_sessions(db: &Connection) -> Result<()> {
    let (cursor, raw_cutoff, daily): (i64, i64, String) = db
        .query_row(
            "SELECT cursor,raw_pruned_before,daily_pruned_before FROM aggregation_state",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(err)?;
    let sessions = db.prepare("SELECT s.session_id FROM playback_session_state s WHERE s.start_at IS NULL AND EXISTS (
        SELECT 1 FROM events WHERE playback_session_id=s.session_id AND event_type='playback_start'
        AND sequence<=?1 AND occurred_at>=?2 AND youtube_id IS NOT NULL
        AND json_type(payload,'$.queueId')='text' AND json_type(payload,'$.queueEntryId')='text'
    )").map_err(err)?.query_map(params![cursor,raw_cutoff], |row| row.get::<_, String>(0)).map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
    let mut timeline = db.prepare("SELECT sequence,event_id,action_id,event_type,origin,occurred_at,payload,schema_version
        FROM events WHERE playback_session_id=?1 AND sequence<=?2 ORDER BY sequence").map_err(err)?;
    for session in sessions {
        let mut rows = timeline.query(params![session, cursor]).map_err(err)?;
        while let Some(row) = rows.next().map_err(err)? {
            apply(db, &read_event(row).map_err(err)?, &daily)?;
        }
    }
    Ok(())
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
        .query_map(params![cursor,watermark,BATCH as i64], read_event)
        .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
    if let Some(last) = rows.last() {
        for event in &rows {
            apply(&tx, event, &daily)?;
        }
        tx.execute("UPDATE aggregation_state SET cursor=?1", [last.sequence])
            .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(rows.len() == BATCH)
}

pub(crate) fn recent_days(timestamp: i64, count: u64) -> NaiveDate {
    report_day(timestamp) - Days::new(count - 1)
}
