//! Creating and deleting folders (0.5, ADR-0081): the sidebar's "+" and "−".
//!
//! Policy:
//! - **Online only for IMAP.** Create and delete run on the account's
//!   on-demand session now (the body-fetch session, one operation at a
//!   time); offline they fail with `Failed { Network }` and nothing changes.
//!   They are never queued: a queued delete could run long after the user
//!   forgot it, against a folder that has since filled up. POP3 folders are
//!   local and change at once.
//! - **Names** are one level, validated by
//!   `posthutch_imap::codec::names` (controls, invisible/bidi characters,
//!   the delimiter, wildcards, reserved names, length) and sent as modified
//!   UTF-7. Nesting goes through `parent_mailbox_id`.
//! - **Delete refuses** the Inbox, every special folder (Drafts, Sent,
//!   Trash, Archive, Junk, All Mail, Flagged — effective roles, ADR-0072),
//!   a POP3 account's built-in folders, a folder with subfolders, and a
//!   folder that queued changes still refer to.
//! - **A non-empty folder needs `user_confirmed`**: without it the call
//!   fails with `ConfirmationRequired { count }` (the larger of the local
//!   and the server's count, read with a read-only `EXAMINE`), the same
//!   gate as message actions (ADR-0029/0030). An empty folder is deleted
//!   directly. Deleting is never undoable.
//! - IMAP `DELETE` deselects first (UNSELECT, or EXAMINE INBOX; never
//!   CLOSE). After CREATE the folder is subscribed; after DELETE
//!   unsubscribed (both best effort).

use std::sync::Arc;

use posthutch_imap::codec::names::{self, NameProblem};
use posthutch_store::{AccountKind, MailboxRow, Store, LOCAL_FOLDERS};

use crate::api::{guard, lock, mailbox_info, role_of, Inner, PosthutchCore};
use crate::body::FetchCtx;
use crate::error::{FfiError, FfiResult, MailboxNameProblem, MailboxRefusal};
use crate::settings;
use crate::types::{CoreEvent, MailboxInfo, MailboxRole};
use crate::validate;

/// Longest raw name accepted at the boundary before validation (bytes).
const MAX_NAME_INPUT_BYTES: usize = 4096;

fn name_problem(p: NameProblem) -> FfiError {
    FfiError::mailbox(MailboxRefusal::InvalidName {
        problem: match p {
            NameProblem::Empty => MailboxNameProblem::Empty,
            NameProblem::TooLong => MailboxNameProblem::TooLong,
            NameProblem::ControlCharacter => MailboxNameProblem::ControlCharacter,
            NameProblem::ReservedCharacter => MailboxNameProblem::ReservedCharacter,
            NameProblem::ReservedName => MailboxNameProblem::ReservedName,
        },
    })
}

/// A single-character hierarchy delimiter, if the row has one.
fn delimiter_of(m: &MailboxRow) -> Option<char> {
    let d = m.delimiter.as_deref()?;
    let mut chars = d.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() => Some(c),
        _ => None,
    }
}

/// The account's delimiter: the Inbox's, else any folder's.
fn account_delimiter(boxes: &[MailboxRow]) -> Option<char> {
    boxes
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case("INBOX"))
        .and_then(delimiter_of)
        .or_else(|| boxes.iter().find_map(delimiter_of))
}

/// What a create resolves to before anything changes.
struct NewFolder {
    kind: AccountKind,
    wire: String,
    display: String,
    delimiter: Option<char>,
}

