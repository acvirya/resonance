use super::credentials::ProviderKey;
use super::openrouter_catalogue::{Model, Route};
use super::providers::{BatchPoll, Providers};
use super::{
    Category, Configuration, Failure, JobPage, MetadataEdits, Outcome, Result, Usage, UsagePage,
    Work, credentials, err,
};
use crate::library::Library;
use crate::models::Track;
use crate::online::{OnlineState, Tools};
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

const BATCH_POLL_INTERVAL: Duration = Duration::from_secs(60);

enum Step {
    Finished(Outcome),
    Waiting {
        id: String,
        delay: Duration,
        failure: Option<Failure>,
    },
}

impl Step {
    fn failed(failure: Failure) -> Self {
        Self::Finished(Outcome {
            usage: Usage::default(),
            result: Err(failure),
        })
    }

    fn failure(&self) -> Option<&Failure> {
        match self {
            Self::Finished(outcome) => outcome.result.as_ref().err(),
            Self::Waiting { failure, .. } => failure.as_ref(),
        }
    }
}

#[derive(Clone)]
pub struct MetadataAi {
    providers: Providers,
    tools: Tools,
    pause: Arc<Mutex<Option<String>>>,
    revision: Arc<AtomicU64>,
    wake: Arc<Notify>,
    seed: Arc<Notify>,
}

