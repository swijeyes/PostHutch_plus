//! Offline action queue for IMAP accounts, backed by the store's
//! `pending_actions` table (plan, Section 6.4).
//!
//! - [`enqueue`] persists the action first, then applies its optimistic local
//!   effect, so the UI reflects it immediately even offline.
//! - [`replay`] runs pending actions in order on a live session. Each attempt
//!   is recorded *before* it runs. Network errors stop the replay (the action
//!   stays pending for the next reconnect); a server refusal, a `UIDVALIDITY`
//!   conflict, an unreadable payload, or too many attempts park the action as
//!   failed so it is never retried blindly.
//! - Actions are idempotent on replay (see `posthutch_core::actions`); every
//!   `Append` with a `Message-ID` is first looked up in its target mailbox,
//!   so neither an earlier attempt with an unknown outcome nor a provider
//!   that files its own Sent copy can cause a duplicate.

use posthutch_core::{Action, MessageFlags};
use posthutch_store::{BlobId, Store, SyncState};

use crate::codec::uidset::UidSet;
use crate::error::{ImapError, Result};
use crate::session::{Session, StoreOp};
use crate::sync::ensure_selected;

/// Attempts after which an action is parked as failed.
pub const MAX_ATTEMPTS: i64 = 8;

/// What a replay did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReplayReport {
    pub completed: usize,
    pub failed: usize,
}

/// Persists `action` and applies its local effect. Returns the queue id.
pub fn enqueue(store: &mut Store, account_id: i64, action: &Action) -> Result<i64> {
    enqueue_held(store, account_id, action, 0)
}

/// [`enqueue`] with an undo window: the action is not replayed before
/// `not_before` (Unix seconds) and can be withdrawn until its first attempt
/// with [`Store::cancel_unstarted_action`] (the caller then reverses the
/// local effect, see [`revert_locally`]).
pub fn enqueue_held(
    store: &mut Store,
    account_id: i64,
    action: &Action,
    not_before: i64,
) -> Result<i64> {
    if let Action::MoveByMessageId { message_ids, .. }
    | Action::DeleteByMessageId { message_ids, .. } = action
    {
        if message_ids.is_empty() || message_ids.len() > MAX_MESSAGE_IDS {
            return Err(ImapError::InvalidArgument("message-id list size"));
        }
    }
    let id =
        store.enqueue_action_at(account_id, action.kind(), &action.to_payload(), not_before)?;
    apply_locally(store, account_id, action)?;
    Ok(id)
}

/// Most Message-IDs one `MoveByMessageId` may carry (each costs a SEARCH).
pub const MAX_MESSAGE_IDS: usize = 1_000;

/// Reverses the optimistic local effect of `action` after it was withdrawn
/// or refused: rows hidden by a move or expunging delete are shown again.
/// (Flag changes are reversed by the caller with exact previous states.)
pub fn revert_locally(store: &mut Store, account_id: i64, action: &Action) -> Result<()> {
    let Some(row) = store.mailbox_by_name(account_id, action.mailbox())? else {
        return Ok(());
    };
    match action {
        Action::Move { uids, .. }
        | Action::Delete {
            uids,
            expunge: true,
            ..
        } => {
            store.set_hidden_by_uid(row.id, uids, false)?;
        }
        Action::DeleteByMessageId { message_ids, .. } => {
            set_hidden_by_message_id(store, row.id, message_ids, false)?;
        }
        _ => {}
    }
    Ok(())
}

/// Hides or shows the cached rows of a mailbox with these Message-IDs.
fn set_hidden_by_message_id(
    store: &mut Store,
    mailbox_id: i64,
    message_ids: &[String],
    hidden: bool,
) -> Result<()> {
    let mut rows = Vec::new();
    for mid in message_ids {
        rows.extend(store.messages_with_message_id(mailbox_id, mid)?);
    }
    store.set_hidden(&rows, hidden)?;
    Ok(())
}

