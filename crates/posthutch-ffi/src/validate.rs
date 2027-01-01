//! Boundary validation (inbound) and display hardening (outbound).
//!
//! Everything Swift hands us is validated here before it reaches the core:
//! invalid input is **rejected** (never silently fixed), and the error names
//! the field, never the value. Strings we hand back for display are passed
//! through [`display_text`], which removes control and bidi-override
//! characters (a hostile subject or display name must not be able to reorder
//! or hide what the user sees) and caps the length.

use crate::error::{FfiError, FfiResult};

/// Longest host name (RFC 1035).
const MAX_HOST: usize = 253;
/// Longest email address we accept (RFC 5321 path limit).
const MAX_EMAIL: usize = 254;
/// Longest login name.
const MAX_USERNAME: usize = 320;
/// Longest account display name.
const MAX_DISPLAY_NAME: usize = 256;
/// Longest password (bytes).
const MAX_PASSWORD: usize = 1024;
/// Longest `Content-ID` accepted from the WebView's `cid:` handler.
const MAX_CONTENT_ID: usize = 998;
/// Most messages one action may name.
pub(crate) const MAX_ACTION_MESSAGES: usize = 100_000;
/// Display caps (characters).
pub(crate) const MAX_SUBJECT_CHARS: usize = 2_000;
pub(crate) const MAX_NAME_CHARS: usize = 512;

fn has_control(s: &str) -> bool {
    s.chars().any(char::is_control)
}

/// Host name or IP literal: ASCII letters, digits, `-`, `.`, and `:` (IPv6),
/// 1..=253 bytes, no empty labels. Returned lowercased.
pub(crate) fn host(field: &str, s: &str) -> FfiResult<String> {
    let ok = !s.is_empty()
        && s.len() <= MAX_HOST
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':'))
        && !s.starts_with(['.', '-'])
        && !s.contains("..");
    if ok {
        Ok(s.to_ascii_lowercase())
    } else {
        Err(FfiError::invalid(field))
    }
}

/// TCP port: non-zero.
pub(crate) fn port(field: &str, p: u16) -> FfiResult<u16> {
    if p == 0 {
        Err(FfiError::invalid(field))
    } else {
        Ok(p)
    }
}

/// An `addr-spec`-shaped email address: one `@`, non-empty local part and
/// domain, no whitespace, controls, or angle brackets, at most 254 bytes.
pub(crate) fn email(field: &str, s: &str) -> FfiResult<String> {
    let ok = s.len() <= MAX_EMAIL
        && !s
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '<' | '>' | ',' | ';'))
        && matches!(s.split_once('@'), Some((l, d)) if !l.is_empty() && !d.is_empty() && !d.contains('@'));
    if ok {
        Ok(s.to_owned())
    } else {
        Err(FfiError::invalid(field))
    }
}

/// A login name: 1..=320 bytes, no control characters (CR/LF/NUL would be
/// command injection).
pub(crate) fn username(field: &str, s: &str) -> FfiResult<String> {
    if s.is_empty() || s.len() > MAX_USERNAME || has_control(s) {
        Err(FfiError::invalid(field))
    } else {
        Ok(s.to_owned())
    }
}

/// Optional display name: at most 256 bytes, no control characters. Empty
/// becomes `None`.
pub(crate) fn display_name(field: &str, s: Option<&str>) -> FfiResult<Option<String>> {
    match s.map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) if v.len() <= MAX_DISPLAY_NAME && !has_control(v) => Ok(Some(v.to_owned())),
        Some(_) => Err(FfiError::invalid(field)),
    }
}

/// A password: 1..=1024 bytes, no NUL/CR/LF (SASL and the POP3 `PASS`
/// command cannot carry them; rejecting here keeps the error away from the
/// network path).
pub(crate) fn password(s: &str) -> FfiResult<()> {
    if s.is_empty() || s.len() > MAX_PASSWORD || s.contains(['\0', '\r', '\n']) {
        Err(FfiError::invalid("password"))
    } else {
        Ok(())
    }
}

/// A certificate pin: 64 hex digits (colons allowed). Returned normalised.
pub(crate) fn fingerprint(field: &str, s: &str) -> FfiResult<String> {
    posthutch_auth::tls::CertFingerprint::from_hex(s)
        .map(|f| f.to_hex())
        .ok_or_else(|| FfiError::invalid(field))
}

/// A `Content-ID` from a `cid:` URL: 1..=998 bytes, no controls or
/// whitespace. Angle brackets, if present, are stripped. Lowercased (the
/// sanitiser compares case-insensitively).
pub(crate) fn content_id(s: &str) -> FfiResult<String> {
    let s = s.trim_start_matches('<').trim_end_matches('>');
    if s.is_empty()
        || s.len() > MAX_CONTENT_ID
        || s.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        Err(FfiError::invalid("content_id"))
    } else {
        Ok(s.to_ascii_lowercase())
    }
}

