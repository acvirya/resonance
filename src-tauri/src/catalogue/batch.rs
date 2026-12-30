//! A selection is one writer transaction and one inverse journal event.
use crate::{
    catalogue::{Catalogue, canonical},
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

impl Catalogue {
    pub fn playlist_tracks_snapshot(&self, id: &str) -> Result<Vec<Track>, String> {
        let mut db = self.connect()?;
        let tx = db.transaction().map_err(err)?;
        let mut query = tx.prepare(
            "SELECT youtube_id FROM playlist_tracks WHERE playlist_id=?1 ORDER BY position,youtube_id",
        ).map_err(err)?;
        let ids = query
            .query_map([id], |row| row.get::<_, String>(0))
            .map_err(err)?;
        let mut tracks = Vec::new();
        for id in ids {
            let track = self
                .get_on(&tx, &id.map_err(err)?)?
                .ok_or("Playlist track missing")?;
            tracks.push(track);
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

    pub fn playlist_memberships_many(
        &self,
        ids: Vec<String>,
    ) -> Result<std::collections::HashMap<String, Vec<String>>, String> {
        if ids.len() > 200 {
            return Err("The batch contains too many membership changes".into());
        }
        let db = self.connect()?;
        let mut query = db
            .prepare(
                "SELECT sources.value, p.playlist_id FROM
             (SELECT DISTINCT value FROM json_each(?1)) AS sources
             LEFT JOIN playlist_tracks p ON p.youtube_id = sources.value",
            )
            .map_err(err)?;
        let rows = query
            .query_map([serde_json::to_string(&ids).map_err(err)?], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .map_err(err)?;
        let mut result = std::collections::HashMap::new();
        for row in rows {
            let (id, playlist) = row.map_err(err)?;
            result.entry(id).or_insert_with(Vec::new).extend(playlist);
        }
        Ok(result)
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
                    tx.execute("INSERT OR IGNORE INTO playlist_tracks VALUES(?1,?2,(SELECT COALESCE(MAX(position),-1)+1 FROM playlist_tracks WHERE playlist_id=?1))",params![playlist,id]).map_err(|e| e.to_string())?;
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
            updated.push(self.get_on(&tx, &id)?.unwrap_or(Track {
                is_favorite: Some(false),
                ..track
            }));
        }
        history::finish(&tx)?;
        tx.commit().map_err(|e| e.to_string())?;
        if ["remove", "delete-download"].contains(&action) {
            self.storage().retry_cleanup(&guard)?;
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

#[tauri::command]
pub async fn playlist_memberships_many(
    state: tauri::State<'_, Catalogue>,
    youtube_ids: Vec<String>,
) -> Result<std::collections::HashMap<String, Vec<String>>, String> {
    state
        .run(move |db| db.playlist_memberships_many(youtube_ids))
        .await
}
