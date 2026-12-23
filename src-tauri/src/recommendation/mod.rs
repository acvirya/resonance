//! Candidate eligibility and ranking for on-device Up Next batches.
pub(crate) mod home;
pub(crate) mod mixes;
mod personalization;
pub(crate) mod taste;

use crate::{
    audio_features::{PROFILE, Section, Settings, Tier, decode_sections},
    catalogue::Catalogue,
    event_log::{attach_projection, ranking_history},
    models::Track,
    persistence::{err, now},
};
use personalization::Signals;
use rusqlite::{Connection, OptionalExtension, Transaction, named_params, params};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

type Result<T> = std::result::Result<T, String>;
const CANDIDATE_LIMIT: usize = 500;
const RESULTS_LIMIT: usize = 25;

fn tag_weight_tenths(tier: &Tier) -> u8 {
    match tier {
        Tier::Primary => 10,
        Tier::Secondary => 8,
    }
}

const ELIGIBLE_LINKS: &str = "
    JOIN tracks t ON t.youtube_id=l.youtube_id
    LEFT JOIN assets a ON a.youtube_id=l.youtube_id
    LEFT JOIN recommendation_exclusions x ON x.youtube_id=l.youtube_id
    WHERE l.profile=:profile AND t.removed=0
    AND (l.expires IS NULL OR l.expires>:timestamp)
    AND (x.youtube_id IS NULL OR t.in_library=1)
    AND (a.youtube_id IS NULL OR json_extract(a.json,'$.sha256')=l.audio_sha)";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalResponse {
    tracks: Vec<Track>,
    reason: Option<&'static str>,
}

impl LocalResponse {
    fn empty(reason: &'static str) -> Self {
        Self {
            tracks: Vec::new(),
            reason: Some(reason),
        }
    }
}

#[tauri::command]
pub(crate) async fn recommendation_local(
    catalogue: tauri::State<'_, Catalogue>,
    seed: String,
    excluded: Vec<String>,
    online: bool,
    batch_id: Option<String>,
) -> Result<LocalResponse> {
    crate::models::validate_youtube_id(&seed)?;
    if excluded.len() > 100_000 {
        return Err("Too many queue entries for offline recommendations".into());
    }
    let batch = batch_id.unwrap_or_else(|| seed.clone());
    if batch.len() > 128 {
        return Err("Invalid recommendation batch ID".into());
    }
    catalogue
        .run(move |cat| rank_batch(&cat, &seed, excluded, online, &batch))
        .await
}

#[tauri::command]
pub(crate) async fn recommendation_filter_candidates(
    catalogue: tauri::State<'_, Catalogue>,
    ids: Vec<String>,
) -> Result<Vec<String>> {
    if ids.len() > RESULTS_LIMIT {
        return Err("Too many offline recommendation candidates".into());
    }
    for id in &ids {
        crate::models::validate_youtube_id(id)?;
    }
    catalogue
        .run(move |cat| filter_candidates(&cat.connect()?, &ids, now()))
        .await
}

fn filter_candidates(db: &Connection, ids: &[String], timestamp: i64) -> Result<Vec<String>> {
    let ids = serde_json::to_string(ids).map_err(err)?;
    db.prepare(&format!(
        "SELECT l.youtube_id FROM json_each(:ids) i JOIN feature_links l ON l.youtube_id=i.value
         {ELIGIBLE_LINKS} ORDER BY i.key"
    ))
    .map_err(err)?
    .query_map(
        named_params! {":profile": PROFILE, ":timestamp": timestamp, ":ids": ids},
        |r| r.get(0),
    )
    .map_err(err)?
    .collect::<rusqlite::Result<_>>()
    .map_err(err)
}

#[cfg(test)]
fn rank(cat: &Catalogue, seed: &str, excluded: Vec<String>, online: bool) -> Result<LocalResponse> {
    rank_batch(cat, seed, excluded, online, seed)
}

struct AudioProfile {
    id: String,
    sha: String,
    arousal: f64,
    class: u8,
    sections: Vec<Section>,
}

