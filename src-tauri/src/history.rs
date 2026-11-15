//! Transactional inverse commands for explicit catalogue mutations.
//! The recording context exists only inside the writer transaction; background writes cannot join it.
use crate::library::{Library, now, source_key};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::fs;
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub id: String,
    pub label: String,
    pub created: i64,
}

pub fn install(db: &mut Connection) -> Result<()> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    install_schema(&tx)?;
    let version: i64 = tx
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(err)?;
    if version < 4 {
        tx.pragma_update(None, "user_version", 4).map_err(err)?;
    }
    tx.commit().map_err(err)
}

fn migrate_attempts(db: &Connection) -> Result<()> {
    let has_moves = db
        .prepare("PRAGMA table_info(undo_attempts)")
        .map_err(err)?
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(err)?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(err)?
        .iter()
        .any(|column| column == "moves");
    if !has_moves {
        // Legacy intents did not record individual moves. Preserve their event/media
        // journal for a retry, without guessing which files should be moved back.
        db.execute_batch("ALTER TABLE undo_attempts ADD COLUMN moves TEXT NOT NULL DEFAULT '[]';")
            .map_err(err)?;
    }
    Ok(())
}

fn install_schema(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS undo_events(id TEXT PRIMARY KEY,label TEXT NOT NULL,created INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS undo_context(singleton INTEGER PRIMARY KEY CHECK(singleton=1),event_id TEXT);
      INSERT OR IGNORE INTO undo_context VALUES(1,NULL);
      CREATE TABLE IF NOT EXISTS undo_changes(seq INTEGER PRIMARY KEY,event_id TEXT NOT NULL REFERENCES undo_events(id) ON DELETE CASCADE,sql TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS undo_event_changes ON undo_changes(event_id,seq);
      CREATE TABLE IF NOT EXISTS undo_media(event_id TEXT NOT NULL REFERENCES undo_events(id) ON DELETE CASCADE,youtube_id TEXT NOT NULL,json TEXT NOT NULL,PRIMARY KEY(event_id,youtube_id));
      CREATE TABLE IF NOT EXISTS undo_attempts(id TEXT PRIMARY KEY REFERENCES undo_events(id) ON DELETE CASCADE,moves TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS undo_sources(event_id TEXT NOT NULL REFERENCES undo_events(id) ON DELETE CASCADE,youtube_id TEXT NOT NULL,PRIMARY KEY(event_id,youtube_id));").map_err(err)?;
    migrate_attempts(db)?;
    // New mutable tables must opt into this registry. Inverse SQL is generated from trusted schema names,
    // Text uses hex literals so Unicode, quotes and embedded NUL round-trip exactly.
    for (table, keys, columns) in [
        (
            "tracks",
            vec!["youtube_id"],
            vec![
                "json",
                "title",
                "artist",
                "album",
                "duration",
                "in_library",
                "favorite",
                "added",
                "removed",
                "edited",
            ],
        ),
        ("playlists", vec!["id"], vec!["name", "pinned", "cover"]),
        (
            "playlist_tracks",
            vec!["playlist_id", "youtube_id"],
            vec!["position"],
        ),
        (
            "assets",
            vec!["youtube_id"],
            vec!["json", "accessed", "pinned"],
        ),
    ] {
        let literal = |prefix: &str, key: &str| {
            format!(
                "CASE WHEN typeof({prefix}.{key})='text' THEN 'CAST(' || quote(CAST({prefix}.{key} AS BLOB)) || ' AS TEXT)' ELSE quote({prefix}.{key}) END"
            )
        };
        let predicate = |prefix: &str| {
            keys.iter()
                .map(|key| format!("'{key}=' || ({})", literal(prefix, key)))
                .collect::<Vec<_>>()
                .join(" || ' AND ' || ")
        };
        let all = keys
            .iter()
            .chain(columns.iter())
            .copied()
            .collect::<Vec<_>>();
        let values = all
            .iter()
            .map(|key| format!("({})", literal("OLD", key)))
            .collect::<Vec<_>>()
            .join(" || ',' || ");
        let deleted = format!(
            "'INSERT INTO {table}({}) VALUES(' || {values} || ');'",
            all.join(",")
        );
        let inserted = if table == "tracks" {
            format!(
                "'UPDATE tracks SET in_library=0,favorite=0,removed=1,generation=generation+1 WHERE ' || {} || ';'",
                predicate("NEW")
            )
        } else {
            format!(
                "'DELETE FROM {table} WHERE ' || {} || ';'",
                predicate("NEW")
            )
        };
        let assignments = columns
            .iter()
            .map(|key| {
                format!(
                    "CASE WHEN OLD.{key} IS NOT NEW.{key} THEN '{key}=' || ({}) || ',' ELSE '' END",
                    literal("OLD", key)
                )
            })
            .collect::<Vec<_>>()
            .join(" || ");
        let changed = columns
            .iter()
            .map(|key| format!("OLD.{key} IS NOT NEW.{key}"))
            .collect::<Vec<_>>()
            .join(" OR ");
        let generation = if table == "tracks" {
            " || ',generation=generation+1'"
        } else {
            ""
        };
        let updated = format!(
            "'UPDATE {table} SET ' || rtrim({assignments},','){generation} || ' WHERE ' || {} || ';'",
            predicate("OLD")
        );
        let inserted_condition = format!(
            "NOT EXISTS(SELECT 1 FROM {table} WHERE {})",
            keys.iter()
                .map(|key| format!("{key}=NEW.{key}"))
                .collect::<Vec<_>>()
                .join(" AND ")
        );
        for (action, inverse, condition) in [
            ("INSERT", inserted, inserted_condition),
            ("DELETE", deleted, "1".into()),
            ("UPDATE", updated, changed),
        ] {
            db.execute_batch(&format!("DROP TRIGGER IF EXISTS journal_{table}_{action}; CREATE TRIGGER journal_{table}_{action} BEFORE {action} ON {table}
              WHEN (SELECT event_id FROM undo_context WHERE singleton=1) IS NOT NULL AND ({condition}) BEGIN
              INSERT INTO undo_changes(event_id,sql) SELECT event_id,{inverse} FROM undo_context WHERE singleton=1; END;")).map_err(err)?;
        }
    }
    db.execute_batch("CREATE TRIGGER IF NOT EXISTS journal_media BEFORE DELETE ON assets
      WHEN (SELECT event_id FROM undo_context WHERE singleton=1) IS NOT NULL BEGIN
      INSERT OR IGNORE INTO undo_media SELECT event_id,OLD.youtube_id,OLD.json FROM undo_context WHERE singleton=1; END;").map_err(err)?;
    for action in ["INSERT", "UPDATE", "DELETE"] {
        let row = if action == "DELETE" { "OLD" } else { "NEW" };
        db.execute_batch(&format!("CREATE TRIGGER IF NOT EXISTS journal_asset_sources_{action} AFTER {action} ON assets WHEN (SELECT event_id FROM undo_context WHERE singleton=1) IS NOT NULL BEGIN INSERT OR IGNORE INTO undo_sources SELECT event_id,{row}.youtube_id FROM undo_context WHERE singleton=1; END;")).map_err(err)?;
    }
    Ok(())
}
pub fn begin(db: &Connection, label: &str) -> Result<()> {
    let id = uuid::Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO undo_events VALUES(?1,?2,?3)",
        params![id, label, now()],
    )
    .map_err(err)?;
    db.execute(
        "UPDATE undo_context SET event_id=?1 WHERE singleton=1",
        [id],
    )
    .map_err(err)?;
    Ok(())
}
pub fn finish(db: &Connection) -> Result<()> {
    db.execute("DELETE FROM undo_events WHERE id=(SELECT event_id FROM undo_context) AND NOT EXISTS(SELECT 1 FROM undo_changes WHERE event_id=undo_events.id)",[]).map_err(err)?;
    db.execute(
        "UPDATE undo_context SET event_id=NULL WHERE singleton=1",
        [],
    )
    .map_err(err)?;
    // Bound journal size by steps and age. Audio trash is pruned by maintenance.
    db.execute("DELETE FROM undo_events WHERE rowid NOT IN (SELECT rowid FROM undo_events ORDER BY rowid DESC LIMIT 50) OR created<?1",[now()-86_400_000]).map_err(err)?;
    Ok(())
}
impl Library {
    pub fn undo_history(&self) -> Result<Vec<Change>> {
        let db = self.connect()?;
        let mut statement = db.prepare("SELECT id,label,created FROM undo_events WHERE created>=?1 ORDER BY rowid DESC LIMIT 50").map_err(err)?;
        statement
            .query_map([now() - 86_400_000], |r| {
                Ok(Change {
                    id: r.get(0)?,
                    label: r.get(1)?,
                    created: r.get(2)?,
                })
            })
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)
    }
    pub fn undo_change(&self, id: &str) -> Result<()> {
        let _guard = self.assets.lock().map_err(err)?;
        self.recover_pending_undo()?;
        let mut db = self.connect()?;
        let result = (|| {
            // Commit intent independently. A killed process cannot strand files halfway through Undo.
            let plan = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(err)?;
            let latest: Option<String> = plan
                .query_row(
                    "SELECT id FROM undo_events WHERE created>=?1 ORDER BY rowid DESC LIMIT 1",
                    [now() - 86_400_000],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            if latest.as_deref() != Some(id) {
                return Err(
                    "Undo harus mengikuti urutan perubahan terbaru. Muat ulang riwayat.".into(),
                );
            }
            let media = plan
                .prepare("SELECT youtube_id,json FROM undo_media WHERE event_id=?1")
                .map_err(err)?
                .query_map([id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(err)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(err)?;
            let mut moves: Vec<(String, String)> = Vec::new();
            for (source, json) in media {
                let asset: crate::library::Asset = serde_json::from_str(&json).map_err(err)?;
                if !asset.valid() || asset.youtube_id != source {
                    return Err("Invalid Undo asset".into());
                }
                let from = self.root().join("undo").join(id).join(source_key(&source));
                let mut names = vec![
                    format!("{}.{}", asset.sha256, asset.extension),
                    "manifest.json".into(),
                ];
                if let Some(cover) = asset.cover {
                    names.push(cover);
                }
                for name in names {
                    if from.join(&name).is_file() && !self.asset_dir(&source).join(&name).exists() {
                        moves.push((source.clone(), name));
                    }
                }
            }
            plan.execute(
                "INSERT INTO undo_attempts(id,moves) VALUES(?1,?2)",
                params![id, serde_json::to_string(&moves).map_err(err)?],
            )
            .map_err(err)?;
            plan.commit().map_err(err)?;
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(err)?;
            let latest: Option<String> = tx
                .query_row(
                    "SELECT id FROM undo_events WHERE created>=?1 ORDER BY rowid DESC LIMIT 1",
                    [now() - 86_400_000],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            if latest.as_deref() != Some(id) {
                return Err(
                    "Undo harus mengikuti urutan perubahan terbaru. Muat ulang riwayat.".into(),
                );
            }
            tx.execute_batch("PRAGMA defer_foreign_keys=ON;")
                .map_err(err)?;
            let media = tx
                .prepare("SELECT youtube_id FROM undo_media WHERE event_id=?1")
                .map_err(err)?
                .query_map([id], |r| r.get::<_, String>(0))
                .map_err(err)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(err)?;
            // Restore files before publishing rows. A failed move leaves the journal retryable.
            for source in &media {
                crate::online::video_url(source)?;
                let from = self.root().join("undo").join(id).join(source_key(source));
                let target = self.asset_dir(source);
                if from.exists() {
                    fs::create_dir_all(&target).map_err(err)?;
                    for item in fs::read_dir(&from).map_err(err)? {
                        let item = item.map_err(err)?;
                        if !item.file_type().map_err(err)?.is_file() {
                            continue;
                        }
                        let dest = target.join(item.file_name());
                        if !dest.exists() {
                            fs::rename(item.path(), dest).map_err(err)?;
                        }
                    }
                }
                tx.execute(
                    "DELETE FROM cleanup WHERE path=?1",
                    [target.to_string_lossy().as_ref()],
                )
                .map_err(err)?;
            }
            crate::recovery_test::checkpoint("undo-files");
            let sql = tx
                .prepare("SELECT sql FROM undo_changes WHERE event_id=?1 ORDER BY seq DESC")
                .map_err(err)?
                .query_map([id], |r| r.get::<_, String>(0))
                .map_err(err)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(err)?;
            for command in sql {
                tx.execute_batch(&command).map_err(err)?;
            }
            // Any newly downloaded asset removed by Undo is physically cleaned up as well.
            let sources = tx
                .prepare("SELECT youtube_id FROM undo_sources WHERE event_id=?1")
                .map_err(err)?
                .query_map([id], |r| r.get::<_, String>(0))
                .map_err(err)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(err)?;
            for source in sources {
                let asset: Option<String> = tx
                    .query_row(
                        "SELECT json FROM assets WHERE youtube_id=?1",
                        [&source],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(err)?;
                if let Some(json) = asset {
                    if let Ok(asset) = serde_json::from_str::<crate::library::Asset>(&json)
                        && asset.valid()
                        && asset.youtube_id == source
                    {
                        let audio = self
                            .asset_dir(&source)
                            .join(format!("{}.{}", asset.sha256, asset.extension));
                        if fs::metadata(audio).is_ok_and(|m| m.is_file() && m.len() == asset.bytes)
                        {
                            crate::recovery_test::disk_failure("undo-manifest")?;
                            crate::library::write_manifest(&self.asset_dir(&source), &asset)?;
                        } else {
                            // Quarantine is bounded: catalogue Undo survives audio eviction.
                            tx.execute("DELETE FROM assets WHERE youtube_id=?1", [&source])
                                .map_err(err)?;
                            tx.execute(
                                "UPDATE tracks SET generation=generation+1 WHERE youtube_id=?1",
                                [&source],
                            )
                            .map_err(err)?;
                        }
                    }
                } else if self.asset_dir(&source).exists() {
                    tx.execute(
                        "INSERT OR IGNORE INTO cleanup VALUES(?1)",
                        [self.asset_dir(&source).to_string_lossy().as_ref()],
                    )
                    .map_err(err)?;
                }
            }
            tx.execute("DELETE FROM undo_events WHERE id=?1", [id])
                .map_err(err)?;
            tx.commit().map_err(err)?;
            crate::recovery_test::checkpoint("undo-committed");
            Ok(())
        })();
        if let Err(error) = result {
            let _ = self.recover_pending_undo();
            return Err(error);
        }
        self.retry_cleanup()
    }
    pub(crate) fn recover_pending_undo(&self) -> Result<()> {
        let db = self.connect()?;
        let intents = db
            .prepare("SELECT id,moves FROM undo_attempts")
            .map_err(err)?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)?;
        for (id, json) in intents {
            if uuid::Uuid::parse_str(&id).is_err() {
                return Err("Invalid Undo recovery ID".into());
            }
            let moves: Vec<(String, String)> = serde_json::from_str(&json).map_err(err)?;
            for (source, name) in moves {
                crate::online::video_url(&source)?;
                let asset_json: String = db
                    .query_row(
                        "SELECT json FROM undo_media WHERE event_id=?1 AND youtube_id=?2",
                        params![id, source],
                        |r| r.get(0),
                    )
                    .map_err(err)?;
                let asset: crate::library::Asset =
                    serde_json::from_str(&asset_json).map_err(err)?;
                if !asset.valid()
                    || asset.youtube_id != source
                    || !(name == format!("{}.{}", asset.sha256, asset.extension)
                        || name == "manifest.json"
                        || asset.cover.as_deref() == Some(&name))
                {
                    return Err("Invalid Undo recovery asset".into());
                }
                let target = self.asset_dir(&source);
                let from = self.root().join("undo").join(&id).join(source_key(&source));
                let path = target.join(&name);
                if path.is_file() && !from.join(&name).exists() {
                    fs::create_dir_all(&from).map_err(err)?;
                    fs::rename(path, from.join(name)).map_err(err)?;
                }
                if let Some(current) = self.asset(&source)? {
                    fs::create_dir_all(&target).map_err(err)?;
                    crate::library::write_manifest(&target, &current)?;
                }
            }
            db.execute("DELETE FROM undo_attempts WHERE id=?1", [&id])
                .map_err(err)?;
        }
        Ok(())
    }
    pub(crate) fn prune_undo_files(&self) -> Result<()> {
        let db = self.connect()?;
        db.execute(
            "DELETE FROM undo_events WHERE created<?1",
            [now() - 86_400_000],
        )
        .map_err(err)?;
        let root = self.root().join("undo");
        if !root.exists() {
            return Ok(());
        }
        for item in fs::read_dir(&root).map_err(err)? {
            let item = item.map_err(err)?;
            if !item.file_type().map_err(err)?.is_dir() {
                continue;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            if uuid::Uuid::parse_str(&name).is_err() {
                continue;
            }
            let exists: bool = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM undo_events WHERE id=?1)",
                    [name],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if !exists {
                let _ = fs::remove_dir_all(item.path());
            }
        }
        crate::storage_usage::Quarantine::load(self)?;
        Ok(())
    }
}
#[tauri::command]
pub async fn undo_history(
    state: tauri::State<'_, crate::online::OnlineState>,
) -> Result<Vec<Change>> {
    state.library()?.run(|db| db.undo_history()).await
}
#[tauri::command]
pub async fn undo_change(
    state: tauri::State<'_, crate::online::OnlineState>,
    id: String,
) -> Result<()> {
    state.library()?.run(move |db| db.undo_change(&id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_schema(db: &Connection) {
        db.execute_batch(
            "PRAGMA foreign_keys=ON;
             PRAGMA user_version=3;
             CREATE TABLE undo_events(id TEXT PRIMARY KEY,label TEXT NOT NULL,created INTEGER NOT NULL);
             CREATE TABLE undo_attempts(id TEXT PRIMARY KEY REFERENCES undo_events(id) ON DELETE CASCADE);
             INSERT INTO undo_events VALUES('pending','Remove track',1);
             INSERT INTO undo_attempts VALUES('pending');",
        )
        .unwrap();
    }

    #[test]
    fn legacy_attempt_migration_preserves_pending_intents_and_foreign_keys() {
        let db = Connection::open_in_memory().unwrap();
        legacy_schema(&db);
        migrate_attempts(&db).unwrap();
        migrate_attempts(&db).unwrap();
        let moves: String = db
            .query_row(
                "SELECT moves FROM undo_attempts WHERE id='pending'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(moves, "[]");
        assert!(
            db.execute("INSERT INTO undo_attempts(id) VALUES('missing-event')", [])
                .is_err()
        );
        db.execute("DELETE FROM undo_events WHERE id='pending'", [])
            .unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM undo_attempts", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn current_attempt_migration_preserves_recorded_file_moves() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE undo_attempts(id TEXT PRIMARY KEY,moves TEXT NOT NULL);")
            .unwrap();
        let plan = r#"[["abcdefghijk","manifest.json"],["abcdefghijk","cover.jpg"]]"#;
        db.execute("INSERT INTO undo_attempts VALUES('pending',?1)", [plan])
            .unwrap();
        migrate_attempts(&db).unwrap();
        migrate_attempts(&db).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT moves FROM undo_attempts WHERE id='pending'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            plan
        );
    }

    #[test]
    fn failed_schema_install_rolls_back_migration_and_version_together() {
        let mut db = Connection::open_in_memory().unwrap();
        legacy_schema(&db);
        // Missing catalogue tables make trigger installation fail after ALTER TABLE.
        assert!(install(&mut db).unwrap_err().contains("tracks"));
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            3
        );
        assert!(db.prepare("SELECT moves FROM undo_attempts").is_err());
        assert_eq!(
            db.query_row("SELECT id FROM undo_attempts", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "pending"
        );
        assert_eq!(
            db.query_row("SELECT label FROM undo_events", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "Remove track"
        );
        assert!(db.prepare("SELECT * FROM undo_context").is_err());
    }
}
