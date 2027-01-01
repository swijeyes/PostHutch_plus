//! Session-level tests against in-process servers over real TCP + TLS:
//! TLS trust and pinning, STARTTLS downgrade/injection, authentication,
//! hostile-server behaviour, command injection, sync (QRESYNC / CONDSTORE /
//! plain), UIDVALIDITY invalidation, reconnect, IDLE, and the offline queue.
//! All data is synthetic.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::format_push_string,
    clippy::semicolon_if_nothing_returned,
    clippy::similar_names,
    clippy::single_match_else
)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use posthutch_auth::{Credential, OAuth2Mechanism, SecretString};
use posthutch_core::{Action, MessageFlags};
use posthutch_store::{AccountKind, NewAccount, Store};
use tokio::net::TcpStream;

use crate::testserver::{
    self, accept_tls, listen, sample_message, test_ca, FakeImap, ServerIo, TestCert,
};
use crate::{
    queue, sync, CertFingerprint, Client, Event, ImapError, Limits, MoveOutcome, Security,
    ServerConfig, Session, Timeouts, TrustPolicy, UidSet,
};

const PASSWORD: &str = "correct horse";

fn fast() -> Timeouts {
    Timeouts {
        connect: Duration::from_secs(5),
        tls_handshake: Duration::from_secs(5),
        io: Duration::from_secs(3),
        command: Duration::from_secs(10),
        idle: Duration::from_secs(5),
    }
}

fn cfg(addr: SocketAddr, trust: TrustPolicy) -> ServerConfig {
    let mut c = ServerConfig::new("localhost", addr.port(), Security::ImplicitTls);
    c.trust = trust;
    c.timeouts = fast();
    c
}

fn cred() -> Credential {
    Credential::password("alice@example.com", SecretString::from(PASSWORD))
}

