use super::{
    CHANGED, Configuration, Failure, MetadataStore, Outcome, Result, Usage, Work, credentials,
    credentials::ProviderKey,
    err,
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
        tauri::async_runtime::spawn(
            async move { seeder.seed_existing(seed_app, seed_store).await },
        );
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
        loop {
            self.process_one(&app, &store).await;
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(2)) => {},
                _ = self.wake.notified() => {},
            }
        }
    }

    async fn process_one(&self, app: &AppHandle, store: &MetadataStore) {
        if self.pause.lock().is_ok_and(|pause| pause.is_some()) {
            return;
        }
        let revision = self.revision.load(Ordering::Relaxed);
        let Ok(Some((config, openrouter, work))) = store
            .run(|store| {
                if !store.has_due_metadata()? {
                    return Ok(None);
                }
                let Some(openrouter) = credentials::get(store.root(), ProviderKey::OpenRouter)?
                else {
                    return Ok(None);
                };
                let config = store.metadata_configuration()?;
                Ok(store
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
        let step = self.run_step(store, &work, &config, &openrouter).await;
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
            if store
                .run(move |store| match &pending.2 {
                    Step::Finished(outcome) => {
                        store.finish_metadata(&pending.0, &pending.1, outcome)
                    }
                    Step::Waiting { id, delay, failure } => store.defer_metadata_batch(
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
        store: &MetadataStore,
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
        let text = match self.providers.video_text(&self.resolver, work).await {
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