impl MetadataAi {
    pub(crate) fn new(tools: Tools) -> Result<Self> {
        Ok(Self {
            providers: Providers::new()?,
            tools,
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
                    Ok(Some(seeded)) => {
                        if seeded > 0 {
                            if batches % 8 == 0 {
                                let _ = app.emit(CHANGED, ());
                                self.wake.notify_one();
                            }
                            batches += 1;
                        }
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
        let Ok(Some((config, openrouter, work))) = library
            .run(|library| {
                if !library.has_due_metadata()? {
                    return Ok(None);
                }
                let Some(openrouter) = credentials::get(&library, ProviderKey::OpenRouter)? else {
                    return Ok(None);
                };
                let config = library.metadata_configuration()?;
                Ok(library
                    .claim_metadata()?
                    .map(|work| (config, openrouter, work)))
            })
            .await
        else {
            return;
        };
        let _ = app.emit(CHANGED, ());
        let work = Arc::new(work);
        let config = work
            .batch
            .as_ref()
            .map_or(config, |batch| batch.configuration.clone());
        let step = self.run_step(library, &work, &config, &openrouter).await;
        drop(openrouter);
        if let (Some(failure), Ok(mut pause)) = (step.failure(), self.pause.lock())
            && failure.pause
            && revision == self.revision.load(Ordering::Relaxed)
        {
            *pause = Some(failure.message.clone());
        }
        // Preserve a paid response or Batch ID even if the database is temporarily busy.
        let pending = Arc::new((work, config, step));
        loop {
            let pending = pending.clone();
            if library
                .run(move |library| match &pending.2 {
                    Step::Finished(outcome) => {
                        library.finish_metadata(&pending.0, &pending.1, outcome)
                    }
                    Step::Waiting { id, delay, failure } => library.defer_metadata_batch(
                        &pending.0,
                        id,
                        *delay,
                        failure.as_ref().map(|failure| failure.message.as_str()),
                    ),
                })
                .await
                .is_ok()
            {
                break;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        let _ = app.emit(CHANGED, ());
    }

    async fn run_step(
        &self,
        library: &Library,
        work: &Arc<Work>,
        config: &Configuration,
        key: &str,
    ) -> Step {
        if let Some(batch) = &work.batch {
            return match self.providers.poll_batch(&batch.id, &work.token, key).await {
                Ok(BatchPoll::Finished(outcome)) => Step::Finished(outcome),
                Ok(BatchPoll::Waiting) => Step::Waiting {
                    id: batch.id.clone(),
                    delay: BATCH_POLL_INTERVAL,
                    failure: None,
                },
                Err(failure) if failure.retry || failure.pause => Step::Waiting {
                    id: batch.id.clone(),
                    delay: BATCH_POLL_INTERVAL.max(failure.retry_after.unwrap_or_default()),
                    failure: Some(failure),
                },
                Err(failure) => Step::failed(failure),
            };
        }

        let settings = match self.providers.settings(config).await {
            Ok(settings) => settings,
            Err(failure) => return Step::failed(failure),
        };
        let text = match self.providers.video_text(&self.tools, work).await {
            Ok(text) => text,
            Err(failure) => return Step::failed(failure),
        };
        if !settings.batch {
            let mut usage = Usage::default();
            let result = self
                .providers
                .extract_text_with_settings(&text, config, key, &mut usage, settings)
                .await;
            return Step::Finished(Outcome { usage, result });
        }
        let active = library
            .run({
                let work = work.clone();
                let config = config.clone();
                move |library| library.begin_metadata_batch(&work, &config)
            })
            .await;
        match active {
            Ok(true) => {}
            Ok(false) => {
                return Step::failed(Failure::terminal("The metadata job has changed".into()));
            }
            Err(error) => return Step::failed(Failure::transient(error, None)),
        }
        match self
            .providers
            .submit_batch(&text, &work.token, config, key, settings)
            .await
        {
            Ok(id) => Step::Waiting {
                id,
                delay: BATCH_POLL_INTERVAL,
                failure: None,
            },
            Err(failure) => Step::failed(failure),
        }
    }
}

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
    library: State<'_, Library>,
    ai: State<'_, MetadataAi>,
) -> Result<Settings> {
    let paused = ai.pause.lock().map_err(err)?.clone();
    library
        .run(move |library| {
            let openrouter = credentials::get(&library, ProviderKey::OpenRouter);
            Ok(Settings {
                configuration: library.metadata_configuration()?,
                open_router_key_saved: openrouter.as_ref().is_ok_and(Option::is_some),
                credential_error: openrouter.err(),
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
    app: AppHandle,
    library: State<'_, Library>,
    ai: State<'_, MetadataAi>,
    enabled: Option<bool>,
    override_youtube_music: Option<bool>,
) -> Result<()> {
    library
        .run(move |library| {
            library.configure_metadata(|config| {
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
    library: State<'_, Library>,
    ai: State<'_, MetadataAi>,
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
pub async fn metadata_models(
    ai: State<'_, MetadataAi>,
    refresh: Option<bool>,
) -> Result<Vec<Model>> {
    ai.providers
        .models(refresh.unwrap_or(false))
        .await
        .map_err(|error| error.message)
}

#[tauri::command]
pub async fn metadata_model_routes(
    ai: State<'_, MetadataAi>,
    model: String,
    refresh: Option<bool>,
) -> Result<Vec<Route>> {
    ai.providers
        .routes(&model, refresh.unwrap_or(false))
        .await
        .map_err(|error| error.message)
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
pub async fn metadata_remove_job(
    app: AppHandle,
    library: State<'_, Library>,
    youtube_id: String,
    token: String,
) -> Result<()> {
    library
        .run(move |library| library.remove_metadata_job(&youtube_id, &token))
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn metadata_clear_queue(app: AppHandle, library: State<'_, Library>) -> Result<usize> {
    let removed = library
        .run(|library| library.clear_metadata_queue())
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(removed)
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
                .ok_or_else(|| "The track is no longer available".into())
        })
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(track)
}

#[tauri::command]
pub async fn metadata_approve_all(app: AppHandle, library: State<'_, Library>) -> Result<usize> {
    let approved = library
        .run(|library| library.approve_all_metadata())
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(approved)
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
                .ok_or_else(|| "The track is no longer available".into())
        })
        .await?;
    let _ = app.emit(CHANGED, ());
    Ok(track)
}

#[tauri::command]
pub async fn metadata_reset(
    app: AppHandle,
    library: State<'_, Library>,
    online: State<'_, OnlineState>,
    ai: State<'_, MetadataAi>,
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
        Some(
            online
                .metadata
                .fetch(&youtube_id, &online.tools)
                .await?
                .album,
        )
    } else {
        None
    };
    let track = library
        .run(move |library| {
            library.reset_metadata(&youtube_id, recovered_album)?;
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
    library: State<'_, Library>,
    youtube_id: Option<String>,
    offset: u32,
) -> Result<UsagePage> {
    library
        .run(move |library| library.metadata_usage(youtube_id.as_deref(), offset))
        .await
}
