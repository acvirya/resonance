//! Portable catalogue snapshots and conservative repair of application-owned assets.
use crate::{
    catalogue::{Catalogue, canonical},
    history,
    models::Track,
    persistence::document::Document,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{BufWriter, Read, Write},
    path::Path,
};
type Result<T> = std::result::Result<T, String>;
const MAX_BACKUP_BYTES: u64 = 512 * 1024 * 1024;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Backup {
    pub format: String,
    pub version: u32,
    pub tracks: Vec<SavedTrack>,
    pub playlists: Vec<SavedPlaylist>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedTrack {
    pub track: Track,
    pub favorite: bool,
    pub edited: bool,
    pub added: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favorite_added: Option<i64>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedPlaylist {
    pub id: String,
    pub name: String,
    pub pinned: bool,
    pub cover: Option<serde_json::Value>,
    pub tracks: Vec<String>,
}
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub tracks: usize,
    pub playlists: usize,
}
pub(crate) fn portable(track: Track) -> Result<Track> {
    let mut track = canonical(track)?;
    track.cover_url = track.cover_url.filter(|url| {
        reqwest::Url::parse(url).is_ok_and(|u| {
            u.scheme() == "https"
                && u.port_or_known_default() == Some(443)
                && u.username().is_empty()
                && u.password().is_none()
                && u.host_str().is_some_and(|host| {
                    ["ytimg.com", "googleusercontent.com", "ggpht.com"]
                        .iter()
                        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
                })
        })
    });
    Ok(track)
}
// Preserve names accepted by older sync clients, including multi-byte characters.
pub(crate) fn valid_playlist_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 1024
}

pub(crate) fn valid_cover(cover: Option<&serde_json::Value>) -> bool {
    cover.is_none_or(|v| {
        let icons = [
            "music",
            "heart",
            "star",
            "headphones",
            "disc",
            "moon",
            "sun",
            "flame",
        ];
        let colors = [
            "#064e3b", "#164e63", "#312e81", "#581c87", "#831843", "#7c2d12", "#713f12", "#27272a",
        ];
        v.as_object().is_some_and(|v| {
            v.len() == 2
                && v.get("icon")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| icons.contains(&s))
                && v.get("color")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| colors.contains(&s))
        })
    })
}

pub(crate) fn read_cover(raw: Option<&str>) -> Option<serde_json::Value> {
    raw.and_then(|value| serde_json::from_str(value).ok())
        .filter(|value| valid_cover(Some(value)))
}

