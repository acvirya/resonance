use super::{
    MetadataStore, Proposal, Result, err,
    store::{READY_CONDITION, new_token},
};
use crate::{
    catalogue::metadata::{self, MetadataEdits},
    models::validate_youtube_id,
    persistence::now,
};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

impl MetadataStore {
    pub fn reset_metadata(&self, id: &str, recovered_album: Option<Option<String>>) -> Result<()> {
        validate_youtube_id(id)?;
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        metadata::reset_on(&tx, id, recovered_album, |previously_extracted| {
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
            Ok(())
        })?;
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
        let label = if replace {
            "Replace metadata with AI"
        } else {
            "Apply AI metadata"
        };
        metadata::journal_change(&tx, label, || {
            apply_ready_proposal(&tx, &json, &proposal, token.into(), edits)
        })?;
        tx.commit().map_err(err)
    }

    pub fn approve_all_metadata(&self) -> Result<usize> {
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let count = metadata::journal_change(&tx, "Confirm all AI metadata", || {
            let mut count = 0;
            let mut cursor = String::new();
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
            Ok(count)
        })?;
        tx.commit().map_err(err)?;
        Ok(count)
    }
}

pub(super) fn auto_confirm(tx: &Transaction<'_>, id: &str, token: &str) -> Result<bool> {
    let Some((json, proposal)) = tx
        .query_row(
            &format!(
                "SELECT t.json,m.proposal FROM metadata_jobs m JOIN tracks t USING(youtube_id)
            WHERE t.in_library=1 AND m.youtube_id=?1 AND m.token=?2 AND m.replace_edits=0
              AND {READY_CONDITION}"
            ),
            params![id, token],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(err)?
    else {
        return Ok(false);
    };
    let track: crate::models::Track = serde_json::from_str(&json).map_err(err)?;
    if track.metadata_edit_state() == metadata::MetadataEditState::User {
        return Ok(false);
    }
    metadata::journal_change(tx, "Apply AI metadata", || {
        apply_ready_proposal(tx, &json, &proposal, token.into(), MetadataEdits::new())
    })?;
    Ok(true)
}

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
    let track = serde_json::from_str(json).map_err(err)?;
    let proposal: Proposal = serde_json::from_str(proposal).map_err(err)?;
    metadata::write_extraction(tx, track, token, proposal.fields, edits)
}
