use super::{EventLog, Result, aggregation::recent_days};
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
        statistics(&mut log.connect()?, youtube_id.as_deref(), now())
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
}
