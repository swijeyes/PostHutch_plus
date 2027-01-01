//! FFI surface tests, in process (no network): accounts and boundary
//! validation, the paged list, sanitised bodies and the `cid:` source,
//! actions with the confirmation gate and undo (POP3/local and IMAP queue
//! paths), events, and panic containment. The networked paths run against
//! Dovecot in `tests/dovecot.rs`. All data is synthetic.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::many_single_char_names
)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use posthutch_store::{NewMessage, Store, SyncState};

use crate::api::guard;
use crate::*;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("posthutch-ffi-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn open(tag: &str) -> (Arc<PosthutchCore>, PathBuf) {
    let dir = temp_dir(tag);
    let core = PosthutchCore::open(dir.to_str().unwrap(), SecretBackend::InMemory).unwrap();
    (core, dir)
}

fn server(host: &str, port: u16) -> ServerSettings {
    ServerSettings {
        host: host.into(),
        port,
        security: ConnectionSecurity::ImplicitTls,
        username: "user".into(),
        pinned_cert_sha256: None,
    }
}

fn config(kind: AccountKind) -> AccountConfig {
    AccountConfig {
        kind,
        email: "me@example.com".into(),
        display_name: Some("Me".into()),
        account_name: None,
        incoming: server("mail.example.com", 993),
        smtp: Some(server("smtp.example.com", 465)),
        pop3_retention: Pop3Retention::DeleteAfterDays { days: 14 },
        sync_interval_secs: DEFAULT_SYNC_INTERVAL_SECS,
        imap_push: false,
    }
}

const HTML_MSG: &[u8] = b"From: \"PayPal <billing@paypal.example>\" <evil@attacker.example>\r\n\
To: me@example.com\r\nSubject: Invoice \xe2\x80\xaefdp.exe\r\nMessage-ID: <html1@example.com>\r\n\
Date: Mon, 1 Jan 2024 10:00:00 +0000\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/related; boundary=\"b\"\r\n\r\n\
--b\r\nContent-Type: text/html\r\n\r\n\
<p onclick=\"x()\">Hello</p><script>steal()</script>\
<img src=\"https://tracker.example/p.gif\"><img src=\"cid:logo@x\"><img src=\"cid:page@x\">\r\n\
--b\r\nContent-Type: image/png\r\nContent-ID: <logo@x>\r\nContent-Transfer-Encoding: base64\r\n\r\n\
iVBORw0KGgo=\r\n\
--b\r\nContent-Type: text/html\r\nContent-ID: <page@x>\r\n\r\n<script>x()</script>\r\n\
--b--\r\n";

const TEXT_MSG: &[u8] = b"From: Bob <bob@example.com>\r\nTo: me@example.com\r\nSubject: Plain\r\n\
Message-ID: <text1@example.com>\r\nDate: Tue, 2 Jan 2024 10:00:00 +0000\r\n\r\n<b>not html</b> & more\r\n";

fn insert(
    store: &mut Store,
    mailbox_id: i64,
    uid: Option<i64>,
    n: i64,
    body: Option<&[u8]>,
) -> i64 {
    let mid = format!("m{n}@example.com");
    let subject = format!("Message {n}");
    store
        .insert_message(&NewMessage {
            mailbox_id,
            uid,
            message_id: if n % 5 == 0 { None } else { Some(&mid) },
            subject: Some(&subject),
            from_addr: Some("sender@example.com"),
            date: Some(1_700_000_000 + n),
            body,
            ..NewMessage::default()
        })
        .unwrap()
}

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);

