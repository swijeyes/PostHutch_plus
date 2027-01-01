//! Message actions, the confirmation gate, and undo (ADR-0029).
//!
//! The policy lives in `posthutch_core::destructive`; this module resolves a
//! request into an [`Plan`] (which mailbox, which effect), refuses it with
//! `ConfirmationRequired` unless the user confirmed when the policy says so,
//! applies it optimistically (IMAP through the offline queue, POP3/local
//! folders directly), and records how to undo it.
//!
//! Undo:
//! - flags: the exact previous state of the messages that changed;
//! - IMAP move/delete-to-Trash: held in the queue for `UNDO_HOLD_SECS`; an
//!   undo inside the hold withdraws it (exact, offline). Later, an inverse
//!   `MoveByMessageId` is queued (messages without a Message-ID are
//!   reported as not restorable);
//! - local move/delete-to-Trash: moved back;
//! - permanent deletes have no undo (and always need a confirmation).

use posthutch_core::destructive::{
    self, ActionContext, Assessment, Effect, Protocol, UserAction, UNDO_HOLD_SECS,
};
use posthutch_core::{Action, MessageFlags};
use posthutch_store::{AccountKind, MailboxRow, MessageDetail, Store};

use crate::api::{lock, now, Inner};
use crate::error::{FfiError, FfiResult};
use crate::types::{
    ActionAssessment, ActionEffect, ActionOutcome, CoreEvent, MessageAction, UndoOutcome,
};
use crate::validate;

/// How to reverse one performed action.
#[derive(Debug)]
pub(crate) enum UndoRecord {
    ImapFlags {
        account_id: i64,
        mailbox_id: i64,
        mailbox: String,
        uidvalidity: u32,
        uids: Vec<u32>,
        add: MessageFlags,
        remove: MessageFlags,
    },
    LocalFlags {
        account_id: i64,
        mailbox_id: i64,
        before: Vec<(i64, MessageFlags)>,
    },
    ImapMove {
        account_id: i64,
        queue_id: i64,
        action: Action,
        source_mailbox_id: i64,
        destination_mailbox_id: i64,
        source: String,
        destination: String,
        /// `(row id, Message-ID)` of each moved message.
        messages: Vec<(i64, Option<String>)>,
    },
    LocalMove {
        account_id: i64,
        destination_mailbox_id: i64,
        moves: Vec<(i64, i64)>,
    },
    /// A send still inside its send-undo hold.
    Send { account_id: i64, outbox_id: i64 },
    /// One action over messages of several mailboxes (a smart mailbox,
    /// ADR-0080): undone together, member by member.
    Group(Vec<UndoRecord>),
}

impl UndoRecord {
    /// Whether undoing this would touch the account.
    pub(crate) fn touches_account(&self, id: i64) -> bool {
        match self {
            UndoRecord::ImapFlags { account_id, .. }
            | UndoRecord::LocalFlags { account_id, .. }
            | UndoRecord::ImapMove { account_id, .. }
            | UndoRecord::LocalMove { account_id, .. }
            | UndoRecord::Send { account_id, .. } => *account_id == id,
            UndoRecord::Group(list) => list.iter().any(|r| r.touches_account(id)),
        }
    }

    /// How many messages undoing this would restore.
    pub(crate) fn message_count(&self) -> u64 {
        let n = match self {
            UndoRecord::ImapFlags { uids, .. } => uids.len(),
            UndoRecord::LocalFlags { before, .. } => before.len(),
            UndoRecord::ImapMove { messages, .. } => messages.len(),
            UndoRecord::LocalMove { moves, .. } => moves.len(),
            UndoRecord::Send { .. } => 1,
            UndoRecord::Group(list) => {
                return list.iter().map(UndoRecord::message_count).sum();
            }
        };
        n as u64
    }

