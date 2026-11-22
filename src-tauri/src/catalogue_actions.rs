//! Coordinates explicit catalogue mutations with native download cancellation.
use crate::{
    catalogue::{Catalogue, batch::TrackBatchResult, canonical},
    downloads::Downloads,
    models::Track,
};

#[tauri::command]
pub async fn delete_download(
    state: tauri::State<'_, Catalogue>,
    downloads: tauri::State<'_, Downloads>,
    youtube_id: String,
) -> Result<Track, String> {
    downloads.cancel_sources([youtube_id.as_str()])?;
    state.run(move |db| db.remove_download(&youtube_id)).await
}
#[tauri::command]
pub async fn library_remove(
    state: tauri::State<'_, Catalogue>,
    downloads: tauri::State<'_, Downloads>,
    youtube_id: String,
) -> Result<(), String> {
    downloads.cancel_sources([youtube_id.as_str()])?;
    state.run(move |db| db.remove(&youtube_id)).await
}

#[tauri::command]
pub async fn track_batch(
    state: tauri::State<'_, Catalogue>,
    downloads: tauri::State<'_, Downloads>,
    tracks: Vec<Track>,
    action: String,
    playlist_id: Option<String>,
    new_playlist_name: Option<String>,
) -> Result<TrackBatchResult, String> {
    if action == "remove" || action == "delete-download" {
        if tracks.is_empty() || tracks.len() > 10_000 || new_playlist_name.is_some() {
            return Err("Invalid selection or action".into());
        }
        // Validate the complete request before cancelling any native transfer.
        let ids = tracks
            .iter()
            .map(|track| {
                canonical(track.clone())?;
                track
                    .youtube_id
                    .as_deref()
                    .ok_or_else(|| "Missing YouTube ID".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()?;
        downloads.cancel_sources(ids)?;
    }
    state
        .run(move |db| {
            if let Some(name) = new_playlist_name {
                if action != "playlist-add" {
                    return Err("Invalid playlist action".into());
                }
                db.track_batch_new_playlist(tracks, &name)
            } else {
                db.track_batch(tracks, &action, playlist_id.as_deref())
            }
        })
        .await
}
