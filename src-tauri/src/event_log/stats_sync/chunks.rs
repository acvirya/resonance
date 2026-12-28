use super::*;
use std::collections::{BTreeMap, HashSet};

pub(crate) const V2: &str = "resonance-stats-v2-";
pub(crate) const PART_PREFIX: &str = "resonance-stat-part-";
const ROWS_PER_PART: usize = 5000;
const MAX_PARTS: usize = 4096;
const MAX_TOTAL: usize = 256 * 1024 * 1024;
const MAX_EXPANDED_PART: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(crate) struct Manifest {
    device: Uuid,
    revision: i64,
    pub parts: Vec<String>,
}

pub(crate) struct Publication {
    pub name: String,
    pub body: String,
    pub parts: Vec<(String, String)>,
}

fn key(device: Uuid, body: &str) -> String {
    format!(
        "{PART_PREFIX}{}-{:x}",
        device.simple(),
        Sha256::digest(body.as_bytes())
    )
}

fn group(row: &Row) -> String {
    if row.0.is_empty() {
        // Stable buckets keep a change to one track from shifting unrelated pages.
        format!("lifetime-{:02x}", Sha256::digest(row.1.as_bytes())[0] % 32)
    } else {
        row.0.chars().take(7).collect()
    }
}

fn encode(records: &[Row], budget: &mut usize) -> Result<String> {
    let data = serde_json::to_vec(records).map_err(err)?;
    if data.len() > (*budget).min(MAX_EXPANDED_PART) {
        return Err("Statistics expansion limit exceeded".into());
    }
    *budget -= data.len();
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    std::io::Write::write_all(&mut encoder, &data).map_err(err)?;
    let body =
        serde_json::to_string(&STANDARD.encode(encoder.finish().map_err(err)?)).map_err(err)?;
    if body.len() > MAX_BODY {
        return Err("Statistics part too large".into());
    }
    Ok(body)
}

fn decode(device: Uuid, name: &str, body: &str, budget: &mut usize) -> Result<Vec<Row>> {
    if body.len() > MAX_BODY || key(device, body) != name {
        return Err("Statistics part checksum mismatch".into());
    }
    let encoded: &str = serde_json::from_str(body).map_err(err)?;
    let bytes = STANDARD.decode(encoded).map_err(err)?;
    let mut data = Vec::new();
    let limit = (*budget).min(MAX_EXPANDED_PART);
    GzDecoder::new(bytes.as_slice())
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(err)?;
    if data.len() > limit {
        return Err("Statistics expansion limit exceeded".into());
    }
    *budget -= data.len();
    let records: Vec<Row> = serde_json::from_slice(&data).map_err(err)?;
    if records.is_empty()
        || records.len() > ROWS_PER_PART
        || records.iter().any(|row| group(row) != group(&records[0]))
    {
        return Err("Invalid statistics part".into());
    }
    Ok(records)
}

impl Manifest {
    pub(crate) fn read(name: &str, body: &str) -> Result<Self> {
        let (device, revision) = parse(name).ok_or("Invalid statistics manifest")?;
        if body.len() > MAX_BODY || filename(device, revision, body).replacen(PREFIX, V2, 1) != name
        {
            return Err("Invalid statistics manifest checksum".into());
        }
        let manifest: Self = serde_json::from_str(body).map_err(err)?;
        let prefix = format!("{PART_PREFIX}{}-", device.simple());
        let mut unique = HashSet::new();
        if manifest.device != device
            || manifest.revision != revision
            || manifest.parts.len() > MAX_PARTS
            || manifest.parts.iter().any(|part| {
                !unique.insert(part)
                    || !part.strip_prefix(&prefix).is_some_and(|hash| {
                        hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())
                    })
            })
        {
            return Err("Invalid statistics manifest entries".into());
        }
        Ok(manifest)
    }
}

impl EventLog {
    pub(crate) fn stats_publication(&self) -> Result<Publication> {
        let snapshot = self.snapshot()?;
        let mut grouped = BTreeMap::<String, Vec<Row>>::new();
        for row in snapshot.daily.into_iter().chain(snapshot.lifetime) {
            grouped.entry(group(&row)).or_default().push(row);
        }
        let mut parts = Vec::new();
        let mut budget = MAX_TOTAL;
        for records in grouped.values() {
            for rows in records.chunks(ROWS_PER_PART) {
                let body = encode(rows, &mut budget)?;
                parts.push((key(snapshot.device, &body), body));
            }
        }
        if parts.len() > MAX_PARTS {
            return Err("Too many statistics parts".into());
        }
        let manifest = Manifest {
            device: snapshot.device,
            revision: snapshot.revision,
            parts: parts.iter().map(|(name, _)| name.clone()).collect(),
        };
        let body = serde_json::to_string(&manifest).map_err(err)?;
        let name = filename(snapshot.device, snapshot.revision, &body).replacen(PREFIX, V2, 1);
        Ok(Publication { name, body, parts })
    }

    pub(crate) fn missing_parts(&self, manifest: &Manifest) -> Result<Vec<String>> {
        let db = self.connect()?;
        let mut query = db
            .prepare("SELECT body FROM stats_parts WHERE name=?1")
            .map_err(err)?;
        let mut missing = Vec::new();
        for name in &manifest.parts {
            let mut rows = query.query([name]).map_err(err)?;
            let valid = match rows.next().map_err(err)? {
                Some(row) => {
                    key(
                        manifest.device,
                        row.get_ref(0).map_err(err)?.as_str().map_err(err)?,
                    ) == *name
                }
                None => false,
            };
            if !valid {
                missing.push(name.clone());
            }
        }
        Ok(missing)
    }

