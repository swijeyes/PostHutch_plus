//! Phase 7 soak test with fault injection (plan, Section 8).
//!
//! Drives `PosthutchCore` (the calls Swift makes) against the in-process fake
//! IMAP and SMTP servers through a fault-injecting TCP proxy that, per
//! connection, passes traffic, cuts it after a random number of bytes,
//! delays chunks, flips a byte (TLS must reject it), or stalls. Meanwhile new
//! mail keeps arriving and the loop marks, flags, archives, deletes, undoes,
//! sends, searches, and threads.
//!
//! At the end faults stop, everything settles, and the test asserts: no
//! internal error (a contained panic) ever reached the caller; every local
//! mailbox matches the server; no duplicate Message-IDs locally; each sent
//! message has exactly one Sent copy; SQLite integrity; and bounded memory
//! (RSS) and open file descriptors.
//!
//! Ignored by default. `just soak` runs it in release for `SOAK_SECS`
//! seconds (default 60). All data is synthetic and stays on loopback.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::similar_names
)]

use std::collections::{BTreeMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use posthutch_ffi::{
    AccountConfig, AccountKind, ComposeAddress, ConnectionSecurity, FfiError, MailboxRole,
    MessageAction, Pop3Retention, PosthutchCore, SearchScope, SecretBackend, ServerSettings,
    SortOrder, SyncPhase,
};
use posthutch_imap::testserver::{FakeImap, Mailbox};
use posthutch_smtp::testserver::FakeSmtp;
use posthutch_store::Store;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const PASSWORD: &str = "correct horse";

/// Small deterministic PRNG (xorshift64*), so a failing run can be replayed
/// with the same `SOAK_SEED`.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

#[derive(Default)]
struct Faults {
    on: AtomicBool,
    seed: AtomicU64,
    connections: AtomicU64,
    injected: AtomicU64,
}

#[derive(Clone, Copy, Debug)]
enum Mode {
    Pass,
    CutAfter(u64),
    Delay(u64),
    Corrupt(u64),
    Stall(u64),
}

impl Faults {
    fn mode(&self) -> Mode {
        let n = self.connections.fetch_add(1, Ordering::Relaxed);
        if !self.on.load(Ordering::Relaxed) {
            return Mode::Pass;
        }
        let mut r =
            Rng(self.seed.load(Ordering::Relaxed) ^ (n.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1));
        let mode = match r.below(10) {
            0..=4 => Mode::Pass,
            5 | 6 => Mode::CutAfter(r.below(6_000)),
            7 => Mode::Delay(r.below(150)),
            8 => Mode::Corrupt(200 + r.below(4_000)),
            _ => Mode::Stall(500 + r.below(2_500)),
        };
        if !matches!(mode, Mode::Pass) {
            self.injected.fetch_add(1, Ordering::Relaxed);
        }
        mode
    }
}

/// Copies one direction, applying the connection's fault.
async fn pump(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    mode: Mode,
) {
    let mut buf = vec![0u8; 8192];
    let mut sent: u64 = 0;
    let mut corrupted = false;
    let mut stalled = false;
    loop {
        let n = match from.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let chunk = &mut buf[..n];
        match mode {
            Mode::CutAfter(limit) if sent + n as u64 > limit => {
                let keep = limit.saturating_sub(sent) as usize;
                let _ = to.write_all(&chunk[..keep]).await;
                break;
            }
            Mode::Delay(ms) => tokio::time::sleep(Duration::from_millis(ms)).await,
            Mode::Corrupt(at) if !corrupted && sent + n as u64 > at => {
                let i = (at - sent) as usize;
                chunk[i] ^= 0x5A;
                corrupted = true;
            }
            Mode::Stall(ms) if !stalled && sent > 0 => {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                stalled = true;
            }
            _ => {}
        }
        if to.write_all(chunk).await.is_err() {
            break;
        }
        sent += n as u64;
    }
    let _ = to.shutdown().await;
}

async fn proxy(target: SocketAddr, faults: Arc<Faults>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let faults = Arc::clone(&faults);
            tokio::spawn(async move {
                let Ok(server) = TcpStream::connect(target).await else {
                    return;
                };
                let mode = faults.mode();
                let (cr, cw) = client.into_split();
                let (sr, sw) = server.into_split();
                // The fault hits one direction, picked by the mode's parity.
                let (up, down) = if faults.connections.load(Ordering::Relaxed).is_multiple_of(2) {
                    (mode, Mode::Pass)
                } else {
                    (Mode::Pass, mode)
                };
                let a = tokio::spawn(pump(cr, sw, up));
                let b = tokio::spawn(pump(sr, cw, down));
                let _ = tokio::join!(a, b);
            });
        }
    });
    addr
}

