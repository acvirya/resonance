#![cfg(feature = "test-tools")]
use std::{path::PathBuf, sync::Mutex};
use tauri_app_lib::youtube_resolver::{
    Provider, Tools, YoutubeResolver,
    artists::{ArtistSearchMode, ArtistSource},
    fallback, merge_search, parse_search, validate_stream_url, video_url,
};

fn resolver() -> YoutubeResolver {
    let path = PathBuf::from(env!("CARGO_BIN_EXE_resonance-test-tool"));
    YoutubeResolver::new(Tools::external(path.clone(), path))
}

#[test]
fn combined_search_prefers_music_deduplicates_and_keeps_partial_results() {
    let music =
        parse_search(r#"{"entries":[{"id":"abcdefghijk","title":"Music title"}]}"#).unwrap();
    let videos = parse_search(r#"{"entries":[{"id":"abcdefghijk","title":"Video title"},{"id":"12345678901","title":"Video exclusive"}]}"#).unwrap();
    let result = merge_search(Ok(music.clone()), Ok(videos.clone())).unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].title, "Music title");
    assert_eq!(result[1].title, "Video exclusive");
    assert_eq!(
        merge_search(Ok(music), Err("offline".into()))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        merge_search(Err("offline".into()), Ok(videos))
            .unwrap()
            .len(),
        2
    );
    let error =
        merge_search(Err("music offline".into()), Err("videos offline".into())).unwrap_err();
    assert!(error.contains("music offline") && error.contains("videos offline"));
}

#[tokio::test]
async fn combined_search_uses_extractor_processes_and_automatic_backup() {
    assert_eq!(
        resolver()
            .search_all("fixture", 0)
            .await
            .unwrap()
            .tracks
            .len(),
        1
    );
    let (_bundle, tools) = bundled_resolver();
    assert_eq!(
        tools.search_all("explode", 0).await.unwrap().tracks[0].title,
        "NewPipe Song"
    );
    assert!(tools.search_all("bothfail", 0).await.is_err());
    let evidence = tauri_app_lib::diagnostics::events();
    assert!(evidence.iter().any(|e| e.provider == "newpipe"
        && e.operation == "search-music"
        && e.outcome == "success"));
    assert!(evidence.iter().any(|e| e.provider == "yt-dlp"
        && e.operation == "search-video"
        && e.outcome != "success"));
    let report = serde_json::to_string(&evidence).unwrap();
    assert!(!report.contains("bothfail") && !report.contains("fixture"));
}

#[tokio::test]
async fn track_search_paginates_both_catalogues_and_newpipe_backup() {
    let (_bundle, resolver) = bundled_resolver();
    for query in ["pagination", "explode pagination"] {
        let first = resolver.search_all(query, 0).await.unwrap();
        assert_eq!(first.previous_offset, None);
        assert_eq!(first.next_offset, Some(20));
        assert_eq!(first.tracks.len(), 24);
        assert_eq!(first.tracks[4].title, "Music 5");
        assert_eq!(first.tracks.last().unwrap().title, "Video 24");
        let next = resolver
            .search_all(query, first.next_offset.unwrap())
            .await
            .unwrap();
        assert_eq!(next.previous_offset, Some(0));
        assert_eq!(next.next_offset, None);
        assert_eq!(next.tracks.len(), 3);
        assert_eq!(next.tracks[0].title, "Video 25");
    }
    assert!(resolver.search_all("pagination", 1).await.is_err());
    assert!(resolver.search_all("pagination", usize::MAX).await.is_err());
}

fn bundled_resolver() -> (tempfile::TempDir, YoutubeResolver) {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(directory.path().join("jre/bin")).unwrap();
    for path in ["yt-dlp.exe", "ffmpeg.exe", "deno.exe", "jre/bin/java.exe"] {
        std::fs::copy(
            env!("CARGO_BIN_EXE_resonance-test-tool"),
            directory.path().join(path),
        )
        .unwrap();
    }
    let tools = Tools::bundled(directory.path());
    (directory, YoutubeResolver::new(tools))
}

