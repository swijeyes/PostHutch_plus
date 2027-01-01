//! POP3 errors.
//!
//! No variant ever carries a credential. Server-supplied text is passed
//! through [`sanitize_server_text`] (control and bidi characters removed,
//! length capped) before it is stored in an error.

use posthutch_auth::tls::{CertFingerprint, TlsError};

/// Anything that can go wrong in a POP3 session.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Pop3Error {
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

    /// `STLS` was required but not advertised in `CAPA`. Never falls back
    /// to plaintext.
    #[error("server does not offer STLS; refusing to continue without TLS")]
    StlsUnavailable,

    /// The server refused `STLS`.
    #[error("server refused STLS: {0}")]
    StlsRefused(String),

    /// Bytes arrived after the `STLS` `+OK` but before the handshake (a
    /// response-injection attack).
    #[error("server sent data before the TLS handshake (possible injection)")]
    StlsInjection,

    /// A line exceeded the configured limit.
    #[error("response line longer than {limit} bytes")]
    LineTooLong { limit: usize },

    /// A listing had more entries than allowed.
    #[error("more than {limit} entries in one response")]
    TooManyEntries { limit: usize },

    /// A message is larger than allowed.
    #[error("message of {size} bytes exceeds the {limit}-byte limit")]
    MessageTooLarge { size: u64, limit: usize },

    /// The server violated the protocol grammar. Fixed text, never echoed
    /// server bytes.
    #[error("protocol violation: {0}")]
    Protocol(&'static str),

    /// A command was answered with `-ERR`.
    #[error("server rejected the command: {0}")]
    CommandFailed(String),

    /// Authentication was refused.
    #[error("authentication failed: {0}")]
    AuthFailed(String),

    /// No mutually supported, permitted authentication mechanism.
    #[error("no supported authentication mechanism offered by the server")]
    NoAuthMechanism,

    /// The server lacks a required capability (e.g. `UIDL`).
    #[error("server lacks the {0} capability")]
    MissingCapability(&'static str),

    /// An argument would be unsafe to place in a command. Names the
    /// argument, never its value.
    #[error("invalid argument: {0}")]
    InvalidArgument(&'static str),

    /// Local store failure.
    #[error(transparent)]
    Store(#[from] posthutch_store::StoreError),

    /// Credential/SASL construction failure.
    #[error(transparent)]
    Auth(#[from] posthutch_auth::AuthError),
}

impl Pop3Error {
    /// Whether retrying on a fresh connection may succeed. Protocol
    /// violations, certificate failures, and limit breaches are not
    /// transient: we fail closed rather than hammer a hostile server.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Pop3Error::Io(_) | Pop3Error::Timeout(_) | Pop3Error::ConnectionClosed
        )
    }
}

impl From<TlsError> for Pop3Error {
    fn from(e: TlsError) -> Self {
        match e {
            TlsError::InvalidHost => Pop3Error::InvalidHost,
            TlsError::Timeout => Pop3Error::Timeout("TLS handshake"),
            TlsError::UntrustedCertificate {
                reason,
                fingerprint,
            } => Pop3Error::UntrustedCertificate {
                reason,
                fingerprint,
            },
            TlsError::PinMismatch {
                expected,
                presented,
            } => Pop3Error::PinMismatch {
                expected,
                presented,
            },
            other => Pop3Error::Tls(other.to_string()),
        }
    }
}

/// Convenient result alias.
pub type Result<T> = std::result::Result<T, Pop3Error>;

/// Maximum characters of server text kept in an error.
const MAX_SERVER_TEXT: usize = 200;

/// Makes server-supplied text safe to keep in an error or show in the UI.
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
        let s = sanitize_server_text(b"-ERR\r\n\x1b[31m\x00 \xe2\x80\xaeevil");
        assert_eq!(s, "-ERR[31m evil");
        assert_eq!(sanitize_server_text(&[b'a'; 1000]).len(), MAX_SERVER_TEXT);
    }
}
