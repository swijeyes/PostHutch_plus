//! Per-account SMTP sender: one task per account with queued mail, with its
//! own store connection. It sleeps until the earliest due outbox row (the
//! send-undo hold, or a retry backoff), submits every due row through
//! `posthutch_smtp::outbox::process_outbox` (persist-first, one Sent copy
//! per message, at-least-once delivery: ADR-0026), removes the drafts of
//! completed sends, and publishes changes. It never connects while nothing
//! is due, so a message cancelled inside its hold is never seen by SMTP.

use std::sync::{Arc, Weak};
use std::time::Duration;

use posthutch_auth::Credential;
use posthutch_smtp::{OutboxPolicy, SentCopyPolicy};
use posthutch_store::{AccountKind as StoreKind, OutboxState as RowState, Store};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::actions::UndoRecord;
use crate::api::{lock, now, password_id, Inner};
use crate::error::{smtp_kind, FailureKind, FfiError, FfiResult};
use crate::settings;
use crate::types::CoreEvent;

/// Shortest wait after a run that hit a transient failure (no hot loop
/// while the network is down).
const MIN_RETRY_SECS: i64 = 30;
/// Wait after an account-level failure (TLS, authentication): the user has
/// to act (pin, password); `retry_outbox` or a new send wakes us sooner.
const ACCOUNT_FAILURE_WAIT: Duration = Duration::from_secs(15 * 60);

/// A running sender.
#[derive(Debug)]
pub(crate) struct Sender {
    wake: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Sender {
    pub(crate) fn stop(&self) {
        // Abort lands only on an await point; store work between awaits is
        // synchronous, so no transaction is cut in half. An interrupted
        // SMTP attempt leaves its row `sending` and is retried (ADR-0026).
        self.task.abort();
    }
}

/// Starts the account's sender if needed, or wakes it.
pub(crate) fn wake(inner: &Arc<Inner>, account_id: i64) {
    let mut senders = lock(&inner.senders);
    if let Some(s) = senders.get(&account_id) {
        if !s.task.is_finished() {
            s.wake.notify_one();
            return;
        }
    }
    let wake = Arc::new(Notify::new());
    let task = inner
        .handle
        .spawn(run(Arc::downgrade(inner), account_id, Arc::clone(&wake)));
    senders.insert(account_id, Sender { wake, task });
}

/// What a pass found.
enum Pass {
    Done,
    Transient,
    AccountFailure,
}

async fn run(inner: Weak<Inner>, account_id: i64, wake: Arc<Notify>) {
    let Some(Ok(mut store)) = inner.upgrade().map(|i| Store::open(&i.data_dir)) else {
        return;
    };
    loop {
        let Some(i) = inner.upgrade() else { return };
        let pass = match send_due(&i, &mut store, account_id).await {
            Ok(p) => p,
            Err(FfiError::NotFound { .. }) => return, // account removed
            Err(_) => Pass::Transient,
        };
        let mut changed =
            crate::compose::finish_sent_drafts(&mut store, account_id).unwrap_or_default();
        // A send whose first attempt started can no longer be undone: drop
        // its undo record so Cmd-Z moves on to the previous action.
        lock(&i.undo).retain(|r| match r {
            UndoRecord::Send {
                account_id: a,
                outbox_id,
            } if *a == account_id => store
                .outbox_get(*outbox_id)
                .ok()
                .flatten()
                .is_some_and(|row| row.state == RowState::Queued && row.attempts == 0),
            _ => true,
        });
        if let Ok(boxes) = store.mailboxes(account_id) {
            changed.extend(boxes.iter().map(|m| m.id));
        }
        i.emit_messages_changed(&changed);
        i.emit(CoreEvent::MailboxesChanged { account_id });
        i.emit(CoreEvent::OutboxChanged { account_id });
        drop(i);

        let next = store.outbox_next_due_at(account_id).ok().flatten();
        let wait = match (pass, next) {
            (_, None) => None,
            (Pass::AccountFailure, Some(_)) => Some(ACCOUNT_FAILURE_WAIT),
            (Pass::Transient, Some(at)) => Some(secs_until(at.max(now() + MIN_RETRY_SECS))),
            (Pass::Done, Some(at)) => Some(secs_until(at)),
        };
        match wait {
            None => wake.notified().await,
            Some(d) => {
                tokio::select! {
                    () = wake.notified() => {}
                    () = tokio::time::sleep(d) => {}
                }
            }
        }
    }
}

fn secs_until(at: i64) -> Duration {
    Duration::from_secs(u64::try_from(at.saturating_sub(now())).unwrap_or(0))
}

/// One pass over the due rows of the account.
async fn send_due(inner: &Arc<Inner>, store: &mut Store, account_id: i64) -> FfiResult<Pass> {
    let row = store
        .account(account_id)?
        .ok_or_else(|| FfiError::not_found("account"))?;
    let t = now();
    if store.outbox_due(account_id, t)?.is_empty() {
        return Ok(Pass::Done);
    }
    let config = settings::from_row(&row)?;
    let smtp = config
        .smtp
        .clone()
        .ok_or_else(|| FfiError::invalid("smtp"))?;
    let Some(secret) = inner.secrets.get(&password_id(account_id)?)? else {
        lock(&inner.send_failures).insert(account_id, FailureKind::MissingPassword);
        return Ok(Pass::AccountFailure);
    };
    let cred = Credential::password(smtp.username.clone(), secret);
    let copy = match row.kind {
        StoreKind::Imap => SentCopyPolicy::ImapAppend {
            mailbox: crate::compose::role_mailbox(store, account_id, "\\Sent", "Sent")?,
        },
        StoreKind::Pop3 => SentCopyPolicy::LocalFolder,
    };
    let cfg = settings::smtp_config(&smtp);
    match posthutch_smtp::outbox::process_outbox(
        &cfg,
        &cred,
        store,
        account_id,
        &copy,
        t,
        OutboxPolicy::default(),
    )
    .await
    {
        Ok(report) => {
            if report.sent > 0 {
                lock(&inner.send_failures).remove(&account_id);
                if row.kind == StoreKind::Imap {
                    // Sent copies are queued APPENDs: let the sync worker
                    // replay them now if it is running.
                    crate::worker::poke(inner, account_id);
                }
            }
            if report.retry_later > 0 {
                lock(&inner.send_failures)
                    .entry(account_id)
                    .or_insert(FailureKind::Network);
                Ok(Pass::Transient)
            } else {
                Ok(Pass::Done)
            }
        }
        Err(e) => {
            lock(&inner.send_failures).insert(account_id, smtp_kind(&e));
            Ok(Pass::AccountFailure)
        }
    }
}
