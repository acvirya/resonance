//! Bundled extractors, with no API key or official Data API.
pub mod artists;

use crate::models::{AudioSource, Track};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
    time::Duration,
};
use tauri::Emitter;
use tokio::{
    process::Command,
    sync::{Semaphore, watch},
};

#[derive(Clone)]
pub struct Tools {
    pub yt_dlp: PathBuf,
    pub ffmpeg: PathBuf,
    pub runtime: Option<PathBuf>,
    pub newpipe_root: Option<PathBuf>,
}
impl Default for Tools {
    fn default() -> Self {
        Self::bundled(&Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/online"))
    }
}

pub(crate) fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    command
}

// Java also derives java.dll's location from its executable path. Keep Windows
// extended-length syntax out of both the launcher path and its classpath.
fn java_root(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        let prefix: Vec<u16> = r"\\?\".encode_utf16().collect();
        let unc: Vec<u16> = r"\\?\UNC\".encode_utf16().collect();
        let normalized = if wide.starts_with(&unc) {
            [vec![92, 92], wide[unc.len()..].to_vec()].concat()
        } else if wide.starts_with(&prefix) {
            wide[prefix.len()..].to_vec()
        } else {
            wide
        };
        PathBuf::from(std::ffi::OsString::from_wide(&normalized))
    }
    #[cfg(not(windows))]
    path.to_owned()
}

