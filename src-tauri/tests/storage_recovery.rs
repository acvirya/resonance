#![cfg(feature = "test-tools")]
use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tauri_app_lib::{
    catalogue::{Catalogue, Query},
    models::Track,
};
fn track() -> Track {
    serde_json::from_value(serde_json::json!({"id":"youtube:abcdefghijk","youtubeId":"abcdefghijk","source":"youtube","title":"Original","duration":60})).unwrap()
}
fn seed(root: &Path) -> Catalogue {
    let db = Catalogue::new(root).unwrap();
    db.remember(track(), "favorite").unwrap();
    std::fs::write(root.join("staging/source"), b"complete audio bytes").unwrap();
    db
}
fn command(root: &Path, op: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_resonance-recovery-fixture"));
    cmd.arg(op)
        .arg(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}
fn kill_at(mut cmd: Command, root: &Path, checkpoint: &str) {
    let signal = root.join(format!("checkpoint-{checkpoint}"));
    let mut child = cmd
        .env("RESONANCE_TEST_CRASH_AT", checkpoint)
        .env("RESONANCE_TEST_SIGNAL", &signal)
        .spawn()
        .unwrap();
    let started = Instant::now();
    while !signal.exists() && started.elapsed() < Duration::from_secs(20) {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("fixture exited before {checkpoint}: {status:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let reached = signal.exists();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(reached, "fixture did not reach {checkpoint}");
}
#[test]
fn killed_publication_never_claims_incomplete_audio_and_valid_manifest_can_be_recovered() {
    for checkpoint in ["publish-audio", "publish-manifest"] {
        let root = tempfile::tempdir().unwrap();
        let db = seed(root.path());
        drop(db);
        kill_at(command(root.path(), "publish"), root.path(), checkpoint);
        let db = Catalogue::new(root.path()).unwrap();
        assert!(db.storage().asset("abcdefghijk").unwrap().is_none());
        assert!(db.get("abcdefghijk").unwrap().unwrap().in_library);
        let report = db.storage().audit_catalogue(true).unwrap();
        assert_eq!(
            report.recovered,
            if checkpoint == "publish-manifest" {
                1
            } else {
                0
            }
        );
        db.storage()
            .publish(
                "abcdefghijk",
                &root.path().join("staging/source"),
                "m4a",
                "audio/mp4",
                true,
                db.storage().generation("abcdefghijk").unwrap().unwrap(),
                None,
            )
            .unwrap();
        assert!(db.get("abcdefghijk").unwrap().unwrap().downloaded);
        assert_eq!(db.storage().audit_catalogue(false).unwrap().corrupt, 0);
    }
}
#[test]
fn killed_import_rolls_back_tracks_and_inverse_journal_as_one_unit() {
    let incoming = tempfile::tempdir().unwrap();
    let source = seed(incoming.path());
    let files = tempfile::tempdir().unwrap();
    let backup = files.path().join("backup.json");
    source.export_catalogue(&backup).unwrap();
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    drop(db);
    let mut cmd = command(root.path(), "import");
    cmd.arg(&backup);
    kill_at(cmd, root.path(), "import-written");
    let db = Catalogue::new(root.path()).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    assert!(db.undo_history().unwrap().is_empty());
    db.import_catalogue(&backup).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 1);
}
#[test]
fn killed_undo_recovers_its_durable_file_plan_and_can_be_repeated() {
    for checkpoint in ["undo-files", "undo-committed"] {
        let root = tempfile::tempdir().unwrap();
        let db = seed(root.path());
        db.storage()
            .publish(
                "abcdefghijk",
                &root.path().join("staging/source"),
                "m4a",
                "audio/mp4",
                true,
                db.storage().generation("abcdefghijk").unwrap().unwrap(),
                Some(b"artwork"),
            )
            .unwrap();
        db.track_batch(vec![track()], "remove", None).unwrap();
        drop(db);
        kill_at(command(root.path(), "undo"), root.path(), checkpoint);
        let db = Catalogue::new(root.path()).unwrap();
        if checkpoint == "undo-files" {
            assert!(!db.get("abcdefghijk").unwrap().unwrap().in_library);
            db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
        }
        let restored = db.get("abcdefghijk").unwrap().unwrap();
        assert!(restored.in_library && restored.downloaded && restored.is_favorite == Some(true));
        let report = db.storage().audit_catalogue(false).unwrap();
        assert_eq!(
            (
                report.missing,
                report.corrupt,
                report.manifests,
                report.covers
            ),
            (0, 0, 0, 0)
        );
    }
}
#[test]
fn disk_full_and_low_headroom_do_not_publish_assets_or_remove_collections() {
    for (name, value) in [
        ("RESONANCE_TEST_AVAILABLE_BYTES", "0"),
        ("RESONANCE_TEST_DISK_FULL_AT", "publish-write"),
        ("RESONANCE_TEST_DISK_FULL_AT", "publish-index"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let db = seed(root.path());
        let changes = db.undo_history().unwrap().len();
        drop(db);
        let output = command(root.path(), "publish")
            .env(name, value)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let db = Catalogue::new(root.path()).unwrap();
        assert!(db.storage().asset("abcdefghijk").unwrap().is_none());
        assert!(db.get("abcdefghijk").unwrap().unwrap().in_library);
        assert_eq!(db.undo_history().unwrap().len(), changes);
        let storage = db.storage();
        storage
            .publish(
                "abcdefghijk",
                &root.path().join("staging/source"),
                "m4a",
                "audio/mp4",
                true,
                storage.generation("abcdefghijk").unwrap().unwrap(),
                None,
            )
            .unwrap();
        assert!(db.get("abcdefghijk").unwrap().unwrap().downloaded);
        let audit = storage.audit_catalogue(false).unwrap();
        assert_eq!((audit.missing, audit.corrupt, audit.manifests), (0, 0, 0));
    }
}
#[test]
fn sqlite_full_and_filesystem_full_imports_preserve_previous_catalogue_and_undo() {
    let incoming = tempfile::tempdir().unwrap();
    let source = seed(incoming.path());
    let files = tempfile::tempdir().unwrap();
    let backup = files.path().join("large.json");
    source.export_catalogue(&backup).unwrap();
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&backup).unwrap()).unwrap();
    value["tracks"][0]["track"]["title"] = serde_json::Value::String("T".repeat(90000));
    std::fs::write(&backup, serde_json::to_vec(&value).unwrap()).unwrap();
    for (name, val) in [
        ("RESONANCE_TEST_SQLITE_FULL", "1"),
        ("RESONANCE_TEST_DISK_FULL_AT", "import-write"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let db = seed(root.path());
        let changes = db.undo_history().unwrap().len();
        drop(db);
        let output = command(root.path(), "import")
            .arg(&backup)
            .env(name, val)
            .output()
            .unwrap();
        assert!(!output.status.success(), "expected full disk rejection");
        let db = Catalogue::new(root.path()).unwrap();
        assert_eq!(db.get("abcdefghijk").unwrap().unwrap().title, "Original");
        assert_eq!(db.undo_history().unwrap().len(), changes);
    }
}
#[test]
fn usage_accounts_for_audio_quarantine_staging_and_database_after_deletion() {
    let root = tempfile::tempdir().unwrap();
    let db = seed(root.path());
    db.storage()
        .publish(
            "abcdefghijk",
            &root.path().join("staging/source"),
            "m4a",
            "audio/mp4",
            true,
            db.storage().generation("abcdefghijk").unwrap().unwrap(),
            Some(b"artwork"),
        )
        .unwrap();
    let before = db.storage().storage_usage().unwrap();
    assert!(before.asset_bytes > 0 && before.database_bytes > 0 && before.staging_bytes > 0);
    assert!(before.consistent);
    assert_eq!(before.download_tracks, 1);
    assert!(before.download_bytes > 0 && before.download_bytes < before.asset_bytes);
    assert_eq!(before.cache_bytes, 0);
    db.track_batch(vec![track()], "delete-download", None)
        .unwrap();
    let after = db.storage().storage_usage().unwrap();
    assert_eq!(after.asset_bytes, 0);
    assert_eq!(after.download_bytes, 0);
    assert_eq!(after.download_tracks, 0);
    assert_eq!(after.undo_bytes, before.asset_bytes);
    assert!(after.free_bytes.is_some() && after.disk_bytes.is_some());
}

#[test]
fn failed_undo_manifest_write_returns_media_to_quarantine_before_retry() {
    let root = tempfile::tempdir().unwrap();
    let db = seed(root.path());
    db.storage()
        .publish(
            "abcdefghijk",
            &root.path().join("staging/source"),
            "m4a",
            "audio/mp4",
            true,
            db.storage().generation("abcdefghijk").unwrap().unwrap(),
            Some(b"artwork"),
        )
        .unwrap();
    db.track_batch(vec![track()], "remove", None).unwrap();
    drop(db);
    let output = command(root.path(), "undo")
        .env("RESONANCE_TEST_DISK_FULL_AT", "undo-manifest")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let db = Catalogue::new(root.path()).unwrap();
    assert!(!db.get("abcdefghijk").unwrap().unwrap().in_library);
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    assert!(db.get("abcdefghijk").unwrap().unwrap().downloaded);
}
