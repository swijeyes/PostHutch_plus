//! Destructive-action and undo policy (plan Sections 5 and 9.5 #11).
//!
//! SECURITY-SENSITIVE (Opus-tier; listed in `scripts/check-model-routing.sh`).
//! The core decides what is destructive, what needs a confirmation, and what
//! can be undone; the UI only presents the decision. The FFI layer enforces
//! it: a call that needs a confirmation fails with `ConfirmationRequired`
//! unless the caller states the user confirmed.
//!
//! Rules (ADR-0029):
//! - Flag changes (read/unread, flagged) are not destructive, never confirm,
//!   and are undoable (the exact previous per-message state is restored).
//! - Move and archive are destructive (the message leaves the mailbox the
//!   user is looking at) and undoable; more than [`CONFIRM_ABOVE`] messages
//!   need a confirmation.
//! - Delete moves to Trash (IMAP `\Trash` or the local Trash of a POP3
//!   account) and is undoable; more than [`CONFIRM_ABOVE`] need a
//!   confirmation. An IMAP account without a Trash folder marks `\Deleted`
//!   instead (Pine style, never expunged here), also undoable.
//! - Deleting from Trash is permanent: never undoable, **always** confirmed,
//!   whatever the count.
//! - Sending is undoable only inside the send-undo delay
//!   ([`SendUndoPolicy`], default 5 s); afterwards it may be on the wire.
//! - Pine-purist mode (opt-in): delete only marks `\Deleted` everywhere
//!   (undoable, also in Trash); nothing is removed until an expunge.
//! - Undelete clears `\Deleted` (a flag change), or, in Trash, moves the
//!   messages back to the Inbox (a move: undoable, confirm above 10).
//! - Expunge (Pine `x`) removes the messages marked `\Deleted`: permanent,
//!   never undoable, always confirmed.
//!
//! Server-side IMAP moves and deletes are held in the action queue for
//! [`UNDO_HOLD_SECS`] so that an undo inside that window simply withdraws
//! them (exact and offline); a later undo queues an inverse move by
//! Message-ID.

use std::collections::VecDeque;

/// Destructive actions on more than this many messages need a confirmation
/// (plan Section 5).
pub const CONFIRM_ABOVE: usize = 10;

/// Seconds a server-side destructive IMAP action stays withdrawable in the
/// queue before it is replayed.
pub const UNDO_HOLD_SECS: i64 = 10;

/// Undo records kept per session (oldest dropped first).
pub const MAX_UNDO_DEPTH: usize = 50;

/// Default send-undo delay in seconds (plan Section 4).
pub const SEND_UNDO_DEFAULT_SECS: u32 = 5;

/// Longest send-undo delay a user may configure, in seconds.
pub const SEND_UNDO_MAX_SECS: u32 = 30;

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserAction {
    MarkRead,
    MarkUnread,
    Flag,
    Unflag,
    Move,
    Archive,
    Delete,
    /// Clear `\Deleted`, or restore from Trash to the Inbox.
    Undelete,
    /// Permanently remove the messages marked `\Deleted`.
    Expunge,
    Send,
}

/// Where the affected messages live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// Server-side mailboxes.
    Imap,
    /// Local folders (POP3 accounts).
    Local,
}

/// Facts the policy needs about one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionContext {
    /// Number of messages the action touches.
    pub count: usize,
    pub protocol: Protocol,
    /// The messages are in the account's Trash.
    pub source_is_trash: bool,
    /// The account has a Trash mailbox to delete into.
    pub trash_available: bool,
    /// Pine-purist mode: delete marks `\Deleted` instead of moving.
    pub pine_purist: bool,
}

/// How an action will be carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    SetFlags,
    Move,
    MoveToTrash,
    /// IMAP without a Trash: set `\Deleted`, leave expunging to the user.
    MarkDeleted,
    /// Gone for good (expunge, or removal from a local Trash).
    DeletePermanently,
    Send,
}

/// The policy's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assessment {
    pub effect: Effect,
    /// The messages leave the user's view or the user's control.
    pub destructive: bool,
    /// The core can restore the previous state.
    pub undoable: bool,
    /// The UI must obtain an explicit confirmation first.
    pub requires_confirmation: bool,
}