/// A non-empty, bounded, de-duplicated list of positive row ids.
pub(crate) fn message_ids(ids: &[i64]) -> FfiResult<Vec<i64>> {
    if ids.is_empty() || ids.len() > MAX_ACTION_MESSAGES || ids.iter().any(|&i| i <= 0) {
        return Err(FfiError::invalid("message_ids"));
    }
    let mut v = ids.to_vec();
    v.sort_unstable();
    v.dedup();
    Ok(v)
}

/// A positive row id.
pub(crate) fn id(field: &str, v: i64) -> FfiResult<i64> {
    if v > 0 {
        Ok(v)
    } else {
        Err(FfiError::invalid(field))
    }
}

/// Bidi embedding/override/isolate controls (U+202A..U+202E,
/// U+2066..U+2069): they can visually reorder a subject or sender.
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Hardens a string for display: tabs and newlines become spaces, other
/// control and bidi-override characters are removed, runs of whitespace
/// collapse, and the result is capped at `max_chars` (with an ellipsis).
pub(crate) fn display_text(s: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max_chars.saturating_mul(4)));
    let mut count = 0usize;
    let mut last_space = true;
    for c in s.chars() {
        let c = if matches!(c, '\t' | '\r' | '\n') {
            ' '
        } else {
            c
        };
        if c.is_control() || is_bidi_control(c) {
            continue;
        }
        if c == ' ' {
            if last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        if count == max_chars {
            out.push('\u{2026}');
            return out.trim_end().to_owned();
        }
        out.push(c);
        count += 1;
    }
    out.trim_end().to_owned()
}

/// [`display_text`] for an optional value; empty results become `None`.
pub(crate) fn display_opt(s: Option<&str>, max_chars: usize) -> Option<String> {
    s.map(|v| display_text(v, max_chars))
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn hosts() {
        assert_eq!(host("h", "IMAP.Example.com").unwrap(), "imap.example.com");
        assert!(host("h", "127.0.0.1").is_ok());
        assert!(host("h", "::1").is_ok());
        for bad in [
            "",
            "a b",
            "a\r\nb",
            "a/b",
            "user@host",
            ".lead",
            "-lead",
            "a..b",
            "é.com",
            &"a".repeat(254),
        ] {
            assert!(host("h", bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn emails_usernames_names_passwords() {
        assert!(email("e", "a@b.c").is_ok());
        for bad in [
            "",
            "a",
            "@b",
            "a@",
            "a@b@c",
            "a b@c",
            "a@b\r\nRCPT",
            "<a@b>",
            "a@b,c@d",
        ] {
            assert!(email("e", bad).is_err(), "{bad:?}");
        }
        assert!(username("u", "alice").is_ok());
        assert!(username("u", "al\0ice").is_err());
        assert!(username("u", "").is_err());
        assert_eq!(display_name("d", Some("  ")).unwrap(), None);
        assert!(display_name("d", Some("x\ny")).is_err());
        assert!(password("p").is_ok());
        for bad in ["", "a\rb", "a\nb", "a\0b"] {
            assert!(password(bad).is_err());
        }
        assert!(password(&"x".repeat(1025)).is_err());
    }

    #[test]
    fn fingerprints_and_content_ids() {
        let hex = "ab".repeat(32);
        assert!(fingerprint("f", &hex).is_ok());
        assert!(fingerprint("f", "abcd").is_err());
        assert!(fingerprint("f", &"zz".repeat(32)).is_err());
        assert_eq!(content_id("<Img1@X>").unwrap(), "img1@x");
        for bad in ["", "<>", "a b", "a\r\nb", &"c".repeat(999)] {
            assert!(content_id(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn id_lists_are_bounded_positive_and_deduplicated() {
        assert_eq!(message_ids(&[3, 1, 3]).unwrap(), vec![1, 3]);
        assert!(message_ids(&[]).is_err());
        assert!(message_ids(&[1, 0]).is_err());
        assert!(message_ids(&[-1]).is_err());
        assert!(message_ids(&vec![1; MAX_ACTION_MESSAGES + 1]).is_err());
    }

    #[test]
    fn display_text_strips_controls_and_bidi_overrides() {
        // "Invoice" + RLO + "fdp.exe" would render as "Invoiceexe.pdf".
        assert_eq!(
            display_text("Invoice\u{202E}fdp.exe", 100),
            "Invoicefdp.exe"
        );
        assert_eq!(display_text("a\r\n\tb\0c\u{2066}d", 100), "a bcd");
        assert_eq!(display_text("  lots   of   space  ", 100), "lots of space");
        assert_eq!(display_text("abcdef", 3), "abc\u{2026}");
        assert_eq!(display_opt(Some("\u{202E}"), 10), None);
        // Legitimate RTL text is kept.
        assert_eq!(display_text("שלום", 10), "שלום");
    }
}
