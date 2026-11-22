//! Application commands coordinating the YouTube resolver, catalogue, and audio assets.

use crate::{
    models::Track,
    youtube_resolver::{
        Provider, ToolStatus, YoutubeResolver,
        artists::{Artist, ArtistSource, ArtistTracks},
        stream_redirect_policy, video_url,
    },
};
use serde::Serialize;
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tauri::Emitter;
use tokio::sync::{Semaphore, watch};

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub job_id: String,
    pub percent: Option<f64>,
    pub stage: String,
}

struct Preparation {
    cancel: watch::Sender<bool>,
    url: Option<String>,
}

pub struct OnlineState {
    resolver: YoutubeResolver,
    pub proxy: crate::stream_proxy::StreamProxy,
    pub cache: Option<crate::audio_cache::AudioCache>,
    jobs: Mutex<HashMap<String, (String, watch::Sender<bool>)>>,
    source_locks: tokio::sync::Mutex<HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>,
    slots: Semaphore,
    preparations: Mutex<HashMap<String, Preparation>>,
}
impl OnlineState {
    pub fn new(resolver: YoutubeResolver) -> Result<Self, String> {
        Ok(Self {
            resolver,
            proxy: crate::stream_proxy::StreamProxy::start()?,
            cache: None,
            jobs: Mutex::new(HashMap::new()),
            source_locks: tokio::sync::Mutex::new(HashMap::new()),
            slots: Semaphore::new(2),
            preparations: Mutex::new(HashMap::new()),
        })
    }
    pub fn library(&self) -> Result<&crate::library::Library, String> {
        self.cache
            .as_ref()
            .map(|cache| &cache.library)
            .ok_or("The library is unavailable".into())
    }
    pub fn cancel_source(&self, id: &str) -> Result<(), String> {
        for (source, sender) in self.jobs.lock().map_err(|e| e.to_string())?.values() {
            if source == id {
                let _ = sender.send(true);
            }
        }
        Ok(())
    }
    pub fn with_cache(
        resolver: YoutubeResolver,
        cache: crate::audio_cache::AudioCache,
    ) -> Result<Self, String> {
        let mut state = Self::new(resolver)?;
        state.cache = Some(cache);
        Ok(state)
    }
}

#[tauri::command]
pub async fn search_online(
    state: tauri::State<'_, OnlineState>,
    query: String,
) -> Result<Vec<Track>, String> {
    state
        .with_saved_tracks(state.resolver.search_all(&query).await?)
        .await
}

#[tauri::command]
pub async fn search_online_artists(
    resolver: tauri::State<'_, YoutubeResolver>,
    query: String,
) -> Result<Vec<Artist>, String> {
    resolver.search_artists(&query).await
}

#[tauri::command]
pub async fn online_artist_tracks(
    state: tauri::State<'_, OnlineState>,
    channel_id: String,
    offset: usize,
    source: Option<ArtistSource>,
) -> Result<ArtistTracks, String> {
    let mut page = state
        .resolver
        .artist_tracks(&channel_id, offset, source.unwrap_or_default())
        .await?;
    page.tracks = state.with_saved_tracks(page.tracks).await?;
    Ok(page)
}

