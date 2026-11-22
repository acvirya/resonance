//! Loopback-only streaming bridge: forwards ranges and extractor headers without buffering a file.
use crate::media_storage::cache::{AudioCache, CachedAudio};
use crate::media_stream::{StreamInfo, StreamOrigin};
use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

#[derive(Clone)]
struct Target {
    origin: StreamOrigin,
    url: String,
    headers: HashMap<String, String>,
    added: Instant,
    local: Option<CachedAudio>,
    cache: Option<(AudioCache, String)>,
    prefix: Option<PreparedPrefix>,
}
#[derive(Clone)]
struct PreparedPrefix {
    bytes: axum::body::Bytes,
    total: u64,
    content_type: String,
}
const PREPARE_BYTES: usize = 256 * 1024;
#[derive(Clone)]
pub struct StreamProxy {
    port: u16,
    targets: Arc<Mutex<HashMap<String, Target>>>,
    youtube_client: reqwest::Client,
    bilibili_client: reqwest::Client,
}
impl StreamProxy {
    pub fn start() -> Result<Self, String> {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let client = |origin: StreamOrigin| {
            reqwest::Client::builder()
                .redirect(origin.redirect_policy())
                .connect_timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| e.to_string())
        };
        let proxy = Self {
            port: listener.local_addr().map_err(|e| e.to_string())?.port(),
            targets: Arc::default(),
            youtube_client: client(StreamOrigin::Youtube)?,
            bilibili_client: client(StreamOrigin::Bilibili)?,
        };
        let router = Router::new()
            .route("/stream/{token}", get(stream))
            .with_state(proxy.clone());
        tauri::async_runtime::spawn(async move {
            match tokio::net::TcpListener::from_std(listener) {
                Ok(listener) => {
                    if let Err(e) = axum::serve(listener, router).await {
                        eprintln!("Stream proxy: {e}");
                    }
                }
                Err(e) => eprintln!("Stream proxy: {e}"),
            }
        });
        Ok(proxy)
    }
    fn client(&self, origin: StreamOrigin) -> &reqwest::Client {
        match origin {
            StreamOrigin::Youtube => &self.youtube_client,
            StreamOrigin::Bilibili => &self.bilibili_client,
        }
    }

    pub fn register(&self, info: StreamInfo) -> Result<String, String> {
        self.register_target(info, StreamOrigin::Youtube, None, None)
    }
    pub(crate) fn register_bilibili(&self, info: StreamInfo) -> Result<String, String> {
        StreamOrigin::Bilibili.validate_url(&info.url)?;
        self.register_target(info, StreamOrigin::Bilibili, None, None)
    }
    pub fn register_caching(
        &self,
        info: StreamInfo,
        id: String,
        cache: AudioCache,
    ) -> Result<String, String> {
        self.register_target(info, StreamOrigin::Youtube, None, Some((cache, id)))
    }
    pub fn register_cached(&self, audio: CachedAudio) -> Result<String, String> {
        self.register_target(
            StreamInfo {
                url: String::new(),
                headers: HashMap::new(),
            },
            StreamOrigin::Youtube,
            Some(audio),
            None,
        )
    }
    fn register_target(
        &self,
        info: StreamInfo,
        origin: StreamOrigin,
        local: Option<CachedAudio>,
        cache: Option<(AudioCache, String)>,
    ) -> Result<String, String> {
        let token = uuid::Uuid::new_v4().to_string();
        let mut targets = self.targets.lock().map_err(|e| e.to_string())?;
        targets.retain(|_, target| target.added.elapsed() < Duration::from_secs(6 * 3600));
        if targets.len() >= 8
            && let Some(oldest) = targets
                .iter()
                .min_by_key(|(_, t)| t.added)
                .map(|(k, _)| k.clone())
        {
            targets.remove(&oldest);
        }
        targets.insert(
            token.clone(),
            Target {
                origin,
                url: info.url,
                headers: info.headers,
                added: Instant::now(),
                local,
                cache,
                prefix: None,
            },
        );
        Ok(format!("http://127.0.0.1:{}/stream/{token}", self.port))
    }
    pub fn release(&self, url: &str) {
        if let Some(token) = url.rsplit('/').next()
            && let Ok(mut targets) = self.targets.lock()
        {
            targets.remove(token);
        }
    }
    /// Fetch at most one small prefix. Never creates a cache writer or a background download.
    pub async fn prepare(&self, url: &str) -> Result<(), String> {
        let token = url.rsplit('/').next().ok_or("Invalid audio stream")?;
        let target = self
            .targets
            .lock()
            .map_err(|e| e.to_string())?
            .get(token)
            .cloned()
            .ok_or("Audio stream cancelled")?;
        if target.local.is_some() {
            return Ok(());
        }
        let mut request = self
            .client(target.origin)
            .get(&target.url)
            .timeout(Duration::from_secs(12));
        for (key, value) in &target.headers {
            request = request.header(key, value);
        }
        let mut response = request
            .header("range", format!("bytes=0-{}", PREPARE_BYTES - 1))
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?;
        let total = if response.status() == StatusCode::PARTIAL_CONTENT {
            let range = response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .ok_or("Invalid byte range")?;
            if !range.starts_with("bytes 0-") {
                return Err("Invalid audio start offset".into());
            }
            range
                .split_once('/')
                .and_then(|(_, total)| total.parse::<u64>().ok())
                .ok_or("Invalid audio size")?
        } else {
            response
                .content_length()
                .ok_or("The audio size is unavailable")?
        };
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        if crate::media_storage::cache::audio_extension(&content_type).is_none() || total == 0 {
            return Err("Invalid audio format".into());
        }
        let limit = total.min(PREPARE_BYTES as u64) as usize;
        let mut bytes = Vec::with_capacity(limit);
        while bytes.len() < limit {
            let chunk = response
                .chunk()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("The audio buffer is incomplete")?;
            bytes.extend_from_slice(&chunk[..chunk.len().min(limit - bytes.len())]);
        }
        let mut targets = self.targets.lock().map_err(|e| e.to_string())?;
        let target = targets.get_mut(token).ok_or("Audio stream cancelled")?;
        target.prefix = Some(PreparedPrefix {
            bytes: bytes.into(),
            total,
            content_type,
        });
        Ok(())
    }
}

