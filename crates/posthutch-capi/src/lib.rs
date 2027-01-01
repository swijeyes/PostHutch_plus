//! C ABI exposing `posthutch-ffi` to non-Swift native shells (Qt/C++).
//!
//! Matches the header at `apps/qt/include/posthutch_capi.h`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod dto;

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use posthutch_ffi as ffi;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;
use tokio::runtime::Runtime;

use crate::dto::{
    AccountConfigDto, AccountInfoDto, ActionOutcomeDto, BodyScrollerDto, ComposeDraftDto,
    CoreEventDto, FilterRuleDto, KeymapEntryDto, MailboxInfoDto, MessageActionDto, MessageBodyDto,
    MessageSummaryDto, OutboxEntryDto, SearchHitDto, SearchScopeDto, SendReceiptDto,
    SmartMailboxInfoDto, SmartMailboxKindIn, SortOrderDto, SyncStatusDto, UndoOutcomeDto,
};

/// Callback invoked on background threads when the Rust core emits a `CoreEvent` (JSON string).
pub type XmailEventCallback = Option<unsafe extern "C" fn(*const c_char, *mut c_void)>;

struct CallbackTarget {
    callback: unsafe extern "C" fn(*const c_char, *mut c_void),
    user_data: *mut c_void,
}

// SAFETY: The C caller of `posthutch_core_open` must provide a `user_data` pointer
// that is safe to send and share across threads and remains valid until
// `posthutch_core_close` returns. `CallbackState` clears the target under a mutex
// before `posthutch_core_close` returns.
unsafe impl Send for CallbackTarget {}
// SAFETY: See `impl Send for CallbackTarget`.
unsafe impl Sync for CallbackTarget {}

struct CallbackState {
    target: Mutex<Option<CallbackTarget>>,
}

struct CapiObserver {
    state: Arc<CallbackState>,
}

impl ffi::CoreObserver for CapiObserver {
    fn on_event(&self, event: ffi::CoreEvent) {
        let Ok(json) = serde_json::to_string(&CoreEventDto::from(event)) else {
            return;
        };
        let Ok(cstr) = CString::new(json) else {
            return;
        };
        let guard = self
            .state
            .target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(target) = guard.as_ref() {
            // SAFETY: `cstr` is a valid NUL-terminated UTF-8 string alive for
            // the duration of this call; `target.user_data` is kept valid by
            // the caller until `posthutch_core_close` clears `self.state.target`
            // under this same mutex.
            unsafe {
                (target.callback)(cstr.as_ptr(), target.user_data);
            }
        }
    }
}

/// Opaque handle returned by [`posthutch_core_open`] and freed by [`posthutch_core_close`].
pub struct PosthutchCoreHandle {
    core: Arc<ffi::PosthutchCore>,
    runtime: Runtime,
    callback_state: Arc<CallbackState>,
}

impl std::fmt::Debug for PosthutchCoreHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PosthutchCoreHandle")
            .finish_non_exhaustive()
    }
}

fn cstring_lossy(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| {
        let cleaned = s.replace('\0', "?");
        CString::new(cleaned).unwrap_or_default()
    })
}

fn write_cstring(slot: *mut *mut c_char, value: &str) {
    if !slot.is_null() {
        let cstr = cstring_lossy(value);
        // SAFETY: `slot` was checked non-null; the caller must provide a valid
        // writable pointer for the out parameter and free the result with
        // `posthutch_string_free`.
        unsafe {
            *slot = cstr.into_raw();
        }
    }
}

fn write_opt_cstring(slot: *mut *mut c_char, value: Option<&str>) {
    if !slot.is_null() {
        let ptr = value.map_or(ptr::null_mut(), |s| cstring_lossy(s).into_raw());
        // SAFETY: `slot` was checked non-null; the caller must provide a valid
        // writable pointer for the out parameter and free any non-null result
        // with `posthutch_string_free`.
        unsafe {
            *slot = ptr;
        }
    }
}

fn write_bytes(out_data: *mut *mut u8, out_len: *mut usize, data: Vec<u8>) {
    let (ptr, len) = if data.is_empty() {
        (ptr::null_mut(), 0)
    } else {
        let boxed = data.into_boxed_slice();
        let len = boxed.len();
        let ptr = Box::into_raw(boxed).cast::<u8>();
        (ptr, len)
    };
    if !out_data.is_null() {
        // SAFETY: `out_data` was checked non-null and must be writable.
        unsafe {
            *out_data = ptr;
        }
    } else if !ptr.is_null() {
        // SAFETY: `ptr` and `len` came directly from `Box::into_raw` on a boxed
        // slice immediately above; free it so it does not leak.
        unsafe {
            let _ = Box::from_raw(ptr::slice_from_raw_parts_mut(ptr, len));
        }
    }
    if !out_len.is_null() {
        // SAFETY: `out_len` was checked non-null and must be writable.
        unsafe {
            *out_len = if out_data.is_null() { 0 } else { len };
        }
    }
}