/// Decides how `action` is carried out and whether it needs confirming.
#[must_use]
pub fn assess(action: UserAction, ctx: &ActionContext) -> Assessment {
    let mass = ctx.count > CONFIRM_ABOVE;
    let reversible_destructive = |effect| Assessment {
        effect,
        destructive: true,
        undoable: true,
        requires_confirmation: mass,
    };
    match action {
        UserAction::MarkRead | UserAction::MarkUnread | UserAction::Flag | UserAction::Unflag => {
            Assessment {
                effect: Effect::SetFlags,
                destructive: false,
                undoable: true,
                requires_confirmation: false,
            }
        }
        UserAction::Move | UserAction::Archive => reversible_destructive(Effect::Move),
        // Purist mode never removes anything on delete, not even in Trash.
        UserAction::Delete if ctx.pine_purist => reversible_destructive(Effect::MarkDeleted),
        UserAction::Delete if ctx.source_is_trash => Assessment {
            effect: Effect::DeletePermanently,
            destructive: true,
            undoable: false,
            requires_confirmation: true,
        },
        UserAction::Delete if ctx.trash_available => reversible_destructive(Effect::MoveToTrash),
        UserAction::Delete => match ctx.protocol {
            Protocol::Imap => reversible_destructive(Effect::MarkDeleted),
            // A local account always has its Trash; if it is somehow missing,
            // refuse to guess and treat the delete as permanent.
            Protocol::Local => Assessment {
                effect: Effect::DeletePermanently,
                destructive: true,
                undoable: false,
                requires_confirmation: true,
            },
        },
        UserAction::Undelete if ctx.source_is_trash => reversible_destructive(Effect::Move),
        UserAction::Undelete => Assessment {
            effect: Effect::SetFlags,
            destructive: false,
            undoable: true,
            requires_confirmation: false,
        },
        UserAction::Expunge => Assessment {
            effect: Effect::DeletePermanently,
            destructive: true,
            undoable: false,
            requires_confirmation: true,
        },
        UserAction::Send => Assessment {
            effect: Effect::Send,
            destructive: false,
            undoable: true,
            requires_confirmation: false,
        },
    }
}

/// Whether a request may proceed: anything needing confirmation proceeds
/// only when the user confirmed.
#[must_use]
pub fn may_proceed(assessment: &Assessment, user_confirmed: bool) -> bool {
    !assessment.requires_confirmation || user_confirmed
}

/// Send-undo delay (plan Section 4: default 5 s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendUndoPolicy {
    delay_secs: u32,
}

impl Default for SendUndoPolicy {
    fn default() -> Self {
        Self {
            delay_secs: SEND_UNDO_DEFAULT_SECS,
        }
    }
}

impl SendUndoPolicy {
    /// A delay of `secs`, clamped to `0..=SEND_UNDO_MAX_SECS` (0 disables
    /// send-undo).
    #[must_use]
    pub fn new(secs: u32) -> Self {
        Self {
            delay_secs: secs.min(SEND_UNDO_MAX_SECS),
        }
    }

    /// The effective delay in seconds.
    #[must_use]
    pub fn delay_secs(self) -> u32 {
        self.delay_secs
    }

    /// The earliest send time for a message queued at `now` (Unix seconds).
    #[must_use]
    pub fn not_before(self, now: i64) -> i64 {
        now.saturating_add(i64::from(self.delay_secs))
    }
}

/// A bounded stack of undo records, each addressed by a token that can be
/// redeemed at most once.
#[derive(Debug)]
pub struct UndoStack<R> {
    entries: VecDeque<(u64, R)>,
    next_token: u64,
    capacity: usize,
}

impl<R> Default for UndoStack<R> {
    fn default() -> Self {
        Self::with_capacity(MAX_UNDO_DEPTH)
    }
}

