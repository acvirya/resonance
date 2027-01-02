use serde_json::json;
use tauri_app_lib::{
    catalogue::{Catalogue, Query, metadata::MetadataEditState},
    llm_metadata::{
        Category, Failure, MetadataStore, OpenAiAuth, Outcome, Proposal, Service, Usage,
    },
    models::Track,
};

const SONG: &str = "abcdefghijk";
const OTHER: &str = "lmnopqrstuv";
const PLAYBACK: &str = "zyxwvutsrqp";

#[test]
fn metadata_review_exposes_local_artwork_without_sending_audio_paths() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(missing_title(SONG), "add").unwrap();
    store.enqueue_metadata(SONG, false).unwrap();
    let item = || {
        store
            .metadata_jobs(Category::Queue, "", 0)
            .unwrap()
            .items
            .remove(0)
    };
    assert!(!item().has_local_cover);

    let audio = root.path().join("staging/source");
    std::fs::write(&audio, b"immutable audio bytes").unwrap();
    db.storage()
        .publish(
            SONG,
            &audio,
            "m4a",
            "audio/mp4",
            true,
            db.storage().generation(SONG).unwrap().unwrap(),
            Some(b"cover"),
        )
        .unwrap();
    let job = item();
    assert!(job.has_local_cover);
    assert!(job.track.file_path.is_none());
}

#[test]
fn video_metadata_approval_indexes_language_variants_and_keeps_youtube_music_album() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let mut incomplete = missing_title(SONG);
    incomplete.artist = None;
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    db.remember(incomplete, "add").unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    let mut outcome = success();
    let proposal = outcome.result.as_mut().ok().unwrap();
    proposal.fields = serde_json::from_value(json!({
        "titles": [
            {"textLanguage": "Chinese", "name": "致川流的无名诗"},
            {"textLanguage": "Latin", "name": "Carmen Anonymum ad Flumen"}
        ],
        "artists": ["Akie 秋绘"],
        "contextDescription": "An original song about growth."
    }))
    .unwrap();
    store
        .finish_metadata(&work, &store.metadata_configuration().unwrap(), &outcome)
        .unwrap();
    store
        .approve_metadata_with_edits(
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
    drop(store);
    drop(db);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let saved = db.get(SONG).unwrap().unwrap();
    assert_eq!(saved.title, "致川流的无名诗");
    assert_eq!(saved.artist.as_deref(), Some("Akie 秋绘"));
    assert_eq!(saved.album.as_deref(), Some("Source album"));
    let metadata = serde_json::to_value(saved.metadata).unwrap();
    assert_eq!(metadata["contextDescription"], "Reviewed context.");
    assert_eq!(metadata["manual"]["contextDescription"], true);
    assert!(metadata.get("ai").is_none());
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
    let review = store.metadata_jobs(Category::Confirmation, "", 0).unwrap();
    assert_eq!(review.total, 1);
    assert_eq!(
        review.items[0].proposal.as_ref().unwrap().fields.titles[1].text_language,
        "Latin"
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
        "fields": {
            "titles": [
                {"name": "AI title", "textLanguage": "English"},
                {"name": "Searchable alias", "textLanguage": "Japanese"}
            ],
            "artists": ["Performer"],
            "contextDescription": "Context about the song."
        }
    }))
    .unwrap();
    Outcome {
        usage: Usage {
            prompt_tokens: 100,
            completion_tokens: 20,
            cached_tokens: 10,
            cost: Some(0.0001),
            ..Usage::default()
        },
        result: Ok(proposal),
    }
}

#[test]
fn missing_music_metadata_queues_with_opt_in_and_recovers_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(missing_title(SONG), "add").unwrap();
    db.remember(track("completed__"), "add").unwrap();
    db.remember(missing_title(OTHER), "recent").unwrap();
    assert!(store.enqueue_metadata(OTHER, true).is_err());
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    assert!(store.claim_metadata().unwrap().is_none());

    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(1));
    assert_eq!(
        store
            .metadata_jobs(Category::Queue, "lookup", 0)
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        store
            .metadata_jobs(Category::Queue, "Music", 0)
            .unwrap()
            .total,
        1
    );
    db.remember(missing_title(OTHER), "add").unwrap();
    assert_eq!(
        store.metadata_jobs(Category::Queue, "", 0).unwrap().total,
        2
    );

    let claimed = store.claim_metadata().unwrap().unwrap();
    assert_eq!(claimed.input_title, "Official lookup title");
    drop(store);
    drop(db);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    store.recover_metadata_jobs().unwrap();
    store
        .configure_metadata(|config| config.auto_extract = false)
        .unwrap();
    assert!(store.claim_metadata().unwrap().is_none());
    store.enqueue_metadata(SONG, true).unwrap();
    let manual = store.claim_metadata().unwrap().unwrap();
    assert_eq!(manual.track.youtube_id.as_deref(), Some(SONG));
    assert_eq!(manual.attempt, 1);
    assert!(store.claim_metadata().unwrap().is_none());
}

#[test]
fn seeds_only_indexed_gaps_and_queues_new_collection_tracks_in_the_same_write() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute(
        "WITH RECURSIVE fixture(n) AS (
            VALUES(1) UNION ALL SELECT n+1 FROM fixture WHERE n<10000
         )
         INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library)
         SELECT printf('A%010d', n),?1,'Music title','Known','',30,1 FROM fixture",
        [serde_json::to_string(&track(SONG)).unwrap()],
    )
    .unwrap();
    let plan: String = sql
        .query_row(
            "EXPLAIN QUERY PLAN SELECT youtube_id FROM metadata_incomplete_tracks
             WHERE youtube_id>'' ORDER BY youtube_id LIMIT 250",
            [],
            |row| row.get(3),
        )
        .unwrap();
    assert!(plan.contains("metadata_incomplete_members"), "{plan}");

    db.remember(missing_title(SONG), "add").unwrap();
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(1));
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);

    let mut lacking_artist = track(OTHER);
    lacking_artist.artist = None;
    db.remember(lacking_artist.clone(), "recent").unwrap();
    assert_eq!(
        store.metadata_jobs(Category::Queue, "", 0).unwrap().total,
        1
    );
    db.remember(lacking_artist, "add").unwrap();
    db.remember(track(PLAYBACK), "add").unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    let queue = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    assert_eq!(queue.total, 2);
    assert!(
        queue
            .items
            .iter()
            .any(|job| job.track.youtube_id.as_deref() == Some(OTHER))
    );
}

