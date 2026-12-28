use tauri_app_lib::{
    catalogue::{Catalogue, Query},
    models::Track,
};
fn track(id: &str, title: &str) -> Track {
    serde_json::from_value(serde_json::json!({"id":"old","source":"youtube","youtubeId":id,"title":title,"rawTitle":"Raw source","musicMetadata":true,"artist":"Artist","duration":120,"coverUrl":"https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg"})).unwrap()
}
fn add(db: &Catalogue, id: &str) {
    db.remember(track(id, id), "add").unwrap();
}
fn asset(db: &Catalogue, id: &str) {
    add(db, id);
    let path = db.root().join("staging/source");
    std::fs::write(&path, b"immutable bytes").unwrap();
    db.storage()
        .publish(
            id,
            &path,
            "m4a",
            "audio/mp4",
            true,
            db.storage().generation(id).unwrap().unwrap(),
            Some(b"cover"),
        )
        .unwrap();
    std::fs::remove_file(path).unwrap();
}
#[test]
fn portable_backup_round_trips_edits_favorites_order_pin_cover_but_never_audio() {
    let root = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    asset(&db, "abcdefghijk");
    add(&db, "12345678901");
    let t = db.get("abcdefghijk").unwrap().unwrap();
    db.remember(t.clone(), "favorite").unwrap();
    let mut edited = t;
    edited.title = "My title".into();
    db.remember(edited, "metadata").unwrap();
    db.playlist_mutate("mix", "create", Some("Daily".into()), None)
        .unwrap();
    for id in ["12345678901", "abcdefghijk"] {
        db.track_batch(vec![track(id, id)], "playlist-add", Some("mix"))
            .unwrap();
    }
    db.playlist_mutate("mix", "pin", None, None).unwrap();
    db.playlist_mutate(
        "mix",
        "cover",
        None,
        Some(serde_json::json!({"icon":"heart","color":"#831843"})),
    )
    .unwrap();
    let path = files.path().join("backup.json");
    let result = db.export_catalogue(&path).unwrap();
    assert_eq!((result.tracks, result.playlists), (2, 1));
    let contents = std::fs::read_to_string(&path).unwrap();
    assert!(
        !contents.contains("immutable bytes")
            && !contents.contains("downloads/youtube")
            && !contents.contains("uploader")
    );
    let restored_root = tempfile::tempdir().unwrap();
    let restored = Catalogue::new(restored_root.path()).unwrap();
    restored.import_catalogue(&path).unwrap();
    let t = restored.get("abcdefghijk").unwrap().unwrap();
    assert!(t.in_library && t.is_favorite == Some(true) && !t.downloaded);
    assert_eq!(t.title, "My title");
    assert_eq!(t.raw_title.as_deref(), Some("Raw source"));
    let list = restored
        .query(Query {
            playlist_id: Some("mix".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(list.tracks[0].youtube_id.as_deref(), Some("12345678901"));
    let playlists = serde_json::to_value(restored.playlist_catalogue().unwrap()).unwrap();
    assert_eq!(playlists[0]["pinned"], true);
    assert_eq!(playlists[0]["cover"]["icon"], "heart");
    let mut fresh = restored.get("abcdefghijk").unwrap().unwrap();
    fresh.title = "Network overwrite".into();
    assert_eq!(
        restored.remember(fresh, "remember").unwrap().title,
        "My title"
    );
}
#[test]
fn import_merges_without_removing_other_collections_or_audio_and_is_one_undo() {
    let incoming = tempfile::tempdir().unwrap();
    let db = Catalogue::new(incoming.path()).unwrap();
    add(&db, "abcdefghijk");
    let files = tempfile::tempdir().unwrap();
    let path = files.path().join("backup.json");
    db.export_catalogue(&path).unwrap();
    let dest = tempfile::tempdir().unwrap();
    let target = Catalogue::new(dest.path()).unwrap();
    asset(&target, "abcdefghijk");
    add(&target, "ABCDEFGHIJK");
    let mut original = target.get("abcdefghijk").unwrap().unwrap();
    original.title = "Before import".into();
    target.remember(original, "metadata").unwrap();
    target.import_catalogue(&path).unwrap();
    assert_eq!(target.query(Query::default()).unwrap().total, 2);
    assert!(target.get("abcdefghijk").unwrap().unwrap().downloaded);
    let history = target.undo_history().unwrap();
    assert_eq!(history[0].label, "Import catalogue");
    target.undo_change(&history[0].id).unwrap();
    let t = target.get("abcdefghijk").unwrap().unwrap();
    assert_eq!(t.title, "Before import");
    assert!(t.downloaded);
}
#[test]
fn malformed_version_duplicate_ids_references_and_external_paths_are_rejected_atomically() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let files = tempfile::tempdir().unwrap();
    let path = files.path().join("bad.json");
    let valid = serde_json::json!({"format":"resonance-catalogue","version":1,"tracks":[{"track":track("abcdefghijk","Original"),"favorite":true,"edited":true,"added":1}],"playlists":[]});
    let mut versions = Vec::new();
    let mut v = valid.clone();
    v["version"] = 99.into();
    versions.push(v);
    let mut v = valid.clone();
    v["tracks"][0]["track"]["youtubeId"] = "../escape".into();
    versions.push(v);
    let mut v = valid.clone();
    v["tracks"][0]["track"]["filePath"] = "D:/outside/audio.mp3".into();
    versions.push(v);
    let mut v = valid.clone();
    v["tracks"] = serde_json::json!([valid["tracks"][0], valid["tracks"][0]]);
    versions.push(v);
    let mut v = valid.clone();
    v["playlists"] = serde_json::json!([{"id":"mix","name":"Mix","pinned":false,"cover":null,"tracks":["12345678901"]}]);
    versions.push(v);
    for value in versions {
        std::fs::write(&path, value.to_string()).unwrap();
        assert!(db.import_catalogue(&path).is_err());
        assert_eq!(db.query(Query::default()).unwrap().total, 0);
        assert!(db.undo_history().unwrap().is_empty());
    }
}
#[test]
fn repair_rebuilds_manifest_and_cover_state_then_preserves_catalogue_when_audio_is_missing() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    asset(&db, "abcdefghijk");
    db.remember(track("abcdefghijk", "Original"), "favorite")
        .unwrap();
    let directory = db.storage().asset_dir("abcdefghijk");
    let a = db.storage().asset("abcdefghijk").unwrap().unwrap();
    std::fs::remove_file(directory.join("manifest.json")).unwrap();
    std::fs::remove_file(directory.join(a.cover.as_ref().unwrap())).unwrap();
    let report = db.storage().audit_catalogue(false).unwrap();
    assert_eq!((report.manifests, report.covers), (1, 1));
    assert!(!directory.join("manifest.json").exists());
    db.storage().audit_catalogue(true).unwrap();
    assert!(directory.join("manifest.json").exists());
    assert!(
        db.storage()
            .asset("abcdefghijk")
            .unwrap()
            .unwrap()
            .cover
            .is_none()
    );
    std::fs::remove_file(directory.join(format!("{}.{}", a.sha256, a.extension))).unwrap();
    assert_eq!(db.storage().audit_catalogue(true).unwrap().missing, 1);
    let t = db.get("abcdefghijk").unwrap().unwrap();
    assert!(t.in_library && t.is_favorite == Some(true) && !t.downloaded);
    assert_eq!(
        db.query(Query {
            offline_only: Some(true),
            ..Default::default()
        })
        .unwrap()
        .total,
        0
    );
}
#[test]
fn repair_detects_same_size_corruption_and_recovers_only_valid_owned_manifests() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    asset(&db, "abcdefghijk");
    asset(&db, "12345678901");
    let a = db.storage().asset("abcdefghijk").unwrap().unwrap();
    let path = db
        .storage()
        .asset_dir("abcdefghijk")
        .join(format!("{}.{}", a.sha256, a.extension));
    std::fs::write(path, b"corrupted bytes").unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute("DELETE FROM assets WHERE youtube_id='12345678901'", [])
        .unwrap();
    let report = db.storage().audit_catalogue(false).unwrap();
    assert_eq!((report.corrupt, report.recovered), (1, 1));
    db.storage().audit_catalogue(true).unwrap();
    assert!(!db.get("abcdefghijk").unwrap().unwrap().downloaded);
    assert!(db.get("12345678901").unwrap().unwrap().downloaded);
    assert_eq!(db.query(Query::default()).unwrap().total, 2);
}
#[test]
fn repair_rejects_manifest_path_traversal_and_does_not_touch_external_files() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    asset(&db, "abcdefghijk");
    let outside = tempfile::tempdir().unwrap();
    let external = outside.path().join("secret");
    std::fs::write(&external, b"protected").unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    let mut a = serde_json::to_value(db.storage().asset("abcdefghijk").unwrap().unwrap()).unwrap();
    a["extension"] = "../../secret".into();
    a["cover"] = "../../secret".into();
    sql.execute("UPDATE assets SET json=?1", [a.to_string()])
        .unwrap();
    std::fs::write(
        db.storage().asset_dir("abcdefghijk").join("manifest.json"),
        a.to_string(),
    )
    .unwrap();
    db.storage().audit_catalogue(true).unwrap();
    assert!(db.storage().asset("abcdefghijk").unwrap().is_none());
    assert_eq!(std::fs::read(external).unwrap(), b"protected");
    assert!(db.get("abcdefghijk").unwrap().unwrap().in_library);
}

