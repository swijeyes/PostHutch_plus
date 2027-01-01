//! SMTP errors.
//!
//! No variant ever carries a credential. Server-supplied text is passed
//! through [`sanitize_server_text`] before it is stored in an error.

use posthutch_auth::tls::{CertFingerprint, TlsError};

/// Anything that can go wrong submitting mail.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SmtpError {
    /// Socket-level failure.
    #[error("network I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// An operation exceeded its timeout. The payload names the phase.
    #[error("timed out during {0}")]
    Timeout(&'static str),

    /// The server closed the connection.
    #[error("connection closed by server")]
    ConnectionClosed,

    /// TLS failure other than certificate trust.
    #[error("TLS error: {0}")]
    Tls(String),

    /// The certificate failed system validation; `fingerprint` is offered to
    /// the UI for explicit per-account pinning.
    #[error("server certificate rejected: {reason}")]
    UntrustedCertificate {
        reason: String,
        fingerprint: Option<CertFingerprint>,
    },

    /// A pinned account was presented a different certificate.
    #[error("server certificate does not match the pinned fingerprint")]
    PinMismatch {
        expected: CertFingerprint,
        presented: CertFingerprint,
    },

    /// Invalid host name for TLS.
    #[error("invalid server host name")]
    InvalidHost,

    /// `STARTTLS` was required but not advertised. Never falls back to
    /// plaintext.
    #[error("server does not offer STARTTLS; refusing to continue without TLS")]
    StartTlsUnavailable,

    /// The server refused `STARTTLS`.
    #[error("server refused STARTTLS: {0}")]
    StartTlsRefused(String),

    /// Bytes arrived after the `STARTTLS` `220` but before the handshake (a
    /// response-injection attack).
    #[error("server sent data before the TLS handshake (possible injection)")]
    StartTlsInjection,

    /// A reply line exceeded the configured limit.
    #[error("reply line longer than {limit} bytes")]
    LineTooLong { limit: usize },

    /// A multi-line reply had too many lines.
    #[error("reply with more than {limit} lines")]
    ReplyTooLong { limit: usize },

    /// The server violated the protocol grammar. Fixed text, never echoed
    /// server bytes.
    #[error("protocol violation: {0}")]
    Protocol(&'static str),

    /// The server answered with an error reply. `permanent` is true for 5xx.
    #[error("server replied {code}: {text}")]
    Rejected {
        code: u16,
        text: String,
        permanent: bool,
    },

    /// One or more recipients were refused; nothing was sent.
    #[error("{} recipient(s) refused", .0.len())]
    RecipientsRejected(Vec<RecipientError>),

    /// Authentication was refused.
    #[error("authentication failed: {0}")]
    AuthFailed(String),

    /// No mutually supported, permitted authentication mechanism.
    #[error("no supported authentication mechanism offered by the server")]
    NoAuthMechanism,

    /// The server lacks a required extension.
    #[error("server lacks the {0} extension")]
    MissingCapability(&'static str),

    /// The message is larger than allowed (ours or the server's `SIZE`).
    #[error("message of {size} bytes exceeds the {limit}-byte limit")]
    MessageTooLarge { size: u64, limit: u64 },

    /// A value would be unsafe to place in a command or header (CR/LF/NUL,
    /// malformed address, ...). Names the field, never its value.
    #[error("invalid {0}")]
    InvalidArgument(&'static str),

    /// Local store failure.
    #[error(transparent)]
    Store(#[from] posthutch_store::StoreError),

    /// Credential/SASL construction failure.
    #[error(transparent)]
    Auth(#[from] posthutch_auth::AuthError),
}

/// A refused recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipientError {
    pub recipient: String,
    pub code: u16,
    pub text: String,
}

impl SmtpError {
    /// Whether a later retry may succeed: network trouble or a 4xx reply.
    /// Certificate, auth, protocol and limit failures are not transient.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        match self {
            SmtpError::Io(_) | SmtpError::Timeout(_) | SmtpError::ConnectionClosed => true,
            SmtpError::Rejected { permanent, .. } => !permanent,
            SmtpError::RecipientsRejected(r) => r.iter().all(|e| e.code < 500),
            _ => false,
        }
    }

    /// Whether this failure is specific to the message (so the outbox gives
    /// up on it) rather than to the account or connection.
    #[must_use]
    pub fn is_message_fault(&self) -> bool {
        match self {
            SmtpError::Rejected { permanent, .. } => *permanent,
            SmtpError::RecipientsRejected(r) => r.iter().any(|e| e.code >= 500),
            SmtpError::MessageTooLarge { .. }
            | SmtpError::InvalidArgument(_)
            | SmtpError::MissingCapability("8BITMIME") => true,
            _ => false,
        }
    }
}

impl From<TlsError> for SmtpError {
    fn from(e: TlsError) -> Self {
        match e {
            TlsError::InvalidHost => SmtpError::InvalidHost,
            TlsError::Timeout => SmtpError::Timeout("TLS handshake"),
            TlsError::UntrustedCertificate {
                reason,
                fingerprint,
            } => SmtpError::UntrustedCertificate {
                reason,
                fingerprint,
            },
            TlsError::PinMismatch {
                expected,
                presented,
            } => SmtpError::PinMismatch {
                expected,
                presented,
            },
            other => SmtpError::Tls(other.to_string()),
        }
    }
}

/// Convenient result alias.
pub type Result<T> = std::result::Result<T, SmtpError>;

/// Maximum characters of server text kept in an error.
const MAX_SERVER_TEXT: usize = 200;

/// Makes server-supplied text safe to keep in an error or show in the UI.
pub(crate) fn sanitize_server_text(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control() && !is_bidi_control(*c))
        .take(MAX_SERVER_TEXT)
        .collect()
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_text_is_sanitized() {
        assert_eq!(sanitize_server_text("a\u{1b}[31m\u{0}\u{202e}b"), "a[31mb");
        assert_eq!(
            sanitize_server_text(&"x".repeat(999)).len(),
            MAX_SERVER_TEXT
        );
    }

    #[test]
    fn transient_vs_message_faults() {
        let r = |code| SmtpError::Rejected {
            code,
            text: String::new(),
            permanent: code >= 500,
        };
        assert!(r(421).is_transient() && !r(421).is_message_fault());
        assert!(!r(554).is_transient() && r(554).is_message_fault());
        assert!(SmtpError::ConnectionClosed.is_transient());
        assert!(!SmtpError::NoAuthMechanism.is_transient());
        assert!(!SmtpError::NoAuthMechanism.is_message_fault());
    }
}
