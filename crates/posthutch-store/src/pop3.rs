//! POP3 support (Phase 3): UIDL tracking and local folders.
//!
//! POP3 has no server-side folders, so a POP3 account's mailboxes are all
//! local ([`LOCAL_FOLDERS`]); messages in them have no IMAP UID. Every
//! downloaded message is recorded in `pop3_uidls` **in the same transaction**
//! as the message row, so a crash can never leave a stored message without
//! its UIDL (which would re-download it) or a UIDL without its message.
//!
//! UIDL rows are kept after the server deletes the message (`on_server = 0`)
//! and survive local deletion (`message_id` becomes NULL): a server that
//! re-lists an old UIDL can then never cause a duplicate download.

use std::collections::HashMap;

use rusqlite::{params, OptionalExtension};

use crate::{insert_message_tx, NewMessage, Result, Store, StoreError};

/// The local folders of a POP3 account: `(wire name, SPECIAL-USE)`.
pub const LOCAL_FOLDERS: &[(&str, Option<&str>)] = &[
    ("INBOX", None),
    ("Archive", Some("\\Archive")),
    ("Drafts", Some("\\Drafts")),
    ("Sent", Some("\\Sent")),
    ("Trash", Some("\\Trash")),
];

/// Longest UIDL accepted (RFC 1939: 1 to 70 characters).
const MAX_UIDL_LEN: usize = 70;

/// One tracked POP3 message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pop3Uidl {
    pub uidl: String,
    /// Local message row, if it still exists locally.
    pub message_id: Option<i64>,
    /// Unix seconds when first downloaded (drives "delete after N days").
    pub first_seen: i64,
    /// Whether the last listing still showed it on the server.
    pub on_server: bool,
}

