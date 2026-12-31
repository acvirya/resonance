use super::*;
use crate::{catalogue::Catalogue, models::Track};

fn track(n: u8) -> Track {
    serde_json::from_value(json!({"id":format!("youtube:abcdefghij{n}"),
        "youtubeId":format!("abcdefghij{n}"),"source":"youtube","title":format!("Song {n}"),"duration":30})).unwrap()
}

#[test]
fn initial_snapshot_is_collection_first_and_never_backfilled_twice() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    let db = catalogue.database().connect().unwrap();
    let mut drop_triggers = db
        .prepare("SELECT name FROM sqlite_master WHERE type='trigger' AND name LIKE 'event_%'")
        .unwrap();
    let triggers = drop_triggers
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    for trigger in triggers {
        db.execute_batch(&format!("DROP TRIGGER {trigger}"))
            .unwrap();
    }
    db.execute("DELETE FROM event_log_state", []).unwrap();
    catalogue.remember(track(1), "favorite").unwrap();
    catalogue.remember(track(0), "add").unwrap();
    catalogue.remember(track(2), "recent").unwrap();
    drop(drop_triggers);
    drop(db);
    for _ in 0..2 {
        Catalogue::new(root.path()).unwrap();
        let log = EventLog::new(root.path()).unwrap();
        let actions = log.actions(None).unwrap();
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].label, "Initial Favorites");
        assert_eq!(actions[1].label, "Initial Collections");
        let collection = log.detail(&actions[1].action_id, None).unwrap();
        let favorites = log.detail(&actions[0].action_id, None).unwrap();
        assert_eq!(
            collection
                .iter()
                .map(|e| e.payload["youtubeId"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["abcdefghij0", "abcdefghij1"]
        );
        assert_eq!(favorites.len(), 1);
        assert_eq!(favorites[0].event_type, "favorite_add");
        assert_eq!(favorites[0].payload["youtubeId"], "abcdefghij1");
        assert!(
            collection
                .iter()
                .all(|event| event.event_type == "collection_add"
                    && event.origin == "bootstrap"
                    && event.sequence < favorites[0].sequence)
        );
    }
}

#[test]
fn committed_memberships_cascade_and_undo_under_distinct_actions() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    catalogue.remember(track(0), "favorite").unwrap();
    let playlist = catalogue
        .track_batch_new_playlist(vec![track(0), track(1)], "Mix")
        .unwrap();
    catalogue
        .track_batch(vec![track(0), track(1)], "add", None)
        .unwrap();
    let removed = catalogue
        .track_batch(vec![track(0), track(0)], "remove", None)
        .unwrap();
    catalogue.undo_change(&removed.change_id).unwrap();
    let actions = log.actions(None).unwrap();
    assert_eq!(actions.len(), 4);
    let names = |id: &str| {
        log.detail(id, None)
            .unwrap()
            .into_iter()
            .map(|event| (event.event_type, event.origin))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&actions[3].action_id),
        [
            ("collection_add".into(), "user".into()),
            ("favorite_add".into(), "user".into())
        ]
    );
    assert_eq!(actions[2].action_id, playlist.change_id);
    assert_eq!(
        names(&removed.change_id),
        [
            ("collection_remove".into(), "user".into()),
            ("favorite_remove".into(), "cascade".into()),
            ("playlist_remove".into(), "cascade".into())
        ]
    );
    let undo = names(&actions[0].action_id);
    assert_eq!(actions[0].origin, "undo");
    for kind in ["collection_add", "favorite_add", "playlist_add"] {
        assert!(undo.contains(&(kind.into(), "undo".into())));
    }
    assert!(root.path().join("data/events.db").exists());
}

