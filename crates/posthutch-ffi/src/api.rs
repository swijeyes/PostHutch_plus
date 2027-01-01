//! [`PosthutchCore`]: the one object Swift holds. It owns the tokio runtime, the
//! UI's store connection, the secret store, per-account sync workers, the
//! undo stack, and the event dispatcher.
//!
//! Threading and panics:
//! - Synchronous exports touch only the local store (no network) and run on
//!   the caller's thread; they are fast (see the 100k-row benchmark) but the
//!   UI should still call them off the main thread where it can.
//! - Anything that may touch the network or the keychain is `async`: the work
//!   is spawned on our runtime and Swift awaits the result.
//! - Every export runs inside [`guard`] / [`PosthutchCore::spawn`]: a panic
//!   becomes `FfiError::Internal` and never unwinds into Swift (UniFFI also
//!   catches at its own boundary; release builds use `panic = "abort"`, so
//!   a panic there terminates instead of unwinding — ADR-0028).
//! - Observer callbacks are delivered in order from one dedicated thread,
//!   never while a lock is held and never on the caller's stack.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, MutexGuard};

use posthutch_auth::SecretString;
use posthutch_auth::{Credential, MemoryStore, SecretId, SecretKind, SecretStore};
use posthutch_core::destructive::UndoStack;
use posthutch_core::keymap::Keymap;
use posthutch_store::{NewAccount, Store};
use tokio::runtime::{Handle, Runtime};
use zeroize::Zeroizing;

use crate::actions::UndoRecord;
use crate::error::{FailureKind, FfiError, FfiResult};
use crate::settings;
use crate::types::{
    AccountConfig, AccountInfo, AccountKind, ActionAssessment, ActionOutcome, AttachmentData,
    AttachmentRef, CommandTarget, ComposeAddress, ComposeDraft, CoreEvent, CorePolicy,
    DraftSummary, InlinePart, KeymapCommand, KeymapEntry, ListFilter, MailboxInfo, MailboxRole,
    MessageAction, MessageBody, MessageSummary, OutboxEntry, SelectionCriteria, SendReceipt,
    SortOrder, SyncPhase, SyncStatus, UndoOutcome,
};
use crate::validate;
use crate::worker::Worker;

/// Where account secrets live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SecretBackend {
    /// The OS keychain (production).
    Keychain,
    /// Process memory only, zeroized on drop (UI tests, previews). Nothing
    /// persists.
    InMemory,
}

/// Receives [`CoreEvent`]s. Implemented in Swift; called from a background
/// thread.
#[uniffi::export(foreign)]
pub trait CoreObserver: Send + Sync {
    fn on_event(&self, event: CoreEvent);
}

type ObserverSlot = Arc<Mutex<Option<Arc<dyn CoreObserver>>>>;

/// Shared state. Spawned tasks hold `Arc`/`Weak` references to this, never
/// to the runtime (dropping a runtime inside its own task would panic).
pub(crate) struct Inner {
    pub(crate) data_dir: PathBuf,
    pub(crate) store: Mutex<Store>,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) handle: Handle,
    events: Mutex<mpsc::Sender<CoreEvent>>,
    observer: ObserverSlot,
    pub(crate) workers: Mutex<HashMap<i64, Worker>>,
    pub(crate) status: Mutex<HashMap<i64, SyncStatus>>,
    pub(crate) undo: Mutex<UndoStack<UndoRecord>>,
    pub(crate) fetch: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<crate::body::FetchCtx>>>>,
    pub(crate) parsed: Mutex<Option<(i64, Arc<posthutch_mime::ParsedMessage>)>>,
    /// Per-account SMTP senders.
    pub(crate) senders: Mutex<HashMap<i64, crate::sender::Sender>>,
    /// Last send failure per account (typed, no server text).
    pub(crate) send_failures: Mutex<HashMap<i64, FailureKind>>,
    /// The active Pine keymap.
    pub(crate) keymap: Mutex<Keymap>,
    /// Threaded order per mailbox, dropped whenever the mailbox changes.
    pub(crate) threads: Mutex<HashMap<i64, Arc<Vec<posthutch_core::threading::ThreadRow>>>>,
    /// The message-body scroll bar for documents built from now on (0.5).
    pub(crate) body_scroller: Mutex<crate::webview::BodyScroller>,
    /// Mailboxes whose deletion is in progress (0.5): no action or undo may
    /// plan work into or out of them. Changed only under the store lock.
    pub(crate) deleting: Mutex<std::collections::HashSet<i64>>,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner")
            .field("data_dir", &self.data_dir)
            .finish_non_exhaustive()
    }
}

/// Locks a mutex, recovering from poisoning (a caught panic must not brick
/// the core; SQLite rolls back any open transaction on drop).
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Runs `f`, turning a panic into `FfiError::Internal`.
pub(crate) fn guard<T>(f: impl FnOnce() -> FfiResult<T>) -> FfiResult<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(Err(FfiError::Internal))
}

/// Current Unix time in seconds.
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The keychain id of an account's password. Non-secret; the account row id
/// is the key, and the item is deleted before every add and on removal so a
/// reused row id can never inherit an old secret.
pub(crate) fn password_id(account_id: i64) -> FfiResult<SecretId> {
    Ok(SecretId::new(
        format!("account-{account_id}"),
        SecretKind::Password,
    )?)
}

