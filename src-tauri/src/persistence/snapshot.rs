use super::{Result, err};
use rusqlite::Connection;
use std::path::Path;

/// Publish a domain-owned SQLite snapshot after copying committed rows from a read-only source.
pub(crate) fn export(
    root: &Path,
    source: &Path,
    path: &Path,
    application_id: i32,
    schema: &str,
) -> Result<()> {
    let parent = path
        .parent()
        .filter(|directory| directory.is_dir())
        .ok_or("The backup folder is unavailable")?;
    if parent
        .canonicalize()
        .map_err(err)?
        .starts_with(root.canonicalize().map_err(err)?)
    {
        return Err("Save the backup outside Resonance's internal storage".into());
    }
    let mut uri =
        reqwest::Url::from_file_path(source).map_err(|_| "Invalid source database path")?;
    uri.query_pairs_mut().append_pair("mode", "ro");
    let temp = tempfile::NamedTempFile::new_in(parent).map_err(err)?;
    let mut db = Connection::open(temp.path()).map_err(err)?;
    db.execute("ATTACH DATABASE ?1 AS source", [uri.as_str()])
        .map_err(err)?;
    let estimate: i64 = db.query_row(
        "SELECT page_count * page_size FROM pragma_page_count('source'), pragma_page_size('source')",
        [],
        |row| row.get(0),
    ).map_err(err)?;
    crate::media_storage::usage::ensure_space(parent, estimate.max(0) as u64)?;
    let tx = db.transaction().map_err(err)?;
    tx.pragma_update(None, "application_id", application_id)
        .map_err(err)?;
    tx.pragma_update(None, "user_version", 1).map_err(err)?;
    tx.execute_batch(schema).map_err(err)?;
    tx.commit().map_err(err)?;
    db.close().map_err(|(_, error)| err(error))?;
    temp.as_file().sync_all().map_err(err)?;
    temp.persist(path).map_err(err)?;
    Ok(())
}
