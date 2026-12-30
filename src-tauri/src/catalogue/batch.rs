//! A selection is one writer transaction and one inverse journal event.
use crate::{
    catalogue::{Catalogue, TRACK_COLUMNS, canonical},
    history,
    models::Track,
    persistence::{err, now},
};
use rusqlite::params;

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackBatchResult {
    pub change_id: String,
    pub tracks: Vec<Track>,
}

fn playlist_tail(tx: &rusqlite::Transaction<'_>, id: &str, capacity: usize) -> Result<i64, String> {
    // A remote position can use the entire i64 range. SQLite would silently
    // promote MAX(position) + 1 to REAL, making the next sync unreadable.
    let tail: i64 = tx
        .query_row(
            "SELECT CAST(coalesce(max(position),-1) AS INTEGER)
             FROM playlist_tracks WHERE playlist_id=?1",
            [id],
            |row| row.get(0),
        )
        .map_err(err)?;
    if tail.checked_add(capacity as i64).is_some() {
        return Ok(tail);
    }

    // Compact only the affected playlist, in snapshot order and in the same
    // undo event as the append. Materialize before modifying the ordering key.
    let count = tx
        .execute(
            "WITH ordered AS MATERIALIZED (
                SELECT rowid AS member, row_number() OVER (ORDER BY position,youtube_id)-1 AS pos
                FROM playlist_tracks WHERE playlist_id=?1
             )
             UPDATE playlist_tracks SET position=ordered.pos
             FROM ordered WHERE playlist_tracks.rowid=ordered.member",
            [id],
        )
        .map_err(err)?;
    Ok(count as i64 - 1)
}

impl Catalogue {
    pub fn playlist_tracks_snapshot(&self, id: &str) -> Result<Vec<Track>, String> {
        let db = self.connect()?;
        let mut query = db
            .prepare(&format!(
                "SELECT {TRACK_COLUMNS} FROM playlist_tracks p
             LEFT JOIN tracks ON tracks.youtube_id=p.youtube_id
             LEFT JOIN assets ON assets.youtube_id=tracks.youtube_id
             WHERE p.playlist_id=?1 ORDER BY p.position,p.youtube_id"
            ))
            .map_err(err)?;
        let mut rows = query.query([id]).map_err(err)?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next().map_err(err)? {
            tracks.push(self.read_track(row)?.ok_or("Playlist track missing")?);
        }
        Ok(tracks)
    }

    pub fn playlist_intersection(&self, ids: Vec<String>) -> Result<Vec<String>, String> {
        let db = self.connect()?;
        let mut query = db
            .prepare(
                "WITH selected AS (SELECT DISTINCT value FROM json_each(?1))
             SELECT playlist_id FROM playlist_tracks JOIN selected ON youtube_id=value
             GROUP BY playlist_id HAVING count(*)=(SELECT count(*) FROM selected)",
            )
            .map_err(err)?;
        query
            .query_map([serde_json::to_string(&ids).map_err(err)?], |row| {
                row.get(0)
            })
            .map_err(err)?
            .collect::<rusqlite::Result<_>>()
            .map_err(err)
    }

