//! Complete, immutable cache objects share the managed library asset store.
use super::MediaStorage;
use crate::persistence::now;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::io::AsyncWriteExt;
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheOptions {
    pub enabled: bool,
    pub limit: usize,
    #[serde(default = "default_max_bytes")]
    pub max_bytes: u64,
}
fn default_max_bytes() -> u64 {
    5 * 1024 * 1024 * 1024
}
impl Default for CacheOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            limit: 500,
            max_bytes: default_max_bytes(),
        }
    }
}
type RegisterSource = dyn Fn(&str) -> Result<(), String> + Send + Sync;

#[derive(Clone)]
pub struct AudioCache {
    storage: MediaStorage,
    register_source: Arc<RegisterSource>,
}

#[derive(Default)]
pub(super) struct CacheTransfers {
    active: Mutex<HashSet<String>>,
    // Serialize settings and clearing against publication and invalidate older transfers.
    publication: Mutex<u64>,
}
#[derive(Clone)]
pub struct CachedAudio {
    pub path: PathBuf,
    pub bytes: u64,
    pub content_type: String,
    pub extension: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStatus {
    pub enabled: bool,
    pub limit: usize,
    pub tracks: usize,
    pub bytes: u64,
    pub max_bytes: u64,
    pub download_tracks: usize,
    pub download_bytes: u64,
}
pub struct CacheWriter {
    _reservation: Reservation,
    cache: AudioCache,
    id: String,
    generation: i64,
    cache_generation: u64,
    extension: String,
    content_type: String,
    expected: u64,
    written: u64,
    temp: Option<tempfile::NamedTempFile>,
    file: Option<tokio::fs::File>,
}
pub fn audio_extension(content_type: &str) -> Option<&'static str> {
    match content_type.split(';').next()?.trim() {
        "audio/mp4" | "video/mp4" => Some("m4a"),
        "audio/webm" | "video/webm" => Some("webm"),
        "audio/mpeg" => Some("mp3"),
        "audio/flac" | "audio/x-flac" => Some("flac"),
        "audio/wav" | "audio/x-wav" => Some("wav"),
        "audio/ogg" => Some("ogg"),
        _ => None,
    }
}
impl AudioCache {
    pub(crate) fn new(
        storage: MediaStorage,
        register_source: impl Fn(&str) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            storage,
            register_source: Arc::new(register_source),
        }
    }
    pub(crate) fn options(db: &rusqlite::Connection) -> Result<CacheOptions, String> {
        let json: Option<String> = db
            .query_row("SELECT value FROM settings WHERE key='cache'", [], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(json
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default())
    }
    fn status_sync(storage: &MediaStorage) -> Result<CacheStatus, String> {
        let mut connection = storage.connect()?;
        let db = connection.transaction().map_err(|e| e.to_string())?;
        let options = Self::options(&db)?;
        let (tracks, bytes, download_tracks, download_bytes) = db
            .query_row(
                "SELECT count(*) FILTER (WHERE pinned=0),
                        COALESCE(sum(json_extract(json,'$.bytes')) FILTER (WHERE pinned=0),0),
                        count(*) FILTER (WHERE pinned=1),
                        COALESCE(sum(json_extract(json,'$.bytes')) FILTER (WHERE pinned=1),0)
                 FROM assets",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)? as usize,
                        r.get::<_, i64>(1)? as u64,
                        r.get::<_, i64>(2)? as usize,
                        r.get::<_, i64>(3)? as u64,
                    ))
                },
            )
            .map_err(|e| e.to_string())?;
        Ok(CacheStatus {
            enabled: options.enabled,
            limit: options.limit,
            tracks,
            bytes,
            max_bytes: options.max_bytes,
            download_tracks,
            download_bytes,
        })
    }
    pub async fn configure(&self, options: CacheOptions) -> Result<CacheStatus, String> {
        self.storage
            .run(move |storage| {
                let mut generation = storage
                    .cache_transfers
                    .publication
                    .lock()
                    .map_err(|e| e.to_string())?;
                storage
                    .connect()?
                    .execute(
                        "INSERT INTO settings(key,value) VALUES('cache',?1)
                         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                        [serde_json::to_string(&options).map_err(|e| e.to_string())?],
                    )
                    .map_err(|e| e.to_string())?;
                if !options.enabled {
                    *generation = generation.wrapping_add(1);
                }
                Self::evict(&storage, options)?;
                Self::status_sync(&storage)
            })
            .await
    }
    pub async fn clear(&self) -> Result<CacheStatus, String> {
        self.storage
            .run(move |storage| {
                let mut generation = storage
                    .cache_transfers
                    .publication
                    .lock()
                    .map_err(|e| e.to_string())?;
                *generation = generation.wrapping_add(1);
                // Evict unpinned assets without changing the user's cache preferences.
                Self::evict_with_retention(
                    &storage,
                    CacheOptions {
                        enabled: false,
                        limit: 0,
                        max_bytes: 0,
                    },
                    false,
                )?;
                Self::status_sync(&storage)
            })
            .await
    }
    pub(crate) fn evict(storage: &MediaStorage, options: CacheOptions) -> Result<(), String> {
        Self::evict_with_retention(storage, options, true)
    }
    fn evict_with_retention(
        storage: &MediaStorage,
        options: CacheOptions,
        retain_for_undo: bool,
    ) -> Result<(), String> {
        let guard = storage.lock_assets()?;
        let mut connection = storage.connect()?;
        let db = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let (mut count, mut bytes): (usize, u64) = db
            .query_row("SELECT count(*),COALESCE(sum(json_extract(json,'$.bytes')),0) FROM assets WHERE pinned=0", [], |r| {
                Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as u64))
            })
            .map_err(|e| e.to_string())?;
        if options.enabled
            && (options.limit == 0 || count <= options.limit)
            && (options.max_bytes == 0 || bytes <= options.max_bytes)
        {
            return Ok(());
        }
        let ids = db
            .prepare("SELECT youtube_id,json_extract(json,'$.bytes') FROM assets WHERE pinned=0 ORDER BY accessed ASC,youtube_id ASC")
            .map_err(|e| e.to_string())?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        for (id, size) in ids {
            if options.enabled
                && (options.limit == 0 || count <= options.limit)
                && (options.max_bytes == 0 || bytes <= options.max_bytes)
            {
                break;
            }
            storage.schedule_removal(&db, &id, retain_for_undo)?;
            count = count.saturating_sub(1);
            bytes = bytes.saturating_sub(size);
        }
        db.commit().map_err(|e| e.to_string())?;
        storage.cleanup_after_commit(&guard);
        Ok(())
    }
    pub async fn status(&self) -> Result<CacheStatus, String> {
        self.storage
            .run(|storage| Self::status_sync(&storage))
            .await
    }

    #[cfg(test)]
    pub(crate) async fn wait_for_writer(&self, id: &str) {
        // The proxy reserves the source before sending any bytes. Wait for the
        // reservation to drop instead of opening SQLite repeatedly during fsync.
        let active = &self.storage.cache_transfers.active;
        tokio::time::timeout(Duration::from_secs(10), async {
            while active.lock().unwrap().contains(id) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("cache writer did not release its source");
    }

    pub async fn lookup(&self, id: &str, extension: Option<&str>) -> Option<CachedAudio> {
        let id = id.to_string();
        let extension = extension.map(str::to_string);
        self.storage
            .run(move |storage| {
                crate::models::validate_youtube_id(&id)?;
                let db = storage.connect()?;
                let options = Self::options(&db)?;
                let Some((asset, path)) = storage.available_on(&db, &id)? else {
                    return Ok(None);
                };
                if (!options.enabled && !asset.pinned)
                    || extension.is_some_and(|ext| ext != asset.extension)
                {
                    return Ok(None);
                }
                // A cache touch is optional. Downloads do not participate in LRU eviction.
                if !asset.pinned && db.busy_timeout(Duration::ZERO).is_ok() {
                    let _ = db.execute(
                        "UPDATE assets SET accessed=?2 WHERE youtube_id=?1 AND pinned=0",
                        params![id, now()],
                    );
                }
                Ok(Some(CachedAudio {
                    path,
                    bytes: asset.bytes,
                    content_type: asset.content_type,
                    extension: asset.extension,
                }))
            })
            .await
            .ok()
            .flatten()
    }
    pub async fn begin(&self, id: &str, content_type: &str, bytes: u64) -> Option<CacheWriter> {
        crate::models::validate_youtube_id(id).ok()?;
        let extension = audio_extension(content_type)?.to_string();
        if bytes == 0 {
            return None;
        }
        // Playback must not wait on bulk eviction in the blocking pool.
        let cache_generation = *self.storage.cache_transfers.publication.try_lock().ok()?;
        if !self
            .storage
            .cache_transfers
            .active
            .lock()
            .ok()?
            .insert(id.into())
        {
            return None;
        }
        let reservation = Reservation {
            transfers: self.storage.cache_transfers.clone(),
            id: id.into(),
        };
        let source = id.to_string();
        let register_source = self.register_source.clone();
        let setup = self
            .storage
            .run(move |storage| {
                storage.ensure_space(bytes.saturating_mul(2))?;
                let options = Self::options(&storage.connect()?)?;
                if !options.enabled || (options.max_bytes > 0 && bytes > options.max_bytes) {
                    return Err("The cache is disabled or the audio exceeds its size limit".into());
                }
                register_source(&source)?;
                let generation = storage
                    .generation(&source)?
                    .ok_or("The track was removed")?;
                Ok((generation, storage.stage()?))
            })
            .await;
        let (generation, temp) = setup.ok()?;
        let file = tokio::fs::File::from_std(temp.reopen().ok()?);
        Some(CacheWriter {
            _reservation: reservation,
            cache: self.clone(),
            id: id.into(),
            generation,
            cache_generation,
            extension,
            content_type: content_type.into(),
            expected: bytes,
            written: 0,
            temp: Some(temp),
            file: Some(file),
        })
    }
}
impl CacheWriter {
    pub async fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.written + bytes.len() as u64 > self.expected {
            return Err("The audio exceeds the cache size limit".into());
        }
        if self.written / (8 * 1024 * 1024)
            != (self.written + bytes.len() as u64) / (8 * 1024 * 1024)
        {
            self.cache.storage.ensure_space(bytes.len() as u64)?;
        }
        self.file
            .as_mut()
            .ok_or("The cache is closed")?
            .write_all(bytes)
            .await
            .map_err(|e| e.to_string())?;
        self.written += bytes.len() as u64;
        Ok(())
    }
    pub async fn finish(mut self) -> Result<(), String> {
        if self.written != self.expected {
            return Err("Cached audio is incomplete".into());
        }
        let mut file = self.file.take().ok_or("The cache is closed")?;
        file.flush().await.map_err(|e| e.to_string())?;
        file.sync_all().await.map_err(|e| e.to_string())?;
        drop(file);
        let id = self.id.clone();
        let ext = self.extension.clone();
        let mime = self.content_type.clone();
        let generation = self.generation;
        let cache_generation = self.cache_generation;
        let temp = self.temp.take().ok_or("The cache is closed")?;
        self.cache
            .storage
            .run(move |storage| {
                let current = storage
                    .cache_transfers
                    .publication
                    .lock()
                    .map_err(|e| e.to_string())?;
                if *current != cache_generation {
                    return Ok(());
                }
                let options = AudioCache::options(&storage.connect()?)?;
                if !options.enabled {
                    return Ok(());
                }
                storage.publish(&id, temp.path(), &ext, &mime, false, generation, None)?;
                AudioCache::evict(&storage, options)
            })
            .await
    }
}
struct Reservation {
    transfers: Arc<CacheTransfers>,
    id: String,
}
impl Drop for Reservation {
    fn drop(&mut self) {
        if let Ok(mut active) = self.transfers.active.lock() {
            active.remove(&self.id);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::Catalogue;
    async fn add(cache: &AudioCache, id: &str) {
        let mut writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
        writer.write(b"data").await.unwrap();
        writer.finish().await.unwrap();
    }
    #[tokio::test]
    async fn status_reports_database_failures() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Catalogue::new(dir.path()).unwrap().audio_cache();
        cache
            .storage
            .connect()
            .unwrap()
            .execute_batch("DROP TABLE settings")
            .unwrap();
        assert!(cache.status().await.is_err());
    }
    #[tokio::test]
    async fn cancelling_setup_releases_the_source_reservation() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Catalogue::new(dir.path()).unwrap().audio_cache();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let cache = AudioCache::new(cache.storage, move |_| {
            let _ = wait.lock().unwrap().recv();
            Err("Cancelled".into())
        });
        let mut setup = Box::pin(cache.begin("abcdefghijk", "audio/mp4", 4));
        assert!(futures_util::poll!(&mut setup).is_pending());
        drop(setup);
        drop(release);
        assert!(
            cache
                .storage
                .cache_transfers
                .active
                .lock()
                .unwrap()
                .is_empty()
        );
    }
    #[tokio::test]
    async fn saved_audio_remains_available_during_another_write() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Catalogue::new(dir.path()).unwrap().audio_cache();
        add(&cache, "abcdefghijk").await;
        add(&cache, "12345678901").await;
        let writer = cache.storage.connect().unwrap();
        writer
            .execute(
                "UPDATE assets SET pinned=1 WHERE youtube_id='abcdefghijk'",
                [],
            )
            .unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();