impl OnlineState {
    async fn with_saved_tracks(&self, tracks: Vec<Track>) -> Result<Vec<Track>, String> {
        match self.library() {
            Ok(library) => {
                library
                    .run(move |db| {
                        let saved = db.lookup(
                            tracks
                                .iter()
                                .map(|track| track.youtube_id.as_deref().unwrap_or("")),
                        )?;
                        Ok(tracks
                            .into_iter()
                            .zip(saved)
                            .map(|(track, saved)| saved.unwrap_or(track))
                            .collect())
                    })
                    .await
            }
            Err(_) => Ok(tracks),
        }
    }
}
#[tauri::command]
pub async fn resolve_stream(
    state: tauri::State<'_, OnlineState>,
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
    state: &OnlineState,
    youtube_id: String,
    excluded_provider: Option<Provider>,
    bypass_cache: Option<bool>,
    offline_only: Option<bool>,
) -> Result<ResolvedStream, String> {
    video_url(&youtube_id)?;
    if !bypass_cache.unwrap_or(false)
        && excluded_provider.is_none()
        && let Some(cache) = &state.cache
        && let Some(audio) = cache.lookup(&youtube_id, None).await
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
        url: if let Some(cache) = &state.cache {
            state
                .proxy
                .register_caching(stream, youtube_id, cache.clone())?
        } else {
            state.proxy.register(stream)?
        },
        provider: Some(provider),
    })
}
impl OnlineState {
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
    state: tauri::State<'_, OnlineState>,
    preparation_id: String,
    youtube_id: String,
) -> Result<ResolvedStream, String> {
    prepare_source(&state, preparation_id, youtube_id).await
}
async fn prepare_source(
    state: &OnlineState,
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
    state: tauri::State<'_, OnlineState>,
    preparation_id: String,
) -> Result<(), String> {
    if preparation_id.is_empty() || preparation_id.len() > 100 {
        return Err("Invalid playback preparation ID".into());
    }
    state.cancel_preparation(&preparation_id)
}
#[tauri::command]
pub fn consume_prepared_stream(
    state: tauri::State<'_, OnlineState>,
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

#[tauri::command]
pub async fn configure_audio_cache(
    state: tauri::State<'_, OnlineState>,
    options: crate::audio_cache::CacheOptions,
) -> Result<crate::audio_cache::CacheStatus, String> {
    state
        .cache
        .as_ref()
        .ok_or("The audio cache is unavailable")?
        .configure(options)
        .await
}
#[tauri::command]
pub async fn clear_audio_cache(
    state: tauri::State<'_, OnlineState>,
) -> Result<crate::audio_cache::CacheStatus, String> {
    state
        .cache
        .as_ref()
        .ok_or("The audio cache is unavailable")?
        .clear()
        .await
}

#[tauri::command]
pub async fn audio_cache_status(
    state: tauri::State<'_, OnlineState>,
) -> Result<crate::audio_cache::CacheStatus, String> {
    Ok(state
        .cache
        .as_ref()
        .ok_or("The audio cache is unavailable")?
        .status()
        .await)
}

#[tauri::command]
pub async fn online_metadata(
    state: tauri::State<'_, OnlineState>,
    youtube_id: String,
) -> Result<Track, String> {
    state.track_metadata(youtube_id).await
}

impl OnlineState {
    async fn track_metadata(&self, youtube_id: String) -> Result<Track, String> {
        let Ok(library) = self.library() else {
            return self.resolver.music_metadata(&youtube_id).await;
        };
        let id = youtube_id.clone();
        if let Some(track) = library.run(move |db| db.get(&id)).await?
            && (track.music_metadata_resolved || track.has_extracted_metadata())
        {
            return Ok(track);
        }
        let mut track = self.resolver.music_metadata(&youtube_id).await?;
        track.music_metadata_resolved = true;
        library.run(move |db| db.remember(track, "remember")).await
    }
}
#[tauri::command]
pub async fn online_status(
    resolver: tauri::State<'_, YoutubeResolver>,
) -> Result<ToolStatus, String> {
    Ok(resolver.diagnostics().await)
}

#[tauri::command]
pub async fn diagnostics_export(
    app: tauri::AppHandle,
    resolver: tauri::State<'_, YoutubeResolver>,
    library: tauri::State<'_, crate::library::Library>,
    path: String,
) -> Result<(), String> {
    let tools = serde_json::to_value(resolver.diagnostics().await).map_err(|e| e.to_string())?;
    let versions = ["ytDlp", "newpipe", "ffmpeg"].map(|name| {
        let status = &tools[name];
        (name.to_owned(), match status["Ok"].as_str() {
            Some(version) => serde_json::json!({"version":version.chars().take(256).collect::<String>()}),
            None => serde_json::json!({"error":crate::diagnostics::category(status["Err"].as_str().unwrap_or("unknown"))}),
        })
    }).into_iter().collect::<serde_json::Map<String, serde_json::Value>>();
    let report = serde_json::json!({"format":"resonance-diagnostics","version":1,"appVersion":app.package_info().version.to_string(),
        "os":std::env::consts::OS,"arch":std::env::consts::ARCH,"created":crate::library::now(),
        "tools":versions,"bundledTools":serde_json::from_str::<serde_json::Value>(include_str!("../../tools/online/artifacts.lock.json")).map_err(|e|e.to_string())?["versions"],
        "operations":crate::diagnostics::events(),"limit":256});
    library
        .run(move |library| {
            let path = std::path::Path::new(&path);
            let parent = path
                .parent()
                .filter(|p| p.is_dir())
                .ok_or("The diagnostics folder is unavailable")?;
            if parent
                .canonicalize()
                .map_err(|e| e.to_string())?
                .starts_with(library.root().canonicalize().map_err(|e| e.to_string())?)
            {
                return Err("Save diagnostics outside the music storage folder".into());
            }
            let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
            serde_json::to_writer_pretty(&mut temp, &report).map_err(|e| e.to_string())?;
            temp.as_file().sync_all().map_err(|e| e.to_string())?;
            temp.persist(path).map_err(|e| e.to_string())?;
            Ok(())
        })
        .await
}

#[tauri::command]
pub async fn download_track(
    app: tauri::AppHandle,
    state: tauri::State<'_, OnlineState>,
    job_id: String,
    youtube_id: String,
    metadata_snapshot: Track,
    undo_group_id: Option<String>,
    automatic_scope: Option<crate::library::AutomaticDownloadScope>,
) -> Result<Track, String> {
    download_managed_grouped(
        &state,
        job_id,
        youtube_id,
        metadata_snapshot,
        undo_group_id,
        automatic_scope,
        |event| {
            let _ = app.emit("download-progress", event);
        },
    )
    .await
}

/// Downloads preserve the extracted source bytes; cache promotion needs no extractor.
pub async fn download_managed(
    state: &OnlineState,
    job_id: String,
    youtube_id: String,
    metadata_snapshot: Track,
    progress: impl Fn(DownloadProgress),
) -> Result<Track, String> {
    download_managed_grouped(
        state,
        job_id,
        youtube_id,
        metadata_snapshot,
        None,
        None,
        progress,
    )
    .await
}
async fn download_managed_grouped(
    state: &OnlineState,
    job_id: String,
    youtube_id: String,
    metadata_snapshot: Track,
    undo_group_id: Option<String>,
    automatic_scope: Option<crate::library::AutomaticDownloadScope>,
    progress: impl Fn(DownloadProgress),
) -> Result<Track, String> {
    video_url(&youtube_id)?;
    if job_id.is_empty()
        || job_id.len() > 100
        || metadata_snapshot.youtube_id.as_deref() != Some(&youtube_id)
    {
        return Err("Invalid download request".into());
    }
    let (cancel, mut receiver) = watch::channel(false);
    {
        let mut jobs = state.jobs.lock().map_err(|e| e.to_string())?;
        if jobs.contains_key(&job_id) {
            return Err("This download job ID is already in use".into());
        }
        jobs.insert(job_id.clone(), (youtube_id.clone(), cancel));
    }
    progress(DownloadProgress {
        job_id: job_id.clone(),
        stage: "queued".into(),
        percent: None,
    });
    let result=async {
        let library=state.library()?.clone();
        let library=if automatic_scope.is_some() {
            library.for_automatic_download()
        } else {
            library.with_download_group(undo_group_id)?
        };
        let snapshot=metadata_snapshot.clone();
        let source=youtube_id.clone();
        let preparation_cancel=receiver.clone();
        let generation=library.run(move|db|match automatic_scope {
            Some(scope) => db.prepare_automatic_download(&source, scope),
            None => db.prepare_download(snapshot,&preparation_cancel),
        }).await?;
        let source_lock={
            let mut locks=state.source_locks.lock().await;
            locks.retain(|_,lock|lock.strong_count()>0);
            if let Some(lock)=locks.get(&youtube_id).and_then(std::sync::Weak::upgrade){lock}
            else{let lock=std::sync::Arc::new(tokio::sync::Mutex::new(()));locks.insert(youtube_id.clone(),std::sync::Arc::downgrade(&lock));lock}
        };
        let _source=tokio::select!{guard=source_lock.lock()=>guard,_=receiver.changed()=>return Err("Download cancelled".into())};
        let _slot=tokio::select!{slot=state.slots.acquire()=>slot.map_err(|e|e.to_string())?,_=receiver.changed()=>return Err("Download cancelled".into())};
        if *receiver.borrow(){return Err("Download cancelled".into());}
        progress(DownloadProgress{job_id:job_id.clone(),stage:"resolving".into(),percent:None});
        // Complete cache objects are promoted in place, even if caching has since been disabled.
        let id=youtube_id.clone();
        let existing=library.run(move|db|{
            Ok(db.asset(&id)?.filter(|a|std::fs::metadata(db.asset_dir(&id).join(format!("{}.{}",a.sha256,a.extension))).is_ok_and(|m|m.is_file()&&m.len()==a.bytes)))
        }).await?;
        if automatic_scope.is_some() && existing.as_ref().is_some_and(|asset| asset.pinned) {
            let id=youtube_id.clone();
            return library.run(move|db|db.get(&id)?.ok_or("Track not found".into())).await;
        }
        if automatic_scope.is_some() && existing.is_none() {
            library.run(|db|crate::storage_usage::ensure_space(db.root(), 0)).await?;
        }
        let cover_url=metadata_snapshot.cover_url.clone().unwrap_or_else(||format!("https://i.ytimg.com/vi/{youtube_id}/hqdefault.jpg"));
        let cover_future=crate::downloads::fetch_artwork(&cover_url);
        let audio_future=async {
            if let Some(asset)=existing {
                let path=library.asset_dir(&youtube_id).join(format!("{}.{}",asset.sha256,asset.extension));
                return Ok::<_,String>((None,path,asset.extension,asset.content_type));
            }
            let (_,stream)=state.resolver.resolve_with_provider(&youtube_id,None,true).await?;
            let client=reqwest::Client::builder().redirect(stream_redirect_policy()).build().map_err(|e|e.to_string())?;
            let mut request=client.get(&stream.url);
            for (name,value) in stream.headers{request=request.header(name,value);}
            let response=request.send().await.map_err(|e|e.to_string())?.error_for_status().map_err(|e|e.to_string())?;
            let expected=response.content_length();
            crate::storage_usage::ensure_space(library.root(), expected.unwrap_or(8 * 1024 * 1024).saturating_mul(2))?;
            let mime=response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|h|h.to_str().ok()).unwrap_or("audio/webm").to_string();
            let extension=crate::audio_cache::audio_extension(&mime).ok_or("Unsupported audio format")?.to_string();
            let root=library.root().join("staging");
            let temp=tokio::task::spawn_blocking(move||tempfile::NamedTempFile::new_in(root)).await.map_err(|e|e.to_string())?.map_err(|e|e.to_string())?;
            let mut file=tokio::fs::File::from_std(temp.reopen().map_err(|e|e.to_string())?);
            use futures_util::StreamExt;
            use tokio::io::AsyncWriteExt;
            let mut chunks=response.bytes_stream();let mut written=0u64;
            let mut last_progress=std::time::Instant::now()-Duration::from_secs(1);
            while let Some(chunk)=tokio::time::timeout(Duration::from_secs(30),chunks.next()).await.map_err(|_|"The download connection is not responding")? {
                let chunk=chunk.map_err(|e|e.to_string())?;
                if written / (8*1024*1024) != (written + chunk.len() as u64) / (8*1024*1024) { crate::storage_usage::ensure_space(library.root(), chunk.len() as u64)?; }
                file.write_all(&chunk).await.map_err(|e|e.to_string())?;written+=chunk.len() as u64;
                if last_progress.elapsed()>=Duration::from_millis(200) { progress(DownloadProgress{job_id:job_id.clone(),stage:"downloading".into(),percent:expected.filter(|n|*n>0).map(|n|(written as f64/n as f64*100.).min(99.))});last_progress=std::time::Instant::now(); }
            }
            file.flush().await.map_err(|e|e.to_string())?;file.sync_all().await.map_err(|e|e.to_string())?;drop(file);
            if written==0||expected.is_some_and(|n|n!=written){return Err("The audio download is incomplete".into());}
            let path=temp.path().to_path_buf();Ok((Some(temp),path,extension,mime))
        };
        let ((temp,path,extension,mime),artwork)=tokio::select!{
            result=tokio::time::timeout(Duration::from_secs(3600),async{let (audio,cover)=tokio::join!(audio_future,cover_future);audio.map(|audio|(audio,cover.ok()))})=>result.map_err(|_|"The download timed out")??,
            _=receiver.changed()=>return Err("Download cancelled".into()),
        };
        if *receiver.borrow(){return Err("Download cancelled".into());}
        progress(DownloadProgress{job_id:job_id.clone(),stage:"saving".into(),percent:Some(99.)});
        let id=youtube_id.clone();
        library.run(move|db|{
            let _temp=temp;
            db.publish(&id,&path,&extension,&mime,true,generation,artwork.as_deref())?;
            db.get(&id)?.ok_or("Track not found".into())
        }).await
    }.await;
    state
        .jobs
        .lock()
        .map_err(|e| e.to_string())?
        .remove(&job_id);
    result
}
#[tauri::command]
pub fn cancel_download(state: tauri::State<'_, OnlineState>, job_id: String) -> Result<(), String> {
    let jobs = state.jobs.lock().map_err(|e| e.to_string())?;
    let sender = jobs
        .get(&job_id)
        .ok_or("The download job is missing or has already finished")?;
    sender.1.send(true).map_err(|e| e.to_string())
}