#[test]
fn restoring_catalogue_logs_only_changed_playlist_memberships() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(&root.path().join("target")).unwrap();
    let log = EventLog::new(catalogue.root()).unwrap();
    let source = Catalogue::new(&root.path().join("source")).unwrap();
    for db in [&catalogue, &source] {
        db.playlist_mutate("mix", "create", Some("Mix".into()), None)
            .unwrap();
    }
    catalogue
        .track_batch(vec![track(0), track(1)], "playlist-add", Some("mix"))
        .unwrap();
    source
        .track_batch(vec![track(2), track(0)], "playlist-add", Some("mix"))
        .unwrap();
    let backup = root.path().join("catalogue.json");
    source.export_catalogue(&backup).unwrap();
    catalogue.import_catalogue(&backup).unwrap();
    catalogue.import_catalogue(&backup).unwrap();
    let actions = log.actions(None).unwrap();
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0].label, "Import catalogue");
    let changes = log.detail(&actions[0].action_id, None).unwrap();
    assert_eq!(
        changes
            .iter()
            .map(|e| (
                e.event_type.as_str(),
                e.payload["youtubeId"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [
            ("collection_add", "abcdefghij2"),
            ("playlist_remove", "abcdefghij1"),
            ("playlist_add", "abcdefghij2")
        ]
    );
}

fn start_event() -> EventDraft {
    EventDraft {
        event_id: Uuid::new_v4().to_string(),
        action_id: Uuid::new_v4().to_string(),
        label: "Play track".into(),
        origin: "user".into(),
        action_origin: "user".into(),
        event_type: "playback_start".into(),
        occurred_at: now(),
        payload: json!({"youtubeId":"abcdefghij0","queueId":"queue","queueEntryId":"entry",
            "playbackSessionId":"session","startPositionMs":1000,"durationMs":30000,"trigger":"direct_play"}),
    }
}

#[test]
fn aggregates_session_deltas_and_prunes_only_after_restorable_backup() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let mut db = log.connect().unwrap();
    let timestamp = now();
    let start_at = timestamp - (100 * aggregation::DAY_MS);
    let start = start_event();
    let mut end = start.payload.clone();
    end["reason"] = json!("skipped");
    end["playedMs"] = json!(5000);
    end["positionEstimated"] = json!(true);
    let mut correction = end.clone();
    correction["playedMs"] = json!(24000);
    correction["positionEstimated"] = json!(false);
    let mut skip = start.payload.clone();
    skip["reason"] = json!("manual_next");
    for (id, kind, at, payload) in [
        ("start", "playback_start", start_at, start.payload.clone()),
        ("duplicate-start", "playback_start", start_at, start.payload),
        ("estimated", "playback_end", start_at + 100, end),
        ("correction", "playback_end", start_at + 100, correction),
        ("skip", "playback_skip", start_at + 100, skip),
        ("recent", "queue_reset", timestamp, json!({})),
    ] {
        db.execute("INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload) VALUES(?1,'action',?2,'user',?3,?4)",
                   params![id,kind,at,payload.to_string()]).unwrap();
    }
    db.execute(
        "INSERT INTO actions VALUES('action','Test','user',?1,6,6)",
        [start_at],
    )
    .unwrap();
    aggregation::aggregate_batch(&mut db).unwrap();
    aggregation::aggregate_batch(&mut db).unwrap();
    let stats = |db: &Connection| {
        db.query_row(
            "SELECT play_starts,listened_ms,manual_skips,evaluable_sessions,qualified_plays
        FROM track_stats_lifetime",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            },
        )
        .unwrap()
    };
    assert_eq!(stats(&db), (1, 24000, 1, 1, 1));
    assert_eq!(
        db.query_row("SELECT outcome FROM playback_session_state", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    let path = root.path().join("data/test-backup.db");
    db.execute("UPDATE track_stats_lifetime SET listened_ms=1", [])
        .unwrap();
    assert!(retention::maintain(&mut db, &path, timestamp).is_err());
    assert!(!path.exists());
    assert_eq!(retention::raw_cutoff(&db).unwrap(), 0);
    assert_eq!(
        db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        6
    );
    db.execute("UPDATE track_stats_lifetime SET listened_ms=24000", [])
        .unwrap();
    retention::maintain(&mut db, &path, timestamp + 2 * 3_600_000).unwrap();
    assert_eq!(
        retention::raw_cutoff(&db).unwrap(),
        timestamp + 2 * 3_600_000 - 90 * aggregation::DAY_MS
    );
    assert_eq!(stats(&Connection::open(&path).unwrap()), stats(&db));
    assert_eq!(
        db.query_row("SELECT event_count FROM actions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    retention::maintain(&mut db, &path, timestamp + 600 * aggregation::DAY_MS).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM track_stats_daily", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(stats(&db), (1, 24000, 1, 1, 1));
    db.execute(
        "INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload)
                VALUES('later','more','queue_reset','user',?1,'{}')",
        [timestamp],
    )
    .unwrap();
    assert!(db.last_insert_rowid() > 6);
}

#[test]
fn retention_rebacks_up_if_the_projection_advanced_or_maintenance_was_interrupted() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let path = root.path().join("data/test-backup.db");
    let mut db = log.connect().unwrap();
    let timestamp = now();
    let occurred_at = timestamp - 89 * aggregation::DAY_MS;
    let insert = |db: &Connection, id: &str| {
        db.execute(
            "INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload)
             VALUES(?1,'action','queue_reset','user',?2,'{}')",
            params![id, occurred_at],
        )
        .unwrap();
    };
    insert(&db, "covered");
    aggregation::aggregate_batch(&mut db).unwrap();
    retention::maintain(&mut db, &path, timestamp).unwrap();

    insert(&db, "newer-than-backup");
    aggregation::aggregate_batch(&mut db).unwrap();

    let timestamp = timestamp + 2 * aggregation::DAY_MS;
    assert!(!retention::prune_batch(&mut db, 1, timestamp).unwrap());
    assert_eq!(
        db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );

    // An interrupted legacy maintenance pass must create and verify a fresh backup.
    std::fs::write(&path, b"invalid backup").unwrap();
    db.execute("UPDATE aggregation_state SET next_maintenance=-1", [])
        .unwrap();
    drop(db);
    let mut db = log.connect().unwrap();
    retention::maintain(&mut db, &path, timestamp).unwrap();
    assert_eq!(
        Connection::open(&path)
            .unwrap()
            .query_row("SELECT cursor FROM aggregation_state", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn backfill_verification_detects_a_manual_skip_missing_from_all_projections() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let mut db = log.connect().unwrap();
    let path = root.path().join("data/test-backup.db");
    let timestamp = now();
    let old = timestamp - 100 * aggregation::DAY_MS;
    let start = start_event();
    let mut skip = start.payload.clone();
    skip["reason"] = json!("manual_next");
    let mut end = start.payload.clone();
    end["reason"] = json!("skipped");
    end["playedMs"] = json!(3_000);
    for (id, kind, payload) in [
        (
            "legacy",
            "playback_start",
            "malformed legacy data".to_owned(),
        ),
        ("start", "playback_start", start.payload.to_string()),
        ("skip", "playback_skip", skip.to_string()),
        ("end", "playback_end", end.to_string()),
    ] {
        db.execute(
            "INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload)
             VALUES(?1,'test',?2,'user',?3,?4)",
            params![id, kind, old, payload],
        )
        .unwrap();
    }
    aggregation::aggregate_batch(&mut db).unwrap();
    db.execute_batch(
        "UPDATE playback_session_state SET manual_skip=0,outcome=0;
        UPDATE track_stats_daily SET manual_skips=0,evaluable_sessions=0;
        UPDATE track_stats_lifetime SET manual_skips=0,evaluable_sessions=0;",
    )
    .unwrap();

    let error = retention::maintain(&mut db, &path, timestamp).unwrap_err();
    assert!(error.contains("did not reconcile"));
    assert_eq!(retention::raw_cutoff(&db).unwrap(), 0);
    assert!(!path.exists());

    db.execute_batch(
        "UPDATE playback_session_state SET manual_skip=1,outcome=-1;
        UPDATE track_stats_daily SET manual_skips=1,evaluable_sessions=1;
        UPDATE track_stats_lifetime SET manual_skips=1,evaluable_sessions=1;",
    )
    .unwrap();
    retention::maintain(&mut db, &path, timestamp + 2 * 3_600_000).unwrap();
    assert!(path.is_file());
    assert_eq!(
        db.query_row("SELECT count(*) FROM events", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn late_session_end_updates_lifetime_without_recreating_pruned_daily_totals() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let mut db = log.connect().unwrap();
    let path = root.path().join("data/test-backup.db");
    let start = start_event();
    let mut end = start.payload.clone();
    end["reason"] = json!("completed");
    end["playedMs"] = json!(30000);
    let timestamp = start.occurred_at;
    log.append(vec![start]).unwrap();
    log.publish().unwrap();
    aggregation::aggregate_batch(&mut db).unwrap();
    let daily_count = |db: &Connection| {
        db.query_row("SELECT count(*) FROM track_stats_daily", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap()
    };
    assert_eq!(daily_count(&db), 1);

    let in_the_future = timestamp + 600 * aggregation::DAY_MS;
    retention::maintain(&mut db, &path, in_the_future).unwrap();
    assert_eq!(daily_count(&db), 0);

    db.execute(
        "INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload)
         VALUES('late','late','playback_end','automatic',?1,?2)",
        params![in_the_future, end.to_string()],
    )
    .unwrap();
    aggregation::aggregate_batch(&mut db).unwrap();
    assert_eq!(daily_count(&db), 0);
    assert_eq!(
        db.query_row(
            "SELECT play_starts,listened_ms,natural_completions FROM track_stats_lifetime",
            [],
            |row| Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?
            )),
        )
        .unwrap(),
        (1, 30000, 1)
    );
}

#[test]
fn preserves_the_verified_backup_when_the_live_history_is_recreated() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let backup = root.path().join("data/listening-aggregates-v2.backup.db");
    let events = root.path().join("data/events.db");
    let timestamp = now();

    catalogue.remember(track(0), "favorite").unwrap();
    log.publish().unwrap();
    log.aggregate().unwrap();
    retention::maintain(&mut log.connect().unwrap(), &backup, timestamp).unwrap();
    let saved = std::fs::read(&backup).unwrap();

    std::fs::rename(&events, events.with_extension("previous.db")).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let mut db = log.connect().unwrap();
    let error = retention::maintain(&mut db, &backup, timestamp + aggregation::DAY_MS).unwrap_err();
    assert!(error.contains("newer events"));
    assert_eq!(std::fs::read(&backup).unwrap(), saved);
    let state = db
        .query_row(
            "SELECT verified_at,raw_pruned_before,maintenance_error FROM aggregation_state",
            [],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(state, (None, 0, error));

    // Sequence numbers are local to one database. Catching up to the old
    // cursor still cannot authorize replacing the only copy of its totals.
    catalogue.remember(track(1), "favorite").unwrap();
    log.publish().unwrap();
    log.aggregate().unwrap();
    let error =
        retention::maintain(&mut db, &backup, timestamp + 2 * aggregation::DAY_MS).unwrap_err();
    assert!(error.contains("different history database"));
    assert_eq!(std::fs::read(&backup).unwrap(), saved);
}

#[test]
fn upgrades_v3_history_and_its_verified_v1_backup_without_resetting_totals() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let path = root.path().join("data/test-backup.db");
    let timestamp = now();
    let log = EventLog::new(root.path()).unwrap();
    log.append(vec![start_event()]).unwrap();
    log.publish().unwrap();
    log.aggregate().unwrap();
    let mut db = log.connect().unwrap();
    retention::maintain(&mut db, &path, timestamp).unwrap();
    db.execute_batch(
        "ALTER TABLE aggregation_state DROP COLUMN history_id;
         ALTER TABLE aggregation_state DROP COLUMN daily_pruned_before;
         DROP INDEX events_playback_session;
         ALTER TABLE events DROP COLUMN playback_session_id;
         PRAGMA user_version=3;",
    )
    .unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "ALTER TABLE aggregation_state DROP COLUMN history_id; PRAGMA user_version=1;",
        )
        .unwrap();
    drop(db);

    let log = EventLog::new(root.path()).unwrap();
    let mut db = log.connect().unwrap();
    let read_state = |db: &Connection| {
        db.query_row(
        "SELECT history_id,cursor,verified_at,play_starts FROM aggregation_state,track_stats_lifetime",
        [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?)),
    ).unwrap()
    };
    let state = read_state(&db);
    assert!(Uuid::parse_str(&state.0).is_ok());
    assert_eq!((state.1, state.2, state.3), (1, timestamp, 1));
    retention::maintain(&mut db, &path, timestamp + 2 * aggregation::DAY_MS).unwrap();
    assert_eq!(read_state(&Connection::open(&path).unwrap()), state);
    assert_eq!(
        read_state(&EventLog::new(root.path()).unwrap().connect().unwrap()),
        state
    );
}

#[test]
fn unreadable_legacy_payloads_do_not_block_valid_history() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let db = log.connect().unwrap();
    let at = now();
    db.execute("INSERT INTO actions VALUES('a','Add','user',?1,3,3)", [at])
        .unwrap();
    for (id, payload) in [
        ("bad", "legacy text"),
        ("null", "null"),
        ("ok", r#"{"youtubeId":"abcdefghij0"}"#),
    ] {
        db.execute(
            "INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload)
            VALUES(?1,'a','collection_add','user',?2,?3)",
            params![id, at, payload],
        )
        .unwrap();
    }
    let details = log.detail("a", None).unwrap();
    assert_eq!(details.len(), 3);
    assert_eq!(details[0].payload["error"], "Unreadable legacy payload");
    assert_eq!(details[1].payload, details[0].payload);
    let upload = log.pending_events("account", 0, 3).unwrap().unwrap();
    let body: Value = serde_json::from_str(&upload.body).unwrap();
    assert_eq!(body["records"].as_array().unwrap().len(), 1);
    assert_eq!(body["records"][0]["event"]["eventId"], "ok");
    assert_eq!(
        db.query_row("SELECT payload FROM events WHERE event_id='bad'", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "legacy text"
    );
}

#[test]
fn sync_backfills_undo_independently_and_handles_out_of_order_delivery() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    catalogue.remember(track(0), "add").unwrap();
    catalogue.remember(track(0), "favorite").unwrap();
    let original = &catalogue.undo_history().unwrap()[0].id;
    catalogue.undo_change(original).unwrap();
    catalogue.remember(track(1), "add").unwrap();
    let (cutoff, ceiling) = log.prepare_transfer().unwrap();
    let at = now();
    log.connect()
        .unwrap()
        .execute("UPDATE events SET occurred_at=?1", [at])
        .unwrap();
    let pending = || log.pending_events("account", cutoff, ceiling).unwrap();
    let ordinary = pending().unwrap();
    assert!(ordinary.name.starts_with("resonance-events-v2-"));
    assert!(!ordinary.body.contains("undoOfActionId"));
    // Simulate an existing v2 client that already uploaded the later addition.
    log.mark_uploaded("account", &ordinary).unwrap();
    let inverse = pending().unwrap();
    assert!(inverse.name.starts_with("resonance-events-v3-"));
    assert!(inverse.body.contains(original));
    assert_eq!(transfer::expired(&inverse.name, at), Some(false));
    assert_eq!(transfer::expired(&inverse.name, at + 1), Some(true));
    assert_eq!(pending().unwrap().name, inverse.name);
    log.mark_uploaded("account", &inverse).unwrap();
    assert!(pending().is_none());

    for batches in [[&ordinary, &inverse], [&inverse, &ordinary]] {
        let peer_root = tempfile::tempdir().unwrap();
        Catalogue::new(peer_root.path()).unwrap();
        let peer = EventLog::new(peer_root.path()).unwrap();
        for batch in batches {
            for _ in 0..2 {
                peer.import_events("account", &batch.name, &batch.body, cutoff)
                    .unwrap();
                peer.project_imports().unwrap();
            }
        }
        let db = peer.connect().unwrap();
        let counts: (i64, i64, i64) = db.query_row(
            "SELECT (SELECT count(*) FROM events), count(*), count(*) FILTER(WHERE scope='favorite')
             FROM track_transitions", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(counts, (4, 2, 0));
        assert!(
            peer.pending_events("account", cutoff, ceiling)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn preserves_the_previous_decay_transition_when_catalogue_action_is_undone() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    catalogue.remember(track(0), "add").unwrap();
    catalogue.remember(track(0), "favorite").unwrap();
    let undo = catalogue.undo_history().unwrap();
    catalogue.undo_change(&undo[0].id).unwrap();
    log.publish().unwrap();
    log.aggregate().unwrap();
    let db = log.connect().unwrap();
    assert_eq!(
        db.query_row("SELECT scope FROM track_transitions", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "collection"
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM track_transitions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn migrates_published_history_in_place_and_indexes_tracks() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let path = root.path().join("data/events.db");
    let legacy = Connection::open(&path).unwrap();
    legacy.execute_batch(
        "CREATE TABLE events(sequence INTEGER PRIMARY KEY,event_id TEXT NOT NULL UNIQUE,
         action_id TEXT NOT NULL,event_type TEXT NOT NULL,origin TEXT NOT NULL,
         occurred_at INTEGER NOT NULL,payload TEXT NOT NULL,schema_version INTEGER NOT NULL DEFAULT 1);
         INSERT INTO events VALUES(6,'legacy','action','collection_add','bootstrap',100,'{\"youtubeId\":\"abcdefghij0\"}',1);
         INSERT INTO events VALUES(7,'malformed','other','queue_reset','user',101,'legacy text',1);
         INSERT INTO events VALUES(8,'global','other','queue_shuffle_toggle','user',102,'{\"enabled\":true}',1);",
    ).unwrap();
    drop(legacy);

    for _ in 0..2 {
        let log = EventLog::new(root.path()).unwrap();
        let db = log.connect().unwrap();
        assert_eq!(
            db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            schema::VERSION
        );
        let sql = "SELECT sequence,event_id,action_id,event_type,origin,occurred_at,payload,schema_version
                   FROM events WHERE youtube_id=?1 AND occurred_at>=?2 ORDER BY occurred_at,sequence";
        let event = db
            .query_row(sql, params!["abcdefghij0", 0], read_event)
            .unwrap();
        assert_eq!(
            (
                event.sequence,
                event.event_id.as_str(),
                event.schema_version
            ),
            (6, "legacy", 1)
        );
        let plan: String = db
            .query_row(
                &format!("EXPLAIN QUERY PLAN {sql}"),
                params!["abcdefghij0", 0],
                |row| row.get(3),
            )
            .unwrap();
        assert!(plan.contains("events_track_time"), "{plan}");
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM events WHERE youtube_id IS NULL",
                [],
                |row| row.get::<_, u32>(0)
            )
            .unwrap(),
            2
        );
    }
    let db = Connection::open(path).unwrap();
    let future_version = schema::VERSION + 1;
    db.pragma_update(None, "journal_mode", "DELETE").unwrap();
    db.pragma_update(None, "user_version", future_version)
        .unwrap();
    assert!(EventLog::new(root.path()).is_err());
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        future_version
    );
    assert_eq!(
        db.pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0))
            .unwrap(),
        "delete"
    );
}

#[test]
fn upgrade_legacy_outbox_preserves_pending_events_and_recovers_playback() {
    let root = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    catalogue.remember(track(0), "favorite").unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let legacy = start_event();
    let legacy_event_id = legacy.event_id.clone();
    let legacy_action_id = legacy.action_id.clone();
    log.append(vec![legacy]).unwrap();
    log.catalogue
        .connect()
        .unwrap()
        .execute_batch("ALTER TABLE event_outbox DROP COLUMN action_origin")
        .unwrap();
    drop(log);
    drop(catalogue);

    for _ in 0..2 {
        Catalogue::new(root.path()).unwrap();
        EventLog::new(root.path())
            .unwrap()
            .close_sessions("interrupted")
            .unwrap();
    }

    let log = EventLog::new(root.path()).unwrap();
    let mut event = start_event();
    event.event_type = "queue_add".into();
    event.origin = "automatic".into();
    event.label = "Add to queue".into();
    event.payload = json!({"youtubeId":"abcdefghij0","queueId":"queue","queueEntryId":"entry",
        "index":0,"source":"up_next"});
    let action_id = event.action_id.clone();
    log.append(vec![event]).unwrap();

    let actions = log.actions(None).unwrap();
    assert_eq!(actions.len(), 4);
    assert_eq!(actions[0].action_id, action_id);
    assert_eq!(actions[0].origin, "user");
    assert_eq!(log.detail(&action_id, None).unwrap()[0].origin, "automatic");
    let recovered = log.detail(&actions[1].action_id, None).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].event_type, "playback_end");
    assert_eq!(recovered[0].payload["reason"], "interrupted");
    assert_eq!(actions[2].action_id, legacy_action_id);
    assert_eq!(actions[2].origin, "user");
    let playback = log.detail(&legacy_action_id, None).unwrap();
    assert_eq!(playback.len(), 1);
    assert_eq!(playback[0].event_id, legacy_event_id);
    let membership = log.detail(&actions[3].action_id, None).unwrap();
    assert_eq!(membership.len(), 2);
    assert_eq!(membership[0].event_type, "collection_add");
    assert_eq!(membership[1].event_type, "favorite_add");
    assert_eq!(log.publish().unwrap(), 0);
}

#[test]
fn invalid_drafts_do_not_block_valid_events_or_forge_catalogue_changes() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let event_id = Uuid::new_v4().to_string();
    let action_id = Uuid::new_v4().to_string();
    for _ in 0..2 {
        let mut wrong_type = start_event();
        wrong_type.payload["startPositionMs"] = json!(-1);
        let mut valid = start_event();
        valid.event_id.clone_from(&event_id);
        valid.action_id.clone_from(&action_id);
        let mut forged = start_event();
        forged.event_type = "collection_add".into();
        forged.payload = json!({"youtubeId":"abcdefghij0"});
        assert_eq!(
            log.append(vec![wrong_type, valid, forged]).unwrap(),
            vec![0, 2]
        );
        assert_eq!(log.publish().unwrap(), 1);
    }
    let events = log.detail(&action_id, None).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_id, event_id);
}

