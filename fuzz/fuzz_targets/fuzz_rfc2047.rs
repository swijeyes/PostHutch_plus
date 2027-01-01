#![no_main]
//! Fuzz the RFC 2047 encoded-word decoder (reachable throughout header
//! parsing) against arbitrary UTF-8.
use libfuzzer_sys::fuzz_target;
use posthutch_mime::decode_encoded_words;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = decode_encoded_words(s);
    }
});
