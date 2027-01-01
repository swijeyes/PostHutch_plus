//! Opt-in SMTP integration test against a local SMTP sink (Mailpit), for
//! Phase 3 acceptance. Ignored by default; run with `just it-smtp` after
//! `eval "$(scripts/it-smtp-sink.sh up DIR)"`, which exports:
//!
//! - `POSTHUTCH_IT_SMTP_HOST`, `_STARTTLS_PORT`, `_TLS_PORT`
//! - `POSTHUTCH_IT_SMTP_POP3_STARTTLS_PORT`, `_POP3_TLS_PORT` — the sinks'
//!   POP3 (implicit TLS) endpoints, used to read the captured mail back
//! - `POSTHUTCH_IT_SMTP_USER`, `_PASS` (synthetic), `_PIN` (test cert)
//!
//! Recipients are `example.invalid` only; the sink has no relay.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines
)]

use posthutch_auth::{Credential, SecretString};
use posthutch_smtp::{
    compose, outbox, CertFingerprint, Mailbox, OutboxPolicy, OutgoingMessage, Security,
    SentCopyPolicy, ServerConfig, TrustPolicy,
};
use posthutch_store::{AccountKind, NewAccount, OutboxState, Store};

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} not set"))
}

fn now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

/// Reads every captured message back over the sink's POP3 (TLS).
async fn captured(port: u16, cred: &Credential, pin: CertFingerprint) -> Vec<Vec<u8>> {
    let mut cfg = posthutch_pop3::ServerConfig::new(
        env("POSTHUTCH_IT_SMTP_HOST"),
        port,
        posthutch_pop3::Security::ImplicitTls,
    );
    cfg.trust = TrustPolicy::Pinned(pin);
    let mut s = posthutch_pop3::sync::connect(&cfg, cred).await.unwrap();
    let list = s.list().await.unwrap();
    let mut out = Vec::new();
    for (n, _) in list {
        out.push(s.retr(n, 1 << 20).await.unwrap());
    }
    s.quit().await.unwrap();
    out
}

async fn run(security: Security, port_var: &str, pop3_var: &str) {
    let pin = CertFingerprint::from_hex(&env("POSTHUTCH_IT_SMTP_PIN")).unwrap();
    let cred = Credential::password(
        env("POSTHUTCH_IT_SMTP_USER"),
        SecretString::from(env("POSTHUTCH_IT_SMTP_PASS")),
    );
    let mut cfg = ServerConfig::new(
        env("POSTHUTCH_IT_SMTP_HOST"),
        env(port_var).parse().unwrap(),
        security,
    );
    cfg.trust = TrustPolicy::Pinned(pin);
    let pop3_port: u16 = env(pop3_var).parse().unwrap();
    let before = captured(pop3_port, &cred, pin).await.len();

    // Wrong pin / system trust are refused before any credential is sent.
    let mut wrong = cfg.clone();
    wrong.trust = TrustPolicy::Pinned(CertFingerprint::of_der(b"other"));
    assert!(outbox::connect(&wrong, &cred).await.is_err());
    let mut system = cfg.clone();
    system.trust = TrustPolicy::System;
    assert!(outbox::connect(&system, &cred).await.is_err());

    let dir = std::env::temp_dir().join(format!(
        "posthutch-it-smtp-{}-{}",
        env(port_var),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::open(&dir).unwrap();
    let acct = store
        .add_account(&NewAccount {
            kind: AccountKind::Pop3,
            email: "it@example.invalid",
            display_name: None,
        })
        .unwrap();
    let msg = OutgoingMessage {
        from: Some(Mailbox::named("IT Sender", "it@example.invalid")),
        to: vec![Mailbox::new("rcpt@example.invalid")],
        bcc: vec![Mailbox::new("hidden@example.invalid")],
        subject: "posthutch smtp it — ünïcode".into(),
        text_body: "line one\n.\n.dot-led line\n".into(),
        ..OutgoingMessage::default()
    };
    let composed = compose::build(&msg, now()).unwrap();
    let id = outbox::queue_message(&mut store, acct, &composed, now()).unwrap();
    let r = outbox::process_outbox(
        &cfg,
        &cred,
        &mut store,
        acct,
        &SentCopyPolicy::LocalFolder,
        now(),
        OutboxPolicy::default(),
    )
    .await
    .unwrap();
    assert_eq!(r.sent, 1, "{r:?}");
    assert_eq!(
        store.outbox_get(id).unwrap().unwrap().state,
        OutboxState::Sent
    );
    // A second run sends nothing more.
    let r = outbox::process_outbox(
        &cfg,
        &cred,
        &mut store,
        acct,
        &SentCopyPolicy::LocalFolder,
        now() + 10_000,
        OutboxPolicy::default(),
    )
    .await
    .unwrap();
    assert_eq!(r.sent, 0);
    let sent = store.mailbox_by_name(acct, "Sent").unwrap().unwrap().id;
    assert_eq!(store.message_count(sent).unwrap(), 1);

    let all = captured(pop3_port, &cred, pin).await;
    assert_eq!(all.len(), before + 1, "exactly one message captured");
    let got = all
        .iter()
        .find(|m| String::from_utf8_lossy(m).contains(&composed.message_id))
        .expect("our message");
    let text = String::from_utf8_lossy(got);
    assert!(text.contains("\r\n.\r\n.dot-led line\r\n"), "{text}");
    // Mailpit prepends its own trace headers (Return-Path, Received, and a
    // synthetic `Bcc:` built from the envelope); our own header block starts
    // at `From:` and must not mention the Bcc recipient.
    let head = text.split("\r\n\r\n").next().unwrap();
    let ours = &head[head.find("\r\nFrom: ").unwrap()..];
    assert!(
        !ours.contains("hidden@"),
        "Bcc must not appear in headers: {ours}"
    );
    // Mailpit's POP3 adds one trailing CRLF before the terminator, so
    // compare from our first header on.
    let from_at = got.windows(8).position(|w| w == b"\r\nFrom: ").unwrap() + 2;
    assert!(
        got[from_at..].starts_with(&composed.raw),
        "our bytes arrive unchanged"
    );

    // A recipient outside the allowed domain is refused; nothing is sent.
    let bad = OutgoingMessage {
        to: vec![Mailbox::new("someone@example.com")],
        bcc: Vec::new(),
        ..msg
    };
    let composed = compose::build(&bad, now()).unwrap();
    let mut s = outbox::connect(&cfg, &cred).await.unwrap();
    let err = s
        .send(&composed.envelope_from, &composed.recipients, &composed.raw)
        .await
        .unwrap_err();
    assert!(
        matches!(err, posthutch_smtp::SmtpError::RecipientsRejected(_)),
        "{err:?}"
    );
    s.quit().await.unwrap();
    assert_eq!(captured(pop3_port, &cred, pin).await.len(), before + 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[ignore = "needs the local SMTP sink: scripts/it-smtp-sink.sh up, then just it-smtp"]
async fn sink_starttls_submission() {
    run(
        Security::StartTls,
        "POSTHUTCH_IT_SMTP_STARTTLS_PORT",
        "POSTHUTCH_IT_SMTP_POP3_STARTTLS_PORT",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs the local SMTP sink: scripts/it-smtp-sink.sh up, then just it-smtp"]
async fn sink_implicit_tls_submission() {
    run(
        Security::ImplicitTls,
        "POSTHUTCH_IT_SMTP_TLS_PORT",
        "POSTHUTCH_IT_SMTP_POP3_TLS_PORT",
    )
    .await;
}