    /// Whether undoing this would touch the mailbox (dropped when the
    /// mailbox is deleted).
    pub(crate) fn touches_mailbox(&self, id: i64) -> bool {
        match self {
            UndoRecord::ImapFlags { mailbox_id, .. }
            | UndoRecord::LocalFlags { mailbox_id, .. } => *mailbox_id == id,
            UndoRecord::ImapMove {
                source_mailbox_id,
                destination_mailbox_id,
                ..
            } => *source_mailbox_id == id || *destination_mailbox_id == id,
            UndoRecord::LocalMove {
                destination_mailbox_id,
                moves,
                ..
            } => *destination_mailbox_id == id || moves.iter().any(|(_, from)| *from == id),
            UndoRecord::Send { .. } => false,
            UndoRecord::Group(list) => list.iter().any(|r| r.touches_mailbox(id)),
        }
    }
}

/// A resolved request.
struct Plan {
    assessment: Assessment,
    details: Vec<MessageDetail>,
    source: MailboxRow,
    destination: Option<MailboxRow>,
    kind: AccountKind,
}

/// One core operation on messages: the public [`MessageAction`]s plus the
/// keymap-only ones (undelete, expunge).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    MarkRead,
    MarkUnread,
    Flag,
    Unflag,
    Move,
    Archive,
    Delete,
    Undelete,
    Expunge,
}

impl From<MessageAction> for Op {
    fn from(a: MessageAction) -> Self {
        match a {
            MessageAction::MarkRead => Op::MarkRead,
            MessageAction::MarkUnread => Op::MarkUnread,
            MessageAction::Flag => Op::Flag,
            MessageAction::Unflag => Op::Unflag,
            MessageAction::Move => Op::Move,
            MessageAction::Archive => Op::Archive,
            MessageAction::Delete => Op::Delete,
        }
    }
}

fn user_action(op: Op) -> UserAction {
    match op {
        Op::MarkRead => UserAction::MarkRead,
        Op::MarkUnread => UserAction::MarkUnread,
        Op::Flag => UserAction::Flag,
        Op::Unflag => UserAction::Unflag,
        Op::Move => UserAction::Move,
        Op::Archive => UserAction::Archive,
        Op::Delete => UserAction::Delete,
        Op::Undelete => UserAction::Undelete,
        Op::Expunge => UserAction::Expunge,
    }
}

/// Whether Pine-purist mode is on (delete marks `\Deleted` only).
pub(crate) fn pine_purist(store: &Store) -> bool {
    store
        .preference(crate::compose::PREF_PURIST)
        .ok()
        .flatten()
        .is_some_and(|v| v == "1")
}

/// The Archive destination: SPECIAL-USE `\Archive`, else `\All` (Gmail's
/// All Mail, where removing the Inbox label archives), else a mailbox
/// named `Archive`. POP3 accounts always have their local Archive.
fn archive_of(mailboxes: &[MailboxRow]) -> Option<&MailboxRow> {
    mailboxes
        .iter()
        .find(|m| special(m, "\\Archive"))
        .or_else(|| mailboxes.iter().find(|m| special(m, "\\All")))
        .or_else(|| {
            mailboxes
                .iter()
                .find(|m| m.special_use.is_none() && m.name.eq_ignore_ascii_case("Archive"))
        })
}

fn special(row: &MailboxRow, which: &str) -> bool {
    row.special_use
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case(which))
}

