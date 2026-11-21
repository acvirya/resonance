//! Complete, immutable cache objects share the managed library asset store.
use crate::library::Library;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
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
#[derive(Clone)]
pub struct AudioCache {
    pub library: Library,
    active: Arc<Mutex<HashSet<String>>>,
    // Serialize clearing against cache publication and invalidate older transfers.
    publication: Arc<Mutex<u64>>,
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
    pub fn new(root: &Path) -> Result<Self, String> {
        Ok(Self {
            library: Library::new(root)?,
            active: Arc::default(),
            publication: Arc::default(),
        })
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
    fn status_sync(library: &Library) -> Result<CacheStatus, String> {
        let db = library.connect()?;
        let options = Self::options(&db)?;
        let (tracks,bytes)=db.query_row("SELECT count(*),COALESCE(sum(json_extract(json,'$.bytes')),0) FROM assets WHERE pinned=0",[],|r|Ok((r.get::<_,i64>(0)? as usize,r.get::<_,i64>(1)? as u64))).map_err(|e|e.to_string())?;
        let (download_tracks, download_bytes) = db.query_row("SELECT count(*),COALESCE(sum(json_extract(json,'$.bytes')),0) FROM assets WHERE pinned=1", [], |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as u64))).map_err(|e| e.to_string())?;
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
        self.library.run(move|library|{library.connect()?.execute("INSERT INTO settings(key,value) VALUES('cache',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[serde_json::to_string(&options).map_err(|e|e.to_string())?]).map_err(|e|e.to_string())?;Self::evict(&library,options)?;Self::status_sync(&library)}).await
    }
    pub async fn clear(&self) -> Result<CacheStatus, String> {
        let publication = self.publication.clone();
        self.library
            .run(move |library| {
                let mut generation = publication.lock().map_err(|e| e.to_string())?;
                *generation = generation.wrapping_add(1);
                // Evict unpinned assets without changing the user's cache preferences.
                Self::evict_with_retention(
                    &library,
                    CacheOptions {
                        enabled: false,
                        limit: 0,
                        max_bytes: 0,
                    },
                    false,
                )?;
                Self::status_sync(&library)
            })
            .await
    }
    pub(crate) fn evict(library: &Library, options: CacheOptions) -> Result<(), String> {
        Self::evict_with_retention(library, options, true)
    }
    fn evict_with_retention(
        library: &Library,
        options: CacheOptions,
        retain_for_undo: bool,
    ) -> Result<(), String> {
        let _guard = library.assets.lock().map_err(|e| e.to_string())?;
        let mut connection = library.connect()?;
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
            let path = library.asset_dir(&id);
            db.execute(
                "INSERT INTO cleanup(path,retain_for_undo) VALUES(?1,?2)
                 ON CONFLICT(path) DO UPDATE SET retain_for_undo=min(cleanup.retain_for_undo,excluded.retain_for_undo)",
                params![path.to_string_lossy().as_ref(), retain_for_undo],
            )
            .map_err(|e| e.to_string())?;
            db.execute("DELETE FROM assets WHERE youtube_id=?1", [id])
                .map_err(|e| e.to_string())?;
            count = count.saturating_sub(1);
            bytes = bytes.saturating_sub(size);
        }
        db.commit().map_err(|e| e.to_string())?;
        library.retry_cleanup()
    }
    pub async fn status(&self) -> CacheStatus {
        self.library
            .run(|library| Self::status_sync(&library))
            .await
            .unwrap_or(CacheStatus {
                enabled: true,
                limit: 500,
                tracks: 0,
                bytes: 0,
                max_bytes: default_max_bytes(),
                download_tracks: 0,
                download_bytes: 0,
            })
    }
    pub async fn lookup(&self, id: &str, extension: Option<&str>) -> Option<CachedAudio> {
        let id = id.to_string();
        let extension = extension.map(str::to_string);
        self.library
            .run(move |library| {
                crate::models::validate_youtube_id(&id)?;
                let db = library.connect()?;
                let options = Self::options(&db)?;
                let Some(asset) = library.asset(&id)? else {
                    return Ok(None);
                };
                if (!options.enabled && !asset.pinned)
                    || extension.is_some_and(|ext| ext != asset.extension)
                {
                    return Ok(None);
                }
                let path = library
                    .asset_dir(&id)
                    .join(format!("{}.{}", asset.sha256, asset.extension));
                if !std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == asset.bytes) {
                    return Ok(None);
                }
                db.execute(
                    "UPDATE assets SET accessed=?2 WHERE youtube_id=?1",
                    params![id, crate::library::now()],
                )
                .map_err(|e| e.to_string())?;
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
        let cache_generation = *self.publication.try_lock().ok()?;
        if !self.active.lock().ok()?.insert(id.into()) {
            return None;
        }
        let source = id.to_string();
        let setup=self.library.run(move|library|{
    crate::storage_usage::ensure_space(library.root(), bytes.saturating_mul(2))?;
    let options=Self::options(&library.connect()?)?;
    if !options.enabled || (options.max_bytes>0 && bytes>options.max_bytes){return Err("The cache is disabled or the audio exceeds its size limit".into())}
    if library.get(&source)?.is_none(){library.remember(serde_json::from_value(serde_json::json!({"id":format!("youtube:{source}"),"youtubeId":source,"source":"youtube","title":source,"duration":0})).map_err(|e|e.to_string())?,"remember")?;}
    let generation=library.generation(&source)?.ok_or("The track was removed")?;
    let temp=tempfile::NamedTempFile::new_in(library.root().join("staging")).map_err(|e|e.to_string())?;
    Ok((generation,temp))
  }).await;
        let Ok((generation, temp)) = setup else {
            self.active.lock().ok()?.remove(id);
            return None;
        };
        let file = match temp.reopen() {
            Ok(f) => tokio::fs::File::from_std(f),
            Err(_) => {
                self.active.lock().ok()?.remove(id);
                return None;
            }
        };
        Some(CacheWriter {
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
            crate::storage_usage::ensure_space(self.cache.library.root(), bytes.len() as u64)?;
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
        let publication = self.cache.publication.clone();
        let temp = self.temp.take().ok_or("The cache is closed")?;
        self.cache
            .library
            .run(move |library| {
                let current = publication.lock().map_err(|e| e.to_string())?;
                if *current != cache_generation {
                    return Ok(());
                }
                let options = AudioCache::options(&library.connect()?)?;
                if !options.enabled {
                    return Ok(());
                }
                library.publish(&id, temp.path(), &ext, &mime, false, generation, None)?;
                AudioCache::evict(&library, options)
            })
            .await
    }
}
impl Drop for CacheWriter {
    fn drop(&mut self) {
        if let Ok(mut active) = self.cache.active.lock() {
            active.remove(&self.id);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    async fn add(cache: &AudioCache, id: &str) {
        let mut writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
        writer.write(b"data").await.unwrap();
        writer.finish().await.unwrap();
    }
    #[tokio::test]
    async fn clear_invalidates_inflight_writers_but_allows_new_cache_entries() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path()).unwrap();
        let mut late = cache.begin("abcdefghijk", "audio/mp4", 4).await.unwrap();
        late.write(b"late").await.unwrap();
        let status = cache.clone().clear().await.unwrap();
        assert_eq!(status.tracks, 0);
        assert!(status.enabled);
        assert_eq!(status.limit, 500);
        late.finish().await.unwrap();
        assert!(cache.lookup("abcdefghijk", None).await.is_none());
        add(&cache, "abcdefghijk").await;
        assert_eq!(cache.status().await.tracks, 1);
        assert!(cache.lookup("abcdefghijk", None).await.is_some());
        cache.clear().await.unwrap();
        cache.clear().await.unwrap();
        assert_eq!(cache.status().await.tracks, 0);
    }
    #[tokio::test]
    async fn persists_complete_objects_rejects_partial_and_evicts_lru() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path()).unwrap();
        assert_eq!(cache.status().await.limit, 500);
        add(&cache, "abcdefghijk").await;
        assert!(cache.lookup("abcdefghijk", Some("mp3")).await.is_none());
        assert!(cache.lookup("abcdefghijk", Some("m4a")).await.is_some());
        let mut partial = cache.begin("12345678901", "audio/mp4", 9).await.unwrap();
        partial.write(b"abc").await.unwrap();
        assert!(partial.finish().await.is_err());
        assert!(cache.lookup("12345678901", None).await.is_none());
        let restored = AudioCache::new(dir.path()).unwrap();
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
        assert_eq!(restored.status().await.tracks, 1);
        restored
            .configure(CacheOptions {
                enabled: true,
                limit: 0,
                ..Default::default()
            })
            .await
            .unwrap();
        add(&restored, "abcdefghijk").await;
        assert_eq!(restored.status().await.tracks, 2);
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
