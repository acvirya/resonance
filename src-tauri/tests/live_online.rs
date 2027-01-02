//! Opt-in network smoke tests using only the application's bundled components.
use tauri_app_lib::catalogue::Catalogue;
use tauri_app_lib::{
    playback::proxy::StreamProxy,
    youtube_resolver::{Tools, YoutubeResolver},
};

#[tokio::test]
#[ignore = "requires prepared bundle and access to YouTube"]
async fn newpipe_artist_search_preserves_unicode_in_queries_and_results() {
    let tools = YoutubeResolver::new(Tools::default());
    for query in ["Minato Aqua", "湊あくあ"] {
        let artists = tools.search_artists(query, None).await.unwrap().artists;
        assert!(
            artists.iter().any(|artist| {
                artist.id == "UC1opHUrw8rvnsadT-iGp7Cg" && artist.name.contains("湊あくあ")
            }),
            "missing Japanese channel name for {query}: {artists:?}"
        );
    }
}

#[tokio::test]
#[ignore = "requires prepared bundle and access to YouTube"]
async fn searches_artists_and_opens_real_channel_and_music_topic_catalogues() {
    use tauri_app_lib::youtube_resolver::artists::ArtistSource;
    let tools = YoutubeResolver::new(Tools::default());

    let artists = tools.search_artists("Ado", None).await.unwrap().artists;
    for (id, source) in [
        ("UC5DHwv9N4OQ9AWtKr8YSefw", ArtistSource::YoutubeMusic),
        ("UCln9P4Qm3-EAY4aiEPmRwEA", ArtistSource::Youtube),
    ] {
        let artist = artists.iter().find(|artist| artist.id == id).unwrap();
        assert_eq!(artist.source, source);
        let first = tools.artist_tracks(id, 0, source).await.unwrap();
        let operation = match source {
            ArtistSource::YoutubeMusic => "artist-catalogue",
            ArtistSource::Youtube => "channel-videos",
        };
        assert_eq!(
            first.source,
            source,
            "Unexpected artist catalogue fallback for {id}. Last preferred request {:?}",
            tauri_app_lib::diagnostics::events()
                .iter()
                .rfind(|event| event.operation == operation)
        );
        assert_eq!(first.tracks.len(), 30);
        let next = tools
            .artist_tracks(id, first.next_offset.unwrap(), source)
            .await
            .unwrap();
        assert!(
            next.tracks
                .iter()
                .all(|track| !first.tracks.iter().any(|first| track.id == first.id))
        );
    }
}

#[tokio::test]
#[ignore = "requires prepared bundle and access to YouTube"]
async fn artist_track_search_finds_real_channel_results_and_supports_backups() {
    use tauri_app_lib::youtube_resolver::artists::{ArtistSearchMode, ArtistSource};
    let tools = YoutubeResolver::new(Tools::default());
    let channel = "UCln9P4Qm3-EAY4aiEPmRwEA";
    let query = "\u{5531}";
    let page = tools
        .search_artist_tracks(channel, query, 0, ArtistSource::Youtube, None)
        .await
        .unwrap();
    assert_eq!(page.search_mode, Some(ArtistSearchMode::Youtube));
    assert!(
        page.tracks
            .iter()
            .any(|track| track.youtube_id.as_deref() == Some("pgXpM4l_MwI"))
    );

    let first = tools
        .search_artist_tracks(channel, "ado", 0, ArtistSource::Youtube, None)
        .await
        .unwrap();
    let next = tools
        .search_artist_tracks(
            channel,
            "ado",
            first.next_offset.unwrap(),
            ArtistSource::Youtube,
            first.search_mode,
        )
        .await
        .unwrap();
    // YouTube may reorder results and repeat videos between separate requests.
    assert!(
        next.tracks
            .iter()
            .any(|track| first.tracks.iter().all(|first| first.id != track.id))
    );

    let backup = tools
        .search_artist_tracks(
            channel,
            "ado",
            0,
            ArtistSource::Youtube,
            Some(ArtistSearchMode::Newpipe),
        )
        .await
        .unwrap();
    assert!(!backup.tracks.is_empty());
    assert!(
        backup
            .tracks
            .iter()
            .all(|track| track.title.to_lowercase().contains("ado"))
    );

    let topic = tools
        .search_artist_tracks(
            "UC5DHwv9N4OQ9AWtKr8YSefw",
            "Show",
            0,
            ArtistSource::YoutubeMusic,
            None,
        )
        .await
        .unwrap();
    assert_eq!(topic.search_mode, Some(ArtistSearchMode::YoutubeMusic));
    assert!(
        topic
            .tracks
            .iter()
            .any(|track| track.music_metadata && track.title.to_lowercase().contains("show"))
    );
}