fn plan(
    store: &Store,
    action: Op,
    message_ids: &[i64],
    destination_mailbox_id: Option<i64>,
) -> FfiResult<Plan> {
    let ids = validate::message_ids(message_ids)?;
    let mut details = Vec::with_capacity(ids.len());
    for id in ids {
        match store.message_detail(id)? {
            Some(d) if !d.hidden => details.push(d),
            _ => return Err(FfiError::not_found("message")),
        }
    }
    let first = details
        .first()
        .ok_or_else(|| FfiError::invalid("message_ids"))?;
    let (mailbox_id, account_id, kind) = (first.mailbox_id, first.account_id, first.account_kind);
    if details.iter().any(|d| d.mailbox_id != mailbox_id) {
        return Err(FfiError::invalid("message_ids (mixed mailboxes)"));
    }
    let mailboxes = store.mailboxes(account_id)?;
    let source = mailboxes
        .iter()
        .find(|m| m.id == mailbox_id)
        .cloned()
        .ok_or_else(|| FfiError::not_found("mailbox"))?;
    let trash = mailboxes.iter().find(|m| special(m, "\\Trash")).cloned();

    let source_is_trash = special(&source, "\\Trash");
    let destination = match action {
        Op::Move => {
            let dest_id = validate::id(
                "destination_mailbox_id",
                destination_mailbox_id
                    .ok_or_else(|| FfiError::invalid("destination_mailbox_id"))?,
            )?;
            let dest = mailboxes
                .iter()
                .find(|m| m.id == dest_id)
                .cloned()
                .ok_or_else(|| FfiError::invalid("destination_mailbox_id"))?;
            Some(dest)
        }
        Op::Archive => Some(
            archive_of(&mailboxes)
                .cloned()
                .ok_or_else(|| FfiError::not_found("archive mailbox"))?,
        ),
        Op::Delete => trash.clone(),
        // Restoring from Trash goes back to the Inbox (the original folder
        // is not recorded; ADR-0039).
        Op::Undelete if source_is_trash => Some(
            mailboxes
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case("INBOX"))
                .cloned()
                .ok_or_else(|| FfiError::not_found("inbox"))?,
        ),
        _ => None,
    };
    if let (Some(d), Op::Move | Op::Archive | Op::Undelete) = (&destination, action) {
        if d.id == source.id {
            return Err(FfiError::invalid("destination_mailbox_id (same mailbox)"));
        }
    }
    let assessment = destructive::assess(
        user_action(action),
        &ActionContext {
            count: details.len(),
            protocol: match kind {
                AccountKind::Imap => Protocol::Imap,
                AccountKind::Pop3 => Protocol::Local,
            },
            source_is_trash,
            trash_available: trash.is_some(),
            pine_purist: pine_purist(store),
        },
    );
    Ok(Plan {
        assessment,
        details,
        source,
        destination,
        kind,
    })
}

fn effect(e: Effect) -> ActionEffect {
    match e {
        Effect::SetFlags | Effect::Send => ActionEffect::SetFlags,
        Effect::Move => ActionEffect::Move,
        Effect::MoveToTrash => ActionEffect::MoveToTrash,
        Effect::MarkDeleted => ActionEffect::MarkDeleted,
        Effect::DeletePermanently => ActionEffect::DeletePermanently,
    }
}

fn to_assessment(p: &Plan) -> ActionAssessment {
    ActionAssessment {
        effect: effect(p.assessment.effect),
        count: p.details.len() as u64,
        destructive: p.assessment.destructive,
        undoable: p.assessment.undoable,
        requires_confirmation: p.assessment.requires_confirmation,
    }
}

/// Splits `message_ids` by mailbox, in first-seen order. Every id must name
/// a visible message. One group is the ordinary case; several come from a
/// smart mailbox (ADR-0080) and are allowed only for actions without a
/// caller-chosen destination (a destination belongs to one account).
fn mailbox_groups(store: &Store, action: Op, message_ids: &[i64]) -> FfiResult<Vec<Vec<i64>>> {
    let ids = validate::message_ids(message_ids)?;
    let mut groups: Vec<(i64, Vec<i64>)> = Vec::new();
    for id in ids {
        let mailbox_id = match store.message_detail(id)? {
            Some(d) if !d.hidden => d.mailbox_id,
            _ => return Err(FfiError::not_found("message")),
        };
        match groups.iter_mut().find(|(m, _)| *m == mailbox_id) {
            Some((_, list)) => list.push(id),
            None => groups.push((mailbox_id, vec![id])),
        }
    }
    if groups.len() > 1 && action == Op::Move {
        return Err(FfiError::invalid("message_ids (mixed mailboxes)"));
    }
    Ok(groups.into_iter().map(|(_, list)| list).collect())
}

