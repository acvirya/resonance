use super::{
    Result,
    aggregation::{recent_days, report_day},
    projection_verified,
};
use crate::persistence::err;
use chrono::NaiveDate;
use rusqlite::params;
use std::collections::HashMap;

pub(crate) enum MembershipScope {
    Collection,
    Favorite,
    Playlist,
}

pub(crate) struct MembershipTransition {
    pub scope: MembershipScope,
    pub occurred_at: i64,
    pub direction: i64,
}

pub(crate) struct DailyPlays {
    pub days_ago: i64,
    pub count: i64,
}

#[derive(Default)]
pub(crate) struct RankingHistory {
    pub last_played: i64,
    pub play_starts: i64,
    pub latest_evaluable: i64,
    pub recent_outcomes: i64,
    pub queue_weight: i64,
    pub daily_plays: Vec<DailyPlays>,
    pub transitions: Vec<MembershipTransition>,
}

/// Read projected listening signals from the caller's attached read snapshot.
pub(crate) fn ranking_history(
    db: &rusqlite::Transaction<'_>,
    ids: &[&str],
    timestamp: i64,
    play_days: u64,
    transition_cutoff: i64,
) -> Result<Option<HashMap<String, RankingHistory>>> {
    if !projection_verified(db)? {
        return Ok(None);
    }
    let ids = serde_json::to_string(ids).map_err(err)?;
    let mut query = db.prepare("SELECT i.value,coalesce(l.last_played_at,0),
        coalesce((SELECT sum(outcome) FROM (SELECT outcome FROM events_db.playback_session_state s
          WHERE s.youtube_id=i.value AND s.start_at IS NOT NULL AND s.ended IS NOT NULL
          ORDER BY s.start_at DESC,s.start_seq DESC LIMIT 3)),0),
        coalesce((SELECT outcome FROM events_db.playback_session_state s WHERE s.youtube_id=i.value AND s.start_at IS NOT NULL
          AND s.ended IS NOT NULL AND s.estimated=0 AND (s.ended='completed' OR (s.ended='skipped' AND s.manual_skip=1))
          ORDER BY s.start_at DESC,s.start_seq DESC LIMIT 1),0),
        coalesce((SELECT sum(weight) FROM events_db.track_queue_summary WHERE youtube_id=i.value),0),
        coalesce(l.play_starts,0)
        FROM json_each(?1) i LEFT JOIN events_db.track_stats_lifetime l ON l.youtube_id=i.value").map_err(err)?;
    let mut history = query
        .query_map([&ids], |row| {
            Ok((
                row.get(0)?,
                RankingHistory {
                    last_played: row.get(1)?,
                    recent_outcomes: row.get(2)?,
                    latest_evaluable: row.get(3)?,
                    queue_weight: row.get(4)?,
                    play_starts: row.get(5)?,
                    ..RankingHistory::default()
                },
            ))
        })
        .map_err(err)?
        .collect::<rusqlite::Result<HashMap<String, RankingHistory>>>()
        .map_err(err)?;
    let today = report_day(timestamp);
    let mut query = db
        .prepare(
            "SELECT d.youtube_id,d.report_day,d.qualified_plays FROM json_each(?1) ids
        JOIN events_db.track_stats_daily d ON d.youtube_id=ids.value
        WHERE d.report_day BETWEEN ?2 AND ?3 AND d.qualified_plays>0
        ORDER BY d.youtube_id,d.report_day",
        )
        .map_err(err)?;
    let mut rows = query
        .query(params![
            ids,
            recent_days(timestamp, play_days).to_string(),
            today.to_string()
        ])
        .map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let id: String = row.get(0).map_err(err)?;
        let day: String = row.get(1).map_err(err)?;
        if let Some(track) = history.get_mut(&id) {
            let age = today
                .signed_duration_since(day.parse::<NaiveDate>().map_err(err)?)
                .num_days();
            track.daily_plays.push(DailyPlays {
                days_ago: age,
                count: row.get(2).map_err(err)?,
            });
        }
    }
    let mut query = db.prepare("SELECT youtube_id,scope,occurred_at,direction FROM (
        SELECT youtube_id,scope,reference,occurred_at,direction,row_number() OVER (
          PARTITION BY youtube_id,scope,reference ORDER BY occurred_at DESC,sequence DESC) AS position
        FROM json_each(?1) ids JOIN events_db.track_transitions ON youtube_id=ids.value WHERE occurred_at>?2
        ) WHERE position=1 ORDER BY youtube_id,scope,reference").map_err(err)?;
    let mut rows = query.query(params![ids, transition_cutoff]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let id: String = row.get(0).map_err(err)?;
        let scope = match row.get::<_, String>(1).map_err(err)?.as_str() {
            "collection" => MembershipScope::Collection,
            "favorite" => MembershipScope::Favorite,
            "playlist" => MembershipScope::Playlist,
            _ => continue,
        };
        if let Some(track) = history.get_mut(&id) {
            track.transitions.push(MembershipTransition {
                scope,
                occurred_at: row.get(2).map_err(err)?,
                direction: row.get(3).map_err(err)?,
            });
        }
    }
    Ok(Some(history))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalogue::Catalogue,
        event_log::{EventLog, attach_projection},
    };

    #[test]
    fn reads_only_verified_history_with_the_requested_windows() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let log = EventLog::new(root.path()).unwrap();
        let db = log.connect().unwrap();
        let timestamp = 1_800_000_000_000_i64;
        let day = 86_400_000_i64;
        let ids = ["track", "no-history"];
        let mut reader = cat.connect().unwrap();
        assert!(attach_projection(&reader, root.path()).unwrap());
        let read = |snapshot: &rusqlite::Transaction<'_>| {
            ranking_history(snapshot, &ids, timestamp, 3, timestamp - 10 * day)
        };

        db.execute_batch(
            "INSERT INTO playback_session_state
             (session_id,youtube_id,queue_id,entry_id,start_at,start_seq,ended,estimated,manual_skip,outcome)
             VALUES ('first','track','q','e',1,1,'completed',0,0,1),
                    ('second','track','q','e',2,2,'skipped',0,1,-1),
                    ('estimated','track','q','e',3,3,'completed',1,0,0),
                    ('latest','track','q','e',4,4,'completed',0,0,1);
             INSERT INTO track_queue_summary VALUES ('track','q1',1,1,2),('track','q2',2,2,3);",
        )
        .unwrap();
        for (age, count) in [(0, 1), (2, 2), (3, 4)] {
            db.execute(
                "INSERT INTO track_stats_daily VALUES (?1,'track',1,0,0,0,0,0,?2,0)",
                params![report_day(timestamp - age * day).to_string(), count],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO track_stats_lifetime VALUES ('track',1,0,0,0,0,0,1,?1)",
            [timestamp - day],
        )
        .unwrap();
        db.execute(
            "INSERT INTO track_transitions VALUES
             ('track','collection','',1,'a',?1,1),
             ('track','favorite','',2,'b',?2,1),
             ('track','favorite','',3,'c',?2,-1),
             ('track','playlist','p',4,'d',?2,1)",
            params![timestamp - 10 * day, timestamp - day],
        )
        .unwrap();
        let snapshot = reader.transaction().unwrap();
        assert!(read(&snapshot).unwrap().is_none());

        db.execute("UPDATE aggregation_state SET verified_at=?1", [timestamp])
            .unwrap();
        assert!(read(&snapshot).unwrap().is_none());
        drop(snapshot);
        let snapshot = reader.transaction().unwrap();
        let history = read(&snapshot).unwrap().unwrap();
        let track = &history["track"];
        assert_eq!(track.last_played, timestamp - day);
        assert_eq!(track.recent_outcomes, 0);
        assert_eq!(track.latest_evaluable, 1);
        assert_eq!(track.queue_weight, 5);
        let mut plays: Vec<_> = track
            .daily_plays
            .iter()
            .map(|plays| (plays.days_ago, plays.count))
            .collect();
        plays.sort_unstable();
        assert_eq!(plays, [(0, 1), (2, 2)]);
        assert_eq!(track.transitions.len(), 2);
        assert!(track.transitions.iter().any(|transition| {
            matches!(transition.scope, MembershipScope::Favorite) && transition.direction == -1
        }));
        assert!(track.transitions.iter().any(|transition| {
            matches!(transition.scope, MembershipScope::Playlist) && transition.direction == 1
        }));
        assert_eq!(history["no-history"].last_played, 0);

        db.execute(
            "UPDATE track_stats_lifetime SET last_played_at=?1",
            [timestamp],
        )
        .unwrap();
        assert_eq!(
            read(&snapshot).unwrap().unwrap()["track"].last_played,
            timestamp - day
        );
        drop(snapshot);
        assert_eq!(
            read(&reader.transaction().unwrap()).unwrap().unwrap()["track"].last_played,
            timestamp
        );
    }
}
