use serde_json::{Value, json};
use tauri::{WebviewWindowBuilder, ipc, test, webview::InvokeRequest};
use tauri_app_lib::{
    history,
    library::{Library, commands},
    metadata_ai,
};

#[test]
fn catalogue_and_undo_work_through_ipc_without_extractors() {
    let profile = tempfile::tempdir().unwrap();
    let app = test::mock_builder()
        .manage(Library::new(profile.path()).unwrap())
        .invoke_handler(tauri::generate_handler![
            commands::library_action,
            commands::library_query,
            commands::library_tracks,
            commands::available_audio_ids,
            history::undo_history,
            history::undo_change,
            metadata_ai::metadata_edit,
        ])
        .build(test::mock_context(test::noop_assets()))
        .unwrap();
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let invoke = |cmd: &str, body: Value| -> Value {
        let origin = if cfg!(any(windows, target_os = "android")) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        test::get_ipc_response(
            &webview,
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
    };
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
    assert_eq!(invoke("library_query", query)["total"], 0);
}