/// How severe an effect is, for describing a mixed action by its worst.
fn severity(e: ActionEffect) -> u8 {
    match e {
        ActionEffect::SetFlags => 0,
        ActionEffect::Move => 1,
        ActionEffect::MoveToTrash => 2,
        ActionEffect::MarkDeleted => 3,
        ActionEffect::DeletePermanently => 4,
    }
}

/// One verdict for an action over several mailboxes: the worst effect, the
/// total count, destructive if any part is, undoable only if every part
/// is, and confirmed if any part needs it **or** the total crosses the
/// policy's mass threshold (splitting by mailbox must never dodge it).
fn combine(parts: &[ActionAssessment]) -> ActionAssessment {
    let count: u64 = parts.iter().map(|a| a.count).sum();
    let destructive = parts.iter().any(|a| a.destructive);
    ActionAssessment {
        effect: parts
            .iter()
            .map(|a| a.effect)
            .max_by_key(|e| severity(*e))
            .unwrap_or(ActionEffect::SetFlags),
        count,
        destructive,
        undoable: parts.iter().all(|a| a.undoable),
        requires_confirmation: parts.iter().any(|a| a.requires_confirmation)
            || (destructive
                && count > u64::try_from(destructive::CONFIRM_ABOVE).unwrap_or(u64::MAX)),
    }
}

fn assess_groups(
    store: &Store,
    action: Op,
    groups: &[Vec<i64>],
    destination_mailbox_id: Option<i64>,
) -> FfiResult<ActionAssessment> {
    let parts = groups
        .iter()
        .map(|g| {
            Ok(to_assessment(&plan(
                store,
                action,
                g,
                destination_mailbox_id,
            )?))
        })
        .collect::<FfiResult<Vec<_>>>()?;
    Ok(combine(&parts))
}

pub(crate) fn assess(
    inner: &Inner,
    action: Op,
    message_ids: &[i64],
    destination_mailbox_id: Option<i64>,
) -> FfiResult<ActionAssessment> {
    let store = lock(&inner.store);
    let groups = mailbox_groups(&store, action, message_ids)?;
    if groups.len() > 1 {
        return assess_groups(&store, action, &groups, destination_mailbox_id);
    }
    Ok(to_assessment(&plan(
        &store,
        action,
        message_ids,
        destination_mailbox_id,
    )?))
}

/// The policy's effect for `action` on these messages right now (used by
/// filters to refuse anything but a flag change or a plain move).
pub(crate) fn planned_effect(
    inner: &Inner,
    action: Op,
    message_ids: &[i64],
    destination_mailbox_id: Option<i64>,
) -> FfiResult<Effect> {
    let store = lock(&inner.store);
    Ok(plan(&store, action, message_ids, destination_mailbox_id)?
        .assessment
        .effect)
}

/// The flags an action sets and clears.
fn flag_change(action: Op) -> (MessageFlags, MessageFlags) {
    let none = MessageFlags::default();
    let seen = MessageFlags { seen: true, ..none };
    let flagged = MessageFlags {
        flagged: true,
        ..none
    };
    let deleted = MessageFlags {
        deleted: true,
        ..none
    };
    match action {
        Op::MarkRead => (seen, none),
        Op::MarkUnread => (none, seen),
        Op::Flag => (flagged, none),
        Op::Unflag => (none, flagged),
        Op::Undelete => (none, deleted),
        // MarkDeleted (IMAP without Trash, or Pine-purist mode).
        _ => (deleted, none),
    }
}

/// Applies `add`/`remove` to `f`.
fn apply(f: MessageFlags, add: MessageFlags, remove: MessageFlags) -> MessageFlags {
    let pick = |cur: bool, a: bool, r: bool| (cur || a) && !r;
    MessageFlags {
        seen: pick(f.seen, add.seen, remove.seen),
        answered: pick(f.answered, add.answered, remove.answered),
        flagged: pick(f.flagged, add.flagged, remove.flagged),
        draft: pick(f.draft, add.draft, remove.draft),
        deleted: pick(f.deleted, add.deleted, remove.deleted),
        forwarded: pick(f.forwarded, add.forwarded, remove.forwarded),
    }
}