    pub fn track_batch(
        &self,
        tracks: Vec<Track>,
        action: &str,
        playlist: Option<&str>,
    ) -> Result<TrackBatchResult, String> {
        self.track_batch_inner(tracks, action, playlist, None)
    }
    pub fn track_batch_new_playlist(
        &self,
        tracks: Vec<Track>,
        name: &str,
    ) -> Result<TrackBatchResult, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 200 {
            return Err("Playlist names must be 1 to 200 characters long.".into());
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.track_batch_inner(tracks, "playlist-add", Some(&id), Some(name))
    }
    fn track_batch_inner(
        &self,
        tracks: Vec<Track>,
        action: &str,
        playlist: Option<&str>,
        new_playlist: Option<&str>,
    ) -> Result<TrackBatchResult, String> {
        if tracks.is_empty() || tracks.len() > 10_000 {
            return Err("Select 1 to 10,000 tracks per action.".into());
        }
        if ![
            "add",
            "remove",
            "delete-download",
            "playlist-add",
            "playlist-remove",
            "download",
        ]
        .contains(&action)
        {
            return Err("Invalid selection action".into());
        }
        // Validate the entire selection before making any change.
        let tracks = tracks
            .into_iter()
            .map(canonical)
            .collect::<Result<Vec<_>, _>>()?;
        let guard = self.storage().lock_assets()?;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        if new_playlist.is_none()
            && action.starts_with("playlist-")
            && !tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1)",
                    [playlist],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(|e| e.to_string())?
        {
            return Err("Playlist not found".into());
        }
        history::begin(
            &tx,
            &format!(
                "{} ({} tracks)",
                match action {
                    "add" => "Add to Collections",
                    "remove" => "Remove from Collections",
                    "delete-download" => "Delete downloads",
                    "download" => "Download selection",
                    "playlist-add" => "Add selection to playlist",
                    _ => "Remove selection from playlist",
                },
                tracks
                    .iter()
                    .filter_map(|t| t.youtube_id.as_ref())
                    .collect::<std::collections::HashSet<_>>()
                    .len()
            ),
        )?;
        let event: String = tx
            .query_row("SELECT event_id FROM undo_context", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if let Some(name) = new_playlist {
            tx.execute(
                "INSERT INTO playlists VALUES(?1,?2,0,NULL)",
                params![playlist, name],
            )
            .map_err(|e| e.to_string())?;
        }
        if action == "download" {
            // Keep the intent even if all tracks already belong to Collections. Publications
            // join this event later, and cannot join once it has been undone or expired.
            tx.execute(
                "INSERT INTO undo_changes(event_id,sql) VALUES(?1,'SELECT 1;')",
                [&event],
            )
            .map_err(|e| e.to_string())?;
        }
        let mut tail = match (action, playlist) {
            ("playlist-add", Some(id)) => playlist_tail(&tx, id, tracks.len())?,
            ("playlist-add", None) => return Err("Playlist not found".into()),
            _ => -1,
        };
        let mut seen = std::collections::HashSet::new();
        let mut updated = Vec::with_capacity(tracks.len());
        for track in tracks {
            let id = track.youtube_id.clone().unwrap();
            if !seen.insert(id.clone()) {
                continue;
            }
            let track = if ["add", "download", "playlist-add"].contains(&action) {
                Self::upsert(&tx, track, false)?
            } else {
                track
            };
            match action {
                "add" | "download" => {
                    tx.execute("UPDATE tracks SET in_library=1,removed=0,added=CASE WHEN in_library=0 OR removed=1 OR added=0 THEN ?2 ELSE added END WHERE youtube_id=?1", params![id, now()]).map_err(|e| e.to_string())?;
                }
                "playlist-add" => {
                    Self::admit_to_collection(&tx, &id)?;
                    let inserted = tx
                        .execute(
                            "INSERT INTO playlist_tracks VALUES(?1,?2,?3)
                             ON CONFLICT(playlist_id,youtube_id) DO NOTHING",
                            params![playlist, id, tail + 1],
                        )
                        .map_err(err)?;
                    tail += inserted as i64;
                }
                "playlist-remove" => {
                    tx.execute(
                        "DELETE FROM playlist_tracks WHERE playlist_id=?1 AND youtube_id=?2",
                        params![playlist, id],
                    )
                    .map_err(|e| e.to_string())?;
                }
                "remove" | "delete-download" => {
                    if action == "remove" {
                        tx.execute("UPDATE tracks SET in_library=0,favorite=0,removed=1,generation=generation+1 WHERE youtube_id=?1",[&id]).map_err(|e| e.to_string())?;
                        tx.execute("DELETE FROM playlist_tracks WHERE youtube_id=?1", [&id])
                            .map_err(|e| e.to_string())?;
                    } else {
                        tx.execute(
                            "UPDATE tracks SET generation=generation+1 WHERE youtube_id=?1",
                            [&id],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    self.storage().schedule_removal(&tx, &id, true)?;
                }
                _ => unreachable!(),
            }
            updated.push(track);
        }
        // Read the final state before commit. Only keep a page of extra metadata
        // in memory, even when a selection contains thousands of tracks.
        for page in updated.chunks_mut(super::TRACK_LOOKUP_LIMIT) {
            let ids = page
                .iter()
                .map(|track| track.youtube_id.as_deref().expect("canonical track"));
            let saved = self.lookup_on(&tx, ids)?;
            for (track, stored) in page.iter_mut().zip(saved) {
                if let Some(stored) = stored {
                    *track = stored;
                } else {
                    track.is_favorite = Some(false);
                }
            }
        }
        history::finish(&tx)?;
        tx.commit().map_err(|e| e.to_string())?;
        if ["remove", "delete-download"].contains(&action) {
            self.storage().cleanup_after_commit(&guard);
        }
        Ok(TrackBatchResult {
            change_id: event,
            tracks: updated,
        })
    }
}
#[tauri::command]
pub async fn playlist_tracks_snapshot(
    state: tauri::State<'_, Catalogue>,
    id: String,
) -> Result<Vec<Track>, String> {
    state.run(move |db| db.playlist_tracks_snapshot(&id)).await
}

#[tauri::command]
pub async fn playlist_intersection(
    state: tauri::State<'_, Catalogue>,
    youtube_ids: Vec<String>,
) -> Result<Vec<String>, String> {
    state
        .run(move |db| db.playlist_intersection(youtube_ids))
        .await
}