fn clear_out_ptr<T>(slot: *mut *mut T) {
    if !slot.is_null() {
        // SAFETY: `slot` was checked non-null and must be writable.
        unsafe {
            *slot = ptr::null_mut();
        }
    }
}

fn clear_out_len(slot: *mut usize) {
    if !slot.is_null() {
        // SAFETY: `slot` was checked non-null and must be writable.
        unsafe {
            *slot = 0;
        }
    }
}

fn read_cstr<'a>(ptr: *const c_char, name: &str) -> Result<&'a str, String> {
    if ptr.is_null() {
        return Err(format!("null pointer for {name}"));
    }
    // SAFETY: `ptr` was checked non-null; the caller must pass a valid
    // NUL-terminated string alive for the duration of the FFI call.
    let cstr = unsafe { CStr::from_ptr(ptr) };
    cstr.to_str()
        .map_err(|_| format!("invalid UTF-8 for {name}"))
}

fn parse_params<T: DeserializeOwned>(raw: &str) -> Result<T, String> {
    let trimmed = raw.trim();
    let json = if trimmed.is_empty() { "{}" } else { trimmed };
    serde_json::from_str(json).map_err(|e| format!("invalid params: {e}"))
}

fn to_json_value<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| format!("serialization error: {e}"))
}

fn empty_ok() -> Value {
    Value::Object(serde_json::Map::new())
}

#[allow(clippy::needless_pass_by_value)]
fn map_ffi_err(err: ffi::FfiError) -> String {
    err.to_string()
}

// ---- parameter structs ----------------------------------------------------

#[derive(Deserialize)]
struct AddAccountParams {
    config: AccountConfigDto,
    #[serde(default)]
    password: Option<String>,
}

#[derive(Deserialize)]
struct UpdateAccountParams {
    account_id: i64,
    config: AccountConfigDto,
}

#[derive(Deserialize)]
struct SetAccountPasswordParams {
    account_id: i64,
    password: String,
}

#[derive(Deserialize)]
struct AccountIdParams {
    account_id: i64,
}

#[derive(Deserialize)]
struct CreateMailboxParams {
    account_id: i64,
    #[serde(default)]
    parent_mailbox_id: Option<i64>,
    name: String,
}

#[derive(Deserialize)]
struct DeleteMailboxParams {
    mailbox_id: i64,
    #[serde(default)]
    user_confirmed: bool,
}

#[derive(Deserialize)]
struct MailboxIdParams {
    mailbox_id: i64,
}

#[derive(Deserialize)]
struct MessageWindowParams {
    mailbox_id: i64,
    sort: SortOrderDto,
    offset: u64,
    limit: u32,
}

#[derive(Deserialize)]
struct SmartMailboxKindParams {
    kind: SmartMailboxKindIn,
}

#[derive(Deserialize)]
struct SmartMailboxWindowParams {
    kind: SmartMailboxKindIn,
    sort: SortOrderDto,
    offset: u64,
    limit: u32,
}

#[derive(Deserialize)]
struct SearchCountParams {
    scope: SearchScopeDto,
    query: String,
}

#[derive(Deserialize)]
struct SearchWindowParams {
    scope: SearchScopeDto,
    query: String,
    offset: u64,
    limit: u32,
}

#[derive(Deserialize)]
struct MessageBodyParams {
    message_id: i64,
    #[serde(default)]
    allow_remote_once: bool,
}

#[derive(Deserialize)]
struct MessageSourceParams {
    message_id: i64,
    #[serde(default)]
    headers_only: bool,
}

#[derive(Deserialize)]
struct ExportMessageParams {
    message_id: i64,
    format: String,
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3).saturating_mul(4));
    for chunk in input.chunks(3) {
        let b0 = chunk.first().copied().unwrap_or(0);
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        let c = |idx: u32| -> char {
            TABLE
                .get(usize::try_from(idx).unwrap_or(0))
                .map_or('=', |&b| char::from(b))
        };
        out.push(c((n >> 18) & 0x3F));
        out.push(c((n >> 12) & 0x3F));
        out.push(if chunk.len() > 1 {
            c((n >> 6) & 0x3F)
        } else {
            '='
        });
        out.push(if chunk.len() > 2 { c(n & 0x3F) } else { '=' });
    }
    out
}

#[derive(Deserialize)]
struct SetRemoteContentParams {
    message_id: i64,
    allowed: bool,
}

#[derive(Deserialize)]
struct HtmlInputParams {
    html: String,
}

#[derive(Deserialize)]
struct RiskyAttachmentParams {
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    content_type: String,
}

#[derive(Deserialize)]
struct MessageIdParams {
    message_id: i64,
}

