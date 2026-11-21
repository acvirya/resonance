use serde_json::json;
use tauri_app_lib::{
    library::{Library, Query},
    metadata_ai::{Category, Failure, Outcome, Proposal, Usage},
    models::Track,
};

const SONG: &str = "abcdefghijk";
const OTHER: &str = "lmnopqrstuv";
const PLAYBACK: &str = "zyxwvutsrqp";

#[test]
fn video_metadata_approval_indexes_language_variants_and_keeps_manual_album() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    let mut incomplete = missing_title(SONG);
    incomplete.artist = None;
    db.configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    db.remember(incomplete, "add").unwrap();
    db.edit_metadata(
        SONG,
        serde_json::from_value(json!({"album": "My album"})).unwrap(),
    )
    .unwrap();
    let work = db.claim_metadata().unwrap().unwrap();
    let mut outcome = success();
    let proposal = outcome.result.as_mut().ok().unwrap();
    proposal.video_only = true;
    proposal.recording_validated = false;
    proposal.fields = serde_json::from_value(json!({
        "title": "致川流的无名诗",
        "alternativeTitles": [], "alternativeAlbumTitles": [],
        "titles": [
            {"textLanguage": "Chinese", "name": "致川流的无名诗"},
            {"textLanguage": "Latin", "name": "Carmen Anonymum ad Flumen"}
        ],
        "artists": [{"name": "Akie 秋绘", "role": "credited"}],
        "contextDescription": "An original song about growth."
    }))
    .unwrap();
    db.finish_metadata(&work, &db.metadata_configuration().unwrap(), &outcome)
        .unwrap();
    db.approve_metadata_with_edits(
        SONG,
        &work.token,
        false,
        serde_json::from_value(json!({
            "titles": [
                {"textLanguage": "Chinese", "name": "致川流的无名诗"},
                {"textLanguage": "Latin", "name": "Carmen Anonymum"}
            ],
            "contextDescription": "Reviewed context."
        }))
        .unwrap(),
    )
    .unwrap();
    drop(db);

    let db = Library::new(root.path()).unwrap();
    let saved = db.get(SONG).unwrap().unwrap();
    assert_eq!(saved.title, "致川流的无名诗");
    assert_eq!(saved.artist.as_deref(), Some("Akie 秋绘"));
    assert_eq!(saved.album.as_deref(), Some("My album"));
    let metadata = serde_json::to_value(saved.metadata).unwrap();
    assert_eq!(
        metadata["overrides"]["contextDescription"],
        "Reviewed context."
    );
    assert_eq!(
        metadata["ai"]["proposal"]["fields"]["contextDescription"],
        "An original song about growth."
    );
    let search = |term: &str| {
        db.query(Query {
            scope: Some("library".into()),
            search: Some(term.into()),
            ..Query::default()
        })
        .unwrap()
        .total
    };
    assert_eq!(search("Carmen Anonymum"), 1);
    assert_eq!(search("Flumen"), 0);
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    assert_eq!(search("Carmen Anonymum"), 0);
    let review = db.metadata_jobs(Category::Confirmation, "", 0).unwrap();
    assert_eq!(review.total, 1);
    assert!(review.items[0].proposal.as_ref().unwrap().video_only);
}

#[test]
fn claim_provenance_survives_approval_reopen_and_undo() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    db.remember(track(SONG), "add").unwrap();
    db.enqueue_metadata(SONG, false).unwrap();
    let work = db.claim_metadata().unwrap().unwrap();
    let mut outcome = success();
    let mut proposal = serde_json::to_value(outcome.result.as_ref().ok().unwrap()).unwrap();
    proposal["fields"]["album"] = json!("AI release");
    proposal["fields"]["releaseType"] = json!("ep");
    proposal["recording"] = json!({"matched":true,"sources":{"1":{"relationship":"exact_recording","relation":"linkedRelease"}}});
    proposal["provenance"] = json!({
        "artists":{"status":"verified","partial":true,"claims":[
            {"value":{"name":"Performer","role":"vocal"},"status":"verified","sources":[1],
             "aliases":[{"value":"Vocal alias","status":"verified","sources":[1]}]}
        ]}
    });
    outcome.result = Ok(serde_json::from_value(proposal.clone()).unwrap());
    db.finish_metadata(&work, &db.metadata_configuration().unwrap(), &outcome)
        .unwrap();
    db.approve_metadata(SONG, &work.token, false).unwrap();
    drop(db);

    let db = Library::new(root.path()).unwrap();
    let record = db.get(SONG).unwrap().unwrap();
    assert_eq!(record.artist.as_deref(), Some("Performer"));
    assert_eq!(record.album.as_deref(), Some("AI release"));
    let applied = serde_json::to_value(record.metadata.unwrap().ai.unwrap().proposal).unwrap();
    assert_eq!(applied["provenance"], proposal["provenance"]);
    assert_eq!(applied["recording"], proposal["recording"]);
    assert_eq!(applied["sources"][0]["text"], "");
    assert_eq!(applied["fields"]["releaseType"], "ep");

    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    let review = db.metadata_jobs(Category::Confirmation, "", 0).unwrap();
    let restored = serde_json::to_value(&review.items[0].proposal).unwrap();
    assert_eq!(restored["provenance"], proposal["provenance"]);
    assert_eq!(restored["sources"][0]["text"], "Excerpt");
}

