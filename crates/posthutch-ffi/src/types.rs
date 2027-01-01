//! Records and enums that cross the FFI. Plain data only: no secrets, no raw
//! MIME, no raw HTML (bodies arrive as a hardened, sanitised document; see
//! [`crate::webview`]).

use crate::error::FailureKind;

/// Account protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AccountKind {
    Imap,
    Pop3,
}

/// How the connection is secured. There is deliberately no plaintext
/// option (plan 9.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ConnectionSecurity {
    /// TLS from the first byte (IMAP 993, POP3 995, SMTP 465).
    ImplicitTls,
    /// Mandatory STARTTLS/STLS (IMAP 143, POP3 110, SMTP 587); the
    /// connection is aborted if the upgrade is missing or fails.
    StartTls,
}

/// One server endpoint. The password is **not** part of this record: it goes
/// to the keychain through `set_account_password` and never comes back.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerSettings {
    pub host: String,
    pub port: u16,
    pub security: ConnectionSecurity,
    pub username: String,
    /// SHA-256 of the server's leaf certificate (hex), set only after the
    /// user explicitly approved an untrusted certificate. `None` = system
    /// trust (the default and the only global policy).
    pub pinned_cert_sha256: Option<String>,
}

/// POP3 server-side retention (plan 6.2; default leave 14 days).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Pop3Retention {
    DeleteImmediately,
    DeleteAfterDays { days: u32 },
    Never,
}

/// Default automatic sync cadence (2 minutes).
pub const DEFAULT_SYNC_INTERVAL_SECS: u32 = 120;

/// Default IMAP IDLE push setting (enabled for IMAP accounts).
pub const DEFAULT_IMAP_PUSH: bool = true;

/// Everything needed to create or edit an account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountConfig {
    pub kind: AccountKind,
    pub email: String,
    /// The name shown in the From field of mail you send.
    pub display_name: Option<String>,
    /// The account's label in the sidebar and Settings (e.g. "AOL"),
    /// independent of the From name; `None` shows the email address.
    pub account_name: Option<String>,
    /// IMAP or POP3 server.
    pub incoming: ServerSettings,
    /// SMTP submission server (used from Phase 5).
    pub smtp: Option<ServerSettings>,
    /// Ignored for IMAP accounts.
    pub pop3_retention: Pop3Retention,
    /// Automatic background sync interval in seconds (`0` = manual only,
    /// default `120`).
    pub sync_interval_secs: u32,
    /// Use IMAP IDLE push for instant INBOX updates; ignored for POP3.
    pub imap_push: bool,
}

/// An account as stored.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountInfo {
    pub id: i64,
    pub config: AccountConfig,
}

/// What a mailbox is for (IMAP SPECIAL-USE, or the POP3 local folders).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MailboxRole {
    Inbox,
    Drafts,
    Sent,
    Archive,
    Junk,
    Trash,
    All,
    Flagged,
    Other,
}

/// One mailbox for the tree.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MailboxInfo {
    pub id: i64,
    pub account_id: i64,
    /// Display name (decoded, hardened for display).
    pub name: String,
    /// Path components of `name` split on the server's hierarchy delimiter,
    /// for building the tree.
    pub path: Vec<String>,
    pub role: MailboxRole,
    pub total: u64,
    pub unread: u64,
    /// Sum of the visible messages' sizes, in bytes (0.2).
    pub size_bytes: u64,
    /// Visible messages flagged `\\Deleted` (Pine-purist mode) (0.2).
    pub deleted: u64,
}

/// Message flags.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Record)]
pub struct Flags {
    pub seen: bool,
    pub answered: bool,
    pub flagged: bool,
    pub draft: bool,
    pub deleted: bool,
    pub forwarded: bool,
}

impl From<posthutch_core::MessageFlags> for Flags {
    fn from(f: posthutch_core::MessageFlags) -> Self {
        Self {
            seen: f.seen,
            answered: f.answered,
            flagged: f.flagged,
            draft: f.draft,
            deleted: f.deleted,
            forwarded: f.forwarded,
        }
    }
}

/// Sort order of the message list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SortOrder {
    DateDescending,
    DateAscending,
    FromAscending,
    FromDescending,
    SubjectAscending,
    SubjectDescending,
    SizeAscending,
    SizeDescending,
}

