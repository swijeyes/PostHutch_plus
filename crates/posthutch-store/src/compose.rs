//! Compose support (Phase 5): drafts, staged attachments, signatures, and
//! app preferences.
//!
//! - A draft's **typed payload** (JSON written by the FFI layer, no secrets)
//!   is the source of truth; `message_id` names the rendered copy filed in
//!   the account's Drafts mailbox (an IMAP `APPEND` queued as
//!   `append_action_id`, or a local message for POP3 accounts).
//! - A draft is never sent by itself: only an explicit send links it to an
//!   outbox row (`outbox_id`). While that row is queued, sending, or sent
//!   the draft is "being sent" (hidden from [`Store::drafts`], not
//!   editable); if the
//!   send is withdrawn (the row is deleted, `ON DELETE SET NULL`) or fails,
//!   the draft is back. Once the row is `sent`, [`Store::drafts_sent`]
//!   reports it for removal.
//! - Staged attachments are bytes the user picked for a draft, stored in the
//!   content-addressed blob store with already-validated metadata, so a
//!   draft refers to them by id only.

use rusqlite::{params, OptionalExtension};

use crate::{insert_message_tx, NewMessage, Result, Store, StoreError};

/// One stored draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftRow {
    pub id: i64,
    pub account_id: i64,
    /// Typed draft as JSON (owned and validated by the FFI layer).
    pub payload: String,
    /// `Message-ID` (no brackets) of the copy filed in the Drafts mailbox.
    pub message_id: Option<String>,
    /// Queue id of that copy's IMAP `APPEND`, while it may still be pending.
    pub append_action_id: Option<i64>,
    /// Outbox row this draft is being sent as.
    pub outbox_id: Option<i64>,
    /// Linked to a queued, sending, or sent outbox row (hidden, not
    /// editable; a sent one is about to be removed).
    pub being_sent: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// An attachment staged for compose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedAttachment {
    pub id: i64,
    /// Blob id of the bytes.
    pub blob: String,
    /// Sanitised file name.
    pub filename: String,
    /// Validated MIME type.
    pub content_type: String,
    pub size: i64,
}

const DRAFT_COLS: &str = "d.id, d.account_id, d.payload, d.message_id, d.append_action_id, \
    d.outbox_id, \
    (d.outbox_id IS NOT NULL AND EXISTS (SELECT 1 FROM outbox o WHERE o.id = d.outbox_id \
        AND o.state IN ('queued', 'sending', 'sent'))), \
    d.created_at, d.updated_at";

