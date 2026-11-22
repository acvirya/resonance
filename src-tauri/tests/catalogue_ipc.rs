use serde_json::{Value, json};
use tauri::{WebviewWindowBuilder, ipc, test, webview::InvokeRequest};
use tauri_app_lib::{
    catalogue::batch as track_batch,
    catalogue::{Catalogue, commands},
    history, llm_metadata,
    media_storage::commands as storage_commands,
    online::OnlineState,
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
    let catalogue = Catalogue::new(profile.path()).unwrap();
    let app = test::mock_builder()
        .manage(catalogue.storage().clone())
        .manage(catalogue)
        .manage(OnlineState::new(YoutubeResolver::new(Tools::default())).unwrap())
        .invoke_handler(tauri::generate_handler![
            commands::library_action,
            commands::library_query,
            commands::library_tracks,
            storage_commands::available_audio_ids,
            history::undo_history,
            history::undo_change,
            llm_metadata::metadata_edit,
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
    use tauri_app_lib::online;

    let profile = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(profile.path()).unwrap();
    let tool = PathBuf::from(env!("CARGO_BIN_EXE_resonance-test-tool"));
    let resolver = YoutubeResolver::new(Tools::external(tool.clone(), tool));
    let app = test::mock_builder()
        .manage(catalogue.clone())
        .manage(resolver.clone())
        .manage(OnlineState::with_catalogue(resolver, catalogue).unwrap())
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

#[test]
fn media_storage_ipc_and_catalogue_share_download_state_and_undo() {
    use tauri_app_lib::media_storage::{audit, usage};

    let profile = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(profile.path()).unwrap();
    let storage = catalogue.storage().clone();
    let id = "abcdefghijk";
    let track = serde_json::from_value(json!({
        "id": format!("youtube:{id}"), "youtubeId": id, "source": "youtube",
        "title": "Pinned fixture", "duration": 10
    }))
    .unwrap();
    catalogue.remember(track, "favorite").unwrap();
    let source = profile.path().join("fixture.m4a");
    let audio = b"small fixture";
    std::fs::write(&source, audio).unwrap();
    storage
        .publish(
            id,
            &source,
            "m4a",
            "audio/mp4",
            true,
            storage.generation(id).unwrap().unwrap(),
            Some(b"test cover"),
        )
        .unwrap();

    let app = test::mock_builder()
        .manage(
            OnlineState::with_catalogue(YoutubeResolver::new(Tools::default()), catalogue.clone())
                .unwrap(),
        )
        .manage(catalogue.audio_cache())
        .manage(catalogue)
        .manage(storage)
        .invoke_handler(tauri::generate_handler![
            commands::library_query,
            commands::delete_download,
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
    assert_eq!(availability(), json!([id]));
    assert_eq!(usage()["downloadBytes"], audio.len());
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
