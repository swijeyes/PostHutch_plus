//! Opt-in integration suite against a real Dovecot (Phase 2 acceptance).
//!
//! Ignored by default so `just ci` never needs a server. Run with
//! `just it-imap` (or `cargo test -p posthutch-imap --test dovecot --
//! --ignored`) after exporting:
//!
//! - `POSTHUTCH_IT_IMAP_HOST` (required), `POSTHUTCH_IT_IMAP_PORT` (default 993)
//! - `POSTHUTCH_IT_IMAP_USER`, `POSTHUTCH_IT_IMAP_PASS` — a *throwaway test
//!   account* (never real credentials; these are read from the environment
//!   only by this test harness, never by the app)
//! - `POSTHUTCH_IT_IMAP_PIN` — SHA-256 fingerprint of the test server's
//!   certificate (for a self-signed test cert); omit to use system trust
//! - `POSTHUTCH_IT_IMAP_STARTTLS=1` to connect on 143 with STARTTLS
//! - `POSTHUTCH_IT_IMAP_STARTTLS_PORT` — optional plaintext port for the
//!   extra STARTTLS test (the main test then still uses implicit TLS)
//!
//! The suite creates and deletes its own mailbox `posthutch-it-<pid>` and only
//! appends synthetic messages.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines
)]

use std::time::Duration;

use posthutch_auth::{Credential, SecretString};
use posthutch_core::{Action, MessageFlags};
use posthutch_imap::{
    queue, sync, CertFingerprint, ImapError, Security, ServerConfig, TrustPolicy, UidSet,
};
use posthutch_store::{AccountKind, NewAccount, Store};

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn config() -> Option<(ServerConfig, Credential)> {
    let host = env("POSTHUTCH_IT_IMAP_HOST")?;
    let starttls = env("POSTHUTCH_IT_IMAP_STARTTLS").is_some();
    let port = env("POSTHUTCH_IT_IMAP_PORT")
        .and_then(|p| p.parse().ok())
        .unwrap_or(if starttls { 143 } else { 993 });
    let security = if starttls {
        Security::StartTls
    } else {
        Security::ImplicitTls
    };
    let mut cfg = ServerConfig::new(host, port, security);
    if let Some(pin) = env("POSTHUTCH_IT_IMAP_PIN") {
        cfg.trust = TrustPolicy::Pinned(
            CertFingerprint::from_hex(&pin).expect("bad POSTHUTCH_IT_IMAP_PIN"),
        );
    }
    let user = env("POSTHUTCH_IT_IMAP_USER")?;
    let pass = SecretString::from(env("POSTHUTCH_IT_IMAP_PASS")?);
    Some((cfg, Credential::password(user, pass)))
}

fn message(n: u32) -> Vec<u8> {
    format!(
        "From: IT <it@example.invalid>\r\nTo: it@example.invalid\r\nSubject: posthutch it {n}\r\n\
Message-ID: <it-{n}-{}@example.invalid>\r\nDate: Mon, 1 Jan 2024 10:00:00 +0000\r\n\r\nsynthetic body {n}\r\n",
        std::process::id()
    )
    .into_bytes()
}

