//! Read models for the UI (Phase 4): accounts with their settings, the paged
//! message list, per-message detail, hidden rows (pending, still undoable
//! moves and deletes), local flag edits and deletes, and the per-sender
//! remote-content opt-in.
//!
//! The paged list is designed for 100k-message mailboxes: the count and each
//! window are single indexed statements, and a window never loads more than
//! the requested rows (see `crates/posthutch-ffi/tests/perf_100k.rs`).

use posthutch_core::MessageFlags;
use rusqlite::{params, OptionalExtension};

use crate::{flags_from_bits, flags_to_bits, now, AccountKind, Result, Store, StoreError};

/// Largest window the store hands out in one call.
pub const MAX_WINDOW: i64 = 1_000;

/// One account row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRow {
    pub id: i64,
    pub kind: AccountKind,
    pub email: String,
    pub display_name: Option<String>,
    /// Opaque settings document (JSON written and validated by the FFI
    /// layer). Never contains a secret.
    pub settings: Option<String>,
}

/// Sort order of the message list. Each maps to a fixed SQL `ORDER BY`
/// (never built from caller text); the row id breaks ties so paging is
/// stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListSort {
    #[default]
    DateDescending,
    DateAscending,
    FromAscending,
    FromDescending,
    SubjectAscending,
    SubjectDescending,
    SizeAscending,
    SizeDescending,
}

impl ListSort {
    pub(crate) fn order_by(self) -> &'static str {
        match self {
            ListSort::DateDescending => "date DESC, id DESC",
            ListSort::DateAscending => "date ASC, id ASC",
            ListSort::FromAscending => "COALESCE(from_name, from_addr) COLLATE NOCASE ASC, id ASC",
            ListSort::FromDescending => {
                "COALESCE(from_name, from_addr) COLLATE NOCASE DESC, id DESC"
            }
            ListSort::SubjectAscending => "subject COLLATE NOCASE ASC, id ASC",
            ListSort::SubjectDescending => "subject COLLATE NOCASE DESC, id DESC",
            ListSort::SizeAscending => "size ASC, id ASC",
            ListSort::SizeDescending => "size DESC, id DESC",
        }
    }
}

/// Which rows the list shows (Pine `z` zoom). Each maps to a fixed SQL
/// condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListFilter {
    #[default]
    All,
    Unread,
    Flagged,
    UnreadOrFlagged,
}

impl ListFilter {
    fn clause(self) -> &'static str {
        match self {
            ListFilter::All => "",
            ListFilter::Unread => "AND (flags & 1) = 0",
            ListFilter::Flagged => "AND (flags & 4) != 0",
            ListFilter::UnreadOrFlagged => "AND ((flags & 1) = 0 OR (flags & 4) != 0)",
        }
    }
}

/// A flag condition for selection by criteria.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagCriterion {
    Unread,
    Read,
    Flagged,
    Unflagged,
    Answered,
    Deleted,
}

impl FlagCriterion {
    fn clause(self) -> &'static str {
        match self {
            FlagCriterion::Unread => "AND (flags & 1) = 0",
            FlagCriterion::Read => "AND (flags & 1) != 0",
            FlagCriterion::Flagged => "AND (flags & 4) != 0",
            FlagCriterion::Unflagged => "AND (flags & 4) = 0",
            FlagCriterion::Answered => "AND (flags & 2) != 0",
            FlagCriterion::Deleted => "AND (flags & 16) != 0",
        }
    }
}

/// Pine `;` selection criteria; every given one must match. Text matches
/// are case-insensitive substrings (caller text is escaped, never a
/// pattern).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Criteria<'a> {
    /// Matches the sender's name or address.
    pub from: Option<&'a str>,
    pub subject: Option<&'a str>,
    /// Unix seconds, inclusive.
    pub since: Option<i64>,
    /// Unix seconds, exclusive.
    pub before: Option<i64>,
    pub flag: Option<FlagCriterion>,
}

/// `%text%` with LIKE's wildcards and the escape character escaped.
fn like_pattern(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('%');
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// One row of the message list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageListRow {
    pub id: i64,
    pub uid: Option<u32>,
    pub subject: Option<String>,
    pub from_name: Option<String>,
    pub from_addr: Option<String>,
    pub date: Option<i64>,
    pub size: i64,
    pub flags: MessageFlags,
    /// Whether the full body is stored locally.
    pub has_body: bool,
    /// Flattened To/Cc addresses, as indexed for search.
    pub recipients: Option<String>,
    pub has_attachments: bool,
}