#[test]
fn review_combines_manual_overrides_with_evidence_and_undo_restores_previous_values() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    let edits = |value| serde_json::from_value(value).unwrap();
    assert!(
        db.edit_metadata(SONG, edits(json!({"releaseYear": 1987})))
            .is_err()
    );
    db.remember(track(SONG), "add").unwrap();
    assert!(
        db.edit_metadata(SONG, edits(json!({"rawTitle": "forbidden"})))
            .is_err()
    );
    assert!(
        db.edit_metadata(SONG, edits(json!({"releaseYear": 2})))
            .is_err()
    );
    db.edit_metadata(SONG, edits(json!({
        "versionLabel": "Live", "alternativeTitles": ["Personal alias"],
        "artists": [{"name": "Official Producer", "aliases": ["Artist Alias"], "role": "credited"}],
        "artistGroups": ["Side project"], "album": null, "alternativeAlbumTitles": ["Album alias"],
        "releaseYear": 1987, "isCover": false, "isInstrumental": true
    }))).unwrap();
    db.enqueue_metadata(SONG, false).unwrap();
    let work = db.claim_metadata().unwrap().unwrap();
    db.finish_metadata(&work, &db.metadata_configuration().unwrap(), &success())
        .unwrap();
    assert!(
        db.approve_metadata_with_edits(
            SONG,
            &work.token,
            false,
            edits(json!({"unrecognized": true}))
        )
        .is_err()
    );
    db.approve_metadata_with_edits(SONG, &work.token, false, edits(json!({
        "title": "Reviewed title", "releaseYear": 1988, "alternativeTitles": [], "isInstrumental": null
    }))).unwrap();
    let saved = db.get(SONG).unwrap().unwrap();
    assert_eq!(saved.artist.as_deref(), Some("Official Producer"));
    assert_eq!(saved.raw_title.as_deref(), Some("Official lookup title"));
    assert_eq!(saved.title, "Reviewed title");
    assert_eq!(saved.album, None);
    let metadata = serde_json::to_value(saved.metadata).unwrap();
    assert_eq!(metadata["manual"]["title"], true);
    assert_eq!(metadata["ai"]["proposal"]["fields"]["releaseYear"], 2021);
    assert_eq!(metadata["overrides"]["releaseYear"], 1988);
    assert_eq!(
        metadata["overrides"]["isInstrumental"],
        serde_json::Value::Null
    );
    assert_eq!(metadata["overrides"]["isCover"], false);
    let search = |term: &str| {
        db.query(Query {
            scope: Some("library".into()),
            search: Some(term.into()),
            ..Query::default()
        })
        .unwrap()
        .total
    };
    assert_eq!(search("Artist Alias"), 1);
    assert_eq!(search("Side project"), 1);
    assert_eq!(search("Personal alias"), 0);
    assert_eq!(search("Searchable alias"), 0);
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    assert_eq!(search("Personal alias"), 1);
    assert_eq!(
        db.metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        1
    );
}

fn track(id: &str) -> Track {
    serde_json::from_value(json!({
        "id": format!("youtube:{id}"), "youtubeId": id, "source": "youtube",
        "title": "Music title", "rawTitle": "Official lookup title", "artist": "Source artist",
        "album": "Source album", "musicMetadata": true, "duration": 240,
    }))
    .unwrap()
}

fn missing_title(id: &str) -> Track {
    let mut track = track(id);
    track.music_title_available = Some(false);
    track
}

