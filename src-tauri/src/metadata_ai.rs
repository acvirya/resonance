//! Video-derived metadata and manual edits retain a source snapshot for refreshes.
mod catalogue;
mod commands;
mod credentials;
mod migration;
mod openrouter_catalogue;
mod provider_http;
mod providers;
pub use catalogue::*;
pub use commands::*;
pub(crate) use migration::old_track;

use crate::models::Track;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMetadata {
    source: SourceMetadata,
    #[serde(flatten)]
    pub fields: Fields,
    manual: ManualFields,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extraction_id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct SourceMetadata {
    title: String,
    artist: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "known_album"
    )]
    album: Option<Option<String>>,
}

// An absent snapshot can belong to a legacy manual edit. Null records a known absence.
fn known_album<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

impl SourceMetadata {
    fn from_track(track: &Track) -> Self {
        Self {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: Some(track.album.clone()),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ManualFields {
    titles: bool,
    artists: bool,
    context_description: bool,
    #[serde(default)]
    album: bool,
}

impl ManualFields {
    fn any(&self) -> bool {
        self.titles || self.artists || self.context_description || self.album
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MetadataEditState {
    New,
    Youtube,
    Ai,
    User,
}

impl Track {
    pub fn metadata_edit_state(&self) -> MetadataEditState {
        if self
            .metadata
            .as_ref()
            .is_some_and(|metadata| metadata.manual.any())
        {
            MetadataEditState::User
        } else if self.has_extracted_metadata() {
            MetadataEditState::Ai
        } else if self.music_metadata {
            MetadataEditState::Youtube
        } else {
            MetadataEditState::New
        }
    }

    pub(crate) fn has_extracted_metadata(&self) -> bool {
        self.metadata
            .as_ref()
            .is_some_and(|metadata| metadata.extraction_id.is_some())
    }

    pub(crate) fn has_manual_album(&self) -> bool {
        self.metadata
            .as_ref()
            .is_some_and(|metadata| metadata.manual.album)
    }

    fn needs_source_album(&self) -> bool {
        self.music_metadata
            && self
                .metadata
                .as_ref()
                .is_some_and(|metadata| metadata.manual.album && metadata.source.album.is_none())
    }
}

pub type MetadataEdits = BTreeMap<String, serde_json::Value>;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalizedTitle {
    #[serde(alias = "text_language")]
    pub text_language: String,
    pub name: String,
}

impl LocalizedTitle {
    fn source(name: String) -> Self {
        Self {
            text_language: "unknown".into(),
            name,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fields {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<LocalizedTitle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_description: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub fields: Fields,
}

fn metadata_for(track: &mut Track) -> TrackMetadata {
    track.metadata.take().unwrap_or_else(|| TrackMetadata {
        source: SourceMetadata::from_track(track),
        ..TrackMetadata::default()
    })
}

fn optional_text(value: Option<String>) -> Option<String> {
    value.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn project(track: &mut Track, metadata: TrackMetadata) {
    track.title = metadata
        .fields
        .titles
        .first()
        .map(|title| title.name.clone())
        .unwrap_or_else(|| metadata.source.title.clone());
    track.artist = if !metadata.fields.artists.is_empty() {
        Some(metadata.fields.artists.join(", "))
    } else if metadata.manual.artists {
        None
    } else {
        metadata.source.artist.clone()
    };
    track.metadata =
        (metadata.manual.any() || metadata.extraction_id.is_some()).then_some(metadata);
}

pub(crate) fn manual_edit(track: &mut Track, requested: Track) -> Result<()> {
    let mut metadata = metadata_for(track);
    let title = requested.title.trim();
    if !title.is_empty() && track.title != title {
        metadata.fields.titles = vec![LocalizedTitle::source(title.to_owned())];
        metadata.manual.titles = true;
    }
    let artist = optional_text(requested.artist);
    if track.artist != artist {
        metadata.fields.artists = artist.into_iter().collect();
        metadata.manual.artists = true;
    }
    let album = optional_text(requested.album);
    if track.album != album {
        set_manual_album(track, &mut metadata, album)?;
    }
    project(track, metadata);
    Ok(())
}

fn set_manual_album(
    track: &mut Track,
    metadata: &mut TrackMetadata,
    album: Option<String>,
) -> Result<()> {
    if album
        .as_ref()
        .is_some_and(|text| text.chars().count() > 240)
    {
        return Err("Judul album maksimal 240 karakter".into());
    }
    track.album = album;
    metadata.manual.album = true;
    Ok(())
}

fn take_edit<T: serde::de::DeserializeOwned>(
    edits: &mut MetadataEdits,
    key: &str,
) -> Result<Option<T>> {
    edits
        .remove(key)
        .map(serde_json::from_value)
        .transpose()
        .map_err(err)
}

fn apply_edits(track: &mut Track, mut edits: MetadataEdits) -> Result<()> {
    if edits.is_empty() {
        return Ok(());
    }
    let titles: Option<Vec<LocalizedTitle>> = take_edit(&mut edits, "titles")?;
    let artists: Option<Vec<String>> = take_edit(&mut edits, "artists")?;
    let context: Option<Option<String>> = take_edit(&mut edits, "contextDescription")?;
    let album: Option<Option<String>> = take_edit(&mut edits, "album")?;
    let valid = |text: &str, limit| !text.trim().is_empty() && text.chars().count() <= limit;
    if !edits.is_empty()
        || titles.as_ref().is_some_and(|items| {
            items.len() > 20
                || items
                    .iter()
                    .any(|title| !valid(&title.name, 240) || !valid(&title.text_language, 60))
        })
        || artists
            .as_ref()
            .is_some_and(|items| items.len() > 30 || items.iter().any(|name| !valid(name, 120)))
        || context
            .as_ref()
            .and_then(Option::as_ref)
            .is_some_and(|text| !valid(text, 4000))
    {
        return Err("Periksa field, panjang teks, dan jumlah entri metadata".into());
    }
    let mut metadata = metadata_for(track);
    if let Some(titles) = titles {
        metadata.fields.titles = normalize_titles(titles);
        metadata.manual.titles = true;
    }
    if let Some(artists) = artists {
        metadata.fields.artists = normalize_artists(artists);
        metadata.manual.artists = true;
    }
    if let Some(context) = context {
        metadata.fields.context_description = optional_text(context);
        metadata.manual.context_description = true;
    }
    if let Some(album) = album {
        set_manual_album(track, &mut metadata, optional_text(album))?;
    }
    project(track, metadata);
    Ok(())
}

pub(crate) fn refresh_source(track: &mut Track, saved: &mut Track) {
    let previous_source_album = match saved.metadata.as_ref() {
        Some(metadata) if metadata.manual.album => metadata.source.album.clone(),
        _ => Some(saved.album.clone()),
    };
    let source_album = track
        .album
        .take()
        .or_else(|| previous_source_album.clone().flatten());
    track.album = source_album.clone();
    if let Some(mut metadata) = saved.metadata.take() {
        metadata.source = SourceMetadata::from_track(track);
        if source_album.is_none()
            && previous_source_album.is_none()
            && !track.music_metadata_resolved
        {
            metadata.source.album = None;
        }
        if metadata.manual.album {
            track.album = saved.album.take();
        }
        project(track, metadata);
    }
}

fn restore_source(track: &mut Track, recovered_album: Option<Option<String>>) -> Result<()> {
    let needs_album = track.needs_source_album();
    if needs_album && recovered_album.is_none() {
        return Err(
            "Album sumber belum tersedia. Coba reset lagi saat terhubung ke internet.".into(),
        );
    }
    if let Some(metadata) = track.metadata.take() {
        track.title = metadata.source.title;
        track.artist = metadata.source.artist;
        if metadata.manual.album {
            track.album = metadata.source.album.or(recovered_album).flatten();
        }
    }
    Ok(())
}

fn apply_proposal(
    track: &mut Track,
    extraction_id: String,
    proposal: Proposal,
    replace: bool,
    override_youtube_music: bool,
) {
    let mut metadata = metadata_for(track);
    let Fields {
        mut titles,
        artists,
        context_description,
    } = proposal.fields;
    if !titles.is_empty() && (replace || !metadata.manual.titles) {
        let has_music_title = track.music_title_available.unwrap_or(track.music_metadata);
        if !replace
            && !override_youtube_music
            && has_music_title
            && titles[0].name != metadata.source.title
        {
            let canonical = titles
                .iter()
                .position(|title| title.name == metadata.source.title)
                .map(|index| titles.remove(index))
                .unwrap_or_else(|| LocalizedTitle::source(metadata.source.title.clone()));
            titles.insert(0, canonical);
            titles.truncate(20);
        }
        metadata.fields.titles = titles;
        metadata.manual.titles = false;
    }
    if !artists.is_empty()
        && (replace
            || (!metadata.manual.artists
                && (override_youtube_music || metadata.source.artist.is_none())))
    {
        metadata.fields.artists = artists;
        metadata.manual.artists = false;
    }
    if context_description.is_some() && (replace || !metadata.manual.context_description) {
        metadata.fields.context_description = context_description;
        metadata.manual.context_description = false;
    }
    metadata.extraction_id = Some(extraction_id);
    project(track, metadata);
}

fn clean(value: &str, max: usize) -> Option<String> {
    let value: String = value.trim().chars().take(max).collect();
    (!value.is_empty()).then_some(value)
}

fn normalize_titles(titles: Vec<LocalizedTitle>) -> Vec<LocalizedTitle> {
    let mut seen = HashSet::new();
    titles
        .into_iter()
        .filter_map(|mut title| {
            title.name = clean(&title.name, 240)?;
            title.text_language =
                clean(&title.text_language, 60).unwrap_or_else(|| "unknown".into());
            seen.insert((
                title.text_language.to_lowercase(),
                title.name.to_lowercase(),
            ))
            .then_some(title)
        })
        .take(20)
        .collect()
}

fn normalize_artists(artists: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    artists
        .into_iter()
        .filter_map(|name| {
            let name = clean(&name, 120)?;
            seen.insert(name.to_lowercase()).then_some(name)
        })
        .take(30)
        .collect()
}

pub(crate) fn write_track(db: &Connection, track: &Track) -> Result<()> {
    let edited = track.metadata_edit_state() == MetadataEditState::User;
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
