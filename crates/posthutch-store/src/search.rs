//! Search and threading reads (Phase 6; ADR-0055, ADR-0056).
//!
//! Search takes a parsed [`SearchQuery`]: its text becomes the FTS5
//! expression built by `posthutch-core` (quoted phrases only), and dates and
//! flags are bound parameters. Nothing of the caller's text is spliced into
//! SQL.

use posthutch_core::search::SearchQuery;
use posthutch_core::threading::ThreadInput;
use rusqlite::params;

use crate::list::{MessageListRow, MAX_WINDOW};
use crate::{flags_from_bits, Result, Store};

/// Where to search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    Mailbox(i64),
    Account(i64),
    Everywhere,
}

/// A search result: the list row plus where it lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub row: MessageListRow,
    pub mailbox_id: i64,
    pub account_id: i64,
}

const SEARCH_WHERE: &str = "
    FROM messages m JOIN mailboxes mb ON mb.id = m.mailbox_id
    WHERE m.hidden = 0
      AND (?1 IS NULL OR m.mailbox_id = ?1)
      AND (?2 IS NULL OR mb.account_id = ?2)
      AND (?3 IS NULL OR m.id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?3))
      AND (?4 IS NULL OR m.date < ?4)
      AND (?5 IS NULL OR m.date >= ?5)
      AND (?6 IS NULL OR ((m.flags & 1) != 0) = ?6)
      AND (?7 IS NULL OR ((m.flags & 4) != 0) = ?7)";

fn scope_params(scope: SearchScope) -> (Option<i64>, Option<i64>) {
    match scope {
        SearchScope::Mailbox(id) => (Some(id), None),
        SearchScope::Account(id) => (None, Some(id)),
        SearchScope::Everywhere => (None, None),
    }
}

impl Store {
    /// Number of visible messages in `scope` matching `query`. An empty
    /// query matches nothing (the UI shows the plain list instead).
    pub fn search_count(&self, scope: SearchScope, query: &SearchQuery) -> Result<i64> {
        if query.is_empty() {
            return Ok(0);
        }
        let (mailbox, account) = scope_params(scope);
        let sql = format!("SELECT COUNT(*) {SEARCH_WHERE}");
        Ok(self.conn.prepare_cached(&sql)?.query_row(
            params![
                mailbox,
                account,
                query.fts_expression(),
                query.before,
                query.since,
                query.seen,
                query.flagged
            ],
            |r| r.get(0),
        )?)
    }

