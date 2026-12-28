//! Optimistic asset audit: no SQLite transaction or asset mutex is held while hashing.
use super::{Asset, MediaStorage, now, write_manifest};
use crate::history;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(crate) struct AuditJob {
    id: String,
    cancel: Arc<AtomicBool>,
}
#[derive(Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Audit {
    pub checked: usize,
    pub missing: usize,
    pub corrupt: usize,
    pub manifests: usize,
    pub covers: usize,
    pub recovered: usize,
    pub incomplete: usize,
    pub skipped: usize,
    pub repaired: bool,
    pub cancelled: bool,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditProgress {
    pub checked: usize,
    pub total: usize,
    pub bytes: u64,
    pub phase: &'static str,
}
#[derive(PartialEq, Eq, Clone)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
}
fn stamp(path: &Path) -> Option<Stamp> {
    let m = fs::symlink_metadata(path).ok()?;
    (m.is_file() && !m.is_symlink()).then(|| Stamp {
        len: m.len(),
        modified: m.modified().ok(),
        created: m.created().ok(),
    })
}
fn directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.is_symlink())
}
fn manifest(path: &Path) -> Option<Asset> {
    let file = path.join("manifest.json");
    if stamp(&file)?.len > 65536 {
        return None;
    }
    serde_json::from_reader(fs::File::open(file).ok()?).ok()
}
struct Snapshot {
    id: String,
    json: Option<String>,
    generation: Option<i64>,
    member: bool,
    folder: PathBuf,
    manifest: Option<Asset>,
}
enum Change {
    Remove,
    Save(Asset),
}
struct Candidate {
    snapshot: Snapshot,
    change: Change,
    // Recheck all inspected filesystem inputs after reacquiring the publication mutex.
    files: Vec<(PathBuf, Option<Stamp>)>,
}
fn valid_audio(
    asset: &Asset,
    folder: &Path,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(u64),
) -> Result<bool> {
    if !asset.valid() || !directory(folder) || !folder.parent().is_some_and(directory) {
        return Ok(false);
    }
    let path = folder.join(format!("{}.{}", asset.sha256, asset.extension));
    let Some(before) = stamp(&path) else {
        return Ok(false);
    };
    if before.len != asset.bytes {
        return Ok(false);
    }
    let mut input = fs::File::open(&path).map_err(err)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let n = input.read(&mut buffer).map_err(err)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        progress(n as u64);
    }
    Ok(stamp(&path).as_ref() == Some(&before) && format!("{:x}", hash.finalize()) == asset.sha256)
}
impl MediaStorage {
    fn audit_snapshot(&self, id: &str, json: Option<String>) -> Result<Snapshot> {
        let track: Option<(i64, bool, bool)> = self
            .connect()?
            .query_row(
                "SELECT generation,in_library,removed FROM tracks WHERE youtube_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)?;
        let folder = self.asset_dir(id);
        Ok(Snapshot {
            id: id.into(),
            json,
            generation: track.filter(|t| !t.2).map(|t| t.0),
            member: track.is_some_and(|t| t.1 && !t.2),
            manifest: manifest(&folder),
            folder,
        })
    }
    fn inspect(
        &self,
        snapshot: Snapshot,
        cancel: &AtomicBool,
        report: &mut Audit,
        progress: &mut impl FnMut(u64),
    ) -> Result<Option<Candidate>> {
        let asset = snapshot
            .json
            .as_ref()
            .and_then(|json| serde_json::from_str::<Asset>(json).ok())
            .filter(|a| a.youtube_id == snapshot.id);
        let mut watched = vec![(
            snapshot.folder.join("manifest.json"),
            stamp(&snapshot.folder.join("manifest.json")),
        )];
        for a in asset.iter().chain(snapshot.manifest.iter()) {
            if a.valid() {
                let path = snapshot
                    .folder
                    .join(format!("{}.{}", a.sha256, a.extension));
                watched.push((path.clone(), stamp(&path)));
                if let Some(cover) = &a.cover {
                    let path = snapshot.folder.join(cover);
                    watched.push((path.clone(), stamp(&path)));
                }
            }
        }
        let valid = match &asset {
            Some(a) => valid_audio(a, &snapshot.folder, cancel, progress)?,
            None => false,
        };
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let change = if valid {
            let mut a = asset.unwrap();
            let mut changed = false;
            if a.cover
                .as_ref()
                .is_some_and(|cover| stamp(&snapshot.folder.join(cover)).is_none())
            {
                a.cover = None;
                report.covers += 1;
                changed = true;
            }
            if snapshot
                .manifest
                .as_ref()
                .is_none_or(|m| serde_json::to_string(m).ok() != serde_json::to_string(&a).ok())
            {
                report.manifests += 1;
                changed = true;
            }
            if !changed {
                return Ok(None);
            }
            Change::Save(a)
        } else {
            let recovered = match &snapshot.manifest {
                Some(a) if a.youtube_id == snapshot.id => {
                    valid_audio(a, &snapshot.folder, cancel, progress)?
                }
                _ => false,
            };
            if cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            if recovered && snapshot.generation.is_some() {
                let mut a = snapshot.manifest.clone().unwrap();
                a.pinned &= snapshot.member;
                if a.cover
                    .as_ref()
                    .is_some_and(|c| stamp(&snapshot.folder.join(c)).is_none())
                {
                    a.cover = None;
                    report.covers += 1;
                }
                report.recovered += 1;
                Change::Save(a)
            } else if snapshot.json.is_some() {
                if !snapshot.folder.exists()
                    || asset.as_ref().is_some_and(|a| {
                        a.valid()
                            && stamp(
                                &snapshot
                                    .folder
                                    .join(format!("{}.{}", a.sha256, a.extension)),
                            )
                            .is_none()
                    })
                {
                    report.missing += 1;
                } else {
                    report.corrupt += 1;
                }
                Change::Remove
            } else {
                report.incomplete += 1;
                return Ok(None);
            }
        };
        Ok(Some(Candidate {
            snapshot,
            change,
            files: watched,
        }))
    }
    fn apply_audit_batch(&self, candidates: Vec<Candidate>, cancel: &AtomicBool) -> Result<usize> {
        if candidates.is_empty() {
            return Ok(0);
        }
        let guard = loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(candidates.len());
            }
            match self.assets.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(e) => return Err(err(e)),
            }
        };
        let mut db = self.connect()?;
        db.busy_timeout(Duration::from_millis(100)).map_err(err)?;
        let tx = match db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) {
            Ok(tx) => tx,
            Err(rusqlite::Error::SqliteFailure(e, _))
                if matches!(
                    e.code,
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                ) =>
            {
                return Ok(candidates.len());
            }
            Err(e) => return Err(err(e)),
        };
        let mut skipped = 0;
        let mut recording = false;
        for c in candidates {
            if cancel.load(Ordering::Relaxed) {
                return Ok(skipped);
            } // Drop transaction: current batch rolls back.
            let current: Option<String> = tx
                .query_row(
                    "SELECT json FROM assets WHERE youtube_id=?1",
                    [&c.snapshot.id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            let generation: Option<i64> = tx
                .query_row(
                    "SELECT generation FROM tracks WHERE youtube_id=?1 AND removed=0",
                    [&c.snapshot.id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            if current != c.snapshot.json
                || generation != c.snapshot.generation
                || c.files.iter().any(|(path, old)| stamp(path) != *old)
            {
                skipped += 1;
                continue;
            }
            if !recording {
                history::begin(&tx, "Repair storage batch")?;
                recording = true;
            }
            match c.change {
                Change::Remove => {
                    // A rejected manifest must not be adopted again by the next publication.
                    let file = c.snapshot.folder.join("manifest.json");
                    if file.exists() {
                        fs::remove_file(file).map_err(err)?;
                    }
                    tx.execute("DELETE FROM assets WHERE youtube_id=?1", [&c.snapshot.id])
                        .map_err(err)?;
                    tx.execute(
                        "UPDATE tracks SET generation=generation+1 WHERE youtube_id=?1",
                        [&c.snapshot.id],
                    )
                    .map_err(err)?;
                }
                Change::Save(asset) => {
                    if !directory(&c.snapshot.folder) {
                        skipped += 1;
                        continue;
                    }
                    write_manifest(&c.snapshot.folder, &asset)?;
                    tx.execute("INSERT INTO assets VALUES(?1,?2,?3,?4) ON CONFLICT(youtube_id) DO UPDATE SET json=excluded.json,pinned=excluded.pinned",
                        params![c.snapshot.id,serde_json::to_string(&asset).map_err(err)?,now(),asset.pinned]).map_err(err)?;
                }
            }
        }
        if recording {
            history::finish(&tx)?;
        }
        tx.commit().map_err(err)?;
        drop(guard);
        Ok(skipped)
    }
    pub fn audit_catalogue(&self, repair: bool) -> Result<Audit> {
        self.audit_catalogue_controlled(repair, &AtomicBool::new(false), |_| {})
    }
    pub fn audit_catalogue_controlled(
        &self,
        repair: bool,
        cancel: &AtomicBool,
        mut progress: impl FnMut(AuditProgress),
    ) -> Result<Audit> {
        let mut report = Audit {
            repaired: repair,
            ..Default::default()
        };
        let mut state = AuditProgress {
            checked: 0,
            total: self
                .connect()?
                .query_row("SELECT count(*) FROM assets", [], |r| r.get::<_, i64>(0))
                .map_err(err)? as usize,
            bytes: 0,
            phase: "scanning",
        };
        progress(state.clone());
        let mut cursor = String::new();
        let mut known = HashSet::new();
        let mut candidates = Vec::new();
        let mut last = Instant::now() - Duration::from_millis(100);
        loop {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            // Keyset pages release the read snapshot before any filesystem work.
            let rows=self.connect()?.prepare("SELECT youtube_id,json FROM assets WHERE youtube_id>?1 ORDER BY youtube_id LIMIT 32").map_err(err)?
                .query_map([&cursor],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<std::result::Result<Vec<_>,_>>().map_err(err)?;
            if rows.is_empty() {
                break;
            }
            for (id, json) in rows {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                cursor = id.clone();
                known.insert(id.clone());
                state.phase = "hashing";
                progress(state.clone());
                let snapshot = self.audit_snapshot(&id, Some(json))?;
                let result = self.inspect(snapshot, cancel, &mut report, &mut |bytes| {
                    state.bytes += bytes;
                    if last.elapsed() >= Duration::from_millis(100) {
                        progress(state.clone());
                        last = Instant::now();
                    }
                })?;
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                report.checked += 1;
                state.checked = report.checked;
                if let Some(c) = result {
                    candidates.push(c);
                }
            }
            state.phase = "validating";
            progress(state.clone());
            if repair {
                report.skipped +=
                    self.apply_audit_batch(std::mem::take(&mut candidates), cancel)?;
            } else {
                candidates.clear();
            }
            progress(state.clone());
            std::thread::yield_now();
        }
        // Discover orphan manifests incrementally, without retaining their JSON or opening a long read transaction.
        'shards: for shard in fs::read_dir(self.root().join("downloads/youtube")).map_err(err)? {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let shard = shard.map_err(err)?;
            if !directory(&shard.path()) {
                continue;
            }
            for entry in fs::read_dir(shard.path()).map_err(err)? {
                if cancel.load(Ordering::Relaxed) {
                    break 'shards;
                }
                let folder = entry.map_err(err)?.path();
                if !directory(&folder) {
                    continue;
                }
                let Some(asset) = manifest(&folder) else {
                    report.incomplete += 1;
                    continue;
                };
                if known.contains(&asset.youtube_id)
                    || folder != self.asset_dir(&asset.youtube_id)
                    || self.asset(&asset.youtube_id)?.is_some()
                {
                    continue;
                }
                state.total += 1;
                state.phase = "hashing";
                progress(state.clone());
                let snapshot = self.audit_snapshot(&asset.youtube_id, None)?;
                let result = self.inspect(snapshot, cancel, &mut report, &mut |bytes| {
                    state.bytes += bytes;
                    if last.elapsed() >= Duration::from_millis(100) {
                        progress(state.clone());
                        last = Instant::now();
                    }
                })?;
                if cancel.load(Ordering::Relaxed) {
                    break 'shards;
                }
                report.checked += 1;
                state.checked = report.checked;
                if let Some(c) = result {
                    candidates.push(c);
                }
                if candidates.len() >= 32 {
                    state.phase = "validating";
                    progress(state.clone());
                    if repair {
                        report.skipped +=
                            self.apply_audit_batch(std::mem::take(&mut candidates), cancel)?;
                    } else {
                        candidates.clear();
                    }
                }
            }
        }
        if repair && !cancel.load(Ordering::Relaxed) {
            state.phase = "validating";
            progress(state.clone());
            report.skipped += self.apply_audit_batch(candidates, cancel)?;
        }
        report.incomplete += fs::read_dir(self.root().join("staging"))
            .map_err(err)?
            .filter_map(|e| e.ok())
            .filter(|e| stamp(&e.path()).is_some())
            .count();
        report.cancelled = cancel.load(Ordering::Relaxed);
        state.phase = if report.cancelled {
            "cancelled"
        } else {
            "complete"
        };
        progress(state);
        Ok(report)
    }
}
#[tauri::command]
pub async fn catalogue_audit<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, MediaStorage>,
    repair: bool,
    job_id: String,
) -> Result<Audit> {
    use tauri::Emitter;
    let library = state.inner().clone();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = library.audit.lock().map_err(err)?;
        if active.is_some() {
            return Err("A storage audit is already running".into());
        }
        *active = Some(AuditJob {
            id: job_id.clone(),
            cancel: cancel.clone(),
        });
    }
    let result = library
        .run(move |db| {
            use tauri::Manager;
            let task = app
                .try_state::<crate::tasks::Tasks>()
                .map(|tasks| tasks.start("storage.audit", "running"));
            let mut emitted = Instant::now() - Duration::from_millis(100);
            db.audit_catalogue_controlled(repair, &cancel, |progress| {
                // Small files can complete faster than a WebView can consume per-file events.
                // Keep cancellation/completion immediate and coalesce intermediate IPC progress.
                if emitted.elapsed() < Duration::from_millis(100)
                    && !matches!(progress.phase, "complete" | "cancelled")
                {
                    return;
                }
                emitted = Instant::now();
                if let Some(task) = &task
                    && progress.total > 0
                {
                    task.progress(100. * progress.checked as f64 / progress.total as f64);
                }
                let _ = app.emit(
                    "catalogue-audit-progress",
                    serde_json::json!({"jobId":job_id,"progress":progress}),
                );
            })
        })
        .await;
    *library.audit.lock().map_err(err)? = None;
    result
}
#[tauri::command]
pub fn cancel_catalogue_audit(state: tauri::State<'_, MediaStorage>, job_id: String) -> Result<()> {
    let library = state.inner();
    let active = library.audit.lock().map_err(err)?;
    if let Some(job) = active.as_ref().filter(|j| j.id == job_id) {
        job.cancel.store(true, Ordering::Relaxed);
    }
    Ok(())
}