fn load_anchor(db: &Connection, seed: &str, timestamp: i64) -> Result<Option<AudioProfile>> {
    let row = db
        .prepare_cached(
            "SELECT p.audio_sha,p.arousal,p.vocal_class,p.sections
        FROM feature_links l JOIN feature_payloads p USING (audio_sha,profile)
        JOIN tracks t ON t.youtube_id=l.youtube_id AND t.removed=0
        LEFT JOIN assets a ON a.youtube_id=l.youtube_id
        WHERE l.youtube_id=?1 AND l.profile=?2 AND (l.expires IS NULL OR l.expires>?3)
        AND (a.youtube_id IS NULL OR json_extract(a.json,'$.sha256')=l.audio_sha)",
        )
        .map_err(err)?
        .query_row(params![seed, PROFILE, timestamp], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, Vec<u8>>(3)?))
        })
        .optional()
        .map_err(err)?;
    Ok(row.and_then(|(sha, arousal, class, blob)| {
        decode_sections(&blob).ok().map(|sections| AudioProfile {
            id: seed.to_owned(),
            sha,
            arousal,
            class,
            sections,
        })
    }))
}

struct CandidatePool<'a> {
    cat: &'a Catalogue,
    db: &'a Connection,
    config: &'a Settings,
    timestamp: i64,
    online: bool,
}

impl CandidatePool<'_> {
    fn nearby(
        &self,
        seed: &AudioProfile,
        exclusion: &HashSet<String>,
        limit: usize,
        mut visit: impl FnMut(AudioProfile) -> bool,
    ) -> Result<()> {
        let low = (seed.arousal - self.config.arousal_below).max(1.0);
        let high = (seed.arousal + self.config.arousal_above).min(9.0);
        let mut query = self.db.prepare(&format!(
            "SELECT l.youtube_id,p.audio_sha,p.arousal,p.vocal_class,abs(p.arousal-:arousal) distance
            FROM feature_payloads p INDEXED BY feature_candidate_range JOIN feature_links l USING(profile,audio_sha)
            {ELIGIBLE_LINKS} AND p.profile=:profile
            AND p.arousal BETWEEN :low AND :high AND (:class=0 OR p.vocal_class=:class)
            AND (:online OR a.youtube_id IS NOT NULL)
            ORDER BY distance,l.youtube_id"
        )).map_err(err)?;
        let mut vectors = self
            .db
            .prepare_cached(
                "SELECT sections FROM feature_payloads WHERE profile=?1 AND audio_sha=?2",
            )
            .map_err(err)?;
        let mut rows = query
            .query(named_params! {
                ":arousal": seed.arousal, ":profile": PROFILE, ":low": low, ":high": high,
                ":class": seed.class, ":timestamp": self.timestamp, ":online": self.online,
            })
            .map_err(err)?;
        let mut accepted = 0;
        while let Some(row) = rows.next().map_err(err)? {
            let id: String = row.get(0).map_err(err)?;
            if exclusion.contains(&id)
                || (!self.online && self.cat.storage().available_on(self.db, &id)?.is_none())
            {
                continue;
            }
            let sha: String = row.get(1).map_err(err)?;
            let blob = vectors
                .query_row(params![PROFILE, sha], |r| r.get::<_, Vec<u8>>(0))
                .map_err(err)?;
            let Ok(sections) = decode_sections(&blob) else {
                continue;
            };
            if visit(AudioProfile {
                id,
                sha,
                arousal: row.get(2).map_err(err)?,
                class: row.get(3).map_err(err)?,
                sections,
            }) {
                accepted += 1;
                if accepted == limit {
                    break;
                }
            }
        }
        Ok(())
    }
}

fn similarity(left: &AudioProfile, right: &AudioProfile) -> f64 {
    (f64::from(score(&left.sections, &right.sections)).clamp(-1.0, 1.0) + 1.0) / 2.0
}

struct Candidate {
    id: String,
    similarity: f64,
    distance: f64,
    multiplied: f64,
    score: f64,
}

fn rank_batch(
    cat: &Catalogue,
    seed: &str,
    excluded: Vec<String>,
    online: bool,
    batch: &str,
) -> Result<LocalResponse> {
    let mut db = cat.connect()?;
    // History is optional for Up Next. If attachment fails, scoring falls back to audio.
    let _ = attach_projection(&db, cat.root());
    // Extraction and catalogue edits can commit while we score. Use one WAL
    // read snapshot for settings, feature links, exclusions and track metadata.
    let snapshot = db.transaction().map_err(err)?;
    rank_snapshot(cat, &snapshot, seed, excluded, online, batch)
}