#[test]
fn override_seeds_source_tracks_and_never_requeues_applied_metadata_or_manual_edits() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(SONG), "add").unwrap();
    let mut protected = missing_title(OTHER);
    protected.artist = None;
    db.remember(protected, "add").unwrap();
    db.edit_metadata(OTHER, [("album".into(), json!(null))].into())
        .unwrap();
    assert_eq!(
        db.get(OTHER).unwrap().unwrap().metadata_edit_state(),
        MetadataEditState::User
    );

    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    store
        .configure_metadata(|config| config.override_youtube_music = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(1));
    let job = store.claim_metadata().unwrap().unwrap();
    assert_eq!(job.track.youtube_id.as_deref(), Some(SONG));
    assert_eq!(job.track.metadata_edit_state(), MetadataEditState::Youtube);
    store
        .finish_metadata(&job, &store.metadata_configuration().unwrap(), &success())
        .unwrap();
    store.approve_metadata(SONG, &job.token, false).unwrap();
    let updated = db.get(SONG).unwrap().unwrap();
    assert_eq!(updated.metadata_edit_state(), MetadataEditState::Ai);
    assert_eq!(updated.title, "AI title");
    assert_eq!(updated.artist.as_deref(), Some("Performer"));
    assert_eq!(updated.album.as_deref(), Some("Source album"));
    assert_eq!(updated.raw_title.as_deref(), Some("Official lookup title"));
    let mut incoming = track(SONG);
    incoming.title = "Late YouTube lookup".into();
    assert_eq!(db.remember(incoming, "remember").unwrap().title, "AI title");
    drop(store);
    drop(db);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    assert!(
        store
            .metadata_configuration()
            .unwrap()
            .override_youtube_music
    );
    for override_youtube_music in [false, true] {
        store
            .configure_metadata(|config| config.override_youtube_music = override_youtube_music)
            .unwrap();
        assert_eq!(store.seed_metadata_jobs().unwrap(), None);
        assert!(store.claim_metadata().unwrap().is_none());
    }
    let mut shallow = track(PLAYBACK);
    shallow.music_metadata = false;
    shallow.artist = None;
    assert_eq!(
        db.remember(shallow, "add").unwrap().metadata_edit_state(),
        MetadataEditState::New
    );
    assert_eq!(
        store.metadata_jobs(Category::Queue, "", 0).unwrap().items[0].edit_state,
        MetadataEditState::New
    );
    assert_eq!(
        db.remember(track(PLAYBACK), "remember")
            .unwrap()
            .metadata_edit_state(),
        MetadataEditState::Youtube
    );
    let pending = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    assert_eq!(pending.total, 1);
    assert_eq!(pending.items[0].edit_state, MetadataEditState::Youtube);
}

#[test]
fn enabling_both_scan_settings_reuses_existing_jobs_across_policy_changes() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(SONG), "add").unwrap();
    store
        .configure_metadata(|config| {
            config.auto_extract = true;
            config.override_youtube_music = true;
        })
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(1));
    let work = store.claim_metadata().unwrap().unwrap();
    let outcome = Outcome {
        usage: Usage::default(),
        result: Err(Failure {
            before_send: false,
            network: false,
            message: "Temporary failure".into(),
            retry: true,
            pause: false,
            retry_after: None,
        }),
    };
    store
        .finish_metadata(&work, &store.metadata_configuration().unwrap(), &outcome)
        .unwrap();

    store
        .configure_metadata(|config| config.override_youtube_music = false)
        .unwrap();
    db.remember(track(SONG), "remember").unwrap();
    assert!(store.claim_metadata().unwrap().is_none());
    store
        .configure_metadata(|config| config.auto_extract = false)
        .unwrap();
    store
        .configure_metadata(|config| config.override_youtube_music = true)
        .unwrap();
    db.remember(track(OTHER), "add").unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(1));
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    for enabled in [false, true, false, true] {
        store
            .configure_metadata(|config| config.auto_extract = enabled)
            .unwrap();
    }
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(0));
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    assert_eq!(
        store.metadata_jobs(Category::Queue, "", 0).unwrap().total,
        2
    );
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    let (token, attempt, due): (String, u32, i64) = sql
        .query_row(
            "SELECT token,attempt,due FROM metadata_jobs WHERE youtube_id=?1",
            [SONG],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(token, work.token);
    assert_eq!(attempt, work.attempt);
    assert!(due > 0);
}

#[test]
fn removed_jobs_leave_no_record_and_rescan_only_queues_one_job_per_track() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(missing_title(OTHER), "add").unwrap();
    store.enqueue_metadata(OTHER, true).unwrap();
    let reviewed = store.claim_metadata().unwrap().unwrap();
    store
        .finish_metadata(
            &reviewed,
            &store.metadata_configuration().unwrap(),
            &success(),
        )
        .unwrap();
    store.remove_metadata_job(OTHER, &reviewed.token).unwrap();
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        1
    );
    store.dismiss_metadata(OTHER, &reviewed.token).unwrap();

    db.remember(missing_title(SONG), "add").unwrap();
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(1));
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    let queue = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    let old_token = queue.items[0].token.as_deref().unwrap();
    store.remove_metadata_job(SONG, old_token).unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    let has_job = || {
        sql.query_row(
            "SELECT EXISTS(SELECT 1 FROM metadata_jobs WHERE youtube_id=?1)",
            [SONG],
            |row| row.get::<_, bool>(0),
        )
        .unwrap()
    };
    assert!(!has_job());
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    assert!(store.claim_metadata().unwrap().is_none());

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    assert!(store.claim_metadata().unwrap().is_none());
    store
        .configure_metadata(|config| config.override_youtube_music = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(1));
    store.remove_metadata_job(SONG, old_token).unwrap();
    let resumed = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    assert_eq!(resumed.total, 1);
    assert_ne!(resumed.items[0].token.as_deref(), Some(old_token));
    assert_eq!(resumed.items[0].track.youtube_id.as_deref(), Some(SONG));

    store
        .configure_metadata(|config| config.auto_extract = false)
        .unwrap();
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(0));
    let work = store.claim_metadata().unwrap().unwrap();
    assert_eq!(Some(&work.token), resumed.items[0].token.as_ref());
    assert_eq!(work.attempt, 1);
    store.remove_metadata_job(SONG, &work.token).unwrap();
    assert!(has_job());
    let failure = Outcome {
        usage: Usage::default(),
        result: Err(Failure {
            before_send: false,
            network: false,
            message: "Unavailable".into(),
            retry: false,
            pause: false,
            retry_after: None,
        }),
    };
    store
        .finish_metadata(&work, &store.metadata_configuration().unwrap(), &failure)
        .unwrap();
    store.remove_metadata_job(SONG, &work.token).unwrap();
    assert!(!has_job());
    assert!(store.claim_metadata().unwrap().is_none());
    assert_eq!(store.metadata_usage(None, 0).unwrap().total, 2);
}

