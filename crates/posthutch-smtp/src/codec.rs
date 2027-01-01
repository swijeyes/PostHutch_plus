//! Pure SMTP reply parsing (no I/O), shared by the session and the
//! `fuzz_smtp_reply` fuzz target, plus EHLO extension parsing.

use std::collections::HashSet;

use crate::error::{sanitize_server_text, Result, SmtpError};

/// One parsed reply line: `ddd SP text` (last) or `ddd - text` (more follow).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplyLine<'a> {
    pub code: u16,
    pub last: bool,
    pub text: &'a [u8],
}

/// Parses one reply line (without CRLF). The code must be three digits with
/// the first in `2..=5`; a bare code is a final line with empty text.
pub fn parse_reply_line(line: &[u8]) -> Result<ReplyLine<'_>> {
    let (digits, rest) = line
        .split_at_checked(3)
        .ok_or(SmtpError::Protocol("short reply line"))?;
    let [a, b, c] = digits else {
        return Err(SmtpError::Protocol("short reply line"));
    };
    if !(b'2'..=b'5').contains(a) || !b.is_ascii_digit() || !c.is_ascii_digit() {
        return Err(SmtpError::Protocol("bad reply code"));
    }
    let code = u16::from(a - b'0') * 100 + u16::from(b - b'0') * 10 + u16::from(c - b'0');
    match rest.split_first() {
        None => Ok(ReplyLine {
            code,
            last: true,
            text: b"",
        }),
        Some((b' ', text)) => Ok(ReplyLine {
            code,
            last: true,
            text,
        }),
        Some((b'-', text)) => Ok(ReplyLine {
            code,
            last: false,
            text,
        }),
        Some(_) => Err(SmtpError::Protocol("bad reply separator")),
    }
}

/// A complete (possibly multi-line) reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub code: u16,
    /// Text of each line, lossily decoded (never trusted for display without
    /// [`Reply::sanitized_text`]).
    pub lines: Vec<String>,
}

impl Reply {
    /// 2xx.
    #[must_use]
    pub fn is_positive(&self) -> bool {
        (200..300).contains(&self.code)
    }

    /// The first line's text, sanitised for errors/UI.
    #[must_use]
    pub fn sanitized_text(&self) -> String {
        sanitize_server_text(self.lines.first().map_or("", String::as_str))
    }

    /// Converts a non-expected reply into an error.
    #[must_use]
    pub fn into_error(self) -> SmtpError {
        SmtpError::Rejected {
            code: self.code,
            text: self.sanitized_text(),
            permanent: self.code >= 500,
        }
    }
}

/// Accumulates reply lines with the bounds and consistency checks.
#[derive(Debug, Default)]
pub struct ReplyBuilder {
    code: Option<u16>,
    lines: Vec<String>,
}

impl ReplyBuilder {
    /// Adds a line; returns the finished reply after the last line. All
    /// lines must carry the same code; at most `max_lines` lines.
    pub fn push(&mut self, line: &[u8], max_lines: usize) -> Result<Option<Reply>> {
        let parsed = parse_reply_line(line)?;
        if self.code.is_some_and(|c| c != parsed.code) {
            return Err(SmtpError::Protocol("reply code changed mid-reply"));
        }
        if self.lines.len() >= max_lines {
            return Err(SmtpError::ReplyTooLong { limit: max_lines });
        }
        self.code = Some(parsed.code);
        self.lines
            .push(String::from_utf8_lossy(parsed.text).into_owned());
        if parsed.last {
            return Ok(Some(Reply {
                code: parsed.code,
                lines: std::mem::take(&mut self.lines),
            }));
        }
        Ok(None)
    }
}

/// EHLO extensions (upper-cased keywords; `AUTH` mechanisms separately).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extensions {
    names: HashSet<String>,
    auth: HashSet<String>,
    /// `SIZE` limit, if advertised with a value (0 = no fixed limit).
    pub size: Option<u64>,
}

impl Extensions {
    /// Parses the EHLO reply (first line is the greeting, not an extension).
    #[must_use]
    pub fn from_ehlo(reply: &Reply) -> Self {
        let mut ext = Extensions::default();
        for line in reply.lines.iter().skip(1) {
            if !line.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
                continue; // ignore garbage lines rather than trust them
            }
            let mut toks = line.split(' ').filter(|t| !t.is_empty());
            let Some(name) = toks.next().map(str::to_ascii_uppercase) else {
                continue;
            };
            match name.as_str() {
                "AUTH" => ext.auth.extend(toks.map(str::to_ascii_uppercase)),
                "SIZE" => {
                    ext.size = toks
                        .next()
                        .filter(|t| t.len() <= 20 && t.bytes().all(|b| b.is_ascii_digit()))
                        .and_then(|t| t.parse().ok())
                        .or(Some(0));
                }
                _ => {}
            }
            ext.names.insert(name);
        }
        ext
    }

    /// Whether an extension keyword (e.g. `STARTTLS`, `8BITMIME`) is listed.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.names.contains(&name.to_ascii_uppercase())
    }

    /// Whether `AUTH <mech>` is listed.
    #[must_use]
    pub fn has_auth(&self, mech: &str) -> bool {
        self.auth.contains(&mech.to_ascii_uppercase())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn reply_lines() {
        let l = parse_reply_line(b"250-mail.example.com").unwrap();
        assert_eq!(
            (l.code, l.last, l.text),
            (250, false, &b"mail.example.com"[..])
        );
        let l = parse_reply_line(b"354").unwrap();
        assert_eq!((l.code, l.last), (354, true));
        for bad in [
            &b""[..],
            b"25",
            b"650 x",
            b"2x0 x",
            b"250x",
            b"\xff\xff\xff",
        ] {
            assert!(parse_reply_line(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn multiline_reply_is_bounded_and_consistent() {
        let mut b = ReplyBuilder::default();
        assert!(b.push(b"250-a", 3).unwrap().is_none());
        assert!(b.push(b"250-b", 3).unwrap().is_none());
        let r = b.push(b"250 c", 3).unwrap().unwrap();
        assert_eq!(r.lines, ["a", "b", "c"]);
        let mut b = ReplyBuilder::default();
        b.push(b"250-a", 3).unwrap();
        assert!(b.push(b"550 b", 3).is_err());
        let mut b = ReplyBuilder::default();
        for _ in 0..3 {
            b.push(b"250-x", 3).unwrap();
        }
        assert!(matches!(
            b.push(b"250 x", 3),
            Err(SmtpError::ReplyTooLong { limit: 3 })
        ));
    }

    #[test]
    fn ehlo_extensions() {
        let r = Reply {
            code: 250,
            lines: vec![
                "mail.example.com hi".into(),
                "STARTTLS".into(),
                "auth plain LOGIN xoauth2".into(),
                "SIZE 1000".into(),
                "8BITMIME".into(),
                "BAD\u{1b}LINE".into(),
            ],
        };
        let e = Extensions::from_ehlo(&r);
        assert!(e.has("starttls") && e.has("8BITMIME") && !e.has("BAD"));
        assert!(e.has_auth("PLAIN") && e.has_auth("XOAUTH2") && !e.has_auth("CRAM-MD5"));
        assert_eq!(e.size, Some(1000));
        assert!(
            !e.has("mail.example.com"),
            "greeting line is not an extension"
        );
    }
}
