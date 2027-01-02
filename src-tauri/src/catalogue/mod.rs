//! Catalogue membership, playlists, favorites, recents and effective track metadata.
pub mod backup;
pub mod backups;
pub mod batch;
pub mod commands;
pub mod metadata;

use crate::models::{AudioSource, Track};
use crate::{
    media_storage::{Asset, MediaStorage, Publication, cache::AudioCache},
    persistence::{Database, now},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, time::Duration};

type Result<T> = std::result::Result<T, String>;
const TRACK_LOOKUP_LIMIT: usize = 200;
// Use the same asset names accepted by the library_cover command.
pub(crate) const LOCAL_COVER_SQL: &str = "CASE WHEN json_valid(assets.json) THEN
    json_extract(assets.json,'$.cover') IN ('cover.jpg','cover.png') END";

const TRACK_COLUMNS: &str =
    "tracks.json, tracks.in_library, tracks.favorite, tracks.added, assets.json";
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(crate) fn search_terms(query: &str) -> String {
    query
        .chars()
        .take(500)
        .collect::<String>()
        .split_whitespace()
        .map(|term| format!("\"{}\"*", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" AND ")
}

impl Track {
    /// Streaming can reserve a cache entry before playback records the search result.
    pub(crate) fn is_cache_placeholder(&self) -> bool {
        self.metadata.is_none()
            && !self.music_metadata
            && self.youtube_id.as_deref() == Some(self.title.as_str())
            && self.raw_title.as_deref() == Some(self.title.as_str())
    }
}

pub fn canonical(mut track: Track) -> Result<Track> {
    let id = track
        .youtube_id
        .as_deref()
        .ok_or("The track must have a YouTube ID")?;
    crate::models::validate_youtube_id(id)?;
    track.id = format!("youtube:{id}");
    track.source = AudioSource::Youtube;
    track.raw_title = Some(
        track
            .raw_title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| track.title.clone()),
    );
    track.artist = track
        .artist
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    track.album = if track.music_metadata || track.has_manual_album() {
        track
            .album
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
    } else {
        None
    };
    track.file_path = None;
    track.is_favorite = None;
    track.play_count = None;
    track.date_added = None;
    track.format = None;
    track.file_size = None;
    track.bitrate = None;
    track.has_embedded_cover = Some(false);
    track.in_library = false;
    track.downloaded = false;
    if !track.duration.is_finite() || track.duration < 0. {
        track.duration = 0.;
    }
    Ok(track)
}

fn legacy_metadata(mut track: Track) -> Track {
    if track.raw_title.is_none() && !track.music_metadata {
        track.artist = None;
    }
    track
}

#[derive(Clone)]
pub struct Catalogue {
    database: Database,
    storage: MediaStorage,
}
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    pub playlist_id: Option<String>,
    pub scope: Option<String>,
    pub search: Option<String>,
    pub sort: Option<String>,
    pub descending: Option<bool>,
    pub title_language: Option<String>,
    pub title_fallback_language: Option<String>,
    pub offset: Option<u32>,
    pub limit: Option<u32>,
    pub offline_only: Option<bool>,
}
fn localized_title_order(preferred: usize, fallback: usize) -> String {
    format!(
        "COALESCE((SELECT item.value->>'name'
         FROM json_each(tracks.json,'$.metadata.titles') item
         WHERE item.value->>'name' <> '' AND (
           lower(trim(item.value->>'textLanguage')) = ?{preferred}
           OR (?{preferred} <> 'unknown' AND lower(trim(item.value->>'textLanguage')) = ?{fallback})
         )
         ORDER BY (lower(trim(item.value->>'textLanguage')) = ?{preferred}) DESC,item.key
         LIMIT 1),title) COLLATE NOCASE"
    )
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutomaticDownloadScope {
    Favorites,
    Collections,
}
impl AutomaticDownloadScope {
    fn condition(self) -> &'static str {
        match self {
            Self::Favorites => "in_library=1 AND favorite=1",
            Self::Collections => "in_library=1",
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub tracks: Vec<Track>,
    pub total: u64,
    pub offset: u32,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportTrack {
    pub track: Track,
    pub library: bool,
    pub favorite: bool,
    pub recent: Option<i64>,
}

fn install_membership_dates(db: &mut Connection) -> Result<()> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('tracks') WHERE name='favorite_added')",
            [],
            |row| row.get(0),
        )
        .map_err(err)?;
    if !exists {
        tx.execute_batch(
            "ALTER TABLE tracks ADD COLUMN favorite_added INTEGER NOT NULL DEFAULT 0;
            UPDATE tracks SET favorite_added=added WHERE favorite=1;",
        )
        .map_err(err)?;
    }
    // Membership can also change through imports, bulk actions and sync.
    tx.execute_batch("CREATE INDEX IF NOT EXISTS favorites_latest ON tracks(favorite_added DESC,youtube_id) WHERE favorite=1;
        CREATE TRIGGER IF NOT EXISTS favorite_date_insert AFTER INSERT ON tracks
        WHEN new.favorite=1 AND new.favorite_added=0 BEGIN
            UPDATE tracks SET favorite_added=CAST(unixepoch('subsec')*1000 AS INTEGER) WHERE youtube_id=new.youtube_id;
        END;
        CREATE TRIGGER IF NOT EXISTS favorite_date_update AFTER UPDATE OF favorite ON tracks
        WHEN old.favorite<>new.favorite AND (new.favorite=0 OR new.favorite_added=0) BEGIN
            UPDATE tracks SET favorite_added=CASE WHEN new.favorite=1 THEN CAST(unixepoch('subsec')*1000 AS INTEGER) ELSE 0 END
            WHERE youtube_id=new.youtube_id;
        END;").map_err(err)?;
    tx.commit().map_err(err)
}

