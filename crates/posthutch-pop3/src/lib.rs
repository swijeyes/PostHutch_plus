//! POP3 client for Posthutch+.
//!
//! SECURITY-SENSITIVE CRATE. A small in-house async client (the protocol is
//! tiny, and the available crates are unmaintained). Refuses TLS downgrade,
//! bounds line lengths and message sizes, and is fuzzed. Only Opus-tier work
//! edits this crate (see `plan/plan_posthutch.md`, Sections 6.2 and 9.2).
//!
//! Layers, bottom up:
//! - [`codec`]: pure, bounded parsers for status lines and listings (the
//!   `fuzz_pop3_response` target).
//! - [`session`]: [`Client`] (implicit TLS or mandatory `STLS`, no
//!   downgrade, injection check; SASL `PLAIN`/`XOAUTH2`/`OAUTHBEARER` or
//!   `USER`/`PASS`, only over TLS) and [`Session`] (`STAT`, `LIST`, `UIDL`,
//!   `RETR`, `TOP`, `DELE`, `RSET`, `QUIT`). TLS trust comes from
//!   [`posthutch_auth::tls`] (system trust or a per-account pin).
//! - [`sync`]: UIDL-tracked download into local folders, the retention
//!   policy, and reconnect with backoff.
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
pub mod session;
pub mod sync;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod testserver;

pub use error::{Pop3Error, Result};
pub use limits::{Limits, Timeouts};
pub use posthutch_auth::tls::{CertFingerprint, TrustPolicy};
pub use session::{Capabilities, Client, Entry, Security, ServerConfig, Session};
pub use sync::{FetchReport, Retention, RetryPolicy};
