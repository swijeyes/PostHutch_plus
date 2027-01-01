//! Serde DTO mirrors of `posthutch-ffi` types for JSON transport across the C ABI.

use posthutch_ffi as ffi;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AccountKindDto {
    Imap,
    Pop3,
}

impl From<AccountKindDto> for ffi::AccountKind {
    fn from(v: AccountKindDto) -> Self {
        match v {
            AccountKindDto::Imap => Self::Imap,
            AccountKindDto::Pop3 => Self::Pop3,
        }
    }
}

impl From<ffi::AccountKind> for AccountKindDto {
    fn from(v: ffi::AccountKind) -> Self {
        match v {
            ffi::AccountKind::Imap => Self::Imap,
            ffi::AccountKind::Pop3 => Self::Pop3,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ConnectionSecurityDto {
    ImplicitTls,
    StartTls,
}

impl From<ConnectionSecurityDto> for ffi::ConnectionSecurity {
    fn from(v: ConnectionSecurityDto) -> Self {
        match v {
            ConnectionSecurityDto::ImplicitTls => Self::ImplicitTls,
            ConnectionSecurityDto::StartTls => Self::StartTls,
        }
    }
}

impl From<ffi::ConnectionSecurity> for ConnectionSecurityDto {
    fn from(v: ffi::ConnectionSecurity) -> Self {
        match v {
            ffi::ConnectionSecurity::ImplicitTls => Self::ImplicitTls,
            ffi::ConnectionSecurity::StartTls => Self::StartTls,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ServerSettingsDto {
    pub host: String,
    pub port: u16,
    pub security: ConnectionSecurityDto,
    pub username: String,
    #[serde(default)]
    pub pinned_cert_sha256: Option<String>,
}

impl From<ServerSettingsDto> for ffi::ServerSettings {
    fn from(v: ServerSettingsDto) -> Self {
        Self {
            host: v.host,
            port: v.port,
            security: v.security.into(),
            username: v.username,
            pinned_cert_sha256: v.pinned_cert_sha256,
        }
    }
}

impl From<ffi::ServerSettings> for ServerSettingsDto {
    fn from(v: ffi::ServerSettings) -> Self {
        Self {
            host: v.host,
            port: v.port,
            security: v.security.into(),
            username: v.username,
            pinned_cert_sha256: v.pinned_cert_sha256,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Pop3RetentionDto {
    DeleteImmediately,
    DeleteAfterDays { days: u32 },
    Never,
}

impl From<Pop3RetentionDto> for ffi::Pop3Retention {
    fn from(v: Pop3RetentionDto) -> Self {
        match v {
            Pop3RetentionDto::DeleteImmediately => Self::DeleteImmediately,
            Pop3RetentionDto::DeleteAfterDays { days } => Self::DeleteAfterDays { days },
            Pop3RetentionDto::Never => Self::Never,
        }
    }
}

impl From<ffi::Pop3Retention> for Pop3RetentionDto {
    fn from(v: ffi::Pop3Retention) -> Self {
        match v {
            ffi::Pop3Retention::DeleteImmediately => Self::DeleteImmediately,
            ffi::Pop3Retention::DeleteAfterDays { days } => Self::DeleteAfterDays { days },
            ffi::Pop3Retention::Never => Self::Never,
        }
    }
}

fn default_sync_interval_secs() -> u32 {
    ffi::DEFAULT_SYNC_INTERVAL_SECS
}

fn default_imap_push() -> bool {
    ffi::DEFAULT_IMAP_PUSH
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AccountConfigDto {
    pub kind: AccountKindDto,
    pub email: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub account_name: Option<String>,
    pub incoming: ServerSettingsDto,
    #[serde(default)]
    pub smtp: Option<ServerSettingsDto>,
    pub pop3_retention: Pop3RetentionDto,
    #[serde(default = "default_sync_interval_secs")]
    pub sync_interval_secs: u32,
    #[serde(default = "default_imap_push")]
    pub imap_push: bool,
}

impl From<AccountConfigDto> for ffi::AccountConfig {
    fn from(v: AccountConfigDto) -> Self {
        Self {
            kind: v.kind.into(),
            email: v.email,
            display_name: v.display_name,
            account_name: v.account_name,
            incoming: v.incoming.into(),
            smtp: v.smtp.map(Into::into),
            pop3_retention: v.pop3_retention.into(),
            sync_interval_secs: v.sync_interval_secs,
            imap_push: v.imap_push,
        }
    }
}

impl From<ffi::AccountConfig> for AccountConfigDto {
    fn from(v: ffi::AccountConfig) -> Self {
        Self {
            kind: v.kind.into(),
            email: v.email,
            display_name: v.display_name,
            account_name: v.account_name,
            incoming: v.incoming.into(),
            smtp: v.smtp.map(Into::into),
            pop3_retention: v.pop3_retention.into(),
            sync_interval_secs: v.sync_interval_secs,
            imap_push: v.imap_push,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct AccountInfoDto {
    pub id: i64,
    pub config: AccountConfigDto,
}

impl From<ffi::AccountInfo> for AccountInfoDto {
    fn from(v: ffi::AccountInfo) -> Self {
        Self {
            id: v.id,
            config: v.config.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MailboxRoleDto {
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

impl From<ffi::MailboxRole> for MailboxRoleDto {
    fn from(v: ffi::MailboxRole) -> Self {
        match v {
            ffi::MailboxRole::Inbox => Self::Inbox,
            ffi::MailboxRole::Drafts => Self::Drafts,
            ffi::MailboxRole::Sent => Self::Sent,
            ffi::MailboxRole::Archive => Self::Archive,
            ffi::MailboxRole::Junk => Self::Junk,
            ffi::MailboxRole::Trash => Self::Trash,
            ffi::MailboxRole::All => Self::All,
            ffi::MailboxRole::Flagged => Self::Flagged,
            ffi::MailboxRole::Other => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct MailboxInfoDto {
    pub id: i64,
    pub account_id: i64,
    pub name: String,
    pub path: Vec<String>,
    pub role: MailboxRoleDto,
    pub total: u64,
    pub unread: u64,
    pub size_bytes: u64,
    pub deleted: u64,
}

impl From<ffi::MailboxInfo> for MailboxInfoDto {
    fn from(v: ffi::MailboxInfo) -> Self {
        Self {
            id: v.id,
            account_id: v.account_id,
            name: v.name,
            path: v.path,
            role: v.role.into(),
            total: v.total,
            unread: v.unread,
            size_bytes: v.size_bytes,
            deleted: v.deleted,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SmartMailboxKindDto {
    AllInboxes,
    Flagged,
    Unread,
}

impl From<ffi::SmartMailboxKind> for SmartMailboxKindDto {
    fn from(v: ffi::SmartMailboxKind) -> Self {
        match v {
            ffi::SmartMailboxKind::AllInboxes => Self::AllInboxes,
            ffi::SmartMailboxKind::Flagged => Self::Flagged,
            ffi::SmartMailboxKind::Unread => Self::Unread,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SmartMailboxKindIn {
    AllInboxes,
    Flagged,
    Unread,
}

impl From<SmartMailboxKindIn> for ffi::SmartMailboxKind {
    fn from(v: SmartMailboxKindIn) -> Self {
        match v {
            SmartMailboxKindIn::AllInboxes => Self::AllInboxes,
            SmartMailboxKindIn::Flagged => Self::Flagged,
            SmartMailboxKindIn::Unread => Self::Unread,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SmartMailboxInfoDto {
    pub kind: SmartMailboxKindDto,
    pub total: u64,
    pub unread: u64,
}

impl From<ffi::SmartMailboxInfo> for SmartMailboxInfoDto {
    fn from(v: ffi::SmartMailboxInfo) -> Self {
        Self {
            kind: v.kind.into(),
            total: v.total,
            unread: v.unread,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SortOrderDto {
    DateDescending,
    DateAscending,
    FromAscending,
    FromDescending,
    SubjectAscending,
    SubjectDescending,
    SizeAscending,
    SizeDescending,
}

impl From<SortOrderDto> for ffi::SortOrder {
    fn from(v: SortOrderDto) -> Self {
        match v {
            SortOrderDto::DateDescending => Self::DateDescending,
            SortOrderDto::DateAscending => Self::DateAscending,
            SortOrderDto::FromAscending => Self::FromAscending,
            SortOrderDto::FromDescending => Self::FromDescending,
            SortOrderDto::SubjectAscending => Self::SubjectAscending,
            SortOrderDto::SubjectDescending => Self::SubjectDescending,
            SortOrderDto::SizeAscending => Self::SizeAscending,
            SortOrderDto::SizeDescending => Self::SizeDescending,
        }
    }
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize)]
pub(crate) struct FlagsDto {
    pub seen: bool,
    pub answered: bool,
    pub flagged: bool,
    pub draft: bool,
    pub deleted: bool,
    pub forwarded: bool,
}

impl From<ffi::Flags> for FlagsDto {
    fn from(v: ffi::Flags) -> Self {
        Self {
            seen: v.seen,
            answered: v.answered,
            flagged: v.flagged,
            draft: v.draft,
            deleted: v.deleted,
            forwarded: v.forwarded,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct MessageSummaryDto {
    pub id: i64,
    pub subject: String,
    pub from_name: Option<String>,
    pub from_address: Option<String>,
    pub date: Option<i64>,
    pub size: u64,
    pub flags: FlagsDto,
    pub body_cached: bool,
    pub to: Option<String>,
    pub has_attachments: bool,
}

impl From<ffi::MessageSummary> for MessageSummaryDto {
    fn from(v: ffi::MessageSummary) -> Self {
        Self {
            id: v.id,
            subject: v.subject,
            from_name: v.from_name,
            from_address: v.from_address,
            date: v.date,
            size: v.size,
            flags: v.flags.into(),
            body_cached: v.body_cached,
            to: v.to,
            has_attachments: v.has_attachments,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SearchHitDto {
    pub summary: MessageSummaryDto,
    pub mailbox_id: i64,
    pub account_id: i64,
}

impl From<ffi::SearchHit> for SearchHitDto {
    fn from(v: ffi::SearchHit) -> Self {
        Self {
            summary: v.summary.into(),
            mailbox_id: v.mailbox_id,
            account_id: v.account_id,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SearchScopeDto {
    Mailbox { mailbox_id: i64 },
    Account { account_id: i64 },
    Everywhere,
}

impl From<SearchScopeDto> for ffi::SearchScope {
    fn from(v: SearchScopeDto) -> Self {
        match v {
            SearchScopeDto::Mailbox { mailbox_id } => Self::Mailbox { mailbox_id },
            SearchScopeDto::Account { account_id } => Self::Account { account_id },
            SearchScopeDto::Everywhere => Self::Everywhere,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct AddressInfoDto {
    pub name: Option<String>,
    pub address: String,
    pub suspicious_name: bool,
}

impl From<ffi::AddressInfo> for AddressInfoDto {
    fn from(v: ffi::AddressInfo) -> Self {
        Self {
            name: v.name,
            address: v.address,
            suspicious_name: v.suspicious_name,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct AttachmentInfoDto {
    pub index: u32,
    pub filename: Option<String>,
    pub content_type: String,
    pub size: u64,
    pub is_inline: bool,
    pub is_risky: bool,
}

impl From<ffi::AttachmentInfo> for AttachmentInfoDto {
    fn from(v: ffi::AttachmentInfo) -> Self {
        let is_risky = posthutch_mime::is_risky_attachment(v.filename.as_deref(), &v.content_type);
        Self {
            index: v.index,
            filename: v.filename,
            content_type: v.content_type,
            size: v.size,
            is_inline: v.is_inline,
            is_risky,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RemoteContentStateDto {
    NoneReferenced,
    Blocked { count: u32 },
    AllowedForMessage,
    AllowedForSender,
}

impl From<ffi::RemoteContentState> for RemoteContentStateDto {
    fn from(v: ffi::RemoteContentState) -> Self {
        match v {
            ffi::RemoteContentState::NoneReferenced => Self::NoneReferenced,
            ffi::RemoteContentState::Blocked { count } => Self::Blocked { count },
            ffi::RemoteContentState::AllowedForMessage => Self::AllowedForMessage,
            ffi::RemoteContentState::AllowedForSender => Self::AllowedForSender,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct MessageBodyDto {
    pub id: i64,
    pub subject: String,
    pub from: Vec<AddressInfoDto>,
    pub to: Vec<AddressInfoDto>,
    pub cc: Vec<AddressInfoDto>,
    pub reply_to: Vec<AddressInfoDto>,
    pub date: Option<i64>,
    pub document_html: String,
    pub is_html: bool,
    pub remote_content: RemoteContentStateDto,
    pub attachments: Vec<AttachmentInfoDto>,
}

impl From<ffi::MessageBody> for MessageBodyDto {
    fn from(v: ffi::MessageBody) -> Self {
        Self {
            id: v.id,
            subject: v.subject,
            from: v.from.into_iter().map(Into::into).collect(),
            to: v.to.into_iter().map(Into::into).collect(),
            cc: v.cc.into_iter().map(Into::into).collect(),
            reply_to: v.reply_to.into_iter().map(Into::into).collect(),
            date: v.date,
            document_html: v.document_html,
            is_html: v.is_html,
            remote_content: v.remote_content.into(),
            attachments: v.attachments.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MessageActionDto {
    MarkRead,
    MarkUnread,
    Flag,
    Unflag,
    Move,
    Archive,
    Delete,
}

impl From<MessageActionDto> for ffi::MessageAction {
    fn from(v: MessageActionDto) -> Self {
        match v {
            MessageActionDto::MarkRead => Self::MarkRead,
            MessageActionDto::MarkUnread => Self::MarkUnread,
            MessageActionDto::Flag => Self::Flag,
            MessageActionDto::Unflag => Self::Unflag,
            MessageActionDto::Move => Self::Move,
            MessageActionDto::Archive => Self::Archive,
            MessageActionDto::Delete => Self::Delete,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct ActionOutcomeDto {
    pub affected: u64,
    pub undo_token: Option<u64>,
}

impl From<ffi::ActionOutcome> for ActionOutcomeDto {
    fn from(v: ffi::ActionOutcome) -> Self {
        Self {
            affected: v.affected,
            undo_token: v.undo_token,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct UndoOutcomeDto {
    pub restored: u64,
    pub not_restorable: u64,
}

impl From<ffi::UndoOutcome> for UndoOutcomeDto {
    fn from(v: ffi::UndoOutcome) -> Self {
        Self {
            restored: v.restored,
            not_restorable: v.not_restorable,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FailureKindDto {
    Network,
    UntrustedCertificate { fingerprint: Option<String> },
    PinMismatch { presented: String },
    TlsDowngradeRefused,
    Tls,
    Authentication,
    MissingPassword,
    Protocol,
    Refused,
    Unsupported,
    Storage,
    Keychain,
    Other,
}

impl From<ffi::FailureKind> for FailureKindDto {
    fn from(v: ffi::FailureKind) -> Self {
        match v {
            ffi::FailureKind::Network => Self::Network,
            ffi::FailureKind::UntrustedCertificate { fingerprint } => {
                Self::UntrustedCertificate { fingerprint }
            }
            ffi::FailureKind::PinMismatch { presented } => Self::PinMismatch { presented },
            ffi::FailureKind::TlsDowngradeRefused => Self::TlsDowngradeRefused,
            ffi::FailureKind::Tls => Self::Tls,
            ffi::FailureKind::Authentication => Self::Authentication,
            ffi::FailureKind::MissingPassword => Self::MissingPassword,
            ffi::FailureKind::Protocol => Self::Protocol,
            ffi::FailureKind::Refused => Self::Refused,
            ffi::FailureKind::Unsupported => Self::Unsupported,
            ffi::FailureKind::Storage => Self::Storage,
            ffi::FailureKind::Keychain => Self::Keychain,
            ffi::FailureKind::Other => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncPhaseDto {
    Stopped,
    Syncing,
    Idle,
    Failed,
}

impl From<ffi::SyncPhase> for SyncPhaseDto {
    fn from(v: ffi::SyncPhase) -> Self {
        match v {
            ffi::SyncPhase::Stopped => Self::Stopped,
            ffi::SyncPhase::Syncing => Self::Syncing,
            ffi::SyncPhase::Idle => Self::Idle,
            ffi::SyncPhase::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SyncStatusDto {
    pub account_id: i64,
    pub phase: SyncPhaseDto,
    pub last_success: Option<i64>,
    pub failure: Option<FailureKindDto>,
    pub pending_actions: u64,
    pub failed_actions: u64,
    pub attempt: u64,
}

impl From<ffi::SyncStatus> for SyncStatusDto {
    fn from(v: ffi::SyncStatus) -> Self {
        Self {
            account_id: v.account_id,
            phase: v.phase.into(),
            last_success: v.last_success,
            failure: v.failure.map(Into::into),
            pending_actions: v.pending_actions,
            failed_actions: v.failed_actions,
            attempt: v.attempt,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct NewMailPreviewDto {
    pub message_id: i64,
    pub from: String,
    pub subject: String,
}

impl From<ffi::NewMailPreview> for NewMailPreviewDto {
    fn from(v: ffi::NewMailPreview) -> Self {
        Self {
            message_id: v.message_id,
            from: v.from,
            subject: v.subject,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum CoreEventDto {
    AccountsChanged,
    MailboxesChanged {
        account_id: i64,
    },
    MessagesChanged {
        mailbox_id: i64,
    },
    SyncStatusChanged {
        status: SyncStatusDto,
    },
    OutboxChanged {
        account_id: i64,
    },
    NewMail {
        account_id: i64,
        mailbox_id: i64,
        count: u64,
        previews: Vec<NewMailPreviewDto>,
    },
    SmartMailboxesChanged,
}

impl From<ffi::CoreEvent> for CoreEventDto {
    fn from(v: ffi::CoreEvent) -> Self {
        match v {
            ffi::CoreEvent::AccountsChanged => Self::AccountsChanged,
            ffi::CoreEvent::MailboxesChanged { account_id } => {
                Self::MailboxesChanged { account_id }
            }
            ffi::CoreEvent::MessagesChanged { mailbox_id } => Self::MessagesChanged { mailbox_id },
            ffi::CoreEvent::SyncStatusChanged { status } => Self::SyncStatusChanged {
                status: status.into(),
            },
            ffi::CoreEvent::OutboxChanged { account_id } => Self::OutboxChanged { account_id },
            ffi::CoreEvent::NewMail {
                account_id,
                mailbox_id,
                count,
                previews,
            } => Self::NewMail {
                account_id,
                mailbox_id,
                count,
                previews: previews.into_iter().map(Into::into).collect(),
            },
            ffi::CoreEvent::SmartMailboxesChanged => Self::SmartMailboxesChanged,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ComposeAddressDto {
    #[serde(default)]
    pub name: Option<String>,
    pub address: String,
}

impl From<ComposeAddressDto> for ffi::ComposeAddress {
    fn from(v: ComposeAddressDto) -> Self {
        Self {
            name: v.name,
            address: v.address,
        }
    }
}

impl From<ffi::ComposeAddress> for ComposeAddressDto {
    fn from(v: ffi::ComposeAddress) -> Self {
        Self {
            name: v.name,
            address: v.address,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AttachmentRefDto {
    pub id: i64,
    pub filename: String,
    pub content_type: String,
    pub size: u64,
    #[serde(default)]
    pub content_id: Option<String>,
}

impl From<AttachmentRefDto> for ffi::AttachmentRef {
    fn from(v: AttachmentRefDto) -> Self {
        Self {
            id: v.id,
            filename: v.filename,
            content_type: v.content_type,
            size: v.size,
            content_id: v.content_id,
        }
    }
}

impl From<ffi::AttachmentRef> for AttachmentRefDto {
    fn from(v: ffi::AttachmentRef) -> Self {
        Self {
            id: v.id,
            filename: v.filename,
            content_type: v.content_type,
            size: v.size,
            content_id: v.content_id,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ComposeDraftDto {
    pub account_id: i64,
    #[serde(default)]
    pub draft_id: Option<i64>,
    #[serde(default)]
    pub to: Vec<ComposeAddressDto>,
    #[serde(default)]
    pub cc: Vec<ComposeAddressDto>,
    #[serde(default)]
    pub bcc: Vec<ComposeAddressDto>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub html_body: Option<String>,
    #[serde(default)]
    pub attachments: Vec<AttachmentRefDto>,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
}

impl From<ComposeDraftDto> for ffi::ComposeDraft {
    fn from(v: ComposeDraftDto) -> Self {
        Self {
            account_id: v.account_id,
            draft_id: v.draft_id,
            to: v.to.into_iter().map(Into::into).collect(),
            cc: v.cc.into_iter().map(Into::into).collect(),
            bcc: v.bcc.into_iter().map(Into::into).collect(),
            subject: v.subject,
            body: v.body,
            html_body: v.html_body,
            attachments: v.attachments.into_iter().map(Into::into).collect(),
            in_reply_to: v.in_reply_to,
            references: v.references,
        }
    }
}

impl From<ffi::ComposeDraft> for ComposeDraftDto {
    fn from(v: ffi::ComposeDraft) -> Self {
        Self {
            account_id: v.account_id,
            draft_id: v.draft_id,
            to: v.to.into_iter().map(Into::into).collect(),
            cc: v.cc.into_iter().map(Into::into).collect(),
            bcc: v.bcc.into_iter().map(Into::into).collect(),
            subject: v.subject,
            body: v.body,
            html_body: v.html_body,
            attachments: v.attachments.into_iter().map(Into::into).collect(),
            in_reply_to: v.in_reply_to,
            references: v.references,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct SendReceiptDto {
    pub outbox_id: i64,
    pub draft_id: i64,
    pub send_at: i64,
    pub undo_token: Option<u64>,
}

impl From<ffi::SendReceipt> for SendReceiptDto {
    fn from(v: ffi::SendReceipt) -> Self {
        Self {
            outbox_id: v.outbox_id,
            draft_id: v.draft_id,
            send_at: v.send_at,
            undo_token: v.undo_token,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OutboxStateDto {
    Queued,
    Sending,
    Sent,
    Failed,
}

impl From<ffi::OutboxState> for OutboxStateDto {
    fn from(v: ffi::OutboxState) -> Self {
        match v {
            ffi::OutboxState::Queued => Self::Queued,
            ffi::OutboxState::Sending => Self::Sending,
            ffi::OutboxState::Sent => Self::Sent,
            ffi::OutboxState::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct OutboxEntryDto {
    pub id: i64,
    pub account_id: i64,
    pub subject: String,
    pub recipient_count: u32,
    pub state: OutboxStateDto,
    pub attempts: u32,
    pub next_attempt_at: i64,
    pub created_at: i64,
    pub sent_at: Option<i64>,
    pub failure: Option<FailureKindDto>,
}

impl From<ffi::OutboxEntry> for OutboxEntryDto {
    fn from(v: ffi::OutboxEntry) -> Self {
        Self {
            id: v.id,
            account_id: v.account_id,
            subject: v.subject,
            recipient_count: v.recipient_count,
            state: v.state.into(),
            attempts: v.attempts,
            next_attempt_at: v.next_attempt_at,
            created_at: v.created_at,
            sent_at: v.sent_at,
            failure: v.failure.map(Into::into),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FilterFieldDto {
    From,
    To,
    Subject,
}

impl From<FilterFieldDto> for ffi::FilterField {
    fn from(v: FilterFieldDto) -> Self {
        match v {
            FilterFieldDto::From => Self::From,
            FilterFieldDto::To => Self::To,
            FilterFieldDto::Subject => Self::Subject,
        }
    }
}

impl From<ffi::FilterField> for FilterFieldDto {
    fn from(v: ffi::FilterField) -> Self {
        match v {
            ffi::FilterField::From => Self::From,
            ffi::FilterField::To => Self::To,
            ffi::FilterField::Subject => Self::Subject,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FilterActionDto {
    Move { mailbox_id: i64 },
    Flag,
    MarkRead,
}

impl From<FilterActionDto> for ffi::FilterAction {
    fn from(v: FilterActionDto) -> Self {
        match v {
            FilterActionDto::Move { mailbox_id } => Self::Move { mailbox_id },
            FilterActionDto::Flag => Self::Flag,
            FilterActionDto::MarkRead => Self::MarkRead,
        }
    }
}

impl From<ffi::FilterAction> for FilterActionDto {
    fn from(v: ffi::FilterAction) -> Self {
        match v {
            ffi::FilterAction::Move { mailbox_id } => Self::Move { mailbox_id },
            ffi::FilterAction::Flag => Self::Flag,
            ffi::FilterAction::MarkRead => Self::MarkRead,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct FilterRuleDto {
    pub enabled: bool,
    pub field: FilterFieldDto,
    pub contains: String,
    #[serde(default)]
    pub action: Option<FilterActionDto>,
}

impl From<FilterRuleDto> for ffi::FilterRule {
    fn from(v: FilterRuleDto) -> Self {
        Self {
            enabled: v.enabled,
            field: v.field.into(),
            contains: v.contains,
            action: v.action.map(Into::into),
        }
    }
}

impl From<ffi::FilterRule> for FilterRuleDto {
    fn from(v: ffi::FilterRule) -> Self {
        Self {
            enabled: v.enabled,
            field: v.field.into(),
            contains: v.contains,
            action: v.action.map(Into::into),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KeymapCommandDto {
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

impl From<ffi::KeymapCommand> for KeymapCommandDto {
    fn from(v: ffi::KeymapCommand) -> Self {
        match v {
            ffi::KeymapCommand::Delete => Self::Delete,
            ffi::KeymapCommand::Undelete => Self::Undelete,
            ffi::KeymapCommand::Reply => Self::Reply,
            ffi::KeymapCommand::Forward => Self::Forward,
            ffi::KeymapCommand::Archive => Self::Archive,
            ffi::KeymapCommand::SaveToFolder => Self::SaveToFolder,
            ffi::KeymapCommand::NextMessage => Self::NextMessage,
            ffi::KeymapCommand::PreviousMessage => Self::PreviousMessage,
            ffi::KeymapCommand::NextUnread => Self::NextUnread,
            ffi::KeymapCommand::PageDown => Self::PageDown,
            ffi::KeymapCommand::PageUp => Self::PageUp,
            ffi::KeymapCommand::ToggleFlag => Self::ToggleFlag,
            ffi::KeymapCommand::SelectByCriteria => Self::SelectByCriteria,
            ffi::KeymapCommand::SelectAll => Self::SelectAll,
            ffi::KeymapCommand::Expunge => Self::Expunge,
            ffi::KeymapCommand::Compose => Self::Compose,
            ffi::KeymapCommand::GoToFolder => Self::GoToFolder,
            ffi::KeymapCommand::FocusSearch => Self::FocusSearch,
            ffi::KeymapCommand::CycleSort => Self::CycleSort,
            ffi::KeymapCommand::Zoom => Self::Zoom,
            ffi::KeymapCommand::CheatSheet => Self::CheatSheet,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CommandCategoryDto {
    Destructive,
    Flags,
    Compose,
    Navigation,
    Selection,
    View,
}

impl From<ffi::CommandCategory> for CommandCategoryDto {
    fn from(v: ffi::CommandCategory) -> Self {
        match v {
            ffi::CommandCategory::Destructive => Self::Destructive,
            ffi::CommandCategory::Flags => Self::Flags,
            ffi::CommandCategory::Compose => Self::Compose,
            ffi::CommandCategory::Navigation => Self::Navigation,
            ffi::CommandCategory::Selection => Self::Selection,
            ffi::CommandCategory::View => Self::View,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct KeymapEntryDto {
    pub command: KeymapCommandDto,
    pub id: String,
    pub title: String,
    pub description: String,
    pub category: CommandCategoryDto,
    pub keys: Vec<String>,
    pub acts_on_selection: bool,
    pub pine_purist_only: bool,
    pub core_action: bool,
}

impl From<ffi::KeymapEntry> for KeymapEntryDto {
    fn from(v: ffi::KeymapEntry) -> Self {
        Self {
            command: v.command.into(),
            id: v.id,
            title: v.title,
            description: v.description,
            category: v.category.into(),
            keys: v.keys,
            acts_on_selection: v.acts_on_selection,
            pine_purist_only: v.pine_purist_only,
            core_action: v.core_action,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScrollerStyleDto {
    Aqua,
    Graphite,
    Flat,
}

impl From<ScrollerStyleDto> for ffi::ScrollerStyle {
    fn from(v: ScrollerStyleDto) -> Self {
        match v {
            ScrollerStyleDto::Aqua => Self::Aqua,
            ScrollerStyleDto::Graphite => Self::Graphite,
            ScrollerStyleDto::Flat => Self::Flat,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScrollerWeightDto {
    Lightest,
    Light,
    Medium,
    Solid,
}

impl From<ScrollerWeightDto> for ffi::ScrollerWeight {
    fn from(v: ScrollerWeightDto) -> Self {
        match v {
            ScrollerWeightDto::Lightest => Self::Lightest,
            ScrollerWeightDto::Light => Self::Light,
            ScrollerWeightDto::Medium => Self::Medium,
            ScrollerWeightDto::Solid => Self::Solid,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScrollerSchemeDto {
    Auto,
    Light,
    Dark,
}

impl From<ScrollerSchemeDto> for ffi::ScrollerScheme {
    fn from(v: ScrollerSchemeDto) -> Self {
        match v {
            ScrollerSchemeDto::Auto => Self::Auto,
            ScrollerSchemeDto::Light => Self::Light,
            ScrollerSchemeDto::Dark => Self::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScrollerArrowsDto {
    Together,
    Split,
}

impl From<ScrollerArrowsDto> for ffi::ScrollerArrows {
    fn from(v: ScrollerArrowsDto) -> Self {
        match v {
            ScrollerArrowsDto::Together => Self::Together,
            ScrollerArrowsDto::Split => Self::Split,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct BodyScrollerDto {
    pub style: ScrollerStyleDto,
    pub weight: ScrollerWeightDto,
    pub scheme: ScrollerSchemeDto,
    pub arrows: ScrollerArrowsDto,
}

impl From<BodyScrollerDto> for ffi::BodyScroller {
    fn from(v: BodyScrollerDto) -> Self {
        Self {
            style: v.style.into(),
            weight: v.weight.into(),
            scheme: v.scheme.into(),
            arrows: v.arrows.into(),
        }
    }
}
