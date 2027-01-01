//! Compose, drafts, signatures, and the send path (Phase 5).
//!
//! Boundary rules (plan 6.3 and 9.2):
//! - Every header value and address is validated here, before anything is
//!   stored or built: CR, LF, NUL (and every other control character except
//!   TAB in the subject) are **rejected**, never stripped; lengths and
//!   counts are bounded. On send, addresses must be strict ASCII
//!   `local@domain` (ADR-0026); a saved draft may hold a half-typed one.
//! - The sender is always the account's own address; `Bcc` goes only into
//!   the SMTP envelope (the composer never writes a `Bcc` header).
//! - Attachments are referenced by staged id only. Staging sanitises the
//!   file name with the same sanitiser as received attachments, validates
//!   the MIME type, and enforces the size limits.
//! - Sending queues the message in the outbox with the send-undo hold
//!   (default 5 s, at most 30 s): until the hold ends no SMTP connection is
//!   made, and `cancel_send`/undo withdraws it. Sent copies are filed once
//!   by the outbox (`posthutch_smtp::outbox`, F-002, ADR-0026).
//! - A draft is never sent by itself: only `send_message` queues mail.

use std::sync::Arc;

use posthutch_core::destructive::{
    SendUndoPolicy, CONFIRM_ABOVE, MAX_UNDO_DEPTH, SEND_UNDO_DEFAULT_SECS, SEND_UNDO_MAX_SECS,
    UNDO_HOLD_SECS,
};
use posthutch_core::{Action, Address, MessageFlags};
use posthutch_mime::{ParseOptions, ParsedMessage};
use posthutch_smtp::address::{
    validate_address, validate_content_type, validate_header_text, validate_message_id,
};
use posthutch_smtp::{compose as smtp_compose, Mailbox, OutgoingAttachment, OutgoingMessage};
use posthutch_store::{
    AccountKind as StoreKind, BlobId, DraftRow, NewMessage, NewOutboxMessage, OutboxState as Row,
    StagedAttachment, Store,
};
use serde::{Deserialize, Serialize};

use crate::actions::UndoRecord;
use crate::api::{lock, now, password_id, Inner};
use crate::error::{FailureKind, FfiError, FfiResult};
use crate::types::{
    AccountConfig, AttachmentRef, ComposeAddress, ComposeDraft, CoreEvent, CorePolicy,
    DraftSummary, OutboxEntry, OutboxState, SendReceipt,
};
use crate::validate;

/// Most recipients (To + Cc + Bcc) of one message.
pub(crate) const MAX_RECIPIENTS: usize = 500;
/// Longest subject (bytes; RFC 5322 line limit).
const MAX_SUBJECT_BYTES: usize = 998;
/// Longest body (bytes).
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
/// Most attachments of one message.
const MAX_ATTACHMENTS: usize = 100;
/// Largest single attachment.
pub(crate) const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;
/// Largest total of a message's attachments (fits the 50 MiB submission
/// limit after base64).
pub(crate) const MAX_TOTAL_ATTACHMENT_BYTES: usize = 30 * 1024 * 1024;
/// Longest signature (bytes).
pub(crate) const MAX_SIGNATURE_BYTES: usize = 4096;
/// Most `References` entries kept.
const MAX_REFERENCES: usize = 50;
/// Longest address and display name (bytes).
const MAX_ADDRESS_BYTES: usize = 254;
const MAX_NAME_BYTES: usize = 256;
/// Longest staged file name (bytes; the composer allows 255).
const MAX_FILENAME_BYTES: usize = 200;
/// Most quoted text taken from a message being replied to or forwarded.
const MAX_QUOTE_BYTES: usize = 256 * 1024;

/// Sent outbox rows are listed for this long after sending.
const SENT_SHOWN_SECS: i64 = 24 * 3600;
/// Most header bytes parsed for an outbox row's subject.
const MAX_OUTBOX_HEADER: usize = 64 * 1024;

/// Preference keys (non-secret).
const PREF_SEND_UNDO: &str = "send_undo_secs";
pub(crate) const PREF_PURIST: &str = "pine_purist";

// ---- stored form -----------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredAddress {
    name: Option<String>,
    address: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredDraft {
    version: u32,
    to: Vec<StoredAddress>,
    cc: Vec<StoredAddress>,
    bcc: Vec<StoredAddress>,
    subject: String,
    body: String,
    #[serde(default)]
    html_body: Option<String>,
    attachments: Vec<i64>,
    in_reply_to: Option<String>,
    references: Vec<String>,
}

fn stored(list: &[ComposeAddress]) -> Vec<StoredAddress> {
    list.iter()
        .map(|a| StoredAddress {
            name: a.name.clone(),
            address: a.address.clone(),
        })
        .collect()
}

fn unstored(list: Vec<StoredAddress>) -> Vec<ComposeAddress> {
    list.into_iter()
        .map(|a| ComposeAddress {
            name: a.name,
            address: a.address,
        })
        .collect()
}

fn to_payload(d: &ComposeDraft) -> String {
    let s = StoredDraft {
        version: 1,
        to: stored(&d.to),
        cc: stored(&d.cc),
        bcc: stored(&d.bcc),
        subject: d.subject.clone(),
        body: d.body.clone(),
        html_body: d.html_body.clone(),
        attachments: d.attachments.iter().map(|a| a.id).collect(),
        in_reply_to: d.in_reply_to.clone(),
        references: d.references.clone(),
    };
    serde_json::to_string(&s).unwrap_or_default()
}

/// Rebuilds a draft from its stored row, re-validating it like input from
/// Swift (a tampered row must not smuggle in what the boundary rejects).
fn from_row(store: &Store, row: &DraftRow) -> FfiResult<ComposeDraft> {
    let s: StoredDraft = serde_json::from_str(&row.payload)
        .ok()
        .filter(|s: &StoredDraft| s.version == 1)
        .ok_or_else(|| FfiError::invalid("stored draft"))?;
    let attachments = s
        .attachments
        .iter()
        .filter_map(|id| store.staged_attachment(*id).ok().flatten())
        .map(|a| attachment_ref(&a))
        .collect();
    let d = ComposeDraft {
        account_id: row.account_id,
        draft_id: Some(row.id),
        to: unstored(s.to),
        cc: unstored(s.cc),
        bcc: unstored(s.bcc),
        subject: s.subject,
        body: s.body,
        html_body: s.html_body,
        attachments,
        in_reply_to: s.in_reply_to,
        references: s.references,
    };
    check_draft(&d, false)?;
    Ok(d)
}