impl Inner {
    pub(crate) fn emit(&self, event: CoreEvent) {
        // Mailbox and account changes can change which mailboxes the smart
        // mailboxes draw from (roles, new or removed folders and accounts).
        let smart = matches!(
            event,
            CoreEvent::AccountsChanged | CoreEvent::MailboxesChanged { .. }
        );
        let events = lock(&self.events);
        let _ = events.send(event);
        if smart {
            let _ = events.send(CoreEvent::SmartMailboxesChanged);
        }
    }

    pub(crate) fn emit_messages_changed(&self, mailbox_ids: &[i64]) {
        let mut ids = mailbox_ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        {
            let mut threads = lock(&self.threads);
            for id in &ids {
                threads.remove(id);
            }
        }
        let any = !ids.is_empty();
        for mailbox_id in ids {
            self.emit(CoreEvent::MessagesChanged { mailbox_id });
        }
        if any {
            self.emit(CoreEvent::SmartMailboxesChanged);
        }
    }

    /// Loads and re-validates an account's config.
    pub(crate) fn account_config(&self, account_id: i64) -> FfiResult<AccountConfig> {
        let row = lock(&self.store)
            .account(account_id)?
            .ok_or_else(|| FfiError::not_found("account"))?;
        settings::from_row(&row)
    }

    /// Builds a credential from the stored password.
    pub(crate) fn credential(
        &self,
        config: &AccountConfig,
        account_id: i64,
    ) -> FfiResult<Credential> {
        let secret = self
            .secrets
            .get(&password_id(account_id)?)?
            .ok_or(FfiError::failed(FailureKind::MissingPassword))?;
        Ok(Credential::password(
            config.incoming.username.clone(),
            secret,
        ))
    }

    pub(crate) fn set_status(&self, status: SyncStatus) {
        lock(&self.status).insert(status.account_id, status.clone());
        self.emit(CoreEvent::SyncStatusChanged { status });
    }

    pub(crate) fn status_of(&self, account_id: i64) -> SyncStatus {
        let mut s = lock(&self.status)
            .get(&account_id)
            .cloned()
            .unwrap_or(SyncStatus {
                account_id,
                phase: SyncPhase::Stopped,
                last_success: None,
                failure: None,
                pending_actions: 0,
                failed_actions: 0,
                attempt: 0,
            });
        let store = lock(&self.store);
        s.pending_actions = store
            .pending_actions(account_id)
            .map_or(0, |v| v.len() as u64);
        s.failed_actions = store
            .failed_actions(account_id)
            .map_or(0, |v| v.len() as u64);
        s
    }

    fn store_password(&self, account_id: i64, password: Option<String>) -> FfiResult<()> {
        let id = password_id(account_id)?;
        self.secrets.delete(&id)?;
        if let Some(pw) = password {
            let pw = Zeroizing::new(pw);
            validate::password(&pw)?;
            self.secrets.set(&id, &SecretString::from(pw.as_str()))?;
        }
        Ok(())
    }

    fn add_account(
        &self,
        config: &AccountConfig,
        password: Option<String>,
    ) -> FfiResult<AccountInfo> {
        let config = settings::validate_config(config)?;
        if let Some(pw) = &password {
            validate::password(pw)?;
        }
        let id = {
            let store = lock(&self.store);
            let id = store.add_account(&NewAccount {
                kind: match config.kind {
                    AccountKind::Imap => posthutch_store::AccountKind::Imap,
                    AccountKind::Pop3 => posthutch_store::AccountKind::Pop3,
                },
                email: &config.email,
                display_name: config.display_name.as_deref(),
            })?;
            store.update_account(
                id,
                &config.email,
                config.display_name.as_deref(),
                &settings::to_json(&config),
            )?;
            if config.kind == AccountKind::Pop3 {
                store.ensure_local_folders(id)?;
            }
            id
        };
        if let Err(e) = self.store_password(id, password) {
            let _ = lock(&self.store).remove_account(id);
            return Err(e);
        }
        self.emit(CoreEvent::AccountsChanged);
        self.emit(CoreEvent::MailboxesChanged { account_id: id });
        Ok(AccountInfo { id, config })
    }

    fn update_account(&self, account_id: i64, config: &AccountConfig) -> FfiResult<AccountInfo> {
        let config = settings::validate_config(config)?;
        let current = self.account_config(account_id)?;
        if current.kind != config.kind {
            return Err(FfiError::invalid("kind"));
        }
        lock(&self.store).update_account(
            account_id,
            &config.email,
            config.display_name.as_deref(),
            &settings::to_json(&config),
        )?;
        crate::worker::reschedule(self, account_id);
        self.emit(CoreEvent::AccountsChanged);
        Ok(AccountInfo {
            id: account_id,
            config,
        })
    }

