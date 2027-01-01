//! SMTP outbox (Phase 3). A message is persisted here — raw bytes in the
//! blob store, envelope in SQLite — **before** any send is attempted, and
//! every attempt is recorded before it starts (`state = 'sending'`), so a
//! crash mid-send is visible on restart.
//!
//! Completing a send and recording its Sent copy happen in **one**
//! transaction ([`Store::outbox_complete`]): either the row is `sent` and the
//! copy is queued/stored, or neither. A retried completion is a no-op, so a
//! message can never be copied to Sent twice by the outbox.

use rusqlite::{params, OptionalExtension};

use crate::{insert_message_tx, NewMessage, Result, Store, StoreError};

/// Outbox row state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxState {
    /// Waiting for its next attempt.
    Queued,
    /// An attempt started. Seen on load only after a crash mid-send: the
    /// outcome is unknown.
    Sending,
    /// Accepted by the submission server.
    Sent,
    /// Given up (permanent rejection or too many attempts); kept for the UI.
    Failed,
}

impl OutboxState {
    fn parse(s: &str) -> Self {
        match s {
            "sending" => OutboxState::Sending,
            "sent" => OutboxState::Sent,
            "failed" => OutboxState::Failed,
            _ => OutboxState::Queued,
        }
    }
}

/// One outbox entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRow {
    pub id: i64,
    pub account_id: i64,
    /// RFC 5322 `Message-ID` without angle brackets.
    pub message_id: String,
    /// Blob id of the raw RFC 5322 message.
    pub blob: String,
    /// SMTP envelope sender (`MAIL FROM`).
    pub envelope_from: String,
    /// SMTP envelope recipients (`RCPT TO`), including Bcc.
    pub recipients: Vec<String>,
    pub state: OutboxState,
    pub attempts: i64,
    pub next_attempt_at: i64,
    pub last_error: Option<String>,
    pub created_at: i64,
    pub sent_at: Option<i64>,
}

/// A message to put in the outbox.
#[derive(Debug, Clone)]
pub struct NewOutboxMessage<'a> {
    pub account_id: i64,
    pub message_id: &'a str,
    pub raw: &'a [u8],
    pub envelope_from: &'a str,
    pub recipients: &'a [String],
    pub now: i64,
}

/// What to do with the Sent copy when a send completes.
#[derive(Debug, Clone)]
pub enum SentCopy<'a> {
    /// Nothing (the provider files its own copy).
    None,
    /// Queue an offline action (an IMAP `APPEND` to Sent) atomically with
    /// the completion.
    Enqueue { kind: &'a str, payload: &'a str },
    /// Store into a local folder (POP3 accounts). Skipped if that folder
    /// already holds a message with the same `Message-ID`.
    Local(Box<NewMessage<'a>>),
}

/// An envelope token stored in the newline-separated `recipients` column.
fn valid_token(s: &str) -> bool {
    !s.is_empty() && !s.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0))
}

const COLS: &str = "id, account_id, message_id, blob, envelope_from, recipients, state, \
    attempts, next_attempt_at, last_error, created_at, sent_at";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<OutboxRow> {
    let recipients: String = r.get(5)?;
    let state: String = r.get(6)?;
    Ok(OutboxRow {
        id: r.get(0)?,
        account_id: r.get(1)?,
        message_id: r.get(2)?,
        blob: r.get(3)?,
        envelope_from: r.get(4)?,
        recipients: recipients.split('\n').map(str::to_owned).collect(),
        state: OutboxState::parse(&state),
        attempts: r.get(7)?,
        next_attempt_at: r.get(8)?,
        last_error: r.get(9)?,
        created_at: r.get(10)?,
        sent_at: r.get(11)?,
    })
}

impl Store {
    /// Persists a message to the outbox and returns its id. Idempotent per
    /// `(account, Message-ID)`: queuing the same message again returns the
    /// existing row instead of creating a second send.
    pub fn outbox_enqueue(&mut self, m: &NewOutboxMessage<'_>) -> Result<i64> {
        self.outbox_enqueue_held(m, m.now)
    }

    /// [`Store::outbox_enqueue`] with a send-undo window: the row is not due
    /// before `not_before` (Unix seconds) and can be withdrawn until then with
    /// [`Store::outbox_cancel_unsent`]. Queuing and holding are one insert,
    /// so no sender can pick the row up in between.
    pub fn outbox_enqueue_held(
        &mut self,
        m: &NewOutboxMessage<'_>,
        not_before: i64,
    ) -> Result<i64> {
        self.outbox_enqueue_for_draft(m, not_before, None)
    }

