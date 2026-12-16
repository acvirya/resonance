use super::{
    Result,
    aggregation::{DAY_MS, report_day},
};
use crate::persistence::err;
use chrono::{Datelike, Days, NaiveDate};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::path::Path;

/// A read-only attachment lets bounded Home queries join the two owned stores.
pub(crate) fn attach(db: &Connection, root: &Path) -> Result<bool> {
    let file = root.join("data/events.db");
    if !file.is_file() {
        return Ok(false);
    }
    let mut uri = tauri::Url::from_file_path(file).map_err(|_| "Invalid history database path")?;
    uri.set_query(Some("mode=ro"));
    db.execute("ATTACH DATABASE ?1 AS home_events", [uri.as_str()])
        .map_err(err)?;
    Ok(true)
}

pub(crate) fn verified(db: &Connection) -> Result<bool> {
    db.query_row(
        "SELECT verified_at IS NOT NULL FROM home_events.aggregation_state",
        [],
        |r| r.get(0),
    )
    .map_err(err)
}

#[derive(Serialize, Default, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Period {
    pub listened_ms: i64,
    unique_tracks: i64,
    active_days: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Week {
    pub current: Period,
    completed_days: Option<Period>,
    previous: Option<Period>,
}

pub(crate) fn week(db: &Connection, timestamp: i64) -> Result<Week> {
    let today = report_day(timestamp);
    let elapsed = u64::from(today.weekday().num_days_from_monday());
    let start = today - Days::new(elapsed);
    let period = |from: NaiveDate, through: NaiveDate| {
        db.query_row(
            "SELECT coalesce(sum(listened_ms),0),count(DISTINCT youtube_id),count(DISTINCT report_day)
             FROM home_events.track_stats_daily WHERE report_day BETWEEN ?1 AND ?2 AND listened_ms>0",
            params![from.to_string(), through.to_string()],
            |row| Ok(Period { listened_ms: row.get(0)?, unique_tracks: row.get(1)?, active_days: row.get(2)? }),
        ).map_err(err)
    };
    let previous_start = start - Days::new(7);
    Ok(Week {
        current: period(start, today)?,
        completed_days: (elapsed > 0)
            .then(|| period(start, today - Days::new(1)))
            .transpose()?,
        previous: (elapsed > 0)
            .then(|| period(previous_start, previous_start + Days::new(elapsed - 1)))
            .transpose()?,
    })
}

pub(crate) fn repeat_tracks(db: &Connection, timestamp: i64) -> Result<Vec<String>> {
    let today = report_day(timestamp);
    let first = today - Days::new(6);
    // Count one vote per day. Intent is only credited to a qualifying session
    // when a correlated playback_start still exists in raw history.
    let mut query = db
        .prepare(
            "WITH repeated AS (
            SELECT d.youtube_id,count(*) days,max(d.last_played_at) latest
            FROM home_events.track_stats_daily d JOIN tracks t USING(youtube_id)
            WHERE d.report_day BETWEEN ?1 AND ?2 AND d.qualified_plays>0
            GROUP BY d.youtube_id HAVING count(*)>=2
        )
        SELECT r.youtube_id FROM repeated r
        ORDER BY r.days DESC, EXISTS(
            SELECT 1 FROM home_events.playback_session_state s
            JOIN home_events.events e ON e.sequence=s.start_seq
            WHERE s.youtube_id=r.youtube_id AND s.report_day BETWEEN ?1 AND ?2
            AND s.start_at IS NOT NULL AND s.ended IS NOT NULL AND s.ended!='error'
            AND s.estimated=0 AND s.played_ms>=min(30000,coalesce((s.duration_ms*40+99)/100,30000))
            AND (json_extract(e.payload,'$.trigger')='direct_play' OR EXISTS(
                SELECT 1 FROM home_events.events q WHERE q.youtube_id=s.youtube_id
                AND q.occurred_at BETWEEN s.start_at-?3 AND s.start_at AND q.event_type='queue_add'
                AND json_extract(q.payload,'$.queueId')=s.queue_id
                AND json_extract(q.payload,'$.queueEntryId')=s.entry_id
                AND json_extract(q.payload,'$.intent')='single'
                AND json_extract(q.payload,'$.source')!='up_next'))
        ) DESC,r.latest DESC,r.youtube_id LIMIT 12",
        )
        .map_err(err)?;
    query
        .query_map(
            params![first.to_string(), today.to_string(), DAY_MS * 90],
            |r| r.get(0),
        )
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
}

pub(crate) fn rediscover(db: &Connection, timestamp: i64) -> Result<Vec<(String, i64)>> {
    let mut query = db.prepare(
        "SELECT t.youtube_id,coalesce(l.last_played_at,0)
         FROM tracks t LEFT JOIN home_events.track_stats_lifetime l USING(youtube_id)
         WHERE t.in_library=1 AND t.removed=0 AND (
           (l.last_played_at<=?1 AND (l.qualified_plays>0 OR t.favorite=1))
           OR (coalesce(l.play_starts,0)=0 AND EXISTS(
             SELECT 1 FROM home_events.events e WHERE e.youtube_id=t.youtube_id
             AND e.event_type='collection_add' AND e.occurred_at<=?2
             AND e.origin='user'
             AND EXISTS(SELECT 1 FROM home_events.actions a WHERE a.action_id=e.action_id
               AND a.origin='user' AND a.label='Add to Collections')
             AND NOT EXISTS(SELECT 1 FROM home_events.events newer WHERE newer.youtube_id=e.youtube_id
               AND newer.sequence>e.sequence AND newer.event_type IN ('collection_add','collection_remove'))
           ))
         ) ORDER BY coalesce(l.last_played_at,0),t.favorite DESC,t.youtube_id LIMIT 12"
    ).map_err(err)?;
    query
        .query_map(
            params![timestamp - DAY_MS * 30, timestamp - DAY_MS * 14],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
}
