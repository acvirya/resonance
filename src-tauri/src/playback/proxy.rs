//! Loopback-only streaming bridge for online, cached and prepared audio.
use crate::media_storage::cache::{AudioCache, CacheWriter, CachedAudio};
use crate::youtube_resolver::{
    ContentRange, StreamInfo, full_content_range_length, stream_redirect_policy,
};
use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::StreamExt;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

#[derive(Clone)]
struct Target {
    url: String,
    headers: HashMap<String, String>,
    added: Instant,
    local: Option<CachedAudio>,
    cache: Option<(AudioCache, String)>,
    full: bool,
    automatic: bool,
    temporary: Option<Arc<tempfile::TempPath>>,
}

impl Target {
    fn expired(&self) -> bool {
        !self.full && self.added.elapsed() >= Duration::from_secs(6 * 3600)
    }
}

#[cfg(test)]
const DECODER_BYTES: usize = 1024 * 1024;
#[derive(Clone)]
pub struct StreamProxy {
    port: u16,
    targets: Arc<Mutex<HashMap<String, Target>>>,
    client: reqwest::Client,
    resolver: crate::youtube_resolver::YoutubeResolver,
}
struct StreamingResponse {
    response: reqwest::Response,
    _permit: crate::youtube_resolver::scheduler::Permit,
}