        for id in ["abcdefghijk", "12345678901"] {
            let audio = tokio::time::timeout(Duration::from_secs(2), cache.lookup(id, None))
                .await
                .expect("lookup must not wait for the writer")
                .expect("saved audio is available");
            assert_eq!(std::fs::read(audio.path).unwrap(), b"data");
        }
    }
    #[tokio::test]
    async fn disabling_then_reenabling_cache_invalidates_inflight_writers() {
        let dir = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(dir.path()).unwrap();
        let cache = catalogue.audio_cache();
        let settings = catalogue.audio_cache();
        let mut late = cache.begin("abcdefghijk", "audio/mp4", 4).await.unwrap();
        late.write(b"late").await.unwrap();
        settings
            .configure(CacheOptions {
                enabled: false,
                ..Default::default()
            })
            .await
            .unwrap();
        settings.configure(CacheOptions::default()).await.unwrap();
        late.finish().await.unwrap();
        assert!(cache.lookup("abcdefghijk", None).await.is_none());
        add(&cache, "abcdefghijk").await;
        assert!(cache.lookup("abcdefghijk", None).await.is_some());
    }
    #[tokio::test]
    async fn clear_invalidates_inflight_writers_but_allows_new_cache_entries() {
        let dir = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(dir.path()).unwrap();
        let cache = catalogue.audio_cache();
        let settings_cache = catalogue.audio_cache();
        let mut late = cache.begin("abcdefghijk", "audio/mp4", 4).await.unwrap();
        late.write(b"late").await.unwrap();
        assert!(
            settings_cache
                .begin("abcdefghijk", "audio/mp4", 4)
                .await
                .is_none()
        );
        let status = settings_cache.clear().await.unwrap();
        assert_eq!(status.tracks, 0);
        assert!(status.enabled);
        assert_eq!(status.limit, 500);
        late.finish().await.unwrap();
        assert!(cache.lookup("abcdefghijk", None).await.is_none());
        add(&cache, "abcdefghijk").await;
        assert_eq!(cache.status().await.unwrap().tracks, 1);
        assert!(cache.lookup("abcdefghijk", None).await.is_some());
        cache.clear().await.unwrap();
        cache.clear().await.unwrap();
        assert_eq!(cache.status().await.unwrap().tracks, 0);
    }
    #[tokio::test]
    async fn persists_complete_objects_rejects_partial_and_evicts_lru() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Catalogue::new(dir.path()).unwrap().audio_cache();
        assert_eq!(cache.status().await.unwrap().limit, 500);
        add(&cache, "abcdefghijk").await;
        assert!(cache.lookup("abcdefghijk", Some("mp3")).await.is_none());
        assert!(cache.lookup("abcdefghijk", Some("m4a")).await.is_some());
        let mut partial = cache.begin("12345678901", "audio/mp4", 9).await.unwrap();
        partial.write(b"abc").await.unwrap();
        assert!(partial.finish().await.is_err());
        assert!(cache.lookup("12345678901", None).await.is_none());
        let restored = Catalogue::new(dir.path()).unwrap().audio_cache();
        assert!(restored.lookup("abcdefghijk", None).await.is_some());
        restored
            .configure(CacheOptions {
                enabled: true,
                limit: 1,
                ..Default::default()
            })
            .await
            .unwrap();
        add(&restored, "12345678901").await;
        assert!(restored.lookup("abcdefghijk", None).await.is_none());
        assert_eq!(restored.status().await.unwrap().tracks, 1);
        restored
            .configure(CacheOptions {
                enabled: true,
                limit: 0,
                ..Default::default()
            })
            .await
            .unwrap();
        add(&restored, "abcdefghijk").await;
        assert_eq!(restored.status().await.unwrap().tracks, 2);
        restored
            .configure(CacheOptions {
                enabled: false,
                limit: 0,
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(restored.lookup("abcdefghijk", None).await.is_none());
        assert!(
            restored
                .begin("abcdefghijk", "audio/mp4", 4)
                .await
                .is_none()
        );
    }
}