    fn remove_account(&self, account_id: i64) -> FfiResult<()> {
        if let Some(w) = lock(&self.workers).remove(&account_id) {
            w.stop();
        }
        if let Some(s) = lock(&self.senders).remove(&account_id) {
            s.stop();
        }
        lock(&self.send_failures).remove(&account_id);
        lock(&self.fetch).remove(&account_id);
        let existed = lock(&self.store).remove_account(account_id)?;
        self.secrets.delete(&password_id(account_id)?)?;
        lock(&self.undo).retain(|r| !r.touches_account(account_id));
        lock(&self.status).remove(&account_id);
        *lock(&self.parsed) = None;
        if !existed {
            return Err(FfiError::not_found("account"));
        }
        self.emit(CoreEvent::AccountsChanged);
        Ok(())
    }

    fn list_accounts(&self) -> FfiResult<Vec<AccountInfo>> {
        let rows = lock(&self.store).accounts()?;
        // Rows that fail re-validation (tampered or from a newer build) are
        // skipped rather than handed to the UI.
        Ok(rows
            .iter()
            .filter_map(|r| {
                settings::from_row(r)
                    .ok()
                    .map(|config| AccountInfo { id: r.id, config })
            })
            .collect())
    }

    fn list_mailboxes(&self, account_id: i64) -> FfiResult<Vec<MailboxInfo>> {
        let store = lock(&self.store);
        if store.account(account_id)?.is_none() {
            return Err(FfiError::not_found("account"));
        }
        store
            .mailboxes(account_id)?
            .iter()
            .map(|m| mailbox_info(&store, m))
            .collect()
    }

    pub(crate) fn mailbox_exists(&self, mailbox_id: i64) -> FfiResult<()> {
        lock(&self.store)
            .mailbox(validate::id("mailbox_id", mailbox_id)?)?
            .map(|_| ())
            .ok_or_else(|| FfiError::not_found("mailbox"))
    }

    fn message_count(&self, mailbox_id: i64) -> FfiResult<u64> {
        self.mailbox_exists(mailbox_id)?;
        Ok(u64::try_from(lock(&self.store).message_count(mailbox_id)?).unwrap_or(0))
    }

    fn message_window(
        &self,
        mailbox_id: i64,
        sort: SortOrder,
        filter: ListFilter,
        offset: u64,
        limit: u32,
    ) -> FfiResult<Vec<MessageSummary>> {
        if limit == 0 || i64::from(limit) > posthutch_store::MAX_WINDOW {
            return Err(FfiError::invalid("limit"));
        }
        let offset = i64::try_from(offset).map_err(|_| FfiError::invalid("offset"))?;
        self.mailbox_exists(mailbox_id)?;
        let rows = lock(&self.store).filtered_window(
            mailbox_id,
            sort.into(),
            filter.into(),
            offset,
            i64::from(limit),
        )?;
        Ok(rows.into_iter().map(summary_of).collect())
    }
}

/// A mailbox as the UI sees it: display-cleaned name and path, role, and
/// counts.
pub(crate) fn mailbox_info(
    store: &Store,
    m: &posthutch_store::MailboxRow,
) -> FfiResult<MailboxInfo> {
    let raw_name = m.display_name.clone().unwrap_or_else(|| m.name.clone());
    let name = validate::display_text(&raw_name, validate::MAX_NAME_CHARS);
    let path = match m.delimiter.as_deref().filter(|d| !d.is_empty()) {
        Some(d) => raw_name
            .split(d)
            .map(|p| validate::display_text(p, validate::MAX_NAME_CHARS))
            .collect(),
        None => vec![name.clone()],
    };
    let (size, deleted) = store.mailbox_size_and_deleted(m.id)?;
    Ok(MailboxInfo {
        id: m.id,
        account_id: m.account_id,
        name,
        path,
        role: role_of(m),
        total: u64::try_from(store.message_count(m.id)?).unwrap_or(0),
        unread: u64::try_from(store.unread_count(m.id)?).unwrap_or(0),
        size_bytes: u64::try_from(size).unwrap_or(0),
        deleted: u64::try_from(deleted).unwrap_or(0),
    })
}

/// A list row as the UI sees it: every server-derived string display-cleaned.
#[allow(clippy::needless_pass_by_value)] // used with `map`
pub(crate) fn summary_of(r: posthutch_store::MessageListRow) -> MessageSummary {
    MessageSummary {
        id: r.id,
        subject: validate::display_text(
            r.subject.as_deref().unwrap_or(""),
            validate::MAX_SUBJECT_CHARS,
        ),
        from_name: validate::display_opt(r.from_name.as_deref(), validate::MAX_NAME_CHARS),
        from_address: validate::display_opt(r.from_addr.as_deref(), validate::MAX_NAME_CHARS),
        date: r.date,
        size: u64::try_from(r.size).unwrap_or(0),
        flags: r.flags.into(),
        body_cached: r.has_body,
        to: validate::display_opt(r.recipients.as_deref(), validate::MAX_SUBJECT_CHARS),
        has_attachments: r.has_attachments,
    }
}