fn uid_of(d: &MessageDetail) -> FfiResult<u32> {
    d.uid.ok_or_else(|| FfiError::invalid("message has no UID"))
}

fn uidvalidity_of(m: &MailboxRow) -> FfiResult<u32> {
    m.sync
        .uidvalidity
        .ok_or_else(|| FfiError::invalid("mailbox not synced yet"))
}

/// Performs an action. Messages of several mailboxes (a smart mailbox) are
/// gated once on the combined verdict, then carried out mailbox by mailbox
/// and recorded as one undo entry; if a later part fails, the parts already
/// done stay done and stay undoable.
pub(crate) fn perform(
    inner: &Inner,
    action: Op,
    message_ids: &[i64],
    destination_mailbox_id: Option<i64>,
    user_confirmed: bool,
    record_undo: bool,
) -> FfiResult<ActionOutcome> {
    // The gate and every part run under one store lock, so nothing (a role
    // change, a new message) can slip in between the verdict and the work;
    // each part also re-checks with the caller's own confirmation.
    let mut store = lock(&inner.store);
    let groups = mailbox_groups(&store, action, message_ids)?;
    if groups.len() > 1 {
        let verdict = assess_groups(&store, action, &groups, destination_mailbox_id)?;
        if verdict.requires_confirmation && !user_confirmed {
            return Err(FfiError::ConfirmationRequired {
                count: verdict.count,
            });
        }
    }
    if groups.len() <= 1 {
        let done = perform_one(
            inner,
            &mut store,
            action,
            message_ids,
            destination_mailbox_id,
            user_confirmed,
        )?;
        drop(store);
        finish(inner, &done);
        let undo_token = done
            .record
            .filter(|_| record_undo)
            .map(|r| lock(&inner.undo).push(r));
        return Ok(ActionOutcome {
            affected: done.count,
            undo_token,
        });
    }
    let mut parts = Vec::new();
    let mut failure = None;
    for g in &groups {
        match perform_one(
            inner,
            &mut store,
            action,
            g,
            destination_mailbox_id,
            user_confirmed,
        ) {
            Ok(done) => parts.push(done),
            Err(e) => {
                failure = Some(e);
                break;
            }
        }
    }
    drop(store);
    let mut affected = 0u64;
    let mut records = Vec::new();
    for done in parts {
        finish(inner, &done);
        affected += done.count;
        records.extend(done.record);
    }
    let undo_token = (record_undo && !records.is_empty())
        .then(|| lock(&inner.undo).push(UndoRecord::Group(records)));
    match failure {
        Some(e) => Err(e),
        None => Ok(ActionOutcome {
            affected,
            undo_token,
        }),
    }
}

/// What one performed part changed, for the notifications sent after the
/// store lock is released.
struct Done {
    count: u64,
    record: Option<UndoRecord>,
    account_id: i64,
    changed_mailboxes: Vec<i64>,
    reschedule: bool,
    immediate_sync: bool,
}

/// Sends a part's notifications (store lock not held).
fn finish(inner: &Inner, done: &Done) {
    if done.immediate_sync {
        crate::worker::poke(inner, done.account_id);
    } else if done.reschedule {
        crate::worker::reschedule(inner, done.account_id);
    }
    inner.emit_messages_changed(&done.changed_mailboxes);
    inner.emit(CoreEvent::MailboxesChanged {
        account_id: done.account_id,
    });
}