/// Everything the action and body paths need to know about one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageDetail {
    pub id: i64,
    pub mailbox_id: i64,
    pub mailbox_name: String,
    pub mailbox_special_use: Option<String>,
    pub mailbox_uidvalidity: Option<u32>,
    pub account_id: i64,
    pub account_kind: AccountKind,
    pub uid: Option<u32>,
    pub message_id: Option<String>,
    pub from_addr: Option<String>,
    pub flags: MessageFlags,
    pub hidden: bool,
    pub has_body: bool,
    pub size: i64,
}

fn kind_from_str(s: &str) -> rusqlite::Result<AccountKind> {
    match s {
        "imap" => Ok(AccountKind::Imap),
        "pop3" => Ok(AccountKind::Pop3),
        _ => Err(rusqlite::Error::InvalidColumnType(
            1,
            "kind".to_owned(),
            rusqlite::types::Type::Text,
        )),
    }
}

fn account_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AccountRow> {
    let kind: String = r.get(1)?;
    Ok(AccountRow {
        id: r.get(0)?,
        kind: kind_from_str(&kind)?,
        email: r.get(2)?,
        display_name: r.get(3)?,
        settings: r.get(4)?,
    })
}

fn uid_of(v: Option<i64>) -> Option<u32> {
    v.and_then(|x| u32::try_from(x).ok()).filter(|&x| x != 0)
}

