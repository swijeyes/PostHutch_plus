//! Per-account background sync. One task per started account, with its own
//! store connection: connect, replay the offline queue (IMAP), sync, then
//! wait for `sync_now`, the next held action's deadline, or the poll
//! interval. Network errors are retried with backoff by the protocol
//! crates; the status (without any error text) is published as an event.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use posthutch_store::Store;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::api::{lock, now, Inner};
use crate::error::{imap_kind, pop3_kind, FailureKind, FfiError, FfiResult};
use crate::settings;
use crate::types::{AccountKind, CoreEvent, SyncPhase, SyncStatus};
use crate::validate;

/// Maximum duration for a single IDLE command (safely under RFC 2177's 29-min limit).
const IDLE_REFRESH: Duration = Duration::from_secs(20 * 60);
/// Backoff after an unexpected IDLE connection drop before reconnecting.
const IDLE_ERROR_BACKOFF: Duration = Duration::from_secs(10);

/// Looks up an account's sync preferences: `(kind, poll_interval, imap_push)`.
/// `poll_interval` is `None` when set to manual-only (`0`), and falls back to
/// [`settings::DEFAULT_SYNC_INTERVAL_SECS`] on transient read errors.
fn account_sync_prefs(store: &Store, account_id: i64) -> (AccountKind, Option<Duration>, bool) {
    let default_poll = Some(Duration::from_secs(u64::from(
        settings::DEFAULT_SYNC_INTERVAL_SECS,
    )));
    let Ok(Some(row)) = store.account(account_id) else {
        return (AccountKind::Pop3, default_poll, false);
    };
    let Ok(config) = settings::from_row(&row) else {
        return (AccountKind::Pop3, default_poll, false);
    };
    let poll = if config.sync_interval_secs == 0 {
        None
    } else {
        Some(Duration::from_secs(u64::from(config.sync_interval_secs)))
    };
    (config.kind, poll, config.imap_push)
}

/// Computes the shortest wait until either the next poll deadline or the
/// next held action's deadline. Returns `None` when neither is scheduled.
fn remaining_wait(
    cycle_start: tokio::time::Instant,
    poll: Option<Duration>,
    store: &Store,
    account_id: i64,
) -> Option<Duration> {
    if store
        .due_pending_actions(account_id, now())
        .is_ok_and(|a| !a.is_empty())
    {
        return Some(Duration::ZERO);
    }
    let held_wait = store
        .next_held_action_at(account_id, now())
        .ok()
        .flatten()
        .map(|at| Duration::from_secs(u64::try_from(at.saturating_sub(now())).unwrap_or(0) + 1));
    let poll_wait = poll.map(|interval| {
        cycle_start
            .checked_add(interval)
            .map_or(Duration::ZERO, |d| {
                d.saturating_duration_since(tokio::time::Instant::now())
            })
    });
    match (poll_wait, held_wait) {
        (Some(p), Some(h)) => Some(p.min(h)),
        (Some(p), None) => Some(p),
        (None, Some(h)) => Some(h),
        (None, None) => None,
    }
}

enum IdleWaitOutcome {
    /// Run a full `sync_once` cycle now.
    SyncNow,
    /// Re-evaluate wait preferences (settings changed or reschedule fired).
    Reschedule,
    /// Server does not support IDLE; fall back to timer-based polling.
    FallbackSleep,
}

