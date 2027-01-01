//! Authentication and secret storage for Posthutch+.
//!
//! SECURITY-SENSITIVE CRATE. Credentials and tokens live only in the OS
//! keychain and in `secrecy`/`zeroize` types in memory; they are never logged
//! or written to SQLite, preferences, argv, or the environment. Implements
//! OAuth2 Authorization Code with PKCE and the SASL mechanisms. Only Opus-tier
//! work edits this crate (see `plan/plan_posthutch.md`, Sections 6 and 9.2).
//!
//! # Contract used by the protocol crates
//!
//! - A protocol client receives a [`Credential`] (built by the caller from a
//!   [`SecretStore`] lookup, or from an OAuth2 token source in Phase 4) and
//!   turns it into SASL bytes with the [`sasl`] helpers. All SASL output is a
//!   [`zeroize::Zeroizing`] buffer, so the secret is wiped when the command
//!   buffer is dropped.
//! - [`Credential`]'s `Debug` never prints a secret (the secret fields are
//!   [`SecretString`], whose `Debug` is redacted).
//! - Every username/token is validated before encoding: NUL, CR, LF (and the
//!   `0x01` separator for the OAuth mechanisms) are rejected, never stripped.
//! - [`tls`] is the one TLS trust layer shared by IMAP, POP3 and SMTP
//!   (server authentication: system trust or an explicit per-account pin).
//! - OAuth2 token *acquisition* (PKCE loopback flow) lands in Phase 4; this
//!   crate already defines the mechanisms that carry the token.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod error;
pub mod sasl;
mod store;
pub mod tls;

pub use error::AuthError;
pub use secrecy::{ExposeSecret, SecretString};
pub use store::{KeychainStore, MemoryStore, SecretId, SecretKind, SecretStore};

/// Which OAuth2 SASL mechanism carries the access token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuth2Mechanism {
    /// Google/Microsoft `XOAUTH2`.
    XOAuth2,
    /// RFC 7628 `OAUTHBEARER`.
    OAuthBearer,
}

impl OAuth2Mechanism {
    /// The SASL mechanism name as advertised in `AUTH=` capabilities.
    #[must_use]
    pub fn sasl_name(self) -> &'static str {
        match self {
            OAuth2Mechanism::XOAuth2 => "XOAUTH2",
            OAuth2Mechanism::OAuthBearer => "OAUTHBEARER",
        }
    }
}

/// A credential ready to authenticate one session.
///
/// `Debug` is safe: secrets are [`SecretString`] and print as `[REDACTED]`.
#[derive(Debug, Clone)]
pub enum Credential {
    /// Username + password, sent only via SASL `PLAIN` (or `LOGIN` command)
    /// over an already-verified TLS channel.
    Password {
        /// Login name (usually the email address).
        username: String,
        /// The password.
        password: SecretString,
    },
    /// An OAuth2 access token (obtained by the Phase 4 PKCE flow).
    OAuth2 {
        /// Login name (the account email address).
        username: String,
        /// Bearer access token.
        access_token: SecretString,
        /// Mechanism to use.
        mechanism: OAuth2Mechanism,
    },
}

impl Credential {
    /// Convenience constructor for a password credential.
    pub fn password(username: impl Into<String>, password: SecretString) -> Self {
        Credential::Password {
            username: username.into(),
            password,
        }
    }

    /// The login name (never secret).
    #[must_use]
    pub fn username(&self) -> &str {
        match self {
            Credential::Password { username, .. } | Credential::OAuth2 { username, .. } => username,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn debug_never_prints_secrets() {
        let c = Credential::password("alice@example.com", SecretString::from("hunter2-pw"));
        let dbg = format!("{c:?}");
        assert!(!dbg.contains("hunter2-pw"), "{dbg}");
        assert!(dbg.contains("alice@example.com"));

        let t = Credential::OAuth2 {
            username: "a@x".into(),
            access_token: SecretString::from("ya29.tok-secret"),
            mechanism: OAuth2Mechanism::XOAuth2,
        };
        assert!(!format!("{t:?}").contains("tok-secret"));
    }
}
