use super::{
    MediaStorage, Result,
    cache::{AudioCache, CacheOptions, CacheStatus},
    err,
};
use std::fs;

#[tauri::command]
pub async fn available_audio_ids(
    state: tauri::State<'_, MediaStorage>,
    ids: Vec<String>,
) -> Result<Vec<String>> {
    if ids.len() > 200 {
        return Err("Too many IDs".into());
    }
    state.run(move |db| db.available_audio_ids(&ids)).await
}

#[tauri::command]
pub async fn library_cover(
    state: tauri::State<'_, MediaStorage>,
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
pub async fn configure_audio_cache(
    state: tauri::State<'_, AudioCache>,
    options: CacheOptions,
) -> Result<CacheStatus> {
    state.configure(options).await
}

#[tauri::command]
pub async fn clear_audio_cache(state: tauri::State<'_, AudioCache>) -> Result<CacheStatus> {
    state.clear().await
}

#[tauri::command]
pub async fn audio_cache_status(state: tauri::State<'_, AudioCache>) -> Result<CacheStatus> {
    Ok(state.status().await)
}
