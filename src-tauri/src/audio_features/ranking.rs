use super::{
    PROFILE, Result,
    codec::{self, Section},
    settings::Settings,
};
use crate::{
    catalogue::Catalogue,
    models::Track,
    persistence::{err, now},
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::collections::HashSet;

const CANDIDATE_LIMIT: usize = 500;
const RESULTS_LIMIT: usize = 25;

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
) -> Result<LocalResponse> {
    crate::models::validate_youtube_id(&seed)?;
    if excluded.len() > 100_000 {
        return Err("Too many queue entries for offline recommendations".into());
    }
    catalogue
        .run(move |cat| rank(&cat, &seed, excluded, online))
        .await
}

fn rank(
    cat: &Catalogue,
    seed: &str,
    mut excluded: Vec<String>,
    online: bool,
) -> Result<LocalResponse> {
    let db = cat.connect()?;
    let config = Settings::read(&db)?;
    if !config.offline_enabled {
        return Ok(LocalResponse::empty("disabled"));
    }
    let timestamp = now();
    let seed_data=db.query_row("SELECT p.arousal,p.vocal_class,p.sections FROM feature_links l JOIN feature_payloads p USING (audio_sha,profile)
      LEFT JOIN assets a ON a.youtube_id=l.youtube_id
      WHERE l.youtube_id=?1 AND l.profile=?2 AND (l.expires IS NULL OR l.expires>?3)
      AND (a.youtube_id IS NULL OR json_extract(a.json,'$.sha256')=l.audio_sha)",
      params![seed,PROFILE,timestamp],|r|Ok((r.get::<_,f64>(0)?,r.get::<_,u8>(1)?,r.get::<_,Vec<u8>>(2)?)))
      .optional().map_err(err)?;
    let Some((arousal, class, seed_blob)) = seed_data else {
        return Ok(LocalResponse::empty("seedUnavailable"));
    };
    let Ok(seed_vectors) = codec::decode(&seed_blob) else {
        return Ok(LocalResponse::empty("seedUnavailable"));
    };
    excluded.push(seed.into());
    let exclusion: HashSet<_> = excluded.into_iter().collect();
    let low = (arousal - config.arousal_below).max(1.0);
    let high = (arousal + config.arousal_above).min(9.0);
    // Read only identifiers and scalar features during the range scan. The audio check
    // filters stale assets before they can displace one of the 500 eligible candidates.
    let mut query=db.prepare("SELECT l.youtube_id,p.audio_sha,abs(p.arousal-?1) distance
      FROM feature_payloads p INDEXED BY feature_candidate_range JOIN feature_links l USING(profile,audio_sha)
      LEFT JOIN assets a ON a.youtube_id=l.youtube_id
      WHERE p.profile=?2 AND p.arousal BETWEEN ?3 AND ?4 AND (?5=0 OR p.vocal_class=?5)
      AND (l.expires IS NULL OR l.expires>?6)
      AND (?7 OR a.youtube_id IS NOT NULL)
      AND (a.youtube_id IS NULL OR json_extract(a.json,'$.sha256')=p.audio_sha)
      ORDER BY distance,l.youtube_id").map_err(err)?;
    let mut vectors = db
        .prepare_cached("SELECT sections FROM feature_payloads WHERE profile=?1 AND audio_sha=?2")
        .map_err(err)?;
    let mut rows = query
        .query(params![
            arousal, PROFILE, low, high, class, timestamp, online
        ])
        .map_err(err)?;
    let mut ranked = Vec::new();
    while let Some(row) = rows.next().map_err(err)? {
        let id: String = row.get(0).map_err(err)?;
        if exclusion.contains(&id) || (!online && cat.storage().available_on(&db, &id)?.is_none()) {
            continue;
        }
        let sha: String = row.get(1).map_err(err)?;
        let distance: f64 = row.get(2).map_err(err)?;
        let blob = vectors
            .query_row(params![PROFILE, sha], |r| r.get::<_, Vec<u8>>(0))
            .map_err(err)?;
        if let Ok(sections) = codec::decode(&blob) {
            ranked.push((score(&seed_vectors, &sections), distance, id));
            if ranked.len() == CANDIDATE_LIMIT {
                break;
            }
        }
    }
    drop(rows);
    ranked.sort_unstable_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    let mut tracks = Vec::new();
    for (_, _, id) in ranked.into_iter().take(RESULTS_LIMIT) {
        if let Some(track) = cat.get_on(&db, &id)? {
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
    use crate::audio_features::SECTION_WIDTH;
    use codec::Precision;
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
    fn materialize(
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
        let vectors = codec::encode(&[section(value, 100)], Precision::F32).unwrap();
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
        let before = rank(&cat, seed, vec![], true).unwrap();
        assert_eq!(before.tracks[0].youtube_id.as_deref(), Some(legacy));
        crate::audio_features::store::install(&mut db).unwrap();
        assert!(rank(&cat, seed, vec![], true).unwrap().tracks.is_empty());
    }

    #[test]
    fn sqlite_range_limits_distance_before_similarity_and_excludes_stale_inputs() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        let mut db = cat.connect().unwrap();
        let mut settings = Settings::default();
        settings.offline_enabled = true;
        settings.write(&db).unwrap();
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