/// One mailbox's part of an action, under the caller's store lock.
#[allow(clippy::too_many_lines)] // one match over the policy's effects
fn perform_one(
    inner: &Inner,
    store: &mut Store,
    action: Op,
    message_ids: &[i64],
    destination_mailbox_id: Option<i64>,
    user_confirmed: bool,
) -> FfiResult<Done> {
    let p = plan(store, action, message_ids, destination_mailbox_id)?;
    let count = p.details.len() as u64;
    // A folder being deleted (ADR-0081) takes no new work, in or out; the
    // deleting set is only changed under the store lock we hold.
    {
        let deleting = lock(&inner.deleting);
        if deleting.contains(&p.source.id)
            || p.destination
                .as_ref()
                .is_some_and(|d| deleting.contains(&d.id))
        {
            return Err(FfiError::invalid("mailbox (being deleted)"));
        }
    }
    if !destructive::may_proceed(&p.assessment, user_confirmed) {
        return Err(FfiError::ConfirmationRequired { count });
    }
    let account_id = p.source.account_id;
    let mut changed_mailboxes = vec![p.source.id];
    let record = match (p.assessment.effect, p.kind) {
        (Effect::SetFlags | Effect::MarkDeleted | Effect::Send, kind) => {
            let (add, remove) = flag_change(action);
            let changed: Vec<&MessageDetail> = p
                .details
                .iter()
                .filter(|d| apply(d.flags, add, remove) != d.flags)
                .collect();
            if changed.is_empty() {
                None
            } else if kind == AccountKind::Imap {
                let uids = changed
                    .iter()
                    .map(|d| uid_of(d))
                    .collect::<FfiResult<Vec<_>>>()?;
                let uidvalidity = uidvalidity_of(&p.source)?;
                posthutch_imap::queue::enqueue(
                    store,
                    account_id,
                    &Action::SetFlags {
                        mailbox: p.source.name.clone(),
                        uidvalidity,
                        uids: uids.clone(),
                        add,
                        remove,
                    },
                )?;
                Some(UndoRecord::ImapFlags {
                    account_id,
                    mailbox_id: p.source.id,
                    mailbox: p.source.name.clone(),
                    uidvalidity,
                    uids,
                    add,
                    remove,
                })
            } else {
                for d in &changed {
                    store.set_flags_by_id(d.id, apply(d.flags, add, remove))?;
                }
                Some(UndoRecord::LocalFlags {
                    account_id,
                    mailbox_id: p.source.id,
                    before: changed.iter().map(|d| (d.id, d.flags)).collect(),
                })
            }
        }
        (Effect::Move | Effect::MoveToTrash, AccountKind::Imap) => {
            let dest = p.destination.clone().ok_or(FfiError::Internal)?;
            changed_mailboxes.push(dest.id);
            let uids = p
                .details
                .iter()
                .map(uid_of)
                .collect::<FfiResult<Vec<_>>>()?;
            let fwd = Action::Move {
                mailbox: p.source.name.clone(),
                uidvalidity: uidvalidity_of(&p.source)?,
                uids,
                destination: dest.name.clone(),
            };
            let is_delete = action == Op::Delete || p.assessment.effect == Effect::MoveToTrash;
            let not_before = if is_delete {
                0
            } else {
                now().saturating_add(UNDO_HOLD_SECS)
            };
            let queue_id =
                posthutch_imap::queue::enqueue_held(store, account_id, &fwd, not_before)?;
            if is_delete {
                crate::worker::poke(inner, account_id);
            } else {
                crate::worker::reschedule(inner, account_id);
            }
            Some(UndoRecord::ImapMove {
                account_id,
                queue_id,
                action: fwd,
                source_mailbox_id: p.source.id,
                destination_mailbox_id: dest.id,
                source: p.source.name.clone(),
                destination: dest.name,
                messages: p
                    .details
                    .iter()
                    .map(|d| (d.id, d.message_id.clone()))
                    .collect(),
            })
        }
        (Effect::Move | Effect::MoveToTrash, AccountKind::Pop3) => {
            let dest = p.destination.clone().ok_or(FfiError::Internal)?;
            changed_mailboxes.push(dest.id);
            for d in &p.details {
                store.move_local_message(d.id, dest.id)?;
            }
            Some(UndoRecord::LocalMove {
                account_id,
                destination_mailbox_id: dest.id,
                moves: p.details.iter().map(|d| (d.id, d.mailbox_id)).collect(),
            })
        }
        (Effect::DeletePermanently, AccountKind::Imap) => {
            let uids = p
                .details
                .iter()
                .map(uid_of)
                .collect::<FfiResult<Vec<_>>>()?;
            posthutch_imap::queue::enqueue(
                store,
                account_id,
                &Action::Delete {
                    mailbox: p.source.name.clone(),
                    uidvalidity: uidvalidity_of(&p.source)?,
                    uids,
                    expunge: true,
                },
            )?;
            crate::worker::poke(inner, account_id);
            None
        }
        (Effect::DeletePermanently, AccountKind::Pop3) => {
            for d in &p.details {
                store.delete_local_message(d.id)?;
            }
            None
        }
    };
    let immediate_sync = p.kind == AccountKind::Imap
        && (action == Op::Delete
            || p.assessment.effect == Effect::MoveToTrash
            || p.assessment.effect == Effect::DeletePermanently);
    Ok(Done {
        count,
        record,
        account_id,
        changed_mailboxes,
        reschedule: p.kind == AccountKind::Imap && !immediate_sync,
        immediate_sync,
    })
}

