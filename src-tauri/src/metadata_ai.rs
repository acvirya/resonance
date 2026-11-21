//! AI suggestions are separate from displayed catalogue values until a user approves them.
mod catalogue;
mod commands;
mod credentials;
mod provenance;
mod provider_http;
mod providers;
mod recording;
pub use catalogue::*;
pub use commands::*;

use crate::models::Track;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMetadata {
    source: SourceMetadata,
    manual: ManualFields,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    overrides: MetadataEdits,
    pub ai: Option<AppliedMetadata>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct SourceMetadata {
    title: String,
    artist: Option<String>,
    album: Option<String>,
}

impl SourceMetadata {
    fn from_track(track: &Track, legacy_edited: bool) -> Self {
        Self {
            title: if legacy_edited {
                track.raw_title.as_ref().unwrap_or(&track.title).clone()
            } else {
                track.title.clone()
            },
            artist: if legacy_edited {
                None
            } else {
                track.artist.clone()
            },
            album: if legacy_edited {
                None
            } else {
                track.album.clone()
            },
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct ManualFields {
    title: bool,
    artist: bool,
    album: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedMetadata {
    extraction_id: String,
    pub proposal: Proposal,
}

pub type MetadataEdits = BTreeMap<String, serde_json::Value>;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalizedTitle {
    #[serde(alias = "text_language")]
    pub text_language: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Fields {
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<LocalizedTitle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_description: Option<String>,
    pub alternative_titles: Vec<String>,
    pub version_label: Option<String>,
    pub artists: Option<Vec<Artist>>,
    pub artist_groups: Option<Vec<String>>,
    pub album: Option<String>,
    pub release_type: Option<ReleaseType>,
    pub alternative_album_titles: Vec<String>,
    pub release_year: Option<u16>,
    pub is_cover: Option<bool>,
    pub is_instrumental: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseType {
    Album,
    Single,
    Ep,
    Compilation,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Artist {
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub role: ArtistRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtistRole {
    Vocal,
    Instrumental,
    Credited,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub fields: Fields,
    pub uncertain: bool,
    pub evidence: BTreeMap<String, Vec<u32>>,
    pub sources: Vec<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertain_fields: Option<Vec<String>>,
    #[serde(default)]
    pub recording_validated: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<recording::Assessment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<provenance::Provenance>,
}

fn metadata_for(track: &mut Track, legacy_edited: bool) -> TrackMetadata {
    track.metadata.take().unwrap_or_else(|| TrackMetadata {
        source: SourceMetadata::from_track(track, legacy_edited),
        manual: ManualFields {
            title: legacy_edited,
            artist: legacy_edited,
            album: legacy_edited,
        },
        overrides: MetadataEdits::new(),
        ai: None,
    })
}

fn optional_text(value: Option<String>) -> Option<String> {
    value.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

pub(crate) fn manual_edit(track: &mut Track, requested: Track, legacy_edited: bool) {
    let mut metadata = metadata_for(track, legacy_edited);
    let title = requested.title.trim();
    if !title.is_empty() && track.title != title {
        track.title = title.to_owned();
        metadata.manual.title = true;
    }
    let artist = optional_text(requested.artist);
    if track.artist != artist {
        track.artist = artist;
        metadata.manual.artist = true;
        metadata.overrides.remove("artists");
    }
    let album = optional_text(requested.album);
    if track.album != album {
        track.album = album;
        metadata.manual.album = true;
    }
    if metadata.ai.is_some()
        || metadata.manual.title
        || metadata.manual.artist
        || metadata.manual.album
        || !metadata.overrides.is_empty()
    {
        track.metadata = Some(metadata);
    }
}

fn artist_names(artists: &[Artist]) -> Option<String> {
    optional_text(Some(
        artists
            .iter()
            .map(|artist| artist.name.as_str())
            .collect::<Vec<_>>()
            .join(", "),
    ))
}

fn validate_edits(edits: MetadataEdits) -> Result<MetadataEdits> {
    let mut complete = serde_json::to_value(Fields::default()).map_err(err)?;
    for (key, value) in &edits {
        complete[key] = value.clone();
    }
    let fields: Fields = serde_json::from_value(complete).map_err(err)?;
    let valid_text = |text: &str, limit| !text.trim().is_empty() && text.chars().count() <= limit;
    let valid_list =
        |values: &[String]| values.len() <= 20 && values.iter().all(|value| valid_text(value, 200));
    if [&fields.title, &fields.album, &fields.version_label]
        .into_iter()
        .flatten()
        .any(|value| !valid_text(value, 240))
        || fields.titles.len() > 20
        || fields
            .titles
            .iter()
            .any(|title| !valid_text(&title.name, 240) || !valid_text(&title.text_language, 60))
        || fields
            .context_description
            .as_ref()
            .is_some_and(|text| !valid_text(text, 4000))
        || !valid_list(&fields.alternative_titles)
        || !valid_list(&fields.alternative_album_titles)
        || fields
            .artist_groups
            .as_ref()
            .is_some_and(|groups| !valid_list(groups))
        || fields
            .release_year
            .is_some_and(|year| !(1877..=2100).contains(&year))
        || fields.artists.as_ref().is_some_and(|artists| {
            artists.len() > 30
                || artists
                    .iter()
                    .any(|artist| !valid_text(&artist.name, 120) || !valid_list(&artist.aliases))
        })
    {
        return Err("Periksa panjang teks, jumlah entri, dan tahun rilis metadata".into());
    }
    Ok(edits)
}

fn apply_edits(track: &mut Track, edits: MetadataEdits, edited: bool) -> Result<()> {
    if edits.is_empty() {
        return Ok(());
    }
    let mut edits = validate_edits(edits)?;
    let mut metadata = metadata_for(track, edited);
    if let Some(value) = edits.remove("title") {
        track.title = value.as_str().unwrap_or(&metadata.source.title).to_owned();
        metadata.manual.title = true;
    }
    if let Some(value) = edits.get("artists") {
        let artists: Option<Vec<Artist>> = serde_json::from_value(value.clone()).map_err(err)?;
        track.artist = artists.as_deref().and_then(artist_names);
        metadata.manual.artist = true;
    }
    if let Some(value) = edits.remove("album") {
        track.album = value.as_str().map(str::to_owned);
        metadata.manual.album = true;
    }
    metadata.overrides.extend(edits);
    track.metadata = Some(metadata);
    Ok(())
}

pub(crate) fn refresh_source(track: &mut Track, saved: &mut Track, edited: bool) {
    if saved.metadata.is_none() && !edited {
        return;
    }
    let mut metadata = metadata_for(saved, edited);
    metadata.source = SourceMetadata::from_track(track, false);
    let fields = metadata.ai.as_ref().map(|ai| &ai.proposal.fields);
    if metadata.manual.title || fields.is_some_and(|fields| fields.title.is_some()) {
        track.title.clone_from(&saved.title);
    }
    if metadata.manual.artist || fields.is_some_and(|fields| fields.artists.is_some()) {
        track.artist.clone_from(&saved.artist);
    }
    if metadata.manual.album || fields.is_some_and(|fields| fields.album.is_some()) {
        track.album.clone_from(&saved.album);
    }
    track.metadata = Some(metadata);
}

fn apply_proposal(
    track: &mut Track,
    extraction_id: String,
    mut proposal: Proposal,
    edited: bool,
    replace: bool,
) {
    let mut metadata = metadata_for(track, edited);
    if proposal.video_only {
        let prior = metadata.ai.as_ref().map(|ai| &ai.proposal.fields);
        let has_music_title = track.music_title_available.unwrap_or(track.music_metadata)
            || prior.is_some_and(|fields| fields.title.is_some());
        if (replace || (!metadata.manual.title && !has_music_title))
            && let Some(title) = &proposal.fields.title
        {
            track.title.clone_from(title);
            metadata.manual.title = false;
        } else {
            proposal.fields.title = prior.and_then(|fields| fields.title.clone());
        }
        if (replace
            || (!metadata.manual.artist && track.artist.as_deref().is_none_or(str::is_empty)))
            && let Some(names) = proposal.fields.artists.as_deref().and_then(artist_names)
        {
            track.artist = Some(names);
            metadata.manual.artist = false;
            metadata.overrides.remove("artists");
        } else {
            proposal.fields.artists = prior.and_then(|fields| fields.artists.clone());
        }
        if replace && !proposal.fields.titles.is_empty() {
            metadata.overrides.remove("titles");
            metadata.overrides.remove("alternativeTitles");
        }
        if replace && proposal.fields.context_description.is_some() {
            metadata.overrides.remove("contextDescription");
        }
        // Preserve fields outside the scope of video-only extraction.
        if let Some(prior) = prior {
            let fields = &mut proposal.fields;
            if fields.titles.is_empty() {
                fields.titles = prior.titles.clone();
            }
            if fields.context_description.is_none() {
                fields.context_description = prior.context_description.clone();
            }
            fields
                .alternative_titles
                .clone_from(&prior.alternative_titles);
            fields.version_label.clone_from(&prior.version_label);
            fields.artist_groups.clone_from(&prior.artist_groups);
            fields.album.clone_from(&prior.album);
            fields.release_type = prior.release_type;
            fields
                .alternative_album_titles
                .clone_from(&prior.alternative_album_titles);
            fields.release_year = prior.release_year;
            fields.is_cover = prior.is_cover;
            fields.is_instrumental = prior.is_instrumental;
        }
        metadata.ai = Some(AppliedMetadata {
            extraction_id,
            proposal,
        });
        track.metadata = Some(metadata);
        return;
    }
    if replace {
        metadata.manual = ManualFields::default();
        metadata.overrides.clear();
    }
    if !metadata.manual.title {
        track.title = proposal
            .fields
            .title
            .clone()
            .unwrap_or_else(|| metadata.source.title.clone());
    }
    if !metadata.manual.artist {
        track.artist = match &proposal.fields.artists {
            Some(artists) if !artists.is_empty() => artist_names(artists),
            Some(_) if proposal.fields.is_instrumental != Some(true) => None,
            Some(_) => metadata.source.artist.clone(),
            None => metadata.source.artist.clone(),
        };
    }
    if !metadata.manual.album {
        track.album = proposal
            .fields
            .album
            .clone()
            .or_else(|| metadata.source.album.clone());
    }
    // The review job retains excerpts. The catalogue only needs their citations.
    for source in &mut proposal.sources {
        source.text.clear();
    }
    metadata.ai = Some(AppliedMetadata {
        extraction_id,
        proposal,
    });
    track.metadata = Some(metadata);
}

pub(crate) fn write_track(db: &Connection, track: &Track) -> Result<()> {
    let edited = track.metadata.as_ref().is_some_and(|m| {
        m.manual.title || m.manual.artist || m.manual.album || !m.overrides.is_empty()
    });
    db.execute(
        "UPDATE tracks SET edited=?2,json=?3,title=?4,artist=?5,album=?6 WHERE youtube_id=?1",
        params![
            track.youtube_id,
            edited,
            serde_json::to_string(track).map_err(err)?,
            track.title,
            track.artist.as_deref().unwrap_or(""),
            track.album.as_deref().unwrap_or("")
        ],
    )
    .map_err(err)?;
    Ok(())
}
