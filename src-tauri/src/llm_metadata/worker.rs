use super::{
    CHANGED, Configuration, Failure, MetadataStore, OpenAiAuth, Outcome, Result, Service, Usage,
    Work,
    chatgpt::ChatGpt,
    credentials,
    credentials::ProviderKey,
    err,
    openai::OpenAi,
    providers::{BatchPoll, Providers},
};
use crate::youtube_resolver::YoutubeResolver;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;
use zeroize::Zeroizing;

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
pub struct MetadataExtractor {
    pub(super) providers: Providers,
    pub(super) openai: OpenAi,
    pub(super) chatgpt: ChatGpt,
    pub(super) resolver: YoutubeResolver,
    pub(super) pause: Arc<Mutex<Option<String>>>,
    revision: Arc<AtomicU64>,
    pub(super) wake: Arc<Notify>,
    pub(super) seed: Arc<Notify>,
}

impl MetadataExtractor {
    pub(crate) fn new(resolver: YoutubeResolver) -> Result<Self> {
        Ok(Self {
            providers: Providers::new()?,
            openai: OpenAi::new()?,
            chatgpt: ChatGpt::new()?,
            resolver,
            pause: Arc::default(),
            revision: Arc::default(),
            wake: Arc::default(),
            seed: Arc::default(),
        })
    }