fn attachment_ref(a: &StagedAttachment) -> AttachmentRef {
    AttachmentRef {
        id: a.id,
        filename: a.filename.clone(),
        content_type: a.content_type.clone(),
        size: u64::try_from(a.size).unwrap_or(0),
        content_id: None,
    }
}

// ---- validation ------------------------------------------------------------

fn has_control(s: &str) -> bool {
    s.chars().any(char::is_control)
}

fn check_address(a: &ComposeAddress, strict: bool, field: &'static str) -> FfiResult<()> {
    if a.address.len() > MAX_ADDRESS_BYTES || has_control(&a.address) {
        return Err(FfiError::invalid(field));
    }
    if let Some(n) = &a.name {
        if n.len() > MAX_NAME_BYTES || has_control(n) {
            return Err(FfiError::invalid("display name"));
        }
    }
    if strict {
        validate_address(&a.address, field)?;
    }
    Ok(())
}

/// Validates a draft at the boundary. `strict` (send): addresses must be
/// strict and there must be a recipient. Always: no control characters in
/// any header value (TAB allowed in the subject), bounded sizes and counts,
/// well-formed Message-IDs, positive ids.
fn check_draft(d: &ComposeDraft, strict: bool) -> FfiResult<()> {
    validate::id("account_id", d.account_id)?;
    if let Some(id) = d.draft_id {
        validate::id("draft_id", id)?;
    }
    let n = d.to.len() + d.cc.len() + d.bcc.len();
    if n > MAX_RECIPIENTS || (strict && n == 0) {
        return Err(FfiError::invalid("recipients"));
    }
    for (list, field) in [(&d.to, "to"), (&d.cc, "cc"), (&d.bcc, "bcc")] {
        for a in list {
            check_address(a, strict, field)?;
        }
    }
    validate_header_text(&d.subject, "subject", MAX_SUBJECT_BYTES)?;
    if d.body.len() > MAX_BODY_BYTES || d.body.contains('\0') {
        return Err(FfiError::invalid("body"));
    }
    if let Some(html) = &d.html_body {
        if html.len() > MAX_BODY_BYTES || html.contains('\0') {
            return Err(FfiError::invalid("html_body"));
        }
    }
    if d.attachments.len() > MAX_ATTACHMENTS || d.attachments.iter().any(|a| a.id <= 0) {
        return Err(FfiError::invalid("attachments"));
    }
    for a in &d.attachments {
        if let Some(cid) = &a.content_id {
            if cid.is_empty()
                || cid.len() > 255
                || has_control(cid)
                || cid
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '<' | '>'))
            {
                return Err(FfiError::invalid("content_id"));
            }
        }
    }
    if let Some(irt) = &d.in_reply_to {
        validate_message_id(irt, "in_reply_to")?;
    }
    if d.references.len() > MAX_REFERENCES {
        return Err(FfiError::invalid("references"));
    }
    for r in &d.references {
        validate_message_id(r, "references")?;
    }
    Ok(())
}

/// A signature: at most 4 KiB, no control characters except newline and
/// TAB.
fn check_signature(s: &str) -> FfiResult<()> {
    if s.len() > MAX_SIGNATURE_BYTES || s.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(FfiError::invalid("signature"));
    }
    Ok(())
}

/// Truncates to at most `max` bytes at a character boundary.
fn cap_bytes(s: &str, max: usize) -> String {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.get(..end).unwrap_or("").to_owned()
}

// ---- building ----------------------------------------------------------------

/// The account's own address as the sender (strict, or refused).
fn sender(config: &AccountConfig) -> FfiResult<Mailbox> {
    validate_address(&config.email, "from")?;
    let name = config
        .display_name
        .as_deref()
        .filter(|n| !n.is_empty())
        .map(|n| validate_header_text(n, "from", MAX_NAME_BYTES).map(str::to_owned))
        .transpose()?;
    Ok(Mailbox {
        name,
        address: config.email.clone(),
    })
}

fn mailboxes(list: &[ComposeAddress], only_valid: bool) -> Vec<Mailbox> {
    list.iter()
        .filter(|a| !only_valid || validate_address(&a.address, "address").is_ok())
        .map(|a| Mailbox {
            name: a.name.clone().filter(|n| !n.trim().is_empty()),
            address: a.address.clone(),
        })
        .collect()
}

/// Loads staged attachments (metadata and bytes), enforcing the limits.
fn load_attachments(
    store: &Store,
    refs: &[AttachmentRef],
) -> FfiResult<Vec<(StagedAttachment, Vec<u8>)>> {
    let mut out = Vec::with_capacity(refs.len());
    let mut total = 0usize;
    for r in refs {
        let meta = store
            .staged_attachment(r.id)?
            .ok_or_else(|| FfiError::not_found("attachment"))?;
        let size = usize::try_from(meta.size).unwrap_or(usize::MAX);
        total = total.saturating_add(size);
        if size > MAX_ATTACHMENT_BYTES || total > MAX_TOTAL_ATTACHMENT_BYTES {
            return Err(FfiError::MessageTooLarge);
        }
        let data = BlobId::from_hex(&meta.blob).and_then(|id| store.blobs().get(&id))?;
        out.push((meta, data));
    }
    Ok(out)
}

