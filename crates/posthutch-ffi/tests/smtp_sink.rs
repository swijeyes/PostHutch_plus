//! Opt-in Phase 5 acceptance through `PosthutchCore` against the local Mailpit
//! sinks (`scripts/it-smtp-sink.sh up DIR`, then `just it-ffi-smtp`).
//! Ignored by default.
//!
//! One POP3 account per sink: incoming = the sink's POP3 (TLS), outgoing =
//! its SMTP (implicit TLS, or mandatory STARTTLS), both pinned to the
//! throwaway certificate. Verifies through the same calls Swift makes: a
//! send cancelled inside the send-undo hold never reaches the sink; a sent
//! message arrives exactly once, byte-exact from our first header, without
//! a Bcc header of ours; exactly one local Sent copy; the account then
//! downloads the delivered message; drafts round-trip and are never sent.
//! Recipients are `example.invalid` only; the sinks have no relay.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines
)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use posthutch_auth::{Credential, SecretString};
use posthutch_ffi::{
    AccountConfig, AccountKind, ComposeAddress, ConnectionSecurity, CoreEvent, CoreObserver,
    MailboxRole, OutboxState, Pop3Retention, PosthutchCore, SecretBackend, ServerSettings,
    SortOrder, SyncPhase,
};
use posthutch_smtp::{CertFingerprint, TrustPolicy};

fn env(name: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| panic!("{name} not set (run scripts/it-smtp-sink.sh up)"))
}

#[derive(Default)]
struct Idle(Mutex<u64>);