impl Catalogue {
    pub fn export_catalogue(&self, path: &Path) -> Result<Summary> {
        self.export_catalogue_to(path, false)
    }
    fn backup_snapshot(&self) -> Result<Backup> {
        let mut db = self.connect()?;
        crate::recovery_test::limit_database(&db)?;
        let tx = db.transaction().map_err(err)?;
        let mut statement = tx.prepare("SELECT json,favorite,edited,added,favorite_added FROM tracks WHERE in_library=1 ORDER BY youtube_id").map_err(err)?;
        let tracks = statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                ))
            })
            .map_err(err)?
            .map(|row| {
                let (json, favorite, edited, added, favorite_added) = row.map_err(err)?;
                Ok(SavedTrack {
                    track: portable(serde_json::from_str(&json).map_err(err)?)?,
                    favorite,
                    edited,
                    added,
                    favorite_added: favorite.then_some(favorite_added),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut statement = tx
            .prepare(
                "SELECT p.id,p.name,p.pinned,p.cover,t.youtube_id
                 FROM playlists p LEFT JOIN playlist_tracks t ON t.playlist_id=p.id
                 ORDER BY p.id,t.position,t.youtube_id",
            )
            .map_err(err)?;
        let mut rows = statement.query([]).map_err(err)?;
        let mut playlists: Vec<SavedPlaylist> = Vec::new();
        while let Some(row) = rows.next().map_err(err)? {
            let id: String = row.get(0).map_err(err)?;
            if playlists.last().is_none_or(|p| p.id != id) {
                let cover: Option<String> = row.get(3).map_err(err)?;
                playlists.push(SavedPlaylist {
                    id,
                    name: row.get(1).map_err(err)?,
                    pinned: row.get(2).map_err(err)?,
                    cover: read_cover(cover.as_deref()),
                    tracks: Vec::new(),
                });
            }
            if let Some(track) = row.get::<_, Option<String>>(4).map_err(err)?
                && let Some(playlist) = playlists.last_mut()
            {
                playlist.tracks.push(track);
            }
        }
        Ok(Backup {
            format: "resonance-catalogue".into(),
            version: 2,
            tracks,
            playlists,
        })
    }
    pub(crate) fn export_catalogue_to(&self, path: &Path, internal: bool) -> Result<Summary> {
        // Release the WAL reader before validation and potentially slow external I/O.
        let backup = self.backup_snapshot()?;
        validate_backup(&backup)?;
        let parent = path
            .parent()
            .filter(|p| p.is_dir())
            .ok_or("The backup folder is unavailable")?;
        if !internal
            && parent
                .canonicalize()
                .map_err(err)?
                .starts_with(self.root().canonicalize().map_err(err)?)
        {
            return Err("Save the backup outside Resonance's internal storage".into());
        }
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(err)?;
        {
            let mut writer = BufWriter::new(temp.as_file_mut());
            serde_json::to_writer(&mut writer, &backup).map_err(err)?;
            writer.flush().map_err(err)?;
        }
        publish_backup(temp, path)?;
        Ok(Summary {
            tracks: backup.tracks.len(),
            playlists: backup.playlists.len(),
        })
    }
    pub fn import_catalogue(&self, path: &Path) -> Result<Summary> {
        self.import_catalogue_confirmed(path, None)
    }
    pub fn preview_catalogue(&self, path: &Path) -> Result<RestorePreview> {
        let (backup, digest) = read_backup(path)?;
        let db = self.connect()?;
        let ids: Vec<_> = backup
            .tracks
            .iter()
            .map(|item| &item.track.youtube_id)
            .collect();
        let updated: i64 = db
            .query_row(
                "SELECT count(*) FROM json_each(?1) AS incoming
                 WHERE EXISTS (SELECT 1 FROM tracks
                               WHERE youtube_id=incoming.value AND in_library=1)",
                [serde_json::to_string(&ids).map_err(err)?],
                |row| row.get(0),
            )
            .map_err(err)?;
        let updated = usize::try_from(updated).map_err(err)?;
        Ok(RestorePreview {
            tracks: backup.tracks.len(),
            playlists: backup.playlists.len(),
            favorites: backup.tracks.iter().filter(|t| t.favorite).count(),
            metadata_edits: backup.tracks.iter().filter(|t| t.edited).count(),
            added: backup.tracks.len() - updated,
            updated,
            digest,
        })
    }
    pub fn import_catalogue_confirmed(
        &self,
        path: &Path,
        expected_digest: Option<&str>,
    ) -> Result<Summary> {
        let (backup, digest) = read_backup(path)?;
        if expected_digest.is_some_and(|expected| expected != digest) {
            return Err("The backup file changed. Preview it again before restoring.".into());
        }
        self.automatic_backup("before-restore", true)?;
        self.apply_backup(backup)
    }
    fn apply_backup(&self, backup: Backup) -> Result<Summary> {
        let _guard = self.storage().lock_assets()?;
        let mut db = self.connect()?;
        crate::recovery_test::limit_database(&db)?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(err)?;
        history::begin(&tx, "Import catalogue")?;
        crate::event_log::begin(&tx, "Import catalogue", "automatic")?;
        crate::recovery_test::disk_failure("import-write")?;
        for item in &backup.tracks {
            let t = &item.track;
            tx.execute("INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library,favorite,added,edited,favorite_added) VALUES(?1,?2,?3,?4,?5,?6,1,?7,?8,?9,?10) ON CONFLICT(youtube_id) DO UPDATE SET json=excluded.json,title=excluded.title,artist=excluded.artist,album=excluded.album,duration=excluded.duration,in_library=1,removed=0,favorite=excluded.favorite,favorite_added=excluded.favorite_added,added=excluded.added,edited=excluded.edited,generation=generation+1",params![t.youtube_id,serde_json::to_string(t).map_err(err)?,t.title,t.artist.as_deref().unwrap_or(""),t.album.as_deref().unwrap_or(""),t.duration,item.favorite,item.added,item.edited,if item.favorite { item.favorite_added.unwrap_or(item.added) } else { 0 }]).map_err(err)?;
        }
        crate::recovery_test::checkpoint("import-written");
        for p in &backup.playlists {
            tx.execute("INSERT INTO playlists VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET name=excluded.name,pinned=excluded.pinned,cover=excluded.cover",params![p.id,p.name,p.pinned,p.cover.as_ref().map(|v|v.to_string())]).map_err(err)?;
            let imported: HashSet<&str> = p.tracks.iter().map(String::as_str).collect();
            let previous = tx
                .prepare_cached("SELECT youtube_id FROM playlist_tracks WHERE playlist_id=?1 ORDER BY position,youtube_id")
                .map_err(err)?
                .query_map([&p.id], |row| row.get::<_, String>(0))
                .map_err(err)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(err)?;
            let mut remove = tx
                .prepare_cached(
                    "DELETE FROM playlist_tracks WHERE playlist_id=?1 AND youtube_id=?2",
                )
                .map_err(err)?;
            for id in previous.iter().filter(|id| !imported.contains(id.as_str())) {
                remove.execute(params![p.id, id]).map_err(err)?;
            }
            let mut update = tx
                .prepare_cached(
                    "INSERT INTO playlist_tracks VALUES(?1,?2,?3)
              ON CONFLICT(playlist_id,youtube_id) DO UPDATE SET position=excluded.position
              WHERE playlist_tracks.position<>excluded.position",
                )
                .map_err(err)?;
            for (position, id) in p.tracks.iter().enumerate() {
                update
                    .execute(params![p.id, id, position as i64])
                    .map_err(err)?;
            }
        }
        crate::event_log::finish(&tx)?;
        history::finish(&tx)?;
        tx.commit().map_err(err)?;
        Ok(Summary {
            tracks: backup.tracks.len(),
            playlists: backup.playlists.len(),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePreview {
    pub tracks: usize,
    pub playlists: usize,
    pub favorites: usize,
    pub metadata_edits: usize,
    pub added: usize,
    pub updated: usize,
    pub digest: String,
}
fn check_backup_size(bytes: u64) -> Result<()> {
    if bytes > MAX_BACKUP_BYTES {
        return Err("The backup exceeds 512 MiB".into());
    }
    Ok(())
}

fn publish_backup(temp: tempfile::NamedTempFile, path: &Path) -> Result<()> {
    check_backup_size(temp.as_file().metadata().map_err(err)?.len())?;
    temp.as_file().sync_all().map_err(err)?;
    temp.persist(path).map_err(err)?;
    Ok(())
}

fn read_backup(path: &Path) -> Result<(Backup, String)> {
    let file = fs::File::open(path).map_err(err)?;
    check_backup_size(file.metadata().map_err(err)?.len())?;
    let mut bytes = Vec::new();
    file.take(MAX_BACKUP_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    check_backup_size(bytes.len() as u64)?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let mut document: serde_json::Value = serde_json::from_slice(&bytes).map_err(err)?;
    if document["format"] != "resonance-catalogue"
        || !matches!(document["version"].as_u64(), Some(1 | 2))
    {
        return Err("Unsupported backup format or version".into());
    }
    if document["version"] == 1
        && let Some(rows) = document["tracks"].as_array_mut()
    {
        for row in rows {
            let (track, edited) = super::metadata::old_track(
                row["track"].clone(),
                row["edited"].as_bool().unwrap_or(false),
            )?;
            row["track"] = serde_json::to_value(track).map_err(err)?;
            row["edited"] = edited.into();
        }
    }
    let mut backup: Backup = serde_json::from_value(document).map_err(err)?;
    for item in &mut backup.tracks {
        // Reject invalid input before canonicalization drops paths and normalizes durations.
        if item.track.file_path.is_some()
            || !item.track.duration.is_finite()
            || item.track.duration < 0.
        {
            return Err("Invalid metadata in the backup".into());
        }
        item.track = portable(item.track.clone())?;
        item.edited = item.track.metadata_edit_state() == super::metadata::MetadataEditState::User;
    }
    validate_backup(&backup)?;
    Ok((backup, digest))
}

fn validate_backup(backup: &Backup) -> Result<()> {
    let mut ids = HashSet::new();
    for item in &backup.tracks {
        if item.track.title.len() > 100_000
            || item.added < 0
            || item.favorite_added.is_some_and(|value| value < 0)
        {
            return Err("Invalid metadata in the backup".into());
        }
        if !crate::catalogue_sync::validate_track_metadata(&item.track) {
            return Err("Track metadata exceeds catalogue sync limits".into());
        }
        let id = item
            .track
            .youtube_id
            .as_ref()
            .ok_or("Missing backup track ID")?;
        if !ids.insert(id) {
            return Err("The backup contains a duplicate track ID".into());
        }
    }
    let mut playlist_ids = HashSet::new();
    for p in &backup.playlists {
        if p.id.is_empty()
            || p.id.len() > 200
            || !playlist_ids.insert(&p.id)
            || !valid_playlist_name(&p.name)
            || !valid_cover(p.cover.as_ref())
        {
            return Err("Invalid playlist in the backup".into());
        }
        let mut seen = HashSet::new();
        if p.tracks
            .iter()
            .any(|id| !ids.contains(id) || !seen.insert(id))
        {
            return Err("The backup contains an invalid playlist track reference".into());
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn catalogue_export(
    app: tauri::AppHandle,
    state: tauri::State<'_, Catalogue>,
    path: String,
) -> Result<Summary> {
    let document = Document::for_write(&app, path.into())?;
    let (document, summary) = state
        .run(move |db| {
            let summary = db.export_catalogue(document.path())?;
            Ok((document, summary))
        })
        .await?;
    document.publish(&app).await?;
    Ok(summary)
}
#[tauri::command]
pub async fn catalogue_import(
    app: tauri::AppHandle,
    state: tauri::State<'_, Catalogue>,
    path: String,
    expected_digest: String,
) -> Result<Summary> {
    let document = Document::for_read(&app, path.into(), MAX_BACKUP_BYTES).await?;
    state
        .run(move |db| db.import_catalogue_confirmed(document.path(), Some(&expected_digest)))
        .await
}

#[tauri::command]
pub async fn catalogue_preview(
    app: tauri::AppHandle,
    state: tauri::State<'_, Catalogue>,
    path: String,
) -> Result<RestorePreview> {
    let document = Document::for_read(&app, path.into(), MAX_BACKUP_BYTES).await?;
    state
        .run(move |db| db.preview_catalogue(document.path()))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_round_trips_a_multibyte_playlist_at_the_sync_limit() {
        let dir = tempfile::tempdir().unwrap();
        let source = Catalogue::new(&dir.path().join("source")).unwrap();
        let target = Catalogue::new(&dir.path().join("target")).unwrap();
        let name = "🎵".repeat(1024);
        source
            .connect()
            .unwrap()
            .execute(
                "INSERT INTO playlists(id,name,pinned) VALUES('p',?1,0)",
                [&name],
            )
            .unwrap();
        let path = dir.path().join("backup.json");
        source.export_catalogue(&path).unwrap();
        target.import_catalogue(&path).unwrap();
        let restored: String = target
            .connect()
            .unwrap()
            .query_row("SELECT name FROM playlists WHERE id='p'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(restored, name);
    }

    #[test]
    fn invalid_catalogue_keeps_the_last_restorable_export() {
        let dir = tempfile::tempdir().unwrap();
        let source = Catalogue::new(&dir.path().join("profile")).unwrap();
        let path = dir.path().join("backup.json");
        source.export_catalogue(&path).unwrap();
        let previous = fs::read(&path).unwrap();
        source
            .connect()
            .unwrap()
            .execute(
                "INSERT INTO playlists(id,name,pinned) VALUES('p','  ',0)",
                [],
            )
            .unwrap();
        assert!(source.export_catalogue(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), previous);
        assert!(source.preview_catalogue(&path).is_ok());
    }

    #[test]
    fn an_oversized_export_preserves_the_previous_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.json");
        fs::write(&path, b"previous").unwrap();
        let temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        temp.as_file().set_len(MAX_BACKUP_BYTES + 1).unwrap();
        assert!(publish_backup(temp, &path).unwrap_err().contains("512 MiB"));
        assert_eq!(fs::read(path).unwrap(), b"previous");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