fn success() -> Outcome {
    let proposal: Proposal = serde_json::from_value(json!({
        "uncertain": false, "recordingValidated": true,
        "fields": {
            "title": "AI title", "alternativeTitles": ["Searchable alias"], "versionLabel": null,
            "artists": [{"name":"Performer","aliases":["Vocal alias"],"role":"vocal"}],
            "artistGroups": ["Credited group"], "album": null, "alternativeAlbumTitles": [],
            "releaseYear": 2021, "isCover": false, "isInstrumental": false,
        },
        "evidence": {"title":[1], "releaseYear":[1]},
        "sources": [{"id":1,"url":"https://example.org/release","title":"Official release","text":"Excerpt"}],
    })).unwrap();
    Outcome {
        usage: Usage {
            prompt_tokens: 100,
            completion_tokens: 20,
            cached_tokens: 10,
            cost: Some(0.0001),
            tavily_credits: 1,
        },
        result: Ok(proposal),
    }
}

#[test]
fn legacy_pending_suggestion_is_checked_when_opened_and_approved() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    db.remember(track(SONG), "add").unwrap();
    db.enqueue_metadata(SONG, true).unwrap();
    let work = db.claim_metadata().unwrap().unwrap();
    let mut outcome = success();
    let proposal = outcome.result.as_mut().ok().unwrap();
    proposal.recording_validated = false;
    proposal.sources = serde_json::from_value(json!([
        {"id":1, "url":format!("https://youtu.be/{SONG}"), "title":"AI title", "text":"Vocals: Target singer."},
        {"id":2, "url":format!("https://youtu.be/{OTHER}"), "title":"Alternate recording", "text":"Lead vocals: Performer."}
    ])).unwrap();
    proposal.evidence.insert("artists".into(), vec![1, 2]);
    db.finish_metadata(&work, &db.metadata_configuration().unwrap(), &outcome)
        .unwrap();

    let pending = db.metadata_jobs(Category::Confirmation, "", 0).unwrap();
    let review = pending.items[0].proposal.as_ref().unwrap();
    assert!(review.uncertain);
    assert!(!review.recording_validated);
    assert!(review.fields.artists.is_none());
    assert_eq!(review.fields.title.as_deref(), Some("AI title"));

    db.approve_metadata(SONG, &work.token, true).unwrap();
    let applied = db.get(SONG).unwrap().unwrap();
    assert_eq!(applied.artist.as_deref(), Some("Source artist"));
    assert_eq!(applied.title, "AI title");
    assert!(
        applied
            .metadata
            .unwrap()
            .ai
            .unwrap()
            .proposal
            .fields
            .artists
            .is_none()
    );
}

