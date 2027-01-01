//! Opt-in end-to-end suite through the FFI object against a real Dovecot
//! (Phase 4 acceptance: add IMAP and POP3 accounts; read, mark, move, delete,
//! undo). Ignored by default. Run with `just it-ffi` after
//! `eval "$(scripts/it-dovecot.sh up DIR)"` (throwaway local Dovecot,
//! synthetic user, pinned throwaway certificate).
//!
//! Everything goes through `PosthutchCore` (the same calls Swift makes); the
//! server state is checked with a direct IMAP session. Secrets stay in the
//! in-memory secret store. The suite creates and deletes its own mailboxes
//! and only appends synthetic messages.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::assert_is_empty,
    clippy::ignored_unit_patterns
)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use posthutch_auth::{Credential, SecretString};
use posthutch_core::MessageFlags;
use posthutch_ffi::{
    AccountConfig, AccountKind, ActionEffect, ConnectionSecurity, CoreEvent, CoreObserver,
    FfiError, MailboxInfo, MailboxRole, MessageAction, Pop3Retention, PosthutchCore, SecretBackend,
    ServerSettings, SortOrder, SyncPhase,
};
use posthutch_imap::{CertFingerprint, TrustPolicy, UidSet};

fn env(name: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| panic!("{name} not set (run scripts/it-dovecot.sh up)"))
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

