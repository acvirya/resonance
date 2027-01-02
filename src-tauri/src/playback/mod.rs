//! Resolves and prepares playback sources, serving them through a loopback proxy.
pub mod proxy;

use crate::{
    media_storage::cache::AudioCache,
    tasks::{Job, Tasks},
    youtube_resolver::{Operation, Provider, YoutubeResolver, video_url},
};
use proxy::StreamProxy;
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Mutex};
use tokio::sync::watch;

struct Preparation {
    id: String,
    cancel: watch::Sender<bool>,
    url: Option<String>,
}

#[derive(Default)]
struct Preparations {
    active: Option<Preparation>,
    // Cancel IPC can arrive before prepare IPC. Bound the history independently of active audio.
    cancelled: VecDeque<String>,
}

impl Preparations {
    fn cancel_active(&mut self, proxy: &StreamProxy) {
        if let Some(item) = self.active.take() {
            item.cancel.send_replace(true);
            if let Some(url) = item.url {
                proxy.release(&url);
            }
        }
    }
}

pub struct Playback {
    resolver: YoutubeResolver,
    cache: AudioCache,
    proxy: StreamProxy,
    preparations: Mutex<Preparations>,
    task: Mutex<PlaybackTask>,
}

#[derive(Default)]
struct PlaybackTask {
    active: Option<(String, Job)>,
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackStatus {
    Loading,
    Playing,
    Buffering,
    Ended,
    Failed,
    Stopped,
}

impl PlaybackTask {
    fn update(&mut self, tasks: &Tasks, session: String, status: PlaybackStatus) {
        use PlaybackStatus::*;
        if self.active.as_ref().is_some_and(|(id, _)| id != &session) {
            self.active = None;
        }
        let (state, reason) = match status {
            Loading => ("loading", None),
            Playing => ("running", None),
            Buffering => ("waiting", Some("buffering")),
            Ended | Failed | Stopped => {
                if let Some((_, job)) = self.active.take() {
                    if !matches!(status, Stopped) {
                        job.result(matches!(status, Ended));
                    }
                }
                return;
            }
        };
        if let Some((_, job)) = &self.active {
            job.status(state, reason);
        } else {
            let job = tasks.start("playback", state);
            if reason.is_some() {
                job.status(state, reason);
            }
            self.active = Some((session, job));
        }
    }
}

#[tauri::command]
pub fn update_playback_task(
    state: tauri::State<'_, Playback>,
    session: String,
    status: PlaybackStatus,
) -> Result<(), String> {
    state
        .task
        .lock()
        .map_err(|e| e.to_string())?
        .update(&state.resolver.tasks, session, status);
    Ok(())
}

impl Playback {
    pub fn new(resolver: YoutubeResolver, cache: AudioCache) -> Result<Self, String> {
        Ok(Self {
            proxy: StreamProxy::with_resolver(resolver.clone())?,
            resolver,
            cache,

            preparations: Mutex::default(),
            task: Mutex::default(),
        })
    }
}

#[tauri::command]
pub fn reserve_youtube_stream(state: tauri::State<'_, Playback>, revision: u64, seconds: u64) {
    state.resolver.scheduler.set_reservation(revision, seconds);
}

#[tauri::command]
pub async fn resolve_stream(
    state: tauri::State<'_, Playback>,
    youtube_id: String,
    excluded_provider: Option<Provider>,
    bypass_cache: Option<bool>,
    offline_only: Option<bool>,
    automatic: Option<bool>,
) -> Result<ResolvedStream, String> {
    resolve_source(
        &state,
        youtube_id,
        excluded_provider,
        bypass_cache,
        offline_only,
        automatic,
    )
    .await
}
#[tauri::command]
pub async fn confirm_stream_provider(
    state: tauri::State<'_, Playback>,
    provider: Provider,
    prepared: bool,
) -> Result<(), String> {
    let operation = if prepared {
        Operation::Prebuffer
    } else {
        Operation::Playback
    };
    state.resolver.confirm(operation, provider).await;
    Ok(())
}

async fn cached_source(state: &Playback, id: &str) -> Result<Option<ResolvedStream>, String> {
    let Some(audio) = state.cache.lookup(id, None).await else {
        return Ok(None);
    };
    Ok(Some(ResolvedStream {
        url: state.proxy.register_cached(audio)?,
        provider: None,
        full: false,
    }))
}

async fn resolve_source(
    state: &Playback,
    youtube_id: String,
    excluded_provider: Option<Provider>,
    bypass_cache: Option<bool>,
    offline_only: Option<bool>,
    automatic: Option<bool>,
) -> Result<ResolvedStream, String> {
    video_url(&youtube_id)?;
    if !bypass_cache.unwrap_or(false)
        && let Some(cached) = cached_source(state, &youtube_id).await?
    {
        return Ok(cached);
    }
    if offline_only.unwrap_or(false) {
        return Err("Audio is unavailable offline".into());
    }
    let automatic = automatic.unwrap_or(false);
    use crate::youtube_resolver::scheduler::Priority;
    let priority = if automatic {
        Priority::Playback
    } else {
        Priority::Direct
    };
    let _permit = state.resolver.youtube("youtube.playback", priority).await;
    let (provider, stream) = state
        .resolver
        .resolve_with_provider(&youtube_id, excluded_provider, true)
        .await?;
    Ok(ResolvedStream {
        url: state
            .proxy
            .register_caching(stream, youtube_id, state.cache.clone(), automatic)?,
        provider: Some(provider),
        full: false,
    })
}
impl Playback {
    fn cancel_preparation(&self, id: &str) -> Result<(), String> {
        let mut items = self.preparations.lock().map_err(|e| e.to_string())?;
        if items.active.as_ref().is_some_and(|item| item.id == id) {
            items.cancel_active(&self.proxy);
        }
        if !items.cancelled.iter().any(|cancelled| cancelled == id) {
            if items.cancelled.len() == 8 {
                items.cancelled.pop_front();
            }
            items.cancelled.push_back(id.into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum BufferSize {
    Range {
        #[serde(rename = "minKiB")]
        min_kib: usize,
        #[serde(rename = "maxKiB")]
        max_kib: usize,
    },
    Full,
}

impl Default for BufferSize {
    fn default() -> Self {
        Self::Range {
            min_kib: 256,
            max_kib: 1024,
        }
    }
}

impl BufferSize {
    fn validate(self) -> Result<(), String> {
        if let Self::Range { min_kib, max_kib } = self
            && (min_kib < 64 || max_kib < min_kib || max_kib > 4096)
        {
            return Err("Expected 64 <= minimum <= maximum <= 4096 KiB".into());
        }
        Ok(())
    }
}

#[tauri::command]
pub async fn prepare_stream(
    state: tauri::State<'_, Playback>,
    preparation_id: String,
    youtube_id: String,
    buffer_size: Option<BufferSize>,
) -> Result<ResolvedStream, String> {
    prepare_source(
        &state,
        preparation_id,
        youtube_id,
        buffer_size.unwrap_or_default(),
    )
    .await
}
async fn prepare_source(
    state: &Playback,
    preparation_id: String,
    youtube_id: String,
    size: BufferSize,
) -> Result<ResolvedStream, String> {
    size.validate()?;
    video_url(&youtube_id)?;
    if preparation_id.is_empty() || preparation_id.len() > 100 {
        return Err("Invalid playback preparation ID".into());
    }
    let (cancel, mut receiver) = watch::channel(false);
    {
        let mut items = state.preparations.lock().map_err(|e| e.to_string())?;
        if items.cancelled.contains(&preparation_id)
            || items
                .active
                .as_ref()
                .is_some_and(|item| item.id == preparation_id)
        {
            return Err("Playback preparation was cancelled or already exists".into());
        }
        // There is only one next source; cancel older speculative requests immediately.
        items.cancel_active(&state.proxy);
        items.active = Some(Preparation {
            id: preparation_id.clone(),
            cancel,
            url: None,
        });
    }
    let preload = receiver.clone();
    let result = tokio::select! {
        _ = receiver.changed() => Err("Playback preparation was cancelled".into()),
        result = async {
            // Resolution and the prefix fetch form one scheduled operation.
            let (mut resolved, _permit) = if let Some(cached) = cached_source(state, &youtube_id).await? {
                (cached, None)
            } else {
                let permit = state.resolver.youtube(
                    "youtube.prebuffer",
                    crate::youtube_resolver::scheduler::Priority::Prebuffer,
                ).await;
                let (provider, stream, _) = state.resolver
                    .resolve_background(&youtube_id, Operation::Prebuffer, None).await?;
                let url = state.proxy.register_caching(stream, youtube_id, state.cache.clone(), true)?;
                (ResolvedStream { url, provider: Some(provider), full: false }, Some(permit))
            };
            {
                let mut items = state.preparations.lock().map_err(|e| e.to_string())?;
                let Some(item) = items.active.as_mut().filter(|item| item.id == preparation_id) else { state.proxy.release(&resolved.url); return Err("Playback preparation was cancelled".into()); };
                item.url = Some(resolved.url.clone());
            }
            // A failed speculative buffer must never prevent ordinary playback from trying this URL.
            let result = state.proxy.prepare(&resolved.url, preload, size).await;
            if matches!(size, BufferSize::Full) {
                result?;
                resolved.full = true;
            }
            Ok(resolved)
        } => result,
    };
    if result.is_err() {
        let _ = state.cancel_preparation(&preparation_id);
    }
    result
}
#[tauri::command]
pub fn cancel_prepared_stream(
    state: tauri::State<'_, Playback>,
    preparation_id: String,
) -> Result<(), String> {
    if preparation_id.is_empty() || preparation_id.len() > 100 {
        return Err("Invalid playback preparation ID".into());
    }
    state.cancel_preparation(&preparation_id)
}
#[tauri::command]
pub fn consume_prepared_stream(
    state: tauri::State<'_, Playback>,
    preparation_id: String,
) -> Result<(), String> {
    let mut items = state.preparations.lock().map_err(|e| e.to_string())?;
    if items
        .active
        .as_ref()
        .is_some_and(|item| item.id == preparation_id)
    {
        items.active.take();
    }
    Ok(())
}
#[derive(Serialize)]
pub struct ResolvedStream {
    url: String,
    provider: Option<Provider>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    full: bool,
}

#[tauri::command]
pub fn release_full_stream(state: tauri::State<'_, Playback>, url: String) {
    state.proxy.release_full(&url);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalogue::Catalogue, youtube_resolver::Tools};

    #[test]
    fn accepts_camel_case_buffer_sizes_and_rejects_invalid_limits() {
        for (min, max, valid) in [
            (64, 64, true),
            (128, 512, true),
            (0, 256, false),
            (512, 256, false),
            (256, 4097, false),
        ] {
            let size: BufferSize = serde_json::from_value(serde_json::json!({
                "mode": "range", "minKiB": min, "maxKiB": max
            }))
            .unwrap();
            assert_eq!(size.validate().is_ok(), valid);
        }
    }

    #[test]
    fn playback_tracks_one_session_across_buffering_and_releases_it_on_end() {
        use PlaybackStatus::*;
        let tasks = Tasks::default();
        let mut task = PlaybackTask::default();
        task.update(&tasks, "a".into(), Loading);
        let id = task.active.as_ref().unwrap().1.id();
        for state in [Playing, Buffering, Playing, Playing] {
            task.update(&tasks, "a".into(), state);
            assert_eq!(task.active.as_ref().unwrap().1.id(), id);
        }
        task.update(&tasks, "a".into(), Ended);
        assert!(task.active.is_none());
        task.update(&tasks, "b".into(), Playing);
        assert_ne!(task.active.as_ref().unwrap().1.id(), id);
        task.update(&tasks, "b".into(), Failed);
        assert!(task.active.is_none());
        task.update(&tasks, "b".into(), Playing);
        task.update(&tasks, "b".into(), Stopped);
        assert!(task.active.is_none());
    }

    #[tokio::test]
    async fn cancellation_before_registration_is_retained_and_cached_preparation_needs_no_extractor()
     {
        let dir = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(dir.path()).unwrap();
        let cache = catalogue.audio_cache();
        let state = Playback::new(
            YoutubeResolver::new(Tools::external(
                "missing-tool".into(),
                "missing-ffmpeg".into(),
            )),
            cache.clone(),
        )
        .unwrap();
        state.cancel_preparation("early").unwrap();
        let error = prepare_source(
            &state,
            "early".into(),
            "abcdefghijk".into(),
            BufferSize::default(),
        )
        .await
        .err()
        .unwrap();
        assert!(error.contains("cancelled"));
        assert!(
            resolve_source(&state, "abcdefghijk".into(), None, None, Some(true), None)
                .await
                .err()
                .unwrap()
                .contains("unavailable offline")
        );
        let mut writer = cache.begin("abcdefghijk", "audio/mp4", 4).await.unwrap();
        writer.write(b"data").await.unwrap();
        writer.finish().await.unwrap();
        let prepared = prepare_source(
            &state,
            "cached".into(),
            "abcdefghijk".into(),
            BufferSize::Full,
        )
        .await
        .unwrap();
        assert!(prepared.provider.is_none());
        // A delayed prepare from before this track must neither start nor evict this track.
        assert!(
            prepare_source(
                &state,
                "early".into(),
                "abcdefghijk".into(),
                BufferSize::default()
            )
            .await
            .is_err()
        );
        for index in 0..100 {
            state.cancel_preparation(&format!("stale-{index}")).unwrap();
        }
        let client = reqwest::Client::new();
        assert_eq!(
            client
                .get(&prepared.url)
                .send()
                .await
                .unwrap()
                .bytes()
                .await
                .unwrap()
                .as_ref(),
            b"data"
        );
        state.cancel_preparation("cached").unwrap();
        assert_eq!(
            client.get(&prepared.url).send().await.unwrap().status(),
            reqwest::StatusCode::NOT_FOUND
        );
        assert!(state.preparations.lock().unwrap().cancelled.len() <= 8);
    }
}
