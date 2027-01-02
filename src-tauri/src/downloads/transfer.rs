mod ranges;

use crate::{
    media_storage::{Asset, MediaStorage, cache::audio_extension},
    youtube_resolver::{
        Operation, Provider, StreamInfo, YoutubeResolver, full_content_range_length,
        stream_redirect_policy,
    },
};
use reqwest::{
    Client, IntoUrl, RequestBuilder, Response, StatusCode,
    header::{ACCEPT_ENCODING, CONTENT_RANGE, CONTENT_TYPE, IF_RANGE, RANGE},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::io::{AsyncWriteExt, BufWriter};

use self::ranges::{RANGE_BYTES, RangeDownload};
use crate::youtube_resolver::scheduler::{Permit, Priority};

pub(super) struct Audio {
    pub(super) staging: Option<tempfile::NamedTempFile>,
    pub(super) path: PathBuf,
    pub(super) extension: String,
    pub(super) mime: String,
    pub(super) provider: Option<Provider>,
}

pub(super) struct AudioSource<'a> {
    pub(super) youtube_id: &'a str,
    pub(super) cover_url: &'a str,
    pub(super) excluded: Option<Provider>,
}

pub(super) async fn obtain_audio(
    parent: u64,
    storage: &MediaStorage,
    resolver: &YoutubeResolver,
    source: AudioSource<'_>,
    existing: Option<(Asset, PathBuf)>,
    progress: impl Fn(Option<f64>, Provider),
) -> Result<(Audio, Option<Vec<u8>>), String> {
    let AudioSource {
        youtube_id,
        cover_url,
        excluded,
    } = source;
    // Promote a complete cache object in place, even if caching has since been disabled.
    let (audio, permit) = if let Some((asset, path)) = existing {
        let audio = Audio {
            staging: None,
            path,
            extension: asset.extension,
            mime: asset.content_type,
            provider: None,
        };
        if asset.cover.is_some() {
            return Ok((audio, None));
        }
        (
            audio,
            resolver
                .youtube_child("youtube.artwork", Priority::Automatic, parent)
                .await,
        )
    } else {
        let permit = resolver
            .youtube_child("youtube.download", Priority::Automatic, parent)
            .await;
        let audio = fetch_audio(
            storage, resolver, youtube_id, &permit, progress, None, excluded,
        )
        .await?;
        (audio, permit)
    };
    permit.checkpoint().await;
    let cover = crate::artwork::fetch_cover(cover_url).await.ok();
    Ok((audio, cover))
}

async fn fetch_audio(
    storage: &MediaStorage,
    resolver: &YoutubeResolver,
    youtube_id: &str,
    permit: &Permit,
    progress: impl Fn(Option<f64>, Provider),
    limit: Option<u64>,
    excluded: Option<Provider>,
) -> Result<Audio, String> {
    let operation = if limit.is_some() {
        Operation::Analysis
    } else {
        Operation::Download
    };
    let client = Client::builder()
        .redirect(stream_redirect_policy())
        .build()
        .map_err(|e| e.to_string())?;
    let mut excluded = excluded;
    loop {
        let (provider, stream, can_fallback) = resolver
            .resolve_background(youtube_id, operation, excluded)
            .await?;
        progress(None, provider);
        permit.checkpoint().await;
        let result = download_with_limit(
            storage,
            &client,
            &stream,
            |percent| progress(percent, provider),
            limit,
            Some(permit),
        )
        .await;
        match result {
            Ok(mut audio) => {
                audio.provider = Some(provider);
                return Ok(audio);
            }
            Err(error) if can_fallback && rejected_stream(&error) => {
                excluded = Some(provider);
                permit.checkpoint().await;
            }
            Err(error) => return Err(error),
        }
    }
}