#[tokio::test]
async fn artist_search_uses_both_filters_and_keeps_available_results() {
    let (_bundle, tools) = bundled_resolver();
    let artists = tools.search_artists("fixture", None).await.unwrap().artists;
    assert_eq!(artists.len(), 2);
    assert_eq!(artists[0].name, "Fixture Artist");
    assert_eq!(artists[0].source, ArtistSource::YoutubeMusic);
    assert_eq!(
        artists[0].avatar_url.as_deref(),
        Some("https://yt3.googleusercontent.com/avatar")
    );
    assert_eq!(artists[1].name, "Fixture Channel");
    let partial = tools.search_artists("partial", None).await.unwrap();
    assert_eq!(partial.artists.len(), 2);
    assert!(
        partial
            .artists
            .iter()
            .all(|artist| artist.source == ArtistSource::Youtube)
    );
    let retry = partial.next.unwrap();
    assert_eq!(retry.music_offset, Some(0));
    assert_eq!(retry.channels_offset, None);
    assert!(tools.search_artists("partial", Some(retry)).await.is_err());
    assert!(tools.search_artists("bothfail", None).await.is_err());
    assert!(tools.search_artists(" ", None).await.is_err());
}

#[tokio::test]
async fn artist_search_continues_each_provider_independently() {
    use tauri_app_lib::youtube_resolver::artists::ArtistCursor;
    let (_bundle, tools) = bundled_resolver();
    let first = tools.search_artists("artist pages", None).await.unwrap();
    let next = first.next.unwrap();
    assert_eq!(first.artists.len(), 21);
    assert_eq!(first.artists[0].name, "Artist 0");
    assert_eq!(next.music_offset, Some(20));
    assert_eq!(next.channels_offset, None);

    let second = tools
        .search_artists("artist pages", Some(next))
        .await
        .unwrap();
    assert_eq!(second.artists.len(), 3);
    assert_eq!(second.artists[0].name, "Artist 20");
    assert!(second.next.is_none());
    assert!(
        tools
            .search_artists(
                "artist pages",
                Some(ArtistCursor {
                    music_offset: None,
                    channels_offset: Some(3),
                })
            )
            .await
            .is_err()
    );
}