#[tokio::test]
#[ignore = "requires prepared bundle and access to YouTube"]
async fn searches_youtube_and_music_and_streams_real_audio_bytes() {
    let tools = YoutubeResolver::new(Tools::default());
    let query = std::env::var("RESONANCE_LIVE_QUERY").unwrap_or("yt-dlp test video".into());
    let tracks = tools
        .search_all(&query, 0)
        .await
        .expect("combined YouTube/Music search")
        .tracks;
    assert!(!tracks.is_empty());
    let unique: std::collections::HashSet<_> = tracks.iter().map(|track| &track.id).collect();
    assert_eq!(unique.len(), tracks.len());
    assert!(
        !tools
            .search(&query, true)
            .await
            .expect("YouTube Music search")
            .is_empty()
    );
    let (_, stream) = tools
        .resolve_with_provider(tracks[0].youtube_id.as_deref().unwrap(), None, true)
        .await
        .expect("stream extraction");
    let url = StreamProxy::start().unwrap().register(stream).unwrap();
    let response = reqwest::Client::new()
        .get(url)
        .header("Range", "bytes=0-1023")
        .timeout(std::time::Duration::from_secs(45))
        .send()
        .await
        .expect("proxy request");
    assert!(
        response.status().is_success(),
        "upstream status {}",
        response.status()
    );
    assert!(!response.bytes().await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "requires prepared bundle and access to YouTube"]
async fn combined_track_search_loads_more_real_results() {
    let resolver = YoutubeResolver::new(Tools::default());
    let first = resolver.search_all("Ado", 0).await.unwrap();
    let second = resolver
        .search_all("Ado", first.next_offset.unwrap())
        .await
        .unwrap();
    assert_eq!(second.previous_offset, Some(0));
    assert!(
        second
            .tracks
            .iter()
            .any(|track| first.tracks.iter().all(|seen| seen.id != track.id))
    );
}

#[tokio::test]
#[ignore = "requires prepared bundle and access to YouTube"]
async fn caches_a_complete_live_stream_and_serves_it_after_cache_restart() {
    let tools = YoutubeResolver::new(Tools::default());
    let id = std::env::var("RESONANCE_LIVE_VIDEO").unwrap_or("jNQXAC9IVRw".into());
    let (_, stream) = tools.resolve_with_provider(&id, None, true).await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let cache = Catalogue::new(directory.path()).unwrap().audio_cache();
    let proxy = StreamProxy::start().unwrap();
    let url = proxy
        .register_caching(stream, id.clone(), cache.clone(), false)
        .unwrap();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .unwrap();
    let response = client
        .get(url)
        .header("Range", "bytes=0-")
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let bytes = response.bytes().await.unwrap();
    assert!(!bytes.is_empty());
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while cache.status().await.unwrap().tracks == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("complete CDN response should be cached");
    let restored = Catalogue::new(directory.path()).unwrap().audio_cache();
    let audio = restored.lookup(&id, None).await.unwrap();
    assert_eq!(audio.bytes, bytes.len() as u64);
    let url = proxy.register_cached(audio).unwrap();
    let response = client
        .get(url)
        .header("Range", "bytes=0-127")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::PARTIAL_CONTENT);
    assert_eq!(&response.bytes().await.unwrap()[..], &bytes[..128]);
}

#[tokio::test]
#[ignore = "requires prepared bundle and access to YouTube"]
async fn downloads_native_audio_and_sidecar_then_reuses_the_same_asset_without_extractors() {
    use sha2::{Digest, Sha256};
    use tauri_app_lib::downloads::{Downloads, download_managed};
    let id = std::env::var("RESONANCE_LIVE_VIDEO").unwrap_or("jNQXAC9IVRw".into());
    let directory = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(directory.path()).unwrap();
    let state = Downloads::new(YoutubeResolver::new(Tools::default()), catalogue.clone());
    let track=serde_json::from_value(serde_json::json!({"id":format!("youtube:{id}"),"youtubeId":id,"source":"youtube","title":"Live fixture","duration":0})).unwrap();
    let downloaded = tokio::time::timeout(
        std::time::Duration::from_secs(90),
        download_managed(&state, "live".into(), id.clone(), track, |_| {}),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(downloaded.in_library && downloaded.downloaded);
    let asset = catalogue.storage().asset(&id).unwrap().unwrap();
    let bytes = std::fs::read(downloaded.file_path.as_ref().unwrap()).unwrap();
    assert_eq!(asset.sha256, format!("{:x}", Sha256::digest(&bytes)));
    assert!(
        asset.cover.is_some(),
        "YouTube thumbnail should be stored alongside the audio"
    );
    let restored = Catalogue::new(directory.path()).unwrap();
    let offline = Downloads::new(
        YoutubeResolver::new(Tools::external(
            "missing-extractor".into(),
            "missing-ffmpeg".into(),
        )),
        restored,
    );
    let reused = download_managed(&offline, "reuse".into(), id, downloaded.clone(), |_| {})
        .await
        .unwrap();
    assert_eq!(downloaded.file_path, reused.file_path);
    assert_eq!(std::fs::read(reused.file_path.unwrap()).unwrap(), bytes);
}