fn outgoing(
    d: &ComposeDraft,
    from: Mailbox,
    attachments: Vec<(StagedAttachment, Vec<u8>)>,
    only_valid: bool,
) -> OutgoingMessage {
    OutgoingMessage {
        from: Some(from),
        to: mailboxes(&d.to, only_valid),
        cc: mailboxes(&d.cc, only_valid),
        bcc: mailboxes(&d.bcc, only_valid),
        reply_to: None,
        subject: d.subject.clone(),
        text_body: d.body.clone(),
        html_body: d
            .html_body
            .as_deref()
            .map(posthutch_mime::sanitize_compose_html),
        in_reply_to: d.in_reply_to.clone(),
        references: d.references.clone(),
        attachments: attachments
            .into_iter()
            .zip(d.attachments.iter())
            .map(|((m, data), req)| OutgoingAttachment {
                filename: m.filename,
                content_type: m.content_type,
                data,
                inline_cid: req.content_id.clone(),
            })
            .collect(),
    }
}

fn recipients_text(d: &ComposeDraft) -> String {
    d.to.iter()
        .chain(&d.cc)
        .map(|a| a.address.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The wire name of the account's Drafts / Sent mailbox: its SPECIAL-USE
/// mailbox, else the conventional name (ADR-0038).
pub(crate) fn role_mailbox(
    store: &Store,
    account_id: i64,
    role: &str,
    fallback: &str,
) -> FfiResult<String> {
    let boxes = store.mailboxes(account_id)?;
    Ok(boxes
        .iter()
        .find(|m| {
            m.special_use
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(role))
        })
        .map_or_else(|| fallback.to_owned(), |m| m.name.clone()))
}

/// The local folder `name` of a POP3 account.
fn local_folder(store: &Store, account_id: i64, name: &str) -> FfiResult<i64> {
    let ids = store.ensure_local_folders(account_id)?;
    posthutch_store::LOCAL_FOLDERS
        .iter()
        .zip(ids)
        .find(|((n, _), _)| *n == name)
        .map(|(_, id)| id)
        .ok_or(FfiError::Internal)
}

/// Removes a draft's filed copy: a not-yet-uploaded IMAP copy is simply
/// withdrawn; an uploaded one is removed by its (exact) Message-ID; a local
/// copy is deleted. Returns the mailbox ids that changed.
fn remove_copy(
    store: &mut Store,
    account_id: i64,
    kind: StoreKind,
    row: &DraftRow,
) -> FfiResult<Vec<i64>> {
    let Some(old) = row.message_id.as_deref() else {
        return Ok(Vec::new());
    };
    match kind {
        StoreKind::Imap => {
            if !store.cancel_unstarted_append(account_id, old)? {
                let mailbox = role_mailbox(store, account_id, "\\Drafts", "Drafts")?;
                posthutch_imap::queue::enqueue(
                    store,
                    account_id,
                    &Action::DeleteByMessageId {
                        mailbox,
                        message_ids: vec![old.to_owned()],
                    },
                )?;
            }
            let boxes = store
                .mailboxes(account_id)?
                .iter()
                .filter(|m| {
                    m.special_use
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case("\\Drafts"))
                })
                .map(|m| m.id)
                .collect();
            Ok(boxes)
        }
        StoreKind::Pop3 => {
            let drafts = local_folder(store, account_id, "Drafts")?;
            store.remove_local_by_message_id(drafts, old)?;
            Ok(vec![drafts])
        }
    }
}

/// Files a fresh copy of the draft in the Drafts mailbox, replacing the
/// previous one. Best effort for what cannot be rendered yet (no valid
/// sender): the typed draft is the source of truth. Returns the mailbox
/// ids that changed.
fn file_copy(
    store: &mut Store,
    config: &AccountConfig,
    kind: StoreKind,
    d: &ComposeDraft,
    row: &DraftRow,
    now: i64,
) -> FfiResult<Vec<i64>> {
    let Ok(from) = sender(config) else {
        return Ok(Vec::new());
    };
    let attachments = load_attachments(store, &d.attachments)?;
    let msg = outgoing(d, from.clone(), attachments, true);
    let mid = smtp_compose::new_message_id(&from.address)?;
    let Ok(composed) = smtp_compose::build_draft(&msg, now, &mid) else {
        return Ok(Vec::new());
    };
    let flags = MessageFlags {
        seen: true,
        draft: true,
        ..MessageFlags::default()
    };
    let account_id = row.account_id;
    match kind {
        StoreKind::Imap => {
            let mut changed = remove_copy(store, account_id, kind, row)?;
            let mailbox = role_mailbox(store, account_id, "\\Drafts", "Drafts")?;
            let blob = store.blobs().put(&composed.raw)?;
            let action_id = posthutch_imap::queue::enqueue(
                store,
                account_id,
                &Action::Append {
                    mailbox: mailbox.clone(),
                    blob: blob.as_str().to_owned(),
                    flags,
                    message_id: Some(mid.clone()),
                },
            )?;
            store.draft_set_copy(row.id, Some(&mid), Some(action_id))?;
            if let Some(m) = store.mailbox_by_name(account_id, &mailbox)? {
                changed.push(m.id);
            }
            Ok(changed)
        }
        StoreKind::Pop3 => {
            let drafts = local_folder(store, account_id, "Drafts")?;
            let recipients = recipients_text(d);
            store.replace_local_copy(
                row.message_id.as_deref(),
                &NewMessage {
                    mailbox_id: drafts,
                    message_id: Some(&mid),
                    subject: Some(&d.subject),
                    from_name: from.name.as_deref(),
                    from_addr: Some(&from.address),
                    date: Some(now),
                    flags,
                    body: Some(&composed.raw),
                    recipients_fts: Some(&recipients),
                    body_fts: Some(&d.body),
                    ..NewMessage::default()
                },
            )?;
            store.draft_set_copy(row.id, Some(&mid), None)?;
            Ok(vec![drafts])
        }
    }
}

fn account_kind(store: &Store, account_id: i64) -> FfiResult<StoreKind> {
    Ok(store
        .account(account_id)?
        .ok_or_else(|| FfiError::not_found("account"))?
        .kind)
}

// ---- drafts ------------------------------------------------------------------