#[tokio::test]
async fn channel_catalogue_paginates_and_uses_backup_if_identity_does_not_match() {
    let (_bundle, tools) = bundled_resolver();

    let id = "UC0000000000000000000000";
    let page = tools
        .artist_tracks(id, 0, ArtistSource::Youtube)
        .await
        .unwrap();
    assert_eq!(page.name, "Fixture Channel");
    assert_eq!(page.tracks.len(), 30);
    assert_eq!(page.next_offset, Some(30));
    assert_eq!(page.previous_offset, None);
    assert!(page.tracks[0].artist.is_none());
    let next = tools.artist_tracks(id, 30, page.source).await.unwrap();
    assert_eq!(next.previous_offset, Some(0));
    assert_eq!(next.next_offset, None);
    assert_eq!(next.tracks[0].title, "Video 31");
    let backup = tools
        .artist_tracks("UC1111111111111111111111", 0, ArtistSource::Youtube)
        .await
        .unwrap();
    assert_eq!(backup.tracks[0].title, "Backup catalogue video");
    assert!(
        tools
            .artist_tracks(id, 1, ArtistSource::Youtube)
            .await
            .is_err()
    );
    assert!(
        tools
            .artist_tracks("--unsafearguments", 0, ArtistSource::Youtube)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn channel_search_scopes_unicode_keywords_and_can_page_beyond_the_browse_limit() {
    let resolver = resolver();
    let id = "UC0000000000000000000000";
    let keyword = "唱 & live?";
    let first = resolver
        .search_artist_tracks(id, keyword, 0, ArtistSource::Youtube, None)
        .await
        .unwrap();
    assert_eq!(first.search_mode, Some(ArtistSearchMode::Youtube));
    assert_eq!(first.next_offset, Some(30));
    assert_eq!(first.tracks.len(), 29); // Reject the foreign upload and the look-ahead entry.
    assert_eq!(first.tracks[0].title, "唱 live 1");
    assert_eq!(first.tracks[1].title, "唱 live 3");
    let late = resolver
        .search_artist_tracks(id, keyword, 30030, ArtistSource::Youtube, first.search_mode)
        .await
        .unwrap();
    assert_eq!(late.previous_offset, Some(30000));
    assert_eq!(late.next_offset, None);
    assert_eq!(late.tracks[0].title, "A late result");
    let no_hits = resolver
        .search_artist_tracks(id, "no hits", 0, ArtistSource::Youtube, None)
        .await
        .unwrap();
    assert!(no_hits.tracks.is_empty());
    assert_eq!(no_hits.next_offset, None);
    assert_eq!(no_hits.search_mode, Some(ArtistSearchMode::Youtube));
    for (id, query, offset) in [(id, " ", 0), (id, keyword, 1), ("invalid", keyword, 0)] {
        assert!(
            resolver
                .search_artist_tracks(id, query, offset, ArtistSource::Youtube, None)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn channel_search_continues_the_newpipe_catalogue_after_an_empty_filtered_page() {
    let (_bundle, resolver) = bundled_resolver();
    let id = "UC1111111111111111111111";
    let first = resolver
        .search_artist_tracks(id, "唱 aCOUSTIC", 0, ArtistSource::Youtube, None)
        .await
        .unwrap();
    assert_eq!(first.search_mode, Some(ArtistSearchMode::Newpipe));
    assert!(first.tracks.is_empty());
    let next = resolver
        .search_artist_tracks(
            id,
            "唱 aCOUSTIC",
            first.next_offset.unwrap(),
            ArtistSource::Youtube,
            first.search_mode,
        )
        .await
        .unwrap();
    assert_eq!(next.previous_offset, Some(0));
    assert_eq!(next.next_offset, None);
    assert_eq!(next.tracks.len(), 1);
    assert_eq!(next.tracks[0].title, "Backup 唱 Acoustic Version");
}

#[tokio::test]
async fn bundled_adapters_fall_back_without_path_and_validate_backup_output() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("jre/bin")).unwrap();
    for path in ["yt-dlp.exe", "ffmpeg.exe", "deno.exe", "jre/bin/java.exe"] {
        std::fs::copy(env!("CARGO_BIN_EXE_resonance-test-tool"), root.join(path)).unwrap();
    }
    let tools = Tools::bundled(root);
    assert!(tools.yt_dlp.is_absolute());
    let tools = YoutubeResolver::new(tools);
    assert_eq!(
        tools.search("explode", true).await.unwrap()[0].title,
        "NewPipe Song"
    );
    assert!(
        tools.search("explode", true).await.unwrap()[0]
            .artist
            .is_none()
    );
    let error = tools.search("bothfail", true).await.unwrap_err();
    assert!(error.contains("YtDlp") && error.contains("Newpipe"));
    let (provider, stream) = tools
        .resolve_with_provider("abcdefghijk", Some(Provider::YtDlp), false)
        .await
        .unwrap();
    assert_eq!(provider, Provider::Newpipe);
    assert_eq!(stream.headers["User-Agent"], "newpipe-fixture");
    assert!(
        tools
            .resolve_with_provider("unsafe_____", Some(Provider::YtDlp), false)
            .await
            .is_err()
    );
    assert!(serde_json::to_value(tools.diagnostics().await).unwrap()["newpipe"]["Ok"].is_string());
}

#[tokio::test]
async fn provider_policy_is_bounded_and_retries_a_failed_stream_probe() {
    let calls = Mutex::new(Vec::new());
    let (provider, _) = fallback(None, |provider| {
        calls.lock().unwrap().push(provider);
        std::future::ready(if provider == Provider::YtDlp {
            Err("HTTP 403".into())
        } else {
            Ok("audio")
        })
    })
    .await
    .unwrap();
    assert_eq!(provider, Provider::Newpipe);
    assert_eq!(*calls.lock().unwrap(), [Provider::YtDlp, Provider::Newpipe]);
    calls.lock().unwrap().clear();
    let (provider, _) = fallback(Some(Provider::Newpipe), |provider| {
        calls.lock().unwrap().push(provider);
        std::future::ready(Ok::<_, String>("audio"))
    })
    .await
    .unwrap();
    assert_eq!(provider, Provider::YtDlp);
    assert_eq!(*calls.lock().unwrap(), [Provider::YtDlp]);
}

#[test]
fn validates_identifiers_hosts_and_command_arguments() {
    assert!(video_url("abc; rm -rf").is_err());
    assert_eq!(
        video_url("ab-Cd_12345").unwrap(),
        "https://www.youtube.com/watch?v=ab-Cd_12345"
    );
    assert!(video_url("abcdefghijk&list=other").is_err());
    for url in [
        "http://rr1.googlevideo.com/x",
        "https://googlevideo.com.evil.test/x",
        "https://127.0.0.1/x",
        "file:///tmp/test",
    ] {
        assert!(validate_stream_url(url).is_err());
    }
    assert!(validate_stream_url("https://rr1.googlevideo.com/x").is_ok());
    assert!(parse_search("{}").is_err());
    assert!(parse_search("not JSON").is_err());
}

#[tokio::test]
async fn executes_real_search_and_stream_subprocesses_and_surfaces_errors() {
    let tools = resolver();
    let tracks = tools.search("fixture", false).await.unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].title, "Fixture Song");
    assert_eq!(tracks[0].artist.as_deref(), Some("Fixture Artist"));
    assert_eq!(tools.search("music", true).await.unwrap().len(), 1);
    assert!(
        tools
            .search("explode", false)
            .await
            .unwrap_err()
            .contains("Extractor unavailable")
    );
    assert!(tools.search(" ", false).await.is_err());
    let stream = tools.resolve("abcdefghijk").await.unwrap();
    assert_eq!(stream.headers["User-Agent"], "fixture-agent");
    assert!(tools.resolve("unsafe_____").await.is_err());
}

#[test]
fn source_titles_prefer_music_and_never_infer_artist_from_uploader() {
    let tracks = parse_search(r#"{"entries":[
      {"id":"abcdefghijk","title":"Video Title (Official)","track":"Music Title","artist":" Artist ","uploader":"Channel"},
      {"id":"12345678901","title":"Raw Video","uploader":"Uploader","channel":"Channel"},
      {"id":"abcdefghij2","title":"Fallback Title","track":"  ","artist":"  "},
      {"id":"abcdefghij3","title":"Multi Artist","artists":["One","  ","Two"]}
    ]}"#).unwrap();
    assert_eq!(tracks[0].title, "Music Title");
    assert_eq!(tracks[0].raw_title.as_deref(), Some("Music Title"));
    assert_eq!(tracks[0].artist.as_deref(), Some("Artist"));
    assert_eq!(tracks[1].title, "Raw Video");
    assert_eq!(tracks[1].raw_title.as_deref(), Some("Raw Video"));
    assert!(tracks[1].artist.is_none());
    assert_eq!(tracks[2].title, "Fallback Title");
    assert!(tracks[2].artist.is_none());
    assert_eq!(tracks[3].artist.as_deref(), Some("One, Two"));
    let serialized = serde_json::to_value(&tracks[0]).unwrap();
    assert!(serialized.get("uploader").is_none());
    assert!(serialized.get("channel").is_none());
}

