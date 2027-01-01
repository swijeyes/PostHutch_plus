//! The one error type that crosses the FFI.
//!
//! Variants are typed and carry **no secret and no server- or
//! message-derived free text**: only static field names, counts, and
//! certificate fingerprints (public data the user needs for the pinning
//! decision). Lower-level errors are mapped here, never formatted through.

use posthutch_auth::AuthError;
use posthutch_imap::ImapError;
use posthutch_pop3::Pop3Error;
use posthutch_smtp::SmtpError;
use posthutch_store::StoreError;

/// Why a sync or account operation failed, without any free text. Used both
/// in [`FfiError`] and in sync status events.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FailureKind {
    /// Network trouble (DNS, connect, timeout, dropped connection). Retried
    /// automatically with backoff.
    Network,
    /// The server certificate failed system validation. `fingerprint` is the
    /// presented leaf's SHA-256 (hex) for the explicit per-account pinning
    /// prompt (plan 9.2); `None` if no certificate was presented.
    UntrustedCertificate { fingerprint: Option<String> },
    /// A pinned account was presented a different certificate.
    PinMismatch { presented: String },
    /// STARTTLS was required but missing, refused, or tampered with.
    TlsDowngradeRefused,
    /// Any other TLS failure.
    Tls,
    /// The server rejected the credentials.
    Authentication,
    /// No password is stored for the account.
    MissingPassword,
    /// The server misbehaved or exceeded a limit (fail closed).
    Protocol,
    /// The server refused a command.
    Refused,
    /// The server lacks something we require (e.g. POP3 `UIDL`).
    Unsupported,
    /// Local database or blob store failure.
    Storage,
    /// Keychain access failed.
    Keychain,
    /// Anything else.
    Other,
}

/// Why a folder name was refused (0.5, ADR-0081).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MailboxNameProblem {
    /// Nothing left after trimming spaces.
    Empty,
    /// Longer than 100 characters (or the full server path is too long).
    TooLong,
    /// A control character, or an invisible / direction-changing one.
    ControlCharacter,
    /// The hierarchy separator, `*`, `%`, or a leading `#` / `~`.
    ReservedCharacter,
    /// `.`, `..`, or `INBOX` at the top level.
    ReservedName,
}

/// Why a folder could not be created or deleted (0.5, ADR-0081).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MailboxRefusal {
    /// The typed name is not acceptable.
    InvalidName { problem: MailboxNameProblem },
    /// A folder with this name already exists here.
    AlreadyExists,
    /// The Inbox, a special folder (Drafts, Sent, Trash, Archive, Junk, All
    /// Mail, Flagged), or a built-in local folder of a POP3 account.
    ProtectedFolder,
    /// The folder has subfolders; delete those first.
    HasSubfolders,
    /// Queued changes still refer to this folder; try again after they
    /// reach the server.
    PendingChanges,
    /// POP3 local folders cannot be nested.
    NestingUnsupported,
}

/// Errors returned across the FFI.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    /// A caller-supplied value was rejected at the boundary. `field` names
    /// the field; the value is never echoed.
    #[error("invalid input: {field}")]
    InvalidInput { field: String },
    /// The referenced account, mailbox, message, or part does not exist.
    #[error("not found: {what}")]
    NotFound { what: String },
    /// The action is destructive enough to need the user's confirmation
    /// (`ActionAssessment.requires_confirmation`); call again with
    /// `user_confirmed = true` only after the user confirmed.
    #[error("confirmation required for {count} messages")]
    ConfirmationRequired { count: u64 },
    /// The undo token is unknown, expired, or already used.
    #[error("nothing to undo")]
    UndoUnavailable,
    /// The message body is not stored locally and cannot be fetched (POP3
    /// header-only message, or the message is gone from the server).
    #[error("message body unavailable")]
    BodyUnavailable,
    /// The message exceeds the size limit.
    #[error("message too large")]
    MessageTooLarge,
    /// An operation on an account failed.
    #[error("operation failed: {kind:?}")]
    Failed { kind: FailureKind },
    /// Creating or deleting a folder was refused (0.5).
    #[error("folder refused: {reason:?}")]
    MailboxRefused { reason: MailboxRefusal },
    /// An internal error (including a caught panic). Never carries details.
    #[error("internal error")]
    Internal,
}

impl FfiError {
    pub(crate) fn invalid(field: &str) -> Self {
        FfiError::InvalidInput {
            field: field.to_owned(),
        }
    }

    pub(crate) fn not_found(what: &str) -> Self {
        FfiError::NotFound {
            what: what.to_owned(),
        }
    }

    pub(crate) fn failed(kind: FailureKind) -> Self {
        FfiError::Failed { kind }
    }

    pub(crate) fn mailbox(reason: MailboxRefusal) -> Self {
        FfiError::MailboxRefused { reason }
    }
}

impl From<StoreError> for FfiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Invalid(field) => FfiError::invalid(field),
            _ => FfiError::failed(FailureKind::Storage),
        }
    }
}

impl From<AuthError> for FfiError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::Keychain(_) | AuthError::NotUtf8 => FfiError::failed(FailureKind::Keychain),
            _ => FfiError::invalid("credential"),
        }
    }
}

