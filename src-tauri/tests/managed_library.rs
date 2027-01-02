use sha2::{Digest, Sha256};
use tauri_app_lib::{
    catalogue::{AutomaticDownloadScope, Catalogue, ImportTrack, Query},
    media_storage::cache::CacheOptions,
    media_storage::{Publication, source_key},
    models::Track,
};
fn track(id: &str, title: &str) -> Track {
    serde_json::from_value(serde_json::json!({"id":"legacy","source":"youtube","youtubeId":id,"title":title,"duration":120})).unwrap()
}

#[test]
fn retrying_legacy_track_batches_preserves_user_changes_and_imports_unprocessed_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let unfavorited = track("00000000001", "Unfavorited");
    let removed = track("00000000002", "Removed");
    let pending = track("00000000003", "Pending");
    let tombstone = track("00000000004", "Removed before upgrade");
    let entry = |track: &Track| ImportTrack {
        track: track.clone(),
        library: true,
        favorite: true,
        recent: None,
    };
    db.import_legacy_tracks(vec![entry(&unfavorited), entry(&removed)])
        .unwrap();
    db.remember(unfavorited.clone(), "favorite").unwrap();
    db.remember(tombstone.clone(), "add").unwrap();
    db.track_batch(vec![removed.clone(), tombstone.clone()], "remove", None)
        .unwrap();

    db.import_legacy_tracks(vec![
        entry(&tombstone),
        entry(&pending),
        entry(&removed),
        entry(&unfavorited),
    ])
    .unwrap();

    let load = |track: &Track| {
        db.get(track.youtube_id.as_deref().unwrap())
            .unwrap()
            .unwrap()
    };
    assert!(load(&unfavorited).in_library);
    assert_eq!(load(&unfavorited).is_favorite, Some(false));
    assert!(!load(&removed).in_library);
    assert!(!load(&tombstone).in_library);
    assert_eq!(load(&pending).is_favorite, Some(true));
}