fn apply_locally(store: &mut Store, account_id: i64, action: &Action) -> Result<()> {
    let Some(row) = store.mailbox_by_name(account_id, action.mailbox())? else {
        return Ok(());
    };
    match action {
        Action::SetFlags {
            uids, add, remove, ..
        } => {
            for &uid in uids {
                if let Some(mut f) = store.flags_by_uid(row.id, uid)? {
                    merge(&mut f, *add, true);
                    merge(&mut f, *remove, false);
                    store.update_flags_by_uid(row.id, uid, f, None)?;
                }
            }
        }
        // Hidden, not deleted: the rows stay cached (so a sync before the
        // server confirms does not re-add them) and come back on undo or
        // when the action is refused. Sync removes them once the server
        // reports them gone.
        Action::Move { uids, .. }
        | Action::Delete {
            uids,
            expunge: true,
            ..
        } => {
            store.set_hidden_by_uid(row.id, uids, true)?;
        }
        Action::Delete {
            uids,
            expunge: false,
            ..
        } => {
            for &uid in uids {
                if let Some(mut f) = store.flags_by_uid(row.id, uid)? {
                    f.deleted = true;
                    store.update_flags_by_uid(row.id, uid, f, None)?;
                }
            }
        }
        // Superseded draft copies disappear at once; sync removes the rows
        // once the server confirms.
        Action::DeleteByMessageId { message_ids, .. } => {
            set_hidden_by_message_id(store, row.id, message_ids, true)?;
        }
        // The inverse move's local effect (showing the original rows again)
        // is applied by the undo caller, which knows those rows.
        Action::MoveByMessageId { .. } | Action::Append { .. } => {}
    }
    Ok(())
}

/// Sets (`value = true`) or clears each flag that is `true` in `which`.
fn merge(f: &mut MessageFlags, which: MessageFlags, value: bool) {
    if which.seen {
        f.seen = value;
    }
    if which.answered {
        f.answered = value;
    }
    if which.flagged {
        f.flagged = value;
    }
    if which.deleted {
        f.deleted = value;
    }
    if which.draft {
        f.draft = value;
    }
    if which.forwarded {
        f.forwarded = value;
    }
}

/// Replays pending actions for `account_id` on `session`.
pub async fn replay(
    session: &mut Session,
    store: &mut Store,
    account_id: i64,
) -> Result<ReplayReport> {
    let mut report = ReplayReport::default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    // Actions still inside their undo window are skipped (they hide the rows
    // they name, so nothing later can depend on them).
    for pending in store.due_pending_actions(account_id, now)? {
        let Ok(action) = Action::from_payload(&pending.payload) else {
            store.fail_action(pending.id, "unreadable action payload")?;
            report.failed += 1;
            continue;
        };
        if pending.attempts >= MAX_ATTEMPTS {
            store.fail_action(pending.id, "too many attempts")?;
            report.failed += 1;
            continue;
        }
        store.begin_action_attempt(pending.id)?;
        match execute(session, store, &action).await {
            Ok(()) => {
                store.complete_action(pending.id)?;
                report.completed += 1;
            }
            Err(ImapError::UidValidityChanged) => {
                park(
                    store,
                    account_id,
                    pending.id,
                    &action,
                    "mailbox UIDVALIDITY changed; action dropped",
                )?;
                report.failed += 1;
            }
            Err(ImapError::CommandFailed { status, text }) => {
                park(
                    store,
                    account_id,
                    pending.id,
                    &action,
                    &format!("server refused ({status}): {text}"),
                )?;
                report.failed += 1;
            }
            Err(ImapError::InvalidArgument(what)) => {
                park(
                    store,
                    account_id,
                    pending.id,
                    &action,
                    &format!("invalid action: {what}"),
                )?;
                report.failed += 1;
            }
            Err(e) => {
                // Network or protocol trouble: keep it pending and stop; the
                // session is not trustworthy for further commands.
                store.note_action_error(pending.id, &e.to_string())?;
                return Err(e);
            }
        }
    }
    Ok(report)
}

/// Parks an action as failed and forces a full resync of its mailbox, so
/// the optimistic local effect applied at enqueue time is reconciled with
/// the server (e.g. a message hidden by a refused move reappears).
fn park(
    store: &mut Store,
    account_id: i64,
    action_id: i64,
    action: &Action,
    reason: &str,
) -> Result<()> {
    store.fail_action(action_id, reason)?;
    // Show rows a refused move/delete had hidden; the resync below then
    // reconciles them with the server.
    revert_locally(store, account_id, action)?;
    if let Some(row) = store.mailbox_by_name(account_id, action.mailbox())? {
        store.set_sync_state(
            row.id,
            &SyncState {
                highestmodseq: None,
                ..row.sync
            },
        )?;
    }
    Ok(())
}

