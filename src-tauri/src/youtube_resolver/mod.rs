//! YouTube and YouTube Music discovery, metadata, and stream resolution.
#[cfg(target_os = "android")]
pub(crate) mod android;
pub mod artists;
mod music_metadata;
pub mod radio;
pub(crate) mod scheduler;
mod search;
pub(crate) mod subscriptions;

pub use search::TrackSearchPage;

use crate::models::{AudioSource, Track};
#[cfg(not(target_os = "android"))]
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::process::Command;

use self::music_metadata::MusicMetadata;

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

fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    command
}

// Java also derives java.dll's location from its executable path. Keep Windows
// extended-length syntax out of both the launcher path and its classpath.
#[cfg(not(target_os = "android"))]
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
}

#[derive(Clone)]
pub struct YoutubeResolver {
    pub(crate) tasks: crate::tasks::Tasks,
    pub(crate) scheduler: scheduler::Scheduler,
    tools: Tools,
    metadata: Arc<MusicMetadata>,
}

impl YoutubeResolver {
    pub fn new(tools: Tools) -> Self {
        Self {
            tools,
            metadata: Arc::new(MusicMetadata::default()),
            tasks: Default::default(),
            scheduler: Default::default(),
        }
    }

    pub(crate) async fn youtube(
        &self,
        kind: &'static str,
        priority: scheduler::Priority,
    ) -> scheduler::Permit {
        self.scheduler.acquire(&self.tasks, kind, priority).await
    }

    pub(crate) async fn youtube_child(
        &self,
        kind: &'static str,
        priority: scheduler::Priority,
        parent: u64,
    ) -> scheduler::Permit {
        self.scheduler
            .acquire_child(&self.tasks, kind, priority, Some(parent))
            .await
    }

    #[cfg(test)]
    pub(crate) fn with_music_endpoint(mut self, endpoint: String) -> Self {
        self.metadata = Arc::new(MusicMetadata::for_test(endpoint));
        self
    }

    pub async fn music_metadata(&self, id: &str) -> Result<Track, String> {
        self.metadata.fetch(id, self).await
    }

