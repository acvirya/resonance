use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::Read,
};
#[cfg(test)]
use std::io::Write;

mod chunks;
pub(crate) use chunks::{Manifest, PART_PREFIX, V2};

const PREFIX: &str = "resonance-stats-v1-";
const MAX_EXPANDED: usize = 64 * 1024 * 1024;
const MAX_BODY: usize = 4 * 1024 * 1024;

type Row = (String, String, [i64; 8]);
#[derive(Serialize, Deserialize)]
struct Snapshot {
    device: Uuid,
    revision: i64,
    daily: Vec<Row>,
    lifetime: Vec<Row>,
}

pub(crate) fn parse(name: &str) -> Option<(Uuid, i64)> {
    let (id, rest) = name
        .strip_prefix(PREFIX)
        .or_else(|| name.strip_prefix(V2))?
        .split_once('-')?;
    let (rev, hash) = rest.split_once('-')?;
    if id.len() != 32
        || rev.len() != 20
        || hash.len() != 64
        || !hash.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    let revision = rev.parse::<i64>().ok()?;
    (revision > 0).then_some((Uuid::parse_str(id).ok()?, revision))
}

fn filename(device: Uuid, revision: i64, body: &str) -> String {
    format!(
        "{PREFIX}{}-{revision:020}-{:x}",
        device.simple(),
        Sha256::digest(body.as_bytes())
    )
}

fn rows(db: &Connection, sql: &str) -> Result<Vec<Row>> {
    let mut query = db.prepare(sql).map_err(err)?;
    query
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                [
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ],
            ))
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
}

pub(crate) struct State {
    pub device: Uuid,
    pub revision: i64,
    pub peers: HashMap<Uuid, String>,
}

