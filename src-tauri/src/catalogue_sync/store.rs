use super::{CHECKSUM_MISMATCH, HISTORY_LOST, Result, err, protocol::*};
use crate::{
    catalogue::{
        Catalogue,
        backup::{portable, read_cover},
        metadata,
    },
    models::Track,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use tokio_util::sync::CancellationToken;

const CAPTURE_ENTITIES: u32 = 48;
type Registers = BTreeMap<String, Vec<Claim>>;

pub(crate) fn install(db: &mut Connection) -> Result<()> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let version: i64 = tx
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(err)?;
    if version >= 19 {
        return Ok(());
    }
    if version < 18 {
        tx.execute_batch(
            "DROP TRIGGER IF EXISTS sync_undo_capture;
         DROP TRIGGER IF EXISTS sync_track_insert;
         DROP TRIGGER IF EXISTS sync_track_delete;
         DROP TRIGGER IF EXISTS sync_playlist_insert;
         DROP TRIGGER IF EXISTS sync_playlist_delete;",
        )
        .map_err(err)?;
        tx.execute_batch(include_str!("schema.sql").trim_start_matches('\u{feff}'))
            .map_err(err)?;
        // Older triggers could omit some of an Undo action's entities.
        let enrolled: bool = tx
            .query_row(
                "SELECT account IS NOT NULL FROM sync_state WHERE row=1",
                [],
                |row| row.get(0),
            )
            .map_err(err)?;
        if enrolled {
            block_legacy_undo(&tx)?;
        }
    }
    repair_missing_members(&tx)?;
    tx.pragma_update(None, "user_version", 19).map_err(err)?;
    tx.commit().map_err(err)
}

fn repair_missing_members(db: &Connection) -> Result<()> {
    let missing = db
        .prepare(
            "SELECT r.entity,r.item FROM sync_registers r
             JOIN playlists p ON p.id=r.entity
             JOIN tracks t ON t.youtube_id=r.item AND t.in_library=1 AND t.removed=0
             WHERE r.kind='member' AND r.field='position'
               AND NOT EXISTS(SELECT 1 FROM playlist_tracks m
                              WHERE m.playlist_id=r.entity AND m.youtube_id=r.item)
               AND NOT EXISTS(SELECT 1 FROM sync_dirty d
                              WHERE d.kind='member' AND d.entity=r.entity AND d.item=r.item)",
        )
        .map_err(err)?
        .query_map([], member_key)
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    if !missing.is_empty() {
        db.execute("UPDATE sync_state SET applying=1 WHERE row=1", [])
            .map_err(err)?;
        for key in missing {
            // A local re-add may already have a new token queued for capture.
            if published_incarnation(db, "playlist", &key.entity)?
                && published_incarnation(db, "track", &key.item)?
                && project_member(db, &key)?
            {
                block_member_undo(db, &key)?;
            }
        }
        db.execute("UPDATE sync_state SET applying=0 WHERE row=1", [])
            .map_err(err)?;
    }
    Ok(())
}

fn published_incarnation(db: &Connection, kind: &str, id: &str) -> Result<bool> {
    let records = registers(db, &Entity::new(kind, id, ""))?;
    let published = projected(&records, "exists", &[]).and_then(|claim| claim.field.value.as_str());
    Ok(published.is_some() && published == incarnation(db, kind, id)?.as_deref())
}

fn block_legacy_undo(db: &Connection) -> Result<()> {
    db.execute_batch(
        "INSERT INTO sync_undo_blocked SELECT DISTINCT event_id FROM undo_changes
         WHERE sql LIKE '% tracks %' OR sql LIKE '% tracks(%'
            OR sql LIKE '% playlists %' OR sql LIKE '% playlists(%'
            OR sql LIKE '% playlist_tracks %' OR sql LIKE '% playlist_tracks(%'
         ON CONFLICT DO NOTHING;",
    )
    .map_err(err)
}

fn decode<T: DeserializeOwned>(value: &str) -> Result<T> {
    serde_json::from_str(value).map_err(err)
}

pub(super) fn hash(value: &[u8]) -> String {
    format!("{:x}", Sha256::digest(value))
}

fn clock(db: &Connection) -> Result<Clock> {
    db.prepare("SELECT device,seq FROM sync_progress")
        .map_err(err)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?
        .collect::<rusqlite::Result<Clock>>()
        .map_err(err)
}

fn registers(db: &Connection, key: &Entity) -> Result<Registers> {
    let mut statement = db
        .prepare_cached(
            "SELECT field,claims FROM sync_registers WHERE kind=?1 AND entity=?2 AND item=?3",
        )
        .map_err(err)?;
    let mut result = Registers::new();
    let rows = statement
        .query_map(params![key.kind, key.entity, key.item], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(err)?;
    for row in rows {
        let (field, claims) = row.map_err(err)?;
        result.insert(field, decode(&claims)?);
    }
    Ok(result)
}

fn incarnation(db: &Connection, kind: &str, id: &str) -> Result<Option<String>> {
    db.query_row(
        "SELECT token FROM sync_incarnations WHERE kind=?1 AND entity=?2",
        params![kind, id],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}

fn live_scopes(registers: &Registers) -> BTreeSet<String> {
    let Some(claims) = registers.get("exists") else {
        return BTreeSet::new();
    };
    if claims.iter().any(|claim| claim.field.value.is_null()) {
        return BTreeSet::new();
    }
    claims
        .iter()
        .filter_map(|c| c.field.value.as_str().map(str::to_owned))
        .collect()
}

fn projected<'a>(
    registers: &'a Registers,
    field: &str,
    scopes: &[&BTreeSet<String>],
) -> Option<&'a Claim> {
    let claims = registers.get(field)?;
    winner(
        field,
        claims.iter().filter(|claim| {
            claim.field.scope.len() == scopes.len()
                && claim
                    .field
                    .scope
                    .iter()
                    .zip(scopes)
                    .all(|(token, scopes)| scopes.contains(token))
        }),
    )
}

