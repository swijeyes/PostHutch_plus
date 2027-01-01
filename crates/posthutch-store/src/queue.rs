//! Pending-actions queue bookkeeping (plan, Section 6.4). Actions are
//! persisted before they are attempted; each attempt is recorded *before* it
//! runs, so a crash mid-attempt is visible on the next replay.

use rusqlite::params;

use crate::{Result, Store};

/// Queue state of an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionState {
    /// Waiting to be replayed.
    Pending,
    /// Given up on (conflict, permanent server refusal, or too many
    /// attempts). Kept for the UI to surface, never replayed.
    Failed,
}

/// One queued action as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAction {
    pub id: i64,
    pub account_id: i64,
    pub kind: String,
    pub payload: String,
    /// Attempts started so far (including any that crashed mid-way).
    pub attempts: i64,
    pub state: ActionState,
    pub last_error: Option<String>,
    /// Unix seconds before which the action must not be replayed (its undo
    /// window); `0` for "immediately".
    pub not_before: i64,
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PendingAction> {
    let state: String = r.get(5)?;
    Ok(PendingAction {
        id: r.get(0)?,
        account_id: r.get(1)?,
        kind: r.get(2)?,
        payload: r.get(3)?,
        attempts: r.get(4)?,
        state: if state == "failed" {
            ActionState::Failed
        } else {
            ActionState::Pending
        },
        last_error: r.get(6)?,
        not_before: r.get(7)?,
    })
}

impl Store {
    /// Pending (not failed) actions of an account, oldest first.
    pub fn pending_actions(&self, account_id: i64) -> Result<Vec<PendingAction>> {
        self.actions_in_state(account_id, "pending")
    }

