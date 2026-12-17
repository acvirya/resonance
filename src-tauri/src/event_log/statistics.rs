use super::{
    EventLog, Result,
    aggregation::{aggregate_pending, recent_days},
};
use crate::persistence::{err, now};
use rusqlite::{Connection, named_params};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Totals {
    play_starts: i64,
    listened_ms: i64,
    natural_completions: i64,
    manual_skips: i64,
    failed_sessions: i64,
    evaluable_sessions: i64,
    qualified_plays: i64,
    unique_tracks: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListeningStatistics {
    last_seven_days: Totals,
    last_thirty_days: Totals,
    lifetime: Totals,
    verified_at: Option<i64>,
    maintenance_error: Option<String>,
}

fn totals(db: &Connection, id: Option<&str>, timestamp: i64, days: Option<u64>) -> Result<Totals> {
    let (table, period) = if days.is_some() {
        ("track_stats_daily", "report_day BETWEEN :start AND :end")
    } else {
        ("track_stats_lifetime", "1")
    };
    let track = if id.is_some() {
        "youtube_id=:track"
    } else {
        "1"
    };
    let start = days.map(|days| recent_days(timestamp, days).to_string());
    let end = days.map(|_| recent_days(timestamp, 1).to_string());
    let mut statement = db.prepare(&format!("SELECT coalesce(sum(play_starts),0),coalesce(sum(listened_ms),0),
        coalesce(sum(natural_completions),0),coalesce(sum(manual_skips),0),coalesce(sum(failed_sessions),0),
        coalesce(sum(evaluable_sessions),0),coalesce(sum(qualified_plays),0),
        count(DISTINCT youtube_id) FILTER (WHERE play_starts>0) FROM {table} WHERE {period} AND {track}")).map_err(err)?;
    let read = |row: &rusqlite::Row<'_>| {
        Ok(Totals {
            play_starts: row.get(0)?,
            listened_ms: row.get(1)?,
            natural_completions: row.get(2)?,
            manual_skips: row.get(3)?,
            failed_sessions: row.get(4)?,
            evaluable_sessions: row.get(5)?,
            qualified_plays: row.get(6)?,
            unique_tracks: row.get(7)?,
        })
    };
    match (days, id) {
        (Some(_), Some(id)) => {
            statement.query_row(named_params! {":start":start,":end":end,":track":id}, read)
        }
        (Some(_), None) => statement.query_row(named_params! {":start":start,":end":end}, read),
        (None, Some(id)) => statement.query_row(named_params! {":track":id}, read),
        (None, None) => statement.query_row([], read),
    }
    .map_err(err)
}

fn statistics(
    db: &mut Connection,
    id: Option<&str>,
    timestamp: i64,
) -> Result<ListeningStatistics> {
    let tx = db.transaction().map_err(err)?;
    let (verified_at, maintenance_error) = tx
        .query_row(
            "SELECT verified_at,maintenance_error FROM aggregation_state",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(err)?;
    Ok(ListeningStatistics {
        last_seven_days: totals(&tx, id, timestamp, Some(7))?,
        last_thirty_days: totals(&tx, id, timestamp, Some(30))?,
        lifetime: totals(&tx, id, timestamp, None)?,
        verified_at,
        maintenance_error,
    })
}

fn refresh(log: &EventLog, id: Option<&str>) -> Result<ListeningStatistics> {
    log.publish_pending()?;
    let mut db = log.connect()?;
    aggregate_pending(&mut db)?;
    statistics(&mut db, id, now())
}

#[tauri::command]
pub(crate) async fn listening_statistics(
    app: tauri::AppHandle,
    youtube_id: Option<String>,
) -> Result<ListeningStatistics> {
    use tauri::Manager;
    if let Some(id) = &youtube_id {
        crate::models::validate_youtube_id(id)?;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let log = app.state::<EventLog>();
        refresh(&log, youtube_id.as_deref())
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalogue::Catalogue, event_log::aggregation::DAY_MS};
    use rusqlite::params;

    #[test]
    fn upgrades_v2_statistics_and_verifies_backup_with_appended_columns() {
        let root = tempfile::tempdir().unwrap();
        Catalogue::new(root.path()).unwrap();
        let timestamp = now();
        let watermark = timestamp - 91 * DAY_MS;
        {
            let db = EventLog::new(root.path()).unwrap().connect().unwrap();
            db.execute_batch(
                "ALTER TABLE aggregation_state DROP COLUMN maintenance_error;
                 ALTER TABLE aggregation_state DROP COLUMN history_id;
                 ALTER TABLE aggregation_state DROP COLUMN daily_pruned_before;
                 DROP INDEX queued_autoplay_expiry;
                 PRAGMA user_version=2;",
            )
            .unwrap();
            db.execute(
                "UPDATE aggregation_state SET cursor=7,verified_at=?1,raw_pruned_before=?2",
                params![timestamp, watermark],
            )
            .unwrap();
            db.execute(
                "INSERT INTO events(sequence,event_id,action_id,event_type,origin,occurred_at,payload)
                 VALUES(7,'legacy','action','queue_reset','user',?1,'{}')",
                [timestamp],
            )
            .unwrap();
            db.execute(
                "INSERT INTO track_stats_lifetime VALUES('first',3,120000,2,1,0,3,2,?1)",
                [timestamp],
            )
            .unwrap();
        }

        for _ in 0..2 {
            let mut db = EventLog::new(root.path()).unwrap().connect().unwrap();
            let result = statistics(&mut db, None, timestamp).unwrap();
            assert_eq!(result.lifetime.play_starts, 3);
            assert_eq!(result.verified_at, Some(timestamp));
            assert_eq!(result.maintenance_error, None);
            assert_eq!(
                db.query_row(
                    "SELECT cursor,raw_pruned_before FROM aggregation_state",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap(),
                (7_i64, watermark)
            );
            assert!(
                db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='queued_autoplay_expiry')",
                    [],
                    |row| row.get::<_, bool>(0),
                )
                .unwrap()
            );
        }

        let log = EventLog::new(root.path()).unwrap();
        log.maintain_aggregates().unwrap();
        let db = log.connect().unwrap();
        assert_eq!(
            db.query_row(
                "SELECT sequence FROM events WHERE event_id='legacy'",
                [],
                |row| { row.get::<_, i64>(0) }
            )
            .unwrap(),
            7
        );
        let mut backup = Connection::open_with_flags(
            root.path().join("data/listening-aggregates.backup.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let result = statistics(&mut backup, None, timestamp).unwrap();
        assert_eq!(result.lifetime.listened_ms, 120000);
        assert_eq!(result.verified_at, Some(timestamp));
        assert_eq!(result.maintenance_error, None);
        assert_eq!(
            backup
                .query_row(
                    "SELECT raw_pruned_before FROM aggregation_state",
                    [],
                    |row| { row.get::<_, i64>(0) }
                )
                .unwrap(),
            watermark
        );
    }

    #[test]
    fn reports_independent_windows_and_per_track_totals() {
        let root = tempfile::tempdir().unwrap();
        Catalogue::new(root.path()).unwrap();
        let mut db = EventLog::new(root.path()).unwrap().connect().unwrap();
        let timestamp = now();
        for (id, ago) in [("first", 0), ("first", 10), ("second", 2), ("second", 45)] {
            db.execute(
                "INSERT INTO track_stats_daily VALUES(?1,?2,1,45000,1,0,0,1,1,?3)",
                params![
                    recent_days(timestamp, ago + 1).to_string(),
                    id,
                    timestamp - (ago as i64) * DAY_MS
                ],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO track_stats_lifetime VALUES('first',3,120000,2,1,0,3,2,?1)",
            [timestamp],
        )
        .unwrap();
        let global = statistics(&mut db, None, timestamp).unwrap();
        assert_eq!(global.last_seven_days.unique_tracks, 2);
        assert_eq!(global.last_thirty_days.play_starts, 3);
        let per_track = statistics(&mut db, Some("first"), timestamp).unwrap();
        assert_eq!(per_track.last_seven_days.play_starts, 1);
        assert_eq!(per_track.last_thirty_days.listened_ms, 90000);
        assert_eq!(per_track.lifetime.manual_skips, 1);
    }

    #[test]
    fn refresh_includes_committed_outbox_events_across_projection_batches() {
        let root = tempfile::tempdir().unwrap();
        Catalogue::new(root.path()).unwrap();
        let log = EventLog::new(root.path()).unwrap();
        let source = log.catalogue.connect().unwrap();
        let timestamp = now();
        source.execute(
            "WITH RECURSIVE batch(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM batch WHERE n<512)
             INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
             SELECT 'queue-'||n,'queue','Reset queue','user','queue_reset',?1,'{}' FROM batch",
            [timestamp],
        ).unwrap();
        source.execute(
            "INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
             VALUES('start','play','Play track','user','playback_start',?1,?2),
                   ('end','play','Play track','automatic','playback_end',?1,?3)",
            params![timestamp,
                r#"{"youtubeId":"abcdefghij0","queueId":"q","queueEntryId":"e","playbackSessionId":"s","durationMs":30000}"#,
                r#"{"youtubeId":"abcdefghij0","queueId":"q","queueEntryId":"e","playbackSessionId":"s","playedMs":30000,"reason":"completed"}"#,
            ],
        ).unwrap();
        let mut db = log.connect().unwrap();
        assert_eq!(
            statistics(&mut db, None, timestamp)
                .unwrap()
                .lifetime
                .play_starts,
            0
        );
        for id in [Some("abcdefghij0"), None] {
            let result = refresh(&log, id).unwrap();
            assert_eq!(result.last_seven_days.natural_completions, 1);
            assert_eq!(result.lifetime.listened_ms, 30_000);
        }
    }
}
