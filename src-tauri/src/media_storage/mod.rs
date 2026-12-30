//! Media assets share a profile database with the catalogue. One lock coordinates file changes.
pub mod audit;
pub mod cache;
pub mod commands;
mod undo;
pub mod usage;

pub use crate::persistence::source_key;
use crate::persistence::{Database, err, now};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime},
};

type Result<T> = std::result::Result<T, String>;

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
    pub(crate) fn from_catalogue(id: &str, json: &str) -> Option<Self> {
        serde_json::from_str::<Self>(json)
            .ok()
            .filter(|asset| asset.youtube_id == id && asset.valid())
    }

    pub(crate) fn valid(&self) -> bool {
        crate::models::validate_youtube_id(&self.youtube_id).is_ok()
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
/// Undo behavior for publishing a durable asset.
pub enum Publication {
    Manual,
    Automatic,
    Legacy,
    Grouped(String),
}
impl Publication {
    pub fn grouped(group: Option<String>) -> Result<Self> {
        match group {
            Some(id) if uuid::Uuid::parse_str(&id).is_ok() => Ok(Self::Grouped(id)),
            Some(_) => Err("Invalid download group".into()),
            None => Ok(Self::Manual),
        }
    }

    pub(crate) fn is_grouped(&self) -> bool {
        matches!(self, Self::Grouped(_))
    }
    pub(crate) fn check(&self, db: &Connection) -> Result<()> {
        if let Self::Grouped(id) = self
            && !db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM undo_events WHERE id=?1 AND created>=?2)",
                    params![id, now() - 86_400_000],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(err)?
        {
            return Err("Download cancelled because the action was undone or expired".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct MediaStorage {
    database: Database,
    assets: Arc<Mutex<()>>,
    audit: Arc<Mutex<Option<audit::AuditJob>>>,
    cache_transfers: Arc<cache::CacheTransfers>,
}

impl MediaStorage {
    pub(crate) fn new(database: Database) -> Result<Self> {
        fs::create_dir_all(database.root().join("downloads/youtube")).map_err(err)?;
        fs::create_dir_all(database.root().join("staging")).map_err(err)?;
        Ok(Self {
            database,
            assets: Arc::default(),
            audit: Arc::default(),
            cache_transfers: Arc::default(),
        })
    }

    pub(crate) fn install(db: &Connection) -> Result<()> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS assets(youtube_id TEXT PRIMARY KEY COLLATE BINARY, json TEXT NOT NULL, accessed INTEGER NOT NULL, pinned INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS cleanup(path TEXT PRIMARY KEY, retain_for_undo INTEGER NOT NULL DEFAULT 1);"
        ).map_err(err)?;
        let cleanup_supports_retention: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('cleanup') WHERE name='retain_for_undo')",
                [],
                |row| row.get(0),
            )
            .map_err(err)?;
        if !cleanup_supports_retention {
            db.execute(
                "ALTER TABLE cleanup ADD COLUMN retain_for_undo INTEGER NOT NULL DEFAULT 1",
                [],
            )
            .map_err(err)?;
        }
        Ok(())
    }

    pub(crate) fn recover_on_startup(&self) -> Result<()> {
        let guard = self.lock_assets()?;
        self.retry_cleanup(&guard)?;
        let root = self.root();
        let analysis = root.join("staging/analysis");
        if let Ok(entries) = fs::read_dir(analysis) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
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
        self.prune_undo_files()
    }

    pub(crate) fn maintain(&self) -> Result<()> {
        let guard = self.lock_assets()?;
        self.prune_undo_files()?;
        self.retry_cleanup(&guard)
    }

    pub fn root(&self) -> &Path {
        self.database.root()
    }

    pub(crate) fn connect(&self) -> Result<Connection> {
        self.database.connect()
    }

    pub(crate) fn ensure_space(&self, additional: u64) -> Result<()> {
        usage::ensure_space(self.root(), additional)
    }

    pub(crate) fn stage(&self) -> Result<tempfile::NamedTempFile> {
        tempfile::NamedTempFile::new_in(self.root().join("staging")).map_err(err)
    }

    pub(crate) fn stage_analysis(&self) -> Result<tempfile::NamedTempFile> {
        let path = self.root().join("staging/analysis");
        fs::create_dir_all(&path).map_err(err)?;
        tempfile::NamedTempFile::new_in(path).map_err(err)
    }

    pub(crate) fn lock_assets(&self) -> Result<MutexGuard<'_, ()>> {
        self.assets.lock().map_err(err)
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

    pub(crate) fn schedule_removal(
        &self,
        db: &Connection,
        id: &str,
        retain_for_undo: bool,
    ) -> Result<()> {
        db.execute("DELETE FROM assets WHERE youtube_id=?1", [id])
            .map_err(err)?;
        db.execute(
            "INSERT INTO cleanup(path,retain_for_undo) VALUES(?1,?2)
             ON CONFLICT(path) DO UPDATE SET retain_for_undo=min(cleanup.retain_for_undo,excluded.retain_for_undo)",
            params![self.asset_dir(id).to_string_lossy().as_ref(), retain_for_undo],
        ).map_err(err)?;
        Ok(())
    }

    pub(crate) fn available_on(
        &self,
        db: &Connection,
        id: &str,
    ) -> Result<Option<(Asset, PathBuf)>> {
        Ok(Self::asset_on(db, id)?.and_then(|asset| self.available_file(asset)))
    }

    pub(crate) fn available_file(&self, asset: Asset) -> Option<(Asset, PathBuf)> {
        let path = self
            .asset_dir(&asset.youtube_id)
            .join(format!("{}.{}", asset.sha256, asset.extension));
        fs::metadata(&path)
            .is_ok_and(|file| file.is_file() && file.len() == asset.bytes)
            .then_some((asset, path))
    }

    pub(crate) fn available_asset(&self, id: &str) -> Result<Option<(Asset, PathBuf)>> {
        self.available_on(&self.connect()?, id)
    }

    pub fn available_audio_ids(&self, ids: &[String]) -> Result<Vec<String>> {
        let db = self.connect()?;
        let mut statement = db
            .prepare(
                "SELECT assets.youtube_id,assets.json FROM json_each(?1) requested
             JOIN assets ON assets.youtube_id=requested.value ORDER BY requested.key",
            )
            .map_err(err)?;
        let mut rows = statement
            .query([serde_json::to_string(ids).map_err(err)?])
            .map_err(err)?;
        let mut available = Vec::with_capacity(ids.len());
        while let Some(row) = rows.next().map_err(err)? {
            let id: String = row.get(0).map_err(err)?;
            let json: String = row.get(1).map_err(err)?;
            if let Some(asset) = Asset::from_catalogue(&id, &json)
                && self.available_file(asset).is_some()
            {
                available.push(id);
            }
        }
        Ok(available)
    }

    pub fn asset_dir(&self, id: &str) -> PathBuf {
        self.asset_dir_for_key(&source_key(id))
    }

    fn asset_dir_for_key(&self, key: &str) -> PathBuf {
        self.root()
            .join("downloads/youtube")
            .join(&key[..2])
            .join(key)
    }
    pub fn asset(&self, id: &str) -> Result<Option<Asset>> {
        Self::asset_on(&self.connect()?, id)
    }
    pub(crate) fn asset_on(db: &Connection, id: &str) -> Result<Option<Asset>> {
        let json = db
            .prepare_cached("SELECT json FROM assets WHERE youtube_id=?1")
            .map_err(err)?
            .query_row([id], |r| r.get::<_, String>(0))
            .optional()
            .map_err(err)?;
        Ok(json.and_then(|s| Asset::from_catalogue(id, &s)))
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
        self.publish_with(
            id,
            path,
            extension,
            content_type,
            pinned,
            generation,
            cover,
            &Publication::Manual,
        )
    }

    // Old journal entries must still name a generated directory under this profile.
    fn is_cleanup_target(&self, path: &Path) -> bool {
        let Some(key) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        if key.len() != 64
            || !key
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || self.asset_dir_for_key(key) != path
        {
            return false;
        }
        path.ancestors()
            .take_while(|p| *p != self.root())
            .all(|p| match fs::symlink_metadata(p) {
                Ok(meta) => meta.is_dir() && !meta.is_symlink(),
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            })
    }

    // Once the catalogue transaction commits, callers must see its result even
    // if the cleanup journal is busy. Maintenance retries outstanding entries.
    pub(crate) fn cleanup_after_commit(&self, guard: &MutexGuard<'_, ()>) {
        if self.retry_cleanup(guard).is_err() {
            eprintln!("Media cleanup deferred until the next maintenance pass");
        }
    }

    pub(crate) fn retry_cleanup(&self, _asset_guard: &MutexGuard<'_, ()>) -> Result<()> {
        self.recover_pending_undo()?;
        let db = self.connect()?;
        let paths = db
            .prepare("SELECT path,retain_for_undo FROM cleanup")
            .map_err(err)?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)?;
        if paths.is_empty() {
            return Ok(());
        }
        let mut quarantine = paths
            .iter()
            .any(|(_, retain)| *retain)
            .then(|| usage::Quarantine::load(self))
            .transpose()?;
        for (path, retain) in paths {
            let path = PathBuf::from(path);
            if !self.is_cleanup_target(&path) {
                continue;
            }
            let moved = if retain {
                quarantine
                    .as_mut()
                    .expect("retention requested")
                    .move_asset(&path)
            } else {
                Ok(false)
            };
            let removed = match moved {
                Ok(true) => true,
                Ok(false) => {
                    fs::remove_dir_all(&path).is_ok() || matches!(path.try_exists(), Ok(false))
                }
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
    pub fn publish_with(
        &self,
        id: &str,
        path: &Path,
        extension: &str,
        content_type: &str,
        pinned: bool,
        generation: i64,
        cover: Option<&[u8]>,
        publication: &Publication,
    ) -> Result<Asset> {
        crate::models::validate_youtube_id(id)?;
        if !["m4a", "webm", "opus", "ogg", "mp3", "flac", "wav"].contains(&extension) {
            return Err("Unsupported audio format".into());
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
            return Err("The audio file is empty".into());
        }
        let digest = format!("{:x}", hash.finalize());
        let guard = self.lock_assets()?;
        publication.check(&self.connect()?)?;
        if self.generation(id)? != Some(generation) {
            return Err("Download cancelled because the track was removed".into());
        }
        let db = self.connect()?;
        if matches!(publication, Publication::Legacy)
            && let Some((asset, _)) = self
                .available_on(&db, id)?
                .filter(|(asset, _)| asset.pinned)
        {
            return Ok(asset);
        }
        // A queued cleanup must finish before reusing a directory, or it could delete a new asset.
        self.retry_cleanup(&guard)?;
        let pending: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM cleanup WHERE path=?1)",
                [self.asset_dir(id).to_string_lossy().as_ref()],
                |r| r.get(0),
            )
            .map_err(err)?;
        if pending {
            return Err(
                "The existing audio file is in use. Try again after playback stops.".into(),
            );
        }
        let directory = self.asset_dir(id);
        fs::create_dir_all(&directory).map_err(err)?;
        let existing = self.asset(id)?.or_else(|| {
            let recovered: Asset =
                serde_json::from_slice(&fs::read(directory.join("manifest.json")).ok()?).ok()?;
            if recovered.youtube_id != id || !recovered.valid() {
                return None;
            }
            fs::metadata(directory.join(format!("{}.{}", recovered.sha256, recovered.extension)))
                .ok()
                .filter(|m| m.len() == recovered.bytes)
                .map(|_| recovered)
        });
        let fresh_digest = digest.clone();
        let reusable = match existing.as_ref() {
            Some(asset) if asset.sha256 != fresh_digest => {
                // A different encoding can reuse the old file only if its bytes still
                // match the manifest. Length alone cannot identify a corrupted file.
                audit::valid_audio(
                    asset,
                    &directory,
                    &std::sync::atomic::AtomicBool::new(false),
                    &mut |_| {},
                )?
            }
            Some(asset) => {
                fs::metadata(directory.join(format!("{}.{}", asset.sha256, asset.extension)))
                    .is_ok_and(|m| m.is_file() && m.len() == asset.bytes)
            }
            None => false,
        };
        let mut asset = existing.clone().filter(|_| reusable).unwrap_or(Asset {
            youtube_id: id.into(),
            sha256: digest,
            extension: extension.into(),
            content_type: content_type.into(),
            bytes,
            pinned: pinned || existing.as_ref().is_some_and(|a| a.pinned),
            cover: existing.as_ref().and_then(|a| a.cover.clone()),
        });
        asset.pinned |= pinned;
        let target = directory.join(format!("{}.{}", asset.sha256, asset.extension));
        if fs::metadata(&target).is_ok_and(|m| m.len() != asset.bytes) {
            fs::remove_file(&target).map_err(err)?;
        }
        if path == target && fresh_digest != asset.sha256 {
            return Err(
                "The saved audio is corrupt. Run Repair storage, then download it again.".into(),
            );
        }
        // A newly verified transfer may replace stale bytes under the same hash filename.
        let copy_audio = !target.exists() || (path != target && fresh_digest == asset.sha256);
        usage::ensure_space(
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
        write_manifest(&directory, &asset)?;
        crate::recovery_test::checkpoint("publish-manifest");
        let mut writer = self.connect()?;
        let tx = writer
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        if matches!(publication, Publication::Legacy) {
            crate::event_log::begin(&tx, "Migrate legacy download", "automatic")?;
            crate::catalogue::Catalogue::admit_to_collection(&tx, id)?;
            crate::event_log::finish(&tx)?;
        }
        if pinned && existing.as_ref().is_none_or(|a| !a.pinned) {
            if let Publication::Grouped(group) = publication {
                publication.check(&tx)?;
                tx.execute(
                    "UPDATE undo_context SET event_id=?1 WHERE singleton=1",
                    [group],
                )
                .map_err(err)?;
            } else if matches!(publication, Publication::Manual) {
                crate::history::begin(&tx, "Download track")?;
            }
        }
        tx.execute("INSERT INTO assets(youtube_id,json,accessed,pinned) VALUES(?1,?2,?3,?4) ON CONFLICT(youtube_id) DO UPDATE SET json=excluded.json,accessed=excluded.accessed,pinned=excluded.pinned",params![id,json,now(),asset.pinned]).map_err(err)?;
        crate::history::finish(&tx)?;
        crate::recovery_test::disk_failure("publish-index")?;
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