fn rank_snapshot(
    cat: &Catalogue,
    db: &Transaction<'_>,
    seed: &str,
    mut excluded: Vec<String>,
    online: bool,
    batch: &str,
) -> Result<LocalResponse> {
    let config = Settings::read(db)?;
    if !config.offline_enabled {
        return Ok(LocalResponse::empty("disabled"));
    }
    let timestamp = now();
    let Some(seed) = load_anchor(db, seed, timestamp)? else {
        return Ok(LocalResponse::empty("seedUnavailable"));
    };
    excluded.push(seed.id.clone());
    let exclusion = excluded.into_iter().collect();
    let pool = CandidatePool {
        cat,
        db,
        config: &config,
        timestamp,
        online,
    };
    let mut ranked = Vec::new();
    pool.nearby(&seed, &exclusion, CANDIDATE_LIMIT, |candidate| {
        let similarity = similarity(&seed, &candidate);
        if similarity >= config.minimum_similarity {
            ranked.push(Candidate {
                id: candidate.id,
                similarity,
                distance: (seed.arousal - candidate.arousal).abs(),
                multiplied: similarity,
                score: similarity,
            });
        }
        true
    })?;
    if !ranked.is_empty() {
        let ids: Vec<&str> = ranked.iter().map(|entry| entry.id.as_str()).collect();
        let signals = read_signals(db, &ids, timestamp)?;
        let best = ranked
            .iter()
            .map(|entry| entry.similarity)
            .fold(0.0, f64::max);
        for entry in &mut ranked {
            if let Some(signal) = signals.get(&entry.id) {
                entry.multiplied =
                    entry.similarity * (1.0 + signal.adjustment(timestamp, entry.similarity, best));
                entry.score = entry.multiplied + personalization::jitter(batch, &entry.id);
            }
        }
    }
    ranked.sort_unstable_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.multiplied.total_cmp(&a.multiplied))
            .then(b.similarity.total_cmp(&a.similarity))
            .then(a.distance.total_cmp(&b.distance))
            .then(a.id.cmp(&b.id))
    });
    let mut tracks = Vec::new();
    for entry in ranked.into_iter().take(RESULTS_LIMIT) {
        if let Some(track) = cat.get_on(db, &entry.id)? {
            tracks.push(track);
        }
    }
    if tracks.is_empty() {
        return Ok(LocalResponse::empty(if online {
            "noCandidates"
        } else {
            "noOfflineAudio"
        }));
    }
    Ok(LocalResponse {
        tracks,
        reason: None,
    })
}

fn read_signals(
    db: &Transaction<'_>,
    ids: &[&str],
    timestamp: i64,
) -> Result<HashMap<String, Signals>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    // Audio scoring stays available while the event projection is unverified or unreadable.
    let Ok(Some(history)) = ranking_history(
        db,
        ids,
        timestamp,
        personalization::PLAY_DAYS,
        timestamp.saturating_sub(personalization::TRANSITION_RETENTION_MS),
    ) else {
        return Ok(HashMap::new());
    };
    let mut signals = read_memberships(db, ids)?;
    for (id, played) in history {
        signals
            .entry(id)
            .or_default()
            .apply_history(&played, timestamp);
    }
    Ok(signals)
}

