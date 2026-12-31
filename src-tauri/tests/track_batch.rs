use tauri_app_lib::{
    catalogue::{Catalogue, Query},
    media_storage::Publication,
    models::Track,
};
fn track(n: u8) -> Track {
    serde_json::from_value(serde_json::json!({"id":format!("youtube:abcdefghij{n}"),"youtubeId":format!("abcdefghij{n}"),"source":"youtube","title":format!("Song {n}"),"duration":30})).unwrap()
}
#[test]
fn playlist_artwork_uses_local_assets_and_snapshot_order_for_tied_positions() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    db.playlist_mutate("p", "create", Some("Playlist".into()), None)
        .unwrap();
    let mut online = track(1);
    online.cover_url = Some("https://i.ytimg.com/vi/abcdefghij1/default.jpg".into());
    db.track_batch(vec![online, track(0)], "playlist-add", Some("p"))
        .unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute("UPDATE playlist_tracks SET position=0", [])
        .unwrap();
    let artwork = || {
        let playlists = serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap();
        playlists[0]["artwork"].clone()
    };
    assert_eq!(artwork()["youtubeId"], "abcdefghij1");

    let audio = root.path().join("staging/source");
    std::fs::write(&audio, b"immutable audio bytes").unwrap();
    let id = "abcdefghij0";
    db.storage()
        .publish(
            id,
            &audio,
            "m4a",
            "audio/mp4",
            true,
            db.storage().generation(id).unwrap().unwrap(),
            Some(b"cover"),
        )
        .unwrap();
    let first = &db.playlist_tracks_snapshot("p").unwrap()[0];
    let selected = artwork();
    assert_eq!(selected["youtubeId"], id);
    assert_eq!(selected["id"], first.id);
    assert_eq!(selected["hasLocalCover"], true);
    assert!(selected.get("filePath").is_none());
    assert!(selected.get("metadata").is_none());
}

#[test]
fn appending_after_extreme_synced_positions_keeps_integers_and_is_undoable() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    db.playlist_mutate("p", "create", Some("Playlist".into()), None)
        .unwrap();
    db.track_batch(vec![track(1), track(0)], "playlist-add", Some("p"))
        .unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute("UPDATE playlist_tracks SET position=?1", [i64::MAX])
        .unwrap();
    let positions = || {
        sql.prepare("SELECT position FROM playlist_tracks WHERE playlist_id='p' ORDER BY position")
            .unwrap()
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let result = db
        .track_batch(
            vec![track(3), track(1), track(3), track(2)],
            "playlist-add",
            Some("p"),
        )
        .unwrap();
    assert_eq!(positions(), [0, 1, 2, 3]);
    let ids: Vec<_> = db
        .playlist_tracks_snapshot("p")
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, [0, 1, 3, 2].map(|n| track(n).id));

    db.undo_change(&result.change_id).unwrap();
    assert_eq!(positions(), [i64::MAX, i64::MAX]);
}