fn plan_create(
    store: &Store,
    account_id: i64,
    parent_mailbox_id: Option<i64>,
    name: &str,
) -> FfiResult<NewFolder> {
    let account = store
        .account(account_id)?
        .ok_or_else(|| FfiError::not_found("account"))?;
    if name.len() > MAX_NAME_INPUT_BYTES {
        return Err(name_problem(NameProblem::TooLong));
    }
    let boxes = store.mailboxes(account_id)?;
    let parent = match parent_mailbox_id {
        Some(id) => {
            let id = validate::id("parent_mailbox_id", id)?;
            Some(
                boxes
                    .iter()
                    .find(|m| m.id == id)
                    .ok_or_else(|| FfiError::invalid("parent_mailbox_id"))?,
            )
        }
        None => None,
    };
    match account.kind {
        AccountKind::Pop3 => {
            if parent.is_some() {
                return Err(FfiError::mailbox(MailboxRefusal::NestingUnsupported));
            }
            // Local names: no hierarchy, so neither '/' nor '.' (None).
            let component = names::validate_component(name, None, true).map_err(name_problem)?;
            if boxes
                .iter()
                .any(|m| m.name.eq_ignore_ascii_case(&component))
            {
                return Err(FfiError::mailbox(MailboxRefusal::AlreadyExists));
            }
            Ok(NewFolder {
                kind: AccountKind::Pop3,
                display: component.clone(),
                wire: component,
                delimiter: None,
            })
        }
        AccountKind::Imap => {
            let delimiter = match parent {
                Some(p) => Some(
                    delimiter_of(p)
                        .ok_or_else(|| FfiError::mailbox(MailboxRefusal::NestingUnsupported))?,
                ),
                None => account_delimiter(&boxes),
            };
            let component = names::validate_component(name, delimiter, parent.is_none())
                .map_err(name_problem)?;
            let wire =
                names::child_wire_name(parent.map(|p| p.name.as_str()), delimiter, &component)
                    .map_err(name_problem)?;
            if boxes.iter().any(|m| m.name == wire) {
                return Err(FfiError::mailbox(MailboxRefusal::AlreadyExists));
            }
            let display = match (parent, delimiter) {
                (Some(p), Some(d)) => format!(
                    "{}{d}{component}",
                    p.display_name.as_deref().unwrap_or(&p.name)
                ),
                _ => component,
            };
            Ok(NewFolder {
                kind: AccountKind::Imap,
                wire,
                display,
                delimiter,
            })
        }
    }
}

/// Why a folder may not be deleted, if it may not (local checks only).
fn delete_refusal(store: &Store, m: &MailboxRow) -> FfiResult<Option<MailboxRefusal>> {
    let account = store
        .account(m.account_id)?
        .ok_or_else(|| FfiError::not_found("account"))?;
    let builtin =
        account.kind == AccountKind::Pop3 && LOCAL_FOLDERS.iter().any(|(n, _)| *n == m.name);
    // The effective role, and also the server's own flag: re-pointing
    // Trash or Junk elsewhere (ADR-0072) must not make the server's \Trash
    // folder deletable.
    if role_of(m) != MailboxRole::Other
        || m.name.eq_ignore_ascii_case("INBOX")
        || m.special_use.is_some()
        || store.server_special_use(m.id)?.is_some()
        || builtin
    {
        return Ok(Some(MailboxRefusal::ProtectedFolder));
    }
    let boxes = store.mailboxes(m.account_id)?;
    if let Some(d) = delimiter_of(m) {
        let prefix = format!("{}{d}", m.name);
        if boxes
            .iter()
            .any(|b| b.id != m.id && b.name.starts_with(&prefix))
        {
            return Ok(Some(MailboxRefusal::HasSubfolders));
        }
    }
    if referenced_by_queue(store, m)? {
        return Ok(Some(MailboxRefusal::PendingChanges));
    }
    Ok(None)
}

/// Whether queued changes name the folder (as source or destination): they
/// would fail or recreate it. An undecodable entry counts as naming it.
fn referenced_by_queue(store: &Store, m: &MailboxRow) -> FfiResult<bool> {
    let pending = store.pending_actions(m.account_id)?;
    Ok(pending.iter().any(|a| {
        posthutch_core::Action::from_payload(&a.payload).map_or(true, |act| {
            act.mailbox() == m.name
                || matches!(&act,
                    posthutch_core::Action::Move { destination, .. }
                    | posthutch_core::Action::MoveByMessageId { destination, .. }
                    if *destination == m.name)
        })
    }))
}