fn temp_store(tag: &str) -> (Store, i64, PathBuf) {
    let dir = std::env::temp_dir().join(format!("posthutch-imap-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let acct = store
        .add_account(&NewAccount {
            kind: AccountKind::Imap,
            email: "alice@example.com",
            display_name: None,
        })
        .unwrap();
    (store, acct, dir)
}

type TlsIo = ServerIo<tokio_rustls::server::TlsStream<TcpStream>>;

/// A TLS server running `handler` on each connection; returns its address
/// and certificate fingerprint.
async fn tls_script<F, Fut>(handler: F) -> (SocketAddr, CertFingerprint)
where
    F: Fn(TlsIo) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let cert = Arc::new(testserver::self_signed(&["localhost"]));
    let fp = cert.fingerprint;
    let handler = Arc::new(handler);
    let addr = listen(move |_, tcp| {
        let cert = Arc::clone(&cert);
        let handler = Arc::clone(&handler);
        async move {
            if let Some(tls) = accept_tls(tcp, &cert).await {
                handler(ServerIo::new(tls)).await;
            }
        }
    })
    .await;
    (addr, fp)
}

const HOSTILE_CAPS: &str = "IMAP4rev1 AUTH=PLAIN SASL-IR IDLE";

/// Greets and accepts any AUTHENTICATE.
async fn prologue(io: &mut TlsIo) {
    io.send(format!("* OK [CAPABILITY {HOSTILE_CAPS}] hostile ready\r\n").as_bytes())
        .await;
    let (tag, _) = io.command().await.unwrap();
    io.send(format!("{tag} OK [CAPABILITY {HOSTILE_CAPS}] in\r\n").as_bytes())
        .await;
}

/// Answers one SELECT normally.
async fn select_ok(io: &mut TlsIo) {
    let (tag, _) = io.command().await.unwrap();
    io.send(
        format!("* 1 EXISTS\r\n* OK [UIDVALIDITY 7] v\r\n* OK [UIDNEXT 9] n\r\n{tag} OK [READ-WRITE] sel\r\n")
            .as_bytes(),
    )
    .await;
}

async fn hostile_session(addr: SocketAddr, fp: CertFingerprint, limits: Limits) -> Session {
    let mut c = cfg(addr, TrustPolicy::Pinned(fp));
    c.limits = limits;
    Client::connect(&c)
        .await
        .unwrap()
        .authenticate(&cred())
        .await
        .unwrap()
}

// ---------------------------------------------------------------------------
// TLS
// ---------------------------------------------------------------------------

#[tokio::test]
async fn tls_self_signed_rejected_under_system_trust_with_fingerprint() {
    let (addr, fp) = tls_script(|mut io| async move { prologue(&mut io).await }).await;
    let err = Client::connect(&cfg(addr, TrustPolicy::System))
        .await
        .unwrap_err();
    match err {
        ImapError::UntrustedCertificate { fingerprint, .. } => assert_eq!(fingerprint, Some(fp)),
        other => panic!("expected UntrustedCertificate, got {other:?}"),
    }
}

#[tokio::test]
async fn tls_pin_accepts_exact_cert_and_rejects_any_other() {
    let (addr, fp) = tls_script(|mut io| async move { prologue(&mut io).await }).await;
    assert!(Client::connect(&cfg(addr, TrustPolicy::Pinned(fp)))
        .await
        .is_ok());

    let wrong = CertFingerprint::of_der(b"some other certificate");
    match Client::connect(&cfg(addr, TrustPolicy::Pinned(wrong)))
        .await
        .unwrap_err()
    {
        ImapError::PinMismatch {
            expected,
            presented,
        } => {
            assert_eq!(expected, wrong);
            assert_eq!(presented, fp);
        }
        other => panic!("expected PinMismatch, got {other:?}"),
    }
}

async fn ca_server(cert: TestCert) -> SocketAddr {
    let cert = Arc::new(cert);
    listen(move |_, tcp| {
        let cert = Arc::clone(&cert);
        async move {
            if let Some(tls) = accept_tls(tcp, &cert).await {
                let mut io = ServerIo::new(tls);
                io.send(format!("* OK [CAPABILITY {HOSTILE_CAPS}] ready\r\n").as_bytes())
                    .await;
                let _ = io.line().await;
            }
        }
    })
    .await
}

#[tokio::test]
async fn tls_system_validation_checks_host_and_expiry() {
    let ca = test_ca();
    let roots = vec![ca.cert.clone()];

    // Control: a valid chain for the right host is accepted, so the
    // rejections below are meaningful.
    let ok = ca_server(ca.leaf(&["localhost"], false)).await;
    let r = Client::connect(&cfg(ok, TrustPolicy::SystemWithTestRoots(roots.clone()))).await;
    assert!(r.is_ok(), "valid CA-signed cert rejected: {r:?}");

    let wrong_host = ca_server(ca.leaf(&["imap.example.net"], false)).await;
    let r = Client::connect(&cfg(
        wrong_host,
        TrustPolicy::SystemWithTestRoots(roots.clone()),
    ))
    .await;
    assert!(
        matches!(r, Err(ImapError::UntrustedCertificate { .. })),
        "{r:?}"
    );

    let expired = ca_server(ca.leaf(&["localhost"], true)).await;
    let r = Client::connect(&cfg(expired, TrustPolicy::SystemWithTestRoots(roots))).await;
    assert!(
        matches!(r, Err(ImapError::UntrustedCertificate { .. })),
        "{r:?}"
    );
}

// ---------------------------------------------------------------------------
// STARTTLS
// ---------------------------------------------------------------------------

/// A plaintext server for STARTTLS tests. `mode` picks the behaviour.
async fn starttls_server(
    mode: &'static str,
    cert: Arc<TestCert>,
    log: Arc<std::sync::Mutex<Vec<String>>>,
) -> SocketAddr {
    listen(move |_, tcp| {
        let cert = Arc::clone(&cert);
        let log = Arc::clone(&log);
        async move {
            let mut io = ServerIo::new(tcp);
            if mode == "preauth" {
                io.send(b"* PREAUTH welcome\r\n").await;
                return;
            }
            io.send(b"* OK [CAPABILITY IMAP4rev1 STARTTLS AUTH=PLAIN SASL-IR] plain\r\n")
                .await;
            loop {
                let Some((tag, rest)) = io.command().await else { return };
                log.lock().unwrap().push(rest.clone());
                match rest.as_str() {
                    "CAPABILITY" => {
                        let caps = if mode == "missing" {
                            "IMAP4rev1 AUTH=PLAIN SASL-IR"
                        } else {
                            "IMAP4rev1 STARTTLS AUTH=PLAIN SASL-IR"
                        };
                        io.send(format!("* CAPABILITY {caps}\r\n{tag} OK c\r\n").as_bytes()).await;
                    }
                    "STARTTLS" => match mode {
                        "refuse" => io.send(format!("{tag} NO not today\r\n").as_bytes()).await,
                        "inject" => {
                            io.send(format!("{tag} OK begin\r\n* OK [CAPABILITY IMAP4rev1 AUTH=PLAIN] injected\r\n").as_bytes())
                                .await;
                        }
                        _ => {
                            io.send(format!("{tag} OK begin TLS\r\n").as_bytes()).await;
                            let tcp = io.into_inner();
                            let Some(tls) = accept_tls(tcp, &cert).await else { return };
                            let mut io = ServerIo::new(tls);
                            // Post-TLS caps deliberately lack SASL-IR.
                            loop {
                                let Some((tag, rest)) = io.command().await else { return };
                                log.lock().unwrap().push(rest.clone());
                                if rest == "CAPABILITY" {
                                    io.send(format!("* CAPABILITY IMAP4rev1 AUTH=PLAIN\r\n{tag} OK c\r\n").as_bytes())
                                        .await;
                                } else if rest == "AUTHENTICATE PLAIN" {
                                    io.send(b"+ \r\n").await;
                                    let resp = io.line().await.unwrap_or_default();
                                    let ok = resp == testserver::plain_b64("alice@example.com", PASSWORD);
                                    let s = if ok { "OK" } else { "NO" };
                                    io.send(format!("{tag} {s} [CAPABILITY IMAP4rev1] auth\r\n").as_bytes()).await;
                                } else {
                                    io.send(format!("{tag} OK x\r\n").as_bytes()).await;
                                }
                            }
                        }
                    },
                    _ => io.send(format!("{tag} BAD no\r\n").as_bytes()).await,
                }
            }
        }
    })
    .await
}

fn starttls_cfg(addr: SocketAddr, fp: CertFingerprint) -> ServerConfig {
    let mut c = cfg(addr, TrustPolicy::Pinned(fp));
    c.security = Security::StartTls;
    c
}

#[tokio::test]
async fn starttls_upgrades_and_discards_plaintext_capabilities() {
    let cert = Arc::new(testserver::self_signed(&["localhost"]));
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let addr = starttls_server("ok", Arc::clone(&cert), Arc::clone(&log)).await;
    let session = Client::connect(&starttls_cfg(addr, cert.fingerprint))
        .await
        .unwrap()
        .authenticate(&cred())
        .await
        .unwrap();
    // SASL-IR was only advertised in plaintext: the client must not use it.
    let log = log.lock().unwrap().clone();
    assert!(log.contains(&"AUTHENTICATE PLAIN".to_owned()), "{log:?}");
    assert_eq!(
        log.iter().filter(|l| *l == "CAPABILITY").count(),
        2,
        "{log:?}"
    );
    assert!(!session.capabilities().has("STARTTLS"));
}

#[tokio::test]
async fn starttls_not_offered_is_fatal_and_sends_no_credentials() {
    let cert = Arc::new(testserver::self_signed(&["localhost"]));
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let addr = starttls_server("missing", Arc::clone(&cert), Arc::clone(&log)).await;
    let r = Client::connect(&starttls_cfg(addr, cert.fingerprint)).await;
    assert!(matches!(r, Err(ImapError::StartTlsUnavailable)), "{r:?}");
    let log = log.lock().unwrap().clone();
    assert!(
        log.iter()
            .all(|l| !l.contains("AUTHENTICATE") && !l.contains("LOGIN")),
        "{log:?}"
    );
}

#[tokio::test]
async fn starttls_refusal_and_injection_and_preauth_abort() {
    let cert = Arc::new(testserver::self_signed(&["localhost"]));
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let refuse = starttls_server("refuse", Arc::clone(&cert), Arc::clone(&log)).await;
    let r = Client::connect(&starttls_cfg(refuse, cert.fingerprint)).await;
    assert!(matches!(r, Err(ImapError::StartTlsRefused(_))), "{r:?}");

    let inject = starttls_server("inject", Arc::clone(&cert), Arc::clone(&log)).await;
    let r = Client::connect(&starttls_cfg(inject, cert.fingerprint)).await;
    assert!(matches!(r, Err(ImapError::StartTlsInjection)), "{r:?}");

    let preauth = starttls_server("preauth", Arc::clone(&cert), Arc::clone(&log)).await;
    let r = Client::connect(&starttls_cfg(preauth, cert.fingerprint)).await;
    assert!(matches!(r, Err(ImapError::PlaintextPreauth)), "{r:?}");
}

// ---------------------------------------------------------------------------
// Authentication
// ---------------------------------------------------------------------------

#[tokio::test]
async fn wrong_password_fails_without_echoing_secret() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let bad = Credential::password("alice@example.com", SecretString::from("hunter2-wrong"));
    let err = Client::connect(&cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint)))
        .await
        .unwrap()
        .authenticate(&bad)
        .await
        .unwrap_err();
    assert!(matches!(err, ImapError::AuthFailed(_)), "{err:?}");
    assert!(!format!("{err:?} {err}").contains("hunter2"));
}

#[tokio::test]
async fn login_fallback_and_no_mechanism() {
    let fake = FakeImap::new();
    fake.with(|s| s.caps.retain(|c| *c != "AUTH=PLAIN"));
    let addr = fake.start().await;
    let s = Client::connect(&cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint)))
        .await
        .unwrap()
        .authenticate(&cred())
        .await;
    assert!(s.is_ok(), "{s:?}");
    assert!(fake.with(|s| s.log.iter().any(|l| l.contains(" LOGIN "))));

    fake.with(|s| s.caps.push("LOGINDISABLED"));
    let before = fake.with(|s| s.log.len());
    let r = Client::connect(&cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint)))
        .await
        .unwrap()
        .authenticate(&cred())
        .await;
    assert!(matches!(r, Err(ImapError::NoAuthMechanism)), "{r:?}");
    assert!(fake.with(|s| s.log[before..].iter().all(|l| !l.contains("LOGIN"))));
}

