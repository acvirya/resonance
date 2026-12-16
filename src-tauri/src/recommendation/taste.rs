//! Weekly genre and mood summaries from verified listening and current tags.
use super::{Catalogue, PROFILE, Result, err, now};
use crate::{
    audio_features::{TAG_VERSION, Tag, Tier, TrackTags},
    event_log::home as history,
};
use rusqlite::params;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Trend {
    label: String,
    coverage_percent: u8,
}

#[derive(Serialize)]
pub(crate) struct HomeTaste {
    genre: Option<Trend>,
    mood: Option<Trend>,
}

#[derive(Default)]
struct Category {
    tracks: usize,
    classified_ms: i64,
    labels: HashMap<String, f64>,
}

impl Category {
    fn record(&mut self, tags: Vec<Tag>, listened_ms: i64) {
        let names: HashSet<_> = tags
            .into_iter()
            .filter(|tag| tag.tier == Tier::Primary)
            .map(|tag| tag.label)
            .collect();
        if names.is_empty() {
            return;
        }
        let share = listened_ms as f64 / names.len() as f64;
        self.tracks += 1;
        self.classified_ms += listened_ms;
        for name in names {
            *self.labels.entry(name).or_default() += share;
        }
    }

    fn dominant(self, total_ms: i64) -> Option<Trend> {
        if total_ms == 0
            || self.tracks < 5
            || i128::from(self.classified_ms) * 5 < i128::from(total_ms) * 3
        {
            return None;
        }
        let mut ranks = self.labels.into_iter().collect::<Vec<_>>();
        ranks.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (label, strongest) = ranks.first()?;
        if ranks
            .get(1)
            .is_some_and(|(_, second)| (strongest - second).abs() <= total_ms as f64 * 1e-10)
        {
            return None;
        }
        Some(Trend {
            label: label.clone(),
            coverage_percent: (100.0 * self.classified_ms as f64 / total_ms as f64).round() as u8,
        })
    }
}

#[tauri::command]
pub(crate) async fn home_taste(
    catalogue: tauri::State<'_, Catalogue>,
) -> Result<Option<HomeTaste>> {
    catalogue.run(|cat| taste_snapshot(&cat, now())).await
}

fn taste_snapshot(cat: &Catalogue, timestamp: i64) -> Result<Option<HomeTaste>> {
    let mut db = cat.connect()?;
    if !history::attach(&db, cat.root())? {
        return Ok(None);
    }
    let snapshot = db.transaction().map_err(err)?;
    if !history::verified(&snapshot)? {
        return Ok(None);
    }
    let (monday, today) = history::week_bounds(timestamp);
    let mut statement = snapshot.prepare(
        "WITH listening AS (
           SELECT youtube_id,sum(listened_ms) AS listened_ms FROM home_events.track_stats_daily
           WHERE report_day BETWEEN ?1 AND ?2 AND listened_ms>0 GROUP BY youtube_id
         ) SELECT d.listened_ms,f.tags FROM listening d
         LEFT JOIN tracks t ON t.youtube_id=d.youtube_id AND t.removed=0
         LEFT JOIN assets a ON a.youtube_id=t.youtube_id
         LEFT JOIN feature_links l ON l.youtube_id=t.youtube_id AND l.profile=?3
           AND (l.expires IS NULL OR l.expires>?4)
           AND (a.youtube_id IS NULL OR json_extract(a.json,'$.sha256')=l.audio_sha)
         LEFT JOIN feature_tags f ON f.audio_sha=l.audio_sha AND f.profile=l.profile AND f.version=?5",
    ).map_err(err)?;
    let mut rows = statement
        .query(params![
            monday.to_string(),
            today.to_string(),
            PROFILE,
            timestamp,
            TAG_VERSION
        ])
        .map_err(err)?;
    let mut total = 0;
    let (mut genres, mut moods) = (Category::default(), Category::default());
    while let Some(row) = rows.next().map_err(err)? {
        let listened_ms = row.get::<_, i64>(0).map_err(err)?;
        total += listened_ms;
        if let Some(tags) = row
            .get::<_, Option<String>>(1)
            .map_err(err)?
            .and_then(|json| serde_json::from_str::<TrackTags>(&json).ok())
        {
            genres.record(tags.genres, listened_ms);
            moods.record(tags.moods, listened_ms);
        }
    }
    Ok(Some(HomeTaste {
        genre: genres.dominant(total),
        mood: moods.dominant(total),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{event_log::EventLog, recommendation::tests::materialize};
    use chrono::{Local, TimeZone};
    use rusqlite::Connection;

    #[test]
    fn uses_separate_primary_coverage_with_missing_secondary_and_stale_tags() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        EventLog::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        let events = Connection::open(root.path().join("data/events.db")).unwrap();
        let timestamp = Local
            .with_ymd_and_hms(2026, 12, 16, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        assert!(taste_snapshot(&cat, timestamp).unwrap().is_none());
        events
            .execute("UPDATE aggregation_state SET verified_at=?1", [timestamp])
            .unwrap();
        for n in 0..8 {
            let id = format!("{n:011}");
            materialize(&db, &id, 5., 1, 1., PROFILE, None);
            if n < 7 {
                let tier = if n < 5 || n == 6 {
                    "primary"
                } else {
                    "secondary"
                };
                let mood_tier = if n < 4 { "primary" } else { "secondary" };
                let version = if n == 6 { "old" } else { TAG_VERSION };
                db.execute("INSERT INTO feature_tags VALUES(?1,?2,?3,?4)", params![id, PROFILE, version,
                    serde_json::json!({"genres":[{"label":"Rock","tier":tier}],"moods":[{"label":"Calm","tier":mood_tier}]}).to_string()]).unwrap();
            }
            events
                .execute(
                    "INSERT INTO track_stats_daily VALUES('2026-12-16',?1,1,1000,0,0,0,0,1,?2)",
                    params![id, timestamp],
                )
                .unwrap();
        }
        let taste = taste_snapshot(&cat, timestamp).unwrap().unwrap();
        assert_eq!(
            taste.genre,
            Some(Trend {
                label: "Rock".into(),
                coverage_percent: 63
            })
        );
        assert_eq!(taste.mood, None);
        events
            .execute(
                "UPDATE track_stats_daily SET listened_ms=1500 WHERE youtube_id='00000000007'",
                [],
            )
            .unwrap();
        assert!(
            taste_snapshot(&cat, timestamp)
                .unwrap()
                .unwrap()
                .genre
                .is_none()
        );
    }

    #[test]
    fn splits_time_between_primary_labels_and_suppresses_ties() {
        let mut category = Category::default();
        for _ in 0..5 {
            category.record(
                ["Pop", "Rock"]
                    .map(|name| Tag {
                        label: name.into(),
                        tier: Tier::Primary,
                    })
                    .into(),
                120,
            );
        }
        assert_eq!(category.labels["Pop"], 300.0);
        assert_eq!(category.labels["Rock"], 300.0);
        assert_eq!(category.dominant(600), None);
    }
}