#[test]
fn older_queue_migration_recovers_removed_jobs_without_reopening_rejected_results() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(missing_title(SONG), "add").unwrap();
    db.remember(missing_title(OTHER), "add").unwrap();
    db.remember(missing_title(PLAYBACK), "add").unwrap();
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(3));
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    drop(store);
    drop(db);

    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute_batch(
        "ALTER TABLE metadata_jobs ADD COLUMN cancelled_seed_generation INTEGER;
         INSERT INTO settings(key,value) VALUES('metadata_seed_generation','1');
         UPDATE metadata_jobs SET status='dismissed';
         UPDATE metadata_jobs SET attempt=1 WHERE youtube_id='lmnopqrstuv';
         INSERT INTO metadata_usage(youtube_id,title,model,provider,created,status,prompt_tokens,completion_tokens,cached_tokens)
         VALUES('lmnopqrstuv','Track','example/model','example',0,'failed',0,0,0),
               ('zyxwvutsrqp','Track','example/model','example',0,'completed',10,10,0);
         PRAGMA user_version=16;",
    )
    .unwrap();
    drop(sql);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(2));
    for id in [SONG, OTHER] {
        let work = store.claim_metadata().unwrap().unwrap();
        assert_eq!(work.track.youtube_id.as_deref(), Some(id));
        assert_eq!(work.attempt, 1);
    }
    assert_eq!(store.metadata_usage(None, 0).unwrap().total, 2);
    assert!(store.claim_metadata().unwrap().is_none());
}

#[test]
fn queue_shows_active_and_ready_work_before_deferred_retries() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    let first_waiting = "first______";
    let retry = "retry______";
    for id in [SONG, OTHER, PLAYBACK, first_waiting, retry] {
        db.remember(missing_title(id), "add").unwrap();
    }
    for id in [SONG, retry, OTHER] {
        store.enqueue_metadata(id, false).unwrap();
    }
    store.seed_metadata_jobs().unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute("UPDATE metadata_jobs SET due=1,created=1", [])
        .unwrap();
    for (id, created, due) in [
        (SONG, 0, 0),
        (retry, 1, i64::MAX),
        (first_waiting, 2, 1),
        (PLAYBACK, 3, 1),
    ] {
        sql.execute(
            "UPDATE metadata_jobs SET created=?2,due=?3 WHERE youtube_id=?1",
            rusqlite::params![id, created, due],
        )
        .unwrap();
    }
    let active = store.claim_metadata().unwrap().unwrap();
    assert_eq!(active.track.youtube_id.as_deref(), Some(SONG));
    let queue = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    assert_eq!(
        queue
            .items
            .iter()
            .map(|job| job.track.youtube_id.as_deref().unwrap())
            .collect::<Vec<_>>(),
        [SONG, OTHER, first_waiting, PLAYBACK, retry]
    );
    assert_eq!(queue.items[0].status, "running");
    for expected in [OTHER, first_waiting, PLAYBACK] {
        let next = store.claim_metadata().unwrap().unwrap();
        assert_eq!(next.track.youtube_id.as_deref(), Some(expected));
    }
    assert!(store.claim_metadata().unwrap().is_none());
}

#[test]
fn retry_failed_jobs_is_global_idempotent_and_preserves_edit_policy() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    for i in 0..35 {
        let id = format!("{i:011}");
        db.remember(missing_title(&id), "add").unwrap();
        store.enqueue_metadata(&id, i % 2 == 0).unwrap();
    }
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute_batch(
        "UPDATE metadata_jobs SET status='failed',attempt=3,due=999,error='failure';
         UPDATE metadata_jobs SET status='running' WHERE youtube_id='00000000000';
         UPDATE metadata_jobs SET status='submitted' WHERE youtube_id='00000000001';
         UPDATE metadata_jobs SET status='queued' WHERE youtube_id='00000000002';
         UPDATE metadata_jobs SET discard_result=1 WHERE youtube_id='00000000003';",
    )
    .unwrap();
    let page = store
        .metadata_jobs(Category::Queue, "no matches", 0)
        .unwrap();
    assert_eq!((page.total, page.failed), (0, 31));
    let before = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    let old = before
        .items
        .iter()
        .find(|job| job.status == "failed")
        .unwrap();
    assert_eq!(store.retry_failed_metadata().unwrap(), 31);
    assert_eq!(store.retry_failed_metadata().unwrap(), 0);
    let after = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    assert_eq!((after.failed, after.actionable), (0, 32));
    assert_eq!(after.items[0].status, "running");
    assert_eq!(after.items[1].status, "submitted");
    let retried = after
        .items
        .iter()
        .find(|job| job.track.id == old.track.id)
        .unwrap();
    assert_ne!(retried.token, old.token);
    assert_eq!(retried.replace_edits, old.replace_edits);
    assert!(retried.error.is_none());
    let reset: u32 = sql
        .query_row(
            "SELECT count(*) FROM metadata_jobs WHERE status='queued' AND attempt=0 AND due=0
         AND error IS NULL AND replace_edits=(CAST(youtube_id AS INTEGER)%2=0)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(reset, 31);
}

