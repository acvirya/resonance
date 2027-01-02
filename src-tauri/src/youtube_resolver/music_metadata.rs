//! Anonymous YouTube Music metadata. Exact video identity is required; never guess another recording.
use super::{Operation, Provider, YoutubeResolver, parse_youtube_results, video_url};
use crate::models::Track;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

pub struct MusicMetadata {
    scheduler: super::scheduler::Scheduler,
    client: reqwest::Client,
    endpoint: String,
    cache: Mutex<HashMap<String, (Instant, Track)>>,
}
impl MusicMetadata {
    pub(super) fn new(scheduler: super::scheduler::Scheduler) -> Self {
        Self {
            scheduler,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(12))
                .build()
                .expect("HTTP client"),
            endpoint: "https://music.youtube.com/youtubei/v1/".into(),
            cache: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(endpoint: String) -> Self {
        Self {
            endpoint,
            ..Self::new(Default::default())
        }
    }

    pub(super) async fn fetch(
        &self,
        id: &str,
        resolver: &YoutubeResolver,
    ) -> Result<Track, String> {
        video_url(id)?;
        if let Some((added, track)) = self.cache.lock().map_err(|e| e.to_string())?.get(id)
            && added.elapsed() < Duration::from_secs(900)
        {
            return Ok(track.clone());
        }
        let _permit = resolver
            .youtube("youtube.metadata", super::scheduler::Priority::Automatic)
            .await;
        let result = self.fetch_music(id).await;
        let track = match result {
            Ok(track) => track,
            Err(first) => resolver
                .policy
                .run(Operation::Metadata, |provider| async move {
                    match provider {
                        Provider::YtDlp => resolver.music_details(id).await,
                        Provider::Newpipe => {
                            parse_music_next(&resolver.bridge("metadata", &[id]).await?, id)
                        }
                    }
                })
                .await
                .map_err(|error| format!("Metadata YouTube Music: {first}; {error}"))?,
        };
        self.remember(id, track)
    }

    fn remember(&self, id: &str, track: Track) -> Result<Track, String> {
        let mut cache = self.cache.lock().map_err(|e| e.to_string())?;
        cache.retain(|_, (time, _)| time.elapsed() < Duration::from_secs(900));
        if cache.len() >= 128
            && let Some(oldest) = cache
                .iter()
                .min_by_key(|(_, (time, _))| *time)
                .map(|(key, _)| key.clone())
        {
            cache.remove(&oldest);
        }
        cache.insert(id.into(), (Instant::now(), track.clone()));
        Ok(track)
    }
    async fn fetch_music(&self, id: &str) -> Result<Track, String> {
        let body = json!({"videoId":id,"isAudioOnly":true});
        parse_music_next(&self.request("next", body, None).await?, id)
    }

    pub(crate) async fn browse(&self, body: Value) -> Result<Value, String> {
        serde_json::from_str(&self.request("browse", body, None).await?).map_err(|e| e.to_string())
    }

    pub(super) async fn request(
        &self,
        action: &str,
        mut body: Value,
        continuation: Option<&str>,
    ) -> Result<String, String> {
        body["context"] = json!({"client":{"clientName":"WEB_REMIX","clientVersion":"1.20261109.01.00","hl":"en","gl":"US"}});
        let mut url = reqwest::Url::parse(&format!("{}{action}?prettyPrint=false", self.endpoint))
            .map_err(|e| e.to_string())?;
        if let Some(token) = continuation {
            url.query_pairs_mut()
                .append_pair("ctoken", token)
                .append_pair("continuation", token);
        }
        let mut response = self
            .client
            .post(url)
            .header("Content-Type", "application/json")
            .header("User-Agent", "Mozilla/5.0")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        self.scheduler.observe_response(&response);
        response = response
            .error_for_status()
            .map_err(|e| e.without_url().to_string())?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err("The YouTube Music response is too large".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }
}
pub(crate) fn text(value: &Value) -> String {
    value["runs"]
        .as_array()
        .map(|runs| {
            runs.iter()
                .filter_map(|r| r["text"].as_str())
                .collect::<String>()
        })
        .or_else(|| value["simpleText"].as_str().map(String::from))
        .unwrap_or_default()
}
fn selected<'a>(value: &'a Value, id: &str) -> Option<&'a Value> {
    if let Some(item) = value.get("playlistPanelVideoRenderer")
        && item["videoId"] == id
    {
        return Some(item);
    }
    match value {
        Value::Object(map) => map.values().find_map(|v| selected(v, id)),
        Value::Array(items) => items.iter().find_map(|v| selected(v, id)),
        _ => None,
    }
}
fn parse_music_next(json: &str, id: &str) -> Result<Track, String> {
    video_url(id)?;
    let value: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let item = selected(&value, id).ok_or("The track is unavailable on YouTube Music")?;
    parse_youtube_results(
        &json!({"entries":[music_track_entry(item)]}).to_string(),
        true,
    )?
    .pop()
    .ok_or_else(|| "YouTube Music metadata is incomplete".into())
}

