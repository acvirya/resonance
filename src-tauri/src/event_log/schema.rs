use super::Result;
use crate::persistence::err;
use rusqlite::{Connection, TransactionBehavior};

const VERSION: i64 = 1;

pub(super) fn migrate(db: &mut Connection) -> Result<()> {
    db.pragma_update(None, "journal_mode", "WAL").map_err(err)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let version = tx
        .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
        .map_err(err)?;
    match version {
        VERSION => return Ok(()),
        0 => tx.execute_batch(include_str!("schema.sql")).map_err(err)?,
        _ => return Err(format!("Unsupported Events Log database version {version}")),
    }
    tx.pragma_update(None, "user_version", VERSION)
        .map_err(err)?;
    tx.commit().map_err(err)
}