/// Clears a folder's "being deleted" mark however the delete ends.
struct DeletingMark<'a> {
    inner: &'a Inner,
    mailbox_id: i64,
}

impl Drop for DeletingMark<'_> {
    fn drop(&mut self) {
        lock(&self.inner.deleting).remove(&self.mailbox_id);
    }
}

fn load_mailbox(store: &Store, mailbox_id: i64) -> FfiResult<MailboxRow> {
    store
        .mailbox(validate::id("mailbox_id", mailbox_id)?)?
        .ok_or_else(|| FfiError::not_found("mailbox"))
}

/// The account's on-demand IMAP session (shared with body fetches), live:
/// a cached session is probed with NOOP and replaced if it fails.
async fn with_session<T>(
    inner: &Arc<Inner>,
    account_id: i64,
    op: impl for<'a> FnOnce(
        &'a mut posthutch_imap::Session,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = posthutch_imap::Result<T>> + Send + 'a>,
    >,
) -> FfiResult<T> {
    let ctx: Arc<tokio::sync::Mutex<FetchCtx>> = {
        let mut map = lock(&inner.fetch);
        Arc::clone(map.entry(account_id).or_default())
    };
    let mut ctx = ctx.lock().await;
    if let Some(s) = ctx.session.as_mut() {
        if s.noop().await.is_err() {
            ctx.session = None;
        }
    }
    if ctx.session.is_none() {
        let config = inner.account_config(account_id)?;
        let cfg = settings::imap_config(&config.incoming);
        let cred = inner.credential(&config, account_id)?;
        ctx.session = Some(posthutch_imap::sync::connect(&cfg, &cred).await?);
    }
    let session = ctx.session.as_mut().ok_or(FfiError::Internal)?;
    match op(session).await {
        Ok(v) => Ok(v),
        Err(e) => {
            if e.is_transient() {
                ctx.session = None;
            }
            Err(e.into())
        }
    }
}

async fn create(
    inner: Arc<Inner>,
    account_id: i64,
    parent_mailbox_id: Option<i64>,
    name: String,
) -> FfiResult<MailboxInfo> {
    let account_id = validate::id("account_id", account_id)?;
    let folder = plan_create(&lock(&inner.store), account_id, parent_mailbox_id, &name)?;
    if folder.kind == AccountKind::Imap {
        let wire = folder.wire.clone();
        with_session(&inner, account_id, move |s| {
            Box::pin(async move {
                s.create_mailbox(&wire).await?;
                // Best effort: the folder exists either way.
                let _ = s.subscribe(&wire).await;
                Ok(())
            })
        })
        .await?;
    }
    let info = {
        let store = lock(&inner.store);
        let delimiter = folder.delimiter.map(String::from);
        let id = store.upsert_mailbox(
            account_id,
            &folder.wire,
            Some(&folder.display),
            delimiter.as_deref(),
            None,
        )?;
        mailbox_info(&store, &load_mailbox(&store, id)?)?
    };
    inner.emit(CoreEvent::MailboxesChanged { account_id });
    Ok(info)
}

