use super::Result;
use crate::persistence::{err, now};
use rusqlite::{Connection, TransactionBehavior};

pub(super) const VERSION: i64 = 7;

fn archive_mixed_history(db: &Connection) -> Result<()> {
    // v6 counters cannot distinguish local plays from peer contributions. Preserve
    // the original database, including the WAL, before resetting those projections.
    let Some(path) = db.path().filter(|path| !path.is_empty()) else {
        return Ok(());
    };
    let folder = std::path::Path::new(path)
        .parent()
        .ok_or("Missing history directory")?;
    let temp = tempfile::NamedTempFile::new_in(folder).map_err(err)?;
    db.execute("VACUUM INTO ?1", [temp.path().to_string_lossy().as_ref()])
        .map_err(err)?;
    let snapshot =
        Connection::open_with_flags(temp.path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(err)?;
    let status: String = snapshot
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(err)?;
    if status != "ok" {
        return Err("Pre-migration listening history backup failed verification".into());
    }
    drop(snapshot);
    temp.as_file().sync_all().map_err(err)?;
    let name = format!("events-v6-{}.backup.db", uuid::Uuid::new_v4());
    temp.persist_noclobber(folder.join(name)).map_err(err)?;
    Ok(())
}

pub(super) fn migrate(db: &mut Connection) -> Result<()> {
    let version: i64 = db
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(err)?;
    if !(0..=VERSION).contains(&version) {
        return Err(format!("Unsupported Events Log database version {version}"));
    }
    let pages: i64 = db
        .pragma_query_value(None, "page_count", |row| row.get(0))
        .map_err(err)?;
    if pages == 0 {
        db.pragma_update(None, "auto_vacuum", "INCREMENTAL")
            .map_err(err)?;
    }
    db.pragma_update(None, "journal_mode", "WAL").map_err(err)?;
    if version == 6 {
        archive_mixed_history(db)?;
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let version = tx
        .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
        .map_err(err)?;
    match version {
        VERSION => return tx.commit().map_err(err),
        3..=5 => (),
        6 => {
            // v6 mixed local and imported plays in the same counters.
            tx.execute_batch(
                "DELETE FROM events; DELETE FROM actions; DELETE FROM active_playback;
                DELETE FROM track_stats_lifetime; DELETE FROM track_stats_daily;
                DELETE FROM playback_session_state; DELETE FROM queued_autoplay;
                DELETE FROM track_queue_summary; DELETE FROM track_transitions;
                DELETE FROM aggregation_state;
                INSERT INTO aggregation_state(singleton,metrics_version) VALUES (1,1);
                DROP TABLE IF EXISTS event_uploads; DROP TABLE IF EXISTS event_receipts;
                DROP TRIGGER IF EXISTS event_source_cleanup; DROP TABLE IF EXISTS event_sources;",
            )
            .map_err(err)?;
        }
        2 => upgrade_aggregation_state(&tx)?,
        0 | 1 => {
            if version == 0 {
                tx.execute_batch(include_str!("schema.sql")).map_err(err)?;
            }
            tx.execute_batch(include_str!("sequence.sql"))
                .map_err(err)?;
            tx.execute_batch(include_str!("aggregation.sql"))
                .map_err(err)?;
        }
        _ => return Err(format!("Unsupported Events Log database version {version}")),
    }
    tx.execute_batch(include_str!("peers.sql")).map_err(err)?;
    super::transfer::ensure_tables(&tx)?;
    if !has_state_column(&tx, "history_id")? {
        tx.execute_batch(
            "ALTER TABLE aggregation_state ADD COLUMN history_id TEXT NOT NULL DEFAULT ''",
        )
        .map_err(err)?;
    }
    tx.execute(
        "UPDATE aggregation_state SET history_id=?1 WHERE history_id=''",
        [uuid::Uuid::new_v4().to_string()],
    )
    .map_err(err)?;
    if !has_state_column(&tx, "daily_pruned_before")? {
        tx.execute_batch(
            "ALTER TABLE aggregation_state ADD COLUMN daily_pruned_before TEXT NOT NULL DEFAULT ''",
        )
        .map_err(err)?;
        let raw_cutoff = super::retention::raw_cutoff(&tx)?;
        // Older projections omitted already-expired days during backfill.
        // Keep that lower bound when replaying late events after migration.
        let timestamp = now().max(raw_cutoff.saturating_add(super::retention::RAW_AGE));
        tx.execute(
            "UPDATE aggregation_state SET daily_pruned_before=?1",
            [super::aggregation::daily_cutoff(timestamp).to_string()],
        )
        .map_err(err)?;
    }
    let has_session_id: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_xinfo('events') WHERE name='playback_session_id')",
        [], |row| row.get(0),
    ).map_err(err)?;
    if !has_session_id {
        tx.execute_batch("ALTER TABLE events ADD COLUMN playback_session_id TEXT GENERATED ALWAYS AS (
            CASE WHEN event_type IN ('playback_start','playback_end','playback_skip') AND json_valid(payload) THEN
              CASE WHEN json_type(payload,'$.playbackSessionId')='text' THEN json_extract(payload,'$.playbackSessionId') END
            END
        ) VIRTUAL").map_err(err)?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS events_playback_session ON events(playback_session_id,sequence)
        WHERE playback_session_id IS NOT NULL",
    )
    .map_err(err)?;
    super::aggregation::repair_legacy_sessions(&tx)?;
    tx.execute_batch("DELETE FROM active_playback AS active WHERE json_valid(active.identities) AND EXISTS(
        SELECT 1 FROM events WHERE playback_session_id=active.session_id AND event_type='playback_end'
        AND youtube_id=json_extract(active.identities,'$.youtubeId')
        AND json_extract(payload,'$.queueId')=json_extract(active.identities,'$.queueId')
        AND json_extract(payload,'$.queueEntryId')=json_extract(active.identities,'$.queueEntryId')
        AND json_type(payload,'$.reason')='text'
    )").map_err(err)?;
    tx.pragma_update(None, "user_version", VERSION)
        .map_err(err)?;
    tx.commit().map_err(err)
}

