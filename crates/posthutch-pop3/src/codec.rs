//! Pure POP3 response parsers (no I/O), shared by the session and the
//! `fuzz_pop3_response` fuzz target. Every function takes one line without
//! its CRLF terminator and either returns a validated value or an error; none
//! can panic or allocate more than its input.

use crate::error::{Pop3Error, Result};

/// A status line: `+OK [text]` or `-ERR [text]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status<'a> {
    Ok(&'a [u8]),
    Err(&'a [u8]),
}

/// Parses a status line. Anything other than `+OK`/`-ERR` (followed by end of
/// line or a space) is a protocol violation.
pub fn parse_status(line: &[u8]) -> Result<Status<'_>> {
    if let Some(rest) = line.strip_prefix(b"+OK") {
        return match rest.split_first() {
            None => Ok(Status::Ok(b"")),
            Some((b' ', text)) => Ok(Status::Ok(text)),
            Some(_) => Err(Pop3Error::Protocol("malformed +OK status")),
        };
    }
    if let Some(rest) = line.strip_prefix(b"-ERR") {
        return match rest.split_first() {
            None => Ok(Status::Err(b"")),
            Some((b' ', text)) => Ok(Status::Err(text)),
            Some(_) => Err(Pop3Error::Protocol("malformed -ERR status")),
        };
    }
    Err(Pop3Error::Protocol("expected +OK or -ERR"))
}

/// Whether a line is a SASL continuation (`+` or `+ <base64>`).
pub fn is_continuation(line: &[u8]) -> bool {
    line == b"+" || line.starts_with(b"+ ")
}

/// A message number: decimal `1..=u32::MAX`, no sign, no leading zero
/// games beyond what `u32` parsing accepts, at most 10 digits.
fn parse_msgno(tok: &[u8]) -> Result<u32> {
    if tok.is_empty() || tok.len() > 10 || !tok.iter().all(u8::is_ascii_digit) {
        return Err(Pop3Error::Protocol("bad message number"));
    }
    let n = std::str::from_utf8(tok)
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .ok_or(Pop3Error::Protocol("bad message number"))?;
    if n == 0 {
        return Err(Pop3Error::Protocol("message number 0"));
    }
    Ok(n)
}

fn parse_u64(tok: &[u8]) -> Result<u64> {
    if tok.is_empty() || tok.len() > 20 || !tok.iter().all(u8::is_ascii_digit) {
        return Err(Pop3Error::Protocol("bad size"));
    }
    std::str::from_utf8(tok)
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or(Pop3Error::Protocol("bad size"))
}

fn two_tokens(line: &[u8]) -> Result<(&[u8], &[u8])> {
    let mut it = line.split(|&b| b == b' ').filter(|t| !t.is_empty());
    match (it.next(), it.next()) {
        // Extra tokens are tolerated (RFC 1939 lets servers append text).
        (Some(a), Some(b)) => Ok((a, b)),
        _ => Err(Pop3Error::Protocol("listing line needs two fields")),
    }
}

/// One `LIST` line: `msgno size`.
pub fn parse_list_line(line: &[u8]) -> Result<(u32, u64)> {
    let (n, size) = two_tokens(line)?;
    Ok((parse_msgno(n)?, parse_u64(size)?))
}

/// A valid RFC 1939 unique-id: 1..=70 characters in `0x21..=0x7E`.
#[must_use]
pub fn valid_uidl(uidl: &[u8]) -> bool {
    !uidl.is_empty() && uidl.len() <= 70 && uidl.iter().all(|b| (0x21..=0x7e).contains(b))
}

/// One `UIDL` line: `msgno unique-id`.
pub fn parse_uidl_line(line: &[u8]) -> Result<(u32, String)> {
    let (n, id) = two_tokens(line)?;
    let n = parse_msgno(n)?;
    if !valid_uidl(id) {
        return Err(Pop3Error::Protocol("invalid UIDL"));
    }
    // Checked ASCII above, so this cannot fail.
    let id = String::from_utf8(id.to_vec()).map_err(|_| Pop3Error::Protocol("invalid UIDL"))?;
    Ok((n, id))
}

