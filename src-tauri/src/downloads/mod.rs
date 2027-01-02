//! Native execution of download jobs scheduled by the WebView.
mod transfer;

use crate::{
    catalogue::{AutomaticDownloadScope, Catalogue},
    media_storage::Publication,
    models::Track,
    youtube_resolver::{Operation, Provider, YoutubeResolver, video_url},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tauri::Emitter;
use tokio::sync::{Mutex as AsyncMutex, Semaphore, watch};

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub job_id: String,
    pub percent: Option<f64>,
    pub stage: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
}

struct ActiveTransfer {
    youtube_id: String,
    cancel: watch::Sender<bool>,
}

#[derive(Default)]
struct ActiveTransfers(Mutex<HashMap<String, ActiveTransfer>>);

impl ActiveTransfers {
    fn start(
        &self,
        job_id: String,
        youtube_id: String,
    ) -> Result<(TransferRegistration<'_>, watch::Receiver<bool>), String> {
        let (cancel, receiver) = watch::channel(false);
        let mut jobs = self.0.lock().map_err(|e| e.to_string())?;
        match jobs.entry(job_id.clone()) {
            std::collections::hash_map::Entry::Occupied(_) => {
                return Err("This download job ID is already in use".into());
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(ActiveTransfer { youtube_id, cancel });
            }
        }
        Ok((TransferRegistration { jobs: self, job_id }, receiver))
    }

    fn cancel_job(&self, job_id: &str) -> Result<(), String> {
        let jobs = self.0.lock().map_err(|e| e.to_string())?;
        let job = jobs
            .get(job_id)
            .ok_or("The download job is missing or has already finished")?;
        job.cancel.send(true).map_err(|e| e.to_string())
    }
}

struct TransferRegistration<'a> {
    jobs: &'a ActiveTransfers,
    job_id: String,
}

impl Drop for TransferRegistration<'_> {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.jobs.0.lock()
            && let Some(job) = jobs.remove(&self.job_id)
        {
            job.cancel.send_replace(true);
        }
    }
}

pub struct Downloads {
    resolver: YoutubeResolver,
    catalogue: Catalogue,
    jobs: ActiveTransfers,
    sources: AsyncMutex<HashMap<String, Weak<AsyncMutex<()>>>>,
    slots: Semaphore,
}

impl Downloads {
    pub fn new(resolver: YoutubeResolver, catalogue: Catalogue) -> Self {
        Self {
            resolver,
            catalogue,
            jobs: ActiveTransfers::default(),
            sources: AsyncMutex::default(),
            slots: Semaphore::new(1),
        }
    }

