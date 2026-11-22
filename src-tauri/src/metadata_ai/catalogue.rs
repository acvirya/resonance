use super::{
    MetadataEditState, MetadataEdits, Proposal, Result, apply_edits, apply_proposal, err,
    migration, restore_source, write_track,
};
use crate::{
    catalogue::Catalogue,
    history,
    models::{Track, validate_youtube_id},
    persistence::now,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Configuration {
    pub auto_extract: bool,
    #[serde(default)]
    pub override_youtube_music: bool,
    pub model: String,
    pub provider: String,
    pub reasoning: String,
}

impl Default for Configuration {
    fn default() -> Self {
        Self {
            auto_extract: false,
            override_youtube_music: false,
            model: "z-ai/glm-5.3-flash".into(),
            provider: String::new(),
            reasoning: "default".into(),
        }
    }
}

pub(crate) const SCHEMA_VERSION: i64 = 17;

pub(crate) fn install(db: &mut Connection) -> Result<()> {
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(err)?;
    if version > SCHEMA_VERSION {
        return Err("This catalogue was created by a newer version of Resonance".into());
    }
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    if version < 10 {
        install_video_schema(&tx)?;
    }
    if version < 11 {
        tx.execute_batch(
            "ALTER TABLE metadata_jobs ADD COLUMN batch_id TEXT;
         ALTER TABLE metadata_jobs ADD COLUMN batch_configuration TEXT;",
        )
        .map_err(err)?;
    }
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('metadata_jobs') WHERE name='discard_result')",
        [],
        |row| row.get::<_, bool>(0),
    ).map_err(err)? {
        tx.execute_batch("ALTER TABLE metadata_jobs ADD COLUMN discard_result INTEGER NOT NULL DEFAULT 0;")
            .map_err(err)?;
    }
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('metadata_jobs') WHERE name='cancelled_seed_generation')",
        [],
        |row| row.get::<_, bool>(0),
    ).map_err(err)? {
        tx.execute_batch(
            "ALTER TABLE metadata_jobs DROP COLUMN cancelled_seed_generation;
             DELETE FROM settings WHERE key='metadata_seed_generation';",
        )
        .map_err(err)?;
    }
    // Older releases used 'dismissed' for both removed jobs and rejected results.
    let removed = tx
        .execute(
            "DELETE FROM metadata_jobs
         WHERE status='dismissed' AND discard_result=0 AND batch_configuration IS NULL
           AND (attempt=0 OR EXISTS(SELECT 1 FROM metadata_usage u
               WHERE u.youtube_id=metadata_jobs.youtube_id AND u.status='failed'))
           AND NOT EXISTS(SELECT 1 FROM metadata_usage u
               WHERE u.youtube_id=metadata_jobs.youtube_id AND u.status='completed')",
            [],
        )
        .map_err(err)?;
    if removed > 0 {
        tx.execute(
            "DELETE FROM settings WHERE key IN ('metadata_seed_cursor','metadata_seed_done')",
            [],
        )
        .map_err(err)?;
    }
    if version < 13 {
        install_eligibility_index(&tx)?;
        tx.execute_batch(
            "DELETE FROM settings WHERE key IN ('metadata_seed_cursor','metadata_seed_done');",
        )
        .map_err(err)?;
    }
    tx.execute_batch(include_str!("eligibility.sql"))
        .map_err(err)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(err)?;
    tx.commit().map_err(err)
}

fn install_video_schema(tx: &Transaction<'_>) -> Result<()> {
    let had_jobs: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='metadata_jobs')",
        [], |row| row.get(0)
    ).map_err(err)?;
    if had_jobs {
        tx.execute_batch(
            "CREATE TEMP TABLE pending_metadata AS SELECT youtube_id,created,replace_edits
             FROM metadata_jobs WHERE manual=1 AND status IN ('queued','running');",
        )
        .map_err(err)?;
    }
    tx.execute_batch(
        "DROP TRIGGER IF EXISTS metadata_member_insert;
         DROP TRIGGER IF EXISTS metadata_member_update;
         DROP TRIGGER IF EXISTS metadata_member_remove;
         DROP TRIGGER IF EXISTS metadata_complete_update;
         DROP TRIGGER IF EXISTS tracks_insert;
         DROP TRIGGER IF EXISTS tracks_update;
         DROP TRIGGER IF EXISTS tracks_metadata_insert;
         DROP TRIGGER IF EXISTS tracks_metadata_update;
         DROP VIEW IF EXISTS searchable_tracks;
         DROP VIEW IF EXISTS metadata_incomplete_tracks;
         DROP TABLE IF EXISTS metadata_jobs;
         DROP TABLE IF EXISTS metadata_usage;
         DELETE FROM settings WHERE key IN ('metadata_seed_cursor','metadata_seed_done','metadata_retry_at');",
    )
    .map_err(err)?;
    migration::catalogue(tx)?;
    tx.execute_batch(include_str!("schema.sql")).map_err(err)?;
    if had_jobs {
        tx.execute_batch(
            "INSERT INTO metadata_jobs(youtube_id,token,created,manual,replace_edits)
             SELECT t.youtube_id,lower(hex(randomblob(16))),p.created,1,p.replace_edits
             FROM pending_metadata p JOIN tracks t USING(youtube_id) WHERE t.in_library=1;
             DROP TABLE pending_metadata;",
        )
        .map_err(err)?;
    }
    tx.execute_batch(
        "DELETE FROM search;
         INSERT INTO search(rowid,youtube_id,title,artist,album)
         SELECT rowid,youtube_id,title,artist,album FROM searchable_tracks;",
    )
    .map_err(err)?;
    Ok(())
}