fn current_fields(db: &Connection, key: &Entity) -> Result<BTreeMap<String, Field>> {
    let mut fields = BTreeMap::new();
    let mut put = |field: &str, value: Value, scope: &[String], manual| {
        fields.insert(
            field.into(),
            Field {
                value,
                scope: scope.to_vec(),
                manual,
            },
        );
    };
    let id = &key.entity;
    if key.kind == "member" {
        let Some(playlist) = incarnation(db, "playlist", id)? else {
            return Ok(fields);
        };
        let Some(track) = incarnation(db, "track", &key.item)? else {
            return Ok(fields);
        };
        let pos: Option<i64> = db
            .query_row(
                "SELECT position FROM playlist_tracks WHERE playlist_id=?1 AND youtube_id=?2",
                params![id, key.item],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        put("position", json!(pos), &[playlist, track], false);
        return Ok(fields);
    }
    let token = incarnation(db, &key.kind, id)?;
    if key.kind == "track" {
        let row: Option<(String, bool, i64)> = db.query_row(
            "SELECT json,favorite,added FROM tracks WHERE youtube_id=?1 AND in_library=1 AND removed=0",
            [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).optional().map_err(err)?;
        if let (Some((raw, favorite, added)), Some(token)) = (row, token) {
            let (source, overrides) = metadata::sync_fields(&portable(decode::<Track>(&raw)?)?);
            put("exists", json!(&token), &[], false);
            let scope = [token];
            put("source", json!(source), &scope, false);
            put("favorite", json!(favorite), &scope, false);
            put("added", json!(added.max(0)), &scope, false);
            let overrides: BTreeMap<_, _> =
                overrides.into_iter().map(|(k, v, m)| (k, (v, m))).collect();
            for (field, empty) in [
                ("titles", json!([])),
                ("artists", json!([])),
                ("context", Value::Null),
                ("album", Value::Null),
                ("extraction", Value::Null),
            ] {
                let (value, manual) = overrides.get(field).cloned().unwrap_or((empty, false));
                put(field, value, &scope, manual);
            }
        } else {
            put("exists", Value::Null, &[], false);
        }
    } else {
        let row: Option<(String, bool, Option<String>)> = db
            .query_row(
                "SELECT name,pinned,cover FROM playlists WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)?;
        if let (Some((name, pinned, cover)), Some(token)) = (row, token) {
            put("exists", json!(&token), &[], false);
            let scope = [token];
            put("name", json!(name), &scope, false);
            put("pinned", json!(pinned), &scope, false);
            put(
                "cover",
                read_cover(cover.as_deref()).unwrap_or(Value::Null),
                &scope,
                false,
            );
        } else {
            put("exists", Value::Null, &[], false);
        }
    }
    Ok(fields)
}

fn save_packet(db: &Connection, packet: &Packet) -> Result<()> {
    let mut progress = clock(db)?;
    progress.insert(packet.device.clone(), packet.seq);
    if !validate_clock(&progress) {
        return Err("Catalogue sync device limit exceeded.".into());
    }
    for patch in &packet.patches {
        let key = &patch.key;
        let mut statement = db.prepare_cached(
            "SELECT claims FROM sync_registers WHERE kind=?1 AND entity=?2 AND item=?3 AND field=?4",
        ).map_err(err)?;
        let mut claims = statement
            .query_row(params![key.kind, key.entity, key.item, patch.field], |r| {
                r.get::<_, String>(0)
            })
            .optional()
            .map_err(err)?
            .as_deref()
            .map(decode)
            .transpose()?
            .unwrap_or_default();
        merge(&mut claims, packet, &patch.data);
        db.execute(
            "INSERT INTO sync_registers VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(kind,entity,item,field) DO UPDATE SET claims=excluded.claims",
            params![
                key.kind,
                key.entity,
                key.item,
                patch.field,
                json!(claims).to_string()
            ],
        )
        .map_err(err)?;
    }
    db.execute("INSERT INTO sync_progress VALUES(?1,?2) ON CONFLICT(device) DO UPDATE SET seq=excluded.seq",
        params![packet.device,packet.seq]).map_err(err)?;
    Ok(())
}

fn local_packet(db: &Connection, patches: Vec<Patch>) -> Result<()> {
    local_packets(db, &[patches])
}

fn local_packets(db: &Connection, entities: &[Vec<Patch>]) -> Result<()> {
    let patches: Vec<_> = entities.iter().flatten().cloned().collect();
    if patches.is_empty() {
        return Ok(());
    }
    let device: String = db
        .query_row("SELECT device FROM sync_state WHERE row=1", [], |r| {
            r.get(0)
        })
        .map_err(err)?;
    let seen = clock(db)?;
    let packet = Packet {
        version: VERSION,
        seq: seen
            .get(&device)
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("Catalogue sync sequence exhausted.")?,
        device,
        seen,
        patches,
    };
    let body = serde_json::to_string(&packet).map_err(err)?;
    if body.len() > MAX_BODY {
        if entities.len() > 1 {
            // Keep an entity's fields together. A receiver must be able to project
            // a new collection entry or playlist immediately after its creation.
            let (first, rest) = entities.split_at(entities.len() / 2);
            drop(body);
            drop(packet);
            local_packets(db, first)?;
            return local_packets(db, rest);
        }
        return Err("A catalogue sync batch is larger than the supported limit.".into());
    }
    packet.validate()?;
    save_packet(db, &packet)?;
    db.execute(
        "INSERT INTO sync_outbox(seq,body) VALUES(?1,?2)",
        params![packet.seq, body],
    )
    .map_err(err)?;
    Ok(())
}

/// The dirty keys are a transactional, coalescing outbox. Capture before ingest to give
/// offline edits the causal history that was actually visible on this device.
pub(super) fn capture(catalogue: &Catalogue, cancel: &CancellationToken) -> Result<()> {
    let mut db = catalogue.connect()?;
    while !cancel.is_cancelled() {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let more = capture_on(&tx)?;
        tx.commit().map_err(err)?;
        if !more {
            return Ok(());
        }
        std::thread::yield_now();
    }
    Err("Catalogue sync cancelled".into())
}

fn capture_on(db: &Connection) -> Result<bool> {
    // A reverse primary-key scan visits tracks and playlists before members.
    let mut stmt = db.prepare(
        "SELECT kind,entity,item FROM sync_dirty ORDER BY kind DESC,entity DESC,item DESC LIMIT ?1",
    ).map_err(err)?;
    let keys = stmt
        .query_map([CAPTURE_ENTITIES], |r| {
            Ok(Entity {
                kind: r.get(0)?,
                entity: r.get(1)?,
                item: r.get(2)?,
            })
        })
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    let mut entities = Vec::new();
    for key in &keys {
        let mut patches = Vec::new();
        let saved = registers(db, key)?;
        let fields = current_fields(db, key)?;
        let scopes = if key.kind == "member" {
            vec![
                live_scopes(&registers(db, &Entity::new("playlist", &key.entity, ""))?),
                live_scopes(&registers(db, &Entity::new("track", &key.item, ""))?),
            ]
        } else {
            vec![live_scopes(&saved)]
        };
        for (field, data) in fields {
            let active: Vec<_> = scopes.iter().collect();
            let previous = if field == "exists" {
                projected(&saved, &field, &[])
            } else if data
                .scope
                .iter()
                .zip(&scopes)
                .all(|(token, set)| set.contains(token))
            {
                projected(&saved, &field, &active)
            } else {
                saved.get(&field).and_then(|claims| {
                    winner(
                        &field,
                        claims.iter().filter(|c| c.field.scope == data.scope),
                    )
                })
            };
            if previous
                .is_some_and(|c| c.field.value == data.value && c.field.manual == data.manual)
                || previous.is_none() && data.value.is_null() && field == "position"
            {
                continue;
            }
            patches.push(Patch {
                key: key.clone(),
                field,
                data,
            });
        }
        db.execute(
            "DELETE FROM sync_dirty WHERE kind=?1 AND entity=?2 AND item=?3",
            params![key.kind, key.entity, key.item],
        )
        .map_err(err)?;
        if !patches.is_empty() {
            entities.push(patches);
        }
    }
    local_packets(db, &entities)?;
    Ok(keys.len() == CAPTURE_ENTITIES as usize)
}

#[cfg(test)]
pub(super) fn enroll(catalogue: &Catalogue, account: &str) -> Result<()> {
    connect(catalogue, account, false)
}

pub(super) fn connect(catalogue: &Catalogue, account: &str, rebuild: bool) -> Result<()> {
    let mut db = catalogue.connect()?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let bound = state_on(&tx)?.account;
    if bound.as_deref().is_some_and(|bound| bound != account) {
        return Err(
            "This catalogue is linked to a different Google account. Reconnect that account."
                .into(),
        );
    }
    if rebuild {
        // Start a new history from the current catalogue, including edits made offline.
        // New device and incarnation IDs prevent reuse of old sequence numbers.
        tx.execute_batch(
            "DELETE FROM sync_dirty;
             DELETE FROM sync_incarnations;
             DELETE FROM sync_registers;
             DELETE FROM sync_progress;
             DELETE FROM sync_outbox;
             DELETE FROM sync_ack_upload;
             DELETE FROM sync_inbox;
             DELETE FROM sync_files;
             DELETE FROM sync_peers;
             UPDATE sync_state SET device=lower(hex(randomblob(16))),ack=NULL WHERE row=1;",
        )
        .map_err(err)?;
    }
    tx.execute(
        "UPDATE sync_state SET account=?1,enabled=1,cursor=NULL,blocked=NULL,last_sync=NULL WHERE row=1",
        [account],
    )
    .map_err(err)?;
    tx.execute(
        "UPDATE sync_credentials SET consent_required=0 WHERE row=1",
        [],
    )
    .map_err(err)?;
    if bound.is_none() || rebuild {
        tx.execute_batch(
            "INSERT INTO sync_incarnations SELECT 'track',youtube_id,lower(hex(randomblob(16))) FROM tracks WHERE in_library=1 AND removed=0;
             INSERT INTO sync_incarnations SELECT 'playlist',id,lower(hex(randomblob(16))) FROM playlists;
             INSERT INTO sync_dirty SELECT kind,entity,'' FROM sync_incarnations;
             INSERT INTO sync_dirty SELECT 'member',playlist_id,youtube_id FROM playlist_tracks;",
        ).map_err(err)?;
        block_legacy_undo(&tx)?;
    }
    tx.commit().map_err(err)
}

fn sync_scope(db: &Connection, key: &Entity, records: &Registers) -> Result<()> {
    if let Some(claim) = projected(records, "exists", &[])
        && let Some(token) = claim.field.value.as_str()
    {
        db.execute(
            "INSERT INTO sync_incarnations VALUES(?1,?2,?3)
             ON CONFLICT(kind,entity) DO UPDATE SET token=excluded.token",
            params![key.kind, key.entity, token],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn project_track(catalogue: &Catalogue, db: &Connection, key: &Entity) -> Result<()> {
    let id = &key.entity;
    let records = registers(db, key)?;
    let scopes = live_scopes(&records);
    if scopes.is_empty() {
        let removed = db
            .execute(
                "UPDATE tracks SET in_library=0,favorite=0,removed=1,generation=generation+1
             WHERE youtube_id=?1 AND in_library=1",
                [id],
            )
            .map_err(err)?;
        if removed > 0 {
            db.execute("DELETE FROM playlist_tracks WHERE youtube_id=?1", [id])
                .map_err(err)?;
            catalogue.storage().schedule_removal(db, id, false)?;
        }
        return Ok(());
    }
    sync_scope(db, key, &records)?;
    let value = |field| projected(&records, field, &[&scopes]).map(|c| c.field.value.clone());
    let Some(base) = value("source") else {
        return Err("A collection entry is missing its source metadata.".into());
    };
    let mut track = portable(serde_json::from_value::<Track>(base).map_err(err)?)?;
    metadata::apply_sync_fields(
        &mut track,
        ["titles", "artists", "context", "album", "extraction"]
            .into_iter()
            .filter_map(|field| {
                projected(&records, field, &[&scopes])
                    .map(|c| (field.into(), c.field.value.clone(), c.field.manual))
            }),
    )?;
    let favorite = value("favorite").and_then(|v| v.as_bool()).unwrap_or(false);
    let added = value("added").and_then(|v| v.as_i64()).unwrap_or(0);
    let edited = track.metadata_edit_state() == metadata::MetadataEditState::User;
    db.execute(
        "INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library,favorite,added,edited)
         VALUES(?1,?2,?3,?4,?5,?6,1,?7,?8,?9)
         ON CONFLICT(youtube_id) DO UPDATE SET json=excluded.json,title=excluded.title,artist=excluded.artist,
           album=excluded.album,duration=excluded.duration,in_library=1,favorite=excluded.favorite,
           added=excluded.added,edited=excluded.edited,removed=0,
           generation=tracks.generation+CASE WHEN tracks.in_library=0 OR tracks.removed=1 THEN 1 ELSE 0 END",
        params![id,json!(track).to_string(),track.title,track.artist.as_deref().unwrap_or(""),
            track.album.as_deref().unwrap_or(""),track.duration,favorite,added,edited],
    ).map_err(err)?;
    Ok(())
}

fn project_playlist(db: &Connection, key: &Entity) -> Result<()> {
    let records = registers(db, key)?;
    let scopes = live_scopes(&records);
    if scopes.is_empty() {
        db.execute("DELETE FROM playlists WHERE id=?1", [&key.entity])
            .map_err(err)?;
        return Ok(());
    }
    sync_scope(db, key, &records)?;
    let get = |field| projected(&records, field, &[&scopes]).map(|c| &c.field.value);
    let name = get("name")
        .and_then(Value::as_str)
        .ok_or("A synced playlist has no name.")?;
    let pinned = get("pinned").and_then(Value::as_bool).unwrap_or(false);
    let cover = get("cover").filter(|v| !v.is_null()).map(Value::to_string);
    db.execute(
        "INSERT INTO playlists VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET
        name=excluded.name,pinned=excluded.pinned,cover=excluded.cover",
        params![key.entity, name, pinned, cover],
    )
    .map_err(err)?;
    Ok(())
}

fn member_key(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entity> {
    Ok(Entity {
        kind: "member".into(),
        entity: row.get(0)?,
        item: row.get(1)?,
    })
}

fn project_member(db: &Connection, key: &Entity) -> Result<bool> {
    let playlist = live_scopes(&registers(db, &Entity::new("playlist", &key.entity, ""))?);
    let track = live_scopes(&registers(db, &Entity::new("track", &key.item, ""))?);
    let position = projected(&registers(db, key)?, "position", &[&playlist, &track])
        .and_then(|c| c.field.value.as_i64());
    let changed = if let Some(position) = position {
        db.execute(
            "INSERT INTO playlist_tracks VALUES(?1,?2,?3) ON CONFLICT(playlist_id,youtube_id)
            DO UPDATE SET position=excluded.position",
            params![key.entity, key.item, position],
        )
        .map_err(err)?
    } else {
        db.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id=?1 AND youtube_id=?2",
            params![key.entity, key.item],
        )
        .map_err(err)?
    };
    Ok(changed > 0)
}

fn block_member_undo(db: &Connection, key: &Entity) -> Result<()> {
    db.execute(
        "INSERT INTO sync_undo_blocked SELECT event_id FROM sync_undo_entities
         WHERE kind='member' AND entity=?1 AND item=?2 ON CONFLICT DO NOTHING",
        params![key.entity, key.item],
    )
    .map_err(err)?;
    Ok(())
}

fn project_packet(catalogue: &Catalogue, db: &Connection, packet: &Packet) -> Result<()> {
    let mut members = BTreeSet::new();
    let mut parents = BTreeSet::new();
    for patch in &packet.patches {
        if patch.key.kind == "member" {
            members.insert(patch.key.clone());
        } else {
            parents.insert(&patch.key);
            if patch.field == "exists" {
                // An existence change can make a previously hidden membership visible again.
                let sql = if patch.key.kind == "track" {
                    "SELECT entity,item FROM sync_registers WHERE kind='member' AND item=?1 AND field='position'"
                } else {
                    "SELECT entity,item FROM sync_registers WHERE kind='member' AND entity=?1 AND field='position'"
                };
                let mut statement = db.prepare_cached(sql).map_err(err)?;
                let entries = statement
                    .query_map([&patch.key.entity], member_key)
                    .map_err(err)?;
                for entry in entries {
                    members.insert(entry.map_err(err)?);
                }
            }
        }
    }
    db.execute("UPDATE sync_state SET applying=1 WHERE row=1", [])
        .map_err(err)?;
    for key in parents {
        if key.kind == "track" {
            project_track(catalogue, db, key)?;
        } else {
            project_playlist(db, key)?;
        }
        block_parent_undo(db, key)?;
    }
    for key in members {
        project_member(db, &key)?;
        block_member_undo(db, &key)?;
    }
    db.execute("UPDATE sync_state SET applying=0 WHERE row=1", [])
        .map_err(err)?;
    Ok(())
}

pub(super) fn apply_ready(
    catalogue: &Catalogue,
    cancel: &CancellationToken,
    on_changed: impl FnOnce(),
) -> Result<()> {
    let mut changed = false;
    let result = apply_packets(catalogue, cancel, &mut changed);
    if changed {
        on_changed();
    }
    result?;
    if changed {
        // The durable cleanup journal is retried by Catalogue maintenance as well.
        let guard = catalogue.storage().lock_assets()?;
        catalogue.storage().cleanup_after_commit(&guard);
    }
    Ok(())
}

fn apply_packets(
    catalogue: &Catalogue,
    cancel: &CancellationToken,
    changed: &mut bool,
) -> Result<()> {
    while !cancel.is_cancelled() {
        let guard = catalogue.storage().lock_assets()?;
        let mut db = catalogue.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        // Do not observe a remote packet until any edit that landed between turns is captured.
        if capture_on(&tx)? {
            tx.commit().map_err(err)?;
            continue;
        }
        let progress = clock(&tx)?;
        let next =
            {
                let mut stmt = tx.prepare(
                "SELECT i.body FROM sync_inbox i LEFT JOIN sync_progress p ON i.device=p.device
                 WHERE i.seq=COALESCE(p.seq,0)+1 ORDER BY i.device",
            ).map_err(err)?;
                let mut rows = stmt.query([]).map_err(err)?;
                let mut next = None;
                while let Some(row) = rows.next().map_err(err)? {
                    let packet: Packet = decode(&row.get::<_, String>(0).map_err(err)?)?;
                    if packet.ready(&progress) {
                        next = Some(packet);
                        break;
                    }
                }
                next
            };
        let Some(next) = next else {
            tx.commit().map_err(err)?;
            break;
        };
        save_packet(&tx, &next)?;
        project_packet(catalogue, &tx, &next)?;
        tx.execute(
            "DELETE FROM sync_inbox WHERE device=?1 AND seq=?2",
            params![next.device, next.seq],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        drop(guard);
        *changed = true;
        std::thread::yield_now();
    }
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Peer {
    pub device: String,
    pub progress: Clock,
    pub matches: Option<bool>,
    pub at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct State {
    pub device: String,
    #[serde(skip)]
    pub account: Option<String>,
    pub connected: bool,
    pub enabled: bool,
    pub consent_required: bool,
    #[serde(skip)]
    pub cursor: Option<String>,
    pub last_sync: Option<i64>,
    pub blocked: Option<String>,
    pub pending: i64,
    pub waiting: i64,
    pub progress: Clock,
    pub peers: Vec<Peer>,
}

pub(super) fn status(catalogue: &Catalogue) -> Result<State> {
    let mut db = catalogue.connect()?;
    let snapshot = db.transaction().map_err(err)?;
    state_on(&snapshot)
}

pub(super) fn state_on(db: &Connection) -> Result<State> {
    let (device, account, enabled, cursor, last_sync, blocked): (
        String,
        Option<String>,
        bool,
        Option<String>,
        Option<i64>,
        Option<String>,
    ) = db
        .query_row(
            "SELECT device,account,enabled,cursor,last_sync,blocked FROM sync_state WHERE row=1",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .map_err(err)?;
    let consent_required = db
        .query_row(
            "SELECT consent_required FROM sync_credentials WHERE row=1",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    let (pending, waiting) = db.query_row(
        "SELECT (SELECT count(*) FROM sync_dirty)+(SELECT count(*) FROM sync_outbox WHERE uploaded=0),
                (SELECT count(*) FROM sync_inbox)",
        [], |r| Ok((r.get(0)?,r.get(1)?)),
    ).map_err(err)?;
    let progress = clock(db)?;
    let ack: Option<String> = db
        .query_row("SELECT ack FROM sync_state WHERE row=1", [], |r| r.get(0))
        .map_err(err)?;
    let ack = ack.as_deref().map(decode::<Ack>).transpose()?;
    let mut peers = Vec::new();
    let removals = pending_removals(db)?;
    let mut stmt = db
        .prepare(
            "SELECT device,progress,digest,at FROM sync_peers
          ORDER BY at DESC",
        )
        .map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let peer: String = row.get(0).map_err(err)?;
        if removals.contains_key(&peer) {
            continue;
        }
        let peer_progress = decode(&row.get::<_, String>(1).map_err(err)?)?;
        let digest = row.get::<_, String>(2).map_err(err)?;
        let matches = ack
            .as_ref()
            .filter(|ack| ack.progress == peer_progress && ack.progress == progress)
            .map(|ack| ack.digest == digest)
            .filter(|matches| !matches || pending == 0 && waiting == 0);
        peers.push(Peer {
            device: peer,
            progress: peer_progress,
            matches,
            at: row.get(3).map_err(err)?,
        });
    }
    Ok(State {
        device,
        connected: account.is_some(),
        account,
        enabled,
        consent_required,
        cursor,
        last_sync,
        blocked,
        pending,
        waiting,
        progress,
        peers,
    })
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ack {
    pub version: u8,
    pub device: String,
    pub revision: i64,
    pub progress: Clock,
    pub digest: String,
    pub at: i64,
}

pub(super) fn verify_published_ack(db: &Connection) -> Result<()> {
    let body: Option<String> = db
        .query_row("SELECT ack FROM sync_state WHERE row=1", [], |r| r.get(0))
        .map_err(err)?;
    if let Some(body) = body {
        verify_ack(db, &decode(&body)?)?;
    }
    Ok(())
}

pub(super) fn verify_ack(db: &Connection, ack: &Ack) -> Result<()> {
    let mismatch: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_peers WHERE progress=?1 AND digest<>?2)",
            params![json!(ack.progress).to_string(), ack.digest],
            |r| r.get(0),
        )
        .map_err(err)?;
    if mismatch {
        return Err(CHECKSUM_MISMATCH.into());
    }
    Ok(())
}

pub(super) fn make_ack(db: &Connection) -> Result<Option<Ack>> {
    let (device, previous): (String, Option<String>) = db
        .query_row("SELECT device,ack FROM sync_state WHERE row=1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(err)?;
    let progress = clock(db)?;
    if !validate_clock(&progress) {
        return Err("Catalogue sync device limit exceeded.".into());
    }
    let previous = previous.as_deref().map(decode::<Ack>).transpose()?;
    if previous
        .as_ref()
        .is_some_and(|ack| ack.progress == progress)
    {
        return Ok(None);
    }
    let mut digest = Sha256::new();
    let mut stmt = db.prepare("SELECT kind,entity,item,field,claims FROM sync_registers ORDER BY kind,entity,item,field").map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        for i in 0..5 {
            let part = row
                .get_ref(i)
                .map_err(err)?
                .as_str()
                .map_err(err)?
                .as_bytes();
            digest.update((part.len() as u64).to_be_bytes());
            digest.update(part);
        }
    }
    Ok(Some(Ack {
        version: VERSION,
        device,
        revision: previous
            .map_or(Some(1), |ack| ack.revision.checked_add(1))
            .ok_or("Catalogue sync acknowledgement sequence exhausted.")?,
        progress,
        digest: format!("{:x}", digest.finalize()),
        at: crate::persistence::now(),
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Conflict {
    pub key: Entity,
    pub field: String,
    pub title: String,
    pub choices: Vec<Value>,
}

pub(super) fn conflicts(db: &Connection) -> Result<Vec<Conflict>> {
    let mut stmt = db
        .prepare(
            "SELECT r.entity,r.field,r.claims,e.claims,t.title FROM sync_registers r JOIN sync_registers e
         ON e.kind=r.kind AND e.entity=r.entity AND e.item=r.item AND e.field='exists'
         JOIN tracks t ON t.youtube_id=r.entity AND t.in_library=1
         WHERE r.kind='track' AND r.field IN ('titles','artists','context','album')
           AND json_array_length(r.claims)>1 ORDER BY r.entity,r.field",
        )
        .map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    let mut conflicts = Vec::new();
    while let Some(row) = rows.next().map_err(err)? {
        let exists = decode::<Vec<Claim>>(&row.get::<_, String>(3).map_err(err)?)?;
        let scopes = live_scopes(&Registers::from([("exists".into(), exists)]));
        let claims = decode::<Vec<Claim>>(&row.get::<_, String>(2).map_err(err)?)?;
        let mut choices = Vec::new();
        for claim in claims {
            if claim.field.manual
                && scopes.contains(&claim.field.scope[0])
                && !choices.contains(&claim.field.value)
            {
                choices.push(claim.field.value);
            }
        }
        if choices.len() > 1 {
            conflicts.push(Conflict {
                key: Entity::new("track", &row.get::<_, String>(0).map_err(err)?, ""),
                field: row.get(1).map_err(err)?,
                title: row.get(4).map_err(err)?,
                choices,
            });
        }
    }
    Ok(conflicts)
}

// Inverse SQL for a parent can also restore stale membership rows.
fn block_parent_undo(db: &Connection, key: &Entity) -> Result<()> {
    db.execute(
        "INSERT INTO sync_undo_blocked SELECT event_id FROM sync_undo_entities
         WHERE (kind=?1 AND entity=?2 AND item=?3)
            OR (?1='track' AND kind='member' AND item=?2)
            OR (?1='playlist' AND kind='member' AND entity=?2)
         ON CONFLICT DO NOTHING",
        params![key.kind, key.entity, key.item],
    )
    .map_err(err)?;
    Ok(())
}

pub(super) fn resolve(
    catalogue: &Catalogue,
    key: Entity,
    field: String,
    value: Value,
) -> Result<()> {
    let mut db = catalogue.connect()?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    while capture_on(&tx)? {}
    let conflict = conflicts(&tx)?
        .into_iter()
        .find(|c| c.key == key && c.field == field && c.choices.contains(&value))
        .ok_or("The conflict changed. Refresh the list and try again.")?;
    let token =
        incarnation(&tx, "track", &key.entity)?.ok_or("The collection entry is unavailable.")?;
    local_packet(
        &tx,
        vec![Patch {
            key: conflict.key.clone(),
            field,
            data: Field {
                value,
                scope: vec![token],
                manual: true,
            },
        }],
    )?;
    tx.execute("UPDATE sync_state SET applying=1 WHERE row=1", [])
        .map_err(err)?;
    project_track(catalogue, &tx, &conflict.key)?;
    block_parent_undo(&tx, &conflict.key)?;
    tx.execute("UPDATE sync_state SET applying=0 WHERE row=1", [])
        .map_err(err)?;
    tx.commit().map_err(err)
}
pub(super) const REVOCATION: &str = "resonance-device-revoked-";
pub(super) const REVOKED: &str =
    "This device was removed from Google Drive sync. Local changes are safe.";

pub(super) const RECONNECTED: &str = "resonance-device-reconnected-";

pub(super) fn revocation(device: &str, issuer: &str) -> (String, String) {
    let request = uuid::Uuid::new_v4().simple();
    let key = format!("{device}-{issuer}-{request}.json");
    (format!("{REVOCATION}{key}"), device_message(device, issuer))
}

fn device_message(device: &str, issuer: &str) -> String {
    json!({"device": device, "issuer": issuer}).to_string()
}

// Match immutable requests with explicit reconnect receipts independently of Drive listing order.
// The original device-issuer filename remains a valid request key for older installations.
pub(super) fn pending_removals(db: &Connection) -> Result<BTreeMap<String, Vec<String>>> {
    let mut stmt = db
        .prepare("SELECT name FROM sync_files WHERE name GLOB 'resonance-device-*'")
        .map_err(err)?;
    let names: BTreeSet<String> = stmt
        .query_map([], |row| row.get(0))
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)?;
    let mut pending = BTreeMap::<String, Vec<String>>::new();
    for name in &names {
        if let Some(key) = name.strip_prefix(REVOCATION)
            && !names.contains(&format!("{RECONNECTED}{key}"))
        {
            let (device, _) = key
                .split_once('-')
                .ok_or("Invalid catalogue sync device removal.")?;
            pending
                .entry(device.to_owned())
                .or_default()
                .push(key.to_owned());
        }
    }
    Ok(pending)
}

pub(super) fn reconnect_receipt(key: &str) -> Result<(String, String)> {
    let (device, issuer) = removal_ids(key)?;
    Ok((
        format!("{RECONNECTED}{key}"),
        device_message(device, issuer),
    ))
}

fn removal_ids(key: &str) -> Result<(&str, &str)> {
    let invalid = "Invalid catalogue sync device removal.";
    let (device, rest) = key
        .strip_suffix(".json")
        .and_then(|s| s.split_once('-'))
        .ok_or(invalid)?;
    let (issuer, request) = rest.split_once('-').unwrap_or((rest, ""));
    if !device_id(device)
        || !device_id(issuer)
        || device == issuer
        || (rest != issuer && !device_id(request))
    {
        return Err(invalid.into());
    }
    Ok((device, issuer))
}

pub(super) const PREFIX: &str = "resonance-catalogue-v1-";

pub(super) fn batch_name(device: &str, seq: i64) -> String {
    format!("{PREFIX}batch-{device}-{seq}.json")
}

pub(super) fn ack_name(device: &str, seq: i64) -> String {
    format!("{PREFIX}ack-{device}-{seq}.json")
}

pub(super) fn known_file(db: &Connection, id: &str) -> Result<Option<(String, String)>> {
    db.query_row(
        "SELECT name,digest FROM sync_files WHERE id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(err)
}

pub(super) fn history_incomplete(db: &Connection) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_inbox)
                 OR EXISTS(SELECT 1 FROM sync_peers AS peer, json_each(peer.progress) AS revision
                    LEFT JOIN sync_progress AS applied ON applied.device=revision.key
                    WHERE revision.value>COALESCE(applied.seq,0))",
        [],
        |row| row.get(0),
    )
    .map_err(err)
}

pub(super) fn stage(db: &mut Connection, id: &str, name: &str, body: &str) -> Result<()> {
    let device_key = name
        .strip_prefix(REVOCATION)
        .or_else(|| name.strip_prefix(RECONNECTED));
    if body.len() > MAX_BODY || !(name.starts_with(PREFIX) || device_key.is_some()) {
        return Err("Invalid catalogue sync file.".into());
    }
    let digest = hash(body.as_bytes());
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    if let Some(known) = known_file(&tx, id)? {
        return if known == (name.to_owned(), digest) {
            Ok(())
        } else {
            Err(HISTORY_LOST.into())
        };
    }
    let reused_name: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_files WHERE name=?1)",
            [name],
            |row| row.get(0),
        )
        .map_err(err)?;
    if reused_name && device_key.is_none() {
        return Err(HISTORY_LOST.into());
    }
    let local_device: String = tx
        .query_row("SELECT device FROM sync_state WHERE row=1", [], |r| {
            r.get(0)
        })
        .map_err(err)?;
    if let Some(key) = device_key {
        let (device, issuer) = removal_ids(key)?;
        if device_message(device, issuer) != body {
            return Err("Invalid catalogue sync device removal.".into());
        }
        if reused_name {
            return Ok(());
        }
    } else if name.starts_with(&format!("{PREFIX}batch-")) {
        let packet: Packet = decode(body).map_err(|_| "Invalid catalogue sync batch JSON.")?;
        packet.validate()?;
        if name != batch_name(&packet.device, packet.seq) {
            return Err("Invalid catalogue sync batch filename.".into());
        }
        if packet.device == local_device {
            // A file created by this installation must already be staged or be in its outbox.
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sync_outbox WHERE seq=?1 AND body=?2 AND drive_id=?3)",
                    params![packet.seq, body, id],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if !exists {
                return Err(HISTORY_LOST.into());
            }
        } else {
            let applied: i64 = tx
                .query_row(
                    "SELECT COALESCE((SELECT seq FROM sync_progress WHERE device=?1),0)",
                    [&packet.device],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if packet.seq <= applied
                || tx
                    .execute(
                        "INSERT OR IGNORE INTO sync_inbox VALUES(?1,?2,?3)",
                        params![packet.device, packet.seq, body],
                    )
                    .map_err(err)?
                    == 0
            {
                return Err(HISTORY_LOST.into());
            }
        }
    } else if name.starts_with(&format!("{PREFIX}ack-")) {
        let ack: Ack = decode(body).map_err(|_| "Invalid catalogue sync acknowledgement JSON.")?;
        if ack.version != VERSION
            || !device_id(&ack.device)
            || !validate_clock(&ack.progress)
            || ack.revision <= 0
            || ack.digest.len() != 64
            || !ack.digest.bytes().all(|c| c.is_ascii_hexdigit())
            || ack.at < 0
            || name != ack_name(&ack.device, ack.revision)
        {
            return Err("Invalid catalogue sync acknowledgement.".into());
        }
        if ack.device == local_device {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sync_ack_upload WHERE row=1 AND body=?1 AND drive_id=?2)",
                    params![body, id],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if !exists {
                return Err(HISTORY_LOST.into());
            }
        } else {
            tx.execute(
                "INSERT INTO sync_peers VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(device) DO UPDATE SET revision=excluded.revision,progress=excluded.progress,
                 digest=excluded.digest,at=excluded.at WHERE excluded.revision>sync_peers.revision",
                params![ack.device,ack.revision,json!(ack.progress).to_string(),ack.digest,ack.at],
            ).map_err(err)?;
        }
    } else {
        return Err("Invalid catalogue sync file name.".into());
    }
    tx.execute(
        "INSERT INTO sync_files VALUES(?1,?2,?3)",
        params![id, name, digest],
    )
    .map_err(err)?;
    tx.commit().map_err(err)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::fs;

    fn catalogue() -> (std::path::PathBuf, Catalogue) {
        let root = std::env::temp_dir().join(format!("resonance-sync-{}", uuid::Uuid::new_v4()));
        let catalogue = Catalogue::new(&root).unwrap();
        (root, catalogue)
    }

    #[test]
    fn legacy_removal_is_consumed_once_even_when_receipt_arrives_first() {
        let dir = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(dir.path()).unwrap();
        let mut db = catalogue.connect().unwrap();
        let device = state_on(&db).unwrap().device;
        let issuer = "a".repeat(32);
        let key = format!("{device}-{issuer}.json");
        let (receipt, body) = reconnect_receipt(&key).unwrap();
        let name = format!("{REVOCATION}{key}");
        stage(&mut db, "receipt", &receipt, &body).unwrap();
        stage(&mut db, "request", &name, &body).unwrap();
        stage(&mut db, "duplicate", &name, &body).unwrap();
        assert!(pending_removals(&db).unwrap().is_empty());

        let (new_name, new_body) = revocation(&device, &issuer);
        stage(&mut db, "another", &new_name, &new_body).unwrap();
        assert_eq!(pending_removals(&db).unwrap()[&device].len(), 1);
        assert!(stage(&mut db, "wrong", &receipt, "{}").is_err());
        assert!(reconnect_receipt(&format!("{device}-{issuer}-bad.json")).is_err());
    }

    fn export(catalogue: &Catalogue) -> Vec<(String, String, String)> {
        capture(catalogue, &CancellationToken::new()).unwrap();
        let db = catalogue.connect().unwrap();
        let device = state_on(&db).unwrap().device;
        let mut statement = db
            .prepare("SELECT seq,body FROM sync_outbox ORDER BY seq")
            .unwrap();
        statement
            .query_map([], |r| {
                let seq = r.get(0)?;
                Ok((
                    format!("{device}-{seq}"),
                    batch_name(&device, seq),
                    r.get(1)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    }

    fn receive(catalogue: &Catalogue, files: &[(String, String, String)]) {
        for (id, name, body) in files {
            stage(&mut catalogue.connect().unwrap(), id, name, body).unwrap();
        }
        apply_ready(catalogue, &CancellationToken::new(), || {}).unwrap();
    }

    pub(in crate::catalogue_sync) fn track(catalogue: &Catalogue) {
        let body = json!({"id":"youtube:abcdefghijk","youtubeId":"abcdefghijk","source":"youtube",
            "title":"Source title","rawTitle":"Source title","artist":"Source artist","album":"Source album",
            "musicMetadata":true,"duration":120,"filePath":"C:/device-only/file",
            "coverUrl":"https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg"});
        catalogue
            .connect()
            .unwrap()
            .execute(
                "INSERT INTO tracks(youtube_id,json,title,artist,album,duration,in_library,added)
             VALUES('abcdefghijk',?1,'Source title','Source artist','Source album',120,1,123)",
                [body.to_string()],
            )
            .unwrap();
    }

    #[test]
    fn capture_splits_large_batches_without_splitting_an_entity() {
        use crate::catalogue::ImportTrack;

        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        let title = "a".repeat(50_000);
        let tracks = (0..CAPTURE_ENTITIES)
            .map(|index| {
                let id = format!("{index:011}");
                ImportTrack {
                    track: serde_json::from_value(json!({
                        "id": format!("youtube:{id}"), "youtubeId": id,
                        "title": title, "duration": 120, "source": "youtube"
                    }))
                    .unwrap(),
                    library: true,
                    favorite: false,
                    recent: None,
                }
            })
            .collect();
        a.import(tracks).unwrap();
        enroll(&a, "test-account").unwrap();
        let files = export(&a);
        assert!(files.len() > 1);
        assert!(files.iter().all(|(_, _, body)| body.len() <= MAX_BODY));

        receive(&b, &files);
        assert_eq!(
            super::super::worker::counts(&b).unwrap().tracks,
            i64::from(CAPTURE_ENTITIES)
        );
        assert_eq!(state_on(&b.connect().unwrap()).unwrap().waiting, 0);
    }

    #[test]
    fn staging_flags_an_acknowledgement_reused_under_another_drive_id() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        let ack = make_ack(&a.connect().unwrap()).unwrap().unwrap();
        let name = ack_name(&ack.device, ack.revision);
        let body = serde_json::to_string(&ack).unwrap();
        let mut db = b.connect().unwrap();
        stage(&mut db, "original", &name, &body).unwrap();
        stage(&mut db, "original", &name, &body).unwrap();
        assert_eq!(
            stage(&mut db, "duplicate", &name, &body).unwrap_err(),
            HISTORY_LOST
        );
        assert!(known_file(&db, "duplicate").unwrap().is_none());
        assert_eq!(state_on(&db).unwrap().peers.len(), 1);
    }

    #[test]
    fn invalid_legacy_playlist_cover_does_not_block_backup_or_sync() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        let id = "legacy";
        let invalid = json!({"icon": "retired", "color": "#123456"});
        a.playlist_mutate(id, "create", Some("Legacy".into()), None)
            .unwrap();
        assert!(
            a.playlist_mutate(id, "cover", None, Some(invalid.clone()))
                .is_err()
        );
        a.connect()
            .unwrap()
            .execute(
                "UPDATE playlists SET cover=?2 WHERE id=?1",
                params![id, invalid.to_string()],
            )
            .unwrap();

        enroll(&a, "test-account").unwrap();
        receive(&b, &export(&a));
        let backup = right.path().join("catalogue.json");
        a.export_catalogue(&backup).unwrap();
        b.preview_catalogue(&backup).unwrap();
        for catalogue in [&a, &b] {
            let summary = serde_json::to_value(catalogue.playlist_catalogue().unwrap()).unwrap();
            assert_eq!(summary[0]["name"], "Legacy");
            assert!(summary[0]["cover"].is_null());
        }
    }

    #[test]
    fn remote_playlist_edit_blocks_undo_of_a_coalesced_local_delete() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(left.path()).unwrap();
        let b = Catalogue::new(right.path()).unwrap();
        enroll(&a, "test-account").unwrap();
        enroll(&b, "test-account").unwrap();
        let id = "playlist";
        a.playlist_mutate(id, "create", Some("Original".into()), None)
            .unwrap();
        receive(&b, &export(&a));

        a.playlist_mutate(id, "rename", Some("Local".into()), None)
            .unwrap();
        a.playlist_mutate(id, "delete", None, None).unwrap();
        let delete = a.undo_history().unwrap()[0].id.clone();
        b.playlist_mutate(id, "rename", Some("Remote".into()), None)
            .unwrap();
        receive(&a, &export(&b));

        assert!(a.undo_change(&delete).is_err());
        assert!(a.playlist_catalogue().unwrap().is_empty());
    }

    #[test]
    fn undo_upgrade_keeps_pending_sync_and_safeguards_legacy_inverse_commands() {
        let root = tempfile::tempdir().unwrap();
        let cat = Catalogue::new(root.path()).unwrap();
        enroll(&cat, "test-account").unwrap();
        cat.playlist_mutate("pending", "create", Some("Pending".into()), None)
            .unwrap();
        let legacy_undo = cat.undo_history().unwrap()[0].id.clone();
        let pending = export(&cat);
        cat.connect()
            .unwrap()
            .execute_batch("DELETE FROM sync_undo_entities; PRAGMA user_version=17;")
            .unwrap();
        drop(cat);

        let cat = Catalogue::new(root.path()).unwrap();
        assert_eq!(export(&cat), pending);
        assert_eq!(cat.playlist_catalogue().unwrap().len(), 1);
        assert!(cat.undo_change(&legacy_undo).is_err());
        let backup = cat.local_backups().unwrap().pop().unwrap();
        assert_eq!(backup.kind, "pre-migration");
        let snapshot = Connection::open(backup.path).unwrap();
        assert_eq!(
            snapshot
                .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            17
        );
        assert!(
            !snapshot
                .query_row("SELECT EXISTS(SELECT 1 FROM sync_undo_blocked)", [], |r| {
                    r.get::<_, bool>(0)
                })
                .unwrap()
        );
    }

    #[test]
    fn offline_changes_receive_out_of_order_and_converge_without_echo_or_remote_events() {
        let (root_a, a) = catalogue();
        let (root_b, b) = catalogue();
        track(&a);
        enroll(&a, "test-account").unwrap();
        enroll(&b, "test-account").unwrap();
        let first = export(&a);
        a.edit_metadata(
            "abcdefghijk",
            BTreeMap::from([("album".into(), json!("My album"))]),
        )
        .unwrap();
        let all = export(&a);
        let before_count: i64 = b
            .connect()
            .unwrap()
            .query_row("SELECT count(*) FROM event_outbox", [], |r| r.get(0))
            .unwrap();
        receive(&b, &all[1..]);
        assert_eq!(state_on(&b.connect().unwrap()).unwrap().waiting, 1);
        drop(b);
        let b = Catalogue::new(&root_b).unwrap();
        receive(&b, &first);
        receive(&b, &all);
        assert!(export(&b).is_empty());
        let after_count: i64 = b
            .connect()
            .unwrap()
            .query_row("SELECT count(*) FROM event_outbox", [], |r| r.get(0))
            .unwrap();
        assert_eq!(before_count, after_count);
        let track: Track = decode(
            &b.connect()
                .unwrap()
                .query_row(
                    "SELECT json FROM tracks WHERE youtube_id='abcdefghijk'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(track.album.as_deref(), Some("My album"));
        assert!(track.file_path.is_none());
        assert_eq!(
            make_ack(&a.connect().unwrap()).unwrap().unwrap().digest,
            make_ack(&b.connect().unwrap()).unwrap().unwrap().digest
        );
        assert!(enroll(&a, "another-account").is_err());
        drop((a, b));
        fs::remove_dir_all(root_a).unwrap();
        fs::remove_dir_all(root_b).unwrap();
    }

    #[test]
    fn a_parent_readd_reprojects_hidden_members_and_upgrade_repairs_old_replicas() {
        let root_a = tempfile::tempdir().unwrap();
        let root_b = tempfile::tempdir().unwrap();
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let a = Catalogue::new(root_a.path()).unwrap();
        let b = Catalogue::new(root_b.path()).unwrap();
        let x = Catalogue::new(left.path()).unwrap();
        let y = Catalogue::new(right.path()).unwrap();
        for device in [&a, &b, &x, &y] {
            enroll(device, "account").unwrap();
        }

        track(&a);
        let first = export(&a);
        track(&b);
        b.playlist_mutate("offline", "create", Some("Offline".into()), None)
            .unwrap();
        b.connect()
            .unwrap()
            .execute(
                "INSERT INTO playlist_tracks VALUES('offline','abcdefghijk',0)",
                [],
            )
            .unwrap();
        let concurrent = export(&b);

        let db = a.connect().unwrap();
        db.execute("UPDATE tracks SET in_library=0,removed=1", [])
            .unwrap();
        let removed = export(&a);
        db.execute("UPDATE tracks SET in_library=1,removed=0", [])
            .unwrap();
        let added = export(&a);
        let member_count = |cat: &Catalogue| {
            cat.connect()
                .unwrap()
                .query_row("SELECT count(*) FROM playlist_tracks", [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap()
        };

        receive(&x, &first);
        receive(&x, &concurrent);
        assert_eq!(member_count(&x), 1);
        receive(&x, &removed[1..]);
        assert_eq!(member_count(&x), 0);
        receive(&x, &added[2..]);
        receive(&y, &added);
        receive(&y, &concurrent);
        assert_eq!(member_count(&x), 1);
        assert_eq!(member_count(&y), 1);

        // Emulate an old replica that materialized the same registers without the member.
        x.connect()
            .unwrap()
            .execute_batch(
                "UPDATE sync_state SET applying=1; DELETE FROM playlist_tracks;
                            UPDATE sync_state SET applying=0; PRAGMA user_version=18;",
            )
            .unwrap();
        // The same missing row on the other replica represents an unsent local deletion.
        y.connect()
            .unwrap()
            .execute_batch("DELETE FROM playlist_tracks; PRAGMA user_version=18;")
            .unwrap();
        drop((x, y));

        let x = Catalogue::new(left.path()).unwrap();
        let y = Catalogue::new(right.path()).unwrap();
        assert_eq!(member_count(&x), 1);
        assert_eq!(member_count(&y), 0);
        assert!(export(&x).is_empty());
        assert!(!export(&y).is_empty());
    }

    #[test]
    fn concurrent_manual_conflict_resolution_and_removal_are_durable() {
        let (root_a, a) = catalogue();
        let (root_b, b) = catalogue();
        track(&a);
        enroll(&a, "account").unwrap();
        enroll(&b, "account").unwrap();
        receive(&b, &export(&a));
        for (catalogue, album) in [(&a, "Alpha"), (&b, "Beta")] {
            catalogue
                .edit_metadata(
                    "abcdefghijk",
                    BTreeMap::from([("album".into(), json!(album))]),
                )
                .unwrap();
        }
        let left = export(&a);
        let right = export(&b);
        receive(&a, &right);
        receive(&b, &left[1..]);
        for catalogue in [&a, &b] {
            let list = conflicts(&catalogue.connect().unwrap()).unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].choices.len(), 2);
        }
        a.edit_metadata(
            "abcdefghijk",
            BTreeMap::from([("artists".into(), json!(["Local"]))]),
        )
        .unwrap();
        let undo = a.undo_history().unwrap()[0].id.clone();
        resolve(
            &a,
            Entity::new("track", "abcdefghijk", ""),
            "album".into(),
            json!("Beta"),
        )
        .unwrap();
        assert!(a.undo_change(&undo).is_err());
        receive(&b, &export(&a)[2..]);
        assert!(conflicts(&b.connect().unwrap()).unwrap().is_empty());
        a.connect()
            .unwrap()
            .execute_batch(
                "UPDATE tracks SET in_library=0,removed=1 WHERE youtube_id='abcdefghijk'",
            )
            .unwrap();
        b.connect()
            .unwrap()
            .execute_batch("UPDATE tracks SET favorite=1 WHERE youtube_id='abcdefghijk'")
            .unwrap();
        let left = export(&a);
        let right = export(&b);
        receive(&a, &right[1..]);
        receive(&b, &left[3..]);
        for catalogue in [&a, &b] {
            let active: bool = catalogue
                .connect()
                .unwrap()
                .query_row(
                    "SELECT in_library FROM tracks WHERE youtube_id='abcdefghijk'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(!active);
        }
        drop((a, b));
        fs::remove_dir_all(root_a).unwrap();
        fs::remove_dir_all(root_b).unwrap();
    }
}

pub(super) fn schedule(
    db: &Connection,
    account: &str,
    now: i64,
    automatic: bool,
    last_sync: Option<i64>,
) -> Result<bool> {
    if automatic
        && last_sync.is_some_and(|last| (0..86_400_000).contains(&now.saturating_sub(last)))
    {
        return Ok(false);
    }
    db.execute_batch("CREATE TABLE IF NOT EXISTS sync_schedule(account TEXT PRIMARY KEY, attempted_at INTEGER NOT NULL)").map_err(err)?;
    db.execute(
        "INSERT INTO sync_schedule VALUES(?1,?2)
        ON CONFLICT(account) DO UPDATE SET attempted_at=excluded.attempted_at
        WHERE NOT ?3 OR sync_schedule.attempted_at>excluded.attempted_at
            OR sync_schedule.attempted_at<=excluded.attempted_at-900000",
        params![account, now, automatic],
    )
    .map(|n| n > 0)
    .map_err(err)
}

#[test]
fn daily_schedule_allows_manual_sync() {
    let db = Connection::open_in_memory().unwrap();
    assert!(schedule(&db, "a", 100, true, None).unwrap());
    assert!(!schedule(&db, "a", 101, true, None).unwrap());
    assert!(schedule(&db, "a", 900_100, true, None).unwrap());
    assert!(schedule(&db, "a", 102, false, None).unwrap());
    assert!(!schedule(&db, "a", 86_400_101, true, Some(102)).unwrap());
    assert!(schedule(&db, "a", 86_400_102, true, Some(102)).unwrap());
    assert!(schedule(&db, "a", 103, true, Some(86_400_102)).unwrap());
    assert!(schedule(&db, "b", 103, true, None).unwrap());
}
