use super::{
    Result,
    aggregation::{DAY_MS, report_day},
};
use crate::persistence::err;
use chrono::{Datelike, Days, NaiveDate};
use rusqlite::{Connection, params};
use serde::Serialize;

pub(crate) fn day_key(timestamp: i64) -> NaiveDate {
    report_day(timestamp)
}

pub(crate) fn discovery_seeds(db: &Connection, timestamp: i64) -> Result<Vec<String>> {
    const LIMIT: usize = 10;
    let mut query = db
        .prepare(
            "SELECT youtube_id FROM events_db.events
             WHERE occurred_at>?1 AND occurred_at<=?2
               AND event_type='playback_start' AND youtube_id IS NOT NULL
               AND youtube_id NOT IN (SELECT value FROM json_each(?3))
             GROUP BY youtube_id
             ORDER BY count(*) DESC,max(occurred_at) DESC,youtube_id LIMIT ?4",
        )
        .map_err(err)?;
    let mut seeds = Vec::<String>::new();
    // When the first window leaves room, every track that also played then is
    // already selected. Only the preceding six days can contribute new seeds.
    for (from, through) in [
        (timestamp - DAY_MS, timestamp),
        (timestamp - 7 * DAY_MS, timestamp - DAY_MS),
    ] {
        let rows = query
            .query_map(
                params![
                    from,
                    through,
                    serde_json::json!(seeds).to_string(),
                    (LIMIT - seeds.len()) as i64
                ],
                |r| r.get(0),
            )
            .map_err(err)?;
        for id in rows {
            seeds.push(id.map_err(err)?);
        }
        if seeds.len() == LIMIT {
            return Ok(seeds);
        }
    }

    // Keep counts after raw history expires. Add starts the projector has not
    // reached yet, using its cursor to count each play once.
    let mut query = db
        .prepare(
            "WITH plays AS (
                SELECT youtube_id,play_starts AS starts,last_played_at AS latest
                FROM events_db.track_stats_lifetime WHERE play_starts>0
                UNION ALL
                SELECT youtube_id,1,occurred_at FROM events_db.events
                WHERE sequence>(SELECT cursor FROM events_db.aggregation_state)
                  AND occurred_at<=?1 AND event_type='playback_start' AND youtube_id IS NOT NULL
             )
             SELECT youtube_id FROM plays
             WHERE youtube_id NOT IN (SELECT value FROM json_each(?2))
             GROUP BY youtube_id
             ORDER BY sum(starts) DESC,max(latest) DESC,youtube_id LIMIT ?3",
        )
        .map_err(err)?;
    let rows = query
        .query_map(
            params![
                timestamp,
                serde_json::json!(seeds).to_string(),
                (LIMIT - seeds.len()) as i64
            ],
            |r| r.get(0),
        )
        .map_err(err)?;
    for id in rows {
        seeds.push(id.map_err(err)?);
    }
    Ok(seeds)
}

pub(crate) fn week_bounds(timestamp: i64) -> (NaiveDate, NaiveDate) {
    let today = report_day(timestamp);
    (
        today - Days::new(u64::from(today.weekday().num_days_from_monday())),
        today,
    )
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
    let (start, today) = week_bounds(timestamp);
    let elapsed = u64::from(today.weekday().num_days_from_monday());
    let period = |from: NaiveDate, through: NaiveDate| {
        db.query_row(
            "SELECT coalesce(sum(listened_ms),0),count(DISTINCT youtube_id),count(DISTINCT report_day)
             FROM events_db.track_stats_daily WHERE report_day BETWEEN ?1 AND ?2 AND listened_ms>0",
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
        .prepare(&format!(
            "WITH repeated AS (
            SELECT d.youtube_id,count(*) days,max(d.last_played_at) latest
            FROM events_db.track_stats_daily d JOIN tracks t USING(youtube_id)
            WHERE d.report_day BETWEEN ?1 AND ?2 AND d.qualified_plays>0
            GROUP BY d.youtube_id HAVING count(*)>=2
        )
        SELECT r.youtube_id FROM repeated r
        ORDER BY r.days DESC,{EXPLICIT_SESSION} DESC,r.latest DESC,r.youtube_id LIMIT 12",
        ))
        .map_err(err)?;
    query
        .query_map(params![first.to_string(), today.to_string()], |r| r.get(0))
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
}

const EXPLICIT_SESSION: &str = "EXISTS(
  SELECT 1 FROM events_db.playback_session_state s
  JOIN events_db.events e ON e.sequence=s.start_seq
  JOIN events_db.actions a ON a.action_id=e.action_id
  WHERE s.youtube_id=r.youtube_id AND s.report_day BETWEEN ?1 AND ?2
  AND s.start_at IS NOT NULL AND s.ended IS NOT NULL AND s.ended!='error'
  AND s.estimated=0 AND s.played_ms>=min(30000,coalesce((s.duration_ms*40+99)/100,30000))
  AND ((a.origin='user' AND a.label IN ('Play track','Replace queue')
    AND json_extract(e.payload,'$.trigger')='direct_play') OR EXISTS(
      SELECT 1 FROM events_db.events q WHERE q.youtube_id=s.youtube_id
      AND q.occurred_at<=s.start_at AND q.event_type='queue_add' AND q.origin='user'
      AND json_extract(q.payload,'$.queueId')=s.queue_id
      AND json_extract(q.payload,'$.queueEntryId')=s.entry_id
      AND json_extract(q.payload,'$.intent')='single'
      AND json_extract(q.payload,'$.source')!='up_next'))
)";

