//! Home mixes use the same candidate eligibility and section distance as Up Next.
use super::{
    AudioProfile, CANDIDATE_LIMIT, CandidatePool, Catalogue, PROFILE, RESULTS_LIMIT, Result,
    Settings, Track, err, filter_candidates, load_anchor, now, personalization, read_signals,
    similarity, tag_weight_tenths,
};
use crate::{
    audio_features::{TAG_VERSION, Tier, TrackTags},
    event_log::home as history,
};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

// Pilot values. All similarity thresholds use the normalized [0, 1] scale.
const GROUP_SIMILARITY: f64 = 0.90;
const REDUNDANT_GROUP: f64 = 0.94;
const DISCOVERY_BAND: f64 = 0.015;
const REDISCOVER_MS: i64 = 30 * 86_400_000;
const MAX_ANCHORS: i64 = 24;
const MAX_MIXES: usize = 3;
const MAX_ANCHORS_PER_MIX: usize = 3;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Mix {
    id: String,
    theme: Option<String>,
    anchors: Vec<Track>,
    tracks: Vec<Track>,
}

#[tauri::command]
pub(crate) async fn home_mixes(
    catalogue: tauri::State<'_, Catalogue>,
    online: bool,
) -> Result<Vec<Mix>> {
    catalogue.run(move |cat| mixes(&cat, online, now())).await
}

#[tauri::command]
pub(crate) async fn home_mix_tracks(
    catalogue: tauri::State<'_, Catalogue>,
    ids: Vec<String>,
    online: bool,
) -> Result<Vec<Track>> {
    if ids.len() > RESULTS_LIMIT {
        return Err("Too many tracks for a Home mix".into());
    }
    for id in &ids {
        crate::models::validate_youtube_id(id)?;
    }
    catalogue
        .run(move |cat| playable_mix_tracks(&cat, &ids, online, now()))
        .await
}

fn playable_mix_tracks(
    cat: &Catalogue,
    ids: &[String],
    online: bool,
    timestamp: i64,
) -> Result<Vec<Track>> {
    let mut db = cat.connect()?;
    let snapshot = db.transaction().map_err(err)?;
    if !Settings::read(&snapshot)?.offline_enabled {
        return Ok(Vec::new());
    }
    let eligible = filter_candidates(&snapshot, ids, timestamp)?;
    let mut tracks = Vec::new();
    for id in eligible {
        if let Some(track) = cat.get_on(&snapshot, &id)?
            && (online || track.file_path.is_some())
        {
            tracks.push(track);
        }
    }
    Ok(tracks)
}

struct Anchor {
    audio: AudioProfile,
    weight: f64,
    days: i64,
}

fn fits(seed: &AudioProfile, candidate: &AudioProfile, config: &Settings) -> bool {
    let delta = candidate.arousal - seed.arousal;
    (-config.arousal_below..=config.arousal_above).contains(&delta)
        && (seed.class == 0 || seed.class == candidate.class)
}

fn groups<'a>(anchors: &'a [Anchor], config: &Settings) -> Vec<Vec<&'a Anchor>> {
    let mut groups: Vec<Vec<&Anchor>> = Vec::new();
    for anchor in anchors {
        let mut best = None;
        let mut redundant = false;
        for (index, group) in groups.iter().enumerate() {
            let mut compatible = group.len() < MAX_ANCHORS_PER_MIX;
            let mut sum = 0.0;
            for member in group {
                let score = similarity(&anchor.audio, &member.audio);
                redundant |= score >= REDUNDANT_GROUP.max(config.minimum_similarity);
                compatible &= score >= GROUP_SIMILARITY.max(config.minimum_similarity)
                    && fits(&anchor.audio, &member.audio, config)
                    && fits(&member.audio, &anchor.audio, config);
                sum += score;
            }
            let average = sum / group.len() as f64;
            if compatible && best.is_none_or(|(_, previous)| average > previous) {
                best = Some((index, average));
            }
        }
        if let Some((index, _)) = best {
            groups[index].push(anchor);
        } else if !redundant {
            groups.push(vec![anchor]);
        }
    }
    groups.retain(|group| group.len() > 1 || group[0].days >= 2);
    let weight = |group: &[&Anchor]| group.iter().map(|anchor| anchor.weight).sum::<f64>();
    groups.sort_by(|a, b| weight(b).total_cmp(&weight(a)));
    groups.truncate(MAX_MIXES);
    groups
}

