//! Mailbox and message operations used by protocol sync engines (IMAP in
//! Phase 2). Mailboxes are keyed by `(account_id, name)` where `name` is the
//! server's wire name; messages by `(mailbox_id, uid)`.
//!
//! UIDs are IMAP `nz-number`s (`u32`); they are stored as SQLite integers and
//! anything outside `1..=u32::MAX` read back from disk is ignored.

use posthutch_core::MessageFlags;
use rusqlite::{params, OptionalExtension};

use crate::{flags_from_bits, flags_to_bits, Result, Store};

/// One cached mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailboxRow {
    pub id: i64,
    pub account_id: i64,
    /// Server wire name (identity; e.g. modified UTF-7 for IMAP).
    pub name: String,
    /// Human-readable name for display.
    pub display_name: Option<String>,
    /// Hierarchy delimiter, if any.
    pub delimiter: Option<String>,
    /// `SPECIAL-USE` attribute, e.g. `\Sent`.
    pub special_use: Option<String>,
    /// The sync checkpoint.
    pub sync: SyncState,
}

/// Per-mailbox sync checkpoint (IMAP `UIDVALIDITY`, `HIGHESTMODSEQ`,
/// `UIDNEXT`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncState {
    pub uidvalidity: Option<u32>,
    pub highestmodseq: Option<u64>,
    pub uidnext: Option<u32>,
}

fn to_u32(v: Option<i64>) -> Option<u32> {
    v.and_then(|x| u32::try_from(x).ok()).filter(|&x| x != 0)
}

fn to_u64(v: Option<i64>) -> Option<u64> {
    v.and_then(|x| u64::try_from(x).ok()).filter(|&x| x != 0)
}

/// `u64` → SQLite integer. MODSEQ values are ≤ 2^63-1 by RFC 7162, so this
/// only saturates on values the protocol layer already rejects.
fn from_u64(v: Option<u64>) -> Option<i64> {
    v.map(|x| i64::try_from(x).unwrap_or(i64::MAX))
}

impl Store {
    /// Inserts or updates a mailbox by `(account_id, name)`, returning its id.
    pub fn upsert_mailbox(
        &self,
        account_id: i64,
        name: &str,
        display_name: Option<&str>,
        delimiter: Option<&str>,
        special_use: Option<&str>,
    ) -> Result<i64> {
        Ok(self.conn.query_row(
            "INSERT INTO mailboxes (account_id, name, display_name, delimiter, special_use)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (account_id, name) DO UPDATE SET
                display_name = excluded.display_name,
                delimiter    = excluded.delimiter,
                special_use  = excluded.special_use
             RETURNING id",
            params![account_id, name, display_name, delimiter, special_use],
            |r| r.get(0),
        )?)
    }

    fn mailbox_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MailboxRow> {
        Ok(MailboxRow {
            id: r.get(0)?,
            account_id: r.get(1)?,
            name: r.get(2)?,
            display_name: r.get(3)?,
            delimiter: r.get(4)?,
            special_use: r.get(5)?,
            sync: SyncState {
                uidvalidity: to_u32(r.get(6)?),
                highestmodseq: to_u64(r.get(7)?),
                uidnext: to_u32(r.get(8)?),
            },
        })
    }