/// Maps a mailbox row to its role.
pub(crate) fn role_of(m: &posthutch_store::MailboxRow) -> MailboxRole {
    if m.name.eq_ignore_ascii_case("INBOX") {
        return MailboxRole::Inbox;
    }
    match m
        .special_use
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("\\drafts") => MailboxRole::Drafts,
        Some("\\sent") => MailboxRole::Sent,
        Some("\\archive") => MailboxRole::Archive,
        Some("\\junk") => MailboxRole::Junk,
        Some("\\trash") => MailboxRole::Trash,
        Some("\\all") => MailboxRole::All,
        Some("\\flagged") => MailboxRole::Flagged,
        _ => MailboxRole::Other,
    }
}

/// The Posthutch+ core, as seen from Swift.
#[derive(uniffi::Object)]
pub struct PosthutchCore {
    runtime: Mutex<Option<Runtime>>,
    pub(crate) inner: Arc<Inner>,
}

impl std::fmt::Debug for PosthutchCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PosthutchCore").finish_non_exhaustive()
    }
}

impl Drop for PosthutchCore {
    fn drop(&mut self) {
        for (_, w) in lock(&self.inner.workers).drain() {
            w.stop();
        }
        for (_, s) in lock(&self.inner.senders).drain() {
            s.stop();
        }
        if let Some(rt) = lock(&self.runtime).take() {
            // Never block the (Swift) thread that released the object.
            rt.shutdown_background();
        }
    }
}

impl PosthutchCore {
    /// Opens the core in-process (Rust callers and tests).
    pub fn open(data_dir: &str, secrets: SecretBackend) -> FfiResult<Arc<Self>> {
        guard(|| {
            let dir = PathBuf::from(data_dir);
            if data_dir.is_empty() || data_dir.contains('\0') || !dir.is_absolute() {
                return Err(FfiError::invalid("data_dir"));
            }
            let store = Store::open(&dir)?;
            let secrets: Arc<dyn SecretStore> = match secrets {
                SecretBackend::Keychain => Arc::new(posthutch_auth::KeychainStore::new()?),
                SecretBackend::InMemory => Arc::new(MemoryStore::new()),
            };
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("posthutch-core")
                .enable_all()
                .build()
                .map_err(|_| FfiError::Internal)?;
            let (tx, rx) = mpsc::channel::<CoreEvent>();
            let observer: ObserverSlot = Arc::new(Mutex::new(None));
            let slot = Arc::clone(&observer);
            std::thread::Builder::new()
                .name("posthutch-events".into())
                .spawn(move || {
                    // Ends when the sender (in `Inner`) is dropped.
                    while let Ok(event) = rx.recv() {
                        let obs = lock(&slot).clone();
                        if let Some(obs) = obs {
                            let _ = catch_unwind(AssertUnwindSafe(|| obs.on_event(event)));
                        }
                    }
                })
                .map_err(|_| FfiError::Internal)?;
            let inner = Arc::new(Inner {
                data_dir: dir,
                store: Mutex::new(store),
                secrets,
                handle: runtime.handle().clone(),
                events: Mutex::new(tx),
                observer,
                workers: Mutex::new(HashMap::new()),
                status: Mutex::new(HashMap::new()),
                undo: Mutex::new(UndoStack::default()),
                fetch: Mutex::new(HashMap::new()),
                parsed: Mutex::new(None),
                senders: Mutex::new(HashMap::new()),
                send_failures: Mutex::new(HashMap::new()),
                keymap: Mutex::new(Keymap::default()),
                threads: Mutex::new(HashMap::new()),
                body_scroller: Mutex::new(crate::webview::BodyScroller::default()),
                deleting: Mutex::new(std::collections::HashSet::new()),
            });
            // Mail queued by an earlier session (or cut by a crash) goes
            // out without waiting for the UI.
            let queued: Vec<i64> = {
                let store = lock(&inner.store);
                store
                    .accounts()?
                    .iter()
                    .filter(|a| store.outbox_next_due_at(a.id).ok().flatten().is_some())
                    .map(|a| a.id)
                    .collect()
            };
            for account_id in queued {
                crate::sender::wake(&inner, account_id);
            }
            Ok(Arc::new(Self {
                runtime: Mutex::new(Some(runtime)),
                inner,
            }))
        })
    }

    /// Runs `f` on the core runtime's blocking pool and awaits it; a panic
    /// becomes `FfiError::Internal`.
    async fn blocking<T, F>(&self, f: F) -> FfiResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&Inner) -> FfiResult<T> + Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        self.inner
            .handle
            .spawn_blocking(move || guard(|| f(&inner)))
            .await
            .unwrap_or(Err(FfiError::Internal))
    }

    /// Runs an async job on the core runtime and awaits it.
    pub(crate) async fn spawn<T, Fut>(&self, f: impl FnOnce(Arc<Inner>) -> Fut) -> FfiResult<T>
    where
        T: Send + 'static,
        Fut: std::future::Future<Output = FfiResult<T>> + Send + 'static,
    {
        let fut = f(Arc::clone(&self.inner));
        self.inner
            .handle
            .spawn(fut)
            .await
            .unwrap_or(Err(FfiError::Internal))
    }

    #[cfg(test)]
    pub(crate) fn inner(&self) -> &Arc<Inner> {
        &self.inner
    }

    /// The data directory this core was opened on.
    #[doc(hidden)]
    pub fn data_dir(&self) -> String {
        self.inner.data_dir.to_string_lossy().into_owned()
    }
}

