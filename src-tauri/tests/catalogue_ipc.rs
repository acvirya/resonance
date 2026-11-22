use serde_json::{Value, json};
use tauri::{WebviewWindowBuilder, ipc, test, webview::InvokeRequest};
use tauri_app_lib::{
    catalogue::{Catalogue, commands},
    catalogue_actions,
    downloads::{self, Downloads},
    history, llm_metadata,
    media_storage::commands as storage_commands,
    playback::{self, Playback},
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

#[cfg(feature = "test-tools")]
#[test]
fn bilibili_link_looks_up_one_video_and_resolves_to_the_playback_proxy() {
    use std::path::PathBuf;
    use tauri_app_lib::{bilibili_resolver::BilibiliResolver, online};

    let profile = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(profile.path()).unwrap();
    let tool = PathBuf::from(env!("CARGO_BIN_EXE_resonance-test-tool"));
    let youtube = YoutubeResolver::new(Tools::external(tool.clone(), tool.clone()));
    let playback = Playback::new(youtube.clone(), catalogue.audio_cache()).unwrap();
    let app = test::mock_builder()
        .manage(catalogue)
        .manage(youtube)
        .manage(BilibiliResolver::new(tool))
        .manage(playback)
        .invoke_handler(tauri::generate_handler![
            online::search_online,
            playback::resolve_bilibili_stream,
            commands::library_query,
        ])
        .build(test::mock_context(test::noop_assets()))
        .unwrap();
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let result = invoke(
        &webview,
        "search_online",
        json!({"query":"https://www.bilibili.com/en/video/BV1b4KPeYE5J/"}),
    );
    let tracks = result["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["source"], "bilibili");
    assert_eq!(tracks[0]["id"], "bilibili:BV1b4KPeYE5J");
    assert_eq!(tracks[0]["title"], "Bilibili fixture");
    assert_eq!(tracks[0]["artist"], Value::Null);
    assert_eq!(tracks[0]["youtubeId"], Value::Null);
    assert_eq!(result["nextOffset"], Value::Null);
    assert_eq!(result["previousOffset"], Value::Null);
    let stream = invoke(
        &webview,
        "resolve_bilibili_stream",
        json!({"videoId":"BV1b4KPeYE5J"}),
    );
    assert_eq!(stream["provider"], "yt-dlp");
    let url = reqwest::Url::parse(stream["url"].as_str().unwrap()).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    assert!(url.path().starts_with("/stream/"));
    assert_eq!(
        invoke(
            &webview,
            "library_query",
            json!({"query":{"scope":"library"}})
        )["total"],
        0
    );
}

#[test]
fn catalogue_and_undo_work_through_ipc_without_extractors() {
    let profile = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(profile.path()).unwrap();
    let app = test::mock_builder()
        .manage(catalogue.storage().clone())
        .manage(Downloads::new(
            YoutubeResolver::new(Tools::default()),
            catalogue.clone(),
        ))
        .manage(catalogue)
        .invoke_handler(tauri::generate_handler![
            commands::library_action,
            commands::library_query,
            commands::library_tracks,
            storage_commands::available_audio_ids,
            history::undo_history,
            history::undo_change,
            llm_metadata::metadata_edit,
            catalogue_actions::track_batch,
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
    use tauri_app_lib::{bilibili_resolver::BilibiliResolver, online};

    let profile = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(profile.path()).unwrap();
    let tool = PathBuf::from(env!("CARGO_BIN_EXE_resonance-test-tool"));
    let resolver = YoutubeResolver::new(Tools::external(tool.clone(), tool.clone()));
    let app = test::mock_builder()
        .manage(catalogue.clone())
        .manage(BilibiliResolver::new(tool))
        .manage(resolver)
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
    let search =
        || invoke(&webview, "search_online", json!({"query": "fixture"}))["tracks"].clone();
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
    let next = invoke(
        &webview,
        "search_online",
        json!({"query": "pagination", "offset": 20}),
    );
    assert_eq!(next["previousOffset"], 0);
    assert_eq!(next["nextOffset"], serde_json::Value::Null);
    assert_eq!(next["tracks"][0]["title"], "Video 25");
    let page = invoke(
        &webview,
        "online_artist_tracks",
        json!({"channelId": "UC0000000000000000000000", "offset": 0, "source": "youtube"}),
    );
    assert_eq!(page["name"], "Fixture Channel");
    assert_eq!(page["tracks"][0]["title"], "Video 1");
    assert_eq!(page["nextOffset"], 30);
    let mut saved_upload = page["tracks"][0].clone();
    saved_upload["title"] = json!("Saved upload title");
    invoke(
        &webview,
        "library_action",
        json!({"action": "favorite", "track": saved_upload}),
    );
    let matches = invoke(
        &webview,
        "online_artist_tracks",
        json!({
            "channelId": "UC0000000000000000000000",
            "offset": 0,
            "source": "youtube",
            "query": "唱 & live?",
            "searchMode": "youtube"
        }),
    );
    assert_eq!(matches["searchMode"], "youtube");
    assert_eq!(matches["tracks"][0]["title"], "Saved upload title");
    assert_eq!(matches["tracks"][0]["isFavorite"], true);
    let status = invoke(&webview, "online_status", json!({}));
    assert!(status["ytDlp"]["Ok"].is_string());
}

#[test]
fn playback_and_downloads_share_audio_and_catalogue_undo_through_ipc() {
    use tauri_app_lib::media_storage::{audit, usage};

    let profile = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(profile.path()).unwrap();
    let storage = catalogue.storage().clone();
    let id = "abcdefghijk";
    let track = json!({
        "id": format!("youtube:{id}"), "youtubeId": id, "source": "youtube",
        "title": "Pinned fixture", "duration": 10, "coverUrl": "invalid-cover"
    });
    catalogue
        .remember(serde_json::from_value(track.clone()).unwrap(), "favorite")
        .unwrap();
    let source = profile.path().join("fixture.m4a");
    let audio = b"small fixture";
    std::fs::write(&source, audio).unwrap();
    storage
        .publish(
            id,
            &source,
            "m4a",
            "audio/mp4",
            false,
            storage.generation(id).unwrap().unwrap(),
            Some(b"test cover"),
        )
        .unwrap();

    let cache = catalogue.audio_cache();
    let resolver = YoutubeResolver::new(Tools::external(
        "missing-tool".into(),
        "missing-ffmpeg".into(),
    ));
    let app = test::mock_builder()
        .manage(Playback::new(resolver.clone(), cache.clone()).unwrap())
        .manage(Downloads::new(resolver, catalogue.clone()))
        .manage(cache)
        .manage(catalogue)
        .manage(storage)
        .invoke_handler(tauri::generate_handler![
            commands::library_query,
            catalogue_actions::delete_download,
            playback::prepare_stream,
            playback::consume_prepared_stream,
            playback::resolve_stream,
            downloads::download_track,
            storage_commands::available_audio_ids,
            storage_commands::library_cover,
            storage_commands::clear_audio_cache,
            storage_commands::audio_cache_status,
            audit::catalogue_audit,
            usage::storage_usage,
            history::undo_history,
            history::undo_change,
        ])
        .build(test::mock_context(test::noop_assets()))
        .unwrap();
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let invoke = |cmd, body| invoke(&webview, cmd, body);
    let availability = || invoke("available_audio_ids", json!({"ids": [id]}));
    let usage = || invoke("storage_usage", json!({}));
    let prepared = invoke(
        "prepare_stream",
        json!({"preparationId": "queued-next", "youtubeId": id}),
    );
    assert!(prepared["provider"].is_null());
    invoke(
        "consume_prepared_stream",
        json!({"preparationId": "queued-next"}),
    );
    let stream_bytes = |url: &Value| {
        tauri::async_runtime::block_on(async {
            reqwest::get(url.as_str().unwrap())
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .bytes()
                .await
                .unwrap()
        })
    };
    assert_eq!(stream_bytes(&prepared["url"]).as_ref(), audio);
    assert_eq!(usage()["cacheBytes"], audio.len());
    assert_eq!(usage()["downloadBytes"], 0);

    let pinned = invoke(
        "download_track",
        json!({"jobId": "keep-offline", "youtubeId": id, "metadataSnapshot": track}),
    );
    assert_eq!(pinned["downloaded"], true);
    assert_eq!(usage()["cacheBytes"], 0);
    assert_eq!(availability(), json!([id]));
    assert_eq!(usage()["downloadBytes"], audio.len());
    let offline = invoke(
        "resolve_stream",
        json!({"youtubeId": id, "offlineOnly": true}),
    );
    assert!(offline["provider"].is_null());
    assert_eq!(stream_bytes(&offline["url"]).as_ref(), audio);
    assert_eq!(invoke("audio_cache_status", json!({}))["downloadTracks"], 1);
    assert_eq!(
        invoke("library_cover", json!({"youtubeId": id})),
        "data:image/jpeg;base64,dGVzdCBjb3Zlcg=="
    );
    assert_eq!(
        invoke(
            "catalogue_audit",
            json!({"repair": false, "jobId": "ipc-audit"})
        )["corrupt"],
        0
    );
    assert_eq!(invoke("clear_audio_cache", json!({}))["downloadTracks"], 1);

    let track = invoke("delete_download", json!({"youtubeId": id}));
    assert_eq!(track["inLibrary"], true);
    assert_eq!(track["isFavorite"], true);
    assert_eq!(track["downloaded"], false);
    assert_eq!(availability(), json!([]));
    assert_eq!(usage()["downloadBytes"], 0);

    let history = invoke("undo_history", json!({}));
    invoke("undo_change", json!({"id": history[0]["id"]}));
    assert_eq!(availability(), json!([id]));
    let page = invoke("library_query", json!({"query": {"scope": "library"}}));
    assert_eq!(page["tracks"][0]["downloaded"], true);
}

#[test]
fn metadata_review_indexes_only_approved_titles_and_undo_reopens_the_proposal() {
    use llm_metadata::{MetadataStore, Outcome, Usage};

    let profile = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(profile.path()).unwrap();
    let store = MetadataStore::new(&catalogue);
    let id = "abcdefghijk";
    let track = serde_json::from_value(json!({
        "id": format!("youtube:{id}"), "youtubeId": id, "source": "youtube",
        "title": "Source title", "artist": "Source performer", "duration": 120
    }))
    .unwrap();
    catalogue.remember(track, "add").unwrap();
    store.enqueue_metadata(id, false).unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    let proposal = serde_json::from_value(json!({
        "fields": {
            "titles": [
                {"name": "????????", "textLanguage": "Japanese"},
                {"name": "Natsuiro Camera Roll", "textLanguage": "Japanese"}
            ],
            "artists": ["Performer"]
        }
    }))
    .unwrap();
    store
        .finish_metadata(
            &work,
            &store.metadata_configuration().unwrap(),
            &Outcome {
                usage: Usage::default(),
                result: Ok(proposal),
            },
        )
        .unwrap();

    let app = test::mock_builder()
        .manage(catalogue)
        .manage(store)
        .invoke_handler(tauri::generate_handler![
            llm_metadata::metadata_jobs,
            llm_metadata::metadata_approve,
            commands::library_query,
            history::undo_history,
            history::undo_change,
        ])
        .build(test::mock_context(test::noop_assets()))
        .unwrap();
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let invoke = |cmd, body| invoke(&webview, cmd, body);
    let jobs = |category| {
        invoke(
            "metadata_jobs",
            json!({"category": category, "search": "", "offset": 0}),
        )
    };
    let lookup = || {
        invoke(
            "library_query",
            json!({"query": {"scope": "library", "search": "Natsuiro Camera Roll"}}),
        )
    };
    assert_eq!(lookup()["total"], 0);
    let ready = jobs("confirmation");
    assert_eq!(ready["items"][0]["track"]["title"], "Source title");
    assert_eq!(ready["items"][0]["token"], work.token);

    let accepted = invoke(
        "metadata_approve",
        json!({
            "youtubeId": id, "token": work.token, "replaceEdits": false,
            "edits": {"contextDescription": "Reviewed via IPC"}
        }),
    );
    assert_eq!(accepted["title"], "????????");
    assert_eq!(accepted["artist"], "Performer");
    assert_eq!(
        accepted["metadata"]["contextDescription"],
        "Reviewed via IPC"
    );
    assert_eq!(lookup()["total"], 1);
    assert_eq!(jobs("confirmation")["total"], 0);

    let history = invoke("undo_history", json!({}));
    assert_eq!(history[0]["label"], "Apply AI metadata");
    invoke("undo_change", json!({"id": history[0]["id"]}));
    assert_eq!(lookup()["total"], 0);
    assert_eq!(jobs("confirmation"), ready);
}
