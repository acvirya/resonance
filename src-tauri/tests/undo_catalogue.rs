use tauri_app_lib::{
    catalogue::{Catalogue, Query},
    models::Track,
};
fn track(id: &str) -> Track {
    serde_json::from_value(serde_json::json!({"id":"legacy","source":"youtube","youtubeId":id,"title":"Original","duration":60})).unwrap()
}
fn undo(db: &Catalogue) {
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
}

#[test]
fn undo_preserves_embedded_nul_unicode_and_expires_old_events() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    db.playlist_mutate("mix", "create", Some("未だ\0青い '".into()), None)
        .unwrap();
    db.playlist_mutate("mix", "rename", Some("New".into()), None)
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
        db.playlist_mutate("mix", "rename", Some(format!("Name {i}")), None)
            .unwrap();
    }
    assert_eq!(db.undo_history().unwrap().len(), 50);
}
#[tokio::test]
async fn clear_cache_releases_audio_without_adding_undo_and_preserves_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(dir.path()).unwrap();
    let cache = catalogue.audio_cache();
    for id in ["abcdefghijk", "12345678901"] {
        catalogue.remember(track(id), "add").unwrap();
        let mut writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
        writer.write(b"data").await.unwrap();
        writer.finish().await.unwrap();
    }
    let audio = cache.lookup("12345678901", None).await.unwrap();
    catalogue
        .storage()
        .publish(
            "12345678901",
            &audio.path,
            "m4a",
            "audio/mp4",
            true,
            catalogue
                .storage()
                .generation("12345678901")
                .unwrap()
                .unwrap(),
            None,
        )
        .unwrap();
    let cached = cache.lookup("abcdefghijk", None).await.unwrap();
    let undo_ids = || {
        catalogue
            .undo_history()
            .unwrap()
            .into_iter()
            .map(|change| change.id)
            .collect::<Vec<_>>()
    };
    let before = undo_ids();
    let undo_bytes = catalogue.storage().storage_usage().unwrap().undo_bytes;
    let cleared = cache.clear().await.unwrap();
    assert_eq!(cleared.tracks, 0);
    assert_eq!(cleared.download_tracks, 1);
    assert!(cache.lookup("abcdefghijk", None).await.is_none());
    assert!(!cached.path.exists());
    assert_eq!(undo_ids(), before);
    assert_eq!(
        catalogue.storage().storage_usage().unwrap().undo_bytes,
        undo_bytes
    );
    assert!(catalogue.get("12345678901").unwrap().unwrap().downloaded);
}

#[test]
fn undo_existing_upsert_preserves_membership_metadata_and_history_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let original = db.remember(track("abcdefghijk"), "add").unwrap();
    let favorited = db.remember(original, "favorite").unwrap();
    let mut edited = favorited.clone();
    edited.title = "Edited ' title".into();
    db.remember(edited, "metadata").unwrap();
    db.remember(favorited, "recent").unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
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
    let db = Catalogue::new(dir.path()).unwrap();
    db.remember(track("abcdefghijk"), "favorite").unwrap();
    undo(&db);
    let restored = db.get("abcdefghijk").unwrap().unwrap();
    assert!(!restored.in_library && restored.is_favorite != Some(true));
    db.playlist_mutate("test", "create", Some("Mix".into()), None)
        .unwrap();
    db.track_batch(vec![track("abcdefghijk")], "playlist-add", Some("test"))
        .unwrap();
    let earlier = db.undo_history().unwrap()[1].id.clone();
    assert!(db.undo_change(&earlier).is_err());
    db.playlist_mutate("test", "delete", None, None).unwrap();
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
    let db = Catalogue::new(dir.path()).unwrap();
    db.remember(track("abcdefghijk"), "favorite").unwrap();
    db.playlist_mutate("test", "create", Some("Mix".into()), None)
        .unwrap();
    db.track_batch(vec![track("abcdefghijk")], "playlist-add", Some("test"))
        .unwrap();
    let audio = dir.path().join("staging/test.m4a");
    std::fs::write(&audio, b"immutable audio").unwrap();
    let asset = db
        .storage()
        .publish(
            "abcdefghijk",
            &audio,
            "m4a",
            "audio/mp4",
            true,
            db.storage().generation("abcdefghijk").unwrap().unwrap(),
            Some(b"cover"),
        )
        .unwrap();
    let source = db.storage().asset_dir("abcdefghijk");
    db.track_batch(vec![track("abcdefghijk")], "remove", None)
        .unwrap();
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
    db.track_batch(vec![track("abcdefghijk")], "delete-download", None)
        .unwrap();
    undo(&db);
    assert!(db.get("abcdefghijk").unwrap().unwrap().downloaded);
}

