//! Offline actions: user intents persisted to the store's `pending_actions`
//! queue *before* they are attempted, then replayed against the server on
//! reconnect (plan, Section 6.4).
//!
//! Every action that names UIDs also records the mailbox `UIDVALIDITY` it was
//! taken under. If the server's `UIDVALIDITY` changed, the UIDs no longer mean
//! the same messages, so replay drops the action as a conflict instead of
//! touching the wrong mail.
//!
//! Actions are designed to be idempotent on replay: adding/removing a flag
//! twice is a no-op, moving/expunging a UID that is already gone is a no-op,
//! and `Append` carries its `Message-ID` so a replay after an ambiguous
//! failure can first check whether the server already has the message.

use serde::{Deserialize, Serialize};

use crate::MessageFlags;

/// One queued user action. Mailbox names are the server's wire names (the
/// store's `mailboxes.name`), never display names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Add and/or remove flags on messages.
    SetFlags {
        mailbox: String,
        uidvalidity: u32,
        uids: Vec<u32>,
        /// Flags to set (fields that are `true`).
        add: MessageFlags,
        /// Flags to clear (fields that are `true`).
        remove: MessageFlags,
    },
    /// Move messages to another mailbox.
    Move {
        mailbox: String,
        uidvalidity: u32,
        uids: Vec<u32>,
        destination: String,
    },
    /// Mark messages `\Deleted`; with `expunge`, also remove exactly these
    /// UIDs (requires `UIDPLUS`; never a mailbox-wide `EXPUNGE`).
    Delete {
        mailbox: String,
        uidvalidity: u32,
        uids: Vec<u32>,
        expunge: bool,
    },
    /// Move every message in `mailbox` whose `Message-ID` is one of
    /// `message_ids` to `destination`. This is the inverse of a `Move` that
    /// already ran on the server (undo): the moved messages' new UIDs are
    /// unknown, so they are found by Message-ID at replay time. Naturally
    /// idempotent: a replay finds nothing left to move.
    MoveByMessageId {
        mailbox: String,
        /// Message-IDs without angle brackets.
        message_ids: Vec<String>,
        destination: String,
    },
    /// Remove every message in `mailbox` whose `Message-ID` is one of
    /// `message_ids`: flag `\Deleted`, then `UID EXPUNGE` exactly those
    /// UIDs (with `UIDPLUS`; otherwise they stay flagged). Used only for
    /// superseded draft copies, whose Message-IDs are ours (128 random
    /// bits) and never leave the account, so no sender can make a message
    /// match. Idempotent: a replay
    /// finds nothing left.
    DeleteByMessageId {
        mailbox: String,
        /// Message-IDs without angle brackets.
        message_ids: Vec<String>,
    },
    /// Upload a message (e.g. a sent copy or a draft). The bytes live in the
    /// content-addressed blob store under `blob`.
    Append {
        mailbox: String,
        /// Hex SHA-256 blob id of the RFC 5322 message.
        blob: String,
        flags: MessageFlags,
        /// `Message-ID` of the message (no angle brackets), used to detect a
        /// duplicate upload when a previous attempt's outcome is unknown.
        message_id: Option<String>,
    },
}

/// The payload could not be decoded (corrupt or from a newer build).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionDecodeError;

impl std::fmt::Display for ActionDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("queued action payload could not be decoded")
    }
}

impl std::error::Error for ActionDecodeError {}

impl Action {
    /// Short kind label stored in `pending_actions.kind`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Action::SetFlags { .. } => "set_flags",
            Action::Move { .. } => "move",
            Action::Delete { .. } => "delete",
            Action::MoveByMessageId { .. } => "move_by_message_id",
            Action::DeleteByMessageId { .. } => "delete_by_message_id",
            Action::Append { .. } => "append",
        }
    }

    /// The source mailbox this action operates in.
    #[must_use]
    pub fn mailbox(&self) -> &str {
        match self {
            Action::SetFlags { mailbox, .. }
            | Action::Move { mailbox, .. }
            | Action::Delete { mailbox, .. }
            | Action::MoveByMessageId { mailbox, .. }
            | Action::DeleteByMessageId { mailbox, .. }
            | Action::Append { mailbox, .. } => mailbox,
        }
    }

    /// Serialises to the JSON payload stored in `pending_actions.payload`.
    #[must_use]
    pub fn to_payload(&self) -> String {
        // Serialising a plain enum of strings/ints/bools cannot fail; fall
        // back to an empty object (which fails to decode, so replay marks it
        // failed rather than doing something unintended).
        serde_json::to_string(self).unwrap_or_else(|_| String::from("{}"))
    }

    /// Decodes a stored payload.
    pub fn from_payload(payload: &str) -> Result<Self, ActionDecodeError> {
        serde_json::from_str(payload).map_err(|_| ActionDecodeError)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn payload_roundtrip() {
        let a = Action::Move {
            mailbox: "INBOX".into(),
            uidvalidity: 7,
            uids: vec![1, 2, 3],
            destination: "Archive".into(),
        };
        let p = a.to_payload();
        assert_eq!(Action::from_payload(&p).unwrap(), a);
        assert_eq!(a.kind(), "move");
        assert_eq!(a.mailbox(), "INBOX");

        let back = Action::MoveByMessageId {
            mailbox: "Trash".into(),
            message_ids: vec!["a@x".into()],
            destination: "INBOX".into(),
        };
        assert_eq!(Action::from_payload(&back.to_payload()).unwrap(), back);
        assert_eq!(back.kind(), "move_by_message_id");

        let gone = Action::DeleteByMessageId {
            mailbox: "Drafts".into(),
            message_ids: vec!["v1.posthutch@example.com".into()],
        };
        assert_eq!(Action::from_payload(&gone.to_payload()).unwrap(), gone);
        assert_eq!(gone.kind(), "delete_by_message_id");
        assert_eq!(gone.mailbox(), "Drafts");
    }

    #[test]
    fn unknown_or_corrupt_payload_is_an_error() {
        assert!(Action::from_payload("{}").is_err());
        assert!(Action::from_payload("not json").is_err());
        assert!(Action::from_payload(r#"{"type":"nuke_everything"}"#).is_err());
        assert!(Action::from_payload(
            r#"{"type":"move","mailbox":"a","uidvalidity":1,"uids":[],"destination":"b","extra":1}"#
        )
        .is_err());
    }
}
