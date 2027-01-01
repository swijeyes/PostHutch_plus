//! Phase 5 send path, drafts, signatures, and Pine commands through
//! `PosthutchCore` (the calls Swift makes), against the in-process fake SMTP
//! submission server (`posthutch-smtp`'s `test-server` feature). Runs in
//! `just ci`. All data is synthetic; nothing leaves the process.
//!
//! Verified here: one message sent once with one Sent copy; a send
//! cancelled inside the send-undo hold never reaches SMTP (not even a
//! connection) and its draft comes back; a crash after DATA is retried
//! (at-least-once, ADR-0026) without a second Sent copy; drafts round-trip
//! (POP3 local Drafts, IMAP queued APPEND) and are never sent by
//! themselves; injection and size limits at the boundary; multi-selection
//! destructive commands ask for confirmation.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::assert_is_empty,
    clippy::case_sensitive_file_extension_comparisons
)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use posthutch_core::Action;
use posthutch_ffi::{
    AccountConfig, AccountKind, ActionEffect, AttachmentRef, CommandCategory, CommandTarget,
    ComposeAddress, ComposeDraft, ConnectionSecurity, CoreEvent, CoreObserver, FailureKind,
    FfiError, KeymapCommand, MailboxRole, OutboxState, Pop3Retention, PosthutchCore, SecretBackend,
    ServerSettings, SyncPhase,
};
use posthutch_smtp::testserver::FakeSmtp;
use posthutch_store::{NewMessage, Store, SyncState};

const PASSWORD: &str = "correct horse";

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("posthutch-ffi-send-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn config(kind: AccountKind, fake: &FakeSmtp, port: u16) -> AccountConfig {
    AccountConfig {
        kind,
        email: "alice@example.com".into(),
        display_name: Some("Alice Example".into()),
        account_name: None,
        incoming: ServerSettings {
            host: "localhost".into(),
            port: 1,
            security: ConnectionSecurity::ImplicitTls,
            username: "alice@example.com".into(),
            pinned_cert_sha256: None,
        },
        smtp: Some(ServerSettings {
            host: "localhost".into(),
            port,
            security: ConnectionSecurity::ImplicitTls,
            username: "alice@example.com".into(),
            pinned_cert_sha256: Some(fake.cert.fingerprint.to_hex()),
        }),
        pop3_retention: Pop3Retention::Never,
        sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
        imap_push: false,
    }
}

async fn setup(tag: &str, kind: AccountKind) -> (Arc<PosthutchCore>, i64, FakeSmtp, PathBuf) {
    let fake = FakeSmtp::new();
    let addr = fake.start().await;
    let dir = temp_dir(tag);
    let core =
        PosthutchCore::new(dir.to_string_lossy().into_owned(), SecretBackend::InMemory).unwrap();
    let acct = core
        .add_account(config(kind, &fake, addr.port()), Some(PASSWORD.into()))
        .await
        .unwrap();
    (core, acct.id, fake, dir)
}

fn addr(a: &str) -> ComposeAddress {
    ComposeAddress {
        name: None,
        address: a.into(),
    }
}

