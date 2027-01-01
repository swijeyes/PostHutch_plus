//! 0.5 folder create/delete through `PosthutchCore` against the in-process fake
//! IMAP server (ADR-0081). Runs in `just ci`; synthetic data only.
//!
//! Verified: CREATE (+ SUBSCRIBE) at the top and nested, as modified UTF-7;
//! hostile names refused before anything reaches the server; protected,
//! parent, and queued-change refusals; a non-empty folder needs the
//! confirmation flag (count read from the server); DELETE deselects first
//! (never CLOSE) and unsubscribes; offline create/delete fail typed and
//! change nothing.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines
)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use posthutch_ffi::{
    AccountConfig, AccountKind, ConnectionSecurity, FailureKind, FfiError, MailboxInfo,
    MailboxNameProblem, MailboxRefusal, MailboxRole, MessageAction, Pop3Retention, PosthutchCore,
    SecretBackend, ServerSettings, SortOrder, SyncPhase,
};
use posthutch_imap::testserver::{sample_message, FakeImap};

const PASSWORD: &str = "correct horse";

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("posthutch-ffi-mbx-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn settings(port: u16, pin: Option<String>) -> ServerSettings {
    ServerSettings {
        host: "localhost".into(),
        port,
        security: ConnectionSecurity::ImplicitTls,
        username: "alice@example.com".into(),
        pinned_cert_sha256: pin,
    }
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn synced(core: &PosthutchCore, acct: i64) {
    let before = core.sync_status(acct).attempt;
    core.sync_now(acct).unwrap();
    wait_until("sync", || {
        let s = core.sync_status(acct);
        s.attempt > before && s.phase == SyncPhase::Idle
    });
}

fn named(core: &PosthutchCore, acct: i64, name: &str) -> Option<MailboxInfo> {
    core.list_mailboxes(acct)
        .unwrap()
        .into_iter()
        .find(|m| m.name == name)
}

fn refused(r: MailboxRefusal) -> FfiError {
    FfiError::MailboxRefused { reason: r }
}

#[tokio::test(flavor = "multi_thread")]
async fn imap_create_and_delete_folders() {
    let fake = FakeImap::new();
    let addr = fake.start().await;
    let dir = temp_dir("imap");
    let core =
        PosthutchCore::new(dir.to_string_lossy().into_owned(), SecretBackend::InMemory).unwrap();
    let acct = core
        .add_account(
            AccountConfig {
                kind: AccountKind::Imap,
                email: "alice@example.com".into(),
                display_name: None,
                account_name: None,
                incoming: settings(addr.port(), Some(fake.cert.fingerprint.to_hex())),
                smtp: None,
                pop3_retention: Pop3Retention::Never,
                sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                imap_push: false,
            },
            Some(PASSWORD.into()),
        )
        .await
        .unwrap()
        .id;
    synced(&core, acct);
    let inbox = named(&core, acct, "INBOX").unwrap();
    let archive = named(&core, acct, "Archive").unwrap();

    // Top level, then nested (modified UTF-7 on the wire, decoded locally).
    let projects = core
        .create_mailbox(acct, None, "  Projects ".into())
        .await
        .unwrap();
    assert_eq!(
        (projects.name.as_str(), projects.role),
        ("Projects", MailboxRole::Other)
    );
    let cafe = core
        .create_mailbox(acct, Some(projects.id), "Café".into())
        .await
        .unwrap();
    assert_eq!(cafe.name, "Projects/Café");
    assert_eq!(cafe.path, ["Projects", "Café"]);
    fake.with(|s| {
        assert!(
            s.mailboxes.contains_key("Projects") && s.mailboxes.contains_key("Projects/Caf&AOk-")
        );
        assert!(s.subscribed.contains("Projects") && s.subscribed.contains("Projects/Caf&AOk-"));
    });
    // A later sync keeps the same rows.
    synced(&core, acct);
    assert_eq!(named(&core, acct, "Projects/Café").unwrap().id, cafe.id);

    // Hostile and reserved names never reach the server.
    let log_before = fake.with(|s| s.log.len());
    for (name, problem) in [
        ("a/b", MailboxNameProblem::ReservedCharacter),
        ("x\r\nA1 DELETE INBOX", MailboxNameProblem::ControlCharacter),
        (
            "Invoice\u{202e}fdp.exe",
            MailboxNameProblem::ControlCharacter,
        ),
        ("inbox", MailboxNameProblem::ReservedName),
        ("*", MailboxNameProblem::ReservedCharacter),
        ("", MailboxNameProblem::Empty),
    ] {
        assert_eq!(
            core.create_mailbox(acct, None, name.into())
                .await
                .unwrap_err(),
            refused(MailboxRefusal::InvalidName { problem }),
            "{name:?}"
        );
    }
    assert_eq!(
        core.create_mailbox(acct, None, "x".repeat(10_000))
            .await
            .unwrap_err(),
        refused(MailboxRefusal::InvalidName {
            problem: MailboxNameProblem::TooLong
        })
    );
    assert_eq!(
        core.create_mailbox(acct, None, "Projects".into())
            .await
            .unwrap_err(),
        refused(MailboxRefusal::AlreadyExists)
    );
    assert_eq!(fake.with(|s| s.log.len()), log_before, "nothing was sent");
    assert!(matches!(
        core.create_mailbox(acct, Some(999_999), "x".into()).await,
        Err(FfiError::InvalidInput { .. })
    ));
    assert!(matches!(
        core.create_mailbox(999_999, None, "x".into()).await,
        Err(FfiError::NotFound { .. })
    ));

    // Delete refusals: Inbox, special folders, a folder with subfolders.
    for id in [inbox.id, archive.id] {
        assert_eq!(
            core.mailbox_delete_refusal(id).unwrap(),
            Some(MailboxRefusal::ProtectedFolder)
        );
        assert_eq!(
            core.delete_mailbox(id, true).await.unwrap_err(),
            refused(MailboxRefusal::ProtectedFolder)
        );
    }
    assert_eq!(
        core.delete_mailbox(projects.id, true).await.unwrap_err(),
        refused(MailboxRefusal::HasSubfolders)
    );
    assert_eq!(core.mailbox_delete_refusal(cafe.id).unwrap(), None);

    // A folder with mail on the server needs the confirmation flag; the
    // count comes from the server even though nothing is cached locally.
    fake.with(|s| {
        s.mailboxes
            .get_mut("Projects/Caf&AOk-")
            .unwrap()
            .add(&sample_message(70, "In the café"), &[]);
    });
    assert_eq!(
        core.delete_mailbox(cafe.id, false).await.unwrap_err(),
        FfiError::ConfirmationRequired { count: 1 }
    );
    assert!(fake.with(|s| s.mailboxes.contains_key("Projects/Caf&AOk-")));
    core.delete_mailbox(cafe.id, true).await.unwrap();
    fake.with(|s| {
        assert!(!s.mailboxes.contains_key("Projects/Caf&AOk-"));
        assert!(!s.subscribed.contains("Projects/Caf&AOk-"));
        // The examined folder was deselected first; never CLOSE (expunge).
        assert!(s.log.iter().any(|l| l.ends_with("UNSELECT")), "{:?}", s.log);
        assert!(s.log.iter().all(|l| !l.contains("CLOSE")), "{:?}", s.log);
    });
    assert!(named(&core, acct, "Projects/Café").is_none());

    // Queued changes naming a folder block its deletion until they ran.
    let rows = core
        .message_window(inbox.id, SortOrder::DateDescending, 0, 10)
        .unwrap();
    core.perform_action(
        MessageAction::Move,
        vec![rows[0].id],
        Some(projects.id),
        false,
    )
    .unwrap();
    assert_eq!(
        core.delete_mailbox(projects.id, true).await.unwrap_err(),
        refused(MailboxRefusal::PendingChanges)
    );
    core.undo_last().unwrap();
    // An empty folder goes without confirmation.
    core.delete_mailbox(projects.id, false).await.unwrap();
    assert!(fake.with(|s| !s.mailboxes.contains_key("Projects")));
    assert!(core
        .list_mailboxes(acct)
        .unwrap()
        .iter()
        .all(|m| m.id != projects.id));
    assert!(matches!(
        core.delete_mailbox(projects.id, true).await,
        Err(FfiError::NotFound { .. })
    ));

    // Review L3: re-pointing Archive elsewhere does not make the server's
    // own \Archive folder deletable.
    let alt = core.create_mailbox(acct, None, "Alt".into()).await.unwrap();
    core.set_special_folder(acct, MailboxRole::Archive, Some(alt.id))
        .unwrap();
    assert_eq!(
        named(&core, acct, "Archive").unwrap().role,
        MailboxRole::Other,
        "effective role moved"
    );
    assert_eq!(
        core.mailbox_delete_refusal(archive.id).unwrap(),
        Some(MailboxRefusal::ProtectedFolder)
    );
    assert_eq!(
        core.delete_mailbox(archive.id, true).await.unwrap_err(),
        refused(MailboxRefusal::ProtectedFolder)
    );
    core.set_special_folder(acct, MailboxRole::Archive, None)
        .unwrap();

    // Review L2: a folder the server will not open read-only may hold mail
    // we never synced: it needs the confirmation (fail closed), and only
    // then goes.
    fake.with(|s| {
        let mut m = posthutch_imap::testserver::Mailbox::new(7000);
        m.add(&sample_message(80, "unsynced"), &[]);
        m.add(&sample_message(81, "unsynced"), &[]);
        s.mailboxes.insert("Locked".into(), m);
        s.refuse_select.insert("Locked".into());
    });
    synced(&core, acct);
    let locked = named(&core, acct, "Locked").unwrap();
    assert_eq!(locked.total, 0, "nothing cached locally");
    assert_eq!(
        core.delete_mailbox(locked.id, false).await.unwrap_err(),
        FfiError::ConfirmationRequired { count: 1 }
    );
    assert!(fake.with(|s| s.mailboxes.contains_key("Locked")));
    core.delete_mailbox(locked.id, true).await.unwrap();
    assert!(fake.with(|s| !s.mailboxes.contains_key("Locked")));
    core.delete_mailbox(alt.id, false).await.unwrap();

    // Offline: typed failure, nothing changes locally.
    let off = core
        .add_account(
            AccountConfig {
                kind: AccountKind::Imap,
                email: "off@example.com".into(),
                display_name: None,
                account_name: None,
                incoming: settings(1, None),
                smtp: None,
                pop3_retention: Pop3Retention::Never,
                sync_interval_secs: posthutch_ffi::DEFAULT_SYNC_INTERVAL_SECS,
                imap_push: false,
            },
            Some(PASSWORD.into()),
        )
        .await
        .unwrap()
        .id;
    assert!(matches!(
        core.create_mailbox(off, None, "Later".into()).await,
        Err(FfiError::Failed {
            kind: FailureKind::Network
        })
    ));
    assert_eq!(core.list_mailboxes(off).unwrap(), Vec::new());

    core.stop_sync(acct);
    drop(core);
    let _ = std::fs::remove_dir_all(dir);
}
