use super::{OpenAiAuth, Proposal, Result, Service, err};
use crate::{
    catalogue::{Catalogue, LOCAL_COVER_SQL, metadata::MetadataEditState},
    history,
    models::{Track, validate_youtube_id},
    persistence::{Database, now},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Configuration {
    pub auto_extract: bool,
    #[serde(default)]
    pub override_youtube_music: bool,
    #[serde(default)]
    pub auto_confirm: bool,
    #[serde(default)]
    pub service: Service,
    #[serde(default)]
    pub open_ai_auth: OpenAiAuth,
    pub model: String,
    pub provider: String,
    pub reasoning: String,
}

impl Default for Configuration {
    fn default() -> Self {
        Self {
            auto_extract: false,
            override_youtube_music: false,
            auto_confirm: false,
            service: Service::default(),
            open_ai_auth: OpenAiAuth::default(),
            model: "z-ai/glm-5.3-flash".into(),
            provider: String::new(),
            reasoning: "default".into(),
        }
    }
}

impl Configuration {
    pub(super) fn same_route(&self, other: &Self) -> bool {
        self.service == other.service
            && self.model == other.model
            && self.provider == other.provider
            && self.reasoning == other.reasoning
            && (self.service != Service::OpenAi || self.open_ai_auth == other.open_ai_auth)
    }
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
    pub failed: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRow {
    pub track: Track,
    pub has_local_cover: bool,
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
    pub manual: bool,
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

#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub retry: bool,
    pub network: bool,
    pub before_send: bool,
    pub pause: bool,
    pub retry_after: Option<Duration>,
}

impl Failure {
    pub(super) fn terminal(message: String) -> Self {
        Self {
            message,
            retry: false,
            network: false,
            before_send: false,
            pause: false,
            retry_after: None,
        }
    }

    pub(super) fn transient(message: String, retry_after: Option<Duration>) -> Self {
        Self {
            message,
            retry: true,
            network: false,
            before_send: false,
            pause: false,
            retry_after,
        }
    }

    pub(crate) fn network(message: String) -> Self {
        Self {
            network: true,
            ..Self::transient(message, None)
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

/// Extraction configuration, jobs, and usage for an initialized catalogue profile.
#[derive(Clone)]
pub struct MetadataStore {
    database: Database,
}

impl MetadataStore {
    pub fn new(catalogue: &Catalogue) -> Self {
        Self {
            database: catalogue.database().clone(),
        }
    }

    pub(super) fn root(&self) -> &Path {
        self.database.root()
    }

    pub(super) fn connect(&self) -> Result<Connection> {
        self.database.connect()
    }

    pub(super) async fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(Self) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let store = self.clone();
        tokio::task::spawn_blocking(move || operation(store))
            .await
            .map_err(err)?
    }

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
        let old_route = configuration.clone();
        update(&mut configuration);
        if !configuration.same_route(&old_route) {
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

    pub fn retry_failed_metadata(&self) -> Result<usize> {
        // Keep the original queue order and edit policy. A new token invalidates stale actions.
        self.connect()?
            .execute(
                &format!(
                    "UPDATE metadata_jobs AS m SET token=lower(hex(randomblob(16))),
                     manual=1,attempt=0,due=0,status='queued',proposal=NULL,error=NULL,
                     batch_id=NULL,batch_configuration=NULL WHERE {FAILED_CONDITION}"
                ),
                [],
            )
            .map_err(err)
    }

    pub fn claim_metadata(&self) -> Result<Option<Work>> {
        self.claim_available_metadata(true, true, None)
    }

    pub(super) fn claim_available_metadata(
        &self,
        submitted: bool,
        queued: bool,
        expected: Option<&Configuration>,
    ) -> Result<Option<Work>> {
        let mut db = self.connect()?;
        // Read-only fast path while the catalogue is idle.
        let priority = if crate::network::online() && has_setting(&db, "metadata_auto")? {
            0
        } else {
            1
        };
        let batch = configuration(&db)?.model.ends_with(":batch");
        let exists = db
            .query_row(
                CLAIM_QUERY,
                params![
                    now(),
                    priority,
                    batch,
                    submitted,
                    queued,
                    crate::network::online()
                ],
                |_| Ok(()),
            )
            .optional()
            .map_err(err)?
            .is_some();
        if !exists {
            return Ok(None);
        }
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let priority = if crate::network::online() && has_setting(&tx, "metadata_auto")? {
            0
        } else {
            1
        };
        let active = configuration(&tx)?;
        if expected.is_some_and(|expected| !active.same_route(expected)) {
            return Ok(None);
        }
        let batch = active.model.ends_with(":batch");
        let item = tx
            .query_row(
                CLAIM_QUERY,
                params![
                    now(),
                    priority,
                    batch,
                    submitted,
                    queued,
                    crate::network::online()
                ],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, u32>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, bool>(6)?,
                    ))
                },
            )
            .optional()
            .map_err(err)?;
        let Some((id, token, attempt, json, remote_id, batch_configuration, manual)) = item else {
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
            manual,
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
    ) -> Result<bool> {
        let id = work
            .track
            .youtube_id
            .as_deref()
            .ok_or("Missing YouTube ID")?;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        if !work.manual
            && outcome
                .result
                .as_ref()
                .is_err_and(|failure| failure.network)
            && tx
                .execute(
                    "UPDATE metadata_jobs SET status='queued',attempt=max(0,attempt-1),
                    due=?3,error='Waiting for connection',batch_configuration=NULL
                 WHERE youtube_id=?1 AND token=?2 AND status='running' AND discard_result=0",
                    params![id, work.token, now() + 30_000],
                )
                .map_err(err)?
                > 0
        {
            tx.commit().map_err(err)?;
            return Ok(false);
        }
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
            params![id, work.track.title, config.service.model_id(usage.actual_model.as_deref().unwrap_or(&config.model)),
                usage.actual_provider.as_deref().unwrap_or(if config.provider.is_empty() { "Automatic" } else { &config.provider }), now(), usage_status, usage.prompt_tokens,
                usage.completion_tokens, usage.cached_tokens, usage.cost]
        ).map_err(err)?;
        let mut confirmed = false;
        if current {
            if let Err(failure) = &outcome.result
                && let Some(delay) = failure.retry_after
            {
                let active_config = configuration(&tx)?;
                if active_config.same_route(config) {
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
            if status == "ready" && configuration(&tx)?.auto_confirm {
                confirmed = super::review::auto_confirm(&tx, id, &work.token)?;
            }
        } else {
            tx.execute(
                "UPDATE metadata_jobs SET status='dismissed',batch_id=NULL,batch_configuration=NULL
                 WHERE youtube_id=?1 AND token=?2 AND status='running' AND discard_result=1",
                params![id, work.token],
            )
            .map_err(err)?;
            tx.execute("DELETE FROM metadata_jobs WHERE youtube_id=?1 AND token=?2 AND status='running' AND manual=0", params![id, work.token]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
        Ok(confirmed)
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

    pub fn clear_extracted_history(&self) -> Result<usize> {
        self.connect()?
            .execute(
                &format!(
                    "INSERT INTO cleared_metadata_history(youtube_id,extraction_id)
                 SELECT t.youtube_id,json_extract(t.json,'$.metadata.extractionId')
                 FROM tracks t WHERE t.in_library=1 AND {EXTRACTED_CONDITION}
                 ON CONFLICT(youtube_id) DO UPDATE SET extraction_id=excluded.extraction_id"
                ),
                [],
            )
            .map_err(err)
    }

    pub fn metadata_jobs(&self, category: Category, search: &str, offset: u32) -> Result<JobPage> {
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        let condition = match category {
            Category::Queue => "m.status IN ('queued','running','submitted','failed') AND m.discard_result=0
                AND (m.manual=1 OR EXISTS(SELECT 1 FROM metadata_auto_tracks WHERE youtube_id=t.youtube_id))",
            Category::Confirmation => READY_CONDITION,
            Category::Extracted => EXTRACTED_CONDITION,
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
            Category::Confirmation | Category::Extracted if !terms.is_empty() => tx
                .query_row(
                    &format!("SELECT count(*) FROM {join} WHERE t.in_library=1 AND {condition}"),
                    [],
                    |r| r.get(0),
                )
                .map_err(err)?,
            Category::Confirmation | Category::Extracted => total,
        };
        let failed = if matches!(category, Category::Queue) {
            tx.query_row(
                &format!("SELECT count(*) FROM metadata_jobs m WHERE {FAILED_CONDITION}"),
                [],
                |r| r.get(0),
            )
            .map_err(err)?
        } else {
            0
        };
        let proposal = if matches!(category, Category::Confirmation) {
            "m.proposal"
        } else {
            "NULL"
        };
        let order = match category {
            Category::Queue => {
                "CASE m.status WHEN 'running' THEN 0 WHEN 'submitted' THEN 1
                  WHEN 'queued' THEN CASE
                    WHEN m.manual=0 AND NOT ?4 THEN 4
                    WHEN m.due>?3 THEN 3 ELSE 2 END
                  ELSE 5 END,
                 CASE WHEN m.status='queued' AND m.due>?3 THEN m.due END,
                 m.manual DESC,m.due,m.created,t.youtube_id"
            }
            _ => "m.created IS NULL,m.created,t.youtube_id",
        };
        let mut statement = tx
            .prepare(&format!(
                "SELECT t.json,m.token,m.status,m.replace_edits,m.error,{proposal},
                    EXISTS(SELECT 1 FROM assets WHERE assets.youtube_id=t.youtube_id
                           AND {LOCAL_COVER_SQL})
             {common}
             ORDER BY {order} LIMIT 30 OFFSET ?2"
            ))
            .map_err(err)?;
        let read_row = |r: &rusqlite::Row<'_>| {
            Ok((
                r.get::<_, String>(0)?,
                r.get(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<bool>>(3)?,
                r.get(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, bool>(6)?,
            ))
        };
        let rows = match category {
            Category::Queue => statement.query_map(
                params![terms, offset, now(), has_setting(&tx, "metadata_auto")?],
                read_row,
            ),
            _ => statement.query_map(params![terms, offset], read_row),
        }
        .map_err(err)?;
        let items = rows
            .map(|row| {
                let (json, token, status, replace_edits, error, proposal, has_local_cover) =
                    row.map_err(err)?;
                let track: Track = serde_json::from_str(&json).map_err(err)?;
                let proposal = proposal
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()
                    .map_err(err)?;
                Ok(JobRow {
                    has_local_cover,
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
            failed,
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

const CLAIM_QUERY: &str = "SELECT m.youtube_id,m.token,m.attempt,t.json,m.batch_id,m.batch_configuration,m.manual
    FROM metadata_jobs m JOIN tracks t USING(youtube_id)
    WHERE m.youtube_id=coalesce(
        (SELECT job.youtube_id FROM metadata_jobs job JOIN tracks member USING(youtube_id)
         WHERE ?4 AND job.status='submitted' AND job.due<=?1 AND (job.manual=1 OR ?6)
           AND (member.in_library=1 OR job.discard_result=1)
         ORDER BY job.manual DESC,job.due,job.created,job.youtube_id LIMIT 1),
        (SELECT job.youtube_id FROM metadata_jobs job JOIN tracks member USING(youtube_id)
         WHERE ?5 AND job.status='queued' AND job.due<=?1 AND member.in_library=1
           AND COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key='metadata_retry_at'),0)<=?1
           AND job.manual>=?2
           AND (job.manual=1 OR EXISTS(SELECT 1 FROM metadata_auto_tracks i WHERE i.youtube_id=job.youtube_id))
           AND (NOT ?3 OR 4 > (SELECT count(*) FROM metadata_jobs WHERE status='submitted'))
         ORDER BY job.manual DESC,job.due,job.created,job.youtube_id LIMIT 1)
    )";

impl MetadataStore {
    // Notifications handle new work. A bounded recovery timer covers missed signals
    // and external changes to credentials without repeatedly claiming blocked jobs.
    pub(crate) fn resume_network_jobs(&self) -> Result<()> {
        self.connect()?
            .execute(
                "UPDATE metadata_jobs SET due=0 WHERE status IN ('queued','submitted')
             AND error='Waiting for connection'",
                [],
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn next_metadata_delay(&self) -> Result<std::time::Duration> {
        let db = self.connect()?;
        let current = now();
        let due: Option<i64> = db.query_row(
            "SELECT MIN(ready) FROM (
                SELECT CASE WHEN status='submitted' THEN due ELSE MAX(due,
                    COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key='metadata_retry_at'),0))
                END AS ready FROM metadata_jobs WHERE status IN ('queued','submitted')
            ) WHERE ready > ?1",
            [current], |row| row.get(0),
        ).map_err(err)?;
        let delay = due.map_or(60_000, |time| time.saturating_sub(current).clamp(1, 60_000));
        Ok(std::time::Duration::from_millis(delay as u64))
    }

    pub fn has_due_metadata(&self) -> Result<bool> {
        let db = self.connect()?;
        let priority = if crate::network::online() && has_setting(&db, "metadata_auto")? {
            0
        } else {
            1
        };
        let batch = configuration(&db)?.model.ends_with(":batch");
        db.query_row(
            CLAIM_QUERY,
            params![now(), priority, batch, true, true, crate::network::online()],
            |_| Ok(()),
        )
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

const EXTRACTED_CONDITION: &str = "json_extract(t.json,'$.metadata.extractionId') IS NOT NULL
    AND NOT EXISTS(SELECT 1 FROM cleared_metadata_history h WHERE h.youtube_id=t.youtube_id
        AND h.extraction_id=json_extract(t.json,'$.metadata.extractionId'))";

pub(super) const READY_CONDITION: &str =
    "m.status='ready' AND m.discard_result=0 AND m.proposal IS NOT NULL
    AND m.token IS NOT json_extract(t.json,'$.metadata.extractionId')
    AND (m.manual=1 OR EXISTS(SELECT 1 FROM metadata_source_tracks WHERE youtube_id=t.youtube_id))";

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

const FAILED_CONDITION: &str = "m.status='failed' AND m.discard_result=0
    AND (m.manual=1 OR EXISTS(SELECT 1 FROM metadata_auto_tracks WHERE youtube_id=m.youtube_id))
    AND EXISTS(SELECT 1 FROM tracks WHERE youtube_id=m.youtube_id AND in_library=1)";

pub(super) fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