#[test]
fn version_six_upgrades_playback_and_extraction_without_losing_metadata_jobs() {
    for preview in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let db = Library::new(root.path()).unwrap();
        db.remember(track(SONG), "add").unwrap();
        db.remember(missing_title(OTHER), "add").unwrap();
        db.enqueue_metadata(SONG, false).unwrap();
        let request = db.claim_metadata().unwrap().unwrap();
        let config = db.metadata_configuration().unwrap();
        db.finish_metadata(&request, &config, &success()).unwrap();
        db.configure_metadata(|config| config.auto_extract = true)
            .unwrap();
        let path = root.path().join("data/local.db");
        let sql = rusqlite::Connection::open(&path).unwrap();
        sql.execute_batch("PRAGMA user_version=6;").unwrap();
        if preview {
            let schema = include_str!("../src/metadata_ai/schema.sql")
                .replace("\r\n", "\n")
                .replace(
                    "created INTEGER NOT NULL,\n    manual",
                    "created INTEGER NOT NULL,\n    generation INTEGER NOT NULL,\n    manual",
                )
                .replace(
                    "coalesce(t.json -> '$.metadata.overrides.artists', t.json -> '$.metadata.ai.proposal.fields.artists')) a,",
                    "json,'$.metadata.ai.proposal.fields.artists') a,",
                )
                .replace(
                    "token,created)\n    VALUES(NEW.youtube_id,lower(hex(randomblob(16))),unixepoch()*1000)",
                    "token,created,generation)\n    VALUES(NEW.youtube_id,lower(hex(randomblob(16))),unixepoch()*1000,NEW.generation)",
                );
            sql.execute_batch(
                "DROP TRIGGER metadata_member_insert;
                 DROP TRIGGER metadata_member_update;
                 DROP TRIGGER metadata_member_remove;
                 DROP TRIGGER metadata_complete_update;
                 DROP VIEW metadata_incomplete_tracks;
                 DROP TRIGGER tracks_insert;
                 DROP TRIGGER tracks_update;
                 DROP VIEW searchable_tracks;
                 DROP INDEX metadata_jobs_ready;
                 ALTER TABLE metadata_jobs RENAME TO preview_jobs;",
            )
            .unwrap();
            sql.execute_batch(&schema).unwrap();
            sql.execute_batch(
                "INSERT INTO metadata_jobs(youtube_id,token,created,generation,manual,replace_edits,status,due,attempt,proposal,error)
                 SELECT youtube_id,token,created,0,manual,replace_edits,status,due,attempt,proposal,error FROM preview_jobs;
                 DROP TABLE preview_jobs;
                 INSERT INTO settings VALUES('metadata_seed_cursor','lmnopqrstuv'),('metadata_seed_done','1');",
            )
            .unwrap();
            assert!(
                db.remember(missing_title(PLAYBACK), "recent")
                    .unwrap_err()
                    .contains("ambiguous column name: json")
            );
            assert!(
                db.enqueue_metadata(OTHER, true)
                    .unwrap_err()
                    .contains("metadata_jobs.generation")
            );
        }
        drop(sql);
        drop(db);

        let db = Library::new(root.path()).unwrap();
        assert!(db.metadata_configuration().unwrap().auto_extract);
        assert_eq!(db.seed_metadata_jobs().unwrap(), Some(1));
        assert_eq!(db.metadata_jobs(Category::Queue, "", 0).unwrap().total, 1);
        db.remember(missing_title(PLAYBACK), "recent").unwrap();
        db.remember(missing_title(PLAYBACK), "add").unwrap();
        assert_eq!(db.metadata_jobs(Category::Queue, "", 0).unwrap().total, 2);
        db.enqueue_metadata(PLAYBACK, true).unwrap();
        let manual = db.claim_metadata().unwrap().unwrap();
        assert_eq!(manual.track.youtube_id.as_deref(), Some(PLAYBACK));

        db.approve_metadata(SONG, &request.token, false).unwrap();
        assert_eq!(db.get(SONG).unwrap().unwrap().title, "AI title");
        assert_eq!(db.metadata_usage(None, 0).unwrap().total, 1);
        let backups = db.local_backups().unwrap();
        let snapshot = backups.iter().find(|b| b.kind == "pre-migration").unwrap();
        assert!(snapshot.path.contains("-v6-"));
        assert_eq!(
            rusqlite::Connection::open(&path)
                .unwrap()
                .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            9
        );
    }
}

#[test]
fn missing_music_metadata_queues_with_opt_in_and_recovers_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    db.remember(missing_title(SONG), "add").unwrap();
    db.remember(track("completed__"), "add").unwrap();
    db.remember(missing_title(OTHER), "recent").unwrap();
    assert!(db.enqueue_metadata(OTHER, true).is_err());
    assert_eq!(db.seed_metadata_jobs().unwrap(), None);
    assert!(db.claim_metadata().unwrap().is_none());

    db.configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    assert_eq!(db.seed_metadata_jobs().unwrap(), Some(1));
    assert_eq!(
        db.metadata_jobs(Category::Queue, "lookup", 0)
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        db.metadata_jobs(Category::Queue, "Music", 0).unwrap().total,
        1
    );
    db.remember(missing_title(OTHER), "add").unwrap();
    assert_eq!(db.metadata_jobs(Category::Queue, "", 0).unwrap().total, 2);

    let claimed = db.claim_metadata().unwrap().unwrap();
    assert_eq!(claimed.input_title, "Official lookup title");
    drop(db);

    let db = Library::new(root.path()).unwrap();
    db.recover_metadata_jobs().unwrap();
    db.configure_metadata(|config| config.auto_extract = false)
        .unwrap();
    assert!(db.claim_metadata().unwrap().is_none());
    db.enqueue_metadata(SONG, true).unwrap();
    let manual = db.claim_metadata().unwrap().unwrap();
    assert_eq!(manual.track.youtube_id.as_deref(), Some(SONG));
    assert_eq!(manual.attempt, 1);
    assert!(db.claim_metadata().unwrap().is_none());
}

