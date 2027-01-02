use super::{
    CHANGED, Category, Configuration, JobPage, MetadataExtractor, MetadataStore, OpenAiAuth,
    Result, Service, UsagePage,
    chatgpt::{ChatGpt, Status as ChatGptStatus},
    credentials::{self, ProviderKey},
    err,
    model_catalogue::{ModelOption, Route},
    openai,
};
use crate::{
    catalogue::{Catalogue, metadata::MetadataEdits},
    models::Track,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;
use zeroize::Zeroizing;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    configuration: Configuration,
    open_router_key_saved: bool,
    open_ai_key_saved: bool,
    chat_gpt: ChatGptStatus,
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
            let configuration = store.metadata_configuration()?;
            let openrouter = credentials::get(store.root(), ProviderKey::OpenRouter);
            let openai = credentials::get(store.root(), ProviderKey::OpenAi);
            let chatgpt = ChatGpt::status(store.root());
            let credential_error = match (configuration.service, configuration.open_ai_auth) {
                (Service::OpenRouter, _) => openrouter.as_ref().err(),
                (Service::OpenAi, OpenAiAuth::ApiKey) => openai.as_ref().err(),
                (Service::OpenAi, OpenAiAuth::ChatGpt) => chatgpt.as_ref().err(),
            }
            .cloned();
            Ok(Settings {
                configuration,
                open_router_key_saved: openrouter.as_ref().is_ok_and(Option::is_some),
                open_ai_key_saved: openai.as_ref().is_ok_and(Option::is_some),
                chat_gpt: chatgpt.unwrap_or_default(),
                credential_error,
                paused,
                retry_at: store.metadata_retry_at()?,
            })
        })
        .await
}

