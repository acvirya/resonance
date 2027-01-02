//! Online browsing and catalogue enrichment commands.
use crate::{
    catalogue::Catalogue,
    models::Track,
    youtube_resolver::{
        ToolStatus, TrackSearchPage, YoutubeResolver,
        artists::{ArtistCursor, ArtistPage, ArtistSearchMode, ArtistSource, ArtistTracks},
        radio::RadioPage,
        video_url,
    },
};
use tauri_plugin_opener::OpenerExt;

#[tauri::command]
pub async fn open_youtube_track(app: tauri::AppHandle, youtube_id: String) -> Result<(), String> {
    let url = video_url(&youtube_id)?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|error| format!("Could not open YouTube: {error}"))
}

#[tauri::command]
pub async fn search_online(
    resolver: tauri::State<'_, YoutubeResolver>,
    catalogue: tauri::State<'_, Catalogue>,
    query: String,
    offset: Option<usize>,
) -> Result<TrackSearchPage, String> {
    let mut page = resolver
        .search_all(&query, offset.unwrap_or_default())
        .await?;
    page.tracks = with_saved_tracks(&catalogue, page.tracks).await?;
    Ok(page)
}

#[tauri::command]
pub async fn search_online_artists(
    resolver: tauri::State<'_, YoutubeResolver>,
    query: String,
    cursor: Option<ArtistCursor>,
) -> Result<ArtistPage, String> {
    resolver.search_artists(&query, cursor).await
}

#[tauri::command]
pub async fn online_artist_tracks(
    resolver: tauri::State<'_, YoutubeResolver>,
    catalogue: tauri::State<'_, Catalogue>,
    channel_id: String,
    offset: usize,
    source: Option<ArtistSource>,
    query: Option<String>,
    search_mode: Option<ArtistSearchMode>,
) -> Result<ArtistTracks, String> {
    let source = source.unwrap_or_default();
    let mut page = if let Some(query) = query {
        resolver
            .search_artist_tracks(&channel_id, &query, offset, source, search_mode)
            .await?
    } else {
        resolver.artist_tracks(&channel_id, offset, source).await?
    };
    page.tracks = with_saved_tracks(&catalogue, page.tracks).await?;
    Ok(page)
}

#[tauri::command]
pub async fn online_radio(
    resolver: tauri::State<'_, YoutubeResolver>,
    catalogue: tauri::State<'_, Catalogue>,
    youtube_id: String,
    continuation: Option<String>,
    upcoming: Option<bool>,
    interactive: Option<bool>,
) -> Result<RadioPage, String> {
    use crate::youtube_resolver::scheduler::Priority;
    let priority = if interactive.unwrap_or(false) {
        Priority::Interactive
    } else if upcoming.unwrap_or(false) {
        Priority::Upcoming
    } else {
        Priority::Automatic
    };
    let permit = resolver.youtube("youtube.radio", priority).await;
    let mut page = resolver
        .radio_page(&youtube_id, continuation.as_deref())
        .await?;
    drop(permit);
    page.tracks = with_saved_tracks(&catalogue, page.tracks).await?;
    Ok(page)
}

async fn with_saved_tracks(library: &Catalogue, tracks: Vec<Track>) -> Result<Vec<Track>, String> {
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
                .map(|(track, saved)| {
                    saved
                        .filter(|item| !item.is_cache_placeholder())
                        .unwrap_or(track)
                })
                .collect())
        })
        .await
}

#[tauri::command]
pub async fn online_metadata(
    resolver: tauri::State<'_, YoutubeResolver>,
    catalogue: tauri::State<'_, Catalogue>,
    youtube_id: String,
) -> Result<Track, String> {
    track_metadata(&resolver, &catalogue, youtube_id).await
}

