use super::{
    EventLog, Result,
    aggregation::{DAY_MS, daily_cutoff},
};
use crate::persistence::{err, now};
use rusqlite::{Connection, TransactionBehavior, params};
use std::{collections::HashSet, path::Path};

pub(super) const RAW_AGE: i64 = 90 * DAY_MS;
const BATCH: i64 = 256;
const BACKUP_ID: i32 = 0x5241_4747;
const BACKUP_VERSION: i32 = 4;
const PROJECTIONS: &[&str] = &[
    "remote_sessions",
    "local_revision",
    "peer_account",
    "peer_snapshots",
    "peer_daily",
    "peer_lifetime",
    "track_stats_daily",
    "track_stats_lifetime",
    "playback_session_state",
    "track_queue_summary",
    "queued_autoplay",
    "track_transitions",
    "aggregation_state",
];
const STATE_COLUMNS: &str = "singleton,metrics_version,cursor,verified_at,next_maintenance,maintenance_error,raw_pruned_before,history_id,daily_pruned_before";
const PREFERENCES: &str = "CREATE TABLE recommendation_exclusions(youtube_id TEXT PRIMARY KEY, changed_at INTEGER NOT NULL) WITHOUT ROWID";

pub(super) fn raw_cutoff(db: &Connection) -> Result<i64> {
    db.query_row("SELECT raw_pruned_before FROM aggregation_state", [], |r| {
        r.get(0)
    })
    .map_err(err)
}

impl EventLog {
    pub(super) fn maintain_aggregates(&self) -> Result<()> {
        let mut db = self.connect()?;
        let backup = self
            .catalogue
            .root()
            .join("data/listening-aggregates-v2.backup.db");
        maintain(&mut db, &backup, now())
    }
}

fn matches(db: &Connection, name: &str, columns: &str, left: &str, right: &str) -> Result<bool> {
    db.query_row(
        &format!(
            "SELECT NOT EXISTS(SELECT {columns} FROM {left}.{name} EXCEPT SELECT {columns} FROM {right}.{name})
        AND NOT EXISTS(SELECT {columns} FROM {right}.{name} EXCEPT SELECT {columns} FROM {left}.{name})"
        ),
        [],
        |r| r.get(0),
    )
    .map_err(err)
}

fn readonly(path: &Path) -> Result<String> {
    let mut uri =
        reqwest::Url::from_file_path(path).map_err(|_| "Invalid aggregate database path")?;
    uri.query_pairs_mut().append_pair("mode", "ro");
    Ok(uri.into())
}

fn copy_projections(db: &Connection, source: &str) -> Result<()> {
    db.execute_batch(include_str!("aggregation.sql"))
        .map_err(err)?;
    db.execute_batch(include_str!("peers.sql")).map_err(err)?;
    db.execute("DELETE FROM local_revision", []).map_err(err)?;
    db.execute("DELETE FROM aggregation_state", [])
        .map_err(err)?;
    for &table in PROJECTIONS {
        // Upgraded databases can store the state columns in a different order.
        let (columns, target) = if table == "aggregation_state" {
            (STATE_COLUMNS, format!("{table}({STATE_COLUMNS})"))
        } else {
            ("*", table.to_owned())
        };
        db.execute(
            &format!("INSERT INTO {target} SELECT {columns} FROM {source}.{table}"),
            [],
        )
        .map_err(err)?;
        if !matches(db, table, columns, "main", source)? {
            return Err(format!(
                "Listening statistics copy failed validation for {table}"
            ));
        }
    }
    Ok(())
}

fn restored_copy(path: &Path) -> Result<()> {
    let candidate =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing database folder")?)
            .map_err(err)?;
    let mut restored = Connection::open(candidate.path()).map_err(err)?;
    restored
        .execute("ATTACH DATABASE ?1 AS backup", [readonly(path)?])
        .map_err(err)?;
    let tx = restored.transaction().map_err(err)?;
    let version = (
        tx.query_row("PRAGMA backup.application_id", [], |r| r.get::<_, i32>(0))
            .map_err(err)?,
        tx.query_row("PRAGMA backup.user_version", [], |r| r.get::<_, i32>(0))
            .map_err(err)?,
        tx.query_row("PRAGMA backup.integrity_check", [], |r| {
            r.get::<_, String>(0)
        })
        .map_err(err)?,
    );
    if version != (BACKUP_ID, BACKUP_VERSION, "ok".into()) {
        return Err("Listening statistics backup failed its integrity check".into());
    }
    copy_projections(&tx, "backup")?;
    copy_preferences(&tx, "backup")?;
    tx.commit().map_err(err)
}

