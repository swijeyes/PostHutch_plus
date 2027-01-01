#![no_main]
//! Fuzz the search operator parser (Phase 6, ADR-0055): any input must parse
//! or be refused without panicking, and whatever FTS5 expression comes out
//! must consist only of quoted prefix phrases (optionally column-scoped)
//! joined by AND, so user text can never become FTS syntax.
use libfuzzer_sys::fuzz_target;
use posthutch_core::search::parse;

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else { return };
    let Ok(q) = parse(s) else { return };
    let Some(expr) = q.fts_expression() else { return };
    let mut rest = expr.as_str();
    loop {
        for col in ["sender : ", "recipients : ", "subject : "] {
            if let Some(r) = rest.strip_prefix(col) {
                rest = r;
                break;
            }
        }
        let body = rest.strip_prefix('"').expect("phrase must open with a quote");
        // Find the closing quote: a quote not doubled.
        let bytes = body.as_bytes();
        let mut i = 0;
        loop {
            match bytes.get(i) {
                Some(b'"') if bytes.get(i + 1) == Some(&b'"') => i += 2,
                Some(b'"') => break,
                Some(_) => i += 1,
                None => panic!("unterminated phrase in {expr:?}"),
            }
        }
        rest = body.get(i + 1..).expect("in bounds");
        rest = rest.strip_prefix('*').expect("prefix marker");
        if rest.is_empty() {
            break;
        }
        rest = rest.strip_prefix(" AND ").expect("phrases joined by AND");
    }
});