    fn runtime_args(&self) -> Vec<String> {
        strings(&[
            "--js-runtimes",
            &self
                .tools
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
        self.capture_with_timeout(program, args, directory, Duration::from_secs(90))
            .await
    }
    async fn capture_with_timeout(
        &self,
        program: &Path,
        args: &[String],
        directory: Option<&Path>,
        timeout: Duration,
    ) -> Result<String, String> {
        if cfg!(target_os = "android") {
            return Err("This desktop tool is not bundled on Android".into());
        }
        let runtime = if program == self.tools.yt_dlp {
            self.runtime_args()
        } else {
            Vec::new()
        };
        let mut child = command(program);
        child.args(runtime).args(args);
        if let Some(directory) = directory {
            child.current_dir(directory);
        }
        let output = tokio::time::timeout(timeout, child.output())
            .await
            .map_err(|_| format!("The process timed out after {} seconds", timeout.as_secs()))?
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
        let _permit = self.scheduler.playback(&self.tasks).await;
        race_providers(excluded, |provider| {
            self.resolve_provider(id, provider, probe, true)
        })
        .await
    }

    pub(crate) async fn resolve_background(
        &self,
        id: &str,
    ) -> Result<(Provider, StreamInfo), String> {
        video_url(id)?;
        fallback(None, |provider| {
            self.resolve_provider(id, provider, true, false)
        })
        .await
    }

    async fn resolve_provider(
        &self,
        id: &str,
        provider: Provider,
        probe: bool,
        _playback: bool,
    ) -> Result<StreamInfo, String> {
        crate::diagnostics::measured(provider.name(), "resolve", async {
            let mut stream = match provider {
                Provider::YtDlp => self.resolve_primary(id).await?,
                Provider::Newpipe => {
                    #[cfg(target_os = "android")]
                    let output = if _playback {
                        android::resolve_playback(id).await?
                    } else {
                        self.bridge("resolve", &[id]).await?
                    };
                    #[cfg(not(target_os = "android"))]
                    let output = self.bridge("resolve", &[id]).await?;
                    parse_stream(&output)?
                }
            };
            if probe {
                probe_stream(&mut stream).await?;
            }
            Ok(stream)
        })
        .await
    }
    #[cfg(target_os = "android")]
    async fn bridge(&self, operation: &str, arguments: &[&str]) -> Result<String, String> {
        android::run(operation, arguments).await
    }

    #[cfg(not(target_os = "android"))]
    async fn bridge(&self, operation: &str, arguments: &[&str]) -> Result<String, String> {
        let root = java_root(
            self.tools
                .newpipe_root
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
        self.capture_with_timeout(
            &root.join("jre/bin/java.exe"),
            &args,
            Some(&root),
            bridge_timeout(operation),
        )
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
        parse_stream(&self.capture(&self.tools.yt_dlp, &args).await?)
    }

    pub(crate) async fn video_text(&self, id: &str) -> Result<VideoText, String> {
        let url = video_url(id)?;
        let _permit = self
            .youtube("youtube.video_text", scheduler::Priority::Automatic)
            .await;
        if cfg!(target_os = "android") {
            return parse_video_text(&self.bridge("video-text", &[id]).await?, id);
        }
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
        let first = match self.capture(&self.tools.yt_dlp, &args).await {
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
            let value: Value =
                serde_json::from_str(&self.capture(&self.tools.yt_dlp, &args).await?)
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
        if cfg!(target_os = "android") {
            return ToolStatus {
                yt_dlp: None,
                ffmpeg: None,
                newpipe: self.bridge("version", &[]).await,
            };
        }
        let version = strings(&["--version"]);
        let ffmpeg_version = strings(&["-version"]);
        let (yt_dlp, ffmpeg, newpipe) = tokio::join!(
            self.capture(&self.tools.yt_dlp, &version),
            self.capture(&self.tools.ffmpeg, &ffmpeg_version),
            self.bridge("version", &[]),
        );
        ToolStatus {
            yt_dlp: Some(yt_dlp.map(|s| s.lines().next().unwrap_or("").to_owned())),
            ffmpeg: Some(ffmpeg.map(|s| s.lines().next().unwrap_or("").to_owned())),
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
    if cfg!(target_os = "android") {
        return operation(Provider::Newpipe)
            .await
            .map(|value| (Provider::Newpipe, value));
    }
    let mut errors = Vec::new();
    for provider in [Provider::YtDlp, Provider::Newpipe] {
        if excluded == Some(provider) {
            continue;
        }
        match operation(provider).await {
            Ok(value) => return Ok((provider, value)),
            Err(error) if terminal_video_error(&error) => return Err(error),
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

// Only explicit video restrictions can rule out both extractors. HTTP 403
// and sign-in challenges can also be caused by a stale stream or a provider.
fn terminal_video_error(error: &str) -> bool {
    let text = error.to_ascii_lowercase();
    [
        "paidcontent",
        "privatecontent",
        "private video",
        "video is private",
        "members-only",
        "members only",
        "premium only",
        "premium-only",
        "video has been removed",
        "video has been deleted",
        "video is deleted",
        "no longer available",
        "not available in your country",
        "geographic restriction",
        "age-restricted",
        "age restricted",
        "sign in to confirm your age",
        "copyright claim",
        "copyright strike",
        "blocked on copyright grounds",
    ]
    .iter()
    .any(|reason| text.contains(reason))
}

/// Start both extractors together. Only a definite restriction cancels the other provider;
/// dropping the losing future also kills its subprocess (kill_on_drop).
pub async fn race_providers<T, F, Fut>(
    excluded: Option<Provider>,
    mut operation: F,
) -> Result<(Provider, T), String>
where
    F: FnMut(Provider) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    // On Android a retry refreshes the signed URL from the same extractor.
    if cfg!(target_os = "android") {
        return operation(Provider::Newpipe)
            .await
            .map(|value| (Provider::Newpipe, value));
    }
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
        Err(first) if terminal_video_error(&first) => Err(first),
        Err(first) => {
            let other = if first_provider == Provider::YtDlp {
                Provider::Newpipe
            } else {
                Provider::YtDlp
            };
            second.await.map(|value| (other, value)).map_err(|second| {
                if terminal_video_error(&second) {
                    return second;
                }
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

pub(crate) fn full_content_range_length(value: &str) -> Option<u64> {
    let range = ContentRange::parse(value)?;
    (range.start == 0 && range.end + 1 == range.total).then_some(range.total)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ContentRange {
    pub start: u64,
    pub end: u64,
    pub total: u64,
}

impl ContentRange {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let (unit, span) = value.split_once(' ')?;
        if !unit.eq_ignore_ascii_case("bytes") {
            return None;
        }
        let (offsets, total) = span.split_once('/')?;
        let (start, end) = offsets.split_once('-')?;
        let start = start.parse().ok()?;
        let end = end.parse().ok()?;
        let total = total.parse().ok()?;
        (start <= end && end < total).then_some(Self { start, end, total })
    }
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

fn bridge_timeout(operation: &str) -> Duration {
    Duration::from_secs(if operation == "channel-news" { 300 } else { 90 })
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
    #[serde(skip_serializing_if = "Option::is_none")]
    yt_dlp: Option<Result<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ffmpeg: Option<Result<String, String>>,
    newpipe: Result<String, String>,
}