    pub(crate) fn start(&self, app: AppHandle, store: MetadataStore) {
        let seeder = self.clone();
        let seed_app = app.clone();
        let seed_store = store.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            seeder.seed_existing(seed_app, seed_store).await
        });
        let worker = self.clone();
        tauri::async_runtime::spawn(async move { worker.work(app, store).await });
    }

    pub(super) fn resume(&self) -> Result<()> {
        let mut pause = self.pause.lock().map_err(err)?;
        *pause = None;
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.wake.notify_one();
        Ok(())
    }

    async fn seed_existing(self, app: AppHandle, store: MetadataStore) {
        loop {
            let mut batches = 0;
            loop {
                match store.run(|store| store.seed_metadata_jobs()).await {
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

    async fn work(self, app: AppHandle, store: MetadataStore) {
        while store
            .run(|store| store.recover_metadata_jobs())
            .await
            .is_err()
        {
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        let mut connection = crate::network::subscribe();
        loop {
            if connection.has_changed().unwrap_or(false) && *connection.borrow_and_update() {
                let _ = store.run(|store| store.resume_network_jobs()).await;
            }
            if self.process_one(&app, &store).await {
                tokio::task::yield_now().await;
                continue;
            }
            let delay = store
                .run(|store| store.next_metadata_delay())
                .await
                .unwrap_or(Duration::from_secs(5));
            tokio::select! {
                _ = tokio::time::sleep(delay) => {},
                _ = self.wake.notified() => {},
                _ = connection.changed() => {
                    if *connection.borrow() {
                        let _ = store.run(|store| store.resume_network_jobs()).await;
                    }
                },
            }
        }
    }

    async fn process_one(&self, app: &AppHandle, store: &MetadataStore) -> bool {
        let (paused, revision) = {
            let Ok(pause) = self.pause.lock() else {
                return false;
            };
            (pause.is_some(), self.revision.load(Ordering::Relaxed))
        };
        let Ok(Some((config, key, work))) = store
            .run(move |store| {
                if !store.has_due_metadata()? {
                    return Ok(None);
                }
                let config = store.metadata_configuration()?;
                if paused && config.service == Service::OpenRouter {
                    return Ok(None);
                }
                let openrouter = credentials::get(store.root(), ProviderKey::OpenRouter)
                    .ok()
                    .flatten();
                let (openai, ready) = match (config.service, config.open_ai_auth) {
                    _ if paused => (None, false),
                    (Service::OpenRouter, _) => (None, openrouter.is_some()),
                    (Service::OpenAi, OpenAiAuth::ApiKey) => {
                        let key = credentials::get(store.root(), ProviderKey::OpenAi)
                            .ok()
                            .flatten();
                        let ready = key.is_some();
                        (key, ready)
                    }
                    (Service::OpenAi, OpenAiAuth::ChatGpt) => (
                        None,
                        ChatGpt::status(store.root()).is_ok_and(|status| status.connected),
                    ),
                };
                Ok(store
                    .claim_available_metadata(
                        openrouter.is_some(),
                        ready && !config.model.is_empty(),
                        Some(&config),
                    )?
                    .map(|work| {
                        let key = if work.batch.is_some() || config.service == Service::OpenRouter {
                            openrouter
                        } else {
                            openai
                        };
                        (config, key, work)
                    }))
            })
            .await
        else {
            return false;
        };
        let _ = app.emit(CHANGED, ());
        let task = self.resolver.tasks.start("metadata.extract", "running");
        let work = Arc::new(work);
        let active = config;
        let config = work
            .batch
            .as_ref()
            .map_or_else(|| active.clone(), |batch| batch.configuration.clone());
        let step = self.run_step(store, &work, &config, key, task.id()).await;
        if let Some(failure) = step.failure()
            && (work.manual || !failure.network)
        {
            crate::diagnostics::report(
                app,
                "Metadata extraction",
                &failure.message,
                work.track.youtube_id.as_deref(),
            );
        }
        if let (Some(failure), Ok(mut pause)) = (step.failure(), self.pause.lock())
            && failure.pause
            && active.same_route(&config)
            && revision == self.revision.load(Ordering::Relaxed)
        {
            *pause = Some(failure.message.clone());
        }
        // Preserve a paid response or Batch ID even if the database is temporarily busy.
        let pending = Arc::new((work, config, step));
        loop {
            let pending = pending.clone();
            let completed_id = pending.0.track.youtube_id.clone();
            if let Ok(confirmed) = store
                .run(move |store| match &pending.2 {
                    Step::Finished(outcome) => {
                        store.finish_metadata(&pending.0, &pending.1, outcome)
                    }
                    Step::Waiting { id, delay, failure } => store
                        .defer_metadata_batch(
                            &pending.0,
                            id,
                            *delay,
                            failure.as_ref().map(|failure| failure.message.as_str()),
                        )
                        .map(|()| false),
                })
                .await
            {
                if confirmed {
                    let _ = app.emit("metadata-track-updated", &completed_id);
                }
                break;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        if !pending.0.manual && pending.2.failure().is_some_and(|failure| failure.network) {
            task.status("ended", Some("connection"));
        } else {
            task.result(pending.2.failure().is_none());
        }
        let _ = app.emit(CHANGED, ());
        true
    }

    async fn run_step(
        &self,
        store: &MetadataStore,
        work: &Arc<Work>,
        config: &Configuration,
        key: Option<Zeroizing<String>>,
        parent: u64,
    ) -> Step {
        let tasks = &self.resolver.tasks;
        if config.service == Service::OpenAi {
            let mut usage = Usage {
                actual_provider: Some(super::openai::label(config.open_ai_auth).into()),
                ..Usage::default()
            };
            let result = async {
                let text = self
                    .providers
                    .video_text(&self.resolver, work, Some(parent))
                    .await?;
                let _slot = tasks.other("openai.extract", Some(parent)).await;
                let key = match config.open_ai_auth {
                    OpenAiAuth::ApiKey => key.ok_or_else(|| {
                        Failure::paused("Add an OpenAI API key in Settings".into())
                    })?,
                    OpenAiAuth::ChatGpt => self.chatgpt.access(store.root()).await?,
                };
                self.openai.extract(&text, config, &key, &mut usage).await
            }
            .await;
            return Step::Finished(Outcome { usage, result });
        }
        let Some(key) = key.as_deref() else {
            return Step::failed(Failure::paused(
                "Add an OpenRouter API key in Settings".into(),
            ));
        };
        if let Some(batch) = &work.batch {
            let _slot = tasks.other("openrouter.poll_batch", Some(parent)).await;
            return match self.providers.poll_batch(&batch.id, &work.token, key).await {
                Ok(BatchPoll::Finished(outcome)) => Step::Finished(outcome),
                Ok(BatchPoll::Waiting) => Step::Waiting {
                    id: batch.id.clone(),
                    delay: BATCH_POLL_INTERVAL,
                    failure: None,
                },
                Err(mut failure) if !work.manual && failure.network => {
                    failure.message = "Waiting for connection".into();
                    Step::Waiting {
                        id: batch.id.clone(),
                        delay: Duration::from_secs(30),
                        failure: Some(failure),
                    }
                }
                Err(failure) if failure.retry || failure.pause => Step::Waiting {
                    id: batch.id.clone(),
                    delay: BATCH_POLL_INTERVAL.max(failure.retry_after.unwrap_or_default()),
                    failure: Some(failure),
                },
                Err(failure) => Step::failed(failure),
            };
        }

        let settings = {
            let _slot = tasks.other("openrouter.settings", Some(parent)).await;
            self.providers.settings(config).await
        };
        let settings = match settings {
            Ok(settings) => settings,
            Err(failure) => return Step::failed(failure),
        };
        let text = match self
            .providers
            .video_text(&self.resolver, work, Some(parent))
            .await
        {
            Ok(text) => text,
            Err(failure) => return Step::failed(failure),
        };
        if !settings.batch {
            let _slot = tasks.other("openrouter.extract", Some(parent)).await;
            let mut usage = Usage::default();
            let result = self
                .providers
                .extract_text_with_settings(&text, config, key, &mut usage, settings, work.manual)
                .await;
            return Step::Finished(Outcome { usage, result });
        }
        let active = store
            .run({
                let work = work.clone();
                let config = config.clone();
                move |store| store.begin_metadata_batch(&work, &config)
            })
            .await;
        match active {
            Ok(true) => {}
            Ok(false) => {
                return Step::failed(Failure::terminal("The metadata job has changed".into()));
            }
            Err(error) => return Step::failed(Failure::transient(error, None)),
        }
        let _slot = tasks.other("openrouter.submit_batch", Some(parent)).await;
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