#[tokio::test]
async fn xoauth2_error_challenge_is_answered_and_fails_cleanly() {
    let (addr, fp) = tls_script(|mut io| async move {
        io.send(b"* OK [CAPABILITY IMAP4rev1 AUTH=XOAUTH2 SASL-IR] hi\r\n")
            .await;
        let (tag, rest) = io.command().await.unwrap();
        assert!(rest.starts_with("AUTHENTICATE XOAUTH2 "));
        io.send(b"+ eyJzdGF0dXMiOiI0MDEiLCJzY2hlbWVzIjoiYmVhcmVyIn0=\r\n")
            .await;
        let empty = io.line().await.unwrap();
        assert_eq!(empty, "");
        io.send(format!("{tag} NO [AUTHENTICATIONFAILED] invalid token\r\n").as_bytes())
            .await;
    })
    .await;
    let cred = Credential::OAuth2 {
        username: "alice@example.com".into(),
        access_token: SecretString::from("ya29.synthetic-token"),
        mechanism: OAuth2Mechanism::XOAuth2,
    };
    let err = Client::connect(&cfg(addr, TrustPolicy::Pinned(fp)))
        .await
        .unwrap()
        .authenticate(&cred)
        .await
        .unwrap_err();
    assert!(matches!(err, ImapError::AuthFailed(_)), "{err:?}");
    assert!(!format!("{err:?}").contains("synthetic-token"));
}

// ---------------------------------------------------------------------------
// Hostile server
// ---------------------------------------------------------------------------

#[tokio::test]
async fn untagged_flood_is_bounded_and_connection_is_retired() {
    let (addr, fp) = tls_script(|mut io| async move {
        prologue(&mut io).await;
        let _ = io.command().await;
        let flood = "* 1 RECENT\r\n".repeat(1000);
        io.send(flood.as_bytes()).await;
        let _ = io.line().await;
    })
    .await;
    let limits = Limits {
        max_responses_per_command: 100,
        ..Limits::default()
    };
    let mut s = hostile_session(addr, fp, limits).await;
    let r = s.noop().await;
    assert!(
        matches!(r, Err(ImapError::TooManyResponses { limit: 100 })),
        "{r:?}"
    );
    // The session is retired: no further commands on an unknown framing state.
    assert!(matches!(s.noop().await, Err(ImapError::ConnectionClosed)));
}

#[tokio::test]
async fn stray_tag_continuation_and_bye_fail_closed() {
    for (reply, check) in [
        ("Z9999 OK spoofed\r\n", "tag"),
        ("+ unexpected\r\n", "cont"),
        ("* BYE going away\r\n", "bye"),
    ] {
        let (addr, fp) = tls_script(move |mut io| async move {
            prologue(&mut io).await;
            let _ = io.command().await;
            io.send(reply.as_bytes()).await;
        })
        .await;
        let mut s = hostile_session(addr, fp, Limits::default()).await;
        let r = s.noop().await;
        match check {
            "tag" | "cont" => assert!(matches!(r, Err(ImapError::Protocol(_))), "{r:?}"),
            _ => assert!(matches!(r, Err(ImapError::Bye(_))), "{r:?}"),
        }
    }
}

#[tokio::test]
async fn oversized_literal_nesting_bomb_and_endless_line_are_rejected() {
    let limits = Limits {
        max_literal_bytes: 1024 * 1024,
        max_line_bytes: 64 * 1024,
        ..Limits::default()
    };
    // Oversized literal announced (never sent).
    let (addr, fp) = tls_script(|mut io| async move {
        prologue(&mut io).await;
        select_ok(&mut io).await;
        let _ = io.command().await;
        io.send(b"* 1 FETCH (UID 1 BODY[] {4000000000}\r\n").await;
        tokio::time::sleep(Duration::from_secs(5)).await;
    })
    .await;
    let mut s = hostile_session(addr, fp, limits).await;
    s.select("INBOX", None).await.unwrap();
    let r = s.uid_fetch_body(1).await;
    assert!(matches!(r, Err(ImapError::LiteralTooLarge { .. })), "{r:?}");

    // BODYSTRUCTURE nesting bomb.
    let (addr, fp) = tls_script(|mut io| async move {
        prologue(&mut io).await;
        select_ok(&mut io).await;
        let (tag, _) = io.command().await.unwrap();
        let bomb = format!(
            "* 1 FETCH (UID 1 BODYSTRUCTURE {}{})\r\n{tag} OK f\r\n",
            "(".repeat(5000),
            ")".repeat(5000)
        );
        io.send(bomb.as_bytes()).await;
    })
    .await;
    let mut s = hostile_session(addr, fp, limits).await;
    s.select("INBOX", None).await.unwrap();
    let r = s.uid_fetch_flags(&UidSet::range(1, 1), None).await;
    assert!(matches!(r, Err(ImapError::TooDeep { .. })), "{r:?}");

    // Endless line, streamed.
    let (addr, fp) = tls_script(|mut io| async move {
        prologue(&mut io).await;
        let _ = io.command().await;
        let chunk = vec![b'a'; 16 * 1024];
        for _ in 0..512 {
            io.send(&chunk).await;
        }
    })
    .await;
    let mut s = hostile_session(addr, fp, limits).await;
    let r = s.noop().await;
    assert!(matches!(r, Err(ImapError::LineTooLong { .. })), "{r:?}");
}

#[tokio::test]
async fn silent_and_slow_drip_servers_time_out() {
    let (addr, fp) = tls_script(|mut io| async move {
        prologue(&mut io).await;
        let _ = io.command().await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    })
    .await;
    let mut c = cfg(addr, TrustPolicy::Pinned(fp));
    c.timeouts.io = Duration::from_millis(300);
    let mut s = Client::connect(&c)
        .await
        .unwrap()
        .authenticate(&cred())
        .await
        .unwrap();
    assert!(matches!(s.noop().await, Err(ImapError::Timeout(_))));

    let (addr, fp) = tls_script(|mut io| async move {
        prologue(&mut io).await;
        let _ = io.command().await;
        loop {
            io.send(b"x").await;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    let mut c = cfg(addr, TrustPolicy::Pinned(fp));
    c.timeouts.command = Duration::from_millis(800);
    let mut s = Client::connect(&c)
        .await
        .unwrap()
        .authenticate(&cred())
        .await
        .unwrap();
    let start = std::time::Instant::now();
    assert!(matches!(s.noop().await, Err(ImapError::Timeout("command"))));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn unrequested_uids_are_ignored_and_uid_zero_is_rejected() {
    let (addr, fp) = tls_script(|mut io| async move {
        prologue(&mut io).await;
        select_ok(&mut io).await;
        let (tag, _) = io.command().await.unwrap();
        io.send(
            format!(
                "* 1 FETCH (UID 5 FLAGS (\\Seen))\r\n* 2 FETCH (UID 999 FLAGS (\\Deleted))\r\n{tag} OK f\r\n"
            )
            .as_bytes(),
        )
        .await;
        let (tag, _) = io.command().await.unwrap();
        io.send(format!("* 1 FETCH (UID 0 FLAGS ())\r\n{tag} OK f\r\n").as_bytes()).await;
    })
    .await;
    let mut s = hostile_session(addr, fp, Limits::default()).await;
    s.select("INBOX", None).await.unwrap();
    let got = s
        .uid_fetch_flags(&UidSet::from_uids(&[5]), None)
        .await
        .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].uid, 5);
    let r = s.uid_fetch_flags(&UidSet::from_uids(&[5]), None).await;
    assert!(matches!(r, Err(ImapError::Protocol(_))), "{r:?}");
}

#[tokio::test]
async fn select_requires_consistent_uidvalidity_and_honours_closed() {
    for (body, expect_ok) in [
        ("* 3 EXISTS\r\n", false),
        ("* OK [UIDVALIDITY 5] a\r\n* OK [UIDVALIDITY 6] b\r\n", false),
        ("* 9 EXISTS\r\n* OK [UIDVALIDITY 1] old\r\n* OK [CLOSED] c\r\n* 2 EXISTS\r\n* OK [UIDVALIDITY 5] new\r\n", true),
    ] {
        let (addr, fp) = tls_script(move |mut io| async move {
            prologue(&mut io).await;
            let (tag, _) = io.command().await.unwrap();
            io.send(format!("{body}{tag} OK sel\r\n").as_bytes()).await;
        })
        .await;
        let mut s = hostile_session(addr, fp, Limits::default()).await;
        let r = s.select("INBOX", None).await;
        if expect_ok {
            let r = r.unwrap();
            assert_eq!(r.mailbox.exists, 2);
            assert_eq!(r.mailbox.uidvalidity, 5);
        } else {
            assert!(matches!(r, Err(ImapError::Protocol(_))), "{r:?}");
            assert!(s.selected().is_none());
        }
    }
}

// ---------------------------------------------------------------------------
// Injection
// ---------------------------------------------------------------------------

#[tokio::test]
async fn crlf_injection_is_rejected_before_anything_is_sent() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let mut s = Client::connect(&cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint)))
        .await
        .unwrap()
        .authenticate(&cred())
        .await
        .unwrap();
    let before = fake.with(|s| s.log.len());
    for evil in ["INBOX\r\nX1 DELETE INBOX", "INBOX\nX", "IN\0BOX"] {
        assert!(matches!(
            s.select(evil, None).await,
            Err(ImapError::InvalidArgument(_))
        ));
    }
    s.select("INBOX", None).await.unwrap();
    assert!(matches!(
        s.uid_copy(&UidSet::from_uids(&[1]), "Archive\r\nX2 LOGOUT")
            .await,
        Err(ImapError::InvalidArgument(_))
    ));
    assert!(matches!(
        s.uid_search_message_id("a@b>\r\nX3 LOGOUT").await,
        Err(ImapError::InvalidArgument(_))
    ));
    assert!(matches!(
        s.append("Archive", &MessageFlags::default(), b"a\0b".to_vec())
            .await,
        Err(ImapError::InvalidArgument(_))
    ));
    let log = fake.with(|s| s.log[before..].to_vec());
    assert!(
        log.iter()
            .all(|l| !l.contains("DELETE") && !l.contains("LOGOUT")),
        "{log:?}"
    );
    // The session still works: nothing was half-sent.
    s.noop().await.unwrap();
}

