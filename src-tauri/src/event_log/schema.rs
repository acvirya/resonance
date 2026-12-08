use super::Result;
use crate::persistence::err;
use rusqlite::{Connection, TransactionBehavior};

const VERSION: i64 = 2;

pub(super) fn migrate(db: &mut Connection) -> Result<()> {
    let pages: i64 = db
        .pragma_query_value(None, "page_count", |row| row.get(0))
        .map_err(err)?;
    if pages == 0 {
        db.pragma_update(None, "auto_vacuum", "INCREMENTAL")
            .map_err(err)?;
    }
    db.pragma_update(None, "journal_mode", "WAL").map_err(err)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let version = tx
        .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
        .map_err(err)?;
    match version {
        VERSION => {
            // An early development build did not persist the pruning watermark.
            let has_watermark: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('aggregation_state') WHERE name='raw_pruned_before')", [], |row| row.get(0)).map_err(err)?;
            if !has_watermark {
                tx.execute_batch("ALTER TABLE aggregation_state ADD COLUMN raw_pruned_before INTEGER NOT NULL DEFAULT 0;
                    CREATE INDEX IF NOT EXISTS queued_autoplay_expiry ON queued_autoplay(added_at)")
                    .map_err(err)?;
            }
            return tx.commit().map_err(err);
        }
        0 => tx.execute_batch(include_str!("schema.sql")).map_err(err)?,
        1 => (),
        _ => return Err(format!("Unsupported Events Log database version {version}")),
    }
    tx.execute_batch(include_str!("sequence.sql"))
        .map_err(err)?;
    tx.execute_batch(include_str!("aggregation.sql"))
        .map_err(err)?;
    tx.pragma_update(None, "user_version", VERSION)
        .map_err(err)?;
    tx.commit().map_err(err)
}