#[test]
fn creating_playlist_with_selection_is_one_undo_including_auto_membership() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let result = db
        .track_batch_new_playlist(vec![track(0), track(1)], "New selection")
        .unwrap();
    assert_eq!(db.undo_history().unwrap().len(), 1);
    assert_eq!(db.query(Query::default()).unwrap().total, 2);
    assert_eq!(db.playlist_catalogue().unwrap().len(), 1);
    let selected = vec![
        "abcdefghij1".into(),
        "abcdefghij0".into(),
        "abcdefghij1".into(),
    ];
    let common = db.playlist_intersection(selected).unwrap();
    assert_eq!(common.len(), 1);
    assert_eq!(
        db.playlist_intersection(vec!["abcdefghij0".into()])
            .unwrap(),
        common
    );
    let ordered = db.playlist_tracks_snapshot(&common[0]).unwrap();
    assert_eq!(ordered.len(), 2);
    assert_eq!(ordered[0].id, track(0).id);
    assert_eq!(ordered[1].id, track(1).id);
    assert!(
        db.playlist_intersection(vec!["abcdefghij0".into(), "abcdefghij2".into()])
            .unwrap()
            .is_empty()
    );
    assert!(result.tracks.iter().all(|t| t.in_library));
    db.undo_change(&result.change_id).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    assert!(db.playlist_catalogue().unwrap().is_empty());
}
#[test]
fn selection_is_atomic_deduplicated_and_undone_as_one_change() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let tracks = vec![track(0), track(1), track(0)];
    let result = db.track_batch(tracks.clone(), "add", None).unwrap();
    assert_eq!(db.undo_history().unwrap().len(), 1);
    assert_eq!(db.query(Query::default()).unwrap().total, 2);
    assert_eq!(result.tracks.len(), 2);
    assert_eq!(result.tracks[0].id, track(0).id);
    assert_eq!(result.tracks[1].id, track(1).id);
    assert!(result.tracks.iter().all(|t| t.in_library && !t.downloaded));
    db.undo_change(&result.change_id).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    let mut invalid = track(2);
    invalid.youtube_id = Some("bad".into());
    assert!(
        db.track_batch(vec![track(0), invalid], "add", None)
            .is_err()
    );
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    assert!(db.undo_history().unwrap().is_empty());
}
#[test]
fn missing_track_does_not_keep_stale_membership_or_assets_after_removal() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let mut stale = track(0);
    stale.in_library = true;
    stale.is_favorite = Some(true);
    stale.downloaded = true;
    stale.file_path = Some("stale.opus".into());

    let result = db.track_batch(vec![stale], "remove", None).unwrap();

    assert_eq!(result.tracks.len(), 1);
    let removed = &result.tracks[0];
    assert!(!removed.in_library && !removed.downloaded && removed.file_path.is_none());
    assert_eq!(removed.is_favorite, Some(false));
    assert!(db.get("abcdefghij0").unwrap().is_none());
}
#[test]
fn batch_removal_restores_membership_favorites_playlist_and_audio_together() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let tracks = vec![track(0), track(1)];
    db.playlist_mutate("p", "create", Some("Playlist".into()), None)
        .unwrap();
    db.track_batch(tracks.clone(), "playlist-add", Some("p"))
        .unwrap();
    db.remember(track(0), "favorite").unwrap();
    let audio = root.path().join("staging/source");
    std::fs::write(&audio, b"immutable audio bytes").unwrap();
    for t in &tracks {
        let id = t.youtube_id.as_ref().unwrap();
        db.storage()
            .publish(
                id,
                &audio,
                "m4a",
                "audio/mp4",
                true,
                db.storage().generation(id).unwrap().unwrap(),
                None,
            )
            .unwrap();
    }
    let snapshot = db.playlist_tracks_snapshot("p").unwrap();
    assert_eq!(snapshot.len(), tracks.len());
    for (saved, original) in snapshot.iter().zip(&tracks) {
        assert_eq!(saved.id, original.id);
        assert!(saved.downloaded && saved.in_library);
        assert_eq!(saved.format.as_deref(), Some("m4a"));
        assert!(std::path::Path::new(saved.file_path.as_ref().unwrap()).is_file());
    }
    assert_eq!(snapshot[0].is_favorite, Some(true));
    let before = db.undo_history().unwrap().len();
    let result = db.track_batch(tracks.clone(), "remove", None).unwrap();
    assert_eq!(db.undo_history().unwrap().len(), before + 1);
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    assert_eq!(
        serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap()[0]["trackCount"]
            .as_u64()
            .unwrap(),
        0
    );
    assert_eq!(result.tracks.len(), 2);
    assert!(result.tracks.iter().all(|t| !t.in_library && !t.downloaded));
    assert_eq!(result.tracks[0].is_favorite, Some(false));
    db.undo_change(&result.change_id).unwrap();
    assert_eq!(
        serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap()[0]["trackCount"]
            .as_u64()
            .unwrap(),
        2
    );
    assert_eq!(
        db.get("abcdefghij0").unwrap().unwrap().is_favorite,
        Some(true)
    );
    assert!(db.get("abcdefghij1").unwrap().unwrap().downloaded);
    let result = db.track_batch(tracks, "delete-download", None).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 2);
    assert!(!db.get("abcdefghij1").unwrap().unwrap().downloaded);
    assert_eq!(result.tracks.len(), 2);
    assert!(
        result
            .tracks
            .iter()
            .all(|t| t.in_library && !t.downloaded && t.file_path.is_none())
    );
    assert_eq!(result.tracks[0].is_favorite, Some(true));
    db.undo_change(&result.change_id).unwrap();
    assert!(db.get("abcdefghij1").unwrap().unwrap().downloaded);
}
#[test]
fn asynchronous_download_publications_join_one_intent_and_cannot_publish_after_undo() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let tracks = vec![track(0), track(1), track(2)];
    let result = db.track_batch(tracks.clone(), "download", None).unwrap();
    let event = result.change_id;
    assert!(result.tracks.iter().all(|t| t.in_library && !t.downloaded));
    let publication = Publication::grouped(Some(event.clone())).unwrap();
    let audio = root.path().join("staging/source");
    std::fs::write(&audio, b"immutable audio bytes").unwrap();
    let (_, receiver) = tokio::sync::watch::channel(false);
    let generations: Vec<_> = tracks
        .iter()
        .map(|t| {
            db.prepare_download(t.clone(), &publication, &receiver)
                .unwrap()
        })
        .collect();
    for (i, t) in tracks.iter().take(2).enumerate() {
        db.storage()
            .publish_with(
                t.youtube_id.as_ref().unwrap(),
                &audio,
                "m4a",
                "audio/mp4",
                true,
                generations[i],
                None,
                &publication,
            )
            .unwrap();
    }
    assert_eq!(db.undo_history().unwrap().len(), 1);
    assert!(db.get("abcdefghij0").unwrap().unwrap().downloaded);
    db.undo_change(&event).unwrap();
    assert!(!db.get("abcdefghij0").unwrap().unwrap().downloaded);
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    assert!(
        db.storage()
            .publish_with(
                "abcdefghij2",
                &audio,
                "m4a",
                "audio/mp4",
                true,
                generations[2],
                None,
                &publication
            )
            .err()
            .unwrap()
            .contains("cancelled")
    );
    assert!(
        db.prepare_download(track(2), &publication, &receiver)
            .is_err()
    );
}

