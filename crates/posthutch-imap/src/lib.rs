//! IMAP client for Posthutch+.
//!
//! SECURITY-SENSITIVE CRATE. Handles TLS (no STARTTLS downgrade), auth, and
//! parsing of hostile server responses with bounded line lengths, literal
//! sizes, and response counts. Only Opus-tier work edits this crate (see
//! `plan/plan_posthutch.md`, Sections 6.1 and 9.2).
//!
//! Layers, bottom up:
//! - [`codec`]: bounded framing ([`Limits`]), a depth/token-bounded value
//!   tokenizer, typed responses ([`parse_response`], a fuzz target), strict
//!   command-argument encoding (CR/LF/NUL rejected), UID sets, modified
//!   UTF-7.
//! - [`tls`]: rustls + platform verifier, TLS 1.2/1.3 only, per-account
//!   fingerprint pinning as the only exception (no global ignore switch).
//! - [`session`]: [`Client`] (connect, mandatory STARTTLS, authenticate) and
//!   [`Session`] (LIST, SELECT/EXAMINE with QRESYNC, SEARCH, FETCH, STORE,
//!   COPY/MOVE, EXPUNGE, APPEND, IDLE, LOGOUT).
//! - [`sync`]: mailbox discovery, header sync, body download, reconnect.
//! - [`queue`]: offline action queue replay over `posthutch-store`.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

pub mod codec;
mod error;
mod limits;
pub mod queue;
pub mod session;
pub mod sync;
pub mod tls;

#[cfg(test)]
mod tests;
/// In-process fake IMAP servers for tests (synthetic data only). Compiled
/// only for this crate's tests or with the `test-server` feature, which only
/// `[dev-dependencies]` may enable (never a shipped build).
#[cfg(any(test, feature = "test-server"))]
pub mod testserver;

pub use codec::response::{
    parse_response, Code, Fetch, Flag, ListEntry, Response, Status, StatusResponse, Untagged,
};
pub use codec::uidset::UidSet;
pub use error::{ImapError, Result};
pub use limits::{Limits, Timeouts};
pub use session::{
    Capabilities, Client, Event, FlagUpdate, IdleOutcome, MailboxInfo, MessageMeta, MoveOutcome,
    QresyncParams, Security, SelectResult, Selected, ServerConfig, Session, StoreOp,
};
pub use tls::{CertFingerprint, TrustPolicy};
