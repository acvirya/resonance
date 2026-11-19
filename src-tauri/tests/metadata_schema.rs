use serde_json::{Value, json};
use tauri_app_lib::{library::Library, models::Track};

fn track() -> Track {
    serde_json::from_value(json!({
        "id":"youtube:abcdefghijk", "youtubeId":"abcdefghijk", "source":"youtube",
        "title":"Original", "rawTitle":"Source title", "musicMetadata":true,
        "artist":"Artist", "album":"Album", "duration":60
    }))
    .unwrap()
}
fn assert_clean(value: &Value) {
    for key in ["albumArtist", "genre", "year", "trackNumber", "discNumber"] {
        assert!(value.get(key).is_none(), "unexpected metadata {key}");
    }
}
fn stored(root: &std::path::Path) -> Value {
    let sql = rusqlite::Connection::open(root.join("data/local.db")).unwrap();
    let json: String = sql
        .query_row("SELECT json FROM tracks", [], |r| r.get(0))
        .unwrap();
    serde_json::from_str(&json).unwrap()
}

#[test]
fn schema_upgrade_removes_legacy_metadata_and_old_undo_cannot_restore_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = Library::new(dir.path()).unwrap();
    db.remember(track(), "favorite").unwrap();
    db.playlist_mutate("mix", "create", Some("Mix".into()), None, None)
        .unwrap();
    db.playlist_mutate("mix", "add", None, None, Some(track()))
        .unwrap();
    let audio = dir.path().join("staging/source");
    std::fs::write(&audio, b"immutable audio").unwrap();
    let asset = db
        .publish(
            "abcdefghijk",
            &audio,
            "m4a",
            "audio/mp4",
            true,
            db.generation("abcdefghijk").unwrap().unwrap(),
            Some(b"cover"),
        )
        .unwrap();
    let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
    sql.execute_batch("DROP TRIGGER tracks_metadata_insert; DROP TRIGGER tracks_metadata_update; PRAGMA user_version=4;").unwrap();
    let legacy = "UPDATE tracks SET json=json_set(json,'$.albumArtist','Legacy artist','$.genre','Rock','$.year',2020,'$.trackNumber',3,'$.discNumber',1)";
    sql.execute_batch(legacy).unwrap();
    // Record an inverse command containing legacy JSON, as an old release would.
    let mut edited = track();
    edited.title = "Personal title".into();
    db.remember(edited, "metadata").unwrap();
    sql.execute_batch(legacy).unwrap();
    assert_eq!(stored(dir.path())["year"], 2020);
    let history = serde_json::to_value(db.undo_history().unwrap()).unwrap();
    let playlists = serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap();
    drop(sql);
    drop(db);

    for _ in 0..2 {
        let db = Library::new(dir.path()).unwrap();
        assert_clean(&stored(dir.path()));
        assert_eq!(
            serde_json::to_value(db.undo_history().unwrap()).unwrap(),
            history
        );
        assert_eq!(
            serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap(),
            playlists
        );
        let saved = db.get("abcdefghijk").unwrap().unwrap();
        assert_eq!(saved.title, "Personal title");
        assert_eq!(saved.raw_title.as_deref(), Some("Source title"));
        assert!(saved.downloaded && saved.in_library && saved.is_favorite == Some(true));
    }
    let db = Library::new(dir.path()).unwrap();
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    assert_eq!(stored(dir.path())["title"], "Original");
    assert_clean(&stored(dir.path()));
    let active = db.asset_dir("abcdefghijk");
    assert_eq!(
        std::fs::read(active.join(format!("{}.m4a", asset.sha256))).unwrap(),
        b"immutable audio"
    );
    assert_eq!(
        std::fs::read(active.join(asset.cover.unwrap())).unwrap(),
        b"cover"
    );
    assert_eq!(
        serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap(),
        playlists
    );
    let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
    assert_eq!(
        sql.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        8
    );
    assert_eq!(
        sql.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
}

#[test]
fn legacy_backups_import_without_deprecated_fields_and_exports_remain_clean() {
    let dir = tempfile::tempdir().unwrap();
    let db = Library::new(dir.path()).unwrap();
    db.remember(track(), "favorite").unwrap();
    let files = tempfile::tempdir().unwrap();
    let path = files.path().join("backup.json");
    db.export_catalogue(&path).unwrap();
    let mut backup: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_clean(&backup["tracks"][0]["track"]);
    for (key, value) in json!({"albumArtist":"Legacy", "genre":"Rock", "year":"unknown", "trackNumber":3, "discNumber":1}).as_object().unwrap() {
        backup["tracks"][0]["track"][key] = value.clone();
    }
    std::fs::write(&path, serde_json::to_vec(&backup).unwrap()).unwrap();
    let destination = tempfile::tempdir().unwrap();
    let restored = Library::new(destination.path()).unwrap();
    restored.import_catalogue(&path).unwrap();
    assert_clean(&stored(destination.path()));
    assert_eq!(stored(destination.path())["album"], "Album");
    assert_eq!(
        restored.get("abcdefghijk").unwrap().unwrap().is_favorite,
        Some(true)
    );
    restored.export_catalogue(&path).unwrap();
    let exported: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_clean(&exported["tracks"][0]["track"]);
}