impl From<SortOrder> for posthutch_store::ListSort {
    fn from(s: SortOrder) -> Self {
        use posthutch_store::ListSort as L;
        match s {
            SortOrder::DateDescending => L::DateDescending,
            SortOrder::DateAscending => L::DateAscending,
            SortOrder::FromAscending => L::FromAscending,
            SortOrder::FromDescending => L::FromDescending,
            SortOrder::SubjectAscending => L::SubjectAscending,
            SortOrder::SubjectDescending => L::SubjectDescending,
            SortOrder::SizeAscending => L::SizeAscending,
            SortOrder::SizeDescending => L::SizeDescending,
        }
    }
}

/// One row of the message list (all strings hardened for display).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MessageSummary {
    pub id: i64,
    pub subject: String,
    pub from_name: Option<String>,
    pub from_address: Option<String>,
    /// Unix seconds (UTC).
    pub date: Option<i64>,
    pub size: u64,
    pub flags: Flags,
    /// The full body is stored locally (opens without the network).
    pub body_cached: bool,
    /// To/Cc addresses, comma-separated and display-cleaned (0.2).
    pub to: Option<String>,
    /// The message has attachments (0.2; header-based for IMAP until the
    /// body is fetched).
    pub has_attachments: bool,
}

/// A displayed address. `suspicious_name` is set when the display name
/// contains an email address different from the real one (plan 9.3).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AddressInfo {
    pub name: Option<String>,
    pub address: String,
    pub suspicious_name: bool,
}

/// An attachment or inline part (metadata only).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AttachmentInfo {
    /// Index for `attachment_data`.
    pub index: u32,
    /// Sanitised file name (no path separators, controls, or bidi chars).
    pub filename: Option<String>,
    pub content_type: String,
    pub size: u64,
    pub is_inline: bool,
}

/// Remote-content state for the privacy banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RemoteContentState {
    /// The message references no remote content.
    NoneReferenced,
    /// Remote content was blocked (the default); show the banner.
    Blocked { count: u32 },
    /// Allowed for this one render (per-message opt-in).
    AllowedForMessage,
    /// Allowed because the sender is on the user's allow list.
    AllowedForSender,
}

/// A message ready to display. `document_html` is a complete HTML document
/// built only from the sanitised model, with the CSP meta tag first in
/// `<head>`; load it with `loadHTMLString(_:baseURL: nil)` in the hardened
/// WebView. Raw HTML never crosses the FFI.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MessageBody {
    pub id: i64,
    pub subject: String,
    pub from: Vec<AddressInfo>,
    pub to: Vec<AddressInfo>,
    pub cc: Vec<AddressInfo>,
    pub reply_to: Vec<AddressInfo>,
    pub date: Option<i64>,
    pub document_html: String,
    /// Whether the document came from an HTML part (else plain text).
    pub is_html: bool,
    pub remote_content: RemoteContentState,
    pub attachments: Vec<AttachmentInfo>,
}

/// An inline image served to the WebView's `cid:` handler.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InlinePart {
    /// Canonical MIME type from the allow-list (never the sender's string).
    pub mime_type: String,
    pub data: Vec<u8>,
}

/// An attachment's bytes for saving (the Swift side adds the quarantine
/// attribute and never auto-opens).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AttachmentData {
    pub filename: Option<String>,
    pub content_type: String,
    pub data: Vec<u8>,
}

/// User actions on messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MessageAction {
    MarkRead,
    MarkUnread,
    Flag,
    Unflag,
    /// Needs a destination mailbox.
    Move,
    /// To the account's Archive mailbox.
    Archive,
    /// To Trash; permanent when already in Trash.
    Delete,
}

/// How the action will be carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ActionEffect {
    SetFlags,
    Move,
    MoveToTrash,
    MarkDeleted,
    DeletePermanently,
}

/// The core's verdict on an action, for the UI to present (confirmation
/// sheet, undo affordance).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ActionAssessment {
    pub effect: ActionEffect,
    pub count: u64,
    pub destructive: bool,
    pub undoable: bool,
    pub requires_confirmation: bool,
}

