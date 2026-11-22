//! Filesystem side of Undo. The journal coordinates these operations with catalogue mutations.
use super::{Asset, MediaStorage, Result, err, now, source_key, write_manifest};
use rusqlite::{Connection, OptionalExtension, params};
use std::fs;

impl MediaStorage {
    pub(crate) fn undo_moves(
        &self,
        id: &str,
        media: Vec<(String, String)>,
    ) -> Result<Vec<(String, String)>> {
        let mut moves: Vec<(String, String)> = Vec::new();
        for (source, json) in media {
            let asset: Asset = serde_json::from_str(&json).map_err(err)?;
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
        Ok(moves)
    }

    pub(crate) fn restore_undo_files(
        &self,
        tx: &Connection,
        id: &str,
        media: &[String],
    ) -> Result<()> {
        // Restore files before publishing rows. A failed move leaves the journal retryable.
        for source in media {
            crate::models::validate_youtube_id(source)?;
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
        Ok(())
    }

    pub(crate) fn reconcile_undo(&self, tx: &Connection, sources: Vec<String>) -> Result<()> {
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
                if let Ok(asset) = serde_json::from_str::<Asset>(&json)
                    && asset.valid()
                    && asset.youtube_id == source
                {
                    let audio = self
                        .asset_dir(&source)
                        .join(format!("{}.{}", asset.sha256, asset.extension));
                    if fs::metadata(audio).is_ok_and(|m| m.is_file() && m.len() == asset.bytes) {
                        crate::recovery_test::disk_failure("undo-manifest")?;
                        write_manifest(&self.asset_dir(&source), &asset)?;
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
                    "INSERT OR IGNORE INTO cleanup(path) VALUES(?1)",
                    [self.asset_dir(&source).to_string_lossy().as_ref()],
                )
                .map_err(err)?;
            }
        }
        Ok(())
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
                crate::models::validate_youtube_id(&source)?;
                let asset_json: String = db
                    .query_row(
                        "SELECT json FROM undo_media WHERE event_id=?1 AND youtube_id=?2",
                        params![id, source],
                        |r| r.get(0),
                    )
                    .map_err(err)?;
                let asset: Asset = serde_json::from_str(&asset_json).map_err(err)?;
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
                    write_manifest(&target, &current)?;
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
        super::usage::Quarantine::load(self)?;
        Ok(())
    }
}