impl<R> UndoStack<R> {
    /// An empty stack keeping at most `capacity` records (at least 1).
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            next_token: 1,
            capacity: capacity.max(1),
        }
    }

    /// Pushes a record and returns its token. Drops the oldest record when
    /// full (it can no longer be undone).
    pub fn push(&mut self, record: R) -> u64 {
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((token, record));
        token
    }

    /// Removes and returns the record for `token`, if it is still held.
    pub fn take(&mut self, token: u64) -> Option<R> {
        let pos = self.entries.iter().position(|(t, _)| *t == token)?;
        self.entries.remove(pos).map(|(_, r)| r)
    }

    /// Removes and returns the most recent record (Cmd-Z).
    pub fn pop_latest(&mut self) -> Option<(u64, R)> {
        self.entries.pop_back()
    }

    /// Token of the most recent record.
    #[must_use]
    pub fn latest_token(&self) -> Option<u64> {
        self.entries.back().map(|(t, _)| *t)
    }

    /// Drops every record matching `pred` (e.g. of a removed account).
    pub fn retain(&mut self, mut keep: impl FnMut(&R) -> bool) {
        self.entries.retain(|(_, r)| keep(r));
    }

    /// Number of records held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no record is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::assert_is_empty)]
    use super::*;

    fn ctx(count: usize, protocol: Protocol, in_trash: bool, trash: bool) -> ActionContext {
        ActionContext {
            count,
            protocol,
            source_is_trash: in_trash,
            trash_available: trash,
            pine_purist: false,
        }
    }

    #[test]
    fn pine_purist_delete_only_marks_and_expunge_always_confirms() {
        for p in [Protocol::Imap, Protocol::Local] {
            for in_trash in [false, true] {
                let mut c = ctx(1, p, in_trash, true);
                c.pine_purist = true;
                let v = assess(UserAction::Delete, &c);
                assert_eq!(v.effect, Effect::MarkDeleted);
                assert!(v.undoable && !v.requires_confirmation);
                c.count = 11;
                assert!(assess(UserAction::Delete, &c).requires_confirmation);
            }
            for n in [1, 11] {
                let v = assess(UserAction::Expunge, &ctx(n, p, false, true));
                assert_eq!(v.effect, Effect::DeletePermanently);
                assert!(v.destructive && !v.undoable && v.requires_confirmation);
            }
        }
    }

    #[test]
    fn undelete_clears_the_flag_or_restores_from_trash() {
        let v = assess(UserAction::Undelete, &ctx(100, Protocol::Imap, false, true));
        assert_eq!(v.effect, Effect::SetFlags);
        assert!(!v.destructive && v.undoable && !v.requires_confirmation);
        let v = assess(UserAction::Undelete, &ctx(10, Protocol::Local, true, true));
        assert_eq!(v.effect, Effect::Move);
        assert!(v.undoable && !v.requires_confirmation);
        let v = assess(UserAction::Undelete, &ctx(11, Protocol::Local, true, true));
        assert!(v.requires_confirmation);
    }

    #[test]
    fn flags_never_confirm_and_are_undoable() {
        for a in [
            UserAction::MarkRead,
            UserAction::MarkUnread,
            UserAction::Flag,
            UserAction::Unflag,
        ] {
            let v = assess(a, &ctx(100_000, Protocol::Imap, true, true));
            assert_eq!(v.effect, Effect::SetFlags);
            assert!(!v.destructive && v.undoable && !v.requires_confirmation);
        }
    }

    #[test]
    fn mass_threshold_is_more_than_ten() {
        for a in [UserAction::Move, UserAction::Archive, UserAction::Delete] {
            let ten = assess(a, &ctx(10, Protocol::Imap, false, true));
            let eleven = assess(a, &ctx(11, Protocol::Imap, false, true));
            assert!(ten.destructive && ten.undoable && !ten.requires_confirmation);
            assert!(eleven.destructive && eleven.undoable && eleven.requires_confirmation);
            assert!(!may_proceed(&eleven, false));
            assert!(may_proceed(&eleven, true));
            assert!(may_proceed(&ten, false));
        }
    }

    #[test]
    fn delete_modes() {
        let to_trash = assess(UserAction::Delete, &ctx(1, Protocol::Imap, false, true));
        assert_eq!(to_trash.effect, Effect::MoveToTrash);
        let local = assess(UserAction::Delete, &ctx(1, Protocol::Local, false, true));
        assert_eq!(local.effect, Effect::MoveToTrash);
        let flag = assess(UserAction::Delete, &ctx(1, Protocol::Imap, false, false));
        assert_eq!(flag.effect, Effect::MarkDeleted);
        assert!(flag.undoable && !flag.requires_confirmation);
    }

    #[test]
    fn permanent_delete_always_confirms_and_is_never_undoable() {
        for p in [Protocol::Imap, Protocol::Local] {
            for n in [1, 2, 10, 11, 100_000] {
                let v = assess(UserAction::Delete, &ctx(n, p, true, true));
                assert_eq!(v.effect, Effect::DeletePermanently);
                assert!(v.destructive && !v.undoable && v.requires_confirmation);
                assert!(!may_proceed(&v, false));
            }
        }
        // A local account with no Trash refuses to guess.
        let v = assess(UserAction::Delete, &ctx(1, Protocol::Local, false, false));
        assert_eq!(v.effect, Effect::DeletePermanently);
        assert!(v.requires_confirmation);
    }

    #[test]
    fn send_undo_policy_is_clamped() {
        assert_eq!(SendUndoPolicy::default().delay_secs(), 5);
        assert_eq!(SendUndoPolicy::new(3600).delay_secs(), SEND_UNDO_MAX_SECS);
        assert_eq!(SendUndoPolicy::new(0).not_before(100), 100);
        assert_eq!(SendUndoPolicy::default().not_before(100), 105);
        assert_eq!(SendUndoPolicy::default().not_before(i64::MAX), i64::MAX);
        let v = assess(UserAction::Send, &ctx(1, Protocol::Imap, false, true));
        assert!(v.undoable && !v.requires_confirmation);
    }

    #[test]
    #[allow(clippy::many_single_char_names)]
    fn undo_tokens_redeem_once_and_the_stack_is_bounded() {
        let mut s = UndoStack::with_capacity(2);
        let a = s.push("a");
        let b = s.push("b");
        assert_ne!(a, b);
        assert_eq!(s.take(a), Some("a"));
        assert_eq!(s.take(a), None, "a token redeems once");
        let c = s.push("c");
        let d = s.push("d"); // evicts "b"
        assert_eq!(s.len(), 2);
        assert_eq!(s.take(b), None);
        assert_eq!(s.latest_token(), Some(d));
        assert_eq!(s.pop_latest(), Some((d, "d")));
        s.retain(|r| *r != "c");
        assert!(s.is_empty());
        assert_eq!(s.take(c), None);
    }
}