pub(crate) struct AnchorHistory {
    pub id: String,
    pub days: i64,
    pub weight: f64,
}

pub(crate) fn anchors(
    db: &Connection,
    timestamp: i64,
    days: u64,
    profile: &str,
    limit: i64,
) -> Result<Vec<AnchorHistory>> {
    let today = report_day(timestamp);
    let first = today - Days::new(days - 1);
    let mut statement = db
        .prepare(&format!(
            "WITH seeds AS (SELECT d.youtube_id,l.audio_sha,count(*) AS days, max(d.last_played_at) AS latest,
           sum(1.0/(1.0+(julianday(?2)-julianday(d.report_day))/7.0)) AS weight
         FROM events_db.track_stats_daily d
         JOIN feature_links l USING(youtube_id) JOIN tracks t USING(youtube_id)
         LEFT JOIN assets a USING(youtube_id)
         LEFT JOIN recommendation_exclusions x USING(youtube_id)
         WHERE d.report_day BETWEEN ?1 AND ?2 AND d.qualified_plays>0 AND l.profile=?3
         AND t.removed=0 AND (l.expires IS NULL OR l.expires>?4)
         AND (x.youtube_id IS NULL OR t.in_library=1)
         AND (a.youtube_id IS NULL OR json_extract(a.json,'$.sha256')=l.audio_sha)
         GROUP BY d.youtube_id,l.audio_sha),
         scored AS (
           SELECT r.youtube_id,r.audio_sha,r.days,r.latest,r.weight+0.25*{EXPLICIT_SESSION} AS weight
           FROM seeds r
         ),
         distinct_audio AS (
           SELECT *,row_number() OVER (
             PARTITION BY audio_sha ORDER BY weight DESC,latest DESC,youtube_id
           ) AS position FROM scored
         )
         SELECT youtube_id,days,weight FROM distinct_audio WHERE position=1
         ORDER BY weight DESC,latest DESC,youtube_id LIMIT ?5"
        ))
        .map_err(err)?;
    statement
        .query_map(
            params![
                first.to_string(),
                today.to_string(),
                profile,
                timestamp,
                limit
            ],
            |r| {
                Ok(AnchorHistory {
                    id: r.get(0)?,
                    days: r.get(1)?,
                    weight: r.get(2)?,
                })
            },
        )
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
}

pub(crate) fn rediscover(db: &Connection, timestamp: i64) -> Result<Vec<(String, i64)>> {
    let mut query = db.prepare(
        "SELECT t.youtube_id,coalesce(l.last_played_at,0)
         FROM tracks t LEFT JOIN events_db.track_stats_lifetime l USING(youtube_id)
         WHERE t.in_library=1 AND t.removed=0 AND (
           (l.last_played_at<=?1 AND (l.qualified_plays>0 OR t.favorite=1))
           OR (coalesce(l.play_starts,0)=0 AND EXISTS(
             SELECT 1 FROM events_db.events e WHERE e.youtube_id=t.youtube_id
             AND e.event_type='collection_add' AND e.occurred_at<=?2
             AND e.origin='user'
             AND EXISTS(SELECT 1 FROM events_db.actions a WHERE a.action_id=e.action_id
               AND a.origin='user' AND a.label='Add to Collections')
             AND NOT EXISTS(SELECT 1 FROM events_db.events newer WHERE newer.youtube_id=e.youtube_id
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
