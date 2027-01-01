//! Opt-in Phase 5 IMAP acceptance through `PosthutchCore`: an IMAP account on
//! the local Dovecot (`scripts/it-dovecot.sh up DIR`) that submits through
//! the local Mailpit sink (`scripts/it-smtp-sink.sh up DIR`). Run with
//! `just it-ffi-send` once both are up. Ignored by default.
//!
//! Verifies against a real IMAP server: a saved draft is uploaded to the
//! `\Drafts` mailbox flagged `\Draft`; saving a new version replaces it
//! (the old copy is removed by its exact Message-ID); sending files exactly
//! one copy in `\Sent` (and a second sync adds none) and removes the draft
//! copy; the sink receives the message once. Synthetic data only.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::assert_is_empty
)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use posthutch_ffi::{
    AccountConfig, AccountKind, ComposeAddress, ConnectionSecurity, CoreEvent, CoreObserver,
    MailboxRole, OutboxState, Pop3Retention, PosthutchCore, SecretBackend, ServerSettings,
    SortOrder, SyncPhase,
};

fn env(name: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| panic!("{name} not set (run it-dovecot.sh and it-smtp-sink.sh up)"))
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

/// Syncs until the queue is drained (held actions included).
fn sync(core: &PosthutchCore, idle: &Idle, account_id: i64) {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let before = *idle.0.lock().unwrap();
        core.sync_now(account_id).unwrap();
        while *idle.0.lock().unwrap() == before {
            assert!(Instant::now() < deadline, "sync timed out");
            std::thread::sleep(Duration::from_millis(50));
        }
        // A request that arrived while a pass was running (or the sender's
        // nudge after a send) starts one more pass: wait for it too.
        while core.sync_status(account_id).phase == SyncPhase::Syncing {
            assert!(Instant::now() < deadline, "sync timed out");
            std::thread::sleep(Duration::from_millis(50));
        }
        let s = core.sync_status(account_id);
        assert_eq!(s.phase, SyncPhase::Idle, "sync failed: {:?}", s.failure);
        assert_eq!(s.failed_actions, 0, "server refused a queued action");
        if s.pending_actions == 0 {
            return;
        }
        assert!(Instant::now() < deadline, "queue never drained");
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn subjects(core: &PosthutchCore, mailbox_id: i64, tag: &str) -> Vec<String> {
    core.message_window(mailbox_id, SortOrder::DateDescending, 0, 1000)
        .unwrap()
        .into_iter()
        .filter(|m| m.subject.contains(tag))
        .map(|m| m.subject)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Dovecot and the SMTP sink: run `just it-ffi-send` after both are up"]
async fn ffi_imap_drafts_and_sent_copy() {
    let tag = format!("ffi-send-{}", std::process::id());
    let imap_pin = env("POSTHUTCH_IT_IMAP_PIN");
    let smtp_pin = env("POSTHUTCH_IT_SMTP_PIN");
    let password = env("POSTHUTCH_IT_IMAP_PASS");
    assert_eq!(
        password,
        env("POSTHUTCH_IT_SMTP_PASS"),
        "one account password serves IMAP and SMTP (ADR-0040)"
    );
    let dir = std::env::temp_dir().join(format!("posthutch-it-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    let core =
        PosthutchCore::new(dir.to_string_lossy().into_owned(), SecretBackend::InMemory).unwrap();
    let idle = Arc::new(Idle::default());
    core.set_observer(idle.clone());
    let acct = core
        .add_account(
            AccountConfig {
                kind: AccountKind::Imap,
                email: "it@example.invalid".into(),
                display_name: Some("IT Sender".into()),
                account_name: None,
                incoming: ServerSettings {
                    host: env("POSTHUTCH_IT_IMAP_HOST"),
                    port: env("POSTHUTCH_IT_IMAP_PORT").parse().unwrap(),
                    security: ConnectionSecurity::ImplicitTls,
                    username: env("POSTHUTCH_IT_IMAP_USER"),
                    pinned_cert_sha256: Some(imap_pin),
                },
                smtp: Some(ServerSettings {
                    host: env("POSTHUTCH_IT_SMTP_HOST"),
                    port: env("POSTHUTCH_IT_SMTP_TLS_PORT").parse().unwrap(),
                    security: ConnectionSecurity::ImplicitTls,
                    username: env("POSTHUTCH_IT_SMTP_USER"),
                    pinned_cert_sha256: Some(smtp_pin),
                }),
                pop3_retention: Pop3Retention::Never,
                sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                imap_push: false,
            },
            Some(password),
        )
        .await
        .unwrap()
        .id;
    sync(&core, &idle, acct);
    let boxes = core.list_mailboxes(acct).unwrap();
    let role = |r: MailboxRole| boxes.iter().find(|m| m.role == r).unwrap().id;
    let (drafts, sent) = (role(MailboxRole::Drafts), role(MailboxRole::Sent));

    // A saved draft is uploaded to \Drafts, flagged \Draft.
    let mut d = core.new_draft(acct).unwrap();
    d.to = vec![ComposeAddress {
        name: None,
        address: "rcpt@example.invalid".into(),
    }];
    d.bcc = vec![ComposeAddress {
        name: None,
        address: "hidden@example.invalid".into(),
    }];
    d.subject = format!("{tag} v1");
    d.body = "draft body\n".into();
    let saved = core.save_draft(d).await.unwrap();
    sync(&core, &idle, acct);
    assert_eq!(subjects(&core, drafts, &tag), [format!("{tag} v1")]);
    let row = core
        .message_window(drafts, SortOrder::DateDescending, 0, 1000)
        .unwrap()
        .into_iter()
        .find(|m| m.subject.contains(&tag))
        .unwrap();
    assert!(row.flags.draft && row.flags.seen);
    assert_eq!(core.draft_for_message(row.id).unwrap(), saved.draft_id);

    // A new version replaces the uploaded one (removed by exact Message-ID).
    let mut v2 = saved;
    v2.subject = format!("{tag} v2");
    let v2 = core.save_draft(v2).await.unwrap();
    sync(&core, &idle, acct);
    assert_eq!(subjects(&core, drafts, &tag), [format!("{tag} v2")]);

    // Send it: one Sent copy on the server, the draft copy removed.
    core.set_send_undo_delay(1).unwrap();
    let r = core.send_message(v2).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !core
        .outbox(acct)
        .unwrap()
        .iter()
        .any(|e| e.id == r.outbox_id && e.state == OutboxState::Sent)
    {
        assert!(Instant::now() < deadline, "never sent");
        std::thread::sleep(Duration::from_millis(50));
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    while !core.list_drafts(acct).unwrap().is_empty() {
        assert!(Instant::now() < deadline, "draft never cleaned up");
        std::thread::sleep(Duration::from_millis(50));
    }
    sync(&core, &idle, acct);
    assert_eq!(subjects(&core, sent, &tag), [format!("{tag} v2")]);
    assert!(subjects(&core, drafts, &tag).is_empty());
    // Another pass adds nothing (the APPEND looks the Message-ID up first).
    sync(&core, &idle, acct);
    assert_eq!(subjects(&core, sent, &tag).len(), 1);
    core.stop_sync(acct);
    drop(core);
    let _ = std::fs::remove_dir_all(&dir);
}

async fn exists(s: &mut posthutch_imap::Session, name: &str) -> u32 {
    s.examine(name).await.unwrap().mailbox.exists
}

fn seed(tag: &str, n: u32) -> Vec<u8> {
    format!(
        "From: IT <it@example.invalid>\r\nTo: it@example.invalid\r\nSubject: {tag} {n}\r\n\
Message-ID: <{tag}-{n}@example.invalid>\r\nDate: Mon, 1 Jan 2024 10:00:{n:02} +0000\r\n\r\nbody {n}\r\n"
    )
    .into_bytes()
}

/// Section 5 commands that change mail, single and multi-selection, on a
/// real IMAP server: mass delete needs a confirmation and is undone inside
/// the hold without touching the server; `*` toggles on the server; `a`
/// archives; `u` restores from Trash; Pine-purist `d` only marks
/// `\Deleted` and `x` expunges exactly those after a confirmation.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Dovecot: run `just it-ffi-send` after scripts/it-dovecot.sh up"]
async fn ffi_imap_pine_commands() {
    use posthutch_auth::{Credential, SecretString};
    use posthutch_core::MessageFlags;
    use posthutch_ffi::{ActionEffect, CommandTarget, FfiError, KeymapCommand};
    use posthutch_imap::{CertFingerprint, TrustPolicy};

    let tag = format!("ffi-pine-{}", std::process::id());
    let host = env("POSTHUTCH_IT_IMAP_HOST");
    let port: u16 = env("POSTHUTCH_IT_IMAP_PORT").parse().unwrap();
    let user = env("POSTHUTCH_IT_IMAP_USER");
    let pass = env("POSTHUTCH_IT_IMAP_PASS");
    let pin = env("POSTHUTCH_IT_IMAP_PIN");
    let mut direct = posthutch_imap::ServerConfig::new(
        host.clone(),
        port,
        posthutch_imap::Security::ImplicitTls,
    );
    direct.trust = TrustPolicy::Pinned(CertFingerprint::from_hex(&pin).unwrap());
    let cred = Credential::password(user.clone(), SecretString::from(pass.clone()));
    let mut s = posthutch_imap::sync::connect(&direct, &cred).await.unwrap();
    let _ = s.delete_mailbox(&tag).await;
    s.create_mailbox(&tag).await.unwrap();
    for n in 1..=12 {
        s.append(&tag, &MessageFlags::default(), seed(&tag, n))
            .await
            .unwrap();
    }

    let dir = std::env::temp_dir().join(format!("posthutch-it-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    let core =
        PosthutchCore::new(dir.to_string_lossy().into_owned(), SecretBackend::InMemory).unwrap();
    let idle = Arc::new(Idle::default());
    core.set_observer(idle.clone());
    let acct = core
        .add_account(
            AccountConfig {
                kind: AccountKind::Imap,
                email: "it@example.invalid".into(),
                display_name: None,
                account_name: None,
                incoming: ServerSettings {
                    host,
                    port,
                    security: ConnectionSecurity::ImplicitTls,
                    username: user,
                    pinned_cert_sha256: Some(pin),
                },
                smtp: None,
                pop3_retention: Pop3Retention::Never,
                sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                imap_push: false,
            },
            Some(pass),
        )
        .await
        .unwrap()
        .id;
    sync(&core, &idle, acct);
    let boxes = core.list_mailboxes(acct).unwrap();
    let src = boxes.iter().find(|m| m.name == tag).unwrap().id;
    let trash = boxes
        .iter()
        .find(|m| m.role == MailboxRole::Trash)
        .unwrap()
        .id;
    let window = |id| {
        core.message_window(id, SortOrder::DateAscending, 0, 1000)
            .unwrap()
    };
    let ids: Vec<i64> = window(src).iter().map(|m| m.id).collect();
    assert_eq!(ids.len(), 12);
    let msgs = |v: &[i64]| CommandTarget::Messages { ids: v.to_vec() };
    let trash_before = exists(&mut s, "Trash").await;

    // Mass delete (11): confirmation required; undone inside the hold, the
    // server never sees it.
    let a = core
        .assess_command(KeymapCommand::Delete, msgs(&ids[1..]), None)
        .unwrap();
    assert!(a.requires_confirmation && a.undoable && a.effect == ActionEffect::MoveToTrash);
    assert!(matches!(
        core.perform_command(KeymapCommand::Delete, msgs(&ids[1..]), None, false),
        Err(FfiError::ConfirmationRequired { count: 11 })
    ));
    let out = core
        .perform_command(KeymapCommand::Delete, msgs(&ids[1..]), None, true)
        .unwrap();
    assert_eq!(core.message_count(src).unwrap(), 1);
    core.undo(out.undo_token.unwrap()).unwrap();
    assert_eq!(core.message_count(src).unwrap(), 12);
    sync(&core, &idle, acct);
    assert_eq!(exists(&mut s, &tag).await, 12);
    assert_eq!(exists(&mut s, "Trash").await, trash_before);

    // `*` on a multi-selection: flag on the server, then unflag.
    core.perform_command(KeymapCommand::ToggleFlag, msgs(&ids[..3]), None, false)
        .unwrap();
    sync(&core, &idle, acct);
    assert_eq!(window(src).iter().filter(|m| m.flags.flagged).count(), 3);
    core.perform_command(KeymapCommand::ToggleFlag, msgs(&ids[..3]), None, false)
        .unwrap();
    sync(&core, &idle, acct);
    assert_eq!(window(src).iter().filter(|m| m.flags.flagged).count(), 0);

    // `d` then `u` from Trash (back to the Inbox), and `a` to Archive.
    core.perform_command(KeymapCommand::Delete, msgs(&ids[..1]), None, false)
        .unwrap();
    core.perform_command(KeymapCommand::Archive, msgs(&ids[1..2]), None, false)
        .unwrap();
    sync(&core, &idle, acct);
    assert_eq!(exists(&mut s, &tag).await, 10);
    assert_eq!(exists(&mut s, "Trash").await, trash_before + 1);
    let in_trash: Vec<i64> = window(trash)
        .iter()
        .filter(|m| m.subject == format!("{tag} 1"))
        .map(|m| m.id)
        .collect();
    assert_eq!(in_trash.len(), 1);
    core.perform_command(KeymapCommand::Undelete, msgs(&in_trash), None, false)
        .unwrap();
    sync(&core, &idle, acct);
    assert_eq!(exists(&mut s, "Trash").await, trash_before);

    // Pine-purist: `d` marks \Deleted on the server (nothing removed), `u`
    // clears one mark, `x` expunges exactly the marked one after a
    // confirmation.
    core.set_pine_purist_mode(true).unwrap();
    let ids: Vec<i64> = window(src).iter().map(|m| m.id).collect();
    core.perform_command(KeymapCommand::Delete, msgs(&ids[..2]), None, false)
        .unwrap();
    sync(&core, &idle, acct);
    assert_eq!(exists(&mut s, &tag).await, 10, "only marked");
    assert_eq!(window(src).iter().filter(|m| m.flags.deleted).count(), 2);
    core.perform_command(KeymapCommand::Undelete, msgs(&ids[1..2]), None, false)
        .unwrap();
    let target = CommandTarget::Mailbox { mailbox_id: src };
    assert!(matches!(
        core.perform_command(KeymapCommand::Expunge, target.clone(), None, false),
        Err(FfiError::ConfirmationRequired { count: 1 })
    ));
    core.perform_command(KeymapCommand::Expunge, target, None, true)
        .unwrap();
    sync(&core, &idle, acct);
    assert_eq!(exists(&mut s, &tag).await, 9);
    assert_eq!(window(src).iter().filter(|m| m.flags.deleted).count(), 0);

    core.stop_sync(acct);
    drop(core);
    // Clean up: the restored message in the Inbox, the archived one, and
    // the source mailbox.
    for mailbox in ["INBOX", "Archive"] {
        s.select(mailbox, None).await.unwrap();
        for n in [1, 2] {
            let hits = s
                .uid_search_message_id(&format!("{tag}-{n}@example.invalid"))
                .await
                .unwrap();
            if !hits.is_empty() {
                let del = MessageFlags {
                    deleted: true,
                    ..MessageFlags::default()
                };
                s.uid_store(&hits, posthutch_imap::StoreOp::Add, &del)
                    .await
                    .unwrap();
                s.uid_expunge(&hits).await.unwrap();
            }
        }
    }
    let _ = s.delete_mailbox(&tag).await;
    let _ = std::fs::remove_dir_all(&dir);
}
