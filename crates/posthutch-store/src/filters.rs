//! Basic filters and new-mail arrivals (Phase 6; ADR-0057, ADR-0058).
//!
//! Rows inserted after schema v8 carry `arrival_pending = 1`. The arrival
//! pass reads the pending, unread, visible INBOX rows of an account, lets
//! the caller apply filters and announce new mail, then settles every
//! pending row of the account up to the highest id it read. An account's
//! first pass (`arrivals_primed = 0`) settles everything without reporting
//! it, so adding an account never floods filters or notifications.
//!
//! This module only stores rules and reads candidates; deciding what is safe
//! to do with them is the caller's job (the FFI re-plans every move).

use rusqlite::{params, OptionalExtension};

use crate::{Result, Store, StoreError};

/// Most rules per account.
pub const MAX_FILTERS: usize = 100;

/// The header a rule looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterField {
    /// Sender name and address.
    From,
    /// To and Cc addresses.
    To,
    Subject,
}

/// What a matching rule does. There is deliberately no delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterAction {
    Move { mailbox_id: i64 },
    Flag,
    MarkRead,
}

/// A stored rule. `action` is `None` when its move target was deleted
/// (the rule then does nothing until edited).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterRow {
    pub id: i64,
    pub enabled: bool,
    pub field: FilterField,
    pub pattern: String,
    pub action: Option<FilterAction>,
}

/// A new message waiting for the arrival pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrivalRow {
    pub id: i64,
    pub mailbox_id: i64,
    pub from_name: Option<String>,
    pub from_addr: Option<String>,
    pub subject: Option<String>,
    /// Flattened To/Cc addresses.
    pub recipients: Option<String>,
    pub date: Option<i64>,
}

fn field_text(f: FilterField) -> &'static str {
    match f {
        FilterField::From => "from",
        FilterField::To => "to",
        FilterField::Subject => "subject",
    }
}

fn field_of(s: &str) -> Option<FilterField> {
    match s {
        "from" => Some(FilterField::From),
        "to" => Some(FilterField::To),
        "subject" => Some(FilterField::Subject),
        _ => None,
    }
}

const INBOX_OF_ACCOUNT: &str = "SELECT id FROM mailboxes
     WHERE account_id = ?1 AND (special_use = '\\Inbox' OR upper(name) = 'INBOX')";

