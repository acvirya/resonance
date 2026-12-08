use super::Result;
use crate::{
    event_log::aggregation::{DAY_MS, recent_days, report_day},
    persistence::err,
};
use chrono::NaiveDate;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Signals {
    pub member: bool,
    pub removed: bool,
    pub favorite: bool,
    pub playlists: i64,
    pub added: i64,
    last_played: i64,
    latest_evaluable: i64,
    recent_outcomes: i64,
    queue_weight: i64,
    recent_plays: f64,
    transition: f64,
    playlist_transition: f64,
}

fn decay(days: f64, half_life: f64) -> f64 {
    2f64.powf(-days / half_life)
}

impl Signals {
    pub(super) fn adjustment(&self, timestamp: i64, similarity: f64, best: f64) -> f64 {
        let membership = if self.member {
            0.01
        } else if self.removed {
            -0.02
        } else {
            0.0
        };
        let catalogue = (membership
            + (if self.favorite { 0.02 } else { 0.0 })
            + 0.01 * (1.0 - decay(self.playlists as f64, 1.0))
            + self.transition
            + self.playlist_transition.clamp(-0.012, 0.012))
        .clamp(-0.07, 0.07);
        let last = if self.last_played != 0 {
            self.last_played
        } else if self.member {
            self.added
        } else {
            0
        };
        let age = (timestamp.saturating_sub(last).max(0)) as f64 / DAY_MS as f64;
        let discovery = if last != 0
            && !self.removed
            && self.latest_evaluable >= 0
            && best - similarity <= 0.03
        {
            0.01 * (1.0 - decay((age - 14.0).max(0.0), 14.0))
        } else {
            0.0
        };
        let cooldown = if self.last_played != 0 {
            -0.025 * (1.0 - age).max(0.0)
        } else {
            0.0
        };
        (catalogue
            + discovery
            + cooldown
            + 0.02 * (1.0 - decay(self.recent_plays, 3.0))
            + 0.01 * self.recent_outcomes as f64
            + 0.0005 * self.queue_weight as f64)
            .clamp(-0.10, 0.10)
    }
}

pub(super) fn jitter(batch: &str, id: &str) -> f64 {
    let mut hash = Sha256::new();
    hash.update(batch.as_bytes());
    hash.update([0]);
    hash.update(id.as_bytes());
    let bytes = hash.finalize();
    let sample = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    0.01 * (f64::from(sample) / f64::from(u32::MAX) - 0.5)
}

pub(super) fn load(
    db: &mut Connection,
    tracks: &mut HashMap<String, Signals>,
    ids: &str,
    timestamp: i64,
) -> Result<bool> {
    let tx = db.transaction().map_err(err)?;
    let ready: bool = tx
        .query_row(
            "SELECT verified_at IS NOT NULL FROM aggregation_state",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !ready {
        return Ok(false);
    }
    let mut query = tx.prepare("SELECT i.value,coalesce(l.last_played_at,0),
        coalesce((SELECT sum(outcome) FROM (SELECT outcome FROM playback_session_state s
          WHERE s.youtube_id=i.value AND start_at IS NOT NULL AND ended IS NOT NULL
          ORDER BY start_at DESC,start_seq DESC LIMIT 3)),0),
        coalesce((SELECT outcome FROM playback_session_state s WHERE s.youtube_id=i.value AND start_at IS NOT NULL
          AND ended IS NOT NULL AND estimated=0 AND (ended='completed' OR (ended='skipped' AND manual_skip=1))
          ORDER BY start_at DESC,start_seq DESC LIMIT 1),0),
        coalesce((SELECT sum(weight) FROM track_queue_summary WHERE youtube_id=i.value),0)
        FROM json_each(?1) i LEFT JOIN track_stats_lifetime l ON l.youtube_id=i.value").map_err(err)?;
    let mut rows = query.query([ids]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let id: String = row.get(0).map_err(err)?;
        if let Some(signal) = tracks.get_mut(&id) {
            signal.last_played = row.get(1).map_err(err)?;
            signal.recent_outcomes = row.get(2).map_err(err)?;
            signal.latest_evaluable = row.get(3).map_err(err)?;
            signal.queue_weight = row.get(4).map_err(err)?;
        }
    }
    let today = report_day(timestamp);
    let mut query = tx.prepare("SELECT d.youtube_id,d.report_day,d.qualified_plays FROM json_each(?1) ids
        JOIN track_stats_daily d ON d.youtube_id=ids.value WHERE d.report_day BETWEEN ?2 AND ?3 AND d.qualified_plays>0").map_err(err)?;
    let mut rows = query
        .query(params![
            ids,
            recent_days(timestamp, 30).to_string(),
            today.to_string()
        ])
        .map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let id: String = row.get(0).map_err(err)?;
        let day: String = row.get(1).map_err(err)?;
        let count: i64 = row.get(2).map_err(err)?;
        if let Some(signal) = tracks.get_mut(&id) {
            let age = today
                .signed_duration_since(day.parse::<NaiveDate>().map_err(err)?)
                .num_days();
            signal.recent_plays += count as f64 * decay(age as f64, 7.0);
        }
    }
    let mut query = tx.prepare("SELECT youtube_id,scope,occurred_at,direction FROM (
        SELECT youtube_id,scope,occurred_at,direction,row_number() OVER (
          PARTITION BY youtube_id,scope,reference ORDER BY occurred_at DESC,sequence DESC) AS position
        FROM json_each(?1) ids JOIN track_transitions ON youtube_id=ids.value WHERE occurred_at>?2
        ) WHERE position=1").map_err(err)?;
    let mut rows = query
        .query(params![ids, timestamp - 90 * DAY_MS])
        .map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let id: String = row.get(0).map_err(err)?;
        let scope: String = row.get(1).map_err(err)?;
        let at: i64 = row.get(2).map_err(err)?;
        let direction: i64 = row.get(3).map_err(err)?;
        if let Some(signal) = tracks.get_mut(&id) {
            let age = timestamp.saturating_sub(at).max(0) as f64 / DAY_MS as f64;
            match scope.as_str() {
                "collection" => signal.transition += direction as f64 * 0.012 * decay(age, 14.0),
                "favorite" => signal.transition += direction as f64 * 0.018 * decay(age, 14.0),
                "playlist" => {
                    signal.playlist_transition += direction as f64 * 0.006 * decay(age, 7.0)
                }
                _ => (),
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_pilot_caps_and_stable_variation() {
        let now = DAY_MS * 100;
        let signal = Signals {
            member: true,
            favorite: true,
            playlists: 100,
            transition: 0.03,
            playlist_transition: 0.5,
            recent_outcomes: 3,
            queue_weight: 60,
            added: now - DAY_MS * 30,
            ..Default::default()
        };
        assert_eq!(signal.adjustment(now, 0.8, 0.8), 0.10);
        let played = Signals {
            last_played: now,
            recent_plays: 3.0,
            ..Default::default()
        };
        assert!((played.adjustment(now, 0.8, 0.8) + 0.015).abs() < 1e-12);
        let discovery = Signals {
            member: true,
            added: now - DAY_MS * 28,
            ..Default::default()
        };
        assert!((discovery.adjustment(now, 0.8, 0.82) - 0.015).abs() < 1e-12);
        assert_eq!(discovery.adjustment(now, 0.7, 0.82), 0.01);
        assert_eq!(jitter("same", "track"), jitter("same", "track"));
        assert_ne!(jitter("same", "track"), jitter("other", "track"));
        assert!((-0.005..=0.005).contains(&jitter("same", "track")));
    }
}