// UniFFI passes owned values across the boundary.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
impl PosthutchCore {
    /// Opens (creating if needed) the store in `data_dir` (absolute path,
    /// created 0700). `secrets` selects the keychain (production) or an
    /// in-memory store (UI tests).
    #[uniffi::constructor]
    pub fn new(data_dir: String, secrets: SecretBackend) -> FfiResult<Arc<Self>> {
        Self::open(&data_dir, secrets)
    }

    /// Registers the change observer (replacing any previous one).
    pub fn set_observer(&self, observer: Arc<dyn CoreObserver>) {
        *lock(&self.inner.observer) = Some(observer);
    }

    /// Removes the change observer.
    pub fn clear_observer(&self) {
        *lock(&self.inner.observer) = None;
    }

    // ---- accounts -------------------------------------------------------

    /// Adds an account. The optional password goes straight to the secret
    /// store (never to SQLite or logs) and cannot be read back.
    pub async fn add_account(
        &self,
        config: AccountConfig,
        password: Option<String>,
    ) -> FfiResult<AccountInfo> {
        self.blocking(move |i| i.add_account(&config, password))
            .await
    }

    /// Replaces an account's settings (the kind cannot change).
    pub async fn update_account(
        &self,
        account_id: i64,
        config: AccountConfig,
    ) -> FfiResult<AccountInfo> {
        self.blocking(move |i| i.update_account(account_id, &config))
            .await
    }

    /// Stores (replaces) an account's password in the secret store.
    pub async fn set_account_password(&self, account_id: i64, password: String) -> FfiResult<()> {
        self.blocking(move |i| {
            i.account_config(account_id)?;
            i.store_password(account_id, Some(password))
        })
        .await
    }

    /// Records the user's explicit approval of a server certificate by
    /// pinning its SHA-256 for this account's incoming server.
    pub async fn pin_certificate(
        &self,
        account_id: i64,
        sha256_hex: String,
    ) -> FfiResult<AccountInfo> {
        self.blocking(move |i| {
            let mut config = i.account_config(account_id)?;
            config.incoming.pinned_cert_sha256 =
                Some(validate::fingerprint("sha256_hex", &sha256_hex)?);
            i.update_account(account_id, &config)
        })
        .await
    }

    /// Removes an account, its cached mail, queue, and keychain item.
    pub async fn remove_account(&self, account_id: i64) -> FfiResult<()> {
        self.blocking(move |i| i.remove_account(account_id)).await
    }

    /// All accounts.
    pub fn list_accounts(&self) -> FfiResult<Vec<AccountInfo>> {
        guard(|| self.inner.list_accounts())
    }

    /// The mailboxes of an account with counts (local, no network).
    pub fn list_mailboxes(&self, account_id: i64) -> FfiResult<Vec<MailboxInfo>> {
        guard(|| self.inner.list_mailboxes(account_id))
    }

    // ---- message list ---------------------------------------------------

    /// Number of visible messages in a mailbox (local, no network).
    pub fn message_count(&self, mailbox_id: i64) -> FfiResult<u64> {
        guard(|| self.inner.message_count(mailbox_id))
    }

    /// `limit` (1..=1000) rows from `offset` in `sort` order (local, no
    /// network). Only the requested window is loaded.
    pub fn message_window(
        &self,
        mailbox_id: i64,
        sort: SortOrder,
        offset: u64,
        limit: u32,
    ) -> FfiResult<Vec<MessageSummary>> {
        guard(|| {
            self.inner
                .message_window(mailbox_id, sort, ListFilter::All, offset, limit)
        })
    }

    /// Number of visible messages matching `filter` (Pine `z` zoom).
    pub fn filtered_message_count(&self, mailbox_id: i64, filter: ListFilter) -> FfiResult<u64> {
        guard(|| {
            self.inner.mailbox_exists(mailbox_id)?;
            Ok(
                u64::try_from(lock(&self.inner.store).filtered_count(mailbox_id, filter.into())?)
                    .unwrap_or(0),
            )
        })
    }

    /// `message_window` over the rows matching `filter` (Pine `z` zoom).
    pub fn filtered_message_window(
        &self,
        mailbox_id: i64,
        sort: SortOrder,
        filter: ListFilter,
        offset: u64,
        limit: u32,
    ) -> FfiResult<Vec<MessageSummary>> {
        guard(|| {
            self.inner
                .message_window(mailbox_id, sort, filter, offset, limit)
        })
    }

    /// The offset of the next unread row after `after_offset` (from the
    /// top when `None`) in this sort and filter (Pine `Tab`), if any.
    pub fn next_unread(
        &self,
        mailbox_id: i64,
        sort: SortOrder,
        filter: ListFilter,
        after_offset: Option<u64>,
    ) -> FfiResult<Option<u64>> {
        guard(|| {
            self.inner.mailbox_exists(mailbox_id)?;
            let after = after_offset
                .map(|o| i64::try_from(o).map_err(|_| FfiError::invalid("after_offset")))
                .transpose()?;
            Ok(lock(&self.inner.store)
                .next_unread_offset(mailbox_id, sort.into(), filter.into(), after)?
                .and_then(|o| u64::try_from(o).ok()))
        })
    }