#[tokio::test]
#[ignore = "needs a Dovecot server: set POSTHUTCH_IT_IMAP_* and run with --ignored (just it-imap)"]
async fn dovecot_acceptance() {
    let Some((cfg, cred)) = config() else {
        panic!("POSTHUTCH_IT_IMAP_HOST/USER/PASS not set");
    };
    let mbox = format!("posthutch-it-{}", std::process::id());
    let dir = std::env::temp_dir().join(format!("posthutch-it-dovecot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::open(&dir).unwrap();
    let acct = store
        .add_account(&NewAccount {
            kind: AccountKind::Imap,
            email: "it@example.invalid",
            display_name: None,
        })
        .unwrap();

    // Setup: fresh mailbox with three messages.
    let dest = format!("{mbox}-dest");
    let mut s = sync::connect(&cfg, &cred).await.unwrap();
    let _ = s.delete_mailbox(&mbox).await;
    let _ = s.delete_mailbox(&dest).await;
    s.create_mailbox(&mbox).await.unwrap();
    s.create_mailbox(&dest).await.unwrap();
    for n in 1..=3 {
        s.append(&mbox, &MessageFlags::default(), message(n))
            .await
            .unwrap();
    }
    s.logout().await.unwrap();

    // Initial sync.
    let r = sync::sync_account(&cfg, &cred, &mut store, acct)
        .await
        .unwrap();
    assert!(r.mailboxes >= 2, "{r:?}");
    let row = store.mailbox_by_name(acct, &mbox).unwrap().unwrap();
    assert_eq!(store.message_count(row.id).unwrap(), 3);
    let uv1 = row.sync.uidvalidity.unwrap();

    // Body fetch uses BODY.PEEK: the server must not set \Seen.
    let msg3 = store.message_id_by_uid(row.id, 3).unwrap().unwrap();
    let mut s = sync::connect(&cfg, &cred).await.unwrap();
    let body = sync::fetch_body(&mut s, &mut store, msg3, 1024 * 1024)
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(&body).contains("synthetic body 3"));
    let flags = s
        .uid_fetch_flags(&UidSet::from_uids(&[3]), None)
        .await
        .unwrap();
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert!(!flags[0].flags.seen, "body fetch marked the message read");
    s.logout().await.unwrap();

    // Offline actions, replayed on reconnect.
    queue::enqueue(
        &mut store,
        acct,
        &Action::SetFlags {
            mailbox: mbox.clone(),
            uidvalidity: uv1,
            uids: vec![1],
            add: MessageFlags {
                flagged: true,
                ..MessageFlags::default()
            },
            remove: MessageFlags::default(),
        },
    )
    .unwrap();
    queue::enqueue(
        &mut store,
        acct,
        &Action::Delete {
            mailbox: mbox.clone(),
            uidvalidity: uv1,
            uids: vec![2],
            expunge: true,
        },
    )
    .unwrap();

    queue::enqueue(
        &mut store,
        acct,
        &Action::Move {
            mailbox: mbox.clone(),
            uidvalidity: uv1,
            uids: vec![3],
            destination: dest.clone(),
        },
    )
    .unwrap();

    // Reconnect: abandon a session mid-way (no LOGOUT), then sync again.
    let mut dropped = sync::connect(&cfg, &cred).await.unwrap();
    dropped.select(&mbox, None).await.unwrap();
    drop(dropped);
    let r =
        sync::sync_account_with_retry(&cfg, &cred, &mut store, acct, sync::RetryPolicy::default())
            .await
            .unwrap();
    assert_eq!(r.replay.completed, 3, "{r:?}");
    assert_eq!(store.uids(row.id).unwrap(), vec![1]);
    let dest_row = store.mailbox_by_name(acct, &dest).unwrap().unwrap();
    assert_eq!(store.message_count(dest_row.id).unwrap(), 1, "moved copy");
    assert!(store.flags_by_uid(row.id, 1).unwrap().unwrap().flagged);

    // Delta sync after a server-side change (QRESYNC on Dovecot).
    let mut s = sync::connect(&cfg, &cred).await.unwrap();
    s.append(&mbox, &MessageFlags::default(), message(4))
        .await
        .unwrap();
    let r = sync::sync_mailbox(&mut s, &mut store, row.id)
        .await
        .unwrap();
    assert_eq!(r.new_messages, 1, "{r:?}");
    assert!(s.qresync_enabled(), "Dovecot advertises QRESYNC");
    assert!(r.used_qresync, "{r:?}");

    // IDLE sees new mail from another connection.
    s.select(&mbox, None).await.unwrap();
    let cfg2 = cfg.clone();
    let cred2 = cred.clone();
    let mbox2 = mbox.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let mut other = sync::connect(&cfg2, &cred2).await.unwrap();
        other
            .append(&mbox2, &MessageFlags::default(), message(5))
            .await
            .unwrap();
        other.logout().await.unwrap();
    });
    let out = s
        .idle(Duration::from_secs(20), std::future::pending())
        .await
        .unwrap();
    assert!(!out.events.is_empty(), "IDLE returned without events");

    // UIDVALIDITY change: recreate the mailbox; only its cache is dropped.
    let inbox_before = store
        .mailbox_by_name(acct, "INBOX")
        .unwrap()
        .map(|r| store.message_count(r.id).unwrap());
    let mut uv2 = uv1;
    for _ in 0..5 {
        s.delete_mailbox(&mbox).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1100)).await;
        s.create_mailbox(&mbox).await.unwrap();
        uv2 = s.select(&mbox, None).await.unwrap().mailbox.uidvalidity;
        if uv2 != uv1 {
            break;
        }
    }
    assert_ne!(uv2, uv1, "server did not change UIDVALIDITY on recreate");
    s.append(&mbox, &MessageFlags::default(), message(6))
        .await
        .unwrap();
    let r = sync::sync_mailbox(&mut s, &mut store, row.id)
        .await
        .unwrap();
    assert!(r.invalidated);
    assert_eq!(store.uids(row.id).unwrap(), vec![1]);
    assert_eq!(
        store.mailbox(row.id).unwrap().unwrap().sync.uidvalidity,
        Some(uv2)
    );
    let inbox_after = store
        .mailbox_by_name(acct, "INBOX")
        .unwrap()
        .map(|r| store.message_count(r.id).unwrap());
    assert_eq!(inbox_before, inbox_after, "other mailboxes untouched");

    s.delete_mailbox(&mbox).await.unwrap();
    s.delete_mailbox(&dest).await.unwrap();
    s.logout().await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[ignore = "needs a Dovecot server: set POSTHUTCH_IT_IMAP_* and run with --ignored (just it-imap)"]