/// Saves (creates or updates) a draft and files its copy in Drafts.
/// Returns the canonical saved draft (with `draft_id`).
pub(crate) fn save_draft(inner: &Inner, d: &ComposeDraft) -> FfiResult<ComposeDraft> {
    check_draft(d, false)?;
    let config = inner.account_config(d.account_id)?;
    let now = now();
    let mut store = lock(&inner.store);
    let kind = account_kind(&store, d.account_id)?;
    for a in &d.attachments {
        store
            .staged_attachment(a.id)?
            .ok_or_else(|| FfiError::not_found("attachment"))?;
    }
    let payload = to_payload(d);
    // An unchanged autosave does not upload another copy.
    let unchanged = d
        .draft_id
        .and_then(|id| store.draft_get(id).ok().flatten())
        .is_some_and(|r| {
            r.account_id == d.account_id
                && !r.being_sent
                && r.payload == payload
                && r.message_id.is_some()
        });
    let id = store.draft_upsert(d.account_id, d.draft_id, &payload, now)?;
    let row = store.draft_get(id)?.ok_or(FfiError::Internal)?;
    let changed = if unchanged {
        Vec::new()
    } else {
        file_copy(&mut store, &config, kind, d, &row, now)?
    };
    let row = store.draft_get(id)?.ok_or(FfiError::Internal)?;
    let saved = from_row(&store, &row)?;
    drop(store);
    inner.emit_messages_changed(&changed);
    inner.emit(CoreEvent::MailboxesChanged {
        account_id: d.account_id,
    });
    inner.emit(CoreEvent::OutboxChanged {
        account_id: d.account_id,
    });
    Ok(saved)
}

/// Reopens a saved draft (not one that is being sent).
pub(crate) fn open_draft(inner: &Inner, draft_id: i64) -> FfiResult<ComposeDraft> {
    let draft_id = validate::id("draft_id", draft_id)?;
    let store = lock(&inner.store);
    let row = store
        .draft_get(draft_id)?
        .filter(|r| !r.being_sent)
        .ok_or_else(|| FfiError::not_found("draft"))?;
    from_row(&store, &row)
}

/// The editable drafts of an account, newest first.
pub(crate) fn list_drafts(inner: &Inner, account_id: i64) -> FfiResult<Vec<DraftSummary>> {
    let account_id = validate::id("account_id", account_id)?;
    let store = lock(&inner.store);
    account_kind(&store, account_id)?;
    Ok(store
        .drafts(account_id)?
        .iter()
        .filter_map(|r| from_row(&store, r).ok().map(|d| (r, d)))
        .map(|(r, d)| DraftSummary {
            draft_id: r.id,
            account_id,
            subject: validate::display_text(&d.subject, validate::MAX_SUBJECT_CHARS),
            recipients: validate::display_text(&recipients_text(&d), validate::MAX_NAME_CHARS),
            updated_at: r.updated_at,
        })
        .collect())
}

/// Deletes a draft and its filed copy. Refused while it is being sent.
pub(crate) fn discard_draft(inner: &Inner, draft_id: i64) -> FfiResult<()> {
    let draft_id = validate::id("draft_id", draft_id)?;
    let mut store = lock(&inner.store);
    let row = store
        .draft_get(draft_id)?
        .ok_or_else(|| FfiError::not_found("draft"))?;
    if row.being_sent {
        return Err(FfiError::invalid("draft_id (being sent)"));
    }
    let kind = account_kind(&store, row.account_id)?;
    let changed = remove_copy(&mut store, row.account_id, kind, &row)?;
    store.draft_delete(draft_id)?;
    drop(store);
    inner.emit_messages_changed(&changed);
    inner.emit(CoreEvent::MailboxesChanged {
        account_id: row.account_id,
    });
    inner.emit(CoreEvent::OutboxChanged {
        account_id: row.account_id,
    });
    Ok(())
}

/// The saved draft whose filed copy is this message row, if any (opening a
/// message in the Drafts mailbox).
pub(crate) fn draft_for_message(inner: &Inner, message_id: i64) -> FfiResult<Option<i64>> {
    let message_id = validate::id("message_id", message_id)?;
    let store = lock(&inner.store);
    let d = store
        .message_detail(message_id)?
        .ok_or_else(|| FfiError::not_found("message"))?;
    match d.message_id {
        Some(mid) => Ok(store.draft_by_message_id(d.account_id, &mid)?.filter(|id| {
            store
                .draft_get(*id)
                .ok()
                .flatten()
                .is_some_and(|r| !r.being_sent)
        })),
        None => Ok(None),
    }
}

/// Removes the drafts whose send completed, with their filed copies. Run by
/// the sender after each outbox pass (idempotent).
pub(crate) fn finish_sent_drafts(store: &mut Store, account_id: i64) -> FfiResult<Vec<i64>> {
    let kind = account_kind(store, account_id)?;
    let mut changed = Vec::new();
    for row in store.drafts_sent(account_id)? {
        changed.extend(remove_copy(store, account_id, kind, &row)?);
        store.draft_delete(row.id)?;
    }
    Ok(changed)
}

// ---- attachments -------------------------------------------------------------

/// Stages bytes the user picked. The name goes through the received-mail
/// attachment-name sanitiser (separators, controls, bidi overrides removed,
/// length capped); the MIME type must be a plain `type/subtype` token.
pub(crate) fn stage_attachment(
    inner: &Inner,
    filename: &str,
    content_type: &str,
    data: &[u8],
) -> FfiResult<AttachmentRef> {
    if data.len() > MAX_ATTACHMENT_BYTES {
        return Err(FfiError::MessageTooLarge);
    }
    let name = clean_filename(filename).ok_or_else(|| FfiError::invalid("filename"))?;
    let ct = content_type.to_ascii_lowercase();
    validate_content_type(&ct).map_err(|_| FfiError::invalid("content_type"))?;
    let a = lock(&inner.store).stage_attachment(&name, &ct, data, now())?;
    Ok(attachment_ref(&a))
}