impl Tools {
    /// All paths are anchored to application resources, never the user's working directory/PATH.
    pub fn bundled(root: &Path) -> Self {
        Self {
            yt_dlp: root.join("yt-dlp.exe"),
            ffmpeg: root.join("ffmpeg.exe"),
            runtime: Some(root.join("deno.exe")),
            newpipe_root: Some(root.to_owned()),
        }
    }
    pub fn external(yt_dlp: PathBuf, ffmpeg: PathBuf) -> Self {
        Self {
            yt_dlp,
            ffmpeg,
            runtime: None,
            newpipe_root: None,
        }
    }
    pub(crate) fn runtime_args(&self) -> Vec<String> {
        strings(&[
            "--js-runtimes",
            &self
                .runtime
                .as_ref()
                .map(|p| format!("deno:{}", p.display()))
                .unwrap_or("node".into()),
        ])
    }
    async fn capture(&self, program: &Path, args: &[String]) -> Result<String, String> {
        self.capture_in(program, args, None).await
    }
    async fn capture_in(
        &self,
        program: &Path,
        args: &[String],
        directory: Option<&Path>,
    ) -> Result<String, String> {
        let runtime = if program == self.yt_dlp {
            self.runtime_args()
        } else {
            Vec::new()
        };
        let mut child = command(program);
        child.args(runtime).args(args);
        if let Some(directory) = directory {
            child.current_dir(directory);
        }
        let output = tokio::time::timeout(Duration::from_secs(90), child.output())
            .await
            .map_err(|_| "The process timed out after 90 seconds".to_owned())?
            .map_err(|e| {
                format!(
                    "Could not start the bundled tool {}: {e}.",
                    program.display()
                )
            })?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(2000)
                .collect());
        }
        if output.stdout.len() > 8 * 1024 * 1024 {
            return Err("The metadata response is too large".into());
        }
        String::from_utf8(output.stdout).map_err(|e| e.to_string())
    }

    pub async fn search(&self, query: &str, music: bool) -> Result<Vec<Track>, String> {
        let query = search_query(query)?;
        fallback(None, |provider| async move {
            crate::diagnostics::measured(
                provider.name(),
                if music {
                    "search-music"
                } else {
                    "search-video"
                },
                async {
                    match provider {
                        Provider::YtDlp => self.search_primary(query, music).await,
                        Provider::Newpipe => parse_search(
                            &self
                                .bridge("search", &[query, if music { "music" } else { "videos" }])
                                .await?,
                        ),
                    }
                },
            )
            .await
        })
        .await
        .map(|(_, tracks)| tracks)
    }

    /// Search both catalogs concurrently; one unavailable catalog must not hide
    /// the other's results. Prefer Music's song titles when video IDs overlap.
    pub async fn search_all(&self, query: &str) -> Result<Vec<Track>, String> {
        let (music, videos) = tokio::join!(self.search(query, true), self.search(query, false));
        merge_search(music, videos)
    }

    async fn search_primary(&self, query: &str, music: bool) -> Result<Vec<Track>, String> {
        let target = if music {
            let mut url = reqwest::Url::parse("https://music.youtube.com/search").unwrap();
            url.query_pairs_mut().append_pair("q", query);
            url.to_string()
        } else {
            format!("ytsearch20:{query}")
        };
        let mut args = base_args();
        args.extend(strings(&[
            "--flat-playlist",
            "--playlist-end",
            "20",
            "--dump-single-json",
            "--",
            &target,
        ]));
        parse_search(&self.capture(&self.yt_dlp, &args).await?)
    }

    pub async fn resolve(&self, id: &str) -> Result<StreamInfo, String> {
        self.resolve_with_provider(id, None, false)
            .await
            .map(|(_, stream)| stream)
    }
    pub async fn resolve_with_provider(
        &self,
        id: &str,
        excluded: Option<Provider>,
        probe: bool,
    ) -> Result<(Provider, StreamInfo), String> {
        video_url(id)?;
        race_providers(excluded, |provider| async move {
            crate::diagnostics::measured(provider.name(), "resolve", async {
                let mut stream = match provider {
                    Provider::YtDlp => self.resolve_primary(id).await?,
                    Provider::Newpipe => parse_stream(&self.bridge("resolve", &[id]).await?)?,
                };
                if probe {
                    probe_stream(&mut stream).await?;
                }
                Ok(stream)
            })
            .await
        })
        .await
    }
    pub(crate) async fn bridge(
        &self,
        operation: &str,
        arguments: &[&str],
    ) -> Result<String, String> {
        let root = java_root(
            self.newpipe_root
                .as_ref()
                .ok_or("NewPipe is not bundled with this adapter")?,
        );
        // Tauri can return Windows verbatim paths (\\?\). Java's class loader
        // cannot resolve those paths, even though Windows can launch java.exe.
        // Anchor the process to the bundle and use a relative Java classpath.
        let classpath = std::env::join_paths([Path::new("newpipe"), Path::new("newpipe/lib/*")])
            .map_err(|e| e.to_string())?;
        let mut args = strings(&[
            "-Xmx128m",
            "-cp",
            &classpath.to_string_lossy(),
            "ResonanceBridge",
            operation,
        ]);
        // The Windows Java 17 launcher decodes arguments using the system code page.
        let search = matches!(operation, "search" | "search-artists");
        args.extend(arguments.iter().enumerate().map(|(index, argument)| {
            if search && index == 0 {
                STANDARD.encode(argument)
            } else {
                argument.to_string()
            }
        }));
        self.capture_in(&root.join("jre/bin/java.exe"), &args, Some(&root))
            .await
    }
    async fn resolve_primary(&self, id: &str) -> Result<StreamInfo, String> {
        let url = video_url(id)?;
        let mut args = base_args();
        args.extend(strings(&[
            "--no-playlist",
            "--format",
            "bestaudio[ext=m4a][protocol=https]/bestaudio[protocol=https]",
            "--skip-download",
            "--print",
            r#"{"url":%(url)j,"http_headers":%(http_headers)j}"#,
            "--",
            &url,
        ]));
        parse_stream(&self.capture(&self.yt_dlp, &args).await?)
    }

    pub(crate) async fn video_text(&self, id: &str) -> Result<VideoText, String> {
        let url = video_url(id)?;
        let mut args = base_args();
        args.extend(self.runtime_args());
        args.extend(strings(&[
            "--no-playlist",
            "--skip-download",
            "--ignore-no-formats-error",
            "--output-na-placeholder",
            "null",
            "--print",
            r#"{"id":%(id)j,"title":%(title)j,"description":%(description)j}"#,
            "--",
            &url,
        ]));
        let first = match self.capture(&self.yt_dlp, &args).await {
            Ok(value) => parse_video_text(&value, id),
            Err(error) => Err(error),
        };
        match first {
            Ok(text) => Ok(text),
            Err(first) => {
                let second = self.bridge("video-text", &[id]).await;
                second
                    .and_then(|value| parse_video_text(&value, id))
                    .map_err(|second| format!("yt-dlp: {first}; NewPipe: {second}"))
            }
        }
    }

    pub async fn music_details(&self, id: &str) -> Result<Track, String> {
        crate::diagnostics::measured("yt-dlp", "metadata-music", async {
            video_url(id)?;
            let mut args = base_args();
            args.extend(strings(&[
                "--no-playlist",
                "--skip-download",
                "--dump-single-json",
                "--",
                &format!("https://music.youtube.com/watch?v={id}"),
            ]));
            let value: Value = serde_json::from_str(&self.capture(&self.yt_dlp, &args).await?)
                .map_err(|e| e.to_string())?;
            if value["id"] != id {
                return Err("YouTube Music metadata belongs to a different video".into());
            }
            parse_youtube_results(&serde_json::json!({"entries":[value]}).to_string(), true)?
                .pop()
                .ok_or_else(|| "YouTube Music metadata is incomplete".into())
        })
        .await
    }

    pub async fn diagnostics(&self) -> ToolStatus {
        let version = strings(&["--version"]);
        let ffmpeg_version = strings(&["-version"]);
        let (yt_dlp, ffmpeg, newpipe) = tokio::join!(
            self.capture(&self.yt_dlp, &version),
            self.capture(&self.ffmpeg, &ffmpeg_version),
            self.bridge("version", &[]),
        );
        ToolStatus {
            yt_dlp: yt_dlp.map(|s| s.lines().next().unwrap_or("").to_owned()),
            ffmpeg: ffmpeg.map(|s| s.lines().next().unwrap_or("").to_owned()),
            newpipe: newpipe.map(|s| s.trim().into()),
        }
    }
}