#[tokio::test]
async fn automatic_download_pins_cached_audio_after_adding_to_collections() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let id = "abcdefghijk";
    let song = track(id, "Cached track");
    db.remember(song.clone(), "remember").unwrap();
    let source = dir.path().join("staging/source");
    std::fs::write(&source, b"audio").unwrap();
    let storage = db.storage();
    let cached = storage
        .publish(
            id,
            &source,
            "m4a",
            "audio/mp4",
            false,
            storage.generation(id).unwrap().unwrap(),
            None,
        )
        .unwrap();

    assert!(db.remember(song, "add").unwrap().in_library);
    let scope = AutomaticDownloadScope::Collections;
    let candidates = db.automatic_download_candidates(scope, None).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].youtube_id.as_deref(), Some(id));
    let path = storage.asset_dir(id).join(format!("{}.m4a", cached.sha256));
    let downloaded = storage
        .publish_with(
            id,
            &path,
            "m4a",
            "audio/mp4",
            true,
            db.prepare_automatic_download(id, scope).unwrap(),
            None,
            &Publication::Automatic,
        )
        .unwrap();
    assert_eq!(downloaded.sha256, cached.sha256);
    assert!(db.get(id).unwrap().unwrap().downloaded);
    assert!(
        db.automatic_download_candidates(scope, None)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn automatic_download_pages_skip_pinned_audio_and_require_current_membership() {
    use AutomaticDownloadScope::{Collections, Favorites};
    let dir = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(dir.path()).unwrap();
    let cache = catalogue.audio_cache();
    let db = &catalogue;
    for i in 0..102 {
        let id = format!("{i:011}");
        db.remember(track(&id, "Same title"), "add").unwrap();
    }
    let favorite = "00000000101";
    db.remember(track(favorite, "Same title"), "favorite")
        .unwrap();
    db.remember(track("abcdefghijk", "Recent only"), "recent")
        .unwrap();
    let id = "00000000000";
    let mut writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
    writer.write(b"data").await.unwrap();
    writer.finish().await.unwrap();
    let cached = cache.lookup(id, None).await.unwrap();
    let prior: Vec<_> = db
        .undo_history()
        .unwrap()
        .into_iter()
        .map(|change| change.id)
        .collect();
    db.storage()
        .publish_with(
            id,
            &cached.path,
            "m4a",
            "audio/mp4",
            true,
            db.prepare_automatic_download(id, Collections).unwrap(),
            None,
            &Publication::Automatic,
        )
        .unwrap();
    assert_eq!(
        db.undo_history()
            .unwrap()
            .into_iter()
            .map(|change| change.id)
            .collect::<Vec<_>>(),
        prior
    );
    let page = db.automatic_download_candidates(Collections, None).unwrap();
    assert_eq!(page.len(), 100);
    assert_eq!(page[0].youtube_id.as_deref(), Some("00000000001"));
    let rest = db
        .automatic_download_candidates(Collections, page.last().unwrap().youtube_id.clone())
        .unwrap();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].youtube_id.as_deref(), Some(favorite));
    assert_eq!(
        db.automatic_download_candidates(Favorites, None)
            .unwrap()
            .len(),
        1
    );
    let prior = db.undo_history().unwrap().len();
    assert_eq!(
        db.prepare_automatic_download(favorite, Favorites).unwrap(),
        db.storage().generation(favorite).unwrap().unwrap()
    );
    assert_eq!(db.undo_history().unwrap().len(), prior);
    db.remember(track(favorite, "Same title"), "favorite")
        .unwrap();
    assert!(db.prepare_automatic_download(favorite, Favorites).is_err());
    db.track_batch(vec![track(favorite, "Song")], "remove", None)
        .unwrap();
    assert!(
        db.prepare_automatic_download(favorite, Collections)
            .is_err()
    );
    assert!(
        db.prepare_automatic_download("abcdefghijk", Collections)
            .is_err()
    );
}
#[tokio::test]
async fn offline_filter_is_paged_and_availability_checks_actual_files_including_cache() {
    let dir = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(dir.path()).unwrap();
    let cache = catalogue.audio_cache();
    for id in ["abcdefghijk", "12345678901"] {
        catalogue.remember(track(id, id), "add").unwrap();
        let mut writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
        writer.write(b"data").await.unwrap();
        writer.finish().await.unwrap();
    }
    let audio = cache.lookup("abcdefghijk", None).await.unwrap();
    catalogue
        .storage()
        .publish(
            "abcdefghijk",
            &audio.path,
            "m4a",
            "audio/mp4",
            true,
            catalogue
                .storage()
                .generation("abcdefghijk")
                .unwrap()
                .unwrap(),
            None,
        )
        .unwrap();
    let page = catalogue
        .query(Query {
            offline_only: Some(true),
            limit: Some(1),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.tracks[0].youtube_id.as_deref(), Some("abcdefghijk"));
    assert_eq!(
        catalogue
            .storage()
            .available_audio_ids(&["12345678901".into(), "zyxwvutsrqp".into()])
            .unwrap(),
        vec!["12345678901"]
    );
    let ids = [String::from("abcdefghijk"), String::from("12345678901")];
    assert_eq!(
        catalogue
            .storage()
            .available_audio_ids(&[
                ids[1].clone(),
                "zyxwvutsrqp".into(),
                ids[0].clone(),
                ids[1].clone(),
            ])
            .unwrap(),
        vec!["12345678901", "abcdefghijk", "12345678901"]
    );
    std::fs::remove_file(audio.path).unwrap();
    assert_eq!(
        catalogue.storage().available_audio_ids(&ids).unwrap(),
        vec!["12345678901"]
    );
}
#[tokio::test]
async fn byte_budget_and_track_limit_evict_lru_but_never_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(dir.path()).unwrap();
    let cache = catalogue.audio_cache();
    for id in ["abcdefghijk", "12345678901", "ABCDEFGHIJK"] {
        let mut writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
        writer.write(b"data").await.unwrap();
        writer.finish().await.unwrap();
    }
    let pinned = cache.lookup("abcdefghijk", None).await.unwrap();
    catalogue
        .storage()
        .publish(
            "abcdefghijk",
            &pinned.path,
            "m4a",
            "audio/mp4",
            true,
            catalogue
                .storage()
                .generation("abcdefghijk")
                .unwrap()
                .unwrap(),
            None,
        )
        .unwrap();
    let status = cache
        .configure(CacheOptions {
            enabled: true,
            limit: 0,
            max_bytes: 4,
        })
        .await
        .unwrap();
    assert_eq!(
        (
            status.tracks,
            status.bytes,
            status.download_tracks,
            status.download_bytes
        ),
        (1, 4, 1, 4)
    );
    assert!(cache.lookup("abcdefghijk", None).await.is_some());
    assert!(cache.begin("zzzzzzzzzzz", "audio/mp4", 5).await.is_none());
    let status = cache
        .configure(CacheOptions {
            enabled: true,
            limit: 1,
            max_bytes: 0,
        })
        .await
        .unwrap();
    assert_eq!(status.tracks, 1);
    assert_eq!(
        Catalogue::new(dir.path())
            .unwrap()
            .audio_cache()
            .status()
            .await
            .unwrap()
            .max_bytes,
        0
    );
    let old: CacheOptions = serde_json::from_str(r#"{"enabled":true,"limit":500}"#).unwrap();
    assert_eq!(old.max_bytes, 5 * 1024 * 1024 * 1024);
}

#[test]
fn delete_download_preserves_catalogue_relations_and_blocks_stale_publication() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let kept = db
        .remember(track("abcdefghijk", "Keep me"), "favorite")
        .unwrap();
    db.playlist_mutate("mix", "create", Some("Mix".into()), None)
        .unwrap();
    db.track_batch(vec![kept], "playlist-add", Some("mix"))
        .unwrap();
    let source = dir.path().join("source.m4a");
    std::fs::write(&source, b"data").unwrap();
    let generation = db.storage().generation("abcdefghijk").unwrap().unwrap();
    db.storage()
        .publish(
            "abcdefghijk",
            &source,
            "m4a",
            "audio/mp4",
            true,
            generation,
            Some(b"cover"),
        )
        .unwrap();
    let updated = db
        .track_batch(vec![track("abcdefghijk", "Song")], "delete-download", None)
        .unwrap()
        .tracks
        .pop()
        .unwrap();
    assert!(updated.in_library && updated.is_favorite.unwrap() && !updated.downloaded);
    assert!(updated.file_path.is_none());
    assert_eq!(
        db.query(Query {
            playlist_id: Some("mix".into()),
            ..Default::default()
        })
        .unwrap()
        .tracks
        .len(),
        1
    );
    assert!(
        db.storage()
            .publish(
                "abcdefghijk",
                &source,
                "m4a",
                "audio/mp4",
                true,
                generation,
                None
            )
            .is_err()
    );
    assert!(!db.storage().asset_dir("abcdefghijk").exists());
    assert!(source.exists());
}
#[test]
fn favorites_belong_to_library_and_removal_clears_relations_but_preserves_history() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let favorite = db
        .remember(track("abcdefghijk", "Song"), "favorite")
        .unwrap();
    assert_eq!(favorite.id, "youtube:abcdefghijk");
    assert!(favorite.in_library);
    assert_eq!(db.query(Query::default()).unwrap().total, 1);
    assert_eq!(
        db.query(Query {
            scope: Some("favorites".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        1
    );
    let item = db.remember(favorite, "add").unwrap();
    assert!(item.in_library);
    db.remember(item.clone(), "recent").unwrap();
    db.migrate_playlist(
        tauri_app_lib::catalogue::Playlist {
            id: "mix".into(),
            name: "Mix".into(),
            pinned: Some(true),
            cover: None,
            tracks: vec![item],
        },
        0,
    )
    .unwrap();
    db.track_batch(vec![track("abcdefghijk", "Song")], "remove", None)
        .unwrap();
    assert!(!db.get("abcdefghijk").unwrap().unwrap().is_favorite.unwrap());
    assert!(
        db.query(Query {
            playlist_id: Some("mix".into()),
            ..Default::default()
        })
        .unwrap()
        .tracks
        .is_empty()
    );
    assert_eq!(
        db.query(Query {
            scope: Some("recent".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        1
    );
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
}

#[test]
fn oversized_backup_metadata_is_rejected_before_import() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    db.remember(track("abcdefghijk", "Original"), "add")
        .unwrap();
    db.remember(track("abcdefghijk", "Edited"), "metadata")
        .unwrap();
    let export = tempfile::tempdir().unwrap();
    let path = export.path().join("export.json");
    db.export_catalogue(&path).unwrap();
    let mut backup: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    backup["tracks"][0]["track"]["metadata"]["artists"] = serde_json::json!(["a".repeat(201)]);
    std::fs::write(&path, serde_json::to_vec(&backup).unwrap()).unwrap();
    assert_eq!(
        db.import_catalogue(&path).err().as_deref(),
        Some("Track metadata exceeds catalogue sync limits")
    );
}

#[test]
fn metadata_requires_saved_membership_and_rejected_edits_leave_no_changes() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    assert!(
        db.remember(track("abcdefghijk", "Rejected"), "metadata")
            .is_err()
    );
    assert!(db.get("abcdefghijk").unwrap().is_none());
    db.remember(track("abcdefghijk", "Original"), "recent")
        .unwrap();
    assert!(
        db.remember(track("abcdefghijk", "Rejected"), "metadata")
            .is_err()
    );
    assert_eq!(db.get("abcdefghijk").unwrap().unwrap().title, "Original");
    db.remember(track("abcdefghijk", "Original"), "add")
        .unwrap();
    db.remember(track("abcdefghijk", "Edited"), "metadata")
        .unwrap();
    db.track_batch(vec![track("abcdefghijk", "Song")], "remove", None)
        .unwrap();
    assert!(
        db.remember(track("abcdefghijk", "Rejected"), "metadata")
            .is_err()
    );
    assert_eq!(db.get("abcdefghijk").unwrap().unwrap().title, "Edited");
}

#[test]
fn unfavorite_and_playlist_removal_keep_library_and_history_alone_does_not_add() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let song = track("abcdefghijk", "Song");
    assert!(!db.remember(song.clone(), "recent").unwrap().in_library);
    assert!(db.remember(song.clone(), "favorite").unwrap().in_library);
    let saved = db.remember(song.clone(), "favorite").unwrap();
    assert!(saved.in_library && !saved.is_favorite.unwrap());
    db.track_batch(vec![track("abcdefghijk", "Song")], "remove", None)
        .unwrap();
    db.playlist_mutate("mix", "create", Some("Mix".into()), None)
        .unwrap();
    db.track_batch(vec![song.clone()], "playlist-add", Some("mix"))
        .unwrap();
    assert!(db.get("abcdefghijk").unwrap().unwrap().in_library);
    assert!(db.storage().generation("abcdefghijk").unwrap().is_some());
    db.track_batch(vec![song], "playlist-remove", Some("mix"))
        .unwrap();
    assert!(db.get("abcdefghijk").unwrap().unwrap().in_library);
    assert!(
        db.query(Query {
            playlist_id: Some("mix".into()),
            ..Default::default()
        })
        .unwrap()
        .tracks
        .is_empty()
    );
}

#[test]
fn upgrades_existing_favorites_playlists_and_downloads_once_without_restoring_removed_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    for id in ["abcdefghijk", "playlist001", "download001", "history0001"] {
        db.remember(track(id, id), "recent").unwrap();
    }
    let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
    sql.execute_batch(
        r#"DROP TRIGGER favorite_library; DROP TRIGGER playlist_library;
        PRAGMA user_version=1;
        UPDATE tracks SET favorite=1 WHERE youtube_id='abcdefghijk';
        INSERT INTO playlists VALUES('mix','Mix',0,NULL);
        INSERT INTO playlist_tracks VALUES('mix','playlist001',0);
        INSERT INTO assets VALUES('download001','{"youtubeId":"download001","sha256":"hash","extension":"opus","contentType":"audio/ogg","bytes":1,"pinned":true,"cover":null}',0,1);"#,
    )
    .unwrap();
    drop(sql);
    let upgraded = Catalogue::new(dir.path()).unwrap();
    for id in ["abcdefghijk", "playlist001", "download001"] {
        assert!(upgraded.get(id).unwrap().unwrap().in_library);
    }
    assert!(!upgraded.get("history0001").unwrap().unwrap().in_library);
    upgraded
        .track_batch(vec![track("abcdefghijk", "Song")], "remove", None)
        .unwrap();
    let restarted = Catalogue::new(dir.path()).unwrap();
    assert!(!restarted.get("abcdefghijk").unwrap().unwrap().in_library);
    restarted
        .import(vec![ImportTrack {
            track: track("abcdefghijk", "Favorite"),
            library: false,
            favorite: true,
            recent: None,
        }])
        .unwrap();
    assert!(restarted.get("abcdefghijk").unwrap().unwrap().in_library);
}
#[test]
fn immutable_assets_are_deduplicated_case_safe_and_deleted_with_sidecars() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let source = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(source.path(), b"original audio").unwrap();
    db.remember(track("aB3xY7pQ_2k", "Original"), "add")
        .unwrap();
    let generation = db.storage().generation("aB3xY7pQ_2k").unwrap().unwrap();
    let first = db
        .storage()
        .publish(
            "aB3xY7pQ_2k",
            source.path(),
            "opus",
            "audio/ogg",
            false,
            generation,
            Some(b"cover"),
        )
        .unwrap();
    assert_eq!(
        first.sha256,
        format!("{:x}", Sha256::digest(b"original audio"))
    );
    let second = db
        .storage()
        .publish(
            "aB3xY7pQ_2k",
            source.path(),
            "m4a",
            "audio/mp4",
            true,
            generation,
            None,
        )
        .unwrap();
    assert_eq!(first.sha256, second.sha256);
    assert_eq!(second.extension, "opus");
    assert!(second.pinned);
    assert_ne!(source_key("aB3xY7pQ_2k"), source_key("ab3xy7pq_2k"));
    let directory = db.storage().asset_dir("aB3xY7pQ_2k");
    assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 3);
    let mut edited = track("aB3xY7pQ_2k", "Edited");
    edited.artist = Some("Artist".into());
    db.remember(edited, "metadata").unwrap();
    db.remember(track("aB3xY7pQ_2k", "Remote title"), "remember")
        .unwrap();
    assert_eq!(db.get("aB3xY7pQ_2k").unwrap().unwrap().title, "Edited");
    assert_eq!(
        std::fs::read(directory.join(format!("{}.opus", first.sha256))).unwrap(),
        b"original audio"
    );
    db.track_batch(vec![track("aB3xY7pQ_2k", "Song")], "remove", None)
        .unwrap();
    assert!(!directory.exists());
    assert!(source.path().exists());
    assert!(
        db.storage()
            .publish(
                "aB3xY7pQ_2k",
                source.path(),
                "opus",
                "audio/ogg",
                true,
                generation,
                None
            )
            .is_err()
    );
    db.remember(track("aB3xY7pQ_2k", "Again"), "add").unwrap();
    assert!(
        db.storage()
            .publish(
                "aB3xY7pQ_2k",
                source.path(),
                "opus",
                "audio/ogg",
                true,
                generation,
                None
            )
            .is_err()
    );
}
#[test]
fn library_substrings_are_literal_and_respect_scope_and_pagination() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let mut song = track("00000000001", "SUPERNOVA");
    song.artist = Some("?lan".into());
    song.music_metadata = true;
    song.album = Some("100%_Live".into());
    db.remember(song, "favorite").unwrap();
    db.remember(track("00000000002", "Nova"), "add").unwrap();
    let search = |term: &str, scope: &str| {
        db.query(Query {
            scope: Some(scope.into()),
            search: Some(term.into()),
            limit: Some(1),
            ..Default::default()
        })
        .unwrap()
        .total
    };
    assert_eq!(search(" nova ", "library"), 2);
    assert_eq!(search("nova", "favorites"), 1);
    assert_eq!(search("?L", "favorites"), 1);
    assert_eq!(search("%_", "library"), 1);
    assert_eq!(search("n_va", "library"), 0);
}

