//! TLS for IMAP: the shared trust layer in [`posthutch_auth::tls`] (rustls,
//! TLS 1.2/1.3 only, OS verification or an explicit per-account pin; no
//! "accept invalid" switch). Failures map onto [`ImapError`] variants.

use crate::error::ImapError;

pub(crate) use posthutch_auth::tls::{handshake, server_name};
pub use posthutch_auth::tls::{CertFingerprint, TlsError, TrustPolicy};

impl From<TlsError> for ImapError {
    fn from(e: TlsError) -> Self {
        match e {
            TlsError::InvalidHost => ImapError::InvalidHost,
            TlsError::Timeout => ImapError::Timeout("TLS handshake"),
            TlsError::UntrustedCertificate {
                reason,
                fingerprint,
            } => ImapError::UntrustedCertificate {
                reason,
                fingerprint,
            },
            TlsError::PinMismatch {
                expected,
                presented,
            } => ImapError::PinMismatch {
                expected,
                presented,
            },
            other => ImapError::Tls(other.to_string()),
        }
    }
}
