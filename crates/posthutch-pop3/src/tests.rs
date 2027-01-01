//! POP3 client tests against in-process TLS servers: TLS/STLS rules, auth,
//! hostile responses, UIDL de-duplication across restarts, retention, and
//! crash safety. All data is synthetic.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::assert_is_empty
)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use posthutch_auth::{Credential, OAuth2Mechanism, SecretString};
use posthutch_store::{AccountKind, NewAccount, Store};

use crate::error::Pop3Error;
use crate::limits::{Limits, Timeouts};
use crate::session::{Client, Security, ServerConfig};
use crate::sync::{self, Retention, RetryPolicy};
use crate::testserver::{self_signed, tls_script, FakePop3};
use crate::{CertFingerprint, TrustPolicy};

const DAY: i64 = 86_400;
const T0: i64 = 1_700_000_000;

fn fast() -> Timeouts {
    Timeouts {
        connect: Duration::from_secs(5),
        tls_handshake: Duration::from_secs(5),
        io: Duration::from_millis(800),
        command: Duration::from_secs(3),
    }
}

fn cfg(addr: SocketAddr, fp: CertFingerprint) -> ServerConfig {
    let mut c = ServerConfig::new("localhost", addr.port(), Security::ImplicitTls);
    c.trust = TrustPolicy::Pinned(fp);
    c.timeouts = fast();
    c
}

fn cred() -> Credential {
    Credential::password("alice@example.com", SecretString::from("correct horse"))
}

