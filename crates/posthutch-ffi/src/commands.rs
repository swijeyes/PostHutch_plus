//! Pine keymap commands (plan Section 5) over the core's keymap
//! ([`posthutch_core::keymap`]) and destructive-action policy (ADR-0029).
//!
//! Each command that changes mail maps to exactly one typed core operation;
//! the core decides confirmation and undo, for one message or a whole
//! multi-selection alike (`assess_command` / `perform_command`, which fail
//! with `ConfirmationRequired` exactly like `perform_action`). Commands the
//! UI carries out itself (navigation, selection, compose) are reported as
//! such and refused by `perform_command`.

use posthutch_core::keymap::{Category, Command, Entry, Key, Keymap};

use crate::actions::{self, Op};
use crate::api::{lock, Inner};
use crate::error::{FfiError, FfiResult};
use crate::types::{
    ActionAssessment, ActionOutcome, CommandCategory, CommandTarget, FlagCriterion, KeymapCommand,
    KeymapEntry, SelectionCriteria,
};
use crate::validate;

fn to_core(c: KeymapCommand) -> Command {
    match c {
        KeymapCommand::Delete => Command::Delete,
        KeymapCommand::Undelete => Command::Undelete,
        KeymapCommand::Reply => Command::Reply,
        KeymapCommand::Forward => Command::Forward,
        KeymapCommand::Archive => Command::Archive,
        KeymapCommand::SaveToFolder => Command::SaveToFolder,
        KeymapCommand::NextMessage => Command::NextMessage,
        KeymapCommand::PreviousMessage => Command::PreviousMessage,
        KeymapCommand::NextUnread => Command::NextUnread,
        KeymapCommand::PageDown => Command::PageDown,
        KeymapCommand::PageUp => Command::PageUp,
        KeymapCommand::ToggleFlag => Command::ToggleFlag,
        KeymapCommand::SelectByCriteria => Command::SelectByCriteria,
        KeymapCommand::SelectAll => Command::SelectAll,
        KeymapCommand::Expunge => Command::Expunge,
        KeymapCommand::Compose => Command::Compose,
        KeymapCommand::GoToFolder => Command::GoToFolder,
        KeymapCommand::FocusSearch => Command::FocusSearch,
        KeymapCommand::CycleSort => Command::CycleSort,
        KeymapCommand::Zoom => Command::Zoom,
        KeymapCommand::CheatSheet => Command::CheatSheet,
    }
}

fn from_core(c: Command) -> KeymapCommand {
    match c {
        Command::Delete => KeymapCommand::Delete,
        Command::Undelete => KeymapCommand::Undelete,
        Command::Reply => KeymapCommand::Reply,
        Command::Forward => KeymapCommand::Forward,
        Command::Archive => KeymapCommand::Archive,
        Command::SaveToFolder => KeymapCommand::SaveToFolder,
        Command::NextMessage => KeymapCommand::NextMessage,
        Command::PreviousMessage => KeymapCommand::PreviousMessage,
        Command::NextUnread => KeymapCommand::NextUnread,
        Command::PageDown => KeymapCommand::PageDown,
        Command::PageUp => KeymapCommand::PageUp,
        Command::ToggleFlag => KeymapCommand::ToggleFlag,
        Command::SelectByCriteria => KeymapCommand::SelectByCriteria,
        Command::SelectAll => KeymapCommand::SelectAll,
        Command::Expunge => KeymapCommand::Expunge,
        Command::Compose => KeymapCommand::Compose,
        Command::GoToFolder => KeymapCommand::GoToFolder,
        Command::FocusSearch => KeymapCommand::FocusSearch,
        Command::CycleSort => KeymapCommand::CycleSort,
        Command::Zoom => KeymapCommand::Zoom,
        Command::CheatSheet => KeymapCommand::CheatSheet,
    }
}

fn category(c: Category) -> CommandCategory {
    match c {
        Category::Destructive => CommandCategory::Destructive,
        Category::Flags => CommandCategory::Flags,
        Category::Compose => CommandCategory::Compose,
        Category::Navigation => CommandCategory::Navigation,
        Category::Selection => CommandCategory::Selection,
        Category::View => CommandCategory::View,
    }
}