    const MAILBOX_COLS: &'static str = concat!(
        "id, account_id, name, display_name, delimiter, ",
        // The effective role (ADR-0072): the user's choice wins; a server
        // flag for a role the user assigned elsewhere is dropped.
        "COALESCE((SELECT r.special FROM mailbox_roles r WHERE r.mailbox_id = mailboxes.id), ",
        "CASE WHEN EXISTS (SELECT 1 FROM mailbox_roles r WHERE r.account_id = mailboxes.account_id ",
        "AND r.special = mailboxes.special_use COLLATE NOCASE) THEN NULL ELSE special_use END), ",
        "uidvalidity, highestmodseq, uidnext"
    );

    /// All mailboxes of an account, by name.
    pub fn mailboxes(&self, account_id: i64) -> Result<Vec<MailboxRow>> {
        let sql = format!(
            "SELECT {} FROM mailboxes WHERE account_id = ?1 ORDER BY name",
            Self::MAILBOX_COLS
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![account_id], Self::mailbox_from_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// One mailbox by id.
    pub fn mailbox(&self, mailbox_id: i64) -> Result<Option<MailboxRow>> {
        let sql = format!("SELECT {} FROM mailboxes WHERE id = ?1", Self::MAILBOX_COLS);
        Ok(self
            .conn
            .query_row(&sql, params![mailbox_id], Self::mailbox_from_row)
            .optional()?)
    }

    /// One mailbox by account and wire name.
    pub fn mailbox_by_name(&self, account_id: i64, name: &str) -> Result<Option<MailboxRow>> {
        let sql = format!(
            "SELECT {} FROM mailboxes WHERE account_id = ?1 AND name = ?2",
            Self::MAILBOX_COLS
        );
        Ok(self
            .conn
            .query_row(&sql, params![account_id, name], Self::mailbox_from_row)
            .optional()?)
    }

    /// The SPECIAL-USE flag the server gave a mailbox, regardless of the
    /// user's role choices (ADR-0072).
    pub fn server_special_use(&self, mailbox_id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT special_use FROM mailboxes WHERE id = ?1",
                params![mailbox_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Every cached message row of a mailbox, hidden ones included (what a
    /// local delete of the mailbox would discard).
    pub fn mailbox_row_count(&self, mailbox_id: i64) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE mailbox_id = ?1",
            params![mailbox_id],
            |r| r.get(0),
        )?)
    }

    /// Removes a mailbox and its cached messages (it vanished on the server,
    /// or the user deleted it).
    pub fn remove_mailbox(&mut self, mailbox_id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM messages_fts WHERE rowid IN
                (SELECT id FROM messages WHERE mailbox_id = ?1)",
            params![mailbox_id],
        )?;
        tx.execute("DELETE FROM mailboxes WHERE id = ?1", params![mailbox_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Records the sync checkpoint for a mailbox.
    pub fn set_sync_state(&self, mailbox_id: i64, state: &SyncState) -> Result<()> {
        self.conn.execute(
            "UPDATE mailboxes SET uidvalidity = ?2, highestmodseq = ?3, uidnext = ?4
             WHERE id = ?1",
            params![
                mailbox_id,
                state.uidvalidity.map(i64::from),
                from_u64(state.highestmodseq),
                state.uidnext.map(i64::from),
            ],
        )?;
        Ok(())
    }

    /// Drops every cached message of *one* mailbox and resets its checkpoint
    /// (IMAP `UIDVALIDITY` changed). Other mailboxes are untouched. Returns the
    /// number of messages removed.
    pub fn invalidate_mailbox(&mut self, mailbox_id: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM messages_fts WHERE rowid IN
                (SELECT id FROM messages WHERE mailbox_id = ?1)",
            params![mailbox_id],
        )?;
        let n = tx.execute(
            "DELETE FROM messages WHERE mailbox_id = ?1",
            params![mailbox_id],
        )?;
        tx.execute(
            "UPDATE mailboxes SET uidvalidity = NULL, highestmodseq = NULL, uidnext = NULL
             WHERE id = ?1",
            params![mailbox_id],
        )?;
        tx.commit()?;
        Ok(n)
    }

    /// All cached UIDs of a mailbox, ascending.
    pub fn uids(&self, mailbox_id: i64) -> Result<Vec<u32>> {
        let mut stmt = self.conn.prepare(
            "SELECT uid FROM messages WHERE mailbox_id = ?1 AND uid IS NOT NULL ORDER BY uid",
        )?;
        let uids = stmt
            .query_map(params![mailbox_id], |r| r.get::<_, i64>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(uids.into_iter().filter_map(|u| to_u32(Some(u))).collect())
    }

    /// Highest cached UID of a mailbox.
    pub fn max_uid(&self, mailbox_id: i64) -> Result<Option<u32>> {
        let v: Option<i64> = self.conn.query_row(
            "SELECT MAX(uid) FROM messages WHERE mailbox_id = ?1",
            params![mailbox_id],
            |r| r.get(0),
        )?;
        Ok(to_u32(v))
    }

    /// Message row id for `(mailbox_id, uid)`.
    pub fn message_id_by_uid(&self, mailbox_id: i64, uid: u32) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM messages WHERE mailbox_id = ?1 AND uid = ?2",
                params![mailbox_id, i64::from(uid)],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// `(mailbox_id, uid, size)` of a message row.
    pub fn message_location(&self, message_id: i64) -> Result<Option<(i64, Option<u32>, i64)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT mailbox_id, uid, size FROM messages WHERE id = ?1",
                params![message_id],
                |r| Ok((r.get(0)?, to_u32(r.get(1)?), r.get(2)?)),
            )
            .optional()?)
    }

    /// Cached flags for `(mailbox_id, uid)`.
    pub fn flags_by_uid(&self, mailbox_id: i64, uid: u32) -> Result<Option<MessageFlags>> {
        let bits: Option<i64> = self
            .conn
            .query_row(
                "SELECT flags FROM messages WHERE mailbox_id = ?1 AND uid = ?2",
                params![mailbox_id, i64::from(uid)],
                |r| r.get(0),
            )
            .optional()?;
        Ok(bits.map(flags_from_bits))
    }

    /// Inserts a message, or — if `(mailbox_id, uid)` already exists — only
    /// refreshes its flags and modseq. Idempotent, so a sync interrupted and
    /// retried never duplicates rows. Returns the row id.
    pub fn upsert_message(&mut self, msg: &crate::NewMessage<'_>) -> Result<i64> {
        if let Some(uid) = msg.uid.and_then(|u| u32::try_from(u).ok()) {
            if let Some(id) = self.message_id_by_uid(msg.mailbox_id, uid)? {
                self.conn.execute(
                    "UPDATE messages SET flags = ?2, modseq = COALESCE(?3, modseq) WHERE id = ?1",
                    params![id, flags_to_bits(msg.flags), msg.modseq],
                )?;
                return Ok(id);
            }
        }
        self.insert_message(msg)
    }

    /// Inserts or updates many messages in one transaction (bulk header sync).
    /// If `(mailbox_id, uid)` already exists, only refreshes its flags and
    /// modseq; otherwise inserts the row (with its references and FTS row).
    /// Bodies (if any) are stored in the blob store first. Returns the number
    /// of messages processed.
    pub fn upsert_messages(&mut self, msgs: &[crate::NewMessage<'_>]) -> Result<usize> {
        let mut blobs = Vec::with_capacity(msgs.len());
        for msg in msgs {
            blobs.push(match msg.body {
                Some(bytes) => Some(self.blobs.put(bytes)?.as_str().to_owned()),
                None => None,
            });
        }
        let tx = self.conn.transaction()?;
        for (msg, blob) in msgs.iter().zip(&blobs) {
            if let Some(uid) = msg.uid.and_then(|u| u32::try_from(u).ok()) {
                let existing: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM messages WHERE mailbox_id = ?1 AND uid = ?2",
                        params![msg.mailbox_id, i64::from(uid)],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(id) = existing {
                    tx.execute(
                        "UPDATE messages SET flags = ?2, modseq = COALESCE(?3, modseq) WHERE id = ?1",
                        params![id, flags_to_bits(msg.flags), msg.modseq],
                    )?;
                    continue;
                }
            }
            crate::insert_message_tx(&tx, msg, blob.as_deref())?;
        }
        tx.commit()?;
        Ok(msgs.len())
    }

    /// Updates flags (and modseq) of a cached message. Returns whether a row
    /// matched.
    pub fn update_flags_by_uid(
        &self,
        mailbox_id: i64,
        uid: u32,
        flags: MessageFlags,
        modseq: Option<u64>,
    ) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE messages SET flags = ?3, modseq = COALESCE(?4, modseq)
             WHERE mailbox_id = ?1 AND uid = ?2",
            params![
                mailbox_id,
                i64::from(uid),
                flags_to_bits(flags),
                from_u64(modseq)
            ],
        )?;
        Ok(n > 0)
    }

    /// Updates flags (and modseq) for many cached messages in a single
    /// transaction. Returns the number of rows matched.
    pub fn update_flags_batch(
        &mut self,
        mailbox_id: i64,
        updates: &[(u32, MessageFlags, Option<u64>)],
    ) -> Result<usize> {
        if updates.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction()?;
        let mut matched = 0usize;
        {
            let mut stmt = tx.prepare_cached(
                "UPDATE messages SET flags = ?3, modseq = COALESCE(?4, modseq)
                 WHERE mailbox_id = ?1 AND uid = ?2",
            )?;
            for &(uid, flags, modseq) in updates {
                let n = stmt.execute(params![
                    mailbox_id,
                    i64::from(uid),
                    flags_to_bits(flags),
                    from_u64(modseq)
                ])?;
                if n > 0 {
                    matched += 1;
                }
            }
        }
        tx.commit()?;
        Ok(matched)
    }

    /// Deletes cached messages with `lo <= uid <= hi` in one mailbox. Ranges
    /// are applied in SQL, so a hostile `1:4294967295` costs one statement,
    /// not four billion. Returns the number removed.
    pub fn delete_uid_range(&mut self, mailbox_id: i64, lo: u32, hi: u32) -> Result<usize> {
        let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM messages_fts WHERE rowid IN
                (SELECT id FROM messages WHERE mailbox_id = ?1 AND uid BETWEEN ?2 AND ?3)",
            params![mailbox_id, i64::from(lo), i64::from(hi)],
        )?;
        let n = tx.execute(
            "DELETE FROM messages WHERE mailbox_id = ?1 AND uid BETWEEN ?2 AND ?3",
            params![mailbox_id, i64::from(lo), i64::from(hi)],
        )?;
        tx.commit()?;
        Ok(n)
    }

    /// Stores a downloaded body: blob first (content-addressed, idempotent),
    /// then the row's blob pointer and FTS body text.
    pub fn set_body(&mut self, message_id: i64, body: &[u8], body_fts: Option<&str>) -> Result<()> {
        let blob = self.blobs.put(body)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE messages SET body_blob = ?2 WHERE id = ?1",
            params![message_id, blob.as_str()],
        )?;
        if let Some(text) = body_fts {
            tx.execute(
                "UPDATE messages_fts SET body = ?2 WHERE rowid = ?1",
                params![message_id, text],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Updates the cached `has_attachments` flag on a message row.
    /// Returns `true` if the stored value actually changed.
    pub fn set_has_attachments(&mut self, message_id: i64, has_attachments: bool) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE messages SET has_attachments = ?2 WHERE id = ?1 AND has_attachments != ?2",
            params![message_id, has_attachments],
        )?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{AccountKind, NewAccount, NewMessage};

    fn store(tag: &str) -> (Store, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("posthutch-store-sync-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Store::open(&dir).unwrap(), dir)
    }

    fn msg(mailbox_id: i64, uid: i64) -> NewMessage<'static> {
        NewMessage {
            mailbox_id,
            uid: Some(uid),
            subject: Some("s"),
            ..NewMessage::default()
        }
    }

    #[test]
    fn upsert_is_idempotent_and_invalidation_is_per_mailbox() {
        let (mut s, dir) = store("inval");
        let acct = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "a@x",
                display_name: None,
            })
            .unwrap();
        let inbox = s
            .upsert_mailbox(acct, "INBOX", None, Some("/"), None)
            .unwrap();
        let again = s
            .upsert_mailbox(acct, "INBOX", Some("Inbox"), Some("/"), None)
            .unwrap();
        assert_eq!(inbox, again);
        let other = s
            .upsert_mailbox(acct, "Archive", None, Some("/"), None)
            .unwrap();

        for uid in 1..=5 {
            s.upsert_message(&msg(inbox, uid)).unwrap();
            s.upsert_message(&msg(inbox, uid)).unwrap();
            s.upsert_message(&msg(other, uid)).unwrap();
        }
        assert_eq!(s.message_count(inbox).unwrap(), 5);
        s.set_sync_state(
            inbox,
            &SyncState {
                uidvalidity: Some(9),
                highestmodseq: Some(100),
                uidnext: Some(6),
            },
        )
        .unwrap();
        assert_eq!(s.mailbox(inbox).unwrap().unwrap().sync.uidvalidity, Some(9));

        assert_eq!(s.invalidate_mailbox(inbox).unwrap(), 5);
        assert_eq!(s.message_count(inbox).unwrap(), 0);
        assert_eq!(s.message_count(other).unwrap(), 5);
        assert_eq!(
            s.mailbox(inbox).unwrap().unwrap().sync,
            SyncState::default()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn huge_uid_range_delete_is_cheap_and_bounded() {
        let (mut s, dir) = store("range");
        let acct = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "a@x",
                display_name: None,
            })
            .unwrap();
        let mb = s.upsert_mailbox(acct, "INBOX", None, None, None).unwrap();
        for uid in [1, 7, 4_000_000_000] {
            s.upsert_message(&msg(mb, uid)).unwrap();
        }
        assert_eq!(s.delete_uid_range(mb, u32::MAX, 2).unwrap(), 2);
        assert_eq!(s.uids(mb).unwrap(), vec![1]);
        assert_eq!(s.max_uid(mb).unwrap(), Some(1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upsert_messages_batches_inserts_and_updates() {
        let (mut s, dir) = store("upsert-batch");
        let acct = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "a@x",
                display_name: None,
            })
            .unwrap();
        let mb = s.upsert_mailbox(acct, "INBOX", None, None, None).unwrap();

        let batch: Vec<NewMessage<'static>> = (1..=3).map(|uid| msg(mb, uid)).collect();
        assert_eq!(s.upsert_messages(&batch).unwrap(), 3);
        assert_eq!(s.message_count(mb).unwrap(), 3);

        // Re-upserting existing rows updates flags/modseq without duplicating,
        // mixed with a brand-new row in the same batch.
        let mixed = vec![
            NewMessage {
                mailbox_id: mb,
                uid: Some(2),
                flags: MessageFlags {
                    seen: true,
                    flagged: true,
                    ..MessageFlags::default()
                },
                modseq: Some(42),
                ..NewMessage::default()
            },
            msg(mb, 4),
        ];
        assert_eq!(s.upsert_messages(&mixed).unwrap(), 2);
        assert_eq!(s.message_count(mb).unwrap(), 4);
        let f2 = s.flags_by_uid(mb, 2).unwrap().unwrap();
        assert!(f2.seen && f2.flagged);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
