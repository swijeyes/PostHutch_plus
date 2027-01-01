//! Bounded, cancel-safe response framing.
//!
//! A *response* is one line, plus — when the line ends in a `{N}` literal
//! marker — `N` raw bytes and the continuation of the line, repeated. The
//! framer validates every bound **before** buffering more: line length,
//! literal size (checked on the declared size, before any allocation),
//! literal count, and total response size. It never truncates; any breach is
//! an error and the connection must be dropped.
//!
//! Cancel safety: all framing state lives in `self` and depends only on the
//! buffered bytes, and the only await point is a single `read_buf`. Dropping
//! a pending [`Framer::read_response`] future (e.g. in an IDLE `select!`)
//! loses no data.

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::error::{ImapError, Result};
use crate::limits::Limits;

/// Bytes requested from the socket per read.
const READ_CHUNK: usize = 16 * 1024;

/// Most decimal digits accepted in a literal length (u64::MAX has 20).
const MAX_LITERAL_DIGITS: usize = 20;

#[derive(Default)]
pub(crate) struct Framer {
    buf: Vec<u8>,
    /// Bytes at the start of `buf` already validated as part of the response
    /// being assembled.
    scan: usize,
    /// Where to resume searching for LF in the current (incomplete) line.
    lf_from: usize,
    /// Literal bytes still expected before the line continues.
    literal_remaining: usize,
    /// Literals seen in the current response.
    literals: usize,
}

/// Never prints buffered bytes (they may be message content).
impl std::fmt::Debug for Framer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Framer")
            .field("buffered", &self.buf.len())
            .finish_non_exhaustive()
    }
}