/// Whether `perform_command` carries the command out.
fn is_core_action(c: Command) -> bool {
    matches!(
        c,
        Command::Delete
            | Command::Undelete
            | Command::Archive
            | Command::SaveToFolder
            | Command::ToggleFlag
            | Command::Expunge
    )
}

fn entry(e: &Entry) -> KeymapEntry {
    KeymapEntry {
        command: from_core(e.info.command),
        id: e.info.id.to_owned(),
        title: e.info.title.to_owned(),
        description: e.info.description.to_owned(),
        category: category(e.info.category),
        keys: e.keys.iter().map(ToString::to_string).collect(),
        acts_on_selection: e.info.acts_on_selection,
        pine_purist_only: e.info.purist_only,
        core_action: is_core_action(e.info.command),
    }
}

/// The active keymap as cheat-sheet rows.
pub(crate) fn keymap(inner: &Inner) -> Vec<KeymapEntry> {
    lock(&inner.keymap).entries().iter().map(entry).collect()
}

/// Replaces the active keymap with the defaults plus `text`'s overrides.
/// A bad file is rejected whole and the active keymap stays.
pub(crate) fn load_keymap(inner: &Inner, text: &str) -> FfiResult<Vec<KeymapEntry>> {
    let map =
        Keymap::with_overrides(text).map_err(|e| FfiError::invalid(&format!("keymap ({e})")))?;
    *lock(&inner.keymap) = map;
    Ok(keymap(inner))
}

/// Restores the default keymap.
pub(crate) fn reset_keymap(inner: &Inner) -> Vec<KeymapEntry> {
    *lock(&inner.keymap) = Keymap::default();
    keymap(inner)
}

/// The command a key press means (case-insensitive), if any. `key` is the
/// typed character or a named key (`Tab`, `Space`, `Up`, `Down`).
pub(crate) fn resolve_key(inner: &Inner, key: &str) -> Option<KeymapCommand> {
    let key = Key::parse(key)?;
    lock(&inner.keymap).resolve(key).map(from_core)
}

/// Resolves a command and its target into one core operation and the
/// message ids it acts on.
fn resolve(
    inner: &Inner,
    command: KeymapCommand,
    target: &CommandTarget,
) -> FfiResult<(Op, Vec<i64>)> {
    let command = to_core(command);
    match (command, target) {
        (Command::Expunge, CommandTarget::Mailbox { mailbox_id }) => {
            let mailbox_id = validate::id("mailbox_id", *mailbox_id)?;
            let store = lock(&inner.store);
            store
                .mailbox(mailbox_id)?
                .ok_or_else(|| FfiError::not_found("mailbox"))?;
            Ok((Op::Expunge, store.deleted_message_ids(mailbox_id)?))
        }
        (Command::Expunge, CommandTarget::Messages { .. }) => {
            Err(FfiError::invalid("target (expunge acts on a mailbox)"))
        }
        (c, CommandTarget::Messages { ids }) if is_core_action(c) => {
            let ids = validate::message_ids(ids)?;
            let op = match c {
                Command::Delete => Op::Delete,
                Command::Undelete => Op::Undelete,
                Command::Archive => Op::Archive,
                Command::SaveToFolder => Op::Move,
                // Pine `*`: flag them, or unflag when every one is flagged.
                _ => {
                    let store = lock(&inner.store);
                    let mut all_flagged = true;
                    for id in &ids {
                        let d = store
                            .message_detail(*id)?
                            .ok_or_else(|| FfiError::not_found("message"))?;
                        all_flagged &= d.flags.flagged;
                    }
                    if all_flagged {
                        Op::Unflag
                    } else {
                        Op::Flag
                    }
                }
            };
            Ok((op, ids))
        }
        (c, CommandTarget::Mailbox { .. }) if is_core_action(c) => {
            Err(FfiError::invalid("target (command acts on messages)"))
        }
        _ => Err(FfiError::invalid("command (handled by the UI)")),
    }
}

