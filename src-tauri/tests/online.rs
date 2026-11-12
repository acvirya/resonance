#![cfg(feature = "test-tools")]
use std::{path::PathBuf, sync::Mutex};
use tauri_app_lib::online::{
    Provider, Tools, fallback, merge_search, parse_search, validate_stream_url, video_url,
};

fn tools() -> Tools {
    let path = PathBuf::from(env!("CARGO_BIN_EXE_resonance-test-tool"));
    Tools::external(path.clone(), path)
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
    assert_eq!(tools().search_all("fixture").await.unwrap().len(), 1);
    let (_bundle, tools) = bundled_tools();
    assert_eq!(
        tools.search_all("explode").await.unwrap()[0].title,
        "NewPipe Song"
    );
    assert!(tools.search_all("bothfail").await.is_err());
}

fn bundled_tools() -> (tempfile::TempDir, Tools) {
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
    (directory, tools)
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
    assert_eq!(
        tools.search("explode", true).await.unwrap()[0].title,
        "NewPipe Song"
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
    assert!(video_url("abcdefghijk").is_ok());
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
    let tools = tools();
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
