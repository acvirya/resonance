//! Weekly genre and mood summaries from verified listening and current tags.
use super::{Catalogue, PROFILE, Result, err, now, tag_weight_tenths};
use crate::{
    audio_features::{TAG_VERSION, Tag, TrackTags},
    event_log::home as history,
};
use rusqlite::params;
use serde::Serialize;
use std::collections::HashMap;

const MAX_LABELS: usize = 3;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Trend {
    labels: Vec<String>,
    coverage_percent: u8,
}

#[derive(Serialize)]
pub(crate) struct HomeTaste {
    genre: Option<Trend>,
    mood: Option<Trend>,
}

#[derive(Default)]
struct Category {
    classified_ms: i64,
    labels: HashMap<String, i128>,
}

impl Category {
    fn record(&mut self, tags: Vec<Tag>, listened_ms: i64) {
        if tags.is_empty() {
            return;
        }
        let mut weights = HashMap::<String, u8>::new();
        for tag in tags {
            let weight = tag_weight_tenths(&tag.tier);
            let best = weights.entry(tag.label).or_default();
            *best = (*best).max(weight);
        }
        self.classified_ms += listened_ms;
        for (name, weight) in weights {
            *self.labels.entry(name).or_default() += i128::from(listened_ms) * i128::from(weight);
        }
    }

    fn summarize(self, total_ms: i64) -> Option<Trend> {
        if self.classified_ms == 0 {
            return None;
        }
        let mut ranks = self.labels.into_iter().collect::<Vec<_>>();
        ranks.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        // Labels can coexist, so each has its own weighted share of tagged listening.
        let half_tagged_time = i128::from(self.classified_ms) * 5;
        let labels = ranks
            .into_iter()
            .enumerate()
            .take_while(|(index, (_, weight))| *index == 0 || *weight > half_tagged_time)
            .take(MAX_LABELS)
            .map(|(_, (label, _))| label)
            .collect();
        Some(Trend {
            labels,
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
    if !crate::event_log::attach_projection(&db, cat.root())? {
        return Ok(None);
    }
    let snapshot = db.transaction().map_err(err)?;
    if !crate::event_log::projection_verified(&snapshot)? {
        return Ok(None);
    }
    let (monday, today) = history::week_bounds(timestamp);
    let mut statement = snapshot.prepare(
        "WITH listening AS (
           SELECT youtube_id,sum(listened_ms) AS listened_ms FROM events_db.track_stats_daily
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
        genre: genres.summarize(total),
        mood: moods.summarize(total),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{audio_features::Tier, event_log::EventLog, recommendation::tests::materialize};
    use chrono::{Local, TimeZone};
    use rusqlite::Connection;

    #[test]
    fn uses_separate_coverage_and_only_counts_current_tags() {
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
                let moods = if n == 5 {
                    serde_json::json!([])
                } else {
                    serde_json::json!([{"label":"Calm","tier":mood_tier}])
                };
                db.execute(
                    "INSERT INTO feature_tags VALUES(?1,?2,?3,?4)",
                    params![
                        id,
                        PROFILE,
                        version,
                        serde_json::json!({"genres":[{"label":"Rock","tier":tier}],"moods":moods})
                            .to_string()
                    ],
                )
                .unwrap();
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
                labels: vec!["Rock".into()],
                coverage_percent: 75
            })
        );
        assert_eq!(
            taste.mood,
            Some(Trend {
                labels: vec!["Calm".into()],
                coverage_percent: 63
            })
        );
    }

    fn tag(label: &str, tier: Tier) -> Tag {
        Tag {
            label: label.into(),
            tier,
        }
    }

    #[test]
    fn overlapping_labels_get_independent_weights_and_are_capped_at_three() {
        let mut category = Category::default();
        category.record(
            vec![
                tag("Pop", Tier::Primary),
                tag("Calm", Tier::Secondary),
                tag("Dark", Tier::Secondary),
                tag("Folk", Tier::Secondary),
                tag("Pop", Tier::Secondary),
            ],
            100,
        );
        assert_eq!(
            category.summarize(250),
            Some(Trend {
                labels: vec!["Pop".into(), "Calm".into(), "Dark".into()],
                coverage_percent: 40
            })
        );
    }

    #[test]
    fn exact_half_only_qualifies_for_the_first_label() {
        let mut category = Category::default();
        category.record(
            vec![tag("Pop", Tier::Primary), tag("Calm", Tier::Secondary)],
            50,
        );
        category.record(
            vec![tag("Folk", Tier::Primary), tag("Calm", Tier::Secondary)],
            50,
        );
        assert_eq!(category.summarize(100).unwrap().labels, ["Calm"]);

        let mut category = Category::default();
        category.record(vec![tag("Folk", Tier::Primary)], 50);
        category.record(vec![tag("Pop", Tier::Primary)], 50);
        assert_eq!(category.summarize(100).unwrap().labels, ["Folk"]);
        assert!(Category::default().summarize(100).is_none());
    }
}