#[test]
fn cleanup_errors_do_not_hide_committed_batches_or_undo() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    db.track_batch(vec![track(0)], "add", None).unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute_batch(
        "CREATE TRIGGER defer_cleanup BEFORE DELETE ON cleanup
         BEGIN SELECT RAISE(ABORT, 'cleanup busy'); END;",
    )
    .unwrap();

    let result = db.track_batch(vec![track(0)], "remove", None).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    assert_eq!(db.undo_history().unwrap()[0].id, result.change_id);
    // Undo an independent edit while the previous cleanup is still pending.
    db.playlist_mutate("mix", "create", Some("Daily".into()), None)
        .unwrap();
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    assert!(db.playlist_catalogue().unwrap().is_empty());
    let pending = || {
        sql.query_row("SELECT count(*) FROM cleanup", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(pending(), 1);
    sql.execute_batch("DROP TRIGGER defer_cleanup").unwrap();
    drop(db);
    let db = Catalogue::new(root.path()).unwrap();
    assert_eq!(pending(), 0);
    db.undo_change(&result.change_id).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 1);
}

#[test]
fn batch_results_preserve_order_and_undo_across_lookup_pages() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let tracks = (0..205)
        .rev()
        .map(|i| {
            let mut item = track(0);
            item.youtube_id = Some(format!("test{i:07}"));
            item
        })
        .collect::<Vec<_>>();
    let result = db.track_batch(tracks.clone(), "add", None).unwrap();
    assert_eq!(result.tracks.len(), tracks.len());
    for (saved, input) in result.tracks.iter().zip(&tracks) {
        assert_eq!(saved.youtube_id, input.youtube_id);
        assert!(saved.in_library);
    }
    db.undo_change(&result.change_id).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
}