    /// Pending actions of an account whose undo window has passed at `now`,
    /// oldest first. Held actions are skipped, not reordered: an action is
    /// only held while its local effect hides the rows it names, so no later
    /// action can depend on it.
    pub fn due_pending_actions(&self, account_id: i64, now: i64) -> Result<Vec<PendingAction>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, kind, payload, attempts, state, last_error, not_before
             FROM pending_actions
             WHERE account_id = ?1 AND state = 'pending' AND not_before <= ?2
             ORDER BY id",
        )?;
        let rows = stmt
            .query_map(params![account_id, now], row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The earliest `not_before` of a still-held pending action, if any.
    pub fn next_held_action_at(&self, account_id: i64, now: i64) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MIN(not_before) FROM pending_actions
             WHERE account_id = ?1 AND state = 'pending' AND not_before > ?2",
            params![account_id, now],
            |r| r.get(0),
        )?)
    }

    /// Withdraws a pending action that has never been attempted (undo
    /// inside its window). Returns `false` if it was already attempted,
    /// completed, or parked, in which case the caller must undo it with an
    /// inverse action instead. The check and the delete are one statement,
    /// so it cannot race a replay that is about to start it.
    pub fn cancel_unstarted_action(&self, action_id: i64) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM pending_actions
             WHERE id = ?1 AND state = 'pending' AND attempts = 0",
            params![action_id],
        )?;
        Ok(n == 1)
    }

    /// [`Store::cancel_unstarted_action`] that also requires the row to
    /// still hold `payload`. Queue ids are SQLite rowids and are **reused**
    /// once the queue drains, so an id remembered by an undo record may by
    /// now name a different, later action; matching the payload makes sure
    /// only the remembered action is ever withdrawn (F-003).
    pub fn cancel_unstarted_action_matching(&self, action_id: i64, payload: &str) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM pending_actions
             WHERE id = ?1 AND state = 'pending' AND attempts = 0 AND payload = ?2",
            params![action_id, payload],
        )?;
        Ok(n == 1)
    }

    /// Withdraws the never-attempted `append` of the message with this
    /// `Message-ID` (a superseded draft copy that has not reached the
    /// server). Returns whether one was withdrawn.
    pub fn cancel_unstarted_append(&self, account_id: i64, message_id: &str) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM pending_actions
             WHERE account_id = ?1 AND state = 'pending' AND attempts = 0
               AND kind = 'append' AND json_extract(payload, '$.message_id') = ?2",
            params![account_id, message_id],
        )?;
        Ok(n >= 1)
    }

    /// Failed actions of an account, oldest first.
    pub fn failed_actions(&self, account_id: i64) -> Result<Vec<PendingAction>> {
        self.actions_in_state(account_id, "failed")
    }

    fn actions_in_state(&self, account_id: i64, state: &str) -> Result<Vec<PendingAction>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, kind, payload, attempts, state, last_error, not_before
             FROM pending_actions WHERE account_id = ?1 AND state = ?2 ORDER BY id",
        )?;
        let rows = stmt
            .query_map(params![account_id, state], row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Records that an attempt is starting; returns the new attempt count.
    pub fn begin_action_attempt(&self, action_id: i64) -> Result<i64> {
        Ok(self.conn.query_row(
            "UPDATE pending_actions SET attempts = attempts + 1 WHERE id = ?1
             RETURNING attempts",
            params![action_id],
            |r| r.get(0),
        )?)
    }

    /// Records a transient failure note (the action stays pending).
    pub fn note_action_error(&self, action_id: i64, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE pending_actions SET last_error = ?2 WHERE id = ?1",
            params![action_id, error],
        )?;
        Ok(())
    }

    /// The action succeeded: remove it from the queue.
    pub fn complete_action(&self, action_id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM pending_actions WHERE id = ?1",
            params![action_id],
        )?;
        Ok(())
    }

    /// The action can never succeed: park it as failed with a reason.
    pub fn fail_action(&self, action_id: i64, reason: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE pending_actions SET state = 'failed', last_error = ?2 WHERE id = ?1",
            params![action_id, reason],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{AccountKind, NewAccount};

    #[test]
    fn lifecycle() {
        let dir =
            std::env::temp_dir().join(format!("posthutch-store-queue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Store::open(&dir).unwrap();
        let acct = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "a@x",
                display_name: None,
            })
            .unwrap();
        let a = s.enqueue_action(acct, "move", "{}").unwrap();
        let b = s.enqueue_action(acct, "delete", "{}").unwrap();
        assert_eq!(s.begin_action_attempt(a).unwrap(), 1);
        assert_eq!(s.begin_action_attempt(a).unwrap(), 2);
        s.complete_action(a).unwrap();
        s.fail_action(b, "conflict").unwrap();
        assert_eq!(s.pending_actions(acct).unwrap().len(), 0);
        let failed = s.failed_actions(acct).unwrap();
        assert_eq!(failed.len(), 1);
        assert_eq!(
            failed.first().unwrap().last_error.as_deref(),
            Some("conflict")
        );
        assert_eq!(s.pending_action_count().unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn held_actions_wait_and_only_unstarted_ones_cancel() {
        let dir =
            std::env::temp_dir().join(format!("posthutch-store-queue-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Store::open(&dir).unwrap();
        let acct = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "a@x",
                display_name: None,
            })
            .unwrap();
        let now = 1_000;
        let held = s.enqueue_action_at(acct, "move", "{}", now + 10).unwrap();
        let free = s.enqueue_action(acct, "set_flags", "{}").unwrap();
        let due: Vec<i64> = s
            .due_pending_actions(acct, now)
            .unwrap()
            .iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(due, vec![free]);
        assert_eq!(s.next_held_action_at(acct, now).unwrap(), Some(now + 10));
        assert_eq!(s.due_pending_actions(acct, now + 10).unwrap().len(), 2);
        assert_eq!(s.next_held_action_at(acct, now + 10).unwrap(), None);

        // An attempted action can no longer be withdrawn; an unstarted one can,
        // exactly once.
        s.begin_action_attempt(free).unwrap();
        assert!(!s.cancel_unstarted_action(free).unwrap());
        assert!(s.cancel_unstarted_action(held).unwrap());
        assert!(!s.cancel_unstarted_action(held).unwrap());
        assert_eq!(s.pending_actions(acct).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// F-003 regression: queue ids are reused once the queue drains, so an
    /// undo that remembers an id must not withdraw a later action that got
    /// the same id.
    #[test]
    fn cancel_by_remembered_id_never_hits_a_reused_id() {
        let dir = std::env::temp_dir().join(format!(
            "posthutch-store-queue-reuse-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Store::open(&dir).unwrap();
        let acct = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "a@x",
                display_name: None,
            })
            .unwrap();
        let first = s.enqueue_action(acct, "move", r#"{"m":1}"#).unwrap();
        s.complete_action(first).unwrap(); // the queue drains
        let later = s.enqueue_action(acct, "set_flags", r#"{"f":2}"#).unwrap();
        assert_eq!(first, later, "SQLite reuses the rowid");
        assert!(!s
            .cancel_unstarted_action_matching(first, r#"{"m":1}"#)
            .unwrap());
        assert_eq!(
            s.pending_actions(acct).unwrap().len(),
            1,
            "later action kept"
        );
        assert!(s
            .cancel_unstarted_action_matching(later, r#"{"f":2}"#)
            .unwrap());

        // Appends are withdrawn by Message-ID, unstarted ones only.
        let payload = |mid: &str| {
            format!(
                r#"{{"type":"append","mailbox":"Drafts","blob":"00","flags":{{}},"message_id":"{mid}"}}"#
            )
        };
        let a = s.enqueue_action(acct, "append", &payload("v1@x")).unwrap();
        let b = s.enqueue_action(acct, "append", &payload("v2@x")).unwrap();
        s.begin_action_attempt(b).unwrap();
        assert!(!s.cancel_unstarted_append(acct, "v3@x").unwrap());
        assert!(!s.cancel_unstarted_append(acct, "v2@x").unwrap(), "started");
        assert!(s.cancel_unstarted_append(acct, "v1@x").unwrap());
        assert!(!s.cancel_unstarted_append(acct + 1, "v2@x").unwrap());
        let left: Vec<i64> = s
            .pending_actions(acct)
            .unwrap()
            .iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(left, vec![b]);
        let _ = a;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
