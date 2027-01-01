//! Smart mailboxes (0.5): cross-account virtual mailboxes built from fixed
//! queries over the real ones (ADR-0080).
//!
//! - **All Inboxes**: every account's `INBOX`.
//! - **Flagged** / **Unread**: flagged / unread mail in every mailbox except
//!   the effective Trash and Junk (deleted and spam mail is not "to do") and
//!   the server's virtual `\All` / `\Flagged` folders (Gmail's All Mail
//!   repeats every Inbox message, so including it would list mail twice).
//!
//! Rows are ordinary messages: each hit carries its real mailbox and account
//! so every existing action works on it unchanged. The member mailboxes are
//! chosen in Rust from the effective roles (ADR-0072) and bound as one JSON
//! array of row ids; no caller text reaches the SQL. Ordering and flag
//! conditions are fixed strings chosen by enums.
//!
//! Performance (100k+ messages, `perf_100k`): schema v11 adds partial indexes
//! in date order for visible, visible-unread, and visible-flagged rows, and
//! covering ones in sender, subject, and size order for visible rows, each
//! carrying `mailbox_id`, so every window walks one index in order and reads
//! only the rows it returns.

use rusqlite::params;

use crate::list::{ListSort, MessageListRow, MAX_WINDOW};
use crate::search::SearchHit;
use crate::{flags_from_bits, Result, Store};

/// A cross-account virtual mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SmartMailbox {
    AllInboxes,
    Flagged,
    Unread,
}

impl SmartMailbox {
    /// Every smart mailbox, in sidebar order.
    pub const ALL: [SmartMailbox; 3] = [
        SmartMailbox::AllInboxes,
        SmartMailbox::Flagged,
        SmartMailbox::Unread,
    ];

    /// The row condition (must match the v11 partial index predicates
    /// term for term so the planner can use them).
    fn clause(self) -> &'static str {
        match self {
            SmartMailbox::AllInboxes => "",
            SmartMailbox::Flagged => "AND (flags & 4) != 0",
            SmartMailbox::Unread => "AND (flags & 1) = 0",
        }
    }

    /// Whether a mailbox (by wire name and effective SPECIAL-USE) belongs.
    #[must_use]
    pub fn includes(self, name: &str, special_use: Option<&str>) -> bool {
        let inbox = name.eq_ignore_ascii_case("INBOX");
        match self {
            SmartMailbox::AllInboxes => inbox,
            SmartMailbox::Flagged | SmartMailbox::Unread => {
                inbox
                    || !special_use.is_some_and(|s| {
                        ["\\trash", "\\junk", "\\all", "\\flagged"]
                            .iter()
                            .any(|r| s.eq_ignore_ascii_case(r))
                    })
            }
        }
    }
}

/// The membership column for a window: the unary `+` keeps the planner off
/// the per-mailbox indexes (which would collect every member row and sort
/// them), so it walks the v11 index already in `sort` order and stops after
/// `offset + limit` matches.
const MEMBER_COLUMN: &str = "+mailbox_id";