#[tokio::test]
async fn hostile_mailbox_names_are_skipped_or_shown_raw() {
    let (addr, fp) = tls_script(|mut io| async move {
        prologue(&mut io).await;
        let (tag, _) = io.command().await.unwrap();
        io.send(
            format!(
                "* LIST () \"/\" {{18}}\r\nEvil\r\nX1 DELETE x\r\n\
* LIST () \"/\" \"ctl\x01name\"\r\n\
* LIST () \"/\" \"&Jjo-bad&-\"\r\n\
* LIST () \"/\" \"Entw&APw-rfe\"\r\n\
* LIST () \"/\" \"Bad&AGE-\"\r\n\
* LIST (\\Noselect) \"/\" \"Parent\"\r\n{tag} OK l\r\n"
            )
            .as_bytes(),
        )
        .await;
    })
    .await;
    let mut s = hostile_session(addr, fp, Limits::default()).await;
    let list = s.list().await.unwrap();
    let names: Vec<&str> = list.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["&Jjo-bad&-", "Entw&APw-rfe", "Bad&AGE-", "Parent"]
    );
    assert_eq!(list[0].display_name, "☺bad&");
    assert_eq!(list[1].display_name, "Entwürfe");
    // Malformed modified UTF-7: shown as the (sanitised) raw wire name.
    assert_eq!(list[2].display_name, "Bad&AGE-");
    assert!(!list[3].selectable);
}

// ---------------------------------------------------------------------------
// Sync
// ---------------------------------------------------------------------------

async fn connect_fake(fake: &FakeImap, addr: SocketAddr) -> Session {
    sync::connect(
        &cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint)),
        &cred(),
    )
    .await
    .unwrap()
}

fn inbox_id(store: &Store, acct: i64) -> i64 {
    store.mailbox_by_name(acct, "INBOX").unwrap().unwrap().id
}

#[tokio::test]
async fn initial_sync_then_body_fetch_and_search() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("initial");
    let report = sync::sync_account(
        &cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint)),
        &cred(),
        &mut store,
        acct,
    )
    .await
    .unwrap();
    assert_eq!(report.mailboxes, 2);
    assert_eq!(report.totals.new_messages, 3);
    let inbox = inbox_id(&store, acct);
    assert_eq!(store.message_count(inbox).unwrap(), 3);
    assert!(store.flags_by_uid(inbox, 1).unwrap().unwrap().seen);
    assert!(!store.flags_by_uid(inbox, 2).unwrap().unwrap().seen);
    let archive = store.mailbox_by_name(acct, "Archive").unwrap().unwrap();
    assert_eq!(archive.special_use.as_deref(), Some("\\Archive"));
    assert_eq!(store.search("Hello").unwrap().len(), 3);

    let mut s = connect_fake(&fake, addr).await;
    let id = store.message_id_by_uid(inbox, 2).unwrap().unwrap();
    let body = sync::fetch_body(&mut s, &mut store, id, 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(body, sample_message(2, "Hello 2"));
    assert_eq!(store.search("zebra2").unwrap(), vec![id]);
    // BODY.PEEK: fetching did not set \Seen on the server.
    assert!(fake.with(|s| !s.mailboxes["INBOX"].msgs[1].flags.contains("\\Seen")));
    // Too-large guard rejects before download.
    let id3 = store.message_id_by_uid(inbox, 3).unwrap().unwrap();
    assert!(matches!(
        sync::fetch_body(&mut s, &mut store, id3, 10).await,
        Err(ImapError::MessageTooLarge { .. })
    ));
    let _ = std::fs::remove_dir_all(dir);
}

/// Applies the same server-side changes for each delta-sync flavour.
fn mutate_server(fake: &FakeImap) {
    fake.with(|s| {
        let inbox = s.mailboxes.get_mut("INBOX").unwrap();
        inbox.set_flag(2, "\\Flagged", true);
        inbox.expunge_uid(3);
        inbox.add(&sample_message(4, "Hello 4"), &[]);
    });
}

async fn delta_sync_case(tag: &str, drop_caps: &[&str], expect_qresync: bool) {
    let fake = FakeImap::new();
    fake.with(|s| s.caps.retain(|c| !drop_caps.contains(c)));
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store(tag);
    let c = cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint));
    sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    mutate_server(&fake);
    let r = sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    assert_eq!(r.totals.used_qresync, expect_qresync, "{tag}");
    assert_eq!(r.totals.removed, 1, "{tag}");
    assert_eq!(r.totals.new_messages, 1, "{tag}");
    assert!(!r.totals.invalidated, "{tag}");
    let inbox = inbox_id(&store, acct);
    assert_eq!(store.uids(inbox).unwrap(), vec![1, 2, 4], "{tag}");
    assert!(
        store.flags_by_uid(inbox, 2).unwrap().unwrap().flagged,
        "{tag}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn delta_sync_with_qresync() {
    delta_sync_case("qresync", &[], true).await;
}

#[tokio::test]
async fn delta_sync_with_condstore_only() {
    delta_sync_case("condstore", &["QRESYNC"], false).await;
}

#[tokio::test]
async fn delta_sync_without_condstore_or_esearch() {
    delta_sync_case(
        "plain",
        &["QRESYNC", "CONDSTORE", "ESEARCH", "LITERAL+"],
        false,
    )
    .await;
}