    /// Ids of the messages of a mailbox matching every given criterion
    /// (Pine `;`), oldest first. At least one criterion is required; more
    /// than 100,000 matches is refused.
    pub fn select_messages(
        &self,
        mailbox_id: i64,
        criteria: SelectionCriteria,
    ) -> FfiResult<Vec<i64>> {
        guard(|| crate::commands::select_messages(&self.inner, mailbox_id, &criteria))
    }

    // ---- bodies ---------------------------------------------------------

    /// The sanitised, display-ready body. Downloads it (IMAP, `BODY.PEEK`)
    /// if not cached. Remote content is blocked unless `allow_remote_once`
    /// or the sender is on the allow list.
    pub async fn message_body(
        &self,
        message_id: i64,
        allow_remote_once: bool,
    ) -> FfiResult<MessageBody> {
        self.spawn(move |inner| async move {
            crate::body::message_body(inner, message_id, allow_remote_once).await
        })
        .await
    }

    /// An inline image of a message for the WebView's `cid:` handler. Only
    /// parts of `message_id`, only allow-listed image types; `None` otherwise.
    pub fn inline_part(
        &self,
        message_id: i64,
        content_id: String,
    ) -> FfiResult<Option<InlinePart>> {
        guard(|| crate::body::inline_part(&self.inner, message_id, &content_id))
    }

    /// The message's raw source (or only its header block) as plain text for
    /// a plain text view — never for the WebView. Control and bidi
    /// characters are removed (newline and TAB kept), line endings become
    /// `\n`, and more than 2 MB is cut with a note. Needs the body cached
    /// (`BodyUnavailable` otherwise; open the message first).
    pub fn message_source(&self, message_id: i64, headers_only: bool) -> FfiResult<String> {
        guard(|| crate::body::message_source(&self.inner, message_id, headers_only))
    }

    /// The bytes of attachment `index` of a cached message.
    pub fn attachment_data(&self, message_id: i64, index: u32) -> FfiResult<AttachmentData> {
        guard(|| crate::body::attachment_data(&self.inner, message_id, index))
    }

    /// Always allow (or stop allowing) remote content from this message's
    /// sender.
    pub fn set_remote_content_for_sender(&self, message_id: i64, allowed: bool) -> FfiResult<()> {
        guard(|| crate::body::set_remote_for_sender(&self.inner, message_id, allowed))
    }

    /// Exports a message as raw RFC 5322 bytes (`"eml"`) or Microsoft Outlook
    /// CFBF / OLE2 v3 bytes (`"msg"`). Downloads the body on demand for IMAP.
    pub async fn export_message(&self, message_id: i64, format: String) -> FfiResult<Vec<u8>> {
        self.spawn(move |inner| async move {
            crate::body::export_message(inner, message_id, &format).await
        })
        .await
    }

    // ---- actions --------------------------------------------------------

    /// The core's verdict on an action (destructive? undoable? confirm?).
    pub fn assess_action(
        &self,
        action: MessageAction,
        message_ids: Vec<i64>,
        destination_mailbox_id: Option<i64>,
    ) -> FfiResult<ActionAssessment> {
        guard(|| {
            crate::actions::assess(
                &self.inner,
                action.into(),
                &message_ids,
                destination_mailbox_id,
            )
        })
    }

    /// Performs an action, optimistically and through the offline queue.
    /// Fails with `ConfirmationRequired` unless `user_confirmed` when the
    /// assessment requires a confirmation.
    pub fn perform_action(
        &self,
        action: MessageAction,
        message_ids: Vec<i64>,
        destination_mailbox_id: Option<i64>,
        user_confirmed: bool,
    ) -> FfiResult<ActionOutcome> {
        guard(|| {
            crate::actions::perform(
                &self.inner,
                action.into(),
                &message_ids,
                destination_mailbox_id,
                user_confirmed,
                true,
            )
        })
    }

    /// Undoes the action that returned `token` (at most once).
    pub fn undo(&self, token: u64) -> FfiResult<UndoOutcome> {
        guard(|| crate::actions::undo(&self.inner, Some(token)))
    }

    /// Undoes the most recent undoable action (Cmd-Z).
    pub fn undo_last(&self) -> FfiResult<UndoOutcome> {
        guard(|| crate::actions::undo(&self.inner, None))
    }

    /// Whether `undo_last` has something to undo.
    pub fn can_undo(&self) -> bool {
        !lock(&self.inner.undo).is_empty()
    }

    // ---- sync -----------------------------------------------------------

    /// Starts the account's background sync (if needed) and syncs now.
    pub fn sync_now(&self, account_id: i64) -> FfiResult<()> {
        guard(|| crate::worker::sync_now(&self.inner, account_id))
    }

    /// Stops the account's background sync.
    pub fn stop_sync(&self, account_id: i64) {
        if let Some(w) = lock(&self.inner.workers).remove(&account_id) {
            w.stop();
        }
    }

    /// Current sync status of an account.
    pub fn sync_status(&self, account_id: i64) -> SyncStatus {
        self.inner.status_of(account_id)
    }

