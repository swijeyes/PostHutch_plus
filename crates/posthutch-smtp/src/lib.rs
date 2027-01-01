//! SMTP submission for Posthutch+.
//!
//! SECURITY-SENSITIVE CRATE. Requires STARTTLS on 587 or implicit TLS on 465,
//! rejects CR/LF in every header value built from user input (header-injection
//! protection), and drives the retrying outbox. Only Opus-tier work edits this
//! crate (see `plan/plan_posthutch.md`, Sections 6.3 and 9.2).
//!
//! Layers, bottom up:
//! - [`codec`]: bounded, pure reply parsing and EHLO extensions (the
//!   `fuzz_smtp_reply` target); [`address`]: strict address/header-text
//!   validation.
//! - [`session`]: in-house submission client (ADR-0025): implicit TLS or
//!   mandatory STARTTLS with the injection check, shared TLS trust layer
//!   ([`posthutch_auth::tls`], pinning only), AUTH over TLS only, one
//!   transaction at a time, dot-stuffing, timeouts everywhere.
//! - [`compose`]: validated message building with `mail-builder`.
//! - [`outbox`]: persist-first outbox with backoff and once-only Sent copies.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

pub mod address;
pub mod codec;
pub mod compose;
mod error;
mod limits;
pub mod outbox;
pub mod session;

#[cfg(test)]
mod tests;
/// In-process fake submission servers for tests (synthetic data only).
/// Compiled only for this crate's tests or with the `test-server` feature,
/// which only `[dev-dependencies]` may enable (never a shipped build).
#[cfg(any(test, feature = "test-server"))]
pub mod testserver;

pub use compose::{build_draft, Composed, Mailbox, OutgoingAttachment, OutgoingMessage};
pub use error::{RecipientError, Result, SmtpError};
pub use limits::{Limits, Timeouts};
pub use outbox::{OutboxPolicy, OutboxReport, SentCopyPolicy};
pub use posthutch_auth::tls::{CertFingerprint, TrustPolicy};
pub use session::{Accepted, Client, Security, ServerConfig, Session};
