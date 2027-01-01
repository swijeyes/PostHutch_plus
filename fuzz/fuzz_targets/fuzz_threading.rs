#![no_main]
//! Fuzz JWZ threading (Phase 6, ADR-0056) with hostile Message-ID /
//! References / In-Reply-To graphs: it must terminate, return every message
//! exactly once, and never report a depth above the cap.
use libfuzzer_sys::fuzz_target;
use posthutch_core::threading::{thread, ThreadInput, MAX_DEPTH};

fuzz_target!(|data: &[u8]| {
    // Each message takes 4 bytes: own id, in-reply-to, and two references,
    // drawn from a small id space so loops and duplicates are common.
    let id = |b: u8| (b % 24 != 0).then(|| format!("<m{}@x>", b % 24));
    let msgs: Vec<ThreadInput> = data
        .chunks(4)
        .take(2_000)
        .enumerate()
        .map(|(i, c)| ThreadInput {
            id: i as i64,
            message_id: c.first().and_then(|&b| id(b)),
            in_reply_to: c.get(1).and_then(|&b| id(b)),
            references: c.iter().skip(2).filter_map(|&b| id(b)).collect(),
            date: c.first().map(|&b| i64::from(b)),
        })
        .collect();
    let rows = thread(&msgs);
    assert_eq!(rows.len(), msgs.len());
    let mut seen: Vec<i64> = rows.iter().map(|r| r.id).collect();
    seen.sort_unstable();
    assert!(seen.iter().enumerate().all(|(i, &v)| v == i as i64));
    assert!(rows.iter().all(|r| r.depth <= MAX_DEPTH));
});