#[derive(Deserialize)]
struct PerformActionParams {
    action: MessageActionDto,
    message_ids: Vec<i64>,
    #[serde(default)]
    destination_mailbox_id: Option<i64>,
    #[serde(default)]
    user_confirmed: bool,
}

#[derive(Deserialize)]
struct ReplyDraftParams {
    message_id: i64,
    #[serde(default)]
    reply_all: bool,
}

#[derive(Deserialize)]
struct ForwardDraftParams {
    message_id: i64,
    #[serde(default)]
    as_attachment: bool,
}

#[derive(Deserialize)]
struct DraftParams {
    draft: ComposeDraftDto,
}

#[derive(Deserialize)]
struct SetFiltersParams {
    account_id: i64,
    rules: Vec<FilterRuleDto>,
}

#[derive(Deserialize)]
struct SetPinePuristParams {
    on: bool,
}

#[derive(Deserialize)]
struct SetBodyScrollerParams {
    scroller: BodyScrollerDto,
}

#[allow(clippy::too_many_lines)]
fn dispatch(handle: &PosthutchCoreHandle, method: &str, raw_params: &str) -> Result<Value, String> {
    let core = &handle.core;
    let rt = &handle.runtime;

    match method {
        "display_name" => Ok(Value::String(ffi::display_name())),
        "system_id" => Ok(Value::String(ffi::system_id())),

        // ---- accounts ----
        "list_accounts" => {
            let accounts: Vec<AccountInfoDto> = core
                .list_accounts()
                .map_err(map_ffi_err)?
                .into_iter()
                .map(Into::into)
                .collect();
            to_json_value(&accounts)
        }
        "add_account" => {
            let p: AddAccountParams = parse_params(raw_params)?;
            let info = rt
                .block_on(core.add_account(p.config.into(), p.password))
                .map_err(map_ffi_err)?;
            to_json_value(&AccountInfoDto::from(info))
        }
        "update_account" => {
            let p: UpdateAccountParams = parse_params(raw_params)?;
            let info = rt
                .block_on(core.update_account(p.account_id, p.config.into()))
                .map_err(map_ffi_err)?;
            to_json_value(&AccountInfoDto::from(info))
        }
        "set_account_password" => {
            let p: SetAccountPasswordParams = parse_params(raw_params)?;
            rt.block_on(core.set_account_password(p.account_id, p.password))
                .map_err(map_ffi_err)?;
            Ok(empty_ok())
        }
        "remove_account" => {
            let p: AccountIdParams = parse_params(raw_params)?;
            rt.block_on(core.remove_account(p.account_id))
                .map_err(map_ffi_err)?;
            Ok(empty_ok())
        }

        // ---- mailboxes ----
        "list_mailboxes" => {
            let p: AccountIdParams = parse_params(raw_params)?;
            let boxes: Vec<MailboxInfoDto> = core
                .list_mailboxes(p.account_id)
                .map_err(map_ffi_err)?
                .into_iter()
                .map(Into::into)
                .collect();
            to_json_value(&boxes)
        }
        "list_smart_mailboxes" => {
            let boxes: Vec<SmartMailboxInfoDto> = core
                .smart_mailboxes()
                .map_err(map_ffi_err)?
                .into_iter()
                .map(Into::into)
                .collect();
            to_json_value(&boxes)
        }
        "create_mailbox" => {
            let p: CreateMailboxParams = parse_params(raw_params)?;
            let info = rt
                .block_on(core.create_mailbox(p.account_id, p.parent_mailbox_id, p.name))
                .map_err(map_ffi_err)?;
            to_json_value(&MailboxInfoDto::from(info))
        }
        "delete_mailbox" => {
            let p: DeleteMailboxParams = parse_params(raw_params)?;
            rt.block_on(core.delete_mailbox(p.mailbox_id, p.user_confirmed))
                .map_err(map_ffi_err)?;
            Ok(empty_ok())
        }

        // ---- message lists ----
        "message_count" => {
            let p: MailboxIdParams = parse_params(raw_params)?;
            let n = core.message_count(p.mailbox_id).map_err(map_ffi_err)?;
            to_json_value(&n)
        }
        "message_window" => {
            let p: MessageWindowParams = parse_params(raw_params)?;
            let rows: Vec<MessageSummaryDto> = core
                .message_window(p.mailbox_id, p.sort.into(), p.offset, p.limit)
                .map_err(map_ffi_err)?
                .into_iter()
                .map(Into::into)
                .collect();
            to_json_value(&rows)
        }
        "smart_mailbox_count" => {
            let p: SmartMailboxKindParams = parse_params(raw_params)?;
            let n = core
                .smart_mailbox_count(p.kind.into())
                .map_err(map_ffi_err)?;
            to_json_value(&n)
        }
        "smart_mailbox_window" => {
            let p: SmartMailboxWindowParams = parse_params(raw_params)?;
            let hits: Vec<SearchHitDto> = core
                .smart_mailbox_window(p.kind.into(), p.sort.into(), p.offset, p.limit)
                .map_err(map_ffi_err)?
                .into_iter()
                .map(Into::into)
                .collect();
            to_json_value(&hits)
        }

        // ---- search ----
        "search_count" => {
            let p: SearchCountParams = parse_params(raw_params)?;
            let n = core
                .search_count(p.scope.into(), p.query)
                .map_err(map_ffi_err)?;
            to_json_value(&n)
        }
        "search_window" => {
            let p: SearchWindowParams = parse_params(raw_params)?;
            let hits: Vec<SearchHitDto> = core
                .search_window(p.scope.into(), p.query, p.offset, p.limit)
                .map_err(map_ffi_err)?
                .into_iter()
                .map(Into::into)
                .collect();
            to_json_value(&hits)
        }

        // ---- bodies ----
        "message_body" => {
            let p: MessageBodyParams = parse_params(raw_params)?;
            let body = rt
                .block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(60),
                        core.message_body(p.message_id, p.allow_remote_once),
                    )
                    .await
                })
                .map_err(|_| "message_body timed out (server busy or still syncing)".to_owned())?
                .map_err(map_ffi_err)?;
            to_json_value(&MessageBodyDto::from(body))
        }
        "message_source" => {
            let p: MessageSourceParams = parse_params(raw_params)?;
            let src = core
                .message_source(p.message_id, p.headers_only)
                .map_err(map_ffi_err)?;
            Ok(Value::String(src))
        }
        "export_message" => {
            let p: ExportMessageParams = parse_params(raw_params)?;
            let bytes = rt
                .block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(60),
                        core.export_message(p.message_id, p.format),
                    )
                    .await
                })
                .map_err(|_| "export_message timed out".to_owned())?
                .map_err(map_ffi_err)?;
            let mut map = serde_json::Map::new();
            map.insert(
                "bytes_base64".to_owned(),
                Value::String(base64_encode(&bytes)),
            );
            Ok(Value::Object(map))
        }
        "set_remote_content_for_sender" => {
            let p: SetRemoteContentParams = parse_params(raw_params)?;
            core.set_remote_content_for_sender(p.message_id, p.allowed)
                .map_err(map_ffi_err)?;
            Ok(empty_ok())
        }
        "sanitize_compose_html" => {
            let p: HtmlInputParams = parse_params(raw_params)?;
            let cleaned = posthutch_mime::sanitize_compose_html(&p.html);
            Ok(serde_json::json!({ "html": cleaned }))
        }
        "preview_compose_html" => {
            let p: HtmlInputParams = parse_params(raw_params)?;
            let doc = ffi::webview::compose_preview_document(&p.html);
            Ok(serde_json::json!({ "document_html": doc }))
        }
        "is_risky_attachment" => {
            let p: RiskyAttachmentParams = parse_params(raw_params)?;
            let risky = posthutch_mime::is_risky_attachment(p.filename.as_deref(), &p.content_type);
            Ok(serde_json::json!({ "risky": risky }))
        }

        // ---- actions & undo ----
        "mark_seen" => {
            let p: MessageIdParams = parse_params(raw_params)?;
            core.mark_seen(p.message_id).map_err(map_ffi_err)?;
            Ok(empty_ok())
        }
        "perform_action" => {
            let p: PerformActionParams = parse_params(raw_params)?;
            let outcome = core
                .perform_action(
                    p.action.into(),
                    p.message_ids,
                    p.destination_mailbox_id,
                    p.user_confirmed,
                )
                .map_err(map_ffi_err)?;
            to_json_value(&ActionOutcomeDto::from(outcome))
        }
        "undo_last" => {
            let outcome = core.undo_last().map_err(map_ffi_err)?;
            to_json_value(&UndoOutcomeDto::from(outcome))
        }
        "can_undo" => Ok(Value::Bool(core.can_undo())),

        // ---- sync ----
        "sync_now" => {
            let p: AccountIdParams = parse_params(raw_params)?;
            core.sync_now(p.account_id).map_err(map_ffi_err)?;
            Ok(empty_ok())
        }
        "stop_sync" => {
            let p: AccountIdParams = parse_params(raw_params)?;
            core.stop_sync(p.account_id);
            Ok(empty_ok())
        }
        "sync_status" => {
            let p: AccountIdParams = parse_params(raw_params)?;
            let status = core.sync_status(p.account_id);
            to_json_value(&SyncStatusDto::from(status))
        }

        // ---- compose & outbox ----
        "new_draft" => {
            let p: AccountIdParams = parse_params(raw_params)?;
            let draft = core.new_draft(p.account_id).map_err(map_ffi_err)?;
            to_json_value(&ComposeDraftDto::from(draft))
        }
        "reply_draft" => {
            let p: ReplyDraftParams = parse_params(raw_params)?;
            let draft = core
                .reply_draft(p.message_id, p.reply_all)
                .map_err(map_ffi_err)?;
            to_json_value(&ComposeDraftDto::from(draft))
        }
        "forward_draft" => {
            let p: ForwardDraftParams = parse_params(raw_params)?;
            let draft = rt
                .block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(60),
                        core.forward_draft(p.message_id, p.as_attachment),
                    )
                    .await
                })
                .map_err(|_| "forward_draft timed out".to_owned())?
                .map_err(map_ffi_err)?;
            to_json_value(&ComposeDraftDto::from(draft))
        }
        "stage_attachment" => {
            #[derive(Deserialize)]
            struct StageAttachmentParams {
                path: String,
                #[serde(default)]
                filename: Option<String>,
                #[serde(default)]
                content_type: Option<String>,
            }
            const MAX_STAGE_BYTES: u64 = 25 * 1024 * 1024;
            let p: StageAttachmentParams = parse_params(raw_params)?;
            let path = std::path::Path::new(&p.path);
            let meta = std::fs::metadata(path)
                .map_err(|e| format!("could not read attachment file: {e}"))?;
            if !meta.is_file() {
                return Err("attachment path is not a regular file".to_owned());
            }
            if meta.len() > MAX_STAGE_BYTES {
                return Err("attachment exceeds the 25 MB size limit".to_owned());
            }
            let data =
                std::fs::read(path).map_err(|e| format!("could not read attachment bytes: {e}"))?;
            let filename = p
                .filename
                .filter(|s| !s.trim().is_empty())
                .or_else(|| path.file_name().and_then(|n| n.to_str()).map(str::to_owned))
                .unwrap_or_else(|| "attachment".to_owned());
            let content_type = p
                .content_type
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "application/octet-stream".to_owned());
            let staged = rt
                .block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(30),
                        core.stage_attachment(filename, content_type, data),
                    )
                    .await
                })
                .map_err(|_| "stage_attachment timed out".to_owned())?
                .map_err(map_ffi_err)?;
            to_json_value(&dto::AttachmentRefDto::from(staged))
        }
        "save_draft" => {
            let p: DraftParams = parse_params(raw_params)?;
            let draft = rt
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(45), core.save_draft(p.draft.into()))
                        .await
                })
                .map_err(|_| "save_draft timed out".to_owned())?
                .map_err(map_ffi_err)?;
            to_json_value(&ComposeDraftDto::from(draft))
        }
        "send_message" => {
            let p: DraftParams = parse_params(raw_params)?;
            let receipt = rt
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(60), core.send_message(p.draft.into()))
                        .await
                })
                .map_err(|_| "send_message timed out".to_owned())?
                .map_err(map_ffi_err)?;
            to_json_value(&SendReceiptDto::from(receipt))
        }
        "outbox" => {
            let p: AccountIdParams = parse_params(raw_params)?;
            let entries: Vec<OutboxEntryDto> = core
                .outbox(p.account_id)
                .map_err(map_ffi_err)?
                .into_iter()
                .map(Into::into)
                .collect();
            to_json_value(&entries)
        }

        // ---- filters, keymap & preferences ----
        "filters" => {
            let p: AccountIdParams = parse_params(raw_params)?;
            let rules: Vec<FilterRuleDto> = core
                .filters(p.account_id)
                .map_err(map_ffi_err)?
                .into_iter()
                .map(Into::into)
                .collect();
            to_json_value(&rules)
        }
        "set_filters" => {
            let p: SetFiltersParams = parse_params(raw_params)?;
            let rules = p.rules.into_iter().map(Into::into).collect();
            core.set_filters(p.account_id, rules).map_err(map_ffi_err)?;
            Ok(empty_ok())
        }
        "keymap" => {
            let entries: Vec<KeymapEntryDto> = core.keymap().into_iter().map(Into::into).collect();
            to_json_value(&entries)
        }
        "pine_purist_mode" => Ok(Value::Bool(core.pine_purist_mode())),
        "set_pine_purist_mode" => {
            let p: SetPinePuristParams = parse_params(raw_params)?;
            core.set_pine_purist_mode(p.on).map_err(map_ffi_err)?;
            Ok(empty_ok())
        }
        "set_body_scroller" => {
            let p: SetBodyScrollerParams = parse_params(raw_params)?;
            core.set_body_scroller(p.scroller.into());
            Ok(empty_ok())
        }

        _ => Err(format!("unknown method: {method}")),
    }
}