/// A running worker.
#[derive(Debug)]
pub(crate) struct Worker {
    sync: Arc<Notify>,
    reschedule: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Worker {
    pub(crate) fn stop(&self) {
        // Abort only lands on an await point; SQLite work between awaits is
        // synchronous, so no transaction is cut in half.
        self.task.abort();
    }
}

/// Starts the account's worker if needed and asks it to sync now.
pub(crate) fn sync_now(inner: &Arc<Inner>, account_id: i64) -> FfiResult<()> {
    let account_id = validate::id("account_id", account_id)?;
    inner.account_config(account_id)?;
    let mut workers = lock(&inner.workers);
    if let Some(w) = workers.get(&account_id) {
        if !w.task.is_finished() {
            w.sync.notify_one();
            return Ok(());
        }
    }
    let sync = Arc::new(Notify::new());
    let reschedule = Arc::new(Notify::new());
    let task = inner.handle.spawn(run(
        Arc::downgrade(inner),
        account_id,
        Arc::clone(&sync),
        Arc::clone(&reschedule),
    ));
    workers.insert(
        account_id,
        Worker {
            sync,
            reschedule,
            task,
        },
    );
    Ok(())
}

/// Tells a running worker to recompute its wake-up time (a held action was
/// queued or withdrawn).
pub(crate) fn reschedule(inner: &Inner, account_id: i64) {
    if let Some(w) = lock(&inner.workers).get(&account_id) {
        w.reschedule.notify_one();
    }
}

/// Asks a running worker to sync (and so replay the queue) now; does not
/// start one.
pub(crate) fn poke(inner: &Inner, account_id: i64) {
    if let Some(w) = lock(&inner.workers).get(&account_id) {
        w.sync.notify_one();
    }
}

async fn run(inner: Weak<Inner>, account_id: i64, sync: Arc<Notify>, reschedule: Arc<Notify>) {
    let Some(Ok(mut store)) = inner.upgrade().map(|i| Store::open(&i.data_dir)) else {
        return;
    };
    let mut last_success = None;
    loop {
        let Some(i) = inner.upgrade() else { return };
        let outcome = sync_once(&i, &mut store, account_id).await;
        let failure = match outcome {
            Ok(()) => {
                last_success = Some(now());
                crate::organize::process_arrivals(&i, account_id);
                None
            }
            Err(FfiError::NotFound { .. }) => return, // account removed
            Err(FfiError::Failed { kind }) => Some(kind),
            Err(_) => Some(FailureKind::Other),
        };
        let sync_ok = failure.is_none();
        let phase = if sync_ok {
            SyncPhase::Idle
        } else {
            SyncPhase::Failed
        };
        publish(&i, account_id, phase, last_success, failure);
        if let Ok(boxes) = store.mailboxes(account_id) {
            let ids: Vec<i64> = boxes.iter().map(|m| m.id).collect();
            i.emit(CoreEvent::MailboxesChanged { account_id });
            i.emit_messages_changed(&ids);
        }
        drop(i);

        // Wait for: sync_now, the next held action, the poll interval, or IMAP IDLE push.
        let cycle_start = tokio::time::Instant::now();
        loop {
            let (kind, poll, imap_push) = account_sync_prefs(&store, account_id);
            let wait = remaining_wait(cycle_start, poll, &store, account_id);
            if wait == Some(Duration::ZERO) {
                break;
            }
            if sync_ok && kind == AccountKind::Imap && imap_push {
                match idle_wait(
                    &inner,
                    &mut store,
                    account_id,
                    &sync,
                    &reschedule,
                    cycle_start,
                    poll,
                    &mut last_success,
                )
                .await
                {
                    IdleWaitOutcome::SyncNow => break,
                    IdleWaitOutcome::Reschedule => continue,
                    IdleWaitOutcome::FallbackSleep => {}
                }
            }
            if let Some(wait) = remaining_wait(cycle_start, poll, &store, account_id) {
                tokio::select! {
                    () = sync.notified() => break,
                    () = reschedule.notified() => {}
                    () = tokio::time::sleep(wait) => break,
                }
            } else {
                tokio::select! {
                    () = sync.notified() => break,
                    () = reschedule.notified() => {}
                }
            }
        }
    }
}

async fn backoff_wait(
    sync: &Notify,
    reschedule: &Notify,
    rem: Option<Duration>,
) -> IdleWaitOutcome {
    let delay = rem.map_or(IDLE_ERROR_BACKOFF, |w| w.min(IDLE_ERROR_BACKOFF));
    if delay.is_zero() {
        return IdleWaitOutcome::SyncNow;
    }
    tokio::select! {
        () = sync.notified() => IdleWaitOutcome::SyncNow,
        () = reschedule.notified() => IdleWaitOutcome::Reschedule,
        () = tokio::time::sleep(delay) => IdleWaitOutcome::SyncNow,
    }
}

#[allow(clippy::too_many_arguments)]
async fn idle_wait(
    inner: &Weak<Inner>,
    store: &mut Store,
    account_id: i64,
    sync: &Notify,
    reschedule: &Notify,
    cycle_start: tokio::time::Instant,
    poll: Option<Duration>,
    last_success: &mut Option<i64>,
) -> IdleWaitOutcome {
    let (cfg, cred) = {
        let Some(i) = inner.upgrade() else {
            return IdleWaitOutcome::SyncNow;
        };
        let Ok(Some(row)) = store.account(account_id) else {
            return IdleWaitOutcome::SyncNow;
        };
        let Ok(config) = settings::from_row(&row) else {
            return IdleWaitOutcome::SyncNow;
        };
        let Ok(cred) = i.credential(&config, account_id) else {
            return IdleWaitOutcome::SyncNow;
        };
        (settings::imap_config(&config.incoming), cred)
    };

    let Ok(mut session) = posthutch_imap::sync::connect(&cfg, &cred).await else {
        let rem = remaining_wait(cycle_start, poll, store, account_id);
        return backoff_wait(sync, reschedule, rem).await;
    };

    if !session.capabilities().has("IDLE") {
        let _ = session.logout().await;
        return IdleWaitOutcome::FallbackSleep;
    }

    let inbox_id = store.mailboxes(account_id).ok().and_then(|boxes| {
        boxes
            .into_iter()
            .find(|m| m.name.eq_ignore_ascii_case("INBOX"))
            .map(|m| m.id)
    });

    if session.select("INBOX", None).await.is_err() {
        let rem = remaining_wait(cycle_start, poll, store, account_id);
        return backoff_wait(sync, reschedule, rem).await;
    }

    loop {
        let rem = remaining_wait(cycle_start, poll, store, account_id);
        if rem == Some(Duration::ZERO) {
            let _ = session.logout().await;
            return IdleWaitOutcome::SyncNow;
        }
        let this_idle = rem.map_or(IDLE_REFRESH, |w| w.min(IDLE_REFRESH));
        let woke_sync = AtomicBool::new(false);
        let outcome = session
            .idle(this_idle, async {
                tokio::select! {
                    () = sync.notified() => {
                        woke_sync.store(true, Ordering::Relaxed);
                    }
                    () = reschedule.notified() => {}
                }
            })
            .await;

        match outcome {
            Ok(o) if !o.events.is_empty() => {
                if let Some(id) = inbox_id {
                    match posthutch_imap::sync::sync_mailbox(&mut session, store, id).await {
                        Ok(_report) => {
                            if let Some(i) = inner.upgrade() {
                                crate::organize::process_arrivals(&i, account_id);
                                *last_success = Some(now());
                                publish(&i, account_id, SyncPhase::Idle, *last_success, None);
                                i.emit(CoreEvent::MailboxesChanged { account_id });
                                i.emit_messages_changed(&[id]);
                            } else {
                                let _ = session.logout().await;
                                return IdleWaitOutcome::SyncNow;
                            }
                        }
                        Err(_) => {
                            return IdleWaitOutcome::SyncNow;
                        }
                    }
                } else {
                    let _ = session.logout().await;
                    return IdleWaitOutcome::SyncNow;
                }
            }
            Ok(o) if o.stopped => {
                let _ = session.logout().await;
                return if woke_sync.load(Ordering::Relaxed) {
                    IdleWaitOutcome::SyncNow
                } else {
                    IdleWaitOutcome::Reschedule
                };
            }
            Ok(_) => {
                let rem = remaining_wait(cycle_start, poll, store, account_id);
                if rem == Some(Duration::ZERO) {
                    let _ = session.logout().await;
                    return IdleWaitOutcome::SyncNow;
                }
            }
            Err(_) => {
                let rem = remaining_wait(cycle_start, poll, store, account_id);
                return backoff_wait(sync, reschedule, rem).await;
            }
        }
    }
}

fn publish(
    inner: &Inner,
    account_id: i64,
    phase: SyncPhase,
    last_success: Option<i64>,
    failure: Option<FailureKind>,
) {
    let mut status = inner.status_of(account_id);
    status.phase = phase;
    status.last_success = last_success.or(status.last_success);
    status.failure = failure;
    inner.set_status(status);
}

async fn sync_once(inner: &Arc<Inner>, store: &mut Store, account_id: i64) -> FfiResult<()> {
    let row = store
        .account(account_id)?
        .ok_or_else(|| FfiError::not_found("account"))?;
    let config = settings::from_row(&row)?;
    let previous = inner.status_of(account_id);
    inner.set_status(SyncStatus {
        phase: SyncPhase::Syncing,
        failure: None,
        attempt: previous.attempt.saturating_add(1),
        ..previous
    });
    let cred = inner.credential(&config, account_id)?;
    match config.kind {
        AccountKind::Imap => {
            let cfg = settings::imap_config(&config.incoming);
            posthutch_imap::sync::sync_account_with_retry(
                &cfg,
                &cred,
                store,
                account_id,
                posthutch_imap::sync::RetryPolicy::default(),
            )
            .await
            .map(|_| ())
            .map_err(|e| FfiError::failed(imap_kind(&e)))
        }
        AccountKind::Pop3 => {
            let cfg = settings::pop3_config(&config.incoming);
            posthutch_pop3::sync::sync_account_with_retry(
                &cfg,
                &cred,
                store,
                account_id,
                settings::retention(config.pop3_retention),
                now(),
                posthutch_pop3::RetryPolicy::default(),
            )
            .await
            .map(|_| ())
            .map_err(|e| FfiError::failed(pop3_kind(&e)))
        }
    }
}