fn copy_preferences(db: &Connection, source: &str) -> Result<()> {
    db.execute(PREFERENCES, []).map_err(err)?;
    db.execute(
        &format!(
            "INSERT INTO recommendation_exclusions SELECT * FROM {source}.recommendation_exclusions"
        ),
        [],
    )
    .map_err(err)?;
    if !matches(db, "recommendation_exclusions", "*", "main", source)? {
        return Err("Recommendation preferences did not match the backup".into());
    }
    Ok(())
}

fn check_existing_backup(
    path: &Path,
    history_id: &str,
    cursor: i64,
    verified: Option<i64>,
) -> Result<()> {
    if !path.try_exists().map_err(err)? {
        return Ok(());
    }
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(err)?;
    let application = db.pragma_query_value(None, "application_id", |row| row.get::<_, i32>(0));
    match application {
        Ok(BACKUP_ID) => (),
        Ok(_) => return Ok(()),
        Err(rusqlite::Error::SqliteFailure(error, _))
            if matches!(
                error.code,
                rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt
            ) =>
        {
            return Ok(());
        }
        Err(error) => return Err(err(error)),
    }
    let version = db
        .pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))
        .map_err(err)?;
    let identity = match version {
        1 => "NULL",
        2 | BACKUP_VERSION => "history_id",
        _ => {
            return Err(format!(
                "Unsupported listening statistics backup version {version}"
            ));
        }
    };
    let (saved_cursor, saved_verified, saved_id): (i64, Option<i64>, Option<String>) = db
        .query_row(
            &format!(
                "SELECT cursor,verified_at,{identity} FROM aggregation_state WHERE singleton=1"
            ),
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(err)?;
    if saved_cursor > cursor {
        return Err(
            "The listening history backup contains newer events than the current database.".into(),
        );
    }
    // Legacy backups share the timestamp of the live history's first verification.
    let same_history = saved_id.as_deref().map_or_else(
        || verified.is_some() && saved_verified == verified,
        |id| id == history_id,
    );
    if !same_history {
        return Err("The listening history backup belongs to a different history database.".into());
    }
    Ok(())
}