impl CoreObserver for Recorder {
    fn on_event(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

fn wait_for(rec: &Recorder, pred: impl Fn(&CoreEvent) -> bool) -> bool {
    for _ in 0..200 {
        if rec.0.lock().unwrap().iter().any(&pred) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[tokio::test]
async fn account_crud_validation_and_secrets() {
    let (core, dir) = open("accounts");
    let rec = Arc::new(Recorder::default());
    core.set_observer(rec.clone());

    // Invalid input is rejected at the boundary, naming the field only.
    let mut bad = config(AccountKind::Imap);
    bad.incoming.host = "mail.example.com\r\nX".into();
    let err = core.add_account(bad, None).await.unwrap_err();
    assert_eq!(
        err,
        FfiError::InvalidInput {
            field: "host".into()
        }
    );
    let err = core
        .add_account(
            config(AccountKind::Imap),
            Some("pw\r\nA001 DELETE INBOX".into()),
        )
        .await
        .unwrap_err();
    assert_eq!(
        err,
        FfiError::InvalidInput {
            field: "password".into()
        }
    );
    assert!(!format!("{err:?}{err}").contains("DELETE"));
    assert!(
        core.list_accounts().unwrap().is_empty(),
        "nothing stored on rejection"
    );

    let a = core
        .add_account(config(AccountKind::Imap), Some("s3cret-pass".into()))
        .await
        .unwrap();
    assert_eq!(a.config.incoming.host, "mail.example.com");
    let p = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap();
    assert!(wait_for(&rec, |e| *e == CoreEvent::AccountsChanged));

    // The password is in the secret store, never in SQLite.
    let id = crate::api::password_id(a.id).unwrap();
    assert!(core.inner().secrets.get(&id).unwrap().is_some());
    let db = std::fs::read(dir.join("index.sqlite")).unwrap();
    assert!(!db.windows(11).any(|w| w == b"s3cret-pass"));
    let wal = std::fs::read(dir.join("index.sqlite-wal")).unwrap_or_default();
    assert!(!wal.windows(11).any(|w| w == b"s3cret-pass"));

    // POP3 accounts get their local folders.
    let roles: Vec<MailboxRole> = core
        .list_mailboxes(p.id)
        .unwrap()
        .iter()
        .map(|m| m.role)
        .collect();
    for r in [
        MailboxRole::Inbox,
        MailboxRole::Archive,
        MailboxRole::Drafts,
        MailboxRole::Sent,
        MailboxRole::Trash,
    ] {
        assert!(roles.contains(&r), "{r:?}");
    }

    // Update, kind change refused, pin.
    let mut c = config(AccountKind::Imap);
    c.display_name = Some("Renamed".into());
    assert_eq!(
        core.update_account(a.id, c)
            .await
            .unwrap()
            .config
            .display_name
            .as_deref(),
        Some("Renamed")
    );
    assert!(core
        .update_account(a.id, config(AccountKind::Pop3))
        .await
        .is_err());
    let pinned = core.pin_certificate(a.id, "ab".repeat(32)).await.unwrap();
    assert!(pinned.config.incoming.pinned_cert_sha256.is_some());
    assert!(core.pin_certificate(a.id, "zz".into()).await.is_err());

    // Remove deletes the secret and the rows.
    core.remove_account(a.id).await.unwrap();
    assert!(core.inner().secrets.get(&id).unwrap().is_none());
    assert_eq!(core.list_accounts().unwrap().len(), 1);
    assert_eq!(
        core.remove_account(a.id).await.unwrap_err(),
        FfiError::NotFound {
            what: "account".into()
        }
    );
    // A re-used row id never inherits an old secret.
    let again = core
        .add_account(config(AccountKind::Imap), None)
        .await
        .unwrap();
    let id2 = crate::api::password_id(again.id).unwrap();
    assert!(core.inner().secrets.get(&id2).unwrap().is_none());
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn boundary_rejects_bad_paging_ids_and_data_dirs() {
    let (core, dir) = open("boundary");
    assert!(PosthutchCore::open("relative/dir", SecretBackend::InMemory).is_err());
    assert!(PosthutchCore::open("", SecretBackend::InMemory).is_err());
    assert!(matches!(
        core.message_count(-1),
        Err(FfiError::InvalidInput { .. })
    ));
    assert!(matches!(
        core.message_count(42),
        Err(FfiError::NotFound { .. })
    ));
    for limit in [0, 1001] {
        assert!(matches!(
            core.message_window(1, SortOrder::DateDescending, 0, limit),
            Err(FfiError::InvalidInput { .. })
        ));
    }
    assert!(core
        .message_window(1, SortOrder::DateDescending, u64::MAX, 10)
        .is_err());
    assert!(matches!(
        core.inline_part(1, "a\r\nb".into()),
        Err(FfiError::InvalidInput { .. })
    ));
    assert!(matches!(
        core.perform_action(MessageAction::MarkRead, vec![], None, false),
        Err(FfiError::InvalidInput { .. })
    ));
    assert!(matches!(core.undo(12345), Err(FfiError::UndoUnavailable)));
    assert_eq!(display_name(), "Posthutch+");
    assert_eq!(system_id(), "posthutch");
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn panics_become_internal_errors() {
    let r: FfiResult<()> = guard(|| panic!("boom"));
    assert_eq!(r, Err(FfiError::Internal));
}

#[tokio::test]
async fn pop3_list_body_actions_and_undo() {
    let (core, dir) = open("pop3");
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap();
    let boxes = core.list_mailboxes(acct.id).unwrap();
    let id_of = |r: MailboxRole| boxes.iter().find(|m| m.role == r).unwrap().id;
    let (inbox, trash, archive) = (
        id_of(MailboxRole::Inbox),
        id_of(MailboxRole::Trash),
        id_of(MailboxRole::Archive),
    );

    let mut store = Store::open(&dir).unwrap();
    let mut ids = Vec::new();
    for n in 1..=12 {
        ids.push(insert(
            &mut store,
            inbox,
            None,
            n,
            Some(b"Subject: x\r\n\r\nbody\r\n"),
        ));
    }
    let html = insert(&mut store, inbox, None, 100, Some(HTML_MSG));
    let text = insert(&mut store, inbox, None, 101, Some(TEXT_MSG));
    let header_only = insert(&mut store, inbox, None, 102, None);
    drop(store);

    // Paged list: newest first, display-hardened.
    assert_eq!(core.message_count(inbox).unwrap(), 15);
    let w = core
        .message_window(inbox, SortOrder::DateDescending, 0, 3)
        .unwrap();
    assert_eq!(
        w.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![header_only, text, html]
    );
    assert!(!w[0].body_cached && w[1].body_cached);

    // Body: sanitised document, CSP first, remote blocked, spoof flagged.
    let b = core.message_body(html, false).await.unwrap();
    assert!(b.is_html);
    assert!(b
        .document_html
        .contains("<head><meta http-equiv=\"Content-Security-Policy\""));
    for bad in ["<script", "onclick", "tracker.example", "steal()"] {
        assert!(!b.document_html.contains(bad), "{bad}");
    }
    assert_eq!(b.remote_content, RemoteContentState::Blocked { count: 1 });
    assert_eq!(b.subject, "Invoice fdp.exe");
    assert!(!b.subject.contains('\u{202E}'));
    assert!(b.from[0].suspicious_name);
    // Opt-in per message, then per sender.
    let once = core.message_body(html, true).await.unwrap();
    assert_eq!(once.remote_content, RemoteContentState::AllowedForMessage);
    assert!(once.document_html.contains("tracker.example"));
    core.set_remote_content_for_sender(html, true).unwrap();
    assert_eq!(
        core.message_body(html, false).await.unwrap().remote_content,
        RemoteContentState::AllowedForSender
    );
    core.set_remote_content_for_sender(html, false).unwrap();

    // cid: serves only allow-listed images of this message.
    let png = core.inline_part(html, "<LOGO@x>".into()).unwrap().unwrap();
    assert_eq!(png.mime_type, "image/png");
    assert!(core.inline_part(html, "page@x".into()).unwrap().is_none());
    assert!(core.inline_part(text, "logo@x".into()).unwrap().is_none());
    assert!(core
        .inline_part(html, "missing@x".into())
        .unwrap()
        .is_none());

    let t = core.message_body(text, false).await.unwrap();
    assert!(!t.is_html);
    assert!(t
        .document_html
        .contains("&lt;b&gt;not html&lt;/b&gt; &amp; more"));
    assert_eq!(t.remote_content, RemoteContentState::NoneReferenced);
    assert_eq!(
        core.message_body(header_only, false).await.unwrap_err(),
        FfiError::BodyUnavailable
    );

    // Flags: exact undo of only what changed.
    let first = ids[0];
    core.perform_action(MessageAction::MarkRead, vec![first], None, false)
        .unwrap();
    let out = core
        .perform_action(MessageAction::MarkRead, vec![first, ids[1]], None, false)
        .unwrap();
    assert_eq!(out.affected, 2);
    core.undo(out.undo_token.unwrap()).unwrap();
    let flags = |id: i64| {
        Store::open(&dir)
            .unwrap()
            .message_detail(id)
            .unwrap()
            .unwrap()
            .flags
    };
    assert!(
        flags(first).seen,
        "was already read before the undone action"
    );
    assert!(!flags(ids[1]).seen);
    assert!(matches!(
        core.undo(out.undo_token.unwrap()),
        Err(FfiError::UndoUnavailable)
    ));

    // Delete: to the local Trash, undoable.
    let a = core
        .assess_action(MessageAction::Delete, vec![first], None)
        .unwrap();
    assert_eq!(a.effect, ActionEffect::MoveToTrash);
    assert!(a.undoable && !a.requires_confirmation);
    let out = core
        .perform_action(MessageAction::Delete, vec![first], None, false)
        .unwrap();
    assert_eq!(core.message_count(trash).unwrap(), 1);
    assert!(core.can_undo());
    let u = core.undo_last().unwrap();
    assert_eq!((u.restored, u.not_restorable), (1, 0));
    assert_eq!(core.message_count(trash).unwrap(), 0);
    assert!(out.undo_token.is_some());

    // Mass move (> 10) needs a confirmation; with it, it is undoable.
    let eleven: Vec<i64> = ids[..11].to_vec();
    assert_eq!(
        core.perform_action(MessageAction::Archive, eleven.clone(), None, false)
            .unwrap_err(),
        FfiError::ConfirmationRequired { count: 11 }
    );
    assert_eq!(core.message_count(archive).unwrap(), 0, "nothing happened");
    let out = core
        .perform_action(MessageAction::Archive, eleven.clone(), None, true)
        .unwrap();
    assert_eq!(core.message_count(archive).unwrap(), 11);
    core.undo(out.undo_token.unwrap()).unwrap();
    assert_eq!(core.message_count(archive).unwrap(), 0);

    // Deleting from Trash is permanent: always confirmed, never undoable.
    core.perform_action(MessageAction::Delete, vec![ids[2]], None, false)
        .unwrap();
    let a = core
        .assess_action(MessageAction::Delete, vec![ids[2]], None)
        .unwrap();
    assert_eq!(a.effect, ActionEffect::DeletePermanently);
    assert!(a.requires_confirmation && !a.undoable);
    assert_eq!(
        core.perform_action(MessageAction::Delete, vec![ids[2]], None, false)
            .unwrap_err(),
        FfiError::ConfirmationRequired { count: 1 }
    );
    let out = core
        .perform_action(MessageAction::Delete, vec![ids[2]], None, true)
        .unwrap();
    assert_eq!(out.undo_token, None);
    assert_eq!(core.message_count(trash).unwrap(), 0);

    // Mixed mailboxes: a move (caller-chosen destination) is refused; other
    // actions run per mailbox under one verdict and one undo (ADR-0080).
    // Unknown ids and same-mailbox moves are refused.
    core.perform_action(MessageAction::Delete, vec![ids[3]], None, false)
        .unwrap();
    assert_eq!(
        core.perform_action(
            MessageAction::Move,
            vec![ids[3], ids[4]],
            Some(archive),
            false
        )
        .unwrap_err(),
        FfiError::InvalidInput {
            field: "message_ids (mixed mailboxes)".into()
        }
    );
    assert!(core
        .perform_action(MessageAction::MarkRead, vec![ids[3], ids[4]], None, false)
        .is_ok());
    assert!(core
        .perform_action(MessageAction::MarkRead, vec![999_999], None, false)
        .is_err());
    assert!(core
        .perform_action(MessageAction::Move, vec![ids[4]], Some(inbox), false)
        .is_err());
    assert!(core
        .perform_action(MessageAction::Move, vec![ids[4]], None, false)
        .is_err());
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// IMAP actions go through the queue; destructive ones are held and can be
/// withdrawn, or reversed by Message-ID once attempted.
#[tokio::test]
async fn imap_actions_are_queued_held_and_undone() {
    let (core, dir) = open("imap");
    let rec = Arc::new(Recorder::default());
    core.set_observer(rec.clone());
    let acct = core
        .add_account(config(AccountKind::Imap), None)
        .await
        .unwrap();
    let mut store = Store::open(&dir).unwrap();
    let inbox = store
        .upsert_mailbox(acct.id, "INBOX", Some("INBOX"), Some("/"), None)
        .unwrap();
    let trash = store
        .upsert_mailbox(acct.id, "Trash", Some("Trash"), Some("/"), Some("\\Trash"))
        .unwrap();
    let state = SyncState {
        uidvalidity: Some(7),
        ..SyncState::default()
    };
    store.set_sync_state(inbox, &state).unwrap();
    store.set_sync_state(trash, &state).unwrap();
    // n = 5 has no Message-ID.
    let ids: Vec<i64> = (1..=5)
        .map(|n| insert(&mut store, inbox, Some(n), n, None))
        .collect();

    // Flags: queued (persist-first) and undone with the inverse.
    let out = core
        .perform_action(MessageAction::Flag, vec![ids[0]], None, false)
        .unwrap();
    assert_eq!(store.pending_actions(acct.id).unwrap().len(), 1);
    assert!(store.message_detail(ids[0]).unwrap().unwrap().flags.flagged);
    core.undo(out.undo_token.unwrap()).unwrap();
    assert_eq!(store.pending_actions(acct.id).unwrap().len(), 2);
    assert!(!store.message_detail(ids[0]).unwrap().unwrap().flags.flagged);
    assert!(wait_for(&rec, |e| *e
        == CoreEvent::MessagesChanged { mailbox_id: inbox }));

    // Delete → Trash: hidden and queued immediately for instant server sync;
    // undo before replay withdraws it cleanly.
    let before = store.pending_actions(acct.id).unwrap().len();
    let out = core
        .perform_action(MessageAction::Delete, vec![ids[1], ids[4]], None, false)
        .unwrap();
    assert_eq!(core.message_count(inbox).unwrap(), 3);
    let queued_list = store.pending_actions(acct.id).unwrap();
    assert_eq!(queued_list.len(), before + 1);
    assert_eq!(queued_list.last().unwrap().not_before, 0);
    let u = core.undo(out.undo_token.unwrap()).unwrap();
    assert_eq!((u.restored, u.not_restorable), (2, 0));
    assert_eq!(core.message_count(inbox).unwrap(), 5);
    assert_eq!(store.pending_actions(acct.id).unwrap().len(), before);

    // Once attempted, undo queues a move back by Message-ID; the message
    // without one is reported as not restorable.
    let out = core
        .perform_action(MessageAction::Delete, vec![ids[1], ids[4]], None, false)
        .unwrap();
    let queued = store.pending_actions(acct.id).unwrap().last().unwrap().id;
    store.begin_action_attempt(queued).unwrap();
    let u = core.undo(out.undo_token.unwrap()).unwrap();
    assert_eq!((u.restored, u.not_restorable), (1, 1));
    let last = store
        .pending_actions(acct.id)
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last.kind, "move_by_message_id");
    assert!(last.payload.contains("m2@example.com"));
    assert_eq!(core.message_count(inbox).unwrap(), 4);

    // MarkDeleted when the account has no Trash.
    store.remove_mailbox(trash).unwrap();
    let a = core
        .assess_action(MessageAction::Delete, vec![ids[2]], None)
        .unwrap();
    assert_eq!(a.effect, ActionEffect::MarkDeleted);
    core.perform_action(MessageAction::Delete, vec![ids[2]], None, false)
        .unwrap();
    assert!(store.message_detail(ids[2]).unwrap().unwrap().flags.deleted);
    core.undo_last().unwrap();
    assert!(!store.message_detail(ids[2]).unwrap().unwrap().flags.deleted);

    // Archive without an Archive mailbox is refused, not guessed.
    assert!(matches!(
        core.perform_action(MessageAction::Archive, vec![ids[2]], None, false),
        Err(FfiError::NotFound { .. })
    ));

    // Status reports the queue; sync of an account without a password fails
    // closed with a typed reason (no network attempted). Check `phase` on the
    // observed event itself so a fast retry transition to `Syncing` on a slow
    // CI runner cannot race with a subsequent `sync_status()` poll.
    core.sync_now(acct.id).unwrap();
    assert!(wait_for(&rec, |e| matches!(
        e,
        CoreEvent::SyncStatusChanged { status }
            if status.phase == SyncPhase::Failed
                && status.failure == Some(FailureKind::MissingPassword)
                && status.pending_actions >= 3
    )));
    core.stop_sync(acct.id);
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// F-003 regression: queue ids are SQLite rowids and are reused once the
/// queue drains. Undoing a move that already ran must queue the inverse
/// move, never withdraw a later action that happens to have the same id.
#[tokio::test]
async fn undo_after_the_queue_drained_never_cancels_a_reused_queue_id() {
    let (core, dir) = open("reuse");
    let acct = core
        .add_account(config(AccountKind::Imap), None)
        .await
        .unwrap();
    let mut store = Store::open(&dir).unwrap();
    let inbox = store
        .upsert_mailbox(acct.id, "INBOX", Some("INBOX"), Some("/"), None)
        .unwrap();
    let trash = store
        .upsert_mailbox(acct.id, "Trash", Some("Trash"), Some("/"), Some("\\Trash"))
        .unwrap();
    let state = SyncState {
        uidvalidity: Some(7),
        ..SyncState::default()
    };
    store.set_sync_state(inbox, &state).unwrap();
    store.set_sync_state(trash, &state).unwrap();
    let ids: Vec<i64> = (1..=2)
        .map(|n| insert(&mut store, inbox, Some(n), n, None))
        .collect();

    let delete = core
        .perform_action(MessageAction::Delete, vec![ids[0]], None, false)
        .unwrap();
    let moved = store.pending_actions(acct.id).unwrap()[0].id;
    // The move ran and the queue drained.
    store.begin_action_attempt(moved).unwrap();
    store.complete_action(moved).unwrap();
    // A later action gets the same queue id.
    core.perform_action(MessageAction::Flag, vec![ids[1]], None, false)
        .unwrap();
    let flag = store.pending_actions(acct.id).unwrap()[0].clone();
    assert_eq!(flag.id, moved, "rowid reused");

    let u = core.undo(delete.undo_token.unwrap()).unwrap();
    assert_eq!((u.restored, u.not_restorable), (1, 0));
    let kinds: Vec<String> = store
        .pending_actions(acct.id)
        .unwrap()
        .into_iter()
        .map(|a| a.kind)
        .collect();
    assert_eq!(kinds, ["set_flags", "move_by_message_id"], "flag kept");
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

#[allow(clippy::too_many_arguments)]
fn arrive(
    store: &mut Store,
    mailbox_id: i64,
    n: i64,
    from: &str,
    to: &str,
    subject: &str,
    seen: bool,
    in_reply_to: Option<&str>,
) -> i64 {
    let mid = format!("a{n}@example.com");
    store
        .insert_message(&NewMessage {
            mailbox_id,
            message_id: Some(&mid),
            in_reply_to,
            subject: Some(subject),
            from_addr: Some(from),
            recipients_fts: Some(to),
            date: Some(1_700_000_000 + n),
            flags: posthutch_core::MessageFlags {
                seen,
                ..posthutch_core::MessageFlags::default()
            },
            ..NewMessage::default()
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn filters_act_only_on_new_inbox_mail_and_never_delete() {
    let (core, dir) = open("filters");
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let boxes = core.list_mailboxes(acct).unwrap();
    let id_of = |r: MailboxRole| boxes.iter().find(|m| m.role == r).unwrap().id;
    let (inbox, trash, archive) = (
        id_of(MailboxRole::Inbox),
        id_of(MailboxRole::Trash),
        id_of(MailboxRole::Archive),
    );
    let other = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let foreign = core
        .list_mailboxes(other)
        .unwrap()
        .into_iter()
        .find(|m| m.role == MailboxRole::Archive)
        .unwrap()
        .id;

    // Rules: refused for Trash, the Inbox, another account, empty/control text, no action.
    let rule = |field, contains: &str, action| FilterRule {
        enabled: true,
        field,
        contains: contains.into(),
        action,
    };
    for bad in [
        rule(
            FilterField::From,
            "x",
            Some(FilterAction::Move { mailbox_id: trash }),
        ),
        rule(
            FilterField::From,
            "x",
            Some(FilterAction::Move { mailbox_id: inbox }),
        ),
        rule(
            FilterField::From,
            "x",
            Some(FilterAction::Move {
                mailbox_id: foreign,
            }),
        ),
        rule(FilterField::From, "  ", Some(FilterAction::Flag)),
        rule(FilterField::From, "a\u{202e}b", Some(FilterAction::Flag)),
        rule(FilterField::From, "a\nb", Some(FilterAction::Flag)),
        rule(FilterField::From, "x", None),
    ] {
        assert!(
            matches!(
                core.set_filters(acct, vec![bad.clone()]),
                Err(FfiError::InvalidInput { .. })
            ),
            "{bad:?}"
        );
    }
    let rules = vec![
        rule(
            FilterField::To,
            "List@Example.org",
            Some(FilterAction::Move {
                mailbox_id: archive,
            }),
        ),
        rule(FilterField::Subject, "URGENT", Some(FilterAction::Flag)),
        rule(FilterField::From, "noise", Some(FilterAction::MarkRead)),
    ];
    core.set_filters(acct, rules.clone()).unwrap();
    assert_eq!(core.filters(acct).unwrap(), rules);

    // Mail already there when the account is new: settled silently, never filtered.
    let mut store = Store::open(&dir).unwrap();
    let old = arrive(
        &mut store,
        inbox,
        1,
        "x@example.org",
        "list@example.org",
        "old",
        false,
        None,
    );
    drop(store);
    let rec = Arc::new(Recorder::default());
    core.set_observer(rec.clone());
    crate::organize::process_arrivals(&core.inner, acct);
    assert!(core
        .message_window(inbox, SortOrder::DateDescending, 0, 50)
        .unwrap()
        .iter()
        .any(|m| m.id == old));

    // New mail.
    let mut store = Store::open(&dir).unwrap();
    let listed = arrive(
        &mut store,
        inbox,
        2,
        "x@example.org",
        "list@example.org",
        "digest",
        false,
        None,
    );
    let urgent = arrive(
        &mut store,
        inbox,
        3,
        "boss@example.org",
        "me@example.com",
        "Urgent: call",
        false,
        None,
    );
    let noisy = arrive(
        &mut store,
        inbox,
        4,
        "noise@example.org",
        "me@example.com",
        "ad",
        false,
        None,
    );
    let plain = arrive(
        &mut store,
        inbox,
        5,
        "Ann@example.org",
        "me@example.com",
        "Re: hi",
        false,
        Some("<a3@example.com>"),
    );
    let read = arrive(
        &mut store,
        inbox,
        6,
        "x@example.org",
        "list@example.org",
        "read on phone",
        true,
        None,
    );
    let mut bulk = Vec::new();
    for n in 10..25 {
        bulk.push(arrive(
            &mut store,
            inbox,
            n,
            "x@example.org",
            "list@example.org",
            "bulk",
            false,
            None,
        ));
    }
    drop(store);
    crate::organize::process_arrivals(&core.inner, acct);

    let listing = |b: i64| -> Vec<MessageSummary> {
        core.message_window(b, SortOrder::DateDescending, 0, 100)
            .unwrap()
    };
    let inbox_now = listing(inbox);
    let archive_now = listing(archive);
    // Moved (including more than the mass-action threshold), not deleted.
    for id in std::iter::once(listed).chain(bulk.iter().copied()) {
        assert!(archive_now.iter().any(|m| m.id == id), "{id} archived");
    }
    assert!(listing(trash).is_empty(), "filters never reach Trash");
    // Already-read mail is not an arrival, so it stays even though it matches.
    assert!(inbox_now.iter().any(|m| m.id == read));
    let get = |id| inbox_now.iter().find(|m| m.id == id).unwrap().clone();
    assert!(get(urgent).flags.flagged);
    assert!(get(noisy).flags.seen);
    assert!(!get(plain).flags.flagged && !get(plain).flags.seen);
    // Filter moves are not on the user's undo stack.
    assert!(!core.can_undo());

    // One NewMail for what stayed unread in the Inbox, newest first.
    assert!(wait_for(&rec, |e| matches!(e, CoreEvent::NewMail { .. })));
    let mails: Vec<CoreEvent> = rec
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|e| matches!(e, CoreEvent::NewMail { .. }))
        .cloned()
        .collect();
    assert_eq!(mails.len(), 1);
    let CoreEvent::NewMail {
        account_id,
        mailbox_id,
        count,
        previews,
    } = &mails[0]
    else {
        unreachable!()
    };
    assert_eq!((*account_id, *mailbox_id, *count), (acct, inbox, 2));
    assert_eq!(
        previews.iter().map(|p| p.message_id).collect::<Vec<_>>(),
        [plain, urgent]
    );
    assert_eq!(previews[1].subject, "Urgent: call");
    assert_eq!(previews[1].from, "boss@example.org");

    // A second pass finds nothing new.
    crate::organize::process_arrivals(&core.inner, acct);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        rec.0
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, CoreEvent::NewMail { .. }))
            .count(),
        1
    );

    // Search: operators and scopes; a bad query names the problem without echoing it.
    let hits = core
        .search_window(
            SearchScope::Account { account_id: acct },
            "from:noise".into(),
            0,
            10,
        )
        .unwrap();
    assert_eq!(
        hits.iter().map(|h| h.summary.id).collect::<Vec<_>>(),
        [noisy]
    );
    assert_eq!(hits[0].mailbox_id, inbox);
    assert_eq!(
        core.search_count(
            SearchScope::Mailbox {
                mailbox_id: archive
            },
            "subject:bulk".into()
        )
        .unwrap(),
        15
    );
    assert_eq!(
        core.search_count(SearchScope::Account { account_id: other }, "bulk".into())
            .unwrap(),
        0
    );
    match core.search_count(SearchScope::Everywhere, "before:2026-02-31".into()) {
        Err(FfiError::InvalidInput { field }) => assert!(!field.contains("2026"), "{field}"),
        other => panic!("{other:?}"),
    }
    assert!(core
        .search_count(
            SearchScope::Mailbox {
                mailbox_id: 999_999
            },
            "x".into()
        )
        .is_err());
    assert!(core
        .search_window(SearchScope::Everywhere, "x".into(), 0, 0)
        .is_err());

    // Threads: the reply sits under its parent; the cache follows changes.
    let threads = core.thread_window(inbox, 0, 100).unwrap();
    assert_eq!(threads.len() as u64, core.thread_count(inbox).unwrap());
    let pos = |id| threads.iter().position(|t| t.summary.id == id).unwrap();
    assert_eq!(pos(plain), pos(urgent) + 1);
    assert_eq!(threads[pos(plain)].depth, 1);
    assert_eq!(threads[pos(plain)].thread_id, urgent);
    core.perform_action(MessageAction::Move, vec![plain], Some(archive), false)
        .unwrap();
    assert!(core
        .thread_window(inbox, 0, 100)
        .unwrap()
        .iter()
        .all(|t| t.summary.id != plain));

    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// F-011: more new mail than one pass handles stays pending for the next
/// pass (filters and the notification still see it); F-008: previews show
/// the address next to a display name.
#[tokio::test(flavor = "multi_thread")]
async fn arrivals_over_the_cap_wait_for_the_next_pass() {
    let (core, dir) = open("arrivalcap");
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let inbox = core
        .list_mailboxes(acct)
        .unwrap()
        .into_iter()
        .find(|m| m.role == MailboxRole::Inbox)
        .unwrap()
        .id;
    crate::organize::process_arrivals(&core.inner, acct); // first pass: primes
    let mut store = Store::open(&dir).unwrap();
    for n in 0..1_005 {
        store
            .insert_message(&NewMessage {
                mailbox_id: inbox,
                subject: Some("bulk"),
                from_name: Some("Boss"),
                from_addr: Some("attacker@example.org"),
                date: Some(1_700_000_000 + n),
                ..NewMessage::default()
            })
            .unwrap();
    }
    drop(store);
    let rec = Arc::new(Recorder::default());
    core.set_observer(rec.clone());
    let counts = |rec: &Recorder| -> Vec<u64> {
        rec.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                CoreEvent::NewMail { count, .. } => Some(*count),
                _ => None,
            })
            .collect()
    };
    crate::organize::process_arrivals(&core.inner, acct);
    assert!(wait_for(&rec, |e| matches!(e, CoreEvent::NewMail { .. })));
    crate::organize::process_arrivals(&core.inner, acct);
    for _ in 0..100 {
        if counts(&rec).len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(counts(&rec), [1_000, 5]);
    let from = rec
        .0
        .lock()
        .unwrap()
        .iter()
        .find_map(|e| match e {
            CoreEvent::NewMail { previews, .. } => previews.first().map(|p| p.from.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(from, "Boss <attacker@example.org>");
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// ADR-0072: the user's Trash/Archive/Junk choice is what Delete, Archive,
/// and filters use; unsafe choices are refused.
#[tokio::test(flavor = "multi_thread")]
async fn special_folder_choices_drive_delete_archive_and_filters() {
    let (core, dir) = open("specialfolders");
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let boxes = core.list_mailboxes(acct).unwrap();
    let id_of = |r: MailboxRole| boxes.iter().find(|m| m.role == r).unwrap().id;
    let (inbox, trash, archive, sent) = (
        id_of(MailboxRole::Inbox),
        id_of(MailboxRole::Trash),
        id_of(MailboxRole::Archive),
        id_of(MailboxRole::Sent),
    );
    let mut store = Store::open(&dir).unwrap();
    let bin = store.add_mailbox(acct, "Bin", None).unwrap();
    let keep = store.add_mailbox(acct, "Keep", None).unwrap();
    let m1 = insert(
        &mut store,
        inbox,
        None,
        1,
        Some(b"Subject: x\r\n\r\nbody\r\n"),
    );
    let m2 = insert(
        &mut store,
        inbox,
        None,
        2,
        Some(b"Subject: y\r\n\r\nbody\r\n"),
    );
    drop(store);

    let current = |role: MailboxRole| {
        core.special_folders(acct)
            .unwrap()
            .into_iter()
            .find(|f| f.role == role)
            .unwrap()
    };
    assert_eq!(current(MailboxRole::Trash).mailbox_id, Some(trash));
    assert!(!current(MailboxRole::Trash).chosen);

    // Refused: Inbox, Sent, a folder holding another role, a non-special role.
    for (role, target) in [
        (MailboxRole::Trash, Some(inbox)),
        (MailboxRole::Trash, Some(sent)),
        (MailboxRole::Trash, Some(archive)),
        (MailboxRole::Sent, Some(bin)),
    ] {
        assert!(
            matches!(
                core.set_special_folder(acct, role, target),
                Err(FfiError::InvalidInput { .. })
            ),
            "{role:?} -> {target:?}"
        );
    }

    // Trash -> Bin: Delete now moves there, and the old Trash is a plain folder.
    core.set_special_folder(acct, MailboxRole::Trash, Some(bin))
        .unwrap();
    let t = current(MailboxRole::Trash);
    assert_eq!(
        (t.mailbox_id, t.chosen, t.server_mailbox_id),
        (Some(bin), true, Some(trash))
    );
    core.perform_action(MessageAction::Delete, vec![m1], None, false)
        .unwrap();
    let in_bin = core
        .message_window(bin, SortOrder::DateDescending, 0, 10)
        .unwrap();
    assert_eq!(in_bin.iter().map(|m| m.id).collect::<Vec<_>>(), [m1]);
    assert_eq!(
        core.message_window(trash, SortOrder::DateDescending, 0, 10)
            .unwrap()
            .len(),
        0
    );
    // Filters may not move into the chosen Trash.
    let to_bin = FilterRule {
        enabled: true,
        field: FilterField::From,
        contains: "x".into(),
        action: Some(FilterAction::Move { mailbox_id: bin }),
    };
    assert!(core.set_filters(acct, vec![to_bin]).is_err());

    // Archive -> Keep.
    core.set_special_folder(acct, MailboxRole::Archive, Some(keep))
        .unwrap();
    core.perform_action(MessageAction::Archive, vec![m2], None, false)
        .unwrap();
    assert_eq!(
        core.message_window(keep, SortOrder::DateDescending, 0, 10)
            .unwrap()
            .len(),
        1
    );

    // Back to automatic.
    core.set_special_folder(acct, MailboxRole::Trash, None)
        .unwrap();
    assert_eq!(current(MailboxRole::Trash).mailbox_id, Some(trash));
    assert!(!current(MailboxRole::Trash).chosen);
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// 0.2 inline attachments: allow-listed image attachments not already shown
/// by the HTML appear after the body via `cid:`; SVG and other types never
/// do; file names are escaped; the gallery adds no network source.
#[tokio::test(flavor = "multi_thread")]
async fn image_attachments_show_inline_through_cid_only() {
    let (core, dir) = open("inlineatt");
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let inbox = core
        .list_mailboxes(acct)
        .unwrap()
        .into_iter()
        .find(|m| m.role == MailboxRole::Inbox)
        .unwrap()
        .id;
    // 1x1 PNG.
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let raw = format!(
        "From: a@example.org\r\nTo: me@example.com\r\nSubject: pics\r\nMessage-ID: <p1@example.org>\r\n\
MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n\
--b\r\nContent-Type: text/html\r\n\r\n<p>see <img src=\"cid:shown@x\"></p>\r\n\
--b\r\nContent-Type: image/png\r\nContent-ID: <shown@x>\r\nContent-Disposition: inline\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n\
--b\r\nContent-Type: image/png\r\nContent-Disposition: attachment; filename=\"<script>x.png\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n\
--b\r\nContent-Type: image/svg+xml\r\nContent-Disposition: attachment; filename=\"logo.svg\"\r\n\r\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>\r\n\
--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"a.pdf\"\r\n\r\n%PDF-1.4\r\n\
--b--\r\n"
    );
    let mut store = Store::open(&dir).unwrap();
    let id = insert(&mut store, inbox, None, 1, Some(raw.as_bytes()));
    drop(store);
    let b = core.message_body(id, false).await.unwrap();
    let doc = &b.document_html;
    // The attachment (index 1) is shown; the already-shown inline image is not repeated.
    assert!(doc.contains("cid:posthutch-attachment-1@local"), "{doc}");
    assert!(!doc.contains("cid:posthutch-attachment-0@local"));
    assert!(!doc.contains("posthutch-attachment-2"), "svg never inline");
    assert!(!doc.contains("posthutch-attachment-3"), "pdf never inline");
    assert!(!doc.contains("<script"), "file name escaped");
    assert!(
        doc.starts_with("<!DOCTYPE html><html><head><meta http-equiv=\"Content-Security-Policy\"")
    );
    // Served by the cid: handler, allow-listed types only.
    let part = core
        .inline_part(id, "posthutch-attachment-1@local".into())
        .unwrap()
        .unwrap();
    assert_eq!(part.mime_type, "image/png");
    assert!(core
        .inline_part(id, "posthutch-attachment-2@local".into())
        .unwrap()
        .is_none());
    assert!(core
        .inline_part(id, "posthutch-attachment-99@local".into())
        .unwrap()
        .is_none());
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// 0.2: list rows carry recipients and the attachment flag; mailboxes carry
/// total size and deleted count; raw source is plain, cleaned text.
#[tokio::test(flavor = "multi_thread")]
async fn list_columns_mailbox_stats_and_raw_source() {
    let (core, dir) = open("columns");
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let inbox = core
        .list_mailboxes(acct)
        .unwrap()
        .into_iter()
        .find(|m| m.role == MailboxRole::Inbox)
        .unwrap()
        .id;
    let raw = b"From: a@example.org\r\nTo: b@example.org\r\nSubject: hi \xe2\x80\xae there\r\n\r\nbody\x07 text\r\n";
    let mut store = Store::open(&dir).unwrap();
    let with = store
        .insert_message(&NewMessage {
            mailbox_id: inbox,
            subject: Some("with"),
            recipients_fts: Some("b@example.org, c@example.org"),
            size: Some(1000),
            has_attachments: true,
            body: Some(raw),
            flags: posthutch_core::MessageFlags {
                deleted: true,
                ..posthutch_core::MessageFlags::default()
            },
            ..NewMessage::default()
        })
        .unwrap();
    let without = store
        .insert_message(&NewMessage {
            mailbox_id: inbox,
            subject: Some("without"),
            size: Some(500),
            ..NewMessage::default()
        })
        .unwrap();
    drop(store);
    let rows = core
        .message_window(inbox, SortOrder::DateDescending, 0, 10)
        .unwrap();
    let get = |id| rows.iter().find(|m| m.id == id).unwrap().clone();
    assert!(get(with).has_attachments && !get(without).has_attachments);
    assert_eq!(
        get(with).to.as_deref(),
        Some("b@example.org, c@example.org")
    );
    let m = core
        .list_mailboxes(acct)
        .unwrap()
        .into_iter()
        .find(|m| m.id == inbox)
        .unwrap();
    assert_eq!((m.size_bytes, m.deleted), (1500, 1));

    let headers = core.message_source(with, true).unwrap();
    assert!(headers.contains("Subject: hi") && !headers.contains("body"));
    assert!(!headers.contains('\u{202e}') && !headers.contains('\r'));
    let full = core.message_source(with, false).unwrap();
    assert!(full.contains("body text") || full.contains("body text\n"));
    assert!(!full.contains('\u{7}'));
    assert!(matches!(
        core.message_source(without, false),
        Err(FfiError::BodyUnavailable)
    ));
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// 0.5 smart mailboxes (ADR-0080): cross-account All Inboxes / Flagged /
/// Unread with counts, sorted windows naming the real account and mailbox,
/// actions over rows of several mailboxes gated once on the combined count
/// and undone together, and the change event.
#[tokio::test]
async fn smart_mailboxes_span_accounts_and_actions_work_on_their_rows() {
    let (core, dir) = open("smart");
    let rec = Arc::new(Recorder::default());
    core.set_observer(rec.clone());
    let mut accounts = Vec::new();
    for _ in 0..2 {
        let acct = core
            .add_account(config(AccountKind::Pop3), None)
            .await
            .unwrap()
            .id;
        let boxes = core.list_mailboxes(acct).unwrap();
        let id_of = |r: MailboxRole| boxes.iter().find(|m| m.role == r).unwrap().id;
        accounts.push((
            acct,
            id_of(MailboxRole::Inbox),
            id_of(MailboxRole::Trash),
            id_of(MailboxRole::Archive),
        ));
    }
    let (a, a_inbox, a_trash, a_archive) = accounts[0];
    let (b, b_inbox, _, _) = accounts[1];
    let mut store = Store::open(&dir).unwrap();
    let flagged = posthutch_core::MessageFlags {
        flagged: true,
        ..posthutch_core::MessageFlags::default()
    };
    let mut put = |mailbox_id: i64, n: i64, flags: posthutch_core::MessageFlags| {
        let subject = format!("Smart {n}");
        store
            .insert_message(&NewMessage {
                mailbox_id,
                subject: Some(&subject),
                date: Some(1_700_000_000 + n),
                flags,
                body: Some(b"Subject: x\r\n\r\nbody\r\n"),
                ..NewMessage::default()
            })
            .unwrap()
    };
    // Six unread in each Inbox (one flagged per account), one flagged
    // unread in a's Archive, one flagged unread in a's Trash (excluded).
    let mut a_ids = Vec::new();
    let mut b_ids = Vec::new();
    for n in 0..6 {
        let f = if n == 0 {
            flagged
        } else {
            posthutch_core::MessageFlags::default()
        };
        a_ids.push(put(a_inbox, n * 2, f));
        b_ids.push(put(b_inbox, n * 2 + 1, f));
    }
    let archived = put(a_archive, 100, flagged);
    put(a_trash, 101, flagged);
    drop(store);

    let info = core.smart_mailboxes().unwrap();
    let get = |k: SmartMailboxKind| *info.iter().find(|i| i.kind == k).as_ref().unwrap();
    assert_eq!(
        info.iter().map(|i| i.kind).collect::<Vec<_>>(),
        [
            SmartMailboxKind::AllInboxes,
            SmartMailboxKind::Flagged,
            SmartMailboxKind::Unread
        ]
    );
    assert_eq!(
        (
            get(SmartMailboxKind::AllInboxes).total,
            get(SmartMailboxKind::AllInboxes).unread
        ),
        (12, 12)
    );
    assert_eq!(get(SmartMailboxKind::Flagged).total, 3);
    assert_eq!(get(SmartMailboxKind::Unread).total, 13);
    assert_eq!(
        core.smart_mailbox_count(SmartMailboxKind::AllInboxes)
            .unwrap(),
        12
    );

    // Newest first, interleaved across accounts; each row names its home.
    let rows = core
        .smart_mailbox_window(
            SmartMailboxKind::AllInboxes,
            SortOrder::DateDescending,
            0,
            3,
        )
        .unwrap();
    assert_eq!(
        rows.iter()
            .map(|h| (h.summary.id, h.account_id, h.mailbox_id))
            .collect::<Vec<_>>(),
        [
            (b_ids[5], b, b_inbox),
            (a_ids[5], a, a_inbox),
            (b_ids[4], b, b_inbox)
        ]
    );
    let flagged_rows = core
        .smart_mailbox_window(SmartMailboxKind::Flagged, SortOrder::DateAscending, 0, 10)
        .unwrap();
    assert_eq!(
        flagged_rows
            .iter()
            .map(|h| h.summary.id)
            .collect::<Vec<_>>(),
        [a_ids[0], b_ids[0], archived]
    );
    // Bounds are checked at the boundary.
    for bad in [0, 1001] {
        assert!(matches!(
            core.smart_mailbox_window(SmartMailboxKind::Unread, SortOrder::DateDescending, 0, bad),
            Err(FfiError::InvalidInput { .. })
        ));
    }
    assert!(matches!(
        core.smart_mailbox_window(
            SmartMailboxKind::Unread,
            SortOrder::DateDescending,
            u64::MAX,
            10
        ),
        Err(FfiError::InvalidInput { .. })
    ));
    // The other sort orders work too.
    let by_subject = core
        .smart_mailbox_window(
            SmartMailboxKind::Unread,
            SortOrder::SubjectAscending,
            0,
            1000,
        )
        .unwrap();
    assert_eq!(by_subject.len(), 13);

    // An existing action on rows from two accounts: marked read together,
    // one undo restores both.
    rec.0.lock().unwrap().clear();
    let pair = vec![a_ids[1], b_ids[1]];
    let out = core
        .perform_action(MessageAction::MarkRead, pair, None, false)
        .unwrap();
    assert_eq!(out.affected, 2);
    assert_eq!(
        core.smart_mailbox_count(SmartMailboxKind::Unread).unwrap(),
        11
    );
    assert!(wait_for(&rec, |e| *e == CoreEvent::SmartMailboxesChanged));
    let undone = core.undo(out.undo_token.unwrap()).unwrap();
    assert_eq!(undone.restored, 2);
    assert_eq!(
        core.smart_mailbox_count(SmartMailboxKind::Unread).unwrap(),
        13
    );

    // Splitting by mailbox never dodges the mass-action confirmation: 12
    // deletes (6 + 6, each part under the threshold) need confirming.
    let all: Vec<i64> = a_ids.iter().chain(&b_ids).copied().collect();
    let verdict = core
        .assess_action(MessageAction::Delete, all.clone(), None)
        .unwrap();
    assert!(verdict.requires_confirmation && verdict.destructive && verdict.undoable);
    assert_eq!(
        (verdict.count, verdict.effect),
        (12, ActionEffect::MoveToTrash)
    );
    assert_eq!(
        core.perform_action(MessageAction::Delete, all.clone(), None, false)
            .unwrap_err(),
        FfiError::ConfirmationRequired { count: 12 }
    );
    assert_eq!(
        core.smart_mailbox_count(SmartMailboxKind::AllInboxes)
            .unwrap(),
        12
    );
    let out = core
        .perform_action(MessageAction::Delete, all, None, true)
        .unwrap();
    assert_eq!(out.affected, 12);
    assert_eq!(
        core.smart_mailbox_count(SmartMailboxKind::AllInboxes)
            .unwrap(),
        0
    );
    // Trash is not part of Unread/Flagged.
    assert_eq!(
        core.smart_mailbox_count(SmartMailboxKind::Unread).unwrap(),
        1
    );
    assert_eq!(core.undo_last().unwrap().restored, 12);
    assert_eq!(
        core.smart_mailbox_count(SmartMailboxKind::AllInboxes)
            .unwrap(),
        12
    );

    // Removing an account takes its mail out of the smart mailboxes and
    // drops the mixed undo entries that touch it.
    rec.0.lock().unwrap().clear();
    let out = core
        .perform_action(MessageAction::Flag, vec![a_ids[2], b_ids[2]], None, false)
        .unwrap();
    core.remove_account(b).await.unwrap();
    assert!(wait_for(&rec, |e| *e == CoreEvent::SmartMailboxesChanged));
    assert_eq!(
        core.smart_mailbox_count(SmartMailboxKind::AllInboxes)
            .unwrap(),
        6
    );
    assert_eq!(
        core.undo(out.undo_token.unwrap()).unwrap_err(),
        FfiError::UndoUnavailable
    );
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// 0.5 folders on a POP3 account (ADR-0081): local create (flat, no
/// duplicates in any case), built-in folders protected, the confirmation
/// gate for a non-empty folder, and the events.
#[tokio::test]
async fn pop3_local_folders_create_and_delete() {
    let (core, dir) = open("pop3-folders");
    let rec = Arc::new(Recorder::default());
    core.set_observer(rec.clone());
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let refused = |r| FfiError::MailboxRefused { reason: r };
    let receipts = core
        .create_mailbox(acct, None, "Receipts".into())
        .await
        .unwrap();
    assert_eq!(
        (receipts.name.as_str(), receipts.role, receipts.total),
        ("Receipts", MailboxRole::Other, 0)
    );
    assert!(wait_for(&rec, |e| *e
        == CoreEvent::MailboxesChanged { account_id: acct }));
    assert!(wait_for(&rec, |e| *e == CoreEvent::SmartMailboxesChanged));
    assert_eq!(
        core.create_mailbox(acct, None, "receipts".into())
            .await
            .unwrap_err(),
        refused(MailboxRefusal::AlreadyExists)
    );
    assert_eq!(
        core.create_mailbox(acct, Some(receipts.id), "2026".into())
            .await
            .unwrap_err(),
        refused(MailboxRefusal::NestingUnsupported)
    );
    // Local folders have no hierarchy: neither separator is allowed.
    for name in ["a/b", "a.b"] {
        assert_eq!(
            core.create_mailbox(acct, None, name.into())
                .await
                .unwrap_err(),
            refused(MailboxRefusal::InvalidName {
                problem: MailboxNameProblem::ReservedCharacter
            })
        );
    }
    // Every built-in folder is protected.
    for m in core.list_mailboxes(acct).unwrap() {
        if m.id != receipts.id {
            assert_eq!(
                core.mailbox_delete_refusal(m.id).unwrap(),
                Some(MailboxRefusal::ProtectedFolder),
                "{}",
                m.name
            );
            assert_eq!(
                core.delete_mailbox(m.id, true).await.unwrap_err(),
                refused(MailboxRefusal::ProtectedFolder)
            );
        }
    }
    // Non-empty: the confirmation flag is required; nothing happens without.
    let mut store = Store::open(&dir).unwrap();
    let kept = insert(
        &mut store,
        receipts.id,
        None,
        1,
        Some(b"Subject: r\r\n\r\nx\r\n"),
    );
    drop(store);
    assert_eq!(
        core.delete_mailbox(receipts.id, false).await.unwrap_err(),
        FfiError::ConfirmationRequired { count: 1 }
    );
    assert_eq!(core.message_count(receipts.id).unwrap(), 1);
    // An undo entry for that folder is dropped with it.
    let out = core
        .perform_action(MessageAction::Flag, vec![kept], None, false)
        .unwrap();
    core.delete_mailbox(receipts.id, true).await.unwrap();
    assert!(matches!(
        core.message_count(receipts.id),
        Err(FfiError::NotFound { .. })
    ));
    assert_eq!(
        core.undo(out.undo_token.unwrap()).unwrap_err(),
        FfiError::UndoUnavailable
    );
    // The name is free again.
    core.create_mailbox(acct, None, "Receipts".into())
        .await
        .unwrap();
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// 0.5: the chosen body scroll bar reaches the rendered document (and only
/// through the closed enums); the CSP stays the fixed policy.
#[tokio::test]
async fn body_scroller_choice_reaches_the_document() {
    let (core, dir) = open("scroller");
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let inbox = core
        .list_mailboxes(acct)
        .unwrap()
        .into_iter()
        .find(|m| m.role == MailboxRole::Inbox)
        .unwrap()
        .id;
    let mut store = Store::open(&dir).unwrap();
    let id = insert(&mut store, inbox, None, 1, Some(HTML_MSG));
    drop(store);
    assert_eq!(core.body_scroller(), BodyScroller::default());
    let before = core.message_body(id, false).await.unwrap().document_html;
    assert!(before.contains("#6a8ec2") && before.contains(":end:decrement,"));
    let choice = BodyScroller {
        style: ScrollerStyle::Flat,
        weight: ScrollerWeight::Solid,
        scheme: ScrollerScheme::Dark,
        arrows: ScrollerArrows::Split,
    };
    core.set_body_scroller(choice);
    assert_eq!(core.body_scroller(), choice);
    let after = core.message_body(id, false).await.unwrap().document_html;
    assert!(after.contains("#c9c9cf") && after.contains(":start:decrement,"));
    assert!(!after.contains("#6a8ec2"));
    let policy = |d: &str| {
        let csp = d
            .split("content=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned();
        let at = csp.find("'sha256-").unwrap();
        let end = at + csp[at + 1..].find('\'').unwrap() + 2;
        format!("{}{}", &csp[..at], &csp[end..])
    };
    assert_eq!(policy(&before), policy(&after));
    assert!(!after.contains("steal()"));
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// Review L1 (0.5): a mixed-mailbox action re-checks every part with the
/// caller's own confirmation under one store lock — a folder that became
/// Trash after the user looked (delete now permanent) is never deleted
/// without a confirmation.
#[tokio::test]
async fn mixed_action_rechecks_a_role_change_after_assessment() {
    let (core, dir) = open("mixed-role");
    let a = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let b = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let hold = core
        .create_mailbox(a, None, "Hold".into())
        .await
        .unwrap()
        .id;
    let b_inbox = core
        .list_mailboxes(b)
        .unwrap()
        .into_iter()
        .find(|m| m.role == MailboxRole::Inbox)
        .unwrap()
        .id;
    let mut store = Store::open(&dir).unwrap();
    let x = insert(&mut store, hold, None, 1, Some(b"Subject: x\r\n\r\nx\r\n"));
    let y = insert(
        &mut store,
        b_inbox,
        None,
        2,
        Some(b"Subject: y\r\n\r\ny\r\n"),
    );
    drop(store);
    let seen = core
        .assess_action(MessageAction::Delete, vec![x, y], None)
        .unwrap();
    assert_eq!(seen.effect, ActionEffect::MoveToTrash);
    assert!(!seen.requires_confirmation);
    // Between the look and the click, "Hold" becomes the Trash.
    core.set_special_folder(a, MailboxRole::Trash, Some(hold))
        .unwrap();
    assert_eq!(
        core.perform_action(MessageAction::Delete, vec![x, y], None, false)
            .unwrap_err(),
        FfiError::ConfirmationRequired { count: 2 }
    );
    assert_eq!(core.message_count(hold).unwrap(), 1);
    assert_eq!(core.message_count(b_inbox).unwrap(), 1);
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// Review L4 (0.5): while a folder is being deleted, no action or undo can
/// plan work into or out of it.
#[tokio::test]
async fn a_folder_being_deleted_takes_no_new_work() {
    let (core, dir) = open("deleting");
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let inbox = core
        .list_mailboxes(acct)
        .unwrap()
        .into_iter()
        .find(|m| m.role == MailboxRole::Inbox)
        .unwrap()
        .id;
    let doomed = core
        .create_mailbox(acct, None, "Doomed".into())
        .await
        .unwrap()
        .id;
    let mut store = Store::open(&dir).unwrap();
    let m = insert(&mut store, inbox, None, 1, Some(b"Subject: m\r\n\r\nm\r\n"));
    let n = insert(&mut store, inbox, None, 2, Some(b"Subject: n\r\n\r\nn\r\n"));
    drop(store);
    let moved = core
        .perform_action(MessageAction::Move, vec![n], Some(doomed), false)
        .unwrap();
    core.inner().deleting.lock().unwrap().insert(doomed);
    assert_eq!(
        core.perform_action(MessageAction::Move, vec![m], Some(doomed), false)
            .unwrap_err(),
        FfiError::InvalidInput {
            field: "mailbox (being deleted)".into()
        }
    );
    assert_eq!(
        core.undo(moved.undo_token.unwrap()).unwrap_err(),
        FfiError::UndoUnavailable
    );
    assert_eq!(core.message_count(doomed).unwrap(), 1);
    // A second delete of the same folder meanwhile is refused.
    assert_eq!(
        core.delete_mailbox(doomed, true).await.unwrap_err(),
        FfiError::InvalidInput {
            field: "mailbox (being deleted)".into()
        }
    );
    core.inner().deleting.lock().unwrap().remove(&doomed);
    core.delete_mailbox(doomed, true).await.unwrap();
    assert!(core.inner().deleting.lock().unwrap().is_empty());
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}

/// Review L5 (0.5): a group undo whose member fails reports that member's
/// messages as not restorable instead of claiming everything came back.
#[tokio::test]
async fn group_undo_counts_a_failed_member_as_not_restorable() {
    let (core, dir) = open("group-undo");
    let acct = core
        .add_account(config(AccountKind::Pop3), None)
        .await
        .unwrap()
        .id;
    let inbox = core
        .list_mailboxes(acct)
        .unwrap()
        .into_iter()
        .find(|m| m.role == MailboxRole::Inbox)
        .unwrap()
        .id;
    let mut store = Store::open(&dir).unwrap();
    let m = insert(&mut store, inbox, None, 1, Some(b"Subject: m\r\n\r\nm\r\n"));
    drop(store);
    let none = posthutch_core::MessageFlags::default();
    // The second member names an account that does not exist: queueing its
    // inverse fails (foreign key).
    core.inner()
        .undo
        .lock()
        .unwrap()
        .push(crate::actions::UndoRecord::Group(vec![
            crate::actions::UndoRecord::LocalFlags {
                account_id: acct,
                mailbox_id: inbox,
                before: vec![(m, none)],
            },
            crate::actions::UndoRecord::ImapFlags {
                account_id: 999_999,
                mailbox_id: 999_999,
                mailbox: "Gone".into(),
                uidvalidity: 1,
                uids: vec![1, 2, 3],
                add: none,
                remove: none,
            },
        ]));
    let out = core.undo_last().unwrap();
    assert_eq!((out.restored, out.not_restorable), (1, 3));
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}
