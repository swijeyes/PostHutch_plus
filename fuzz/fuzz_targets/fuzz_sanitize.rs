#![no_main]
//! Fuzz the HTML sanitiser against arbitrary UTF-8. It must never panic, and
//! its output must never contain a `<script` tag or a `javascript:` URL.
use std::collections::HashSet;

use libfuzzer_sys::fuzz_target;
use posthutch_mime::sanitize_html;

fuzz_target!(|data: &[u8]| {
    if let Ok(html) = std::str::from_utf8(data) {
        let cids = HashSet::new();
        for allow_remote in [false, true] {
            let (out, _) = sanitize_html(html, &cids, allow_remote);
            let lower = out.as_str().to_ascii_lowercase();
            assert!(!lower.contains("<script"), "sanitiser leaked a <script tag");
            assert!(!lower.contains("javascript:"), "sanitiser leaked a javascript: URL");
        }
    }
});