/// Result of a performed action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ActionOutcome {
    pub affected: u64,
    /// Redeem with `undo(token)`; `None` when the action cannot be undone.
    pub undo_token: Option<u64>,
}

/// Result of an undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct UndoOutcome {
    pub restored: u64,
    /// Messages that could not be restored (an IMAP move that already ran,
    /// for messages without a Message-ID).
    pub not_restorable: u64,
}

/// Sync phase of an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SyncPhase {
    /// Not started in this session.
    Stopped,
    Syncing,
    Idle,
    /// The last attempt failed; see `SyncStatus.failure`.
    Failed,
}

/// Sync status of one account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncStatus {
    pub account_id: i64,
    pub phase: SyncPhase,
    /// Unix seconds of the last successful sync in this session.
    pub last_success: Option<i64>,
    pub failure: Option<FailureKind>,
    /// Queued actions waiting for the server.
    pub pending_actions: u64,
    /// Queued actions the server refused (parked; not retried).
    pub failed_actions: u64,
    /// Which sync attempt this status describes: counts up from 1 per account
    /// each time a sync starts in this session (0 = none yet). Read it before
    /// `sync_now`; a `Failed` or `Idle` status with a higher number is the
    /// outcome of that request, never an older one (ADR-0049).
    pub attempt: u64,
}

/// Change notifications. Delivered in order on a background thread; hop to
/// the main thread before touching UI.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreEvent {
    AccountsChanged,
    MailboxesChanged {
        account_id: i64,
    },
    MessagesChanged {
        mailbox_id: i64,
    },
    SyncStatusChanged {
        status: SyncStatus,
    },
    /// The account's outbox or saved drafts changed (send, cancel, retry,
    /// attempt outcome, undo, draft saved or discarded): re-read `outbox`
    /// and `list_drafts` instead of polling (ADR-0049).
    OutboxChanged {
        account_id: i64,
    },
    /// New unread mail reached the account's Inbox and stayed there after
    /// filters ran (ADR-0058). `previews` holds up to three of the newest,
    /// display-cleaned. Never sent for mail that was already there when the
    /// account was added.
    NewMail {
        account_id: i64,
        mailbox_id: i64,
        count: u64,
        previews: Vec<NewMailPreview>,
    },
    /// The totals or unread counts of the smart mailboxes may have changed
    /// (messages, mailboxes, roles, or accounts changed): re-read
    /// `smart_mailboxes()`, and the open smart mailbox's window if one is
    /// shown. Sent at most once per batch of changes (0.5, ADR-0080).
    SmartMailboxesChanged,
}

/// A cross-account virtual mailbox (0.5, ADR-0080). Its rows are real
/// messages ([`SearchHit`]: each names its account and mailbox), so every
/// existing action and the body path work on them unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum SmartMailboxKind {
    /// Every account's Inbox.
    AllInboxes,
    /// Flagged mail everywhere except Trash, Junk, and the server's virtual
    /// All Mail / Flagged folders.
    Flagged,
    /// Unread mail everywhere except Trash, Junk, and the server's virtual
    /// All Mail / Flagged folders.
    Unread,
}

impl From<SmartMailboxKind> for posthutch_store::SmartMailbox {
    fn from(k: SmartMailboxKind) -> Self {
        match k {
            SmartMailboxKind::AllInboxes => Self::AllInboxes,
            SmartMailboxKind::Flagged => Self::Flagged,
            SmartMailboxKind::Unread => Self::Unread,
        }
    }
}

/// One smart mailbox for the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmartMailboxInfo {
    pub kind: SmartMailboxKind,
    /// Visible messages in it.
    pub total: u64,
    /// Visible unread messages in it.
    pub unread: u64,
}

/// Which folder plays a special role (ADR-0072): Archive, Trash, or Junk.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpecialFolder {
    pub role: MailboxRole,
    /// The folder now used for the role, if any.
    pub mailbox_id: Option<i64>,
    /// True when the user chose it; false when it comes from the server.
    pub chosen: bool,
    /// The folder the server flags for the role (shown as "Automatic").
    pub server_mailbox_id: Option<i64>,
}