#[tauri::command]
pub async fn metadata_set_openai_auth(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    auth: OpenAiAuth,
) -> Result<()> {
    store
        .run(move |store| {
            store.configure_metadata(|config| {
                if config.open_ai_auth != auth && config.service == Service::OpenAi {
                    // Models and billing depend on the selected connection.
                    config.model.clear();
                    config.reasoning = "default".into();
                }
                config.open_ai_auth = auth;
            })
        })
        .await?;
    ai.resume()?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn metadata_chatgpt_connect(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
) -> Result<bool> {
    if openai_auth(&store).await? != OpenAiAuth::ChatGpt {
        return Err("Choose ChatGPT sign-in in Settings first".into());
    }
    let first = ai
        .chatgpt
        .connect(store.root(), &ai.resolver.tasks, |url| {
            app.opener()
                .open_url(url.as_str(), None::<&str>)
                .map_err(|_| "Could not open the ChatGPT sign-in page".into())
        })
        .await?;
    ai.resume()?;
    let _ = app.emit(CHANGED, ());
    Ok(first)
}

#[tauri::command]
pub async fn metadata_chatgpt_disconnect(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
) -> Result<Option<String>> {
    let _slot = ai.resolver.tasks.other("openai.disconnect", None).await;
    let warning = ai.chatgpt.disconnect(store.root()).await?;
    ai.resume()?;
    let _ = app.emit(CHANGED, ());
    Ok(warning)
}

#[tauri::command]
pub fn metadata_chatgpt_usage(app: AppHandle) -> Result<()> {
    app.opener()
        .open_url("https://chatgpt.com/settings/usage", None::<&str>)
        .map_err(|_| "Could not open ChatGPT usage settings".into())
}

#[tauri::command]
pub async fn metadata_set_key(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    provider: ProviderKey,
    value: Option<String>,
) -> Result<()> {
    let value = value.map(Zeroizing::new);
    store
        .run(move |store| credentials::set(store.root(), provider, value))
        .await?;
    ai.resume()?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn metadata_set_auto(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    enabled: Option<bool>,
    override_youtube_music: Option<bool>,
    auto_confirm: Option<bool>,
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
                if let Some(auto_confirm) = auto_confirm {
                    config.auto_confirm = auto_confirm;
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
    let (service, model) = Service::parse_model(&model)?;
    let selection = Configuration {
        service,
        model: model.into(),
        provider,
        reasoning,
        open_ai_auth: openai_auth(&store).await?,
        ..Configuration::default()
    };
    let slot = ai
        .resolver
        .tasks
        .other("metadata.validate_model", None)
        .await;
    match service {
        Service::OpenRouter => {
            ai.providers
                .settings(&selection)
                .await
                .map_err(|error| error.message)?;
        }
        Service::OpenAi => {
            let token = openai_token(&store, &ai, selection.open_ai_auth).await?;
            ai.openai
                .validate_selection(&selection, &token)
                .await
                .map_err(|error| error.message)?;
        }
    }
    drop(slot);
    store
        .run(move |store| {
            let mut changed_connection = false;
            store.configure_metadata(|config| {
                if service == Service::OpenAi && config.open_ai_auth != selection.open_ai_auth {
                    changed_connection = true;
                    return;
                }
                config.service = service;
                config.model = selection.model;
                config.provider = selection.provider;
                config.reasoning = selection.reasoning;
            })?;
            if changed_connection {
                return Err(
                    "The OpenAI connection changed. Refresh the catalogue and choose a model."
                        .into(),
                );
            }
            Ok(())
        })
        .await?;
    ai.resume()
}

#[tauri::command]
pub async fn metadata_models(
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    service: Service,
    refresh: Option<bool>,
) -> Result<Vec<ModelOption>> {
    let _slot = ai.resolver.tasks.other("metadata.models", None).await;
    match service {
        Service::OpenRouter => ai
            .providers
            .models(refresh.unwrap_or(false))
            .await
            .map(|models| models.into_iter().map(Into::into).collect())
            .map_err(|error| error.message),
        Service::OpenAi => {
            let auth = openai_auth(&store).await?;
            let token = openai_token(&store, &ai, auth).await?;
            ai.openai
                .models(auth, &token)
                .await
                .map_err(|error| error.message)
        }
    }
}

#[tauri::command]
pub async fn metadata_model_routes(
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
    model: String,
    refresh: Option<bool>,
) -> Result<Vec<Route>> {
    let (service, model) = Service::parse_model(&model)?;
    match service {
        Service::OpenRouter => {
            let _slot = ai.resolver.tasks.other("openrouter.routes", None).await;
            ai.providers
                .routes(model, refresh.unwrap_or(false))
                .await
                .map_err(|error| error.message)
        }
        Service::OpenAi => Ok(vec![openai::route(model, openai_auth(&store).await?)]),
    }
}

async fn openai_auth(store: &MetadataStore) -> Result<OpenAiAuth> {
    store
        .run(|store| Ok(store.metadata_configuration()?.open_ai_auth))
        .await
}

async fn openai_token(
    store: &MetadataStore,
    ai: &MetadataExtractor,
    auth: OpenAiAuth,
) -> Result<Zeroizing<String>> {
    match auth {
        OpenAiAuth::ApiKey => store
            .run(|store| credentials::get(store.root(), ProviderKey::OpenAi))
            .await?
            .ok_or_else(|| "Add an OpenAI API key in Settings".into()),
        OpenAiAuth::ChatGpt => ai
            .chatgpt
            .access(store.root())
            .await
            .map_err(|error| error.message),
    }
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
pub async fn metadata_retry_failed(
    app: AppHandle,
    store: State<'_, MetadataStore>,
    ai: State<'_, MetadataExtractor>,
) -> Result<usize> {
    let count = store.run(|store| store.retry_failed_metadata()).await?;
    if count > 0 {
        ai.wake.notify_one();
        let _ = app.emit(CHANGED, ());
    }
    Ok(count)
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
pub async fn metadata_clear_extracted_history(
    app: AppHandle,
    store: State<'_, MetadataStore>,
) -> Result<usize> {
    let removed = store.run(|store| store.clear_extracted_history()).await?;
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