fn rejected_stream(error: &str) -> bool {
    // HTTP 403 has its own cooldown. Local storage failures must never start another transfer.
    error.starts_with("The audio server returned HTTP 404 ")
        || error.starts_with("The audio server returned HTTP 410 ")
        || error == "Unsupported audio format"
        || error == "The audio download is incomplete"
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) async fn obtain_analysis_audio(
    storage: &MediaStorage,
    resolver: &YoutubeResolver,
    youtube_id: &str,
    parent: Option<u64>,
) -> Result<Audio, String> {
    let permit = resolver
        .scheduler
        .acquire_child(
            &resolver.tasks,
            "youtube.analysis_audio",
            Priority::Automatic,
            parent,
        )
        .await;
    let audio = fetch_audio(
        storage,
        resolver,
        youtube_id,
        &permit,
        |_, _| {},
        Some(256 * 1024 * 1024),
        None,
    )
    .await?;
    if let Some(provider) = audio.provider {
        resolver.confirm(Operation::Analysis, provider).await;
    }
    Ok(audio)
}

struct AudioRequests<'a> {
    client: &'a Client,
    stream: &'a StreamInfo,
    permit: Option<&'a Permit>,
}

impl AudioRequests<'_> {
    fn observe(&self, response: &Response) {
        if let Some(permit) = self.permit {
            permit.observe_response(response);
        }
    }

    fn get(&self, url: impl IntoUrl) -> RequestBuilder {
        let mut request = self.client.get(url).header(ACCEPT_ENCODING, "identity");
        for (name, value) in &self.stream.headers {
            if ![RANGE, IF_RANGE, ACCEPT_ENCODING]
                .iter()
                .any(|header| header.as_str().eq_ignore_ascii_case(name))
            {
                request = request.header(name, value);
            }
        }
        request
    }
}

async fn request_audio(requests: &AudioRequests<'_>) -> Result<(Response, Option<u64>), String> {
    let response = requests
        .get(&requests.stream.url)
        .header(RANGE, "bytes=0-")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    requests.observe(&response);
    match full_audio_size(&response) {
        Ok(size) => Ok((response, size)),
        Err(_) if can_retry_range(response.status()) => {
            drop(response);
            let response = requests
                .get(&requests.stream.url)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            requests.observe(&response);
            let size = full_audio_size(&response)?;
            Ok((response, size))
        }
        Err(error) => Err(error),
    }
}

fn can_retry_range(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE
    )
}

fn full_audio_size(response: &Response) -> Result<Option<u64>, String> {
    match response.status() {
        StatusCode::OK => Ok(response.content_length()),
        StatusCode::PARTIAL_CONTENT => response
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|header| header.to_str().ok())
            .and_then(full_content_range_length)
            .filter(|size| {
                response
                    .content_length()
                    .is_none_or(|length| length == *size)
            })
            .map(Some)
            .ok_or_else(|| "The audio download is incomplete".into()),
        status => Err(format!("The audio server returned HTTP {status}")),
    }
}

#[cfg(test)]
async fn download_audio(
    storage: &MediaStorage,
    client: &Client,
    stream: &StreamInfo,
    progress: impl Fn(Option<f64>),
) -> Result<Audio, String> {
    download_with_limit(storage, client, stream, progress, None, None).await
}

async fn download_with_limit(
    storage: &MediaStorage,
    client: &Client,
    stream: &StreamInfo,
    progress: impl Fn(Option<f64>),
    limit: Option<u64>,
    permit: Option<&Permit>,
) -> Result<Audio, String> {
    let requests = AudioRequests {
        client,
        stream,
        permit,
    };
    // An open-ended range can still be paced by the CDN for long recordings.
    let started = Instant::now();
    let response = requests
        .get(&stream.url)
        .header(RANGE, format!("bytes=0-{}", RANGE_BYTES - 1))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    requests.observe(&response);
    let response = if let Some(ranges) = RangeDownload::from_first_response(&response) {
        match write_audio(
            storage,
            response,
            Some(ranges.total()),
            Some((ranges, started)),
            &requests,
            &progress,
            limit,
        )
        .await?
        {
            WrittenAudio::Complete(audio) => return Ok(audio),
            WrittenAudio::RangeRejected(response) => {
                progress(None);
                response
            }
        }
    } else {
        response
    };
    // A failed If-Range can return a complete new object. Use it from byte zero.
    let (response, expected) = match full_audio_size(&response) {
        Ok(size) => (response, size),
        Err(_) if can_retry_range(response.status()) => {
            drop(response);
            if let Some(permit) = requests.permit {
                permit.checkpoint().await;
            }
            request_audio(&requests).await?
        }
        Err(error) => return Err(error),
    };
    match write_audio(
        storage, response, expected, None, &requests, &progress, limit,
    )
    .await?
    {
        WrittenAudio::Complete(audio) => Ok(audio),
        WrittenAudio::RangeRejected(_) => unreachable!("no follow-up ranges requested"),
    }
}