#[tokio::test]
async fn music_extractor_metadata_persists_separately_from_video_and_personal_titles() {
    let tools = resolver();
    let music = tools.music_details("abcdefghijk").await.unwrap();
    assert!(music.music_metadata);
    assert_eq!(music.title, "Fixture Music Title");
    assert_eq!(music.raw_title.as_deref(), Some("Fixture Music Title"));
    assert_eq!(music.artist.as_deref(), Some("Metadata Artist"));
    let fallback = tools.music_details("12345678901").await.unwrap();
    assert_eq!(fallback.title, "Video Without Music Metadata");
    assert_eq!(fallback.raw_title.as_deref(), Some(fallback.title.as_str()));
    assert!(fallback.artist.is_none());
    let root = tempfile::tempdir().unwrap();
    let library = tauri_app_lib::catalogue::Catalogue::new(root.path()).unwrap();
    let video = parse_search(
        r#"{"entries":[{"id":"abcdefghijk","title":"Video Title","uploader":"Channel"}]}"#,
    )
    .unwrap()
    .pop()
    .unwrap();
    library.remember(video.clone(), "add").unwrap();
    library.remember(music, "remember").unwrap();
    let saved = library.remember(video, "favorite").unwrap();
    assert_eq!(saved.title, "Fixture Music Title");
    assert_eq!(saved.raw_title.as_deref(), Some("Fixture Music Title"));
    assert_eq!(saved.artist.as_deref(), Some("Metadata Artist"));
}