    pub(crate) fn cancel_sources<'a>(
        &self,
        youtube_ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), String> {
        let ids: std::collections::HashSet<_> = youtube_ids.into_iter().collect();
        let jobs = self.jobs.0.lock().map_err(|e| e.to_string())?;
        for job in jobs.values() {
            if ids.contains(job.youtube_id.as_str()) {
                let _ = job.cancel.send(true);
            }
        }
        Ok(())
    }

    async fn source_lock(&self, youtube_id: &str) -> Arc<AsyncMutex<()>> {
        let mut sources = self.sources.lock().await;
        sources.retain(|_, lock| lock.strong_count() > 0);
        if let Some(lock) = sources.get(youtube_id).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(AsyncMutex::new(()));
        sources.insert(youtube_id.to_owned(), Arc::downgrade(&lock));
        lock
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    pub(crate) async fn analysis_audio(
        &self,
        id: &str,
        parent: Option<u64>,
    ) -> Result<Option<tempfile::NamedTempFile>, String> {
        video_url(id)?;
        let source = self.source_lock(id).await;
        let _source = source.lock().await;
        if self.analysis_ready(id).await? {
            return Ok(None);
        }
        let _slot = self
            .slots
            .acquire()
            .await
            .map_err(|error| error.to_string())?;
        // A download may have published the asset while we waited.
        if self.analysis_ready(id).await? {
            return Ok(None);
        }
        let storage = self.catalogue.storage();
        let audio = transfer::obtain_analysis_audio(storage, &self.resolver, id, parent).await?;
        Ok(audio.staging)
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    async fn analysis_ready(&self, id: &str) -> Result<bool, String> {
        let id_owned = id.to_owned();
        let allowed = self
            .catalogue
            .run(move |cat| {
                let track = cat.get(&id_owned)?;
                Ok(track.is_some_and(|track| track.in_library))
            })
            .await?;
        if !allowed {
            return Err("This track is no longer in Collections".into());
        }
        let storage = self.catalogue.storage();
        let id_owned = id.to_owned();
        Ok(storage
            .run(move |media| media.available_asset(&id_owned))
            .await?
            .is_some())
    }

    async fn transfer(
        &self,
        job_id: String,
        youtube_id: String,
        metadata_snapshot: Track,
        options: TransferOptions,
        progress: impl Fn(DownloadProgress),
    ) -> Result<Track, String> {
        let TransferOptions {
            undo_group_id,
            automatic_scope,
            excluded_provider,
        } = options;
        video_url(&youtube_id)?;
        if job_id.is_empty()
            || job_id.len() > 100
            || metadata_snapshot.youtube_id.as_deref() != Some(&youtube_id)
        {
            return Err("Invalid download request".into());
        }
        let (_registration, mut receiver) = self.jobs.start(job_id.clone(), youtube_id.clone())?;
        let task = self.resolver.tasks.start("downloads.transfer", "queued");
        let result = async {
            let progress = |stage: &str, percent: Option<f64>, provider: Option<Provider>| {
                if let Some(percent) = percent {
                    task.progress(percent);
                }
                progress(DownloadProgress {
                    job_id: job_id.clone(),
                    stage: stage.to_owned(),
                    percent,
                    provider,
                });
            };
            progress("queued", None, None);

            let publication = if automatic_scope.is_some() {
                Publication::Automatic
            } else {
                Publication::grouped(undo_group_id)?
            };
            let snapshot = metadata_snapshot.clone();
            let source = youtube_id.clone();
            let preparation_cancel = receiver.clone();
            let (generation, publication) = self
                .catalogue
                .run(move |db| {
                    let generation = match automatic_scope {
                        Some(scope) => db.prepare_automatic_download(&source, scope),
                        None => db.prepare_download(snapshot, &publication, &preparation_cancel),
                    }?;
                    Ok((generation, publication))
                })
                .await?;
            let source_lock = self.source_lock(&youtube_id).await;
            let _source = tokio::select! {
                guard = source_lock.lock() => guard,
                _ = receiver.changed() => return Err("Download cancelled".into()),
            };
            task.status("waiting", Some("download_slot"));
            let _slot = tokio::select! {
                slot = self.slots.acquire() => slot.map_err(|e| e.to_string())?,
                _ = receiver.changed() => return Err("Download cancelled".into()),
            };
            if *receiver.borrow() {
                return Err("Download cancelled".into());
            }
            task.status("running", None);
            progress("resolving", None, None);

            let storage = self.catalogue.storage();
            let id = youtube_id.clone();
            let existing = storage.run(move |media| media.available_asset(&id)).await?;
            if automatic_scope.is_some() && existing.as_ref().is_some_and(|(asset, _)| asset.pinned)
            {
                return self
                    .catalogue
                    .run(move |db| db.get(&youtube_id)?.ok_or("Track not found".into()))
                    .await;
            }
            if automatic_scope.is_some() && existing.is_none() {
                storage.run(|media| media.ensure_space(0)).await?;
            }
            let cover_url = metadata_snapshot
                .cover_url
                .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{youtube_id}/hqdefault.jpg"));
            let transfer = transfer::obtain_audio(
                task.id(),
                storage,
                &self.resolver,
                transfer::AudioSource {
                    youtube_id: &youtube_id,
                    cover_url: &cover_url,
                    excluded: excluded_provider,
                },
                existing,
                |percent, provider| progress("downloading", percent, Some(provider)),
            );
            let (audio, cover) = tokio::select! {
                result = tokio::time::timeout(Duration::from_secs(3600), transfer) =>
                    result.map_err(|_| "The download timed out")??,
                _ = receiver.changed() => return Err("Download cancelled".into()),
            };
            if *receiver.borrow() {
                return Err("Download cancelled".into());
            }
            progress("saving", Some(99.), None);
            let provider = audio.provider;

            let id = youtube_id.clone();
            storage
                .run(move |media| {
                    let transfer::Audio {
                        staging: _staging,
                        path,
                        extension,
                        mime,
                        ..
                    } = audio;
                    media.publish_with(
                        &id,
                        &path,
                        &extension,
                        &mime,
                        true,
                        generation,
                        cover.as_deref(),
                        &publication,
                    )?;
                    Ok(())
                })
                .await?;
            if let Some(provider) = provider {
                self.resolver.confirm(Operation::Download, provider).await;
            }
            self.catalogue
                .run(move |db| db.get(&youtube_id)?.ok_or("Track not found".into()))
                .await
        }
        .await;
        task.result(result.is_ok());
        result
    }
}

#[derive(Default)]
struct TransferOptions {
    undo_group_id: Option<String>,
    automatic_scope: Option<AutomaticDownloadScope>,
    excluded_provider: Option<Provider>,
}

// Preserve the existing flat IPC arguments for installed clients.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn download_track<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, Downloads>,
    job_id: String,
    youtube_id: String,
    metadata_snapshot: Track,
    undo_group_id: Option<String>,
    automatic_scope: Option<AutomaticDownloadScope>,
    excluded_provider: Option<Provider>,
) -> Result<Track, String> {
    state
        .transfer(
            job_id,
            youtube_id,
            metadata_snapshot,
            TransferOptions {
                undo_group_id,
                automatic_scope,
                excluded_provider,
            },
            |event| {
                let _ = app.emit("download-progress", event);
            },
        )
        .await
}