#[test]
fn retired_seek_event_is_readable_but_not_accepted_from_the_player() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let mut seek = start_event();
    seek.event_type = "playback_seek".into();
    seek.payload = json!({"youtubeId":"abcdefghij0","queueId":"queue","queueEntryId":"entry",
        "playbackSessionId":"session","fromPositionMs":1000,"toPositionMs":6000});
    let id = seek.action_id.clone();
    let mut retry = start_event();
    retry.event_type.clone_from(&seek.event_type);
    retry.payload = seek.payload.clone();
    assert_eq!(log.append(vec![retry]).unwrap(), [0]);

    // A previous release already committed this draft to the durable outbox.
    log.stage(vec![seek]).unwrap();
    let events = log.detail(&id, None).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "playback_seek");
    assert_eq!(events[0].payload["toPositionMs"], 6000);
}

#[test]
fn export_includes_pending_history_and_excludes_open_session_state() {
    let root = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let catalogue = Catalogue::new(root.path()).unwrap();
    catalogue.remember(track(0), "favorite").unwrap();
    let log = EventLog::new(root.path()).unwrap();
    log.append(vec![start_event()]).unwrap();

    let path = output.path().join("events #1.sqlite");
    log.export(&path).unwrap();
    let db = Connection::open(path).unwrap();
    let count = |table| {
        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get::<_, u32>(0)
        })
    };
    assert_eq!(count("events").unwrap(), 3);
    assert_eq!(count("actions").unwrap(), 2);
    assert!(count("active_playback").is_err());
    assert!(count("tracks").is_err());
    assert_eq!(log.publish().unwrap(), 0);
    assert!(log.export(&root.path().join("data/events.db")).is_err());
}
#[test]
fn pending_events_retry_and_recover_open_session_exactly_once() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let draft = start_event();
    let action_id = draft.action_id.clone();
    log.append(vec![draft]).unwrap();
    // Simulate a publication failure and keep the durable outbox intact.
    let published = log.connect().unwrap();
    published.execute_batch("CREATE TRIGGER stop_publish BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'test failure'); END;").unwrap();
    assert!(log.publish().is_err());
    published
        .execute_batch("DROP TRIGGER stop_publish")
        .unwrap();
    // Replaying after destination commit is safe, even if source acknowledgement was lost.
    let outbox = log.catalogue.connect().unwrap();
    outbox
        .execute_batch("CREATE TABLE copied AS SELECT * FROM event_outbox;")
        .unwrap();
    log.checkpoint("session", 6789, 5789).unwrap();
    outbox
        .execute_batch("INSERT INTO event_outbox SELECT * FROM copied; DROP TABLE copied;")
        .unwrap();
    drop(log);
    let log = EventLog::new(root.path()).unwrap();
    log.close_sessions("interrupted").unwrap();
    log.close_sessions("interrupted").unwrap();
    let actions = log.actions(None).unwrap();
    assert_eq!(actions.len(), 2);
    assert_eq!(log.detail(&action_id, None).unwrap().len(), 1);
    let recovered = log.detail(&actions[0].action_id, None).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].payload["reason"], "interrupted");
    assert_eq!(recovered[0].payload["endPositionMs"], 6789);
    assert_eq!(recovered[0].payload["playedMs"], 5789);

    let peer_root = tempfile::tempdir().unwrap();
    Catalogue::new(peer_root.path()).unwrap();
    let peer = EventLog::new(peer_root.path()).unwrap();
    let (cutoff, ceiling) = log.prepare_transfer().unwrap();
    while let Some(batch) = log.pending_events("account", cutoff, ceiling).unwrap() {
        peer.import_events("account", &batch.name, &batch.body, cutoff)
            .unwrap();
        log.mark_uploaded("account", &batch).unwrap();
    }
    assert_eq!(peer.actions(None).unwrap().len(), 2);
    assert!(!payload::valid("playback_end", &recovered[0].payload));
}