#[tokio::test]
async fn uidvalidity_change_invalidates_only_that_mailbox() {
    let fake = FakeImap::new();
    fake.with(|s| {
        s.mailboxes
            .get_mut("Archive")
            .unwrap()
            .add(&sample_message(50, "Archived"), &[]);
    });
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("uidvalidity");
    let c = cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint));
    sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    let inbox = inbox_id(&store, acct);
    let archive = store.mailbox_by_name(acct, "Archive").unwrap().unwrap().id;
    assert_eq!(store.message_count(archive).unwrap(), 1);

    // The server recreates INBOX: new UIDVALIDITY, UIDs reused for new mail.
    fake.with(|s| {
        let mut fresh = testserver::Mailbox::new(1001);
        fresh.add(&sample_message(90, "Reborn A"), &[]);
        fresh.add(&sample_message(91, "Reborn B"), &[]);
        s.mailboxes.insert("INBOX".into(), fresh);
    });
    let r = sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    assert!(r.totals.invalidated);
    assert_eq!(store.uids(inbox).unwrap(), vec![1, 2]);
    assert_eq!(store.search("Reborn").unwrap().len(), 2);
    assert!(
        store.search("Hello").unwrap().is_empty(),
        "stale cache must be gone"
    );
    assert_eq!(
        store.message_count(archive).unwrap(),
        1,
        "other mailbox untouched"
    );
    assert_eq!(
        store.mailbox(inbox).unwrap().unwrap().sync.uidvalidity,
        Some(1001)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn interrupted_initial_sync_checkpoints_uidvalidity_and_resumes() {
    let fake = FakeImap::new();
    let total = sync::HEADER_BATCH + 5;
    fake.with(|s| {
        let inbox = s.mailboxes.get_mut("INBOX").unwrap();
        // FakeImap::new already seeded UIDs 1..=3.
        for i in 4..=total {
            inbox.add(&sample_message(i, &format!("Hello {i}")), &[]);
        }
        // Drop the connection right before the second header batch (101..=105).
        s.drop_when = Some((0, "UID FETCH 101:"));
    });
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("resume-uv");
    let c = cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint));

    // First attempt fails mid-sync after committing the first 100 headers.
    let err = sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap_err();
    assert!(err.is_transient(), "expected transient error, got {err:?}");

    let inbox = inbox_id(&store, acct);
    let row = store.mailbox(inbox).unwrap().unwrap();
    assert_eq!(row.sync.uidvalidity, Some(1000));
    assert_eq!(row.sync.highestmodseq, None);
    assert_eq!(row.sync.uidnext, None);
    assert_eq!(
        store.message_count(inbox).unwrap(),
        i64::from(sync::HEADER_BATCH)
    );

    // Second attempt sees matching UIDVALIDITY, keeps cached headers, does not
    // re-invalidate, and fetches only the remaining 5 messages.
    let r = sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    assert!(!r.totals.invalidated);
    assert_eq!(r.totals.new_messages, 5);
    assert_eq!(store.message_count(inbox).unwrap(), i64::from(total));

    let row = store.mailbox(inbox).unwrap().unwrap();
    assert_eq!(row.sync.uidvalidity, Some(1000));
    assert!(row.sync.highestmodseq.is_some());
    assert!(row.sync.uidnext.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn reconnects_after_mid_sync_drop_without_duplicates() {
    let fake = FakeImap::new();
    fake.with(|s| s.drop_when = Some((0, "UID FETCH")));
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("reconnect");
    let policy = sync::RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(20),
        max_delay: Duration::from_millis(100),
    };
    let r = sync::sync_account_with_retry(
        &cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint)),
        &cred(),
        &mut store,
        acct,
        policy,
    )
    .await
    .unwrap();
    assert_eq!(r.attempts, 2);
    assert_eq!(fake.with(|s| s.connections), 2);
    assert_eq!(store.message_count(inbox_id(&store, acct)).unwrap(), 3);

    // Non-transient errors are not retried.
    let (mut store2, acct2, dir2) = temp_store("reconnect-nontransient");
    let wrong = CertFingerprint::of_der(b"nope");
    let r = sync::sync_account_with_retry(
        &cfg(addr, TrustPolicy::Pinned(wrong)),
        &cred(),
        &mut store2,
        acct2,
        policy,
    )
    .await;
    assert!(matches!(r, Err(ImapError::PinMismatch { .. })));
    assert_eq!(fake.with(|s| s.connections), 3);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
}

#[tokio::test]
async fn idle_wakes_on_new_mail_and_honours_stop() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let mut s = connect_fake(&fake, addr).await;
    s.select("INBOX", None).await.unwrap();

    let f2 = fake.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        f2.with(|s| {
            s.mailboxes
                .get_mut("INBOX")
                .unwrap()
                .add(&sample_message(9, "New"), &[])
        });
        f2.notify.notify_one();
    });
    let out = s
        .idle(Duration::from_secs(5), std::future::pending())
        .await
        .unwrap();
    assert!(!out.stopped);
    assert!(out.events.contains(&Event::Exists(4)), "{:?}", out.events);

    let out = s.idle(Duration::from_secs(5), async {}).await.unwrap();
    assert!(out.stopped);
    s.noop().await.unwrap();
    s.logout().await.unwrap();
}

// ---------------------------------------------------------------------------
// Offline queue
// ---------------------------------------------------------------------------