async fn delete(inner: Arc<Inner>, mailbox_id: i64, user_confirmed: bool) -> FfiResult<()> {
    // Checks and the "being deleted" mark happen under one store lock: from
    // here on no action or undo can plan work into or out of the folder
    // (they check the mark under the same lock), so the queue check stays
    // true until the folder is gone.
    let (m, kind, local) = {
        let store = lock(&inner.store);
        let m = load_mailbox(&store, mailbox_id)?;
        if let Some(r) = delete_refusal(&store, &m)? {
            return Err(FfiError::mailbox(r));
        }
        let kind = store
            .account(m.account_id)?
            .ok_or_else(|| FfiError::not_found("account"))?
            .kind;
        let local = u64::try_from(store.mailbox_row_count(m.id)?).unwrap_or(0);
        if !lock(&inner.deleting).insert(m.id) {
            return Err(FfiError::invalid("mailbox (being deleted)"));
        }
        (m, kind, local)
    };
    let _mark = DeletingMark {
        inner: &inner,
        mailbox_id: m.id,
    };
    let account_id = m.account_id;
    if kind == AccountKind::Imap {
        let wire = m.name.clone();
        let check = Arc::clone(&inner);
        let row = m.clone();
        with_session(&inner, account_id, move |s| {
            Box::pin(async move {
                // Fail closed: a folder the server will not open read-only
                // (\Noselect, missing, refused) may still hold mail we have
                // not synced, so it needs the confirmation like a non-empty
                // one. Network failures abort.
                let count = match s.message_count_of(&wire).await {
                    Ok(n) => local.max(u64::from(n)),
                    Err(posthutch_imap::ImapError::CommandFailed { .. }) => local.max(1),
                    Err(e) => return Err(e),
                };
                if count > 0 && !user_confirmed {
                    return Ok(Err(FfiError::ConfirmationRequired { count }));
                }
                // Belt and braces, right before the irreversible step.
                match referenced_by_queue(&lock(&check.store), &row) {
                    Ok(false) => {}
                    Ok(true) => return Ok(Err(FfiError::mailbox(MailboxRefusal::PendingChanges))),
                    Err(e) => return Ok(Err(e)),
                }
                s.delete_mailbox(&wire).await?;
                let _ = s.unsubscribe(&wire).await;
                Ok(Ok(()))
            })
        })
        .await??;
    } else if local > 0 && !user_confirmed {
        return Err(FfiError::ConfirmationRequired { count: local });
    }
    {
        let mut store = lock(&inner.store);
        store.remove_mailbox(m.id)?;
        lock(&inner.undo).retain(|r| !r.touches_mailbox(m.id));
    }
    *lock(&inner.parsed) = None;
    inner.emit_messages_changed(&[m.id]);
    inner.emit(CoreEvent::MailboxesChanged { account_id });
    Ok(())
}

// UniFFI passes owned values across the boundary.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
impl PosthutchCore {
    /// Creates a folder named `name` (one level; surrounding spaces are
    /// trimmed) at the top of the account or inside `parent_mailbox_id`.
    /// IMAP: `CREATE` (modified UTF-7) and `SUBSCRIBE` now, online only;
    /// POP3: a local folder (no nesting). Refusals are
    /// `MailboxRefused { reason }`; network and server failures are
    /// `Failed { kind }`. Returns the new folder.
    pub async fn create_mailbox(
        &self,
        account_id: i64,
        parent_mailbox_id: Option<i64>,
        name: String,
    ) -> FfiResult<MailboxInfo> {
        self.spawn(move |inner| create(inner, account_id, parent_mailbox_id, name))
            .await
    }

    /// Deletes a folder and everything in it (never undoable). Refused with
    /// `MailboxRefused { reason }` for the Inbox, special and built-in
    /// folders, folders with subfolders, or ones queued changes refer to.
    /// A non-empty folder fails with `ConfirmationRequired { count }` until
    /// called again with `user_confirmed = true` after the user agreed.
    /// IMAP: online only (`DELETE` now, after deselecting; then
    /// `UNSUBSCRIBE`).
    pub async fn delete_mailbox(&self, mailbox_id: i64, user_confirmed: bool) -> FfiResult<()> {
        self.spawn(move |inner| delete(inner, mailbox_id, user_confirmed))
            .await
    }

    /// Why `delete_mailbox` would refuse this folder, or `None` if it may
    /// be deleted (local check, for enabling the "−" button; the delete
    /// itself checks again and may still ask for confirmation).
    pub fn mailbox_delete_refusal(&self, mailbox_id: i64) -> FfiResult<Option<MailboxRefusal>> {
        guard(|| {
            let store = lock(&self.inner.store);
            let m = load_mailbox(&store, mailbox_id)?;
            delete_refusal(&store, &m)
        })
    }
}