/// Downloads preserve the extracted source bytes; cache promotion needs no extractor.
pub async fn download_managed(
    state: &Downloads,
    job_id: String,
    youtube_id: String,
    metadata_snapshot: Track,
    progress: impl Fn(DownloadProgress),
) -> Result<Track, String> {
    state
        .transfer(
            job_id,
            youtube_id,
            metadata_snapshot,
            TransferOptions::default(),
            progress,
        )
        .await
}

#[tauri::command]
pub fn cancel_download(state: tauri::State<'_, Downloads>, job_id: String) -> Result<(), String> {
    state.jobs.cancel_job(&job_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::youtube_resolver::Tools;

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    #[tokio::test]
    async fn analysis_checks_membership_without_waiting_for_a_transfer() {
        let profile = tempfile::tempdir().unwrap();
        let downloads = Downloads::new(
            YoutubeResolver::new(Tools::default()),
            Catalogue::new(profile.path()).unwrap(),
        );
        let _occupied = downloads.slots.acquire().await.unwrap();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            downloads.analysis_audio("abcdefghijk", None),
        )
        .await
        .unwrap();
        assert_eq!(
            result.unwrap_err(),
            "This track is no longer in Collections"
        );
    }

    #[test]
    fn cancellation_targets_job_or_source_and_dropped_jobs_can_be_retried() {
        let profile = tempfile::tempdir().unwrap();
        let downloads = Downloads::new(
            YoutubeResolver::new(Tools::default()),
            Catalogue::new(profile.path()).unwrap(),
        );
        let (first, first_cancel) = downloads
            .jobs
            .start("1".into(), "abcdefghijk".into())
            .unwrap();
        let (_second, second_cancel) = downloads
            .jobs
            .start("2".into(), "abcdefghijk".into())
            .unwrap();
        let (_other, other_cancel) = downloads
            .jobs
            .start("3".into(), "12345678901".into())
            .unwrap();
        assert!(
            downloads
                .jobs
                .start("1".into(), "12345678901".into())
                .is_err()
        );

        downloads.jobs.cancel_job("1").unwrap();
        assert!(*first_cancel.borrow());
        assert!(!*second_cancel.borrow());
        downloads.cancel_sources(["abcdefghijk"]).unwrap();
        assert!(*second_cancel.borrow());
        assert!(!*other_cancel.borrow());

        drop(first);
        let (_retry, retry_cancel) = downloads
            .jobs
            .start("1".into(), "abcdefghijk".into())
            .unwrap();
        assert!(!*retry_cancel.borrow());
    }
}