/// Triggers a sync and waits until it finished (Idle) with an empty queue.
fn sync(core: &PosthutchCore, idle: &Idle, account_id: i64) {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let before = *idle.0.lock().unwrap();
        core.sync_now(account_id).unwrap();
        while *idle.0.lock().unwrap() == before {
            assert!(Instant::now() < deadline, "sync timed out");
            std::thread::sleep(Duration::from_millis(50));
        }
        let s = core.sync_status(account_id);
        assert_eq!(s.phase, SyncPhase::Idle, "sync failed: {:?}", s.failure);
        if s.pending_actions == 0 {
            assert_eq!(s.failed_actions, 0, "server refused a queued action");
            return;
        }
        // Held actions (undo window) are still waiting: try again shortly.
        assert!(Instant::now() < deadline, "queue never drained");
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn message(tag: &str, n: u32) -> Vec<u8> {
    format!(
        "From: IT <it@example.invalid>\r\nTo: it@example.invalid\r\nSubject: posthutch ffi {tag} {n}\r\n\
Message-ID: <ffi-{tag}-{n}-{}@example.invalid>\r\nDate: Mon, 1 Jan 2024 10:00:0{n} +0000\r\n\
Content-Type: text/html\r\n\r\n<p>synthetic body {n}</p><script>x()</script><img src=\"https://tracker.invalid/p.gif\">\r\n",
        std::process::id()
    )
    .into_bytes()
}

fn mailbox(boxes: &[MailboxInfo], name: &str) -> MailboxInfo {
    boxes.iter().find(|m| m.name == name).cloned().unwrap()
}

fn role(boxes: &[MailboxInfo], r: MailboxRole) -> MailboxInfo {
    boxes.iter().find(|m| m.role == r).cloned().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Dovecot server: run `just it-ffi` after scripts/it-dovecot.sh up"]
async fn ffi_end_to_end_imap_and_pop3() {
    let host = env("POSTHUTCH_IT_IMAP_HOST");
    let imap_port: u16 = env("POSTHUTCH_IT_IMAP_PORT").parse().unwrap();
    let pop3_port: u16 = env("POSTHUTCH_IT_POP3_PORT").parse().unwrap();
    let user = env("POSTHUTCH_IT_IMAP_USER");
    let pass = env("POSTHUTCH_IT_IMAP_PASS");
    let pin = env("POSTHUTCH_IT_IMAP_PIN");

    // Direct IMAP session for seeding and for checking server state.
    let mut direct_cfg = posthutch_imap::ServerConfig::new(
        host.clone(),
        imap_port,
        posthutch_imap::Security::ImplicitTls,
    );
    direct_cfg.trust = TrustPolicy::Pinned(CertFingerprint::from_hex(&pin).unwrap());
    let cred = Credential::password(user.clone(), SecretString::from(pass.clone()));
    let src = format!("ffi-it-{}", std::process::id());
    let dst = format!("{src}-dest");
    let mut s = posthutch_imap::sync::connect(&direct_cfg, &cred)
        .await
        .unwrap();
    for name in [&src, &dst] {
        let _ = s.delete_mailbox(name).await;
        s.create_mailbox(name).await.unwrap();
    }
    for n in 1..=4 {
        s.append(&src, &MessageFlags::default(), message("imap", n))
            .await
            .unwrap();
    }

    let dir = std::env::temp_dir().join(format!("posthutch-ffi-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let core = PosthutchCore::open(dir.to_str().unwrap(), SecretBackend::InMemory).unwrap();
    let idle = Arc::new(Idle::default());
    core.set_observer(idle.clone());

    let server = |port| ServerSettings {
        host: host.clone(),
        port,
        security: ConnectionSecurity::ImplicitTls,
        username: user.clone(),
        pinned_cert_sha256: Some(pin.clone()),
    };

    // ---- IMAP ------------------------------------------------------------
    // Untrusted certificate without a pin: typed failure with fingerprint.
    let mut unpinned = server(imap_port);
    unpinned.pinned_cert_sha256 = None;
    let probe = core
        .add_account(
            AccountConfig {
                kind: AccountKind::Imap,
                email: "it@example.invalid".into(),
                display_name: None,
                account_name: None,
                incoming: unpinned,
                smtp: None,
                pop3_retention: Pop3Retention::Never,
                sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                imap_push: false,
            },
            Some(pass.clone()),
        )
        .await
        .unwrap();
    let before = *idle.0.lock().unwrap();
    core.sync_now(probe.id).unwrap();
    while *idle.0.lock().unwrap() == before {
        std::thread::sleep(Duration::from_millis(50));
    }
    let st = core.sync_status(probe.id);
    assert_eq!(st.phase, SyncPhase::Failed);
    match st.failure {
        Some(posthutch_ffi::FailureKind::UntrustedCertificate { fingerprint }) => {
            assert_eq!(
                CertFingerprint::from_hex(&fingerprint.unwrap()),
                CertFingerprint::from_hex(&pin)
            );
        }
        other => panic!("expected UntrustedCertificate, got {other:?}"),
    }
    // The user approves: pin it, and the same account now syncs.
    core.pin_certificate(probe.id, pin.clone()).await.unwrap();
    let imap = probe;
    sync(&core, &idle, imap.id);

    let boxes = core.list_mailboxes(imap.id).unwrap();
    let source = mailbox(&boxes, &src);
    let dest = mailbox(&boxes, &dst);
    let trash = role(&boxes, MailboxRole::Trash);
    assert_eq!(source.total, 4);
    assert_eq!(source.unread, 4);
    let rows = core
        .message_window(source.id, SortOrder::DateAscending, 0, 50)
        .unwrap();
    assert_eq!(rows.len(), 4);
    assert!(rows[0].subject.ends_with(" 1"));
    let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();

    // Read: downloaded on demand, sanitised, remote blocked; BODY.PEEK keeps
    // the server's \Seen clear.
    let body = core.message_body(ids[0], false).await.unwrap();
    assert!(body.document_html.contains("synthetic body 1"));
    assert!(!body.document_html.contains("<script"));
    assert!(!body.document_html.contains("tracker.invalid"));
    assert_eq!(
        body.remote_content,
        posthutch_ffi::RemoteContentState::Blocked { count: 1 }
    );
    s.select(&src, None).await.unwrap();
    let f = s.uid_fetch_flags(&UidSet::range(1, 4), None).await.unwrap();
    assert!(
        f.iter().all(|u| !u.flags.seen),
        "BODY.PEEK must not set \\Seen"
    );

    // Mark read + flag → replayed to the server.
    core.perform_action(MessageAction::MarkRead, vec![ids[0]], None, false)
        .unwrap();
    core.perform_action(MessageAction::Flag, vec![ids[1]], None, false)
        .unwrap();
    sync(&core, &idle, imap.id);
    s.select(&src, None).await.unwrap();
    let f = s.uid_fetch_flags(&UidSet::range(1, 4), None).await.unwrap();
    let flags = |uid: u32| f.iter().find(|u| u.uid == uid).unwrap().flags;
    assert!(flags(1).seen && !flags(2).seen);
    assert!(flags(2).flagged);

    // Move msg 3 to the destination; after it ran, undo moves it back by
    // Message-ID.
    let out = core
        .perform_action(MessageAction::Move, vec![ids[2]], Some(dest.id), false)
        .unwrap();
    assert_eq!(core.message_count(source.id).unwrap(), 3);
    sync(&core, &idle, imap.id); // waits out the undo hold, then replays
    let dsel = s.examine(&dst).await.unwrap();
    assert_eq!(dsel.mailbox.exists, 1, "moved on the server");
    let u = core.undo(out.undo_token.unwrap()).unwrap();
    assert_eq!((u.restored, u.not_restorable), (1, 0));
    sync(&core, &idle, imap.id);
    assert_eq!(s.examine(&dst).await.unwrap().mailbox.exists, 0);
    assert_eq!(s.examine(&src).await.unwrap().mailbox.exists, 4);
    assert_eq!(core.message_count(source.id).unwrap(), 4);

    // Delete → Trash, undone inside the hold: the server never sees it.
    let rows = core
        .message_window(source.id, SortOrder::DateAscending, 0, 50)
        .unwrap();
    let four = rows.iter().find(|r| r.subject.ends_with(" 4")).unwrap().id;
    let a = core
        .assess_action(MessageAction::Delete, vec![four], None)
        .unwrap();
    assert_eq!(a.effect, ActionEffect::MoveToTrash);
    let trash_before = s.examine("Trash").await.unwrap().mailbox.exists;
    let out = core
        .perform_action(MessageAction::Delete, vec![four], None, false)
        .unwrap();
    core.undo(out.undo_token.unwrap()).unwrap();
    sync(&core, &idle, imap.id);
    assert_eq!(
        s.examine("Trash").await.unwrap().mailbox.exists,
        trash_before
    );
    assert_eq!(s.examine(&src).await.unwrap().mailbox.exists, 4);

    // Delete for real → Trash on the server; then permanently from Trash
    // (confirmation required).
    core.perform_action(MessageAction::Delete, vec![four], None, false)
        .unwrap();
    sync(&core, &idle, imap.id);
    assert_eq!(s.examine(&src).await.unwrap().mailbox.exists, 3);
    assert_eq!(
        s.examine("Trash").await.unwrap().mailbox.exists,
        trash_before + 1
    );
    let in_trash = core
        .message_window(trash.id, SortOrder::DateDescending, 0, 50)
        .unwrap()
        .into_iter()
        .find(|r| r.subject.starts_with("posthutch ffi imap 4"))
        .unwrap()
        .id;
    assert_eq!(
        core.perform_action(MessageAction::Delete, vec![in_trash], None, false)
            .unwrap_err(),
        FfiError::ConfirmationRequired { count: 1 }
    );
    let out = core
        .perform_action(MessageAction::Delete, vec![in_trash], None, true)
        .unwrap();
    assert_eq!(out.undo_token, None);
    sync(&core, &idle, imap.id);
    assert_eq!(
        s.examine("Trash").await.unwrap().mailbox.exists,
        trash_before
    );

    // ---- POP3 ------------------------------------------------------------
    for n in 1..=3 {
        s.append("INBOX", &MessageFlags::default(), message("pop3", n))
            .await
            .unwrap();
    }
    let pop = core
        .add_account(
            AccountConfig {
                kind: AccountKind::Pop3,
                email: "it@example.invalid".into(),
                display_name: Some("IT POP3".into()),
                account_name: None,
                incoming: server(pop3_port),
                smtp: None,
                pop3_retention: Pop3Retention::Never,
                sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                imap_push: false,
            },
            Some(pass.clone()),
        )
        .await
        .unwrap();
    sync(&core, &idle, pop.id);
    let pboxes = core.list_mailboxes(pop.id).unwrap();
    let pinbox = role(&pboxes, MailboxRole::Inbox);
    let ptrash = role(&pboxes, MailboxRole::Trash);
    let parchive = role(&pboxes, MailboxRole::Archive);
    let mine: Vec<i64> = core
        .message_window(pinbox.id, SortOrder::DateAscending, 0, 1000)
        .unwrap()
        .into_iter()
        .filter(|r| r.subject.starts_with("posthutch ffi pop3"))
        .map(|r| r.id)
        .collect();
    assert_eq!(mine.len(), 3);
    let b = core.message_body(mine[0], false).await.unwrap();
    assert!(b.document_html.contains("synthetic body 1"));
    core.perform_action(MessageAction::MarkRead, vec![mine[0]], None, false)
        .unwrap();
    let out = core
        .perform_action(MessageAction::Delete, vec![mine[1]], None, false)
        .unwrap();
    assert_eq!(core.message_count(ptrash.id).unwrap(), 1);
    core.undo(out.undo_token.unwrap()).unwrap();
    assert_eq!(core.message_count(ptrash.id).unwrap(), 0);
    core.perform_action(MessageAction::Archive, vec![mine[2]], None, false)
        .unwrap();
    assert_eq!(core.message_count(parchive.id).unwrap(), 1);
    // A second sync downloads nothing again (UIDL).
    let total = core.message_count(pinbox.id).unwrap();
    sync(&core, &idle, pop.id);
    assert_eq!(core.message_count(pinbox.id).unwrap(), total);

    // ---- cleanup -----------------------------------------------------------
    core.remove_account(imap.id).await.unwrap();
    core.remove_account(pop.id).await.unwrap();
    assert!(core.list_accounts().unwrap().is_empty());
    for name in [&src, &dst] {
        let _ = s.delete_mailbox(name).await;
    }
    s.select("INBOX", None).await.unwrap();
    let all = s.uid_search_all().await.unwrap();
    if !all.is_empty() {
        let del = MessageFlags {
            deleted: true,
            ..MessageFlags::default()
        };
        s.uid_store(&all, posthutch_imap::StoreOp::Add, &del)
            .await
            .unwrap();
        s.uid_expunge(&all).await.unwrap();
    }
    s.logout().await.unwrap();
    drop(core);
    let _ = std::fs::remove_dir_all(&dir);
}
