#![no_main]
//! Fuzz the full MIME parse pipeline against arbitrary bytes. The parser must
//! never panic, hang, or exhaust memory — it must return a `Result` under the
//! default limits.
use libfuzzer_sys::fuzz_target;
use posthutch_mime::{parse, ParseOptions};

fuzz_target!(|data: &[u8]| {
    // Both remote-content modes exercise the sanitiser's branches.
    let _ = parse(data, &ParseOptions::default());
    let opts = ParseOptions { allow_remote_content: true, ..ParseOptions::default() };
    let _ = parse(data, &opts);
});
