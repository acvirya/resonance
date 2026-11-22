use rusqlite::{Connection, TransactionBehavior};
use std::sync::Barrier;
use tauri_app_lib::catalogue::{Catalogue, Query};

#[test]
fn page_count_and_rows_agree_while_another_connection_changes_membership() {
    let dir = tempfile::tempdir().unwrap();
    let library = Catalogue::new(dir.path()).unwrap();
    for id in ["abcdefghijk", "12345678901"] {
        let track = serde_json::from_value(serde_json::json!({
            "id": format!("youtube:{id}"), "youtubeId": id, "source": "youtube",
            "title": id, "duration": 120,
        }))
        .unwrap();
        library.remember(track, "add").unwrap();
    }
    let start = Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let db = Connection::open(dir.path().join("data/local.db")).unwrap();
            start.wait();
            for iteration in 0..200 {
                db.execute(
                    "UPDATE tracks SET in_library=?1 WHERE youtube_id='12345678901'",
                    [iteration % 2],
                )
                .unwrap();
                std::thread::yield_now();
            }
        });
        start.wait();
        for _ in 0..100 {
            let page = library.query(Query::default()).unwrap();
            assert!((1..=2).contains(&page.total));
            assert_eq!(page.total as usize, page.tracks.len());
        }
    });
}

#[test]
fn metadata_membership_check_waits_for_a_concurrent_writer() {
    let dir = tempfile::tempdir().unwrap();
    let library = Catalogue::new(dir.path()).unwrap();
    let track = serde_json::from_value(serde_json::json!({
        "id": "youtube:abcdefghijk", "youtubeId": "abcdefghijk", "source": "youtube",
        "title": "Before", "duration": 120,
    }))
    .unwrap();
    library.remember(track, "remember").unwrap();
    let mut db = Connection::open(dir.path().join("data/local.db")).unwrap();
    let writer = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    writer
        .execute("UPDATE tracks SET in_library=1", [])
        .unwrap();
    let start = Barrier::new(2);
    std::thread::scope(|scope| {
        let update = scope.spawn(|| {
            let mut track = library.get("abcdefghijk").unwrap().unwrap();
            track.title = "Edited".into();
            start.wait();
            library.remember(track, "metadata")
        });
        start.wait();
        std::thread::sleep(std::time::Duration::from_millis(80));
        writer.commit().unwrap();
        assert_eq!(update.join().unwrap().unwrap().title, "Edited");
    });
}