/// Opens the Posthutch+ core against `data_dir` (UTF-8 path).
#[no_mangle]
pub extern "C" fn posthutch_core_open(
    data_dir: *const c_char,
    use_memory_secrets: c_int,
    callback: XmailEventCallback,
    user_data: *mut c_void,
    out_err: *mut *mut c_char,
) -> *mut PosthutchCoreHandle {
    clear_out_ptr(out_err);
    let result = catch_unwind(AssertUnwindSafe(
        || -> Result<*mut PosthutchCoreHandle, String> {
            let dir = read_cstr(data_dir, "data_dir")?;
            let secrets = if use_memory_secrets != 0 {
                ffi::SecretBackend::InMemory
            } else {
                ffi::SecretBackend::Keychain
            };
            let core = ffi::PosthutchCore::open(dir, secrets).map_err(map_ffi_err)?;
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .enable_all()
                .thread_name("posthutch-capi")
                .build()
                .map_err(|_| "failed to start runtime".to_owned())?;
            let callback_state = Arc::new(CallbackState {
                target: Mutex::new(callback.map(|cb| CallbackTarget {
                    callback: cb,
                    user_data,
                })),
            });
            if callback.is_some() {
                core.set_observer(Arc::new(CapiObserver {
                    state: Arc::clone(&callback_state),
                }));
            }
            let handle = Box::new(PosthutchCoreHandle {
                core,
                runtime,
                callback_state,
            });
            Ok(Box::into_raw(handle))
        },
    ));
    match result {
        Ok(Ok(ptr)) => ptr,
        Ok(Err(msg)) => {
            write_cstring(out_err, &msg);
            ptr::null_mut()
        }
        Err(_) => {
            write_cstring(out_err, "internal panic");
            ptr::null_mut()
        }
    }
}

