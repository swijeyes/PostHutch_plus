//! Strict validation of envelope addresses and header text.
//!
//! Every value that reaches an SMTP command or a message header passes
//! through here. CR, LF, NUL (and other control characters) are rejected,
//! never stripped: silently "fixing" a value hides an injection attempt.

use crate::error::{Result, SmtpError};

/// Longest address (RFC 5321 path limit, minus the angle brackets).
const MAX_ADDR: usize = 254;
const MAX_LOCAL: usize = 64;
const MAX_DOMAIN: usize = 253;

fn atext(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&b)
}

fn valid_local(local: &str) -> bool {
    !local.is_empty()
        && local.len() <= MAX_LOCAL
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local.bytes().all(|b| atext(b) || b == b'.')
}

fn valid_domain(domain: &str) -> bool {
    if domain.is_empty() || domain.len() > MAX_DOMAIN {
        return false;
    }
    domain.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Validates an envelope/header address: ASCII `dot-atom@domain` only
/// (quoted local parts, address literals, and SMTPUTF8 addresses are
/// refused; see ADR-0026). `field` names the value in the error.
pub fn validate_address<'a>(addr: &'a str, field: &'static str) -> Result<&'a str> {
    if addr.len() > MAX_ADDR {
        return Err(SmtpError::InvalidArgument(field));
    }
    let (local, domain) = addr
        .rsplit_once('@')
        .ok_or(SmtpError::InvalidArgument(field))?;
    if valid_local(local) && valid_domain(domain) {
        Ok(addr)
    } else {
        Err(SmtpError::InvalidArgument(field))
    }
}

/// The domain of a validated address.
#[must_use]
pub fn domain_of(addr: &str) -> Option<&str> {
    addr.rsplit_once('@').map(|(_, d)| d)
}

/// Validates free header text (subject, display name, file name): no
/// control characters at all except TAB, no bidi overrides in display
/// names is left to the renderer; length capped.
pub fn validate_header_text<'a>(s: &'a str, field: &'static str, max: usize) -> Result<&'a str> {
    if s.len() > max || s.chars().any(|c| c.is_control() && c != '\t') {
        return Err(SmtpError::InvalidArgument(field));
    }
    Ok(s)
}

/// Validates a `Message-ID` (without brackets) for use in headers.
pub fn validate_message_id<'a>(id: &'a str, field: &'static str) -> Result<&'a str> {
    let ok = !id.is_empty()
        && id.len() <= 250
        && id
            .bytes()
            .all(|b| (0x21..=0x7e).contains(&b) && b != b'<' && b != b'>')
        && id.contains('@');
    if ok {
        Ok(id)
    } else {
        Err(SmtpError::InvalidArgument(field))
    }
}

/// Validates a MIME type such as `application/pdf`.
pub fn validate_content_type(ct: &str) -> Result<&str> {
    let token = |s: &str| {
        !s.is_empty()
            && s.len() <= 127
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b))
    };
    match ct.split_once('/') {
        Some((t, sub)) if token(t) && token(sub) => Ok(ct),
        _ => Err(SmtpError::InvalidArgument("attachment content type")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for ok in [
            "a@example.com",
            "first.last+tag@sub.example.org",
            "x@localhost",
        ] {
            assert!(validate_address(ok, "to").is_ok(), "{ok}");
        }
        for bad in [
            "",
            "a",
            "@example.com",
            "a@",
            "a b@example.com",
            "a@example.com\r\nRCPT TO:<evil@x>",
            "a@exa\0mple.com",
            "<a@example.com>",
            "\"quoted\"@example.com",
            "a@[127.0.0.1]",
            "a..b@example.com",
            ".a@example.com",
            "a@-example.com",
            "a@example..com",
            "é@example.com",
            "a@example.com>",
        ] {
            assert!(validate_address(bad, "to").is_err(), "{bad:?}");
        }
        let long = format!("{}@example.com", "a".repeat(65));
        assert!(validate_address(&long, "to").is_err());
        assert_eq!(domain_of("a@b.c"), Some("b.c"));
    }

    #[test]
    fn header_text_and_ids() {
        assert!(validate_header_text("Hello\tworld — ünïcode", "subject", 100).is_ok());
        for bad in [
            "a\r\nBcc: x@y",
            "a\nb",
            "a\rb",
            "a\0b",
            "a\u{7f}b",
            "a\u{85}b",
        ] {
            assert!(
                validate_header_text(bad, "subject", 100).is_err(),
                "{bad:?}"
            );
        }
        assert!(validate_header_text(&"x".repeat(101), "subject", 100).is_err());
        assert!(validate_message_id("abc@example.com", "id").is_ok());
        for bad in ["", "abc", "a b@c", "<a@b>", "a@b\r\n"] {
            assert!(validate_message_id(bad, "id").is_err(), "{bad:?}");
        }
        assert!(validate_content_type("application/pdf").is_ok());
        for bad in ["pdf", "a/b\r\nX: y", "a/b; name=x", "/b", "a/"] {
            assert!(validate_content_type(bad).is_err(), "{bad:?}");
        }
    }
}
