//! Shared, UI-agnostic domain types.
//!
//! These types are produced by the parser (`posthutch-mime`), persisted by the
//! store (`posthutch-store`), and exposed across the FFI. They carry no
//! network or parsing logic themselves.

/// An email address with an optional display name.
///
/// `address` is the raw addr-spec (`local@domain`). The display `name` is
/// decoded (RFC 2047) and may be empty/absent. Neither field is trusted for
/// rendering without the sanitiser's display-name checks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Address {
    /// Decoded display name, if any.
    pub name: Option<String>,
    /// The addr-spec, e.g. `alice@example.com`.
    pub address: String,
}

impl Address {
    /// Creates a bare address with no display name.
    pub fn new(address: impl Into<String>) -> Self {
        Self {
            name: None,
            address: address.into(),
        }
    }

    /// Creates an address with a display name.
    pub fn named(name: impl Into<String>, address: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            address: address.into(),
        }
    }
}

/// The parsed, decoded header fields used for display and threading.
///
/// `date` is Unix seconds (UTC). Threading uses `message_id`, `in_reply_to`,
/// and `references` (JWZ; see `posthutch-core::threading`, added in Phase 6).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Envelope {
    /// `Message-ID` with angle brackets stripped, if present and well-formed.
    pub message_id: Option<String>,
    /// `In-Reply-To` message id (brackets stripped).
    pub in_reply_to: Option<String>,
    /// `References` message ids, in order (brackets stripped).
    pub references: Vec<String>,
    /// `From` addresses.
    pub from: Vec<Address>,
    /// `Reply-To` addresses.
    pub reply_to: Vec<Address>,
    /// `To` addresses.
    pub to: Vec<Address>,
    /// `Cc` addresses.
    pub cc: Vec<Address>,
    /// `Bcc` addresses (rarely present on received mail).
    pub bcc: Vec<Address>,
    /// Decoded `Subject`.
    pub subject: Option<String>,
    /// `Date` as Unix seconds (UTC), if parseable.
    pub date: Option<i64>,
}

/// IMAP-style per-message flags. POP3 maps a subset locally.
///
/// These booleans map 1:1 to RFC 3501 system flags (`\Seen`, `\Answered`,
/// `\Flagged`, `\Draft`, `\Deleted`, plus `$Forwarded`), so a flat set of
/// bools is the faithful representation, not a state machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MessageFlags {
    pub seen: bool,
    pub answered: bool,
    pub flagged: bool,
    pub draft: bool,
    pub deleted: bool,
    pub forwarded: bool,
}