impl CoreObserver for Idle {
    fn on_event(&self, event: CoreEvent) {
        if let CoreEvent::SyncStatusChanged { status } = event {
            if matches!(status.phase, SyncPhase::Idle | SyncPhase::Failed) {
                *self.0.lock().unwrap() += 1;
            }
        }
    }
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Everything the sink captured, read with our own POP3 client.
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

async fn run(tag: &str, security: ConnectionSecurity, smtp_var: &str, pop3_var: &str) {
    let host = env("POSTHUTCH_IT_SMTP_HOST");
    let user = env("POSTHUTCH_IT_SMTP_USER");
    let pass = env("POSTHUTCH_IT_SMTP_PASS");
    let pin_hex = env("POSTHUTCH_IT_SMTP_PIN");
    let pin = CertFingerprint::from_hex(&pin_hex).unwrap();
    let smtp_port: u16 = env(smtp_var).parse().unwrap();
    let pop3_port: u16 = env(pop3_var).parse().unwrap();
    let cred = Credential::password(user.clone(), SecretString::from(pass.clone()));
    let before = captured(pop3_port, &cred, pin).await.len();

    let dir = std::env::temp_dir().join(format!(
        "posthutch-it-ffi-smtp-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let core =
        PosthutchCore::new(dir.to_string_lossy().into_owned(), SecretBackend::InMemory).unwrap();
    let idle = Arc::new(Idle::default());
    core.set_observer(idle.clone());
    let server = |port, security| ServerSettings {
        host: host.clone(),
        port,
        security,
        username: user.clone(),
        pinned_cert_sha256: Some(pin_hex.clone()),
    };
    let acct = core
        .add_account(
            AccountConfig {
                kind: AccountKind::Pop3,
                email: "it@example.invalid".into(),
                display_name: Some("IT Sender".into()),
                account_name: None,
                incoming: server(pop3_port, ConnectionSecurity::ImplicitTls),
                smtp: Some(server(smtp_port, security)),
                pop3_retention: Pop3Retention::Never,
                sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                imap_push: false,
            },
            Some(pass.clone()),
        )
        .await
        .unwrap()
        .id;
    let boxes = core.list_mailboxes(acct).unwrap();
    let role = |r: MailboxRole| boxes.iter().find(|m| m.role == r).unwrap().id;
    let (inbox, sent, drafts) = (
        role(MailboxRole::Inbox),
        role(MailboxRole::Sent),
        role(MailboxRole::Drafts),
    );
    let compose = |subject: &str| {
        let mut d = core.new_draft(acct).unwrap();
        d.to = vec![ComposeAddress {
            name: Some("Recipient".into()),
            address: "rcpt@example.invalid".into(),
        }];
        d.bcc = vec![ComposeAddress {
            name: None,
            address: "hidden@example.invalid".into(),
        }];
        d.subject = subject.into();
        d.body = "line one\n.\n.dot-led line\n".into();
        d
    };

    // Drafts round-trip locally and are never sent.
    let saved = core
        .save_draft(compose(&format!("posthutch ffi {tag} draft")))
        .await
        .unwrap();
    assert_eq!(core.message_count(drafts).unwrap(), 1);
    assert_eq!(
        core.open_draft(saved.draft_id.unwrap()).unwrap().subject,
        saved.subject
    );
    core.discard_draft(saved.draft_id.unwrap()).unwrap();
    assert_eq!(core.message_count(drafts).unwrap(), 0);

    // Cancelled inside the hold: nothing reaches the sink.
    core.set_send_undo_delay(2).unwrap();
    let r = core
        .send_message(compose(&format!("posthutch ffi {tag} cancelled")))
        .await
        .unwrap();
    assert!(core.cancel_send(r.outbox_id).unwrap());
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(captured(pop3_port, &cred, pin).await.len(), before);

    // Sent once, after the hold.
    let subject = format!("posthutch ffi {tag} sent ünïcode");
    let r = core.send_message(compose(&subject)).await.unwrap();
    let t0 = Instant::now();
    wait_until("sent", || {
        core.outbox(acct)
            .unwrap()
            .iter()
            .any(|e| e.id == r.outbox_id && e.state == OutboxState::Sent)
    });
    assert!(t0.elapsed() >= Duration::from_millis(900), "hold honoured");
    let all = captured(pop3_port, &cred, pin).await;
    assert_eq!(all.len(), before + 1, "exactly one message captured");
    let got = all.last().unwrap();
    let text = String::from_utf8_lossy(got);
    assert!(text.contains("\r\n.\r\n.dot-led line\r\n"), "{text}");
    let head = text.split("\r\n\r\n").next().unwrap();
    let ours = &head[head.find("\r\nFrom: ").unwrap()..];
    assert!(!ours.contains("hidden@"), "Bcc in our headers: {ours}");
    assert_eq!(core.message_count(sent).unwrap(), 1, "one Sent copy");
    // Only the cancelled message is back as a draft; the sent one is gone.
    wait_until("draft cleanup", || {
        core.list_drafts(acct).unwrap().len() == 1
    });
    assert!(core.list_drafts(acct).unwrap()[0]
        .subject
        .ends_with("cancelled"));

    // The account downloads what was delivered (the sink's POP3 is its
    // mailbox); the Sent copy stays single.
    let target = before + 1;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let seen = *idle.0.lock().unwrap();
        core.sync_now(acct).unwrap();
        wait_until("sync", || *idle.0.lock().unwrap() > seen);
        let s = core.sync_status(acct);
        assert_eq!(s.phase, SyncPhase::Idle, "sync failed: {:?}", s.failure);
        if usize::try_from(core.message_count(inbox).unwrap()).unwrap() >= target {
            break;
        }
        assert!(Instant::now() < deadline, "message never downloaded");
    }
    let rows = core
        .message_window(inbox, SortOrder::DateDescending, 0, 1000)
        .unwrap();
    assert!(rows.iter().any(|m| m.subject == subject), "{rows:?}");
    assert_eq!(core.message_count(sent).unwrap(), 1);
    core.stop_sync(acct);
    drop(core);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local SMTP sink: scripts/it-smtp-sink.sh up, then just it-ffi-smtp"]
async fn ffi_send_over_implicit_tls() {
    run(
        "tls",
        ConnectionSecurity::ImplicitTls,
        "POSTHUTCH_IT_SMTP_TLS_PORT",
        "POSTHUTCH_IT_SMTP_POP3_TLS_PORT",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local SMTP sink: scripts/it-smtp-sink.sh up, then just it-ffi-smtp"]
async fn ffi_send_over_starttls() {
    run(
        "starttls",
        ConnectionSecurity::StartTls,
        "POSTHUTCH_IT_SMTP_STARTTLS_PORT",
        "POSTHUTCH_IT_SMTP_POP3_STARTTLS_PORT",
    )
    .await;
}
