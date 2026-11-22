use super::{
    CHANGED, Category, Configuration, JobPage, MetadataExtractor, MetadataStore, Result, UsagePage,
    credentials::{self, ProviderKey},
    err,
    openrouter_catalogue::{Model, Route},
};
use crate::{
    catalogue::{Catalogue, metadata::MetadataEdits},
    models::Track,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use zeroize::Zeroizing;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    configuration: Configuration,
    open_router_key_saved: bool,
    credential_error: Option<String>,
    paused: Option<String>,
    retry_at: Option<i64>,
}

#[tauri::command]
pub async fn metadata_settings(
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
) -> Result<Settings> {
    let paused = ai.pause.lock().map_err(err)?.clone();
    store
        .run(move |store| {
            let openrouter = credentials::get(store.root(), ProviderKey::OpenRouter);
            Ok(Settings {
                configuration: store.metadata_configuration()?,
                open_router_key_saved: openrouter.as_ref().is_ok_and(Option::is_some),
                credential_error: openrouter.err(),
                paused,
                retry_at: store.metadata_retry_at()?,
            })
        })
        .await
}

#[tauri::command]
pub async fn metadata_set_key(
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    provider: ProviderKey,
    value: Option<String>,
) -> Result<()> {
    let value = value.map(Zeroizing::new);
    store
        .run(move |store| credentials::set(store.root(), provider, value))
        .await?;
    ai.resume()
}

#[tauri::command]
pub async fn metadata_set_auto(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    enabled: Option<bool>,
    override_youtube_music: Option<bool>,
) -> Result<()> {
    store
        .run(move |store| {
            store.configure_metadata(|config| {
                if let Some(enabled) = enabled {
                    config.auto_extract = enabled;
                }
                if let Some(override_youtube_music) = override_youtube_music {
                    config.override_youtube_music = override_youtube_music;
                }
            })
        })
        .await?;
    ai.seed.notify_one();
    ai.wake.notify_one();
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn metadata_set_model(
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    model: String,
    provider: String,
    reasoning: String,
) -> Result<()> {
    ai.providers
        .settings(&Configuration {
            model: model.clone(),
            provider: provider.clone(),
            reasoning: reasoning.clone(),
            ..Configuration::default()
        })
        .await
        .map_err(|error| error.message)?;
    store
        .run(move |store| {
            store.configure_metadata(|config| {
                config.model = model;
                config.provider = provider;
                config.reasoning = reasoning;
            })
        })
        .await?;
    ai.resume()
}

#[tauri::command]
pub async fn metadata_models(
    ai: State<'_, MetadataExtractor>,
    refresh: Option<bool>,
) -> Result<Vec<Model>> {
    ai.providers
        .models(refresh.unwrap_or(false))
        .await
        .map_err(|error| error.message)
}

#[tauri::command]
pub async fn metadata_model_routes(
    ai: State<'_, MetadataExtractor>,
    model: String,
    refresh: Option<bool>,
) -> Result<Vec<Route>> {
    ai.providers
        .routes(&model, refresh.unwrap_or(false))
        .await
        .map_err(|error| error.message)
}

#[tauri::command]
pub async fn metadata_resume(ai: State<'_, MetadataExtractor>) -> Result<()> {
    ai.resume()
}

#[tauri::command]
pub async fn metadata_jobs(
    store: State<'_, MetadataStore>,
    category: Category,
    search: String,
    offset: u32,
) -> Result<JobPage> {
    store
        .run(move |store| store.metadata_jobs(category, &search, offset))
        .await
}

#[tauri::command]
pub async fn metadata_enqueue(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    youtube_id: String,
    replace_edits: bool,
) -> Result<()> {
    store
        .run(move |store| store.enqueue_metadata(&youtube_id, replace_edits))
        .await?;
    ai.wake.notify_one();
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn metadata_remove_job(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    youtube_id: String,
    token: String,
) -> Result<()> {
    store
        .run(move |store| store.remove_metadata_job(&youtube_id, &token))
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn metadata_clear_queue(
    app: AppHandle,
    store: State<'_, MetadataStore>,
) -> Result<usize> {
    let removed = store.run(|store| store.clear_metadata_queue()).await?;
    let _ = app.emit(CHANGED, ());
    Ok(removed)
}

#[tauri::command]
pub async fn metadata_dismiss(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    youtube_id: String,
    token: String,
) -> Result<()> {
    store
        .run(move |store| store.dismiss_metadata(&youtube_id, &token))
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn metadata_approve<R: tauri::Runtime>(
    app: AppHandle<R>,
    library: State<'_, Catalogue>,
    store: State<'_, MetadataStore>,
    youtube_id: String,
    token: String,
    replace_edits: bool,
    edits: Option<MetadataEdits>,
) -> Result<Track> {
    let library = library.inner().clone();
    let track = store
        .run(move |store| {
            store.approve_metadata_with_edits(
                &youtube_id,
                &token,
                replace_edits,
                edits.unwrap_or_default(),
            )?;
            library
                .get(&youtube_id)?
                .ok_or_else(|| "The track is no longer available".into())
        })
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(track)
}

#[tauri::command]
pub async fn metadata_approve_all(
    app: AppHandle,
    store: State<'_, MetadataStore>,
) -> Result<usize> {
    let approved = store.run(|store| store.approve_all_metadata()).await?;
    let _ = app.emit(CHANGED, ());
    Ok(approved)
}

#[tauri::command]
pub async fn metadata_edit<R: tauri::Runtime>(
    app: AppHandle<R>,
    library: State<'_, Catalogue>,
    youtube_id: String,
    edits: MetadataEdits,
) -> Result<Track> {
    let track = library
        .run(move |library| {
            library.edit_metadata(&youtube_id, edits)?;
            library
                .get(&youtube_id)?
                .ok_or_else(|| "The track is no longer available".into())
        })
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(track)
}

#[tauri::command]
pub async fn metadata_reset<R: tauri::Runtime>(
    app: AppHandle<R>,
    library: State<'_, Catalogue>,
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    youtube_id: String,
) -> Result<Track> {
    let id = youtube_id.clone();
    let needs_album = library
        .run(move |library| {
            Ok(library
                .get(&id)?
                .is_some_and(|track| track.in_library && track.needs_source_album()))
        })
        .await?;
    let recovered_album = if needs_album {
        Some(ai.resolver.music_metadata(&youtube_id).await?.album)
    } else {
        None
    };
    let library = library.inner().clone();
    let track = store
        .run(move |store| {
            store.reset_metadata(&youtube_id, recovered_album)?;
            library
                .get(&youtube_id)?
                .ok_or_else(|| "The track is no longer available".into())
        })
        .await?;
    ai.wake.notify_one();
    let _ = app.emit(CHANGED, ());
    Ok(track)
}

#[tauri::command]
pub async fn metadata_usage(
    store: State<'_, MetadataStore>,
    youtube_id: Option<String>,
    offset: u32,
) -> Result<UsagePage> {
    store
        .run(move |store| store.metadata_usage(youtube_id.as_deref(), offset))
        .await
}
