use super::{
    AutomaticDownloadScope, Catalogue, ImportTrack, Page, Playlist, PlaylistSummary, Query, Result,
    err,
};
use crate::media_storage::Publication;
use crate::models::Track;
use std::path::Path;

#[tauri::command]
pub async fn playlist_catalogue(
    state: tauri::State<'_, Catalogue>,
) -> Result<Vec<PlaylistSummary>> {
    state.run(|db| db.playlist_catalogue()).await
}
#[tauri::command]
pub async fn playlist_mutate(
    state: tauri::State<'_, Catalogue>,
    id: String,
    action: String,
    name: Option<String>,
    cover: Option<serde_json::Value>,
) -> Result<Vec<PlaylistSummary>> {
    state
        .run(move |db| db.playlist_mutate(&id, &action, name, cover))
        .await
}
#[tauri::command]
pub async fn library_counts(state: tauri::State<'_, Catalogue>) -> Result<[i64; 4]> {
    state.run(|db| db.library_counts()).await
}

#[tauri::command]
pub async fn library_title_languages(state: tauri::State<'_, Catalogue>) -> Result<Vec<String>> {
    state.run(|db| db.title_languages()).await
}
#[tauri::command]
pub async fn library_query(state: tauri::State<'_, Catalogue>, query: Query) -> Result<Page> {
    state.run(move |db| db.query(query)).await
}
#[tauri::command]
pub async fn automatic_download_candidates(
    state: tauri::State<'_, Catalogue>,
    scope: AutomaticDownloadScope,
    after: Option<String>,
) -> Result<Vec<Track>> {
    state
        .run(move |db| db.automatic_download_candidates(scope, after))
        .await
}
#[tauri::command]
pub async fn library_action(
    state: tauri::State<'_, Catalogue>,
    track: Track,
    action: String,
) -> Result<Track> {
    state.run(move |db| db.remember(track, &action)).await
}
#[tauri::command]
pub async fn library_import(
    state: tauri::State<'_, Catalogue>,
    tracks: Vec<ImportTrack>,
) -> Result<()> {
    state.run(move |db| db.import_legacy_tracks(tracks)).await
}
#[tauri::command]
pub async fn library_tracks(
    state: tauri::State<'_, Catalogue>,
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
pub async fn library_migrate_asset(state: tauri::State<'_, Catalogue>, track: Track) -> Result<()> {
    state.run(move |db| migrate_asset(&db, track)).await
}

fn migrate_asset(db: &Catalogue, track: Track) -> Result<()> {
    let path = track
        .file_path
        .clone()
        .ok_or("No legacy download file was found")?;
    let id = track.youtube_id.as_deref().ok_or("Missing YouTube ID")?;
    let storage = db.storage();
    if storage.generation(id)? != Some(0)
        || storage
            .available_asset(id)?
            .is_some_and(|(asset, _)| asset.pinned)
        || !Path::new(&path).try_exists().map_err(err)?
    {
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
                        Some(lofty::picture::MimeType::Png | lofty::picture::MimeType::Jpeg)
                    )
                })
                .map(|p| p.data().to_vec())
        })
        .filter(|b| b.len() <= 5 * 1024 * 1024);
    storage.publish_with(
        id,
        Path::new(&path),
        &ext,
        mime,
        true,
        0,
        cover.as_deref(),
        &Publication::Legacy,
    )?;
    Ok(())
}
#[tauri::command]
pub async fn library_migration(
    app: tauri::AppHandle,
    state: tauri::State<'_, Catalogue>,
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
            if complete == Some(true) {
                db.complete_legacy_migration()?;
                return Ok(true);
            }
            Catalogue::legacy_migration_is_complete(&db.connect()?)
        })
        .await
}
#[tauri::command]
pub async fn library_migrate_playlist(
    state: tauri::State<'_, Catalogue>,
    playlist: Playlist,
    offset: usize,
) -> Result<()> {
    state
        .run(move |db| db.migrate_playlist(playlist, offset))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_download_retries_leave_user_deletions_and_undo_history_intact() {
        let dir = tempfile::tempdir().unwrap();
        let db = Catalogue::new(dir.path()).unwrap();
        let id = "abcdefghijk";
        let path = dir.path().join("legacy.mp3");
        let track: Track = serde_json::from_value(serde_json::json!({
            "id": "legacy", "youtubeId": id, "title": "Legacy", "source": "youtube",
            "duration": 0, "filePath": path,
        }))
        .unwrap();
        db.remember(track.clone(), "remember").unwrap();
        std::fs::write(&path, b"").unwrap();
        assert!(migrate_asset(&db, track.clone()).is_err());
        assert!(!db.get(id).unwrap().unwrap().in_library);

        std::fs::write(&path, b"test fixture").unwrap();
        migrate_asset(&db, track.clone()).unwrap();
        let imported = db.get(id).unwrap().unwrap();
        assert!(imported.in_library && imported.downloaded);
        assert!(db.undo_history().unwrap().is_empty());

        db.track_batch(vec![track.clone()], "delete-download", None)
            .unwrap();
        migrate_asset(&db, track.clone()).unwrap();
        assert!(!db.get(id).unwrap().unwrap().downloaded);
        db.track_batch(vec![track.clone()], "remove", None).unwrap();
        migrate_asset(&db, track).unwrap();
        assert!(!db.get(id).unwrap().unwrap().in_library);
        assert_eq!(std::fs::read(path).unwrap(), b"test fixture");
    }
}
