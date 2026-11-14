use tauri_app_lib::{
    library::{Library, Query},
    models::Track,
};
fn track(n: u8) -> Track {
    serde_json::from_value(serde_json::json!({"id":format!("youtube:abcdefghij{n}"),"youtubeId":format!("abcdefghij{n}"),"source":"youtube","title":format!("Song {n}"),"duration":30})).unwrap()
}
#[test]
fn creating_playlist_with_selection_is_one_undo_including_auto_membership() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    let event = db
        .track_batch_new_playlist(vec![track(0), track(1)], "New selection")
        .unwrap();
    assert_eq!(db.undo_history().unwrap().len(), 1);
    assert_eq!(db.query(Query::default()).unwrap().total, 2);
    assert_eq!(db.playlist_catalogue().unwrap().len(), 1);
    let memberships = db
        .playlist_memberships_many(vec![
            "abcdefghij0".into(),
            "abcdefghij1".into(),
            "abcdefghij2".into(),
        ])
        .unwrap();
    assert_eq!(memberships["abcdefghij0"].len(), 1);
    assert_eq!(memberships["abcdefghij1"], memberships["abcdefghij0"]);
    assert!(memberships["abcdefghij2"].is_empty());
    db.undo_change(&event).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    assert!(db.playlist_catalogue().unwrap().is_empty());
}
#[test]
fn selection_is_atomic_deduplicated_and_undone_as_one_change() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    let tracks = vec![track(0), track(1), track(0)];
    let event = db.track_batch(tracks.clone(), "add", None).unwrap();
    assert_eq!(db.undo_history().unwrap().len(), 1);
    assert_eq!(db.query(Query::default()).unwrap().total, 2);
    db.undo_change(&event).unwrap();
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
fn batch_removal_restores_membership_favorites_playlist_and_audio_together() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    let tracks = vec![track(0), track(1)];
    db.playlist_mutate("p", "create", Some("Playlist".into()), None, None)
        .unwrap();
    db.track_batch(tracks.clone(), "playlist-add", Some("p"))
        .unwrap();
    db.remember(track(0), "favorite").unwrap();
    let audio = root.path().join("staging/source");
    std::fs::write(&audio, b"immutable audio bytes").unwrap();
    for t in &tracks {
        let id = t.youtube_id.as_ref().unwrap();
        db.publish(
            id,
            &audio,
            "m4a",
            "audio/mp4",
            true,
            db.generation(id).unwrap().unwrap(),
            None,
        )
        .unwrap();
    }
    let before = db.undo_history().unwrap().len();
    let event = db.track_batch(tracks.clone(), "remove", None).unwrap();
    assert_eq!(db.undo_history().unwrap().len(), before + 1);
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    assert_eq!(
        serde_json::to_value(db.playlist_catalogue().unwrap()).unwrap()[0]["trackCount"]
            .as_u64()
            .unwrap(),
        0
    );
    db.undo_change(&event).unwrap();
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
    let event = db.track_batch(tracks, "delete-download", None).unwrap();
    assert_eq!(db.query(Query::default()).unwrap().total, 2);
    assert!(!db.get("abcdefghij1").unwrap().unwrap().downloaded);
    db.undo_change(&event).unwrap();
    assert!(db.get("abcdefghij1").unwrap().unwrap().downloaded);
}
#[test]
fn asynchronous_download_publications_join_one_intent_and_cannot_publish_after_undo() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    let tracks = vec![track(0), track(1), track(2)];
    let event = db.track_batch(tracks.clone(), "download", None).unwrap();
    let grouped = db.clone().with_download_group(Some(event.clone())).unwrap();
    let audio = root.path().join("staging/source");
    std::fs::write(&audio, b"immutable audio bytes").unwrap();
    let (_, receiver) = tokio::sync::watch::channel(false);
    let generations: Vec<_> = tracks
        .iter()
        .map(|t| grouped.prepare_download(t.clone(), &receiver).unwrap())
        .collect();
    for (i, t) in tracks.iter().take(2).enumerate() {
        grouped
            .publish(
                t.youtube_id.as_ref().unwrap(),
                &audio,
                "m4a",
                "audio/mp4",
                true,
                generations[i],
                None,
            )
            .unwrap();
    }
    assert_eq!(db.undo_history().unwrap().len(), 1);
    assert!(db.get("abcdefghij0").unwrap().unwrap().downloaded);
    db.undo_change(&event).unwrap();
    assert!(!db.get("abcdefghij0").unwrap().unwrap().downloaded);
    assert_eq!(db.query(Query::default()).unwrap().total, 0);
    assert!(
        grouped
            .publish(
                "abcdefghij2",
                &audio,
                "m4a",
                "audio/mp4",
                true,
                generations[2],
                None
            )
            .err()
            .unwrap()
            .contains("dibatalkan")
    );
    assert!(grouped.prepare_download(track(2), &receiver).is_err());
}