fn has_state_column(db: &Connection, name: &str) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('aggregation_state') WHERE name=?1)",
        [name],
        |row| row.get(0),
    )
    .map_err(err)
}

fn upgrade_aggregation_state(db: &Connection) -> Result<()> {
    // Development builds shared schema version 2 while maintenance columns were added.
    for (column, declaration) in [
        ("verified_at", "INTEGER"),
        ("next_maintenance", "INTEGER NOT NULL DEFAULT 0"),
        ("maintenance_error", "TEXT"),
        ("raw_pruned_before", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !has_state_column(db, column)? {
            db.execute(
                &format!("ALTER TABLE aggregation_state ADD COLUMN {column} {declaration}"),
                [],
            )
            .map_err(err)?;
        }
    }
    db.execute(
        "CREATE INDEX IF NOT EXISTS queued_autoplay_expiry ON queued_autoplay(added_at)",
        [],
    )
    .map_err(err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resets_legacy_history_once_and_keeps_new_plays() {
        let folder = tempfile::tempdir().unwrap();
        let mut db = Connection::open(folder.path().join("events.db")).unwrap();
        migrate(&mut db).unwrap();
        db.execute_batch("INSERT INTO track_stats_lifetime VALUES('id',1,100,0,0,0,0,0,10);
            INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload) VALUES('id','a','playback_start','user',1,'{}');
            PRAGMA user_version=6;").unwrap();
        let original = super::super::transfer::identity(&db).unwrap();
        migrate(&mut db).unwrap();
        assert_ne!(original, super::super::transfer::identity(&db).unwrap());
        let archive = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.to_string_lossy().ends_with(".backup.db"))
            .unwrap();
        let snapshot = Connection::open(archive).unwrap();
        assert_eq!(
            snapshot
                .query_row("SELECT event_id FROM events", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "id"
        );
        for table in ["events", "track_stats_lifetime"] {
            assert_eq!(
                db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
        db.execute_batch("INSERT INTO track_stats_lifetime VALUES('new',1,100,0,0,0,0,0,10);")
            .unwrap();
        migrate(&mut db).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM combined_lifetime", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn restores_defaults_for_v2_without_maintenance_state() {
        let mut db = Connection::open_in_memory().unwrap();
        migrate(&mut db).unwrap();
        db.execute_batch(
            "ALTER TABLE aggregation_state DROP COLUMN verified_at;
             ALTER TABLE aggregation_state DROP COLUMN next_maintenance;
             ALTER TABLE aggregation_state DROP COLUMN raw_pruned_before;
             ALTER TABLE aggregation_state DROP COLUMN maintenance_error;
             ALTER TABLE aggregation_state DROP COLUMN history_id;
             ALTER TABLE aggregation_state DROP COLUMN daily_pruned_before;
             UPDATE aggregation_state SET cursor=42;
             PRAGMA user_version=2;",
        )
        .unwrap();

        migrate(&mut db).unwrap();

        let state = db
            .query_row(
                "SELECT cursor,verified_at,next_maintenance,maintenance_error,raw_pruned_before
                 FROM aggregation_state",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(state, (42, None, 0, None, 0));
    }
}