/// Closes and frees the handle. Safe to call with NULL.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn posthutch_core_close(handle: *mut PosthutchCoreHandle) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `handle` was checked non-null and must have come from
        // `posthutch_core_open` and not yet been closed.
        let handle = unsafe { Box::from_raw(handle) };
        handle.core.clear_observer();
        *handle
            .callback_state
            .target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        drop(handle);
    }));
}

/// Invokes a JSON-encoded command on the core.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn posthutch_core_call(
    handle: *mut PosthutchCoreHandle,
    method: *const c_char,
    params_json: *const c_char,
    out_json: *mut *mut c_char,
    out_err: *mut *mut c_char,
) -> c_int {
    clear_out_ptr(out_json);
    clear_out_ptr(out_err);
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<String, String> {
        if handle.is_null() {
            return Err("null handle".to_owned());
        }
        // SAFETY: `handle` was checked non-null and must be a live handle from
        // `posthutch_core_open` for the duration of this call.
        let handle_ref = unsafe { &*handle };
        let method_str = read_cstr(method, "method")?;
        let params_str = if params_json.is_null() {
            "{}"
        } else {
            read_cstr(params_json, "params_json")?
        };
        let value = dispatch(handle_ref, method_str, params_str)?;
        serde_json::to_string(&value).map_err(|e| format!("serialization error: {e}"))
    }));
    match result {
        Ok(Ok(json)) => {
            write_cstring(out_json, &json);
            0
        }
        Ok(Err(msg)) => {
            write_cstring(out_err, &msg);
            -1
        }
        Err(_) => {
            write_cstring(out_err, "internal panic");
            -1
        }
    }
}