async fn track_metadata(
    resolver: &YoutubeResolver,
    library: &Catalogue,
    youtube_id: String,
) -> Result<Track, String> {
    let id = youtube_id.clone();
    if let Some(track) = library.run(move |db| db.get(&id)).await?
        && (track.music_metadata_resolved || track.has_extracted_metadata())
    {
        return Ok(track);
    }
    let mut track = resolver.music_metadata(&youtube_id).await?;
    track.music_metadata_resolved = true;
    library.run(move |db| db.remember(track, "remember")).await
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
    library: tauri::State<'_, crate::catalogue::Catalogue>,
    path: String,
) -> Result<(), String> {
    use crate::persistence::document::Document;
    let document = Document::for_write(&app, path.into())?;
    let tools = serde_json::to_value(resolver.diagnostics().await).map_err(|e| e.to_string())?;
    let versions = ["ytDlp", "newpipe", "ffmpeg"].into_iter().filter_map(|name| {
        let status = tools.get(name)?;
        Some((name.to_owned(), match status["Ok"].as_str() {
            Some(version) => serde_json::json!({"version":version.chars().take(256).collect::<String>()}),
            None => serde_json::json!({"error":crate::diagnostics::category(status["Err"].as_str().unwrap_or("unknown"))}),
        }))
    }).collect::<serde_json::Map<String, serde_json::Value>>();
    let mut bundled = serde_json::from_str::<serde_json::Value>(include_str!(
        "../../tools/online/artifacts.lock.json"
    ))
    .map_err(|e| e.to_string())?["versions"]
        .take();
    if cfg!(target_os = "android") {
        bundled = serde_json::json!({"newpipe":bundled["newpipe"], "ytDlp":versions.get("ytDlp").and_then(|tool| tool["version"].as_str())});
    }
    bundled["poTokenProviders"] = serde_json::json!({
        "bgutil": "2.0.2", "wpc": "1.1.2",
        "runtime": if cfg!(target_os = "android") { "unavailable" } else { "node" }
    });
    let report = serde_json::json!({"format":"resonance-diagnostics","version":1,"appVersion":app.package_info().version.to_string(),
        "os":std::env::consts::OS,"arch":std::env::consts::ARCH,"created":crate::persistence::now(),
        "tools":versions,"bundledTools":bundled,
        "operations":crate::diagnostics::events(),"limit":256});
    let document = library
        .run(move |library| {
            let path = document.path();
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
            Ok(document)
        })
        .await?;
    document.publish(&app).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::youtube_resolver::Tools;

    #[tokio::test]
    async fn explore_keeps_search_titles_while_cache_registration_precedes_playback() {
        let dir = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(dir.path()).unwrap();
        let id = "abcdefghijk";
        let cache = catalogue.audio_cache();
        let _writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
        let results = crate::youtube_resolver::parse_search(
            r#"{"entries":[{"id":"abcdefghijk","title":"Search title"}]}"#,
        )
        .unwrap();
        let tracks = with_saved_tracks(&catalogue, results).await.unwrap();
        assert_eq!(tracks[0].title, "Search title");
    }

    #[tokio::test]
    async fn exact_source_and_applied_ai_metadata_are_reused_before_requesting_youtube_music() {
        use crate::llm_metadata::{MetadataStore, Outcome, Usage};
        use axum::{Router, routing::post};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(dir.path()).unwrap();
        let resolver = || {
            YoutubeResolver::new(Tools::external(
                "missing-tool".into(),
                "missing-ffmpeg".into(),
            ))
        };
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
        let resolver = || resolver().with_music_endpoint(url.clone());
        let id = "abcdefghijk";
        let source = track_metadata(&resolver(), &catalogue, id.into())
            .await
            .unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        assert!(
            track_metadata(&resolver(), &catalogue, id.into())
                .await
                .unwrap()
                .music_metadata_resolved
        );
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        let library = &catalogue;
        library.remember(source, "add").unwrap();
        let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
        // Model an older track that has AI metadata without a stored exact lookup marker.
        sql.execute(
            "UPDATE tracks SET json=json_remove(json,'$.musicMetadataResolved')",
            [],
        )
        .unwrap();
        drop(sql);
        let store = MetadataStore::new(library);
        store.enqueue_metadata(id, true).unwrap();

        let idle = std::time::Duration::from_secs(60);
        assert_eq!(store.next_metadata_delay().unwrap(), idle);
        let db = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
        db.execute(
            "UPDATE metadata_jobs SET due=?1",
            [crate::persistence::now() + 30_000],
        )
        .unwrap();
        let delay = store.next_metadata_delay().unwrap();
        assert!(
            delay > std::time::Duration::from_secs(25)
                && delay <= std::time::Duration::from_secs(30)
        );
        db.execute("UPDATE metadata_jobs SET due=0", []).unwrap();
        drop(db);
        let db = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
        db.execute("INSERT OR REPLACE INTO settings(key,value) VALUES('metadata_auto','1'),('metadata_override_youtube_music','1')", []).unwrap();
        db.execute("UPDATE metadata_jobs SET manual=0,attempt=2", []).unwrap();
        drop(db);
        let job = store.claim_metadata().unwrap().unwrap();
        assert!(!job.manual);
        assert_eq!(job.attempt, 3);
        let config = store.metadata_configuration().unwrap();
        let network = Outcome {
            usage: Usage::default(),
            result: Err(crate::llm_metadata::Failure::network("Connection lost".into())),
        };
        store.finish_metadata(&job, &config, &network).unwrap();
        assert!(store.claim_metadata().unwrap().is_none());
        store.resume_network_jobs().unwrap();
        let job = store.claim_metadata().unwrap().unwrap();
        assert_eq!(job.attempt, 3);
        let proposal = serde_json::from_value(serde_json::json!({
            "fields": {"titles": [{"name": "AI title", "textLanguage": "English"}]}
        }))
        .unwrap();
        store
            .finish_metadata(
                &job,
                &store.metadata_configuration().unwrap(),
                &Outcome {
                    usage: Usage::default(),
                    result: Ok(proposal),
                },
            )
            .unwrap();
        store
            .approve_metadata_with_edits(id, &job.token, true, Default::default())
            .unwrap();
        assert_eq!(
            track_metadata(&resolver(), &catalogue, id.into())
                .await
                .unwrap()
                .title,
            "AI title"
        );
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        server.abort();
    }
}