#[test]
fn checkpoint_reaches_playback_start_behind_a_full_publication_batch() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let source = log.catalogue.connect().unwrap();
    source
        .execute(
            "WITH RECURSIVE batch(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM batch WHERE n<?1)
         INSERT INTO event_outbox(event_id,action_id,label,origin,event_type,occurred_at,payload)
         SELECT 'queue-'||n,'queue-action','Reset queue','user','queue_reset',?2,'{}' FROM batch",
            params![TRANSFER_LIMIT, now()],
        )
        .unwrap();
    let start = start_event();
    let start_action = start.action_id.clone();
    let mut trailing = start_event();
    trailing.event_type = "queue_reset".into();
    trailing.payload = json!({"queueId":"another-queue","reason":"cleared"});
    let trailing_action = trailing.action_id.clone();
    assert!(log.append(vec![start, trailing]).unwrap().is_empty());

    log.checkpoint("session", 9000, 8000).unwrap();
    assert_eq!(
        source
            .query_row("SELECT action_id FROM event_outbox", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        trailing_action
    );
    log.close_sessions("interrupted").unwrap();
    let actions = log.actions(None).unwrap();
    assert_eq!(actions[1].action_id, trailing_action);
    assert_eq!(actions[2].action_id, start_action);
    let recovered = log.detail(&actions[0].action_id, None).unwrap();
    assert_eq!(recovered[0].payload["endPositionMs"], 9000);
    assert_eq!(recovered[0].payload["playedMs"], 8000);
}