#[cfg(test)]
mod preparation_tests {
    use super::*;
    use crate::youtube_resolver::Tools;

    #[tokio::test]
    async fn exact_source_and_applied_ai_metadata_are_reused_before_requesting_youtube_music() {
        use crate::metadata_ai::{Outcome, Usage};
        use axum::{Router, routing::post};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let cache = crate::audio_cache::AudioCache::new(dir.path()).unwrap();
        let mut state = OnlineState::with_cache(
            YoutubeResolver::new(Tools::external(
                "missing-tool".into(),
                "missing-ffmpeg".into(),
            )),
            cache,
        )
        .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let requests = std::sync::Arc::new(AtomicUsize::new(0));
        let seen = requests.clone();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    "/next",
                    post(move || {
                        seen.fetch_add(1, Ordering::SeqCst);
                        async { include_str!("../tests/fixtures/music-next.json") }
                    }),
                ),
            )
            .await
            .unwrap();
        });
        state.resolver = state.resolver.clone().with_music_endpoint(url.clone());
        let id = "abcdefghijk";
        let source = state.track_metadata(id.into()).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        state.resolver = state.resolver.clone().with_music_endpoint(url.clone());
        assert!(
            state
                .track_metadata(id.into())
                .await
                .unwrap()
                .music_metadata_resolved
        );
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        let library = state.library().unwrap();
        library.remember(source, "add").unwrap();
        let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
        // Model an older track that has AI metadata without a stored exact lookup marker.
        sql.execute(
            "UPDATE tracks SET json=json_remove(json,'$.musicMetadataResolved')",
            [],
        )
        .unwrap();
        drop(sql);
        library.enqueue_metadata(id, true).unwrap();
        let job = library.claim_metadata().unwrap().unwrap();
        let proposal = serde_json::from_value(serde_json::json!({
            "fields": {"titles": [{"name": "AI title", "textLanguage": "English"}]}
        }))
        .unwrap();
        library
            .finish_metadata(
                &job,
                &library.metadata_configuration().unwrap(),
                &Outcome {
                    usage: Usage::default(),
                    result: Ok(proposal),
                },
            )
            .unwrap();
        library
            .approve_metadata_with_edits(id, &job.token, true, Default::default())
            .unwrap();
        state.resolver = state.resolver.clone().with_music_endpoint(url);
        assert_eq!(
            state.track_metadata(id.into()).await.unwrap().title,
            "AI title"
        );
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        server.abort();
    }

    #[tokio::test]
    async fn cancellation_before_registration_is_retained_and_cached_preparation_needs_no_extractor()
     {
        let dir = tempfile::tempdir().unwrap();
        let cache = crate::audio_cache::AudioCache::new(dir.path()).unwrap();
        let state = OnlineState::with_cache(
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
