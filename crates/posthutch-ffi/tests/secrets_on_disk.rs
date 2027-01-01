//! Phase 8 #8 and #9 (plan, Section 9.5): after a real session — account
//! added, password changed, mail synced over IMAP, a message sent over SMTP
//! with its Sent copy filed — no file the core wrote (SQLite, WAL/SHM,
//! blobs, anything else under the data directory) contains the account
//! password in any form it went over the wire (plain, base64 SASL PLAIN,
//! base64 LOGIN), and every file and directory there is private to the user
//! (no group/other permission bits).
//!
//! In-process fake servers on loopback with pinned throwaway certificates;
//! synthetic data only.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines
)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use posthutch_ffi::{
    AccountConfig, AccountKind, ComposeAddress, ConnectionSecurity, Pop3Retention, PosthutchCore,
    SecretBackend, ServerSettings, SyncPhase,
};
use posthutch_imap::testserver::{FakeImap, Mailbox};
use posthutch_smtp::testserver::FakeSmtp;

/// Distinctive enough that any hit is the password, not a coincidence.
const FIRST: &str = "Xq7-first-PW-uniq-4c1f9e";
const SECOND: &str = "Zr8-second-PW-uniq-b2d07a";

fn settings(addr: SocketAddr, pin: String) -> ServerSettings {
    ServerSettings {
        host: "localhost".into(),
        port: addr.port(),
        security: ConnectionSecurity::ImplicitTls,
        username: "alice@example.com".into(),
        pinned_cert_sha256: Some(pin),
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        out.push(path.clone());
        if std::fs::symlink_metadata(&path).unwrap().is_dir() {
            walk(&path, out);
        }
    }
}

/// Every encoding of `pw` that the protocols put on the wire.
fn needles(pw: &str) -> Vec<Vec<u8>> {
    let b64 = |s: &[u8]| {
        base64::engine::general_purpose::STANDARD
            .encode(s)
            .into_bytes()
    };
    vec![
        pw.as_bytes().to_vec(),
        b64(pw.as_bytes()),
        b64(format!("\0alice@example.com\0{pw}").as_bytes()),
        // UTF-16 (a stray NSString/Swift bridge copy would look like this).
        pw.encode_utf16().flat_map(u16::to_le_bytes).collect(),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_password_on_disk_and_data_dir_is_private() {
    let imap = FakeImap::new();
    imap.with(|s| {
        s.pass = FIRST.into();
        let mut sent = Mailbox::new(3000);
        sent.special = Some("\\Sent");
        s.mailboxes.insert("Sent".into(), sent);
    });
    let smtp = FakeSmtp::new();
    smtp.with(|s| s.pass = FIRST.into());
    let imap_addr = imap.start().await;
    let smtp_addr = smtp.start().await;

    let dir = std::env::temp_dir().join(format!("posthutch-secrets-{}", std::process::id()));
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
            Some(FIRST.into()),
        )
        .await
        .unwrap()
        .id;
    core.set_send_undo_delay(0).unwrap();

    let settle = |what: &str| {
        let before = core.sync_status(acct).attempt;
        core.sync_now(acct).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let s = core.sync_status(acct);
            if s.attempt > before && s.phase == SyncPhase::Idle && s.pending_actions == 0 {
                assert!(s.failure.is_none(), "{what}: {s:?}");
                return;
            }
            assert!(Instant::now() < deadline, "timed out ({what}): {s:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    settle("first sync");

    // Change the password everywhere, then sync and send with the new one.
    imap.with(|s| s.pass = SECOND.into());
    smtp.with(|s| s.pass = SECOND.into());
    core.set_account_password(acct, SECOND.into())
        .await
        .unwrap();
    settle("sync after password change");

    let mut d = core.new_draft(acct).unwrap();
    d.to = vec![ComposeAddress {
        name: None,
        address: "bob@example.org".into(),
    }];
    d.subject = "Secret check".into();
    d.body = "hello".into();
    core.send_message(d).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while smtp.with(|s| s.delivered.is_empty()) {
        assert!(Instant::now() < deadline, "message never delivered");
        std::thread::sleep(Duration::from_millis(50));
    }
    settle("sync after send");
    assert_eq!(smtp.with(|s| s.delivered.len()), 1);
    assert!(smtp.with(|s| s.log.iter().any(|l| l.starts_with("AUTH"))));

    // Flush everything the core holds open, then inspect the directory.
    drop(core);
    std::thread::sleep(Duration::from_millis(200));

    let mut paths = Vec::new();
    walk(&dir, &mut paths);
    assert!(
        paths.iter().any(|p| p.ends_with("index.sqlite")),
        "{paths:?}"
    );
    assert!(
        paths
            .iter()
            .any(|p| p.components().any(|c| c.as_os_str() == "blobs")),
        "blobs were written: {paths:?}"
    );
    let needles: Vec<Vec<u8>> = needles(FIRST).into_iter().chain(needles(SECOND)).collect();
    for path in &paths {
        let meta = std::fs::symlink_metadata(path).unwrap();
        assert!(
            !meta.file_type().is_symlink(),
            "symlink in data dir: {path:?}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = meta.permissions().mode() & 0o777;
            assert_eq!(
                mode & 0o077,
                0,
                "{path:?} is accessible to group/other (mode {mode:o})"
            );
        }
        if meta.is_file() {
            let bytes = std::fs::read(path).unwrap();
            for n in &needles {
                assert!(
                    !bytes.windows(n.len()).any(|w| w == n.as_slice()),
                    "password material found in {path:?}"
                );
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "data dir mode {mode:o}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
