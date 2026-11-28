use tauri_app_lib::catalogue::{Catalogue, Query, backups as catalogue_backups};

#[test]
fn opening_a_newer_profile_leaves_its_database_and_journal_mode_untouched() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("data");
    std::fs::create_dir(&directory).unwrap();
    let path = directory.join("local.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE future(value TEXT); INSERT INTO future VALUES('saved'); PRAGMA user_version=999;").unwrap();
    drop(db);
    let original = std::fs::read(&path).unwrap();

    let error = Catalogue::new(root.path()).err().unwrap();
    assert!(error.contains("newer version"));
    assert!(std::fs::read(path).unwrap() == original, "profile changed");
    assert_eq!(std::fs::read_dir(directory).unwrap().count(), 1);
}

#[test]
fn daily_snapshots_are_bounded_and_skip_until_next_day() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    assert!(db.automatic_backup("daily", false).unwrap());
    assert!(!db.automatic_backup("daily", false).unwrap());
    for _ in 0..9 {
        db.automatic_backup("daily", true).unwrap();
    }
    let backups = db.local_backups().unwrap();
    assert_eq!(backups.len(), 7);
    for backup in backups {
        let document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(backup.path).unwrap()).unwrap();
        assert_eq!(document["format"], "resonance-catalogue");
    }
    assert!(db.automatic_backup("../escape", true).is_err());
    for _ in 0..5 {
        db.automatic_backup("before-update", true).unwrap();
    }
    assert_eq!(
        db.local_backups()
            .unwrap()
            .iter()
            .filter(|b| b.kind == "before-update")
            .count(),
        3
    );
}

#[test]
fn scheduling_and_retention_only_consider_managed_backup_names() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let dir = root.path().join("data/backups");
    std::fs::create_dir_all(&dir).unwrap();
    let foreign = [
        "daily-my-copy.json",
        "daily-123-93467974-63e3-4b64-a407-b30d22854d58.sqlite",
        "pre-migration-123-my-copy.sqlite",
    ];
    for name in foreign {
        std::fs::write(dir.join(name), b"keep").unwrap();
    }
    assert!(db.automatic_backup("daily", false).unwrap());
    for _ in 0..7 {
        db.automatic_backup("daily", true).unwrap();
    }
    assert_eq!(db.local_backups().unwrap().len(), 7);
    for name in foreign {
        assert_eq!(std::fs::read(dir.join(name)).unwrap(), b"keep");
    }
}

#[test]
fn clock_rollback_preserves_the_new_daily_backup_even_at_the_retention_limit() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    for _ in 0..7 {
        db.automatic_backup("daily", true).unwrap();
    }
    let old = db.local_backups().unwrap();
    let future = std::time::SystemTime::now() + std::time::Duration::from_secs(86_400);
    for backup in &old {
        std::fs::File::options()
            .write(true)
            .open(&backup.path)
            .unwrap()
            .set_modified(future)
            .unwrap();
    }
    assert!(db.automatic_backup("daily", false).unwrap());
    let retained = db.local_backups().unwrap();
    assert_eq!(retained.len(), 7);
    assert!(
        retained
            .iter()
            .any(|b| old.iter().all(|o| o.name != b.name))
    );
    assert!(!db.automatic_backup("daily", false).unwrap());
}

#[test]
fn pre_migration_snapshot_includes_committed_wal_and_leaves_original_untouched() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("data")).unwrap();
    let original = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    original.execute_batch("PRAGMA journal_mode=WAL; PRAGMA user_version=2; CREATE TABLE old_schema(value TEXT); INSERT INTO old_schema VALUES('committed WAL');").unwrap();
    for _ in 0..5 {
        catalogue_backups::before_migration(root.path(), 5).unwrap();
    }
    let dir = root.path().join("data/backups");
    let snapshots: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "sqlite"))
        .collect();
    assert_eq!(snapshots.len(), 3);
    for path in snapshots {
        let saved = rusqlite::Connection::open(path).unwrap();
        assert_eq!(
            saved
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            saved
                .query_row("SELECT value FROM old_schema", [], |r| r
                    .get::<_, String>(0))
                .unwrap(),
            "committed WAL"
        );
    }
    assert_eq!(
        original
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    original.execute_batch("PRAGMA user_version=5").unwrap();
    catalogue_backups::before_migration(root.path(), 5).unwrap();
}

#[test]
fn preview_counts_only_collection_members_as_updates() {
    let root = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let mut rows = Vec::new();
    for (id, action) in [
        ("abcdefghijk", Some("add")),
        ("12345678901", Some("recent")),
        ("ABCDEFGHIJK", None),
    ] {
        let track = serde_json::json!({"id":format!("youtube:{id}"),"source":"youtube","youtubeId":id,"title":"Track","duration":30});
        if let Some(action) = action {
            db.remember(serde_json::from_value(track.clone()).unwrap(), action)
                .unwrap();
        }
        rows.push(serde_json::json!({"track":track,"favorite":false,"edited":false,"added":1}));
    }
    let path = files.path().join("backup.json");
    std::fs::write(&path, serde_json::json!({"format":"resonance-catalogue","version":2,"tracks":rows,"playlists":[]}).to_string()).unwrap();
    let preview = db.preview_catalogue(&path).unwrap();
    assert_eq!((preview.added, preview.updated), (2, 1));
}

#[test]
fn restore_preview_is_read_only_and_digest_pins_the_confirmed_contents() {
    let root = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let path = files.path().join("backup.json");
    let document = serde_json::json!({"format":"resonance-catalogue","version":1,
        "tracks":[{"track":{"id":"youtube:abcdefghijk","youtubeId":"abcdefghijk","source":"youtube","title":"Title","duration":30},"favorite":true,"edited":true,"added":1}],
        "playlists":[{"id":"mix","name":"Mix","pinned":false,"cover":null,"tracks":["abcdefghijk"]}]});
    std::fs::write(&path, document.to_string()).unwrap();
    let preview = db.preview_catalogue(&path).unwrap();
    assert_eq!(
        (
            preview.tracks,
            preview.playlists,
            preview.favorites,
            preview.metadata_edits,
            preview.added,
            preview.updated
        ),
        (1, 1, 1, 1, 1, 0)
    );
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    std::fs::write(&path, format!("{} ", document)).unwrap();
    assert!(
        db.import_catalogue_confirmed(&path, Some(&preview.digest))
            .err()
            .unwrap()
            .contains("The backup file changed")
    );
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    let preview = db.preview_catalogue(&path).unwrap();
    db.import_catalogue_confirmed(&path, Some(&preview.digest))
        .unwrap();
    assert_eq!(db.preview_catalogue(&path).unwrap().updated, 1);
    assert_eq!(db.local_backups().unwrap().len(), 1);
    for _ in 0..4 {
        db.import_catalogue_confirmed(&path, Some(&preview.digest))
            .unwrap();
    }
    assert_eq!(db.local_backups().unwrap().len(), 3);
}
