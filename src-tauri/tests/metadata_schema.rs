use serde_json::{Value, json};
use tauri_app_lib::llm_metadata::{Category, MetadataStore};
use tauri_app_lib::{catalogue::Catalogue, models::Track};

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
    let db = Catalogue::new(dir.path()).unwrap();
    db.remember(track(), "favorite").unwrap();
    db.playlist_mutate("mix", "create", Some("Mix".into()), None)
        .unwrap();
    db.track_batch(vec![track()], "playlist-add", Some("mix"))
        .unwrap();
    let audio = dir.path().join("staging/source");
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
    let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
    sql.execute_batch("PRAGMA user_version=9;").unwrap();
    let legacy = "UPDATE tracks SET json=json_set(json,'$.albumArtist','Legacy artist','$.genre','Rock','$.year',2020,'$.trackNumber',3,'$.discNumber',1)";
    sql.execute_batch(legacy).unwrap();
    // Record an inverse command containing legacy JSON, as an old release would.
    let mut edited = track();
    edited.title = "Personal title".into();
    db.remember(edited, "metadata").unwrap();
    sql.execute_batch(legacy).unwrap();
    sql.execute(
        "UPDATE tracks SET json=json_set(json,'$.metadata',json(?1))",
        [r#"{
        "source":{"title":"Original","artist":"Artist","album":"Album"},
        "manual":{"title":true,"artist":false,"album":false}
    }"#],
    )
    .unwrap();
    assert_eq!(stored(dir.path())["year"], 2020);
    let history = serde_json::to_value(db.undo_history().unwrap()).unwrap();
    let playlists = serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap();
    drop(sql);
    drop(db);

    for _ in 0..2 {
        let db = Catalogue::new(dir.path()).unwrap();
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
    let db = Catalogue::new(dir.path()).unwrap();
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    assert_eq!(stored(dir.path())["title"], "Original");
    assert_clean(&stored(dir.path()));
    let active = db.storage().asset_dir("abcdefghijk");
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
        21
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
    let db = Catalogue::new(dir.path()).unwrap();
    db.remember(track(), "favorite").unwrap();
    let files = tempfile::tempdir().unwrap();
    let path = files.path().join("backup.json");
    db.export_catalogue(&path).unwrap();
    let mut backup: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_clean(&backup["tracks"][0]["track"]);
    backup["version"] = json!(1);
    for (key, value) in json!({"albumArtist":"Legacy", "genre":"Rock", "year":"unknown", "trackNumber":3, "discNumber":1}).as_object().unwrap() {
        backup["tracks"][0]["track"][key] = value.clone();
    }
    std::fs::write(&path, serde_json::to_vec(&backup).unwrap()).unwrap();
    let destination = tempfile::tempdir().unwrap();
    let restored = Catalogue::new(destination.path()).unwrap();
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

#[test]
fn v9_upgrade_restores_extracted_tracks_and_clears_jobs_and_usage_once() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    db.remember(track(), "favorite").unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute_batch(r#"
        PRAGMA user_version=9;
        UPDATE tracks SET title='AI title',artist='AI artist',album='AI release',edited=1,
          json=json_set(json,'$.title','AI title','$.artist','AI artist','$.album','AI release',
            '$.metadata',json('{"source":{"title":"Original","artist":"Artist","album":"Album"},
              "manual":{"title":true,"artist":false,"album":false},
              "ai":{"extractionId":"obsolete","proposal":{"fields":{"title":"AI title","contextDescription":"Old AI"},"sources":[]}}}'));
        INSERT INTO metadata_jobs(youtube_id,token,created,manual,status,proposal)
          VALUES('abcdefghijk','stale',0,1,'ready','{"fields":{"title":"Old proposal"}}');
        INSERT INTO metadata_usage(youtube_id,title,model,provider,created,status,prompt_tokens,completion_tokens,cached_tokens,cost)
          VALUES('abcdefghijk','AI title','z-ai/glm-5.3-flash','relace/fp4',0,'ready',100,50,0,0.01);
    "#).unwrap();
    drop(sql);
    drop(db);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let restored = db.get("abcdefghijk").unwrap().unwrap();
    assert_eq!(restored.title, "Original");
    assert_eq!(restored.artist.as_deref(), Some("Artist"));
    assert_eq!(restored.album.as_deref(), Some("Album"));
    assert_eq!(restored.is_favorite, Some(true));
    assert!(restored.in_library);
    assert!(restored.metadata.is_none());
    for category in [Category::Confirmation, Category::Extracted] {
        assert_eq!(store.metadata_jobs(category, "", 0).unwrap().total, 0);
    }
    assert_eq!(store.metadata_usage(None, 0).unwrap().total, 0);
    assert_eq!(
        db.query(tauri_app_lib::catalogue::Query {
            search: Some("AI title".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        0
    );
    assert!(
        db.local_backups()
            .unwrap()
            .iter()
            .any(|b| b.kind == "pre-migration")
    );
    store.enqueue_metadata("abcdefghijk", true).unwrap();
    drop(store);
    drop(db);
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    assert_eq!(
        store.metadata_jobs(Category::Queue, "", 0).unwrap().total,
        1
    );
}

#[test]
fn batch_schema_upgrade_preserves_post_reset_metadata_jobs_and_usage() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    db.remember(track(), "favorite").unwrap();
    drop(db);

    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute_batch(r#"
        DROP TRIGGER metadata_complete_update;
        DROP TRIGGER metadata_member_remove;
        ALTER TABLE metadata_jobs DROP COLUMN batch_id;
        ALTER TABLE metadata_jobs DROP COLUMN batch_configuration;
        CREATE TRIGGER metadata_complete_update AFTER UPDATE OF json,title,artist ON tracks
        WHEN NEW.in_library=1 AND NOT EXISTS(SELECT 1 FROM metadata_incomplete_tracks WHERE youtube_id=NEW.youtube_id)
        BEGIN
            DELETE FROM metadata_jobs WHERE youtube_id=NEW.youtube_id AND manual=0
                AND status IN ('queued','running','failed');
        END;
        INSERT INTO metadata_jobs(youtube_id,token,created,manual,status,proposal)
          VALUES('abcdefghijk','fresh',0,1,'ready','{"fields":{"titles":[],"artists":[],"contextDescription":"New context"}}');
        INSERT INTO metadata_usage(youtube_id,title,model,provider,created,status,prompt_tokens,completion_tokens,cached_tokens,cost)
          VALUES('abcdefghijk','Original','example/chat','example',0,'completed',100,50,0,0.01);
        PRAGMA user_version=10;
    "#).unwrap();
    drop(sql);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let jobs = store.metadata_jobs(Category::Confirmation, "", 0).unwrap();
    assert_eq!(jobs.total, 1);
    assert_eq!(jobs.items[0].token.as_deref(), Some("fresh"));
    assert_eq!(store.metadata_usage(None, 0).unwrap().total, 1);
}

#[test]
fn eligibility_index_upgrade_preserves_saved_route_and_jobs() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(), "add").unwrap();
    store.enqueue_metadata("abcdefghijk", true).unwrap();
    store
        .configure_metadata(|config| {
            config.model = "example/text".into();
            config.provider = "example".into();
            config.reasoning = "high".into();
        })
        .unwrap();
    drop(store);
    drop(db);

    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute_batch(
        "DROP VIEW metadata_incomplete_tracks;
         DROP INDEX metadata_incomplete_members;
         CREATE INDEX metadata_track_members ON tracks(youtube_id) WHERE in_library=1;
         CREATE VIEW metadata_incomplete_tracks AS
         SELECT youtube_id FROM tracks WHERE in_library=1 AND trim(artist)='';
         PRAGMA user_version=11;",
    )
    .unwrap();
    drop(sql);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let config = store.metadata_configuration().unwrap();
    assert_eq!(config.model, "example/text");
    assert_eq!(config.provider, "example");
    assert_eq!(config.reasoning, "high");
    let work = store.claim_metadata().unwrap().unwrap();
    assert_eq!(work.track.youtube_id.as_deref(), Some("abcdefghijk"));
}

#[test]
fn old_auto_configuration_keeps_its_policy_and_manual_jobs_on_upgrade() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(), "add").unwrap();
    store.enqueue_metadata("abcdefghijk", true).unwrap();
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    drop(store);
    drop(db);

    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute_batch(
        "PRAGMA user_version=12;
         UPDATE settings SET value=json_remove(value,'$.overrideYoutubeMusic') WHERE key='metadata_configuration';
         INSERT INTO settings(key,value) VALUES('metadata_seed_done','1');",
    ).unwrap();
    drop(sql);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let config = store.metadata_configuration().unwrap();
    assert!(config.auto_extract);
    assert!(!config.override_youtube_music);
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    assert_eq!(
        store
            .claim_metadata()
            .unwrap()
            .unwrap()
            .track
            .youtube_id
            .as_deref(),
        Some("abcdefghijk")
    );
}