/// Fetches an inline `cid:` part as raw bytes.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn posthutch_core_inline_part(
    handle: *mut PosthutchCoreHandle,
    message_id: i64,
    content_id: *const c_char,
    out_mime: *mut *mut c_char,
    out_data: *mut *mut u8,
    out_len: *mut usize,
    out_err: *mut *mut c_char,
) -> c_int {
    clear_out_ptr(out_mime);
    clear_out_ptr(out_data);
    clear_out_len(out_len);
    clear_out_ptr(out_err);
    let result = catch_unwind(AssertUnwindSafe(
        || -> Result<Option<ffi::InlinePart>, String> {
            if handle.is_null() {
                return Err("null handle".to_owned());
            }
            // SAFETY: `handle` was checked non-null and must be a live handle
            // from `posthutch_core_open` for the duration of this call.
            let handle_ref = unsafe { &*handle };
            let cid = read_cstr(content_id, "content_id")?;
            handle_ref
                .core
                .inline_part(message_id, cid.to_owned())
                .map_err(map_ffi_err)
        },
    ));
    match result {
        Ok(Ok(Some(part))) => {
            write_cstring(out_mime, &part.mime_type);
            write_bytes(out_data, out_len, part.data);
            0
        }
        Ok(Ok(None)) => 0,
        Ok(Err(msg)) => {
            write_cstring(out_err, &msg);
            -1
        }
        Err(_) => {
            write_cstring(out_err, "internal panic");
            -1
        }
    }
}