/// One `STAT` reply text: `count size`.
pub fn parse_stat(text: &[u8]) -> Result<(u32, u64)> {
    let (n, size) = two_tokens(text)?;
    if n == b"0" {
        return Ok((0, parse_u64(size)?));
    }
    Ok((parse_msgno(n)?, parse_u64(size)?))
}

/// Removes dot-stuffing from one multi-line data line (RFC 1939 §3).
#[must_use]
pub fn unstuff(line: &[u8]) -> &[u8] {
    line.strip_prefix(b".").unwrap_or(line)
}

/// Upper-cased capability name (first token) of a `CAPA` line, plus its
/// upper-cased arguments. Non-ASCII or control bytes are rejected.
pub fn parse_capa_line(line: &[u8]) -> Result<(String, Vec<String>)> {
    if line.is_empty() || !line.iter().all(|b| (0x20..=0x7e).contains(b)) {
        return Err(Pop3Error::Protocol("invalid CAPA line"));
    }
    let mut toks = line
        .split(|&b| b == b' ')
        .filter(|t| !t.is_empty())
        .map(|t| String::from_utf8_lossy(t).to_ascii_uppercase());
    let name = toks
        .next()
        .ok_or(Pop3Error::Protocol("invalid CAPA line"))?;
    Ok((name, toks.collect()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn status_lines() {
        assert_eq!(parse_status(b"+OK").unwrap(), Status::Ok(b""));
        assert_eq!(parse_status(b"+OK hi").unwrap(), Status::Ok(b"hi"));
        assert_eq!(parse_status(b"-ERR no").unwrap(), Status::Err(b"no"));
        assert!(parse_status(b"+OKAY").is_err());
        assert!(parse_status(b"* OK").is_err());
        assert!(parse_status(b"").is_err());
        assert!(is_continuation(b"+ "));
        assert!(is_continuation(b"+"));
        assert!(!is_continuation(b"+OK"));
    }

    #[test]
    fn listing_lines_are_strict() {
        assert_eq!(parse_list_line(b"1 120").unwrap(), (1, 120));
        assert_eq!(parse_list_line(b"2  99 extra").unwrap(), (2, 99));
        assert!(parse_list_line(b"0 1").is_err());
        assert!(parse_list_line(b"-1 1").is_err());
        assert!(parse_list_line(b"1").is_err());
        assert!(parse_list_line(b"4294967296 1").is_err());
        assert!(parse_list_line(b"1 99999999999999999999999").is_err());
        assert_eq!(
            parse_uidl_line(b"3 abc-DEF.1").unwrap(),
            (3, "abc-DEF.1".into())
        );
        assert!(parse_uidl_line(b"3 ").is_err());
        assert!(parse_uidl_line(b"3 a\x00b").is_err());
        assert!(parse_uidl_line(&[b"1 ".as_slice(), &[b'x'; 71]].concat()).is_err());
        assert!(parse_uidl_line(b"1 \xc3\xa9").is_err());
        assert_eq!(parse_stat(b"0 0").unwrap(), (0, 0));
        assert_eq!(parse_stat(b"2 320").unwrap(), (2, 320));
    }

    #[test]
    fn unstuffing_and_capa() {
        assert_eq!(unstuff(b"..x"), b".x");
        assert_eq!(unstuff(b"x"), b"x");
        assert_eq!(
            parse_capa_line(b"sasl PLAIN xoauth2").unwrap(),
            ("SASL".into(), vec!["PLAIN".into(), "XOAUTH2".into()])
        );
        assert!(parse_capa_line(b"STLS\x00").is_err());
        assert!(parse_capa_line(b"").is_err());
    }
}