#[tokio::test]
async fn offline_actions_apply_locally_then_replay_on_reconnect() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("queue");
    let c = cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint));
    sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    let inbox = inbox_id(&store, acct);

    // Offline: queue four actions.
    let blob = store
        .blobs()
        .put(&sample_message(70, "Draft copy"))
        .unwrap();
    let actions = [
        Action::SetFlags {
            mailbox: "INBOX".into(),
            uidvalidity: 1000,
            uids: vec![1],
            add: MessageFlags {
                flagged: true,
                ..MessageFlags::default()
            },
            remove: MessageFlags {
                seen: true,
                ..MessageFlags::default()
            },
        },
        Action::Move {
            mailbox: "INBOX".into(),
            uidvalidity: 1000,
            uids: vec![2],
            destination: "Archive".into(),
        },
        Action::Delete {
            mailbox: "INBOX".into(),
            uidvalidity: 1000,
            uids: vec![3],
            expunge: true,
        },
        Action::Append {
            mailbox: "Archive".into(),
            blob: blob.as_str().to_owned(),
            flags: MessageFlags {
                seen: true,
                ..MessageFlags::default()
            },
            message_id: Some("msg70@example.com".into()),
        },
    ];
    for a in &actions {
        queue::enqueue(&mut store, acct, a).unwrap();
    }
    // Local effects are immediate.
    let f1 = store.flags_by_uid(inbox, 1).unwrap().unwrap();
    assert!(f1.flagged && !f1.seen);
    // Moved/expunged rows are hidden (undoable), not dropped, until the
    // server confirms.
    assert_eq!(store.message_count(inbox).unwrap(), 1);
    assert_eq!(store.uids(inbox).unwrap(), vec![1, 2, 3]);
    assert_eq!(store.pending_action_count().unwrap(), 4);

    // Reconnect: replay, then sync.
    let r = sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    assert_eq!(r.replay.completed, 4);
    assert_eq!(store.pending_action_count().unwrap(), 0);
    // The sync after the replay drops the rows the server no longer has.
    assert_eq!(store.uids(inbox).unwrap(), vec![1]);
    fake.with(|s| {
        let inbox = &s.mailboxes["INBOX"];
        assert_eq!(inbox.msgs.len(), 1);
        assert!(inbox.msgs[0].flags.contains("\\Flagged"));
        assert!(!inbox.msgs[0].flags.contains("\\Seen"));
        let archive = &s.mailboxes["Archive"];
        assert_eq!(archive.msgs.len(), 2);
        assert!(archive.msgs[1].flags.contains("\\Seen"));
    });
    let archive = store.mailbox_by_name(acct, "Archive").unwrap().unwrap().id;
    assert_eq!(store.message_count(archive).unwrap(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn conflicting_refused_and_corrupt_actions_are_parked_as_failed() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("queue-fail");
    let c = cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint));
    sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();

    queue::enqueue(
        &mut store,
        acct,
        &Action::Delete {
            mailbox: "INBOX".into(),
            uidvalidity: 999, // stale
            uids: vec![1],
            expunge: true,
        },
    )
    .unwrap();
    queue::enqueue(
        &mut store,
        acct,
        &Action::Move {
            mailbox: "INBOX".into(),
            uidvalidity: 1000,
            uids: vec![2],
            destination: "Nowhere".into(),
        },
    )
    .unwrap();
    store.enqueue_action(acct, "move", "{not json").unwrap();

    let mut s = connect_fake(&fake, addr).await;
    let r = queue::replay(&mut s, &mut store, acct).await.unwrap();
    assert_eq!(r.failed, 3);
    assert_eq!(r.completed, 0);
    let failed = store.failed_actions(acct).unwrap();
    assert_eq!(failed.len(), 3);
    assert!(failed[0]
        .last_error
        .as_deref()
        .unwrap()
        .contains("UIDVALIDITY"));
    // Nothing was deleted on the server by the stale action.
    assert_eq!(fake.with(|s| s.mailboxes["INBOX"].msgs.len()), 3);
    // Parking a refused move/delete shows its hidden rows again at once; the
    // next sync (full, the checkpoint was cleared) reconciles with the server.
    let inbox = inbox_id(&store, acct);
    assert_eq!(store.message_count(inbox).unwrap(), 3);
    let r = sync::sync_mailbox(&mut s, &mut store, inbox).await.unwrap();
    assert!(!r.used_qresync);
    assert_eq!(store.uids(inbox).unwrap(), vec![1, 2, 3]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Undo (ADR-0029): a held move is not replayed inside its window, can be
/// withdrawn exactly (server untouched), and a move that already ran is
/// reversed by Message-ID — idempotently.
#[tokio::test]
async fn held_moves_withdraw_exactly_and_undo_by_message_id_after_replay() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("queue-undo");
    let c = cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint));
    sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    let inbox = inbox_id(&store, acct);
    let mv = |uid| Action::Move {
        mailbox: "INBOX".into(),
        uidvalidity: 1000,
        uids: vec![uid],
        destination: "Archive".into(),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let later = i64::try_from(now).unwrap() + 3600;

    let held = queue::enqueue_held(&mut store, acct, &mv(1), later).unwrap();
    assert_eq!(store.message_count(inbox).unwrap(), 2);
    let mut s = connect_fake(&fake, addr).await;
    let r = queue::replay(&mut s, &mut store, acct).await.unwrap();
    assert_eq!((r.completed, r.failed), (0, 0), "held inside its window");
    assert_eq!(fake.with(|s| s.mailboxes["INBOX"].msgs.len()), 3);

    // Undo inside the window: withdrawn and shown again; nothing hit the wire.
    assert!(store.cancel_unstarted_action(held).unwrap());
    queue::revert_locally(&mut store, acct, &mv(1)).unwrap();
    assert_eq!(store.message_count(inbox).unwrap(), 3);
    assert_eq!(store.pending_action_count().unwrap(), 0);

    // A move that already ran is reversed by Message-ID.
    queue::enqueue(&mut store, acct, &mv(2)).unwrap();
    let r = queue::replay(&mut s, &mut store, acct).await.unwrap();
    assert_eq!(r.completed, 1);
    assert_eq!(fake.with(|s| s.mailboxes["INBOX"].msgs.len()), 2);
    let back = Action::MoveByMessageId {
        mailbox: "Archive".into(),
        message_ids: vec!["msg2@example.com".into()],
        destination: "INBOX".into(),
    };
    for _ in 0..2 {
        queue::enqueue(&mut store, acct, &back).unwrap();
        let r = queue::replay(&mut s, &mut store, acct).await.unwrap();
        assert_eq!((r.completed, r.failed), (1, 0));
        assert_eq!(fake.with(|s| s.mailboxes["INBOX"].msgs.len()), 3);
        assert_eq!(fake.with(|s| s.mailboxes["Archive"].msgs.len()), 0);
    }

    // Empty or oversized inverse lists are refused before anything is queued.
    for ids in [
        Vec::new(),
        vec!["a@x".to_owned(); queue::MAX_MESSAGE_IDS + 1],
    ] {
        let bad = Action::MoveByMessageId {
            mailbox: "Archive".into(),
            message_ids: ids,
            destination: "INBOX".into(),
        };
        assert!(queue::enqueue(&mut store, acct, &bad).is_err());
    }
    assert_eq!(store.pending_action_count().unwrap(), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn append_replay_after_unknown_outcome_does_not_duplicate() {
    let fake = FakeImap::new();
    fake.with(|s| {
        s.mailboxes
            .get_mut("Archive")
            .unwrap()
            .add(&sample_message(77, "Sent copy"), &[]);
    });
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("append-idem");
    let blob = store.blobs().put(&sample_message(77, "Sent copy")).unwrap();
    let id = queue::enqueue(
        &mut store,
        acct,
        &Action::Append {
            mailbox: "Archive".into(),
            blob: blob.as_str().to_owned(),
            flags: MessageFlags::default(),
            message_id: Some("msg77@example.com".into()),
        },
    )
    .unwrap();
    // A previous attempt started but its outcome was lost.
    store.begin_action_attempt(id).unwrap();
    let mut s = connect_fake(&fake, addr).await;
    let r = queue::replay(&mut s, &mut store, acct).await.unwrap();
    assert_eq!(r.completed, 1);
    assert_eq!(fake.with(|s| s.mailboxes["Archive"].msgs.len()), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// Sent dedup (Phase 3): the provider already filed the Sent copy on
/// submission, so even a *first* APPEND attempt must not add a second one.
#[tokio::test]
async fn first_append_skips_when_the_provider_already_filed_the_copy() {
    let fake = FakeImap::new();
    fake.with(|s| {
        s.mailboxes
            .get_mut("Archive")
            .unwrap()
            .add(&sample_message(78, "Auto-saved"), &[]);
    });
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("append-provider");
    let blob = store
        .blobs()
        .put(&sample_message(78, "Auto-saved"))
        .unwrap();
    queue::enqueue(
        &mut store,
        acct,
        &Action::Append {
            mailbox: "Archive".into(),
            blob: blob.as_str().to_owned(),
            flags: MessageFlags::default(),
            message_id: Some("msg78@example.com".into()),
        },
    )
    .unwrap();
    let mut s = connect_fake(&fake, addr).await;
    let r = queue::replay(&mut s, &mut store, acct).await.unwrap();
    assert_eq!(r.completed, 1);
    assert_eq!(fake.with(|s| s.mailboxes["Archive"].msgs.len()), 1);
    assert!(fake.with(|s| s.log.iter().all(|l| !l.contains("APPEND"))));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn move_falls_back_safely_without_move_capability() {
    let fake = FakeImap::new();
    fake.with(|s| s.caps.retain(|c| *c != "MOVE"));
    let addr = fake.start().await;
    let mut s = connect_fake(&fake, addr).await;
    s.select("INBOX", None).await.unwrap();
    let out = s
        .uid_move(&UidSet::from_uids(&[1]), "Archive")
        .await
        .unwrap();
    assert_eq!(out, MoveOutcome::CopiedAndExpunged);
    assert_eq!(
        fake.with(|s| (
            s.mailboxes["INBOX"].msgs.len(),
            s.mailboxes["Archive"].msgs.len()
        )),
        (2, 1)
    );

    let fake = FakeImap::new();
    fake.with(|s| s.caps.retain(|c| *c != "MOVE" && *c != "UIDPLUS"));
    let addr = fake.start().await;
    let mut s = connect_fake(&fake, addr).await;
    s.select("INBOX", None).await.unwrap();
    let out = s
        .uid_move(&UidSet::from_uids(&[1]), "Archive")
        .await
        .unwrap();
    assert_eq!(out, MoveOutcome::CopiedAndFlagged);
    // No mailbox-wide EXPUNGE: the original stays, flagged \Deleted.
    fake.with(|s| {
        assert_eq!(s.mailboxes["INBOX"].msgs.len(), 3);
        assert!(s.mailboxes["INBOX"].msgs[0].flags.contains("\\Deleted"));
        assert!(s.log.iter().all(|l| !l.ends_with(" EXPUNGE")));
    });
}

#[tokio::test]
async fn create_and_delete_mailbox_with_inbox_guard() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let mut s = connect_fake(&fake, addr).await;
    s.create_mailbox("Projects").await.unwrap();
    assert!(fake.with(|s| s.mailboxes.contains_key("Projects")));
    assert!(matches!(
        s.create_mailbox("Projects").await,
        Err(ImapError::CommandFailed { .. })
    ));
    s.delete_mailbox("Projects").await.unwrap();
    assert!(matches!(
        s.delete_mailbox("inbox").await,
        Err(ImapError::InvalidArgument(_))
    ));
    assert!(fake.with(|s| s.log.iter().all(|l| !l.contains("DELETE inbox"))));
}

/// Regression (found against Dovecot 2.4): deleting the selected mailbox made
/// the server send BYE and drop the session. The client now UNSELECTs first
/// (never CLOSE, which would expunge) and the session stays usable.
#[tokio::test]
async fn deleting_the_selected_mailbox_unselects_first_and_keeps_the_session() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let mut s = connect_fake(&fake, addr).await;
    s.create_mailbox("Scratch").await.unwrap();
    s.select("Scratch", None).await.unwrap();
    s.delete_mailbox("Scratch").await.unwrap();
    assert!(s.selected().is_none());
    s.noop().await.unwrap();
    let log = fake.with(|s| s.log.clone());
    assert!(log.iter().any(|l| l.ends_with("UNSELECT")), "{log:?}");
    assert!(log.iter().all(|l| !l.contains("CLOSE")), "{log:?}");
}

/// Without UNSELECT the client must still never delete the selected
/// mailbox (BYE on Dovecot) and never CLOSE (expunge): it moves away with
/// a read-only EXAMINE INBOX first (0.5).
#[tokio::test]
async fn deleting_the_selected_mailbox_without_unselect_examines_inbox_first() {
    let fake = FakeImap::new();
    fake.with(|s| s.caps.retain(|c| *c != "UNSELECT"));
    let addr = fake.start().await;
    let mut s = connect_fake(&fake, addr).await;
    s.create_mailbox("Scratch").await.unwrap();
    s.select("Scratch", None).await.unwrap();
    s.delete_mailbox("Scratch").await.unwrap();
    assert_eq!(s.selected().map(|m| m.name.as_str()), Some("INBOX"));
    assert!(s.selected().unwrap().read_only);
    s.noop().await.unwrap();
    let log = fake.with(|s| s.log.clone());
    assert!(
        log.iter()
            .all(|l| !l.contains("UNSELECT") && !l.contains("CLOSE")),
        "{log:?}"
    );
    assert!(log.iter().any(|l| l.ends_with("EXAMINE INBOX")), "{log:?}");
}

/// 0.5 folder management: subscribe/unsubscribe, the read-only count, and a
/// user-typed name going out as validated modified UTF-7 (ADR-0081).
#[tokio::test]
async fn subscribe_count_and_encoded_names() {
    use crate::codec::names;
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let mut s = connect_fake(&fake, addr).await;
    let component = names::validate_component(" Café ", Some('/'), true).unwrap();
    let wire = names::child_wire_name(None, Some('/'), &component).unwrap();
    s.create_mailbox(&wire).await.unwrap();
    s.subscribe(&wire).await.unwrap();
    assert!(
        fake.with(|s| s.mailboxes.contains_key("Caf&AOk-") && s.subscribed.contains("Caf&AOk-"))
    );
    assert_eq!(s.message_count_of("INBOX").await.unwrap(), 3);
    assert_eq!(s.message_count_of(&wire).await.unwrap(), 0);
    s.delete_mailbox(&wire).await.unwrap();
    s.unsubscribe(&wire).await.unwrap();
    assert!(fake.with(|s| !s.mailboxes.contains_key("Caf&AOk-") && s.subscribed.is_empty()));
    // Examining never sets \Seen.
    let log = fake.with(|s| s.log.clone());
    assert!(
        log.iter()
            .all(|l| !l.contains("SELECT \"INBOX\"") && !l.ends_with("SELECT INBOX")),
        "{log:?}"
    );
    // Injection through a name is impossible even past the validator.
    assert!(matches!(
        s.create_mailbox("x\r\nA1 DELETE INBOX").await,
        Err(ImapError::InvalidArgument(_))
    ));
    assert!(matches!(
        s.subscribe("x\0y").await,
        Err(ImapError::InvalidArgument(_))
    ));
}

#[tokio::test]
async fn oauth2_mechanisms_send_expected_sasl_and_require_capability() {
    for mech in [OAuth2Mechanism::XOAuth2, OAuth2Mechanism::OAuthBearer] {
        let (addr, fp) = tls_script(move |mut io| async move {
            io.send(b"* OK [CAPABILITY IMAP4rev1 AUTH=XOAUTH2 AUTH=OAUTHBEARER SASL-IR] hi\r\n").await;
            let (tag, rest) = io.command().await.unwrap();
            let (name, b64) = rest
                .strip_prefix("AUTHENTICATE ")
                .and_then(|r| r.split_once(' '))
                .unwrap();
            let expected_raw = match name {
                "XOAUTH2" => "user=alice@example.com\x01auth=Bearer tok-123\x01\x01".to_owned(),
                _ => format!("n,a=alice@example.com,\x01host=localhost\x01port={}\x01auth=Bearer tok-123\x01\x01", 0),
            };
            // The port differs per run; compare everything but the port.
            let got = String::from_utf8(
                base64_decode(b64),
            )
            .unwrap();
            let strip_port = |s: &str| s.split('\x01').filter(|p| !p.starts_with("port=")).collect::<Vec<_>>().join("\x01");
            let ok = strip_port(&got) == strip_port(&expected_raw);
            let st = if ok { "OK" } else { "NO" };
            io.send(format!("{tag} {st} [CAPABILITY IMAP4rev1] done\r\n").as_bytes()).await;
        })
        .await;
        let cred = Credential::OAuth2 {
            username: "alice@example.com".into(),
            access_token: SecretString::from("tok-123"),
            mechanism: mech,
        };
        let r = Client::connect(&cfg(addr, TrustPolicy::Pinned(fp)))
            .await
            .unwrap()
            .authenticate(&cred)
            .await;
        assert!(r.is_ok(), "{mech:?}: {r:?}");
    }

    // A server that does not advertise the mechanism gets nothing.
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let cred = Credential::OAuth2 {
        username: "alice@example.com".into(),
        access_token: SecretString::from("tok-123"),
        mechanism: OAuth2Mechanism::XOAuth2,
    };
    let r = Client::connect(&cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint)))
        .await
        .unwrap()
        .authenticate(&cred)
        .await;
    assert!(matches!(r, Err(ImapError::NoAuthMechanism)), "{r:?}");
    assert!(fake.with(|s| s.log.iter().all(|l| !l.contains("AUTHENTICATE"))));
}

/// Minimal standard base64 decoder for test assertions.
fn base64_decode(s: &str) -> Vec<u8> {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes().filter(|&c| c != b'=') {
        let v = u32::try_from(A.iter().position(|&a| a == c).unwrap()).unwrap();
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).unwrap());
        }
    }
    out
}