    /// [`Store::outbox_enqueue_held`] that also links `draft_id` to the new
    /// row in the same transaction, so a crash can never leave a queued
    /// message whose draft still looks unsent (or the reverse).
    pub fn outbox_enqueue_for_draft(
        &mut self,
        m: &NewOutboxMessage<'_>,
        not_before: i64,
        draft_id: Option<i64>,
    ) -> Result<i64> {
        if !valid_token(m.message_id)
            || !valid_token(m.envelope_from)
            || m.recipients.is_empty()
            || !m.recipients.iter().all(|r| valid_token(r))
        {
            return Err(StoreError::Invalid("outbox envelope"));
        }
        let blob = self.blobs.put(m.raw)?;
        let tx = self.conn.transaction()?;
        let existing: Option<i64> = tx
            .query_row(
                "SELECT id FROM outbox WHERE account_id = ?1 AND message_id = ?2",
                params![m.account_id, m.message_id],
                |r| r.get(0),
            )
            .optional()?;
        let id = if let Some(id) = existing {
            id
        } else {
            tx.execute(
                "INSERT INTO outbox (account_id, message_id, blob, envelope_from, recipients,
                                     state, next_attempt_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?7)",
                params![
                    m.account_id,
                    m.message_id,
                    blob.as_str(),
                    m.envelope_from,
                    m.recipients.join("\n"),
                    not_before.max(m.now),
                    m.now
                ],
            )?;
            tx.last_insert_rowid()
        };
        if let Some(draft) = draft_id {
            let n = tx.execute(
                "UPDATE drafts SET outbox_id = ?2 WHERE id = ?1 AND account_id = ?3",
                params![draft, id, m.account_id],
            )?;
            if n != 1 {
                return Err(StoreError::Invalid("draft id"));
            }
        }
        tx.commit()?;
        Ok(id)
    }

    /// One outbox row.
    pub fn outbox_get(&self, id: i64) -> Result<Option<OutboxRow>> {
        let sql = format!("SELECT {COLS} FROM outbox WHERE id = ?1");
        Ok(self.conn.query_row(&sql, params![id], row).optional()?)
    }

    /// All outbox rows of an account, oldest first.
    pub fn outbox_rows(&self, account_id: i64) -> Result<Vec<OutboxRow>> {
        let sql = format!("SELECT {COLS} FROM outbox WHERE account_id = ?1 ORDER BY id");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![account_id], row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Rows due for an attempt: queued (or left `sending` by a crash) with
    /// `next_attempt_at <= now`, oldest first.
    pub fn outbox_due(&self, account_id: i64, now: i64) -> Result<Vec<OutboxRow>> {
        let sql = format!(
            "SELECT {COLS} FROM outbox
             WHERE account_id = ?1 AND state IN ('queued', 'sending') AND next_attempt_at <= ?2
             ORDER BY id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![account_id, now], row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The earliest `next_attempt_at` of a queued (or crash-interrupted
    /// `sending`) row, if any: when the sender should wake next.
    pub fn outbox_next_due_at(&self, account_id: i64) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MIN(next_attempt_at) FROM outbox
             WHERE account_id = ?1 AND state IN ('queued', 'sending')",
            params![account_id],
            |r| r.get(0),
        )?)
    }

    /// "Retry now": makes every queued row that already had an attempt due
    /// at `now`. Rows never attempted keep their send-undo hold. Returns how
    /// many rows changed.
    pub fn outbox_retry_now(&self, account_id: i64, now: i64) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE outbox SET next_attempt_at = ?2
             WHERE account_id = ?1 AND state = 'queued' AND attempts > 0
               AND next_attempt_at > ?2",
            params![account_id, now],
        )?)
    }

    /// Records that an attempt is starting (`state = 'sending'`); returns the
    /// new attempt count. Fails if the row is already sent or failed.
    pub fn outbox_begin_attempt(&self, id: i64) -> Result<i64> {
        self.conn
            .query_row(
                "UPDATE outbox SET state = 'sending', attempts = attempts + 1
                 WHERE id = ?1 AND state IN ('queued', 'sending')
                 RETURNING attempts",
                params![id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(StoreError::Invalid("outbox row not sendable"))
    }

    /// Send-undo: withdraws a queued message that no attempt has started.
    /// Returns `false` once a send attempt began (or the row is sent,
    /// failed, or gone): from then on the message may already be on the
    /// wire and cannot be recalled. The check and the delete are one
    /// statement, so it cannot race [`Store::outbox_begin_attempt`].
    pub fn outbox_cancel_unsent(&self, id: i64) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM outbox WHERE id = ?1 AND state = 'queued' AND attempts = 0",
            params![id],
        )?;
        Ok(n == 1)
    }

    /// Puts a row back in the queue for a later attempt.
    pub fn outbox_retry_later(&self, id: i64, next_attempt_at: i64, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE outbox SET state = 'queued', next_attempt_at = ?2, last_error = ?3
             WHERE id = ?1 AND state IN ('queued', 'sending')",
            params![id, next_attempt_at, error],
        )?;
        Ok(())
    }

    /// Gives up on a row (kept for the UI; never retried automatically).
    pub fn outbox_fail(&self, id: i64, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE outbox SET state = 'failed', last_error = ?2
             WHERE id = ?1 AND state IN ('queued', 'sending')",
            params![id, error],
        )?;
        Ok(())
    }

    /// Marks a row sent and records its Sent copy in one transaction.
    /// Returns `false` (and does nothing) if the row was already sent, so a
    /// retried completion can never file a second Sent copy.
    pub fn outbox_complete(&mut self, id: i64, now: i64, copy: &SentCopy<'_>) -> Result<bool> {
        let body_blob = match copy {
            SentCopy::Local(m) => match m.body {
                Some(b) => Some(self.blobs.put(b)?.as_str().to_owned()),
                None => None,
            },
            _ => None,
        };
        let tx = self.conn.transaction()?;
        let account_id: Option<i64> = tx
            .query_row(
                "UPDATE outbox SET state = 'sent', sent_at = ?2, last_error = NULL
                 WHERE id = ?1 AND state IN ('queued', 'sending')
                 RETURNING account_id",
                params![id, now],
                |r| r.get(0),
            )
            .optional()?;
        let Some(account_id) = account_id else {
            return Ok(false); // already sent/failed: idempotent no-op
        };
        match copy {
            SentCopy::None => {}
            SentCopy::Enqueue { kind, payload } => {
                tx.execute(
                    "INSERT INTO pending_actions (account_id, kind, payload, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![account_id, kind, payload, now],
                )?;
            }
            SentCopy::Local(m) => {
                let dup: Option<i64> = match m.message_id {
                    Some(mid) => tx
                        .query_row(
                            "SELECT id FROM messages WHERE mailbox_id = ?1 AND message_id = ?2",
                            params![m.mailbox_id, mid],
                            |r| r.get(0),
                        )
                        .optional()?,
                    None => None,
                };
                if dup.is_none() {
                    insert_message_tx(&tx, m, body_blob.as_deref())?;
                }
            }
        }
        tx.commit()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::assert_is_empty)]
    use super::*;
    use crate::{AccountKind, NewAccount};

    fn setup(tag: &str) -> (Store, i64, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("posthutch-outbox-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let acct = store
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me@example.com",
                display_name: None,
            })
            .unwrap();
        (store, acct, dir)
    }

    fn new(acct: i64, rcpts: &[String]) -> NewOutboxMessage<'_> {
        NewOutboxMessage {
            account_id: acct,
            message_id: "abc@example.com",
            raw: b"Subject: x\r\n\r\nbody\r\n",
            envelope_from: "me@example.com",
            recipients: rcpts,
            now: 10,
        }
    }

    #[test]
    fn enqueue_is_idempotent_and_validated() {
        let (mut s, acct, dir) = setup("enq");
        let rcpts = vec!["a@example.com".to_owned(), "b@example.com".to_owned()];
        let id = s.outbox_enqueue(&new(acct, &rcpts)).unwrap();
        assert_eq!(s.outbox_enqueue(&new(acct, &rcpts)).unwrap(), id);
        let row = s.outbox_get(id).unwrap().unwrap();
        assert_eq!(row.recipients, rcpts);
        assert_eq!(row.state, OutboxState::Queued);
        let bad = vec!["a@example.com\r\nRCPT TO:<x@evil>".to_owned()];
        assert!(s.outbox_enqueue(&new(acct, &bad)).is_err());
        assert!(s.outbox_enqueue(&new(acct, &[])).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn send_undo_holds_and_cancels_only_before_the_first_attempt() {
        let (mut s, acct, dir) = setup("undo");
        let rcpts = vec!["a@example.com".to_owned()];
        // Held for 5 s after `now = 10`: not due at 14, due at 15.
        let id = s.outbox_enqueue_held(&new(acct, &rcpts), 15).unwrap();
        assert!(s.outbox_due(acct, 14).unwrap().is_empty());
        assert_eq!(s.outbox_due(acct, 15).unwrap().len(), 1);
        assert!(s.outbox_cancel_unsent(id).unwrap());
        assert!(s.outbox_get(id).unwrap().is_none());
        assert!(!s.outbox_cancel_unsent(id).unwrap());
        // A sender that listed the row before the cancel gets `Invalid` and
        // skips it (the contract `process_outbox` relies on).
        assert!(matches!(
            s.outbox_begin_attempt(id),
            Err(StoreError::Invalid(_))
        ));

        // Once an attempt started the message may be on the wire: no recall.
        let id = s.outbox_enqueue_held(&new(acct, &rcpts), 15).unwrap();
        s.outbox_begin_attempt(id).unwrap();
        assert!(!s.outbox_cancel_unsent(id).unwrap());
        s.outbox_retry_later(id, 99, "transient").unwrap();
        assert!(!s.outbox_cancel_unsent(id).unwrap(), "attempted rows stay");
        // "Retry now" advances only rows that were attempted, never a hold.
        let held = vec!["c@example.com".to_owned()];
        let mut h = new(acct, &held);
        h.message_id = "held@example.com";
        let hid = s.outbox_enqueue_held(&h, 50).unwrap();
        assert_eq!(s.outbox_retry_now(acct, 20).unwrap(), 1);
        assert_eq!(s.outbox_get(id).unwrap().unwrap().next_attempt_at, 20);
        assert_eq!(s.outbox_get(hid).unwrap().unwrap().next_attempt_at, 50);
        assert_eq!(s.outbox_next_due_at(acct).unwrap(), Some(20));
        assert!(s.outbox_cancel_unsent(hid).unwrap());
        // A hold in the past never makes a row due earlier than `now`.
        let other = vec!["b@example.com".to_owned()];
        let mut m = new(acct, &other);
        m.message_id = "other@example.com";
        let id2 = s.outbox_enqueue_held(&m, 0).unwrap();
        assert_eq!(s.outbox_get(id2).unwrap().unwrap().next_attempt_at, 10);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_mid_send_leaves_a_due_sending_row_and_completion_is_once() {
        let (mut s, acct, dir) = setup("crash");
        let rcpts = vec!["a@example.com".to_owned()];
        let id = s.outbox_enqueue(&new(acct, &rcpts)).unwrap();
        assert_eq!(s.outbox_begin_attempt(id).unwrap(), 1);
        drop(s); // "crash"
        let mut s = Store::open(&dir).unwrap();
        let due = s.outbox_due(acct, 10).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].state, OutboxState::Sending);
        assert_eq!(s.outbox_begin_attempt(id).unwrap(), 2);
        let copy = SentCopy::Enqueue {
            kind: "append",
            payload: "{}",
        };
        assert!(s.outbox_complete(id, 20, &copy).unwrap());
        assert!(!s.outbox_complete(id, 21, &copy).unwrap());
        assert_eq!(
            s.pending_action_count().unwrap(),
            1,
            "exactly one Sent copy"
        );
        assert!(s.outbox_due(acct, 100).unwrap().is_empty());
        assert!(s.outbox_begin_attempt(id).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_sent_copy_is_deduplicated_by_message_id() {
        let (mut s, acct, dir) = setup("local");
        let sent = s.add_mailbox(acct, "Sent", Some("\\Sent")).unwrap();
        let rcpts = vec!["a@example.com".to_owned()];
        let copy = SentCopy::Local(Box::new(NewMessage {
            mailbox_id: sent,
            message_id: Some("abc@example.com"),
            body: Some(b"raw"),
            ..NewMessage::default()
        }));
        let id1 = s.outbox_enqueue(&new(acct, &rcpts)).unwrap();
        assert!(s.outbox_complete(id1, 1, &copy).unwrap());
        // A second outbox row with the same Message-ID (another account
        // path) must not add a second Sent copy either.
        s.conn
            .execute(
                "UPDATE outbox SET message_id = 'other' WHERE id = ?1",
                params![id1],
            )
            .unwrap();
        let id2 = s.outbox_enqueue(&new(acct, &rcpts)).unwrap();
        assert_ne!(id1, id2);
        assert!(s.outbox_complete(id2, 2, &copy).unwrap());
        assert_eq!(s.message_count(sent).unwrap(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retry_and_fail_transitions() {
        let (mut s, acct, dir) = setup("retry");
        let rcpts = vec!["a@example.com".to_owned()];
        let id = s.outbox_enqueue(&new(acct, &rcpts)).unwrap();
        s.outbox_begin_attempt(id).unwrap();
        s.outbox_retry_later(id, 500, "421 try later").unwrap();
        assert_eq!(s.outbox_next_due_at(acct).unwrap(), Some(500));
        assert!(s.outbox_due(acct, 499).unwrap().is_empty());
        assert_eq!(s.outbox_due(acct, 500).unwrap().len(), 1);
        s.outbox_fail(id, "550 no such user").unwrap();
        let row = s.outbox_get(id).unwrap().unwrap();
        assert_eq!(row.state, OutboxState::Failed);
        assert_eq!(row.last_error.as_deref(), Some("550 no such user"));
        assert!(s.outbox_due(acct, 1000).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