#[test]
fn clear_metadata_queue_keeps_active_and_terminal_jobs_and_undo_restores_only_missing_jobs() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let config = store.metadata_configuration().unwrap();
    let queued = "queue______";
    let retry = "retry______";
    let unscanned = "unscanned__";
    let mut active = None;
    for (id, outcome) in [
        (OTHER, Some(success())),
        (
            retry,
            Some(Outcome {
                usage: Usage::default(),
                result: Err(Failure {
                    before_send: false,
                    network: false,
                    message: "retry 'quoted'\0 Unicode ✓".into(),
                    retry: true,
                    pause: false,
                    retry_after: None,
                }),
            }),
        ),
        (
            PLAYBACK,
            Some(Outcome {
                usage: Usage::default(),
                result: Err(Failure {
                    before_send: false,
                    network: false,
                    message: "failed".into(),
                    retry: false,
                    pause: false,
                    retry_after: None,
                }),
            }),
        ),
        (SONG, None),
    ] {
        db.remember(missing_title(id), "add").unwrap();
        store.enqueue_metadata(id, false).unwrap();
        let work = store.claim_metadata().unwrap().unwrap();
        if let Some(outcome) = outcome {
            store.finish_metadata(&work, &config, &outcome).unwrap();
            if id == retry {
                let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
                sql.execute(
                    "UPDATE metadata_jobs SET due=?1 WHERE youtube_id=?2",
                    rusqlite::params![i64::MAX, retry],
                )
                .unwrap();
            }
        } else {
            active = Some(work);
        }
    }
    let batch = "batch______";
    db.remember(missing_title(batch), "add").unwrap();
    store.enqueue_metadata(batch, false).unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    assert!(store.begin_metadata_batch(&work, &config).unwrap());
    store
        .defer_metadata_batch(
            &work,
            "remote-batch",
            std::time::Duration::from_secs(60),
            None,
        )
        .unwrap();
    for id in [queued, unscanned] {
        db.remember(missing_title(id), "add").unwrap();
    }
    store.enqueue_metadata(queued, false).unwrap();
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    let page = store
        .metadata_jobs(Category::Queue, "no matches", 0)
        .unwrap();
    assert_eq!((page.total, page.actionable), (0, 2));
    assert_eq!(store.clear_metadata_queue().unwrap(), 2);
    assert_eq!(store.seed_metadata_jobs().unwrap(), None);
    assert_eq!(store.clear_metadata_queue().unwrap(), 0);
    let queue = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    let mut statuses = queue
        .items
        .iter()
        .map(|job| job.status.as_str())
        .collect::<Vec<_>>();
    statuses.sort_unstable();
    assert_eq!(statuses, ["failed", "running", "submitted"]);
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        1
    );
    store
        .finish_metadata(&active.unwrap(), &config, &success())
        .unwrap();
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        2
    );

    store.enqueue_metadata(queued, true).unwrap();
    let change = &db.undo_history().unwrap()[0];
    assert_eq!(change.label, "Clear metadata queue");
    db.undo_change(&change.id).unwrap();
    let queue = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    assert_eq!(queue.actionable, 2);
    let newer = queue
        .items
        .iter()
        .find(|job| job.track.youtube_id.as_deref() == Some(queued))
        .unwrap();
    assert!(newer.replace_edits);
    let restored = queue
        .items
        .iter()
        .find(|job| job.track.youtube_id.as_deref() == Some(retry))
        .unwrap();
    assert_eq!(
        restored.error.as_deref(),
        Some("retry 'quoted'\0 Unicode ✓")
    );
}

#[test]
fn confirm_all_applies_every_ready_proposal_atomically_with_one_undo() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(missing_title(SONG), "add").unwrap();
    db.edit_metadata(
        SONG,
        [
            ("album".into(), json!("Kept album")),
            ("artists".into(), json!(["Manual"])),
        ]
        .into(),
    )
    .unwrap();
    store.enqueue_metadata(SONG, true).unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    let outcome = success();
    store
        .finish_metadata(&work, &store.metadata_configuration().unwrap(), &outcome)
        .unwrap();
    let mut sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    let tx = sql.transaction().unwrap();
    let proposal = serde_json::to_string(outcome.result.as_ref().ok().unwrap()).unwrap();
    for n in 0..251 {
        let id = format!("A{n:010}");
        tx.execute(
            "INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library)
                    VALUES(?1,?2,'Music title','Source artist','Source album',240,1)",
            rusqlite::params![id, serde_json::to_string(&track(&id)).unwrap()],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO metadata_jobs(youtube_id,token,created,status,proposal)
                    VALUES(?1,?1,0,'ready',?2)",
            rusqlite::params![id, proposal],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    let ready = store
        .metadata_jobs(Category::Confirmation, "No matches", 0)
        .unwrap();
    assert_eq!((ready.total, ready.actionable), (0, 252));
    sql.execute(
        "UPDATE metadata_jobs SET proposal='invalid' WHERE youtube_id=?1",
        [SONG],
    )
    .unwrap();
    let before = db.undo_history().unwrap().len();
    assert!(store.approve_all_metadata().is_err());
    assert_eq!(db.undo_history().unwrap().len(), before);
    assert_eq!(
        store
            .metadata_jobs(Category::Extracted, "", 0)
            .unwrap()
            .total,
        0
    );
    sql.execute(
        "UPDATE metadata_jobs SET proposal=?1 WHERE youtube_id=?2",
        rusqlite::params![proposal, SONG],
    )
    .unwrap();
    assert_eq!(store.approve_all_metadata().unwrap(), 252);
    assert_eq!(store.approve_all_metadata().unwrap(), 0);
    let updated = db.get(SONG).unwrap().unwrap();
    assert_eq!(updated.album.as_deref(), Some("Kept album"));
    assert_eq!(updated.artist.as_deref(), Some("Performer"));
    assert_eq!(
        store
            .metadata_jobs(Category::Extracted, "AI title", 0)
            .unwrap()
            .total,
        252
    );
    let history = db.undo_history().unwrap();
    assert_eq!(history.len(), before + 1);
    assert_eq!(history[0].label, "Confirm all AI metadata");
    db.undo_change(&history[0].id).unwrap();
    assert_eq!(
        db.get(SONG).unwrap().unwrap().artist.as_deref(),
        Some("Manual")
    );
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        252
    );
}

