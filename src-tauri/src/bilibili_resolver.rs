//! Direct-video lookup and audio resolution for Explore previews.
use crate::{
    diagnostics::measured,
    media_stream::{StreamInfo, StreamOrigin, in_domain, is_default_https},
    models::{AudioSource, Track},
    online_tools::capture,
};
use reqwest::Url;
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

#[cfg(all(windows, feature = "test-tools"))]
pub mod login_probe;

pub struct BilibiliResolver {
    yt_dlp: PathBuf,
}

impl BilibiliResolver {
    pub fn new(yt_dlp: PathBuf) -> Self {
        Self { yt_dlp }
    }

    pub(crate) async fn inspect(&self, id: &str) -> Result<Track, String> {
        measured("yt-dlp", "bilibili-lookup", async {
            let value = self.extract(id).await?;
            StreamOrigin::Bilibili.parse(&value)?;
            let title = text(&value["title"]).ok_or("Bilibili did not return a video title")?;
            let cover_url = text(&value["thumbnail"]).filter(|src| {
                Url::parse(src).is_ok_and(|url| {
                    is_default_https(&url)
                        && url
                            .host_str()
                            .is_some_and(|host| in_domain(host, "hdslb.com"))
                })
            });
            Ok(Track {
                id: format!("bilibili:{id}"),
                source: AudioSource::Bilibili,
                raw_title: Some(title.clone()),
                title,
                artist: text(&value["artist"]),
                duration: value["duration"]
                    .as_f64()
                    .filter(|s| *s > 0.0)
                    .unwrap_or(0.0),
                cover_url,
                format: Some("m4a".into()),
                in_library: false,
                downloaded: false,
                music_metadata: false,
                music_metadata_resolved: false,
                music_title_available: None,
                metadata: None,
                album: None,
                file_path: None,
                youtube_id: None,
                bitrate: None,
                file_size: None,
                has_embedded_cover: None,
                is_favorite: None,
                play_count: None,
                date_added: None,
            })
        })
        .await
    }

    pub(crate) async fn resolve(&self, id: &str) -> Result<StreamInfo, String> {
        measured("yt-dlp", "bilibili-stream", async {
            StreamOrigin::Bilibili.parse(&self.extract(id).await?)
        })
        .await
    }

    async fn extract(&self, id: &str) -> Result<Value, String> {
        self.extract_with_args(id, &[]).await
    }

    async fn extract_with_args(&self, id: &str, session_args: &[String]) -> Result<Value, String> {
        validate_id(id)?;
        let url = format!("https://www.bilibili.com/video/{id}/");
        let args = [
            "--ignore-config", "--no-plugin-dirs", "--no-warnings", "--no-playlist",
            "--socket-timeout", "10", "--retries", "0", "--extractor-retries", "0",
            "--format", "bestaudio[ext=m4a][protocol=https]", "--skip-download",
            "--output-na-placeholder", "null", "--print",
            "{\"extractor\":%(extractor_key)j,\"id\":%(id)j,\"title\":%(title)j,\"artist\":%(artist)j,\"duration\":%(duration)j,\"thumbnail\":%(thumbnail)j,\"url\":%(url)j,\"http_headers\":%(http_headers)j}",
        ].map(str::to_owned);
        let target = ["--".to_owned(), url];
        let args = args.iter().chain(session_args).chain(&target);
        let output = capture(&self.yt_dlp, args, None, Duration::from_secs(25))
            .await
            .map_err(|error| message(&error))?;
        parse_output(&output, id)
    }
}

pub(crate) fn link_video_id(query: &str) -> Result<Option<String>, String> {
    let Ok(url) = Url::parse(query.trim()) else {
        return Ok(None);
    };
    if !matches!(
        url.host_str(),
        Some("bilibili.com" | "www.bilibili.com" | "m.bilibili.com")
    ) {
        return Ok(None);
    }
    if !is_default_https(&url) {
        return Err("Use a secure, direct Bilibili video URL".into());
    }
    let path = url.path().strip_suffix('/').unwrap_or(url.path());
    let id = path
        .strip_prefix("/video/")
        .or_else(|| path.strip_prefix("/en/video/"))
        .ok_or("Use a direct Bilibili video URL with a BV ID")?;
    validate_id(id)?;
    if url
        .query_pairs()
        .any(|(key, value)| key == "p" && value != "1")
    {
        return Err(
            "The Bilibili preview plays the first part of a video. Use the main video URL.".into(),
        );
    }
    Ok(Some(id.into()))
}