impl Store {
    /// The account's rules in evaluation order.
    pub fn filters(&self, account_id: i64) -> Result<Vec<FilterRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, enabled, field, pattern, action, target_mailbox_id
             FROM filters WHERE account_id = ?1 ORDER BY position, id",
        )?;
        let rows = stmt
            .query_map(params![account_id], |r| {
                let field: String = r.get(2)?;
                let action: String = r.get(4)?;
                let target: Option<i64> = r.get(5)?;
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, bool>(1)?,
                    field,
                    r.get::<_, String>(3)?,
                    action,
                    target,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(id, enabled, field, pattern, action, target)| {
                let field = field_of(&field).ok_or(StoreError::Invalid("stored filter field"))?;
                let action = match (action.as_str(), target) {
                    ("move", Some(mailbox_id)) => Some(FilterAction::Move { mailbox_id }),
                    ("move", None) => None,
                    ("flag", _) => Some(FilterAction::Flag),
                    ("mark_read", _) => Some(FilterAction::MarkRead),
                    _ => return Err(StoreError::Invalid("stored filter action")),
                };
                Ok(FilterRow {
                    id,
                    enabled,
                    field,
                    pattern,
                    action,
                })
            })
            .collect()
    }

    /// Replaces the account's rules (in order). A move target must be a
    /// mailbox of the same account. At most [`MAX_FILTERS`].
    pub fn set_filters(
        &mut self,
        account_id: i64,
        rules: &[(bool, FilterField, &str, FilterAction)],
    ) -> Result<()> {
        if rules.len() > MAX_FILTERS {
            return Err(StoreError::Invalid("too many filters"));
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM filters WHERE account_id = ?1",
            params![account_id],
        )?;
        for (position, (enabled, field, pattern, action)) in rules.iter().enumerate() {
            let (action_text, target) = match action {
                FilterAction::Move { mailbox_id } => {
                    let owner: Option<i64> = tx
                        .query_row(
                            "SELECT account_id FROM mailboxes WHERE id = ?1",
                            params![mailbox_id],
                            |r| r.get(0),
                        )
                        .optional()?;
                    if owner != Some(account_id) {
                        return Err(StoreError::Invalid("filter target mailbox"));
                    }
                    ("move", Some(*mailbox_id))
                }
                FilterAction::Flag => ("flag", None),
                FilterAction::MarkRead => ("mark_read", None),
            };
            tx.execute(
                "INSERT INTO filters (account_id, position, enabled, field, pattern, action, target_mailbox_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    account_id,
                    i64::try_from(position).unwrap_or(i64::MAX),
                    enabled,
                    field_text(*field),
                    pattern,
                    action_text,
                    target
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether the account has had its first arrival pass.
    pub fn arrivals_primed(&self, account_id: i64) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT arrivals_primed FROM accounts WHERE id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// Pending, unread, visible INBOX messages of the account, oldest first,
    /// at most `limit`, plus the highest pending id of the account (to pass
    /// to [`Store::settle_arrivals`]).
    pub fn arrivals(
        &self,
        account_id: i64,
        limit: usize,
    ) -> Result<(Vec<ArrivalRow>, Option<i64>)> {
        let high: Option<i64> = self.conn.query_row(
            "SELECT MAX(m.id) FROM messages m JOIN mailboxes mb ON mb.id = m.mailbox_id
             WHERE mb.account_id = ?1 AND m.arrival_pending = 1",
            params![account_id],
            |r| r.get(0),
        )?;
        let sql = format!(
            "SELECT m.id, m.mailbox_id, m.from_name, m.from_addr, m.subject, f.recipients, m.date
             FROM messages m LEFT JOIN messages_fts f ON f.rowid = m.id
             WHERE m.mailbox_id IN ({INBOX_OF_ACCOUNT})
               AND m.arrival_pending = 1 AND m.hidden = 0 AND (m.flags & 1) = 0
               AND m.id <= ?2
             ORDER BY m.id LIMIT ?3"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt
            .query_map(
                params![
                    account_id,
                    high.unwrap_or(0),
                    i64::try_from(limit).unwrap_or(i64::MAX)
                ],
                |r| {
                    Ok(ArrivalRow {
                        id: r.get(0)?,
                        mailbox_id: r.get(1)?,
                        from_name: r.get(2)?,
                        from_addr: r.get(3)?,
                        subject: r.get(4)?,
                        recipients: r.get(5)?,
                        date: r.get(6)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((rows, high))
    }

    /// Settles every pending row of the account up to `up_to` (rows that
    /// arrive later stay pending for the next pass) and marks the account
    /// primed.
    pub fn settle_arrivals(&self, account_id: i64, up_to: Option<i64>) -> Result<()> {
        if let Some(up_to) = up_to {
            self.conn.execute(
                "UPDATE messages SET arrival_pending = 0
                 WHERE arrival_pending = 1 AND id <= ?2
                   AND mailbox_id IN (SELECT id FROM mailboxes WHERE account_id = ?1)",
                params![account_id, up_to],
            )?;
        }
        self.conn.execute(
            "UPDATE accounts SET arrivals_primed = 1 WHERE id = ?1",
            params![account_id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::assert_is_empty)]
    use super::*;
    use posthutch_core::MessageFlags;

    use crate::{AccountKind, NewAccount, NewMessage};

    fn put(s: &mut Store, mailbox: i64, uid: i64, seen: bool) -> i64 {
        s.insert_message(&NewMessage {
            mailbox_id: mailbox,
            uid: Some(uid),
            from_addr: Some("a@example.org"),
            subject: Some("hello"),
            recipients_fts: Some("me@example.com"),
            flags: MessageFlags {
                seen,
                ..MessageFlags::default()
            },
            ..NewMessage::default()
        })
        .unwrap()
    }

    #[test]
    fn first_pass_is_silent_then_only_new_unread_inbox_mail_arrives() {
        let dir = std::env::temp_dir().join(format!("posthutch-arrivals-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Store::open(&dir).unwrap();
        let a = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me@example.com",
                display_name: None,
            })
            .unwrap();
        let inbox = s.add_mailbox(a, "INBOX", Some("\\Inbox")).unwrap();
        let archive = s.add_mailbox(a, "Archive", Some("\\Archive")).unwrap();
        put(&mut s, inbox, 1, false);
        assert!(!s.arrivals_primed(a).unwrap());
        let (rows, high) = s.arrivals(a, 100).unwrap();
        assert_eq!(rows.len(), 1);
        s.settle_arrivals(a, high).unwrap();
        assert!(s.arrivals_primed(a).unwrap());

        let new = put(&mut s, inbox, 2, false);
        put(&mut s, inbox, 3, true); // already read elsewhere
        put(&mut s, archive, 1, false); // not the INBOX
        let (rows, high) = s.arrivals(a, 100).unwrap();
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [new]);
        assert_eq!(rows[0].recipients.as_deref(), Some("me@example.com"));
        // A row inserted after the read stays pending for the next pass.
        let later = put(&mut s, inbox, 4, false);
        s.settle_arrivals(a, high).unwrap();
        let (rows, high) = s.arrivals(a, 100).unwrap();
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [later]);
        s.settle_arrivals(a, high).unwrap();
        assert!(s.arrivals(a, 100).unwrap().0.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rules_round_trip_and_targets_stay_in_the_account() {
        let dir = std::env::temp_dir().join(format!("posthutch-filters-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Store::open(&dir).unwrap();
        let a = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me@x",
                display_name: None,
            })
            .unwrap();
        let b = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me2@x",
                display_name: None,
            })
            .unwrap();
        let lists = s.add_mailbox(a, "Lists", None).unwrap();
        let foreign = s.add_mailbox(b, "Elsewhere", None).unwrap();
        s.set_filters(
            a,
            &[
                (
                    true,
                    FilterField::To,
                    "list@example.org",
                    FilterAction::Move { mailbox_id: lists },
                ),
                (false, FilterField::Subject, "urgent", FilterAction::Flag),
            ],
        )
        .unwrap();
        let rules = s.filters(a).unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(
            rules[0].action,
            Some(FilterAction::Move { mailbox_id: lists })
        );
        assert!(!rules[1].enabled);
        assert!(s
            .set_filters(
                a,
                &[(
                    true,
                    FilterField::From,
                    "x",
                    FilterAction::Move {
                        mailbox_id: foreign
                    }
                )]
            )
            .is_err());
        assert_eq!(
            s.filters(a).unwrap().len(),
            2,
            "a refused save changes nothing"
        );
        // A deleted target leaves the rule inert, not pointing elsewhere.
        s.remove_mailbox(lists).unwrap();
        assert_eq!(s.filters(a).unwrap()[0].action, None);
        let too_many: Vec<_> = (0..=MAX_FILTERS)
            .map(|_| (true, FilterField::From, "x", FilterAction::Flag))
            .collect();
        assert!(s.set_filters(a, &too_many).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod disk_full_tests {
    #![allow(clippy::unwrap_used)]
    use crate::{AccountKind, NewAccount, NewMessage, Store};

    /// Phase 8 #12: a full disk (simulated with `max_page_count`, which
    /// yields the same `SQLITE_FULL`) is an error, never a panic; the
    /// failed insert leaves nothing half-written; the database stays intact
    /// and works again once space is back.
    #[test]
    fn a_full_database_fails_cleanly_and_recovers() {
        let dir = std::env::temp_dir().join(format!("posthutch-diskfull-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Store::open(&dir).unwrap();
        let a = s
            .add_account(&NewAccount {
                kind: AccountKind::Pop3,
                email: "me@x",
                display_name: None,
            })
            .unwrap();
        let inbox = s.add_mailbox(a, "INBOX", None).unwrap();
        let pages: i64 = s
            .conn
            .query_row("PRAGMA page_count", [], |r| r.get(0))
            .unwrap();
        s.conn
            .execute_batch(&format!("PRAGMA max_page_count = {}", pages + 8))
            .unwrap();
        let subject = "x".repeat(2_000);
        let mut stored = 0;
        let err = loop {
            match s.insert_message(&NewMessage {
                mailbox_id: inbox,
                subject: Some(&subject),
                from_addr: Some("a@example.org"),
                ..NewMessage::default()
            }) {
                Ok(_) => stored += 1,
                Err(e) => break e,
            }
            assert!(stored < 10_000, "never filled up");
        };
        assert!(err.to_string().contains("full"), "{err}");
        // The failed insert left no partial row behind.
        let rows: i64 = s
            .conn
            .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, stored);
        assert!(s.integrity_ok().unwrap());
        // Space is back: inserts work again.
        s.conn
            .execute_batch("PRAGMA max_page_count = 1073741823")
            .unwrap();
        s.insert_message(&NewMessage {
            mailbox_id: inbox,
            subject: Some("after"),
            ..NewMessage::default()
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
