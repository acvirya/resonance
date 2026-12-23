//! Bounded local backups: daily portable catalogue and an untouched database before migration.
use crate::catalogue::Catalogue;
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn directory(root: &Path) -> PathBuf {
    root.join("data/backups")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalBackup {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub created: u64,
    pub kind: String,
}

fn backup_kind(name: &str) -> Option<&'static str> {
    let kind = [
        "daily",
        "before-restore",
        "pre-migration",
        "before-update",
        "before-sync",
    ]
    .into_iter()
    .find(|kind| name.starts_with(kind))?;
    let suffix = name.strip_prefix(kind)?.strip_prefix('-')?;
    let (timestamp, rest) = suffix.split_once('-')?;
    timestamp.parse::<u64>().ok()?;
    let id = if kind == "pre-migration" {
        let (version, id) = rest.strip_prefix('v')?.split_once('-')?;
        version.parse::<u32>().ok()?;
        id.strip_suffix(".sqlite")?
    } else {
        rest.strip_suffix(".json")?
    };
    (uuid::Uuid::parse_str(id).ok()?.to_string() == id).then_some(kind)
}

fn list(root: &Path) -> Result<Vec<LocalBackup>> {
    let dir = directory(root);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut backups = Vec::new();
    for entry in fs::read_dir(dir).map_err(err)? {
        let entry = entry.map_err(err)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(kind) = backup_kind(&name) else {
            continue;
        };
        if !entry.file_type().map_err(err)?.is_file() {
            continue;
        }
        let meta = entry.metadata().map_err(err)?;
        let modified = meta.modified().map_err(err)?;
        backups.push((
            modified,
            LocalBackup {
                name,
                kind: kind.into(),
                path: entry.path().to_string_lossy().into_owned(),
                bytes: meta.len(),
                created: modified.duration_since(UNIX_EPOCH).map_err(err)?.as_secs(),
            },
        ));
    }
    backups.sort_by(|(at, a), (bt, b)| bt.cmp(at).then_with(|| b.name.cmp(&a.name)));
    Ok(backups.into_iter().map(|(_, backup)| backup).collect())
}
fn retain(root: &Path, kind: &str, published: &str, limit: usize) -> Result<()> {
    // Timestamps may tie or move backwards. Always reserve one slot for this publication.
    for backup in list(root)?
        .into_iter()
        .filter(|b| b.kind == kind && b.name != published)
        .skip(limit - 1)
    {
        fs::remove_file(backup.path).map_err(err)?;
    }
    Ok(())
}
pub fn before_migration(root: &Path, target_version: i64) -> Result<()> {
    let path = root.join("data/local.db");
    if !path.is_file() {
        return Ok(());
    }
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(err)?;
    db.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(err)?;
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(err)?;
    if version > target_version {
        return Err("This catalogue was created by a newer version of Resonance".into());
    }
    if version == target_version {
        return Ok(());
    }
    fs::create_dir_all(directory(root)).map_err(err)?;
    let temp = tempfile::NamedTempFile::new_in(directory(root)).map_err(err)?;
    let estimate: i64 = db
        .query_row(
            "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    crate::media_storage::usage::ensure_space(root, estimate.max(0) as u64)?;
    // VACUUM INTO sees committed WAL data and never modifies the original schema.
    db.execute("VACUUM INTO ?1", [temp.path().to_string_lossy().as_ref()])
        .map_err(err)?;
    temp.as_file().sync_all().map_err(err)?;
    let name = format!(
        "pre-migration-{}-v{version}-{}.sqlite",
        now(),
        uuid::Uuid::new_v4()
    );
    temp.persist(directory(root).join(&name)).map_err(err)?;
    retain(root, "pre-migration", &name, 3)
}
impl Catalogue {
    pub fn local_backups(&self) -> Result<Vec<LocalBackup>> {
        list(self.root())
    }
    pub fn automatic_backup(&self, kind: &str, force: bool) -> Result<bool> {
        if !["daily", "before-restore", "before-update", "before-sync"].contains(&kind) {
            return Err("Invalid backup type".into());
        }
        let dir = directory(self.root());
        fs::create_dir_all(&dir).map_err(err)?;
        // Serialize backup publishers only; no asset mutex or writer transaction during export.
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("publisher.lock"))
            .map_err(err)?;
        fs2::FileExt::try_lock_exclusive(&lock).map_err(err)?;
        if !force
            && list(self.root())?.iter().any(|b| {
                b.kind == kind && now().checked_sub(b.created).is_some_and(|age| age < 86_400)
            })
        {
            return Ok(false);
        }
        crate::media_storage::usage::ensure_space(self.root(), 8 * 1024 * 1024)?;
        let name = format!("{kind}-{}-{}.json", now(), uuid::Uuid::new_v4());
        self.export_catalogue_to(&dir.join(&name), true)?;
        retain(
            self.root(),
            kind,
            &name,
            if kind == "daily" { 7 } else { 3 },
        )?;
        Ok(true)
    }
}
#[tauri::command]
pub async fn catalogue_backups(state: tauri::State<'_, Catalogue>) -> Result<Vec<LocalBackup>> {
    state.run(|db| db.local_backups()).await
}
