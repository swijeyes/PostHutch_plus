//! Opt-in POP3 integration test against a real Dovecot (Phase 3 acceptance).
//!
//! Ignored by default. Run with `just it-pop3` after exporting (see
//! `scripts/it-dovecot.sh up`, which prints these for a throwaway local
//! Dovecot):
//!
//! - `POSTHUTCH_IT_POP3_HOST`, `POSTHUTCH_IT_POP3_PORT` (default 995)
//! - `POSTHUTCH_IT_POP3_USER`, `POSTHUTCH_IT_POP3_PASS` — a *throwaway test
//!   account* (read only by this harness, never by the app)
//! - `POSTHUTCH_IT_POP3_PIN` — SHA-256 of the test server certificate
//! - `POSTHUTCH_IT_POP3_IMAP_PORT` — IMAPS port of the same server, used
//!   only to seed synthetic messages with APPEND
//!
//! The test empties the test account's INBOX at the end.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines
)]

use posthutch_auth::{Credential, SecretString};
use posthutch_core::MessageFlags;
use posthutch_pop3::{sync, CertFingerprint, Retention, Security, ServerConfig, TrustPolicy};
use posthutch_store::{AccountKind, NewAccount, Store};

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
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

fn message(n: u32) -> Vec<u8> {
    format!(
        "From: IT <it@example.invalid>\r\nTo: it@example.invalid\r\nSubject: posthutch pop3 it {n}\r\n\
Message-ID: <pop3-it-{n}-{}@example.invalid>\r\nDate: Mon, 1 Jan 2024 10:00:00 +0000\r\n\r\n\
synthetic body {n}\r\n.a line starting with a dot\r\n.\r\nend\r\n",
        std::process::id()
    )
    .into_bytes()
}

#[tokio::test]
#[ignore = "needs a Dovecot server: set POSTHUTCH_IT_POP3_* and run with --ignored (just it-pop3)"]
async fn dovecot_pop3_acceptance() {
    let host = env("POSTHUTCH_IT_POP3_HOST").expect("POSTHUTCH_IT_POP3_HOST");
    let port = env("POSTHUTCH_IT_POP3_PORT").map_or(995, |p| p.parse().unwrap());
    let pin = CertFingerprint::from_hex(&env("POSTHUTCH_IT_POP3_PIN").expect("PIN")).unwrap();
    let cred = Credential::password(
        env("POSTHUTCH_IT_POP3_USER").expect("USER"),
        SecretString::from(env("POSTHUTCH_IT_POP3_PASS").expect("PASS")),
    );
    let mut cfg = ServerConfig::new(host.clone(), port, Security::ImplicitTls);
    cfg.trust = TrustPolicy::Pinned(pin);

    let mut imap_cfg = posthutch_imap::ServerConfig::new(
        host,
        env("POSTHUTCH_IT_POP3_IMAP_PORT").map_or(993, |p| p.parse().unwrap()),
        posthutch_imap::Security::ImplicitTls,
    );
    imap_cfg.trust = TrustPolicy::Pinned(pin);
    let seed = |ns: Vec<u32>| {
        let imap_cfg = imap_cfg.clone();
        let cred = cred.clone();
        async move {
            let mut s = posthutch_imap::sync::connect(&imap_cfg, &cred)
                .await
                .unwrap();
            for n in ns {
                s.append("INBOX", &MessageFlags::default(), message(n))
                    .await
                    .unwrap();
            }
            s.logout().await.unwrap();
        }
    };

    // Start from an empty maildrop.
    let mut s = sync::connect(&cfg, &cred).await.unwrap();
    let (count, _) = s.stat().await.unwrap();
    for n in 1..=count {
        s.dele(n).await.unwrap();
    }
    s.quit().await.unwrap();
    seed(vec![1, 2, 3]).await;

    let dir = std::env::temp_dir().join(format!("posthutch-it-pop3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::open(&dir).unwrap();
    let acct = store
        .add_account(&NewAccount {
            kind: AccountKind::Pop3,
            email: "it@example.invalid",
            display_name: None,
        })
        .unwrap();

    let t0 = now();
    let r = sync::sync_account(&cfg, &cred, &mut store, acct, Retention::Never, t0)
        .await
        .unwrap();
    assert_eq!((r.server_count, r.downloaded), (3, 3), "{r:?}");
    let inbox = store.mailbox_by_name(acct, "INBOX").unwrap().unwrap().id;
    let id = store.search("pop3").unwrap()[0];
    let body = store.load_body(id).unwrap().unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(
        text.contains("\r\n.a line starting with a dot\r\n.\r\nend\r\n"),
        "{text}"
    );

    // Restart: a new store handle; nothing is downloaded twice.
    drop(store);
    let mut store = Store::open(&dir).unwrap();
    seed(vec![4]).await;
    let r = sync::sync_account(&cfg, &cred, &mut store, acct, Retention::Never, t0)
        .await
        .unwrap();
    assert_eq!((r.downloaded, r.already_known), (1, 3), "{r:?}");
    assert_eq!(store.message_count(inbox).unwrap(), 4);

    // Retention: 14 days keeps everything now, deletes after the window.
    let r = sync::sync_account(&cfg, &cred, &mut store, acct, Retention::default(), t0)
        .await
        .unwrap();
    assert_eq!(r.deleted_on_server, 0);
    let r = sync::sync_account(
        &cfg,
        &cred,
        &mut store,
        acct,
        Retention::default(),
        t0 + 14 * 86_400,
    )
    .await
    .unwrap();
    assert_eq!(r.deleted_on_server, 4, "{r:?}");
    let mut s = sync::connect(&cfg, &cred).await.unwrap();
    assert_eq!(s.stat().await.unwrap().0, 0);
    s.quit().await.unwrap();
    assert_eq!(store.message_count(inbox).unwrap(), 4, "local copies kept");

    // Re-listing after deletion downloads nothing.
    let r = sync::sync_account(&cfg, &cred, &mut store, acct, Retention::Never, t0)
        .await
        .unwrap();
    assert_eq!((r.server_count, r.downloaded), (0, 0));
    let _ = std::fs::remove_dir_all(&dir);
}
