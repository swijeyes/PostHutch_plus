//! 100k-message paged-list benchmark (plan 1 / 7.2: a 100k mailbox opens
//! from cache in under 200 ms; scrolling must not load everything).
//!
//! Seeds a store with 100,000 synthetic headers (no bodies), then measures,
//! through the public FFI object: a cold `PosthutchCore` open, `message_count`,
//! the first/middle/last window for every sort order, a 2,000-window scroll,
//! and `list_mailboxes` (with unread counts). Ignored by default; run with
//! `just bench-list` (release build). Asserts the open-to-first-window
//! budget; prints every number.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::too_many_lines,
    clippy::format_push_string,
    clippy::ignored_unit_patterns
)]

use std::time::{Duration, Instant};

use posthutch_core::MessageFlags;
use posthutch_ffi::{
    AccountConfig, AccountKind, ConnectionSecurity, MailboxRole, Pop3Retention, PosthutchCore,
    SearchScope, SecretBackend, ServerSettings, SmartMailboxKind, SortOrder,
};
use posthutch_store::{NewMessage, Store};

const N: i64 = 100_000;
const PAGE: u32 = 50;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let t = Instant::now();
    let v = f();
    (v, t.elapsed())
}

#[test]
#[ignore = "benchmark: run with `just bench-list` (release)"]
fn paged_list_over_100k_headers() {
    let dir = std::env::temp_dir().join(format!("posthutch-perf-100k-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.to_str().unwrap().to_owned();

    // Seed through the FFI (account + local folders), then bulk headers.
    let inbox = {
        let core = PosthutchCore::open(&path, SecretBackend::InMemory).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let acct = rt
            .block_on(core.add_account(
                AccountConfig {
                    kind: AccountKind::Pop3,
                    email: "perf@example.com".into(),
                    display_name: None,
                    account_name: None,
                    incoming: ServerSettings {
                        host: "pop.example.com".into(),
                        port: 995,
                        security: ConnectionSecurity::ImplicitTls,
                        username: "perf".into(),
                        pinned_cert_sha256: None,
                    },
                    smtp: None,
                    pop3_retention: Pop3Retention::Never,
                    sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                    imap_push: false,
                },
                None,
            ))
            .unwrap();
        core.list_mailboxes(acct.id)
            .unwrap()
            .iter()
            .find(|m| m.role == MailboxRole::Inbox)
            .unwrap()
            .id
    };
    let mut store = Store::open(&dir).unwrap();
    let subjects: Vec<String> = (0..N)
        .map(|i| format!("Synthetic subject {}", (i * 7919) % N))
        .collect();
    let names: Vec<String> = (0..N)
        .map(|i| format!("Sender {}", (i * 104_729) % 5_000))
        .collect();
    let addrs: Vec<String> = (0..N)
        .map(|i| format!("s{}@example.com", i % 5_000))
        .collect();
    // Threads: three of every four messages reply to the one before.
    let mids: Vec<String> = (0..N).map(|i| format!("p{i}@example.com")).collect();
    let (_, seed) = timed(|| {
        for chunk in 0..(N / 10_000) {
            let msgs: Vec<NewMessage<'_>> = (chunk * 10_000..(chunk + 1) * 10_000)
                .map(|i| {
                    let u = usize::try_from(i).unwrap();
                    NewMessage {
                        mailbox_id: inbox,
                        subject: Some(&subjects[u]),
                        from_name: Some(&names[u]),
                        from_addr: Some(&addrs[u]),
                        message_id: Some(&mids[u]),
                        in_reply_to: (u % 4 != 0).then(|| mids[u - 1].as_str()),
                        date: Some(1_600_000_000 + (i * 7) % 90_000_000),
                        size: Some(1_000 + (i * 13) % 200_000),
                        flags: MessageFlags {
                            seen: i % 3 != 0,
                            ..MessageFlags::default()
                        },
                        ..NewMessage::default()
                    }
                })
                .collect();
            store.insert_messages(&msgs).unwrap();
        }
    });
    drop(store);
    println!("seed: {N} headers in {:.0} ms", ms(seed));

    // Cold open → count → first window: the "opens in < 200 ms" budget.
    let t0 = Instant::now();
    let core = PosthutchCore::open(&path, SecretBackend::InMemory).unwrap();
    let open = t0.elapsed();
    let (count, count_t) = timed(|| core.message_count(inbox).unwrap());
    let (first, first_t) = timed(|| {
        core.message_window(inbox, SortOrder::DateDescending, 0, PAGE)
            .unwrap()
    });
    let total = t0.elapsed();
    assert_eq!(count, u64::try_from(N).unwrap());
    assert_eq!(first.len(), PAGE as usize);
    println!(
        "cold open {:.2} ms, count {:.2} ms, first window {:.2} ms => open-to-first-window {:.2} ms",
        ms(open),
        ms(count_t),
        ms(first_t),
        ms(total)
    );

    for sort in [
        SortOrder::DateDescending,
        SortOrder::DateAscending,
        SortOrder::FromAscending,
        SortOrder::SubjectAscending,
        SortOrder::SizeDescending,
    ] {
        let mut line = format!("{sort:?}:");
        for offset in [0, 50_000, 99_950] {
            let (rows, t) = timed(|| core.message_window(inbox, sort, offset, PAGE).unwrap());
            assert_eq!(rows.len(), PAGE as usize);
            line.push_str(&format!(" @{offset} {:.2} ms", ms(t)));
        }
        println!("{line}");
    }

    // Scroll: 2,000 consecutive windows (top 100k rows), date order.
    let mut times: Vec<f64> = (0..2_000u64)
        .map(|k| {
            let (_, t) = timed(|| {
                core.message_window(inbox, SortOrder::DateDescending, k * u64::from(PAGE), PAGE)
                    .unwrap()
            });
            ms(t)
        })
        .collect();
    times.sort_by(f64::total_cmp);
    let avg = times.iter().sum::<f64>() / times.len() as f64;
    println!(
        "scroll 2000 windows x {PAGE}: avg {avg:.2} ms, p50 {:.2} ms, p99 {:.2} ms, max {:.2} ms",
        times[times.len() / 2],
        times[times.len() * 99 / 100],
        times[times.len() - 1]
    );

    // Pine keys over 100k rows: Tab (next unread), z (zoom), ; (select).
    let (next, t) = timed(|| {
        core.next_unread(
            inbox,
            SortOrder::DateDescending,
            posthutch_ffi::ListFilter::All,
            Some(50_000),
        )
        .unwrap()
    });
    assert!(next.is_some());
    println!("next_unread from offset 50000: {:.2} ms", ms(t));
    let (zoomed, t) = timed(|| {
        core.filtered_message_count(inbox, posthutch_ffi::ListFilter::Unread)
            .unwrap()
    });
    let (_, tw) = timed(|| {
        core.filtered_message_window(
            inbox,
            SortOrder::DateDescending,
            posthutch_ffi::ListFilter::Unread,
            zoomed / 2,
            PAGE,
        )
        .unwrap()
    });
    println!(
        "zoom unread: count {:.2} ms, middle window {:.2} ms",
        ms(t),
        ms(tw)
    );
    let (sel, t) = timed(|| {
        core.select_messages(
            inbox,
            posthutch_ffi::SelectionCriteria {
                from: Some("sender 7".into()),
                subject: None,
                since: None,
                before: None,
                flag: None,
            },
        )
        .unwrap()
    });
    println!("select by sender ({} matches): {:.2} ms", sel.len(), ms(t));

    let (boxes, t) = timed(|| core.list_mailboxes(1).unwrap());
    println!(
        "list_mailboxes ({} boxes, unread counts): {:.2} ms",
        boxes.len(),
        ms(t)
    );

    // Phase 6: search (budget: common queries under 100 ms) and threads.
    let mut search_worst = Duration::ZERO;
    for q in [
        "sender 42",
        "from:\"sender 4999\"",
        "subject:synthetic is:unread",
        "s17@example.com",
        "before:2021-01-01 subject:\"subject 1234\"",
    ] {
        let scope = SearchScope::Mailbox { mailbox_id: inbox };
        let ((n, page), t) = timed(|| {
            (
                core.search_count(scope, q.into()).unwrap(),
                core.search_window(scope, q.into(), 0, 50).unwrap(),
            )
        });
        search_worst = search_worst.max(t);
        println!(
            "search {q:?}: {n} matches, count + first page {:.2} ms ({} rows)",
            ms(t),
            page.len()
        );
    }
    let (threads, t) = timed(|| core.thread_count(inbox).unwrap());
    println!(
        "thread_count (JWZ over {N}, cold): {threads} rows in {:.1} ms",
        ms(t)
    );
    let (_, t) = timed(|| core.thread_window(inbox, 50_000, 50).unwrap());
    println!("thread_window at 50000 (cached): {:.2} ms", ms(t));

    assert!(
        search_worst < Duration::from_millis(100),
        "search budget exceeded: {:.2} ms",
        ms(search_worst)
    );
    assert!(
        total < Duration::from_millis(200),
        "open-to-first-window budget exceeded: {:.2} ms",
        ms(total)
    );
    drop(core);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 0.5 smart mailboxes over two accounts of 60,000 headers each (120k):
/// 70% in the Inbox, 30% in Archive; a third unread, 1 in 50 flagged.
/// Budget: the sidebar counts and the first window together under 100 ms,
/// any window (first, middle, last; date, subject, size order) under 100 ms.
#[test]
#[ignore = "benchmark: run with `just bench-list` (release)"]
fn smart_mailboxes_over_120k_headers() {
    const PER: i64 = 60_000;
    let dir = std::env::temp_dir().join(format!("posthutch-perf-smart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.to_str().unwrap().to_owned();
    let mut homes = Vec::new();
    {
        let core = PosthutchCore::open(&path, SecretBackend::InMemory).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        for a in 0..2 {
            let acct = rt
                .block_on(core.add_account(
                    AccountConfig {
                        kind: AccountKind::Pop3,
                        email: format!("smart{a}@example.com"),
                        display_name: None,
                        account_name: None,
                        incoming: ServerSettings {
                            host: "pop.example.com".into(),
                            port: 995,
                            security: ConnectionSecurity::ImplicitTls,
                            username: format!("smart{a}"),
                            pinned_cert_sha256: None,
                        },
                        smtp: None,
                        pop3_retention: Pop3Retention::Never,
                        sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                        imap_push: false,
                    },
                    None,
                ))
                .unwrap();
            let boxes = core.list_mailboxes(acct.id).unwrap();
            let id_of = |r: MailboxRole| boxes.iter().find(|m| m.role == r).unwrap().id;
            homes.push((id_of(MailboxRole::Inbox), id_of(MailboxRole::Archive)));
        }
    }
    let mut store = Store::open(&dir).unwrap();
    let subjects: Vec<String> = (0..PER).map(|i| format!("Smart subject {i}")).collect();
    for (a, (inbox, archive)) in (0i64..).zip(homes.iter()) {
        for chunk in 0..(PER / 10_000) {
            let msgs: Vec<NewMessage<'_>> = (chunk * 10_000..(chunk + 1) * 10_000)
                .map(|i| NewMessage {
                    mailbox_id: if i % 10 < 7 { *inbox } else { *archive },
                    subject: Some(&subjects[usize::try_from(i).unwrap()]),
                    from_addr: Some("s@example.com"),
                    date: Some(1_600_000_000 + i * 2 + a),
                    size: Some(1_000 + i % 5_000),
                    flags: MessageFlags {
                        seen: i % 3 != 0,
                        flagged: i % 50 == 0,
                        ..MessageFlags::default()
                    },
                    ..NewMessage::default()
                })
                .collect();
            store.insert_messages(&msgs).unwrap();
        }
    }
    drop(store);

    let core = PosthutchCore::open(&path, SecretBackend::InMemory).unwrap();
    let (info, t_counts) = timed(|| core.smart_mailboxes().unwrap());
    let (first, t_first) = timed(|| {
        core.smart_mailbox_window(
            SmartMailboxKind::AllInboxes,
            SortOrder::DateDescending,
            0,
            PAGE,
        )
        .unwrap()
    });
    assert_eq!(first.len(), PAGE as usize);
    println!(
        "smart: sidebar counts {:.2} ms ({info:?}), first All Inboxes window {:.2} ms",
        ms(t_counts),
        ms(t_first)
    );
    let mut worst = Duration::ZERO;
    for kind in [
        SmartMailboxKind::AllInboxes,
        SmartMailboxKind::Flagged,
        SmartMailboxKind::Unread,
    ] {
        for sort in [
            SortOrder::DateDescending,
            SortOrder::DateAscending,
            SortOrder::SubjectAscending,
            SortOrder::SizeDescending,
        ] {
            let (n, tc) = timed(|| core.smart_mailbox_count(kind).unwrap());
            let mut line = format!("smart {kind:?} {sort:?} ({n} rows): count {:.2} ms", ms(tc));
            for offset in [0, n / 2, n.saturating_sub(u64::from(PAGE))] {
                let (rows, t) =
                    timed(|| core.smart_mailbox_window(kind, sort, offset, PAGE).unwrap());
                assert_eq!(rows.len(), PAGE as usize);
                worst = worst.max(t);
                line.push_str(&format!(", @{offset} {:.2} ms", ms(t)));
            }
            println!("{line}");
        }
    }
    assert!(
        t_counts + t_first < Duration::from_millis(100),
        "smart sidebar + first window budget exceeded: {:.2} ms",
        ms(t_counts + t_first)
    );
    assert!(
        worst < Duration::from_millis(100),
        "smart window budget exceeded: {:.2} ms",
        ms(worst)
    );
    drop(core);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Seeds `POSTHUTCH_SEED_ACCOUNTS` (default 5) POP3 accounts with
/// `POSTHUTCH_SEED_PER` (default 100,000) synthetic headers each into
/// `POSTHUTCH_SEED_DIR`, for measuring the app's memory with a large store
/// (Phase 7; plan 7.2: 5 accounts / 500k messages). No secrets, no network.
#[test]
#[ignore = "seeder: POSTHUTCH_SEED_DIR=... cargo test --release --test perf_100k seed -- --ignored"]
fn seed_large_store_for_memory_measurement() {
    let dir = std::env::var("POSTHUTCH_SEED_DIR").expect("POSTHUTCH_SEED_DIR");
    let accounts: u32 = std::env::var("POSTHUTCH_SEED_ACCOUNTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let per: i64 = std::env::var("POSTHUTCH_SEED_PER")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    let _ = std::fs::remove_dir_all(&dir);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let core = PosthutchCore::new(dir.clone(), SecretBackend::InMemory).unwrap();
    let mut inboxes = Vec::new();
    for a in 0..accounts {
        let acct = rt
            .block_on(core.add_account(
                AccountConfig {
                    kind: AccountKind::Pop3,
                    email: format!("perf{a}@example.com"),
                    display_name: Some(format!("Perf {a}")),
                    account_name: None,
                    incoming: ServerSettings {
                        host: "pop.example.com".into(),
                        port: 995,
                        security: ConnectionSecurity::ImplicitTls,
                        username: format!("perf{a}"),
                        pinned_cert_sha256: None,
                    },
                    smtp: None,
                    pop3_retention: Pop3Retention::Never,
                    sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                    imap_push: false,
                },
                None,
            ))
            .unwrap();
        inboxes.push(
            core.list_mailboxes(acct.id)
                .unwrap()
                .iter()
                .find(|m| m.role == MailboxRole::Inbox)
                .unwrap()
                .id,
        );
    }
    drop(core);
    let mut store = Store::open(&dir).unwrap();
    for inbox in inboxes {
        for chunk in 0..(per / 10_000).max(1) {
            let rows: Vec<(String, String, String)> = (chunk * 10_000
                ..((chunk + 1) * 10_000).min(per))
                .map(|i| {
                    (
                        format!("Synthetic subject {i}"),
                        format!("Sender {}", i % 5_000),
                        format!("s{}@example.com", i % 5_000),
                    )
                })
                .collect();
            let msgs: Vec<NewMessage<'_>> = rows
                .iter()
                .enumerate()
                .map(|(k, (subject, name, addr))| NewMessage {
                    mailbox_id: inbox,
                    subject: Some(subject),
                    from_name: Some(name),
                    from_addr: Some(addr),
                    date: Some(1_600_000_000 + (chunk * 10_000 + i64::try_from(k).unwrap()) * 7),
                    size: Some(2_000),
                    ..NewMessage::default()
                })
                .collect();
            store.insert_messages(&msgs).unwrap();
        }
    }
    println!("seeded {accounts} accounts x {per} messages into {dir}");
}