#[test]
fn out_of_order_events_use_the_start_identity_and_do_not_reopen_ended_sessions() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    let end = |entry| {
        let mut event = start_event();
        event.event_type = "playback_end".into();
        event.payload = json!({"youtubeId":"abcdefghij0","queueId":"queue","queueEntryId":entry,
            "playbackSessionId":"session","endPositionMs":30000,"playedMs":27000,"reason":"completed"});
        event
    };
    let matching = end("entry");
    log.append(vec![end("wrong-entry")]).unwrap();
    log.publish().unwrap();
    log.aggregate().unwrap();
    // A conflicting end must not occupy the session before its start arrives.
    log.append(vec![matching, start_event()]).unwrap();
    log.publish().unwrap();
    log.aggregate().unwrap();
    log.append(vec![start_event()]).unwrap();
    log.publish().unwrap();
    log.aggregate().unwrap();
    log.close_sessions("interrupted").unwrap();

    let db = log.connect().unwrap();
    assert_eq!(
        db.query_row("SELECT entry_id FROM playback_session_state", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "entry"
    );
    assert_eq!(
        db.query_row(
            "SELECT play_starts,listened_ms,natural_completions FROM track_stats_lifetime",
            [],
            |row| Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?
            )),
        )
        .unwrap(),
        (1, 27000, 1)
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM events", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        4
    );

    let mut next = start_event();
    next.payload["playbackSessionId"] = json!("next-session");
    let mut conflicting = end("wrong-entry");
    conflicting.payload["playbackSessionId"] = json!("next-session");
    log.append(vec![next, conflicting]).unwrap();
    log.publish().unwrap();
    log.checkpoint("next-session", 12000, 11000).unwrap();
    log.close_sessions("interrupted").unwrap();
    let recovery = log
        .detail(&log.actions(None).unwrap()[0].action_id, None)
        .unwrap();
    assert_eq!(recovery[0].payload["playedMs"], 11000);
    assert_eq!(recovery[0].payload["queueEntryId"], "entry");
}