pub(crate) fn undo(inner: &Inner, token: Option<u64>) -> FfiResult<UndoOutcome> {
    let record = {
        let mut stack = lock(&inner.undo);
        match token {
            Some(t) => stack.take(t),
            None => stack.pop_latest().map(|(_, r)| r),
        }
    }
    .ok_or(FfiError::UndoUnavailable)?;
    let mut accounts = Vec::new();
    let mut mailboxes = Vec::new();
    let outcome = {
        let mut store = lock(&inner.store);
        // Undo must not queue work into (or out of) a folder being deleted;
        // the entry is dropped (the delete drops it too).
        if lock(&inner.deleting)
            .iter()
            .any(|id| record.touches_mailbox(*id))
        {
            return Err(FfiError::UndoUnavailable);
        }
        undo_record(&mut store, record, &mut accounts, &mut mailboxes)?
    };
    accounts.sort_unstable();
    accounts.dedup();
    for &account_id in &accounts {
        if inner_is_imap(inner, account_id) {
            crate::worker::reschedule(inner, account_id);
        }
    }
    inner.emit_messages_changed(&mailboxes);
    for &account_id in &accounts {
        inner.emit(CoreEvent::MailboxesChanged { account_id });
        // An undone send puts the message back into Drafts.
        inner.emit(CoreEvent::OutboxChanged { account_id });
    }
    Ok(outcome)
}