async fn dovecot_trust_is_enforced() {
    let Some((cfg, cred)) = config() else {
        panic!("POSTHUTCH_IT_IMAP_HOST/USER/PASS not set");
    };
    // A wrong pin is refused before any credential is sent.
    let mut wrong = cfg.clone();
    wrong.trust = TrustPolicy::Pinned(CertFingerprint::of_der(b"not the server cert"));
    match sync::connect(&wrong, &cred).await {
        Err(ImapError::PinMismatch { .. }) => {}
        other => panic!("expected PinMismatch, got {other:?}"),
    }
    // A self-signed test certificate fails system trust (fingerprint shown).
    if matches!(cfg.trust, TrustPolicy::Pinned(_)) {
        let mut system = cfg.clone();
        system.trust = TrustPolicy::System;
        match sync::connect(&system, &cred).await {
            Err(ImapError::UntrustedCertificate { fingerprint, .. }) => {
                assert!(fingerprint.is_some());
            }
            other => panic!("expected UntrustedCertificate, got {other:?}"),
        }
    }
}

#[tokio::test]
#[ignore = "needs a Dovecot server: set POSTHUTCH_IT_IMAP_STARTTLS_PORT and run with --ignored"]
async fn dovecot_starttls() {
    let Some((mut cfg, cred)) = config() else {
        panic!("POSTHUTCH_IT_IMAP_HOST/USER/PASS not set");
    };
    let Some(port) = env("POSTHUTCH_IT_IMAP_STARTTLS_PORT").and_then(|p| p.parse().ok()) else {
        eprintln!("POSTHUTCH_IT_IMAP_STARTTLS_PORT not set; skipping");
        return;
    };
    cfg.port = port;
    cfg.security = Security::StartTls;
    let mut s = sync::connect(&cfg, &cred).await.unwrap();
    let boxes = s.list().await.unwrap();
    assert!(boxes.iter().any(|b| b.name.eq_ignore_ascii_case("INBOX")));
    s.logout().await.unwrap();
}

/// A loopback TCP relay to the real server whose *first* connection is cut
/// after `cut_after` server-to-client bytes (a network drop in the middle of
/// a sync). Later connections are relayed untouched.
async fn dropping_relay(upstream: (String, u16), cut_after: usize) -> u16 {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let first = Arc::new(AtomicBool::new(true));
    tokio::spawn(async move {
        loop {
            let Ok((client, _)) = listener.accept().await else {
                return;
            };
            let up = tokio::net::TcpStream::connect((upstream.0.as_str(), upstream.1))
                .await
                .unwrap();
            let cut = first.swap(false, Ordering::SeqCst);
            tokio::spawn(async move {
                let (mut cr, mut cw) = client.into_split();
                let (mut ur, mut uw) = up.into_split();
                let c2u = tokio::spawn(async move {
                    let _ = tokio::io::copy(&mut cr, &mut uw).await;
                });
                let mut sent = 0usize;
                let mut buf = vec![0u8; 4096];
                while let Ok(n) = ur.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let n = if cut { n.min(cut_after - sent) } else { n };
                    if cw.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    sent += n;
                    if cut && sent >= cut_after {
                        break; // drop both directions mid-stream
                    }
                }
                c2u.abort();
            });
        }
    });
    port
}

#[tokio::test]
#[ignore = "needs a Dovecot server: set POSTHUTCH_IT_IMAP_* and run with --ignored (just it-imap)"]
async fn dovecot_reconnect_after_mid_sync_drop() {
    let Some((cfg, cred)) = config() else {
        panic!("POSTHUTCH_IT_IMAP_HOST/USER/PASS not set");
    };
    let mbox = format!("posthutch-drop-{}", std::process::id());
    let mut s = sync::connect(&cfg, &cred).await.unwrap();
    let _ = s.delete_mailbox(&mbox).await;
    s.create_mailbox(&mbox).await.unwrap();
    for n in 100..160 {
        s.append(&mbox, &MessageFlags::default(), message(n))
            .await
            .unwrap();
    }
    s.logout().await.unwrap();

    let dir = std::env::temp_dir().join(format!("posthutch-it-drop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::open(&dir).unwrap();
    let acct = store
        .add_account(&NewAccount {
            kind: AccountKind::Imap,
            email: "it@example.invalid",
            display_name: None,
        })
        .unwrap();

    // Cut well after login (greeting + TLS + capabilities < 8 KiB) but before
    // 60 header blocks have arrived.
    let relay = dropping_relay((cfg.host.clone(), cfg.port), 9000).await;
    let mut via = cfg.clone();
    via.port = relay;
    let policy = sync::RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(100),
        max_delay: Duration::from_millis(500),
    };
    let r = sync::sync_account_with_retry(&via, &cred, &mut store, acct, policy)
        .await
        .unwrap();
    assert_eq!(r.attempts, 2, "first attempt should have been cut: {r:?}");
    let row = store.mailbox_by_name(acct, &mbox).unwrap().unwrap();
    assert_eq!(store.message_count(row.id).unwrap(), 60);

    let mut s = sync::connect(&cfg, &cred).await.unwrap();
    s.delete_mailbox(&mbox).await.unwrap();
    s.logout().await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