fn temp_store(tag: &str) -> (Store, i64, PathBuf) {
    let dir = std::env::temp_dir().join(format!("posthutch-pop3t-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let acct = store
        .add_account(&NewAccount {
            kind: AccountKind::Pop3,
            email: "alice@example.com",
            display_name: None,
        })
        .unwrap();
    (store, acct, dir)
}

fn inbox(store: &Store, acct: i64) -> i64 {
    store.mailbox_by_name(acct, "INBOX").unwrap().unwrap().id
}

// ---------------------------------------------------------------------------
// TLS and STLS
// ---------------------------------------------------------------------------

#[tokio::test]
async fn self_signed_rejected_under_system_trust_and_pin_enforced() {
    let fake = FakePop3::new();
    let addr = fake.start().await;
    let mut c = cfg(addr, fake.cert.fingerprint);
    c.trust = TrustPolicy::System;
    match Client::connect(&c).await {
        Err(Pop3Error::UntrustedCertificate { fingerprint, .. }) => {
            assert_eq!(fingerprint, Some(fake.cert.fingerprint));
        }
        other => panic!("expected UntrustedCertificate, got {other:?}"),
    }
    let other = self_signed(&["localhost"]);
    match Client::connect(&cfg(addr, other.fingerprint)).await {
        Err(Pop3Error::PinMismatch { presented, .. }) => {
            assert_eq!(presented, fake.cert.fingerprint);
        }
        other => panic!("expected PinMismatch, got {other:?}"),
    }
    assert!(fake.with(|s| s.log.is_empty()), "nothing sent before trust");
}

#[tokio::test]
async fn stls_upgrades_and_authenticates() {
    let fake = FakePop3::new();
    let addr = fake.start_stls().await;
    let mut c = cfg(addr, fake.cert.fingerprint);
    c.security = Security::StartTls;
    let mut s = sync::connect(&c, &cred()).await.unwrap();
    assert_eq!(s.stat().await.unwrap().0, 3);
    s.quit().await.unwrap();
    let log = fake.with(|s| s.log.clone());
    let stls = log.iter().position(|l| l == "STLS").unwrap();
    assert!(
        log.iter()
            .take(stls)
            .all(|l| !l.contains("correct horse") && !l.starts_with("AUTH")),
        "{log:?}"
    );
}

/// A plaintext server script for STLS edge cases.
async fn plain_script(script: &'static [u8], stls_reply: &'static [u8]) -> SocketAddr {
    crate::testserver::listen(move |_, tcp| async move {
        let mut io = crate::testserver::ServerIo::new(tcp);
        io.send(b"+OK hi\r\n").await;
        while let Some(line) = io.line().await {
            match line.as_str() {
                "CAPA" => io.send(script).await,
                "STLS" => io.send(stls_reply).await,
                _ => io.send(b"-ERR\r\n").await,
            }
        }
    })
    .await
}

#[tokio::test]
async fn stls_missing_refused_or_injected_aborts() {
    let fp = self_signed(&["localhost"]).fingerprint;
    let mk = |addr: SocketAddr| {
        let mut c = cfg(addr, fp);
        c.security = Security::StartTls;
        c
    };
    let a = plain_script(b"+OK\r\nUSER\r\n.\r\n", b"+OK\r\n").await;
    assert!(matches!(
        Client::connect(&mk(a)).await,
        Err(Pop3Error::StlsUnavailable)
    ));
    let a = plain_script(b"-ERR no capa\r\n", b"+OK\r\n").await;
    assert!(matches!(
        Client::connect(&mk(a)).await,
        Err(Pop3Error::StlsUnavailable)
    ));
    let a = plain_script(b"+OK\r\nSTLS\r\n.\r\n", b"-ERR not now\r\n").await;
    assert!(matches!(
        Client::connect(&mk(a)).await,
        Err(Pop3Error::StlsRefused(_))
    ));
    let a = plain_script(b"+OK\r\nSTLS\r\n.\r\n", b"+OK go\r\n+OK injected\r\n").await;
    assert!(matches!(
        Client::connect(&mk(a)).await,
        Err(Pop3Error::StlsInjection)
    ));
}

// ---------------------------------------------------------------------------
// Authentication
// ---------------------------------------------------------------------------

#[tokio::test]
async fn sasl_plain_preferred_user_pass_fallback_and_failures() {
    let fake = FakePop3::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    sync::connect(&c, &cred())
        .await
        .unwrap()
        .quit()
        .await
        .unwrap();
    assert!(fake.with(|s| s.log.iter().any(|l| l.starts_with("AUTH PLAIN "))));

    fake.with(|s| {
        s.capa = Some(vec!["USER".into(), "UIDL".into()]);
        s.log.clear();
    });
    sync::connect(&c, &cred())
        .await
        .unwrap()
        .quit()
        .await
        .unwrap();
    assert!(fake.with(|s| s.log.iter().any(|l| l == "USER alice@example.com")));

    let bad = Credential::password("alice@example.com", SecretString::from("wrong-pw-xyz"));
    let err = sync::connect(&c, &bad).await.unwrap_err();
    assert!(matches!(err, Pop3Error::AuthFailed(_)), "{err:?}");
    assert!(!format!("{err} {err:?}").contains("wrong-pw-xyz"));

    // CR/LF in a username is rejected before anything is sent.
    fake.with(|s| s.log.clear());
    let evil = Credential::password("a\r\nDELE 1", SecretString::from("x"));
    assert!(sync::connect(&c, &evil).await.is_err());
    assert!(fake.with(|s| s.log.iter().all(|l| !l.contains("DELE"))));

    // OAuth2 needs the mechanism advertised.
    let tok = Credential::OAuth2 {
        username: "alice@example.com".into(),
        access_token: SecretString::from("tok"),
        mechanism: OAuth2Mechanism::XOAuth2,
    };
    assert!(matches!(
        sync::connect(&c, &tok).await,
        Err(Pop3Error::NoAuthMechanism)
    ));
}

// ---------------------------------------------------------------------------
// Hostile servers
// ---------------------------------------------------------------------------

async fn hostile(after_auth: &'static [u8]) -> Pop3Error {
    let (addr, fp) = tls_script(move |mut io| async move {
        io.send(b"+OK hi\r\n").await;
        while let Some(line) = io.line().await {
            if line == "CAPA" {
                io.send(b"+OK\r\nUIDL\r\nTOP\r\nUSER\r\n.\r\n").await;
            } else if line.starts_with("USER") || line.starts_with("PASS") {
                io.send(b"+OK\r\n").await;
            } else {
                io.send(after_auth).await;
                // Keep the connection open (silent) afterwards.
                tokio::time::sleep(Duration::from_secs(10)).await;
                return;
            }
        }
    })
    .await;
    let mut c = cfg(addr, fp);
    c.limits = Limits {
        max_status_line_bytes: 512,
        max_data_line_bytes: 4096,
        max_message_bytes: 64 * 1024,
        max_listing_entries: 100,
        max_command_bytes: 1024,
    };
    let mut s = sync::connect(&c, &cred()).await.unwrap();
    match s.uidl().await {
        Ok(v) => match s.retr(1, 1 << 20).await {
            Ok(m) => panic!("hostile server accepted: {v:?} {} bytes", m.len()),
            Err(e) => e,
        },
        Err(e) => e,
    }
}

#[tokio::test]
async fn endless_line_is_bounded() {
    let mut junk = b"+OK ".to_vec();
    junk.extend(std::iter::repeat_n(b'A', 100_000));
    let junk: &'static [u8] = Box::leak(junk.into_boxed_slice());
    assert!(matches!(
        hostile(junk).await,
        Pop3Error::LineTooLong { limit: 512 }
    ));
}

#[tokio::test]
async fn hostile_listings_are_rejected() {
    for script in [
        &b"+OK\r\n1 a\r\n1 b\r\n.\r\n"[..], // duplicate msgno
        &b"+OK\r\n1 a\r\n2 a\r\n.\r\n"[..], // duplicate uidl
        &b"+OK\r\n0 a\r\n.\r\n"[..],        // msgno 0
        &b"+OK\r\n1 a\x01b\r\n.\r\n"[..],   // control char in uidl
        &b"+OK\r\n1\r\n.\r\n"[..],          // missing field
        &b"* OK imap?\r\n"[..],             // not POP3
    ] {
        let e = hostile(script).await;
        assert!(matches!(e, Pop3Error::Protocol(_)), "{e:?}");
    }
    let mut many = b"+OK\r\n".to_vec();
    for i in 1..=101 {
        many.extend(format!("{i} u{i}\r\n").bytes());
    }
    many.extend(b".\r\n");
    let many: &'static [u8] = Box::leak(many.into_boxed_slice());
    assert!(matches!(
        hostile(many).await,
        Pop3Error::TooManyEntries { limit: 100 }
    ));
}

#[tokio::test]
async fn oversized_message_and_silence_fail_closed() {
    // UIDL ok, then RETR returns more than the 64 KiB cap.
    let (addr, fp) = tls_script(|mut io| async move {
        io.send(b"+OK hi\r\n").await;
        while let Some(line) = io.line().await {
            match line.split(' ').next().unwrap() {
                "CAPA" => io.send(b"+OK\r\nUSER\r\n.\r\n").await,
                "USER" | "PASS" => io.send(b"+OK\r\n").await,
                "RETR" => {
                    io.send(b"+OK\r\n").await;
                    let line = format!("{}\r\n", "x".repeat(1000));
                    for _ in 0..200 {
                        io.send(line.as_bytes()).await;
                    }
                    io.send(b".\r\n").await;
                }
                _ => {}
            }
        }
    })
    .await;
    let mut c = cfg(addr, fp);
    c.limits.max_message_bytes = 64 * 1024;
    let mut s = sync::connect(&c, &cred()).await.unwrap();
    assert!(matches!(
        s.retr(1, usize::MAX).await,
        Err(Pop3Error::MessageTooLarge { limit, .. }) if limit == 64 * 1024
    ));
    // The session is broken after a limit breach and refuses reuse.
    assert!(s.noop().await.is_err());

    // A silent server times out (the `_` arm above never answers NOOP).
    let mut s = sync::connect(&c, &cred()).await.unwrap();
    let start = std::time::Instant::now();
    assert!(matches!(s.noop().await, Err(Pop3Error::Timeout(_))));
    assert!(start.elapsed() < Duration::from_secs(5));
}

/// Phase 8 #4: a server that keeps the connection busy by dripping a byte
/// faster than the per-read timeout (here inside a never-ending `RETR`) is
/// still cut off by the per-command deadline, with bounded memory.
#[tokio::test]
async fn slow_drip_retr_hits_the_command_deadline() {
    let (addr, fp) = tls_script(|mut io| async move {
        io.send(b"+OK hi\r\n").await;
        while let Some(line) = io.line().await {
            match line.split(' ').next().unwrap() {
                "CAPA" => io.send(b"+OK\r\nUSER\r\n.\r\n").await,
                "USER" | "PASS" => io.send(b"+OK\r\n").await,
                "RETR" => {
                    io.send(b"+OK\r\n").await;
                    // 1 byte every 100 ms (well inside the 800 ms read
                    // timeout), short lines, never the terminating dot.
                    for i in 0u32..600 {
                        let b: &[u8] = if i % 8 == 7 { b"\r\n" } else { b"x" };
                        io.send(b).await;
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    return;
                }
                _ => {}
            }
        }
    })
    .await;
    let c = cfg(addr, fp);
    let mut s = sync::connect(&c, &cred()).await.unwrap();
    let start = std::time::Instant::now();
    let r = s.retr(1, usize::MAX).await;
    let took = start.elapsed();
    assert!(matches!(r, Err(Pop3Error::Timeout(_))), "{r:?}");
    // `fast()` has a 3 s command deadline; allow slack, but far below the
    // 60 s the server would keep dripping.
    assert!(took < Duration::from_secs(6), "took {took:?}");
}

#[tokio::test]
async fn server_error_text_is_sanitised() {
    let (addr, fp) = tls_script(|mut io| async move {
        io.send(b"+OK hi\r\n").await;
        while let Some(line) = io.line().await {
            match line.split(' ').next().unwrap() {
                "CAPA" => io.send(b"+OK\r\nUSER\r\n.\r\n").await,
                "USER" => io.send(b"+OK\r\n").await,
                _ => io.send(b"-ERR \x1b[31mbad\x07 \xe2\x80\xaeevil\r\n").await,
            }
        }
    })
    .await;
    match sync::connect(&cfg(addr, fp), &cred()).await {
        Err(Pop3Error::AuthFailed(t)) => assert_eq!(t, "[31mbad evil"),
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Download, de-duplication, retention
// ---------------------------------------------------------------------------

#[tokio::test]
async fn downloads_once_across_restarts_with_dot_unstuffing() {
    let fake = FakePop3::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("restart");

    let r = sync::sync_account(&c, &cred(), &mut store, acct, Retention::Never, T0)
        .await
        .unwrap();
    assert_eq!((r.downloaded, r.already_known, r.server_count), (3, 0, 3));
    let ib = inbox(&store, acct);
    assert_eq!(store.message_count(ib).unwrap(), 3);
    // Every local folder exists.
    for (name, _) in posthutch_store::LOCAL_FOLDERS {
        assert!(store.mailbox_by_name(acct, name).unwrap().is_some());
    }
    // Byte-exact body after un-stuffing.
    let id = store.search("zebra2").unwrap()[0];
    assert_eq!(
        store.load_body(id).unwrap().unwrap(),
        crate::testserver::sample(2)
    );

    // Restart: a brand-new store handle on the same directory.
    drop(store);
    let mut store = Store::open(&dir).unwrap();
    fake.add("UID4-new", crate::testserver::sample(4));
    let retr_before = fake.with(|s| s.retr_count);
    let r = sync::sync_account(&c, &cred(), &mut store, acct, Retention::Never, T0)
        .await
        .unwrap();
    assert_eq!((r.downloaded, r.already_known), (1, 3));
    assert_eq!(
        fake.with(|s| s.retr_count) - retr_before,
        1,
        "only the new one"
    );
    assert_eq!(store.message_count(ib).unwrap(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn crash_mid_download_never_duplicates() {
    let fake = FakePop3::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("crash");
    // The first connection dies while asking for message 2.
    fake.with(|s| s.drop_when = Some((0, "RETR 2")));
    let err = sync::sync_account(&c, &cred(), &mut store, acct, Retention::Never, T0)
        .await
        .unwrap_err();
    assert!(err.is_transient(), "{err:?}");
    assert_eq!(store.message_count(inbox(&store, acct)).unwrap(), 1);

    let r = sync::sync_account_with_retry(
        &c,
        &cred(),
        &mut store,
        acct,
        Retention::Never,
        T0,
        RetryPolicy {
            max_attempts: 3,
            base_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(50),
        },
    )
    .await
    .unwrap();
    assert_eq!((r.downloaded, r.already_known), (2, 1));
    assert_eq!(store.message_count(inbox(&store, acct)).unwrap(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn retention_policies() {
    // Never: nothing deleted, ever.
    let fake = FakePop3::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("ret-never");
    sync::sync_account(&c, &cred(), &mut store, acct, Retention::Never, T0)
        .await
        .unwrap();
    let r = sync::sync_account(
        &c,
        &cred(),
        &mut store,
        acct,
        Retention::Never,
        T0 + 999 * DAY,
    )
    .await
    .unwrap();
    assert_eq!(r.deleted_on_server, 0);
    assert_eq!(fake.with(|s| s.msgs.len()), 3);
    let _ = std::fs::remove_dir_all(&dir);

    // Default (14 days): kept at day 13, deleted at day 14, never re-fetched.
    let fake = FakePop3::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("ret-14");
    let ret = Retention::default();
    sync::sync_account(&c, &cred(), &mut store, acct, ret, T0)
        .await
        .unwrap();
    let r = sync::sync_account(&c, &cred(), &mut store, acct, ret, T0 + 13 * DAY)
        .await
        .unwrap();
    assert_eq!(r.deleted_on_server, 0);
    let r = sync::sync_account(&c, &cred(), &mut store, acct, ret, T0 + 14 * DAY)
        .await
        .unwrap();
    assert_eq!(r.deleted_on_server, 3);
    assert!(fake.with(|s| s.msgs.is_empty()));
    assert_eq!(
        store.message_count(inbox(&store, acct)).unwrap(),
        3,
        "local copies kept"
    );
    assert!(store
        .pop3_uidls(acct)
        .unwrap()
        .values()
        .all(|k| !k.on_server));
    let _ = std::fs::remove_dir_all(&dir);

    // Immediately: deleted in the same session, after local storage.
    let fake = FakePop3::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("ret-now");
    let r = sync::sync_account(
        &c,
        &cred(),
        &mut store,
        acct,
        Retention::DeleteImmediately,
        T0,
    )
    .await
    .unwrap();
    assert_eq!((r.downloaded, r.deleted_on_server), (3, 3));
    assert!(fake.with(|s| s.msgs.is_empty()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn failed_quit_commits_no_deletion_and_records_none() {
    let fake = FakePop3::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("quitfail");
    fake.with(|s| s.quit_fails = true);
    let err = sync::sync_account(
        &c,
        &cred(),
        &mut store,
        acct,
        Retention::DeleteImmediately,
        T0,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, Pop3Error::CommandFailed(_)), "{err:?}");
    assert_eq!(fake.with(|s| s.msgs.len()), 3);
    assert!(store
        .pop3_uidls(acct)
        .unwrap()
        .values()
        .all(|k| k.on_server));
    // Downloads were still committed locally; the next run does not refetch.
    fake.with(|s| s.quit_fails = false);
    let r = sync::sync_account(
        &c,
        &cred(),
        &mut store,
        acct,
        Retention::DeleteImmediately,
        T0,
    )
    .await
    .unwrap();
    assert_eq!(
        (r.downloaded, r.already_known, r.deleted_on_server),
        (0, 3, 3)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn oversized_messages_are_header_only_and_never_deleted() {
    let fake = FakePop3::new();
    let mut big = crate::testserver::sample(9);
    big.extend(format!("{}\r\n", "y".repeat(900)).repeat(200).bytes());
    fake.add("UID9-big", big);
    let addr = fake.start().await;
    let mut c = cfg(addr, fake.cert.fingerprint);
    c.limits.max_message_bytes = 64 * 1024;
    let (mut store, acct, dir) = temp_store("big");
    let r = sync::sync_account(
        &c,
        &cred(),
        &mut store,
        acct,
        Retention::DeleteImmediately,
        T0,
    )
    .await
    .unwrap();
    assert_eq!(
        (r.downloaded, r.header_only, r.deleted_on_server),
        (3, 1, 3)
    );
    assert_eq!(
        fake.with(|s| s.msgs.len()),
        1,
        "big message stays on server"
    );
    let ib = inbox(&store, acct);
    assert_eq!(store.message_count(ib).unwrap(), 4);
    // Explicit full download with a larger cap.
    let big_id = store
        .pop3_uidls(acct)
        .unwrap()
        .get("UID9-big")
        .unwrap()
        .message_id
        .unwrap();
    assert!(!store.has_body(big_id).unwrap());
    let body = sync::fetch_full_body(&c, &cred(), &mut store, acct, big_id, 1 << 20)
        .await
        .unwrap();
    assert!(body.len() > 64 * 1024);
    assert!(store.has_body(big_id).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn missing_uidl_is_refused_rather_than_risking_duplicates() {
    let (addr, fp) = tls_script(|mut io| async move {
        io.send(b"+OK hi\r\n").await;
        while let Some(line) = io.line().await {
            match line.split(' ').next().unwrap() {
                "CAPA" => io.send(b"+OK\r\nUSER\r\n.\r\n").await,
                "USER" | "PASS" => io.send(b"+OK\r\n").await,
                "UIDL" => io.send(b"-ERR not supported\r\n").await,
                _ => io.send(b"-ERR\r\n").await,
            }
        }
    })
    .await;
    let (mut store, acct, dir) = temp_store("nouidl");
    let err = sync::sync_account(
        &cfg(addr, fp),
        &cred(),
        &mut store,
        acct,
        Retention::Never,
        T0,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, Pop3Error::MissingCapability("UIDL")),
        "{err:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn debug_output_has_no_secrets() {
    let fake = FakePop3::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let s = sync::connect(&c, &cred()).await.unwrap();
    let dbg = format!("{s:?} {:?}", cred());
    assert!(!dbg.contains("correct horse"), "{dbg}");
    s.quit().await.unwrap();
}