pub fn merge_search(
    music: Result<Vec<Track>, String>,
    videos: Result<Vec<Track>, String>,
) -> Result<Vec<Track>, String> {
    match (music, videos) {
        (Err(music), Err(videos)) => Err(format!("YouTube Music: {music}\nYouTube: {videos}")),
        (music, videos) => {
            let mut seen = HashSet::new();
            Ok(music
                .unwrap_or_default()
                .into_iter()
                .chain(videos.unwrap_or_default())
                .filter(|track| seen.insert(track.id.clone()))
                .collect())
        }
    }
}

pub fn parse_stream(json: &str) -> Result<StreamInfo, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let url = value["url"]
        .as_str()
        .ok_or("No audio stream is available")?
        .to_owned();
    validate_stream_url(&url)?;
    let mut headers = HashMap::new();
    for name in ["User-Agent", "Referer", "Origin", "Accept-Language"] {
        if let Some(value) = value["http_headers"][name].as_str() {
            headers.insert(name.into(), value.into());
        }
    }
    if headers.values().any(|v: &String| v.contains(['\r', '\n'])) {
        return Err("Invalid audio stream header".into());
    }
    Ok(StreamInfo { url, headers })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    YtDlp,
    Newpipe,
}
impl Provider {
    fn name(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp",
            Self::Newpipe => "newpipe",
        }
    }
}

/// Each operation tries both independent extractors; cancellation is handled by the caller.
pub async fn fallback<T, F, Fut>(
    excluded: Option<Provider>,
    mut operation: F,
) -> Result<(Provider, T), String>
where
    F: FnMut(Provider) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let mut errors = Vec::new();
    for provider in [Provider::YtDlp, Provider::Newpipe] {
        if excluded == Some(provider) {
            continue;
        }
        match operation(provider).await {
            Ok(value) => return Ok((provider, value)),
            Err(error) => errors.push(format!(
                "{provider:?}: {}",
                error.chars().take(1000).collect::<String>()
            )),
        }
    }
    Err(format!(
        "The audio source is unavailable. {}",
        errors.join("; ")
    ))
}

/// Start both extractors together. An early error cannot beat a later success;
/// dropping the losing future also kills its subprocess (kill_on_drop).
pub async fn race_providers<T, F, Fut>(
    excluded: Option<Provider>,
    mut operation: F,
) -> Result<(Provider, T), String>
where
    F: FnMut(Provider) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    if let Some(excluded) = excluded {
        let provider = if excluded == Provider::YtDlp {
            Provider::Newpipe
        } else {
            Provider::YtDlp
        };
        return operation(provider).await.map(|value| (provider, value));
    }
    let primary = operation(Provider::YtDlp);
    let backup = operation(Provider::Newpipe);
    tokio::pin!(primary, backup);
    let (first_provider, first, second) = tokio::select! {
        result = &mut primary => (Provider::YtDlp, result, &mut backup),
        result = &mut backup => (Provider::Newpipe, result, &mut primary),
    };
    match first {
        Ok(value) => Ok((first_provider, value)),
        Err(first) => {
            let other = if first_provider == Provider::YtDlp {
                Provider::Newpipe
            } else {
                Provider::YtDlp
            };
            second.await.map(|value| (other, value)).map_err(|second| {
                format!(
                    "The audio source is unavailable. {first_provider:?}: {}; {other:?}: {}",
                    first.chars().take(1000).collect::<String>(),
                    second.chars().take(1000).collect::<String>()
                )
            })
        }
    }
}