fn load_tags<'a>(
    db: &Connection,
    shas: impl Iterator<Item = &'a str>,
) -> Result<HashMap<String, TrackTags>> {
    let ids = serde_json::to_string(&shas.collect::<Vec<_>>()).map_err(err)?;
    let mut statement = db
        .prepare_cached(
            "SELECT f.audio_sha,f.tags FROM json_each(?1) i
        JOIN feature_tags f ON f.audio_sha=i.value AND f.profile=?2 AND f.version=?3",
        )
        .map_err(err)?;
    let rows = statement
        .query_map(params![ids, PROFILE, TAG_VERSION], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(err)?;
    let mut tags = HashMap::new();
    for row in rows {
        let (sha, json) = row.map_err(err)?;
        if let Ok(parsed) = serde_json::from_str(&json) {
            tags.insert(sha, parsed);
        }
    }
    Ok(tags)
}

#[derive(Eq, Hash, PartialEq)]
struct ThemeLabel {
    name: String,
    mood: bool,
}

#[derive(Default)]
struct ThemeVote {
    weight: f64,
    anchors: usize,
    has_primary: bool,
}

fn theme(group: &[&Anchor], tags: &HashMap<String, TrackTags>) -> Vec<(ThemeLabel, f64)> {
    let mut votes = HashMap::<ThemeLabel, ThemeVote>::new();
    for anchor in group {
        if let Some(tags) = tags.get(&anchor.audio.sha) {
            for (mood, tags) in [(true, &tags.moods), (false, &tags.genres)] {
                for tag in tags {
                    let vote = votes
                        .entry(ThemeLabel {
                            name: tag.label.clone(),
                            mood,
                        })
                        .or_default();
                    vote.weight += anchor.weight * f64::from(tag_weight_tenths(&tag.tier)) / 10.0;
                    vote.anchors += 1;
                    vote.has_primary |= tag.tier == Tier::Primary;
                }
            }
        }
    }
    let mut labels = votes
        .into_iter()
        .filter(|(_, vote)| vote.has_primary || vote.anchors >= 2)
        .map(|(label, vote)| (label, vote.weight))
        .collect::<Vec<_>>();
    labels.sort_by(|(a, aw), (b, bw)| {
        a.mood
            .cmp(&b.mood)
            .reverse()
            .then(bw.total_cmp(aw))
            .then(a.name.cmp(&b.name))
    });
    if labels
        .get(1)
        .is_some_and(|(label, weight)| label.mood && labels[0].1 == *weight)
    {
        labels.retain(|(label, _)| !label.mood);
    }
    let mut counts = [0; 2];
    labels.retain(|(label, _)| {
        let count = &mut counts[usize::from(label.mood)];
        *count += 1;
        *count <= if label.mood { 1 } else { 2 }
    });
    labels
}

fn support(label: &ThemeLabel, tags: Option<&TrackTags>) -> u8 {
    tags.and_then(|tags| {
        let tags = if label.mood {
            &tags.moods
        } else {
            &tags.genres
        };
        tags.iter().find(|tag| tag.label == label.name)
    })
    .map_or(0, |tag| tag_weight_tenths(&tag.tier))
}

struct MixCandidate {
    id: String,
    sha: String,
    embedding: f64,
    base: f64,
    score: f64,
    rediscovery: bool,
}

fn mix_embedding(group: &[&Anchor], candidate: &AudioProfile, config: &Settings) -> Option<f64> {
    let mut strongest: f64 = 0.0;
    let mut sum = 0.0;
    let mut total = 0.0;
    for anchor in group {
        let score = similarity(&anchor.audio, candidate);
        if fits(&anchor.audio, candidate, config) {
            strongest = strongest.max(score);
        }
        sum += score * anchor.weight;
        total += anchor.weight;
    }
    (strongest >= config.minimum_similarity).then_some(0.65 * strongest + 0.35 * sum / total)
}

fn shortlist(pool: &CandidatePool<'_>, group: &[&Anchor]) -> Result<Vec<MixCandidate>> {
    let exclude = group.iter().map(|anchor| anchor.audio.id.clone()).collect();
    let anchor_audio: HashSet<_> = group
        .iter()
        .map(|anchor| anchor.audio.sha.as_str())
        .collect();
    let mut seen = HashSet::new();
    let mut ranked = Vec::new();
    let quota = CANDIDATE_LIMIT / group.len();
    for (index, anchor) in group.iter().enumerate() {
        let limit = quota + usize::from(index < CANDIDATE_LIMIT % group.len());
        pool.nearby(&anchor.audio, &exclude, limit, |candidate| {
            if anchor_audio.contains(candidate.sha.as_str()) || !seen.insert(candidate.sha.clone())
            {
                return false;
            }
            if let Some(embedding) = mix_embedding(group, &candidate, pool.config) {
                ranked.push(MixCandidate {
                    id: candidate.id,
                    sha: candidate.sha,
                    embedding,
                    base: embedding,
                    score: embedding,
                    rediscovery: false,
                });
            }
            true
        })?;
    }
    Ok(ranked)
}

fn rank_group(
    ranked: &mut [MixCandidate],
    labels: &[(ThemeLabel, f64)],
    tags: &HashMap<String, TrackTags>,
    signals: &HashMap<String, personalization::Signals>,
    timestamp: i64,
    batch: &str,
) {
    let label_weight = labels.iter().map(|(_, weight)| weight).sum::<f64>();
    let best = ranked.iter().map(|item| item.embedding).fold(0.0, f64::max);
    for item in ranked.iter_mut() {
        let mut adjustment = 0.0;
        let mut variation = 0.0;
        if let Some(signal) = signals.get(&item.id) {
            adjustment = signal.adjustment(timestamp, item.embedding, best);
            variation = personalization::jitter(batch, &item.id);
            item.rediscovery = signal.is_rediscovery(timestamp, REDISCOVER_MS);
        }
        let tag_bonus = if label_weight == 0.0 {
            0.0
        } else {
            let fit = labels
                .iter()
                .map(|(label, weight)| {
                    weight * f64::from(support(label, tags.get(&item.sha))) / 10.0
                })
                .sum::<f64>();
            0.04 * fit / label_weight
        };
        item.base *= 1.0 + adjustment + tag_bonus;
        item.score = item.base + variation;
    }
    ranked.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.base.total_cmp(&a.base))
            .then(a.id.cmp(&b.id))
    });
}