fn rss_kib() -> u64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

fn open_fds() -> usize {
    std::fs::read_dir("/dev/fd").map_or(0, Iterator::count)
}

fn message(n: u64, reply_to: Option<u64>) -> Vec<u8> {
    let irt = reply_to.map_or(String::new(), |r| {
        format!("In-Reply-To: <soak{r}@example.org>\r\n")
    });
    format!(
        "From: Sender {s} <s{s}@example.org>\r\nTo: alice@example.com\r\nSubject: Soak {n}\r\n\
Message-ID: <soak{n}@example.org>\r\n{irt}Date: Mon, 1 Jan 2024 10:00:00 +0000\r\n\
Content-Type: text/plain\r\n\r\nBody {n} zebra\r\n",
        s = n % 37
    )
    .into_bytes()
}

fn settings(addr: SocketAddr, pin: String) -> ServerSettings {
    ServerSettings {
        host: "localhost".into(),
        port: addr.port(),
        security: ConnectionSecurity::ImplicitTls,
        username: "alice@example.com".into(),
        pinned_cert_sha256: Some(pin),
    }
}

/// Message-IDs of a server mailbox.
fn server_ids(imap: &FakeImap, name: &str) -> Vec<String> {
    imap.with(|s| {
        s.mailboxes.get(name).map_or_else(Vec::new, |m| {
            m.msgs
                .iter()
                .filter(|x| !x.flags.contains("\\Deleted"))
                .filter_map(|x| {
                    let raw = String::from_utf8_lossy(&x.raw);
                    raw.lines()
                        .find_map(|l| l.strip_prefix("Message-ID: <"))
                        .map(|v| v.trim_end_matches('>').to_owned())
                })
                .collect()
        })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak test; run with `just soak`"]
async fn soak_with_fault_injection() {
    let secs: u64 = std::env::var("SOAK_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let seed: u64 = std::env::var("SOAK_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x5eed);
    println!("soak: {secs} s, seed {seed}");

    let imap = FakeImap::new();
    imap.with(|s| {
        for (name, special, v) in [
            ("Sent", "\\Sent", 3000),
            ("Trash", "\\Trash", 4000),
            ("Drafts", "\\Drafts", 5000),
        ] {
            let mut m = Mailbox::new(v);
            m.special = Some(special);
            s.mailboxes.insert(name.into(), m);
        }
    });
    let smtp = FakeSmtp::new();
    let faults = Arc::new(Faults::default());
    faults.seed.store(seed, Ordering::Relaxed);
    let imap_addr = proxy(imap.start().await, Arc::clone(&faults)).await;
    let smtp_addr = proxy(smtp.start().await, Arc::clone(&faults)).await;

    let dir: PathBuf = std::env::temp_dir().join(format!("posthutch-soak-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let core =
        PosthutchCore::new(dir.to_string_lossy().into_owned(), SecretBackend::InMemory).unwrap();
    let acct = core
        .add_account(
            AccountConfig {
                kind: AccountKind::Imap,
                email: "alice@example.com".into(),
                display_name: Some("Alice".into()),
                account_name: None,
                incoming: settings(imap_addr, imap.cert.fingerprint.to_hex()),
                smtp: Some(settings(smtp_addr, smtp.cert.fingerprint.to_hex())),
                pop3_retention: Pop3Retention::Never,
                sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                imap_push: false,
            },
            Some(PASSWORD.into()),
        )
        .await
        .unwrap()
        .id;
    core.set_send_undo_delay(0).unwrap();
    core.sync_now(acct).unwrap();
    let wait_idle = |what: &str, secs: u64| {
        let before = core.sync_status(acct).attempt;
        core.sync_now(acct).unwrap();
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            let s = core.sync_status(acct);
            if s.attempt > before && s.phase == SyncPhase::Idle && s.pending_actions == 0 {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out settling ({what}): {s:?}"
            );
            std::thread::sleep(Duration::from_millis(100));
            if s.attempt > before && s.phase != SyncPhase::Syncing {
                core.sync_now(acct).unwrap();
            }
        }
    };
    wait_idle("initial sync", 60);
    let role = |r: MailboxRole| {
        core.list_mailboxes(acct)
            .unwrap()
            .into_iter()
            .find(|m| m.role == r)
            .unwrap()
            .id
    };
    let inbox = role(MailboxRole::Inbox);

    let rss0 = rss_kib();
    let fds0 = open_fds();
    let mut rss_max = rss0;
    let mut rng = Rng(seed | 1);
    let mut next_msg: u64 = 100;
    let mut sent: Vec<String> = Vec::new();
    let mut ops: BTreeMap<&'static str, u64> = BTreeMap::new();
    let mut internal_errors = 0u64;
    let mut note =
        |r: Result<(), FfiError>, ops: &mut BTreeMap<&'static str, u64>, what: &'static str| {
            *ops.entry(what).or_default() += 1;
            if let Err(FfiError::Internal) = r {
                internal_errors += 1;
            }
        };

    faults.on.store(true, Ordering::Relaxed);
    let start = Instant::now();
    let mut iteration = 0u64;
    while start.elapsed() < Duration::from_secs(secs) {
        iteration += 1;
        // New mail, sometimes a reply.
        for _ in 0..=rng.below(3) {
            let reply = (rng.below(3) == 0 && next_msg > 100)
                .then(|| next_msg - 1 - rng.below(next_msg - 100).min(10));
            let raw = message(next_msg, reply);
            imap.with(|s| s.mailboxes.get_mut("INBOX").unwrap().add(&raw, &[]));
            next_msg += 1;
        }
        imap.notify.notify_waiters();
        let _ = core.sync_now(acct);

        let window = core
            .message_window(inbox, SortOrder::DateDescending, 0, 50)
            .unwrap_or_default();
        if !window.is_empty() {
            let k = 1 + rng.below(12.min(window.len() as u64)) as usize;
            let start_at = rng.below((window.len() - k + 1) as u64) as usize;
            let ids: Vec<i64> = window[start_at..start_at + k]
                .iter()
                .map(|m| m.id)
                .collect();
            let (action, name) = match rng.below(7) {
                0 => (MessageAction::MarkRead, "mark_read"),
                1 => (MessageAction::MarkUnread, "mark_unread"),
                2 => (MessageAction::Flag, "flag"),
                3 => (MessageAction::Unflag, "unflag"),
                4 => (MessageAction::Archive, "archive"),
                _ => (MessageAction::Delete, "delete"),
            };
            note(
                core.perform_action(action, ids, None, true).map(|_| ()),
                &mut ops,
                name,
            );
            if rng.below(4) == 0 {
                note(core.undo_last().map(|_| ()), &mut ops, "undo");
            }
        }
        if iteration.is_multiple_of(15) {
            let mut d = core.new_draft(acct).unwrap();
            d.to = vec![ComposeAddress {
                name: None,
                address: format!("r{iteration}@example.org"),
            }];
            d.subject = format!("Soak send {iteration}");
            d.body = "hello".into();
            match core.send_message(d).await {
                Ok(_) => {
                    *ops.entry("send").or_default() += 1;
                    sent.push(format!("Soak send {iteration}"));
                }
                Err(e) => note(Err(e), &mut ops, "send"),
            }
        }
        if iteration.is_multiple_of(10) {
            note(
                core.search_count(
                    SearchScope::Account { account_id: acct },
                    "zebra from:sender".into(),
                )
                .map(|_| ()),
                &mut ops,
                "search",
            );
            note(
                core.thread_window(inbox, 0, 100).map(|_| ()),
                &mut ops,
                "threads",
            );
        }
        if iteration.is_multiple_of(50) {
            let rss = rss_kib();
            rss_max = rss_max.max(rss);
            println!(
                "t={:>5}s it={iteration} msgs={} rss={} KiB fds={} injected={}/{} conns",
                start.elapsed().as_secs(),
                next_msg - 100,
                rss,
                open_fds(),
                faults.injected.load(Ordering::Relaxed),
                faults.connections.load(Ordering::Relaxed)
            );
        }
        tokio::time::sleep(Duration::from_millis(100 + rng.below(200))).await;
    }

    // Settle without faults: held moves past their undo hold, queue drained,
    // outbox sent.
    faults.on.store(false, Ordering::Relaxed);
    std::thread::sleep(Duration::from_secs(7));
    let deadline = Instant::now() + Duration::from_secs(120);
    while core
        .outbox(acct)
        .unwrap()
        .iter()
        .any(|e| !matches!(e.state, posthutch_ffi::OutboxState::Sent))
    {
        let _ = core.retry_outbox(acct);
        assert!(
            Instant::now() < deadline,
            "outbox did not drain: {:?}",
            core.outbox(acct).unwrap()
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    wait_idle("final", 180);
    wait_idle("final again", 60);

    // Local == server, per mailbox; no duplicates.
    for (name, r) in [
        ("INBOX", MailboxRole::Inbox),
        ("Archive", MailboxRole::Archive),
        ("Trash", MailboxRole::Trash),
    ] {
        let mut server = server_ids(&imap, name);
        server.sort();
        let box_id = role(r);
        let n = core.message_count(box_id).unwrap();
        let mut local: Vec<i64> = Vec::new();
        let mut off = 0;
        while off < n {
            local.extend(
                core.message_window(box_id, SortOrder::DateAscending, off, 1000)
                    .unwrap()
                    .iter()
                    .map(|m| m.id),
            );
            off += 1000;
        }
        let unique: HashSet<i64> = local.iter().copied().collect();
        assert_eq!(unique.len(), local.len(), "{name}: duplicate local rows");
        assert_eq!(
            local.len(),
            server.len(),
            "{name}: local {} vs server {}",
            local.len(),
            server.len()
        );
        let dedup: HashSet<&String> = server.iter().collect();
        assert_eq!(
            dedup.len(),
            server.len(),
            "{name}: duplicate Message-IDs on the server"
        );
    }
    // Each sent message: exactly one Sent copy (APPEND dedup), delivered at least once.
    let sent_copies = imap.with(|s| {
        s.mailboxes["Sent"]
            .msgs
            .iter()
            .map(|m| String::from_utf8_lossy(&m.raw).into_owned())
            .collect::<Vec<_>>()
    });
    for subject in &sent {
        let copies = sent_copies
            .iter()
            .filter(|raw| raw.contains(&format!("Subject: {subject}\r\n")))
            .count();
        assert_eq!(copies, 1, "Sent copies of {subject:?}");
        let delivered = smtp.with(|s| {
            s.delivered
                .iter()
                .filter(|d| {
                    String::from_utf8_lossy(&d.data).contains(&format!("Subject: {subject}\r\n"))
                })
                .count()
        });
        assert!(delivered >= 1, "{subject:?} never delivered");
    }

    let rss_end = rss_kib();
    let fds_end = open_fds();
    let failed = core.sync_status(acct).failed_actions;
    println!(
        "soak done: {iteration} iterations, {} messages, ops {ops:?}, {} sends, faults {}/{} connections, \
parked actions {failed}, internal errors {internal_errors}, rss {rss0} -> max {rss_max} -> {rss_end} KiB, fds {fds0} -> {fds_end}",
        next_msg - 100,
        sent.len(),
        faults.injected.load(Ordering::Relaxed),
        faults.connections.load(Ordering::Relaxed),
    );
    drop(core);
    let store = Store::open(&dir).unwrap();
    assert!(store.integrity_ok().unwrap(), "SQLite integrity_check");
    drop(store);
    assert_eq!(
        internal_errors, 0,
        "internal errors (contained panics) reached the caller"
    );
    assert!(
        fds_end <= fds0 + 32,
        "file descriptors grew: {fds0} -> {fds_end}"
    );
    assert!(
        rss_end < rss0 * 3 + 200 * 1024,
        "memory grew: {rss0} -> {rss_end} KiB"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