fn read_memberships(db: &Connection, ids: &[&str]) -> Result<HashMap<String, Signals>> {
    let ids = serde_json::to_string(ids).map_err(err)?;
    let mut query = db.prepare("SELECT i.value,coalesce(t.in_library,0),coalesce(t.removed,0),
        coalesce(t.favorite,0),coalesce(nullif(t.added,0),(SELECT baseline_at FROM event_log_state),0),
        (SELECT count(*) FROM playlist_tracks WHERE youtube_id=i.value)
        FROM json_each(?1) i LEFT JOIN tracks t ON t.youtube_id=i.value").map_err(err)?;
    query
        .query_map([ids], |row| {
            let mut signal = Signals::default();
            signal.member = row.get(1)?;
            signal.removed = row.get(2)?;
            signal.favorite = row.get(3)?;
            signal.added = row.get(4)?;
            signal.playlists = row.get(5)?;
            Ok((row.get(0)?, signal))
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
}

#[tauri::command]
pub(crate) async fn recommendation_excluded(
    catalogue: tauri::State<'_, Catalogue>,
    youtube_id: String,
) -> Result<bool> {
    crate::models::validate_youtube_id(&youtube_id)?;
    catalogue
        .run(move |cat| {
            cat.connect()?
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM recommendation_exclusions WHERE youtube_id=?1)",
                    [&youtube_id],
                    |row| row.get(0),
                )
                .map_err(err)
        })
        .await
}

#[tauri::command]
pub(crate) async fn recommendation_set_excluded(
    catalogue: tauri::State<'_, Catalogue>,
    youtube_id: String,
    excluded: bool,
) -> Result<()> {
    crate::models::validate_youtube_id(&youtube_id)?;
    catalogue
        .run(move |cat| set_excluded(&cat, &youtube_id, excluded))
        .await
}

fn set_excluded(cat: &Catalogue, id: &str, excluded: bool) -> Result<()> {
    let mut db = cat.connect()?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    if excluded
        && tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM tracks WHERE youtube_id=?1 AND in_library=1)",
                [id],
                |row| row.get::<_, bool>(0),
            )
            .map_err(err)?
    {
        return Err(
            "Remove this track from Collections before excluding it from recommendations.".into(),
        );
    }
    crate::history::begin(
        &tx,
        if excluded {
            "Exclude track from recommendations"
        } else {
            "Allow track in recommendations"
        },
    )?;
    if excluded {
        tx.execute(
            "INSERT OR IGNORE INTO recommendation_exclusions VALUES(?1,?2)",
            params![id, now()],
        )
        .map_err(err)?;
    } else {
        tx.execute(
            "DELETE FROM recommendation_exclusions WHERE youtube_id=?1",
            [id],
        )
        .map_err(err)?;
    }
    crate::history::finish(&tx)?;
    tx.commit().map_err(err)
}

