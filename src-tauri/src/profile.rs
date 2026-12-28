#[cfg(windows)]
pub(crate) mod location;

use std::{fs, io, path::Path};

const CREDENTIAL_NAMESPACE: &str = ".credential-namespace";

pub(crate) fn credential_namespace(root: &Path) -> io::Result<String> {
    match fs::read_to_string(root.join(CREDENTIAL_NAMESPACE)) {
        Ok(value) if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) => Ok(value),
        Ok(_) => Err(io::Error::other("Invalid profile credential namespace")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(crate::persistence::source_key(&root.to_string_lossy()))
        }
        Err(error) => Err(error),
    }
}

/// The file handle keeps the operating-system lock alive until the app exits.
pub(crate) struct ProfileLease {
    _lock: fs::File,
}

impl ProfileLease {
    pub(crate) fn acquire(root: &Path) -> io::Result<Option<Self>> {
        fs::create_dir_all(root)?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(".instance.lock"))?;
        // Keep the lock file in place so concurrent launches open the same file.
        match fs2::FileExt::try_lock_exclusive(&lock) {
            Ok(()) => Ok(Some(Self { _lock: lock })),
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_per_profile_until_owner_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let other = dir.path().join("other");
        let lease = ProfileLease::acquire(&first).unwrap().unwrap();
        assert!(ProfileLease::acquire(&first).unwrap().is_none());
        assert!(ProfileLease::acquire(&other).unwrap().is_some());
        drop(lease);
        assert!(ProfileLease::acquire(&first).unwrap().is_some());
    }
}