/// Reverses one record, noting the accounts and mailboxes it touched. A
/// group is undone member by member; a member that fails is skipped (the
/// others are still restored) and the first failure is returned only if
/// nothing could be restored.
#[allow(clippy::too_many_lines)] // one match over the undo records
fn undo_record(
    store: &mut Store,
    record: UndoRecord,
    accounts: &mut Vec<i64>,
    touched: &mut Vec<i64>,
) -> FfiResult<UndoOutcome> {
    let account_id = match &record {
        UndoRecord::Group(_) => 0,
        UndoRecord::ImapFlags { account_id, .. }
        | UndoRecord::LocalFlags { account_id, .. }
        | UndoRecord::ImapMove { account_id, .. }
        | UndoRecord::LocalMove { account_id, .. }
        | UndoRecord::Send { account_id, .. } => *account_id,
    };
    if let UndoRecord::Group(list) = record {
        let mut total = restored(0, 0);
        let mut first_error = None;
        let mut any = false;
        for member in list {
            // A member that fails is reported as not restorable, never
            // silently counted as done.
            let n = member.message_count();
            match undo_record(store, member, accounts, touched) {
                Ok(o) => {
                    any = true;
                    total.restored += o.restored;
                    total.not_restorable += o.not_restorable;
                }
                Err(e) => {
                    total.not_restorable += n;
                    first_error.get_or_insert(e);
                }
            }
        }
        return match (any, first_error) {
            (false, Some(e)) => Err(e),
            _ => Ok(total),
        };
    }
    accounts.push(account_id);
    let (outcome, mailboxes) = match record {
        UndoRecord::Group(_) => return Err(FfiError::Internal),
        UndoRecord::ImapFlags {
            mailbox_id,
            mailbox,
            uidvalidity,
            uids,
            add,
            remove,
            ..
        } => {
            let n = uids.len() as u64;
            posthutch_imap::queue::enqueue(
                store,
                account_id,
                &Action::SetFlags {
                    mailbox,
                    uidvalidity,
                    uids,
                    add: remove,
                    remove: add,
                },
            )?;
            (restored(n, 0), vec![mailbox_id])
        }
        UndoRecord::LocalFlags {
            mailbox_id, before, ..
        } => {
            for (id, flags) in &before {
                store.set_flags_by_id(*id, *flags)?;
            }
            (restored(before.len() as u64, 0), vec![mailbox_id])
        }
        UndoRecord::ImapMove {
            queue_id,
            action,
            source_mailbox_id,
            destination_mailbox_id,
            source,
            destination,
            messages,
            ..
        } => {
            let all = messages.len() as u64;
            // Match the payload, not just the id: ids are reused once the
            // queue drains (F-003).
            if store.cancel_unstarted_action_matching(queue_id, &action.to_payload())? {
                // Inside the hold: withdrawn before it touched the server.
                posthutch_imap::queue::revert_locally(store, account_id, &action)?;
                (restored(all, 0), vec![source_mailbox_id])
            } else {
                // Already ran (or is running): move back by Message-ID.
                let (with_id, without): (Vec<_>, Vec<_>) =
                    messages.into_iter().partition(|(_, mid)| mid.is_some());
                let ids: Vec<String> = with_id.iter().filter_map(|(_, m)| m.clone()).collect();
                for chunk in ids.chunks(posthutch_imap::queue::MAX_MESSAGE_IDS) {
                    posthutch_imap::queue::enqueue(
                        store,
                        account_id,
                        &Action::MoveByMessageId {
                            mailbox: destination.clone(),
                            message_ids: chunk.to_vec(),
                            destination: source.clone(),
                        },
                    )?;
                }
                let rows: Vec<i64> = with_id.iter().map(|(id, _)| *id).collect();
                store.set_hidden(&rows, false)?;
                (
                    restored(rows.len() as u64, without.len() as u64),
                    vec![source_mailbox_id, destination_mailbox_id],
                )
            }
        }
        UndoRecord::Send { outbox_id, .. } => {
            // Withdrawn only if no attempt started; afterwards the message
            // may be on the wire and is reported as not restorable.
            let withdrawn = store.outbox_cancel_unsent(outbox_id)?;
            (
                restored(u64::from(withdrawn), u64::from(!withdrawn)),
                Vec::new(),
            )
        }
        UndoRecord::LocalMove {
            destination_mailbox_id,
            moves,
            ..
        } => {
            let mut n = 0u64;
            let mut boxes = vec![destination_mailbox_id];
            for (id, from) in &moves {
                if store.move_local_message(*id, *from).is_ok() {
                    n += 1;
                    boxes.push(*from);
                }
            }
            (restored(n, moves.len() as u64 - n), boxes)
        }
    };
    touched.extend(mailboxes);
    Ok(outcome)
}

fn restored(restored: u64, not_restorable: u64) -> UndoOutcome {
    UndoOutcome {
        restored,
        not_restorable,
    }
}

fn inner_is_imap(inner: &Inner, account_id: i64) -> bool {
    lock(&inner.store)
        .account(account_id)
        .ok()
        .flatten()
        .is_some_and(|a| a.kind == AccountKind::Imap)
}
