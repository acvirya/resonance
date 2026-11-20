use super::{Artist, ArtistRole, Fields, Proposal, ReleaseType, Source, recording};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    Title,
    AlternativeTitles,
    VersionLabel,
    Artists,
    ArtistGroups,
    Album,
    ReleaseType,
    AlternativeAlbumTitles,
    ReleaseYear,
    IsCover,
    IsInstrumental,
}

impl Field {
    const ALL: [Self; 11] = [
        Self::Title,
        Self::AlternativeTitles,
        Self::VersionLabel,
        Self::Artists,
        Self::ArtistGroups,
        Self::Album,
        Self::ReleaseType,
        Self::AlternativeAlbumTitles,
        Self::ReleaseYear,
        Self::IsCover,
        Self::IsInstrumental,
    ];

    fn key(self) -> String {
        serde_json::to_value(self)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn is_list(self) -> bool {
        matches!(
            self,
            Self::AlternativeTitles
                | Self::Artists
                | Self::ArtistGroups
                | Self::AlternativeAlbumTitles
        )
    }

    fn candidate_reviewable(self) -> bool {
        matches!(
            self,
            Self::Title | Self::AlternativeTitles | Self::Artists | Self::ArtistGroups
        )
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Extraction {
    claims: BTreeMap<Field, Vec<Value>>,
    #[serde(default)]
    partial_fields: BTreeSet<Field>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimInput {
    value: Value,
    sources: Vec<u32>,
    #[serde(default)]
    aliases: Vec<AliasInput>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AliasInput {
    value: String,
    sources: Vec<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtistInput {
    name: String,
    role: ArtistRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Verified,
    Tentative,
    Conflicting,
    Missing,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AliasClaim {
    pub value: String,
    pub status: Status,
    pub sources: Vec<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub value: Value,
    pub status: Status,
    pub sources: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opposing_sources: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<AliasClaim>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FieldEvidence {
    pub status: Status,
    pub partial: bool,
    pub claims: Vec<Claim>,
}

pub type Provenance = BTreeMap<Field, FieldEvidence>;

struct Evidence<'a> {
    sources: &'a [Source],
    recording: &'a recording::Assessment,
    target: recording::Target<'a>,
}

fn explicit_claim(source: &Source, value: Value) -> Claim {
    Claim {
        value,
        status: Status::Verified,
        sources: vec![source.id],
        opposing_sources: Vec::new(),
        aliases: Vec::new(),
    }
}

impl Evidence<'_> {
    fn cited(&self, ids: &[u32], supports: impl Fn(&Source) -> bool) -> Option<(Status, Vec<u32>)> {
        let mut exact = Vec::new();
        let mut candidates = Vec::new();
        for source in self
            .sources
            .iter()
            .filter(|source| ids.contains(&source.id) && supports(source))
        {
            let classified = self.recording.sources[&source.id];
            if classified.relation.confirms_recording() {
                exact.push(source.id);
            } else if classified.is_release_candidate() {
                candidates.push(source.id);
            }
        }
        let status = if exact.is_empty() {
            Status::Tentative
        } else {
            Status::Verified
        };
        exact.extend(candidates);
        (!exact.is_empty()).then_some((status, exact))
    }

    fn claim(&self, field: Field, input: ClaimInput) -> Option<Claim> {
        let value = normalize(field, input.value)?;
        let support = self.cited(&input.sources, |source| {
            recording::claim_supported(field, source, &value, self.target)
        });
        let (status, sources) = support.or_else(|| {
            if field != Field::Artists || value["role"] != "vocal" {
                return None;
            }
            let name = value["name"].as_str()?;
            self.cited(&input.sources, |source| {
                recording::mentions_vocal(source, name)
            })
            .map(|(_, sources)| (Status::Tentative, sources))
        })?;
        let mut aliases = Vec::new();
        if field == Field::Artists {
            let name = value["name"].as_str()?;
            for alias in input.aliases.into_iter().take(20) {
                let Some(alias_value) = clean_text(&alias.value, 200) else {
                    continue;
                };
                if recording::words(&alias_value) == recording::words(name) {
                    continue;
                }
                if let Some((status, sources)) = self.cited(&alias.sources, |source| {
                    recording::alias_supported(source, name, &alias_value)
                }) {
                    aliases.push(AliasClaim {
                        value: alias_value,
                        status,
                        sources,
                    });
                }
            }
        }
        Some(Claim {
            value,
            status,
            sources,
            opposing_sources: Vec::new(),
            aliases,
        })
    }

    fn exact(&self) -> impl Iterator<Item = &Source> {
        self.sources.iter().filter(|source| {
            self.recording.sources[&source.id]
                .relation
                .confirms_recording()
        })
    }
}

fn clean_text(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= max).then(|| text.to_owned())
}

fn normalize(field: Field, value: Value) -> Option<Value> {
    match field {
        Field::Artists => {
            let artist: ArtistInput = serde_json::from_value(value).ok()?;
            Some(json!({"name":clean_text(&artist.name, 120)?, "role":artist.role}))
        }
        Field::ReleaseType => serde_json::from_value::<ReleaseType>(value)
            .ok()
            .map(|kind| json!(kind)),
        Field::ReleaseYear => value
            .as_u64()
            .filter(|year| (1877..=2100).contains(year))
            .map(|year| json!(year)),
        Field::IsCover | Field::IsInstrumental => value.as_bool().map(|flag| json!(flag)),
        _ => {
            clean_text(value.as_str()?, if field.is_list() { 200 } else { 240 }).map(Value::String)
        }
    }
}

fn append_sources(ids: &mut Vec<u32>, more: Vec<u32>) {
    ids.extend(more);
    ids.sort_unstable();
    ids.dedup();
}

fn merge_aliases(aliases: &mut Vec<AliasClaim>, incoming: Vec<AliasClaim>) {
    for alias in incoming {
        if let Some(old) = aliases
            .iter_mut()
            .find(|old| recording::words(&old.value) == recording::words(&alias.value))
        {
            if alias.status == Status::Verified {
                old.status = Status::Verified;
            }
            append_sources(&mut old.sources, alias.sources);
        } else if aliases.len() < 20 {
            aliases.push(alias);
        }
    }
}

fn merge(claims: &mut Vec<Claim>, mut incoming: Claim) {
    let key = |value: &Value| {
        if let Some(text) = value.as_str() {
            return recording::words(text);
        }
        if let Some(name) = value["name"].as_str() {
            return format!("{}:{}", recording::words(name), value["role"]);
        }
        value.to_string()
    };
    if let Some(old) = claims
        .iter_mut()
        .find(|claim| key(&claim.value) == key(&incoming.value))
    {
        if incoming.status == Status::Verified && old.status != Status::Verified {
            old.status = Status::Verified;
            old.value = incoming.value;
        }
        append_sources(&mut old.sources, incoming.sources);
        merge_aliases(&mut old.aliases, incoming.aliases);
    } else {
        let aliases = std::mem::take(&mut incoming.aliases);
        merge_aliases(&mut incoming.aliases, aliases);
        claims.push(incoming);
    }
}

fn single_value(field: Field, claims: &mut [Claim]) -> Option<Value> {
    let strongest = if claims.iter().any(|claim| claim.status == Status::Verified) {
        Status::Verified
    } else {
        Status::Tentative
    };
    let mut relevant = claims.iter_mut().filter(|claim| claim.status == strongest);
    let first = relevant.next()?;
    if let Some(second) = relevant.next() {
        first.status = Status::Conflicting;
        second.status = Status::Conflicting;
        for claim in relevant {
            claim.status = Status::Conflicting;
        }
        return None;
    }
    (strongest == Status::Verified || field.candidate_reviewable()).then(|| first.value.clone())
}

fn artists(claims: &mut [Claim], evidence: &Evidence<'_>, instrumental: bool) -> Vec<Artist> {
    let mut result = Vec::<(Status, Artist)>::new();
    for claim in claims {
        let Ok(mut artist) = serde_json::from_value::<Artist>(claim.value.clone()) else {
            continue;
        };
        if artist.role == ArtistRole::Vocal {
            let opposing: Vec<_> = evidence
                .exact()
                .filter(|source| {
                    !claim.sources.contains(&source.id)
                        && recording::contradicts_vocal(source, &artist.name)
                })
                .map(|source| source.id)
                .collect();
            if !opposing.is_empty() || (instrumental && claim.status == Status::Tentative) {
                claim.status = Status::Conflicting;
                claim.opposing_sources = opposing;
                continue;
            }
        }
        // Keep candidate or ambiguous performance roles visible for review without pre-filling them.
        if claim.status == Status::Tentative && artist.role != ArtistRole::Credited {
            continue;
        }
        artist.aliases = claim
            .aliases
            .iter()
            .filter(|alias| alias.status == Status::Verified || claim.status == Status::Tentative)
            .map(|alias| alias.value.clone())
            .collect();
        let same_person = |status: Status, other: &Artist| {
            recording::words(&other.name) == recording::words(&artist.name)
                || (claim.status == Status::Verified
                    && artist
                        .aliases
                        .iter()
                        .any(|alias| recording::words(alias) == recording::words(&other.name)))
                || (status == Status::Verified
                    && other
                        .aliases
                        .iter()
                        .any(|alias| recording::words(alias) == recording::words(&artist.name)))
        };
        let priority = |status, role| {
            (
                status == Status::Verified,
                match role {
                    ArtistRole::Vocal => 2,
                    ArtistRole::Instrumental => 1,
                    ArtistRole::Credited => 0,
                },
            )
        };
        if let Some(old) = result
            .iter_mut()
            .find(|(status, current)| same_person(*status, current))
        {
            let mut incoming = (claim.status, artist);
            if priority(incoming.0, incoming.1.role) > priority(old.0, old.1.role) {
                std::mem::swap(old, &mut incoming);
            }
            if incoming.0 == Status::Verified {
                for alias in incoming.1.aliases {
                    if !old
                        .1
                        .aliases
                        .iter()
                        .any(|saved| recording::words(saved) == recording::words(&alias))
                        && recording::words(&old.1.name) != recording::words(&alias)
                        && old.1.aliases.len() < 20
                    {
                        old.1.aliases.push(alias);
                    }
                }
            }
        } else {
            result.push((claim.status, artist));
        }
    }
    result.into_iter().map(|(_, artist)| artist).collect()
}

pub(super) fn build(
    extraction: Extraction,
    sources: Vec<Source>,
    target: recording::Target<'_>,
    recording: recording::Assessment,
) -> Result<Proposal, serde_json::Error> {
    let evidence = Evidence {
        sources: &sources,
        recording: &recording,
        target,
    };
    let mut claims = BTreeMap::new();
    for (field, inputs) in extraction.claims {
        let entries = claims.entry(field).or_insert_with(Vec::new);
        let max_claims = match field {
            Field::Artists => 60,
            field if field.is_list() => 20,
            _ => 8,
        };
        for input in inputs.into_iter().take(max_claims) {
            if let Ok(input) = serde_json::from_value(input)
                && let Some(claim) = evidence.claim(field, input)
            {
                merge(entries, claim);
            }
        }
    }
    // Direct credits survive an omission by the model. Each value retains its producing source.
    for source in evidence.exact() {
        let artist_claims = claims.entry(Field::Artists).or_default();
        let credits = recording::verified_vocals(source)
            .map(|name| (name, ArtistRole::Vocal))
            .chain(recording::billed_artists(source).map(|name| (name, ArtistRole::Credited)));
        for (name, role) in credits.take(60) {
            if let Some(name) = clean_text(&name, 120) {
                merge(
                    artist_claims,
                    explicit_claim(source, json!({"name": name, "role": role})),
                );
            }
        }
        if let Some(credit) = recording::distributor_credit(source) {
            for (field, value) in [
                (Field::Title, Some(credit.title)),
                (Field::Album, credit.release),
            ] {
                if let Some(value) = value.and_then(|value| clean_text(value, 240)) {
                    merge(
                        claims.entry(field).or_default(),
                        explicit_claim(source, json!(value)),
                    );
                }
            }
            if let Some(year) = credit.release_year {
                merge(
                    claims.entry(Field::ReleaseYear).or_default(),
                    explicit_claim(source, json!(year)),
                );
            }
        }
    }
    // Release type describes the chosen release title, never a neighboring single or compilation.
    let release = single_value(Field::Album, claims.entry(Field::Album).or_default());
    let associated_sources: Vec<_> = claims
        .get(&Field::Album)
        .into_iter()
        .flatten()
        .filter(|claim| claim.status == Status::Verified && Some(&claim.value) == release.as_ref())
        .flat_map(|claim| claim.sources.iter().copied())
        .collect();
    for field in [Field::ReleaseType, Field::AlternativeAlbumTitles] {
        if let Some(entries) = claims.get_mut(&field) {
            for entry in entries {
                if entry.status == Status::Verified
                    && !evidence.exact().any(|source| {
                        associated_sources.contains(&source.id)
                            && entry.sources.contains(&source.id)
                            && (field != Field::ReleaseType
                                || release
                                    .as_ref()
                                    .and_then(Value::as_str)
                                    .is_some_and(|title| {
                                        entry.value.as_str().is_some_and(|kind| {
                                            recording::release_type_for(source, title, kind)
                                        })
                                    }))
                    })
                {
                    entry.status = Status::Tentative;
                }
            }
        }
    }
    let mut instrumental = single_value(
        Field::IsInstrumental,
        claims.entry(Field::IsInstrumental).or_default(),
    );
    let artist_claims = claims.entry(Field::Artists).or_default();
    let mut artists = artists(
        artist_claims,
        &evidence,
        instrumental == Some(Value::Bool(true)),
    );
    let roster_truncated = artists.len() > 30;
    artists.truncate(30);
    if instrumental == Some(Value::Bool(true))
        && artists
            .iter()
            .any(|artist| artist.role == ArtistRole::Vocal)
    {
        for claim in claims.entry(Field::IsInstrumental).or_default() {
            claim.status = Status::Conflicting;
        }
        instrumental = None;
    }
    let roster_partial = roster_truncated
        || evidence
            .exact()
            .any(|source| recording::verified_lead_missing(source, &artists));
    let mut selected = serde_json::to_value(Fields::default())?;
    let mut provenance = Provenance::new();
    let mut references = BTreeMap::new();
    let mut uncertain = Vec::new();
    for field in Field::ALL {
        let mut entries = claims.remove(&field).unwrap_or_default();
        let value = match field {
            Field::Album => release.clone(),
            Field::IsInstrumental => instrumental.clone(),
            Field::Artists => (!artists.is_empty()).then(|| json!(artists)),
            _ if field.is_list() => {
                let values: Vec<_> = entries
                    .iter()
                    .filter(|claim| {
                        claim.status == Status::Verified
                            || (claim.status == Status::Tentative && field.candidate_reviewable())
                    })
                    .map(|claim| &claim.value)
                    .collect();
                (!values.is_empty()).then(|| json!(values))
            }
            _ => single_value(field, &mut entries),
        };
        // Preserve defaults for missing lists and nullables.
        let key = field.key();
        if let Some(value) = value {
            selected[&key] = value;
        }
        let status = if entries
            .iter()
            .any(|claim| claim.status == Status::Conflicting)
        {
            Status::Conflicting
        } else if entries
            .iter()
            .any(|claim| claim.status == Status::Tentative)
            && (field.is_list() || !entries.iter().any(|claim| claim.status == Status::Verified))
        {
            Status::Tentative
        } else if entries.iter().any(|claim| claim.status == Status::Verified) {
            Status::Verified
        } else {
            Status::Missing
        };
        let partial = (field.is_list() && extraction.partial_fields.contains(&field))
            || (field == Field::Artists && roster_partial);
        let ids: BTreeSet<_> = entries
            .iter()
            .flat_map(|claim| claim.sources.iter().chain(&claim.opposing_sources).copied())
            .collect();
        if !ids.is_empty() {
            references.insert(key.clone(), ids.into_iter().collect());
        }
        if partial || matches!(status, Status::Tentative | Status::Conflicting) {
            uncertain.push(key);
        }
        provenance.insert(
            field,
            FieldEvidence {
                status,
                partial,
                claims: entries,
            },
        );
    }
    if provenance[&Field::Title].status == Status::Verified
        && let (Some(title), Some(label)) = (
            selected["title"].as_str(),
            selected["versionLabel"].as_str(),
        )
        && let Some((id, full)) = evidence.exact().find_map(|source| {
            recording::official_version_title(source, title, label).map(|full| (source.id, full))
        })
    {
        for claim in &mut provenance.get_mut(&Field::Title).unwrap().claims {
            if claim.value == title {
                claim.value = json!(full);
                append_sources(&mut claim.sources, vec![id]);
            }
        }
        append_sources(references.entry(Field::Title.key()).or_default(), vec![id]);
        selected["title"] = json!(full);
    }
    Ok(Proposal {
        fields: serde_json::from_value(selected)?,
        uncertain: !recording.matched,
        evidence: references,
        sources,
        uncertain_fields: Some(uncertain),
        recording_validated: true,
        recording: Some(recording),
        provenance: Some(provenance),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: recording::Target<'_> = recording::Target {
        id: "CKCgoEGiUEg",
        title: "NEVER - Neuro x Evil (Official Video)",
        artist: Some("Neuro x Evil"),
    };

    fn source(id: u32, url: &str, title: &str, text: &str) -> Source {
        Source {
            id,
            url: url.into(),
            title: title.into(),
            text: text.into(),
        }
    }

    fn build_from(
        target: recording::Target<'_>,
        sources: Vec<Source>,
        claims: Value,
        partial: Value,
    ) -> Proposal {
        let assessment = recording::assess(&sources, target);
        let extraction =
            serde_json::from_value(json!({"claims": claims, "partialFields": partial})).unwrap();
        build(extraction, sources, target, assessment).unwrap()
    }

    #[test]
    fn retains_feature_billing_and_partial_verified_vocals_without_importing_another_upload() {
        let sources = vec![
            source(
                1,
                "https://youtu.be/CKCgoEGiUEg",
                "NEVER - Neuro x Evil (Official Video)",
                "Recording artist: Neuro-sama feat. Evil Neuro\nLead vocals: Neuro-sama\nVocals: pb, monii\nArtist alias: Neuro-sama (Neuro)\nProducer: Asteroid Music Team",
            ),
            source(
                2,
                "https://youtu.be/nqJH8FmopoA",
                "NEVER (feat. Evil Neuro)",
                "Album: NEVER (feat. Evil Neuro)\nReleased: 2025",
            ),
        ];
        let proposal = build_from(
            TARGET,
            sources,
            json!({
                "artists": [
                    {"value":{"name":"Neuro-sama","role":"vocal"},"sources":[99,1,1],
                        "aliases":[{"value":"Neuro","sources":[1]},{"value":"Queen","sources":[1]}]},
                    {"value":{"name":"neuro sama","role":"vocal"},"sources":[1]},
                    {"value":{"name":"pb","role":"vocal"},"sources":[1]},
                    {"value":{"name":"Asteroid Music Team","role":"credited"},"sources":[1]}
                ],
                "album":[{"value":"NEVER (feat. Evil Neuro)","sources":[2]}],
                "releaseYear":[{"value":2025,"sources":[2]}]
            }),
            json!(["artists"]),
        );
        let fields = proposal.fields;
        let artists = fields.artists.unwrap();
        assert_eq!(
            artists
                .iter()
                .map(|artist| (artist.name.as_str(), artist.role))
                .collect::<Vec<_>>(),
            [
                ("Neuro-sama", ArtistRole::Vocal),
                ("Evil Neuro", ArtistRole::Credited)
            ]
        );
        assert_eq!(artists[0].aliases, ["Neuro"]);
        assert!(fields.album.is_none() && fields.release_year.is_none());
        assert!(!proposal.uncertain);
        assert_eq!(
            proposal.recording.unwrap().sources[&2].relationship,
            recording::Relationship::SameWorkDifferentRecording
        );
        let provenance = proposal.provenance.unwrap();
        let roster = &provenance[&Field::Artists];
        assert!(roster.partial);
        assert_eq!(roster.claims[0].sources, [1]);
        assert_eq!(roster.claims[0].aliases[0].status, Status::Verified);
        assert_eq!(roster.claims[1].status, Status::Tentative);
        assert_eq!(provenance[&Field::ReleaseYear].status, Status::Missing);
    }

    #[test]
    fn avoids_majority_vote_and_keeps_conflict_separate_from_identity() {
        let sources = vec![
            source(
                1,
                "https://youtu.be/CKCgoEGiUEg",
                TARGET.title,
                "Released: 2025\nLead vocals: Aki\nISWC: T-123.456.789-0",
            ),
            source(
                2,
                "https://label.example/never",
                "NEVER",
                "Released: 2024\nBacking vocals: Aki\nhttps://youtu.be/CKCgoEGiUEg",
            ),
            source(
                3,
                "https://artist.example/never",
                "NEVER",
                "Released: 2025\nhttps://youtu.be/CKCgoEGiUEg",
            ),
            source(
                4,
                "https://elsewhere.example/never",
                "NEVER",
                "ISWC: T-555.555.555-0\nReleased: 2020",
            ),
        ];
        let proposal = build_from(
            TARGET,
            sources,
            json!({
                "releaseYear":[{"value":2025,"sources":[1,3]},{"value":2024,"sources":[2]}],
                "artists":[{"value":{"name":"Aki","role":"vocal"},"sources":[1]}]
            }),
            json!(["releaseYear"]),
        );
        assert!(proposal.fields.release_year.is_none());
        assert!(proposal.fields.artists.is_none());
        let recording = proposal.recording.unwrap();
        assert!(recording.matched);
        assert_eq!(
            recording.sources[&4].relationship,
            recording::Relationship::DifferentWork
        );
        let values = proposal.provenance.unwrap();
        assert_eq!(values[&Field::ReleaseYear].status, Status::Conflicting);
        assert!(!values[&Field::ReleaseYear].partial);
        assert_eq!(values[&Field::ReleaseYear].claims[0].sources, [1, 3]);
        assert_eq!(values[&Field::Artists].claims[0].sources, [1]);
        assert_eq!(values[&Field::Artists].claims[0].opposing_sources, [2]);
    }

    #[test]
    fn keeps_official_version_title_and_wont_attach_the_wrong_release_type() {
        let target = recording::Target {
            id: "jXOQijJsgak",
            title: "Kirameki Rider (Midnight ver.)",
            artist: Some("hololive IDOL PROJECT"),
        };
        let sources = vec![source(
            1,
            "https://youtu.be/jXOQijJsgak",
            target.title,
            "Album: Bouquet (Midnight ver.)\nSingle: Other Track\nVersion: Midnight ver.\nReleased: 2021",
        )];
        let proposal = build_from(
            target,
            sources,
            json!({
                "title":[{"value":"Kirameki Rider","sources":[1]}],
                "versionLabel":[{"value":"Midnight ver.","sources":[1]}],
                "album":[{"value":"Bouquet (Midnight ver.)","sources":[1]}],
                "releaseType":[{"value":"single","sources":[1]},{"value":"album","sources":[1]}],
            }),
            json!([]),
        );
        assert_eq!(proposal.fields.title.as_deref(), Some(target.title));
        assert_eq!(
            proposal.fields.version_label.as_deref(),
            Some("Midnight ver.")
        );
        assert!(matches!(
            proposal.fields.release_type,
            Some(ReleaseType::Album)
        ));
        let provenance = proposal.provenance.unwrap();
        assert_eq!(
            provenance[&Field::ReleaseType].claims[0].status,
            Status::Tentative
        );
        assert_eq!(
            provenance[&Field::ReleaseType].claims[1].status,
            Status::Verified
        );
    }

    #[test]
    fn keeps_unlinked_release_facts_tentative_and_rejects_bad_claim_shape() {
        let target = recording::Target {
            id: "abcdefghijk",
            title: "Northern Lights",
            artist: Some("Aurora Unit"),
        };
        let sources = vec![source(
            1,
            "https://label.example/music/northern-lights",
            "Northern Lights",
            "Recording artist: Aurora Unit\nSingle: Northern Lights\nReleased: 2024",
        )];
        let proposal = build_from(
            target,
            sources,
            json!({
                "artists":[{"value":{"name":"Aurora Unit","role":"credited"},"sources":[1]}],
                "album":[{"value":"Northern Lights","sources":[1]}],
                "releaseYear":[{"value":2024,"sources":[1]}]
            }),
            json!([]),
        );
        assert!(proposal.uncertain);
        assert!(proposal.fields.album.is_none());
        assert!(proposal.fields.release_year.is_none());
        assert_eq!(proposal.fields.artists.unwrap()[0].name, "Aurora Unit");
        assert_eq!(
            proposal.provenance.unwrap()[&Field::Album].status,
            Status::Tentative
        );
        assert!(
            serde_json::from_value::<Extraction>(
                json!({"claims":{"madeUp":[]}, "partialFields":[]})
            )
            .is_err()
        );
        assert!(normalize(Field::IsCover, json!("true")).is_none());
        assert!(normalize(Field::Artists, json!({"name":"Artist","role":"producer"})).is_none());
    }

    #[test]
    fn recovers_distributor_billing_and_direct_vocal_credits_omitted_by_the_model() {
        let target = recording::Target {
            title: "Track (feat. A)",
            ..TARGET
        };
        let proposal = build_from(
            target,
            vec![
                source(
                    1,
                    "https://youtu.be/CKCgoEGiUEg",
                    "Track (feat. A)",
                    "Provided to YouTube by Label\n\nTrack (feat. A) · Artist Name (Group) · A\n\nRelease Name\n\nReleased on: 2025-01-01\n\nAuto-generated by YouTube.",
                ),
                source(
                    2,
                    "https://label.example/music/track",
                    "Track (feat. A)",
                    "[Music video](https://youtu.be/CKCgoEGiUEg)\n演唱 A\nPiano: Instrumentalist",
                ),
            ],
            json!({}),
            json!([]),
        );
        assert_eq!(proposal.fields.album.as_deref(), Some("Release Name"));
        assert_eq!(proposal.fields.release_year, Some(2025));
        assert!(proposal.fields.release_type.is_none());
        let artists = proposal.fields.artists.unwrap();
        assert_eq!(artists.len(), 2);
        assert!(
            artists
                .iter()
                .any(|artist| artist.name == "A" && artist.role == ArtistRole::Vocal)
        );
        assert!(
            artists
                .iter()
                .any(|artist| artist.name == "Artist Name (Group)"
                    && artist.role == ArtistRole::Credited)
        );
    }

    #[test]
    fn recovers_only_the_explicit_roster_inside_group_billing() {
        let proposal = build_from(
            TARGET,
            vec![source(
                1,
                "https://youtu.be/CKCgoEGiUEg",
                "Track",
                "歌：Unit(歌唱メンバー : A、B、C)\n作詞 : Writer\nメンバー：A、D、E",
            )],
            json!({}),
            json!(["artists"]),
        );
        let artists = proposal.fields.artists.unwrap();
        assert_eq!(
            artists
                .iter()
                .map(|artist| (artist.name.as_str(), artist.role))
                .collect::<Vec<_>>(),
            [
                ("A", ArtistRole::Vocal),
                ("B", ArtistRole::Vocal),
                ("C", ArtistRole::Vocal)
            ]
        );
        assert!(proposal.provenance.unwrap()[&Field::Artists].partial);
    }
}