impl EventLog {
    pub(crate) fn stats_state(&self, account: &str) -> Result<State> {
        let mut db = self.connect()?;
        aggregation::aggregate_pending(&mut db)?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS stats_parts(device TEXT NOT NULL, name TEXT PRIMARY KEY, body TEXT NOT NULL);").map_err(err)?;
        if !tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM peer_account WHERE account=?1)",
                [account],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            tx.execute_batch("DELETE FROM stats_parts; DELETE FROM peer_account; DELETE FROM peer_snapshots; DELETE FROM peer_daily; DELETE FROM peer_lifetime;").map_err(err)?;
            tx.execute("INSERT INTO peer_account VALUES(?1)", [account])
                .map_err(err)?;
        }
        let cutoff = aggregation::daily_cutoff(now()).to_string();
        tx.execute("DELETE FROM peer_daily WHERE report_day<?1", [&cutoff])
            .map_err(err)?;
        let peers = tx
            .prepare("SELECT name FROM peer_snapshots")
            .map_err(err)?
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(err)?
            .map(|row| {
                let name = row.map_err(err)?;
                let (id, _) = parse(&name).ok_or("Invalid saved statistics revision")?;
                Ok((id, name))
            })
            .collect::<Result<_>>()?;
        let device = transfer::identity(&tx)?;
        let revision = tx
            .query_row("SELECT value FROM local_revision", [], |r| r.get(0))
            .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(State {
            device,
            revision,
            peers,
        })
    }

    fn snapshot(&self) -> Result<Snapshot> {
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        let snapshot = Snapshot {
            device: transfer::identity(&tx)?,
            revision: tx
                .query_row("SELECT value FROM local_revision", [], |r| r.get(0))
                .map_err(err)?,
            daily: rows(
                &tx,
                "SELECT * FROM track_stats_daily ORDER BY report_day,youtube_id",
            )?,
            lifetime: rows(
                &tx,
                "SELECT '',* FROM track_stats_lifetime ORDER BY youtube_id",
            )?,
        };
        tx.commit().map_err(err)?;
        Ok(snapshot)
    }

    #[cfg(test)]
    fn stats_export(&self) -> Result<(String, String)> {
        let snapshot = self.snapshot()?;
        let data = serde_json::to_vec(&snapshot).map_err(err)?;
        if data.len() > MAX_EXPANDED {
            return Err("Listening statistics exceed the snapshot limit".into());
        }
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&data).map_err(err)?;
        let body =
            serde_json::to_string(&STANDARD.encode(encoder.finish().map_err(err)?)).map_err(err)?;
        if body.len() > MAX_BODY {
            return Err("Listening statistics exceed the transfer limit".into());
        }
        Ok((filename(snapshot.device, snapshot.revision, &body), body))
    }

    pub(crate) fn stats_import(&self, account: &str, name: &str, body: &str) -> Result<()> {
        let (device, revision) = parse(name).ok_or("Invalid statistics revision")?;
        if body.len() > MAX_BODY || filename(device, revision, body) != name {
            return Err("Invalid statistics checksum".into());
        }
        let encoded: &str = serde_json::from_str(body).map_err(err)?;
        let compressed = STANDARD.decode(encoded).map_err(err)?;
        let mut data = Vec::new();
        GzDecoder::new(compressed.as_slice())
            .take(MAX_EXPANDED as u64 + 1)
            .read_to_end(&mut data)
            .map_err(err)?;
        if data.len() > MAX_EXPANDED {
            return Err("Statistics snapshot too large".into());
        }
        let snapshot: Snapshot = serde_json::from_slice(&data).map_err(err)?;
        if snapshot.device != device || snapshot.revision != revision {
            return Err("Statistics identity mismatch".into());
        }

        self.apply_stats(account, name, snapshot, None)
    }

    fn apply_stats(
        &self,
        account: &str,
        name: &str,
        snapshot: Snapshot,
        keep: Option<&[String]>,
    ) -> Result<()> {
        let device = snapshot.device;
        let revision = snapshot.revision;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        if transfer::identity(&tx)? == device
            || !tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM peer_account WHERE account=?1)",
                    [account],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(err)?
        {
            return Err("Invalid statistics account or device".into());
        }
        let id = device.to_string();
        let previous: Option<(i64, String)> = tx
            .query_row(
                "SELECT revision,name FROM peer_snapshots WHERE device=?1",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        if let Some((old, old_name)) = previous {
            if old == revision && old_name != name {
                return Err("Conflicting statistics revisions".into());
            }
            if old >= revision {
                return Ok(());
            }
        }
        let cutoff = aggregation::daily_cutoff(now()).to_string();
        tx.execute("DELETE FROM peer_daily WHERE device=?1", [&id])
            .map_err(err)?;
        tx.execute("DELETE FROM peer_lifetime WHERE device=?1", [&id])
            .map_err(err)?;
        for (daily, records) in [(true, snapshot.daily), (false, snapshot.lifetime)] {
            let mut insert = tx
                .prepare(if daily {
                    "INSERT INTO peer_daily VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)"
                } else {
                    "INSERT INTO peer_lifetime VALUES(?1,?3,?4,?5,?6,?7,?8,?9,?10,?11)"
                })
                .map_err(err)?;
            for (day, track, m) in records {
                if track.is_empty()
                    || track.len() > 128
                    || m.iter().any(|v| !(0..=i64::MAX / 1000000).contains(v))
                    || m[0] == 0
                    || m[2..7].iter().any(|&v| v > m[0])
                    || (daily && day.parse::<chrono::NaiveDate>().is_err())
                    || (!daily && !day.is_empty())
                {
                    return Err("Invalid listening statistics row".into());
                }
                if daily && day < cutoff {
                    continue;
                }
                insert
                    .execute(params![
                        id, day, track, m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7]
                    ])
                    .map_err(err)?;
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO peer_snapshots VALUES(?1,?2,?3)",
            params![id, revision, name],
        )
        .map_err(err)?;

        if let Some(parts) = keep {
            let names = serde_json::to_string(parts).map_err(err)?;
            tx.execute("DELETE FROM stats_parts WHERE device=?1 AND name NOT IN (SELECT value FROM json_each(?2))", params![id, names]).map_err(err)?;
        }
        tx.commit().map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_only_the_owners_contribution_and_rejects_corrupt_or_stale_data() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        for dir in [&root, &other] {
            std::fs::create_dir(dir.path().join("data")).unwrap();
        }
        let a = EventLog::new(root.path()).unwrap();
        let b = EventLog::new(other.path()).unwrap();
        b.stats_state("account").unwrap();
        let db = a.connect().unwrap();
        db.execute_batch(
            "INSERT INTO track_stats_lifetime VALUES('id',1,100,0,0,0,0,0,10);
        UPDATE local_revision SET value=1;",
        )
        .unwrap();
        let (first, body) = a.stats_export().unwrap();
        b.stats_import("account", &first, &body).unwrap();
        db.execute_batch(
            "UPDATE track_stats_lifetime SET play_starts=3,listened_ms=300;
            UPDATE local_revision SET value=2;",
        )
        .unwrap();
        let (second, updated) = a.stats_export().unwrap();
        assert!(b.stats_import("account", &second, &body).is_err());
        b.stats_import("account", &second, &updated).unwrap();
        b.stats_import("account", &first, &body).unwrap();
        let peer = b.connect().unwrap();
        assert_eq!(
            peer.query_row(
                "SELECT play_starts,listened_ms FROM combined_lifetime",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            )
            .unwrap(),
            (3, 300)
        );
        assert_eq!(b.stats_state("account").unwrap().revision, 0);
        assert!(b.stats_state("other").unwrap().peers.is_empty());
    }
}