pub(crate) fn assess_command(
    inner: &Inner,
    command: KeymapCommand,
    target: &CommandTarget,
    destination_mailbox_id: Option<i64>,
) -> FfiResult<ActionAssessment> {
    let (op, ids) = resolve(inner, command, target)?;
    if ids.is_empty() {
        return Err(FfiError::invalid("nothing to expunge"));
    }
    actions::assess(inner, op, &ids, destination_mailbox_id)
}

pub(crate) fn perform_command(
    inner: &Inner,
    command: KeymapCommand,
    target: &CommandTarget,
    destination_mailbox_id: Option<i64>,
    user_confirmed: bool,
) -> FfiResult<ActionOutcome> {
    let (op, ids) = resolve(inner, command, target)?;
    if ids.is_empty() {
        // Expunge with nothing marked deleted: nothing happens.
        return Ok(ActionOutcome {
            affected: 0,
            undo_token: None,
        });
    }
    actions::perform(
        inner,
        op,
        &ids,
        destination_mailbox_id,
        user_confirmed,
        true,
    )
}

/// Longest text criterion (bytes).
const MAX_CRITERION_BYTES: usize = 256;

fn criterion_text<'a>(field: &str, v: Option<&'a str>) -> FfiResult<Option<&'a str>> {
    match v {
        Some("") => Ok(None),
        Some(t) if t.len() > MAX_CRITERION_BYTES || t.chars().any(char::is_control) => {
            Err(FfiError::invalid(field))
        }
        other => Ok(other),
    }
}

/// Pine `;`: the ids of the mailbox's messages matching every criterion.
pub(crate) fn select_messages(
    inner: &Inner,
    mailbox_id: i64,
    c: &SelectionCriteria,
) -> FfiResult<Vec<i64>> {
    let mailbox_id = validate::id("mailbox_id", mailbox_id)?;
    let from = criterion_text("from", c.from.as_deref())?;
    let subject = criterion_text("subject", c.subject.as_deref())?;
    if let (Some(a), Some(b)) = (c.since, c.before) {
        if a >= b {
            return Err(FfiError::invalid("since/before"));
        }
    }
    if from.is_none()
        && subject.is_none()
        && c.since.is_none()
        && c.before.is_none()
        && c.flag.is_none()
    {
        return Err(FfiError::invalid("criteria"));
    }
    let store = lock(&inner.store);
    store
        .mailbox(mailbox_id)?
        .ok_or_else(|| FfiError::not_found("mailbox"))?;
    let flag = c.flag.map(|f| match f {
        FlagCriterion::Unread => posthutch_store::FlagCriterion::Unread,
        FlagCriterion::Read => posthutch_store::FlagCriterion::Read,
        FlagCriterion::Flagged => posthutch_store::FlagCriterion::Flagged,
        FlagCriterion::Unflagged => posthutch_store::FlagCriterion::Unflagged,
        FlagCriterion::Answered => posthutch_store::FlagCriterion::Answered,
        FlagCriterion::Deleted => posthutch_store::FlagCriterion::Deleted,
    });
    store
        .select_ids(
            mailbox_id,
            &posthutch_store::Criteria {
                from,
                subject,
                since: c.since,
                before: c.before,
                flag,
            },
            validate::MAX_ACTION_MESSAGES,
        )
        .map_err(|e| match e {
            posthutch_store::StoreError::Invalid(_) => {
                FfiError::invalid("criteria (too many matches)")
            }
            other => other.into(),
        })
}

/// Marks a message read on open, **without** an undo record, so opening a
/// message never becomes the target of Cmd-Z (escalation from the UI agent,
/// ADR-0035).
pub(crate) fn mark_seen(inner: &Inner, message_id: i64) -> FfiResult<()> {
    let message_id = validate::id("message_id", message_id)?;
    actions::perform(inner, Op::MarkRead, &[message_id], None, false, false).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_round_trips() {
        for e in Keymap::default().entries() {
            assert_eq!(to_core(from_core(e.info.command)), e.info.command);
        }
    }
}