impl Store {
    /// The real mailboxes a smart mailbox draws from, ascending ids.
    pub fn smart_member_ids(&self, which: SmartMailbox) -> Result<Vec<i64>> {
        let mut ids = Vec::new();
        for account in self.accounts()? {
            for m in self.mailboxes(account.id)? {
                if which.includes(&m.name, m.special_use.as_deref()) {
                    ids.push(m.id);
                }
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    fn members_json(&self, which: SmartMailbox) -> Result<String> {
        let ids = self.smart_member_ids(which)?;
        let parts: Vec<String> = ids.iter().map(i64::to_string).collect();
        Ok(format!("[{}]", parts.join(",")))
    }

    /// Visible messages in a smart mailbox.
    pub fn smart_count(&self, which: SmartMailbox) -> Result<i64> {
        self.smart_count_where(which, "")
    }

    /// Visible unread messages in a smart mailbox.
    pub fn smart_unread_count(&self, which: SmartMailbox) -> Result<i64> {
        match which {
            SmartMailbox::Unread => self.smart_count(which),
            _ => self.smart_count_where(which, "AND (flags & 1) = 0"),
        }
    }

    fn smart_count_where(&self, which: SmartMailbox, extra: &'static str) -> Result<i64> {
        let members = self.members_json(which)?;
        // Both fragments are fixed strings chosen by enums / this module.
        let sql = format!(
            "SELECT COUNT(*) FROM messages
             WHERE hidden = 0 {} {extra}
               AND mailbox_id IN (SELECT value FROM json_each(?1))",
            which.clause()
        );
        Ok(self
            .conn
            .prepare_cached(&sql)?
            .query_row(params![members], |r| r.get(0))?)
    }

    /// `limit` rows (clamped to `1..=MAX_WINDOW`) of a smart mailbox from
    /// `offset`, in `sort` order, each with its real mailbox and account.
    pub fn smart_window(
        &self,
        which: SmartMailbox,
        sort: ListSort,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<SearchHit>> {
        let members = self.members_json(which)?;
        let sql = format!(
            "SELECT id, uid, subject, from_name, from_addr, date, size, flags,
                    body_blob IS NOT NULL, mailbox_id,
                    (SELECT b.account_id FROM mailboxes b WHERE b.id = messages.mailbox_id),
                    (SELECT f.recipients FROM messages_fts f WHERE f.rowid = messages.id),
                    has_attachments
             FROM messages
             WHERE hidden = 0 {}
               AND {} IN (SELECT value FROM json_each(?1))
             ORDER BY {} LIMIT ?2 OFFSET ?3",
            which.clause(),
            MEMBER_COLUMN,
            sort.order_by()
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt
            .query_map(
                params![members, limit.clamp(1, MAX_WINDOW), offset.max(0)],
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

    /// The query plan of a smart window (tests: every sort must walk an
    /// index in order, never sort every row).
    #[doc(hidden)]
    pub fn smart_window_plan(&self, which: SmartMailbox, sort: ListSort) -> Result<String> {
        let sql = format!(
            "EXPLAIN QUERY PLAN SELECT id FROM messages
             WHERE hidden = 0 {}
               AND {} IN (SELECT value FROM json_each(?1))
             ORDER BY {} LIMIT 50 OFFSET 0",
            which.clause(),
            MEMBER_COLUMN,
            sort.order_by()
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let lines = stmt
            .query_map(params![self.members_json(which)?], |r| {
                r.get::<_, String>(3)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use posthutch_core::MessageFlags;

    use super::*;
    use crate::{AccountKind, NewAccount, NewMessage};

    fn store(tag: &str) -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "posthutch-store-smart-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        (Store::open(&dir).unwrap(), dir)
    }

    fn msg(s: &mut Store, mailbox_id: i64, n: i64, seen: bool, flagged: bool) -> i64 {
        let subject = format!("m{n}");
        s.insert_message(&NewMessage {
            mailbox_id,
            uid: Some(n),
            subject: Some(&subject),
            date: Some(1_700_000_000 + n),
            flags: MessageFlags {
                seen,
                flagged,
                ..MessageFlags::default()
            },
            ..NewMessage::default()
        })
        .unwrap()
    }

    fn ids_of(s: &Store, w: SmartMailbox) -> Vec<i64> {
        s.smart_window(w, ListSort::DateDescending, 0, 100)
            .unwrap()
            .iter()
            .map(|h| h.row.id)
            .collect()
    }

    #[test]
    fn membership_counts_windows_and_identity() {
        let (mut s, dir) = store("basic");
        let a = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "a@example.com",
                display_name: None,
            })
            .unwrap();
        let b = s
            .add_account(&NewAccount {
                kind: AccountKind::Pop3,
                email: "b@example.com",
                display_name: None,
            })
            .unwrap();
        let a_inbox = s.upsert_mailbox(a, "INBOX", None, Some("/"), None).unwrap();
        let a_work = s.upsert_mailbox(a, "Work", None, Some("/"), None).unwrap();
        let a_trash = s
            .upsert_mailbox(a, "Trash", None, Some("/"), Some("\\Trash"))
            .unwrap();
        let a_all = s
            .upsert_mailbox(a, "All Mail", None, Some("/"), Some("\\All"))
            .unwrap();
        let a_junk = s
            .upsert_mailbox(a, "Spam", None, Some("/"), Some("\\Junk"))
            .unwrap();
        let b_ids = s.ensure_local_folders(b).unwrap();
        let b_inbox = b_ids[0];

        // a: INBOX 1 (unread), 2 (read, flagged); Work 3 (unread, flagged);
        // Trash 4 (unread, flagged); All Mail 5 (copy of 1, unread);
        // Spam 6 (unread). b: INBOX 7 (unread), 8 (read).
        let m1 = msg(&mut s, a_inbox, 1, false, false);
        let m2 = msg(&mut s, a_inbox, 2, true, true);
        let m3 = msg(&mut s, a_work, 3, false, true);
        let m4 = msg(&mut s, a_trash, 4, false, true);
        msg(&mut s, a_all, 5, false, false);
        msg(&mut s, a_junk, 6, false, false);
        let m7 = msg(&mut s, b_inbox, 7, false, false);
        let m8 = msg(&mut s, b_inbox, 8, true, false);

        assert_eq!(ids_of(&s, SmartMailbox::AllInboxes), vec![m8, m7, m2, m1]);
        assert_eq!(ids_of(&s, SmartMailbox::Flagged), vec![m3, m2]);
        assert_eq!(ids_of(&s, SmartMailbox::Unread), vec![m7, m3, m1]);

        assert_eq!(s.smart_count(SmartMailbox::AllInboxes).unwrap(), 4);
        assert_eq!(s.smart_unread_count(SmartMailbox::AllInboxes).unwrap(), 2);
        assert_eq!(s.smart_count(SmartMailbox::Flagged).unwrap(), 2);
        assert_eq!(s.smart_unread_count(SmartMailbox::Flagged).unwrap(), 1);
        assert_eq!(s.smart_count(SmartMailbox::Unread).unwrap(), 3);
        assert_eq!(s.smart_unread_count(SmartMailbox::Unread).unwrap(), 3);

        // Each hit names its real mailbox and account.
        let hits = s
            .smart_window(SmartMailbox::AllInboxes, ListSort::DateAscending, 0, 100)
            .unwrap();
        assert_eq!(
            hits.iter()
                .map(|h| (h.row.id, h.mailbox_id, h.account_id))
                .collect::<Vec<_>>(),
            vec![
                (m1, a_inbox, a),
                (m2, a_inbox, a),
                (m7, b_inbox, b),
                (m8, b_inbox, b)
            ]
        );

        // Paging is stable and bounded.
        let page = s
            .smart_window(SmartMailbox::AllInboxes, ListSort::DateDescending, 1, 2)
            .unwrap();
        assert_eq!(
            page.iter().map(|h| h.row.id).collect::<Vec<_>>(),
            vec![m7, m2]
        );
        assert_eq!(
            s.smart_window(SmartMailbox::AllInboxes, ListSort::DateDescending, 99, 5)
                .unwrap(),
            Vec::new()
        );

        // Hidden rows (pending moves/deletes) drop out; flag edits move rows.
        s.set_hidden(&[m7], true).unwrap();
        assert_eq!(ids_of(&s, SmartMailbox::Unread), vec![m3, m1]);
        s.set_flags_by_id(
            m1,
            MessageFlags {
                seen: true,
                ..MessageFlags::default()
            },
        )
        .unwrap();
        assert_eq!(ids_of(&s, SmartMailbox::Unread), vec![m3]);

        // A user-chosen Trash leaves the smart mailboxes (ADR-0072), and the
        // server's Trash flag elsewhere is then ignored.
        s.set_mailbox_role(a, "\\Trash", Some(a_work)).unwrap();
        assert_eq!(ids_of(&s, SmartMailbox::Flagged), vec![m4, m2]);

        // An account's removal takes its mail out.
        s.remove_account(b).unwrap();
        assert!(!ids_of(&s, SmartMailbox::AllInboxes).contains(&m8));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_sorted_window_walks_an_index() {
        let (s, dir) = store("plan");
        for which in SmartMailbox::ALL {
            for sort in [
                ListSort::DateDescending,
                ListSort::DateAscending,
                ListSort::FromAscending,
                ListSort::FromDescending,
                ListSort::SubjectAscending,
                ListSort::SubjectDescending,
                ListSort::SizeAscending,
                ListSort::SizeDescending,
            ] {
                let plan = s.smart_window_plan(which, sort).unwrap();
                assert!(
                    !plan.contains("USE TEMP B-TREE FOR ORDER BY")
                        && plan.contains("idx_messages_smart_"),
                    "{which:?} {sort:?}:\n{plan}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn membership_rules() {
        use SmartMailbox as S;
        assert!(S::AllInboxes.includes("INBOX", None));
        assert!(S::AllInboxes.includes("inbox", None));
        assert!(!S::AllInboxes.includes("Work", None));
        for w in [S::Flagged, S::Unread] {
            assert!(w.includes("Work", None));
            assert!(w.includes("Sent", Some("\\Sent")));
            assert!(w.includes("INBOX", None));
            for r in ["\\Trash", "\\JUNK", "\\All", "\\Flagged"] {
                assert!(!w.includes("X", Some(r)), "{r}");
            }
        }
    }
}
