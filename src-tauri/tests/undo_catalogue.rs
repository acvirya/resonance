use tauri_app_lib::{
    library::{Library, Query},
    models::Track,
};
fn track(id: &str) -> Track {
    serde_json::from_value(serde_json::json!({"id":"legacy","source":"youtube","youtubeId":id,"title":"Original","duration":60})).unwrap()
}
fn undo(db: &Library) {
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
}

#[test]
fn undo_preserves_embedded_nul_unicode_and_expires_old_events() {
    let dir = tempfile::tempdir().unwrap();
    let db = Library::new(dir.path()).unwrap();
    db.playlist_mutate("mix", "create", Some("未だ\0青い '".into()), None, None)
        .unwrap();
    db.playlist_mutate("mix", "rename", Some("New".into()), None, None)
        .unwrap();
    undo(&db);
    assert_eq!(
        serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap()[0]["name"],
        "未だ\0青い '"
    );
    let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
    sql.execute("UPDATE undo_events SET created=0", []).unwrap();
    assert!(db.undo_history().unwrap().is_empty());
    for i in 0..55 {
        db.playlist_mutate("mix", "rename", Some(format!("Name {i}")), None, None)
            .unwrap();
    }
    assert_eq!(db.undo_history().unwrap().len(), 50);
}
#[tokio::test]
async fn undo_clear_cache_restores_only_cache_and_does_not_change_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let cache = tauri_app_lib::audio_cache::AudioCache::new(dir.path()).unwrap();
    for id in ["abcdefghijk", "12345678901"] {
        cache.library.remember(track(id), "add").unwrap();
        let mut writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
        writer.write(b"data").await.unwrap();
        writer.finish().await.unwrap();
    }
    let audio = cache.lookup("12345678901", None).await.unwrap();
    cache
        .library
        .publish(
            "12345678901",
            &audio.path,
            "m4a",
            "audio/mp4",
            true,
            cache.library.generation("12345678901").unwrap().unwrap(),
            None,
        )
        .unwrap();
    cache.clear().await.unwrap();
    assert!(cache.lookup("abcdefghijk", None).await.is_none());
    undo(&cache.library);
    assert!(cache.lookup("abcdefghijk", None).await.is_some());
    assert!(
        cache
            .library
            .get("12345678901")
            .unwrap()
            .unwrap()
            .downloaded
    );
}

#[test]
fn undo_existing_upsert_preserves_membership_metadata_and_history_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = Library::new(dir.path()).unwrap();
    let original = db.remember(track("abcdefghijk"), "add").unwrap();
    let favorited = db.remember(original, "favorite").unwrap();
    let mut edited = favorited.clone();
    edited.title = "Edited ' title".into();
    db.remember(edited, "metadata").unwrap();
    db.remember(favorited, "recent").unwrap();
    let db = Library::new(dir.path()).unwrap();
    undo(&db);
    let restored = db.get("abcdefghijk").unwrap().unwrap();
    assert_eq!(restored.title, "Original");
    assert!(restored.in_library && restored.is_favorite == Some(true));
    assert_eq!(
        db.query(Query {
            scope: Some("recent".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        1
    );
    undo(&db);
    let restored = db.get("abcdefghijk").unwrap().unwrap();
    assert!(restored.in_library && restored.is_favorite != Some(true));
    undo(&db);
    assert!(!db.get("abcdefghijk").unwrap().unwrap().in_library);
}
#[test]
fn undo_favorite_auto_add_and_playlist_cascade_is_lifo_and_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let db = Library::new(dir.path()).unwrap();
    db.remember(track("abcdefghijk"), "favorite").unwrap();
    undo(&db);
    let restored = db.get("abcdefghijk").unwrap().unwrap();
    assert!(!restored.in_library && restored.is_favorite != Some(true));
    db.playlist_mutate("test", "create", Some("Mix".into()), None, None)
        .unwrap();
    db.playlist_mutate("test", "add", None, None, Some(track("abcdefghijk")))
        .unwrap();
    let earlier = db.undo_history().unwrap()[1].id.clone();
    assert!(db.undo_change(&earlier).is_err());
    db.playlist_mutate("test", "delete", None, None, None)
        .unwrap();
    undo(&db);
    assert_eq!(
        db.query(Query {
            playlist_id: Some("test".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        1
    );
    undo(&db);
    assert_eq!(
        db.query(Query {
            playlist_id: Some("test".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        0
    );
    assert!(!db.get("abcdefghijk").unwrap().unwrap().in_library);
}
#[test]
fn undo_removal_restores_audio_cover_favorite_and_playlist_without_rewriting_audio() {
    let dir = tempfile::tempdir().unwrap();
    let db = Library::new(dir.path()).unwrap();
    db.remember(track("abcdefghijk"), "favorite").unwrap();
    db.playlist_mutate("test", "create", Some("Mix".into()), None, None)
        .unwrap();
    db.playlist_mutate("test", "add", None, None, Some(track("abcdefghijk")))
        .unwrap();
    let audio = dir.path().join("staging/test.m4a");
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
    let source = db.asset_dir("abcdefghijk");
    db.remove("abcdefghijk").unwrap();
    assert!(!source.exists());
    undo(&db);
    assert_eq!(
        std::fs::read(source.join(format!("{}.m4a", asset.sha256))).unwrap(),
        b"immutable audio"
    );
    assert_eq!(
        std::fs::read(source.join(asset.cover.unwrap())).unwrap(),
        b"cover"
    );
    let restored = db.get("abcdefghijk").unwrap().unwrap();
    assert!(restored.in_library && restored.downloaded && restored.is_favorite == Some(true));
    assert_eq!(
        db.query(Query {
            playlist_id: Some("test".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        1
    );
    db.remove_download("abcdefghijk").unwrap();
    undo(&db);
    assert!(db.get("abcdefghijk").unwrap().unwrap().downloaded);
}

#[test]
fn undo_after_audio_eviction_restores_catalogue_without_claiming_offline_availability() {
    let dir = tempfile::tempdir().unwrap();
    let db = Library::new(dir.path()).unwrap();
    db.remember(track("abcdefghijk"), "favorite").unwrap();
    let source = dir.path().join("staging/audio");
    std::fs::write(&source, b"data").unwrap();
    db.publish(
        "abcdefghijk",
        &source,
        "m4a",
        "audio/mp4",
        true,
        db.generation("abcdefghijk").unwrap().unwrap(),
        None,
    )
    .unwrap();
    db.remove("abcdefghijk").unwrap();
    let undo_root = dir.path().join("undo");
    assert!(undo_root.starts_with(dir.path()));
    std::fs::remove_dir_all(undo_root).unwrap();
    undo(&db);
    let restored = db.get("abcdefghijk").unwrap().unwrap();
    assert!(restored.in_library && restored.is_favorite == Some(true));
    assert!(!restored.downloaded && db.asset("abcdefghijk").unwrap().is_none());
}
