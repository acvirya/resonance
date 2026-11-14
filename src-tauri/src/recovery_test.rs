//! Inert in production. Only owned child processes in the recovery tests enable these hooks.
pub(crate) fn checkpoint(point: &str) {
    #[cfg(feature = "test-tools")]
    if std::env::var("RESONANCE_TEST_CRASH_AT").is_ok_and(|p| p == point) {
        let signal = std::env::var_os("RESONANCE_TEST_SIGNAL").expect("test signal path");
        std::fs::write(signal, point).expect("publish checkpoint");
        loop {
            std::thread::park();
        }
    }
    let _ = point;
}
pub(crate) fn disk_failure(point: &str) -> Result<(), String> {
    #[cfg(feature = "test-tools")]
    if std::env::var("RESONANCE_TEST_DISK_FULL_AT").is_ok_and(|p| p == point) {
        return Err(
            std::io::Error::from_raw_os_error(if cfg!(windows) { 112 } else { 28 }).to_string(),
        );
    }
    let _ = point;
    Ok(())
}

pub(crate) fn limit_database(db: &rusqlite::Connection) -> Result<(), String> {
    #[cfg(feature = "test-tools")]
    if std::env::var_os("RESONANCE_TEST_SQLITE_FULL").is_some() {
        let pages: i64 = db
            .query_row("PRAGMA page_count", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        db.pragma_update(None, "max_page_count", pages)
            .map_err(|e| e.to_string())?;
    }
    let _ = db;
    Ok(())
}
