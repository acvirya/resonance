//! Shared profile database connection policy.
pub(crate) mod document;
mod metadata_migration;
pub(crate) mod snapshot;
pub(crate) use metadata_migration::install as migrate_metadata;

use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
type Result<T> = std::result::Result<T, String>;
pub(crate) const SCHEMA_VERSION: i64 = 22;

pub(crate) fn migrate_batch_recovery(db: &mut Connection) -> Result<()> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    let version: i64 = tx
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(err)?;
    if version < 20 {
        tx.execute_batch(crate::llm_metadata::ELIGIBILITY_TRIGGERS)
            .map_err(err)?;
        tx.pragma_update(None, "user_version", 20).map_err(err)?;
    }
    if version < 22 {
        // Clearing the history keeps the applied metadata and its extraction identity.
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS cleared_metadata_history (
                youtube_id TEXT PRIMARY KEY REFERENCES tracks(youtube_id) ON DELETE CASCADE,
                extraction_id TEXT NOT NULL
            );",
        )
        .map_err(err)?;
        tx.pragma_update(None, "user_version", 22).map_err(err)?;
    }
    tx.commit().map_err(err)
}

#[derive(Clone)]
pub(crate) struct Database {
    root: Arc<PathBuf>,
}
impl Database {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: Arc::new(root.to_path_buf()),
        }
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

pub(crate) fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
