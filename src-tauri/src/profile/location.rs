//! The default profile keeps the instance lock and the atomic location pointer.
//! A relocation runs before any native database or background task is opened.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::State;

const POINTER: &str = ".location.json";
const LOCK: &str = ".instance.lock";
const MARKER: &str = ".resonance-profile";
const REPARSE_POINT: u32 = 0x400;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Location {
    current: PathBuf,
    pending: Option<PathBuf>,
    warning: Option<String>,
}

pub(crate) struct ProfileLocation {
    home: PathBuf,
    state: Mutex<Location>,
}

fn write_pointer(home: &Path, location: &Location) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(home)?;
    serde_json::to_writer(&mut temp, location)?;
    temp.as_file().sync_all()?;
    temp.persist(home.join(POINTER))?;
    Ok(())
}

fn plain(path: &Path) -> io::Result<fs::Metadata> {
    let info = fs::symlink_metadata(path)?;
    if info.file_attributes() & REPARSE_POINT != 0 {
        return Err(io::Error::other(
            "Links and junctions are not supported in managed storage.",
        ));
    }
    Ok(info)
}

fn destination(parent: &Path, current: &Path, home: &Path) -> io::Result<PathBuf> {
    if !parent.is_absolute() || !plain(parent)?.is_dir() {
        return Err(io::Error::other("Choose an existing folder."));
    }
    let resolved = parent.canonicalize()?;
    let path = resolved.to_string_lossy();
    if !path.starts_with(r"\\?\")
        || !path.as_bytes().get(5..7).is_some_and(|s| s == b":\\")
        || resolved.starts_with(current.canonicalize()?)
        || resolved.starts_with(home.canonicalize()?)
    {
        return Err(io::Error::other(
            "Choose a local folder outside the current library.",
        ));
    }
    let dir = tempfile::tempdir_in(&resolved)?;
    let file = dir.path().join("test");
    let moved = dir.path().join("moved");
    let mut probe = File::create_new(&file)?;
    probe.write_all(b"Resonance")?;
    probe.sync_all()?;
    drop(probe);
    fs::rename(file, &moved)?;
    if fs::read(&moved)? != b"Resonance" {
        return Err(io::Error::other(
            "Could not verify the folder permission test.",
        ));
    }
    fs::remove_file(moved)?;
    dir.close()?;
    Ok(PathBuf::from(&path[4..]))
}

struct Entry {
    relative: PathBuf,
    directory: bool,
    size: u64,
}

fn inventory(root: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(dir) = stack.pop() {
        for item in fs::read_dir(root.join(&dir))? {
            let item = item?;
            let relative = dir.join(item.file_name());
            if dir.as_os_str().is_empty()
                && [LOCK, POINTER, MARKER]
                    .iter()
                    .any(|s| relative == Path::new(s))
            {
                continue;
            }
            let info = plain(&item.path())?;
            if info.is_dir() {
                stack.push(relative.clone());
            } else if !info.is_file() {
                return Err(io::Error::other("Unsupported file in the library."));
            }
            entries.push(Entry {
                relative,
                directory: info.is_dir(),
                size: info.len(),
            });
        }
    }
    Ok(entries)
}

fn copy_verified(from: &Path, to: &Path, size: u64) -> io::Result<()> {
    let mut input = File::open(from)?;
    let modified = input.metadata()?.modified()?;
    let mut output = File::create_new(to)?;
    if io::copy(&mut input, &mut output)? != size {
        return Err(io::Error::other("A library file changed during the move."));
    }
    // Backup rotation and the daily schedule use the original modification time.
    output.set_modified(modified)?;
    output.sync_all()?;
    drop(output);
    let mut source = BufReader::with_capacity(256 * 1024, File::open(from)?);
    let mut copy = BufReader::with_capacity(256 * 1024, File::open(to)?);
    let mut buffer = vec![0; 256 * 1024];
    let mut received = vec![0; buffer.len()];
    loop {
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        copy.read_exact(&mut received[..count])?;
        if received[..count] != buffer[..count] {
            return Err(io::Error::other(
                "The copied file differs from the original.",
            ));
        }
    }
    if copy.read(&mut buffer[..1])? != 0 {
        return Err(io::Error::other("The copied file has extra data."));
    }
    Ok(())
}

fn relocate(home: &Path, old: &Path, parent: &Path) -> io::Result<Location> {
    let parent = destination(parent, old, home)?;
    let entries = inventory(old)?;
    let bytes = entries
        .iter()
        .fold(0u64, |n, item| n.saturating_add(item.size));
    crate::media_storage::usage::ensure_space(&parent, bytes).map_err(io::Error::other)?;
    let target = tempfile::Builder::new()
        .prefix("Resonance-")
        .tempdir_in(&parent)?;
    let new = target.path();
    for item in &entries {
        let path = new.join(&item.relative);
        if item.directory {
            fs::create_dir(path)?;
        } else {
            copy_verified(&old.join(&item.relative), &path, item.size)?;
        }
    }
    // Keep the original keyring namespace when moving a pre-existing profile.
    let namespace = super::credential_namespace(old)?;
    if !new.join(super::CREDENTIAL_NAMESPACE).exists() {
        let mut file = File::create_new(new.join(super::CREDENTIAL_NAMESPACE))?;
        file.write_all(namespace.as_bytes())?;
        file.sync_all()?;
    }
    // Pending media deletions are the only absolute paths in the native catalogue.
    let db = rusqlite::Connection::open_with_flags(
        new.join("data/local.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )
    .map_err(io::Error::other)?;
    let old_prefix = old.join("downloads/youtube");
    let new_prefix = new.join("downloads/youtube");
    db.execute("UPDATE cleanup SET path = ?1 || substr(path, length(?2)+1) WHERE substr(path,1,length(?2))=?2",
        [new_prefix.to_string_lossy(), old_prefix.to_string_lossy()]).map_err(io::Error::other)?;
    db.close().map_err(|(_, error)| io::Error::other(error))?;
    File::create_new(new.join(MARKER))?.sync_all()?;
    let mut location = Location {
        current: new.to_owned(),
        pending: None,
        warning: None,
    };
    write_pointer(home, &location)?;
    let _ = target.keep();

    // After publication remove only the verified entries, never the chosen parent.
    for item in entries.iter().rev() {
        let path = old.join(&item.relative);
        let result = if item.directory {
            fs::remove_dir(&path)
        } else {
            fs::remove_file(&path)
        };
        if result.is_err() {
            location.warning = Some(format!(
                "The move succeeded, but some files remain in {}.",
                old.display()
            ));
        }
    }
    if old != home && location.warning.is_none() {
        let _ = fs::remove_file(old.join(MARKER));
        let _ = fs::remove_dir(old);
    }
    if location.warning.is_some() {
        let _ = write_pointer(home, &location);
    }
    Ok(location)
}

impl ProfileLocation {
    pub(crate) fn startup(home: &Path) -> io::Result<(PathBuf, Self)> {
        let mut location = match File::open(home.join(POINTER)) {
            Ok(file) => serde_json::from_reader::<_, Location>(file)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Location {
                current: home.to_owned(),
                pending: None,
                warning: None,
            },
            Err(error) => return Err(error),
        };
        let current = &location.current;
        if current != home
            && (!current.is_absolute()
                || !plain(current)?.is_dir()
                || !current.join(MARKER).is_file()
                || !current.join("data/local.db").is_file())
        {
            return Err(io::Error::other(
                "Reconnect the drive containing your Resonance library.",
            ));
        }
        if let Some(parent) = location.pending.take() {
            match relocate(home, current, &parent) {
                Ok(moved) => location = moved,
                Err(error) => {
                    location.warning = Some(format!(
                        "The library stayed in its original location. {error}"
                    ));
                    write_pointer(home, &location)?;
                }
            }
        }
        Ok((
            location.current.clone(),
            Self {
                home: home.to_owned(),
                state: Mutex::new(location),
            },
        ))
    }

    fn schedule(&self, parent: Option<PathBuf>) -> io::Result<Location> {
        let current = self
            .state
            .lock()
            .map_err(|e| io::Error::other(e.to_string()))?
            .current
            .clone();
        let pending = parent
            .map(|path| destination(&path, &current, &self.home))
            .transpose()?;
        let mut state = self
            .state
            .lock()
            .map_err(|e| io::Error::other(e.to_string()))?;
        let next = Location {
            current,
            pending,
            warning: None,
        };
        write_pointer(&self.home, &next)?;
        *state = next.clone();
        Ok(next)
    }
}

#[tauri::command]
pub(crate) fn storage_location(location: State<'_, ProfileLocation>) -> Result<Location, String> {
    location
        .state
        .lock()
        .map(|state| state.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn schedule_storage_move(
    app: tauri::AppHandle,
    parent: Option<PathBuf>,
) -> Result<Location, String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<ProfileLocation>()
            .schedule(parent)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::ProfileLease;

    fn profile() -> (tempfile::TempDir, PathBuf, ProfileLease, ProfileLocation) {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let lease = ProfileLease::acquire(&home).unwrap().unwrap();
        fs::create_dir(home.join("data")).unwrap();
        let db = rusqlite::Connection::open(home.join("data/local.db")).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE cleanup(path TEXT PRIMARY KEY); CREATE TABLE tracks(id TEXT); INSERT INTO tracks VALUES ('dummy')").unwrap();
        db.execute(
            "INSERT INTO cleanup VALUES(?1)",
            [home.join("downloads/youtube/test").to_string_lossy()],
        )
        .unwrap();
        let (_, state) = ProfileLocation::startup(&home).unwrap();
        (temp, home, lease, state)
    }

    #[test]
    fn moving_a_profile_preserves_backup_age() {
        let (temp, home, _lease, state) = profile();
        let parent = temp.path().join("destination");
        fs::create_dir(&parent).unwrap();
        fs::create_dir_all(home.join("data/backups")).unwrap();
        let backup = "data/backups/daily-1700000000-00000000-0000-0000-0000-000000000001.json";
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        File::create(home.join(backup))
            .unwrap()
            .set_modified(time)
            .unwrap();
        state.schedule(Some(parent)).unwrap();
        let (new, _) = ProfileLocation::startup(&home).unwrap();
        assert_eq!(
            fs::metadata(new.join(backup)).unwrap().modified().unwrap(),
            time
        );
    }

    #[test]
    fn move_twice_preserves_catalogue_and_only_removes_owned_files() {
        let (temp, home, _lease, state) = profile();
        let parent = temp.path().join("destination");
        fs::create_dir(&parent).unwrap();
        fs::write(parent.join("unrelated"), b"keep").unwrap();
        let path = "downloads/youtube/dummy";
        fs::create_dir_all(home.join(path)).unwrap();
        let contents = vec![0xAB; 1024 * 1024 + 3];
        fs::write(home.join(path).join("audio"), &contents).unwrap();
        state.schedule(Some(parent.clone())).unwrap();
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
        let (first, state) = ProfileLocation::startup(&home).unwrap();
        let namespace = crate::persistence::source_key(&home.to_string_lossy());
        assert_eq!(
            super::super::credential_namespace(&first).unwrap(),
            namespace
        );
        assert!(!home.join("data").exists());
        assert_eq!(fs::read(first.join(path).join("audio")).unwrap(), contents);
        assert_eq!(fs::read(parent.join("unrelated")).unwrap(), b"keep");
        assert!(ProfileLease::acquire(&home).unwrap().is_none());
        fs::write(first.join("added"), b"new").unwrap();
        fs::remove_file(first.join(path).join("audio")).unwrap();
        state.schedule(Some(temp.path().into())).unwrap();
        let (second, _) = ProfileLocation::startup(&home).unwrap();
        assert_eq!(
            super::super::credential_namespace(&second).unwrap(),
            namespace
        );
        assert!(!first.exists());
        assert_eq!(fs::read(second.join("added")).unwrap(), b"new");
        assert!(!second.join(path).join("audio").exists());
        let db = rusqlite::Connection::open(second.join("data/local.db")).unwrap();
        let (id, path): (String, String) = db
            .query_row("SELECT id,path FROM tracks, cleanup", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(id, "dummy");
        assert_eq!(PathBuf::from(path), second.join("downloads/youtube/test"));
        drop(db);
        fs::rename(&second, temp.path().join("offline")).unwrap();
        assert!(ProfileLocation::startup(&home).is_err());
        assert!(!home.join("data").exists());
    }

    #[test]
    fn protected_system_directory_is_rejected_for_standard_users() {
        // Never attempt the write probe in System32 on an elevated CI runner.
        if crate::windows_privileges::elevated() != Some(false) {
            return;
        }
        let (temp, home, _lease, state) = profile();
        let protected = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        assert!(state.schedule(Some(protected)).is_err());
        assert!(!home.join(POINTER).exists());
        drop(temp);
    }

    #[test]
    fn invalid_or_unavailable_destination_never_replaces_the_original() {
        let (temp, home, _lease, state) = profile();
        assert!(state.schedule(Some(home.join("data"))).is_err());
        let parent = temp.path().join("destination");
        fs::create_dir(&parent).unwrap();
        state.schedule(Some(parent.clone())).unwrap();
        fs::remove_dir(&parent).unwrap();
        let (root, state) = ProfileLocation::startup(&home).unwrap();
        assert_eq!(root, home);
        assert!(home.join("data/local.db").exists());
        assert!(state.state.lock().unwrap().warning.is_some());
        fs::create_dir(&parent).unwrap();
        state.schedule(Some(parent.clone())).unwrap();
        state.schedule(None).unwrap();
        assert_eq!(ProfileLocation::startup(&home).unwrap().0, home);
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 0);
    }

    #[test]
    fn failed_verification_cleans_staging_without_deleting_source() {
        let (temp, home, _lease, state) = profile();
        let parent = temp.path().join("destination");
        fs::create_dir(&parent).unwrap();
        state.schedule(Some(parent.clone())).unwrap();
        fs::write(home.join("data/local.db"), b"invalid database").unwrap();
        let (root, state) = ProfileLocation::startup(&home).unwrap();
        assert_eq!(root, home);
        assert!(state.state.lock().unwrap().warning.is_some());
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 0);
        assert_eq!(
            fs::read(home.join("data/local.db")).unwrap(),
            b"invalid database"
        );
    }
}