enum WrittenAudio {
    Complete(Audio),
    RangeRejected(Response),
}

async fn write_audio(
    storage: &MediaStorage,
    mut response: Response,
    expected: Option<u64>,
    ranges: Option<(RangeDownload, Instant)>,
    requests: &AudioRequests<'_>,
    progress: &impl Fn(Option<f64>),
    limit: Option<u64>,
) -> Result<WrittenAudio, String> {
    const SPACE_CHECK_BYTES: u64 = 8 * 1024 * 1024;
    if expected
        .zip(limit)
        .is_some_and(|(size, limit)| size > limit)
    {
        return Err("Audio exceeds the analysis staging limit".into());
    }
    storage.ensure_space(
        expected
            .unwrap_or(SPACE_CHECK_BYTES)
            .saturating_mul(if limit.is_some() { 1 } else { 2 }),
    )?;
    let mime = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|header| header.to_str().ok())
        .unwrap_or("audio/webm")
        .to_owned();
    let extension = audio_extension(&mime)
        .ok_or("Unsupported audio format")?
        .to_owned();
    let staging = storage
        .run(move |media| {
            if limit.is_some() {
                media.stage_analysis()
            } else {
                media.stage()
            }
        })
        .await?;
    let file = tokio::fs::File::from_std(staging.reopen().map_err(|e| e.to_string())?);
    let mut file = BufWriter::with_capacity(128 * 1024, file);
    let mut ranges = ranges;
    let mut written = 0u64;
    let mut last_progress = Instant::now() - Duration::from_secs(1);
    loop {
        let offset = written;
        let part_end = ranges
            .as_ref()
            .map_or(expected, |(ranges, _)| Some(ranges.end(written)));
        while let Some(chunk) = tokio::time::timeout(Duration::from_secs(30), response.chunk())
            .await
            .map_err(|_| "The download connection is not responding")?
            .map_err(|e| e.to_string())?
        {
            let total = written + chunk.len() as u64;
            if limit.is_some_and(|limit| total > limit) {
                return Err("Audio exceeds the analysis staging limit".into());
            }
            if part_end.is_some_and(|end| total > end) {
                return Err("The audio download exceeds the expected size".into());
            }
            if written / SPACE_CHECK_BYTES != total / SPACE_CHECK_BYTES {
                storage.ensure_space(chunk.len() as u64)?;
            }
            file.write_all(&chunk).await.map_err(|e| e.to_string())?;
            written = total;
            if last_progress.elapsed() >= Duration::from_millis(200) {
                progress(
                    expected
                        .filter(|n| *n > 0)
                        .map(|n| (written as f64 / n as f64 * 100.).min(99.)),
                );
                last_progress = Instant::now();
            }
        }
        if written == 0 || part_end.is_some_and(|end| written != end) {
            return Err("The audio download is incomplete".into());
        }
        let Some((ranges, started)) = ranges.as_mut().filter(|(r, _)| written < r.total()) else {
            break;
        };
        if let Some(permit) = requests.permit {
            permit.checkpoint().await;
        }
        ranges.adjust(written - offset, started.elapsed());
        *started = Instant::now();
        response = ranges.request(requests, written).await?;
        requests.observe(&response);
        match response.status() {
            StatusCode::PARTIAL_CONTENT if ranges.matches(&response, written) => (),
            StatusCode::OK | StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE => {
                return Ok(WrittenAudio::RangeRejected(response));
            }
            status => return Err(format!("The audio server returned HTTP {status}")),
        }
    }
    file.flush().await.map_err(|e| e.to_string())?;
    file.into_inner()
        .sync_all()
        .await
        .map_err(|e| e.to_string())?;
    Ok(WrittenAudio::Complete(Audio {
        path: staging.path().to_owned(),
        staging: Some(staging),
        provider: None,
        extension,
        mime,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::Catalogue;
    use axum::{
        Router,
        body::{Body, Bytes},
        http::{HeaderMap, Response as HttpResponse},
        routing::get,
    };
    use std::{
        convert::Infallible,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    #[test]
    fn only_invalid_audio_sources_are_switched_during_transfer() {
        for error in [
            "The audio server returned HTTP 404 Not Found",
            "The audio server returned HTTP 410 Gone",
            "Unsupported audio format",
            "The audio download is incomplete",
        ] {
            assert!(rejected_stream(error));
        }
        for error in [
            "The audio server returned HTTP 403 Forbidden",
            "No space left on device",
            "The download connection is not responding",
            "Audio exceeds the analysis staging limit",
        ] {
            assert!(!rejected_stream(error));
        }
    }

    async fn serve(
        handler: impl Fn(HeaderMap) -> HttpResponse<Body> + Clone + Send + Sync + 'static,
    ) -> (StreamInfo, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/audio",
            get(move |headers| {
                let handler = handler.clone();
                async move { handler(headers) }
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let stream = StreamInfo {
            url,
            headers: [
                ("rAnGe".into(), "bytes=4-5".into()),
                ("If-Range".into(), "\"old\"".into()),
                ("Accept-Encoding".into(), "gzip".into()),
                ("User-Agent".into(), "Resonance test".into()),
            ]
            .into(),
        };
        (stream, server)
    }

    fn chunked(body: &'static [u8]) -> Body {
        let chunks = body
            .chunks(2)
            .map(|chunk| Ok::<_, Infallible>(Bytes::from_static(chunk)));
        Body::from_stream(futures_util::stream::iter(chunks))
    }

    #[test]
    fn complete_content_range_must_cover_the_exact_object() {
        assert_eq!(full_content_range_length("bytes 0-9/10"), Some(10));
        assert_eq!(full_content_range_length("Bytes 0-0/1"), Some(1));
        for header in [
            "bytes 0-4/10",
            "bytes 3-9/10",
            "bytes 0-9/*",
            "bytes 0-10/10",
            "bytes 0-0/0",
            "bytes 0-18446744073709551615/1",
            "items 0-9/10",
        ] {
            assert_eq!(full_content_range_length(header), None, "{header}");
        }
    }

    #[tokio::test]
    async fn downloads_a_complete_chunked_range_with_original_audio_bytes() {
        let (stream, server) = serve(|headers| {
            assert_eq!(headers.get_all(RANGE).iter().count(), 1);
            assert_eq!(headers[RANGE], format!("bytes=0-{}", RANGE_BYTES - 1));
            assert_eq!(headers[ACCEPT_ENCODING], "identity");
            assert_eq!(headers["user-agent"], "Resonance test");
            assert!(!headers.contains_key(IF_RANGE));
            HttpResponse::builder()
                .status(StatusCode::PARTIAL_CONTENT)
                .header(CONTENT_RANGE, "bytes 0-9/10")
                .header(CONTENT_TYPE, "audio/mp4")
                .body(chunked(b"0123456789"))
                .unwrap()
        })
        .await;
        let root = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(root.path()).unwrap();
        let progress = std::sync::Mutex::new(Vec::new());
        let audio = download_audio(catalogue.storage(), &Client::new(), &stream, |value| {
            progress.lock().unwrap().push(value)
        })
        .await
        .unwrap();
        assert_eq!(audio.extension, "m4a");
        assert_eq!(audio.mime, "audio/mp4");
        assert_eq!(std::fs::read(audio.path).unwrap(), b"0123456789");
        assert!(progress.into_inner().unwrap().iter().any(Option::is_some));
        server.abort();
    }

    #[tokio::test]
    async fn handles_ignored_or_rejected_ranges_without_duplicate_downloads() {
        for (status, range, body, expected_requests) in [
            (StatusCode::OK, None, "complete", 1),
            (StatusCode::RANGE_NOT_SATISFIABLE, Some("bytes */8"), "", 2),
            (StatusCode::PARTIAL_CONTENT, Some("bytes 0-2/8"), "com", 2),
            (StatusCode::PARTIAL_CONTENT, Some("bytes 0-7/8"), "com", 2),
        ] {
            let count = Arc::new(AtomicUsize::new(0));
            let requests = count.clone();
            let (stream, server) = serve(move |headers| {
                if requests.fetch_add(1, Ordering::Relaxed) == 0 {
                    assert_eq!(headers[RANGE], "bytes=0-");
                    let mut response = HttpResponse::builder().status(status);
                    if let Some(range) = range {
                        response = response.header(CONTENT_RANGE, range);
                    }
                    return response.body(Body::from(body)).unwrap();
                }
                assert!(!headers.contains_key(RANGE));
                HttpResponse::new(Body::from("complete"))
            })
            .await;
            let requests = AudioRequests {
                client: &Client::new(),
                permit: None,
                stream: &stream,
            };
            let (response, size) = request_audio(&requests).await.unwrap();
            assert_eq!(size, Some(8));
            assert_eq!(response.bytes().await.unwrap(), "complete");
            assert_eq!(count.load(Ordering::Relaxed), expected_requests);
            server.abort();
        }
    }

    #[tokio::test]
    async fn forwards_forbidden_without_trying_another_range() {
        let count = Arc::new(AtomicUsize::new(0));
        let requests = count.clone();
        let (stream, server) = serve(move |_| {
            requests.fetch_add(1, Ordering::Relaxed);
            HttpResponse::builder()
                .status(StatusCode::FORBIDDEN)
                .body(Body::empty())
                .unwrap()
        })
        .await;
        let requests = AudioRequests {
            permit: None,
            client: &Client::new(),
            stream: &stream,
        };
        let error = request_audio(&requests).await.unwrap_err();
        assert!(error.contains("HTTP 403"));
        assert_eq!(count.load(Ordering::Relaxed), 1);
        server.abort();
    }

    #[tokio::test]
    async fn incomplete_or_oversized_bodies_leave_no_staged_audio() {
        let root = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(root.path()).unwrap();
        for (body, message) in [
            (b"short".as_slice(), "The audio download is incomplete"),
            (
                b"extra bytes".as_slice(),
                "The audio download exceeds the expected size",
            ),
        ] {
            let (stream, server) = serve(move |_| {
                HttpResponse::builder()
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(CONTENT_RANGE, "bytes 0-9/10")
                    .body(chunked(body))
                    .unwrap()
            })
            .await;
            let result = download_audio(catalogue.storage(), &Client::new(), &stream, |_| {}).await;
            assert_eq!(result.err().as_deref(), Some(message));
            assert_eq!(
                std::fs::read_dir(root.path().join("staging"))
                    .unwrap()
                    .count(),
                0
            );
            server.abort();
        }
    }

    #[tokio::test]
    async fn yields_to_search_then_resumes_validated_ranges_without_repeating_bytes() {
        use reqwest::header::{DATE, LAST_MODIFIED};
        const MODIFIED: &str = "Mon, 01 Jan 2024 00:00:00 GMT";
        const TOTAL: u64 = 2 * RANGE_BYTES + 3;

        let count = Arc::new(AtomicUsize::new(0));
        let requests = count.clone();
        let (stream, server) = serve(move |headers| {
            let index = requests.fetch_add(1, Ordering::Relaxed) as u64;
            let (start, end) = headers[RANGE]
                .to_str()
                .unwrap()
                .strip_prefix("bytes=")
                .unwrap()
                .split_once('-')
                .unwrap();
            let start = start.parse::<u64>().unwrap();
            let end = end.parse::<u64>().unwrap();
            assert!(end < TOTAL);
            if index == 0 {
                assert_eq!((start, end), (0, RANGE_BYTES - 1));
            }
            if index > 0 {
                assert_eq!(headers[IF_RANGE], MODIFIED);
            }
            HttpResponse::builder()
                .status(StatusCode::PARTIAL_CONTENT)
                .header(CONTENT_RANGE, format!("bytes {start}-{end}/{TOTAL}"))
                .header(CONTENT_TYPE, "audio/mp4")
                .header(LAST_MODIFIED, MODIFIED)
                .header(DATE, "Tue, 02 Jan 2024 00:00:00 GMT")
                .body(Body::from(
                    (start..=end).map(|byte| byte as u8).collect::<Vec<_>>(),
                ))
                .unwrap()
        })
        .await;

        let root = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(root.path()).unwrap();
        let resolver = YoutubeResolver::new(Default::default());
        let permit = resolver.youtube("download", Priority::Automatic).await;
        let mut search = Box::pin(resolver.youtube("search", Priority::Interactive));
        assert!(futures_util::poll!(&mut search).is_pending());
        let client = Client::new();
        let transfer = download_with_limit(
            catalogue.storage(),
            &client,
            &stream,
            |_| {},
            None,
            Some(&permit),
        );
        let interrupt = async {
            let _search = search.await;
            assert_eq!(count.load(Ordering::Relaxed), 1);
            tokio::task::yield_now().await;
            assert_eq!(count.load(Ordering::Relaxed), 1);
        };
        let (audio, ()) = tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(transfer, interrupt)
        })
        .await
        .unwrap();
        let audio = audio.unwrap();
        assert!(count.load(Ordering::Relaxed) >= 2);
        let bytes = std::fs::read(audio.path).unwrap();
        assert_eq!(bytes.len() as u64, TOTAL);
        assert!(
            bytes
                .iter()
                .enumerate()
                .all(|(index, byte)| *byte == index as u8)
        );
        server.abort();
    }

    #[tokio::test]
    async fn restarts_safely_if_a_later_range_changes_or_returns_a_complete_object() {
        use reqwest::header::ETAG;
        let total = RANGE_BYTES + 3;
        for replacement_is_complete in [false, true] {
            let count = Arc::new(AtomicUsize::new(0));
            let requests = count.clone();
            let (stream, server) = serve(move |headers| {
                let index = requests.fetch_add(1, Ordering::Relaxed);
                let builder = HttpResponse::builder().header(CONTENT_TYPE, "audio/mp4");
                match index {
                    0 => builder
                        .status(StatusCode::PARTIAL_CONTENT)
                        .header(
                            CONTENT_RANGE,
                            format!("bytes 0-{}/{total}", RANGE_BYTES - 1),
                        )
                        .header(ETAG, "\"original\"")
                        .body(Body::from(vec![0; RANGE_BYTES as usize]))
                        .unwrap(),
                    1 => {
                        assert_eq!(headers[RANGE], format!("bytes={RANGE_BYTES}-{}", total - 1));
                        assert_eq!(headers[IF_RANGE], "\"original\"");
                        if replacement_is_complete {
                            return builder.body(Body::from("replacement")).unwrap();
                        }
                        builder
                            .status(StatusCode::PARTIAL_CONTENT)
                            .header(
                                CONTENT_RANGE,
                                format!("bytes {RANGE_BYTES}-{}/{total}", total - 1),
                            )
                            .header(ETAG, "\"changed\"")
                            .body(Body::from("new"))
                            .unwrap()
                    }
                    2 if !replacement_is_complete => {
                        assert_eq!(headers[RANGE], "bytes=0-");
                        assert!(!headers.contains_key(IF_RANGE));
                        builder.body(Body::from("replacement")).unwrap()
                    }
                    _ => panic!("Unexpected request"),
                }
            })
            .await;
            let root = tempfile::tempdir().unwrap();
            let catalogue = Catalogue::new(root.path()).unwrap();
            let audio = download_audio(catalogue.storage(), &Client::new(), &stream, |_| {})
                .await
                .unwrap();
            assert_eq!(std::fs::read(&audio.path).unwrap(), b"replacement");
            assert_eq!(
                count.load(Ordering::Relaxed),
                if replacement_is_complete { 2 } else { 3 }
            );
            assert_eq!(
                std::fs::read_dir(root.path().join("staging"))
                    .unwrap()
                    .count(),
                1
            );
            drop(audio);
            assert_eq!(
                std::fs::read_dir(root.path().join("staging"))
                    .unwrap()
                    .count(),
                0
            );
            server.abort();
        }
    }
}
