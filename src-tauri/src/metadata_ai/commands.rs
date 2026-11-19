use super::credentials::ProviderKey;
use super::providers::{Model, Providers, valid_provider};
use super::{
    Category, Configuration, JobPage, MODELS, MetadataEdits, Result, UsagePage, credentials, err,
};
use crate::library::Library;
use crate::models::Track;
use serde::Serialize;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Notify;
use zeroize::Zeroizing;

const CHANGED: &str = "metadata-manager-changed";

#[derive(Clone)]
pub struct MetadataAi {
    providers: Providers,
    pause: Arc<Mutex<Option<String>>>,
    revision: Arc<AtomicU64>,
    wake: Arc<Notify>,
    seed: Arc<Notify>,
}

impl MetadataAi {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            providers: Providers::new()?,
            pause: Arc::default(),
            revision: Arc::default(),
            wake: Arc::default(),
            seed: Arc::default(),
        })
    }

    pub(crate) fn start(&self, app: AppHandle, library: Library) {
        let seeder = self.clone();
        let seed_app = app.clone();
        let seed_library = library.clone();
        tauri::async_runtime::spawn(
            async move { seeder.seed_existing(seed_app, seed_library).await },
        );
        let worker = self.clone();
        tauri::async_runtime::spawn(async move { worker.work(app, library).await });
    }

    fn resume(&self) -> Result<()> {
        let mut pause = self.pause.lock().map_err(err)?;
        *pause = None;
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.wake.notify_one();
        Ok(())
    }

    async fn seed_existing(self, app: AppHandle, library: Library) {
        loop {
            let mut batches = 0;
            loop {
                match library.run(|library| library.seed_metadata_jobs()).await {
                    Ok(Some(_)) => {
                        if batches % 8 == 0 {
                            let _ = app.emit(CHANGED, ());
                            self.wake.notify_one();
                        }
                        batches += 1;
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    Ok(None) => break,
                    Err(_) => tokio::time::sleep(Duration::from_secs(5)).await,
                }
            }
            if batches > 0 {
                let _ = app.emit(CHANGED, ());
                self.wake.notify_one();
            }
            self.seed.notified().await;
        }
    }

    async fn work(self, app: AppHandle, library: Library) {
        while library
            .run(|library| library.recover_metadata_jobs())
            .await
            .is_err()
        {
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        loop {
            self.process_one(&app, &library).await;
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(2)) => {},
                _ = self.wake.notified() => {},
            }
        }
    }

    async fn process_one(&self, app: &AppHandle, library: &Library) {
        if self.pause.lock().is_ok_and(|pause| pause.is_some()) {
            return;
        }
        let revision = self.revision.load(Ordering::Relaxed);
        let Ok(Some((config, tavily, openrouter, work))) = library
            .run(|library| {
                if !library.has_due_metadata()? {
                    return Ok(None);
                }
                let (Some(tavily), Some(openrouter)) = (
                    credentials::get(&library, ProviderKey::Tavily)?,
                    credentials::get(&library, ProviderKey::OpenRouter)?,
                ) else {
                    return Ok(None);
                };
                let config = library.metadata_configuration()?;
                Ok(library
                    .claim_metadata()?
                    .map(|work| (config, tavily, openrouter, work)))
            })
            .await
        else {
            return;
        };
        let _ = app.emit(CHANGED, ());
        let outcome = self
            .providers
            .extract(&work, &config, &tavily, &openrouter)
            .await;
        drop(tavily);
        drop(openrouter);
        if let (Err(failure), Ok(mut pause)) = (&outcome.result, self.pause.lock())
            && failure.pause
            && revision == self.revision.load(Ordering::Relaxed)
        {
            *pause = Some(failure.message.clone());
        }
        // SQLite can be temporarily busy or the disk full. Preserve the paid response
        // and retry publication without issuing another request.
        let pending = Arc::new((work, config, outcome));
        loop {
            let pending = pending.clone();
            if library
                .run(move |library| library.finish_metadata(&pending.0, &pending.1, &pending.2))
                .await
                .is_ok()
            {
                break;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        let _ = app.emit(CHANGED, ());
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    configuration: Configuration,
    tavily_key_saved: bool,
    open_router_key_saved: bool,
    credential_error: Option<String>,
    paused: Option<String>,
    retry_at: Option<i64>,
}

#[tauri::command]
pub async fn metadata_settings(
    library: State<'_, Library>,
    ai: State<'_, MetadataAi>,
) -> Result<Settings> {
    let paused = ai.pause.lock().map_err(err)?.clone();
    library
        .run(move |library| {
            let tavily = credentials::get(&library, ProviderKey::Tavily);
            let openrouter = credentials::get(&library, ProviderKey::OpenRouter);
            Ok(Settings {
                configuration: library.metadata_configuration()?,
                tavily_key_saved: tavily.as_ref().is_ok_and(Option::is_some),
                open_router_key_saved: openrouter.as_ref().is_ok_and(Option::is_some),
                credential_error: tavily.err().or_else(|| openrouter.err()),
                paused,
                retry_at: library.metadata_retry_at()?,
            })
        })
        .await
}

#[tauri::command]
pub async fn metadata_set_key(
    library: State<'_, Library>,
    ai: State<'_, MetadataAi>,
    provider: ProviderKey,
    value: Option<String>,
) -> Result<()> {
    let value = value.map(Zeroizing::new);
    library
        .run(move |library| credentials::set(&library, provider, value))
        .await?;
    ai.resume()
}

#[tauri::command]
pub async fn metadata_set_auto(
    library: State<'_, Library>,
    ai: State<'_, MetadataAi>,
    enabled: bool,
) -> Result<()> {
    library
        .run(move |library| library.configure_metadata(|config| config.auto_extract = enabled))
        .await?;
    ai.seed.notify_one();
    ai.wake.notify_one();
    Ok(())
}

#[tauri::command]
pub async fn metadata_set_model(
    library: State<'_, Library>,
    ai: State<'_, MetadataAi>,
    model: String,
    provider: String,
    reasoning: String,
) -> Result<()> {
    if !MODELS.iter().any(|entry| entry.0 == model)
        || !valid_provider(&provider)
        || !matches!(
            reasoning.as_str(),
            "default" | "off" | "minimal" | "low" | "medium" | "high"
        )
        || (reasoning == "off" && (model == "openai/gpt-oss-20b" || provider == "relace/fp4"))
    {
        return Err("Pilih model, provider, dan reasoning yang didukung".into());
    }
    library
        .run(move |library| {
            library.configure_metadata(|config| {
                config.model = model;
                config.provider = provider;
                config.reasoning = reasoning;
            })
        })
        .await?;
    ai.resume()
}

#[tauri::command]
pub async fn metadata_models(ai: State<'_, MetadataAi>) -> Result<Vec<Model>> {
    Ok(ai.providers.models().await)
}

#[tauri::command]
pub async fn metadata_resume(ai: State<'_, MetadataAi>) -> Result<()> {
    ai.resume()
}

#[tauri::command]
pub async fn metadata_jobs(
    library: State<'_, Library>,
    category: Category,
    search: String,
    offset: u32,
) -> Result<JobPage> {
    library
        .run(move |library| library.metadata_jobs(category, &search, offset))
        .await
}

#[tauri::command]
pub async fn metadata_enqueue(
    app: AppHandle,
    library: State<'_, Library>,
    ai: State<'_, MetadataAi>,
    youtube_id: String,
    replace_edits: bool,
) -> Result<()> {
    library
        .run(move |library| library.enqueue_metadata(&youtube_id, replace_edits))
        .await?;
    ai.wake.notify_one();
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn metadata_dismiss(
    app: AppHandle,
    library: State<'_, Library>,
    youtube_id: String,
    token: String,
) -> Result<()> {
    library
        .run(move |library| library.dismiss_metadata(&youtube_id, &token))
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn metadata_approve(
    app: AppHandle,
    library: State<'_, Library>,
    youtube_id: String,
    token: String,
    replace_edits: bool,
    edits: Option<MetadataEdits>,
) -> Result<Track> {
    let track = library
        .run(move |library| {
            library.approve_metadata_with_edits(
                &youtube_id,
                &token,
                replace_edits,
                edits.unwrap_or_default(),
            )?;
            library
                .get(&youtube_id)?
                .ok_or_else(|| "Trek sudah tidak tersedia".into())
        })
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(track)
}

#[tauri::command]
pub async fn metadata_edit<R: tauri::Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    youtube_id: String,
    edits: MetadataEdits,
) -> Result<Track> {
    let track = library
        .run(move |library| {
            library.edit_metadata(&youtube_id, edits)?;
            library
                .get(&youtube_id)?
                .ok_or_else(|| "Trek sudah tidak tersedia".into())
        })
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(track)
}

#[tauri::command]
pub async fn metadata_usage(
    library: State<'_, Library>,
    youtube_id: Option<String>,
    offset: u32,
) -> Result<UsagePage> {
    library
        .run(move |library| library.metadata_usage(youtube_id.as_deref(), offset))
        .await
}
