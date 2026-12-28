//! Catalogue metadata, source snapshots, and undoable application of accepted fields.
mod migration;
pub(crate) use migration::old_track;
pub(crate) use migration::{install_eligibility_index, rebuild_search, reset_legacy_metadata};

use super::{Catalogue, Result, err};
use crate::{
    history,
    models::{Track, validate_youtube_id},
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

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

    pub(crate) fn needs_source_album(&self) -> bool {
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

/// Split the source snapshot from overrides so concurrent edits to different fields merge.
pub(crate) fn sync_fields(track: &Track) -> (Track, Vec<(&'static str, serde_json::Value, bool)>) {
    use serde_json::json;
    let mut source = track.clone();
    let Some(metadata) = source.metadata.take() else {
        return (source, Vec::new());
    };
    let album = source.album.clone();
    source.title = metadata.source.title;
    source.artist = metadata.source.artist;
    source.album = metadata.source.album.flatten();
    let fields = vec![
        (
            "titles",
            json!(metadata.fields.titles),
            metadata.manual.titles,
        ),
        (
            "artists",
            json!(metadata.fields.artists),
            metadata.manual.artists,
        ),
        (
            "context",
            json!(metadata.fields.context_description),
            metadata.manual.context_description,
        ),
        (
            "album",
            if metadata.manual.album {
                json!(album)
            } else {
                serde_json::Value::Null
            },
            metadata.manual.album,
        ),
        ("extraction", json!(metadata.extraction_id), false),
    ];
    (source, fields)
}

pub(crate) fn apply_sync_fields(
    track: &mut Track,
    fields: impl IntoIterator<Item = (String, serde_json::Value, bool)>,
) -> Result<()> {
    let mut metadata = metadata_for(track);
    for (field, value, manual) in fields {
        match field.as_str() {
            "titles" => {
                metadata.fields.titles =
                    normalize_titles(serde_json::from_value(value).map_err(err)?);
                metadata.manual.titles = manual;
            }
            "artists" => {
                metadata.fields.artists =
                    normalize_artists(serde_json::from_value(value).map_err(err)?);
                metadata.manual.artists = manual;
            }
            "context" => {
                let value: Option<String> = serde_json::from_value(value).map_err(err)?;
                metadata.fields.context_description = value.and_then(|v| clean(&v, 4000));
                metadata.manual.context_description = manual;
            }
            "album" if manual => {
                let value: Option<String> = serde_json::from_value(value).map_err(err)?;
                track.album = value.and_then(|v| clean(&v, 300));
                metadata.manual.album = true;
            }
            "extraction" => {
                metadata.extraction_id = serde_json::from_value(value).map_err(err)?;
            }
            _ => {}
        }
    }
    if metadata.manual.any()
        || metadata.extraction_id.is_some()
        || !metadata.fields.titles.is_empty()
        || !metadata.fields.artists.is_empty()
        || metadata.fields.context_description.is_some()
    {
        project(track, metadata);
    }
    Ok(())
}

pub(crate) fn manual_edit(track: &mut Track, requested: Track) -> Result<()> {
    let mut edits = MetadataEdits::new();
    let title = requested.title.trim();
    if !title.is_empty() && track.title != title {
        edits.insert(
            "titles".into(),
            serde_json::json!([LocalizedTitle::source(title.to_owned())]),
        );
    }
    let artist = optional_text(requested.artist);
    if track.artist != artist {
        edits.insert(
            "artists".into(),
            serde_json::json!(artist.into_iter().collect::<Vec<_>>()),
        );
    }
    let album = optional_text(requested.album);
    if track.album != album {
        edits.insert("album".into(), serde_json::json!(album));
    }
    apply_edits(track, edits)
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
        return Err("Album titles can be at most 240 characters".into());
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
        return Err("Check the metadata fields, text length, and number of entries".into());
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
            "The source album is unavailable. Try resetting again when connected to the internet."
                .into(),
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

fn apply_extraction(track: &mut Track, extraction_id: String, fields: Fields) {
    let mut metadata = metadata_for(track);
    let Fields {
        titles,
        artists,
        context_description,
    } = fields;
    if !titles.is_empty() {
        metadata.fields.titles = titles;
        metadata.manual.titles = false;
    }
    if !artists.is_empty() {
        metadata.fields.artists = artists;
        metadata.manual.artists = false;
    }
    if let Some(context) = optional_text(context_description) {
        metadata.fields.context_description = Some(context);
        metadata.manual.context_description = false;
    }
    metadata.extraction_id = Some(extraction_id);
    project(track, metadata);
}

pub(crate) fn clean(value: &str, max: usize) -> Option<String> {
    let value: String = value.trim().chars().take(max).collect();
    (!value.is_empty()).then_some(value)
}

pub(crate) fn normalize_titles(titles: Vec<LocalizedTitle>) -> Vec<LocalizedTitle> {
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

pub(crate) fn normalize_artists(artists: Vec<String>) -> Vec<String> {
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

impl Catalogue {
    pub fn edit_metadata(&self, id: &str, edits: MetadataEdits) -> Result<()> {
        validate_youtube_id(id)?;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let json: String = tx
            .query_row(
                "SELECT json FROM tracks WHERE youtube_id=?1 AND in_library=1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(err)?
            .ok_or("Add the track to Collections before editing its metadata")?;
        if !edits.is_empty() {
            let mut track = serde_json::from_str(&json).map_err(err)?;
            apply_edits(&mut track, edits)?;
            journal_change(&tx, "Edit metadata", || write_track(&tx, &track))?;
        }
        tx.commit().map_err(err)
    }
}

/// Apply accepted fields to a track inside the review transaction.
pub(crate) fn write_extraction(
    tx: &Transaction<'_>,
    mut track: Track,
    token: String,
    fields: Fields,
    edits: MetadataEdits,
) -> Result<()> {
    apply_extraction(&mut track, token, fields);
    apply_edits(&mut track, edits)?;
    write_track(tx, &track)
}

/// Restore source fields in the same transaction that invalidates extraction work.
pub(crate) fn reset_on(
    tx: &Transaction<'_>,
    id: &str,
    recovered_album: Option<Option<String>>,
    invalidate_work: impl FnOnce(bool) -> Result<()>,
) -> Result<()> {
    let json: String = tx
        .query_row(
            "SELECT json FROM tracks WHERE youtube_id=?1 AND in_library=1",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(err)?
        .ok_or("Add the track to Collections before resetting its metadata")?;
    let mut track: Track = serde_json::from_str(&json).map_err(err)?;
    if track.metadata.is_some() {
        let previously_extracted = track.has_extracted_metadata();
        restore_source(&mut track, recovered_album)?;
        journal_change(tx, "Reset metadata", || {
            // Invalidate before writing so the membership trigger cannot start new work.
            invalidate_work(previously_extracted)?;
            write_track(tx, &track)
        })?;
    }
    Ok(())
}

pub(crate) fn journal_change<T>(
    tx: &Transaction<'_>,
    label: &str,
    write: impl FnOnce() -> Result<T>,
) -> Result<T> {
    history::begin(tx, label)?;
    let result = write()?;
    history::finish(tx)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_editor_rejects_untransferable_fields_before_mutating_track() {
        let mut track: Track = serde_json::from_value(json!({
            "id": "youtube:abcdefghijk", "youtubeId": "abcdefghijk", "source": "youtube",
            "title": "Source", "duration": 120
        }))
        .unwrap();
        let mut request = track.clone();
        request.title = "New title".into();
        request.artist = Some("a".repeat(121));
        assert!(manual_edit(&mut track, request).is_err());
        assert_eq!(track.title, "Source");
        assert!(track.metadata.is_none());
    }

    #[test]
    fn accepted_fields_replace_values_and_empty_fields_keep_manual_values() {
        let mut track: Track = serde_json::from_value(json!({
            "id": "youtube:abcdefghijk", "youtubeId": "abcdefghijk", "source": "youtube",
            "title": "Source title", "artist": "Source performer", "album": "Source album",
            "musicMetadata": true, "duration": 120
        }))
        .unwrap();
        apply_edits(
            &mut track,
            [
                (
                    "titles".into(),
                    json!([{"name": "My title", "textLanguage": "English"}]),
                ),
                ("artists".into(), json!(["My performer"])),
                ("contextDescription".into(), json!("My notes")),
            ]
            .into(),
        )
        .unwrap();
        apply_extraction(
            &mut track,
            "accepted-proposal".into(),
            Fields {
                titles: vec![LocalizedTitle {
                    name: "Extracted title".into(),
                    text_language: "English".into(),
                }],
                artists: vec![],
                context_description: Some("   ".into()),
            },
        );

        assert_eq!(track.title, "Extracted title");
        assert_eq!(track.artist.as_deref(), Some("My performer"));
        assert_eq!(track.album.as_deref(), Some("Source album"));
        assert_eq!(track.metadata_edit_state(), MetadataEditState::User);
        let metadata = track.metadata.as_ref().unwrap();
        assert_eq!(metadata.fields.titles.len(), 1);
        assert!(!metadata.manual.titles);
        assert!(metadata.manual.artists);
        assert_eq!(
            metadata.fields.context_description.as_deref(),
            Some("My notes")
        );

        restore_source(&mut track, None).unwrap();
        assert_eq!(track.title, "Source title");
        assert_eq!(track.artist.as_deref(), Some("Source performer"));
        assert_eq!(track.metadata_edit_state(), MetadataEditState::Youtube);
    }
}