fn clean_filename(raw: &str) -> Option<String> {
    let name = posthutch_mime::sanitize_filename(raw)?;
    let name = cap_bytes(&name, MAX_FILENAME_BYTES);
    // The sanitiser removes every control and separator; the composer's own
    // rule is the final check.
    validate_header_text(&name, "filename", MAX_FILENAME_BYTES)
        .ok()
        .filter(|n| !n.is_empty() && !n.contains(['/', '\\']))
        .map(str::to_owned)
}

/// Stages a received attachment (or, with `whole_message`, the message
/// itself as `message/rfc822`) for forwarding. A hostile content type
/// becomes `application/octet-stream`.
fn stage_received(
    store: &Store,
    name: Option<&str>,
    content_type: &str,
    data: &[u8],
    now: i64,
) -> FfiResult<AttachmentRef> {
    if data.len() > MAX_ATTACHMENT_BYTES {
        return Err(FfiError::MessageTooLarge);
    }
    let name = name
        .and_then(clean_filename)
        .unwrap_or_else(|| "attachment".to_owned());
    let ct = content_type.to_ascii_lowercase();
    let ct = if validate_content_type(&ct).is_ok() {
        ct
    } else {
        "application/octet-stream".to_owned()
    };
    Ok(attachment_ref(
        &store.stage_attachment(&name, &ct, data, now)?,
    ))
}

// ---- signatures and preferences ------------------------------------------------

pub(crate) fn set_signature(inner: &Inner, account_id: i64, body: Option<&str>) -> FfiResult<()> {
    let account_id = validate::id("account_id", account_id)?;
    let body = body.filter(|b| !b.trim().is_empty());
    if let Some(b) = body {
        check_signature(b)?;
    }
    let store = lock(&inner.store);
    account_kind(&store, account_id)?;
    store.set_signature(account_id, body, now())?;
    Ok(())
}

pub(crate) fn signature(inner: &Inner, account_id: i64) -> FfiResult<Option<String>> {
    let account_id = validate::id("account_id", account_id)?;
    let store = lock(&inner.store);
    account_kind(&store, account_id)?;
    // Re-validated on the way out (a tampered row is dropped).
    Ok(store
        .signature(account_id)?
        .filter(|s| check_signature(s).is_ok()))
}

fn signature_block(store: &Store, account_id: i64) -> String {
    store
        .signature(account_id)
        .ok()
        .flatten()
        .filter(|s| check_signature(s).is_ok())
        .map_or_else(String::new, |s| format!("\n\n-- \n{s}"))
}

pub(crate) fn send_undo_secs(store: &Store) -> u32 {
    store
        .preference(PREF_SEND_UNDO)
        .ok()
        .flatten()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| *v <= SEND_UNDO_MAX_SECS)
        .unwrap_or(SEND_UNDO_DEFAULT_SECS)
}

pub(crate) fn set_send_undo_secs(inner: &Inner, secs: u32) -> FfiResult<()> {
    if secs > SEND_UNDO_MAX_SECS {
        return Err(FfiError::invalid("send_undo_secs"));
    }
    lock(&inner.store).set_preference(PREF_SEND_UNDO, &secs.to_string())?;
    Ok(())
}

pub(crate) fn set_pine_purist(inner: &Inner, on: bool) -> FfiResult<()> {
    lock(&inner.store).set_preference(PREF_PURIST, if on { "1" } else { "0" })?;
    Ok(())
}

pub(crate) fn policy() -> CorePolicy {
    let u = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    CorePolicy {
        undo_depth: u(MAX_UNDO_DEPTH),
        confirm_above: u(CONFIRM_ABOVE),
        undo_hold_secs: u32::try_from(UNDO_HOLD_SECS).unwrap_or(0),
        send_undo_default_secs: SEND_UNDO_DEFAULT_SECS,
        send_undo_max_secs: SEND_UNDO_MAX_SECS,
        max_attachment_bytes: MAX_ATTACHMENT_BYTES as u64,
        max_total_attachment_bytes: MAX_TOTAL_ATTACHMENT_BYTES as u64,
        max_recipients: u(MAX_RECIPIENTS),
        max_signature_bytes: u(MAX_SIGNATURE_BYTES),
    }
}

// ---- new, reply, forward ---------------------------------------------------------

fn empty_draft(account_id: i64) -> ComposeDraft {
    ComposeDraft {
        account_id,
        draft_id: None,
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: String::new(),
        body: String::new(),
        html_body: None,
        attachments: Vec::new(),
        in_reply_to: None,
        references: Vec::new(),
    }
}

/// A blank draft with the account's signature.
pub(crate) fn new_draft(inner: &Inner, account_id: i64) -> FfiResult<ComposeDraft> {
    let account_id = validate::id("account_id", account_id)?;
    let store = lock(&inner.store);
    account_kind(&store, account_id)?;
    let mut d = empty_draft(account_id);
    d.body = signature_block(&store, account_id);
    Ok(d)
}

/// A received address made safe for a draft: strict addresses only, names
/// stripped of controls/bidi overrides and capped.
fn draft_address(a: &Address) -> Option<ComposeAddress> {
    validate_address(&a.address, "address").ok()?;
    let name = a
        .name
        .as_deref()
        .map(|n| cap_bytes(&validate::display_text(n, MAX_NAME_BYTES), MAX_NAME_BYTES))
        .filter(|n| !n.is_empty());
    Some(ComposeAddress {
        name,
        address: a.address.clone(),
    })
}

fn push_unique(out: &mut Vec<ComposeAddress>, a: ComposeAddress, me: &str, seen: &mut Vec<String>) {
    let key = a.address.to_ascii_lowercase();
    if key != me && !seen.contains(&key) && out.len() < MAX_RECIPIENTS {
        seen.push(key);
        out.push(a);
    }
}

/// `prefix` + the subject with existing `Re:`/`Fwd:` prefixes removed,
/// hardened and capped.
fn prefixed_subject(prefix: &str, subject: Option<&str>) -> String {
    let mut s = validate::display_text(subject.unwrap_or(""), MAX_SUBJECT_BYTES);
    loop {
        let lower = s.to_ascii_lowercase();
        let cut = ["re:", "fwd:", "fw:"]
            .iter()
            .find(|p| lower.starts_with(*p))
            .map(|p| p.len());
        match cut {
            Some(n) => s = s.get(n..).unwrap_or("").trim_start().to_owned(),
            None => break,
        }
    }
    cap_bytes(&format!("{prefix}{s}"), MAX_SUBJECT_BYTES)
}