/// Fetches an attachment as raw bytes + filename/mime.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn posthutch_core_attachment_data(
    handle: *mut PosthutchCoreHandle,
    message_id: i64,
    index: u32,
    out_filename: *mut *mut c_char,
    out_mime: *mut *mut c_char,
    out_data: *mut *mut u8,
    out_len: *mut usize,
    out_err: *mut *mut c_char,
) -> c_int {
    clear_out_ptr(out_filename);
    clear_out_ptr(out_mime);
    clear_out_ptr(out_data);
    clear_out_len(out_len);
    clear_out_ptr(out_err);
    let result = catch_unwind(AssertUnwindSafe(
        || -> Result<ffi::AttachmentData, String> {
            if handle.is_null() {
                return Err("null handle".to_owned());
            }
            // SAFETY: `handle` was checked non-null and must be a live handle from
            // `posthutch_core_open` for the duration of this call.
            let handle_ref = unsafe { &*handle };
            handle_ref
                .core
                .attachment_data(message_id, index)
                .map_err(map_ffi_err)
        },
    ));
    match result {
        Ok(Ok(att)) => {
            write_opt_cstring(out_filename, att.filename.as_deref());
            write_cstring(out_mime, &att.content_type);
            write_bytes(out_data, out_len, att.data);
            0
        }
        Ok(Err(msg)) => {
            write_cstring(out_err, &msg);
            -1
        }
        Err(_) => {
            write_cstring(out_err, "internal panic");
            -1
        }
    }
}

/// Frees a UTF-8 string returned by `posthutch_core_*`. Safe to call with NULL.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn posthutch_string_free(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `ptr` was checked non-null and must have been allocated by
        // `CString::into_raw` in this crate.
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }));
}

/// Frees a byte buffer returned by `posthutch_core_*`. Safe to call with NULL.
#[no_mangle]
pub extern "C" fn posthutch_bytes_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `ptr` was checked non-null and `(ptr, len)` must have been
        // allocated as a `Box<[u8]>` by `write_bytes` in this crate.
        unsafe {
            let _ = Box::from_raw(ptr::slice_from_raw_parts_mut(ptr, len));
        }
    }));
}

/// Safe Rust wrapper around the JSON-RPC core bridge for native Rust desktop
/// shells (e.g., Windows WebView2 shell) without touching raw C pointers.
#[derive(Debug)]
pub struct SafeCoreBridge {
    handle: PosthutchCoreHandle,
}