#[test]
fn migration_repairs_retained_starts_blocked_by_a_legacy_orphan() {
    let root = tempfile::tempdir().unwrap();
    Catalogue::new(root.path()).unwrap();
    let log = EventLog::new(root.path()).unwrap();
    assert!(log.append(vec![start_event()]).unwrap().is_empty());
    log.publish().unwrap();
    let db = log.connect().unwrap();
    db.execute_batch(
        "DROP INDEX events_playback_session;
         ALTER TABLE events DROP COLUMN playback_session_id;
         INSERT INTO playback_session_state(session_id,youtube_id,queue_id,entry_id,ended,played_ms)
         VALUES('session','abcdefghij0','queue','wrong-entry','skipped',2500);
         UPDATE aggregation_state SET cursor=1;
         PRAGMA user_version=5;",
    )
    .unwrap();
    drop(db);

    for _ in 0..2 {
        let log = EventLog::new(root.path()).unwrap();
        let db = log.connect().unwrap();
        assert_eq!(
            db.query_row(
                "SELECT entry_id,ended FROM playback_session_state",
                [],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .unwrap(),
            ("entry".into(), None)
        );
        assert_eq!(
            db.query_row(
                "SELECT cursor,play_starts,listened_ms FROM aggregation_state,track_stats_lifetime",
                [],
                |row| Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?
                )),
            )
            .unwrap(),
            (1, 1, 0)
        );
    }
}
