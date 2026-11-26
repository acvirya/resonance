use crate::{
    media_storage::{Asset, MediaStorage, cache::audio_extension},
    youtube_resolver::{
        StreamInfo, YoutubeResolver, full_content_range_length, stream_redirect_policy,
    },
};
use futures_util::StreamExt;
use reqwest::{
    Client, Response, StatusCode,
    header::{ACCEPT_ENCODING, CONTENT_RANGE, CONTENT_TYPE, IF_RANGE, RANGE},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::io::{AsyncWriteExt, BufWriter};

pub(super) struct Audio {
    pub(super) staging: Option<tempfile::NamedTempFile>,
    pub(super) path: PathBuf,
    pub(super) extension: String,
    pub(super) mime: String,
}

pub(super) async fn obtain_audio(
    storage: &MediaStorage,
    resolver: &YoutubeResolver,
    youtube_id: &str,
    existing: Option<(Asset, PathBuf)>,
    progress: impl Fn(Option<f64>),
) -> Result<Audio, String> {
    // Promote a complete cache object in place, even if caching has since been disabled.
    if let Some((asset, path)) = existing {
        return Ok(Audio {
            staging: None,
            path,
            extension: asset.extension,
            mime: asset.content_type,
        });
    }
    let (_, stream) = resolver
        .resolve_with_provider(youtube_id, None, true)
        .await?;
    let client = Client::builder()
        .redirect(stream_redirect_policy())
        .build()
        .map_err(|e| e.to_string())?;
    download_audio(storage, &client, &stream, progress).await
}

async fn request_audio(
    client: &Client,
    stream: &StreamInfo,
) -> Result<(Response, Option<u64>), String> {
    let send = |use_range| {
        let mut request = client.get(&stream.url).header(ACCEPT_ENCODING, "identity");
        for (name, value) in &stream.headers {
            if ![RANGE, IF_RANGE, ACCEPT_ENCODING]
                .iter()
                .any(|header| header.as_str().eq_ignore_ascii_case(name))
            {
                request = request.header(name, value);
            }
        }
        if use_range {
            request = request.header(RANGE, "bytes=0-");
        }
        request.send()
    };

    // YouTube can serve the same audio faster with a Range request. An open-ended
    // range transfers the full object without adding parallel requests per track.
    let response = send(true).await.map_err(|e| e.to_string())?;
    match full_audio_size(&response) {
        Ok(size) => Ok((response, size)),
        Err(_)
            if matches!(
                response.status(),
                StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE
            ) =>
        {
            drop(response);
            let response = send(false).await.map_err(|e| e.to_string())?;
            let size = full_audio_size(&response)?;
            Ok((response, size))
        }
        Err(error) => Err(error),
    }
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

async fn download_audio(
    storage: &MediaStorage,
    client: &Client,
    stream: &StreamInfo,
    progress: impl Fn(Option<f64>),
) -> Result<Audio, String> {
    const SPACE_CHECK_BYTES: u64 = 8 * 1024 * 1024;
    let (response, expected) = request_audio(client, stream).await?;
    storage.ensure_space(expected.unwrap_or(SPACE_CHECK_BYTES).saturating_mul(2))?;
    let mime = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|header| header.to_str().ok())
        .unwrap_or("audio/webm")
        .to_owned();
    let extension = audio_extension(&mime)
        .ok_or("Unsupported audio format")?
        .to_owned();
    let staging = storage.run(|media| media.stage()).await?;
    let file = tokio::fs::File::from_std(staging.reopen().map_err(|e| e.to_string())?);
    let mut file = BufWriter::with_capacity(128 * 1024, file);
    let mut chunks = response.bytes_stream();
    let mut written = 0u64;
    let mut last_progress = Instant::now() - Duration::from_secs(1);
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(30), chunks.next())
        .await
        .map_err(|_| "The download connection is not responding")?
    {
        let chunk = chunk.map_err(|e| e.to_string())?;
        let total = written + chunk.len() as u64;
        if expected.is_some_and(|size| total > size) {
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
    if written == 0 || expected.is_some_and(|n| n != written) {
        return Err("The audio download is incomplete".into());
    }
    file.flush().await.map_err(|e| e.to_string())?;
    file.into_inner()
        .sync_all()
        .await
        .map_err(|e| e.to_string())?;
    Ok(Audio {
        path: staging.path().to_owned(),
        staging: Some(staging),
        extension,
        mime,
    })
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
            assert_eq!(headers[RANGE], "bytes=0-");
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
            let (response, size) = request_audio(&Client::new(), &stream).await.unwrap();
            assert_eq!(size, Some(8));
            assert_eq!(response.bytes().await.unwrap(), "complete");
            assert_eq!(count.load(Ordering::Relaxed), expected_requests);
            server.abort();
        }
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
}