#[test]
fn migration_prunes_old_automatic_jobs_and_preserves_manual_queue_entries() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    db.remember(track(SONG), "add").unwrap();
    db.remember(track(OTHER), "add").unwrap();
    db.remember(missing_title(PLAYBACK), "add").unwrap();
    db.configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    db.enqueue_metadata(OTHER, true).unwrap();
    drop(db);
    let path = root.path().join("data/local.db");
    let sql = rusqlite::Connection::open(&path).unwrap();
    sql.execute(
        "INSERT INTO metadata_jobs(youtube_id,token,created,status) VALUES(?1,'legacy',0,'running')",
        [SONG],
    )
    .unwrap();
    sql.execute_batch(
        "INSERT INTO settings(key,value) VALUES('metadata_seed_done','1'); PRAGMA user_version=8;",
    )
    .unwrap();
    drop(sql);

    let db = Library::new(root.path()).unwrap();
    assert_eq!(db.seed_metadata_jobs().unwrap(), Some(1));
    let pending = db.metadata_jobs(Category::Queue, "", 0).unwrap();
    assert_eq!(pending.total, 2);
    assert!(
        pending
            .items
            .iter()
            .any(|item| { item.track.youtube_id.as_deref() == Some(OTHER) && item.replace_edits })
    );
    assert!(
        pending.items.iter().any(|item| {
            item.track.youtube_id.as_deref() == Some(PLAYBACK) && !item.replace_edits
        })
    );
    assert!(db.get(SONG).unwrap().unwrap().in_library);
}

#[test]
fn approval_preserves_or_replaces_manual_values_and_remains_undoable_and_searchable() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(&root.path().join("profile")).unwrap();
    db.remember(track(SONG), "add").unwrap();
    let mut personal = db.get(SONG).unwrap().unwrap();
    personal.title = "User title".into();
    personal.album = Some("Personal album".into());
    db.remember(personal, "metadata").unwrap();
    let configuration = db.metadata_configuration().unwrap();

    db.enqueue_metadata(SONG, false).unwrap();
    let request = db.claim_metadata().unwrap().unwrap();
    db.finish_metadata(&request, &configuration, &success())
        .unwrap();
    assert_eq!(db.get(SONG).unwrap().unwrap().title, "User title");
    assert_eq!(
        db.metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        1
    );
    assert!(db.approve_metadata(SONG, &request.token, true).is_err());
    db.approve_metadata(SONG, &request.token, false).unwrap();
    let applied = db.get(SONG).unwrap().unwrap();
    assert_eq!(applied.title, "User title");
    assert_eq!(applied.artist.as_deref(), Some("Performer"));
    assert_eq!(applied.album.as_deref(), Some("Personal album"));
    assert_eq!(
        db.metadata_jobs(Category::Extracted, "vocal alias", 0)
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        db.metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        0
    );
    let query_alias = |db: &Library| {
        db.query(Query {
            scope: Some("library".into()),
            search: Some("Searchable alias".into()),
            ..Query::default()
        })
        .unwrap()
        .total
    };
    assert_eq!(query_alias(&db), 1);
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    assert_eq!(query_alias(&db), 0);
    assert_eq!(
        db.metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        1
    );

    db.enqueue_metadata(SONG, true).unwrap();
    let replace = db.claim_metadata().unwrap().unwrap();
    assert_ne!(replace.token, request.token);
    db.finish_metadata(&replace, &configuration, &success())
        .unwrap();
    assert!(db.approve_metadata(SONG, &request.token, true).is_err());
    assert!(db.approve_metadata(SONG, &replace.token, false).is_err());
    db.approve_metadata(SONG, &replace.token, true).unwrap();
    let applied = db.get(SONG).unwrap().unwrap();
    assert_eq!(applied.title, "AI title");
    assert_eq!(applied.album.as_deref(), Some("Source album"));
    assert_eq!(applied.raw_title.as_deref(), Some("Official lookup title"));
    assert_eq!(applied.artist.as_deref(), Some("Performer"));
    let metadata = serde_json::to_value(applied.metadata).unwrap();
    assert_eq!(
        metadata["manual"],
        json!({"title": false, "artist": false, "album": false})
    );
    assert_eq!(metadata["ai"]["proposal"]["fields"]["releaseYear"], 2021);
    assert_eq!(metadata["ai"]["proposal"]["sources"][0]["text"], "");
    let usage = db.metadata_usage(Some(SONG), 0).unwrap();
    assert_eq!(usage.total, 2);
    assert_eq!(usage.totals.prompt_tokens, 200);
    assert_eq!(usage.totals.tavily_credits, 2);

    let backup = root.path().join("catalogue.json");
    db.export_catalogue(&backup).unwrap();
    let restored = Library::new(&root.path().join("restored")).unwrap();
    restored.import_catalogue(&backup).unwrap();
    assert_eq!(query_alias(&restored), 1);
    assert_eq!(
        restored
            .metadata_jobs(Category::Extracted, "", 0)
            .unwrap()
            .total,
        1
    );
    assert_eq!(restored.metadata_usage(None, 0).unwrap().total, 0);
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    let previous = db.get(SONG).unwrap().unwrap();
    assert_eq!(previous.title, "User title");
    assert_eq!(previous.album.as_deref(), Some("Personal album"));
}