#[tokio::test]
async fn hostile_search_ranges_and_exists_are_bounded() {
    // ESEARCH claims every possible UID in a 1-message mailbox.
    let (addr, fp) = tls_script(|mut io| async move {
        io.send(b"* OK [CAPABILITY IMAP4rev1 AUTH=PLAIN SASL-IR ESEARCH] hi\r\n")
            .await;
        let (tag, _) = io.command().await.unwrap();
        io.send(format!("{tag} OK [CAPABILITY IMAP4rev1 ESEARCH] in\r\n").as_bytes())
            .await;
        select_ok(&mut io).await;
        let (tag, _) = io.command().await.unwrap();
        io.send(
            format!("* ESEARCH (TAG \"{tag}\") UID ALL 1:4294967295\r\n{tag} OK s\r\n").as_bytes(),
        )
        .await;
    })
    .await;
    let mut s = hostile_session(addr, fp, Limits::default()).await;
    s.select("INBOX", None).await.unwrap();
    let r = s.uid_search_from(1).await;
    assert!(matches!(r, Err(ImapError::Protocol(_))), "{r:?}");

    // EXISTS beyond the hard cap is refused at SELECT.
    let (addr, fp) = tls_script(|mut io| async move {
        prologue(&mut io).await;
        let (tag, _) = io.command().await.unwrap();
        io.send(
            format!("* 4294967295 EXISTS\r\n* OK [UIDVALIDITY 1] v\r\n{tag} OK s\r\n").as_bytes(),
        )
        .await;
    })
    .await;
    let mut s = hostile_session(addr, fp, Limits::default()).await;
    assert!(matches!(
        s.select("INBOX", None).await,
        Err(ImapError::Protocol(_))
    ));
}

