//! Resource limits and timeouts. Every byte from the server is hostile:
//! everything that can grow is bounded, and anything over a bound is
//! rejected rather than truncated (plan, Section 9.2).

use std::time::Duration;

/// Hard bounds on what a POP3 server may make us buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Longest status or listing line, terminator included. RFC 1939 allows
    /// 512; we accept up to this many to tolerate verbose servers.
    pub max_status_line_bytes: usize,
    /// Longest single line inside message data (`RETR`/`TOP`).
    pub max_data_line_bytes: usize,
    /// Largest message downloaded with `RETR` (also bounds `TOP`). Bigger
    /// messages are listed header-only via `TOP n 0` instead.
    pub max_message_bytes: usize,
    /// Most entries accepted in a `LIST`/`UIDL` listing or `CAPA` response.
    pub max_listing_entries: usize,
    /// Longest command line we will send.
    pub max_command_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_status_line_bytes: 4096,
            max_data_line_bytes: 4 * 1024 * 1024,
            max_message_bytes: 50 * 1024 * 1024,
            max_listing_entries: 1_000_000,
            max_command_bytes: 16 * 1024,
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
    /// A whole command, from send to the end of its response (bounds
    /// slow-drip servers that keep each read just under `io`).
    pub command: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(30),
            tls_handshake: Duration::from_secs(30),
            io: Duration::from_secs(60),
            command: Duration::from_secs(30 * 60),
        }
    }
}