impl Framer {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Whether any unconsumed bytes are buffered (used to detect STARTTLS
    /// response injection).
    pub(crate) fn has_buffered(&self) -> bool {
        !self.buf.is_empty()
    }

    /// Reads one complete response. Errors on EOF, timeout, or any limit.
    pub(crate) async fn read_response<S: AsyncRead + Unpin>(
        &mut self,
        stream: &mut S,
        limits: &Limits,
        io_timeout: std::time::Duration,
    ) -> Result<Vec<u8>> {
        loop {
            if let Some(end) = self.try_frame(limits)? {
                return Ok(self.take(end));
            }
            self.buf.reserve(READ_CHUNK);
            let n = match tokio::time::timeout(io_timeout, stream.read_buf(&mut self.buf)).await {
                Err(_) => return Err(ImapError::Timeout("read")),
                // A TLS peer vanishing without close_notify is just a closed
                // connection: we never act on a partial response anyway.
                Ok(Err(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Err(ImapError::ConnectionClosed);
                }
                Ok(r) => r?,
            };
            if n == 0 {
                return Err(ImapError::ConnectionClosed);
            }
        }
    }

    /// Advances the framing state over buffered bytes. Returns the length of
    /// a complete response at the front of `buf`, if there is one.
    fn try_frame(&mut self, limits: &Limits) -> Result<Option<usize>> {
        loop {
            if self.literal_remaining > 0 {
                let avail = self.buf.len().saturating_sub(self.scan);
                if avail < self.literal_remaining {
                    self.scan += avail;
                    self.literal_remaining -= avail;
                    self.lf_from = self.scan;
                    return Ok(None);
                }
                self.scan += self.literal_remaining;
                self.literal_remaining = 0;
                self.lf_from = self.scan;
                continue;
            }

            let line_start = self.scan;
            let search = self.buf.get(self.lf_from..).unwrap_or(&[]);
            let Some(rel) = search.iter().position(|&b| b == b'\n') else {
                // Incomplete line: bound it now, before reading more.
                if self.buf.len().saturating_sub(line_start) > limits.max_line_bytes {
                    return Err(ImapError::LineTooLong {
                        limit: limits.max_line_bytes,
                    });
                }
                self.lf_from = self.buf.len();
                return Ok(None);
            };
            let line_end = self.lf_from + rel + 1;
            let line = self.buf.get(line_start..line_end).unwrap_or(&[]);
            if line.len() > limits.max_line_bytes {
                return Err(ImapError::LineTooLong {
                    limit: limits.max_line_bytes,
                });
            }
            if line.contains(&0) {
                return Err(ImapError::Protocol("NUL byte in response line"));
            }
            if line_end > limits.max_response_bytes {
                return Err(ImapError::ResponseTooLarge {
                    limit: limits.max_response_bytes,
                });
            }
            let literal = literal_len(line)?;
            self.scan = line_end;
            self.lf_from = line_end;

            match literal {
                None => return Ok(Some(line_end)),
                Some(size) => {
                    self.literals += 1;
                    if self.literals > limits.max_literals_per_response {
                        return Err(ImapError::TooManyLiterals {
                            limit: limits.max_literals_per_response,
                        });
                    }
                    let n = usize::try_from(size)
                        .ok()
                        .filter(|&n| n <= limits.max_literal_bytes)
                        .ok_or(ImapError::LiteralTooLarge {
                            size,
                            limit: limits.max_literal_bytes,
                        })?;
                    if line_end.saturating_add(n) > limits.max_response_bytes {
                        return Err(ImapError::ResponseTooLarge {
                            limit: limits.max_response_bytes,
                        });
                    }
                    self.literal_remaining = n;
                }
            }
        }
    }

    /// Removes the first `end` bytes (one response) and resets the state.
    fn take(&mut self, end: usize) -> Vec<u8> {
        let rest = self.buf.split_off(end.min(self.buf.len()));
        let response = std::mem::replace(&mut self.buf, rest);
        self.scan = 0;
        self.lf_from = 0;
        self.literal_remaining = 0;
        self.literals = 0;
        response
    }
}

/// If `line` ends with a literal marker `{N}` (or `~{N}`) before its line
/// terminator, returns `N`. Non-synchronising markers (`{N+}`) are a
/// client-only form; a server sending one is a protocol violation.
pub(crate) fn literal_len(line: &[u8]) -> Result<Option<u64>> {
    let body = line.strip_suffix(b"\n").unwrap_or(line);
    let body = body.strip_suffix(b"\r").unwrap_or(body);
    let Some(inner) = body.strip_suffix(b"}") else {
        return Ok(None);
    };
    let Some(open) = inner.iter().rposition(|&b| b == b'{') else {
        return Ok(None);
    };
    let digits = inner.get(open + 1..).unwrap_or(&[]);
    if digits.last() == Some(&b'+') || digits.last() == Some(&b'-') {
        return Err(ImapError::Protocol(
            "server sent a non-synchronising literal",
        ));
    }
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Ok(None);
    }
    if digits.len() > MAX_LITERAL_DIGITS {
        return Err(ImapError::LiteralTooLarge {
            size: u64::MAX,
            limit: 0,
        });
    }
    let mut n: u64 = 0;
    for d in digits {
        n = n
            .checked_mul(10)
            .and_then(|n| n.checked_add(u64::from(d - b'0')))
            .ok_or(ImapError::LiteralTooLarge {
                size: u64::MAX,
                limit: 0,
            })?;
    }
    Ok(Some(n))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use std::time::Duration;

    use tokio::io::AsyncWriteExt;

    use super::*;

    fn small() -> Limits {
        Limits {
            max_line_bytes: 64,
            max_literal_bytes: 32,
            max_response_bytes: 256,
            max_literals_per_response: 3,
            ..Limits::default()
        }
    }

    async fn frame_all(input: &[u8], limits: Limits) -> Vec<Result<Vec<u8>>> {
        let (mut client, mut server) = tokio::io::duplex(1024);
        let data = input.to_vec();
        tokio::spawn(async move {
            // Dribble one byte at a time to exercise resumable scanning.
            for b in data {
                if server.write_all(&[b]).await.is_err() {
                    return;
                }
            }
        });
        let mut f = Framer::new();
        let mut out = Vec::new();
        loop {
            let r = f
                .read_response(&mut client, &limits, Duration::from_secs(5))
                .await;
            let stop = r.is_err();
            out.push(r);
            if stop {
                break;
            }
        }
        out
    }

    #[tokio::test]
    async fn frames_lines_and_literals_byte_by_byte() {
        let out = frame_all(
            b"* OK hi\r\n* 1 FETCH (BODY[] {5}\r\nab\r\nc)\r\nA1 OK done\r\n",
            small(),
        )
        .await;
        assert_eq!(out[0].as_ref().unwrap(), b"* OK hi\r\n");
        assert_eq!(
            out[1].as_ref().unwrap(),
            b"* 1 FETCH (BODY[] {5}\r\nab\r\nc)\r\n"
        );
        assert_eq!(out[2].as_ref().unwrap(), b"A1 OK done\r\n");
        assert!(matches!(out[3], Err(ImapError::ConnectionClosed)));
    }

    #[tokio::test]
    async fn endless_line_is_rejected_with_bounded_buffer() {
        let input = vec![b'a'; 10_000];
        let out = frame_all(&input, small()).await;
        assert!(matches!(out[0], Err(ImapError::LineTooLong { limit: 64 })));
    }

    #[tokio::test]
    async fn oversized_literal_rejected_before_allocation() {
        let out = frame_all(b"* 1 FETCH (BODY[] {99999999999999}\r\n", small()).await;
        assert!(matches!(out[0], Err(ImapError::LiteralTooLarge { .. })));
        let out = frame_all(b"* 1 FETCH (BODY[] {33}\r\n", small()).await;
        assert!(matches!(
            out[0],
            Err(ImapError::LiteralTooLarge { size: 33, .. })
        ));
        // 25 digits: overflow guard.
        let out = frame_all(
            b"* 1 FETCH (BODY[] {1234567890123456789012345}\r\n",
            small(),
        )
        .await;
        assert!(matches!(out[0], Err(ImapError::LiteralTooLarge { .. })));
    }

    #[tokio::test]
    async fn too_many_literals_and_response_size() {
        let out = frame_all(b"* X {1}\r\na {1}\r\nb {1}\r\nc {1}\r\nd\r\n", small()).await;
        assert!(matches!(
            out[0],
            Err(ImapError::TooManyLiterals { limit: 3 })
        ));
        let mut big = Vec::new();
        for _ in 0..3 {
            big.extend_from_slice(b"* X {30}\r\n");
            big.extend_from_slice(&[b'z'; 30]);
        }
        big.extend_from_slice(b"\r\n");
        let lim = Limits {
            max_response_bytes: 60,
            ..small()
        };
        let out = frame_all(&big, lim).await;
        assert!(matches!(out[0], Err(ImapError::ResponseTooLarge { .. })));
    }

    #[tokio::test]
    async fn nul_and_nonsync_literal_rejected() {
        let out = frame_all(b"* OK a\x00b\r\n", small()).await;
        assert!(matches!(out[0], Err(ImapError::Protocol(_))));
        let out = frame_all(b"* X {3+}\r\nabc\r\n", small()).await;
        assert!(matches!(out[0], Err(ImapError::Protocol(_))));
    }

    #[tokio::test]
    async fn eof_mid_literal_is_connection_closed() {
        let out = frame_all(b"* 1 FETCH (BODY[] {20}\r\nshort", small()).await;
        assert!(matches!(out[0], Err(ImapError::ConnectionClosed)));
    }

    #[tokio::test]
    async fn silent_server_times_out() {
        let (mut client, _server) = tokio::io::duplex(64);
        let mut f = Framer::new();
        let r = f
            .read_response(&mut client, &small(), Duration::from_millis(50))
            .await;
        assert!(matches!(r, Err(ImapError::Timeout("read"))));
    }

    #[tokio::test]
    async fn cancelled_read_loses_no_data() {
        let (mut client, mut server) = tokio::io::duplex(1024);
        let mut f = Framer::new();
        server
            .write_all(b"* 1 FETCH (BODY[] {4}\r\nab")
            .await
            .unwrap();
        // Cancel mid-literal.
        let r = tokio::time::timeout(
            Duration::from_millis(50),
            f.read_response(&mut client, &small(), Duration::from_secs(5)),
        )
        .await;
        assert!(r.is_err());
        server.write_all(b"cd)\r\n").await.unwrap();
        let got = f
            .read_response(&mut client, &small(), Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(got, b"* 1 FETCH (BODY[] {4}\r\nabcd)\r\n");
    }

    #[test]
    fn literal_marker_detection() {
        assert_eq!(literal_len(b"* X {12}\r\n").unwrap(), Some(12));
        assert_eq!(literal_len(b"* X ~{0}\r\n").unwrap(), Some(0));
        assert_eq!(literal_len(b"* OK {abc}\r\n").unwrap(), None);
        assert_eq!(literal_len(b"* OK }\r\n").unwrap(), None);
        assert_eq!(literal_len(b"* OK done\r\n").unwrap(), None);
    }
}