#[test]
fn album_only_edit_invalidates_in_flight_auto_result_and_explicit_extraction_still_works() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let mut shallow = missing_title(SONG);
    shallow.music_metadata = false;
    shallow.artist = None;
    db.remember(shallow, "add").unwrap();
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    store.seed_metadata_jobs().unwrap();
    let auto = store.claim_metadata().unwrap().unwrap();
    db.edit_metadata(SONG, [("album".into(), json!(" User album "))].into())
        .unwrap();
    assert_eq!(
        db.remember(track(SONG), "remember")
            .unwrap()
            .album
            .as_deref(),
        Some("User album")
    );
    let config = store.metadata_configuration().unwrap();
    store.finish_metadata(&auto, &config, &success()).unwrap();
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        serde_json::to_value(store.metadata_usage(None, 0).unwrap()).unwrap()["items"][0]["status"],
        "discarded"
    );
    assert!(store.claim_metadata().unwrap().is_none());
    store.enqueue_metadata(SONG, true).unwrap();
    let explicit = store.claim_metadata().unwrap().unwrap();
    store
        .finish_metadata(&explicit, &config, &success())
        .unwrap();
    store.approve_metadata(SONG, &explicit.token, true).unwrap();
    let track = db.get(SONG).unwrap().unwrap();
    assert_eq!(track.title, "AI title");
    assert_eq!(track.album.as_deref(), Some("User album"));
    assert_eq!(track.metadata_edit_state(), MetadataEditState::User);
}

#[test]
fn reset_recovers_the_source_snapshot_after_playback_upgrade_and_restart() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let mut shallow = track(SONG);
    shallow.title = "Video title".into();
    shallow.artist = None;
    shallow.album = None;
    shallow.music_metadata = false;
    db.remember(shallow, "add").unwrap();
    db.edit_metadata(
        SONG,
        serde_json::from_value(json!({
            "titles": [{"name": "My title", "textLanguage": "English"}],
            "artists": ["My artist"], "album": "My album", "contextDescription": "My context"
        }))
        .unwrap(),
    )
    .unwrap();
    db.remember(track(SONG), "remember").unwrap();
    drop(db);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    store.reset_metadata(SONG, None).unwrap();
    let reset = db.get(SONG).unwrap().unwrap();
    assert_eq!(reset.title, "Music title");
    assert_eq!(reset.raw_title.as_deref(), Some("Official lookup title"));
    assert_eq!(reset.artist.as_deref(), Some("Source artist"));
    assert_eq!(reset.album.as_deref(), Some("Source album"));
    assert!(reset.metadata.is_none());
    assert_eq!(reset.metadata_edit_state(), MetadataEditState::Youtube);
    let undo = &db.undo_history().unwrap()[0];
    assert_eq!(undo.label, "Reset metadata");
    db.undo_change(&undo.id).unwrap();
    let restored = db.get(SONG).unwrap().unwrap();
    assert_eq!(restored.title, "My title");
    assert_eq!(restored.album.as_deref(), Some("My album"));
    assert_eq!(restored.metadata_edit_state(), MetadataEditState::User);
    assert_eq!(
        restored
            .metadata
            .unwrap()
            .fields
            .context_description
            .as_deref(),
        Some("My context")
    );
}

#[test]
fn reset_discards_pending_ai_and_can_restore_a_legacy_album_without_guessing() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(SONG), "add").unwrap();
    db.edit_metadata(SONG, [("album".into(), json!("Manual album"))].into())
        .unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute(
        "UPDATE tracks SET json=json_remove(json,'$.metadata.source.album') WHERE youtube_id=?1",
        [SONG],
    )
    .unwrap();
    assert!(store.reset_metadata(SONG, None).is_err());
    assert_eq!(
        db.get(SONG).unwrap().unwrap().album.as_deref(),
        Some("Manual album")
    );

    store.enqueue_metadata(SONG, true).unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    store
        .reset_metadata(SONG, Some(Some("Recovered album".into())))
        .unwrap();
    assert!(store.enqueue_metadata(SONG, true).is_err());
    store
        .finish_metadata(&work, &store.metadata_configuration().unwrap(), &success())
        .unwrap();
    assert_eq!(
        db.get(SONG).unwrap().unwrap().album.as_deref(),
        Some("Recovered album")
    );
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        0
    );
    assert!(store.approve_metadata(SONG, &work.token, true).is_err());
    assert_eq!(
        serde_json::to_value(store.metadata_usage(None, 0).unwrap()).unwrap()["items"][0]["status"],
        "discarded"
    );
    store.enqueue_metadata(SONG, true).unwrap();
    let next = store.claim_metadata().unwrap().unwrap();
    assert_ne!(next.token, work.token);
    store
        .finish_metadata(&next, &store.metadata_configuration().unwrap(), &success())
        .unwrap();
    store.approve_metadata(SONG, &next.token, true).unwrap();
    store.reset_metadata(SONG, None).unwrap();
    assert_eq!(
        db.get(SONG).unwrap().unwrap().metadata_edit_state(),
        MetadataEditState::Youtube
    );
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        0
    );
    store
        .configure_metadata(|config| {
            config.auto_extract = true;
            config.override_youtube_music = true;
        })
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(0));
    assert!(store.claim_metadata().unwrap().is_none());
}

#[test]
fn reset_keeps_extracted_tracks_without_a_local_job_out_of_future_automatic_scans() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(missing_title(SONG), "add").unwrap();
    store.enqueue_metadata(SONG, false).unwrap();
    let job = store.claim_metadata().unwrap().unwrap();
    store
        .finish_metadata(&job, &store.metadata_configuration().unwrap(), &success())
        .unwrap();
    store.approve_metadata(SONG, &job.token, false).unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    sql.execute("DELETE FROM metadata_jobs WHERE youtube_id=?1", [SONG])
        .unwrap();
    store.reset_metadata(SONG, None).unwrap();

    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(0));
    assert!(store.claim_metadata().unwrap().is_none());
    let discarded: bool = sql
        .query_row(
            "SELECT discard_result FROM metadata_jobs WHERE youtube_id=?1",
            [SONG],
            |row| row.get(0),
        )
        .unwrap();
    assert!(discarded);
}

