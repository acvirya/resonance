use super::*;
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};

const PREFIX: &str = "resonance-events-v2-";
const UNDO_PREFIX: &str = "resonance-events-v3-";
const LIMIT: usize = 4 * 1024 * 1024;

// Older clients reject extra fields in a v2 membership payload. Keep their
// stream byte-compatible, and backfill retained Undo records independently.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stream {
    Standard,
    Undo,
}

impl Stream {
    fn for_event(event: &Event) -> Self {
        if event.payload.get("undoOfActionId").is_some() {
            Self::Undo
        } else {
            Self::Standard
        }
    }

    fn key(self, account: &str) -> String {
        match self {
            Self::Standard => account.to_owned(),
            // Drive permission IDs never contain a colon.
            Self::Undo => format!("undo:{account}"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    event: Event,
    label: String,
    action_origin: String,
}

#[derive(Serialize, Deserialize)]
struct Batch {
    device: Uuid,
    records: Vec<Record>,
}

pub(crate) struct Upload {
    pub name: String,
    pub body: String,
    stream: Stream,
    through: i64,
    latest: i64,
}

fn encode(batch: &Batch) -> Result<Upload> {
    let first = batch.records.first().ok_or("Empty event batch")?;
    let stream = Stream::for_event(&first.event);
    if batch
        .records
        .iter()
        .any(|r| Stream::for_event(&r.event) != stream)
    {
        return Err("Mixed listening history formats".into());
    }
    let prefix = match stream {
        Stream::Standard => PREFIX,
        Stream::Undo => UNDO_PREFIX,
    };
    let through = batch.records.last().unwrap().event.sequence;
    let latest = batch
        .records
        .iter()
        .map(|r| r.event.occurred_at)
        .max()
        .unwrap();
    let body = serde_json::to_string(batch).map_err(err)?;
    if body.len() > LIMIT {
        return Err("Event batch exceeds the Drive limit".into());
    }
    let digest = Sha256::digest(body.as_bytes());
    let name = format!(
        "{prefix}{}-{:020}-{through:020}-{latest:013}-{digest:x}",
        batch.device.simple(),
        first.event.sequence
    );
    Ok(Upload {
        name,
        body,
        stream,
        through,
        latest,
    })
}

pub(crate) fn expired(name: &str, cutoff: i64) -> Option<bool> {
    let legacy = name.starts_with("resonance-events-v1-");
    let mut fields = name
        .strip_prefix(PREFIX)
        .or_else(|| name.strip_prefix(UNDO_PREFIX))
        .or_else(|| name.strip_prefix("resonance-events-v1-"))?
        .split('-');
    Uuid::parse_str(fields.next()?).ok()?;
    let first = fields.next()?.parse::<i64>().ok()?;
    let last = fields.next()?.parse::<i64>().ok()?;
    let latest = fields.next()?.parse::<i64>().ok()?;
    let digest = fields.next()?;
    if first <= 0
        || first > last
        || latest <= 0
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
        || fields.next().is_some()
    {
        return None;
    }
    if latest < cutoff {
        Some(true)
    } else if legacy {
        None
    } else {
        Some(false)
    }
}

fn valid_event(event: &Event) -> bool {
    let data = &event.payload;
    match event.event_type.as_str() {
        "collection_add" | "collection_remove" | "favorite_add" | "favorite_remove"
        | "playlist_add" | "playlist_remove" => {
            let playlist = event.event_type.starts_with("playlist_");
            let undo = data.get("undoOfActionId");
            let expected = 1 + usize::from(playlist) + usize::from(undo.is_some());
            undo.is_none_or(|reference| {
                event.origin == "undo"
                    && reference
                        .as_str()
                        .is_some_and(|id| Uuid::parse_str(id).is_ok())
            }) && data
                .as_object()
                .is_some_and(|fields| fields.len() == expected)
                && data["youtubeId"].as_str().is_some_and(|id| !id.is_empty())
                && (!playlist || data["playlistId"].as_str().is_some_and(|id| !id.is_empty()))
        }
        _ => payload::valid(&event.event_type, data) || payload::valid_recovery(event),
    }
}

pub(super) fn identity(db: &Connection) -> Result<Uuid> {
    let id: String = db
        .query_row("SELECT history_id FROM aggregation_state", [], |row| {
            row.get(0)
        })
        .map_err(err)?;
    Uuid::parse_str(&id).map_err(err)
}

pub(super) fn ensure_tables(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS event_sources(
            event_id TEXT PRIMARY KEY, device TEXT NOT NULL, source_sequence INTEGER NOT NULL,
            UNIQUE(device,source_sequence));
          CREATE TRIGGER IF NOT EXISTS event_source_cleanup AFTER DELETE ON events BEGIN
            DELETE FROM event_sources WHERE event_id=old.event_id;
          END;
          CREATE TABLE IF NOT EXISTS event_uploads(account TEXT PRIMARY KEY, through INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS event_receipts(account TEXT, name TEXT, expires INTEGER NOT NULL, PRIMARY KEY(account,name));").map_err(err)?;
    Ok(())
}

fn advance(db: &Connection, key: &str, through: i64) -> Result<()> {
    db.execute(
        "INSERT INTO event_uploads(account,through) VALUES(?1,?2)
         ON CONFLICT(account) DO UPDATE SET through=max(through,excluded.through)",
        params![key, through],
    )
    .map_err(err)?;
    Ok(())
}

impl EventLog {
    pub(crate) fn prepare_transfer(&self) -> Result<(i64, i64)> {
        self.publish_pending()?;
        let db = self.connect()?;
        let cutoff = retention::raw_cutoff(&db)?.max(now() - retention::RAW_AGE);
        db.execute("DELETE FROM event_receipts WHERE expires<?1", [cutoff])
            .map_err(err)?;
        let ceiling = db
            .query_row("SELECT coalesce(max(sequence),0) FROM events", [], |r| {
                r.get(0)
            })
            .map_err(err)?;
        Ok((cutoff, ceiling))
    }

    pub(crate) fn pending_events(
        &self,
        account: &str,
        cutoff: i64,
        ceiling: i64,
    ) -> Result<Option<Upload>> {
        let db = self.connect()?;
        for stream in [Stream::Standard, Stream::Undo] {
            let key = stream.key(account);
            let after = db
                .query_row(
                    "SELECT through FROM event_uploads WHERE account=?1",
                    [&key],
                    |r| r.get::<_, i64>(0),
                )
                .optional()
                .map_err(err)?
                .unwrap_or_default();
            if after >= ceiling {
                continue;
            }
            if let Some(batch) = Self::read_batch(&db, stream, after, cutoff, ceiling)? {
                return Ok(Some(batch));
            }
            // No matching events remain below this stable watermark. Do not
            // rescan the entire retention window on every subsequent sync.
            advance(&db, &key, ceiling)?;
        }
        Ok(None)
    }

    fn read_batch(
        db: &Connection,
        stream: Stream,
        after: i64,
        cutoff: i64,
        ceiling: i64,
    ) -> Result<Option<Upload>> {
        let mut batch = Batch {
            device: identity(db)?,
            records: Vec::new(),
        };
        let mut query = db.prepare("SELECT e.sequence,e.event_id,e.action_id,e.event_type,e.origin,e.occurred_at,e.payload,e.schema_version,a.label,a.origin
            FROM events e JOIN actions a ON a.action_id=e.action_id
            WHERE e.sequence>?1 AND e.occurred_at>=?2 AND e.sequence<=?3
            AND (?4=0 OR e.origin='undo')
            AND NOT EXISTS(SELECT 1 FROM event_sources s WHERE s.event_id=e.event_id)
            ORDER BY e.sequence").map_err(err)?;
        let mut rows = query
            .query(params![after, cutoff, ceiling, stream == Stream::Undo])
            .map_err(err)?;
        let mut bytes = 128;
        while batch.records.len() < 512 {
            let Some(row) = rows.next().map_err(err)? else {
                break;
            };
            let record = Record {
                event: read_event(row).map_err(err)?,
                label: row.get(8).map_err(err)?,
                action_origin: row.get(9).map_err(err)?,
            };
            // Legacy records can remain in local history without blocking newer batches.
            if Stream::for_event(&record.event) != stream
                || record.event.schema_version != 1
                || record.event.occurred_at > MAX_EVENT_TIMESTAMP
                || !valid_event(&record.event)
            {
                continue;
            }
            // Keep batches within a UTC day so old history can expire independently.
            if batch.records.first().is_some_and(|first| {
                first.event.occurred_at / 86400000 != record.event.occurred_at / 86400000
            }) {
                break;
            }
            bytes += serde_json::to_vec(&record).map_err(err)?.len() + 1;
            if bytes > LIMIT && !batch.records.is_empty() {
                break;
            }
            batch.records.push(record);
        }
        if batch.records.is_empty() {
            return Ok(None);
        }
        encode(&batch).map(Some)
    }

    pub(crate) fn mark_uploaded(&self, account: &str, batch: &Upload) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        advance(&tx, &batch.stream.key(account), batch.through)?;
        tx.execute(
            "INSERT OR IGNORE INTO event_receipts VALUES(?1,?2,?3)",
            params![account, batch.name, batch.latest],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }

    pub(crate) fn received_events(
        &self,
        account: &str,
    ) -> Result<std::collections::HashSet<String>> {
        let db = self.connect()?;
        let mut query = db
            .prepare("SELECT name FROM event_receipts WHERE account=?1")
            .map_err(err)?;
        query
            .query_map([account], |r| r.get(0))
            .map_err(err)?
            .collect::<rusqlite::Result<_>>()
            .map_err(err)
    }

    pub(crate) fn import_events(
        &self,
        account: &str,
        name: &str,
        body: &str,
        cutoff: i64,
    ) -> Result<()> {
        let batch: Batch = serde_json::from_str(body).map_err(err)?;
        if encode(&batch)?.name != name || batch.records.len() > 512 {
            return Err("Invalid listening history checksum or size".into());
        }
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let own = identity(&tx)? == batch.device;
        let mut last = 0;
        let mut latest = 0;
        for record in batch.records {
            let e = record.event;
            if e.sequence <= last || e.schema_version != 1 || e.occurred_at <= 0 || !valid_event(&e)
            {
                return Err("Invalid listening history event".into());
            }
            last = e.sequence;
            latest = latest.max(e.occurred_at);
            // A legacy clock outside the renderer's Date range must not block
            // valid records in the same file or poison future listening totals.
            if e.occurred_at < cutoff || e.occurred_at > MAX_EVENT_TIMESTAMP {
                continue;
            }
            if tx.execute("INSERT INTO events(event_id,action_id,event_type,origin,occurred_at,payload,schema_version)
                VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(event_id) DO NOTHING",
                params![e.event_id,e.action_id,e.event_type,e.origin,e.occurred_at,e.payload.to_string(),e.schema_version]).map_err(err)?==0 {continue;}
            let sequence = tx.last_insert_rowid();
            // Imported playback belongs to another session. Never update active_playback.
            if !own {
                tx.execute(
                    "INSERT INTO event_sources VALUES(?1,?2,?3)",
                    params![e.event_id, batch.device.to_string(), e.sequence],
                )
                .map_err(err)?;
            }
            tx.execute("INSERT INTO actions VALUES(?1,?2,?3,?4,?5,1)
                ON CONFLICT(action_id) DO UPDATE SET last_sequence=excluded.last_sequence,event_count=event_count+1",
                params![e.action_id,record.label,record.action_origin,e.occurred_at,sequence]).map_err(err)?;
        }
        tx.execute(
            "INSERT OR IGNORE INTO event_receipts VALUES(?1,?2,?3)",
            params![account, name, latest],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }

    pub(crate) fn project_imports(&self) -> Result<()> {
        aggregation::aggregate_pending(&mut self.connect()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_out_of_range_dates_without_losing_other_events() {
        let root = tempfile::tempdir().unwrap();
        crate::catalogue::Catalogue::new(root.path()).unwrap();
        let log = EventLog::new(root.path()).unwrap();
        let record = |sequence: i64, occurred_at| Record {
            event: Event {
                sequence,
                event_id: sequence.to_string(),
                action_id: "action".into(),
                event_type: "collection_add".into(),
                origin: "user".into(),
                occurred_at,
                schema_version: 1,
                payload: json!({"youtubeId": "abcdefghijk"}),
                source_device: None,
                source_sequence: None,
            },
            label: "Add".into(),
            action_origin: "user".into(),
        };
        let upload = encode(&Batch {
            device: Uuid::new_v4(),
            records: vec![record(1, MAX_EVENT_TIMESTAMP + 1), record(2, now())],
        })
        .unwrap();
        log.import_events("account", &upload.name, &upload.body, 0)
            .unwrap();
        let events = log.detail("action", None).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_id, "2");
    }
}