/// One message announced by [`CoreEvent::NewMail`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewMailPreview {
    pub message_id: i64,
    /// `Name <address>`, or the address alone (a display name is never
    /// shown without the address it belongs to).
    pub from: String,
    pub subject: String,
}

// ---- Phase 6: search, threads, filters ---------------------------------

/// Where `search_*` looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SearchScope {
    Mailbox { mailbox_id: i64 },
    Account { account_id: i64 },
    Everywhere,
}

/// A search result and where it lives.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchHit {
    pub summary: MessageSummary,
    pub mailbox_id: i64,
    pub account_id: i64,
}

/// A row of the threaded list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThreadedSummary {
    pub summary: MessageSummary,
    /// Indentation: 0 for a thread's first message.
    pub depth: u32,
    /// Id of the thread's first message.
    pub thread_id: i64,
}

/// The header a filter rule matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FilterField {
    /// Sender name or address.
    From,
    /// Any To or Cc address.
    To,
    Subject,
}

/// What a matching rule does. Filters never delete (ADR-0057).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FilterAction {
    /// To a mailbox of the same account; never Trash or the Inbox.
    Move {
        mailbox_id: i64,
    },
    Flag,
    MarkRead,
}

/// A basic filter: if `field` contains `contains` (case-insensitive, plain
/// text, no patterns), do `action`. Rules run in order on new Inbox mail; the
/// first move wins. `action` is `None` when the rule's folder was deleted (it
/// does nothing until edited); `set_filters` refuses `None`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FilterRule {
    pub enabled: bool,
    pub field: FilterField,
    pub contains: String,
    pub action: Option<FilterAction>,
}

// ---- compose (Phase 5) --------------------------------------------------

/// An address in a draft. On send it must be a strict ASCII
/// `local@domain` (ADR-0026); a saved draft may hold a half-typed one.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ComposeAddress {
    pub name: Option<String>,
    pub address: String,
}

/// An attachment of a draft, staged with `stage_attachment` (or by
/// `forward_draft`). Only `id` is trusted on the way in: the core reloads
/// the name, type, and size it validated when the bytes were staged.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AttachmentRef {
    pub id: i64,
    /// Sanitised file name (no path separators, controls, or bidi chars).
    pub filename: String,
    pub content_type: String,
    pub size: u64,
    /// Optional Content-ID when embedded inline in `html_body` via `cid:`.
    pub content_id: Option<String>,
}

/// What the compose window edits. The sender is always the account's own
/// address (never taken from here). `bcc` goes only into the SMTP envelope,
/// never into a header.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ComposeDraft {
    pub account_id: i64,
    /// The saved draft this edits; `None` until first saved.
    pub draft_id: Option<i64>,
    pub to: Vec<ComposeAddress>,
    pub cc: Vec<ComposeAddress>,
    pub bcc: Vec<ComposeAddress>,
    pub subject: String,
    /// Plain-text body (the signature, if any, is already in it).
    pub body: String,
    /// Optional HTML body (for inline images, media, and rich text).
    pub html_body: Option<String>,
    pub attachments: Vec<AttachmentRef>,
    /// `Message-ID` (no brackets) being replied to; set by `reply_draft`.
    pub in_reply_to: Option<String>,
    /// `References` chain (no brackets); set by `reply_draft`.
    pub references: Vec<String>,
}

/// One row of the drafts list (strings hardened for display).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DraftSummary {
    pub draft_id: i64,
    pub account_id: i64,
    pub subject: String,
    /// Recipients, comma-separated, for display.
    pub recipients: String,
    /// Unix seconds.
    pub updated_at: i64,
}

/// Result of `send_message`. The message is queued and held until
/// `send_at`; until then `cancel_send(outbox_id)` (or `undo(undo_token)`)
/// withdraws it before SMTP sees anything, and the draft comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct SendReceipt {
    pub outbox_id: i64,
    /// The draft the message was sent from (created if it was never saved);
    /// it reappears in `list_drafts` if the send is cancelled or fails.
    pub draft_id: i64,
    /// Unix seconds when the first attempt may start.
    pub send_at: i64,
    pub undo_token: Option<u64>,
}