/// RFC 1939 unique-id: 1..=70 printable ASCII characters (0x21..=0x7E).
fn valid_uidl(uidl: &str) -> bool {
    !uidl.is_empty()
        && uidl.len() <= MAX_UIDL_LEN
        && uidl.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

impl Store {
    /// Creates (if missing) the local folders of a POP3 account and returns
    /// their mailbox ids in [`LOCAL_FOLDERS`] order.
    pub fn ensure_local_folders(&self, account_id: i64) -> Result<Vec<i64>> {
        LOCAL_FOLDERS
            .iter()
            .map(|(name, special)| {
                self.upsert_mailbox(account_id, name, Some(name), None, *special)
            })
            .collect()
    }

    /// Every UIDL recorded for an account, keyed by UIDL.
    pub fn pop3_uidls(&self, account_id: i64) -> Result<HashMap<String, Pop3Uidl>> {
        let mut stmt = self.conn.prepare(
            "SELECT uidl, message_id, first_seen, on_server FROM pop3_uidls
             WHERE account_id = ?1",
        )?;
        let rows = stmt.query_map(params![account_id], |r| {
            Ok(Pop3Uidl {
                uidl: r.get(0)?,
                message_id: r.get(1)?,
                first_seen: r.get(2)?,
                on_server: r.get::<_, i64>(3)? != 0,
            })
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let row = row?;
            out.insert(row.uidl.clone(), row);
        }
        Ok(out)
    }

    /// Stores a downloaded POP3 message and records its UIDL atomically.
    ///
    /// Idempotent: if the UIDL is already recorded nothing is inserted and
    /// `(existing message id, false)` is returned. Otherwise returns
    /// `(new message id, true)`. Rejects a UIDL that is not 1..=70 printable
    /// ASCII characters.
    pub fn insert_pop3_message(
        &mut self,
        account_id: i64,
        uidl: &str,
        msg: &NewMessage<'_>,
        now: i64,
    ) -> Result<(Option<i64>, bool)> {
        if !valid_uidl(uidl) {
            return Err(StoreError::Invalid("POP3 UIDL"));
        }
        let body_blob = match msg.body {
            Some(bytes) => Some(self.blobs.put(bytes)?.as_str().to_owned()),
            None => None,
        };
        let tx = self.conn.transaction()?;
        let existing: Option<Option<i64>> = tx
            .query_row(
                "SELECT message_id FROM pop3_uidls WHERE account_id = ?1 AND uidl = ?2",
                params![account_id, uidl],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(existing) = existing {
            tx.execute(
                "UPDATE pop3_uidls SET on_server = 1 WHERE account_id = ?1 AND uidl = ?2",
                params![account_id, uidl],
            )?;
            tx.commit()?;
            return Ok((existing, false));
        }
        let id = insert_message_tx(&tx, msg, body_blob.as_deref())?;
        tx.execute(
            "INSERT INTO pop3_uidls (account_id, uidl, message_id, first_seen, on_server)
             VALUES (?1, ?2, ?3, ?4, 1)",
            params![account_id, uidl, id, now],
        )?;
        tx.commit()?;
        Ok((Some(id), true))
    }

    /// After a listing: marks every recorded UIDL of the account as present
    /// or absent on the server. Returns how many are now absent.
    pub fn pop3_set_presence(&mut self, account_id: i64, present: &[&str]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE pop3_uidls SET on_server = 0 WHERE account_id = ?1",
            params![account_id],
        )?;
        {
            let mut stmt = tx.prepare(
                "UPDATE pop3_uidls SET on_server = 1 WHERE account_id = ?1 AND uidl = ?2",
            )?;
            for uidl in present {
                stmt.execute(params![account_id, uidl])?;
            }
        }
        let absent: i64 = tx.query_row(
            "SELECT COUNT(*) FROM pop3_uidls WHERE account_id = ?1 AND on_server = 0",
            params![account_id],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(usize::try_from(absent).unwrap_or(0))
    }

    /// Marks UIDLs as deleted from the server (after a successful `QUIT`).
    pub fn pop3_mark_deleted(&mut self, account_id: i64, uidls: &[&str]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "UPDATE pop3_uidls SET on_server = 0 WHERE account_id = ?1 AND uidl = ?2",
            )?;
            for uidl in uidls {
                stmt.execute(params![account_id, uidl])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Moves a message between local folders of the same account (POP3
    /// mailboxes are local). Messages with an IMAP UID are refused: those
    /// moves go through the IMAP action queue.
    pub fn move_local_message(&mut self, message_id: i64, dest_mailbox_id: i64) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE messages SET mailbox_id = ?2
             WHERE id = ?1 AND uid IS NULL
               AND (SELECT account_id FROM mailboxes WHERE id = messages.mailbox_id)
                 = (SELECT account_id FROM mailboxes WHERE id = ?2)",
            params![message_id, dest_mailbox_id],
        )?;
        if n == 1 {
            Ok(())
        } else {
            Err(StoreError::Invalid("local move"))
        }
    }

    /// Whether a message row has its full body stored locally.
    pub fn has_body(&self, message_id: i64) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT body_blob IS NOT NULL FROM messages WHERE id = ?1",
                params![message_id],
                |r| r.get::<_, bool>(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// Message row ids in a mailbox with this `Message-ID` (brackets
    /// stripped).
    pub fn messages_with_message_id(&self, mailbox_id: i64, message_id: &str) -> Result<Vec<i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM messages WHERE mailbox_id = ?1 AND message_id = ?2")?;
        let ids = stmt
            .query_map(params![mailbox_id, message_id], |r| r.get(0))?
            .collect::<std::result::Result<Vec<i64>, _>>()?;
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::{AccountKind, NewAccount};

    fn store(tag: &str) -> (Store, i64, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("posthutch-pop3-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let acct = store
            .add_account(&NewAccount {
                kind: AccountKind::Pop3,
                email: "p@example.com",
                display_name: None,
            })
            .unwrap();
        (store, acct, dir)
    }

    fn msg(mailbox_id: i64, body: &[u8]) -> NewMessage<'_> {
        NewMessage {
            mailbox_id,
            message_id: Some("m1@example.com"),
            body: Some(body),
            ..NewMessage::default()
        }
    }

    #[test]
    fn uidl_insert_is_atomic_and_idempotent_across_reopen() {
        let (mut s, acct, dir) = store("idem");
        let ids = s.ensure_local_folders(acct).unwrap();
        assert_eq!(ids.len(), LOCAL_FOLDERS.len());
        assert_eq!(s.ensure_local_folders(acct).unwrap(), ids);
        let inbox = ids[0];
        let (id, inserted) = s
            .insert_pop3_message(acct, "UID-1", &msg(inbox, b"x"), 100)
            .unwrap();
        assert!(inserted);
        drop(s);
        // "Restart": a new store handle sees the UIDL; a replay inserts nothing.
        let mut s = Store::open(&dir).unwrap();
        let (again, inserted) = s
            .insert_pop3_message(acct, "UID-1", &msg(inbox, b"x"), 200)
            .unwrap();
        assert!(!inserted);
        assert_eq!(again, id);
        assert_eq!(s.message_count(inbox).unwrap(), 1);
        let known = s.pop3_uidls(acct).unwrap();
        assert_eq!(known["UID-1"].first_seen, 100);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hostile_uidls_are_rejected() {
        let (mut s, acct, dir) = store("hostile");
        let inbox = s.ensure_local_folders(acct).unwrap()[0];
        for bad in ["", "a b", "a\r\nb", &"x".repeat(71), "é"] {
            assert!(s
                .insert_pop3_message(acct, bad, &msg(inbox, b"x"), 1)
                .is_err());
        }
        assert_eq!(s.message_count(inbox).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn presence_and_local_delete_keep_the_uidl() {
        let (mut s, acct, dir) = store("presence");
        let ids = s.ensure_local_folders(acct).unwrap();
        let (id, _) = s
            .insert_pop3_message(acct, "A", &msg(ids[0], b"a"), 1)
            .unwrap();
        s.insert_pop3_message(acct, "B", &msg(ids[0], b"b"), 1)
            .unwrap();
        assert_eq!(s.pop3_set_presence(acct, &["A"]).unwrap(), 1);
        assert!(!s.pop3_uidls(acct).unwrap()["B"].on_server);
        // Local move to Archive, then a local delete: the UIDL survives.
        s.move_local_message(id.unwrap(), ids[1]).unwrap();
        assert_eq!(s.message_count(ids[1]).unwrap(), 1);
        s.conn
            .execute("DELETE FROM messages WHERE id = ?1", params![id])
            .unwrap();
        let known = s.pop3_uidls(acct).unwrap();
        assert_eq!(known["A"].message_id, None);
        let (_, inserted) = s
            .insert_pop3_message(acct, "A", &msg(ids[0], b"a"), 2)
            .unwrap();
        assert!(
            !inserted,
            "a locally deleted message is never re-downloaded"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_move_across_accounts_or_of_imap_rows_is_refused() {
        let (mut s, acct, dir) = store("xacct");
        let ids = s.ensure_local_folders(acct).unwrap();
        let other = s
            .add_account(&NewAccount {
                kind: AccountKind::Pop3,
                email: "o@example.com",
                display_name: None,
            })
            .unwrap();
        let other_inbox = s.ensure_local_folders(other).unwrap()[0];
        let (id, _) = s
            .insert_pop3_message(acct, "A", &msg(ids[0], b"a"), 1)
            .unwrap();
        assert!(s.move_local_message(id.unwrap(), other_inbox).is_err());
        let imap_row = s
            .insert_message(&NewMessage {
                mailbox_id: ids[0],
                uid: Some(7),
                ..NewMessage::default()
            })
            .unwrap();
        assert!(s.move_local_message(imap_row, ids[1]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