fn auth_kind(e: &AuthError) -> FailureKind {
    match e {
        AuthError::Keychain(_) | AuthError::NotUtf8 => FailureKind::Keychain,
        _ => FailureKind::Authentication,
    }
}

/// Maps an IMAP error to a [`FailureKind`] (no text carried over).
pub(crate) fn imap_kind(e: &ImapError) -> FailureKind {
    use ImapError as E;
    match e {
        E::Io(_) | E::Timeout(_) | E::ConnectionClosed | E::Bye(_) => FailureKind::Network,
        E::UntrustedCertificate { fingerprint, .. } => FailureKind::UntrustedCertificate {
            fingerprint: fingerprint
                .as_ref()
                .map(posthutch_imap::CertFingerprint::to_hex),
        },
        E::PinMismatch { presented, .. } => FailureKind::PinMismatch {
            presented: presented.to_hex(),
        },
        E::StartTlsUnavailable
        | E::StartTlsRefused(_)
        | E::StartTlsInjection
        | E::PlaintextPreauth => FailureKind::TlsDowngradeRefused,
        E::Tls(_) | E::InvalidHost => FailureKind::Tls,
        E::AuthFailed(_) => FailureKind::Authentication,
        E::NoAuthMechanism | E::MissingCapability(_) => FailureKind::Unsupported,
        E::Store(_) => FailureKind::Storage,
        E::Auth(a) => auth_kind(a),
        E::CommandFailed { .. } => FailureKind::Refused,
        _ => FailureKind::Protocol,
    }
}

/// Maps a POP3 error to a [`FailureKind`] (no text carried over).
pub(crate) fn pop3_kind(e: &Pop3Error) -> FailureKind {
    use Pop3Error as E;
    match e {
        E::Io(_) | E::Timeout(_) | E::ConnectionClosed => FailureKind::Network,
        E::UntrustedCertificate { fingerprint, .. } => FailureKind::UntrustedCertificate {
            fingerprint: fingerprint
                .as_ref()
                .map(posthutch_pop3::CertFingerprint::to_hex),
        },
        E::PinMismatch { presented, .. } => FailureKind::PinMismatch {
            presented: presented.to_hex(),
        },
        E::StlsUnavailable | E::StlsRefused(_) | E::StlsInjection => {
            FailureKind::TlsDowngradeRefused
        }
        E::Tls(_) | E::InvalidHost => FailureKind::Tls,
        E::AuthFailed(_) => FailureKind::Authentication,
        E::NoAuthMechanism | E::MissingCapability(_) => FailureKind::Unsupported,
        E::Store(_) => FailureKind::Storage,
        E::Auth(a) => auth_kind(a),
        E::CommandFailed(_) => FailureKind::Refused,
        _ => FailureKind::Protocol,
    }
}

/// Maps an SMTP error to a [`FailureKind`] (no text carried over).
pub(crate) fn smtp_kind(e: &SmtpError) -> FailureKind {
    use SmtpError as E;
    match e {
        E::Io(_) | E::Timeout(_) | E::ConnectionClosed => FailureKind::Network,
        E::UntrustedCertificate { fingerprint, .. } => FailureKind::UntrustedCertificate {
            fingerprint: fingerprint
                .as_ref()
                .map(posthutch_smtp::CertFingerprint::to_hex),
        },
        E::PinMismatch { presented, .. } => FailureKind::PinMismatch {
            presented: presented.to_hex(),
        },
        E::StartTlsUnavailable | E::StartTlsRefused(_) | E::StartTlsInjection => {
            FailureKind::TlsDowngradeRefused
        }
        E::Tls(_) | E::InvalidHost => FailureKind::Tls,
        E::AuthFailed(_) => FailureKind::Authentication,
        E::NoAuthMechanism | E::MissingCapability(_) => FailureKind::Unsupported,
        E::Store(_) => FailureKind::Storage,
        E::Auth(a) => auth_kind(a),
        E::Rejected { .. } | E::RecipientsRejected(_) | E::MessageTooLarge { .. } => {
            FailureKind::Refused
        }
        _ => FailureKind::Protocol,
    }
}

impl From<SmtpError> for FfiError {
    fn from(e: SmtpError) -> Self {
        match e {
            SmtpError::MessageTooLarge { .. } => FfiError::MessageTooLarge,
            SmtpError::InvalidArgument(field) => FfiError::invalid(field),
            other => FfiError::failed(smtp_kind(&other)),
        }
    }
}

impl From<ImapError> for FfiError {
    fn from(e: ImapError) -> Self {
        match e {
            ImapError::MessageTooLarge { .. } => FfiError::MessageTooLarge,
            ImapError::InvalidArgument(field) => FfiError::invalid(field),
            other => FfiError::failed(imap_kind(&other)),
        }
    }
}

impl From<Pop3Error> for FfiError {
    fn from(e: Pop3Error) -> Self {
        match e {
            Pop3Error::MessageTooLarge { .. } => FfiError::MessageTooLarge,
            Pop3Error::InvalidArgument(field) => FfiError::invalid(field),
            other => FfiError::failed(pop3_kind(&other)),
        }
    }
}

/// Convenient result alias.
pub type FfiResult<T> = Result<T, FfiError>;
