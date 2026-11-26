#![cfg(desktop)]

use base64::{Engine, engine::general_purpose::STANDARD};
use tauri_plugin_updater::UpdaterExt;
// Public throwaway vector from tauri-plugin-updater's MIT/Apache-2.0 offline tests.
const KEY: &str = "untrusted comment: minisign public key: A49EF4746FA6E6D7\nRWTX5qZvdPSepDGWg2bz8n6ArQnBMwgQK1geVosorcbLzcunD+KJ+cYe";
const SIGNATURE: &str = "untrusted comment: signature from tauri secret key\nRUTX5qZvdPSepPF2zsjvP/L/TQtBLRnWRvaq+4omK1UEugtQp/USrGiI1v762sDy3id3aor7bRC9ETyeot6lMHHrWoZ5hjUM1Qc=\ntrusted comment: timestamp:1791649051\tfile:payload\tversion:2.0.0\nDDq2CLOEl5cQmC2eJRHlnZPVViOZsu1CjpPKQoei4A/XBfkDqGO0B+QMrcrHgEQ5qV3mne75tdFWhJpqUXh9AA==";
fn test_updater(rollback: bool) -> tauri_plugin_updater::Updater {
    let mut context = tauri::test::mock_context(tauri::test::noop_assets());
    context.config_mut().plugins.0.insert(
        "updater".into(),
        serde_json::json!({
            "pubkey":STANDARD.encode(KEY), "requireSignedVersion":true
        }),
    );
    let app = tauri::test::mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .unwrap();
    let mut builder = app
        .updater_builder()
        .target("test-target")
        .executable_path("unused-test-app")
        .configure_client(|_| panic!("offline verification must not request the network"))
        .endpoints(vec!["https://example.invalid/update".parse().unwrap()])
        .unwrap();
    if rollback {
        builder = builder.version_comparator(|current, release| release.version < current);
    }
    builder.build().unwrap()
}
fn manifest(version: &str) -> serde_json::Value {
    serde_json::json!({"version":version,"url":"https://example.invalid/app.exe","signature":STANDARD.encode(SIGNATURE)})
}
#[test]
fn updater_verifies_payload_and_signed_version_before_install() {
    let updater = test_updater(false);
    let update = updater.restore_update(manifest("2.0.0")).unwrap().unwrap();
    update.verify(b"test").unwrap();
    assert!(update.verify(b"tampered").is_err());
    assert!(update.install(b"tampered").is_err());
    let relabelled = updater.restore_update(manifest("9.9.9")).unwrap().unwrap();
    assert!(relabelled.verify(b"test").is_err());
    let mut unsigned = manifest("2.0.0");
    unsigned["signature"] = serde_json::json!("");
    assert!(
        updater
            .restore_update(unsigned)
            .unwrap()
            .unwrap()
            .verify(b"test")
            .is_err()
    );
}
#[test]
fn rollback_requires_explicit_comparator_and_only_accepts_older_releases() {
    assert!(
        test_updater(false)
            .restore_update(manifest("0.0.1"))
            .unwrap()
            .is_none()
    );
    assert!(
        test_updater(true)
            .restore_update(manifest("0.0.1"))
            .unwrap()
            .is_some()
    );
    assert!(
        test_updater(true)
            .restore_update(manifest("2.0.0"))
            .unwrap()
            .is_none()
    );
}