    pub(crate) fn stage_part(
        &self,
        account: &str,
        device: Uuid,
        name: &str,
        body: &str,
    ) -> Result<()> {
        let mut budget = MAX_TOTAL;
        decode(device, name, body, &mut budget)?;
        let db = self.connect()?;
        let stored = db.execute("INSERT OR REPLACE INTO stats_parts SELECT ?1,?2,?3 WHERE EXISTS(SELECT 1 FROM peer_account WHERE account=?4)",
            params![device.to_string(),name,body,account]).map_err(err)?;
        if stored != 1 {
            return Err("Statistics account changed".into());
        }
        Ok(())
    }

    pub(crate) fn commit_parts(
        &self,
        account: &str,
        name: &str,
        manifest: &Manifest,
    ) -> Result<()> {
        let db = self.connect()?;
        let mut query = db
            .prepare("SELECT body FROM stats_parts WHERE name=?1")
            .map_err(err)?;
        let mut budget = MAX_TOTAL;
        let mut snapshot = Snapshot {
            device: manifest.device,
            revision: manifest.revision,
            daily: Vec::new(),
            lifetime: Vec::new(),
        };
        for part in &manifest.parts {
            let body: String = query.query_row([part], |r| r.get(0)).map_err(err)?;
            for row in decode(manifest.device, part, &body, &mut budget)? {
                if row.0.is_empty() {
                    snapshot.lifetime.push(row);
                } else {
                    snapshot.daily.push(row);
                }
            }
        }
        drop(query);
        drop(db);
        self.apply_stats(account, name, snapshot, Some(&manifest.parts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_import_resumes_and_only_changed_parts_cross_devices() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        for root in [&a, &b] {
            std::fs::create_dir(root.path().join("data")).unwrap();
        }
        let source = EventLog::new(a.path()).unwrap();
        let peer = EventLog::new(b.path()).unwrap();
        let db = source.connect().unwrap();
        let day = chrono::Utc::now().date_naive().to_string();
        db.execute(
            "INSERT INTO track_stats_daily VALUES(?1,'id',1,100,0,0,0,0,0,10)",
            [&day],
        )
        .unwrap();
        db.execute_batch(
            "INSERT INTO track_stats_lifetime VALUES('id',1,100,0,0,0,0,0,10);
            UPDATE local_revision SET value=1;",
        )
        .unwrap();
        let first = source.stats_publication().unwrap();
        let manifest = Manifest::read(&first.name, &first.body).unwrap();
        assert!(Manifest::read(&first.name, "{}").is_err());
        peer.stats_state("account").unwrap();
        let (part, body) = &first.parts[0];
        peer.stage_part("account", manifest.device, part, body)
            .unwrap();
        assert!(
            peer.commit_parts("account", &first.name, &manifest)
                .is_err()
        );
        let resumed = EventLog::new(b.path()).unwrap();
        assert_eq!(resumed.missing_parts(&manifest).unwrap().len(), 1);
        let (part, body) = &first.parts[1];
        assert!(
            resumed
                .stage_part("account", manifest.device, part, "corrupt")
                .is_err()
        );
        resumed
            .stage_part("account", manifest.device, part, body)
            .unwrap();
        resumed
            .commit_parts("account", &first.name, &manifest)
            .unwrap();
        db.execute_batch(
            "UPDATE track_stats_lifetime SET play_starts=2;
            UPDATE local_revision SET value=2;",
        )
        .unwrap();
        let second = source.stats_publication().unwrap();
        let updated = Manifest::read(&second.name, &second.body).unwrap();
        let missing = resumed.missing_parts(&updated).unwrap();
        assert_eq!(missing.len(), 1);
        assert!(
            resumed
                .commit_parts("account", &second.name, &updated)
                .is_err()
        );
        let read = || {
            resumed
                .connect()
                .unwrap()
                .query_row("SELECT play_starts FROM peer_lifetime", [], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap()
        };
        assert_eq!(read(), 1);
        let (part, body) = second
            .parts
            .iter()
            .find(|(name, _)| name == &missing[0])
            .unwrap();
        resumed
            .stage_part("account", updated.device, part, body)
            .unwrap();
        resumed
            .commit_parts("account", &second.name, &updated)
            .unwrap();
        assert_eq!(read(), 2);
        resumed
            .connect()
            .unwrap()
            .execute("UPDATE stats_parts SET body = 'bad' WHERE name=?1", [part])
            .unwrap();
        assert_eq!(resumed.missing_parts(&updated).unwrap(), vec![part.clone()]);
        resumed.stats_state("another-account").unwrap();
        assert_eq!(resumed.missing_parts(&updated).unwrap().len(), 2);
    }

    #[test]
    fn a_large_month_is_split_and_bounded() {
        let rows: Vec<Row> = (0..12_000)
            .map(|i| ("2026-01-01".into(), i.to_string(), [1; 8]))
            .collect();
        let device = Uuid::new_v4();
        let mut budget = MAX_TOTAL;
        let mut upload_budget = MAX_TOTAL;
        let mut count = 0;
        for part in rows.chunks(ROWS_PER_PART) {
            assert!(encode(part, &mut 1).is_err());
            let body = encode(part, &mut upload_budget).unwrap();
            let name = key(device, &body);
            assert!(decode(device, &name, &body, &mut 1).is_err());
            count += decode(device, &name, &body, &mut budget).unwrap().len();
        }
        assert_eq!(count, rows.len());
        assert_eq!(upload_budget, budget);
    }
}