async fn stream(
    State(proxy): State<StreamProxy>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Response {
    let target = proxy
        .targets
        .lock()
        .ok()
        .and_then(|targets| targets.get(&token).cloned());
    let Some(target) = target else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if target.added.elapsed() > Duration::from_secs(6 * 3600) {
        return StatusCode::GONE.into_response();
    }
    if let Some(audio) = target.local.clone() {
        return cached_response(audio, &headers).await;
    }
    if let Some((cache, id)) = &target.cache
        && let Some(audio) = cache.lookup(id, None).await
    {
        return cached_response(audio, &headers).await;
    }
    if let Some(response) = prepared_response(&proxy, &target, &headers).await {
        return response;
    }
    let mut request = proxy.client(target.origin).get(&target.url);
    for (name, value) in &target.headers {
        request = request.header(name, value);
    }
    if let Some(range) = headers.get("range") {
        request = request.header("range", range);
    }
    let response = match request.send().await {
        Ok(response) => response,
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };
    let status = response.status();
    if status.is_redirection() {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let mut builder = Response::builder().status(status);
    for name in [
        "content-type",
        "content-length",
        "content-range",
        "accept-ranges",
    ] {
        if name == "content-type" && target.origin == StreamOrigin::Bilibili && status.is_success()
        {
            builder = builder.header(name, "audio/mp4");
        } else if let Some(value) = response.headers().get(name) {
            builder = builder.header(name, value);
        }
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let length = response.content_length().unwrap_or(0);
    let complete = status == StatusCode::OK
        || status == StatusCode::PARTIAL_CONTENT
            && response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|value| full_content_range(value, length));
    let writer = if complete && status.is_success() {
        if let Some((cache, id)) = target.cache {
            cache.begin(&id, &content_type, length).await
        } else {
            None
        }
    } else {
        None
    };
    let body = if let Some(mut writer) = writer {
        let (sender, receiver) =
            tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(8);
        tokio::spawn(async move {
            let mut response = response;
            let mut cache_ok = true;
            loop {
                match tokio::time::timeout(Duration::from_secs(60), response.chunk()).await {
                    Ok(Ok(Some(chunk))) => {
                        if cache_ok && writer.write(&chunk).await.is_err() {
                            cache_ok = false;
                        }
                        // Once the player disconnects, continue the same upstream
                        // transfer to complete the cache, without a second download.
                        if !sender.is_closed() {
                            let _ = sender.send(Ok(chunk)).await;
                        }
                    }
                    Ok(Ok(None)) => {
                        if cache_ok {
                            let _ = writer.finish().await;
                        }
                        break;
                    }
                    _ => {
                        let _ = sender
                            .send(Err(std::io::Error::other(
                                "The audio stream was interrupted",
                            )))
                            .await;
                        break;
                    }
                }
            }
        });
        Body::from_stream(futures_util::stream::unfold(
            receiver,
            |mut receiver| async move { receiver.recv().await.map(|chunk| (chunk, receiver)) },
        ))
    } else {
        Body::from_stream(response.bytes_stream())
    };
    builder
        .header("cache-control", "no-store")
        .body(body)
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

/// Reuse the prepared bytes and fetch only the remaining range once playback actually starts.
async fn prepared_response(
    proxy: &StreamProxy,
    target: &Target,
    headers: &HeaderMap,
) -> Option<Response> {
    let prefix = target.prefix.as_ref()?;
    let range = headers.get("range").and_then(|v| v.to_str().ok());
    let (start, end) = byte_range(range, prefix.total)?;
    if start >= prefix.bytes.len() as u64 {
        return None;
    }
    let split = (prefix.bytes.len() as u64).min(end + 1);
    let head = prefix.bytes.slice(start as usize..split as usize);
    let mut upstream = if split <= end {
        let mut request = proxy.client(target.origin).get(&target.url);
        for (key, value) in &target.headers {
            request = request.header(key, value);
        }
        let response = request
            .header("range", format!("bytes={split}-{end}"))
            .send()
            .await
            .ok()?;
        let expected = format!("bytes {split}-{end}/{}", prefix.total);
        if response.status() != StatusCode::PARTIAL_CONTENT
            || response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                != Some(expected.as_str())
        {
            return None;
        }
        Some(response)
    } else {
        None
    };
    let mut writer = if start == 0 && end + 1 == prefix.total {
        if let Some((cache, id)) = &target.cache {
            cache.begin(id, &prefix.content_type, prefix.total).await
        } else {
            None
        }
    } else {
        None
    };
    let (sender, receiver) =
        tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(8);
    tokio::spawn(async move {
        if let Some(active) = writer.as_mut()
            && active.write(&head).await.is_err()
        {
            writer = None;
        }
        let _ = sender.send(Ok(head)).await;
        if let Some(response) = upstream.as_mut() {
            loop {
                match tokio::time::timeout(Duration::from_secs(30), response.chunk()).await {
                    Ok(Ok(Some(chunk))) => {
                        if let Some(active) = writer.as_mut()
                            && active.write(&chunk).await.is_err()
                        {
                            writer = None;
                        }
                        if !sender.is_closed() {
                            let _ = sender.send(Ok(chunk)).await;
                        }
                    }
                    Ok(Ok(None)) => break,
                    _ => {
                        let _ = sender
                            .send(Err(std::io::Error::other(
                                "The audio stream was interrupted",
                            )))
                            .await;
                        return;
                    }
                }
            }
        }
        if let Some(writer) = writer {
            let _ = writer.finish().await;
        }
    });
    let mut builder = Response::builder()
        .status(if range.is_some() {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header("content-type", &prefix.content_type)
        .header("accept-ranges", "bytes")
        .header("content-length", end - start + 1)
        .header("cache-control", "no-store");
    if range.is_some() {
        builder = builder.header(
            "content-range",
            format!("bytes {start}-{end}/{}", prefix.total),
        );
    }
    builder
        .body(Body::from_stream(futures_util::stream::unfold(
            receiver,
            |mut receiver| async move { receiver.recv().await.map(|chunk| (chunk, receiver)) },
        )))
        .ok()
}

fn full_content_range(value: &str, length: u64) -> bool {
    let Some(value) = value.strip_prefix("bytes 0-") else {
        return false;
    };
    let Some((end, total)) = value.split_once('/') else {
        return false;
    };
    end.parse::<u64>().ok().and_then(|end| end.checked_add(1)) == Some(length)
        && total.parse::<u64>().ok() == Some(length)
}
async fn cached_response(audio: CachedAudio, headers: &HeaderMap) -> Response {
    let mut file = match tokio::fs::File::open(&audio.path).await {
        Ok(file) => file,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let range = headers.get("range").and_then(|v| v.to_str().ok());
    let (start, end) = match byte_range(range, audio.bytes) {
        Some(range) => range,
        None => {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [("content-range", format!("bytes */{}", audio.bytes))],
            )
                .into_response();
        }
    };
    if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let mut builder = Response::builder()
        .status(if range.is_some() {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header("content-type", audio.content_type)
        .header("accept-ranges", "bytes")
        .header("content-length", end - start + 1)
        .header("cache-control", "no-store");
    if range.is_some() {
        builder = builder.header(
            "content-range",
            format!("bytes {start}-{end}/{}", audio.bytes),
        );
    }
    builder
        .body(Body::from_stream(tokio_util::io::ReaderStream::new(
            file.take(end - start + 1),
        )))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
fn byte_range(range: Option<&str>, length: u64) -> Option<(u64, u64)> {
    if length == 0 {
        return None;
    }
    let Some(range) = range else {
        return Some((0, length - 1));
    };
    let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
    if start.is_empty() {
        let suffix = end.parse::<u64>().ok()?;
        return (suffix > 0).then(|| (length.saturating_sub(suffix), length - 1));
    }
    let start = start.parse::<u64>().ok()?;
    let end = if end.is_empty() {
        length - 1
    } else {
        end.parse::<u64>().ok()?.min(length - 1)
    };
    (start <= end && start < length).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bilibili_proxy_forwards_referer_and_ranges_and_rejects_cross_origin_redirects() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let app = Router::new()
                .route(
                    "/audio",
                    get(|headers: HeaderMap| async move {
                        assert_eq!(
                            headers["referer"],
                            "https://www.bilibili.com/video/BV1b4KPeYE5J/"
                        );
                        assert_eq!(headers["range"], "bytes=2-4");
                        (
                            StatusCode::PARTIAL_CONTENT,
                            [
                                ("content-range", "bytes 2-4/6"),
                                ("content-type", "application/octet-stream"),
                            ],
                            "cde",
                        )
                    }),
                )
                .route(
                    "/redirect",
                    get(move || async move {
                        (
                            StatusCode::TEMPORARY_REDIRECT,
                            [("location", format!("http://{address}/audio"))],
                        )
                    }),
                );
            axum::serve(listener, app).await.unwrap();
        });
        let proxy = StreamProxy::start().unwrap();
        let register = |path| {
            proxy
                .register_target(
                    StreamInfo {
                        url: format!("http://{address}/{path}"),
                        headers: [(
                            "Referer".into(),
                            "https://www.bilibili.com/video/BV1b4KPeYE5J/".into(),
                        )]
                        .into(),
                    },
                    StreamOrigin::Bilibili,
                    None,
                    None,
                )
                .unwrap()
        };
        let client = reqwest::Client::new();
        let response = client
            .get(register("audio"))
            .header("range", "bytes=2-4")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()["content-range"], "bytes 2-4/6");
        assert_eq!(response.headers()["content-type"], "audio/mp4");
        assert_eq!(response.text().await.unwrap(), "cde");
        let response = client.get(register("redirect")).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        server.abort();
    }

    #[tokio::test]
    async fn prepares_only_a_prefix_reuses_it_and_cancels_without_a_background_download() {
        let dir = tempfile::tempdir().unwrap();
        let cache = crate::catalogue::Catalogue::new(dir.path())
            .unwrap()
            .audio_cache();
        let ranges = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = ranges.clone();
        let data = axum::body::Bytes::from(vec![42u8; PREPARE_BYTES * 2]);
        let bytes = data.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    "/audio",
                    get(move |headers: HeaderMap| {
                        let data = bytes.clone();
                        let seen = seen.clone();
                        async move {
                            let range = headers.get("range").and_then(|v| v.to_str().ok());
                            seen.lock().unwrap().push(range.unwrap_or("").into());
                            let (start, end) = byte_range(range, data.len() as u64).unwrap();
                            Response::builder()
                                .status(StatusCode::PARTIAL_CONTENT)
                                .header("content-type", "audio/mp4")
                                .header("content-length", end - start + 1)
                                .header(
                                    "content-range",
                                    format!("bytes {start}-{end}/{}", data.len()),
                                )
                                .body(Body::from(data.slice(start as usize..=end as usize)))
                                .unwrap()
                        }
                    }),
                ),
            )
            .await
            .unwrap();
        });
        let proxy = StreamProxy::start().unwrap();
        let url = proxy
            .register_caching(
                StreamInfo {
                    url: format!("http://{address}/audio"),
                    headers: HashMap::new(),
                },
                "abcdefghijk".into(),
                cache.clone(),
            )
            .unwrap();
        proxy.prepare(&url).await.unwrap();
        assert_eq!(*ranges.lock().unwrap(), vec!["bytes=0-262143"]);
        assert_eq!(cache.status().await.tracks, 0);
        let client = reqwest::Client::new();
        let short = client
            .get(&url)
            .header("range", "bytes=10-19")
            .send()
            .await
            .unwrap();
        assert_eq!(short.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(short.bytes().await.unwrap().as_ref(), &[42u8; 10]);
        assert_eq!(ranges.lock().unwrap().len(), 1);
        let played = client
            .get(&url)
            .header("range", "bytes=0-")
            .send()
            .await
            .unwrap();
        assert_eq!(played.bytes().await.unwrap(), data);
        assert_eq!(
            *ranges.lock().unwrap(),
            vec!["bytes=0-262143", "bytes=262144-524287"]
        );
        for _ in 0..100 {
            if cache.lookup("abcdefghijk", None).await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(cache.status().await.tracks, 1);
        let abandoned = proxy
            .register(StreamInfo {
                url: format!("http://{address}/audio"),
                headers: HashMap::new(),
            })
            .unwrap();
        proxy.prepare(&abandoned).await.unwrap();
        proxy.release(&abandoned);
        assert_eq!(
            client.get(&abandoned).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(ranges.lock().unwrap().len(), 3);
        server.abort();
    }
    #[test]
    fn validates_complete_objects_and_single_byte_ranges() {
        assert!(full_content_range("bytes 0-9/10", 10));
        assert!(!full_content_range("bytes 0-4/10", 5));
        assert!(!full_content_range("bytes 3-9/10", 7));
        assert_eq!(byte_range(Some("bytes=2-5"), 10), Some((2, 5)));
        assert_eq!(byte_range(Some("bytes=-3"), 10), Some((7, 9)));
        assert_eq!(byte_range(Some("bytes=7-"), 10), Some((7, 9)));
        for range in ["bytes=10-", "bytes=4-2", "bytes=0-1,3-4", "bytes=-0"] {
            assert_eq!(byte_range(Some(range), 10), None);
        }
    }
    #[tokio::test]
    async fn caches_the_playback_transfer_once_then_plays_and_seeks_without_network() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let cache = crate::catalogue::Catalogue::new(dir.path())
            .unwrap()
            .audio_cache();
        let count = Arc::new(AtomicUsize::new(0));
        let server_count = count.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    "/audio",
                    get(move || {
                        server_count.fetch_add(1, Ordering::SeqCst);
                        async { ([("content-type", "audio/mp4")], "0123456789") }
                    }),
                ),
            )
            .await
            .unwrap();
        });
        let proxy = StreamProxy::start().unwrap();
        let url = proxy
            .register_caching(
                StreamInfo {
                    url: format!("http://{address}/audio"),
                    headers: HashMap::new(),
                },
                "abcdefghijk".into(),
                cache.clone(),
            )
            .unwrap();
        assert_eq!(
            reqwest::get(&url).await.unwrap().text().await.unwrap(),
            "0123456789"
        );
        let cached = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some(audio) = cache.lookup("abcdefghijk", None).await {
                    break audio;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        server.abort();
        assert_eq!(
            reqwest::get(&url).await.unwrap().text().await.unwrap(),
            "0123456789"
        );
        let local = proxy.register_cached(cached).unwrap();
        let response = reqwest::Client::new()
            .get(&local)
            .header("range", "bytes=2-5")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(response.headers()["content-range"], "bytes 2-5/10");
        assert_eq!(response.text().await.unwrap(), "2345");
        assert_eq!(
            reqwest::Client::new()
                .get(local)
                .header("range", "bytes=11-")
                .send()
                .await
                .unwrap()
                .status(),
            416
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
    #[tokio::test]
    async fn proxies_audio_ranges_and_extractor_headers_and_rejects_unknown_tokens() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = Router::new().route(
            "/audio",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["range"], "bytes=2-5");
                assert_eq!(headers["user-agent"], "extractor-agent");
                (
                    StatusCode::PARTIAL_CONTENT,
                    [
                        ("content-type", "audio/mp4"),
                        ("content-range", "bytes 2-5/10"),
                        ("accept-ranges", "bytes"),
                    ],
                    "2345",
                )
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let proxy = StreamProxy::start().unwrap();
        let url = proxy
            .register(StreamInfo {
                url: format!("http://{address}/audio"),
                headers: HashMap::from([("User-Agent".into(), "extractor-agent".into())]),
            })
            .unwrap();
        let client = reqwest::Client::new();
        let response = client
            .get(&url)
            .header("range", "bytes=2-5")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(response.headers()["content-range"], "bytes 2-5/10");
        assert_eq!(response.headers()["content-type"], "audio/mp4");
        assert_eq!(response.text().await.unwrap(), "2345");
        assert_eq!(
            client
                .get(format!("http://127.0.0.1:{}/stream/missing", proxy.port))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
        server.abort();
    }

    #[tokio::test]
    async fn rejects_redirects_outside_the_youtube_cdn() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    "/redirect",
                    get(|| async {
                        (
                            StatusCode::FOUND,
                            [("location", "http://127.0.0.1/private")],
                        )
                    }),
                ),
            )
            .await
            .unwrap();
        });
        let proxy = StreamProxy::start().unwrap();
        let url = proxy
            .register(StreamInfo {
                url: format!("http://{address}/redirect"),
                headers: HashMap::new(),
            })
            .unwrap();
        assert_eq!(
            reqwest::get(url).await.unwrap().status(),
            StatusCode::BAD_GATEWAY
        );
        server.abort();
    }
}
