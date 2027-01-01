#![no_main]
//! Fuzz the IMAP server-response parser (plan, Section 7.1). Every input must
//! yield `Ok`/`Err` under the default limits: no panic, hang, or unbounded
//! allocation. Also exercises the modified UTF-7 mailbox-name decoder.
use libfuzzer_sys::fuzz_target;
use posthutch_imap::{codec::mutf7, parse_response, Limits};

fuzz_target!(|data: &[u8]| {
    let _ = parse_response(data, &Limits::default());
    // Tight limits hit the depth/token guards more often.
    let tight = Limits {
        max_nesting_depth: 4,
        max_tokens_per_response: 64,
        max_uid_ranges: 8,
        ..Limits::default()
    };
    let _ = parse_response(data, &tight);
    if let Ok(s) = std::str::from_utf8(data) {
        if let Ok(decoded) = mutf7::decode(s) {
            // Round-trip property: re-encoding a decoded name gives the input.
            assert_eq!(mutf7::encode(&decoded), s);
        }
    }
});