fn score(a: &[Section], b: &[Section]) -> f32 {
    let mut best_a = vec![f32::NEG_INFINITY; a.len()];
    let mut best_b = vec![f32::NEG_INFINITY; b.len()];
    for (i, left) in a.iter().enumerate() {
        for (j, right) in b.iter().enumerate() {
            let value = left
                .vector
                .iter()
                .zip(&right.vector)
                .map(|(a, b)| a * b)
                .sum::<f32>();
            best_a[i] = best_a[i].max(value);
            best_b[j] = best_b[j].max(value);
        }
    }
    fn weighted(sections: &[Section], best: Vec<f32>) -> f32 {
        let total = sections.iter().map(Section::samples).sum::<u64>() as f32;
        sections
            .iter()
            .zip(best)
            .map(|(section, value)| section.samples() as f32 * value / total)
            .sum()
    }
    (weighted(a, best_a) + weighted(b, best_b)) / 2.
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_features::{Precision, SECTION_WIDTH, encode_sections};
    fn section(value: f32, duration: u64) -> Section {
        let mut vector = vec![0.; SECTION_WIDTH];
        vector[0] = value;
        Section {
            spans: vec![(0, duration)],
            vector,
        }
    }
    #[test]
    fn ranks_with_duration_weighted_symmetric_direction() {
        let a = [section(1., 80), section(-1., 20)];
        let b = [section(1., 100)];
        assert!((score(&a, &b) - 0.8).abs() < 1e-6);
        assert_eq!(score(&a, &b), score(&b, &a));
    }
    #[test]
    fn queue_filters_by_minimum_embedding_similarity() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        let seed = "seed0000000";
        let close = "close000000";
        let distant = "far00000000";
        for (id, value) in [(seed, 1.), (close, 1.), (distant, -1.)] {
            materialize(&db, id, 5., 2, value, PROFILE, None);
        }
        let mut settings = Settings {
            offline_enabled: true,
            ..Settings::default()
        };
        settings.write(&db).unwrap();
        let with_minimum = rank(&cat, seed, vec![], true).unwrap();
        assert_eq!(
            with_minimum
                .tracks
                .iter()
                .map(|track| track.id.as_str())
                .collect::<Vec<_>>(),
            [close]
        );
        settings.minimum_similarity = 0.0;
        settings.write(&db).unwrap();
        assert_eq!(rank(&cat, seed, vec![], true).unwrap().tracks.len(), 2);
    }
    pub(super) fn materialize(
        db: &rusqlite::Connection,
        id: &str,
        arousal: f64,
        class: u8,
        value: f32,
        profile: &str,
        expires: Option<i64>,
    ) {
        let track=serde_json::json!({"id":id,"youtubeId":id,"title":id,"duration":30,"source":"youtube","inLibrary":true}).to_string();
        db.execute("INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library) VALUES(?1,?2,?1,'','',30,1)",params![id,track]).unwrap();
        let vectors = encode_sections(&[section(value, 100)], Precision::F32).unwrap();
        db.execute(
            "INSERT INTO feature_payloads VALUES(?1,?2,?3,?4,'{}',X'',?5)",
            params![id, profile, arousal, class, vectors],
        )
        .unwrap();
        db.execute(
            "INSERT INTO feature_links VALUES(?1,?2,?1,?3)",
            params![id, profile, expires],
        )
        .unwrap();
    }
    #[test]
    fn removes_collection_candidates_immediately_and_cleans_up_legacy_removals() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let mut db = cat.connect().unwrap();
        Settings {
            offline_enabled: true,
            ..Settings::default()
        }
        .write(&db)
        .unwrap();
        let seed = "seed0000000";
        let removed = "song0000000";
        let legacy = "song0000001";
        for id in [seed, removed, legacy] {
            materialize(&db, id, 5., 2, 1., PROFILE, None);
        }
        assert_eq!(rank(&cat, seed, vec![], true).unwrap().tracks.len(), 2);
        let track = cat.get(removed).unwrap().unwrap();
        cat.track_batch(vec![track], "remove", None).unwrap();
        assert_eq!(rank(&cat, seed, vec![], true).unwrap().tracks.len(), 1);
        assert_eq!(
            rank(&cat, removed, vec![], true).unwrap().reason,
            Some("seedUnavailable")
        );

        db.execute_batch("DROP TRIGGER feature_collection_remove")
            .unwrap();
        db.execute(
            "UPDATE tracks SET in_library=0,removed=1 WHERE youtube_id=?1",
            [legacy],
        )
        .unwrap();
        assert!(rank(&cat, seed, vec![], true).unwrap().tracks.is_empty());
        crate::audio_features::install(&mut db).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM feature_links", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn restored_suggestions_keep_their_order_and_follow_current_eligibility() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        let timestamp = 100;
        let ids = [
            "second00000",
            "expired0000",
            "hidden00000",
            "changed0000",
            "first000000",
        ];
        for id in ids {
            materialize(&db, id, 5., 2, 1., PROFILE, None);
        }
        db.execute(
            "UPDATE feature_links SET expires=?1 WHERE youtube_id='expired0000'",
            [timestamp],
        )
        .unwrap();
        db.execute(
            "UPDATE tracks SET in_library=0 WHERE youtube_id='hidden00000'",
            [],
        )
        .unwrap();
        set_excluded(&cat, "hidden00000", true).unwrap();
        db.execute(
            "INSERT INTO assets VALUES('changed0000','{\"sha256\":\"replacement\"}',0,0)",
            [],
        )
        .unwrap();

        let ids = ids.map(str::to_owned);
        assert_eq!(
            filter_candidates(&db, &ids, timestamp).unwrap(),
            ["second00000", "first000000"]
        );
    }

    #[test]
    fn verified_history_personalizes_new_batches() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        let settings = Settings {
            offline_enabled: true,
            ..Default::default()
        };
        settings.write(&db).unwrap();
        let seed = "seed0000000";
        let first = "aaaa0000000";
        let favorite = "bbbb0000000";
        for id in [seed, first, favorite] {
            materialize(&db, id, 5., 2, 1., PROFILE, None);
        }
        db.execute(
            "UPDATE tracks SET favorite=1 WHERE youtube_id=?1",
            [favorite],
        )
        .unwrap();
        crate::event_log::EventLog::new(root.path()).unwrap();
        let events = rusqlite::Connection::open(root.path().join("data/events.db")).unwrap();
        let ids = |tracks: LocalResponse| {
            tracks
                .tracks
                .into_iter()
                .map(|t| t.youtube_id.unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(rank(&cat, seed, vec![], true).unwrap()),
            [first, favorite]
        );
        events
            .execute("UPDATE aggregation_state SET verified_at=?1", [now()])
            .unwrap();
        assert_eq!(
            ids(rank_batch(&cat, seed, vec![], true, "stable").unwrap()),
            [favorite, first]
        );
        assert_eq!(
            ids(rank_batch(&cat, seed, vec![], true, "stable").unwrap()),
            [favorite, first]
        );
        assert_eq!(
            ids(rank(&cat, seed, vec![favorite.into()], true).unwrap()),
            [first]
        );
        db.execute(
            "UPDATE tracks SET in_library=0 WHERE youtube_id=?1",
            [first],
        )
        .unwrap();
        set_excluded(&cat, first, true).unwrap();
        assert_eq!(ids(rank(&cat, seed, vec![], true).unwrap()), [favorite]);
        set_excluded(&cat, first, false).unwrap();
        assert_eq!(
            ids(rank_batch(&cat, seed, vec![], true, "stable").unwrap()),
            [favorite, first]
        );
    }

    #[test]
    fn ranking_keeps_a_consistent_view_across_catalogue_edits() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let mut reader = cat.connect().unwrap();
        Settings {
            offline_enabled: true,
            ..Settings::default()
        }
        .write(&reader)
        .unwrap();
        let seed = "seed0000000";
        let candidate = "trck0000000";
        for id in [seed, candidate] {
            materialize(&reader, id, 5., 2, 1., PROFILE, None);
        }
        let snapshot = reader.transaction().unwrap();
        assert!(Settings::read(&snapshot).unwrap().offline_enabled);

        let track = cat.get(candidate).unwrap().unwrap();
        cat.track_batch(vec![track], "remove", None).unwrap();

        let old = rank_snapshot(&cat, &snapshot, seed, vec![], true, "batch").unwrap();
        assert_eq!(old.tracks[0].youtube_id.as_deref(), Some(candidate));
        assert_eq!(
            rank(&cat, seed, vec![], true).unwrap().reason,
            Some("noCandidates")
        );
    }

    #[test]
    fn sqlite_range_limits_distance_before_similarity_and_excludes_stale_inputs() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let mut db = cat.connect().unwrap();
        Settings {
            offline_enabled: true,
            minimum_similarity: 0.0,
            ..Settings::default()
        }
        .write(&db)
        .unwrap();
        let tx = db.transaction().unwrap();
        materialize(&tx, "seed0000000", 5., 2, 1., PROFILE, None);
        for n in 0..500 {
            materialize(&tx, &format!("song{n:07}"), 5.25, 2, 0.2, PROFILE, None);
        }
        materialize(&tx, "near0000000", 4., 2, 1., PROFILE, None);
        materialize(&tx, "noVocal0000", 5., 1, 1., PROFILE, None);
        materialize(&tx, "expired0000", 5., 2, 1., PROFILE, Some(0));
        materialize(&tx, "other000000", 5., 2, 1., "older", None);
        tx.commit().unwrap();
        let result = rank(&cat, "seed0000000", vec![], true).unwrap();
        assert_eq!(result.tracks.len(), 25);
        assert_eq!(result.tracks[0].youtube_id.as_deref(), Some("song0000000"));
        let result = rank(
            &cat,
            "seed0000000",
            vec!["song0000000".into(), "song0000000".into()],
            true,
        )
        .unwrap();
        assert_eq!(result.tracks[0].youtube_id.as_deref(), Some("near0000000"));
        assert_eq!(
            rank(&cat, "seed0000000", vec![], false).unwrap().reason,
            Some("noOfflineAudio")
        );
        assert_eq!(
            rank(&cat, "none0000000", vec![], true).unwrap().reason,
            Some("seedUnavailable")
        );
    }
}