fn validate_id(id: &str) -> Result<(), String> {
    match id.strip_prefix("BV") {
        Some(suffix) if suffix.len() == 10 && suffix.bytes().all(|c| c.is_ascii_alphanumeric()) => {
            Ok(())
        }
        _ => Err("Invalid Bilibili video ID".into()),
    }
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn parse_output(output: &str, id: &str) -> Result<Value, String> {
    // --print emits one JSON record per entry. The first part can have a `_p1` suffix.
    let line = output
        .lines()
        .find(|line| !line.trim().is_empty())
        .ok_or("Bilibili returned no audio")?;
    let value: Value = serde_json::from_str(line).map_err(|_| "Invalid Bilibili response")?;
    if value["extractor"] != "BiliBili" || (value["id"] != id && value["id"] != format!("{id}_p1"))
    {
        return Err("Bilibili returned a different video".into());
    }
    Ok(value)
}

fn message(error: &str) -> String {
    if error.contains("HTTP Error 412") {
        "Bilibili refused the request (HTTP 412). Try again later or try another public video."
            .into()
    } else if error.contains("Requested format is not available") {
        "Bilibili did not provide a compatible audio stream for this video.".into()
    } else if error.contains("Could not start") {
        "The bundled yt-dlp executable could not start.".into()
    } else if error.contains("timed out") {
        "The Bilibili request timed out.".into()
    } else {
        // Tool errors can include temporary URLs, headers, and local paths.
        "Could not load audio from this Bilibili video. Check the connection and whether the video is public.".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires the bundled yt-dlp and access to Bilibili"]
    async fn live_bilibili_audio_reaches_the_playback_proxy() {
        let resolver = BilibiliResolver::new(crate::youtube_resolver::Tools::default().yt_dlp);
        let id = link_video_id("https://www.bilibili.com/en/video/BV1b4KPeYE5J/")
            .unwrap()
            .unwrap();
        let track = resolver
            .inspect(&id)
            .await
            .expect("Bilibili preview lookup");
        assert!(track.duration > 0.0);
        let stream = resolver
            .resolve(&id)
            .await
            .expect("Bilibili audio resolution");
        let url = crate::playback::proxy::StreamProxy::start()
            .unwrap()
            .register_bilibili(stream)
            .unwrap();
        let response = reqwest::Client::new()
            .get(url)
            .header("range", "bytes=0-1023")
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()["content-type"], "audio/mp4");
        assert_eq!(response.bytes().await.unwrap().len(), 1024);
    }

    #[test]
    fn canonicalizes_a_localized_url_and_validates_video_and_part() {
        for link in [
            "https://www.bilibili.com/en/video/BV1b4KPeYE5J/",
            "https://bilibili.com/video/BV1b4KPeYE5J?p=1&share=elsewhere",
            "https://m.bilibili.com/video/BV1b4KPeYE5J/",
        ] {
            assert_eq!(
                link_video_id(link).unwrap().as_deref(),
                Some("BV1b4KPeYE5J")
            );
        }
        for link in [
            "http://www.bilibili.com/video/BV1b4KPeYE5J/",
            "https://www.bilibili.com/video/BV1b4KPeYE5J/?p=2",
            "https://www.bilibili.com/video/BV1b4KPeYE5J/extra",
            "https://www.bilibili.com/video/%42V1b4KPeYE5J/",
            "https://www.bilibili.com/bangumi/play/example",
        ] {
            assert!(link_video_id(link).is_err(), "{link}");
        }
        assert_eq!(
            link_video_id("https://bilibili.com.example.org/video/BV1b4KPeYE5J/").unwrap(),
            None
        );
        assert_eq!(link_video_id("search keywords").unwrap(), None);
    }

    #[test]
    fn accepts_only_the_video_or_its_first_part_from_the_bilibili_extractor() {
        let id = "BV1b4KPeYE5J";
        for (extractor, returned, expected) in [
            ("BiliBili", id, true),
            ("BiliBili", "BV1b4KPeYE5J_p1", true),
            ("BiliBili", "BV1b4KPeYE5J_p2", false),
            ("Generic", id, false),
        ] {
            let output = serde_json::json!({"extractor": extractor, "id": returned}).to_string();
            assert_eq!(parse_output(&output, id).is_ok(), expected);
        }
        assert!(message("HTTP Error 412: Precondition Failed").contains("HTTP 412"));
    }
}