impl Catalogue {
    pub fn new(root: &Path) -> Result<Self> {
        fs::create_dir_all(root.join("data")).map_err(err)?;
        backups::before_migration(root, crate::persistence::SCHEMA_VERSION)?;
        let database = Database::new(root);
        let storage = MediaStorage::new(database.clone())?;
        let catalogue = Self { database, storage };
        let mut db = catalogue.connect()?;
        db.execute_batch("PRAGMA journal_mode=WAL;
          CREATE TABLE IF NOT EXISTS tracks (
            youtube_id TEXT PRIMARY KEY COLLATE BINARY, json TEXT NOT NULL,
            title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL, duration REAL NOT NULL,
            in_library INTEGER NOT NULL DEFAULT 0, favorite INTEGER NOT NULL DEFAULT 0,
            recent INTEGER NOT NULL DEFAULT 0, added INTEGER NOT NULL DEFAULT 0,
            generation INTEGER NOT NULL DEFAULT 0, removed INTEGER NOT NULL DEFAULT 0,
            edited INTEGER NOT NULL DEFAULT 0);
          CREATE INDEX IF NOT EXISTS library_title ON tracks(in_library,title COLLATE NOCASE,youtube_id);
          CREATE INDEX IF NOT EXISTS library_artist ON tracks(in_library,artist COLLATE NOCASE,youtube_id);
          CREATE INDEX IF NOT EXISTS library_album ON tracks(in_library,album COLLATE NOCASE,youtube_id);
          CREATE INDEX IF NOT EXISTS library_duration ON tracks(in_library,duration,youtube_id);
          CREATE INDEX IF NOT EXISTS favorites_title ON tracks(favorite,title COLLATE NOCASE,youtube_id);
          CREATE INDEX IF NOT EXISTS collection_sources ON tracks(youtube_id) WHERE in_library=1;
          CREATE INDEX IF NOT EXISTS collection_latest ON tracks(added DESC,youtube_id) WHERE in_library=1 AND removed=0;
          CREATE INDEX IF NOT EXISTS favorite_sources ON tracks(youtube_id) WHERE in_library=1 AND favorite=1;
          CREATE INDEX IF NOT EXISTS recent_tracks ON tracks(recent DESC);
          CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(youtube_id UNINDEXED,title,artist,album,tokenize='unicode61 remove_diacritics 2');
          CREATE TRIGGER IF NOT EXISTS tracks_insert AFTER INSERT ON tracks BEGIN
            INSERT INTO search(rowid,youtube_id,title,artist,album) VALUES(new.rowid,new.youtube_id,new.title,new.artist,new.album); END;
          CREATE TRIGGER IF NOT EXISTS tracks_update AFTER UPDATE OF title,artist,album ON tracks BEGIN
            DELETE FROM search WHERE rowid=old.rowid;
            INSERT INTO search(rowid,youtube_id,title,artist,album) VALUES(new.rowid,new.youtube_id,new.title,new.artist,new.album); END;
          CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS recommendation_exclusions(youtube_id TEXT PRIMARY KEY, changed_at INTEGER NOT NULL) WITHOUT ROWID;
          CREATE TABLE IF NOT EXISTS playlists(id TEXT PRIMARY KEY,name TEXT NOT NULL,pinned INTEGER NOT NULL,cover TEXT);
          CREATE TRIGGER IF NOT EXISTS legacy_playlist_deleted AFTER DELETE ON playlists BEGIN
            UPDATE settings SET value='deleted' WHERE key='migration-v2-playlist:' || OLD.id || ':0';
          END;
          CREATE TABLE IF NOT EXISTS playlist_tracks(playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            youtube_id TEXT NOT NULL REFERENCES tracks(youtube_id),position INTEGER NOT NULL,
            PRIMARY KEY(playlist_id,youtube_id));
          CREATE INDEX IF NOT EXISTS playlist_order ON playlist_tracks(playlist_id,position);
          CREATE INDEX IF NOT EXISTS playlist_source ON playlist_tracks(youtube_id);").map_err(err)?;
        MediaStorage::install(&db)?;
        // Membership is enforced here for both normal mutations and legacy import paths.
        // Upgrade once; restarting must never resurrect tracks explicitly removed later.
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(err)?;
        if version < 2 {
            db.execute_batch(
                "BEGIN IMMEDIATE;
              UPDATE tracks SET in_library=1,removed=0,
                added=CASE WHEN in_library=0 OR removed=1 OR added=0 THEN CAST(unixepoch('subsec')*1000 AS INTEGER) ELSE added END
                WHERE in_library=0 AND (favorite=1
                  OR youtube_id IN (SELECT youtube_id FROM playlist_tracks)
                  OR youtube_id IN (SELECT youtube_id FROM assets WHERE pinned=1));
              CREATE TRIGGER favorite_library AFTER UPDATE OF favorite ON tracks
                WHEN new.favorite=1 AND (new.in_library=0 OR new.removed=1) BEGIN
                UPDATE tracks SET in_library=1,removed=0,
                  added=CASE WHEN in_library=0 OR removed=1 OR added=0 THEN CAST(unixepoch('subsec')*1000 AS INTEGER) ELSE added END
                  WHERE youtube_id=new.youtube_id;
              END;
              CREATE TRIGGER playlist_library AFTER INSERT ON playlist_tracks BEGIN
                UPDATE tracks SET in_library=1,removed=0,
                  added=CASE WHEN in_library=0 OR removed=1 OR added=0 THEN CAST(unixepoch('subsec')*1000 AS INTEGER) ELSE added END
                  WHERE youtube_id=new.youtube_id AND (in_library=0 OR removed=1);
              END;
              PRAGMA user_version=2;
              COMMIT;",
            )
            .map_err(err)?;
        }
        if version < 3 {
            // Previous snapshots mixed uploader/channel with artist. Only explicitly
            // edited names are trustworthy. Triggers update the FTS index as well.
            db.execute_batch("BEGIN IMMEDIATE;
              UPDATE tracks SET json=json_set(json_remove(json,'$.uploader','$.channel'),'$.rawTitle',title,'$.musicMetadata',json('false'),
                '$.artist',CASE WHEN edited=1 THEN json_extract(json,'$.artist') ELSE NULL END),
                artist=CASE WHEN edited=1 THEN artist ELSE '' END
                WHERE json_extract(json,'$.rawTitle') IS NULL;
              PRAGMA user_version=3;
              COMMIT;").map_err(err)?;
        }
        install_membership_dates(&mut db)?;
        crate::history::install(&mut db)?;
        crate::persistence::migrate_metadata(&mut db)?;
        crate::audio_features::install(&mut db)?;
        crate::event_log::install(&mut db)?;
        crate::catalogue_sync::install(&mut db)?;
        crate::persistence::migrate_batch_recovery(&mut db)?;
        catalogue.storage.recover_on_startup()?;
        Ok(catalogue)
    }
    pub fn start_maintenance(&self) {
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            // Startup backup is asynchronous; large exports must not delay the first frame.
            let _ = library.run(|db| db.automatic_backup("daily", false)).await;
            let mut next_backup_check = std::time::Instant::now();
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                let _ = library.storage().run(|storage| storage.maintain()).await;
                if next_backup_check.elapsed() >= Duration::from_secs(3600) {
                    let _ = library.run(|db| db.automatic_backup("daily", false)).await;
                    next_backup_check = std::time::Instant::now();
                }
            }
        });
    }
    pub fn migrate_legacy_cache(&self, root: &Path) -> Result<()> {
        #[derive(Deserialize)]
        struct Entry {
            extension: String,
            content_type: String,
            bytes: u64,
        }
        #[derive(Deserialize)]
        struct Index {
            entries: std::collections::HashMap<String, Entry>,
        }
        let index_path = root.join("index.json");
        if !index_path.is_file() {
            return Ok(());
        }
        // A corrupt disposable cache must not prevent migration of the user's catalogue.
        // Preserve its index for diagnosis; the next launch can retry a repaired index.
        let Ok(index) = serde_json::from_slice::<Index>(&fs::read(&index_path).map_err(err)?)
        else {
            return Ok(());
        };
        for (id, entry) in index.entries {
            if crate::models::validate_youtube_id(&id).is_err()
                || !["m4a", "webm", "opus", "ogg", "mp3", "flac", "wav"]
                    .contains(&entry.extension.as_str())
            {
                continue;
            }
            let path = root.join(format!("{id}.{}", entry.extension));
            if !fs::metadata(&path)
                .is_ok_and(|m| m.is_file() && m.len() == entry.bytes && m.len() > 0)
            {
                continue;
            }
            self.remember_cache_source(&id)?;
            if let Some(generation) = self.storage.generation(&id)? {
                self.storage.publish(
                    &id,
                    &path,
                    &entry.extension,
                    &entry.content_type,
                    false,
                    generation,
                    None,
                )?;
            }
            // This old path belongs exclusively to the application's previous cache.
            fs::remove_file(&path).map_err(err)?;
        }
        fs::remove_file(index_path).map_err(err)?;
        AudioCache::evict(self.storage(), AudioCache::options(&self.connect()?)?)
    }
    pub fn migrate_playlist(&self, playlist: Playlist, offset: usize) -> Result<()> {
        if playlist.id.is_empty()
            || playlist.id.len() > 200
            || !backup::valid_playlist_name(&playlist.name)
        {
            return Err("Invalid legacy playlist".into());
        }
        if playlist.tracks.len() > 200 {
            return Err("The playlist batch is too large".into());
        }
        let offset = i64::from(u32::try_from(offset).map_err(|_| "Invalid playlist offset")?);
        let checkpoint = format!("migration-v2-playlist:{}:{offset}", playlist.id);
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let completed = |key: &str| {
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)",
                [key],
                |row| row.get::<_, bool>(0),
            )
            .map_err(err)
        };
        if completed(&checkpoint)? {
            return Ok(());
        }
        let first = format!("migration-v2-playlist:{}:0", playlist.id);
        if offset != 0 {
            let status = tx
                .query_row("SELECT value FROM settings WHERE key=?1", [&first], |row| {
                    row.get::<_, String>(0)
                })
                .optional()
                .map_err(err)?;
            match status.as_deref() {
                Some("complete") => {}
                Some(_) => return Ok(()),
                None => return Err("The first legacy playlist batch is missing".into()),
            }
        }
        crate::event_log::begin(&tx, "Migrate playlist", "automatic")?;
        if offset == 0 {
            let cover = playlist
                .cover
                .filter(|value| backup::valid_cover(Some(value)));
            let inserted = tx
                .execute(
                    "INSERT INTO playlists VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO NOTHING",
                    params![
                        playlist.id,
                        playlist.name,
                        playlist.pinned.unwrap_or(false),
                        cover.map(|v| v.to_string())
                    ],
                )
                .map_err(err)?;
            if inserted == 0 {
                tx.execute("INSERT INTO settings VALUES(?1,'skipped')", [&first])
                    .map_err(err)?;
                crate::event_log::finish(&tx)?;
                return tx.commit().map_err(err);
            }
        }
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1)",
                [&playlist.id],
                |row| row.get(0),
            )
            .map_err(err)?;
        if exists {
            for (index, track) in playlist.tracks.into_iter().enumerate() {
                let Ok(track) = canonical(legacy_metadata(track)) else {
                    continue;
                };
                let id = track.youtube_id.as_deref().unwrap();
                let removed: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM tracks WHERE youtube_id=?1 AND removed=1)",
                        [id],
                        |row| row.get(0),
                    )
                    .map_err(err)?;
                if removed {
                    continue;
                }
                let track = Self::upsert(&tx, track, false)?;
                Self::admit_to_collection(&tx, track.youtube_id.as_deref().unwrap())?;
                tx.execute(
                    "INSERT OR IGNORE INTO playlist_tracks VALUES(?1,?2,?3)",
                    params![playlist.id, track.youtube_id, offset + index as i64],
                )
                .map_err(err)?;
            }
        }
        crate::event_log::finish(&tx)?;
        tx.execute(
            "INSERT INTO settings(key,value) VALUES(?1,'complete')",
            [checkpoint],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }
    pub(crate) fn database(&self) -> &Database {
        &self.database
    }

    pub fn root(&self) -> &Path {
        self.database.root()
    }
    pub fn storage(&self) -> &MediaStorage {
        &self.storage
    }
    pub fn audio_cache(&self) -> AudioCache {
        let catalogue = self.clone();
        AudioCache::new(self.storage.clone(), move |id| {
            catalogue.remember_cache_source(id)
        })
    }
    pub(crate) fn connect(&self) -> Result<Connection> {
        self.database.connect()
    }
    pub async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(Self) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || f(this))
            .await
            .map_err(err)?
    }
    pub(crate) fn upsert(db: &Connection, mut track: Track, refresh: bool) -> Result<Track> {
        // IPC snapshots are not authoritative for provenance or previous suggestions.
        track.metadata = None;
        let mut track = canonical(track)?;
        let previous: Option<String> = db
            .query_row(
                "SELECT json FROM tracks WHERE youtube_id=?1",
                [&track.youtube_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if let Some(json) = previous {
            let mut saved: Track = serde_json::from_str(&json).map_err(err)?;
            let upgrade = (saved.is_cache_placeholder() && !track.is_cache_placeholder())
                || (track.music_metadata
                    && !saved.has_extracted_metadata()
                    && ((!saved.music_metadata_resolved && refresh) || !saved.music_metadata));
            if upgrade {
                metadata::refresh_source(&mut track, &mut saved);
            } else {
                track.title = saved.title;
                track.artist = saved.artist;
                track.album = saved.album;
                track.metadata = saved.metadata;
            }
            // Once a source title exists, only a Music lookup may upgrade it.
            if !upgrade {
                track.raw_title = saved.raw_title;
                track.music_metadata = saved.music_metadata;
                track.music_metadata_resolved = saved.music_metadata_resolved;
                track.music_title_available = saved.music_title_available;
            }
            if track.duration <= 0. || (!upgrade && saved.duration > 0.) {
                track.duration = saved.duration;
            }
            if track.cover_url.is_none() || (!upgrade && saved.cover_url.is_some()) {
                track.cover_url = saved.cover_url;
            }
        }
        db.execute("INSERT INTO tracks(youtube_id,json,title,artist,album,duration) VALUES(?1,?2,?3,?4,?5,?6)
          ON CONFLICT(youtube_id) DO UPDATE SET json=excluded.json,title=excluded.title,artist=excluded.artist,album=excluded.album,duration=excluded.duration",
          params![track.youtube_id,serde_json::to_string(&track).map_err(err)?,track.title,track.artist.as_deref().unwrap_or(""),track.album.as_deref().unwrap_or(""),track.duration]).map_err(err)?;
        Ok(track)
    }
    fn remember_cache_source(&self, id: &str) -> Result<()> {
        if self.get(id)?.is_none() {
            let track = serde_json::from_value(serde_json::json!({
                "id": format!("youtube:{id}"),
                "youtubeId": id,
                "source": "youtube",
                "title": id,
                "duration": 0
            }))
            .map_err(err)?;
            self.remember(track, "remember")?;
        }
        Ok(())
    }
    pub fn remember(&self, track: Track, action: &str) -> Result<Track> {
        self.remember_checked(track, action, None)
    }
    pub fn prepare_download(
        &self,
        track: Track,
        publication: &Publication,
        cancel: &tokio::sync::watch::Receiver<bool>,
    ) -> Result<i64> {
        let id = track.youtube_id.clone().ok_or("Missing YouTube ID")?;
        if publication.is_grouped() {
            let _guard = self.storage.lock_assets()?;
            publication.check(&self.connect()?)?;
            if *cancel.borrow() {
                return Err("Download cancelled".into());
            }
            return self
                .storage
                .generation(&id)?
                .ok_or("The track was removed".into());
        }
        self.remember_checked(track, "add", Some(cancel))?;
        self.storage
            .generation(&id)?
            .ok_or("The track was removed".into())
    }
    fn remember_checked(
        &self,
        track: Track,
        action: &str,
        cancel: Option<&tokio::sync::watch::Receiver<bool>>,
    ) -> Result<Track> {
        let _guard = self.storage.lock_assets()?;
        if cancel.is_some_and(|c| *c.borrow()) {
            return Err("Download cancelled".into());
        }
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        if action == "metadata" {
            let member: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM tracks WHERE youtube_id=?1 AND in_library=1)",
                    [track.youtube_id.as_deref().ok_or("Missing YouTube ID")?],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if !member {
                return Err("Add the track to Collections before editing its metadata".into());
            }
        }
        let requested = track.clone();
        if ["add", "favorite", "metadata"].contains(&action) {
            crate::history::begin(
                &tx,
                match action {
                    "add" => "Add to Collections",
                    "favorite" => "Change favorite",
                    _ => "Edit metadata",
                },
            )?;
        }
        let track = if action == "metadata" {
            let json: String = tx
                .query_row(
                    "SELECT json FROM tracks WHERE youtube_id=?1",
                    [&track.youtube_id],
                    |r| r.get(0),
                )
                .map_err(err)?;
            let mut current = serde_json::from_str(&json).map_err(err)?;
            metadata::manual_edit(&mut current, requested)?;
            current
        } else {
            Self::upsert(&tx, track, action == "remember")?
        };
        let id = track.youtube_id.as_deref().unwrap();
        match action {
            "add" => {
                tx.execute("UPDATE tracks SET in_library=1,removed=0,added=CASE WHEN in_library=0 OR removed=1 OR added=0 THEN ?2 ELSE added END WHERE youtube_id=?1",params![id,now()]).map_err(err)?;
            }
            "favorite" => {
                Self::admit_to_collection(&tx, id)?;
                tx.execute(
                    "UPDATE tracks SET favorite=1-favorite WHERE youtube_id=?1",
                    [id],
                )
                .map_err(err)?;
            }
            "recent" => {
                let played_at = now();
                tx.execute(
                    "UPDATE tracks SET recent=?2 WHERE youtube_id=?1",
                    params![id, played_at],
                )
                .map_err(err)?;
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                crate::audio_features::interaction(&tx, id, played_at)?;
            }
            "metadata" => {
                metadata::write_track(&tx, &track)?;
            }
            "remember" => {}
            _ => return Err("Unknown collection action".into()),
        }
        crate::history::finish(&tx)?;
        tx.commit().map_err(err)?;
        self.get(id)?.ok_or("Track not found".into())
    }
    pub(crate) fn admit_to_collection(db: &Connection, id: &str) -> Result<()> {
        db.execute(
            "UPDATE tracks SET in_library=1,removed=0,added=CASE WHEN in_library=0 OR removed=1 OR added=0 THEN ?2 ELSE added END
             WHERE youtube_id=?1 AND (in_library=0 OR removed=1)", params![id,now()],
        ).map_err(err)?;
        Ok(())
    }
    pub fn import(&self, tracks: Vec<ImportTrack>) -> Result<()> {
        self.import_tracks(tracks, false)
    }

    pub fn import_legacy_tracks(&self, tracks: Vec<ImportTrack>) -> Result<()> {
        self.import_tracks(tracks, true)
    }

    fn import_tracks(&self, tracks: Vec<ImportTrack>, legacy: bool) -> Result<()> {
        if tracks.len() > 250 {
            return Err("The migration batch is too large".into());
        }
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        if legacy && Self::legacy_migration_is_complete(&tx)? {
            return Ok(());
        }
        crate::event_log::begin(&tx, "Migrate Collections and Favorites", "automatic")?;
        for item in tracks {
            let Ok(track) = canonical(legacy_metadata(item.track)) else {
                continue;
            };
            if legacy {
                let id = track.youtube_id.as_deref().unwrap();
                let recorded = tx
                    .execute(
                        "INSERT OR IGNORE INTO settings(key,value) VALUES(?1,'complete')",
                        [format!("migration-v2-track:{id}")],
                    )
                    .map_err(err)?;
                if recorded == 0
                    || tx
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM tracks WHERE youtube_id=?1 AND removed=1)",
                            [id],
                            |row| row.get::<_, bool>(0),
                        )
                        .map_err(err)?
                {
                    continue;
                }
            }
            let track = Self::upsert(&tx, track, false)?;
            tx.execute("UPDATE tracks SET in_library=MAX(in_library,?2),favorite=MAX(favorite,?3),recent=MAX(recent,?4),added=CASE WHEN in_library=0 AND (?2 OR ?3) THEN ?5 ELSE added END WHERE youtube_id=?1",
              params![track.youtube_id,item.library || item.favorite,item.favorite,item.recent.unwrap_or(0),now()]).map_err(err)?;
        }
        crate::event_log::finish(&tx)?;
        tx.commit().map_err(err)
    }

    fn legacy_migration_is_complete(db: &Connection) -> Result<bool> {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key='migration-v2')",
            [],
            |row| row.get(0),
        )
        .map_err(err)
    }

    fn complete_legacy_migration(&self) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        tx.execute(
            "INSERT OR IGNORE INTO settings(key,value) VALUES('migration-v2','complete')",
            [],
        )
        .map_err(err)?;
        tx.execute(
            "DELETE FROM settings WHERE key GLOB 'migration-v2-track:*'",
            [],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }
    pub fn get(&self, id: &str) -> Result<Option<Track>> {
        self.get_on(&self.connect()?, id)
    }
    pub(crate) fn lookup<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<Option<Track>>> {
        self.lookup_on(&self.connect()?, ids)
    }

    /// Resolve a ranked list while dropping missing tracks without changing its order.
    pub(crate) fn existing_tracks_on<'a>(
        &self,
        db: &Connection,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<Track>> {
        Ok(self.lookup_on(db, ids)?.into_iter().flatten().collect())
    }

    pub(crate) fn lookup_on<'a>(
        &self,
        db: &Connection,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<Option<Track>>> {
        // Online results are zipped with these rows. Keep duplicates and missing IDs in place.
        let ids = ids.into_iter().collect::<Vec<_>>();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = db
            .prepare_cached(&format!(
                "SELECT {TRACK_COLUMNS} FROM json_each(?1) requested
             LEFT JOIN tracks ON tracks.youtube_id=requested.value
             LEFT JOIN assets ON assets.youtube_id=tracks.youtube_id
             ORDER BY requested.key"
            ))
            .map_err(err)?;
        let mut rows = statement
            .query([serde_json::to_string(&ids).map_err(err)?])
            .map_err(err)?;
        let mut tracks = Vec::with_capacity(ids.len());
        while let Some(row) = rows.next().map_err(err)? {
            tracks.push(self.read_track(row)?);
        }
        Ok(tracks)
    }
    fn get_on(&self, db: &Connection, id: &str) -> Result<Option<Track>> {
        let mut statement = db.prepare_cached(&format!(
            "SELECT {TRACK_COLUMNS} FROM tracks LEFT JOIN assets USING(youtube_id) WHERE youtube_id=?1"
        )).map_err(err)?;
        let mut rows = statement.query([id]).map_err(err)?;
        match rows.next().map_err(err)? {
            Some(row) => self.read_track(row),
            None => Ok(None),
        }
    }
    fn read_track(&self, row: &rusqlite::Row<'_>) -> Result<Option<Track>> {
        let Some(json) = row.get::<_, Option<String>>(0).map_err(err)? else {
            return Ok(None);
        };
        let mut track: Track = serde_json::from_str(&json).map_err(err)?;
        track.in_library = row.get(1).map_err(err)?;
        track.is_favorite = Some(row.get(2).map_err(err)?);
        track.date_added = Some(row.get(3).map_err(err)?);
        if let Some(json) = row.get::<_, Option<String>>(4).map_err(err)?
            && let Some(asset) =
                Asset::from_catalogue(track.youtube_id.as_deref().unwrap_or(""), &json)
            && let Some((asset, path)) = self.storage.available_file(asset)
        {
            track.file_path = Some(path.to_string_lossy().into());
            track.format = Some(asset.extension);
            track.file_size = Some(asset.bytes);
            track.downloaded = asset.pinned;
        }
        Ok(Some(track))
    }
    pub fn library_counts(&self) -> Result<[i64; 4]> {
        self.connect()?
            .query_row(
                "SELECT count(*) FILTER (WHERE recent>0),
                        count(*) FILTER (WHERE in_library=1),
                        count(*) FILTER (WHERE favorite=1),
                        count(*) FILTER (WHERE in_library=1 AND youtube_id IN
                            (SELECT youtube_id FROM assets WHERE pinned=1))
                 FROM tracks",
                [],
                |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?]),
            )
            .map_err(err)
    }

    pub fn title_languages(&self) -> Result<Vec<String>> {
        let db = self.connect()?;
        let mut statement = db
            .prepare(
                "SELECT DISTINCT trim(item.value->>'textLanguage') COLLATE NOCASE
             FROM tracks, json_each(tracks.json, '$.metadata.titles') item
             WHERE in_library=1 AND removed=0 AND trim(item.value->>'textLanguage') <> ''
             ORDER BY 1",
            )
            .map_err(err)?;
        statement
            .query_map([], |row| row.get(0))
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)
    }
    pub fn query(&self, q: Query) -> Result<Page> {
        let mut bindings = Vec::<String>::new();
        let scope = if let Some(id) = q.playlist_id.as_ref() {
            bindings.push(id.clone());
            "youtube_id IN (SELECT youtube_id FROM playlist_tracks WHERE playlist_id=?1)"
                .to_string()
        } else {
            match q.scope.as_deref() {
                Some("favorites") => "favorite=1",
                Some("recent") => "recent>0",
                Some("all") => "(in_library=1 OR recent>0 OR favorite=1)",
                _ => "in_library=1",
            }
            .to_string()
        };
        let scope = if q.offline_only.unwrap_or(false) {
            format!("{scope} AND youtube_id IN (SELECT youtube_id FROM assets WHERE pinned=1)")
        } else {
            scope
        };
        let needle = q
            .search
            .as_deref()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(500)
            .collect::<String>()
            .to_lowercase();
        let condition = if needle.is_empty() {
            scope
        } else {
            bindings.push(needle);
            format!(
                "{scope} AND tracks.rowid IN (SELECT rowid FROM search
                 WHERE catalogue_contains(?{}, title, artist, album))",
                bindings.len()
            )
        };
        let mut order = if q.playlist_id.is_some() {
            "(SELECT position FROM playlist_tracks WHERE playlist_tracks.youtube_id=tracks.youtube_id AND playlist_id=?1)"
        } else if q.scope.as_deref() == Some("recent") {
            "recent"
        } else {
            match q.sort.as_deref() {
                Some("added") if q.offline_only == Some(true) => {
                    "(SELECT accessed FROM assets WHERE assets.youtube_id=tracks.youtube_id)"
                }
                Some("added") if q.scope.as_deref() == Some("favorites") => "favorite_added",
                Some("added") => "added",
                Some("artist") => "artist COLLATE NOCASE",
                Some("album") => "album COLLATE NOCASE",
                Some("duration") => "duration",
                _ => "title COLLATE NOCASE",
            }
        };
        let direction = if q.descending.unwrap_or(false) || q.scope.as_deref() == Some("recent") {
            "DESC"
        } else {
            "ASC"
        };
        let offset = q.offset.unwrap_or(0);
        let limit = q.limit.unwrap_or(200).clamp(1, 200);
        // Keep the count, page and asset flags on the same WAL snapshot.
        let mut connection = self.connect()?;
        if q.search
            .as_ref()
            .is_some_and(|value| !value.trim().is_empty())
        {
            // SQLite lower() only folds ASCII. Search the indexed text, including aliases,
            // without interpreting punctuation as FTS syntax or LIKE wildcards.
            connection
                .create_scalar_function(
                    "catalogue_contains",
                    4,
                    rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
                    |ctx| {
                        let needle = ctx.get_raw(0).as_str().unwrap_or_default();
                        Ok((1..=3).any(|index| {
                            ctx.get_raw(index).as_str().is_ok_and(|value| {
                                if value.is_ascii() && needle.is_ascii() {
                                    value
                                        .as_bytes()
                                        .windows(needle.len())
                                        .any(|part| part.eq_ignore_ascii_case(needle.as_bytes()))
                                } else {
                                    value.to_lowercase().contains(needle)
                                }
                            })
                        }))
                    },
                )
                .map_err(err)?;
        }
        let db = connection.transaction().map_err(err)?;
        let total = db
            .query_row(
                &format!("SELECT count(*) FROM tracks WHERE {condition}"),
                rusqlite::params_from_iter(&bindings),
                |r| r.get::<_, i64>(0),
            )
            .map_err(err)?;
        let localized_order;
        if order == "title COLLATE NOCASE"
            && let Some(language) = q.title_language.as_deref().map(str::trim)
            && !language.eq_ignore_ascii_case("original")
        {
            let preferred = bindings.len() + 1;
            bindings.push(language.to_lowercase());
            let fallback = bindings.len() + 1;
            bindings.push(
                q.title_fallback_language
                    .as_deref()
                    .unwrap_or("original")
                    .trim()
                    .to_lowercase(),
            );
            localized_order = localized_title_order(preferred, fallback);
            order = &localized_order;
        }
        let mut statement = db.prepare(&format!(
            "SELECT {TRACK_COLUMNS} FROM tracks LEFT JOIN assets USING(youtube_id)
             WHERE {condition} ORDER BY {order} {direction},youtube_id LIMIT {limit} OFFSET {offset}"
        )).map_err(err)?;
        let mut rows = statement
            .query(rusqlite::params_from_iter(&bindings))
            .map_err(err)?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next().map_err(err)? {
            tracks.push(self.read_track(row)?.ok_or("Catalogue track missing")?);
        }
        Ok(Page {
            tracks,
            total: total as u64,
            offset,
        })
    }
    pub fn automatic_download_candidates(
        &self,
        scope: AutomaticDownloadScope,
        after: Option<String>,
    ) -> Result<Vec<Track>> {
        if let Some(id) = &after {
            crate::models::validate_youtube_id(id)?;
        }
        let db = self.connect()?;
        let mut statement = db
            .prepare(&format!(
                "SELECT json,favorite,added FROM tracks
             WHERE {} AND youtube_id>?1 AND NOT EXISTS(
                 SELECT 1 FROM assets WHERE assets.youtube_id=tracks.youtube_id AND pinned=1
             )
             ORDER BY youtube_id LIMIT 100",
                scope.condition()
            ))
            .map_err(err)?;
        let rows = statement
            .query_map([after.unwrap_or_default()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(err)?;
        rows.map(|row| {
            let (json, favorite, added) = row.map_err(err)?;
            // The transfer resolves cache reuse itself. The scan needs only catalogue data.
            let mut track: Track = serde_json::from_str(&json).map_err(err)?;
            track.in_library = true;
            track.is_favorite = Some(favorite);
            track.date_added = Some(added);
            Ok(track)
        })
        .collect()
    }
    pub fn prepare_automatic_download(
        &self,
        id: &str,
        scope: AutomaticDownloadScope,
    ) -> Result<i64> {
        self.connect()?
            .query_row(
                &format!(
                    "SELECT generation FROM tracks WHERE youtube_id=?1 AND {}",
                    scope.condition()
                ),
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(err)?
            .ok_or_else(|| {
                "Download cancelled because the track is outside the automatic download scope"
                    .into()
            })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistArtwork {
    id: String,
    youtube_id: String,
    title: String,
    cover_url: Option<String>,
    has_local_cover: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSummary {
    id: String,
    name: String,
    pinned: bool,
    cover: Option<serde_json::Value>,
    tracks: Vec<Track>,
    track_count: i64,
    total_duration: f64,
    artwork: Option<PlaylistArtwork>,
}
impl Catalogue {
    pub fn playlist_catalogue(&self) -> Result<Vec<PlaylistSummary>> {
        Self::playlist_catalogue_on(&self.connect()?)
    }

    fn playlist_catalogue_on(db: &Connection) -> Result<Vec<PlaylistSummary>> {
        // Pick the same first occurrence as playlist_tracks_snapshot, including
        // ties introduced by sync. Artwork must also work during upgrades,
        // when a track can still contain a legacy metadata document.
        let mut statement = db
            .prepare(&format!(
                "WITH summaries AS (
                    SELECT p.rowid AS seq,p.id,p.name,p.pinned,p.cover,
                           count(t.youtube_id) AS size,coalesce(sum(t.duration),0) AS duration,
                           (SELECT r2.youtube_id FROM playlist_tracks r2
                            JOIN tracks t2 USING(youtube_id)
                            LEFT JOIN assets USING(youtube_id)
                            WHERE r2.playlist_id=p.id AND (
                                nullif(json_extract(t2.json,'$.coverUrl'),'') IS NOT NULL OR
                                {LOCAL_COVER_SQL}
                            )
                            ORDER BY r2.position,r2.youtube_id LIMIT 1) AS artwork_id
                    FROM playlists p
                    LEFT JOIN playlist_tracks r ON r.playlist_id=p.id
                    LEFT JOIN tracks t USING(youtube_id)
                    GROUP BY p.id
                )
                SELECT s.id,s.name,s.pinned,s.cover,s.size,s.duration,s.artwork_id,
                       coalesce(nullif(json_extract(tracks.json,'$.rawTitle'),''),tracks.title),
                       json_extract(tracks.json,'$.coverUrl'),coalesce({LOCAL_COVER_SQL},0)
                FROM summaries s
                LEFT JOIN tracks ON tracks.youtube_id=s.artwork_id
                LEFT JOIN assets USING(youtube_id)
                ORDER BY s.seq"
            ))
            .map_err(err)?;
        let mut rows = statement.query([]).map_err(err)?;
        let mut summaries = Vec::new();
        while let Some(row) = rows.next().map_err(err)? {
            let cover: Option<String> = row.get(3).map_err(err)?;
            let artwork = match row.get::<_, Option<String>>(6).map_err(err)? {
                Some(youtube_id) => Some(PlaylistArtwork {
                    id: format!("youtube:{youtube_id}"),
                    youtube_id,
                    title: row.get(7).map_err(err)?,
                    cover_url: row.get(8).map_err(err)?,
                    has_local_cover: row.get(9).map_err(err)?,
                }),
                None => None,
            };
            summaries.push(PlaylistSummary {
                id: row.get(0).map_err(err)?,
                name: row.get(1).map_err(err)?,
                pinned: row.get(2).map_err(err)?,
                cover: backup::read_cover(cover.as_deref()),
                tracks: vec![],
                track_count: row.get(4).map_err(err)?,
                total_duration: row.get(5).map_err(err)?,
                artwork,
            });
        }
        Ok(summaries)
    }

    pub fn playlist_mutate(
        &self,
        id: &str,
        action: &str,
        name: Option<String>,
        cover: Option<serde_json::Value>,
    ) -> Result<Vec<PlaylistSummary>> {
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        if id.is_empty() || id.len() > 200 {
            return Err("Invalid playlist ID".into());
        }
        crate::history::begin(
            &tx,
            match action {
                "create" => "Create playlist",
                "rename" => "Rename playlist",
                "delete" => "Delete playlist",
                "pin" => "Pin playlist",
                "cover" => "Change playlist cover",
                _ => return Err("Invalid playlist action".into()),
            },
        )?;
        let affected = match action {
            "create" | "rename" => {
                let name = name.unwrap_or_default().trim().to_string();
                if name.is_empty() || name.chars().count() > 200 {
                    return Err("Invalid playlist name".into());
                }
                if action == "create" {
                    tx.execute(
                        "INSERT INTO playlists VALUES(?1,?2,0,NULL)",
                        params![id, name],
                    )
                } else {
                    tx.execute(
                        "UPDATE playlists SET name=?2 WHERE id=?1",
                        params![id, name],
                    )
                }
            }
            "pin" => tx.execute("UPDATE playlists SET pinned=1-pinned WHERE id=?1", [id]),
            "cover" => {
                let cover = cover.filter(|value| !value.is_null());
                if !backup::valid_cover(cover.as_ref()) {
                    return Err("Invalid playlist cover".into());
                }
                tx.execute(
                    "UPDATE playlists SET cover=?2 WHERE id=?1",
                    params![id, cover.map(|v| v.to_string())],
                )
            }
            "delete" => tx.execute("DELETE FROM playlists WHERE id=?1", [id]),
            _ => return Err("Invalid playlist action".into()),
        }
        .map_err(err)?;
        if affected == 0 {
            return Err("Playlist not found".into());
        }
        crate::history::finish(&tx)?;
        let summary = Self::playlist_catalogue_on(&tx)?;
        tx.commit().map_err(err)?;
        Ok(summary)
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub pinned: Option<bool>,
    pub cover: Option<serde_json::Value>,
    pub tracks: Vec<Track>,
}

#[cfg(test)]
#[test]
fn batch_lookup_keeps_input_order_duplicates_and_missing_tracks() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    let ids = ["abcdefghij0", "abcdefghij1", "abcdefghij2"];
    for id in &ids[..2] {
        let track = serde_json::from_value(serde_json::json!({
            "id": format!("youtube:{id}"), "youtubeId":id, "title":id,
            "source":"youtube", "duration":30
        }))
        .unwrap();
        catalogue.remember(track, "add").unwrap();
    }
    let requested = [ids[1], ids[2], ids[0], ids[1]];
    let found = catalogue.lookup(requested).unwrap();
    let sources = found
        .iter()
        .map(|item| item.as_ref().and_then(|t| t.youtube_id.as_deref()))
        .collect::<Vec<_>>();
    assert_eq!(sources, [Some(ids[1]), None, Some(ids[0]), Some(ids[1])]);
    assert!(catalogue.lookup([]).unwrap().is_empty());
    let existing = catalogue
        .existing_tracks_on(&catalogue.connect().unwrap(), requested)
        .unwrap();
    assert_eq!(
        existing
            .iter()
            .map(|track| track.title.as_str())
            .collect::<Vec<_>>(),
        [ids[1], ids[0], ids[1]]
    );
}

#[cfg(test)]
#[test]
fn title_languages_cover_the_collection_without_duplicates() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    let db = catalogue.connect().unwrap();
    for (id, member, language) in [
        ("one", true, "Japanese"),
        ("two", true, " japanese "),
        ("three", true, "Latin"),
        ("four", false, "Arabic"),
        ("five", true, ""),
    ] {
        let json = serde_json::json!({"metadata":{"titles":[{"textLanguage":language}]}});
        db.execute(
            "INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library)
             VALUES(?1,?2,'','','',0,?3)",
            rusqlite::params![id, json.to_string(), member],
        )
        .unwrap();
    }
    assert_eq!(catalogue.title_languages().unwrap(), ["Japanese", "Latin"]);
}

#[cfg(test)]
#[test]
fn membership_dates_migrate_once_and_follow_favorite_changes() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE tracks(youtube_id TEXT PRIMARY KEY, added INTEGER, favorite INTEGER);
        INSERT INTO tracks VALUES('old',42,1);",
    )
    .unwrap();
    install_membership_dates(&mut db).unwrap();
    let date = |db: &Connection| {
        db.query_row("SELECT favorite_added FROM tracks", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap()
    };
    assert_eq!(date(&db), 42);
    db.execute("UPDATE tracks SET favorite=0", []).unwrap();
    assert_eq!(date(&db), 0);
    db.execute("UPDATE tracks SET favorite=1", []).unwrap();
    let marked = date(&db);
    assert!(marked > 42);
    db.execute("UPDATE tracks SET favorite=1", []).unwrap();
    install_membership_dates(&mut db).unwrap();
    assert_eq!(date(&db), marked);
}

#[cfg(test)]
#[test]
fn date_sort_uses_membership_favorite_or_offline_publication_time() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    let db = catalogue.connect().unwrap();
    for (id, added, favorite, downloaded) in [
        ("abcdefghijk", 1, 3, 2),
        ("abcdefghijl", 2, 1, 3),
        ("abcdefghijm", 3, 2, 1),
    ] {
        let json = serde_json::json!({"id":format!("youtube:{id}"),"youtubeId":id,"title":id,"duration":1,"source":"youtube"});
        db.execute("INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library,favorite,added,favorite_added)
            VALUES(?1,?2,?1,'','',1,1,1,?3,?4)", params![id,json.to_string(),added,favorite]).unwrap();
        db.execute(
            "INSERT INTO assets VALUES(?1,'{}',?2,1)",
            params![id, downloaded],
        )
        .unwrap();
    }
    for (scope, offline, expected) in [
        ("library", false, "abcdefghijm"),
        ("favorites", false, "abcdefghijk"),
        ("library", true, "abcdefghijl"),
    ] {
        let page = catalogue
            .query(Query {
                scope: Some(scope.into()),
                sort: Some("added".into()),
                descending: Some(true),
                offline_only: Some(offline),
                limit: Some(1),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.tracks[0].title, expected);
    }
}

#[cfg(test)]
#[test]
fn library_counts_include_recent_plays_outside_collections() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    let db = catalogue.connect().unwrap();
    db.execute_batch(
        "INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library,recent,favorite)
         VALUES ('one','{}','','','',0,1,0,1), ('two','{}','','','',0,0,1,0);",
    )
    .unwrap();
    assert_eq!(catalogue.library_counts().unwrap(), [1, 1, 1, 0]);
}