    /// `limit` (1..=`MAX_WINDOW`) results from `offset`, newest first.
    pub fn search_window(
        &self,
        scope: SearchScope,
        query: &SearchQuery,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<SearchHit>> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let (mailbox, account) = scope_params(scope);
        let sql = format!(
            "SELECT m.id, m.uid, m.subject, m.from_name, m.from_addr, m.date, m.size,
                    m.flags, m.body_blob IS NOT NULL, m.mailbox_id, mb.account_id,
                    (SELECT f.recipients FROM messages_fts f WHERE f.rowid = m.id), m.has_attachments
             {SEARCH_WHERE}
             ORDER BY m.date DESC, m.id DESC LIMIT ?8 OFFSET ?9"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt
            .query_map(
                params![
                    mailbox,
                    account,
                    query.fts_expression(),
                    query.before,
                    query.since,
                    query.seen,
                    query.flagged,
                    limit.clamp(1, MAX_WINDOW),
                    offset.max(0)
                ],
                |r| {
                    Ok(SearchHit {
                        row: MessageListRow {
                            id: r.get(0)?,
                            uid: r
                                .get::<_, Option<i64>>(1)?
                                .and_then(|x| u32::try_from(x).ok())
                                .filter(|&x| x != 0),
                            subject: r.get(2)?,
                            from_name: r.get(3)?,
                            from_addr: r.get(4)?,
                            date: r.get(5)?,
                            size: r.get(6)?,
                            flags: flags_from_bits(r.get(7)?),
                            has_body: r.get(8)?,
                            recipients: r.get(11)?,
                            has_attachments: r.get(12)?,
                        },
                        mailbox_id: r.get(9)?,
                        account_id: r.get(10)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// What threading needs for every visible message of a mailbox:
    /// Message-ID, In-Reply-To, References (in header order), and date.
    pub fn thread_inputs(&self, mailbox_id: i64) -> Result<Vec<ThreadInput>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT m.id, m.message_id, m.in_reply_to, m.date, r.ref_id
             FROM messages m LEFT JOIN message_refs r ON r.message_id = m.id
             WHERE m.mailbox_id = ?1 AND m.hidden = 0
             ORDER BY m.id, r.position",
        )?;
        let mut out: Vec<ThreadInput> = Vec::new();
        let mut rows = stmt.query(params![mailbox_id])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let reference: Option<String> = r.get(4)?;
            match out.last_mut() {
                Some(last) if last.id == id => {
                    if let Some(reference) = reference {
                        last.references.push(reference);
                    }
                }
                _ => out.push(ThreadInput {
                    id,
                    message_id: r.get(1)?,
                    in_reply_to: r.get(2)?,
                    references: reference.into_iter().collect(),
                    date: r.get(3)?,
                }),
            }
        }
        Ok(out)
    }

    /// List rows for `ids` (at most `MAX_WINDOW`), in the given order;
    /// missing or hidden ids are skipped.
    pub fn rows_by_ids(&self, ids: &[i64]) -> Result<Vec<MessageListRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, uid, subject, from_name, from_addr, date, size, flags,
                    body_blob IS NOT NULL, (SELECT f.recipients FROM messages_fts f WHERE f.rowid = messages.id), has_attachments
             FROM messages WHERE id = ?1 AND hidden = 0",
        )?;
        let take = usize::try_from(MAX_WINDOW).unwrap_or(usize::MAX);
        let mut out = Vec::with_capacity(ids.len().min(take));
        for &id in ids.iter().take(take) {
            let mut rows = stmt.query(params![id])?;
            if let Some(r) = rows.next()? {
                out.push(MessageListRow {
                    id: r.get(0)?,
                    uid: r
                        .get::<_, Option<i64>>(1)?
                        .and_then(|x| u32::try_from(x).ok())
                        .filter(|&x| x != 0),
                    subject: r.get(2)?,
                    from_name: r.get(3)?,
                    from_addr: r.get(4)?,
                    date: r.get(5)?,
                    size: r.get(6)?,
                    flags: flags_from_bits(r.get(7)?),
                    has_body: r.get(8)?,
                    recipients: r.get(9)?,
                    has_attachments: r.get(10)?,
                });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::too_many_lines,
        clippy::cast_possible_wrap,
        clippy::assert_is_empty
    )]
    use super::*;
    use posthutch_core::search::parse;
    use posthutch_core::MessageFlags;

    use crate::{AccountKind, NewAccount, NewMessage};

    #[allow(clippy::too_many_arguments)]
    fn put(
        s: &mut Store,
        mailbox: i64,
        uid: i64,
        name: &str,
        addr: &str,
        subject: &str,
        date: i64,
        flags: MessageFlags,
        refs: &[&str],
    ) -> i64 {
        let mid = format!("m{uid}@x");
        s.insert_message(&NewMessage {
            mailbox_id: mailbox,
            uid: Some(uid),
            message_id: Some(&mid),
            from_name: Some(name),
            from_addr: Some(addr),
            subject: Some(subject),
            date: Some(date),
            flags,
            references: refs.iter().map(|r| (*r).to_owned()).collect(),
            recipients_fts: Some("team@example.org"),
            ..NewMessage::default()
        })
        .unwrap()
    }

    #[test]
    fn operators_scope_and_hostile_text() {
        let dir = std::env::temp_dir().join(format!("posthutch-search-{}", std::process::id()));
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
                kind: AccountKind::Pop3,
                email: "me2@x",
                display_name: None,
            })
            .unwrap();
        let inbox = s.add_mailbox(a, "INBOX", Some("\\Inbox")).unwrap();
        let other = s.add_mailbox(b, "INBOX", Some("\\Inbox")).unwrap();
        let seen = MessageFlags {
            seen: true,
            ..MessageFlags::default()
        };
        let flagged = MessageFlags {
            flagged: true,
            ..MessageFlags::default()
        };
        let m1 = put(
            &mut s,
            inbox,
            1,
            "Ann Smith",
            "as@example.org",
            "Q3 budget plan",
            1_000,
            seen,
            &[],
        );
        let m2 = put(
            &mut s,
            inbox,
            2,
            "Bob",
            "bob@example.org",
            "Re: Q3 budget plan",
            2_000,
            flagged,
            &["m1@x"],
        );
        let m3 = put(
            &mut s,
            other,
            1,
            "Ann Smith",
            "as@example.org",
            "Lunch",
            3_000,
            seen,
            &[],
        );

        let ids = |scope, q: &str| -> Vec<i64> {
            let q = parse(q).unwrap();
            let hits = s.search_window(scope, &q, 0, 100).unwrap();
            assert_eq!(s.search_count(scope, &q).unwrap(), hits.len() as i64);
            hits.iter().map(|h| h.row.id).collect()
        };
        // from: matches the display name (v8 reindex), newest first.
        assert_eq!(ids(SearchScope::Everywhere, "from:ann"), [m3, m1]);
        assert_eq!(ids(SearchScope::Account(a), "from:ann"), [m1]);
        assert_eq!(ids(SearchScope::Mailbox(inbox), "budget"), [m2, m1]);
        assert_eq!(
            ids(SearchScope::Everywhere, "subject:budget is:flagged"),
            [m2]
        );
        assert_eq!(ids(SearchScope::Everywhere, "is:unread"), [m2]);
        assert_eq!(
            ids(SearchScope::Everywhere, "to:team before:1970-01-01"),
            Vec::<i64>::new()
        );
        assert_eq!(
            ids(SearchScope::Everywhere, "bud"),
            [m2, m1],
            "prefix match"
        );
        // FTS syntax in user text is inert (no error, no column escape).
        for hostile in [
            r#"" OR subject:*"#,
            "NEAR(a b)",
            "body:x",
            r#"a"b"#,
            "^q3",
            "*",
        ] {
            let q = parse(hostile).unwrap();
            s.search_window(SearchScope::Everywhere, &q, 0, 10).unwrap();
        }
        // Empty query: nothing (the plain list is shown instead).
        assert!(ids(SearchScope::Everywhere, "").is_empty());

        // Threading inputs carry references in order.
        let inputs = s.thread_inputs(inbox).unwrap();
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs[1].references, ["m1@x"]);
        let rows = s.rows_by_ids(&[m2, 999, m1]).unwrap();
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [m2, m1]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