impl Store {
    /// All accounts, oldest first.
    pub fn accounts(&self) -> Result<Vec<AccountRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, kind, email, display_name, settings FROM accounts ORDER BY id")?;
        let rows = stmt
            .query_map([], account_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// One account.
    pub fn account(&self, account_id: i64) -> Result<Option<AccountRow>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, kind, email, display_name, settings FROM accounts WHERE id = ?1",
                params![account_id],
                account_row,
            )
            .optional()?)
    }

    /// Replaces an account's identity and settings document.
    pub fn update_account(
        &self,
        account_id: i64,
        email: &str,
        display_name: Option<&str>,
        settings: &str,
    ) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE accounts SET email = ?2, display_name = ?3, settings = ?4 WHERE id = ?1",
            params![account_id, email, display_name, settings],
        )?;
        if n == 1 {
            Ok(())
        } else {
            Err(StoreError::Invalid("account id"))
        }
    }

    /// Removes an account and everything cached for it (mailboxes,
    /// messages, FTS rows, queue, outbox, UIDLs). Blobs are content-addressed
    /// and may be shared; they are left for a later garbage collection.
    /// Returns whether the account existed.
    pub fn remove_account(&mut self, account_id: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM messages_fts WHERE rowid IN
                (SELECT m.id FROM messages m JOIN mailboxes b ON b.id = m.mailbox_id
                 WHERE b.account_id = ?1)",
            params![account_id],
        )?;
        let n = tx.execute("DELETE FROM accounts WHERE id = ?1", params![account_id])?;
        tx.commit()?;
        Ok(n == 1)
    }

    /// Visible messages in a mailbox, sorted, `limit` rows from `offset`.
    /// `limit` is clamped to `1..=MAX_WINDOW`, `offset` to `>= 0`.
    pub fn message_window(
        &self,
        mailbox_id: i64,
        sort: ListSort,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<MessageListRow>> {
        self.filtered_window(mailbox_id, sort, ListFilter::All, offset, limit)
    }

    /// Visible messages matching `filter` (Pine `z` zoom), sorted, `limit`
    /// rows from `offset`.
    pub fn filtered_window(
        &self,
        mailbox_id: i64,
        sort: ListSort,
        filter: ListFilter,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<MessageListRow>> {
        let limit = limit.clamp(1, MAX_WINDOW);
        let offset = offset.max(0);
        // `order_by` and the filter are fixed strings chosen by enums,
        // never caller text.
        let sql = format!(
            "SELECT id, uid, subject, from_name, from_addr, date, size, flags,
                    body_blob IS NOT NULL, (SELECT f.recipients FROM messages_fts f WHERE f.rowid = messages.id), has_attachments
             FROM messages WHERE mailbox_id = ?1 AND hidden = 0 {}
             ORDER BY {} LIMIT ?2 OFFSET ?3",
            filter.clause(),
            sort.order_by()
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt
            .query_map(params![mailbox_id, limit, offset], |r| {
                Ok(MessageListRow {
                    id: r.get(0)?,
                    uid: uid_of(r.get(1)?),
                    subject: r.get(2)?,
                    from_name: r.get(3)?,
                    from_addr: r.get(4)?,
                    date: r.get(5)?,
                    size: r.get(6)?,
                    flags: flags_from_bits(r.get(7)?),
                    has_body: r.get(8)?,
                    recipients: r.get(9)?,
                    has_attachments: r.get(10)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Number of visible messages matching `filter`.
    pub fn filtered_count(&self, mailbox_id: i64, filter: ListFilter) -> Result<i64> {
        let sql = format!(
            "SELECT COUNT(*) FROM messages WHERE mailbox_id = ?1 AND hidden = 0 {}",
            filter.clause()
        );
        Ok(self
            .conn
            .query_row(&sql, params![mailbox_id], |r| r.get(0))?)
    }

    /// The offset (in `sort` order, among rows matching `filter`) of the
    /// first unread message after `after` (or from the top when `None`).
    /// Pine `Tab`.
    pub fn next_unread_offset(
        &self,
        mailbox_id: i64,
        sort: ListSort,
        filter: ListFilter,
        after: Option<i64>,
    ) -> Result<Option<i64>> {
        let sql = format!(
            "SELECT rn FROM (
                SELECT ROW_NUMBER() OVER (ORDER BY {}) - 1 AS rn, flags
                FROM messages WHERE mailbox_id = ?1 AND hidden = 0 {}
             ) WHERE rn > ?2 AND (flags & 1) = 0 ORDER BY rn LIMIT 1",
            sort.order_by(),
            filter.clause()
        );
        Ok(self
            .conn
            .query_row(&sql, params![mailbox_id, after.unwrap_or(-1)], |r| r.get(0))
            .optional()?)
    }

    /// Ids of the visible messages of a mailbox matching every given
    /// criterion (Pine `;`), oldest first. More than `max` matches is an
    /// error, never a silent truncation.
    pub fn select_ids(
        &self,
        mailbox_id: i64,
        criteria: &Criteria<'_>,
        max: usize,
    ) -> Result<Vec<i64>> {
        let mut sql = String::from(
            "SELECT id FROM messages WHERE mailbox_id = ?1 AND hidden = 0
               AND (?2 IS NULL OR from_name LIKE ?2 ESCAPE '\\' OR from_addr LIKE ?2 ESCAPE '\\')
               AND (?3 IS NULL OR subject LIKE ?3 ESCAPE '\\')
               AND (?4 IS NULL OR date >= ?4)
               AND (?5 IS NULL OR date < ?5) ",
        );
        if let Some(f) = criteria.flag {
            sql.push_str(f.clause());
        }
        sql.push_str(" ORDER BY date ASC, id ASC LIMIT ?6");
        let limit = i64::try_from(max).unwrap_or(i64::MAX).saturating_add(1);
        let mut stmt = self.conn.prepare(&sql)?;
        let ids = stmt
            .query_map(
                params![
                    mailbox_id,
                    criteria.from.map(like_pattern),
                    criteria.subject.map(like_pattern),
                    criteria.since,
                    criteria.before,
                    limit
                ],
                |r| r.get(0),
            )?
            .collect::<std::result::Result<Vec<i64>, _>>()?;
        if ids.len() > max {
            return Err(StoreError::Invalid("too many matches"));
        }
        Ok(ids)
    }

    /// Total size (bytes) and number of `\\Deleted`-flagged visible messages
    /// in a mailbox (Classic summary bar).
    pub fn mailbox_size_and_deleted(&self, mailbox_id: i64) -> Result<(i64, i64)> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(size), 0), COALESCE(SUM((flags & 16) != 0), 0)
             FROM messages WHERE mailbox_id = ?1 AND hidden = 0",
            params![mailbox_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// Visible unread messages in a mailbox.
    pub fn unread_count(&self, mailbox_id: i64) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM messages
             WHERE mailbox_id = ?1 AND hidden = 0 AND (flags & 1) = 0",
            params![mailbox_id],
            |r| r.get(0),
        )?)
    }

    /// Detail of one message (hidden or not).
    pub fn message_detail(&self, message_id: i64) -> Result<Option<MessageDetail>> {
        Ok(self
            .conn
            .query_row(
                "SELECT m.id, m.mailbox_id, b.name,
                        COALESCE((SELECT r.special FROM mailbox_roles r WHERE r.mailbox_id = b.id),
                                 CASE WHEN EXISTS (SELECT 1 FROM mailbox_roles r WHERE r.account_id = b.account_id
                                                   AND r.special = b.special_use COLLATE NOCASE)
                                      THEN NULL ELSE b.special_use END),
                        b.uidvalidity,
                        b.account_id, a.kind, m.uid, m.message_id, m.from_addr,
                        m.flags, m.hidden, m.body_blob IS NOT NULL, m.size
                 FROM messages m
                 JOIN mailboxes b ON b.id = m.mailbox_id
                 JOIN accounts a ON a.id = b.account_id
                 WHERE m.id = ?1",
                params![message_id],
                |r| {
                    let kind: String = r.get(6)?;
                    Ok(MessageDetail {
                        id: r.get(0)?,
                        mailbox_id: r.get(1)?,
                        mailbox_name: r.get(2)?,
                        mailbox_special_use: r.get(3)?,
                        mailbox_uidvalidity: uid_of(r.get(4)?),
                        account_id: r.get(5)?,
                        account_kind: kind_from_str(&kind)?,
                        uid: uid_of(r.get(7)?),
                        message_id: r.get(8)?,
                        from_addr: r.get(9)?,
                        flags: flags_from_bits(r.get(10)?),
                        hidden: r.get::<_, i64>(11)? != 0,
                        has_body: r.get(12)?,
                        size: r.get(13)?,
                    })
                },
            )
            .optional()?)
    }

    /// Hides or shows message rows (the optimistic local effect of a move
    /// or delete that is still pending, or its undo). Returns rows changed.
    pub fn set_hidden(&mut self, message_ids: &[i64], hidden: bool) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        {
            let mut stmt = tx.prepare("UPDATE messages SET hidden = ?2 WHERE id = ?1")?;
            for id in message_ids {
                n += stmt.execute(params![id, i64::from(hidden)])?;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// [`Store::set_hidden`] by `(mailbox_id, uid)`.
    pub fn set_hidden_by_uid(
        &mut self,
        mailbox_id: i64,
        uids: &[u32],
        hidden: bool,
    ) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        {
            let mut stmt =
                tx.prepare("UPDATE messages SET hidden = ?3 WHERE mailbox_id = ?1 AND uid = ?2")?;
            for uid in uids {
                n += stmt.execute(params![mailbox_id, i64::from(*uid), i64::from(hidden)])?;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Replaces the flags of one message row (local accounts, and the
    /// optimistic effect of a queued IMAP flag change).
    pub fn set_flags_by_id(&self, message_id: i64, flags: MessageFlags) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE messages SET flags = ?2 WHERE id = ?1",
            params![message_id, flags_to_bits(flags)],
        )?;
        Ok(n == 1)
    }

    /// Permanently removes a locally stored message (POP3/local folders):
    /// the row, its FTS entry and references. Refuses IMAP rows (those are
    /// deleted through the action queue). A POP3 UIDL survives with a NULL
    /// message id, so the message is never downloaded again. Returns
    /// whether a row was removed.
    pub fn delete_local_message(&mut self, message_id: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let is_local: Option<bool> = tx
            .query_row(
                "SELECT uid IS NULL FROM messages WHERE id = ?1",
                params![message_id],
                |r| r.get(0),
            )
            .optional()?;
        match is_local {
            None => return Ok(false),
            Some(false) => return Err(StoreError::Invalid("local delete of a server message")),
            Some(true) => {}
        }
        tx.execute(
            "DELETE FROM messages_fts WHERE rowid = ?1",
            params![message_id],
        )?;
        let n = tx.execute("DELETE FROM messages WHERE id = ?1", params![message_id])?;
        tx.commit()?;
        Ok(n == 1)
    }

    /// Records that remote content is allowed for mail from `address`.
    pub fn allow_remote_content_from(&self, address: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO remote_content_senders (address, added_at) VALUES (?1, ?2)
             ON CONFLICT (address) DO NOTHING",
            params![address, now()],
        )?;
        Ok(())
    }

    /// Withdraws the per-sender remote-content opt-in.
    pub fn revoke_remote_content_from(&self, address: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM remote_content_senders WHERE address = ?1",
            params![address],
        )?;
        Ok(())
    }

    /// Whether remote content is allowed for mail from `address`
    /// (case-insensitive).
    pub fn remote_content_allowed_from(&self, address: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM remote_content_senders WHERE address = ?1",
                params![address],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::assert_is_empty)]
    use super::*;
    use crate::{NewAccount, NewMessage};

    fn store(tag: &str) -> (Store, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("posthutch-store-list-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Store::open(&dir).unwrap(), dir)
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn zoom_next_unread_and_selection_by_criteria() {
        let (mut s, dir) = store("select");
        let acct = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "a@x",
                display_name: None,
            })
            .unwrap();
        let mb = s.upsert_mailbox(acct, "INBOX", None, None, None).unwrap();
        let flags = |seen, flagged| MessageFlags {
            seen,
            flagged,
            ..MessageFlags::default()
        };
        let rows = [
            (
                "Alice",
                "alice@example.com",
                "Budget 100%",
                flags(true, false),
            ),
            ("Bob", "bob@example.org", "Lunch", flags(false, false)),
            ("Carol", "carol@example.net", "Budget_v2", flags(true, true)),
            ("Bob", "bob@example.org", "Re: Lunch", flags(false, true)),
            ("Dave", "dave@example.net", "x", flags(true, false)),
        ];
        let mut ids = Vec::new();
        for (n, (name, addr, subject, f)) in rows.iter().enumerate() {
            ids.push(
                s.insert_message(&NewMessage {
                    mailbox_id: mb,
                    uid: Some(i64::try_from(n).unwrap() + 1),
                    from_name: Some(name),
                    from_addr: Some(addr),
                    subject: Some(subject),
                    date: Some(1_000 + i64::try_from(n).unwrap()),
                    flags: *f,
                    ..NewMessage::default()
                })
                .unwrap(),
            );
        }
        // Zoom.
        assert_eq!(s.filtered_count(mb, ListFilter::Unread).unwrap(), 2);
        assert_eq!(s.filtered_count(mb, ListFilter::Flagged).unwrap(), 2);
        assert_eq!(
            s.filtered_count(mb, ListFilter::UnreadOrFlagged).unwrap(),
            3
        );
        let w = s
            .filtered_window(
                mb,
                ListSort::DateAscending,
                ListFilter::UnreadOrFlagged,
                0,
                10,
            )
            .unwrap();
        assert_eq!(
            w.iter().map(|r| r.id).collect::<Vec<_>>(),
            [ids[1], ids[2], ids[3]]
        );
        // Next unread (Tab), in the current sort and filter.
        let next = |after| {
            s.next_unread_offset(mb, ListSort::DateAscending, ListFilter::All, after)
                .unwrap()
        };
        assert_eq!(next(None), Some(1));
        assert_eq!(next(Some(1)), Some(3));
        assert_eq!(next(Some(3)), None);
        assert_eq!(
            s.next_unread_offset(mb, ListSort::DateDescending, ListFilter::Flagged, None)
                .unwrap(),
            Some(0)
        );
        // Selection: substring, case-insensitive, wildcards are literal.
        let sel = |c: Criteria<'_>| s.select_ids(mb, &c, 100).unwrap();
        let by_from = Criteria {
            from: Some("BOB"),
            ..Criteria::default()
        };
        assert_eq!(sel(by_from), [ids[1], ids[3]]);
        let pct = Criteria {
            subject: Some("100%"),
            ..Criteria::default()
        };
        assert_eq!(sel(pct), [ids[0]]);
        let underscore = Criteria {
            subject: Some("Lunc_"),
            ..Criteria::default()
        };
        assert!(sel(underscore).is_empty(), "_ is not a wildcard");
        let wild = Criteria {
            subject: Some("%"),
            ..Criteria::default()
        };
        assert_eq!(sel(wild), [ids[0]]);
        let combo = Criteria {
            from: Some("bob"),
            flag: Some(FlagCriterion::Flagged),
            since: Some(1_001),
            before: Some(1_004),
            ..Criteria::default()
        };
        assert_eq!(sel(combo), [ids[3]]);
        assert!(
            s.select_ids(mb, &Criteria::default(), 4).is_err(),
            "too many is an error, not a truncation"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_pages_sorts_and_skips_hidden_rows() {
        let (mut s, dir) = store("window");
        let acct = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "a@x",
                display_name: None,
            })
            .unwrap();
        let mb = s.upsert_mailbox(acct, "INBOX", None, None, None).unwrap();
        for uid in 1..=25_i64 {
            s.insert_message(&NewMessage {
                mailbox_id: mb,
                uid: Some(uid),
                subject: Some(if uid % 2 == 0 { "even" } else { "odd" }),
                date: Some(1_000 + uid),
                size: Some(100 - uid),
                ..NewMessage::default()
            })
            .unwrap();
        }
        assert_eq!(s.message_count(mb).unwrap(), 25);
        let first = s
            .message_window(mb, ListSort::DateDescending, 0, 10)
            .unwrap();
        assert_eq!(first.len(), 10);
        assert_eq!(first[0].uid, Some(25));
        let last = s
            .message_window(mb, ListSort::DateDescending, 20, 10)
            .unwrap();
        assert_eq!(last.len(), 5);
        assert_eq!(last[4].uid, Some(1));
        let asc = s.message_window(mb, ListSort::SizeAscending, 0, 1).unwrap();
        assert_eq!(asc[0].uid, Some(25));
        // Out-of-range and hostile paging values are clamped, not errors.
        assert!(s
            .message_window(mb, ListSort::DateAscending, 10_000, 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            s.message_window(mb, ListSort::DateAscending, -5, i64::MAX)
                .unwrap()
                .len(),
            25
        );

        // Hidden rows disappear from count and window, and come back.
        let id25 = first[0].id;
        assert_eq!(s.set_hidden(&[id25], true).unwrap(), 1);
        assert_eq!(s.message_count(mb).unwrap(), 24);
        assert_eq!(
            s.message_window(mb, ListSort::DateDescending, 0, 1)
                .unwrap()[0]
                .uid,
            Some(24)
        );
        assert!(s.message_detail(id25).unwrap().unwrap().hidden);
        s.set_hidden_by_uid(mb, &[25], false).unwrap();
        assert_eq!(s.message_count(mb).unwrap(), 25);
        assert_eq!(s.unread_count(mb).unwrap(), 25);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn accounts_settings_remove_and_remote_senders() {
        let (mut s, dir) = store("accounts");
        let a = s
            .add_account(&NewAccount {
                kind: AccountKind::Pop3,
                email: "p@x",
                display_name: Some("P"),
            })
            .unwrap();
        s.update_account(a, "q@x", None, "{\"v\":1}").unwrap();
        let row = s.account(a).unwrap().unwrap();
        assert_eq!(row.kind, AccountKind::Pop3);
        assert_eq!(row.email, "q@x");
        assert_eq!(row.settings.as_deref(), Some("{\"v\":1}"));
        assert!(s.update_account(999, "x@x", None, "{}").is_err());

        let inbox = s.ensure_local_folders(a).unwrap()[0];
        let id = s
            .insert_message(&NewMessage {
                mailbox_id: inbox,
                subject: Some("findme"),
                ..NewMessage::default()
            })
            .unwrap();
        assert_eq!(s.search("findme").unwrap(), vec![id]);
        assert!(s.remove_account(a).unwrap());
        assert!(s.accounts().unwrap().is_empty());
        assert!(s.search("findme").unwrap().is_empty());
        assert!(!s.remove_account(a).unwrap());

        assert!(!s.remote_content_allowed_from("News@Example.com").unwrap());
        s.allow_remote_content_from("news@example.com").unwrap();
        s.allow_remote_content_from("news@example.com").unwrap();
        assert!(s.remote_content_allowed_from("News@Example.com").unwrap());
        s.revoke_remote_content_from("NEWS@example.com").unwrap();
        assert!(!s.remote_content_allowed_from("news@example.com").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_delete_refuses_server_rows_and_keeps_the_uidl() {
        let (mut s, dir) = store("localdel");
        let a = s
            .add_account(&NewAccount {
                kind: AccountKind::Pop3,
                email: "p@x",
                display_name: None,
            })
            .unwrap();
        let inbox = s.ensure_local_folders(a).unwrap()[0];
        let (id, _) = s
            .insert_pop3_message(
                a,
                "U1",
                &NewMessage {
                    mailbox_id: inbox,
                    subject: Some("gone"),
                    ..NewMessage::default()
                },
                1,
            )
            .unwrap();
        let id = id.unwrap();
        assert!(s
            .set_flags_by_id(
                id,
                MessageFlags {
                    seen: true,
                    ..MessageFlags::default()
                }
            )
            .unwrap());
        assert!(s.message_detail(id).unwrap().unwrap().flags.seen);
        assert!(s.delete_local_message(id).unwrap());
        assert!(!s.delete_local_message(id).unwrap());
        assert!(s.search("gone").unwrap().is_empty());
        assert_eq!(s.pop3_uidls(a).unwrap()["U1"].message_id, None);

        let server_row = s
            .insert_message(&NewMessage {
                mailbox_id: inbox,
                uid: Some(3),
                ..NewMessage::default()
            })
            .unwrap();
        assert!(s.delete_local_message(server_row).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
