use serde_json::{Value, json};
use tauri::{WebviewWindowBuilder, ipc, test, webview::InvokeRequest};
use tauri_app_lib::{
    history,
    library::{Library, commands},
    metadata_ai,
    online::OnlineState,
    track_batch,
    youtube_resolver::{Tools, YoutubeResolver},
};

fn invoke(webview: &tauri::WebviewWindow<test::MockRuntime>, cmd: &str, body: Value) -> Value {
    let origin = if cfg!(any(windows, target_os = "android")) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    test::get_ipc_response(
        webview,
        InvokeRequest {
            cmd: cmd.into(),
            callback: ipc::CallbackFn(0),
            error: ipc::CallbackFn(1),
            url: origin.parse().unwrap(),
            body: ipc::InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: test::INVOKE_KEY.into(),
        },
    )
    .unwrap()
    .deserialize()
    .unwrap()
}

#[test]
fn catalogue_and_undo_work_through_ipc_without_extractors() {
    let profile = tempfile::tempdir().unwrap();
    let app = test::mock_builder()
        .manage(Library::new(profile.path()).unwrap())
        .manage(OnlineState::new(YoutubeResolver::new(Tools::default())).unwrap())
        .invoke_handler(tauri::generate_handler![
            commands::library_action,
            commands::library_query,
            commands::library_tracks,
            commands::available_audio_ids,
            history::undo_history,
            history::undo_change,
            metadata_ai::metadata_edit,
            track_batch::track_batch,
        ])
        .build(test::mock_context(test::noop_assets()))
        .unwrap();
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let invoke = |cmd, body| invoke(&webview, cmd, body);
    let saved = invoke(
        "library_action",
        json!({"action": "add", "track": {
            "id": "youtube:abcdefghijk", "youtubeId": "abcdefghijk", "source": "youtube",
            "title": "IPC fixture", "duration": 120
        }}),
    );
    assert_eq!(saved["inLibrary"], true);
    let query = json!({"query": {"scope": "library", "limit": 20}});
    let page = invoke("library_query", query.clone());
    assert_eq!(page["total"], 1);
    assert_eq!(page["tracks"][0]["title"], "IPC fixture");
    let lookup = invoke(
        "library_tracks",
        json!({"ids": ["abcdefghijk", "12345678901", "abcdefghijk"]}),
    );
    assert_eq!(lookup, json!([saved, saved]));
    assert_eq!(
        invoke("available_audio_ids", json!({"ids": ["abcdefghijk"]})),
        json!([])
    );
    let edited = invoke(
        "metadata_edit",
        json!({"youtubeId": "abcdefghijk", "edits": {
            "titles": [{"textLanguage": "English", "name": "A searchable name"}], "contextDescription": "An IPC fixture"
        }}),
    );
    assert_eq!(edited["metadata"]["contextDescription"], "An IPC fixture");
    let aliases = json!({"query": {"scope": "library", "search": "searchable name"}});
    assert_eq!(invoke("library_query", aliases.clone())["total"], 1);
    let history = invoke("undo_history", json!({}));
    assert_eq!(history[0]["label"], "Edit metadata");
    invoke("undo_change", json!({"id": history[0]["id"]}));
    assert_eq!(invoke("library_query", aliases)["total"], 0);
    let history = invoke("undo_history", json!({}));
    assert_eq!(history[0]["label"], "Add to Collections");
    invoke("undo_change", json!({"id": history[0]["id"]}));
    assert_eq!(invoke("library_query", query.clone())["total"], 0);

    let added = invoke(
        "track_batch",
        json!({"action": "add", "tracks": [saved, {
            "id": "youtube:12345678901", "youtubeId": "12345678901", "source": "youtube",
            "title": "Another IPC fixture", "duration": 60
        }]}),
    );
    let tracks = added["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    assert!(tracks.iter().all(|track| track["inLibrary"] == true));
    assert_eq!(invoke("library_query", query.clone())["total"], 2);
    invoke("undo_change", json!({"id": added["changeId"]}));
    assert_eq!(invoke("library_query", query)["total"], 0);
}

#[cfg(feature = "test-tools")]
#[test]
fn online_search_overlays_saved_metadata_and_uses_shared_resolver_for_status() {
    use std::path::PathBuf;
    use tauri_app_lib::{audio_cache::AudioCache, online};

    let profile = tempfile::tempdir().unwrap();
    let cache = AudioCache::new(profile.path()).unwrap();
    let tool = PathBuf::from(env!("CARGO_BIN_EXE_resonance-test-tool"));
    let resolver = YoutubeResolver::new(Tools::external(tool.clone(), tool));
    let app = test::mock_builder()
        .manage(cache.library.clone())
        .manage(resolver.clone())
        .manage(OnlineState::with_cache(resolver, cache).unwrap())
        .invoke_handler(tauri::generate_handler![
            commands::library_action,
            online::search_online,
            online::online_artist_tracks,
            online::online_status,
        ])
        .build(test::mock_context(test::noop_assets()))
        .unwrap();
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let search = || invoke(&webview, "search_online", json!({"query": "fixture"}));
    let remote = search();
    assert_eq!(remote[0]["title"], "Fixture Song");
    assert_eq!(remote[0]["inLibrary"], false);
    let original = &remote[0];
    let mut saved = original.clone();
    saved["title"] = json!("Saved catalogue title");
    invoke(
        &webview,
        "library_action",
        json!({"action": "favorite", "track": saved}),
    );
    let results = search();
    assert_eq!(results[0]["id"], original["id"]);
    assert_eq!(results[0]["title"], "Saved catalogue title");
    assert_eq!(results[0]["inLibrary"], true);
    assert_eq!(results[0]["isFavorite"], true);
    let page = invoke(
        &webview,
        "online_artist_tracks",
        json!({"channelId": "UC0000000000000000000000", "offset": 0, "source": "youtube"}),
    );
    assert_eq!(page["name"], "Fixture Channel");
    assert_eq!(page["tracks"][0]["title"], "Video 1");
    assert_eq!(page["nextOffset"], 30);
    let status = invoke(&webview, "online_status", json!({}));
    assert!(status["ytDlp"]["Ok"].is_string());
}