#[test]
fn migration_is_idempotent_and_queries_are_bounded_and_indexed() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    for batch in 0..400 {
        let tracks = (0..250)
            .map(|i| {
                let n = batch * 250 + i;
                ImportTrack {
                    track: track(&format!("{n:011}"), &format!("Song {n:05}")),
                    library: true,
                    favorite: n == 99999,
                    recent: None,
                }
            })
            .collect();
        db.import(tracks).unwrap();
    }
    db.import(vec![ImportTrack {
        track: track("00000004999", "Song 04999"),
        library: true,
        favorite: true,
        recent: None,
    }])
    .unwrap();
    let page = db
        .query(Query {
            offset: Some(99800),
            limit: Some(10000),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.total, 100000);
    assert_eq!(page.tracks.len(), 200);
    assert_eq!(page.tracks.last().unwrap().title, "Song 99999");
    assert_eq!(
        db.query(Query {
            search: Some("04999".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        1
    );
    assert_eq!(
        db.query(Query {
            search: Some("\" OR 1=1 --".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        0
    );
    assert!(db.remember(track("../escape", "Bad"), "add").is_err());
    if let Some(path) = std::env::var_os("RESONANCE_NATIVE_BENCHMARK") {
        mod_result_benchmark(&db, root.path(), std::path::Path::new(&path));
    }
}
#[tokio::test]
async fn clearing_cache_preserves_downloads_artwork_memberships_and_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(dir.path()).unwrap();
    let cache = catalogue.audio_cache();
    cache
        .configure(CacheOptions {
            enabled: true,
            limit: 42,
            ..Default::default()
        })
        .await
        .unwrap();
    for id in ["abcdefghijk", "12345678901"] {
        let mut writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
        writer.write(b"data").await.unwrap();
        writer.finish().await.unwrap();
    }
    let db = &catalogue;
    db.remember(track("abcdefghijk", "Downloaded"), "favorite")
        .unwrap();
    db.playlist_mutate("mix", "create", Some("Mix".into()), None)
        .unwrap();
    db.track_batch(
        vec![track("abcdefghijk", "Downloaded")],
        "playlist-add",
        Some("mix"),
    )
    .unwrap();
    let downloaded = cache.lookup("abcdefghijk", None).await.unwrap();
    db.storage()
        .publish(
            "abcdefghijk",
            &downloaded.path,
            "m4a",
            "audio/mp4",
            true,
            db.storage().generation("abcdefghijk").unwrap().unwrap(),
            Some(b"cover"),
        )
        .unwrap();
    db.remember(track("12345678901", "Cached"), "add").unwrap();
    let removed_path = cache.lookup("12345678901", None).await.unwrap().path;
    assert_eq!(cache.status().await.unwrap().tracks, 1);
    let status = cache.clear().await.unwrap();
    assert_eq!(status.tracks, 0);
    assert_eq!(status.bytes, 0);
    assert!(status.enabled);
    assert_eq!(status.limit, 42);
    assert!(!removed_path.exists());
    assert!(cache.lookup("12345678901", None).await.is_none());
    assert_eq!(std::fs::read(&downloaded.path).unwrap(), b"data");
    assert_eq!(
        std::fs::read(db.storage().asset_dir("abcdefghijk").join("cover.jpg")).unwrap(),
        b"cover"
    );
    let saved = db.get("abcdefghijk").unwrap().unwrap();
    assert!(saved.in_library && saved.downloaded && saved.is_favorite.unwrap());
    assert!(db.get("12345678901").unwrap().unwrap().in_library);
    assert_eq!(
        db.query(Query {
            playlist_id: Some("mix".into()),
            ..Default::default()
        })
        .unwrap()
        .tracks
        .len(),
        1
    );
    assert_eq!(
        Catalogue::new(dir.path())
            .unwrap()
            .audio_cache()
            .status()
            .await
            .unwrap()
            .limit,
        42
    );
}

#[tokio::test]
async fn cache_promotion_survives_eviction_and_disable_and_removal_blocks_late_writers() {
    let dir = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(dir.path()).unwrap();
    let cache = catalogue.audio_cache();
    let mut writer = cache.begin("abcdefghijk", "audio/mp4", 4).await.unwrap();
    writer.write(b"data").await.unwrap();
    writer.finish().await.unwrap();
    let original = cache.lookup("abcdefghijk", None).await.unwrap();
    let db = &catalogue;
    db.remember(track("abcdefghijk", "Song"), "add").unwrap();
    let generation = db.storage().generation("abcdefghijk").unwrap().unwrap();
    db.storage()
        .publish(
            "abcdefghijk",
            &original.path,
            "m4a",
            "audio/mp4",
            true,
            generation,
            None,
        )
        .unwrap();
    cache
        .configure(CacheOptions {
            enabled: false,
            limit: 1,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        cache.lookup("abcdefghijk", None).await.unwrap().path,
        original.path
    );
    cache
        .configure(CacheOptions {
            enabled: true,
            limit: 1,
            ..Default::default()
        })
        .await
        .unwrap();
    let mut late = cache.begin("abcdefghijk", "audio/mp4", 4).await.unwrap();
    late.write(b"late").await.unwrap();
    db.track_batch(vec![track("abcdefghijk", "Song")], "remove", None)
        .unwrap();
    assert!(late.finish().await.is_err());
    assert!(cache.lookup("abcdefghijk", None).await.is_none());
    assert!(cache.begin("abcdefghijk", "audio/mp4", 4).await.is_none());
}

#[test]
fn incremental_playlists_share_metadata_and_page_in_saved_order() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    db.playlist_mutate("mix", "create", Some("Mix".into()), None)
        .unwrap();
    for i in 0..205 {
        db.track_batch(
            vec![track(&format!("{i:011}"), &format!("Song {i}"))],
            "playlist-add",
            Some("mix"),
        )
        .unwrap();
    }
    db.track_batch(
        vec![track("00000000000", "Song 0")],
        "playlist-add",
        Some("mix"),
    )
    .unwrap();
    let summary = serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap();
    assert_eq!(summary[0]["trackCount"], 205);
    assert_eq!(summary[0]["totalDuration"].as_f64(), Some(24600.));
    assert_eq!(summary[0]["tracks"].as_array().unwrap().len(), 0);
    let page = db
        .query(Query {
            playlist_id: Some("mix".into()),
            offset: Some(200),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.total, 205);
    assert_eq!(page.tracks.len(), 5);
    assert_eq!(page.tracks[0].title, "Song 200");
    db.remember(track("00000000200", "Edited"), "metadata")
        .unwrap();
    let page = db
        .query(Query {
            playlist_id: Some("mix".into()),
            offset: Some(200),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.tracks[0].title, "Edited");
    assert_eq!(db.query(Query::default()).unwrap().total, 205);
    db.track_batch(
        vec![track("00000000200", "Remote")],
        "playlist-remove",
        Some("mix"),
    )
    .unwrap();
    assert_eq!(
        db.query(Query {
            playlist_id: Some("mix".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        204
    );
    db.playlist_mutate("mix", "delete", None, None).unwrap();
    assert!(db.playlist_catalogue().unwrap().is_empty());
    assert!(db.get("00000000200").unwrap().is_some());
}
#[test]
fn cancelled_download_preparation_cannot_restore_removed_membership() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let song = track("abcdefghijk", "Song");
    db.remember(song.clone(), "add").unwrap();
    let (cancel, receiver) = tokio::sync::watch::channel(false);
    cancel.send(true).unwrap();
    db.track_batch(vec![track("abcdefghijk", "Song")], "remove", None)
        .unwrap();
    assert!(
        db.prepare_download(song, &Publication::Manual, &receiver)
            .is_err()
    );
    assert!(!db.get("abcdefghijk").unwrap().unwrap().in_library);
    assert!(db.storage().generation("abcdefghijk").unwrap().is_none());
}
#[tokio::test]
async fn production_download_promotes_cached_bytes_without_tools_or_tag_writes() {
    use tauri_app_lib::{
        downloads::{Downloads, download_managed},
        youtube_resolver::{Tools, YoutubeResolver},
    };
    let dir = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(dir.path()).unwrap();
    let cache = catalogue.audio_cache();
    let mut writer = cache.begin("abcdefghijk", "audio/mp4", 4).await.unwrap();
    writer.write(b"data").await.unwrap();
    writer.finish().await.unwrap();
    let original = cache.lookup("abcdefghijk", None).await.unwrap();
    let state = Downloads::new(
        YoutubeResolver::new(Tools::external(
            "missing-yt-dlp".into(),
            "missing-ffmpeg".into(),
        )),
        catalogue.clone(),
    );
    let mut song = track("abcdefghijk", "Title");
    song.cover_url = Some("invalid-cover".into());
    let (first, second) = tokio::join!(
        download_managed(
            &state,
            "job1".into(),
            "abcdefghijk".into(),
            song.clone(),
            |_| {}
        ),
        download_managed(&state, "job2".into(), "abcdefghijk".into(), song, |_| {})
    );
    let first = first.unwrap();
    let second = second.unwrap();
    assert!(first.in_library && first.downloaded);
    assert_eq!(first.file_path, second.file_path);
    assert_eq!(
        std::path::Path::new(first.file_path.as_ref().unwrap()),
        original.path
    );
    assert_eq!(std::fs::read(&original.path).unwrap(), b"data");
    assert_eq!(
        std::fs::read_dir(catalogue.storage().asset_dir("abcdefghijk"))
            .unwrap()
            .count(),
        2
    );
}
#[test]
fn recovers_a_manifest_published_before_database_commit_without_duplicate_audio() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    db.remember(track("abcdefghijk", "Song"), "add").unwrap();
    let source = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(source.path(), b"audio").unwrap();
    let old = db
        .storage()
        .publish(
            "abcdefghijk",
            source.path(),
            "opus",
            "audio/ogg",
            false,
            0,
            None,
        )
        .unwrap();
    let conn = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
    conn.execute("DELETE FROM assets", []).unwrap();
    std::fs::write(source.path(), b"a different extraction").unwrap();
    let recovered = db
        .storage()
        .publish(
            "abcdefghijk",
            source.path(),
            "m4a",
            "audio/mp4",
            true,
            0,
            None,
        )
        .unwrap();
    assert_eq!(old.sha256, recovered.sha256);
    assert_eq!(recovered.extension, "opus");
    assert!(recovered.pinned);
    assert_eq!(
        std::fs::read_dir(db.storage().asset_dir("abcdefghijk"))
            .unwrap()
            .count(),
        2
    );
}

#[test]
fn migrates_private_legacy_cache_once_and_preserves_a_corrupt_index() {
    let root = tempfile::tempdir().unwrap();
    let old = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let audio = old.path().join("abcdefghijk.m4a");
    std::fs::write(&audio, b"cached audio").unwrap();
    let index = old.path().join("index.json");
    std::fs::write(&index, b"broken").unwrap();
    db.migrate_legacy_cache(old.path()).unwrap();
    assert!(index.exists() && audio.exists());
    std::fs::write(
        &index,
        serde_json::to_vec(&serde_json::json!({"entries": {
            "abcdefghijk": {"extension":"m4a","content_type":"audio/mp4","bytes":12}
        }}))
        .unwrap(),
    )
    .unwrap();
    db.migrate_legacy_cache(old.path()).unwrap();
    db.migrate_legacy_cache(old.path()).unwrap();
    assert!(!index.exists() && !audio.exists());
    let asset = db.storage().asset("abcdefghijk").unwrap().unwrap();
    assert!(!asset.pinned);
    assert!(!db.get("abcdefghijk").unwrap().unwrap().in_library);
    assert_eq!(
        std::fs::read(
            db.storage()
                .asset_dir("abcdefghijk")
                .join(format!("{}.m4a", asset.sha256))
        )
        .unwrap(),
        b"cached audio"
    );
}
#[test]
fn legacy_playlist_migration_is_bounded_retryable_and_preserves_order() {
    use tauri_app_lib::catalogue::Playlist;
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let batch = |offset: usize, count: usize| Playlist {
        id: "legacy".into(),
        name: "Legacy".into(),
        pinned: Some(true),
        cover: None,
        tracks: (offset..offset + count)
            .map(|i| track(&format!("{i:011}"), &format!("Song {i}")))
            .collect(),
    };
    assert!(db.migrate_playlist(batch(0, 201), 0).is_err());
    assert!(db.migrate_playlist(batch(200, 1), 200).is_err());
    let mut invalid = batch(0, 1);
    invalid.name = " ".into();
    assert!(db.migrate_playlist(invalid, 0).is_err());
    db.migrate_playlist(batch(0, 200), 0).unwrap();
    db.migrate_playlist(batch(200, 5), 200).unwrap();
    db.migrate_playlist(batch(200, 5), 200).unwrap();
    let page = db
        .query(Query {
            playlist_id: Some("legacy".into()),
            offset: Some(200),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.total, 205);
    assert_eq!(page.tracks[4].title, "Song 204");
    assert!(page.tracks[4].in_library);
    db.migrate_playlist(batch(0, 200), 0).unwrap();
    db.migrate_playlist(batch(200, 5), 200).unwrap();
    assert_eq!(
        db.query(Query {
            playlist_id: Some("legacy".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        205
    );

    db.playlist_mutate("legacy", "rename", Some("Renamed".into()), None)
        .unwrap();
    db.track_batch(batch(0, 1).tracks, "playlist-remove", Some("legacy"))
        .unwrap();
    db.track_batch(
        vec![track("aaaaaaaaaaa", "New track")],
        "playlist-add",
        Some("legacy"),
    )
    .unwrap();
    drop(db);
    let db = Catalogue::new(root.path()).unwrap();
    db.migrate_playlist(batch(0, 200), 0).unwrap();
    let first = db
        .query(Query {
            playlist_id: Some("legacy".into()),
            limit: Some(1),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(first.total, 205);
    assert_eq!(first.tracks[0].title, "Song 1");
    let summaries = serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap();
    assert_eq!(summaries[0]["name"], "Renamed");

    db.playlist_mutate("legacy", "delete", None, None).unwrap();
    db.migrate_playlist(batch(0, 200), 0).unwrap();
    db.migrate_playlist(batch(400, 1), 400).unwrap();
    assert!(db.playlist_catalogue().unwrap().is_empty());
    db.playlist_mutate("legacy", "create", Some("New".into()), None)
        .unwrap();
    db.migrate_playlist(batch(600, 1), 600).unwrap();
    assert_eq!(
        db.query(Query {
            playlist_id: Some("legacy".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        0
    );
}
#[test]
fn repairs_truncated_assets_without_publishing_a_second_audio_file() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    db.remember(track("abcdefghijk", "Song"), "add").unwrap();
    let source = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(source.path(), b"original audio").unwrap();
    let asset = db
        .storage()
        .publish(
            "abcdefghijk",
            source.path(),
            "opus",
            "audio/ogg",
            true,
            0,
            None,
        )
        .unwrap();
    let path = db
        .storage()
        .asset_dir("abcdefghijk")
        .join(format!("{}.opus", asset.sha256));
    std::fs::write(&path, b"truncated").unwrap();
    db.storage()
        .publish(
            "abcdefghijk",
            source.path(),
            "opus",
            "audio/ogg",
            true,
            0,
            None,
        )
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"original audio");
    assert_eq!(
        std::fs::read_dir(db.storage().asset_dir("abcdefghijk"))
            .unwrap()
            .count(),
        2
    );
}

#[tokio::test]
async fn first_play_replaces_cache_placeholder_before_music_lookup_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let id = "YjzQm_34aVw";
    let cache = db.audio_cache();
    let mut writer = cache.begin(id, "audio/mp4", 4).await.unwrap();
    let mut result = track(id, "今世 壊");
    result.artist = Some("Gawr Gura".into());
    let recent = db.remember(result.clone(), "recent").unwrap();
    assert_eq!(recent.title, result.title);
    assert_eq!(recent.raw_title.as_deref(), Some(result.title.as_str()));
    assert_eq!(recent.artist, result.artist);
    writer.write(b"data").await.unwrap();
    writer.finish().await.unwrap();
    let stored = db.get(id).unwrap().unwrap();
    assert_eq!(stored.title, result.title);
    assert!(stored.file_path.is_some());
    let mut music = track(id, "Music title");
    music.music_metadata = true;
    music.music_metadata_resolved = true;
    db.remember(music, "remember").unwrap();
    assert_eq!(db.remember(result, "recent").unwrap().title, "Music title");
}

#[test]
fn music_enrichment_preserves_raw_title_and_personal_edits_across_stale_actions() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let original = db
        .remember(track("abcdefghijk", "Video Title"), "add")
        .unwrap();
    assert_eq!(original.raw_title.as_deref(), Some("Video Title"));
    let mut edit = original.clone();
    edit.title = "Personal Title".into();
    edit.artist = Some("Personal Artist".into());
    edit.raw_title = Some("Forged Raw".into());
    edit.music_metadata = true;
    edit.duration = 999.;
    let edited = db.remember(edit, "metadata").unwrap();
    assert_eq!(edited.raw_title.as_deref(), Some("Video Title"));
    assert_eq!(edited.duration, original.duration);
    assert!(!edited.music_metadata);
    let mut music = track("abcdefghijk", "Music Title");
    music.raw_title = Some("Music Title".into());
    music.music_metadata = true;
    music.artist = Some("Music Artist".into());
    db.remember(music, "remember").unwrap();
    db.remember(original, "favorite").unwrap();
    drop(db);
    let db = Catalogue::new(dir.path()).unwrap();
    let saved = db.get("abcdefghijk").unwrap().unwrap();
    assert_eq!(saved.title, "Personal Title");
    assert_eq!(saved.artist.as_deref(), Some("Personal Artist"));
    assert_eq!(saved.raw_title.as_deref(), Some("Music Title"));
    assert!(saved.music_metadata);
    assert!(saved.is_favorite.unwrap());
}

#[test]
fn music_metadata_upgrades_unedited_video_and_missing_artist_stays_empty() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    let original = db
        .remember(track("abcdefghijk", "Raw Video"), "add")
        .unwrap();
    let mut music = track("abcdefghijk", "Music Title");
    music.music_metadata = true;
    let updated = db.remember(music, "remember").unwrap();
    assert_eq!(updated.title, "Music Title");
    assert_eq!(updated.raw_title.as_deref(), Some("Music Title"));
    assert!(updated.artist.is_none());
    let stale = db.remember(original, "recent").unwrap();
    assert_eq!(stale.title, "Music Title");
    assert_eq!(stale.raw_title, updated.raw_title);
    assert!(stale.artist.is_none());
}

#[test]
fn migrates_legacy_source_titles_and_untrusted_artists_once_with_fts_updates() {
    let dir = tempfile::tempdir().unwrap();
    let db = Catalogue::new(dir.path()).unwrap();
    db.remember(track("abcdefghijk", "Original"), "add")
        .unwrap();
    db.remember(track("12345678901", "Personal"), "add")
        .unwrap();
    let sql = rusqlite::Connection::open(dir.path().join("data/local.db")).unwrap();
    sql.execute_batch(r#"PRAGMA user_version=2;
      UPDATE tracks SET json=json_remove(json,'$.rawTitle','$.musicMetadata');
      UPDATE tracks SET artist='Uploader',json=json_set(json,'$.artist','Uploader') WHERE youtube_id='abcdefghijk';
      UPDATE tracks SET edited=1,artist='Personal Artist',json=json_set(json,'$.artist','Personal Artist') WHERE youtube_id='12345678901';"#).unwrap();
    drop(sql);
    drop(db);
    let db = Catalogue::new(dir.path()).unwrap();
    let original = db.get("abcdefghijk").unwrap().unwrap();
    assert_eq!(original.raw_title.as_deref(), Some("Original"));
    assert!(original.artist.is_none());
    assert_eq!(
        db.query(Query {
            search: Some("Uploader".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        0
    );
    assert_eq!(
        db.get("12345678901").unwrap().unwrap().artist.as_deref(),
        Some("Personal Artist")
    );
    let mut edit = original;
    edit.artist = Some("New Artist".into());
    db.remember(edit, "metadata").unwrap();
    let restarted = Catalogue::new(dir.path()).unwrap();
    assert_eq!(
        restarted
            .get("abcdefghijk")
            .unwrap()
            .unwrap()
            .artist
            .as_deref(),
        Some("New Artist")
    );
}

// Opt-in measurement reuses the 100k regression fixture instead of reseeding it for each metric.
fn mod_result_benchmark(db: &Catalogue, root: &std::path::Path, destination: &std::path::Path) {
    use std::time::Instant;
    fn distribution(mut values: Vec<f64>) -> serde_json::Value {
        values.sort_by(f64::total_cmp);
        serde_json::json!({"samples":values.len(),"p50Ms":values[values.len()/2],"p95Ms":values[((values.len() as f64*0.95).ceil() as usize-1).min(values.len()-1)],"minMs":values[0],"maxMs":values[values.len()-1]})
    }
    let mut startup = Vec::new();
    let mut search = Vec::new();
    let mut click = Vec::new();
    let mut page = Vec::new();
    for _ in 0..20 {
        let began = Instant::now();
        let reopened = Catalogue::new(root).unwrap();
        reopened
            .query(Query {
                limit: Some(200),
                ..Default::default()
            })
            .unwrap();
        startup.push(began.elapsed().as_secs_f64() * 1000.);
        let began = Instant::now();
        db.query(Query {
            search: Some("04999".into()),
            ..Default::default()
        })
        .unwrap();
        search.push(began.elapsed().as_secs_f64() * 1000.);
        let t = db.get("00000004999").unwrap().unwrap();
        let began = Instant::now();
        db.remember(t, "favorite").unwrap();
        click.push(began.elapsed().as_secs_f64() * 1000.);
        let began = Instant::now();
        db.query(Query {
            offset: Some(99800),
            ..Default::default()
        })
        .unwrap();
        page.push(began.elapsed().as_secs_f64() * 1000.);
    }
    #[cfg(windows)]
    let memory = {
        use std::os::windows::process::CommandExt;
        let result=std::process::Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",&format!("Get-Process -Id {} | Select-Object WorkingSet64,PeakWorkingSet64,PrivateMemorySize64 | ConvertTo-Json -Compress",std::process::id())]).creation_flags(0x08000000).output().unwrap();
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    #[cfg(not(windows))]
    let memory = serde_json::Value::Null;
    let output = serde_json::json!({"tracks":100000,"build":"debug; native Catalogue calls; warmed OS cache; no Tauri process/webview startup", "startupOpenAndFirstPage":distribution(startup),"search":distribution(search),"favoriteMutation":distribution(click),"lastPage":distribution(page),"nativeProcessMemoryBytes":memory});
    std::fs::write(destination, serde_json::to_vec_pretty(&output).unwrap()).unwrap();
    println!("Native benchmark: {output}");
}