fn backup(source: &Path, path: &Path, timestamp: i64) -> Result<i64> {
    let temp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing database folder")?)
        .map_err(err)?;
    let mut db = Connection::open(temp.path()).map_err(err)?;
    db.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(err)?;
    db.execute("ATTACH DATABASE ?1 AS source", [readonly(source)?])
        .map_err(err)?;
    db.execute(
        "ATTACH DATABASE ?1 AS catalogue",
        [readonly(&source.with_file_name("local.db"))?],
    )
    .map_err(err)?;
    let tx = db.transaction().map_err(err)?;
    let (cursor, verified, history_id): (i64, Option<i64>, String) = tx
        .query_row(
            "SELECT cursor,verified_at,history_id FROM source.aggregation_state",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(err)?;
    check_existing_backup(path, &history_id, cursor, verified)?;
    if verified.is_none() {
        let verified: bool = tx
            .query_row(
                include_str!("verify_aggregation.sql"),
                [daily_cutoff(timestamp).to_string()],
                |r| r.get(0),
            )
            .map_err(err)?;
        if !verified {
            return Err(
                "Listening statistics backfill did not reconcile with the event log".into(),
            );
        }
    }
    tx.pragma_update(None, "application_id", BACKUP_ID)
        .map_err(err)?;
    tx.pragma_update(None, "user_version", BACKUP_VERSION)
        .map_err(err)?;
    copy_projections(&tx, "source")?;
    copy_preferences(&tx, "catalogue")?;
    tx.execute(
        "UPDATE aggregation_state SET verified_at=coalesce(verified_at,?1),maintenance_error=NULL",
        [timestamp],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    db.close().map_err(|(_, error)| err(error))?;
    temp.as_file().sync_all().map_err(err)?;
    restored_copy(temp.path())?;
    temp.persist(path).map_err(err)?;
    Ok(cursor)
}

pub(super) fn maintain(db: &mut Connection, path: &Path, timestamp: i64) -> Result<()> {
    let next: i64 = db
        .query_row("SELECT next_maintenance FROM aggregation_state", [], |r| {
            r.get(0)
        })
        .map_err(err)?;
    if next > timestamp {
        return Ok(());
    }
    let source = Path::new(db.path().ok_or("Missing events database path")?);
    let backed_up_through = match backup(source, path, timestamp) {
        Ok(saved) => saved,
        Err(error) => {
            db.execute(
                "UPDATE aggregation_state SET next_maintenance=?1,maintenance_error=?2",
                params![timestamp + 3_600_000, error],
            )
            .map_err(err)?;
            return Err(error);
        }
    };
    db.execute(
        "UPDATE aggregation_state SET verified_at=coalesce(verified_at,?1),maintenance_error=NULL",
        [timestamp],
    )
    .map_err(err)?;
    while prune_batch(db, backed_up_through, timestamp)? {}
    Ok(())
}

pub(super) fn prune_batch(
    db: &mut Connection,
    backed_up_through: i64,
    timestamp: i64,
) -> Result<bool> {
    let raw = timestamp.saturating_sub(RAW_AGE);
    let daily = daily_cutoff(timestamp).to_string();
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let cursor: i64 = tx
        .query_row("SELECT cursor FROM aggregation_state", [], |row| row.get(0))
        .map_err(err)?;
    if cursor != backed_up_through {
        // A projection committed after the backup. The next maintenance pass
        // will take a fresh snapshot before removing any of those contributions.
        return Ok(false);
    }
    let daily: String = tx
        .query_row(
            "UPDATE aggregation_state SET raw_pruned_before=max(raw_pruned_before,?1),
         daily_pruned_before=max(daily_pruned_before,?2) RETURNING daily_pruned_before",
            params![raw, daily],
            |row| row.get(0),
        )
        .map_err(err)?;
    let actions = tx.prepare("DELETE FROM events WHERE sequence IN (
        SELECT sequence FROM events WHERE occurred_at<?1 AND sequence<=?2 ORDER BY occurred_at,sequence LIMIT ?3
        ) RETURNING action_id").map_err(err)?.query_map(params![raw,backed_up_through,BATCH], |r| r.get::<_,String>(0))
        .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
    for action in actions.iter().collect::<HashSet<_>>() {
        let changed = tx.execute("UPDATE actions SET
            (last_sequence,event_count)=(SELECT max(sequence),count(*) FROM events WHERE action_id=?1)
            WHERE action_id=?1 AND EXISTS(SELECT 1 FROM events WHERE action_id=?1)", [action]).map_err(err)?;
        if changed == 0 {
            tx.execute("DELETE FROM actions WHERE action_id=?1", [action])
                .map_err(err)?;
        }
    }
    let old_days = tx
        .execute(
            "DELETE FROM track_stats_daily WHERE (report_day,youtube_id) IN (
        SELECT report_day,youtube_id FROM track_stats_daily WHERE report_day<?1 LIMIT ?2)",
            params![daily, BATCH],
        )
        .map_err(err)?;
    let old_transitions = tx
        .execute(
            "DELETE FROM track_transitions WHERE sequence IN (
        SELECT sequence FROM track_transitions WHERE occurred_at<?1 LIMIT ?2)",
            params![raw, BATCH],
        )
        .map_err(err)?;
    let old_autoplay = tx
        .execute(
            "DELETE FROM queued_autoplay WHERE (youtube_id,queue_id,entry_id) IN (
        SELECT youtube_id,queue_id,entry_id FROM queued_autoplay WHERE added_at<?1 LIMIT ?2)",
            params![raw, BATCH],
        )
        .map_err(err)?;
    let old_sessions = tx.execute("DELETE FROM playback_session_state WHERE session_id IN (
        SELECT original.session_id FROM playback_session_state original WHERE original.end_at<?1
        AND (original.start_at IS NULL OR (original.start_at<?1 AND original.session_id NOT IN (
             SELECT recent.session_id FROM playback_session_state recent
             WHERE recent.youtube_id=original.youtube_id AND recent.ended IS NOT NULL AND recent.start_at IS NOT NULL
             ORDER BY recent.start_at DESC,recent.start_seq DESC LIMIT 3)
             AND original.session_id IS NOT (SELECT evaluated.session_id FROM playback_session_state evaluated
               WHERE evaluated.youtube_id=original.youtube_id AND evaluated.start_at IS NOT NULL AND estimated=0
                 AND (ended='completed' OR (ended='skipped' AND manual_skip=1))
               ORDER BY evaluated.start_at DESC,evaluated.start_seq DESC LIMIT 1))) LIMIT ?2)",params![raw,BATCH]).map_err(err)?;
    tx.execute(
        "DELETE FROM peer_daily WHERE report_day<?1",
        [daily.to_string()],
    )
    .map_err(err)?;
    let more = [
        actions.len(),
        old_days,
        old_transitions,
        old_autoplay,
        old_sessions,
    ]
    .contains(&(BATCH as usize));
    if !more {
        tx.execute(
            "UPDATE aggregation_state SET next_maintenance=?1",
            [timestamp + DAY_MS],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    if !actions.is_empty() || old_days + old_transitions + old_autoplay + old_sessions > 0 {
        db.execute_batch("PRAGMA incremental_vacuum(64)")
            .map_err(err)?;
    }
    Ok(more)
}