#[test]
fn migration_prunes_old_automatic_jobs_and_preserves_manual_queue_entries() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(SONG), "add").unwrap();
    db.remember(track(OTHER), "add").unwrap();
    db.remember(missing_title(PLAYBACK), "add").unwrap();
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    store.enqueue_metadata(OTHER, true).unwrap();
    drop(store);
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

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    assert_eq!(store.seed_metadata_jobs().unwrap(), Some(1));
    let pending = store.metadata_jobs(Category::Queue, "", 0).unwrap();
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
fn approval_replaces_populated_fields_and_remains_undoable_and_searchable() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(&root.path().join("profile")).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(SONG), "add").unwrap();
    let mut personal = db.get(SONG).unwrap().unwrap();
    personal.title = "User title".into();
    personal.album = Some("Personal album".into());
    db.remember(personal, "metadata").unwrap();
    let configuration = store.metadata_configuration().unwrap();

    store.enqueue_metadata(SONG, false).unwrap();
    let request = store.claim_metadata().unwrap().unwrap();
    store
        .finish_metadata(&request, &configuration, &success())
        .unwrap();
    assert_eq!(db.get(SONG).unwrap().unwrap().title, "User title");
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        1
    );
    assert!(
        store
            .approve_metadata_with_edits(SONG, &request.token, true, Default::default())
            .is_err()
    );
    store
        .approve_metadata_with_edits(SONG, &request.token, false, Default::default())
        .unwrap();
    let applied = db.get(SONG).unwrap().unwrap();
    assert_eq!(applied.title, "AI title");
    assert_eq!(applied.artist.as_deref(), Some("Performer"));
    assert_eq!(applied.album.as_deref(), Some("Personal album"));
    assert_eq!(
        store
            .metadata_jobs(Category::Extracted, "Performer", 0)
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        0
    );
    let query_alias = |db: &Catalogue| {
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
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        1
    );

    store.enqueue_metadata(SONG, true).unwrap();
    let replace = store.claim_metadata().unwrap().unwrap();
    assert_ne!(replace.token, request.token);
    store
        .finish_metadata(&replace, &configuration, &success())
        .unwrap();
    assert!(
        store
            .approve_metadata_with_edits(SONG, &request.token, true, Default::default())
            .is_err()
    );
    assert!(
        store
            .approve_metadata_with_edits(SONG, &replace.token, false, Default::default())
            .is_err()
    );
    store
        .approve_metadata_with_edits(SONG, &replace.token, true, Default::default())
        .unwrap();
    let applied = db.get(SONG).unwrap().unwrap();
    assert_eq!(applied.title, "AI title");
    assert_eq!(applied.album.as_deref(), Some("Personal album"));
    assert_eq!(applied.raw_title.as_deref(), Some("Official lookup title"));
    assert_eq!(applied.artist.as_deref(), Some("Performer"));
    let metadata = serde_json::to_value(applied.metadata).unwrap();
    assert_eq!(
        metadata["manual"],
        json!({"titles": false, "artists": false, "contextDescription": false, "album": true})
    );
    assert_eq!(metadata["contextDescription"], "Context about the song.");
    let usage = store.metadata_usage(Some(SONG), 0).unwrap();
    assert_eq!(usage.total, 2);
    assert_eq!(usage.totals.prompt_tokens, 200);

    let history = store
        .metadata_jobs(Category::Extracted, "missing", 0)
        .unwrap();
    assert_eq!(history.total, 0);
    assert_eq!(history.actionable, 1);
    assert_eq!(store.clear_extracted_history().unwrap(), 1);
    assert_eq!(store.clear_extracted_history().unwrap(), 0);
    assert_eq!(
        store
            .metadata_jobs(Category::Extracted, "", 0)
            .unwrap()
            .total,
        0
    );
    assert_eq!(store.metadata_usage(Some(SONG), 0).unwrap().total, 2);
    assert_eq!(db.get(SONG).unwrap().unwrap().title, "AI title");

    let backup = root.path().join("catalogue.json");
    db.export_catalogue(&backup).unwrap();
    let restored = Catalogue::new(&root.path().join("restored")).unwrap();
    let restored_store = MetadataStore::new(&restored);
    restored.import_catalogue(&backup).unwrap();
    assert_eq!(query_alias(&restored), 1);
    let restored_track = restored.get(SONG).unwrap().unwrap();
    assert_eq!(restored_track.album.as_deref(), Some("Personal album"));
    assert_eq!(
        restored_track.metadata_edit_state(),
        MetadataEditState::User
    );
    assert_eq!(
        restored_store
            .metadata_jobs(Category::Extracted, "", 0)
            .unwrap()
            .total,
        1
    );
    assert_eq!(restored_store.metadata_usage(None, 0).unwrap().total, 0);
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    let previous = db.get(SONG).unwrap().unwrap();
    assert_eq!(previous.title, "User title");
    assert_eq!(previous.album.as_deref(), Some("Personal album"));
}

#[test]
fn automatic_approval_replaces_the_source_title_and_partial_extraction_preserves_other_fields() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let mut lacking_artist = track(SONG);
    lacking_artist.artist = None;
    db.remember(lacking_artist, "add").unwrap();
    store
        .configure_metadata(|config| config.auto_extract = true)
        .unwrap();
    store.seed_metadata_jobs().unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    let config = store.metadata_configuration().unwrap();
    assert!(!config.override_youtube_music);
    store.finish_metadata(&work, &config, &success()).unwrap();
    store.approve_metadata(SONG, &work.token, false).unwrap();
    let applied = db.get(SONG).unwrap().unwrap();
    let metadata = serde_json::to_value(applied.metadata).unwrap();
    assert_eq!(applied.title, "AI title");
    assert_eq!(metadata["titles"].as_array().unwrap().len(), 2);
    assert_eq!(metadata["source"]["title"], "Music title");

    db.edit_metadata(SONG, [("artists".into(), json!(["My performer"]))].into())
        .unwrap();
    store.enqueue_metadata(SONG, true).unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    let proposal = serde_json::from_value(json!({
        "fields": {"titles": [{"name": "Replacement", "textLanguage": "English"}], "artists": []}
    }))
    .unwrap();
    store
        .finish_metadata(
            &work,
            &config,
            &Outcome {
                usage: Usage::default(),
                result: Ok(proposal),
            },
        )
        .unwrap();
    store.approve_metadata(SONG, &work.token, true).unwrap();
    let updated = db.get(SONG).unwrap().unwrap();
    let metadata = serde_json::to_value(&updated.metadata).unwrap();
    assert_eq!(updated.title, "Replacement");
    assert_eq!(metadata["titles"].as_array().unwrap().len(), 1);
    assert_eq!(updated.artist.as_deref(), Some("My performer"));
    assert_eq!(updated.album.as_deref(), Some("Source album"));
    assert_eq!(metadata["contextDescription"], "Context about the song.");
    assert_eq!(updated.metadata_edit_state(), MetadataEditState::User);
}

