//! Canonical YouTube catalogue and immutable, app-owned audio assets.
//! All public async operations run disk/SQLite work on the blocking pool.
use crate::models::{AudioSource, Track};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
pub fn source_key(id: &str) -> String {
    format!("{:x}", Sha256::digest(id.as_bytes()))
}

fn migrate_track_metadata(db: &mut Connection) -> Result<()> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    let fields = ["albumArtist", "genre", "year", "trackNumber", "discNumber"];
    let paths = fields.map(|field| format!("'$.{field}'")).join(",");
    // Old Undo commands contain historical JSON. Enforce the current metadata shape
    // at the storage boundary too, without discarding the inverse journal.
    for (name, action) in [("insert", "INSERT"), ("update", "UPDATE OF json")] {
        let condition = fields
            .iter()
            .map(|field| format!("json_type(NEW.json,'$.{field}') IS NOT NULL"))
            .collect::<Vec<_>>()
            .join(" OR ");
        tx.execute_batch(&format!(
            "CREATE TRIGGER IF NOT EXISTS tracks_metadata_{name} AFTER {action} ON tracks
             WHEN {condition} BEGIN
             UPDATE tracks SET json=json_remove(NEW.json,{paths}) WHERE youtube_id=NEW.youtube_id;
             END;"
        ))
        .map_err(err)?;
    }
    let version: i64 = tx
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(err)?;
    if version < 5 {
        let condition = fields
            .iter()
            .map(|field| format!("json_type(json,'$.{field}') IS NOT NULL"))
            .collect::<Vec<_>>()
            .join(" OR ");
        tx.execute_batch(&format!(
            "UPDATE tracks SET json=json_remove(json,{paths}) WHERE {condition};"
        ))
        .map_err(err)?;
        tx.pragma_update(None, "user_version", 5).map_err(err)?;
    }
    tx.commit().map_err(err)
}

pub fn canonical(mut track: Track) -> Result<Track> {
    let id = track
        .youtube_id
        .as_deref()
        .ok_or("Track harus memiliki ID YouTube")?;
    crate::online::video_url(id)?;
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
    track.file_path = None;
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
pub struct Library {
    root: Arc<PathBuf>,
    download_group: Option<String>,
    // Serializes asset publication, deletion and generation checks across cache/downloads.
    pub(crate) assets: Arc<Mutex<()>>,
    pub(crate) audit: Arc<Mutex<Option<crate::storage_audit::AuditJob>>>,
}
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    pub playlist_id: Option<String>,
    pub scope: Option<String>,
    pub search: Option<String>,
    pub sort: Option<String>,
    pub descending: Option<bool>,
    pub offset: Option<u32>,
    pub limit: Option<u32>,
    pub offline_only: Option<bool>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub tracks: Vec<Track>,
    pub total: u64,
    pub offset: u32,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub youtube_id: String,
    pub sha256: String,
    pub extension: String,
    pub content_type: String,
    pub bytes: u64,
    pub pinned: bool,
    pub cover: Option<String>,
}
impl Asset {
    pub(crate) fn valid(&self) -> bool {
        crate::online::video_url(&self.youtube_id).is_ok()
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && ["m4a", "webm", "opus", "ogg", "mp3", "flac", "wav"]
                .contains(&self.extension.as_str())
            && self.bytes > 0
            && self
                .cover
                .as_deref()
                .is_none_or(|s| ["cover.jpg", "cover.png"].contains(&s))
    }
}
pub(crate) fn write_manifest(directory: &Path, asset: &Asset) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(directory).map_err(err)?;
    temp.write_all(serde_json::to_string_pretty(asset).map_err(err)?.as_bytes())
        .map_err(err)?;
    temp.as_file().sync_all().map_err(err)?;
    temp.persist(directory.join("manifest.json")).map_err(err)?;
    Ok(())
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportTrack {
    pub track: Track,
    pub library: bool,
    pub favorite: bool,
    pub recent: Option<i64>,
}

