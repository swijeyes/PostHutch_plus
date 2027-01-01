//! Resource limits and timeouts. Every byte from the server is hostile:
//! everything that can grow is bounded, and anything over a bound is rejected
//! rather than truncated (plan, Section 9.2).

use std::time::Duration;

/// Hard bounds on what the server may make us buffer or parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Longest response line (excluding literal data), terminator included.
    /// Large enough for a non-ESEARCH `SEARCH` of ~250k UIDs.
    pub max_line_bytes: usize,
    /// Largest single literal.
    pub max_literal_bytes: usize,
    /// Largest complete response (all lines and literals).
    pub max_response_bytes: usize,
    /// Most literals in one response.
    pub max_literals_per_response: usize,
    /// Deepest parenthesised nesting (BODYSTRUCTURE bombs).
    pub max_nesting_depth: usize,
    /// Most tokens (atoms, strings, lists) in one response.
    pub max_tokens_per_response: usize,
    /// Most untagged responses to one command.
    pub max_responses_per_command: usize,
    /// Most unsolicited events buffered between reads by the caller. On
    /// overflow the session flags that a full resync is needed instead of
    /// growing without bound.
    pub max_pending_events: usize,
    /// Most ranges accepted in a server-sent UID set.
    pub max_uid_ranges: usize,
    /// Largest message accepted for `APPEND` or body download.
    pub max_message_bytes: usize,
    /// Longest command line we will send (literals excluded).
    pub max_command_line_bytes: usize,
    /// Most messages accepted in one mailbox (`EXISTS`). Also bounds every
    /// SEARCH result, so a hostile `1:4294967295` cannot turn into millions
    /// of fetch batches.
    pub max_mailbox_messages: u32,
    /// Largest header block parsed during header sync. Bigger blocks (a
    /// hostile sender's multi-megabyte Subject) are stored without parsed
    /// envelope fields instead of failing the mailbox sync.
    pub max_header_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_line_bytes: 2 * 1024 * 1024,
            max_literal_bytes: 64 * 1024 * 1024,
            max_response_bytes: 80 * 1024 * 1024,
            max_literals_per_response: 64,
            max_nesting_depth: 32,
            max_tokens_per_response: 1_000_000,
            max_responses_per_command: 500_000,
            max_pending_events: 10_000,
            max_uid_ranges: 100_000,
            max_message_bytes: 50 * 1024 * 1024,
            max_command_line_bytes: 64 * 1024,
            max_mailbox_messages: 10_000_000,
            max_header_bytes: 1024 * 1024,
        }
    }
}

/// Timeouts for every network phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// TCP connect.
    pub connect: Duration,
    /// TLS handshake.
    pub tls_handshake: Duration,
    /// Any single read or write making no progress.
    pub io: Duration,
    /// A whole command, from send to tagged completion (bounds slow-drip
    /// servers that keep each read just under `io`).
    pub command: Duration,
    /// Longest single IDLE before re-issuing it (RFC 2177 recommends < 29
    /// minutes).
    pub idle: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(30),
            tls_handshake: Duration::from_secs(30),
            io: Duration::from_secs(60),
            command: Duration::from_secs(30 * 60),
            idle: Duration::from_secs(25 * 60),
        }
    }
}