/// Plain text of a received message for quoting: no NUL or controls other
/// than newline/TAB, LF line endings, capped.
fn quotable(p: &ParsedMessage) -> String {
    let text = p.text_body.as_deref().unwrap_or("");
    let text = cap_bytes(text, MAX_QUOTE_BYTES).replace("\r\n", "\n");
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

fn who(a: Option<&Address>) -> String {
    a.map_or_else(String::new, |a| {
        let addr = validate::display_text(&a.address, MAX_ADDRESS_BYTES);
        match a
            .name
            .as_deref()
            .map(|n| validate::display_text(n, MAX_NAME_BYTES))
        {
            Some(n) if !n.is_empty() => format!("{n} <{addr}>"),
            _ => addr,
        }
    })
}

fn parse_body(
    inner: &Inner,
    message_id: i64,
) -> FfiResult<(posthutch_store::MessageDetail, Vec<u8>, ParsedMessage)> {
    let message_id = validate::id("message_id", message_id)?;
    let (detail, raw) = {
        let store = lock(&inner.store);
        let detail = store
            .message_detail(message_id)?
            .ok_or_else(|| FfiError::not_found("message"))?;
        let raw = store
            .load_body(message_id)?
            .ok_or(FfiError::BodyUnavailable)?;
        (detail, raw)
    };
    let parsed = posthutch_mime::parse(&raw, &ParseOptions::default()).map_err(|e| match e {
        posthutch_mime::MimeError::MessageTooLarge { .. } => FfiError::MessageTooLarge,
        _ => FfiError::failed(FailureKind::Protocol),
    })?;
    Ok((detail, raw, parsed))
}

/// A reply to a cached message (download it first with `message_body`).
/// Recipients come from `Reply-To` (else `From`); with `reply_all`, the
/// original To and Cc join as Cc, minus the account's own address. Only
/// strictly valid addresses are taken from the received headers.
pub(crate) fn reply_draft(
    inner: &Inner,
    message_id: i64,
    reply_all: bool,
) -> FfiResult<ComposeDraft> {
    let (detail, _, p) = parse_body(inner, message_id)?;
    let config = inner.account_config(detail.account_id)?;
    let me = config.email.to_ascii_lowercase();
    let env = &p.envelope;
    let mut seen = Vec::new();
    let mut to = Vec::new();
    let primary = if env.reply_to.is_empty() {
        &env.from
    } else {
        &env.reply_to
    };
    for a in primary.iter().filter_map(draft_address) {
        push_unique(&mut to, a, &me, &mut seen);
    }
    if to.is_empty() {
        // Replying to one's own message: keep the original recipients.
        for a in env.to.iter().filter_map(draft_address) {
            push_unique(&mut to, a, "", &mut seen);
        }
    }
    let mut cc = Vec::new();
    if reply_all {
        for a in env.to.iter().chain(&env.cc).filter_map(draft_address) {
            push_unique(&mut cc, a, &me, &mut seen);
        }
    }
    let in_reply_to = env
        .message_id
        .clone()
        .filter(|m| validate_message_id(m, "id").is_ok());
    let mut references: Vec<String> = env
        .references
        .iter()
        .filter(|r| validate_message_id(r, "id").is_ok())
        .cloned()
        .collect();
    if let Some(m) = &in_reply_to {
        if !references.contains(m) {
            references.push(m.clone());
        }
    }
    let skip = references.len().saturating_sub(MAX_REFERENCES);
    let references = references.into_iter().skip(skip).collect();
    let quoted: String = quotable(&p)
        .lines()
        .map(|l| {
            if l.starts_with('>') {
                format!(">{l}\n")
            } else {
                format!("> {l}\n")
            }
        })
        .collect();
    let store = lock(&inner.store);
    let body = format!(
        "\n\n{} wrote:\n{quoted}{}",
        who(env.from.first()),
        signature_block(&store, detail.account_id)
    );
    Ok(ComposeDraft {
        to,
        cc,
        subject: prefixed_subject("Re: ", env.subject.as_deref()),
        body: cap_bytes(&body, MAX_BODY_BYTES),
        in_reply_to,
        references,
        ..empty_draft(detail.account_id)
    })
}

/// A forward of a cached message: inline (text quoted, attachments staged
/// again) or as one `message/rfc822` attachment.
pub(crate) fn forward_draft(
    inner: &Inner,
    message_id: i64,
    as_attachment: bool,
) -> FfiResult<ComposeDraft> {
    let (detail, raw, p) = parse_body(inner, message_id)?;
    let env = &p.envelope;
    let now = now();
    let store = lock(&inner.store);
    let subject = prefixed_subject("Fwd: ", env.subject.as_deref());
    let mut attachments = Vec::new();
    let mut body = String::from("\n\n");
    if as_attachment {
        let name = format!(
            "{}.eml",
            cap_bytes(
                &validate::display_text(env.subject.as_deref().unwrap_or("message"), 80),
                80
            )
        );
        attachments.push(stage_received(
            &store,
            Some(&name),
            "message/rfc822",
            &raw,
            now,
        )?);
    } else {
        let list = |v: &[Address]| {
            v.iter()
                .map(|a| who(Some(a)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        body = format!(
            "\n\n---------- Forwarded message ----------\nFrom: {}\nSubject: {}\nTo: {}\n\n{}",
            list(&env.from),
            validate::display_text(env.subject.as_deref().unwrap_or(""), MAX_SUBJECT_BYTES),
            list(&env.to),
            quotable(&p)
        );
        let mut total = 0usize;
        for a in p.downloadable().take(MAX_ATTACHMENTS) {
            total = total.saturating_add(a.data.len());
            if total > MAX_TOTAL_ATTACHMENT_BYTES {
                return Err(FfiError::MessageTooLarge);
            }
            attachments.push(stage_received(
                &store,
                a.filename.as_deref(),
                &a.content_type,
                &a.data,
                now,
            )?);
        }
    }
    body.push_str(&signature_block(&store, detail.account_id));
    Ok(ComposeDraft {
        subject,
        body: cap_bytes(&body, MAX_BODY_BYTES),
        attachments,
        ..empty_draft(detail.account_id)
    })
}

// ---- send ------------------------------------------------------------------------

/// Validates, builds, and queues a message with the send-undo hold. Nothing
/// touches the network here; the account's sender starts the first attempt
/// when the hold ends.
pub(crate) fn send_message(inner: &Arc<Inner>, d: &ComposeDraft) -> FfiResult<SendReceipt> {
    check_draft(d, true)?;
    let account_id = d.account_id;
    let config = inner.account_config(account_id)?;
    if config.smtp.is_none() {
        return Err(FfiError::invalid("smtp"));
    }
    if inner.secrets.get(&password_id(account_id)?)?.is_none() {
        return Err(FfiError::failed(FailureKind::MissingPassword));
    }
    let from = sender(&config)?;
    let now = now();
    // Build without holding the store lock (attachments can be large).
    let attachments = load_attachments(&lock(&inner.store), &d.attachments)?;
    let msg = outgoing(d, from, attachments, false);
    let composed = smtp_compose::build(&msg, now)?;
    if composed.raw.len() > posthutch_smtp::Limits::default().max_message_bytes {
        return Err(FfiError::MessageTooLarge);
    }
    let mut store = lock(&inner.store);
    let draft_id = store.draft_upsert(account_id, d.draft_id, &to_payload(d), now)?;
    let delay = send_undo_secs(&store);
    let send_at = SendUndoPolicy::new(delay).not_before(now);
    let outbox_id = store.outbox_enqueue_for_draft(
        &NewOutboxMessage {
            account_id,
            message_id: &composed.message_id,
            raw: &composed.raw,
            envelope_from: &composed.envelope_from,
            recipients: &composed.recipients,
            now,
        },
        send_at,
        Some(draft_id),
    )?;
    // Completion learns who the user writes to. Best effort: the message is
    // already queued, so a failure here must not report the send as failed.
    let typed: Vec<(&str, Option<&str>)> =
        d.to.iter()
            .chain(&d.cc)
            .chain(&d.bcc)
            .map(|a| (a.address.as_str(), a.name.as_deref()))
            .collect();
    let _ = store.record_sent_contacts(account_id, &typed, now);
    drop(store);
    let undo_token = (delay > 0).then(|| {
        lock(&inner.undo).push(UndoRecord::Send {
            account_id,
            outbox_id,
        })
    });
    crate::sender::wake(inner, account_id);
    inner.emit(CoreEvent::MailboxesChanged { account_id });
    inner.emit(CoreEvent::OutboxChanged { account_id });
    Ok(SendReceipt {
        outbox_id,
        draft_id,
        send_at,
        undo_token,
    })
}

/// Withdraws a queued message before its first attempt (send-undo).
/// Returns `false` once an attempt started: from then on it may be on the
/// wire and cannot be recalled.
pub(crate) fn cancel_send(inner: &Arc<Inner>, outbox_id: i64) -> FfiResult<bool> {
    let outbox_id = validate::id("outbox_id", outbox_id)?;
    let store = lock(&inner.store);
    let Some(row) = store.outbox_get(outbox_id)? else {
        return Ok(false);
    };
    let withdrawn = store.outbox_cancel_unsent(outbox_id)?;
    drop(store);
    if withdrawn {
        lock(&inner.undo)
            .retain(|r| !matches!(r, UndoRecord::Send { outbox_id: o, .. } if *o == outbox_id));
        inner.emit(CoreEvent::MailboxesChanged {
            account_id: row.account_id,
        });
        inner.emit(CoreEvent::OutboxChanged {
            account_id: row.account_id,
        });
    }
    Ok(withdrawn)
}

/// The outbox of an account, oldest first.
pub(crate) fn outbox(inner: &Inner, account_id: i64) -> FfiResult<Vec<OutboxEntry>> {
    let account_id = validate::id("account_id", account_id)?;
    let store = lock(&inner.store);
    account_kind(&store, account_id)?;
    let last = lock(&inner.send_failures).get(&account_id).cloned();
    let mut out = Vec::new();
    let recent = now().saturating_sub(SENT_SHOWN_SECS);
    for r in store.outbox_rows(account_id)? {
        // Sent rows are kept for dedup but listed only for a day.
        if r.state == Row::Sent && r.sent_at.unwrap_or(0) < recent {
            continue;
        }
        // Our own composed message: only its header block is parsed, for
        // the subject.
        let subject = BlobId::from_hex(&r.blob)
            .and_then(|id| store.blobs().get(&id))
            .ok()
            .and_then(|raw| {
                let end = raw
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .map_or(raw.len().min(MAX_OUTBOX_HEADER), |p| p + 4);
                let head = raw.get(..end.min(MAX_OUTBOX_HEADER))?;
                posthutch_mime::parse(head, &ParseOptions::default()).ok()
            })
            .and_then(|p| p.envelope.subject)
            .map(|s| validate::display_text(&s, validate::MAX_SUBJECT_CHARS))
            .unwrap_or_default();
        let state = match r.state {
            Row::Queued => OutboxState::Queued,
            Row::Sending => OutboxState::Sending,
            Row::Sent => OutboxState::Sent,
            Row::Failed => OutboxState::Failed,
        };
        let failure = match state {
            OutboxState::Failed => Some(FailureKind::Refused),
            OutboxState::Queued if r.attempts > 0 => {
                Some(last.clone().unwrap_or(FailureKind::Network))
            }
            _ => None,
        };
        out.push(OutboxEntry {
            id: r.id,
            account_id,
            subject,
            recipient_count: u32::try_from(r.recipients.len()).unwrap_or(u32::MAX),
            state,
            attempts: u32::try_from(r.attempts).unwrap_or(u32::MAX),
            next_attempt_at: r.next_attempt_at,
            created_at: r.created_at,
            sent_at: r.sent_at,
            failure,
        });
    }
    Ok(out)
}

/// "Retry now" for rows waiting after a failure (never shortens a hold).
pub(crate) fn retry_outbox(inner: &Arc<Inner>, account_id: i64) -> FfiResult<()> {
    let account_id = validate::id("account_id", account_id)?;
    {
        let store = lock(&inner.store);
        account_kind(&store, account_id)?;
        store.outbox_retry_now(account_id, now())?;
    }
    lock(&inner.send_failures).remove(&account_id);
    crate::sender::wake(inner, account_id);
    inner.emit(CoreEvent::OutboxChanged { account_id });
    Ok(())
}

/// Completion candidates (ADR-0048). Stored contacts come partly from server
/// data, so each one is re-checked: strict address, cleaned display name.
pub(crate) fn known_addresses(
    inner: &Inner,
    account_id: i64,
    prefix: &str,
    limit: u32,
) -> FfiResult<Vec<ComposeAddress>> {
    const MAX_RESULTS: u32 = 50;
    let account_id = validate::id("account_id", account_id)?;
    if prefix.len() > MAX_ADDRESS_BYTES || has_control(prefix) {
        return Err(FfiError::invalid("prefix"));
    }
    let prefix = prefix.trim();
    let limit = limit.min(MAX_RESULTS);
    if prefix.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let store = lock(&inner.store);
    account_kind(&store, account_id)?;
    // Ask for a few more so rows dropped below still leave `limit`.
    let rows = store.contacts_matching(account_id, prefix, (limit * 2) as usize)?;
    drop(store);
    Ok(rows
        .into_iter()
        .filter(|c| validate_address(&c.address, "address").is_ok())
        .map(|c| ComposeAddress {
            // Fits `check_address` when the user picks it for a draft.
            name: validate::display_opt(c.name.as_deref(), validate::MAX_NAME_CHARS)
                .map(|n| cap_bytes(&n, MAX_NAME_BYTES)),
            address: c.address,
        })
        .take(limit as usize)
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::semicolon_if_nothing_returned
    )]
    use super::*;

    fn draft() -> ComposeDraft {
        ComposeDraft {
            to: vec![ComposeAddress {
                name: Some("Bob".into()),
                address: "bob@example.org".into(),
            }],
            subject: "Hi".into(),
            body: "Hello".into(),
            ..empty_draft(1)
        }
    }

    #[test]
    fn boundary_rejects_injection_and_oversize() {
        assert!(check_draft(&draft(), true).is_ok());
        let bad = |f: &dyn Fn(&mut ComposeDraft)| {
            let mut d = draft();
            f(&mut d);
            (
                check_draft(&d, true).is_err(),
                check_draft(&d, false).is_err(),
            )
        };
        // Rejected even in a saved draft.
        for f in [
            &(|d: &mut ComposeDraft| d.subject = "a\r\nBcc: x@evil.example".into())
                as &dyn Fn(&mut ComposeDraft),
            &|d| d.subject = "a\nb".into(),
            &|d| d.subject = "a\0b".into(),
            &|d| d.subject = "x".repeat(999),
            &|d| d.to[0].name = Some("Bob\r\nX-Evil: 1".into()),
            &|d| d.to[0].address = "bob@example.org\r\nRCPT TO:<x@evil>".into(),
            &|d| {
                d.bcc.push(ComposeAddress {
                    name: None,
                    address: "a@b\0".into(),
                })
            },
            &|d| d.body = "a\0b".into(),
            &|d| d.body = "x".repeat(MAX_BODY_BYTES + 1),
            &|d| d.in_reply_to = Some("a@b>\r\nX: y".into()),
            &|d| d.references = vec!["<a@b>".into()],
            &|d| d.references = vec!["a@b".into(); MAX_REFERENCES + 1],
            &|d| {
                d.attachments.push(AttachmentRef {
                    id: 0,
                    filename: String::new(),
                    content_type: String::new(),
                    size: 0,
                    content_id: None,
                })
            },
            &|d| d.to = vec![d.to[0].clone(); MAX_RECIPIENTS + 1],
            &|d| d.draft_id = Some(-1),
        ] {
            assert_eq!(bad(f), (true, true));
        }
        // Only refused on send: half-typed addresses and no recipients.
        for f in [
            &(|d: &mut ComposeDraft| d.to[0].address = "bob@".into()) as &dyn Fn(&mut ComposeDraft),
            &|d| d.to[0].address = "\"quoted\"@example.org".into(),
            &|d| d.to.clear(),
        ] {
            assert_eq!(bad(f), (true, false));
        }
        assert!(check_signature("Me\n\tExample").is_ok());
        assert!(check_signature("a\rb").is_err());
        assert!(check_signature(&"x".repeat(MAX_SIGNATURE_BYTES + 1)).is_err());
    }

    #[test]
    fn filenames_are_sanitised_and_capped() {
        assert_eq!(
            clean_filename("../../etc/passwd").as_deref(),
            Some("etcpasswd")
        );
        assert_eq!(
            clean_filename("invoice\u{202E}fdp.exe").as_deref(),
            Some("invoicefdp.exe")
        );
        assert_eq!(clean_filename("a\r\nb.txt").as_deref(), Some("ab.txt"));
        assert_eq!(clean_filename("..."), None);
        let long = "é".repeat(300);
        let c = clean_filename(&long).unwrap();
        assert!(c.len() <= MAX_FILENAME_BYTES);
    }

    #[test]
    fn subjects_are_prefixed_once_and_hardened() {
        assert_eq!(prefixed_subject("Re: ", Some("RE: re: Fwd: hi")), "Re: hi");
        assert_eq!(prefixed_subject("Fwd: ", None), "Fwd: ");
        let s = prefixed_subject("Re: ", Some("a\r\nBcc: x@y\u{202E}"));
        assert!(
            validate_header_text(&s, "subject", MAX_SUBJECT_BYTES).is_ok(),
            "{s:?}"
        );
        assert!(!s.contains('\u{202E}'));
    }
}