#[test]
fn audit_can_cancel_during_hashing_without_blocking_writers_or_publishing_repairs() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    asset(&db, "abcdefghijk");
    std::fs::remove_file(db.storage().asset_dir("abcdefghijk").join("manifest.json")).unwrap();
    let cancel = AtomicBool::new(false);
    let report = db
        .storage()
        .audit_catalogue_controlled(true, &cancel, |p| {
            if p.bytes > 0 {
                // A writer must complete even inside the hash progress callback.
                db.remember(track("12345678901", "Concurrent writer"), "add")
                    .unwrap();
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .unwrap();
    assert!(report.cancelled);
    assert!(db.get("12345678901").unwrap().unwrap().in_library);
    assert!(
        !db.storage()
            .asset_dir("abcdefghijk")
            .join("manifest.json")
            .exists()
    );
    assert!(db.storage().audit_catalogue(true).unwrap().repaired);
}
#[test]
fn audit_revalidates_generation_before_repair_and_never_resurrects_removed_download() {
    use std::sync::atomic::AtomicBool;
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    asset(&db, "abcdefghijk");
    std::fs::remove_file(db.storage().asset_dir("abcdefghijk").join("manifest.json")).unwrap();
    let mut changed = false;
    let report = db
        .storage()
        .audit_catalogue_controlled(true, &AtomicBool::new(false), |p| {
            if p.phase == "validating" && !changed {
                changed = true;
                db.track_batch(vec![track("abcdefghijk", "Song")], "delete-download", None)
                    .unwrap();
            }
        })
        .unwrap();
    assert!(changed && report.skipped > 0);
    assert!(db.storage().asset("abcdefghijk").unwrap().is_none());
    assert!(db.get("abcdefghijk").unwrap().unwrap().in_library);
}
#[test]
fn audit_revalidates_file_stamps_before_writing_manifest() {
    use std::sync::atomic::AtomicBool;
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    asset(&db, "abcdefghijk");
    let a = db.storage().asset("abcdefghijk").unwrap().unwrap();
    let dir = db.storage().asset_dir("abcdefghijk");
    std::fs::remove_file(dir.join("manifest.json")).unwrap();
    let mut changed = false;
    let report = db
        .storage()
        .audit_catalogue_controlled(true, &AtomicBool::new(false), |p| {
            if p.phase == "validating" && !changed {
                changed = true;
                std::fs::write(
                    dir.join(format!("{}.{}", a.sha256, a.extension)),
                    b"changed after hashing",
                )
                .unwrap();
            }
        })
        .unwrap();
    assert!(changed && report.skipped > 0);
    assert!(!dir.join("manifest.json").exists());
    assert!(db.storage().audit_catalogue(false).unwrap().corrupt > 0);
}

#[test]
fn fresh_encoding_replaces_corrupt_audio_without_losing_pin_or_artwork() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let id = "abcdefghijk";
    asset(&db, id);
    let saved = db.storage().asset(id).unwrap().unwrap();
    let directory = db.storage().asset_dir(id);
    std::fs::write(
        directory.join(format!("{}.m4a", saved.sha256)),
        b"corrupted bytes",
    )
    .unwrap();
    let source = root.path().join("staging/redownload");
    std::fs::write(&source, b"different encoding").unwrap();
    let fresh = db
        .storage()
        .publish(
            id,
            &source,
            "opus",
            "audio/ogg",
            false,
            db.storage().generation(id).unwrap().unwrap(),
            None,
        )
        .unwrap();
    assert_ne!(fresh.sha256, saved.sha256);
    assert!(fresh.pinned);
    assert_eq!(fresh.cover, saved.cover);
    assert_eq!(db.storage().audit_catalogue(false).unwrap().corrupt, 0);
}

#[test]
fn repair_allows_redownload_to_replace_same_size_corruption_under_the_original_hash() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    asset(&db, "abcdefghijk");
    let original = db.storage().asset("abcdefghijk").unwrap().unwrap();
    let path = db
        .storage()
        .asset_dir("abcdefghijk")
        .join(format!("{}.{}", original.sha256, original.extension));
    std::fs::write(&path, b"corrupted bytes").unwrap();
    assert_eq!(db.storage().audit_catalogue(true).unwrap().corrupt, 1);
    let source = root.path().join("staging/redownload");
    std::fs::write(&source, b"immutable bytes").unwrap();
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
    assert_eq!(std::fs::read(&path).unwrap(), b"immutable bytes");
    let report = db.storage().audit_catalogue(false).unwrap();
    assert_eq!((report.corrupt, report.manifests), (0, 0));
}
