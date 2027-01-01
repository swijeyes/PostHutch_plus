//! IMAP errors.
//!
//! No variant ever carries a credential. Server-supplied text is passed
//! through [`sanitize_server_text`] (control characters removed, length
//! capped) before it is stored in an error, so hostile bytes cannot reach a
//! log or the UI verbatim.

use crate::tls::CertFingerprint;

/// Anything that can go wrong in an IMAP session.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ImapError {
    /// Socket-level failure.
    #[error("network I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// An operation exceeded its timeout. The payload names the phase.
    #[error("timed out during {0}")]
    Timeout(&'static str),

    /// The server closed the connection.
    #[error("connection closed by server")]
    ConnectionClosed,

    /// The server sent `BYE`.
    #[error("server closed the session: {0}")]
    Bye(String),

    /// TLS failure other than certificate trust (handshake, protocol).
    #[error("TLS error: {0}")]
    Tls(String),

    /// The certificate failed system validation (untrusted issuer, expired,
    /// wrong host, ...). `fingerprint` is the presented leaf certificate's
    /// SHA-256 so the UI can offer explicit per-account pinning.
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

    /// STARTTLS was required but not advertised. We never fall back to
    /// plaintext.
    #[error("server does not offer STARTTLS; refusing to continue without TLS")]
    StartTlsUnavailable,

    /// The server refused STARTTLS.
    #[error("server refused STARTTLS: {0}")]
    StartTlsRefused(String),

    /// The server sent bytes after `STARTTLS` OK but before the handshake
    /// (a response-injection attack; CVE-2011-0411 class).
    #[error("server sent data before the TLS handshake (possible injection)")]
    StartTlsInjection,

    /// A plaintext greeting was `PREAUTH`, which would skip STARTTLS.
    #[error("plaintext PREAUTH greeting refused (would bypass TLS)")]
    PlaintextPreauth,

    /// Invalid host name for TLS.
    #[error("invalid server host name")]
    InvalidHost,

    /// A response line exceeded the configured limit.
    #[error("response line longer than {limit} bytes")]
    LineTooLong { limit: usize },

    /// A literal exceeded the configured limit.
    #[error("literal of {size} bytes exceeds the {limit}-byte limit")]
    LiteralTooLarge { size: u64, limit: usize },

    /// A single response (lines + literals) exceeded the configured limit.
    #[error("response larger than {limit} bytes")]
    ResponseTooLarge { limit: usize },

    /// Too many literals in one response.
    #[error("more than {limit} literals in one response")]
    TooManyLiterals { limit: usize },

    /// Too many untagged responses for one command.
    #[error("more than {limit} responses to one command")]
    TooManyResponses { limit: usize },

    /// Parenthesised nesting too deep (e.g. a BODYSTRUCTURE bomb).
    #[error("response nesting deeper than {limit}")]
    TooDeep { limit: usize },

    /// Too many tokens in one response.
    #[error("more than {limit} tokens in one response")]
    TooManyTokens { limit: usize },

    /// The server violated the protocol grammar or state machine. The text
    /// is a fixed description, never echoed server bytes.
    #[error("protocol violation: {0}")]
    Protocol(&'static str),

    /// A command completed with `NO` or `BAD`.
    #[error("server rejected the command ({status}): {text}")]
    CommandFailed { status: &'static str, text: String },

    /// Authentication was refused.
    #[error("authentication failed: {0}")]
    AuthFailed(String),

    /// No mutually supported, permitted authentication mechanism.
    #[error("no supported authentication mechanism offered by the server")]
    NoAuthMechanism,

    /// An argument would be unsafe to place in a command (CR/LF/NUL, bad
    /// characters, too long). The payload names the argument, not its value.
    #[error("invalid argument: {0}")]
    InvalidArgument(&'static str),

    /// The server lacks a required capability.
    #[error("server lacks the {0} capability")]
    MissingCapability(&'static str),

    /// The command needs a selected mailbox.
    #[error("no mailbox selected")]
    NoMailboxSelected,

    /// A message is larger than allowed.
    #[error("message of {size} bytes exceeds the {limit}-byte limit")]
    MessageTooLarge { size: u64, limit: usize },

    /// The mailbox `UIDVALIDITY` no longer matches (queued UIDs are stale).
    #[error("mailbox UIDVALIDITY changed")]
    UidValidityChanged,

    /// Local store failure.
    #[error(transparent)]
    Store(#[from] posthutch_store::StoreError),

    /// Credential/SASL construction failure.
    #[error(transparent)]
    Auth(#[from] posthutch_auth::AuthError),
}

impl ImapError {
    /// Whether retrying on a fresh connection may succeed (network trouble).
    /// Protocol violations, certificate failures, and limit breaches are not
    /// transient: we fail closed rather than hammer a hostile server.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            ImapError::Io(_)
                | ImapError::Timeout(_)
                | ImapError::ConnectionClosed
                | ImapError::Bye(_)
        )
    }
}

/// Convenient result alias.
pub type Result<T> = std::result::Result<T, ImapError>;

/// Maximum characters of server text kept in an error.
const MAX_SERVER_TEXT: usize = 200;

/// Makes server-supplied text safe to keep in an error or show in the UI:
/// invalid UTF-8 replaced, control and bidi-override characters dropped,
/// length capped.
pub(crate) fn sanitize_server_text(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw)
        .chars()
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
        let s = sanitize_server_text(b"bad\r\n\x1b[31mred\x00 \xe2\x80\xaeevil");
        assert_eq!(s, "bad[31mred evil");
        assert_eq!(sanitize_server_text(&[b'a'; 1000]).len(), MAX_SERVER_TEXT);
    }
}
