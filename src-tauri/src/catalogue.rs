//! Portable catalogue snapshots and conservative repair of application-owned assets.
use crate::{
    history,
    library::{Asset, Library, canonical, now, write_manifest},
    models::Track,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs, io::Read, path::Path};
type Result<T> = std::result::Result<T, String>;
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
fn portable(track: Track) -> Result<Track> {
    let mut track = canonical(track)?;
    track.is_favorite = None;
    track.play_count = None;
    track.date_added = None;
    track.format = None;
    track.file_size = None;
    track.bitrate = None;
    track.cover_url = track.cover_url.filter(|url| {
        reqwest::Url::parse(url).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host_str().is_some_and(|host| {
                    ["ytimg.com", "googleusercontent.com", "ggpht.com"]
                        .iter()
                        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
                })
        })
    });
    Ok(track)
}
fn valid_cover(cover: &Option<serde_json::Value>) -> bool {
    cover.as_ref().is_none_or(|v| {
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
impl Library {
    pub fn export_catalogue(&self, path: &Path) -> Result<Summary> {
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        let mut statement = tx.prepare("SELECT json,favorite,edited,added FROM tracks WHERE in_library=1 ORDER BY youtube_id").map_err(err)?;
        let tracks = statement
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(err)?
            .map(|row| {
                let (json, favorite, edited, added) = row.map_err(err)?;
                Ok(SavedTrack {
                    track: portable(serde_json::from_str(&json).map_err(err)?)?,
                    favorite,
                    edited,
                    added,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut statement = tx
            .prepare("SELECT id,name,pinned,cover FROM playlists ORDER BY id")
            .map_err(err)?;
        let playlists = statement.query_map([], |r| Ok((r.get::<_,String>(0)?,r.get(1)?,r.get(2)?,r.get::<_,Option<String>>(3)?))).map_err(err)?
            .map(|row| { let (id,name,pinned,cover)=row.map_err(err)?;
                let tracks = tx.prepare("SELECT youtube_id FROM playlist_tracks WHERE playlist_id=?1 ORDER BY position,youtube_id").map_err(err)?.query_map([&id], |r|r.get(0)).map_err(err)?.collect::<std::result::Result<Vec<_>,_>>().map_err(err)?;
                Ok(SavedPlaylist {id,name,pinned,cover:cover.map(|s|serde_json::from_str(&s)).transpose().map_err(err)?,tracks})
            }).collect::<Result<Vec<_>>>()?;
        let summary = Summary {
            tracks: tracks.len(),
            playlists: playlists.len(),
        };
        let backup = Backup {
            format: "resonance-catalogue".into(),
            version: 1,
            tracks,
            playlists,
        };
        let parent = path
            .parent()
            .filter(|p| p.is_dir())
            .ok_or("Folder backup tidak tersedia")?;
        if parent
            .canonicalize()
            .map_err(err)?
            .starts_with(self.root().canonicalize().map_err(err)?)
        {
            return Err("Simpan backup di luar penyimpanan internal Resonance".into());
        }
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(err)?;
        serde_json::to_writer(&mut temp, &backup).map_err(err)?;
        temp.as_file().sync_all().map_err(err)?;
        temp.persist(path).map_err(err)?;
        Ok(summary)
    }
    pub fn import_catalogue(&self, path: &Path) -> Result<Summary> {
        if fs::metadata(path).map_err(err)?.len() > 512 * 1024 * 1024 {
            return Err("Backup terlalu besar (maksimal 512 MB)".into());
        }
        let file = fs::File::open(path).map_err(err)?;
        let mut backup: Backup =
            serde_json::from_reader(std::io::BufReader::new(file)).map_err(err)?;
        if backup.format != "resonance-catalogue" || backup.version != 1 {
            return Err("Format atau versi backup tidak didukung".into());
        }
        let mut ids = HashSet::new();
        for item in &mut backup.tracks {
            if item.track.file_path.is_some()
                || item.track.title.len() > 100_000
                || item.added < 0
                || !item.track.duration.is_finite()
                || item.track.duration < 0.
            {
                return Err("Metadata backup tidak valid".into());
            }
            item.track = portable(item.track.clone())?;
            if !ids.insert(item.track.youtube_id.clone().unwrap()) {
                return Err("ID track ganda dalam backup".into());
            }
        }
        let mut playlist_ids = HashSet::new();
        for p in &backup.playlists {
            if p.id.is_empty()
                || p.id.len() > 200
                || !playlist_ids.insert(&p.id)
                || p.name.trim().is_empty()
                || p.name.len() > 800
                || !valid_cover(&p.cover)
            {
                return Err("Playlist backup tidak valid".into());
            }
            let mut seen = HashSet::new();
            if p.tracks
                .iter()
                .any(|id| !ids.contains(id) || !seen.insert(id))
            {
                return Err("Referensi track playlist backup tidak valid".into());
            }
        }
        let _guard = self.assets.lock().map_err(err)?;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(err)?;
        history::begin(&tx, "Import catalogue")?;
        for item in &backup.tracks {
            let t = &item.track;
            tx.execute("INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library,favorite,added,edited) VALUES(?1,?2,?3,?4,?5,?6,1,?7,?8,?9) ON CONFLICT(youtube_id) DO UPDATE SET json=excluded.json,title=excluded.title,artist=excluded.artist,album=excluded.album,duration=excluded.duration,in_library=1,removed=0,favorite=excluded.favorite,added=excluded.added,edited=excluded.edited,generation=generation+1",params![t.youtube_id,serde_json::to_string(t).map_err(err)?,t.title,t.artist.as_deref().unwrap_or(""),t.album.as_deref().unwrap_or(""),t.duration,item.favorite,item.added,item.edited]).map_err(err)?;
        }
        for p in &backup.playlists {
            tx.execute("INSERT INTO playlists VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET name=excluded.name,pinned=excluded.pinned,cover=excluded.cover",params![p.id,p.name,p.pinned,p.cover.as_ref().map(|v|v.to_string())]).map_err(err)?;
            tx.execute("DELETE FROM playlist_tracks WHERE playlist_id=?1", [&p.id])
                .map_err(err)?;
            for (position, id) in p.tracks.iter().enumerate() {
                tx.execute(
                    "INSERT INTO playlist_tracks VALUES(?1,?2,?3)",
                    params![p.id, id, position as i64],
                )
                .map_err(err)?;
            }
        }
        history::finish(&tx)?;
        tx.commit().map_err(err)?;
        Ok(Summary {
            tracks: backup.tracks.len(),
            playlists: backup.playlists.len(),
        })
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Audit {
    pub checked: usize,
    pub missing: usize,
    pub corrupt: usize,
    pub manifests: usize,
    pub covers: usize,
    pub recovered: usize,
    pub incomplete: usize,
    pub repaired: bool,
}
fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && !m.is_symlink())
}
fn safe_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.is_symlink())
}
fn valid_asset(asset: &Asset, directory: &Path) -> Result<bool> {
    if !asset.valid() {
        return Ok(false);
    }
    let path = directory.join(format!("{}.{}", asset.sha256, asset.extension));
    if !safe_directory(directory)
        || !directory.parent().is_some_and(safe_directory)
        || !regular(&path)
        || fs::metadata(&path).map_err(err)?.len() != asset.bytes
    {
        return Ok(false);
    }
    let mut hash = Sha256::new();
    let mut input = fs::File::open(path).map_err(err)?;
    let mut buffer = [0; 65536];
    loop {
        let n = input.read(&mut buffer).map_err(err)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hash.finalize()) == asset.sha256)
}
fn read_manifest(directory: &Path) -> Option<Asset> {
    let path = directory.join("manifest.json");
    if !regular(&path) || fs::metadata(&path).ok()?.len() > 65536 {
        return None;
    }
    serde_json::from_reader(fs::File::open(path).ok()?).ok()
}
impl Library {
    pub fn audit_catalogue(&self, repair: bool) -> Result<Audit> {
        let _guard = self.assets.lock().map_err(err)?;
        let mut report = Audit {
            repaired: repair,
            ..Default::default()
        };
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(err)?;
        if repair {
            history::begin(&tx, "Repair storage")?;
        }
        let rows = tx
            .prepare("SELECT youtube_id,json FROM assets")
            .map_err(err)?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(err)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(err)?;
        let mut known = HashSet::new();
        for (id, json) in rows {
            known.insert(id.clone());
            report.checked += 1;
            let directory = self.asset_dir(&id);
            let asset = serde_json::from_str::<Asset>(&json)
                .ok()
                .filter(|a| a.youtube_id == id);
            let valid = asset
                .as_ref()
                .is_some_and(|a| valid_asset(a, &directory).unwrap_or(false));
            if !valid {
                let recovered = read_manifest(&directory)
                    .filter(|a| a.youtube_id == id && valid_asset(a, &directory).unwrap_or(false));
                if let Some(asset) = recovered {
                    report.recovered += 1;
                    if repair {
                        tx.execute(
                            "UPDATE assets SET json=?2,pinned=?3 WHERE youtube_id=?1",
                            params![
                                id,
                                serde_json::to_string(&asset).map_err(err)?,
                                asset.pinned
                            ],
                        )
                        .map_err(err)?;
                    }
                } else {
                    if !directory.exists()
                        || asset.as_ref().is_some_and(|a| {
                            !directory
                                .join(format!("{}.{}", a.sha256, a.extension))
                                .exists()
                        })
                    {
                        report.missing += 1;
                    } else {
                        report.corrupt += 1;
                    }
                    if repair {
                        // Availability is removed, never catalogue membership/favorites/playlist rows.
                        tx.execute("DELETE FROM assets WHERE youtube_id=?1", [&id])
                            .map_err(err)?;
                        tx.execute(
                            "UPDATE tracks SET generation=generation+1 WHERE youtube_id=?1",
                            [&id],
                        )
                        .map_err(err)?;
                    }
                }
                continue;
            }
            let mut asset = asset.unwrap();
            let mut changed = false;
            if asset
                .cover
                .as_ref()
                .is_some_and(|cover| !regular(&directory.join(cover)))
            {
                report.covers += 1;
                asset.cover = None;
                changed = true;
            }
            let manifest = read_manifest(&directory);
            if manifest
                .as_ref()
                .is_none_or(|a| serde_json::to_string(a).ok() != serde_json::to_string(&asset).ok())
            {
                report.manifests += 1;
                changed = true;
            }
            if repair && changed {
                write_manifest(&directory, &asset)?;
                tx.execute(
                    "UPDATE assets SET json=?2 WHERE youtube_id=?1",
                    params![id, serde_json::to_string(&asset).map_err(err)?],
                )
                .map_err(err)?;
            }
        }
        // Only canonical, app-owned shard directories are eligible for orphan recovery.
        for shard in fs::read_dir(self.root().join("downloads/youtube")).map_err(err)? {
            let shard = shard.map_err(err)?;
            if !safe_directory(&shard.path()) {
                continue;
            }
            for entry in fs::read_dir(shard.path()).map_err(err)? {
                let entry = entry.map_err(err)?;
                let directory = entry.path();
                if !safe_directory(&directory) {
                    continue;
                }
                let Some(mut asset) = read_manifest(&directory) else {
                    report.incomplete += 1;
                    continue;
                };
                if known.contains(&asset.youtube_id)
                    || directory != self.asset_dir(&asset.youtube_id)
                {
                    continue;
                }
                report.checked += 1;
                let member: Option<(bool, bool)> = tx
                    .query_row(
                        "SELECT in_library,removed FROM tracks WHERE youtube_id=?1",
                        [&asset.youtube_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .map_err(err)?;
                if !valid_asset(&asset, &directory)? || member.is_none_or(|(_, removed)| removed) {
                    report.incomplete += 1;
                    continue;
                }
                asset.pinned &= member.unwrap().0;
                if asset
                    .cover
                    .as_ref()
                    .is_some_and(|cover| !regular(&directory.join(cover)))
                {
                    asset.cover = None;
                    report.covers += 1;
                }
                report.recovered += 1;
                if repair {
                    tx.execute(
                        "INSERT INTO assets VALUES(?1,?2,?3,?4)",
                        params![
                            asset.youtube_id,
                            serde_json::to_string(&asset).map_err(err)?,
                            now(),
                            asset.pinned
                        ],
                    )
                    .map_err(err)?;
                    write_manifest(&directory, &asset)?;
                }
            }
        }
        report.incomplete += fs::read_dir(self.root().join("staging"))
            .map_err(err)?
            .filter_map(|r| r.ok())
            .filter(|e| regular(&e.path()))
            .count();
        if repair {
            history::finish(&tx)?;
            tx.commit().map_err(err)?;
        }
        Ok(report)
    }
}
#[tauri::command]
pub async fn catalogue_export(
    state: tauri::State<'_, crate::online::OnlineState>,
    path: String,
) -> Result<Summary> {
    state
        .library()?
        .run(move |db| db.export_catalogue(Path::new(&path)))
        .await
}
#[tauri::command]
pub async fn catalogue_import(
    state: tauri::State<'_, crate::online::OnlineState>,
    path: String,
) -> Result<Summary> {
    state
        .library()?
        .run(move |db| db.import_catalogue(Path::new(&path)))
        .await
}
#[tauri::command]
pub async fn catalogue_audit(
    state: tauri::State<'_, crate::online::OnlineState>,
    repair: bool,
) -> Result<Audit> {
    state
        .library()?
        .run(move |db| db.audit_catalogue(repair))
        .await
}