fn choose(mut ranked: Vec<MixCandidate>) -> Vec<MixCandidate> {
    let mut selected = Vec::new();
    while !ranked.is_empty() && selected.len() < RESULTS_LIMIT {
        let leader = &ranked[0];
        let index = ranked
            .iter()
            .position(|item| {
                item.rediscovery
                    && (leader.embedding - item.embedding).abs() <= DISCOVERY_BAND
                    && (leader.base - item.base).abs() <= DISCOVERY_BAND
            })
            .unwrap_or(0);
        selected.push(ranked.remove(index));
    }
    selected
}

fn load_anchors(db: &Connection, timestamp: i64, days: u64) -> Result<Vec<Anchor>> {
    let mut anchors = Vec::new();
    for listened in history::anchors(db, timestamp, days, PROFILE, MAX_ANCHORS)? {
        if let Some(audio) = load_anchor(db, &listened.id, timestamp)? {
            anchors.push(Anchor {
                audio,
                weight: listened.weight,
                days: listened.days,
            });
        }
    }
    Ok(anchors)
}

fn mixes(cat: &Catalogue, online: bool, timestamp: i64) -> Result<Vec<Mix>> {
    let mut db = cat.connect()?;
    if !crate::event_log::attach_projection(&db, cat.root())? {
        return Ok(Vec::new());
    }
    let snapshot = db.transaction().map_err(err)?;
    let config = Settings::read(&snapshot)?;
    if !config.offline_enabled || !crate::event_log::projection_verified(&snapshot)? {
        return Ok(Vec::new());
    }
    let recent = load_anchors(&snapshot, timestamp, 7)?;
    let mut selected = groups(&recent, &config);
    let extended;
    if selected.len() < 2 {
        extended = load_anchors(&snapshot, timestamp, 30)?;
        let groups = groups(&extended, &config);
        if groups.len() >= selected.len() {
            selected = groups;
        }
    }
    let anchor_tags = load_tags(
        &snapshot,
        selected
            .iter()
            .flatten()
            .map(|anchor| anchor.audio.sha.as_str()),
    )?;
    let pool = CandidatePool {
        cat,
        db: &snapshot,
        config: &config,
        timestamp,
        online,
    };
    let today = crate::event_log::home::day_key(timestamp);
    let mut results = Vec::new();
    let mut best_group = HashMap::<String, (usize, f64)>::new();
    for (index, group) in selected.iter().enumerate() {
        let mut ids = group
            .iter()
            .map(|anchor| anchor.audio.id.as_str())
            .collect::<Vec<_>>();
        ids.sort_unstable();
        let id = ids.join(",");
        let labels = theme(group, &anchor_tags);
        let ranked = shortlist(&pool, group)?;
        for candidate in &ranked {
            let best = best_group
                .entry(candidate.sha.clone())
                .or_insert((index, candidate.embedding));
            if candidate.embedding > best.1 {
                *best = (index, candidate.embedding);
            }
        }
        results.push((id, labels, ranked));
    }
    let ids = results
        .iter()
        .flat_map(|(_, _, candidates)| candidates.iter().map(|candidate| candidate.id.as_str()))
        .collect::<HashSet<_>>();
    let signals = read_signals(&snapshot, &ids.into_iter().collect::<Vec<_>>(), timestamp)?;
    let shas = results
        .iter()
        .filter(|(_, labels, _)| !labels.is_empty())
        .flat_map(|(_, _, candidates)| candidates.iter().map(|candidate| candidate.sha.as_str()))
        .collect::<HashSet<_>>();
    let tags = load_tags(&snapshot, shas.into_iter())?;
    let mut output = Vec::new();
    let mut unthemed = 0;
    for (index, (id, labels, mut ranked)) in results.into_iter().enumerate() {
        rank_group(
            &mut ranked,
            &labels,
            &tags,
            &signals,
            timestamp,
            &format!("{today}:{id}"),
        );
        ranked.retain(|candidate| best_group[&candidate.sha].0 == index);
        let chosen = choose(ranked);
        if chosen.is_empty() {
            continue;
        }
        let supported = labels
            .into_iter()
            .filter_map(|(label, _)| {
                let sum = chosen
                    .iter()
                    .map(|item| usize::from(support(&label, tags.get(&item.sha))))
                    .sum::<usize>();
                (sum * 3 >= chosen.len() * 20).then_some(label.name)
            })
            .collect::<Vec<_>>();
        let theme = if supported.is_empty() {
            unthemed += 1;
            if unthemed > 2 {
                continue;
            }
            None
        } else {
            Some(format!("{} Mix", supported.join(" ")))
        };
        let mut tracks = Vec::new();
        for candidate in chosen {
            if let Some(track) = cat.get_on(&snapshot, &candidate.id)? {
                tracks.push(track);
            }
        }
        let anchors = selected[index]
            .iter()
            .map(|anchor| cat.get_on(&snapshot, &anchor.audio.id))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect();
        output.push(Mix {
            id,
            theme,
            anchors,
            tracks,
        });
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{audio_features::Tag, event_log::EventLog, recommendation::tests::materialize};

    #[test]
    fn selects_distinct_anchor_audio_and_counts_explicit_choices_before_limiting() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        EventLog::new(root.path()).unwrap();
        let mut db = cat.connect().unwrap();
        let events = Connection::open(root.path().join("data/events.db")).unwrap();
        let timestamp = now();
        let day = history::day_key(timestamp).to_string();
        let source = "aaaa0000000";
        let alias = "bbbb0000000";
        let chosen = "cccc0000000";
        for id in [source, alias, chosen] {
            materialize(&db, id, 5., 2, 1., PROFILE, None);
            events
                .execute(
                    "INSERT INTO track_stats_daily VALUES (?1,?2,1,30000,0,0,0,0,1,?3)",
                    params![day, id, timestamp],
                )
                .unwrap();
        }
        db.execute(
            "UPDATE feature_links SET audio_sha=?1 WHERE youtube_id=?2",
            params![source, alias],
        )
        .unwrap();
        events
            .execute(
                "INSERT INTO actions VALUES('play','Play track','user',?1,1,1)",
                [timestamp],
            )
            .unwrap();
        events.execute(
            "INSERT INTO events(sequence,event_id,action_id,event_type,origin,occurred_at,payload)
             VALUES(1,'start','play','playback_start','user',?1,json_object('trigger','direct_play','youtubeId',?2))",
            params![timestamp, chosen],
        ).unwrap();
        events.execute(
            "INSERT INTO playback_session_state
             (session_id,youtube_id,queue_id,entry_id,start_at,start_seq,report_day,duration_ms,ended,played_ms)
             VALUES('session',?1,'queue','entry',?2,1,?3,120000,'completed',30000)",
            params![chosen, timestamp, day],
        ).unwrap();
        assert!(crate::event_log::attach_projection(&db, cat.root()).unwrap());
        let snapshot = db.transaction().unwrap();
        let ids = history::anchors(&snapshot, timestamp, 7, PROFILE, 2)
            .unwrap()
            .into_iter()
            .map(|anchor| anchor.id)
            .collect::<Vec<_>>();
        assert_eq!(ids, [chosen, source]);
    }

    #[test]
    fn uses_secondary_theme_supported_by_two_anchors() {
        let anchor = |id: &str| Anchor {
            audio: AudioProfile {
                id: id.into(),
                sha: id.into(),
                arousal: 5.0,
                class: 2,
                sections: Vec::new(),
            },
            weight: 2.0,
            days: 2,
        };
        let secondary = |label: &str| Tag {
            label: label.into(),
            tier: Tier::Secondary,
        };
        let first = anchor("first");
        let second = anchor("second");
        let tags = HashMap::from([
            (
                first.audio.sha.clone(),
                TrackTags {
                    genres: vec![],
                    moods: vec![secondary("Melancholic"), secondary("Dark")],
                },
            ),
            (
                second.audio.sha.clone(),
                TrackTags {
                    genres: vec![],
                    moods: vec![secondary("Melancholic")],
                },
            ),
        ]);
        assert!(theme(&[&first], &tags).is_empty());
        let labels = theme(&[&first, &second], &tags);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].0.name, "Melancholic");
        assert_eq!(labels[0].1, 3.2);
    }

    #[test]
    fn makes_distinct_mixes_and_revalidates_their_tracks_against_live_storage() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        EventLog::new(root.path()).unwrap();
        let db = cat.connect().unwrap();
        let events = Connection::open(root.path().join("data/events.db")).unwrap();
        let timestamp = now();
        let seed = "seed0000000";
        let other = "seed0000001";
        let candidate = "song0000000";
        let distant = "song0000001";
        let duplicate = "song0000002";
        for (id, arousal, class, vector) in [
            (seed, 5., 2, 1.),
            (other, 5., 2, -1.),
            (candidate, 5., 2, 0.99),
            (distant, 5., 2, -0.99),
            (duplicate, 5., 2, 1.),
            ("song0000003", 8., 2, 1.),
            ("song0000004", 5., 1, 1.),
        ] {
            materialize(&db, id, arousal, class, vector, PROFILE, None);
        }
        db.execute(
            "UPDATE feature_links SET audio_sha=?1 WHERE youtube_id=?2",
            params![candidate, duplicate],
        )
        .unwrap();
        for id in [seed, candidate, distant] {
            let tier = if id == candidate {
                "secondary"
            } else {
                "primary"
            };
            db.execute(
                "INSERT INTO feature_tags VALUES(?1,?2,?3,?4)",
                params![
                    id,
                    PROFILE,
                    TAG_VERSION,
                    serde_json::json!({"genres":[{"label":"Pop Rock","tier":tier}],"moods":[]})
                        .to_string(),
                ],
            )
            .unwrap();
        }
        for (id, ages) in [(seed, [0, 1]), (other, [8, 9])] {
            for age in ages {
                let day = history::day_key(timestamp) - chrono::Days::new(age);
                events
                    .execute(
                        "INSERT INTO track_stats_daily VALUES (?1,?2,1,180000,0,0,0,0,1,?3)",
                        params![day.to_string(), id, timestamp - age as i64 * 86_400_000],
                    )
                    .unwrap();
            }
        }
        assert!(mixes(&cat, true, timestamp).unwrap().is_empty());
        Settings {
            offline_enabled: true,
            ..Settings::default()
        }
        .write(&db)
        .unwrap();
        assert!(mixes(&cat, true, timestamp).unwrap().is_empty());
        events
            .execute("UPDATE aggregation_state SET verified_at=?1", [timestamp])
            .unwrap();
        let mixes_online = mixes(&cat, true, timestamp).unwrap();
        assert_eq!(mixes_online.len(), 2);
        assert_eq!(mixes_online[0].theme.as_deref(), Some("Pop Rock Mix"));
        assert_eq!(mixes_online[0].tracks.len(), 1);
        assert_eq!(mixes_online[0].tracks[0].id, candidate);
        assert_eq!(mixes_online[1].tracks[0].id, distant);
        assert_eq!(mixes_online[1].theme, None);
        Settings {
            offline_enabled: true,
            minimum_similarity: 1.0,
            ..Settings::default()
        }
        .write(&db)
        .unwrap();
        assert!(mixes(&cat, true, timestamp).unwrap().is_empty());
        assert!(mixes(&cat, false, timestamp).unwrap().is_empty());
        let ids = vec![distant.to_string(), candidate.to_string()];
        assert_eq!(
            playable_mix_tracks(&cat, &ids, true, timestamp)
                .unwrap()
                .iter()
                .map(|track| track.id.as_str())
                .collect::<Vec<_>>(),
            [distant, candidate]
        );
        assert!(
            playable_mix_tracks(&cat, &ids, false, timestamp)
                .unwrap()
                .is_empty()
        );
        cat.track_batch(vec![cat.get(distant).unwrap().unwrap()], "remove", None)
            .unwrap();
        assert_eq!(
            playable_mix_tracks(&cat, &ids, true, timestamp)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn discovery_requires_both_close_embedding_and_close_unjittered_score() {
        let make = |id: &str, embedding, base, rediscovery| MixCandidate {
            id: id.into(),
            sha: id.into(),
            embedding,
            base,
            score: base,
            rediscovery,
        };
        let ranked = vec![
            make("best", 0.97, 0.98, false),
            make("far audio", 0.93, 0.979, true),
            make("near", 0.96, 0.975, true),
            make("far score", 0.97, 0.95, true),
        ];
        let ids = choose(ranked)
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<_>>();
        assert_eq!(ids, ["near", "best", "far audio", "far score"]);
    }
}