/// Outbox row state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OutboxState {
    /// Waiting (send-undo hold, or a retry after a transient failure).
    Queued,
    /// An attempt is running (or was cut by a crash; it will be retried).
    Sending,
    Sent,
    /// Given up (refused by the server, or too many attempts). The draft is
    /// back in the drafts list.
    Failed,
}

/// One outbox row (no server text: failures are typed).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OutboxEntry {
    pub id: i64,
    pub account_id: i64,
    pub subject: String,
    pub recipient_count: u32,
    pub state: OutboxState,
    pub attempts: u32,
    /// Unix seconds of the next attempt (queued rows).
    pub next_attempt_at: i64,
    pub created_at: i64,
    pub sent_at: Option<i64>,
    /// Why the last attempt failed, if it did.
    pub failure: Option<FailureKind>,
}

/// Limits and policy constants the UI must show or respect, from the core
/// so the two cannot diverge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct CorePolicy {
    /// Undo records kept (Cmd-Z depth).
    pub undo_depth: u32,
    /// Destructive actions on more than this many messages need a
    /// confirmation.
    pub confirm_above: u32,
    /// Seconds a server-side move/delete stays withdrawable.
    pub undo_hold_secs: u32,
    pub send_undo_default_secs: u32,
    pub send_undo_max_secs: u32,
    pub max_attachment_bytes: u64,
    pub max_total_attachment_bytes: u64,
    pub max_recipients: u32,
    pub max_signature_bytes: u32,
}

// ---- Pine keymap (Phase 5) ----------------------------------------------

/// Every command of the message-list keymap (plan Section 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KeymapCommand {
    Delete,
    Undelete,
    Reply,
    Forward,
    Archive,
    SaveToFolder,
    NextMessage,
    PreviousMessage,
    NextUnread,
    PageDown,
    PageUp,
    ToggleFlag,
    SelectByCriteria,
    SelectAll,
    Expunge,
    Compose,
    GoToFolder,
    FocusSearch,
    CycleSort,
    Zoom,
    CheatSheet,
}

/// Cheat-sheet grouping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CommandCategory {
    Destructive,
    Flags,
    Compose,
    Navigation,
    Selection,
    View,
}

/// One cheat-sheet row: a command and its active keys.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KeymapEntry {
    pub command: KeymapCommand,
    /// Identifier used in `keymap.toml`.
    pub id: String,
    pub title: String,
    pub description: String,
    pub category: CommandCategory,
    /// Display names of the bound keys (`d`, `Tab`, `Space`, `Down`, ...).
    pub keys: Vec<String>,
    /// Acts on the whole multi-selection when there is one.
    pub acts_on_selection: bool,
    /// Only meaningful in Pine-purist mode.
    pub pine_purist_only: bool,
    /// Carried out by `perform_command` (else the UI handles it, e.g.
    /// navigation, or opens compose with `reply_draft`/`forward_draft`).
    pub core_action: bool,
}

/// What a keymap command acts on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CommandTarget {
    /// The selection (or the current row).
    Messages { ids: Vec<i64> },
    /// A whole mailbox (expunge).
    Mailbox { mailbox_id: i64 },
}

/// Which rows the message list shows (Pine `z` zoom).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ListFilter {
    All,
    Unread,
    Flagged,
    UnreadOrFlagged,
}

impl From<ListFilter> for posthutch_store::ListFilter {
    fn from(f: ListFilter) -> Self {
        match f {
            ListFilter::All => posthutch_store::ListFilter::All,
            ListFilter::Unread => posthutch_store::ListFilter::Unread,
            ListFilter::Flagged => posthutch_store::ListFilter::Flagged,
            ListFilter::UnreadOrFlagged => posthutch_store::ListFilter::UnreadOrFlagged,
        }
    }
}

/// A flag condition for Pine `;` selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FlagCriterion {
    Unread,
    Read,
    Flagged,
    Unflagged,
    Answered,
    Deleted,
}

/// Pine `;` selection criteria; every given one must match. `from` and
/// `subject` are case-insensitive substrings (plain text, not patterns).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SelectionCriteria {
    pub from: Option<String>,
    pub subject: Option<String>,
    /// Unix seconds, inclusive.
    pub since: Option<i64>,
    /// Unix seconds, exclusive.
    pub before: Option<i64>,
    pub flag: Option<FlagCriterion>,
}