#[test]
fn retries_are_bounded_and_removed_members_cannot_receive_stale_results() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(SONG), "add").unwrap();
    store.enqueue_metadata(SONG, false).unwrap();
    let configuration = store.metadata_configuration().unwrap();
    let sql = rusqlite::Connection::open(root.path().join("data/local.db")).unwrap();
    let failure = Outcome {
        usage: Usage::default(),
        result: Err(Failure {
            before_send: false,
            network: false,
            message: "Offline".into(),
            retry: true,
            pause: false,
            retry_after: None,
        }),
    };
    for attempt in 1..=3 {
        let work = store.claim_metadata().unwrap().unwrap();
        assert_eq!(work.attempt, attempt);
        store
            .finish_metadata(&work, &configuration, &failure)
            .unwrap();
        assert!(store.claim_metadata().unwrap().is_none());
        sql.execute("UPDATE metadata_jobs SET due=0", []).unwrap();
    }
    assert_eq!(
        store.metadata_jobs(Category::Queue, "", 0).unwrap().items[0].status,
        "failed"
    );
    assert!(store.claim_metadata().unwrap().is_none());
    store.enqueue_metadata(SONG, false).unwrap();
    let old = store.claim_metadata().unwrap().unwrap();
    db.track_batch(vec![track(SONG)], "remove", None).unwrap();
    db.remember(track(SONG), "add").unwrap();
    store.enqueue_metadata(SONG, false).unwrap();
    store
        .finish_metadata(&old, &configuration, &success())
        .unwrap();
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        store.metadata_jobs(Category::Queue, "", 0).unwrap().total,
        1
    );
    let usage = serde_json::to_value(store.metadata_usage(None, 0).unwrap()).unwrap();
    assert_eq!(usage["total"], 4);
    assert_eq!(usage["items"][0]["status"], "discarded");
}

#[test]
fn provider_cooldown_survives_restart_and_reuses_the_same_job() {
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(SONG), "add").unwrap();
    db.remember(track("12345678901"), "add").unwrap();
    store.enqueue_metadata(SONG, false).unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    store.enqueue_metadata("12345678901", false).unwrap();
    let failure = Outcome {
        usage: Usage::default(),
        result: Err(Failure {
            before_send: false,
            network: false,
            message: "OpenRouter rate limit".into(),
            retry: true,
            pause: false,
            retry_after: Some(Duration::from_secs(120)),
        }),
    };
    store
        .finish_metadata(&work, &store.metadata_configuration().unwrap(), &failure)
        .unwrap();
    let retry_at = store.metadata_retry_at().unwrap().unwrap();
    assert!(!store.has_due_metadata().unwrap());
    assert!(store.claim_metadata().unwrap().is_none());
    drop(store);
    drop(db);

    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    store.recover_metadata_jobs().unwrap();
    assert_eq!(store.metadata_retry_at().unwrap(), Some(retry_at));
    let jobs = store.metadata_jobs(Category::Queue, "", 0).unwrap();
    assert_eq!(jobs.total, 2);
    let deferred = jobs
        .items
        .iter()
        .find(|job| job.token.as_ref() == Some(&work.token))
        .unwrap();
    assert_eq!(deferred.status, "queued");
    assert_eq!(deferred.error.as_deref(), Some("OpenRouter rate limit"));
    assert!(!store.has_due_metadata().unwrap());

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
    assert!(store.metadata_retry_at().unwrap().is_none());
    let retried = store.claim_metadata().unwrap().unwrap();
    assert_eq!(retried.token, work.token);
    assert_eq!(retried.attempt, 2);
}

#[test]
fn removing_a_track_preserves_paid_batch_usage_across_restart() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(SONG), "add").unwrap();
    store.enqueue_metadata(SONG, false).unwrap();
    let config = store.metadata_configuration().unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    assert!(store.begin_metadata_batch(&work, &config).unwrap());
    db.track_batch(vec![track(SONG)], "remove", None).unwrap();
    store
        .defer_metadata_batch(&work, "paid", std::time::Duration::ZERO, None)
        .unwrap();
    drop(store);
    drop(db);
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    let resumed = store.claim_metadata().unwrap().unwrap();
    assert_eq!(resumed.token, work.token);
    assert!(
        !store
            .finish_metadata(&resumed, &config, &success())
            .unwrap()
    );
    let usage = serde_json::to_value(store.metadata_usage(None, 0).unwrap()).unwrap();
    assert_eq!(usage["items"][0]["status"], "discarded");
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        0
    );
}

