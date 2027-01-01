//! SMTP submission and outbox tests against in-process TLS servers: TLS and
//! STARTTLS rules, auth, hostile replies, injection, and the outbox's
//! persist-first / once-only Sent copy guarantees. Synthetic data only;
//! nothing is relayed anywhere.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::assert_is_empty,
    clippy::many_single_char_names
)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use posthutch_auth::{Credential, OAuth2Mechanism, SecretString};
use posthutch_store::{AccountKind, NewAccount, OutboxState, Store};

use crate::compose::{build, Mailbox, OutgoingMessage};
use crate::error::SmtpError;
use crate::limits::Timeouts;
use crate::outbox::{self, OutboxPolicy, SentCopyPolicy};
use crate::session::{Client, Security, ServerConfig};
use crate::testserver::{self_signed, tls_script, FakeSmtp};
use crate::{CertFingerprint, TrustPolicy};

const T0: i64 = 1_700_000_000;

fn fast() -> Timeouts {
    Timeouts {
        connect: Duration::from_secs(5),
        tls_handshake: Duration::from_secs(5),
        io: Duration::from_millis(800),
        command: Duration::from_secs(3),
        data: Duration::from_secs(3),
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

fn message() -> OutgoingMessage {
    OutgoingMessage {
        from: Some(Mailbox::named("Alice", "alice@example.com")),
        to: vec![Mailbox::new("bob@example.org")],
        bcc: vec![Mailbox::new("carol@example.net")],
        subject: "Status".into(),
        text_body: "Hi Bob,\n.\n.leading dot\nbye\n".into(),
        ..OutgoingMessage::default()
    }
}

fn temp_store(tag: &str, kind: AccountKind) -> (Store, i64, PathBuf) {
    let dir = std::env::temp_dir().join(format!("posthutch-smtpt-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let acct = store
        .add_account(&NewAccount {
            kind,
            email: "alice@example.com",
            display_name: None,
        })
        .unwrap();
    (store, acct, dir)
}

fn fast_policy() -> OutboxPolicy {
    OutboxPolicy {
        max_attempts: 3,
        base_delay_secs: 10,
        max_delay_secs: 100,
    }
}

// ---------------------------------------------------------------------------
// TLS, STARTTLS, auth
// ---------------------------------------------------------------------------

#[tokio::test]
async fn self_signed_rejected_and_pin_enforced_before_anything_is_sent() {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let mut c = cfg(addr, fake.cert.fingerprint);
    c.trust = TrustPolicy::System;
    match Client::connect(&c).await {
        Err(SmtpError::UntrustedCertificate { fingerprint, .. }) => {
            assert_eq!(fingerprint, Some(fake.cert.fingerprint));
        }
        other => panic!("{other:?}"),
    }
    let other = self_signed(&["localhost"]).fingerprint;
    assert!(matches!(
        Client::connect(&cfg(addr, other)).await,
        Err(SmtpError::PinMismatch { .. })
    ));
    assert!(fake.with(|s| s.log.is_empty()));
}

#[tokio::test]
async fn starttls_upgrades_then_authenticates_and_sends() {
    let fake = FakeSmtp::new();
    let addr = fake.start_starttls().await;
    let mut c = cfg(addr, fake.cert.fingerprint);
    c.security = Security::StartTls;
    let mut s = outbox::connect(&c, &cred()).await.unwrap();
    let composed = build(&message(), T0).unwrap();
    s.send(&composed.envelope_from, &composed.recipients, &composed.raw)
        .await
        .unwrap();
    s.quit().await.unwrap();
    let log = fake.with(|s| s.log.clone());
    let tls_at = log.iter().position(|l| l == "STARTTLS").unwrap();
    assert!(
        log[..tls_at].iter().all(|l| !l.starts_with("AUTH")),
        "{log:?}"
    );
    assert_eq!(fake.with(|s| s.delivered.len()), 1);
}

async fn plain_script(ehlo: &'static [u8], starttls: &'static [u8]) -> SocketAddr {
    crate::testserver::listen(move |_, tcp| async move {
        let mut io = crate::testserver::ServerIo::new(tcp);
        io.send(b"220 hi\r\n").await;
        while let Some(line) = io.line().await {
            if line.starts_with("EHLO") {
                io.send(ehlo).await;
            } else if line == "STARTTLS" {
                io.send(starttls).await;
            } else {
                io.send(b"500 no\r\n").await;
            }
        }
    })
    .await
}

#[tokio::test]
async fn starttls_missing_refused_or_injected_aborts() {
    let fp = self_signed(&["localhost"]).fingerprint;
    let mk = |addr| {
        let mut c = cfg(addr, fp);
        c.security = Security::StartTls;
        c
    };
    let a = plain_script(b"250-hi\r\n250 AUTH PLAIN\r\n", b"220 go\r\n").await;
    assert!(matches!(
        Client::connect(&mk(a)).await,
        Err(SmtpError::StartTlsUnavailable)
    ));
    let a = plain_script(
        b"250-hi\r\n250 STARTTLS\r\n",
        b"454 4.7.0 TLS not available\r\n",
    )
    .await;
    assert!(matches!(
        Client::connect(&mk(a)).await,
        Err(SmtpError::StartTlsRefused(_))
    ));
    let a = plain_script(
        b"250-hi\r\n250 STARTTLS\r\n",
        b"220 go\r\n250-injected\r\n250 AUTH PLAIN\r\n",
    )
    .await;
    assert!(matches!(
        Client::connect(&mk(a)).await,
        Err(SmtpError::StartTlsInjection)
    ));
}

#[tokio::test]
async fn auth_plain_login_fallback_and_failures() {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    outbox::connect(&c, &cred())
        .await
        .unwrap()
        .quit()
        .await
        .unwrap();
    assert!(fake.with(|s| s.log.iter().any(|l| l.starts_with("AUTH PLAIN "))));

    fake.with(|s| {
        s.ext = vec!["AUTH LOGIN".into()];
        s.log.clear();
    });
    outbox::connect(&c, &cred())
        .await
        .unwrap()
        .quit()
        .await
        .unwrap();
    assert!(fake.with(|s| s.log.iter().any(|l| l == "AUTH LOGIN")));

    let bad = Credential::password("alice@example.com", SecretString::from("wrong-pw-xyz"));
    let err = outbox::connect(&c, &bad).await.unwrap_err();
    assert!(matches!(err, SmtpError::AuthFailed(_)), "{err:?}");
    assert!(!format!("{err} {err:?}").contains("wrong-pw-xyz"));

    fake.with(|s| s.ext = vec!["AUTH CRAM-MD5".into()]);
    assert!(matches!(
        outbox::connect(&c, &cred()).await,
        Err(SmtpError::NoAuthMechanism)
    ));
    let tok = Credential::OAuth2 {
        username: "alice@example.com".into(),
        access_token: SecretString::from("tok"),
        mechanism: OAuth2Mechanism::XOAuth2,
    };
    assert!(matches!(
        outbox::connect(&c, &tok).await,
        Err(SmtpError::NoAuthMechanism)
    ));
}

// ---------------------------------------------------------------------------
// Transactions
// ---------------------------------------------------------------------------

#[tokio::test]
async fn sends_exact_bytes_with_dot_stuffing_and_bcc_only_in_envelope() {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let composed = build(&message(), T0).unwrap();
    let mut s = outbox::connect(&c, &cred()).await.unwrap();
    let ok = s
        .send(&composed.envelope_from, &composed.recipients, &composed.raw)
        .await
        .unwrap();
    assert!(ok.reply.contains("queued"));
    s.quit().await.unwrap();
    let d = fake.with(|s| s.delivered[0].clone());
    assert_eq!(d.data, composed.raw, "byte-exact after un-stuffing");
    assert_eq!(d.from, "alice@example.com");
    assert_eq!(d.rcpts, ["bob@example.org", "carol@example.net"]);
    assert!(fake.with(|s| s
        .log
        .iter()
        .any(|l| l.starts_with("MAIL FROM:<alice@example.com> SIZE="))));
    let head = String::from_utf8_lossy(&d.data);
    assert!(!head.split("\r\n\r\n").next().unwrap().contains("carol@"));
}

#[tokio::test]
async fn refused_recipient_resets_and_sends_nothing() {
    let fake = FakeSmtp::new();
    fake.with(|s| {
        s.rcpt_reply
            .insert("carol@example.net".into(), "550 5.1.1 no such user".into());
    });
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let composed = build(&message(), T0).unwrap();
    let mut s = outbox::connect(&c, &cred()).await.unwrap();
    match s
        .send(&composed.envelope_from, &composed.recipients, &composed.raw)
        .await
    {
        Err(SmtpError::RecipientsRejected(r)) => {
            assert_eq!(r.len(), 1);
            assert_eq!(
                (r[0].recipient.as_str(), r[0].code),
                ("carol@example.net", 550)
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(fake.with(|s| s.delivered.is_empty()));
    assert!(fake.with(|s| s.log.iter().any(|l| l == "RSET")));
    assert!(fake.with(|s| s.log.iter().all(|l| l != "DATA")));
    // The session is still usable afterwards.
    s.noop().await.unwrap();
}

#[tokio::test]
async fn size_limits_and_injection_are_checked_before_sending() {
    let fake = FakeSmtp::new();
    fake.with(|s| s.ext = vec!["AUTH PLAIN".into(), "SIZE 100".into()]);
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let composed = build(&message(), T0).unwrap();
    let mut s = outbox::connect(&c, &cred()).await.unwrap();
    assert!(matches!(
        s.send(&composed.envelope_from, &composed.recipients, &composed.raw)
            .await,
        Err(SmtpError::MessageTooLarge { limit: 100, .. })
    ));
    let rcpt = vec!["bob@example.org>\r\nRCPT TO:<evil@example.com".to_owned()];
    assert!(matches!(
        s.send("alice@example.com", &rcpt, b"x\r\n").await,
        Err(SmtpError::InvalidArgument(_))
    ));
    assert!(matches!(
        s.send("alice@example.com\r\nRSET", &composed.recipients, b"x\r\n")
            .await,
        Err(SmtpError::InvalidArgument(_))
    ));
    assert!(matches!(
        s.send("alice@example.com", &composed.recipients, b"bare\nlf\r\n")
            .await,
        Err(SmtpError::InvalidArgument(_))
    ));
    // 8-bit data needs 8BITMIME (not advertised here).
    assert!(matches!(
        s.send(
            "alice@example.com",
            &composed.recipients,
            "é\r\n".as_bytes()
        )
        .await,
        Err(SmtpError::MissingCapability("8BITMIME"))
    ));
    assert!(fake.with(|s| s.log.iter().all(|l| !l.starts_with("MAIL"))));
}

async fn hostile(script: &'static [u8]) -> SmtpError {
    let (addr, fp) = tls_script(move |mut io| async move {
        io.send(script).await;
        tokio::time::sleep(Duration::from_secs(10)).await;
    })
    .await;
    Client::connect(&cfg(addr, fp)).await.unwrap_err()
}

/// Phase 8 #4: a greeting dripped one byte every 100 ms (inside the 800 ms
/// per-read timeout, never finishing the reply) is cut off by the
/// per-command deadline instead of holding the connection open forever.
#[tokio::test]
async fn slow_drip_greeting_hits_the_command_deadline() {
    let (addr, fp) = tls_script(|mut io| async move {
        io.send(b"220-").await;
        for i in 0u32..600 {
            let b: &[u8] = if i % 8 == 7 { b"\r\n220-" } else { b"x" };
            io.send(b).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    let start = std::time::Instant::now();
    let r = Client::connect(&cfg(addr, fp)).await;
    let took = start.elapsed();
    assert!(matches!(r, Err(SmtpError::Timeout(_))), "{:?}", r.err());
    assert!(took < Duration::from_secs(6), "took {took:?}");
}

#[tokio::test]
async fn hostile_replies_fail_closed() {
    let mut endless = b"220 ".to_vec();
    endless.extend(std::iter::repeat_n(b'A', 50_000));
    let endless: &'static [u8] = Box::leak(endless.into_boxed_slice());
    assert!(matches!(
        hostile(endless).await,
        SmtpError::LineTooLong { .. }
    ));
    let many: &'static [u8] = Box::leak("220-x\r\n".repeat(500).into_boxed_str()).as_bytes();
    assert!(matches!(
        hostile(many).await,
        SmtpError::ReplyTooLong { .. }
    ));
    assert!(matches!(
        hostile(b"220-a\r\n250 b\r\n").await,
        SmtpError::Protocol(_)
    ));
    assert!(matches!(
        hostile(b"* OK IMAP4rev1\r\n").await,
        SmtpError::Protocol(_)
    ));
    assert!(matches!(
        hostile(b"554 5.3.2 go away \x1b[31m\r\n").await,
        SmtpError::Rejected { code: 554, permanent: true, ref text } if !text.contains('\u{1b}')
    ));
    let start = std::time::Instant::now();
    assert!(matches!(hostile(b"").await, SmtpError::Timeout(_)));
    assert!(start.elapsed() < Duration::from_secs(5));
}

// ---------------------------------------------------------------------------
// Outbox
// ---------------------------------------------------------------------------

#[tokio::test]
async fn outbox_sends_once_and_queues_exactly_one_sent_copy() {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("once", AccountKind::Imap);
    let composed = build(&message(), T0).unwrap();
    let id = outbox::queue_message(&mut store, acct, &composed, T0).unwrap();
    // Queuing the same message again does not create a second send.
    assert_eq!(
        outbox::queue_message(&mut store, acct, &composed, T0).unwrap(),
        id
    );
    let copy = SentCopyPolicy::ImapAppend {
        mailbox: "Sent".into(),
    };
    let r = outbox::process_outbox(&c, &cred(), &mut store, acct, &copy, T0, fast_policy())
        .await
        .unwrap();
    assert_eq!(r.sent, 1);
    let r = outbox::process_outbox(
        &c,
        &cred(),
        &mut store,
        acct,
        &copy,
        T0 + 1000,
        fast_policy(),
    )
    .await
    .unwrap();
    assert_eq!(r.sent, 0);
    assert_eq!(fake.with(|s| s.delivered.len()), 1);
    let row = store.outbox_get(id).unwrap().unwrap();
    assert_eq!(row.state, OutboxState::Sent);
    let actions = store.pending_actions(acct).unwrap();
    assert_eq!(actions.len(), 1, "exactly one Sent copy queued");
    let action = posthutch_core::Action::from_payload(&actions[0].payload).unwrap();
    match action {
        posthutch_core::Action::Append {
            mailbox,
            message_id,
            flags,
            ..
        } => {
            assert_eq!(mailbox, "Sent");
            assert_eq!(message_id.as_deref(), Some(composed.message_id.as_str()));
            assert!(flags.seen);
        }
        other => panic!("{other:?}"),
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn crash_after_data_is_retried_but_the_sent_copy_is_filed_once() {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("crash", AccountKind::Pop3);
    let composed = build(&message(), T0).unwrap();
    let id = outbox::queue_message(&mut store, acct, &composed, T0).unwrap();

    // The server takes the data but the connection dies before the reply:
    // outcome unknown.
    fake.with(|s| s.drop_after_data = true);
    let r = outbox::process_outbox(
        &c,
        &cred(),
        &mut store,
        acct,
        &SentCopyPolicy::LocalFolder,
        T0,
        fast_policy(),
    )
    .await
    .unwrap();
    assert_eq!((r.sent, r.retry_later), (0, 1));
    let row = store.outbox_get(id).unwrap().unwrap();
    assert_eq!(row.state, OutboxState::Queued);
    assert!(row.next_attempt_at > T0);

    // App restart: a new store handle; the retry is due later.
    drop(store);
    let mut store = Store::open(&dir).unwrap();
    fake.with(|s| s.drop_after_data = false);
    let later = row.next_attempt_at;
    for t in [later, later + 10_000] {
        outbox::process_outbox(
            &c,
            &cred(),
            &mut store,
            acct,
            &SentCopyPolicy::LocalFolder,
            t,
            fast_policy(),
        )
        .await
        .unwrap();
    }
    // At-least-once delivery (same Message-ID twice at the server) ...
    let delivered = fake.with(|s| s.delivered.clone());
    assert_eq!(delivered.len(), 2);
    assert_eq!(delivered[0].data, delivered[1].data);
    // ... but exactly one Sent copy.
    let sent = store.mailbox_by_name(acct, "Sent").unwrap().unwrap().id;
    assert_eq!(store.message_count(sent).unwrap(), 1);
    assert_eq!(
        store
            .messages_with_message_id(sent, &composed.message_id)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store.outbox_get(id).unwrap().unwrap().state,
        OutboxState::Sent
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn crash_mid_attempt_before_send_is_recovered_on_restart() {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("restart", AccountKind::Imap);
    let composed = build(&message(), T0).unwrap();
    let id = outbox::queue_message(&mut store, acct, &composed, T0).unwrap();
    store.outbox_begin_attempt(id).unwrap(); // then the app "crashes"
    drop(store);
    let mut store = Store::open(&dir).unwrap();
    let r = outbox::process_outbox(
        &c,
        &cred(),
        &mut store,
        acct,
        &SentCopyPolicy::ProviderSaves,
        T0,
        fast_policy(),
    )
    .await
    .unwrap();
    assert_eq!(r.sent, 1);
    assert_eq!(fake.with(|s| s.delivered.len()), 1);
    assert_eq!(
        store.pending_action_count().unwrap(),
        0,
        "provider files its own copy"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn permanent_and_transient_failures_and_attempt_cap() {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("fail", AccountKind::Imap);
    let copy = SentCopyPolicy::ProviderSaves;

    // 554 after DATA: permanent, parked as failed, never retried.
    fake.with(|s| s.data_reply = "554 5.7.1 rejected as spam".into());
    let a = outbox::queue_message(&mut store, acct, &build(&message(), T0).unwrap(), T0).unwrap();
    let r = outbox::process_outbox(&c, &cred(), &mut store, acct, &copy, T0, fast_policy())
        .await
        .unwrap();
    assert_eq!(r.failed, 1);
    let row = store.outbox_get(a).unwrap().unwrap();
    assert_eq!(row.state, OutboxState::Failed);
    assert!(row.last_error.unwrap().contains("554"));

    // 451: transient, retried with backoff until the attempt cap.
    fake.with(|s| s.data_reply = "451 4.3.0 try again later".into());
    let b = outbox::queue_message(&mut store, acct, &build(&message(), T0).unwrap(), T0).unwrap();
    let mut t = T0;
    for _ in 0..3 {
        let r = outbox::process_outbox(&c, &cred(), &mut store, acct, &copy, t, fast_policy())
            .await
            .unwrap();
        assert_eq!(r.retry_later, 1);
        let row = store.outbox_get(b).unwrap().unwrap();
        assert_eq!(row.state, OutboxState::Queued);
        assert!(row.next_attempt_at > t);
        // Not due yet: nothing happens.
        let r = outbox::process_outbox(&c, &cred(), &mut store, acct, &copy, t, fast_policy())
            .await
            .unwrap();
        assert_eq!(r, crate::OutboxReport::default());
        t = row.next_attempt_at;
    }
    let r = outbox::process_outbox(&c, &cred(), &mut store, acct, &copy, t, fast_policy())
        .await
        .unwrap();
    assert_eq!(r.failed, 1);
    assert_eq!(
        store.outbox_get(b).unwrap().unwrap().state,
        OutboxState::Failed
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn auth_failure_is_an_account_error_and_leaves_mail_queued() {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let (mut store, acct, dir) = temp_store("authfail", AccountKind::Imap);
    let id = outbox::queue_message(&mut store, acct, &build(&message(), T0).unwrap(), T0).unwrap();
    let bad = Credential::password("alice@example.com", SecretString::from("nope"));
    let err = outbox::process_outbox(
        &c,
        &bad,
        &mut store,
        acct,
        &SentCopyPolicy::ProviderSaves,
        T0,
        fast_policy(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, SmtpError::AuthFailed(_)));
    let row = store.outbox_get(id).unwrap().unwrap();
    assert_eq!(row.state, OutboxState::Queued);
    assert!(fake.with(|s| s.delivered.is_empty()));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn debug_output_has_no_secrets() {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let c = cfg(addr, fake.cert.fingerprint);
    let s = outbox::connect(&c, &cred()).await.unwrap();
    let dbg = format!("{s:?} {:?}", cred());
    assert!(!dbg.contains("correct horse"), "{dbg}");
    s.quit().await.unwrap();
}
