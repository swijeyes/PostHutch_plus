//! Resource limits and timeouts for SMTP submission. Server replies are
//! hostile input: every reply is bounded in line length, line count and
//! total size, and every phase has a timeout (RFC 5321 §4.5.3.2 values).

use std::time::Duration;

/// Hard bounds on replies and on what we submit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Longest reply line, terminator included (RFC 5321 allows 512; we
    /// tolerate up to this many for verbose EHLO lines).
    pub max_reply_line_bytes: usize,
    /// Most lines in one (multi-line) reply.
    pub max_reply_lines: usize,
    /// Largest message we will submit.
    pub max_message_bytes: usize,
    /// Most envelope recipients per message.
    pub max_recipients: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_reply_line_bytes: 2048,
            max_reply_lines: 128,
            max_message_bytes: 50 * 1024 * 1024,
            max_recipients: 500,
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
    /// One command, from send to complete reply (greeting, EHLO, MAIL,
    /// RCPT, DATA initiation; RFC 5321 suggests 5 minutes).
    pub command: Duration,
    /// Sending the message data and waiting for the final reply (RFC 5321
    /// suggests 10 minutes for the reply to the terminating dot).
    pub data: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(30),
            tls_handshake: Duration::from_secs(30),
            io: Duration::from_secs(60),
            command: Duration::from_secs(5 * 60),
            data: Duration::from_secs(10 * 60),
        }
    }
}