async fn execute(session: &mut Session, store: &mut Store, action: &Action) -> Result<()> {
    match action {
        Action::SetFlags {
            mailbox,
            uidvalidity,
            uids,
            add,
            remove,
        } => {
            ensure_selected(session, mailbox, Some(*uidvalidity)).await?;
            let set = UidSet::from_uids(uids);
            session.uid_store(&set, StoreOp::Add, add).await?;
            session.uid_store(&set, StoreOp::Remove, remove).await
        }
        Action::Move {
            mailbox,
            uidvalidity,
            uids,
            destination,
        } => {
            ensure_selected(session, mailbox, Some(*uidvalidity)).await?;
            session
                .uid_move(&UidSet::from_uids(uids), destination)
                .await
                .map(|_| ())
        }
        Action::Delete {
            mailbox,
            uidvalidity,
            uids,
            expunge,
        } => {
            ensure_selected(session, mailbox, Some(*uidvalidity)).await?;
            let set = UidSet::from_uids(uids);
            let deleted = MessageFlags {
                deleted: true,
                ..MessageFlags::default()
            };
            session.uid_store(&set, StoreOp::Add, &deleted).await?;
            if *expunge && session.capabilities().has("UIDPLUS") {
                session.uid_expunge(&set).await?;
            }
            Ok(())
        }
        Action::MoveByMessageId {
            mailbox,
            message_ids,
            destination,
        } => {
            if message_ids.len() > MAX_MESSAGE_IDS {
                return Err(ImapError::InvalidArgument("message-id list size"));
            }
            // No UIDVALIDITY guard: the messages are identified by
            // Message-ID, not by UID.
            ensure_selected(session, mailbox, None).await?;
            let max_ranges = session.limits().max_uid_ranges;
            let mut uids = UidSet::new();
            for mid in message_ids {
                let found = session.uid_search_message_id(mid).await?;
                uids.union(&found, max_ranges)?;
            }
            if uids.is_empty() {
                return Ok(()); // already moved back (or gone): idempotent
            }
            session.uid_move(&uids, destination).await.map(|_| ())
        }
        Action::DeleteByMessageId {
            mailbox,
            message_ids,
        } => delete_by_message_id(session, mailbox, message_ids).await,
        Action::Append {
            mailbox,
            blob,
            flags,
            message_id,
        } => {
            // Always look for the Message-ID first, not only on retries: a
            // previous attempt's outcome may be unknown, and providers such
            // as Gmail file their own Sent copy on submission. Either way a
            // second APPEND would duplicate the message in Sent.
            if let Some(mid) = message_id {
                ensure_selected(session, mailbox, None).await?;
                if !session.uid_search_message_id(mid).await?.is_empty() {
                    return Ok(()); // already there
                }
            }
            let id = BlobId::from_hex(blob).map_err(|_| ImapError::InvalidArgument("blob id"))?;
            let data = store
                .blobs()
                .get(&id)
                .map_err(|_| ImapError::InvalidArgument("message blob missing"))?;
            session.append(mailbox, flags, data).await.map(|_| ())
        }
    }
}

/// Removes the messages of `mailbox` whose `Message-ID` is exactly one of
/// `message_ids`. `SEARCH HEADER` is a substring match (and a server may
/// match more loosely still), so every hit is re-checked against its parsed
/// `Message-ID` before anything is flagged; only exact matches are removed,
/// and only those UIDs are expunged (never a mailbox-wide `EXPUNGE`).
async fn delete_by_message_id(
    session: &mut Session,
    mailbox: &str,
    message_ids: &[String],
) -> Result<()> {
    if message_ids.len() > MAX_MESSAGE_IDS {
        return Err(ImapError::InvalidArgument("message-id list size"));
    }
    ensure_selected(session, mailbox, None).await?;
    let max_ranges = session.limits().max_uid_ranges;
    let mut found = UidSet::new();
    for mid in message_ids {
        let hits = session.uid_search_message_id(mid).await?;
        found.union(&hits, max_ranges)?;
    }
    if found.is_empty() {
        return Ok(()); // already gone: idempotent
    }
    let mut exact = Vec::new();
    for meta in session.uid_fetch_headers(&found).await? {
        let mut header = meta.header;
        header.extend_from_slice(b"\r\n");
        let parsed = posthutch_mime::parse(&header, &posthutch_mime::ParseOptions::default())
            .ok()
            .and_then(|p| p.envelope.message_id);
        if parsed.is_some_and(|m| message_ids.contains(&m)) {
            exact.push(meta.uid);
        }
    }
    if exact.is_empty() {
        return Ok(());
    }
    let set = UidSet::from_uids(&exact);
    let deleted = MessageFlags {
        deleted: true,
        ..MessageFlags::default()
    };
    session.uid_store(&set, StoreOp::Add, &deleted).await?;
    if session.capabilities().has("UIDPLUS") {
        session.uid_expunge(&set).await?;
    }
    Ok(())
}
