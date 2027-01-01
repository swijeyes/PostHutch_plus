#![no_main]
//! Fuzz SMTP reply parsing (plan, Section 7.1): reply lines, multi-line
//! reply assembly under tight limits, and EHLO extension parsing. Must never
//! panic; accepted replies must satisfy the documented invariants.
use libfuzzer_sys::fuzz_target;
use posthutch_smtp::codec::{parse_reply_line, Extensions, ReplyBuilder};

fuzz_target!(|data: &[u8]| {
    let mut builder = ReplyBuilder::default();
    for line in data.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if let Ok(l) = parse_reply_line(line) {
            assert!((200..600).contains(&l.code));
        }
        match builder.push(line, 16) {
            Ok(Some(reply)) => {
                assert!(!reply.lines.is_empty() && reply.lines.len() <= 16);
                let ext = Extensions::from_ehlo(&reply);
                let _ = ext.has("STARTTLS");
                let _ = ext.has_auth("PLAIN");
                let _ = reply.sanitized_text();
                builder = ReplyBuilder::default();
            }
            Ok(None) => {}
            Err(_) => builder = ReplyBuilder::default(),
        }
    }
});
