//! Resolves and prepares playback sources, serving them through a loopback proxy.
pub mod proxy;

use crate::{
    bilibili_resolver::BilibiliResolver,
    media_storage::cache::AudioCache,
    youtube_resolver::{Provider, YoutubeResolver, video_url},
};
use proxy::StreamProxy;
use serde::Serialize;
use std::{collections::HashMap, sync::Mutex};
use tokio::sync::watch;

struct Preparation {
    cancel: watch::Sender<bool>,
    url: Option<String>,
}

pub struct Playback {
    resolver: YoutubeResolver,
    cache: AudioCache,
    proxy: StreamProxy,
    preparations: Mutex<HashMap<String, Preparation>>,
}

impl Playback {
    pub fn new(resolver: YoutubeResolver, cache: AudioCache) -> Result<Self, String> {
        Ok(Self {
            resolver,
            cache,
            proxy: StreamProxy::start()?,
            preparations: Mutex::default(),
        })
    }
}

#[tauri::command]
pub async fn resolve_bilibili_stream(
    state: tauri::State<'_, Playback>,
    resolver: tauri::State<'_, BilibiliResolver>,
    video_id: String,
) -> Result<ResolvedStream, String> {
    let stream = resolver.resolve(&video_id).await?;
    Ok(ResolvedStream {
        url: state.proxy.register_bilibili(stream)?,
        provider: Some(Provider::YtDlp),
    })
}

#[tauri::command]
pub async fn resolve_stream(
    state: tauri::State<'_, Playback>,
    youtube_id: String,
    excluded_provider: Option<Provider>,
    bypass_cache: Option<bool>,
    offline_only: Option<bool>,
) -> Result<ResolvedStream, String> {
    resolve_source(
        &state,
        youtube_id,
        excluded_provider,
        bypass_cache,
        offline_only,
    )
    .await
}
async fn resolve_source(
    state: &Playback,
    youtube_id: String,
    excluded_provider: Option<Provider>,
    bypass_cache: Option<bool>,
    offline_only: Option<bool>,
) -> Result<ResolvedStream, String> {
    video_url(&youtube_id)?;
    if !bypass_cache.unwrap_or(false)
        && excluded_provider.is_none()
        && let Some(audio) = state.cache.lookup(&youtube_id, None).await
    {
        return Ok(ResolvedStream {
            url: state.proxy.register_cached(audio)?,
            provider: None,
        });
    }
    if offline_only.unwrap_or(false) {
        return Err("Audio is unavailable offline".into());
    }
    let (provider, stream) = state
        .resolver
        .resolve_with_provider(&youtube_id, excluded_provider, true)
        .await?;
    Ok(ResolvedStream {
        url: state
            .proxy
            .register_caching(stream, youtube_id, state.cache.clone())?,
        provider: Some(provider),
    })
}
impl Playback {
    fn cancel_preparation(&self, id: &str) -> Result<(), String> {
        let mut items = self.preparations.lock().map_err(|e| e.to_string())?;
        if !items.contains_key(id)
            && items.len() >= 8
            && let Some(key) = items.keys().next().cloned()
            && let Some(old) = items.remove(&key)
        {
            let _ = old.cancel.send(true);
            if let Some(url) = old.url {
                self.proxy.release(&url);
            }
        }
        let item = items.entry(id.into()).or_insert_with(|| Preparation {
            cancel: watch::channel(true).0,
            url: None,
        });
        item.cancel.send_replace(true);
        if let Some(url) = item.url.take() {
            self.proxy.release(&url);
        }
        Ok(())
    }
}
#[tauri::command]
pub async fn prepare_stream(
    state: tauri::State<'_, Playback>,
    preparation_id: String,
    youtube_id: String,
) -> Result<ResolvedStream, String> {
    prepare_source(&state, preparation_id, youtube_id).await
}
async fn prepare_source(
    state: &Playback,
    preparation_id: String,
    youtube_id: String,
) -> Result<ResolvedStream, String> {
    video_url(&youtube_id)?;
    if preparation_id.is_empty() || preparation_id.len() > 100 {
        return Err("Invalid playback preparation ID".into());
    }
    let (cancel, mut receiver) = watch::channel(false);
    {
        let mut items = state.preparations.lock().map_err(|e| e.to_string())?;
        if items.contains_key(&preparation_id) {
            return Err("Playback preparation was cancelled or already exists".into());
        }
        // There is only one next source; cancel older speculative requests immediately.
        for (_, item) in items.drain() {
            let _ = item.cancel.send(true);
            if let Some(url) = item.url {
                state.proxy.release(&url);
            }
        }
        items.insert(preparation_id.clone(), Preparation { cancel, url: None });
    }
    let result = tokio::select! {
        _ = receiver.changed() => Err("Playback preparation was cancelled".into()),
        result = async {
            let resolved = resolve_source(state, youtube_id, None, None, None).await?;
            {
                let mut items = state.preparations.lock().map_err(|e| e.to_string())?;
                let Some(item) = items.get_mut(&preparation_id) else { state.proxy.release(&resolved.url); return Err("Playback preparation was cancelled".into()); };
                if *item.cancel.borrow() { state.proxy.release(&resolved.url); return Err("Playback preparation was cancelled".into()); }
                item.url = Some(resolved.url.clone());
            }
            // A failed speculative buffer must never prevent ordinary playback from trying this URL.
            let _ = state.proxy.prepare(&resolved.url).await;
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
    state
        .preparations
        .lock()
        .map_err(|e| e.to_string())?
        .remove(&preparation_id);
    Ok(())
}
#[derive(Serialize)]
pub struct ResolvedStream {
    url: String,
    provider: Option<Provider>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalogue::Catalogue, youtube_resolver::Tools};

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
        let error = prepare_source(&state, "early".into(), "abcdefghijk".into())
            .await
            .err()
            .unwrap();
        assert!(error.contains("cancelled"));
        assert!(
            resolve_source(&state, "abcdefghijk".into(), None, None, Some(true))
                .await
                .err()
                .unwrap()
                .contains("unavailable offline")
        );
        let mut writer = cache.begin("abcdefghijk", "audio/mp4", 4).await.unwrap();
        writer.write(b"data").await.unwrap();
        writer.finish().await.unwrap();
        let prepared = prepare_source(&state, "cached".into(), "abcdefghijk".into())
            .await
            .unwrap();
        assert!(prepared.provider.is_none());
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
        for index in 0..100 {
            state
                .cancel_preparation(&format!("cancelled-{index}"))
                .unwrap();
        }
        assert!(state.preparations.lock().unwrap().len() <= 8);
    }
}