#[test]
fn retries_are_bounded_and_removed_members_cannot_receive_stale_results() {
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    db.remember(track(SONG), "add").unwrap();
    db.enqueue_metadata(SONG, false).unwrap();
    let configuration = db.metadata_configuration().unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    let failure = Outcome {
        usage: Usage::default(),
        result: Err(Failure {
            message: "Offline".into(),
            retry: true,
            pause: false,
            retry_after: None,
        }),
    };
    for attempt in 1..=3 {
        let work = db.claim_metadata().unwrap().unwrap();
        assert_eq!(work.attempt, attempt);
        db.finish_metadata(&work, &configuration, &failure).unwrap();
        assert!(db.claim_metadata().unwrap().is_none());
        sql.execute("UPDATE metadata_jobs SET due=0", []).unwrap();
    }
    assert_eq!(
        db.metadata_jobs(Category::Queue, "", 0).unwrap().items[0].status,
        "failed"
    );
    assert!(db.claim_metadata().unwrap().is_none());
    db.enqueue_metadata(SONG, false).unwrap();
    let old = db.claim_metadata().unwrap().unwrap();
    db.remove(SONG).unwrap();
    db.remember(track(SONG), "add").unwrap();
    db.enqueue_metadata(SONG, false).unwrap();
    db.finish_metadata(&old, &configuration, &success())
        .unwrap();
    assert_eq!(
        db.metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        0
    );
    assert_eq!(db.metadata_jobs(Category::Queue, "", 0).unwrap().total, 1);
    let usage = serde_json::to_value(db.metadata_usage(None, 0).unwrap()).unwrap();
    assert_eq!(usage["total"], 4);
    assert_eq!(usage["items"][0]["status"], "discarded");
    assert_eq!(usage["totals"]["tavilyCredits"], 1);
}

#[test]
fn provider_cooldown_survives_restart_and_reuses_the_same_job() {
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    let db = Library::new(root.path()).unwrap();
    db.remember(track(SONG), "add").unwrap();
    db.remember(track("12345678901"), "add").unwrap();
    db.enqueue_metadata(SONG, false).unwrap();
    let work = db.claim_metadata().unwrap().unwrap();
    db.enqueue_metadata("12345678901", false).unwrap();
    let failure = Outcome {
        usage: Usage::default(),
        result: Err(Failure {
            message: "OpenRouter rate limit".into(),
            retry: true,
            pause: false,
            retry_after: Some(Duration::from_secs(120)),
        }),
    };
    db.finish_metadata(&work, &db.metadata_configuration().unwrap(), &failure)
        .unwrap();
    let retry_at = db.metadata_retry_at().unwrap().unwrap();
    assert!(!db.has_due_metadata().unwrap());
    assert!(db.claim_metadata().unwrap().is_none());
    drop(db);

    let db = Library::new(root.path()).unwrap();
    db.recover_metadata_jobs().unwrap();
    assert_eq!(db.metadata_retry_at().unwrap(), Some(retry_at));
    let jobs = db.metadata_jobs(Category::Queue, "", 0).unwrap();
    assert_eq!(jobs.total, 2);
    let deferred = jobs
        .items
        .iter()
        .find(|job| job.token.as_ref() == Some(&work.token))
        .unwrap();
    assert_eq!(deferred.status, "queued");
    assert_eq!(deferred.error.as_deref(), Some("OpenRouter rate limit"));
    assert!(!db.has_due_metadata().unwrap());

    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute(
        "UPDATE settings SET value=0 WHERE key='metadata_retry_at'",
        [],
    )
    .unwrap();
    sql.execute("UPDATE metadata_jobs SET due=?1", [retry_at])
        .unwrap();
    sql.execute("UPDATE metadata_jobs SET due=0 WHERE youtube_id=?1", [SONG])
        .unwrap();
    assert!(db.metadata_retry_at().unwrap().is_none());
    let retried = db.claim_metadata().unwrap().unwrap();
    assert_eq!(retried.token, work.token);
    assert_eq!(retried.attempt, 2);
}