pub(crate) fn stream_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > 3 {
            attempt.error("Too many audio redirects")
        } else if validate_stream_url(attempt.url().as_str()).is_err() {
            attempt.error("The audio redirect points outside YouTube's CDN")
        } else {
            attempt.follow()
        }
    })
}

async fn probe_stream(stream: &mut StreamInfo) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .redirect(stream_redirect_policy())
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client.get(&stream.url).header("Range", "bytes=0-1");
    for (name, value) in &stream.headers {
        request = request.header(name, value);
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "The server rejected the audio stream (HTTP {})",
            response.status()
        ));
    }
    stream.url = response.url().to_string();
    // Drop the body immediately: validation never downloads a complete track.
    Ok(())
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}
fn search_query(query: &str) -> Result<&str, String> {
    let query = query.trim();
    if query.is_empty() || query.chars().count() > 500 || query.contains('\0') {
        return Err("Enter a search query between 1 and 500 characters".into());
    }
    Ok(query)
}

fn base_args() -> Vec<String> {
    strings(&[
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-colors",
        "--socket-timeout",
        "20",
        "--retries",
        "2",
    ])
}
pub fn video_url(id: &str) -> Result<String, String> {
    crate::models::validate_youtube_id(id)?;
    Ok(format!("https://www.youtube.com/watch?v={id}"))
}
pub fn validate_stream_url(url: &str) -> Result<(), String> {
    let url = reqwest::Url::parse(url).map_err(|e| e.to_string())?;
    if url.scheme() != "https"
        || !url
            .host_str()
            .is_some_and(|h| h.ends_with(".googlevideo.com"))
        || url.port().is_some_and(|p| p != 443)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Invalid YouTube stream host".into());
    }
    Ok(())
}

pub(crate) struct VideoText {
    pub title: String,
    pub description: String,
}

fn parse_video_text(json: &str, id: &str) -> Result<VideoText, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    if value["id"] != id {
        return Err("The video ID does not match".into());
    }
    let text = |key: &str| value[key].as_str().unwrap_or_default().trim().to_owned();
    Ok(VideoText {
        title: text("title"),
        description: text("description"),
    })
}

#[cfg(test)]
#[test]
fn video_text_validates_identity_and_supports_missing_description() {
    let text = parse_video_text(
        r#"{"id":"abcdefghijk","title":" Original  ","description":null}"#,
        "abcdefghijk",
    )
    .unwrap();
    assert_eq!(text.title, "Original");
    assert!(text.description.is_empty());
    assert!(
        parse_video_text(
            r#"{"id":"lmnopqrstuv","title":"Another video"}"#,
            "abcdefghijk"
        )
        .is_err()
    );
}

pub fn parse_search(json: &str) -> Result<Vec<Track>, String> {
    parse_youtube_results(json, false)
}

pub(crate) fn parse_youtube_results(
    json: &str,
    music_metadata: bool,
) -> Result<Vec<Track>, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("Invalid metadata: {e}"))?;
    let entries = value["entries"]
        .as_array()
        .ok_or("The search response contains no entries")?;
    Ok(parse_youtube_entries(entries, music_metadata, 20))
}