fn install_eligibility_index(tx: &Transaction<'_>) -> Result<()> {
    // New and YouTube tracks use source metadata. A manual field or an applied extraction excludes the whole track.
    let source =
        "in_library=1 AND edited=0 AND json_extract(json,'$.metadata.extractionId') IS NULL";
    let incomplete = format!("{source} AND (
        NOT coalesce(json_extract(json,'$.musicTitleAvailable'),json_extract(json,'$.musicMetadata'),0)
        OR trim(artist)='')");
    tx.execute_batch(&format!(
        "DROP INDEX IF EXISTS metadata_track_members;
         DROP INDEX IF EXISTS metadata_incomplete_members;
         DROP INDEX IF EXISTS metadata_source_members;
         DROP VIEW IF EXISTS metadata_source_tracks;
         CREATE INDEX metadata_source_members ON tracks(youtube_id) WHERE {source};
         CREATE VIEW metadata_source_tracks AS
         SELECT youtube_id FROM tracks INDEXED BY metadata_source_members WHERE {source};
         CREATE INDEX metadata_incomplete_members ON tracks(youtube_id) WHERE {incomplete};
         DROP VIEW IF EXISTS metadata_incomplete_tracks;
         CREATE VIEW metadata_incomplete_tracks AS
         SELECT youtube_id FROM tracks INDEXED BY metadata_incomplete_members WHERE {incomplete};"
    ))
    .map_err(err)
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Queue,
    Confirmation,
    Extracted,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobPage {
    pub items: Vec<JobRow>,
    pub total: u32,
    pub actionable: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRow {
    pub track: Track,
    pub edit_state: MetadataEditState,
    pub token: Option<String>,
    pub status: String,
    pub replace_edits: bool,
    pub error: Option<String>,
    pub proposal: Option<Proposal>,
}

pub struct Work {
    pub track: Track,
    pub input_title: String,
    pub token: String,
    pub attempt: u32,
    pub batch: Option<Batch>,
}

pub struct Batch {
    pub id: String,
    pub configuration: Configuration,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub cached_tokens: i64,
    pub cost: Option<f64>,
    #[serde(skip)]
    pub actual_provider: Option<String>,
    #[serde(skip)]
    pub actual_model: Option<String>,
}

pub struct Outcome {
    pub usage: Usage,
    pub result: std::result::Result<Proposal, Failure>,
}

pub struct Failure {
    pub message: String,
    pub retry: bool,
    pub pause: bool,
    pub retry_after: Option<Duration>,
}

impl Failure {
    pub(super) fn terminal(message: String) -> Self {
        Self {
            message,
            retry: false,
            pause: false,
            retry_after: None,
        }
    }

    pub(super) fn transient(message: String, retry_after: Option<Duration>) -> Self {
        Self {
            message,
            retry: true,
            pause: false,
            retry_after,
        }
    }

    pub(super) fn paused(message: String) -> Self {
        Self {
            pause: true,
            ..Self::terminal(message)
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRow {
    id: i64,
    youtube_id: String,
    title: String,
    model: String,
    provider: String,
    created: i64,
    status: String,
    #[serde(flatten)]
    usage: Usage,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsagePage {
    pub items: Vec<UsageRow>,
    pub total: u32,
    pub totals: Usage,
}

impl Catalogue {
    pub fn metadata_configuration(&self) -> Result<Configuration> {
        configuration(&self.connect()?)
    }

    pub fn configure_metadata(&self, update: impl FnOnce(&mut Configuration)) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let mut configuration = configuration(&tx)?;
        let old_policy = (
            configuration.auto_extract,
            configuration.override_youtube_music,
        );
        let old_route = (configuration.model.clone(), configuration.provider.clone());
        update(&mut configuration);
        if old_route.0 != configuration.model || old_route.1 != configuration.provider {
            tx.execute("DELETE FROM settings WHERE key='metadata_retry_at'", [])
                .map_err(err)?;
        }
        let json = serde_json::to_string(&configuration).map_err(err)?;
        set_setting(&tx, "metadata_configuration", &json)?;
        if (
            configuration.auto_extract,
            configuration.override_youtube_music,
        ) != old_policy
        {
            tx.execute("DELETE FROM settings WHERE key IN ('metadata_auto','metadata_override_youtube_music')", []).map_err(err)?;
            if configuration.auto_extract {
                set_setting(&tx, "metadata_auto", "1")?;
            }
            if configuration.override_youtube_music {
                set_setting(&tx, "metadata_override_youtube_music", "1")?;
            }
            // A broader pass must revisit prior keys. Narrowing can continue the
            // same pass because earlier batches covered a superset of candidates.
            if configuration.auto_extract && (!old_policy.0 || configuration.override_youtube_music)
            {
                tx.execute(
                    "DELETE FROM settings WHERE key IN ('metadata_seed_cursor','metadata_seed_done')",
                    [],
                ).map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    }

    pub fn metadata_retry_at(&self) -> Result<Option<i64>> {
        self.connect()?
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM settings
             WHERE key='metadata_retry_at' AND CAST(value AS INTEGER)>?1",
                [now()],
                |row| row.get(0),
            )
            .optional()
            .map_err(err)
    }

    pub fn recover_metadata_jobs(&self) -> Result<()> {
        self.connect()?
            .execute(
                "UPDATE metadata_jobs
                 SET status=CASE WHEN batch_id IS NOT NULL THEN 'submitted'
                                 WHEN discard_result=1 AND batch_configuration IS NULL THEN 'dismissed'
                                 WHEN batch_configuration IS NOT NULL THEN 'failed'
                                 ELSE 'queued' END,
                     error=CASE WHEN batch_configuration IS NOT NULL AND batch_id IS NULL
                                THEN 'Batch submission was interrupted. Check the batch in OpenRouter before retrying.'
                                ELSE NULL END,
                     due=0 WHERE status='running'",
                [],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Seek through indexed candidates in bounded transactions. Triggers cover new memberships.
    pub fn seed_metadata_jobs(&self) -> Result<Option<usize>> {
        let mut db = self.connect()?;
        if !has_setting(&db, "metadata_auto")? || has_setting(&db, "metadata_seed_done")? {
            return Ok(None);
        }
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        if !has_setting(&tx, "metadata_auto")? || has_setting(&tx, "metadata_seed_done")? {
            return Ok(None);
        }
        let cursor: String = tx
            .query_row(
                "SELECT COALESCE((SELECT value FROM settings WHERE key='metadata_seed_cursor'),'')",
                [],
                |r| r.get(0),
            )
            .map_err(err)?;
        let candidates = if has_setting(&tx, "metadata_override_youtube_music")? {
            "metadata_source_tracks"
        } else {
            "metadata_incomplete_tracks"
        };
        let last: Option<String> = tx
            .query_row(
                &format!(
                    "SELECT max(youtube_id) FROM (
                 SELECT youtube_id FROM {candidates}
                 WHERE youtube_id>?1 ORDER BY youtube_id LIMIT 250
             )"
                ),
                [&cursor],
                |r| r.get(0),
            )
            .map_err(err)?;
        let Some(last) = last else {
            set_setting(&tx, "metadata_seed_done", "1")?;
            tx.commit().map_err(err)?;
            return Ok(None);
        };
        let seeded = tx
            .execute(
                &format!(
                    "INSERT INTO metadata_jobs(youtube_id,token,created)
             SELECT candidate.youtube_id,lower(hex(randomblob(16))),?3 FROM {candidates} candidate
             WHERE candidate.youtube_id>?1 AND candidate.youtube_id<=?2
             AND NOT EXISTS(SELECT 1 FROM metadata_jobs WHERE youtube_id=candidate.youtube_id)
             ON CONFLICT(youtube_id) DO NOTHING"
                ),
                params![cursor, last, now()],
            )
            .map_err(err)?;
        set_setting(&tx, "metadata_seed_cursor", &last)?;
        tx.commit().map_err(err)?;
        Ok(Some(seeded))
    }

    pub fn enqueue_metadata(&self, id: &str, replace: bool) -> Result<()> {
        validate_youtube_id(id)?;
        let db = self.connect()?;
        let changed = db
            .execute(
                "INSERT INTO metadata_jobs(youtube_id,token,created,manual,replace_edits)
             SELECT youtube_id,?2,?3,1,?4 FROM tracks WHERE youtube_id=?1 AND in_library=1
             ON CONFLICT(youtube_id) DO UPDATE SET token=excluded.token,created=excluded.created,
             manual=1,replace_edits=excluded.replace_edits,attempt=0,due=0,
             status='queued',proposal=NULL,error=NULL,batch_id=NULL,batch_configuration=NULL,discard_result=0
             WHERE metadata_jobs.status NOT IN ('queued','running','submitted')
             OR metadata_jobs.manual=0 AND metadata_jobs.status='queued'",
                params![id, new_token(), now(), replace],
            )
            .map_err(err)?;
        if changed == 0 {
            return Err("Add the track to Collections and wait for any active extraction to finish before trying again".into());
        }
        Ok(())
    }

    pub fn claim_metadata(&self) -> Result<Option<Work>> {
        let mut db = self.connect()?;
        // Read-only fast path while the catalogue is idle.
        let priority = if has_setting(&db, "metadata_auto")? {
            0
        } else {
            1
        };
        let batch = configuration(&db)?.model.ends_with(":batch");
        let exists = db
            .query_row(CLAIM_QUERY, params![now(), priority, batch], |_| Ok(()))
            .optional()
            .map_err(err)?
            .is_some();
        if !exists {
            return Ok(None);
        }
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let priority = if has_setting(&tx, "metadata_auto")? {
            0
        } else {
            1
        };
        let batch = configuration(&tx)?.model.ends_with(":batch");
        let item = tx
            .query_row(CLAIM_QUERY, params![now(), priority, batch], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u32>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })
            .optional()
            .map_err(err)?;
        let Some((id, token, attempt, json, remote_id, batch_configuration)) = item else {
            return Ok(None);
        };
        let track: Track = serde_json::from_str(&json).map_err(err)?;
        let input_title = track
            .raw_title
            .clone()
            .unwrap_or_else(|| track.title.clone());
        let batch = remote_id
            .map(|id| -> Result<_> {
                let configuration =
                    batch_configuration.ok_or("The batch configuration is missing")?;
                Ok(Batch {
                    id,
                    configuration: serde_json::from_str(&configuration).map_err(err)?,
                })
            })
            .transpose()?;
        let attempt = attempt + u32::from(batch.is_none());
        tx.execute(
            "UPDATE metadata_jobs SET status='running',attempt=?2,error=NULL WHERE youtube_id=?1",
            params![id, attempt],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(Some(Work {
            track,
            input_title,
            token,
            attempt,
            batch,
        }))
    }

    pub fn begin_metadata_batch(&self, work: &Work, config: &Configuration) -> Result<bool> {
        self.connect()?
            .execute(
                "UPDATE metadata_jobs SET batch_configuration=?3
             WHERE youtube_id=?1 AND token=?2 AND status='running' AND batch_configuration IS NULL
             AND discard_result=0",
                params![
                    work.track.youtube_id,
                    work.token,
                    serde_json::to_string(config).map_err(err)?
                ],
            )
            .map(|updated| updated != 0)
            .map_err(err)
    }

    pub fn defer_metadata_batch(
        &self,
        work: &Work,
        remote_id: &str,
        delay: Duration,
        message: Option<&str>,
    ) -> Result<()> {
        self.connect()?.execute(
            "UPDATE metadata_jobs SET status='submitted',batch_id=?3,due=?4,error=?5
             WHERE youtube_id=?1 AND token=?2 AND status='running' AND batch_configuration IS NOT NULL",
            params![work.track.youtube_id, work.token, remote_id, deadline(now(), delay), message],
        ).map_err(err)?;
        Ok(())
    }

    pub fn finish_metadata(
        &self,
        work: &Work,
        config: &Configuration,
        outcome: &Outcome,
    ) -> Result<()> {
        let id = work
            .track
            .youtube_id
            .as_deref()
            .ok_or("Missing YouTube ID")?;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let usage = &outcome.usage;
        let date = now();
        let defer_until = |delay| deadline(date, delay);
        let backoff = date + 5_000 * 4_i64.pow(work.attempt.saturating_sub(1).min(2));
        let (status, proposal, error, due) = match &outcome.result {
            Ok(proposal) => (
                "ready",
                Some(serde_json::to_string(&proposal).map_err(err)?),
                None,
                0,
            ),
            Err(failure) if failure.retry && work.attempt < 3 => (
                "queued",
                None,
                Some(failure.message.clone()),
                backoff.max(failure.retry_after.map_or(0, defer_until)),
            ),
            Err(failure) => {
                let message = if failure.retry {
                    format!("{} · retry limit reached", failure.message)
                } else {
                    failure.message.clone()
                };
                ("failed", None, Some(message), 0)
            }
        };
        let current = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM metadata_jobs
             WHERE youtube_id=?1 AND token=?2 AND status='running' AND discard_result=0 AND
               (manual=1 OR EXISTS(SELECT 1 FROM metadata_source_tracks WHERE youtube_id=?1)))",
                params![id, work.token],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?;
        let usage_status = if !current {
            "discarded"
        } else if status == "ready" {
            "completed"
        } else {
            "failed"
        };
        tx.execute(
            "INSERT INTO metadata_usage(youtube_id,title,model,provider,created,status,prompt_tokens,completion_tokens,cached_tokens,cost)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![id, work.track.title, usage.actual_model.as_deref().unwrap_or(&config.model),
                usage.actual_provider.as_deref().unwrap_or(if config.provider.is_empty() { "Automatic" } else { &config.provider }), now(), usage_status, usage.prompt_tokens,
                usage.completion_tokens, usage.cached_tokens, usage.cost]
        ).map_err(err)?;
        if current {
            if let Err(failure) = &outcome.result
                && let Some(delay) = failure.retry_after
            {
                let active_config = configuration(&tx)?;
                if active_config.model == config.model && active_config.provider == config.provider
                {
                    tx.execute(
                        "INSERT INTO settings(key,value) VALUES('metadata_retry_at',?1)
                         ON CONFLICT(key) DO UPDATE SET value=max(CAST(settings.value AS INTEGER),?1)",
                        [defer_until(delay).max(backoff)],
                    ).map_err(err)?;
                }
            }
            tx.execute(
                "UPDATE metadata_jobs SET status=?3,proposal=?4,error=?5,due=?6,batch_id=NULL,batch_configuration=NULL
                 WHERE youtube_id=?1 AND token=?2",
                params![id,work.token,status,proposal,error,due]
            ).map_err(err)?;
        } else {
            tx.execute(
                "UPDATE metadata_jobs SET status='dismissed',batch_id=NULL,batch_configuration=NULL
                 WHERE youtube_id=?1 AND token=?2 AND status='running' AND discard_result=1",
                params![id, work.token],
            )
            .map_err(err)?;
            tx.execute("DELETE FROM metadata_jobs WHERE youtube_id=?1 AND token=?2 AND status='running' AND manual=0", params![id, work.token]).map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    pub fn remove_metadata_job(&self, id: &str, token: &str) -> Result<()> {
        validate_youtube_id(id)?;
        self.connect()?.execute(
            "DELETE FROM metadata_jobs WHERE youtube_id=?1 AND token=?2 AND status IN ('queued','failed')",
            params![id, token],
        ).map_err(err)?;
        Ok(())
    }

    pub fn clear_metadata_queue(&self) -> Result<usize> {
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        history::begin(&tx, "Clear metadata queue")?;
        // Restore only jobs that still belong in Collections, without replacing newer work.
        tx.execute(
            "INSERT INTO undo_changes(event_id,sql)
             SELECT context.event_id, format(
                'INSERT INTO metadata_jobs(youtube_id,token,created,manual,replace_edits,due,attempt,error)
                 SELECT %Q,%Q,%d,%d,%d,%d,%d,%s FROM tracks
                 WHERE youtube_id=%Q AND in_library=1
                   AND (%d=1 OR EXISTS(SELECT 1 FROM metadata_source_tracks WHERE youtube_id=%Q))
                 ON CONFLICT(youtube_id) DO NOTHING;',
                 m.youtube_id,m.token,m.created,m.manual,m.replace_edits,m.due,m.attempt,
                 CASE WHEN m.error IS NULL THEN 'NULL' ELSE format('CAST(X''%s'' AS TEXT)',hex(m.error)) END,
                 m.youtube_id,m.manual,m.youtube_id)
             FROM metadata_jobs m CROSS JOIN undo_context context
             WHERE m.status='queued' AND m.discard_result=0",
            [],
        ).map_err(err)?;
        let removed = tx
            .execute(
                "DELETE FROM metadata_jobs WHERE status='queued' AND discard_result=0",
                [],
            )
            .map_err(err)?;
        // The in-progress Collections scan would otherwise refill the queue on its next batch.
        if removed > 0 && has_setting(&tx, "metadata_auto")? {
            set_setting(&tx, "metadata_seed_done", "1")?;
        }
        history::finish(&tx)?;
        tx.commit().map_err(err)?;
        Ok(removed)
    }

    pub fn dismiss_metadata(&self, id: &str, token: &str) -> Result<()> {
        validate_youtube_id(id)?;
        let db = self.connect()?;
        db.execute(
            "UPDATE metadata_jobs SET status='dismissed',proposal=NULL,error=NULL
             WHERE youtube_id=?1 AND token=?2 AND status='ready'
             AND token IS NOT (SELECT json_extract(json,'$.metadata.extractionId')
                               FROM tracks WHERE youtube_id=?1)",
            params![id, token],
        )
        .map_err(err)?;
        Ok(())
    }

    pub fn edit_metadata(&self, id: &str, edits: MetadataEdits) -> Result<()> {
        validate_youtube_id(id)?;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let json: String = tx
            .query_row(
                "SELECT json FROM tracks WHERE youtube_id=?1 AND in_library=1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(err)?
            .ok_or("Add the track to Collections before editing its metadata")?;
        if !edits.is_empty() {
            let mut track = serde_json::from_str(&json).map_err(err)?;
            apply_edits(&mut track, edits)?;
            history::begin(&tx, "Edit metadata")?;
            write_track(&tx, &track)?;
            history::finish(&tx)?;
        }
        tx.commit().map_err(err)
    }

    pub fn reset_metadata(&self, id: &str, recovered_album: Option<Option<String>>) -> Result<()> {
        validate_youtube_id(id)?;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let json: String = tx
            .query_row(
                "SELECT json FROM tracks WHERE youtube_id=?1 AND in_library=1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(err)?
            .ok_or("Add the track to Collections before resetting its metadata")?;
        let mut track: Track = serde_json::from_str(&json).map_err(err)?;
        if track.metadata.is_some() {
            let previously_extracted = track.has_extracted_metadata();
            restore_source(&mut track, recovered_album)?;
            history::begin(&tx, "Reset metadata")?;
            // Keep paid work identifiable until its response can be accounted for.
            tx.execute(
                "UPDATE metadata_jobs SET discard_result=1,proposal=NULL,error=NULL,
                 status=CASE WHEN status IN ('running','submitted') THEN status ELSE 'dismissed' END
                 WHERE youtube_id=?1",
                [id],
            )
            .map_err(err)?;
            if previously_extracted {
                tx.execute(
                    "INSERT INTO metadata_jobs(youtube_id,token,created,status,discard_result)
                     VALUES(?1,?2,?3,'dismissed',1) ON CONFLICT(youtube_id) DO NOTHING",
                    params![id, new_token(), now()],
                )
                .map_err(err)?;
            }
            write_track(&tx, &track)?;
            history::finish(&tx)?;
        }
        tx.commit().map_err(err)
    }

    #[cfg(feature = "test-tools")]
    pub fn approve_metadata(&self, id: &str, token: &str, confirmed_replace: bool) -> Result<()> {
        self.approve_metadata_with_edits(id, token, confirmed_replace, MetadataEdits::new())
    }

    pub fn approve_metadata_with_edits(
        &self,
        id: &str,
        token: &str,
        confirmed_replace: bool,
        edits: MetadataEdits,
    ) -> Result<()> {
        validate_youtube_id(id)?;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let (json, proposal, replace) = ready_proposal(&tx, id, token)?;
        if replace != confirmed_replace {
            return Err("Confirm that you want to replace previous edits".into());
        }
        history::begin(
            &tx,
            if replace {
                "Replace metadata with AI"
            } else {
                "Apply AI metadata"
            },
        )?;
        apply_ready_proposal(&tx, &json, &proposal, token.into(), edits)?;
        history::finish(&tx)?;
        tx.commit().map_err(err)
    }

    pub fn approve_all_metadata(&self) -> Result<usize> {
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        history::begin(&tx, "Confirm all AI metadata")?;
        let mut count = 0;
        let mut cursor = String::new();
        {
            let mut statement = tx
                .prepare(&format!(
                    "SELECT m.youtube_id,m.token,t.json,m.proposal
                 FROM metadata_jobs m JOIN tracks t USING(youtube_id)
                 WHERE m.youtube_id>?1 AND t.in_library=1 AND {READY_CONDITION}
                 ORDER BY m.youtube_id LIMIT 250"
                ))
                .map_err(err)?;
            loop {
                let batch = statement
                    .query_map([&cursor], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    })
                    .map_err(err)?
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(err)?;
                if batch.is_empty() {
                    break;
                }
                for (id, token, json, proposal) in batch {
                    apply_ready_proposal(&tx, &json, &proposal, token, MetadataEdits::new())?;
                    cursor = id;
                    count += 1;
                }
            }
        }
        history::finish(&tx)?;
        tx.commit().map_err(err)?;
        Ok(count)
    }

    pub fn metadata_jobs(&self, category: Category, search: &str, offset: u32) -> Result<JobPage> {
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        let condition = match category {
            Category::Queue => "m.status IN ('queued','running','submitted','failed') AND m.discard_result=0
                AND (m.manual=1 OR EXISTS(SELECT 1 FROM metadata_auto_tracks WHERE youtube_id=t.youtube_id))",
            Category::Confirmation => READY_CONDITION,
            Category::Extracted => "json_extract(t.json,'$.metadata.extractionId') IS NOT NULL",
        };
        let terms = crate::catalogue::search_terms(search);
        let join = if matches!(category, Category::Extracted) {
            "tracks t LEFT JOIN metadata_jobs m USING(youtube_id)"
        } else {
            "metadata_jobs m JOIN tracks t USING(youtube_id)"
        };
        let common = format!(
            "FROM {join} WHERE t.in_library=1 AND {condition}
             AND (NULLIF(?1,'') IS NULL OR t.rowid IN (SELECT rowid FROM search WHERE search MATCH ?1))"
        );
        let total = tx
            .query_row(&format!("SELECT count(*) {common}"), [&terms], |r| r.get(0))
            .map_err(err)?;
        let actionable = match category {
            Category::Queue => tx
                .query_row(
                    "SELECT count(*) FROM metadata_jobs WHERE status='queued' AND discard_result=0",
                    [],
                    |r| r.get(0),
                )
                .map_err(err)?,
            Category::Confirmation if !terms.is_empty() => tx
                .query_row(
                    &format!("SELECT count(*) FROM {join} WHERE t.in_library=1 AND {condition}"),
                    [],
                    |r| r.get(0),
                )
                .map_err(err)?,
            Category::Confirmation => total,
            Category::Extracted => 0,
        };
        let proposal = if matches!(category, Category::Confirmation) {
            "m.proposal"
        } else {
            "NULL"
        };
        let mut statement = tx
            .prepare(&format!(
                "SELECT t.json,m.token,m.status,m.replace_edits,m.error,{proposal} {common}
             ORDER BY m.manual DESC,m.created DESC,t.youtube_id LIMIT 30 OFFSET ?2"
            ))
            .map_err(err)?;
        let rows = statement
            .query_map(params![terms, offset], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<bool>>(3)?,
                    r.get(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })
            .map_err(err)?;
        let items = rows
            .map(|row| {
                let (json, token, status, replace_edits, error, proposal) = row.map_err(err)?;
                let track: Track = serde_json::from_str(&json).map_err(err)?;
                let proposal = proposal
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()
                    .map_err(err)?;
                Ok(JobRow {
                    edit_state: track.metadata_edit_state(),
                    track,
                    token,
                    status: if matches!(category, Category::Extracted) {
                        "extracted".into()
                    } else {
                        status.unwrap_or_default()
                    },
                    replace_edits: replace_edits.unwrap_or(false),
                    error,
                    proposal,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(JobPage {
            items,
            total,
            actionable,
        })
    }

    pub fn metadata_usage(&self, id: Option<&str>, offset: u32) -> Result<UsagePage> {
        if let Some(id) = id {
            validate_youtube_id(id)?;
        }
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        let filter = if id.is_some() {
            "WHERE youtube_id=?1"
        } else {
            "WHERE ?1 IS NULL"
        };
        let (total, totals) = tx.query_row(
            &format!("SELECT count(*),coalesce(sum(prompt_tokens),0),coalesce(sum(completion_tokens),0),
             coalesce(sum(cached_tokens),0),sum(cost) FROM metadata_usage {filter}"),
            [id], |r| Ok((r.get(0)?,read_usage(r,1)?))
        ).map_err(err)?;
        let mut statement = tx.prepare(&format!(
            "SELECT id,youtube_id,title,model,provider,created,status,prompt_tokens,completion_tokens,cached_tokens,cost
             FROM metadata_usage {filter} ORDER BY id DESC LIMIT 30 OFFSET ?2"
        )).map_err(err)?;
        let items = statement
            .query_map(params![id, offset], |r| {
                Ok(UsageRow {
                    id: r.get(0)?,
                    youtube_id: r.get(1)?,
                    title: r.get(2)?,
                    model: r.get(3)?,
                    provider: r.get(4)?,
                    created: r.get(5)?,
                    status: r.get(6)?,
                    usage: read_usage(r, 7)?,
                })
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?;
        Ok(UsagePage {
            items,
            total,
            totals,
        })
    }
}

fn deadline(now: i64, delay: Duration) -> i64 {
    now.saturating_add(i64::try_from(delay.as_millis()).unwrap_or(i64::MAX))
        .min(8_640_000_000_000_000)
}

const CLAIM_QUERY: &str = "SELECT m.youtube_id,m.token,m.attempt,t.json,m.batch_id,m.batch_configuration
    FROM metadata_jobs m JOIN tracks t USING(youtube_id)
    WHERE m.youtube_id=coalesce(
        (SELECT job.youtube_id FROM metadata_jobs job JOIN tracks member USING(youtube_id)
         WHERE job.status='submitted' AND job.due<=?1 AND member.in_library=1
         ORDER BY job.manual DESC,job.due,job.created,job.youtube_id LIMIT 1),
        (SELECT job.youtube_id FROM metadata_jobs job JOIN tracks member USING(youtube_id)
         WHERE job.status='queued' AND job.due<=?1 AND member.in_library=1
           AND COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key='metadata_retry_at'),0)<=?1
           AND job.manual>=?2
           AND (job.manual=1 OR EXISTS(SELECT 1 FROM metadata_auto_tracks i WHERE i.youtube_id=job.youtube_id))
           AND (NOT ?3 OR 4 > (SELECT count(*) FROM metadata_jobs WHERE status='submitted'))
         ORDER BY job.manual DESC,job.due,job.created,job.youtube_id LIMIT 1)
    )";

impl Catalogue {
    pub fn has_due_metadata(&self) -> Result<bool> {
        let db = self.connect()?;
        let priority = if has_setting(&db, "metadata_auto")? {
            0
        } else {
            1
        };
        let batch = configuration(&db)?.model.ends_with(":batch");
        db.query_row(CLAIM_QUERY, params![now(), priority, batch], |_| Ok(()))
            .optional()
            .map(|result| result.is_some())
            .map_err(err)
    }
}

fn configuration(db: &Connection) -> Result<Configuration> {
    let saved: Option<String> = db
        .query_row(
            "SELECT value FROM settings WHERE key='metadata_configuration'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    saved
        .map(|json| serde_json::from_str(&json).map_err(err))
        .transpose()
        .map(Option::unwrap_or_default)
}

fn read_usage(row: &rusqlite::Row<'_>, offset: usize) -> rusqlite::Result<Usage> {
    Ok(Usage {
        prompt_tokens: row.get(offset)?,
        completion_tokens: row.get(offset + 1)?,
        cached_tokens: row.get(offset + 2)?,
        cost: row.get(offset + 3)?,
        ..Usage::default()
    })
}

const READY_CONDITION: &str = "m.status='ready' AND m.discard_result=0 AND m.proposal IS NOT NULL
    AND m.token IS NOT json_extract(t.json,'$.metadata.extractionId')
    AND (m.manual=1 OR EXISTS(SELECT 1 FROM metadata_source_tracks WHERE youtube_id=t.youtube_id))";

fn ready_proposal(tx: &Transaction<'_>, id: &str, token: &str) -> Result<(String, String, bool)> {
    tx.query_row(
        &format!("SELECT t.json,m.proposal,m.replace_edits FROM metadata_jobs m JOIN tracks t USING(youtube_id)
         WHERE t.in_library=1 AND m.youtube_id=?1 AND m.token=?2 AND {READY_CONDITION}"),
        params![id,token], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    ).optional().map_err(err)?.ok_or_else(|| "The metadata suggestion changed or the track was removed".into())
}

fn apply_ready_proposal(
    tx: &Transaction<'_>,
    json: &str,
    proposal: &str,
    token: String,
    edits: MetadataEdits,
) -> Result<()> {
    let mut track: Track = serde_json::from_str(json).map_err(err)?;
    let proposal = serde_json::from_str(proposal).map_err(err)?;
    apply_proposal(&mut track, token, proposal);
    apply_edits(&mut track, edits)?;
    write_track(tx, &track)
}

fn has_setting(db: &Connection, key: &str) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)",
        [key],
        |r| r.get(0),
    )
    .map_err(err)
}

fn set_setting(db: &Connection, key: &str, value: &str) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO settings(key,value) VALUES(?1,?2)",
        params![key, value],
    )
    .map_err(err)?;
    Ok(())
}

fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