    /// Records the user's explicit approval of the SMTP server's
    /// certificate by pinning its SHA-256 for this account's submission
    /// server (the incoming server keeps its own pin).
    pub async fn pin_smtp_certificate(
        &self,
        account_id: i64,
        sha256_hex: String,
    ) -> FfiResult<AccountInfo> {
        self.blocking(move |i| {
            let mut config = i.account_config(account_id)?;
            let smtp = config
                .smtp
                .as_mut()
                .ok_or_else(|| FfiError::invalid("smtp"))?;
            smtp.pinned_cert_sha256 = Some(validate::fingerprint("sha256_hex", &sha256_hex)?);
            i.update_account(account_id, &config)
        })
        .await
    }

    /// Chooses the themed scroll bar drawn inside message bodies (style ×
    /// Flat weight × light/dark/auto × arrow placement; a closed choice,
    /// ADR-0082). Applies to documents built by `message_body` from now on;
    /// re-request a shown body to restyle it. Not persisted: the UI sets it
    /// at launch and whenever the appearance changes.
    pub fn set_body_scroller(&self, scroller: crate::webview::BodyScroller) {
        *lock(&self.inner.body_scroller) = scroller;
    }

    /// The current message-body scroll bar.
    pub fn body_scroller(&self) -> crate::webview::BodyScroller {
        *lock(&self.inner.body_scroller)
    }

    /// Marks a message read when it is opened. Unlike `perform_action`, this
    /// records no undo entry, so Cmd-Z never undoes "opened a message".
    pub fn mark_seen(&self, message_id: i64) -> FfiResult<()> {
        guard(|| crate::commands::mark_seen(&self.inner, message_id))
    }

    // ---- policy, keymap ---------------------------------------------------

    /// Limits and policy constants (undo depth, confirmation threshold,
    /// send-undo bounds, attachment and signature limits).
    pub fn core_policy(&self) -> CorePolicy {
        crate::compose::policy()
    }

    /// The active Pine keymap: every command with its keys, for dispatch
    /// and the cheat-sheet.
    pub fn keymap(&self) -> Vec<KeymapEntry> {
        crate::commands::keymap(&self.inner)
    }

    /// Applies a `keymap.toml` (defaults plus overrides). A bad file is
    /// rejected whole (`InvalidInput` naming the line) and the active
    /// keymap stays.
    pub fn load_keymap(&self, text: String) -> FfiResult<Vec<KeymapEntry>> {
        guard(|| crate::commands::load_keymap(&self.inner, &text))
    }

    /// Restores the default keymap.
    pub fn reset_keymap(&self) -> Vec<KeymapEntry> {
        crate::commands::reset_keymap(&self.inner)
    }

    /// The command a key press in the message list means (case-insensitive;
    /// a typed character or `Tab`/`Space`/`Up`/`Down`). The UI calls this
    /// only while the list has focus and no text field or sheet is active.
    pub fn resolve_key(&self, key: String) -> Option<KeymapCommand> {
        crate::commands::resolve_key(&self.inner, &key)
    }

    /// The core's verdict on a keymap command (destructive? undoable?
    /// confirm?), for one message or a multi-selection.
    pub fn assess_command(
        &self,
        command: KeymapCommand,
        target: CommandTarget,
        destination_mailbox_id: Option<i64>,
    ) -> FfiResult<ActionAssessment> {
        guard(|| {
            crate::commands::assess_command(&self.inner, command, &target, destination_mailbox_id)
        })
    }

    /// Carries out a keymap command that changes mail (delete, undelete,
    /// archive, save, flag, expunge). Fails with `ConfirmationRequired`
    /// unless `user_confirmed` when the assessment requires it.
    pub fn perform_command(
        &self,
        command: KeymapCommand,
        target: CommandTarget,
        destination_mailbox_id: Option<i64>,
        user_confirmed: bool,
    ) -> FfiResult<ActionOutcome> {
        guard(|| {
            crate::commands::perform_command(
                &self.inner,
                command,
                &target,
                destination_mailbox_id,
                user_confirmed,
            )
        })
    }

    /// Whether Pine-purist mode is on (delete only marks `\Deleted`;
    /// `x` expunges).
    pub fn pine_purist_mode(&self) -> bool {
        crate::actions::pine_purist(&lock(&self.inner.store))
    }

    /// Turns Pine-purist mode on or off.
    pub fn set_pine_purist_mode(&self, on: bool) -> FfiResult<()> {
        guard(|| crate::compose::set_pine_purist(&self.inner, on))
    }

    // ---- compose ------------------------------------------------------------

    /// A blank draft for the account, with its signature.
    pub fn new_draft(&self, account_id: i64) -> FfiResult<ComposeDraft> {
        guard(|| crate::compose::new_draft(&self.inner, account_id))
    }

    /// A reply to a message whose body is cached (call `message_body`
    /// first). `reply_all` adds the original To/Cc as Cc, minus yourself.
    pub fn reply_draft(&self, message_id: i64, reply_all: bool) -> FfiResult<ComposeDraft> {
        guard(|| crate::compose::reply_draft(&self.inner, message_id, reply_all))
    }

