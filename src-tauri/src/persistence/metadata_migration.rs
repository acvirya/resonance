//! Coordinates profile migrations that affect both catalogue metadata and extraction jobs.
use super::{Result, err};
use crate::catalogue::metadata;
use rusqlite::{Connection, Transaction, TransactionBehavior};

pub(crate) const SCHEMA_VERSION: i64 = 17;

pub(crate) fn install(db: &mut Connection) -> Result<()> {
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(err)?;
    if version > SCHEMA_VERSION {
        return Err("This catalogue was created by a newer version of Resonance".into());
    }
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    if version < 10 {
        install_video_schema(&tx)?;
    }
    if version < 11 {
        tx.execute_batch(
            "ALTER TABLE metadata_jobs ADD COLUMN batch_id TEXT;
         ALTER TABLE metadata_jobs ADD COLUMN batch_configuration TEXT;",
        )
        .map_err(err)?;
    }
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('metadata_jobs') WHERE name='discard_result')",
        [],
        |row| row.get::<_, bool>(0),
    ).map_err(err)? {
        tx.execute_batch("ALTER TABLE metadata_jobs ADD COLUMN discard_result INTEGER NOT NULL DEFAULT 0;")
            .map_err(err)?;
    }
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('metadata_jobs') WHERE name='cancelled_seed_generation')",
        [],
        |row| row.get::<_, bool>(0),
    ).map_err(err)? {
        tx.execute_batch(
            "ALTER TABLE metadata_jobs DROP COLUMN cancelled_seed_generation;
             DELETE FROM settings WHERE key='metadata_seed_generation';",
        )
        .map_err(err)?;
    }
    // Older releases used 'dismissed' for both removed jobs and rejected results.
    let removed = tx
        .execute(
            "DELETE FROM metadata_jobs
         WHERE status='dismissed' AND discard_result=0 AND batch_configuration IS NULL
           AND (attempt=0 OR EXISTS(SELECT 1 FROM metadata_usage u
               WHERE u.youtube_id=metadata_jobs.youtube_id AND u.status='failed'))
           AND NOT EXISTS(SELECT 1 FROM metadata_usage u
               WHERE u.youtube_id=metadata_jobs.youtube_id AND u.status='completed')",
            [],
        )
        .map_err(err)?;
    if removed > 0 {
        tx.execute(
            "DELETE FROM settings WHERE key IN ('metadata_seed_cursor','metadata_seed_done')",
            [],
        )
        .map_err(err)?;
    }
    if version < 13 {
        metadata::install_eligibility_index(&tx)?;
        tx.execute_batch(
            "DELETE FROM settings WHERE key IN ('metadata_seed_cursor','metadata_seed_done');",
        )
        .map_err(err)?;
    }
    tx.execute_batch(crate::llm_metadata::ELIGIBILITY_TRIGGERS)
        .map_err(err)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(err)?;
    tx.commit().map_err(err)
}

fn install_video_schema(tx: &Transaction<'_>) -> Result<()> {
    let had_jobs: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='metadata_jobs')",
        [], |row| row.get(0)
    ).map_err(err)?;
    if had_jobs {
        tx.execute_batch(
            "CREATE TEMP TABLE pending_metadata AS SELECT youtube_id,created,replace_edits
             FROM metadata_jobs WHERE manual=1 AND status IN ('queued','running');",
        )
        .map_err(err)?;
    }
    tx.execute_batch(
        "DROP TRIGGER IF EXISTS metadata_member_insert;
         DROP TRIGGER IF EXISTS metadata_member_update;
         DROP TRIGGER IF EXISTS metadata_member_remove;
         DROP TRIGGER IF EXISTS metadata_complete_update;
         DROP TABLE IF EXISTS metadata_jobs;
         DROP TABLE IF EXISTS metadata_usage;
         DELETE FROM settings WHERE key IN ('metadata_seed_cursor','metadata_seed_done','metadata_retry_at');",
    )
    .map_err(err)?;
    metadata::reset_legacy_metadata(tx)?;
    tx.execute_batch(crate::llm_metadata::JOB_SCHEMA)
        .map_err(err)?;
    if had_jobs {
        tx.execute_batch(
            "INSERT INTO metadata_jobs(youtube_id,token,created,manual,replace_edits)
             SELECT t.youtube_id,lower(hex(randomblob(16))),p.created,1,p.replace_edits
             FROM pending_metadata p JOIN tracks t USING(youtube_id) WHERE t.in_library=1;
             DROP TABLE pending_metadata;",
        )
        .map_err(err)?;
    }
    metadata::rebuild_search(tx)?;
    Ok(())
}