pub(super) fn music_track_entry(item: &Value) -> Value {
    let mut artists = Vec::new();
    let mut album = None;
    for byline in ["longBylineText", "shortBylineText"] {
        if let Some(runs) = item[byline]["runs"].as_array() {
            for run in runs {
                let page = &run["navigationEndpoint"]["browseEndpoint"];
                let kind = page["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]["pageType"].as_str().unwrap_or("");
                let name = run["text"].as_str().unwrap_or("").trim();
                if name.is_empty() {
                    continue;
                }
                if kind == "MUSIC_PAGE_TYPE_ARTIST" {
                    if !artists.contains(&name) {
                        artists.push(name);
                    }
                } else if kind == "MUSIC_PAGE_TYPE_ALBUM"
                    || page["browseId"]
                        .as_str()
                        .is_some_and(|s| s.starts_with("MPRE"))
                {
                    album = Some(name.to_owned());
                }
            }
        }
    }
    let duration = text(&item["lengthText"])
        .split(':')
        .try_fold(0_f64, |sum, part| {
            part.parse::<f64>().map(|n| sum * 60. + n)
        })
        .unwrap_or(0.);
    let artist = artists.join(", ");
    let title = text(&item["title"]);
    json!({"id":item["videoId"],"title":title,"track":title,"artist":artist,"album":album,"duration":duration,"thumbnails":item["thumbnail"]["thumbnails"]})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn channel_byline_is_not_music_artist_metadata() {
        let fixture = json!({"playlistPanelVideoRenderer":{
            "videoId":"abcdefghijk", "title":{"simpleText":"Music Title"},
            "shortBylineText":{"simpleText":"Uploader Name"},
            "longBylineText":{"runs":[{"text":"Uploader Name","navigationEndpoint":{
                "browseEndpoint":{"browseId":"UCchannel"}}}]}
        }});
        let track = parse_music_next(&fixture.to_string(), "abcdefghijk").unwrap();
        assert!(track.artist.is_none());
        assert_eq!(track.title, "Music Title");
        assert_eq!(track.raw_title.as_deref(), Some("Music Title"));
        assert!(track.music_metadata);
    }
    #[tokio::test]
    async fn reads_exact_music_identity_and_shares_the_cache_across_resolver_clones() {
        use crate::youtube_resolver::Tools;
        use axum::{Router, routing::post};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let fixture = include_str!("../../tests/fixtures/music-next.json");
        let track = parse_music_next(fixture, "abcdefghijk").unwrap();
        assert_eq!(track.title, "Music Title");
        assert_eq!(track.album.as_deref(), Some("Music Album"));
        assert_eq!(track.artist.as_deref(), Some("Artist One, Artist Two"));
        assert_eq!(track.duration, 183.);
        assert!(parse_music_next(fixture, "different__").is_err());
        let count = Arc::new(AtomicUsize::new(0));
        let server_count = count.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    "/next",
                    post(move || {
                        server_count.fetch_add(1, Ordering::SeqCst);
                        async move { fixture }
                    }),
                ),
            )
            .await
            .unwrap();
        });
        let resolver = YoutubeResolver::new(Tools::external("missing".into(), "missing".into()))
            .with_music_endpoint(endpoint);
        assert_eq!(
            resolver.music_metadata("abcdefghijk").await.unwrap().id,
            track.id
        );
        assert_eq!(
            resolver
                .clone()
                .music_metadata("abcdefghijk")
                .await
                .unwrap()
                .id,
            track.id
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        server.abort();
    }
}