    /// A forward of a message whose body is cached: inline (with its
    /// attachments) or as a `message/rfc822` attachment.
    pub async fn forward_draft(
        &self,
        message_id: i64,
        as_attachment: bool,
    ) -> FfiResult<ComposeDraft> {
        self.blocking(move |i| crate::compose::forward_draft(i, message_id, as_attachment))
            .await
    }

    /// Saves a draft (never sends it) and files its copy in the Drafts
    /// mailbox (IMAP: queued APPEND; POP3: the local Drafts folder).
    /// Returns the saved draft with its `draft_id`.
    pub async fn save_draft(&self, draft: ComposeDraft) -> FfiResult<ComposeDraft> {
        self.blocking(move |i| crate::compose::save_draft(i, &draft))
            .await
    }

    /// Reopens a saved draft.
    pub fn open_draft(&self, draft_id: i64) -> FfiResult<ComposeDraft> {
        guard(|| crate::compose::open_draft(&self.inner, draft_id))
    }

    /// The account's saved drafts, newest first.
    pub fn list_drafts(&self, account_id: i64) -> FfiResult<Vec<DraftSummary>> {
        guard(|| crate::compose::list_drafts(&self.inner, account_id))
    }

    /// Deletes a saved draft and its filed copy.
    pub fn discard_draft(&self, draft_id: i64) -> FfiResult<()> {
        guard(|| crate::compose::discard_draft(&self.inner, draft_id))
    }

    /// The saved draft behind a message in the Drafts mailbox, if any.
    pub fn draft_for_message(&self, message_id: i64) -> FfiResult<Option<i64>> {
        guard(|| crate::compose::draft_for_message(&self.inner, message_id))
    }

    /// Stages a file the user attached (bytes read by the UI from a
    /// user-selected file). The name is sanitised and the type validated;
    /// at most `core_policy().max_attachment_bytes`.
    pub async fn stage_attachment(
        &self,
        filename: String,
        content_type: String,
        data: Vec<u8>,
    ) -> FfiResult<AttachmentRef> {
        self.blocking(move |i| crate::compose::stage_attachment(i, &filename, &content_type, &data))
            .await
    }

    /// The account's plain-text signature, if set.
    pub fn signature(&self, account_id: i64) -> FfiResult<Option<String>> {
        guard(|| crate::compose::signature(&self.inner, account_id))
    }

    /// Sets (or with `None`/blank removes) the account's signature: plain
    /// text, at most `core_policy().max_signature_bytes`, no control
    /// characters except newline and TAB.
    pub fn set_signature(&self, account_id: i64, signature: Option<String>) -> FfiResult<()> {
        guard(|| crate::compose::set_signature(&self.inner, account_id, signature.as_deref()))
    }

    /// The send-undo delay in seconds (default 5).
    pub fn send_undo_delay(&self) -> u32 {
        crate::compose::send_undo_secs(&lock(&self.inner.store))
    }

    /// Sets the send-undo delay (0 to `core_policy().send_undo_max_secs`).
    pub fn set_send_undo_delay(&self, seconds: u32) -> FfiResult<()> {
        guard(|| crate::compose::set_send_undo_secs(&self.inner, seconds))
    }

    /// Sends a message: validates and builds it, saves it as a draft (so it
    /// can come back), and queues it with the send-undo hold. Nothing
    /// reaches SMTP before `send_at`; `cancel_send`/`undo` withdraws it.
    pub async fn send_message(&self, draft: ComposeDraft) -> FfiResult<SendReceipt> {
        let inner = Arc::clone(&self.inner);
        self.inner
            .handle
            .spawn_blocking(move || guard(|| crate::compose::send_message(&inner, &draft)))
            .await
            .unwrap_or(Err(FfiError::Internal))
    }

    /// Withdraws a queued message inside its send-undo hold. `false` once an
    /// attempt started (it may be on the wire).
    pub fn cancel_send(&self, outbox_id: i64) -> FfiResult<bool> {
        guard(|| crate::compose::cancel_send(&self.inner, outbox_id))
    }

    /// Completion candidates for a recipient field: people the account sent
    /// to (ranked first) or received mail from, whose address starts with
    /// `prefix` or whose name has a word starting with it. At most `limit`
    /// (capped at 50); an empty prefix gives none. Only strictly valid
    /// addresses are returned, and names are display-cleaned (ADR-0048).
    pub fn known_addresses(
        &self,
        account_id: i64,
        prefix: String,
        limit: u32,
    ) -> FfiResult<Vec<ComposeAddress>> {
        guard(|| crate::compose::known_addresses(&self.inner, account_id, &prefix, limit))
    }

    /// The account's outbox (queued, sending, sent, failed).
    pub fn outbox(&self, account_id: i64) -> FfiResult<Vec<OutboxEntry>> {
        guard(|| crate::compose::outbox(&self.inner, account_id))
    }

    /// Retries now the messages waiting after a failure (never shortens a
    /// send-undo hold), e.g. after the user fixed the password or pinned
    /// the certificate.
    pub fn retry_outbox(&self, account_id: i64) -> FfiResult<()> {
        guard(|| crate::compose::retry_outbox(&self.inner, account_id))
    }
}