fn draft_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DraftRow> {
    Ok(DraftRow {
        id: r.get(0)?,
        account_id: r.get(1)?,
        payload: r.get(2)?,
        message_id: r.get(3)?,
        append_action_id: r.get(4)?,
        outbox_id: r.get(5)?,
        being_sent: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

impl Store {
    // ---- drafts ---------------------------------------------------------

    /// Creates (`id = None`) or replaces a draft's payload and returns its
    /// id. Refuses a draft of another account, an unknown id, and a draft
    /// that is being sent.
    pub fn draft_upsert(
        &self,
        account_id: i64,
        id: Option<i64>,
        payload: &str,
        now: i64,
    ) -> Result<i64> {
        match id {
            None => {
                self.conn.execute(
                    "INSERT INTO drafts (account_id, payload, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?3)",
                    params![account_id, payload, now],
                )?;
                Ok(self.conn.last_insert_rowid())
            }
            Some(id) => {
                let row = self
                    .draft_get(id)?
                    .filter(|d| d.account_id == account_id)
                    .ok_or(StoreError::Invalid("draft id"))?;
                if row.being_sent {
                    return Err(StoreError::Invalid("draft is being sent"));
                }
                self.conn.execute(
                    "UPDATE drafts SET payload = ?2, updated_at = ?3, outbox_id = NULL
                     WHERE id = ?1",
                    params![id, payload, now],
                )?;
                Ok(id)
            }
        }
    }

    /// One draft (including one being sent).
    pub fn draft_get(&self, id: i64) -> Result<Option<DraftRow>> {
        let sql = format!("SELECT {DRAFT_COLS} FROM drafts d WHERE d.id = ?1");
        Ok(self
            .conn
            .query_row(&sql, params![id], draft_row)
            .optional()?)
    }

    /// The editable drafts of an account (not those being sent), newest
    /// first.
    pub fn drafts(&self, account_id: i64) -> Result<Vec<DraftRow>> {
        let sql = format!(
            "SELECT {DRAFT_COLS} FROM drafts d WHERE d.account_id = ?1
             ORDER BY d.updated_at DESC, d.id DESC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![account_id], draft_row)?
            .filter(|r| r.as_ref().map_or(true, |d| !d.being_sent))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The draft whose filed copy has this `Message-ID`, if any.
    pub fn draft_by_message_id(&self, account_id: i64, message_id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM drafts WHERE account_id = ?1 AND message_id = ?2",
                params![account_id, message_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Records the copy filed in the Drafts mailbox.
    pub fn draft_set_copy(
        &self,
        id: i64,
        message_id: Option<&str>,
        append_action_id: Option<i64>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE drafts SET message_id = ?2, append_action_id = ?3 WHERE id = ?1",
            params![id, message_id, append_action_id],
        )?;
        Ok(())
    }

    /// Links a draft to the outbox row it is being sent as.
    pub fn draft_link_outbox(&self, id: i64, outbox_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE drafts SET outbox_id = ?2 WHERE id = ?1",
            params![id, outbox_id],
        )?;
        Ok(())
    }

    /// Deletes a draft row and returns it (`None` if it did not exist).
    pub fn draft_delete(&self, id: i64) -> Result<Option<DraftRow>> {
        let row = self.draft_get(id)?;
        if row.is_some() {
            self.conn
                .execute("DELETE FROM drafts WHERE id = ?1", params![id])?;
        }
        Ok(row)
    }

    /// Drafts of an account whose send completed (outbox row `sent`): their
    /// filed copies should be removed and the rows deleted.
    pub fn drafts_sent(&self, account_id: i64) -> Result<Vec<DraftRow>> {
        let sql = format!(
            "SELECT {DRAFT_COLS} FROM drafts d JOIN outbox o ON o.id = d.outbox_id
             WHERE d.account_id = ?1 AND o.state = 'sent' ORDER BY d.id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![account_id], draft_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Files a draft copy in a local folder, replacing the previous copy
    /// (rows with `old_message_id`) in the same transaction. Only local
    /// (UID-less) rows are replaced. Returns the new row id.
    pub fn replace_local_copy(
        &mut self,
        old_message_id: Option<&str>,
        msg: &NewMessage<'_>,
    ) -> Result<i64> {
        let body_blob = match msg.body {
            Some(b) => Some(self.blobs.put(b)?.as_str().to_owned()),
            None => None,
        };
        let tx = self.conn.transaction()?;
        if let Some(old) = old_message_id {
            remove_local_by_message_id_tx(&tx, msg.mailbox_id, old)?;
        }
        let id = insert_message_tx(&tx, msg, body_blob.as_deref())?;
        tx.commit()?;
        Ok(id)
    }

    /// Removes the local (UID-less) rows of a mailbox with this
    /// `Message-ID`. Returns how many were removed.
    pub fn remove_local_by_message_id(
        &mut self,
        mailbox_id: i64,
        message_id: &str,
    ) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let n = remove_local_by_message_id_tx(&tx, mailbox_id, message_id)?;
        tx.commit()?;
        Ok(n)
    }

    // ---- staged attachments --------------------------------------------

    /// Stores attachment bytes for compose and returns the staged id. The
    /// caller has already sanitised `filename` and validated `content_type`.
    pub fn stage_attachment(
        &self,
        filename: &str,
        content_type: &str,
        data: &[u8],
        now: i64,
    ) -> Result<StagedAttachment> {
        let blob = self.blobs.put(data)?;
        let size = i64::try_from(data.len()).map_err(|_| StoreError::Invalid("attachment size"))?;
        self.conn.execute(
            "INSERT INTO staged_attachments (blob, filename, content_type, size, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![blob.as_str(), filename, content_type, size, now],
        )?;
        Ok(StagedAttachment {
            id: self.conn.last_insert_rowid(),
            blob: blob.as_str().to_owned(),
            filename: filename.to_owned(),
            content_type: content_type.to_owned(),
            size,
        })
    }

    /// One staged attachment's metadata.
    pub fn staged_attachment(&self, id: i64) -> Result<Option<StagedAttachment>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, blob, filename, content_type, size FROM staged_attachments
                 WHERE id = ?1",
                params![id],
                |r| {
                    Ok(StagedAttachment {
                        id: r.get(0)?,
                        blob: r.get(1)?,
                        filename: r.get(2)?,
                        content_type: r.get(3)?,
                        size: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    // ---- signatures and preferences -------------------------------------

    /// Sets (or with `None` removes) an account's plain-text signature.
    pub fn set_signature(&self, account_id: i64, body: Option<&str>, now: i64) -> Result<()> {
        match body {
            Some(b) => self.conn.execute(
                "INSERT INTO signatures (account_id, body, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (account_id) DO UPDATE SET body = ?2, updated_at = ?3",
                params![account_id, b, now],
            )?,
            None => self.conn.execute(
                "DELETE FROM signatures WHERE account_id = ?1",
                params![account_id],
            )?,
        };
        Ok(())
    }

    /// An account's signature, if set.
    pub fn signature(&self, account_id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT body FROM signatures WHERE account_id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Sets an app preference (non-secret; the caller validates the value).
    pub fn set_preference(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO preferences (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    /// An app preference, if set.
    pub fn preference(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM preferences WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?)
    }

    // ---- Pine commands ---------------------------------------------------

    /// Visible messages of a mailbox flagged `\Deleted` (Pine expunge).
    pub fn deleted_message_ids(&self, mailbox_id: i64) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM messages
             WHERE mailbox_id = ?1 AND hidden = 0 AND (flags & 16) != 0 ORDER BY id",
        )?;
        let ids = stmt
            .query_map(params![mailbox_id], |r| r.get(0))?
            .collect::<std::result::Result<Vec<i64>, _>>()?;
        Ok(ids)
    }
}

fn remove_local_by_message_id_tx(
    tx: &rusqlite::Transaction<'_>,
    mailbox_id: i64,
    message_id: &str,
) -> Result<usize> {
    tx.execute(
        "DELETE FROM messages_fts WHERE rowid IN
            (SELECT id FROM messages WHERE mailbox_id = ?1 AND message_id = ?2 AND uid IS NULL)",
        params![mailbox_id, message_id],
    )?;
    Ok(tx.execute(
        "DELETE FROM messages WHERE mailbox_id = ?1 AND message_id = ?2 AND uid IS NULL",
        params![mailbox_id, message_id],
    )?)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::assert_is_empty)]
    use super::*;
    use crate::{AccountKind, NewAccount, NewOutboxMessage};

    fn setup(tag: &str) -> (Store, i64, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("posthutch-compose-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let acct = store
            .add_account(&NewAccount {
                kind: AccountKind::Pop3,
                email: "me@example.com",
                display_name: None,
            })
            .unwrap();
        (store, acct, dir)
    }

    #[test]
    fn drafts_are_hidden_while_being_sent_and_return_when_withdrawn() {
        let (mut s, acct, dir) = setup("drafts");
        let other = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "o@example.com",
                display_name: None,
            })
            .unwrap();
        let id = s.draft_upsert(acct, None, "{\"v\":1}", 10).unwrap();
        assert_eq!(s.draft_upsert(acct, Some(id), "{\"v\":2}", 11).unwrap(), id);
        // Another account's id, or an unknown id, is refused.
        assert!(s.draft_upsert(other, Some(id), "{}", 12).is_err());
        assert!(s.draft_upsert(acct, Some(9999), "{}", 12).is_err());
        assert_eq!(s.drafts(acct).unwrap().len(), 1);
        assert_eq!(s.draft_get(id).unwrap().unwrap().payload, "{\"v\":2}");

        // Linked to a queued outbox row: being sent, hidden, not editable.
        let rcpts = vec!["a@example.com".to_owned()];
        let ob = s
            .outbox_enqueue_held(
                &NewOutboxMessage {
                    account_id: acct,
                    message_id: "x@example.com",
                    raw: b"Subject: x\r\n\r\nb\r\n",
                    envelope_from: "me@example.com",
                    recipients: &rcpts,
                    now: 10,
                },
                15,
            )
            .unwrap();
        s.draft_link_outbox(id, ob).unwrap();
        assert!(s.draft_get(id).unwrap().unwrap().being_sent);
        assert!(s.drafts(acct).unwrap().is_empty());
        assert!(s.draft_upsert(acct, Some(id), "{}", 13).is_err());
        // Send withdrawn inside the hold: the draft is back.
        assert!(s.outbox_cancel_unsent(ob).unwrap());
        let back = s.draft_get(id).unwrap().unwrap();
        assert!(!back.being_sent && back.outbox_id.is_none());
        assert_eq!(s.drafts(acct).unwrap().len(), 1);

        // Sent: reported for removal.
        let ob = s
            .outbox_enqueue(&NewOutboxMessage {
                account_id: acct,
                message_id: "y@example.com",
                raw: b"Subject: y\r\n\r\nb\r\n",
                envelope_from: "me@example.com",
                recipients: &rcpts,
                now: 20,
            })
            .unwrap();
        s.draft_link_outbox(id, ob).unwrap();
        assert!(s.drafts_sent(acct).unwrap().is_empty());
        s.outbox_begin_attempt(ob).unwrap();
        s.outbox_complete(ob, 21, &crate::SentCopy::None).unwrap();
        let sent = s.drafts_sent(acct).unwrap();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].being_sent);
        assert!(s.drafts(acct).unwrap().is_empty());
        assert!(s.draft_delete(id).unwrap().is_some());
        assert!(s.draft_delete(id).unwrap().is_none());
        // A failed send returns the draft too.
        let id2 = s.draft_upsert(acct, None, "{}", 30).unwrap();
        let ob = s
            .outbox_enqueue(&NewOutboxMessage {
                account_id: acct,
                message_id: "z@example.com",
                raw: b"Subject: z\r\n\r\nb\r\n",
                envelope_from: "me@example.com",
                recipients: &rcpts,
                now: 30,
            })
            .unwrap();
        s.draft_link_outbox(id2, ob).unwrap();
        s.outbox_fail(ob, "550").unwrap();
        assert_eq!(s.drafts(acct).unwrap().len(), 1);
        // Queue + link is one transaction: a draft of another account is
        // refused and nothing is queued.
        let foreign = s.draft_upsert(other, None, "{}", 40).unwrap();
        let before = s.outbox_rows(acct).unwrap().len();
        let m = NewOutboxMessage {
            account_id: acct,
            message_id: "w@example.com",
            raw: b"Subject: w\r\n\r\nb\r\n",
            envelope_from: "me@example.com",
            recipients: &rcpts,
            now: 40,
        };
        assert!(s.outbox_enqueue_for_draft(&m, 45, Some(foreign)).is_err());
        assert_eq!(s.outbox_rows(acct).unwrap().len(), before);
        let ob = s.outbox_enqueue_for_draft(&m, 45, Some(id2)).unwrap();
        assert_eq!(s.draft_get(id2).unwrap().unwrap().outbox_id, Some(ob));
        s.remove_account(acct).unwrap();
        assert!(
            s.draft_get(id2).unwrap().is_none(),
            "cascade on account removal"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_copies_are_replaced_atomically() {
        let (mut s, acct, dir) = setup("copies");
        let boxes = s.ensure_local_folders(acct).unwrap();
        let drafts = boxes[2];
        let msg = |mid: &'static str| NewMessage {
            mailbox_id: drafts,
            message_id: Some(mid),
            body: Some(b"Subject: d\r\n\r\nbody\r\n"),
            ..NewMessage::default()
        };
        s.replace_local_copy(None, &msg("v1@example.com")).unwrap();
        s.replace_local_copy(Some("v1@example.com"), &msg("v2@example.com"))
            .unwrap();
        assert_eq!(s.message_count(drafts).unwrap(), 1);
        assert_eq!(
            s.messages_with_message_id(drafts, "v2@example.com")
                .unwrap()
                .len(),
            1
        );
        // Server (UID) rows are never removed by Message-ID.
        s.insert_message(&NewMessage {
            mailbox_id: drafts,
            uid: Some(7),
            message_id: Some("v2@example.com"),
            ..NewMessage::default()
        })
        .unwrap();
        assert_eq!(
            s.remove_local_by_message_id(drafts, "v2@example.com")
                .unwrap(),
            1
        );
        assert_eq!(s.message_count(drafts).unwrap(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn staged_signatures_preferences_and_deleted_ids() {
        let (mut s, acct, dir) = setup("misc");
        let a = s
            .stage_attachment("report.pdf", "application/pdf", b"%PDF-1.4", 1)
            .unwrap();
        let back = s.staged_attachment(a.id).unwrap().unwrap();
        assert_eq!(back, a);
        assert_eq!(
            s.blobs()
                .get(&crate::BlobId::from_hex(&a.blob).unwrap())
                .unwrap(),
            b"%PDF-1.4"
        );
        assert!(s.staged_attachment(a.id + 1).unwrap().is_none());

        assert_eq!(s.signature(acct).unwrap(), None);
        s.set_signature(acct, Some("Me\nExample"), 1).unwrap();
        s.set_signature(acct, Some("Me"), 2).unwrap();
        assert_eq!(s.signature(acct).unwrap().as_deref(), Some("Me"));
        s.set_signature(acct, None, 3).unwrap();
        assert_eq!(s.signature(acct).unwrap(), None);

        s.set_preference("send_undo_secs", "5").unwrap();
        s.set_preference("send_undo_secs", "7").unwrap();
        assert_eq!(
            s.preference("send_undo_secs").unwrap().as_deref(),
            Some("7")
        );
        assert_eq!(s.preference("nope").unwrap(), None);

        let inbox = s.ensure_local_folders(acct).unwrap()[0];
        let del = posthutch_core::MessageFlags {
            deleted: true,
            ..posthutch_core::MessageFlags::default()
        };
        let a = s
            .insert_message(&NewMessage {
                mailbox_id: inbox,
                flags: del,
                ..NewMessage::default()
            })
            .unwrap();
        s.insert_message(&NewMessage {
            mailbox_id: inbox,
            ..NewMessage::default()
        })
        .unwrap();
        let hidden = s
            .insert_message(&NewMessage {
                mailbox_id: inbox,
                flags: del,
                ..NewMessage::default()
            })
            .unwrap();
        s.set_hidden(&[hidden], true).unwrap();
        assert_eq!(s.deleted_message_ids(inbox).unwrap(), vec![a]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
