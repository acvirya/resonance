//! Measured filesystem usage runs on a worker, independently of the asset writer lock.
use crate::library::Library;
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};
pub const DISK_RESERVE: u64 = 256 * 1024 * 1024;
pub const UNDO_LIMIT: u64 = 1024 * 1024 * 1024;
pub fn tree_bytes(root: &Path) -> Result<u64, String> {
    let mut pending = vec![root.to_path_buf()];
    let mut bytes = 0u64;
    while let Some(path) = pending.pop() {
        let m = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        };
        if m.is_symlink() {
            continue;
        }
        if m.is_file() {
            bytes = bytes.saturating_add(m.len());
        } else if m.is_dir() {
            for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
                pending.push(entry.map_err(|e| e.to_string())?.path());
            }
        }
    }
    Ok(bytes)
}
pub fn available(root: &Path) -> Result<u64, String> {
    #[cfg(feature = "test-tools")]
    if let Ok(bytes) = std::env::var("RESONANCE_TEST_AVAILABLE_BYTES") {
        return bytes.parse::<u64>().map_err(|e| e.to_string());
    }
    fs2::available_space(root).map_err(|e| e.to_string())
}
pub fn check_space(available: u64, additional: u64) -> Result<(), String> {
    if available < DISK_RESERVE.saturating_add(additional) {
        return Err("Ruang disk hampir penuh. Kosongkan penyimpanan sebelum melanjutkan download (cadangan minimum 256 MB).".into());
    }
    Ok(())
}
pub fn ensure_space(root: &Path, additional: u64) -> Result<(), String> {
    check_space(available(root)?, additional)
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageUsage {
    pub undo_bytes: u64,
    pub undo_limit_bytes: u64,
    pub staging_bytes: u64,
    pub database_bytes: u64,
    pub asset_bytes: u64,
    pub free_bytes: Option<u64>,
    pub disk_bytes: Option<u64>,
    pub low_disk: bool,
    pub reserve_bytes: u64,
}
impl Library {
    pub fn storage_usage(&self) -> Result<StorageUsage, String> {
        let free = available(self.root()).ok();
        Ok(StorageUsage {
            undo_bytes: tree_bytes(&self.root().join("undo"))?,
            undo_limit_bytes: UNDO_LIMIT,
            staging_bytes: tree_bytes(&self.root().join("staging"))?,
            database_bytes: tree_bytes(&self.root().join("data"))?,
            asset_bytes: tree_bytes(&self.root().join("downloads"))?,
            free_bytes: free,
            disk_bytes: fs2::total_space(self.root()).ok(),
            low_disk: free.is_some_and(|n| n < DISK_RESERVE),
            reserve_bytes: DISK_RESERVE,
        })
    }
}
#[tauri::command]
pub async fn storage_usage(
    state: tauri::State<'_, crate::online::OnlineState>,
) -> Result<StorageUsage, String> {
    state.library()?.run(|db| db.storage_usage()).await
}

// Loaded once per cleanup pass: avoids rescanning the complete Undo journal for each removed asset.
pub(crate) struct Quarantine {
    owners: std::collections::HashMap<PathBuf, PathBuf>,
    used: u64,
    limit: u64,
    folders: std::collections::VecDeque<(PathBuf, u64)>,
}
impl Quarantine {
    pub(crate) fn load(db: &Library) -> Result<Self, String> {
        let connection = db.connect()?;
        let mut statement = connection.prepare("SELECT m.event_id,m.youtube_id FROM undo_media m JOIN undo_events e ON e.id=m.event_id WHERE e.created>=?1 ORDER BY e.rowid DESC").map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([crate::library::now() - 86_400_000], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let mut owners = std::collections::HashMap::new();
        for row in rows {
            let (event, source) = row.map_err(|e| e.to_string())?;
            if uuid::Uuid::parse_str(&event).is_err() || crate::online::video_url(&source).is_err()
            {
                continue;
            }
            owners.entry(db.asset_dir(&source)).or_insert_with(|| {
                db.root()
                    .join("undo")
                    .join(event)
                    .join(crate::library::source_key(&source))
            });
        }
        let mut folders = Vec::new();
        let root = db.root().join("undo");
        if root.is_dir() {
            for event in fs::read_dir(root).map_err(|e| e.to_string())? {
                let event = event.map_err(|e| e.to_string())?;
                if !event.file_type().map_err(|e| e.to_string())?.is_dir() {
                    continue;
                }
                for folder in fs::read_dir(event.path()).map_err(|e| e.to_string())? {
                    let folder = folder.map_err(|e| e.to_string())?;
                    if folder.file_type().map_err(|e| e.to_string())?.is_dir() {
                        folders.push((
                            folder.path(),
                            tree_bytes(&folder.path())?,
                            event.metadata().ok().and_then(|m| m.modified().ok()),
                        ));
                    }
                }
            }
        }
        folders.sort_by_key(|f| f.2);
        let mut result = Self {
            limit: UNDO_LIMIT,
            used: folders.iter().map(|f| f.1).sum(),
            owners,
            folders: folders.into_iter().map(|(p, n, _)| (p, n)).collect(),
        };
        result.trim(0)?;
        Ok(result)
    }
    fn trim(&mut self, incoming: u64) -> Result<(), String> {
        while self.used.saturating_add(incoming) > self.limit {
            let Some((path, bytes)) = self.folders.pop_front() else {
                break;
            };
            // Locked files remain accounted for; never evict the journal or catalogue itself.
            if fs::remove_dir_all(&path).is_ok() || !path.exists() {
                self.used = self.used.saturating_sub(bytes);
            }
        }
        Ok(())
    }
    pub(crate) fn move_asset(&mut self, path: &Path) -> Result<bool, String> {
        let Some(target) = self.owners.get(path).cloned() else {
            return Ok(false);
        };
        if target.exists() {
            return Ok(false);
        }
        let bytes = tree_bytes(path)?;
        // An oversized deletion still has catalogue Undo, but does not retain its audio.
        if bytes > self.limit {
            return Ok(false);
        }
        self.trim(bytes)?;
        if self.used.saturating_add(bytes) > self.limit {
            return Ok(false);
        }
        fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
        if path.exists() {
            fs::rename(path, &target).map_err(|e| e.to_string())?;
        }
        self.used += bytes;
        self.folders.push_back((target, bytes));
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reserves_headroom_and_handles_overflow_without_wrapping() {
        assert!(check_space(DISK_RESERVE + 100, 100).is_ok());
        assert!(check_space(DISK_RESERVE - 1, 0).is_err());
        assert!(check_space(DISK_RESERVE + 100, 101).is_err());
        assert!(check_space(100, u64::MAX).is_err());
    }
}

#[cfg(test)]
mod quarantine_tests {
    use super::*;
    #[test]
    fn evicts_oldest_audio_before_moving_new_audio_and_never_retains_an_oversized_asset() {
        let root = tempfile::tempdir().unwrap();
        let mut q = Quarantine {
            owners: Default::default(),
            used: 0,
            limit: 20,
            folders: Default::default(),
        };
        for i in 0..4 {
            let source = root.path().join(format!("source{i}"));
            let target = root.path().join(format!("undo{i}"));
            fs::create_dir(&source).unwrap();
            fs::write(source.join("audio"), vec![0; if i == 3 { 21 } else { 10 }]).unwrap();
            q.owners.insert(source.clone(), target.clone());
            if i == 3 {
                assert!(!q.move_asset(&source).unwrap());
                assert!(!target.exists());
            } else {
                assert!(q.move_asset(&source).unwrap());
                assert!(q.used <= 20);
            }
        }
        assert!(!root.path().join("undo0").exists());
        assert!(root.path().join("undo1").exists() && root.path().join("undo2").exists());
    }
}
