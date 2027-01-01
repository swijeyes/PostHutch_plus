//! MIME parsing and safe rendering for Posthutch+.
//!
//! SECURITY-SENSITIVE CRATE. Every byte handled here is attacker-controlled
//! (crafted MIME, hostile HTML, pathological nesting). The crate enforces hard
//! limits (depth, part counts, sizes) and produces an already-sanitised render
//! model; the UI never sees raw MIME. Only Opus-tier work edits this crate
//! (see `plan/plan_posthutch.md`, Sections 9.2 and 9.3).
//!
//! Entry points:
//! - [`parse`] — raw bytes → [`ParsedMessage`] (sanitised, bounded).
//! - [`sanitize_html`] — standalone HTML sanitiser.
//! - [`decode_encoded_words`] — RFC 2047 encoded-word decoding (via a header).
#![forbid(unsafe_code)]
// Reject panics on untrusted input (also enforced workspace-wide, repeated here
// as a tripwire for anyone who loosens the workspace lints).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod error;
mod fsname;
mod limits;
mod model;
mod parse;
mod risk;
mod sanitize;

pub use error::MimeError;
pub use fsname::sanitize_filename;
pub use limits::{Limits, ParseOptions};
pub use model::{Attachment, ParsedMessage, RenderStats, SanitizedHtml};
pub use parse::parse;
pub use risk::{is_risky_attachment, is_valid_pdf_magic, sniff_inline_image_mime};
pub use sanitize::{sanitize_compose_html, sanitize_html};

/// Decodes RFC 2047 encoded words (e.g. `=?utf-8?q?=C3=A9?=`) by parsing a
/// synthetic `Subject` header. Exposed primarily as a fuzz entry point for the
/// encoded-word decoder, which is reachable throughout header parsing.
#[must_use]
pub fn decode_encoded_words(input: &str) -> Option<String> {
    let raw = format!("Subject: {input}\r\n\r\n");
    mail_parser::MessageParser::default()
        .parse(raw.as_bytes())
        .and_then(|m| m.subject().map(ToOwned::to_owned))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const SIMPLE: &[u8] = b"From: Alice <alice@example.com>\r\n\
To: Bob <bob@example.com>\r\n\
Subject: Hello\r\n\
Message-ID: <abc@example.com>\r\n\
Date: Mon, 1 Jan 2024 10:00:00 +0000\r\n\
Content-Type: text/plain\r\n\
\r\n\
Hi Bob\r\n";

    #[test]
    fn parses_simple_message() {
        let msg = parse(SIMPLE, &ParseOptions::default()).unwrap();
        assert_eq!(msg.envelope.subject.as_deref(), Some("Hello"));
        assert_eq!(
            msg.envelope.from.first().unwrap().address,
            "alice@example.com"
        );
        assert_eq!(msg.envelope.message_id.as_deref(), Some("abc@example.com"));
        assert_eq!(msg.text_body.as_deref(), Some("Hi Bob\r\n"));
        assert!(msg.html.is_none());
        assert_eq!(msg.envelope.date, Some(1_704_103_200));
    }

    #[test]
    fn rejects_oversize_message() {
        let opts = ParseOptions {
            limits: Limits {
                max_message_bytes: 16,
                ..Limits::default()
            },
            ..ParseOptions::default()
        };
        assert!(matches!(
            parse(SIMPLE, &opts),
            Err(MimeError::MessageTooLarge { .. })
        ));
    }

    #[test]
    fn decodes_rfc2047_subject() {
        // "=?utf-8?B?w6k=?=" encodes "é".
        assert_eq!(
            decode_encoded_words("=?utf-8?B?w6k=?=").as_deref(),
            Some("é")
        );
    }

    #[test]
    fn rejects_oversize_html_body() {
        let big_html = format!(
            "From: a@example.com\r\nContent-Type: text/html\r\n\r\n<p>{}</p>",
            "x".repeat(2048)
        );
        let opts = ParseOptions {
            limits: Limits {
                max_html_bytes: 512,
                ..Limits::default()
            },
            ..ParseOptions::default()
        };
        assert!(matches!(
            parse(big_html.as_bytes(), &opts),
            Err(MimeError::HtmlTooLarge { .. })
        ));
    }

    #[test]
    fn never_panics_on_garbage() {
        // A spread of hostile-ish inputs must all return a Result, never panic.
        for bytes in [
            &b""[..],
            &b"\x00\x00\x00"[..],
            &b"Subject: \xff\xfe\r\n\r\n"[..],
            &[0xffu8; 1024][..],
        ] {
            let _ = parse(bytes, &ParseOptions::default());
        }
    }
}