#[test]
fn undo_after_audio_eviction_restores_catalogue_without_claiming_offline_availability() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    db.remember(track("abcdefghijk"), "favorite").unwrap();
    let source = dir.path().join("staging/audio");
    std::fs::write(&source, b"data").unwrap();
    db.storage()
        .publish(
            "abcdefghijk",
            &source,
            "m4a",
            "audio/mp4",
            true,
            db.storage().generation("abcdefghijk").unwrap().unwrap(),
            None,
        )
        .unwrap();
    db.track_batch(vec![track("abcdefghijk")], "remove", None)
        .unwrap();
    let undo_root = dir.path().join("undo");
    assert!(undo_root.starts_with(dir.path()));
    std::fs::remove_dir_all(undo_root).unwrap();
    undo(&db);
    let restored = db.get("abcdefghijk").unwrap().unwrap();
    assert!(restored.in_library && restored.is_favorite == Some(true));
    assert!(!restored.downloaded && db.storage().asset("abcdefghijk").unwrap().is_none());
}

fn downgrade_attempts(root: &std::path::Path) -> rusqlite::Connection {
    let sql = rusqlite::Connection::open(root.join("data/local.db")).unwrap();
    sql.execute_batch(
        "DROP TABLE undo_attempts;
         CREATE TABLE undo_attempts(id TEXT PRIMARY KEY REFERENCES undo_events(id) ON DELETE CASCADE);
         PRAGMA user_version=3;",
    )
    .unwrap();
    sql
}

#[test]
fn startup_migrates_legacy_undo_schema_without_changing_catalogue_audio_or_history() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    db.remember(track("abcdefghijk"), "favorite").unwrap();
    db.playlist_mutate("mix", "create", Some("Mix".into()), None)
        .unwrap();
    db.track_batch(vec![track("abcdefghijk")], "playlist-add", Some("mix"))
        .unwrap();
    let source = dir.path().join("staging/source");
    std::fs::write(&source, b"immutable audio").unwrap();
    let asset = db
        .storage()
        .publish(
            "abcdefghijk",
            &source,
            "m4a",
            "audio/mp4",
            true,
            db.storage().generation("abcdefghijk").unwrap().unwrap(),
            Some(b"cover"),
        )
        .unwrap();
    let mut edited = db.get("abcdefghijk").unwrap().unwrap();
    edited.title = "Personal title".into();
    db.remember(edited, "metadata").unwrap();
    let before = serde_json::to_value(db.get("abcdefghijk").unwrap()).unwrap();
    let playlists = serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap();
    let history = serde_json::to_value(db.undo_history().unwrap()).unwrap();
    let asset_dir = db.storage().asset_dir("abcdefghijk");
    let manifest = std::fs::read(asset_dir.join("manifest.json")).unwrap();
    drop(db);
    drop(downgrade_attempts(dir.path()));

    for _ in 0..2 {
        let db = Catalogue::new(dir.path()).unwrap();
        assert_eq!(
            serde_json::to_value(db.get("abcdefghijk").unwrap()).unwrap(),
            before
        );
        assert_eq!(
            serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap(),
            playlists
        );
        assert_eq!(
            serde_json::to_value(db.undo_history().unwrap()).unwrap(),
            history
        );
        let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
        assert_eq!(
            sql.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            21
        );
        assert!(sql.prepare("SELECT id,moves FROM undo_attempts").is_ok());
        assert!(
            sql.prepare("PRAGMA foreign_key_check")
                .unwrap()
                .query([])
                .unwrap()
                .next()
                .unwrap()
                .is_none()
        );
        assert_eq!(
            std::fs::read(asset_dir.join(format!("{}.m4a", asset.sha256))).unwrap(),
            b"immutable audio"
        );
        assert_eq!(
            std::fs::read(asset_dir.join(asset.cover.as_ref().unwrap())).unwrap(),
            b"cover"
        );
        assert_eq!(
            std::fs::read(asset_dir.join("manifest.json")).unwrap(),
            manifest
        );
    }
    let db = Catalogue::new(dir.path()).unwrap();
    undo(&db);
    let restored = db.get("abcdefghijk").unwrap().unwrap();
    assert_eq!(restored.title, "Original");
    assert!(restored.in_library && restored.downloaded && restored.is_favorite == Some(true));
    db.playlist_mutate("mix", "rename", Some("Changed".into()), None)
        .unwrap();
    undo(&db);
    assert_eq!(
        serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap(),
        playlists
    );
}