#[tokio::test]
async fn oversized_header_block_is_stored_unparsed_and_sync_continues() {
    let fake = FakeImap::new();
    fake.with(|s| {
        let huge = format!(
            "Subject: {}\r\nMessage-ID: <huge@example.com>\r\n\r\nbody\r\n",
            "A".repeat(64 * 1024)
        );
        s.mailboxes
            .get_mut("INBOX")
            .unwrap()
            .add(huge.as_bytes(), &[]);
    });
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("hugeheader");
    let mut c = cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint));
    c.limits.max_header_bytes = 16 * 1024;
    let r = sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    assert_eq!(r.totals.new_messages, 4);
    let inbox = inbox_id(&store, acct);
    assert_eq!(store.uids(inbox).unwrap(), vec![1, 2, 3, 4]);
    assert_eq!(store.search("Hello").unwrap().len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn session_debug_output_has_no_secrets_or_message_bytes() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let mut s = connect_fake(&fake, addr).await;
    s.select("INBOX", None).await.unwrap();
    let id = 1;
    let _ = s.uid_fetch_body(id).await.unwrap();
    let dbg = format!("{s:?}");
    assert!(!dbg.contains(PASSWORD));
    assert!(!dbg.contains("zebra1"), "{dbg}");
}

/// Phase 5 drafts: a superseded draft copy is removed by Message-ID, and
/// only an exact Message-ID match is ever removed (SEARCH HEADER is a
/// substring match: a decoy that merely mentions the id must survive).
#[tokio::test]
async fn delete_by_message_id_removes_only_exact_matches() {
    let draft = |id: &str, extra: &str| {
        format!(
            "From: alice@example.com\r\nSubject: draft\r\nMessage-ID: <{id}>\r\n{extra}\
Content-Type: text/plain\r\n\r\ndraft body\r\n"
        )
        .into_bytes()
    };
    let fake = FakeImap::new();
    fake.with(|s| {
        let a = s.mailboxes.get_mut("Archive").unwrap();
        a.add(&draft("v1.posthutch@example.com", ""), &["\\Draft"]);
        // Decoys: the id in References, in the body, and as a prefix.
        a.add(
            &draft(
                "other@example.com",
                "References: <v1.posthutch@example.com>\r\n",
            ),
            &[],
        );
        a.add(
            &b"From: x@example.com\r\nMessage-ID: <decoy@example.com>\r\n\r\nsee <v1.posthutch@example.com>\r\n"[..],
            &[],
        );
        a.add(&draft("v1.posthutch@example.com.evil", ""), &[]);
    });
    let addr = fake.start().await;
    let (mut store, acct, dir) = temp_store("delete-by-mid");
    let c = cfg(addr, TrustPolicy::Pinned(fake.cert.fingerprint));
    sync::sync_account(&c, &cred(), &mut store, acct)
        .await
        .unwrap();
    let mut s = connect_fake(&fake, addr).await;
    let archive = store.mailbox_by_name(acct, "Archive").unwrap().unwrap().id;
    assert_eq!(store.message_count(archive).unwrap(), 4);

    let gone = Action::DeleteByMessageId {
        mailbox: "Archive".into(),
        message_ids: vec!["v1.posthutch@example.com".into()],
    };
    queue::enqueue(&mut store, acct, &gone).unwrap();
    // Hidden locally at once.
    assert_eq!(store.message_count(archive).unwrap(), 3);
    for _ in 0..2 {
        // Idempotent: a replay finds nothing left.
        let r = queue::replay(&mut s, &mut store, acct).await.unwrap();
        assert_eq!((r.completed, r.failed), (1, 0));
        assert_eq!(fake.with(|s| s.mailboxes["Archive"].msgs.len()), 3);
        queue::enqueue(&mut store, acct, &gone).unwrap();
    }
    let r = queue::replay(&mut s, &mut store, acct).await.unwrap();
    assert_eq!(r.completed, 1);
    // Exactly the draft was expunged (by UID, not mailbox-wide).
    assert!(fake.with(|s| s.log.iter().any(|l| l.contains("UID EXPUNGE"))));
    assert!(fake.with(|s| s.log.iter().all(|l| !l.ends_with(" EXPUNGE"))));
    // Empty and oversized lists are refused before queuing.
    for ids in [
        Vec::new(),
        vec!["a@x".to_owned(); queue::MAX_MESSAGE_IDS + 1],
    ] {
        let bad = Action::DeleteByMessageId {
            mailbox: "Archive".into(),
            message_ids: ids,
        };
        assert!(queue::enqueue(&mut store, acct, &bad).is_err());
    }
    let _ = std::fs::remove_dir_all(dir);
}
