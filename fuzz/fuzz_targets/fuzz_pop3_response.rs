#![no_main]
//! Fuzz the POP3 response parsers (plan, Section 7.1): status lines,
//! LIST/UIDL/STAT listings, CAPA lines, and dot-unstuffing. Every line must
//! yield `Ok`/`Err` without panicking; accepted values must satisfy the
//! documented invariants.
use libfuzzer_sys::fuzz_target;
use posthutch_pop3::codec;

fuzz_target!(|data: &[u8]| {
    for line in data.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let _ = codec::parse_status(line);
        let _ = codec::is_continuation(line);
        if let Ok((n, _)) = codec::parse_list_line(line) {
            assert!(n >= 1);
        }
        if let Ok((n, uidl)) = codec::parse_uidl_line(line) {
            assert!(n >= 1);
            assert!(codec::valid_uidl(uidl.as_bytes()));
        }
        let _ = codec::parse_stat(line);
        if let Ok((name, _)) = codec::parse_capa_line(line) {
            assert!(!name.is_empty());
        }
        let un = codec::unstuff(line);
        assert!(un.len() + 1 >= line.len());
    }
});