impl SafeCoreBridge {
    /// Opens the mail core at `data_dir` using the OS credential store (or
    /// in-memory secrets when `use_memory_secrets` is true).
    pub fn open<F>(data_dir: &str, use_memory_secrets: bool, on_event: F) -> Result<Self, String>
    where
        F: Fn(String) + Send + Sync + 'static,
    {
        struct FnObserver<F>(F);
        impl<F: Fn(String) + Send + Sync + 'static> ffi::CoreObserver for FnObserver<F> {
            fn on_event(&self, event: ffi::CoreEvent) {
                if let Ok(json) = serde_json::to_string(&CoreEventDto::from(event)) {
                    (self.0)(json);
                }
            }
        }
        let runtime = Runtime::new().map_err(|e| format!("failed to start runtime: {e}"))?;
        let secrets = if use_memory_secrets {
            ffi::SecretBackend::InMemory
        } else {
            ffi::SecretBackend::Keychain
        };
        let core =
            ffi::PosthutchCore::new(data_dir.to_owned(), secrets).map_err(|e| e.to_string())?;
        core.set_observer(Arc::new(FnObserver(on_event)));
        let callback_state = Arc::new(CallbackState {
            target: Mutex::new(None),
        });
        Ok(Self {
            handle: PosthutchCoreHandle {
                core,
                runtime,
                callback_state,
            },
        })
    }

    /// Invokes any JSON-RPC core method supported by `posthutch_core_call`.
    pub fn call(&self, method: &str, params: &Value) -> Result<Value, String> {
        let raw = serde_json::to_string(params).map_err(|e| e.to_string())?;
        dispatch(&self.handle, method, &raw)
    }

    /// Fetches an allow-listed inline image part by `content_id`.
    pub fn inline_part(
        &self,
        message_id: i64,
        content_id: &str,
    ) -> Result<Option<(String, Vec<u8>)>, String> {
        self.handle
            .core
            .inline_part(message_id, content_id.to_owned())
            .map(|opt| opt.map(|p| (p.mime_type, p.data)))
            .map_err(|e| e.to_string())
    }

    /// Fetches raw attachment bytes for saving to disk.
    pub fn attachment_data(
        &self,
        message_id: i64,
        index: u32,
    ) -> Result<(Option<String>, String, Vec<u8>), String> {
        self.handle
            .core
            .attachment_data(message_id, index)
            .map(|a| (a.filename, a.content_type, a.data))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "posthutch-capi-test-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn take_cstr(ptr: *mut c_char) -> String {
        assert!(!ptr.is_null());
        // SAFETY: `ptr` came from this crate's C API and is non-null.
        let s = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
        posthutch_string_free(ptr);
        s
    }

    fn call(handle: *mut PosthutchCoreHandle, method: &str, params: &str) -> Result<Value, String> {
        let m = CString::new(method).unwrap();
        let p = CString::new(params).unwrap();
        let mut out_json: *mut c_char = ptr::null_mut();
        let mut out_err: *mut c_char = ptr::null_mut();
        let rc = posthutch_core_call(
            handle,
            m.as_ptr(),
            p.as_ptr(),
            &raw mut out_json,
            &raw mut out_err,
        );
        if rc == 0 {
            assert!(out_err.is_null());
            let s = take_cstr(out_json);
            Ok(serde_json::from_str(&s).unwrap())
        } else {
            assert!(out_json.is_null());
            Err(take_cstr(out_err))
        }
    }

    #[test]
    fn open_close_display_name_accounts_pop3_mailboxes_and_errors() {
        let dir = temp_dir("basic");
        let dir_c = CString::new(dir.to_str().unwrap()).unwrap();
        let mut out_err: *mut c_char = ptr::null_mut();
        let handle =
            posthutch_core_open(dir_c.as_ptr(), 1, None, ptr::null_mut(), &raw mut out_err);
        assert!(!handle.is_null());
        assert!(out_err.is_null());

        let name = call(handle, "display_name", "").unwrap();
        assert_eq!(name.as_str(), Some(posthutch_core::DISPLAY_NAME));

        let sys_id = call(handle, "system_id", "").unwrap();
        assert_eq!(sys_id.as_str(), Some(posthutch_core::SYSTEM_ID));

        let accounts = call(handle, "list_accounts", "{}").unwrap();
        assert_eq!(accounts.as_array().unwrap().len(), 0);

        let add_params = serde_json::json!({
            "config": {
                "kind": "pop3",
                "email": "alice@example.org",
                "display_name": "Alice",
                "account_name": "Example POP3",
                "incoming": {
                    "host": "pop.example.org",
                    "port": 995,
                    "security": "implicit_tls",
                    "username": "alice@example.org",
                    "pinned_cert_sha256": null
                },
                "smtp": null,
                "pop3_retention": { "delete_after_days": { "days": 14 } }
            },
            "password": "correct-horse-battery-staple"
        });
        let added = call(handle, "add_account", &add_params.to_string()).unwrap();
        let account_id = added.get("id").and_then(Value::as_i64).unwrap();
        assert!(account_id > 0);

        let accounts_after = call(handle, "list_accounts", "{}").unwrap();
        assert_eq!(accounts_after.as_array().unwrap().len(), 1);

        let mailboxes = call(
            handle,
            "list_mailboxes",
            &serde_json::json!({ "account_id": account_id }).to_string(),
        )
        .unwrap();
        assert_ne!(mailboxes.as_array().unwrap().len(), 0);

        let err = call(handle, "not_a_real_method", "{}").unwrap_err();
        assert!(err.contains("unknown method"));

        // Verify async timeout-wrapped calls work from an external OS thread
        // (matching Qt QThreadPool workers) without panicking on Tokio reactor lookup.
        let handle_addr = handle as usize;
        let worker = std::thread::spawn(move || {
            let h = handle_addr as *mut PosthutchCoreHandle;
            let body_err = call(
                h,
                "message_body",
                &serde_json::json!({ "message_id": 999_999, "allow_remote_once": false })
                    .to_string(),
            )
            .unwrap_err();
            assert!(
                !body_err.contains("internal panic"),
                "unexpected panic: {body_err}"
            );

            let fwd_err = call(
                h,
                "forward_draft",
                &serde_json::json!({ "message_id": 999_999, "as_attachment": false }).to_string(),
            )
            .unwrap_err();
            assert!(
                !fwd_err.contains("internal panic"),
                "unexpected panic: {fwd_err}"
            );
        });
        worker.join().unwrap();

        posthutch_core_close(handle);
        posthutch_core_close(ptr::null_mut());
        posthutch_string_free(ptr::null_mut());
        posthutch_bytes_free(ptr::null_mut(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_null_and_call_null_handle_fail_cleanly() {
        let mut out_err: *mut c_char = ptr::null_mut();
        let handle = posthutch_core_open(ptr::null(), 1, None, ptr::null_mut(), &raw mut out_err);
        assert!(handle.is_null());
        let err = take_cstr(out_err);
        assert!(err.contains("data_dir"));

        let err = call(ptr::null_mut(), "display_name", "{}").unwrap_err();
        assert!(err.contains("null handle"));
    }
}
