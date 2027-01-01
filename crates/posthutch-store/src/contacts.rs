//! Address completion (ADR-0048): people an account has written to or
//! received mail from. Filled by the `contacts_from_message` trigger (senders,
//! `uses = 0`) and by [`Store::record_sent_contacts`] (one use per recipient
//! per send), so people the user actually wrote to rank first. Senders are
//! server data: the caller must still validate what it shows or sends.

use rusqlite::params;

use crate::{Result, Store};

/// A completion candidate. `address` is lower-case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub address: String,
    pub name: Option<String>,
    /// Times the user sent to this address (0 = only seen as a sender).
    pub uses: i64,
}

/// `text%` with LIKE wildcards escaped (`\` is the escape character).
fn prefix_pattern(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 1);
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

impl Store {
    /// Contacts of `account_id` whose address starts with `prefix`, or whose
    /// name or any word of it does (ASCII case-insensitive). The user's own
    /// account addresses are left out. Ranked by uses, then recency.
    pub fn contacts_matching(
        &self,
        account_id: i64,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<Contact>> {
        let pattern = prefix_pattern(prefix);
        let word = format!("% {pattern}");
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT address, name, uses FROM contacts
             WHERE account_id = ?1
               AND (address LIKE ?2 ESCAPE '\\' OR name LIKE ?2 ESCAPE '\\'
                    OR name LIKE ?3 ESCAPE '\\')
               AND address NOT IN (SELECT lower(email) FROM accounts)
             ORDER BY uses DESC, last_seen DESC, address
             LIMIT ?4",
        )?;
        let rows = stmt
            .query_map(params![account_id, pattern, word, limit], |r| {
                Ok(Contact {
                    address: r.get(0)?,
                    name: r.get(1)?,
                    uses: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Records one use of each recipient of a message the user sent. A name
    /// the user typed replaces a stored one.
    pub fn record_sent_contacts(
        &mut self,
        account_id: i64,
        recipients: &[(&str, Option<&str>)],
        now: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO contacts (account_id, address, name, last_seen, uses)
                 VALUES (?1, lower(?2), ?3, ?4, 1)
                 ON CONFLICT (account_id, address) DO UPDATE SET
                     name = COALESCE(excluded.name, contacts.name),
                     last_seen = MAX(contacts.last_seen, excluded.last_seen),
                     uses = contacts.uses + 1",
            )?;
            for (address, name) in recipients {
                stmt.execute(params![account_id, address, name, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::assert_is_empty)]
    use super::*;
    use crate::{AccountKind, NewAccount, NewMessage};

    fn setup(tag: &str) -> (Store, i64, i64, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("posthutch-contacts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let acct = store
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "Me@Example.com",
                display_name: None,
            })
            .unwrap();
        let inbox = store.add_mailbox(acct, "INBOX", Some("\\Inbox")).unwrap();
        (store, acct, inbox, dir)
    }

    fn receive(s: &mut Store, mailbox: i64, uid: i64, name: Option<&str>, addr: &str, date: i64) {
        s.insert_message(&NewMessage {
            mailbox_id: mailbox,
            uid: Some(uid),
            from_name: name,
            from_addr: Some(addr),
            date: Some(date),
            ..NewMessage::default()
        })
        .unwrap();
    }

    fn addresses(c: &[Contact]) -> Vec<&str> {
        c.iter().map(|c| c.address.as_str()).collect()
    }

    #[test]
    fn senders_arrive_by_trigger_and_sent_recipients_rank_first() {
        let (mut s, acct, inbox, dir) = setup("rank");
        receive(
            &mut s,
            inbox,
            1,
            Some("Alice Smith"),
            "Alice@Example.org",
            100,
        );
        receive(&mut s, inbox, 2, Some("Alan"), "alan@example.org", 200);
        receive(&mut s, inbox, 3, None, "me@example.com", 300);
        // Newest sender first while nobody has been written to.
        assert_eq!(
            addresses(&s.contacts_matching(acct, "al", 10).unwrap()),
            ["alan@example.org", "alice@example.org"]
        );
        s.record_sent_contacts(acct, &[("ALICE@example.org", None)], 50)
            .unwrap();
        let found = s.contacts_matching(acct, "al", 10).unwrap();
        assert_eq!(addresses(&found), ["alice@example.org", "alan@example.org"]);
        assert_eq!(found[0].uses, 1);
        assert_eq!(found[0].name.as_deref(), Some("Alice Smith"));
        // A word inside the name matches; the account's own address never does.
        assert_eq!(
            addresses(&s.contacts_matching(acct, "smi", 10).unwrap()),
            ["alice@example.org"]
        );
        assert!(s.contacts_matching(acct, "me@", 10).unwrap().is_empty());
        assert_eq!(s.contacts_matching(acct, "a", 1).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wildcards_are_literal_and_accounts_are_separate() {
        let (mut s, acct, inbox, dir) = setup("wild");
        receive(&mut s, inbox, 1, None, "a_b@example.org", 1);
        receive(&mut s, inbox, 2, None, "axb@example.org", 2);
        assert_eq!(
            addresses(&s.contacts_matching(acct, "a_", 10).unwrap()),
            ["a_b@example.org"]
        );
        assert!(s.contacts_matching(acct, "%", 10).unwrap().is_empty());
        let other = s
            .add_account(&NewAccount {
                kind: AccountKind::Pop3,
                email: "o@example.com",
                display_name: None,
            })
            .unwrap();
        assert!(s.contacts_matching(other, "a", 10).unwrap().is_empty());
        // Removing the account removes its contacts.
        s.conn
            .execute("DELETE FROM accounts WHERE id = ?1", [acct])
            .unwrap();
        let left: i64 = s
            .conn
            .query_row("SELECT count(*) FROM contacts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upgrading_from_v6_backfills_senders_of_stored_mail() {
        let (mut s, acct, inbox, dir) = setup("upgrade");
        receive(&mut s, inbox, 1, Some("Old"), "Old@Example.org", 5);
        // Put the database back to its v6 shape, then reopen it.
        s.conn
            .execute_batch(
                "DROP INDEX idx_messages_smart_all; DROP INDEX idx_messages_smart_unread; DROP INDEX idx_messages_smart_flagged; DROP INDEX idx_messages_smart_from; DROP INDEX idx_messages_smart_subject; DROP INDEX idx_messages_smart_size;
                 ALTER TABLE messages DROP COLUMN has_attachments; DROP TABLE mailbox_roles; DROP TABLE filters; DROP INDEX idx_messages_arrival;
                 ALTER TABLE messages DROP COLUMN arrival_pending;
                 ALTER TABLE accounts DROP COLUMN arrivals_primed;
                 DROP TRIGGER contacts_from_message; DROP TABLE contacts;
                 CREATE TABLE seen_contacts (address TEXT PRIMARY KEY, name TEXT,
                     last_seen INTEGER NOT NULL, uses INTEGER NOT NULL DEFAULT 1);
                 PRAGMA user_version = 6;",
            )
            .unwrap();
        drop(s);
        let mut s = Store::open(&dir).unwrap();
        let found = s.contacts_matching(acct, "old", 10).unwrap();
        assert_eq!(addresses(&found), ["old@example.org"]);
        assert_eq!(found[0].uses, 0);
        // And the trigger is back.
        receive(&mut s, inbox, 2, None, "new@example.org", 6);
        assert_eq!(s.contacts_matching(acct, "new", 10).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