impl StreamProxy {
    pub fn start() -> Result<Self, String> {
        Self::with_resolver(crate::youtube_resolver::YoutubeResolver::new(
            Default::default(),
        ))
    }
    pub(super) fn with_resolver(
        resolver: crate::youtube_resolver::YoutubeResolver,
    ) -> Result<Self, String> {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let proxy = Self {
            resolver,
            port: listener.local_addr().map_err(|e| e.to_string())?.port(),
            targets: Arc::default(),
            client: reqwest::Client::builder()
                .redirect(stream_redirect_policy())
                .connect_timeout(Duration::from_secs(20))
                .read_timeout(Duration::from_secs(60))
                .build()
                .map_err(|e| e.to_string())?,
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
    async fn send_request(
        &self,
        request: reqwest::RequestBuilder,
        target: &Target,
    ) -> std::io::Result<StreamingResponse> {
        let scheduler = &self.resolver.scheduler;
        let permit = scheduler.stream_slot(target.automatic).await;
        self.open_response(request, permit).await
    }

    async fn open_response(
        &self,
        request: reqwest::RequestBuilder,
        permit: crate::youtube_resolver::scheduler::Permit,
    ) -> std::io::Result<StreamingResponse> {
        let response = request.send().await.map_err(std::io::Error::other)?;
        self.resolver.scheduler.observe_response(&response);
        Ok(StreamingResponse {
            response,
            _permit: permit,
        })
    }

    pub fn register(&self, info: StreamInfo) -> Result<String, String> {
        self.register_target(info, None, None, false)
    }
    pub fn register_caching(
        &self,
        info: StreamInfo,
        id: String,
        cache: AudioCache,
        automatic: bool,
    ) -> Result<String, String> {
        self.register_target(info, None, Some((cache, id)), automatic)
    }
    pub fn register_cached(&self, audio: CachedAudio) -> Result<String, String> {
        self.register_target(
            StreamInfo {
                url: String::new(),
                headers: HashMap::new(),
            },
            Some(audio),
            None,
            false,
        )
    }
    fn register_target(
        &self,
        info: StreamInfo,
        local: Option<CachedAudio>,
        cache: Option<(AudioCache, String)>,
        automatic: bool,
    ) -> Result<String, String> {
        let token = uuid::Uuid::new_v4().to_string();
        let mut targets = self.targets.lock().map_err(|e| e.to_string())?;
        targets.retain(|_, target| !target.expired());
        if targets.len() >= 8
            && let Some(oldest) = targets
                .iter()
                .filter(|(_, t)| !t.full)
                .min_by_key(|(_, t)| t.added)
                .map(|(k, _)| k.clone())
        {
            targets.remove(&oldest);
        }
        targets.insert(
            token.clone(),
            Target {
                url: info.url,
                headers: info.headers,
                added: Instant::now(),
                local,
                cache,
                full: false,
                automatic,
                temporary: None,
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
    pub(super) fn release_full(&self, url: &str) {
        if let Some(token) = url.rsplit('/').next()
            && let Ok(mut targets) = self.targets.lock()
            && targets.get(token).is_some_and(|target| target.full)
        {
            targets.remove(token);
        }
    }

    pub(super) async fn prepare(&self, url: &str) -> Result<(), String> {
        let token = url.rsplit('/').next().ok_or("Invalid audio stream")?;
        let target = self
            .targets
            .lock()
            .map_err(|e| e.to_string())?
            .get(token)
            .cloned()
            .ok_or("Audio stream cancelled")?;
        if let Some(audio) = target.local.clone() {
            return self.install_full(token, audio, None);
        }
        let mut request = self.client.get(&target.url);
        for (key, value) in &target.headers {
            request = request.header(key, value);
        }
        if let Some((cache, id)) = &target.cache
            && let Some(audio) = cache.lookup(id, None).await
        {
            return self.install_full(token, audio, None);
        }
        let mut response = request
            .header("range", "bytes=0-")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        self.resolver.scheduler.observe_response(&response);
        response = response.error_for_status().map_err(|e| e.to_string())?;
        let range = audio_range(&response)?;
        if range.start != 0 {
            return Err("Invalid audio start offset".into());
        }
        let total = range.total;
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        if crate::media_storage::cache::audio_extension(&content_type).is_none() || total == 0 {
            return Err("Invalid audio format".into());
        }
        self.prepare_full(token, &target, response, range, content_type)
            .await
    }

    fn install_full(
        &self,
        token: &str,
        audio: CachedAudio,
        temporary: Option<tempfile::TempPath>,
    ) -> Result<(), String> {
        let mut targets = self.targets.lock().map_err(|e| e.to_string())?;
        let target = targets.get_mut(token).ok_or("Audio stream cancelled")?;
        target.full = true;
        target.local = Some(audio);
        target.temporary = temporary.map(Arc::new);
        target.cache = None;
        Ok(())
    }

    async fn prepare_full(
        &self,
        token: &str,
        target: &Target,
        mut response: reqwest::Response,
        mut range: ContentRange,
        content_type: String,
    ) -> Result<(), String> {
        let total = range.total;
        let mut writer = match &target.cache {
            Some((cache, id)) => cache.begin(id, &content_type, total).await,
            None => None,
        };
        // Keep one temporary file when caching is disabled or the track exceeds the cache limit.
        let mut temporary = if writer.is_none() {
            let path = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
            let file = tokio::fs::File::from_std(path.reopen().map_err(|e| e.to_string())?);
            Some((path.into_temp_path(), file))
        } else {
            None
        };
        let mut received = 0;
        loop {
            while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
                received += chunk.len() as u64;
                if received > range.end + 1 {
                    return Err("Invalid audio size".into());
                }
                if let Some(writer) = &mut writer {
                    writer.write(&chunk).await?;
                } else if let Some((_, file)) = &mut temporary {
                    file.write_all(&chunk).await.map_err(|e| e.to_string())?;
                }
            }
            if received != range.end + 1 {
                return Err("The audio buffer is incomplete".into());
            }
            if received == total {
                break;
            }
            // Some CDNs cap a single response even for an open-ended range.
            let mut request = self.client.get(&target.url);
            for (key, value) in &target.headers {
                request = request.header(key, value);
            }
            response = request
                .header("range", format!("bytes={received}-"))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            self.resolver.scheduler.observe_response(&response);
            response = response.error_for_status().map_err(|e| e.to_string())?;
            range = audio_range(&response)?;
            if range.start != received || range.total != total {
                return Err("Invalid audio continuation range".into());
            }
        }
        if let Some((path, mut file)) = temporary {
            file.flush().await.map_err(|e| e.to_string())?;
            drop(file);
            let audio = CachedAudio {
                path: path.to_path_buf(),
                bytes: total,
                extension: crate::media_storage::cache::audio_extension(&content_type)
                    .ok_or("Invalid audio format")?
                    .into(),
                content_type,
            };
            return self.install_full(token, audio, Some(path));
        }
        let (cache, id) = target.cache.as_ref().ok_or("Missing audio cache")?;
        writer.ok_or("Missing cache writer")?.finish().await?;
        let audio = cache
            .lookup(id, None)
            .await
            .ok_or("Audio cache changed during preparation")?;
        self.install_full(token, audio, None)
    }
}

fn audio_range(response: &reqwest::Response) -> Result<ContentRange, String> {
    if response.status() == StatusCode::PARTIAL_CONTENT {
        return response
            .headers()
            .get("content-range")
            .and_then(|value| value.to_str().ok())
            .and_then(ContentRange::parse)
            .ok_or_else(|| "Invalid byte range".into());
    }
    let total = response
        .content_length()
        .filter(|length| *length > 0)
        .ok_or("The audio size is unavailable")?;
    Ok(ContentRange {
        start: 0,
        end: total - 1,
        total,
    })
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
    if target.expired() {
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
    let mut request = proxy.client.get(&target.url);
    for (name, value) in &target.headers {
        request = request.header(name, value);
    }
    if let Some(range) = headers.get("range") {
        request = request.header("range", range);
    }
    let response = match proxy.send_request(request, &target).await {
        Ok(response) => response,
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };
    let StreamingResponse { response, _permit } = response;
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
        if let Some(value) = response.headers().get(name) {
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
                .and_then(full_content_range_length)
                == Some(length);
    let writer = if complete && status.is_success() {
        if let Some((cache, id)) = target.cache {
            cache.begin(&id, &content_type, length).await
        } else {
            None
        }
    } else {
        None
    };
    let body = transfer_body(
        response.bytes_stream().map(move |chunk| {
            let _lease = &_permit;
            chunk.map_err(std::io::Error::other)
        }),
        writer,
    );
    builder
        .header("cache-control", "no-store")
        .body(body)
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

fn transfer_body(
    chunks: impl futures_util::Stream<Item = std::io::Result<axum::body::Bytes>> + Send + 'static,
    mut writer: Option<CacheWriter>,
) -> Body {
    if writer.is_none() {
        // Dropping the response body also drops the upstream request.
        return Body::from_stream(chunks);
    }
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    tokio::spawn(async move {
        tokio::pin!(chunks);
        while let Some(chunk) = chunks.next().await {
            let part = match chunk {
                Ok(bytes) => bytes,
                Err(error) => {
                    let _ = sender.send(Err(error)).await;
                    return;
                }
            };
            if let Some(active) = writer.as_mut()
                && active.write(&part).await.is_err()
            {
                writer = None;
            }
            // A cache transfer can finish after the player disconnects.
            if sender.send(Ok(part)).await.is_err() && writer.is_none() {
                return;
            }
        }
        if let Some(writer) = writer {
            let _ = writer.finish().await;
        }
    });
    Body::from_stream(futures_util::stream::unfold(
        receiver,
        |mut receiver| async move { receiver.recv().await.map(|chunk| (chunk, receiver)) },
    ))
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn prepares_full_audio_with_or_without_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = crate::catalogue::Catalogue::new(dir.path())
            .unwrap()
            .audio_cache();
        let ranges = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = ranges.clone();
        let data = axum::body::Bytes::from(vec![42u8; DECODER_BYTES * 2]);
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
                            let (start, mut end) = byte_range(range, data.len() as u64).unwrap();
                            if range == Some("bytes=0-") {
                                end = DECODER_BYTES as u64 - 1;
                            }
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
        let client = reqwest::Client::new();
        let source = || StreamInfo {
            url: format!("http://{address}/audio"),
            headers: HashMap::new(),
        };
        for enabled in [true, false] {
            cache
                .configure(crate::media_storage::cache::CacheOptions {
                    enabled,
                    ..Default::default()
                })
                .await
                .unwrap();
            let id = if enabled {
                "abcdefghij2"
            } else {
                "abcdefghij3"
            };
            let url = proxy
                .register_caching(source(), id.into(), cache.clone(), false)
                .unwrap();
            proxy.prepare(&url).await.unwrap();
            assert_eq!(cache.lookup(id, None).await.is_some(), enabled);
            let token = url.rsplit('/').next().unwrap();
            let path = {
                let mut targets = proxy.targets.lock().unwrap();
                let target = targets.get_mut(token).unwrap();
                target.added -= Duration::from_secs(7 * 3600);
                target.local.as_ref().unwrap().path.clone()
            };
            assert_eq!(
                client
                    .get(&url)
                    .send()
                    .await
                    .unwrap()
                    .bytes()
                    .await
                    .unwrap(),
                data
            );
            proxy.release_full(&url);
            assert_eq!(path.exists(), enabled);
        }
        assert_eq!(
            &ranges.lock().unwrap()[..],
            ["bytes=0-", "bytes=1048576-", "bytes=0-", "bytes=1048576-"]
        );
        server.abort();
    }
    #[test]
    fn validates_single_byte_ranges() {
        assert_eq!(byte_range(Some("bytes=2-5"), 10), Some((2, 5)));
        assert_eq!(byte_range(Some("bytes=-3"), 10), Some((7, 9)));
        assert_eq!(byte_range(Some("bytes=7-"), 10), Some((7, 9)));
        for range in ["bytes=10-", "bytes=4-2", "bytes=0-1,3-4", "bytes=-0"] {
            assert_eq!(byte_range(Some(range), 10), None);
        }
    }
    #[tokio::test]
    async fn caches_the_playback_transfer_once_then_plays_and_seeks_without_network() {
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
                false,
            )
            .unwrap();
        assert_eq!(
            reqwest::get(&url).await.unwrap().text().await.unwrap(),
            "0123456789"
        );
        cache.wait_for_writer("abcdefghijk").await;
        let cached = cache.lookup("abcdefghijk", None).await.unwrap();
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
        assert_eq!(proxy.resolver.scheduler.playback_count(), 1);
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
