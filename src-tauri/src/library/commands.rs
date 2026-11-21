use super::{
    AutomaticDownloadScope, ImportTrack, Library, Page, Playlist, PlaylistSummary, Query, Result,
    err,
};
use crate::models::Track;
use std::{fs, path::Path};

#[tauri::command]
pub async fn playlist_catalogue(state: tauri::State<'_, Library>) -> Result<Vec<PlaylistSummary>> {
    state.run(|db| db.playlist_catalogue()).await
}
#[tauri::command]
pub async fn playlist_mutate(
    state: tauri::State<'_, Library>,
    id: String,
    action: String,
    name: Option<String>,
    cover: Option<serde_json::Value>,
    track: Option<Track>,
) -> Result<Vec<PlaylistSummary>> {
    state
        .run(move |db| {
            db.playlist_mutate(&id, &action, name, cover, track)?;
            db.playlist_catalogue()
        })
        .await
}
#[tauri::command]
pub async fn playlist_memberships(
    state: tauri::State<'_, Library>,
    youtube_id: String,
) -> Result<Vec<String>> {
    state
        .run(move |db| {
            let db = db.connect()?;
            let mut statement = db
                .prepare("SELECT playlist_id FROM playlist_tracks WHERE youtube_id=?1")
                .map_err(err)?;
            statement
                .query_map([youtube_id], |r| r.get::<_, String>(0))
                .map_err(err)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(err)
        })
        .await
}

#[tauri::command]
pub async fn library_query(state: tauri::State<'_, Library>, query: Query) -> Result<Page> {
    state.run(move |db| db.query(query)).await
}
#[tauri::command]
pub async fn automatic_download_candidates(
    state: tauri::State<'_, Library>,
    scope: AutomaticDownloadScope,
    after: Option<String>,
) -> Result<Vec<Track>> {
    state
        .run(move |db| db.automatic_download_candidates(scope, after))
        .await
}
#[tauri::command]
pub async fn available_audio_ids(
    state: tauri::State<'_, Library>,
    ids: Vec<String>,
) -> Result<Vec<String>> {
    if ids.len() > 200 {
        return Err("Too many IDs".into());
    }
    state.run(move |db| db.available_audio_ids(&ids)).await
}
#[tauri::command]
pub async fn library_action(
    state: tauri::State<'_, Library>,
    track: Track,
    action: String,
) -> Result<Track> {
    state.run(move |db| db.remember(track, &action)).await
}
#[tauri::command]
pub async fn library_import(
    state: tauri::State<'_, Library>,
    tracks: Vec<ImportTrack>,
) -> Result<()> {
    state.run(move |db| db.import(tracks)).await
}
#[tauri::command]
pub async fn library_tracks(
    state: tauri::State<'_, Library>,
    ids: Vec<String>,
) -> Result<Vec<Track>> {
    if ids.len() > 200 {
        return Err("Too many IDs".into());
    }
    state
        .run(move |db| {
            Ok(db
                .lookup(ids.iter().map(String::as_str))?
                .into_iter()
                .flatten()
                .collect())
        })
        .await
}
#[tauri::command]
pub async fn delete_download(
    state: tauri::State<'_, Library>,
    online: tauri::State<'_, crate::online::OnlineState>,
    youtube_id: String,
) -> Result<Track> {
    online.cancel_source(&youtube_id)?;
    state.run(move |db| db.remove_download(&youtube_id)).await
}
#[tauri::command]
pub async fn library_remove(
    state: tauri::State<'_, Library>,
    online: tauri::State<'_, crate::online::OnlineState>,
    youtube_id: String,
) -> Result<()> {
    online.cancel_source(&youtube_id)?;
    state.run(move |db| db.remove(&youtube_id)).await
}

#[tauri::command]
pub async fn library_migrate_asset(state: tauri::State<'_, Library>, track: Track) -> Result<()> {
    let path = track
        .file_path
        .clone()
        .ok_or("No legacy download file was found")?;
    state
        .run(move |db| {
            let id = track.youtube_id.clone().ok_or("Missing YouTube ID")?;
            if !Path::new(&path).exists() {
                return Ok(());
            }
            let ext = Path::new(&path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            let mime = match ext.as_str() {
                "m4a" => "audio/mp4",
                "webm" => "audio/webm",
                "opus" | "ogg" => "audio/ogg",
                "mp3" => "audio/mpeg",
                "wav" => "audio/wav",
                "flac" => "audio/flac",
                _ => return Err("Unsupported legacy file format".into()),
            };
            db.remember(track, "add")?;
            // Copy only. Migration never modifies or deletes external originals.
            let generation = db.generation(&id)?.ok_or("The track was removed")?;
            // Read an old embedded cover once into a sidecar, preserving all source bytes.
            use lofty::file::TaggedFileExt;
            let cover = lofty::read_from_path(&path)
                .ok()
                .and_then(|file| {
                    file.tags()
                        .iter()
                        .flat_map(|tag| tag.pictures())
                        .find(|p| {
                            matches!(
                                p.mime_type(),
                                Some(
                                    lofty::picture::MimeType::Png | lofty::picture::MimeType::Jpeg
                                )
                            )
                        })
                        .map(|p| p.data().to_vec())
                })
                .filter(|b| b.len() <= 5 * 1024 * 1024);
            db.publish(
                &id,
                Path::new(&path),
                &ext,
                mime,
                true,
                generation,
                cover.as_deref(),
            )?;
            Ok(())
        })
        .await
}
#[tauri::command]
pub async fn library_cover(
    state: tauri::State<'_, Library>,
    youtube_id: String,
) -> Result<Option<String>> {
    state
        .run(move |db| {
            crate::models::validate_youtube_id(&youtube_id)?;
            let Some(asset) = db.asset(&youtube_id)? else {
                return Ok(None);
            };
            let Some(name) = asset
                .cover
                .filter(|name| name == "cover.jpg" || name == "cover.png")
            else {
                return Ok(None);
            };
            let bytes = fs::read(db.asset_dir(&youtube_id).join(&name)).map_err(err)?;
            if bytes.len() > 5 * 1024 * 1024 {
                return Err("Cover art is too large".into());
            }
            use base64::Engine;
            Ok(Some(format!(
                "data:image/{};base64,{}",
                if name.ends_with("png") { "png" } else { "jpeg" },
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )))
        })
        .await
}
#[tauri::command]
pub async fn library_migration(
    app: tauri::AppHandle,
    state: tauri::State<'_, Library>,
    complete: Option<bool>,
) -> Result<bool> {
    use tauri::Manager;
    let old_cache = app
        .path()
        .app_cache_dir()
        .map_err(err)?
        .join("online-audio");
    state
        .run(move |db| {
            if complete.is_none() {
                db.migrate_legacy_cache(&old_cache)?;
            }
            let db = db.connect()?;
            if complete == Some(true) {
                db.execute(
                    "INSERT OR IGNORE INTO settings(key,value) VALUES('migration-v2','complete')",
                    [],
                )
                .map_err(err)?;
            }
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key='migration-v2')",
                [],
                |r| r.get(0),
            )
            .map_err(err)
        })
        .await
}
#[tauri::command]
pub async fn library_migrate_playlist(
    state: tauri::State<'_, Library>,
    playlist: Playlist,
    offset: usize,
) -> Result<()> {
    state
        .run(move |db| db.migrate_playlist(playlist, offset))
        .await
}
