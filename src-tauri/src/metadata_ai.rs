//! AI suggestions are separate from displayed catalogue values until a user approves them.
mod catalogue;
mod commands;
mod credentials;
mod providers;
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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Fields {
    pub title: Option<String>,
    pub alternative_titles: Vec<String>,
    pub version_label: Option<String>,
    pub artists: Option<Vec<Artist>>,
    pub artist_groups: Option<Vec<String>>,
    pub album: Option<String>,
    pub alternative_album_titles: Vec<String>,
    pub release_year: Option<u16>,
    pub is_cover: Option<bool>,
    pub is_instrumental: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Artist {
    pub name: String,
    pub aliases: Vec<String>,
    pub role: ArtistRole,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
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
}

fn metadata_for(track: &mut Track, legacy_edited: bool) -> TrackMetadata {
    track.metadata.take().unwrap_or_else(|| TrackMetadata {
        source: SourceMetadata::from_track(track, legacy_edited),
        manual: ManualFields {
            title: legacy_edited,
            artist: legacy_edited,
            album: legacy_edited,
        },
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
    {
        track.metadata = Some(metadata);
    }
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
    if replace {
        metadata.manual = ManualFields::default();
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
            Some(artists) => optional_text(Some(
                artists
                    .iter()
                    .map(|artist| artist.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            )),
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
    let edited = track
        .metadata
        .as_ref()
        .is_some_and(|m| m.manual.title || m.manual.artist || m.manual.album);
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