#[test]
fn legacy_pending_undo_can_be_retried_without_losing_quarantined_or_partly_restored_audio() {
    use tauri_app_lib::media_storage::source_key;
    for already_moved in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let db = Catalogue::new(dir.path()).unwrap();
        db.remember(track("abcdefghijk"), "favorite").unwrap();
        let source = dir.path().join("staging/source");
        std::fs::write(&source, b"immutable audio").unwrap();
        let asset = db
            .storage()
            .publish(
                "abcdefghijk",
                &source,
                "m4a",
                "audio/mp4",
                true,
                db.storage().generation("abcdefghijk").unwrap().unwrap(),
                Some(b"cover"),
            )
            .unwrap();
        let active = db.storage().asset_dir("abcdefghijk");
        db.track_batch(vec![track("abcdefghijk")], "remove", None)
            .unwrap();
        let history = db.undo_history().unwrap();
        let event = history[0].id.clone();
        let quarantine = dir
            .path()
            .join("undo")
            .join(&event)
            .join(source_key("abcdefghijk"));
        let audio_name = format!("{}.m4a", asset.sha256);
        if already_moved {
            // An old build may have moved some files before its SQL transaction rolled back.
            std::fs::create_dir_all(&active).unwrap();
            std::fs::rename(quarantine.join(&audio_name), active.join(&audio_name)).unwrap();
        }
        drop(db);
        let sql = downgrade_attempts(dir.path());
        sql.execute("INSERT INTO undo_attempts(id) VALUES(?1)", [&event])
            .unwrap();
        drop(sql);

        let db = Catalogue::new(dir.path()).unwrap();
        assert_eq!(
            serde_json::to_value(db.undo_history().unwrap()).unwrap(),
            serde_json::to_value(history).unwrap()
        );
        assert!(!db.get("abcdefghijk").unwrap().unwrap().in_library);
        assert_eq!(
            std::fs::read(if already_moved {
                active.join(&audio_name)
            } else {
                quarantine.join(&audio_name)
            })
            .unwrap(),
            b"immutable audio"
        );
        undo(&db);
        let restored = db.get("abcdefghijk").unwrap().unwrap();
        assert!(restored.in_library && restored.downloaded && restored.is_favorite == Some(true));
        assert_eq!(
            std::fs::read(active.join(&audio_name)).unwrap(),
            b"immutable audio"
        );
        assert_eq!(
            std::fs::read(active.join(asset.cover.unwrap())).unwrap(),
            b"cover"
        );
        assert_eq!(db.storage().audit_catalogue(false).unwrap().corrupt, 0);
        let db = Catalogue::new(dir.path()).unwrap();
        assert!(db.get("abcdefghijk").unwrap().unwrap().downloaded);
    }
}

#[test]
fn stale_playlist_mutations_fail_without_adding_undo_events() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    for action in ["rename", "pin", "cover", "delete"] {
        let result = db.playlist_mutate("gone", action, Some("Mix".into()), None);
        assert!(matches!(result, Err(message) if message == "Playlist not found"));
    }
    assert!(db.undo_history().unwrap().is_empty());
}

#[test]
fn startup_cleanup_only_removes_generated_media_directories() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let generated = db.storage().asset_dir("abcdefghijk");
    let unrelated = dir
        .path()
        .join("downloads/youtube/other")
        .join(generated.file_name().unwrap());
    let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
    for path in [&generated, &unrelated] {
        std::fs::create_dir_all(path).unwrap();
        sql.execute(
            "INSERT INTO cleanup(path,retain_for_undo) VALUES(?1,0)",
            [path.to_str().unwrap()],
        )
        .unwrap();
    }
    drop(sql);
    drop(db);
    Catalogue::new(dir.path()).unwrap();
    assert!(!generated.exists());
    assert!(unrelated.exists());
}