fn draft(core: &PosthutchCore, account_id: i64, subject: &str) -> ComposeDraft {
    let mut d = core.new_draft(account_id).unwrap();
    d.to = vec![ComposeAddress {
        name: Some("Bob".into()),
        address: "bob@example.org".into(),
    }];
    d.cc = vec![addr("carol@example.net")];
    d.bcc = vec![addr("dave@example.net")];
    d.subject = subject.into();
    d.body = format!("Hello Bob,\n.\nline after a lone dot\n{}", d.body);
    d
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn role_box(core: &PosthutchCore, account_id: i64, role: MailboxRole) -> i64 {
    core.list_mailboxes(account_id)
        .unwrap()
        .into_iter()
        .find(|m| m.role == role)
        .unwrap()
        .id
}

fn state_of(core: &PosthutchCore, account_id: i64, outbox_id: i64) -> Option<OutboxState> {
    core.outbox(account_id)
        .unwrap()
        .into_iter()
        .find(|e| e.id == outbox_id)
        .map(|e| e.state)
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_once_with_one_sent_copy_and_undo_withdraws_before_smtp() {
    let (core, acct, fake, dir) = setup("once", AccountKind::Pop3).await;
    assert_eq!(core.send_undo_delay(), 5, "default hold");
    assert!(core.set_send_undo_delay(31).is_err(), "max 30 s");
    core.set_send_undo_delay(2).unwrap();
    let sent_box = role_box(&core, acct, MailboxRole::Sent);

    // 1. Cancelled inside the hold: SMTP never sees it (no connection at
    //    all), and the draft comes back.
    let r = core
        .send_message(draft(&core, acct, "Cancelled"))
        .await
        .unwrap();
    assert!(r.undo_token.is_some());
    assert!(r.send_at >= 2);
    assert_eq!(
        state_of(&core, acct, r.outbox_id),
        Some(OutboxState::Queued)
    );
    assert!(core.list_drafts(acct).unwrap().is_empty(), "being sent");
    assert!(core.cancel_send(r.outbox_id).unwrap());
    assert!(!core.cancel_send(r.outbox_id).unwrap(), "once");
    let drafts = core.list_drafts(acct).unwrap();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].draft_id, r.draft_id);
    assert_eq!(drafts[0].subject, "Cancelled");

    // 2. Undone with Cmd-Z inside the hold: same.
    let r2 = core
        .send_message(draft(&core, acct, "Undone"))
        .await
        .unwrap();
    let u = core.undo_last().unwrap();
    assert_eq!((u.restored, u.not_restorable), (1, 0));
    assert_eq!(state_of(&core, acct, r2.outbox_id), None, "withdrawn");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(fake.with(|s| s.connections), 0, "no SMTP connection");
    assert_eq!(fake.with(|s| s.delivered.len()), 0);

    // 3. Sent: exactly once, Bcc only in the envelope, one Sent copy, the
    //    draft removed.
    let mut d = core.open_draft(r.draft_id).unwrap();
    d.subject = "Quarterly report".into();
    let r3 = core.send_message(d.clone()).await.unwrap();
    assert_eq!(r3.draft_id, r.draft_id, "sent from the saved draft");
    // Sending the same draft again while it is being sent is refused.
    assert!(core.send_message(d).await.is_err());
    wait_until("sent", || {
        state_of(&core, acct, r3.outbox_id) == Some(OutboxState::Sent)
    });
    wait_until("draft removed", || {
        core.list_drafts(acct).unwrap().len() == 1 // only "Undone" is left
    });
    assert!(!core.cancel_send(r3.outbox_id).unwrap(), "too late");
    // Its undo record is gone once the attempt started: Cmd-Z moves on.
    wait_until("undo purged", || !core.can_undo());
    let delivered = fake.with(|s| s.delivered.clone());
    assert_eq!(delivered.len(), 1);
    let m = &delivered[0];
    assert_eq!(m.from, "alice@example.com");
    assert_eq!(
        m.rcpts,
        ["bob@example.org", "carol@example.net", "dave@example.net"]
    );
    let text = String::from_utf8_lossy(&m.data);
    let headers = text.split("\r\n\r\n").next().unwrap().to_ascii_lowercase();
    assert!(
        !headers.contains("bcc") && !headers.contains("dave@"),
        "{headers}"
    );
    assert!(headers.contains("subject: quarterly report"));
    assert!(
        text.contains("\r\n.\r\nline after a lone dot"),
        "dot-unstuffed"
    );
    assert_eq!(core.message_count(sent_box).unwrap(), 1);

    // Nothing more goes out on later passes.
    core.retry_outbox(acct).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(fake.with(|s| s.delivered.len()), 1);
    assert_eq!(core.message_count(sent_box).unwrap(), 1);
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn crash_after_data_retries_but_files_one_sent_copy() {
    let (core, acct, fake, dir) = setup("crash", AccountKind::Pop3).await;
    core.set_send_undo_delay(0).unwrap();
    let sent_box = role_box(&core, acct, MailboxRole::Sent);
    // The server takes the data but the connection dies before its reply.
    fake.with(|s| s.drop_after_data = true);
    let r = core
        .send_message(draft(&core, acct, "Unknown outcome"))
        .await
        .unwrap();
    assert!(r.undo_token.is_none(), "no hold, no undo");
    wait_until("first attempt", || {
        core.outbox(acct)
            .unwrap()
            .iter()
            .any(|e| e.id == r.outbox_id && e.attempts == 1 && e.state == OutboxState::Queued)
    });
    let entry = core.outbox(acct).unwrap()[0].clone();
    assert_eq!(entry.failure, Some(FailureKind::Network));
    assert_eq!(core.message_count(sent_box).unwrap(), 0);

    // The app quits and restarts (the in-memory keychain is gone with it).
    drop(core);
    fake.with(|s| s.drop_after_data = false);
    let core =
        PosthutchCore::new(dir.to_string_lossy().into_owned(), SecretBackend::InMemory).unwrap();
    core.set_account_password(acct, PASSWORD.into())
        .await
        .unwrap();
    core.retry_outbox(acct).unwrap();
    wait_until("retried", || {
        state_of(&core, acct, r.outbox_id) == Some(OutboxState::Sent)
    });
    // At-least-once: the same message (same Message-ID) twice at the
    // server, but exactly one Sent copy.
    let delivered = fake.with(|s| s.delivered.clone());
    assert_eq!(delivered.len(), 2);
    assert_eq!(delivered[0].data, delivered[1].data);
    wait_until("sent copy", || core.message_count(sent_box).unwrap() == 1);
    core.retry_outbox(acct).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(core.message_count(sent_box).unwrap(), 1);
    assert_eq!(fake.with(|s| s.delivered.len()), 2);
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn imap_sent_copy_is_one_queued_append_and_drafts_are_appended() {
    let (core, acct, fake, dir) = setup("imap", AccountKind::Imap).await;
    core.set_send_undo_delay(0).unwrap();
    let store = Store::open(&dir).unwrap();
    let state = SyncState {
        uidvalidity: Some(3),
        ..SyncState::default()
    };
    for (name, special) in [
        ("INBOX", None),
        ("Sent Items", Some("\\Sent")),
        ("Drafts", Some("\\Drafts")),
    ] {
        let id = store
            .upsert_mailbox(acct, name, Some(name), Some("/"), special)
            .unwrap();
        store.set_sync_state(id, &state).unwrap();
    }

    // Draft saved twice before it was uploaded: the first upload is simply
    // withdrawn, one APPEND (flagged \Draft) remains.
    let mut d = draft(&core, acct, "Draft v1");
    d.to.push(addr("half-typed@"));
    let saved = core.save_draft(d).await.unwrap();
    let id = saved.draft_id.unwrap();
    let mut d2 = saved.clone();
    d2.subject = "Draft v2".into();
    core.save_draft(d2.clone()).await.unwrap();
    let pending = store.pending_actions(acct).unwrap();
    assert_eq!(pending.len(), 1);
    let first_mid = match Action::from_payload(&pending[0].payload).unwrap() {
        Action::Append {
            mailbox,
            flags,
            message_id,
            ..
        } => {
            assert_eq!(mailbox, "Drafts");
            assert!(flags.draft && flags.seen);
            message_id.unwrap()
        }
        other => panic!("{other:?}"),
    };
    // An unchanged autosave uploads nothing new.
    core.save_draft(d2.clone()).await.unwrap();
    assert_eq!(store.pending_actions(acct).unwrap().len(), 1);
    // Once the upload started, the next save removes it by Message-ID.
    store.begin_action_attempt(pending[0].id).unwrap();
    d2.subject = "Draft v3".into();
    core.save_draft(d2).await.unwrap();
    let kinds: Vec<(String, String)> = store
        .pending_actions(acct)
        .unwrap()
        .into_iter()
        .map(|a| (a.kind, a.payload))
        .collect();
    assert_eq!(kinds.len(), 3);
    assert_eq!(kinds[1].0, "delete_by_message_id");
    assert!(kinds[1].1.contains(&first_mid));
    assert_eq!(kinds[2].0, "append");
    // The half-typed address survives in the draft (not in the copy).
    let back = core.open_draft(id).unwrap();
    assert_eq!(back.subject, "Draft v3");
    assert!(back.to.iter().any(|a| a.address == "half-typed@"));
    // Saving never sends.
    assert!(core.outbox(acct).unwrap().is_empty());
    assert_eq!(fake.with(|s| s.connections), 0);

    // Sending needs strict addresses; then the Sent copy is one APPEND to
    // the account's \Sent mailbox, with the Message-ID for dedup (F-002).
    assert!(matches!(
        core.send_message(back.clone()).await,
        Err(FfiError::InvalidInput { .. })
    ));
    let mut ok = back;
    ok.to.retain(|a| a.address != "half-typed@");
    let r = core.send_message(ok).await.unwrap();
    wait_until("sent", || {
        state_of(&core, acct, r.outbox_id) == Some(OutboxState::Sent)
    });
    wait_until("draft cleanup", || {
        core.list_drafts(acct).unwrap().is_empty()
    });
    // Exactly one Sent copy: one APPEND to the \Sent mailbox, carrying the
    // Message-ID for dedup (F-002).
    let actions = store.pending_actions(acct).unwrap();
    let parsed: Vec<Action> = actions
        .iter()
        .filter_map(|a| Action::from_payload(&a.payload).ok())
        .collect();
    let sent: Vec<&Action> = parsed
        .iter()
        .filter(|a| matches!(a, Action::Append { mailbox, .. } if mailbox == "Sent Items"))
        .collect();
    assert_eq!(sent.len(), 1, "{actions:?}");
    let delivered = fake.with(|s| s.delivered.clone());
    assert_eq!(delivered.len(), 1);
    if let Action::Append { message_id, .. } = sent[0] {
        let mid = message_id.as_deref().unwrap();
        assert!(String::from_utf8_lossy(&delivered[0].data).contains(mid));
        assert!(mid.ends_with("@example.com"));
    }
    // The sent draft's copies are gone: the never-uploaded v2 APPEND was
    // withdrawn; v1 (upload started) is removed by its Message-ID.
    let drafts: Vec<&Action> = parsed
        .iter()
        .filter(|a| matches!(a, Action::Append { mailbox, .. } if mailbox == "Drafts"))
        .collect();
    assert_eq!(drafts.len(), 1, "only the started v1 upload is left");
    assert!(parsed.iter().any(|a| matches!(
        a,
        Action::DeleteByMessageId { message_ids, .. } if message_ids == std::slice::from_ref(&first_mid)
    )));
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn pop3_drafts_round_trip_in_the_local_drafts_folder() {
    let (core, acct, fake, dir) = setup("drafts", AccountKind::Pop3).await;
    let drafts_box = role_box(&core, acct, MailboxRole::Drafts);
    core.set_signature(acct, Some("Alice\n\tExample Ltd".into()))
        .unwrap();
    let d = core.new_draft(acct).unwrap();
    assert!(
        d.body.ends_with("\n\n-- \nAlice\n\tExample Ltd"),
        "{:?}",
        d.body
    );
    assert!(d.draft_id.is_none());

    let mut d = draft(&core, acct, "First");
    d.to.push(addr("not-finished"));
    let saved = core.save_draft(d).await.unwrap();
    let id = saved.draft_id.unwrap();
    assert_eq!(core.message_count(drafts_box).unwrap(), 1);
    let mut edit = core.open_draft(id).unwrap();
    assert_eq!(edit, saved);
    edit.subject = "Second".into();
    core.save_draft(edit).await.unwrap();
    // Replaced, not added.
    assert_eq!(core.message_count(drafts_box).unwrap(), 1);
    let row = core
        .message_window(drafts_box, posthutch_ffi::SortOrder::DateDescending, 0, 10)
        .unwrap();
    assert_eq!(row[0].subject, "Second");
    assert!(row[0].flags.draft);
    assert_eq!(core.draft_for_message(row[0].id).unwrap(), Some(id));
    let list = core.list_drafts(acct).unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].recipients.contains("bob@example.org"));

    // An edit for another account's draft id, or a tampered id, is refused.
    let mut foreign = core.open_draft(id).unwrap();
    foreign.draft_id = Some(id + 100);
    assert!(core.save_draft(foreign).await.is_err());

    core.discard_draft(id).unwrap();
    assert!(core.list_drafts(acct).unwrap().is_empty());
    assert_eq!(core.message_count(drafts_box).unwrap(), 0);
    assert!(core.open_draft(id).is_err());
    assert_eq!(fake.with(|s| s.connections), 0, "drafts are never sent");
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn boundary_validation_attachments_and_signatures() {
    let (core, acct, fake, dir) = setup("boundary", AccountKind::Pop3).await;
    core.set_send_undo_delay(0).unwrap();

    // Header injection is rejected (never stripped) and nothing is queued.
    for f in [
        &(|d: &mut ComposeDraft| d.subject = "Hi\r\nBcc: victim@example.com".into())
            as &dyn Fn(&mut ComposeDraft),
        &|d| d.to[0].name = Some("Bob\nX-Evil: 1".into()),
        &|d| d.to[0].address = "bob@example.org>\r\nRCPT TO:<x@evil.example".into(),
        &|d| d.bcc[0].address = "dave@example.net\0".into(),
        &|d| d.in_reply_to = Some("a@b>\r\nX: y".into()),
        &|d| d.body = "nul\0byte".into(),
        &|d| {
            d.to.clear();
            d.cc.clear();
            d.bcc.clear();
        },
    ] {
        let mut d = draft(&core, acct, "x");
        f(&mut d);
        assert!(
            matches!(
                core.send_message(d).await,
                Err(FfiError::InvalidInput { .. })
            ),
            "accepted a hostile draft"
        );
    }
    assert!(core.outbox(acct).unwrap().is_empty());

    // Attachments: the received-mail sanitiser cleans the name, the type
    // must be a token, sizes are bounded.
    let a = core
        .stage_attachment(
            "../../evil\u{202E}fdp.exe".into(),
            "Application/PDF".into(),
            b"%PDF-1.4 synthetic".to_vec(),
        )
        .await
        .unwrap();
    assert_eq!(a.filename, "....evilfdp.exe".trim_start_matches('.'));
    assert_eq!(a.content_type, "application/pdf");
    assert!(matches!(
        core.stage_attachment("a.txt".into(), "text/plain\r\nX: y".into(), vec![1])
            .await,
        Err(FfiError::InvalidInput { .. })
    ));
    assert!(matches!(
        core.stage_attachment("...".into(), "text/plain".into(), vec![1])
            .await,
        Err(FfiError::InvalidInput { .. })
    ));
    let policy = core.core_policy();
    let too_big = vec![0u8; usize::try_from(policy.max_attachment_bytes).unwrap() + 1];
    assert!(matches!(
        core.stage_attachment("big.bin".into(), "application/octet-stream".into(), too_big)
            .await,
        Err(FfiError::MessageTooLarge)
    ));
    // The UI cannot rename or resize a staged attachment: only the id is
    // trusted.
    let mut d = draft(&core, acct, "With attachment");
    d.attachments.push(AttachmentRef {
        filename: "../../owned.sh".into(),
        content_type: "text/x-shellscript".into(),
        size: 1,
        ..a.clone()
    });
    let r = core.send_message(d).await.unwrap();
    wait_until("sent", || {
        state_of(&core, acct, r.outbox_id) == Some(OutboxState::Sent)
    });
    let data = fake.with(|s| s.delivered[0].data.clone());
    let parsed = posthutch_mime::parse(&data, &posthutch_mime::ParseOptions::default()).unwrap();
    assert_eq!(parsed.attachments.len(), 1);
    assert_eq!(
        parsed.attachments[0].filename.as_deref(),
        Some(a.filename.as_str())
    );
    assert_eq!(parsed.attachments[0].content_type, "application/pdf");
    // A non-existent staged id is refused.
    let mut d = draft(&core, acct, "Ghost");
    d.attachments.push(AttachmentRef { id: 9999, ..a });
    assert!(matches!(
        core.send_message(d).await,
        Err(FfiError::NotFound { .. })
    ));

    // Signatures: plain text, bounded, no controls but newline/TAB.
    assert!(core.set_signature(acct, Some("a\rb".into())).is_err());
    let long = "x".repeat(usize::try_from(policy.max_signature_bytes).unwrap() + 1);
    assert!(core.set_signature(acct, Some(long)).is_err());
    core.set_signature(acct, Some("Alice".into())).unwrap();
    assert_eq!(core.signature(acct).unwrap().as_deref(), Some("Alice"));
    core.set_signature(acct, None).unwrap();
    assert_eq!(core.signature(acct).unwrap(), None);
    assert_eq!(policy.send_undo_default_secs, 5);
    assert_eq!(policy.send_undo_max_secs, 30);
    assert_eq!(policy.undo_depth, 50);
    assert_eq!(policy.confirm_above, 10);

    // No SMTP settings: refused before queuing.
    let mut cfg = core.list_accounts().unwrap()[0].config.clone();
    cfg.smtp = None;
    core.update_account(acct, cfg).await.unwrap();
    assert!(matches!(
        core.send_message(draft(&core, acct, "x")).await,
        Err(FfiError::InvalidInput { field }) if field == "smtp"
    ));
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn untrusted_smtp_certificate_fails_closed_with_its_fingerprint() {
    let (core, acct, fake, dir) = setup("pin", AccountKind::Pop3).await;
    core.set_send_undo_delay(0).unwrap();
    // Remove the pin: system trust rejects the self-signed test server.
    let mut cfg = core.list_accounts().unwrap()[0].config.clone();
    cfg.smtp.as_mut().unwrap().pinned_cert_sha256 = None;
    core.update_account(acct, cfg).await.unwrap();
    let r = core
        .send_message(draft(&core, acct, "Pinned later"))
        .await
        .unwrap();
    let expected = fake.cert.fingerprint.to_hex();
    wait_until("certificate failure", || {
        core.outbox(acct).unwrap().iter().any(|e| {
            e.id == r.outbox_id
                && matches!(&e.failure, Some(FailureKind::UntrustedCertificate { fingerprint: Some(f) }) if *f == expected)
        })
    });
    assert_eq!(fake.with(|s| s.delivered.len()), 0, "nothing sent");
    // The user approves the certificate: pin, retry, sent.
    core.pin_smtp_certificate(acct, expected).await.unwrap();
    core.retry_outbox(acct).unwrap();
    wait_until("sent after pinning", || {
        state_of(&core, acct, r.outbox_id) == Some(OutboxState::Sent)
    });
    assert_eq!(fake.with(|s| s.delivered.len()), 1);
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn reply_and_forward_drafts_from_hostile_mail() {
    let (core, acct, _fake, dir) = setup("reply", AccountKind::Pop3).await;
    let inbox = role_box(&core, acct, MailboxRole::Inbox);
    let raw = b"From: \"Bob \xe2\x80\xae Evil\" <bob@example.org>\r\n\
Reply-To: replies@example.org\r\nTo: alice@example.com, \"Carol\" <carol@example.net>, bad address\r\n\
Cc: dave@example.net\r\nSubject: Re: RE: Plans\r\nMessage-ID: <orig-1@example.org>\r\n\
References: <root@example.org>\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n\
--b\r\nContent-Type: text/plain\r\n\r\nLine one\r\n> already quoted\r\n\
--b\r\nContent-Type: application/x-evil\r\nContent-Disposition: attachment; filename=\"../../x\xe2\x80\xaetxt.exe\"\r\n\
Content-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--b--\r\n";
    let mut store = Store::open(&dir).unwrap();
    let mid = store
        .insert_message(&NewMessage {
            mailbox_id: inbox,
            message_id: Some("orig-1@example.org"),
            subject: Some("Plans"),
            body: Some(raw),
            ..NewMessage::default()
        })
        .unwrap();
    drop(store);

    let r = core.reply_draft(mid, false).unwrap();
    assert_eq!(r.subject, "Re: Plans");
    assert_eq!(r.to.len(), 1);
    assert_eq!(r.to[0].address, "replies@example.org");
    assert!(r.cc.is_empty());
    assert_eq!(r.in_reply_to.as_deref(), Some("orig-1@example.org"));
    assert_eq!(r.references, ["root@example.org", "orig-1@example.org"]);
    assert!(
        r.body.contains("\n> Line one\n>> already quoted\n"),
        "{:?}",
        r.body
    );
    assert!(!r.body.contains('\u{202E}'));
    let all = core.reply_draft(mid, true).unwrap();
    let cc: Vec<&str> = all.cc.iter().map(|a| a.address.as_str()).collect();
    assert_eq!(
        cc,
        ["carol@example.net", "dave@example.net"],
        "self removed"
    );
    // The reply is a valid draft as is.
    core.save_draft(all).await.unwrap();

    let f = core.forward_draft(mid, false).await.unwrap();
    assert_eq!(f.subject, "Fwd: Plans");
    assert!(f.to.is_empty());
    assert_eq!(f.attachments.len(), 1);
    assert!(!f.attachments[0].filename.contains(['/', '\u{202E}']));
    assert_eq!(f.attachments[0].content_type, "application/x-evil");
    let f = core.forward_draft(mid, true).await.unwrap();
    assert_eq!(f.attachments.len(), 1);
    assert_eq!(f.attachments[0].content_type, "message/rfc822");
    assert!(f.attachments[0].filename.ends_with(".eml"));
    // Not cached: no reply (the UI fetches the body first).
    let mut store = Store::open(&dir).unwrap();
    let header_only = store
        .insert_message(&NewMessage {
            mailbox_id: inbox,
            ..NewMessage::default()
        })
        .unwrap();
    drop(store);
    assert!(matches!(
        core.reply_draft(header_only, false),
        Err(FfiError::BodyUnavailable)
    ));
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn pine_commands_confirm_mass_actions_and_undo() {
    let (core, acct, _fake, dir) = setup("pine", AccountKind::Pop3).await;
    let inbox = role_box(&core, acct, MailboxRole::Inbox);
    let trash = role_box(&core, acct, MailboxRole::Trash);
    let mut store = Store::open(&dir).unwrap();
    let ids: Vec<i64> = (0..12)
        .map(|n| {
            let mid = format!("p{n}@example.com");
            store
                .insert_message(&NewMessage {
                    mailbox_id: inbox,
                    message_id: Some(&mid),
                    subject: Some("x"),
                    date: Some(1_700_000_000 + n),
                    ..NewMessage::default()
                })
                .unwrap()
        })
        .collect();
    drop(store);

    // The keymap is core data: case-insensitive dispatch, cheat-sheet rows.
    assert_eq!(core.resolve_key("D".into()), Some(KeymapCommand::Delete));
    assert_eq!(
        core.resolve_key("Tab".into()),
        Some(KeymapCommand::NextUnread)
    );
    assert_eq!(core.resolve_key("q".into()), None);
    let sheet = core.keymap();
    let del = sheet
        .iter()
        .find(|e| e.command == KeymapCommand::Delete)
        .unwrap();
    assert_eq!(del.keys, ["d"]);
    assert_eq!(del.category, CommandCategory::Destructive);
    assert!(del.core_action && del.acts_on_selection);
    // A bad keymap is rejected whole and the active one stays.
    assert!(core.load_keymap("delete = \"Space\"".into()).is_err());
    assert_eq!(core.resolve_key("d".into()), Some(KeymapCommand::Delete));
    core.load_keymap("delete = \"k\"".into()).unwrap();
    assert_eq!(core.resolve_key("k".into()), Some(KeymapCommand::Delete));
    core.reset_keymap();

    let msgs = |v: &[i64]| CommandTarget::Messages { ids: v.to_vec() };
    // Single message: no confirmation, undoable.
    let a = core
        .assess_command(KeymapCommand::Delete, msgs(&ids[..1]), None)
        .unwrap();
    assert_eq!(a.effect, ActionEffect::MoveToTrash);
    assert!(a.undoable && !a.requires_confirmation);
    // Multi-selection of 11: the core demands a confirmation.
    let eleven = &ids[1..12];
    let a = core
        .assess_command(KeymapCommand::Delete, msgs(eleven), None)
        .unwrap();
    assert!(a.requires_confirmation && a.count == 11);
    assert!(matches!(
        core.perform_command(KeymapCommand::Delete, msgs(eleven), None, false),
        Err(FfiError::ConfirmationRequired { count: 11 })
    ));
    assert_eq!(core.message_count(inbox).unwrap(), 12, "nothing happened");
    let out = core
        .perform_command(KeymapCommand::Delete, msgs(eleven), None, true)
        .unwrap();
    assert_eq!(core.message_count(trash).unwrap(), 11);
    core.undo(out.undo_token.unwrap()).unwrap();
    assert_eq!(core.message_count(inbox).unwrap(), 12);

    // `*` flags a mixed selection, then unflags it.
    core.perform_command(KeymapCommand::ToggleFlag, msgs(&ids[..1]), None, false)
        .unwrap();
    core.perform_command(KeymapCommand::ToggleFlag, msgs(&ids[..2]), None, false)
        .unwrap();
    let flagged = |core: &PosthutchCore| {
        core.message_window(inbox, posthutch_ffi::SortOrder::DateAscending, 0, 2)
            .unwrap()
            .iter()
            .filter(|m| m.flags.flagged)
            .count()
    };
    assert_eq!(flagged(&core), 2);
    core.perform_command(KeymapCommand::ToggleFlag, msgs(&ids[..2]), None, false)
        .unwrap();
    assert_eq!(flagged(&core), 0);

    // `u` in Trash restores to the Inbox; `a` archives; navigation keys are
    // the UI's.
    core.perform_command(KeymapCommand::Delete, msgs(&ids[..1]), None, false)
        .unwrap();
    core.perform_command(KeymapCommand::Undelete, msgs(&ids[..1]), None, false)
        .unwrap();
    assert_eq!(core.message_count(trash).unwrap(), 0);
    core.perform_command(KeymapCommand::Archive, msgs(&ids[..1]), None, false)
        .unwrap();
    assert_eq!(
        core.message_count(role_box(&core, acct, MailboxRole::Archive))
            .unwrap(),
        1
    );
    assert!(core
        .perform_command(KeymapCommand::NextMessage, msgs(&ids[1..2]), None, false)
        .is_err());

    // Pine-purist: `d` only marks, `x` expunges after confirmation, `u`
    // clears the mark.
    core.set_pine_purist_mode(true).unwrap();
    assert!(core.pine_purist_mode());
    let a = core
        .assess_command(KeymapCommand::Delete, msgs(&ids[1..3]), None)
        .unwrap();
    assert_eq!(a.effect, ActionEffect::MarkDeleted);
    core.perform_command(KeymapCommand::Delete, msgs(&ids[1..3]), None, false)
        .unwrap();
    assert_eq!(core.message_count(inbox).unwrap(), 11, "still there");
    core.perform_command(KeymapCommand::Undelete, msgs(&ids[2..3]), None, false)
        .unwrap();
    let mailbox = CommandTarget::Mailbox { mailbox_id: inbox };
    let a = core
        .assess_command(KeymapCommand::Expunge, mailbox.clone(), None)
        .unwrap();
    assert_eq!(a.effect, ActionEffect::DeletePermanently);
    assert!(a.requires_confirmation && !a.undoable && a.count == 1);
    assert!(matches!(
        core.perform_command(KeymapCommand::Expunge, mailbox.clone(), None, false),
        Err(FfiError::ConfirmationRequired { count: 1 })
    ));
    let out = core
        .perform_command(KeymapCommand::Expunge, mailbox.clone(), None, true)
        .unwrap();
    assert!(out.undo_token.is_none());
    assert_eq!(core.message_count(inbox).unwrap(), 10);
    // Nothing left to expunge: a no-op.
    let out = core
        .perform_command(KeymapCommand::Expunge, mailbox, None, false)
        .unwrap();
    assert_eq!(out.affected, 0);

    // Opening a message marks it read without an undo entry.
    while core.can_undo() {
        let _ = core.undo_last();
    }
    core.mark_seen(ids[5]).unwrap();
    assert!(!core.can_undo());
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn pine_select_zoom_and_next_unread() {
    use posthutch_ffi::{FlagCriterion, ListFilter, SelectionCriteria, SortOrder};
    let (core, acct, _fake, dir) = setup("select", AccountKind::Pop3).await;
    let inbox = role_box(&core, acct, MailboxRole::Inbox);
    let mut store = Store::open(&dir).unwrap();
    let mut ids = Vec::new();
    for (n, (from, subject, seen, flagged)) in [
        ("bob@example.org", "Lunch", false, false),
        ("alice@example.com", "100% done", true, true),
        ("bob@example.org", "Re: Lunch", true, false),
        ("carol@example.net", "Lunch?", false, true),
    ]
    .iter()
    .enumerate()
    {
        ids.push(
            store
                .insert_message(&NewMessage {
                    mailbox_id: inbox,
                    from_addr: Some(from),
                    subject: Some(subject),
                    date: Some(1_700_000_000 + i64::try_from(n).unwrap()),
                    flags: posthutch_core::MessageFlags {
                        seen: *seen,
                        flagged: *flagged,
                        ..Default::default()
                    },
                    ..NewMessage::default()
                })
                .unwrap(),
        );
    }
    drop(store);
    let crit = |from: Option<&str>, subject: Option<&str>, flag| SelectionCriteria {
        from: from.map(Into::into),
        subject: subject.map(Into::into),
        since: None,
        before: None,
        flag,
    };
    assert_eq!(
        core.select_messages(inbox, crit(Some("BOB"), None, None))
            .unwrap(),
        [ids[0], ids[2]]
    );
    assert_eq!(
        core.select_messages(
            inbox,
            crit(None, Some("lunch"), Some(FlagCriterion::Unread))
        )
        .unwrap(),
        [ids[0], ids[3]]
    );
    assert_eq!(
        core.select_messages(inbox, crit(None, Some("100%"), None))
            .unwrap(),
        [ids[1]]
    );
    // Empty criteria, control characters, and a reversed range are refused.
    assert!(core.select_messages(inbox, crit(None, None, None)).is_err());
    assert!(core
        .select_messages(inbox, crit(Some("a\nb"), None, None))
        .is_err());
    let mut reversed = crit(None, None, None);
    reversed.since = Some(10);
    reversed.before = Some(5);
    assert!(core.select_messages(inbox, reversed).is_err());

    // Zoom and Tab.
    assert_eq!(
        core.filtered_message_count(inbox, ListFilter::UnreadOrFlagged)
            .unwrap(),
        3
    );
    let z = core
        .filtered_message_window(inbox, SortOrder::DateAscending, ListFilter::Flagged, 0, 10)
        .unwrap();
    assert_eq!(z.iter().map(|m| m.id).collect::<Vec<_>>(), [ids[1], ids[3]]);
    let tab = |after| {
        core.next_unread(inbox, SortOrder::DateAscending, ListFilter::All, after)
            .unwrap()
    };
    assert_eq!(tab(None), Some(0));
    assert_eq!(tab(Some(0)), Some(3));
    assert_eq!(tab(Some(3)), None);
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// Records every event, for the change-event and sync-attempt checks.
#[derive(Default)]
struct Events(std::sync::Mutex<Vec<CoreEvent>>);

impl CoreObserver for Events {
    fn on_event(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn outbox_changes(&self, account_id: i64) -> usize {
        let events = self.0.lock().unwrap();
        events
            .iter()
            .filter(|e| matches!(e, CoreEvent::OutboxChanged { account_id: a } if *a == account_id))
            .count()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn known_addresses_rank_recipients_first_and_clean_server_names() {
    let (core, acct, _fake, dir) = setup("known", AccountKind::Pop3).await;
    core.set_send_undo_delay(30).unwrap();
    let inbox = role_box(&core, acct, MailboxRole::Inbox);
    let mut store = Store::open(&dir).unwrap();
    for (uid, name, address) in [
        (1, Some("Bob \u{202e}Evil\r\nBcc: x@y"), "bob@example.org"),
        (2, None, "bad address"),
        (3, Some("Barbara"), "barbara@example.org"),
        (4, None, "alice@example.com"),
    ] {
        store
            .insert_message(&NewMessage {
                mailbox_id: inbox,
                uid: Some(uid),
                from_name: name,
                from_addr: Some(address),
                date: Some(uid),
                ..NewMessage::default()
            })
            .unwrap();
    }
    drop(store);

    let found = core.known_addresses(acct, "b".into(), 10).unwrap();
    let addresses: Vec<&str> = found.iter().map(|a| a.address.as_str()).collect();
    // Newest sender first; the malformed address never comes back.
    assert_eq!(addresses, ["barbara@example.org", "bob@example.org"]);
    // The hostile name is cleaned: no bidi override, no line break.
    let bob = found[1].name.as_deref().unwrap();
    assert!(!bob.contains('\u{202e}') && !bob.contains('\n') && !bob.contains('\r'));
    // Own address, empty prefix, zero limit: nothing. Control characters: refused.
    assert!(core
        .known_addresses(acct, "alice".into(), 10)
        .unwrap()
        .is_empty());
    assert!(core
        .known_addresses(acct, "  ".into(), 10)
        .unwrap()
        .is_empty());
    assert!(core
        .known_addresses(acct, "b".into(), 0)
        .unwrap()
        .is_empty());
    assert!(matches!(
        core.known_addresses(acct, "b\r\n".into(), 10),
        Err(FfiError::InvalidInput { .. })
    ));
    assert!(core.known_addresses(999, "b".into(), 10).is_err());

    // Sending to Bob (and Carol, Dave) makes Bob rank above Barbara, and the
    // send, its cancel, and a retry each announce an outbox change.
    // Each of these announces an outbox change (events arrive on a
    // background thread, and the sender may add its own, so wait for one more).
    let events = Arc::new(Events::default());
    core.set_observer(events.clone());
    let announced = |before: usize, what: &str| {
        wait_until(what, || events.outbox_changes(acct) > before);
        events.outbox_changes(acct)
    };
    let n = events.outbox_changes(acct);
    let r = core
        .send_message(draft(&core, acct, "Hello"))
        .await
        .unwrap();
    let n = announced(n, "send");
    let found = core.known_addresses(acct, "b".into(), 10).unwrap();
    assert_eq!(found[0].address, "bob@example.org");
    assert_eq!(found[0].name.as_deref(), Some("Bob"), "the typed name wins");
    assert_eq!(
        core.known_addresses(acct, "dav".into(), 10).unwrap()[0].address,
        "dave@example.net"
    );
    assert!(core.cancel_send(r.outbox_id).unwrap());
    let n = announced(n, "cancel");
    core.retry_outbox(acct).unwrap();
    let n = announced(n, "retry");
    let saved = core.save_draft(draft(&core, acct, "Later")).await.unwrap();
    let n = announced(n, "save draft");
    core.discard_draft(saved.draft_id.unwrap()).unwrap();
    announced(n, "discard draft");
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_attempts_count_up_so_a_stale_failure_is_recognisable() {
    // The incoming server is localhost:1, so every sync fails quickly.
    let (core, acct, _fake, dir) = setup("attempt", AccountKind::Pop3).await;
    assert_eq!(core.sync_status(acct).attempt, 0);
    let events = Arc::new(Events::default());
    core.set_observer(events.clone());
    let outcome_of = |n: u64| {
        events.0.lock().unwrap().iter().any(|e| {
            matches!(e, CoreEvent::SyncStatusChanged { status }
                if status.account_id == acct && status.attempt == n
                    && status.phase == SyncPhase::Failed)
        })
    };
    let before = core.sync_status(acct).attempt;
    core.sync_now(acct).unwrap();
    wait_until("first failure", || outcome_of(before + 1));
    let before = core.sync_status(acct).attempt;
    assert_eq!(before, 1);
    core.sync_now(acct).unwrap();
    wait_until("second failure", || outcome_of(before + 1));
    // Every Syncing status carries the number of the attempt it starts.
    let events = events.0.lock().unwrap();
    let starts: Vec<u64> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::SyncStatusChanged { status } if status.phase == SyncPhase::Syncing => {
                Some(status.attempt)
            }
            _ => None,
        })
        .collect();
    assert_eq!(starts[..2], [1, 2]);
    drop(events);
    core.stop_sync(acct);
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// Phase 8 #7: CR/LF smuggled in through server data (an RFC 2047 encoded
/// display name and a stored subject that decode to line breaks) cannot add
/// header lines to a reply that is then actually sent: the reply draft is
/// display-cleaned, and the bytes on the wire carry no injected header.
#[tokio::test(flavor = "multi_thread")]
async fn crlf_from_server_data_cannot_inject_headers_into_a_sent_reply() {
    let (core, acct, fake, dir) = setup("crlf-reply", AccountKind::Pop3).await;
    core.set_send_undo_delay(0).unwrap();
    let inbox = role_box(&core, acct, MailboxRole::Inbox);
    // "Bob\r\nBcc: victim@evil.example\r\nX-Injected: 1" as an encoded word.
    let raw = b"From: =?utf-8?B?Qm9iDQpCY2M6IHZpY3RpbUBldmlsLmV4YW1wbGUNClgtSW5qZWN0ZWQ6IDE=?= <bob@example.org>\r\n\
To: alice@example.com\r\nSubject: =?utf-8?B?UGxhbnMNCkJjYzogdmljdGltQGV2aWwuZXhhbXBsZQ==?=\r\n\
Message-ID: <crlf-1@example.org>\r\nContent-Type: text/plain\r\n\r\nhello\r\n";
    let mut store = Store::open(&dir).unwrap();
    let mid = store
        .insert_message(&NewMessage {
            mailbox_id: inbox,
            message_id: Some("crlf-1@example.org"),
            subject: Some("Plans\r\nBcc: victim@evil.example"),
            from_name: Some("Bob\r\nBcc: victim@evil.example\r\nX-Injected: 1"),
            from_addr: Some("bob@example.org"),
            body: Some(raw),
            ..NewMessage::default()
        })
        .unwrap();
    drop(store);

    let r = core.reply_draft(mid, true).unwrap();
    let controls = |s: &str| s.chars().any(char::is_control);
    assert!(!controls(&r.subject), "{:?}", r.subject);
    for a in r.to.iter().chain(&r.cc) {
        assert!(!controls(&a.address), "{a:?}");
        assert!(!a.name.as_deref().is_some_and(controls), "{a:?}");
    }
    assert!(!r
        .to
        .iter()
        .chain(&r.cc)
        .chain(&r.bcc)
        .any(|a| a.address.contains("evil")));
    let sent = core.send_message(r).await.unwrap();
    wait_until("reply sent", || {
        state_of(&core, acct, sent.outbox_id) == Some(OutboxState::Sent)
    });
    let delivered = fake.with(|s| s.delivered.clone());
    assert_eq!(delivered.len(), 1);
    let d = &delivered[0];
    assert_eq!(d.rcpts, ["bob@example.org"], "no smuggled recipient");
    let text = String::from_utf8_lossy(&d.data);
    let head = text.split("\r\n\r\n").next().unwrap();
    for line in head.split("\r\n") {
        let name = line.split(':').next().unwrap_or("").to_ascii_lowercase();
        assert!(
            name != "bcc" && name != "x-injected",
            "injected header: {line:?}"
        );
    }
    // The smuggled text survives only as inert words inside one Subject line.
    let subjects: Vec<&str> = head
        .split("\r\n")
        .filter(|l| l.starts_with("Subject:"))
        .collect();
    assert_eq!(subjects.len(), 1, "{head}");
    assert!(subjects[0].starts_with("Subject: Re: Plans"), "{head}");
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}
