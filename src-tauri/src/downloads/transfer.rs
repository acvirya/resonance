use crate::{
    media_storage::{Asset, MediaStorage, cache::audio_extension},
    youtube_resolver::{YoutubeResolver, stream_redirect_policy},
};
use futures_util::StreamExt;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::io::AsyncWriteExt;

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
    let client = reqwest::Client::builder()
        .redirect(stream_redirect_policy())
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client.get(&stream.url);
    for (name, value) in stream.headers {
        request = request.header(name, value);
    }
    let response = request
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    const SPACE_CHECK_BYTES: u64 = 8 * 1024 * 1024;
    let expected = response.content_length();
    storage.ensure_space(expected.unwrap_or(SPACE_CHECK_BYTES).saturating_mul(2))?;
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|header| header.to_str().ok())
        .unwrap_or("audio/webm")
        .to_owned();
    let extension = audio_extension(&mime)
        .ok_or("Unsupported audio format")?
        .to_owned();
    let staging = storage.run(|media| media.stage()).await?;
    let mut file = tokio::fs::File::from_std(staging.reopen().map_err(|e| e.to_string())?);
    let mut chunks = response.bytes_stream();
    let mut written = 0u64;
    let mut last_progress = Instant::now() - Duration::from_secs(1);
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(30), chunks.next())
        .await
        .map_err(|_| "The download connection is not responding")?
    {
        let chunk = chunk.map_err(|e| e.to_string())?;
        let total = written + chunk.len() as u64;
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
    file.flush().await.map_err(|e| e.to_string())?;
    file.sync_all().await.map_err(|e| e.to_string())?;
    drop(file);
    if written == 0 || expected.is_some_and(|n| n != written) {
        return Err("The audio download is incomplete".into());
    }
    Ok(Audio {
        path: staging.path().to_owned(),
        staging: Some(staging),
        extension,
        mime,
    })
}