impl Library {
    pub fn new(root: &Path) -> Result<Self> {
        fs::create_dir_all(root.join("data")).map_err(err)?;
        fs::create_dir_all(root.join("downloads/youtube")).map_err(err)?;
        fs::create_dir_all(root.join("staging")).map_err(err)?;
        crate::catalogue_backups::before_migration(root, 5)?;
        let library = Self {
            root: Arc::new(root.to_path_buf()),
            download_group: None,
            assets: Arc::default(),
            audit: Arc::default(),
        };
        let mut db = library.connect()?;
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
          CREATE INDEX IF NOT EXISTS recent_tracks ON tracks(recent DESC);
          CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(youtube_id UNINDEXED,title,artist,album,tokenize='unicode61 remove_diacritics 2');
          CREATE TRIGGER IF NOT EXISTS tracks_insert AFTER INSERT ON tracks BEGIN
            INSERT INTO search(rowid,youtube_id,title,artist,album) VALUES(new.rowid,new.youtube_id,new.title,new.artist,new.album); END;
          CREATE TRIGGER IF NOT EXISTS tracks_update AFTER UPDATE OF title,artist,album ON tracks BEGIN
            DELETE FROM search WHERE rowid=old.rowid;
            INSERT INTO search(rowid,youtube_id,title,artist,album) VALUES(new.rowid,new.youtube_id,new.title,new.artist,new.album); END;
          CREATE TABLE IF NOT EXISTS assets(youtube_id TEXT PRIMARY KEY COLLATE BINARY, json TEXT NOT NULL, accessed INTEGER NOT NULL, pinned INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS cleanup(path TEXT PRIMARY KEY);
          CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS playlists(id TEXT PRIMARY KEY,name TEXT NOT NULL,pinned INTEGER NOT NULL,cover TEXT);
          CREATE TABLE IF NOT EXISTS playlist_tracks(playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            youtube_id TEXT NOT NULL REFERENCES tracks(youtube_id),position INTEGER NOT NULL,
            PRIMARY KEY(playlist_id,youtube_id));
          CREATE INDEX IF NOT EXISTS playlist_order ON playlist_tracks(playlist_id,position);
          CREATE INDEX IF NOT EXISTS playlist_source ON playlist_tracks(youtube_id);").map_err(err)?;
        // Membership is enforced here for both normal mutations and legacy import paths.
        // Upgrade once; restarting must never resurrect tracks explicitly removed later.
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(err)?;
        if version < 2 {
            db.execute_batch(
                "BEGIN IMMEDIATE;
              UPDATE tracks SET in_library=1,removed=0,
                added=CASE WHEN added=0 THEN unixepoch()*1000 ELSE added END
                WHERE in_library=0 AND (favorite=1
                  OR youtube_id IN (SELECT youtube_id FROM playlist_tracks)
                  OR youtube_id IN (SELECT youtube_id FROM assets WHERE pinned=1));
              CREATE TRIGGER favorite_library AFTER UPDATE OF favorite ON tracks
                WHEN new.favorite=1 AND (new.in_library=0 OR new.removed=1) BEGIN
                UPDATE tracks SET in_library=1,removed=0,
                  added=CASE WHEN added=0 THEN unixepoch()*1000 ELSE added END
                  WHERE youtube_id=new.youtube_id;
              END;
              CREATE TRIGGER playlist_library AFTER INSERT ON playlist_tracks BEGIN
                UPDATE tracks SET in_library=1,removed=0,
                  added=CASE WHEN added=0 THEN unixepoch()*1000 ELSE added END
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
        crate::history::install(&mut db)?;
        migrate_track_metadata(&mut db)?;
        library.recover_pending_undo()?;
        library.retry_cleanup()?;
        // Abandoned incomplete transfers are never library assets.
        for entry in fs::read_dir(root.join("staging")).map_err(err)?.flatten() {
            if entry.metadata().is_ok_and(|m| {
                m.is_file()
                    && m.modified()
                        .ok()
                        .and_then(|t| SystemTime::now().duration_since(t).ok())
                        .is_some_and(|age| age > Duration::from_secs(7200))
            }) {
                let _ = fs::remove_file(entry.path());
            }
        }
        library.prune_undo_files()?;
        Ok(library)
    }
    pub fn start_maintenance(&self) {
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            // Startup backup is asynchronous; large exports must not delay the first frame.
            let _ = library.run(|db| db.automatic_backup("daily", false)).await;
            let mut next_backup_check = std::time::Instant::now();
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                let _ = library
                    .run(|db| {
                        let _guard = db.assets.lock().map_err(err)?;
                        db.prune_undo_files()?;
                        db.retry_cleanup()
                    })
                    .await;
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
            if crate::online::video_url(&id).is_err()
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
            if self.get(&id)?.is_none() {
                self.remember(serde_json::from_value(serde_json::json!({"id":format!("youtube:{id}"),"youtubeId":id,"source":"youtube","title":id,"duration":0})).map_err(err)?,"remember")?;
            }
            if let Some(generation) = self.generation(&id)? {
                self.publish(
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
        crate::audio_cache::AudioCache::evict(
            self,
            crate::audio_cache::AudioCache::options(&self.connect()?)?,
        )
    }
    pub fn migrate_playlist(&self, playlist: Playlist, offset: usize) -> Result<()> {
        if playlist.tracks.len() > 200 {
            return Err("Batch playlist terlalu besar".into());
        }
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        if offset == 0 {
            tx.execute("INSERT INTO playlists VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET name=excluded.name,pinned=excluded.pinned,cover=excluded.cover",params![playlist.id,playlist.name,playlist.pinned.unwrap_or(false),playlist.cover.map(|v|v.to_string())]).map_err(err)?;
            tx.execute(
                "DELETE FROM playlist_tracks WHERE playlist_id=?1",
                [&playlist.id],
            )
            .map_err(err)?;
        }
        for (index, track) in playlist.tracks.into_iter().enumerate() {
            let Ok(track) = canonical(legacy_metadata(track)) else {
                continue;
            };
            let track = Self::upsert(&tx, track, false)?;
            tx.execute(
                "INSERT OR IGNORE INTO playlist_tracks VALUES(?1,?2,?3)",
                params![playlist.id, track.youtube_id, (offset + index) as i64],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub(crate) fn connect(&self) -> Result<Connection> {
        let db = Connection::open(self.root.join("data/local.db")).map_err(err)?;
        db.busy_timeout(Duration::from_secs(10)).map_err(err)?;
        db.execute_batch("PRAGMA foreign_keys=ON;").map_err(err)?;
        Ok(db)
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
    pub(crate) fn upsert(db: &Connection, track: Track, refresh: bool) -> Result<Track> {
        let mut track = canonical(track)?;
        let previous: Option<(String, bool)> = db
            .query_row(
                "SELECT json,edited FROM tracks WHERE youtube_id=?1",
                [&track.youtube_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        if let Some((json, edited)) = previous {
            let saved: Track = serde_json::from_str(&json).map_err(err)?;
            let upgrade = track.music_metadata && (refresh || !saved.music_metadata);
            if edited || !upgrade {
                track.title = saved.title;
                track.artist = saved.artist;
                track.album = saved.album;
            }
            // Only a Music lookup may upgrade the source title. Stale UI snapshots
            // and personal edits must never overwrite it (including after an edit).
            if !upgrade {
                track.raw_title = saved.raw_title;
            }
            track.music_metadata |= saved.music_metadata;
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
    pub fn remember(&self, track: Track, action: &str) -> Result<Track> {
        self.remember_checked(track, action, None)
    }
    pub fn with_download_group(mut self, group: Option<String>) -> Result<Self> {
        if group
            .as_ref()
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_err())
        {
            return Err("Invalid download group".into());
        }
        self.download_group = group;
        Ok(self)
    }
    fn check_download_group(&self, db: &Connection) -> Result<()> {
        if let Some(id) = &self.download_group
            && !db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM undo_events WHERE id=?1 AND created>=?2)",
                    params![id, now() - 86_400_000],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(err)?
        {
            return Err("Unduhan dibatalkan: tindakan telah di-Undo atau kedaluwarsa".into());
        }
        Ok(())
    }
    pub fn prepare_download(
        &self,
        track: Track,
        cancel: &tokio::sync::watch::Receiver<bool>,
    ) -> Result<i64> {
        let id = track
            .youtube_id
            .clone()
            .ok_or("ID YouTube tidak tersedia")?;
        if self.download_group.is_some() {
            let _guard = self.assets.lock().map_err(err)?;
            self.check_download_group(&self.connect()?)?;
            if *cancel.borrow() {
                return Err("Unduhan dibatalkan".into());
            }
            return self.generation(&id)?.ok_or("Track telah dihapus".into());
        }
        self.remember_checked(track, "add", Some(cancel))?;
        self.generation(&id)?.ok_or("Track telah dihapus".into())
    }
    fn remember_checked(
        &self,
        track: Track,
        action: &str,
        cancel: Option<&tokio::sync::watch::Receiver<bool>>,
    ) -> Result<Track> {
        let _guard = self.assets.lock().map_err(err)?;
        if cancel.is_some_and(|c| *c.borrow()) {
            return Err("Unduhan dibatalkan".into());
        }
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        if action == "metadata" {
            let member: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM tracks WHERE youtube_id=?1 AND in_library=1)",
                    [track
                        .youtube_id
                        .as_deref()
                        .ok_or("ID YouTube tidak tersedia")?],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if !member {
                return Err("Tambahkan lagu ke Collections sebelum mengedit metadata".into());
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
            serde_json::from_str(&json).map_err(err)?
        } else {
            track
        };
        let mut track = Self::upsert(&tx, track, action == "remember")?;
        if action == "metadata" {
            // Whitelist editable catalogue fields; raw source/technical data stay native.
            track.title = requested.title;
            track.artist = requested
                .artist
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            track.album = requested.album;
        }
        let id = track.youtube_id.as_deref().unwrap();
        match action {
            "add" => {
                tx.execute("UPDATE tracks SET in_library=1,removed=0,added=CASE WHEN added=0 THEN ?2 ELSE added END WHERE youtube_id=?1",params![id,now()]).map_err(err)?;
            }
            "favorite" => {
                tx.execute(
                    "UPDATE tracks SET favorite=1-favorite WHERE youtube_id=?1",
                    [id],
                )
                .map_err(err)?;
            }
            "recent" => {
                tx.execute(
                    "UPDATE tracks SET recent=?2 WHERE youtube_id=?1",
                    params![id, now()],
                )
                .map_err(err)?;
            }
            "metadata" => {
                tx.execute("UPDATE tracks SET edited=1,json=?2,title=?3,artist=?4,album=?5,duration=?6 WHERE youtube_id=?1",params![id,serde_json::to_string(&track).map_err(err)?,track.title,track.artist.as_deref().unwrap_or(""),track.album.as_deref().unwrap_or(""),track.duration]).map_err(err)?;
            }
            "remember" => {}
            _ => return Err("Aksi library tidak dikenal".into()),
        }
        crate::history::finish(&tx)?;
        tx.commit().map_err(err)?;
        self.get(id)?.ok_or("Track tidak ditemukan".into())
    }
    pub fn import(&self, tracks: Vec<ImportTrack>) -> Result<()> {
        if tracks.len() > 250 {
            return Err("Batch migrasi terlalu besar".into());
        }
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        for item in tracks {
            let Ok(track) = canonical(legacy_metadata(item.track)) else {
                continue;
            };
            let track = Self::upsert(&tx, track, false)?;
            tx.execute("UPDATE tracks SET in_library=MAX(in_library,?2),favorite=MAX(favorite,?3),recent=MAX(recent,?4),added=CASE WHEN added=0 THEN ?5 ELSE added END WHERE youtube_id=?1",
              params![track.youtube_id,item.library,item.favorite,item.recent.unwrap_or(0),now()]).map_err(err)?;
        }
        tx.commit().map_err(err)
    }
    pub fn get(&self, id: &str) -> Result<Option<Track>> {
        let db = self.connect()?;
        db.query_row(
            "SELECT json,in_library,favorite,added FROM tracks WHERE youtube_id=?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()
        .map_err(err)?
        .map(|(json, member, favorite, added)| self.decorate(&db, &json, member, favorite, added))
        .transpose()
    }
    fn decorate(
        &self,
        db: &Connection,
        json: &str,
        member: bool,
        favorite: bool,
        added: i64,
    ) -> Result<Track> {
        let mut track: Track = serde_json::from_str(json).map_err(err)?;
        track.in_library = member;
        track.is_favorite = Some(favorite);
        track.date_added = Some(added);
        if let Some(asset) = Self::asset_on(db, track.youtube_id.as_deref().unwrap_or(""))? {
            let path = self
                .asset_dir(&asset.youtube_id)
                .join(format!("{}.{}", asset.sha256, asset.extension));
            if fs::metadata(&path).is_ok_and(|m| m.len() == asset.bytes) {
                track.file_path = Some(path.to_string_lossy().into());
                track.format = Some(asset.extension);
                track.file_size = Some(asset.bytes);
                track.downloaded = asset.pinned;
            }
        }
        Ok(track)
    }
    pub fn available_audio_ids(&self) -> Result<Vec<String>> {
        let db = self.connect()?;
        let mut statement = db.prepare("SELECT json FROM assets").map_err(err)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(err)?;
        let mut ids = Vec::new();
        for row in rows {
            let Ok(asset) = serde_json::from_str::<Asset>(&row.map_err(err)?) else {
                continue;
            };
            if !asset.valid() {
                continue;
            }
            let path = self
                .asset_dir(&asset.youtube_id)
                .join(format!("{}.{}", asset.sha256, asset.extension));
            if std::fs::metadata(path).is_ok_and(|file| file.is_file() && file.len() == asset.bytes)
            {
                ids.push(asset.youtube_id);
            }
        }
        Ok(ids)
    }
    pub fn query(&self, q: Query) -> Result<Page> {
        let db = self.connect()?;
        let mut bindings = Vec::<String>::new();
        let scope = if let Some(id) = q.playlist_id.as_ref() {
            bindings.push(id.clone());
            "youtube_id IN (SELECT youtube_id FROM playlist_tracks WHERE playlist_id=?1)"
                .to_string()
        } else {
            match q.scope.as_deref() {
                Some("favorites") => "favorite=1",
                Some("recent") => "recent>0",
                _ => "in_library=1",
            }
            .to_string()
        };
        let scope = if q.offline_only.unwrap_or(false) {
            format!("{scope} AND youtube_id IN (SELECT youtube_id FROM assets WHERE pinned=1)")
        } else {
            scope
        };
        let terms = q
            .search
            .unwrap_or_default()
            .chars()
            .take(500)
            .collect::<String>();
        let fts = terms
            .split_whitespace()
            .map(|s| format!("\"{}\"*", s.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" AND ");
        let condition = if fts.is_empty() {
            scope
        } else {
            bindings.push(fts);
            format!(
                "{scope} AND rowid IN (SELECT rowid FROM search WHERE search MATCH ?{})",
                bindings.len()
            )
        };
        let order = if q.playlist_id.is_some() {
            "(SELECT position FROM playlist_tracks WHERE playlist_tracks.youtube_id=tracks.youtube_id AND playlist_id=?1)"
        } else if q.scope.as_deref() == Some("recent") {
            "recent"
        } else {
            match q.sort.as_deref() {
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
        let total = db
            .query_row(
                &format!("SELECT count(*) FROM tracks WHERE {condition}"),
                rusqlite::params_from_iter(&bindings),
                |r| r.get::<_, i64>(0),
            )
            .map_err(err)?;
        let mut statement=db.prepare(&format!("SELECT json,in_library,favorite,added FROM tracks WHERE {condition} ORDER BY {order} {direction},youtube_id LIMIT {limit} OFFSET {offset}")).map_err(err)?;
        let rows = statement
            .query_map(rusqlite::params_from_iter(&bindings), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(err)?;
        let mut tracks = Vec::new();
        for row in rows {
            let (json, member, favorite, added) = row.map_err(err)?;
            tracks.push(self.decorate(&db, &json, member, favorite, added)?);
        }
        Ok(Page {
            tracks,
            total: total as u64,
            offset,
        })
    }
    pub fn asset_dir(&self, id: &str) -> PathBuf {
        let key = source_key(id);
        self.root
            .join("downloads/youtube")
            .join(&key[..2])
            .join(key)
    }
    pub fn asset(&self, id: &str) -> Result<Option<Asset>> {
        Self::asset_on(&self.connect()?, id)
    }
    fn asset_on(db: &Connection, id: &str) -> Result<Option<Asset>> {
        let json = db
            .prepare_cached("SELECT json FROM assets WHERE youtube_id=?1")
            .map_err(err)?
            .query_row([id], |r| r.get::<_, String>(0))
            .optional()
            .map_err(err)?;
        Ok(json
            .and_then(|s| serde_json::from_str::<Asset>(&s).ok())
            .filter(|asset| asset.youtube_id == id && asset.valid()))
    }
    pub fn generation(&self, id: &str) -> Result<Option<i64>> {
        self.connect()?
            .query_row(
                "SELECT generation FROM tracks WHERE youtube_id=?1 AND removed=0",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)
    }
    pub fn remove_download(&self, id: &str) -> Result<Track> {
        crate::online::video_url(id)?;
        {
            let _guard = self.assets.lock().map_err(err)?;
            let mut db = self.connect()?;
            let tx = db.transaction().map_err(err)?;
            crate::history::begin(&tx, "Delete download")?;
            tx.execute(
                "UPDATE tracks SET generation=generation+1 WHERE youtube_id=?1",
                [id],
            )
            .map_err(err)?;
            tx.execute("DELETE FROM assets WHERE youtube_id=?1", [id])
                .map_err(err)?;
            tx.execute(
                "INSERT OR IGNORE INTO cleanup(path) VALUES(?1)",
                [self.asset_dir(id).to_string_lossy().as_ref()],
            )
            .map_err(err)?;
            crate::history::finish(&tx)?;
            tx.commit().map_err(err)?;
            self.retry_cleanup()?;
        }
        self.get(id)?.ok_or("Track tidak ditemukan".into())
    }
    pub fn remove(&self, id: &str) -> Result<()> {
        crate::online::video_url(id)?;
        let _guard = self.assets.lock().map_err(err)?;
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        crate::history::begin(&tx, "Remove from Collections")?;
        tx.execute(
            "UPDATE tracks SET in_library=0,favorite=0,removed=1,generation=generation+1 WHERE youtube_id=?1",
            [id],
        )
        .map_err(err)?;
        tx.execute("DELETE FROM playlist_tracks WHERE youtube_id=?1", [id])
            .map_err(err)?;
        tx.execute("DELETE FROM assets WHERE youtube_id=?1", [id])
            .map_err(err)?;
        tx.execute(
            "INSERT OR IGNORE INTO cleanup(path) VALUES(?1)",
            [self.asset_dir(id).to_string_lossy().as_ref()],
        )
        .map_err(err)?;
        crate::history::finish(&tx)?;
        tx.commit().map_err(err)?;
        self.retry_cleanup()
    }
    pub fn retry_cleanup(&self) -> Result<()> {
        self.recover_pending_undo()?;
        let db = self.connect()?;
        let paths = db
            .prepare("SELECT path FROM cleanup")
            .map_err(err)?
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)?;
        if paths.is_empty() {
            return Ok(());
        }
        let mut quarantine = crate::storage_usage::Quarantine::load(self)?;
        for path in paths {
            let path = PathBuf::from(path);
            // Only previously generated app-owned source directories may be removed.
            if !path.starts_with(self.root.join("downloads/youtube"))
                || path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_none_or(|s| s.len() != 64 || !s.bytes().all(|c| c.is_ascii_hexdigit()))
            {
                continue;
            }
            let removed = match quarantine.move_asset(&path) {
                Ok(true) => true,
                Ok(false) => fs::remove_dir_all(&path).is_ok() || !path.exists(),
                Err(_) => false,
            };
            if removed {
                db.execute(
                    "DELETE FROM cleanup WHERE path=?1",
                    [path.to_string_lossy().as_ref()],
                )
                .map_err(err)?;
            }
        }
        Ok(())
    }
    // Keep the publication transaction explicit: source, encoding, retention and
    // generation must be decided together before any durable asset is written.
    #[allow(clippy::too_many_arguments)]
    pub fn publish(
        &self,
        id: &str,
        path: &Path,
        extension: &str,
        content_type: &str,
        pinned: bool,
        generation: i64,
        cover: Option<&[u8]>,
    ) -> Result<Asset> {
        crate::online::video_url(id)?;
        if !["m4a", "webm", "opus", "ogg", "mp3", "flac", "wav"].contains(&extension) {
            return Err("Format audio tidak didukung".into());
        }
        let mut input = fs::File::open(path).map_err(err)?;
        let mut hash = Sha256::new();
        let mut bytes = 0u64;
        let mut buffer = [0; 65536];
        loop {
            let n = input.read(&mut buffer).map_err(err)?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
            bytes += n as u64;
        }
        if bytes == 0 {
            return Err("Audio kosong".into());
        }
        let digest = format!("{:x}", hash.finalize());
        let _guard = self.assets.lock().map_err(err)?;
        self.check_download_group(&self.connect()?)?;
        if self.generation(id)? != Some(generation) {
            return Err("Unduhan dibatalkan: track telah dihapus".into());
        }
        let db = self.connect()?;
        // A queued cleanup must finish before reusing a directory, or it could delete a new asset.
        self.retry_cleanup()?;
        let pending: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM cleanup WHERE path=?1)",
                [self.asset_dir(id).to_string_lossy().as_ref()],
                |r| r.get(0),
            )
            .map_err(err)?;
        if pending {
            return Err("Aset lama masih digunakan. Coba lagi setelah pemutaran berhenti.".into());
        }
        let directory = self.asset_dir(id);
        fs::create_dir_all(&directory).map_err(err)?;
        let existing = self.asset(id)?.or_else(|| {
            let recovered: Asset =
                serde_json::from_slice(&fs::read(directory.join("manifest.json")).ok()?).ok()?;
            if recovered.youtube_id != id
                || recovered.sha256.len() != 64
                || !recovered.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                || !["m4a", "webm", "opus", "ogg", "mp3", "flac", "wav"]
                    .contains(&recovered.extension.as_str())
            {
                return None;
            }
            fs::metadata(directory.join(format!("{}.{}", recovered.sha256, recovered.extension)))
                .ok()
                .filter(|m| m.len() == recovered.bytes)
                .map(|_| recovered)
        });
        let fresh_digest = digest.clone();
        let mut asset = existing
            .clone()
            .filter(|a| {
                fs::metadata(directory.join(format!("{}.{}", a.sha256, a.extension)))
                    .is_ok_and(|m| m.is_file() && m.len() == a.bytes)
            })
            .unwrap_or(Asset {
                youtube_id: id.into(),
                sha256: digest,
                extension: extension.into(),
                content_type: content_type.into(),
                bytes,
                pinned,
                cover: None,
            });
        asset.pinned |= pinned;
        let target = directory.join(format!("{}.{}", asset.sha256, asset.extension));
        if fs::metadata(&target).is_ok_and(|m| m.len() != asset.bytes) {
            fs::remove_file(&target).map_err(err)?;
        }
        if path == target && fresh_digest != asset.sha256 {
            return Err(
                "Audio tersimpan rusak. Jalankan Repair storage lalu download ulang.".into(),
            );
        }
        // A newly verified transfer may replace stale bytes under the same hash filename.
        let copy_audio = !target.exists() || (path != target && fresh_digest == asset.sha256);
        crate::storage_usage::ensure_space(
            self.root(),
            if !copy_audio {
                65536
            } else {
                bytes.saturating_add(65536)
            }
            .saturating_add(cover.map_or(0, |c| c.len() as u64)),
        )?;
        if copy_audio {
            let mut temp = tempfile::NamedTempFile::new_in(&directory).map_err(err)?;
            crate::recovery_test::disk_failure("publish-write")?;
            std::io::copy(&mut fs::File::open(path).map_err(err)?, &mut temp).map_err(err)?;
            temp.as_file().sync_all().map_err(err)?;
            temp.persist(&target).map_err(err)?;
        }
        crate::recovery_test::checkpoint("publish-audio");
        if let Some(cover) = cover {
            let ext = if cover.starts_with(b"\x89PNG") {
                "png"
            } else {
                "jpg"
            };
            let name = format!("cover.{ext}");
            let mut temp = tempfile::NamedTempFile::new_in(&directory).map_err(err)?;
            std::io::Write::write_all(&mut temp, cover).map_err(err)?;
            temp.as_file().sync_all().map_err(err)?;
            temp.persist(directory.join(&name)).map_err(err)?;
            asset.cover = Some(name);
        }
        let json = serde_json::to_string_pretty(&asset).map_err(err)?;
        let mut manifest = tempfile::NamedTempFile::new_in(&directory).map_err(err)?;
        std::io::Write::write_all(&mut manifest, json.as_bytes()).map_err(err)?;
        manifest.as_file().sync_all().map_err(err)?;
        manifest
            .persist(directory.join("manifest.json"))
            .map_err(err)?;
        crate::recovery_test::checkpoint("publish-manifest");
        let mut writer = self.connect()?;
        let tx = writer.transaction().map_err(err)?;
        if pinned && existing.as_ref().is_none_or(|a| !a.pinned) {
            if let Some(group) = &self.download_group {
                self.check_download_group(&tx)?;
                tx.execute(
                    "UPDATE undo_context SET event_id=?1 WHERE singleton=1",
                    [group],
                )
                .map_err(err)?;
            } else {
                crate::history::begin(&tx, "Download track")?;
            }
        }
        tx.execute("INSERT INTO assets(youtube_id,json,accessed,pinned) VALUES(?1,?2,?3,?4) ON CONFLICT(youtube_id) DO UPDATE SET json=excluded.json,accessed=excluded.accessed,pinned=excluded.pinned",params![id,json,now(),asset.pinned]).map_err(err)?;
        crate::history::finish(&tx)?;
        tx.commit().map_err(err)?;
        for entry in fs::read_dir(&directory).map_err(err)?.flatten() {
            let name = entry.file_name();
            if name != target.file_name().unwrap()
                && name != "manifest.json"
                && asset.cover.as_deref() != name.to_str()
                && entry.file_type().is_ok_and(|t| t.is_file())
            {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(asset)
    }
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
    artwork: Option<Track>,
}
impl Library {
    pub fn playlist_catalogue(&self) -> Result<Vec<PlaylistSummary>> {
        let db = self.connect()?;
        let mut statement=db.prepare("SELECT p.id,p.name,p.pinned,p.cover,count(t.youtube_id),COALESCE(sum(t.duration),0),
          (SELECT t2.json FROM playlist_tracks r2 JOIN tracks t2 USING(youtube_id) WHERE r2.playlist_id=p.id AND json_extract(t2.json,'$.coverUrl') IS NOT NULL ORDER BY r2.position LIMIT 1)
          FROM playlists p LEFT JOIN playlist_tracks r ON r.playlist_id=p.id LEFT JOIN tracks t USING(youtube_id) GROUP BY p.id ORDER BY p.rowid").map_err(err)?;
        let rows = statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, f64>(5)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            })
            .map_err(err)?;
        rows.map(|row| {
            let (id, name, pinned, cover, track_count, total_duration, artwork) =
                row.map_err(err)?;
            Ok(PlaylistSummary {
                id,
                name,
                pinned,
                cover: cover.and_then(|s| serde_json::from_str(&s).ok()),
                tracks: vec![],
                track_count,
                total_duration,
                artwork: artwork.and_then(|s| serde_json::from_str(&s).ok()),
            })
        })
        .collect()
    }
    pub fn playlist_mutate(
        &self,
        id: &str,
        action: &str,
        name: Option<String>,
        cover: Option<serde_json::Value>,
        track: Option<Track>,
    ) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        if id.is_empty() || id.len() > 200 {
            return Err("ID playlist tidak valid".into());
        }
        crate::history::begin(
            &tx,
            match action {
                "create" => "Create playlist",
                "rename" => "Rename playlist",
                "delete" => "Delete playlist",
                "pin" => "Pin playlist",
                "cover" => "Change playlist cover",
                _ => "Change playlist tracks",
            },
        )?;
        match action {
            "create" | "rename" => {
                let name = name.unwrap_or_default().trim().to_string();
                if name.is_empty() || name.len() > 800 {
                    return Err("Nama playlist tidak valid".into());
                }
                if action == "create" {
                    tx.execute(
                        "INSERT INTO playlists VALUES(?1,?2,0,NULL)",
                        params![id, name],
                    )
                    .map_err(err)?;
                } else {
                    tx.execute(
                        "UPDATE playlists SET name=?2 WHERE id=?1",
                        params![id, name],
                    )
                    .map_err(err)?;
                }
            }
            "pin" => {
                tx.execute("UPDATE playlists SET pinned=1-pinned WHERE id=?1", [id])
                    .map_err(err)?;
            }
            "cover" => {
                tx.execute(
                    "UPDATE playlists SET cover=?2 WHERE id=?1",
                    params![id, cover.map(|v| v.to_string())],
                )
                .map_err(err)?;
            }
            "delete" => {
                tx.execute("DELETE FROM playlists WHERE id=?1", [id])
                    .map_err(err)?;
            }
            "toggle" | "add" | "remove" => {
                let track = Self::upsert(&tx, track.ok_or("Track tidak tersedia")?, false)?;
                let source = track.youtube_id.unwrap();
                let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM playlist_tracks WHERE playlist_id=?1 AND youtube_id=?2)",params![id,source],|r|r.get(0)).map_err(err)?;
                if action == "remove" || (action == "toggle" && exists) {
                    tx.execute(
                        "DELETE FROM playlist_tracks WHERE playlist_id=?1 AND youtube_id=?2",
                        params![id, source],
                    )
                    .map_err(err)?;
                } else {
                    tx.execute("INSERT OR IGNORE INTO playlist_tracks VALUES(?1,?2,(SELECT COALESCE(MAX(position),-1)+1 FROM playlist_tracks WHERE playlist_id=?1))",params![id,source]).map_err(err)?;
                }
            }
            _ => return Err("Aksi playlist tidak valid".into()),
        }
        crate::history::finish(&tx)?;
        tx.commit().map_err(err)
    }
}
#[tauri::command]
pub async fn playlist_catalogue(
    state: tauri::State<'_, crate::online::OnlineState>,
) -> Result<Vec<PlaylistSummary>> {
    state.library()?.run(|db| db.playlist_catalogue()).await
}
#[tauri::command]
pub async fn playlist_mutate(
    state: tauri::State<'_, crate::online::OnlineState>,
    id: String,
    action: String,
    name: Option<String>,
    cover: Option<serde_json::Value>,
    track: Option<Track>,
) -> Result<Vec<PlaylistSummary>> {
    state
        .library()?
        .run(move |db| {
            db.playlist_mutate(&id, &action, name, cover, track)?;
            db.playlist_catalogue()
        })
        .await
}
#[tauri::command]
pub async fn playlist_memberships(
    state: tauri::State<'_, crate::online::OnlineState>,
    youtube_id: String,
) -> Result<Vec<String>> {
    state
        .library()?
        .run(move |db| {
            let db = db.connect()?;
            let mut statement = db
                .prepare("SELECT playlist_id FROM playlist_tracks WHERE youtube_id=?1")
                .map_err(err)?;
            statement
                .query_map([youtube_id], |r| r.get::<_, String>(0))
                .map_err(err)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(err)
        })
        .await
}

#[tauri::command]
pub async fn library_query(
    state: tauri::State<'_, crate::online::OnlineState>,
    query: Query,
) -> Result<Page> {
    state.library()?.run(move |db| db.query(query)).await
}
#[tauri::command]
pub async fn available_audio_ids(
    state: tauri::State<'_, crate::online::OnlineState>,
) -> Result<Vec<String>> {
    state.library()?.run(|db| db.available_audio_ids()).await
}
#[tauri::command]
pub async fn library_action(
    state: tauri::State<'_, crate::online::OnlineState>,
    track: Track,
    action: String,
) -> Result<Track> {
    state
        .library()?
        .run(move |db| db.remember(track, &action))
        .await
}
#[tauri::command]
pub async fn library_import(
    state: tauri::State<'_, crate::online::OnlineState>,
    tracks: Vec<ImportTrack>,
) -> Result<()> {
    state.library()?.run(move |db| db.import(tracks)).await
}
#[tauri::command]
pub async fn library_tracks(
    state: tauri::State<'_, crate::online::OnlineState>,
    ids: Vec<String>,
) -> Result<Vec<Track>> {
    if ids.len() > 200 {
        return Err("Terlalu banyak ID".into());
    }
    state
        .library()?
        .run(move |db| ids.iter().filter_map(|id| db.get(id).transpose()).collect())
        .await
}
#[tauri::command]
pub async fn delete_download(
    state: tauri::State<'_, crate::online::OnlineState>,
    youtube_id: String,
) -> Result<Track> {
    state.cancel_source(&youtube_id)?;
    state
        .library()?
        .run(move |db| db.remove_download(&youtube_id))
        .await
}
#[tauri::command]
pub async fn library_remove(
    state: tauri::State<'_, crate::online::OnlineState>,
    youtube_id: String,
) -> Result<()> {
    state.cancel_source(&youtube_id)?;
    state.library()?.run(move |db| db.remove(&youtube_id)).await
}

#[tauri::command]
pub async fn library_migrate_asset(
    state: tauri::State<'_, crate::online::OnlineState>,
    track: Track,
) -> Result<()> {
    let path = track
        .file_path
        .clone()
        .ok_or("Tidak ada file unduhan lama")?;
    state
        .library()?
        .run(move |db| {
            let id = track.youtube_id.clone().ok_or("Tidak ada ID YouTube")?;
            if !Path::new(&path).exists() {
                return Ok(());
            }
            let ext = Path::new(&path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            let mime = match ext.as_str() {
                "m4a" => "audio/mp4",
                "webm" => "audio/webm",
                "opus" | "ogg" => "audio/ogg",
                "mp3" => "audio/mpeg",
                "wav" => "audio/wav",
                "flac" => "audio/flac",
                _ => return Err("Format lama tidak didukung".into()),
            };
            db.remember(track, "add")?;
            // Copy only. Migration never modifies or deletes external originals.
            let generation = db.generation(&id)?.ok_or("Track telah dihapus")?;
            // Read an old embedded cover once into a sidecar, preserving all source bytes.
            use lofty::file::TaggedFileExt;
            let cover = lofty::read_from_path(&path)
                .ok()
                .and_then(|file| {
                    file.tags()
                        .iter()
                        .flat_map(|tag| tag.pictures())
                        .find(|p| {
                            matches!(
                                p.mime_type(),
                                Some(
                                    lofty::picture::MimeType::Png | lofty::picture::MimeType::Jpeg
                                )
                            )
                        })
                        .map(|p| p.data().to_vec())
                })
                .filter(|b| b.len() <= 5 * 1024 * 1024);
            db.publish(
                &id,
                Path::new(&path),
                &ext,
                mime,
                true,
                generation,
                cover.as_deref(),
            )?;
            Ok(())
        })
        .await
}
#[tauri::command]
pub async fn library_cover(
    state: tauri::State<'_, crate::online::OnlineState>,
    youtube_id: String,
) -> Result<Option<String>> {
    state
        .library()?
        .run(move |db| {
            crate::online::video_url(&youtube_id)?;
            let Some(asset) = db.asset(&youtube_id)? else {
                return Ok(None);
            };
            let Some(name) = asset
                .cover
                .filter(|name| name == "cover.jpg" || name == "cover.png")
            else {
                return Ok(None);
            };
            let bytes = fs::read(db.asset_dir(&youtube_id).join(&name)).map_err(err)?;
            if bytes.len() > 5 * 1024 * 1024 {
                return Err("Cover terlalu besar".into());
            }
            use base64::Engine;
            Ok(Some(format!(
                "data:image/{};base64,{}",
                if name.ends_with("png") { "png" } else { "jpeg" },
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )))
        })
        .await
}
#[tauri::command]
pub async fn library_migration(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::online::OnlineState>,
    complete: Option<bool>,
) -> Result<bool> {
    use tauri::Manager;
    let old_cache = app
        .path()
        .app_cache_dir()
        .map_err(err)?
        .join("online-audio");
    state
        .library()?
        .run(move |db| {
            if complete.is_none() {
                db.migrate_legacy_cache(&old_cache)?;
            }
            let db = db.connect()?;
            if complete == Some(true) {
                db.execute(
                    "INSERT OR IGNORE INTO settings(key,value) VALUES('migration-v2','complete')",
                    [],
                )
                .map_err(err)?;
            }
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key='migration-v2')",
                [],
                |r| r.get(0),
            )
            .map_err(err)
        })
        .await
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub pinned: Option<bool>,
    pub cover: Option<serde_json::Value>,
    pub tracks: Vec<Track>,
}
#[tauri::command]
pub async fn library_migrate_playlist(
    state: tauri::State<'_, crate::online::OnlineState>,
    playlist: Playlist,
    offset: usize,
) -> Result<()> {
    state
        .library()?
        .run(move |db| db.migrate_playlist(playlist, offset))
        .await
}

impl Library {
    pub fn import_playlists(&self, items: Vec<Playlist>) -> Result<()> {
        let mut db = self.connect()?;
        {
            let tx = db.transaction().map_err(err)?;
            tx.execute("DELETE FROM playlists", []).map_err(err)?;
            for playlist in items {
                tx.execute(
                    "INSERT INTO playlists VALUES(?1,?2,?3,?4)",
                    params![
                        playlist.id,
                        playlist.name,
                        playlist.pinned.unwrap_or(false),
                        playlist.cover.map(|v| v.to_string())
                    ],
                )
                .map_err(err)?;
                for (index, track) in playlist.tracks.into_iter().enumerate() {
                    let Ok(track) = Self::upsert(&tx, legacy_metadata(track), false) else {
                        continue;
                    };
                    tx.execute(
                        "INSERT OR IGNORE INTO playlist_tracks VALUES(?1,?2,?3)",
                        params![playlist.id, track.youtube_id, index as i64],
                    )
                    .map_err(err)?;
                }
            }
            tx.commit().map_err(err)?;
        }
        Ok(())
    }
    pub fn playlists(&self, items: Option<Vec<Playlist>>) -> Result<Vec<Playlist>> {
        if let Some(items) = items {
            self.import_playlists(items)?;
        }
        let db = self.connect()?;
        let mut result = Vec::new();
        let mut statement = db
            .prepare("SELECT id,name,pinned,cover FROM playlists ORDER BY rowid")
            .map_err(err)?;
        let rows = statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(err)?;
        for row in rows {
            let (id, name, pinned, cover) = row.map_err(err)?;
            let mut tracks = Vec::new();
            let mut statement=db.prepare("SELECT t.json,t.in_library,t.favorite,t.added FROM playlist_tracks p JOIN tracks t USING(youtube_id) WHERE playlist_id=?1 ORDER BY position").map_err(err)?;
            for row in statement
                .query_map([&id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, bool>(1)?,
                        r.get::<_, bool>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                })
                .map_err(err)?
            {
                let (json, member, favorite, added) = row.map_err(err)?;
                tracks.push(self.decorate(&db, &json, member, favorite, added)?);
            }
            result.push(Playlist {
                id,
                name,
                pinned: Some(pinned),
                cover: cover.and_then(|s| serde_json::from_str(&s).ok()),
                tracks,
            });
        }
        Ok(result)
    }
}
