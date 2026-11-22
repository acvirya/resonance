//! One-time rewrite of stored tracks and their generated Undo snapshots.
use super::{LocalizedTitle, ManualFields, Result, SourceMetadata, TrackMetadata, err, project};
use crate::models::Track;
use rusqlite::{Connection, Transaction, params};
use serde_json::Value;
use std::fmt::Write;

const DEPRECATED: &str =
    "json_remove(json,'$.albumArtist','$.genre','$.year','$.trackNumber','$.discNumber')";
const LEGACY_TRACK: &str = "json_type(json,'$.metadata')='object'
    OR json_type(json,'$.albumArtist') IS NOT NULL OR json_type(json,'$.genre') IS NOT NULL
    OR json_type(json,'$.year') IS NOT NULL OR json_type(json,'$.trackNumber') IS NOT NULL
    OR json_type(json,'$.discNumber') IS NOT NULL
    OR edited=1 OR (album<>'' AND NOT coalesce(json_extract(json,'$.musicMetadata'),0))";

pub(crate) fn catalogue(db: &Connection) -> Result<()> {
    // Most rows have no edits or extracted data. Only decode affected rows, in bounded batches.
    let mut last = 0;
    loop {
        let mut stmt = db
            .prepare(&format!(
                "SELECT rowid,{DEPRECATED},edited FROM tracks WHERE rowid>?1 AND ({LEGACY_TRACK})
             ORDER BY rowid LIMIT 512"
            ))
            .map_err(err)?;
        let batch = stmt
            .query_map([last], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?;
        if batch.is_empty() {
            break;
        }
        for (rowid, old, edited) in batch {
            let (track, edited) = old_track(serde_json::from_str(&old).map_err(err)?, edited)?;
            db.execute(
                "UPDATE tracks SET json=?1,title=?2,artist=?3,album=?4,edited=?5 WHERE rowid=?6",
                params![
                    serde_json::to_string(&track).map_err(err)?,
                    track.title,
                    track.artist.as_deref().unwrap_or(""),
                    track.album.as_deref().unwrap_or(""),
                    edited,
                    rowid
                ],
            )
            .map_err(err)?;
            last = rowid;
        }
    }
    undo_snapshots(db)
}

pub(crate) fn old_track(mut json: Value, edited: bool) -> Result<(Track, bool)> {
    let metadata = json
        .as_object_mut()
        .ok_or("Invalid legacy track data")?
        .remove("metadata");
    let mut track: Track = serde_json::from_value(json).map_err(err)?;
    if let Some(saved) = metadata
        .as_ref()
        .filter(|value| value.pointer("/manual/titles").is_some())
    {
        let compact: TrackMetadata = serde_json::from_value(saved.clone()).map_err(err)?;
        if !track.music_metadata && !compact.manual.album {
            track.album = None;
        }
        if compact.extraction_id.is_some() {
            track.title = compact.source.title;
            track.artist = compact.source.artist;
            return Ok((track, false));
        }
        let edited = compact.manual.any();
        project(&mut track, compact);
        return Ok((track, edited));
    }
    let field = |path: &str| metadata.as_ref().and_then(|meta| meta.pointer(path));
    let string = |path| {
        field(path)
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
    };
    let mut source = SourceMetadata {
        title: string("/source/title")
            .or_else(|| track.raw_title.clone())
            .unwrap_or_else(|| track.title.clone()),
        artist: string("/source/artist"),
        album: None,
    };
    if !track.music_metadata {
        track.album = None;
    } else if field("/source").is_some() {
        track.album = string("/source/album");
    } else if edited {
        // A legacy edit predating source snapshots does not prove album provenance.
        track.album = None;
    }
    source.album = Some(track.album.clone());

    if field("/ai").is_some_and(|ai| !ai.is_null()) {
        track.title = source.title;
        track.artist = source.artist;
        return Ok((track, false));
    }

    let manual_flag = |path| field(path).and_then(Value::as_bool).unwrap_or(edited);
    let manual = ManualFields {
        titles: manual_flag("/manual/title") || field("/overrides/titles").is_some(),
        artists: manual_flag("/manual/artist") || field("/overrides/artists").is_some(),
        context_description: field("/overrides/contextDescription").is_some(),
        album: false,
    };
    if !manual.any() {
        return Ok((track, false));
    }
    let mut metadata = TrackMetadata {
        source,
        manual,
        ..TrackMetadata::default()
    };
    if metadata.manual.titles {
        let mut titles: Vec<LocalizedTitle> = field("/overrides/titles")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        if titles.first().is_none_or(|title| title.name != track.title) {
            titles.insert(0, LocalizedTitle::source(track.title.clone()));
        }
        metadata.fields.titles = super::normalize_titles(titles);
    }
    if metadata.manual.artists {
        let artists: Vec<_> = field("/overrides/artists")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|artist| artist["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_else(|| track.artist.clone().into_iter().collect());
        metadata.fields.artists = super::normalize_artists(artists);
    }
    metadata.fields.context_description = string("/overrides/contextDescription");
    project(&mut track, metadata);
    Ok((track, true))
}

fn undo_snapshots(db: &Connection) -> Result<()> {
    db.execute(
        "DELETE FROM undo_events WHERE label IN ('Apply AI metadata','Replace metadata with AI')",
        [],
    )
    .map_err(err)?;
    let mut stmt = db
        .prepare("SELECT seq,sql FROM undo_changes WHERE sql LIKE 'UPDATE tracks SET json=CAST(X%'")
        .map_err(err)?;
    let updates = stmt
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    for (seq, sql) in updates {
        db.execute(
            "UPDATE undo_changes SET sql=?1 WHERE seq=?2",
            params![rewrite_undo(&sql)?, seq],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn rewrite_undo(sql: &str) -> Result<String> {
    // The history module writes all TEXT as hex literals, so commas and WHERE
    // in values cannot be confused with the generated SQL delimiters.
    const PREFIX: &str = "UPDATE tracks SET json=CAST(X'";
    let invalid = "Invalid legacy catalogue undo history";
    let (_, rest) = sql.split_once(PREFIX).ok_or(invalid)?;
    let (hex, _) = rest.split_once("' AS TEXT)").ok_or(invalid)?;
    let bytes = hex
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            std::str::from_utf8(pair)
                .ok()
                .and_then(|text| u8::from_str_radix(text, 16).ok())
                .ok_or(invalid)
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let (assignments, predicate) = sql.split_once(" WHERE ").ok_or(invalid)?;
    let old: Value = serde_json::from_slice(&bytes).map_err(err)?;
    let edited = assignments.split(',').any(|field| field == "edited=1");
    let (track, edited) = old_track(old, edited)?;
    let text = |value: &str| {
        let mut hex = String::with_capacity(value.len() * 2);
        for byte in value.bytes() {
            write!(hex, "{byte:02X}").expect("writing to a String cannot fail");
        }
        format!("CAST(X'{hex}' AS TEXT)")
    };
    let mut columns = vec![
        format!(
            "json={}",
            text(&serde_json::to_string(&track).map_err(err)?)
        ),
        format!("title={}", text(&track.title)),
        format!("artist={}", text(track.artist.as_deref().unwrap_or(""))),
        format!("album={}", text(track.album.as_deref().unwrap_or(""))),
        format!("edited={}", u8::from(edited)),
    ];
    columns.extend(
        assignments
            .split(',')
            .skip(1)
            .filter(|field| {
                !["title=", "artist=", "album=", "edited="]
                    .iter()
                    .any(|key| field.starts_with(key))
            })
            .map(str::to_owned),
    );
    Ok(format!(
        "UPDATE tracks SET {} WHERE {predicate}",
        columns.join(",")
    ))
}

pub(crate) fn install_eligibility_index(tx: &Transaction<'_>) -> Result<()> {
    // New and YouTube tracks use source metadata. A manual field or an applied extraction excludes the whole track.
    let source =
        "in_library=1 AND edited=0 AND json_extract(json,'$.metadata.extractionId') IS NULL";
    let incomplete = format!("{source} AND (
        NOT coalesce(json_extract(json,'$.musicTitleAvailable'),json_extract(json,'$.musicMetadata'),0)
        OR trim(artist)='')");
    tx.execute_batch(&format!(
        "DROP INDEX IF EXISTS metadata_track_members;
         DROP INDEX IF EXISTS metadata_incomplete_members;
         DROP INDEX IF EXISTS metadata_source_members;
         DROP VIEW IF EXISTS metadata_source_tracks;
         CREATE INDEX metadata_source_members ON tracks(youtube_id) WHERE {source};
         CREATE VIEW metadata_source_tracks AS
         SELECT youtube_id FROM tracks INDEXED BY metadata_source_members WHERE {source};
         CREATE INDEX metadata_incomplete_members ON tracks(youtube_id) WHERE {incomplete};
         DROP VIEW IF EXISTS metadata_incomplete_tracks;
         CREATE VIEW metadata_incomplete_tracks AS
         SELECT youtube_id FROM tracks INDEXED BY metadata_incomplete_members WHERE {incomplete};"
    ))
    .map_err(err)
}

pub(crate) fn reset_legacy_metadata(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "DROP TRIGGER IF EXISTS tracks_insert;
         DROP TRIGGER IF EXISTS tracks_update;
         DROP TRIGGER IF EXISTS tracks_metadata_insert;
         DROP TRIGGER IF EXISTS tracks_metadata_update;
         DROP VIEW IF EXISTS searchable_tracks;
         DROP VIEW IF EXISTS metadata_incomplete_tracks;",
    )
    .map_err(err)?;
    catalogue(tx)
}

pub(crate) fn rebuild_search(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("search.sql")).map_err(err)?;
    tx.execute_batch(
        "DELETE FROM search;
         INSERT INTO search(rowid,youtube_id,title,artist,album)
         SELECT rowid,youtube_id,title,artist,album FROM searchable_tracks;",
    )
    .map_err(err)
}