fn parse_youtube_entries(entries: &[Value], music_metadata: bool, limit: usize) -> Vec<Track> {
    let mut tracks = Vec::new();
    for entry in entries.iter().take(limit) {
        let Some(id) = entry["id"].as_str().filter(|id| video_url(id).is_ok()) else {
            continue;
        };
        let Some(title) = entry
            .get("track")
            .and_then(Value::as_str)
            .filter(|v| !v.trim().is_empty())
            .or_else(|| entry["title"].as_str())
            .filter(|v| !v.trim().is_empty() && *v != "[Deleted video]" && *v != "[Private video]")
        else {
            continue;
        };
        if tracks
            .iter()
            .any(|t: &Track| t.youtube_id.as_deref() == Some(id))
        {
            continue;
        }
        let text = |key: &str| entry[key].as_str().map(String::from);
        let cover_url = entry["thumbnail"].as_str().map(String::from).or_else(|| {
            entry["thumbnails"]
                .as_array()
                .and_then(|a| a.last())
                .and_then(|t| t["url"].as_str())
                .map(String::from)
        });
        tracks.push(Track {
            metadata: None,
            in_library: false,
            downloaded: false,
            id: format!("youtube:{id}"),
            source: AudioSource::Youtube,
            title: title.trim().into(),
            raw_title: Some(title.trim().into()),
            music_metadata,
            music_metadata_resolved: false,
            music_title_available: Some(
                entry["track"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty()),
            ),
            artist: text("artist")
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_owned())
                .or_else(|| {
                    entry["artists"]
                        .as_array()
                        .map(|artists| {
                            artists
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .filter(|s| !s.is_empty())
                }),
            album: music_metadata.then(|| text("album")).flatten(),
            duration: entry["duration"].as_f64().unwrap_or(0.).max(0.),
            file_path: None,
            youtube_id: Some(id.into()),
            format: None,
            bitrate: None,
            file_size: None,
            cover_url,
            has_embedded_cover: Some(false),
            is_favorite: Some(false),
            play_count: Some(0),
            date_added: None,
        });
    }
    tracks
}

pub struct StreamInfo {
    pub url: String,
    pub headers: HashMap<String, String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    yt_dlp: Result<String, String>,
    ffmpeg: Result<String, String>,
    newpipe: Result<String, String>,
}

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
    pub tools: Tools,
    pub proxy: crate::stream_proxy::StreamProxy,
    pub metadata: crate::music_metadata::MusicMetadata,
    pub cache: Option<crate::audio_cache::AudioCache>,
    jobs: Mutex<HashMap<String, (String, watch::Sender<bool>)>>,
    source_locks: tokio::sync::Mutex<HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>,
    slots: Semaphore,
    preparations: Mutex<HashMap<String, Preparation>>,
}
impl OnlineState {
    pub fn new(tools: Tools) -> Result<Self, String> {
        Ok(Self {
            tools,
            proxy: crate::stream_proxy::StreamProxy::start()?,
            metadata: crate::music_metadata::MusicMetadata::default(),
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
    pub fn with_cache(tools: Tools, cache: crate::audio_cache::AudioCache) -> Result<Self, String> {
        let mut state = Self::new(tools)?;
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
        .with_saved_tracks(state.tools.search_all(&query).await?)
        .await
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
        .tools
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
            return self.metadata.fetch(&youtube_id, &self.tools).await;
        };
        let id = youtube_id.clone();
        if let Some(track) = library.run(move |db| db.get(&id)).await?
            && (track.music_metadata_resolved || track.has_extracted_metadata())
        {
            return Ok(track);
        }
        let mut track = self.metadata.fetch(&youtube_id, &self.tools).await?;
        track.music_metadata_resolved = true;
        library.run(move |db| db.remember(track, "remember")).await
    }
}
#[tauri::command]
pub async fn online_status(state: tauri::State<'_, OnlineState>) -> Result<ToolStatus, String> {
    Ok(state.tools.diagnostics().await)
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
            let (_,stream)=state.tools.resolve_with_provider(&youtube_id,None,true).await?;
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

    #[tokio::test]
    async fn exact_source_and_applied_ai_metadata_are_reused_before_requesting_youtube_music() {
        use crate::metadata_ai::{Outcome, Usage};
        use axum::{Router, routing::post};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let cache = crate::audio_cache::AudioCache::new(dir.path()).unwrap();
        let mut state = OnlineState::with_cache(
            Tools::external("missing-tool".into(), "missing-ffmpeg".into()),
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
        state.metadata = crate::music_metadata::MusicMetadata::for_test(url.clone());
        let id = "abcdefghijk";
        let source = state.track_metadata(id.into()).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        state.metadata = crate::music_metadata::MusicMetadata::for_test(url.clone());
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
        state.metadata = crate::music_metadata::MusicMetadata::for_test(url);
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
            Tools::external("missing-tool".into(), "missing-ffmpeg".into()),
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