#[test]
fn submitted_batches_survive_restart_and_keep_their_original_configuration() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    store
        .configure_metadata(|config| {
            config.model = "provider/model:batch".into();
            config.provider = "fixture/provider".into();
        })
        .unwrap();
    let original = store.metadata_configuration().unwrap();
    for index in 0..5 {
        let id = format!("batch{index:06}");
        db.remember(track(&id), "add").unwrap();
        store.enqueue_metadata(&id, false).unwrap();
    }
    for index in 0..4 {
        let claimed = store.claim_metadata().unwrap().unwrap();
        assert!(store.begin_metadata_batch(&claimed, &original).unwrap());
        assert!(!store.begin_metadata_batch(&claimed, &original).unwrap());
        store
            .defer_metadata_batch(
                &claimed,
                &format!("batch-{index}"),
                std::time::Duration::from_secs(60),
                None,
            )
            .unwrap();
        assert!(
            store
                .enqueue_metadata(claimed.track.youtube_id.as_deref().unwrap(), true)
                .is_err()
        );
    }
    assert!(store.claim_metadata().unwrap().is_none());
    assert_eq!(store.metadata_usage(None, 0).unwrap().total, 0);

    let path = root.path().join("data/local.db");
    let sql = rusqlite::Connection::open(&path).unwrap();
    sql.execute(
        "UPDATE metadata_jobs SET due=0 WHERE batch_id='batch-0'",
        [],
    )
    .unwrap();
    let interrupted_poll = store.claim_metadata().unwrap().unwrap();
    assert!(interrupted_poll.batch.is_some());
    drop(store);
    drop(db);
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    store.recover_metadata_jobs().unwrap();
    store
        .configure_metadata(|config| {
            config.service = Service::OpenAi;
            config.open_ai_auth = OpenAiAuth::ChatGpt;
            config.model = "gpt-6.2-sol".into();
            config.provider.clear();
        })
        .unwrap();
    let resumed = store.claim_metadata().unwrap().unwrap();
    let batch = resumed.batch.as_ref().unwrap();
    assert_eq!(resumed.token, interrupted_poll.token);
    assert_eq!(resumed.attempt, 1);
    assert_eq!(batch.id, "batch-0");
    assert_eq!(batch.configuration.service, Service::OpenRouter);
    assert_eq!(batch.configuration.model, original.model);
    assert_eq!(batch.configuration.provider, original.provider);
    store
        .finish_metadata(&resumed, &batch.configuration, &success())
        .unwrap();
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        1
    );
    let usage = store.metadata_usage(None, 0).unwrap();
    assert_eq!(usage.total, 1);
    assert_eq!(
        serde_json::to_value(&usage.items[0]).unwrap()["model"],
        format!("openrouter/{}", original.model)
    );
    let active = store.metadata_configuration().unwrap();
    assert_eq!(active.open_ai_auth, OpenAiAuth::ChatGpt);
    let queued = store.claim_metadata().unwrap().unwrap();
    assert!(queued.batch.is_none());
    let mut outcome = success();
    outcome.usage.actual_provider = Some("ChatGPT plan".into());
    outcome.usage.actual_model = Some("gpt-6.2-sol".into());
    store.finish_metadata(&queued, &active, &outcome).unwrap();
    let usage = store.metadata_usage(None, 0).unwrap();
    assert_eq!(usage.total, 2);
    let rows = serde_json::to_value(usage.items).unwrap();
    assert!(rows.as_array().unwrap().iter().any(|row| {
        row["model"] == "openai/openai/gpt-6.2-sol" && row["provider"] == "ChatGPT plan"
    }));
}

#[test]
fn interrupted_batch_submission_requires_explicit_retry() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    db.remember(track(SONG), "add").unwrap();
    store.enqueue_metadata(SONG, true).unwrap();
    let work = store.claim_metadata().unwrap().unwrap();
    let mut config = store.metadata_configuration().unwrap();
    config.model = "provider/model:batch".into();
    assert!(store.begin_metadata_batch(&work, &config).unwrap());
    drop(store);
    drop(db);

    let reopened = Catalogue::new(root.path()).unwrap();
    let reopened_store = MetadataStore::new(&reopened);
    reopened_store.recover_metadata_jobs().unwrap();
    assert!(reopened_store.claim_metadata().unwrap().is_none());
    let jobs = reopened_store
        .metadata_jobs(Category::Queue, "", 0)
        .unwrap();
    assert_eq!(jobs.items[0].status, "failed");
    assert!(
        jobs.items[0]
            .error
            .as_deref()
            .unwrap()
            .contains("Check the batch in OpenRouter before retrying")
    );
    reopened_store.enqueue_metadata(SONG, true).unwrap();
    assert_ne!(
        reopened_store.claim_metadata().unwrap().unwrap().token,
        work.token
    );
}

#[test]
fn catalogue_title_order_uses_preferred_and_fallback_titles_across_ranges() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    for (id, original, language, localized) in [
        (SONG, "Original A", "Japanese", "Zulu"),
        (OTHER, "Original B", "English", "Alpha"),
        (PLAYBACK, "Original C", "English", "Bravo"),
    ] {
        db.remember(track(id), "add").unwrap();
        db.edit_metadata(
            id,
            serde_json::from_value(json!({
                "titles": [
                    {"textLanguage": "Unknown", "name": original},
                    {"textLanguage": language, "name": localized}
                ]
            }))
            .unwrap(),
        )
        .unwrap();
    }
    let read = |offset, descending| {
        db.query(Query {
            scope: Some("library".into()),
            title_language: Some("Japanese".into()),
            title_fallback_language: Some("English".into()),
            limit: Some(1),
            offset: Some(offset),
            descending: Some(descending),
            ..Query::default()
        })
        .unwrap()
        .tracks[0]
            .youtube_id
            .clone()
            .unwrap()
    };
    assert_eq!(read(0, false), OTHER);
    assert_eq!(read(1, false), PLAYBACK);
    assert_eq!(read(0, true), SONG);
}

#[test]
fn auto_confirmation_applies_safe_jobs_and_leaves_explicit_replacements_for_review() {
    let root = tempfile::tempdir().unwrap();
    let db = Catalogue::new(root.path()).unwrap();
    let store = MetadataStore::new(&db);
    for id in [SONG, OTHER] {
        db.remember(track(id), "add").unwrap();
    }
    store
        .configure_metadata(|config| config.auto_confirm = true)
        .unwrap();
    for (id, replace) in [(SONG, false), (OTHER, true)] {
        store.enqueue_metadata(id, replace).unwrap();
        let work = store.claim_metadata().unwrap().unwrap();
        assert_eq!(work.track.youtube_id.as_deref(), Some(id));
        let confirmed = store
            .finish_metadata(&work, &store.metadata_configuration().unwrap(), &success())
            .unwrap();
        assert_eq!(confirmed, !replace);
    }
    assert_eq!(
        db.get(SONG).unwrap().unwrap().metadata_edit_state(),
        MetadataEditState::Ai
    );
    assert_ne!(
        db.get(OTHER).unwrap().unwrap().metadata_edit_state(),
        MetadataEditState::Ai
    );
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        1
    );
    db.undo_change(&db.undo_history().unwrap()[0].id).unwrap();
    assert_eq!(
        store
            .metadata_jobs(Category::Confirmation, "", 0)
            .unwrap()
            .total,
        2
    );
}
