//! Body fetch and rendering. Only the sanitised `posthutch-mime` model is
//! used to build what crosses the FFI: a hardened HTML document
//! ([`crate::webview`]), display-hardened header fields, attachment
//! metadata, and allow-listed inline images.

use std::sync::Arc;

use posthutch_core::Address;
use posthutch_mime::{ParseOptions, ParsedMessage};
use posthutch_store::{AccountKind, Store};

use crate::api::{lock, Inner};
use crate::error::{FailureKind, FfiError, FfiResult};
use crate::settings;
use crate::types::{
    AddressInfo, AttachmentData, AttachmentInfo, InlinePart, MessageBody, RemoteContentState,
};
use crate::validate;
use crate::webview;

/// Largest body the viewer downloads on demand.
const MAX_BODY_BYTES: usize = 50 * 1024 * 1024;

/// Per-account body-fetch context: its own store connection and a cached
/// IMAP session (one fetch at a time per account).
#[derive(Debug, Default)]
pub(crate) struct FetchCtx {
    pub(crate) store: Option<Store>,
    pub(crate) session: Option<posthutch_imap::Session>,
}

fn address_info(a: &Address) -> AddressInfo {
    let address = validate::display_text(&a.address, validate::MAX_NAME_CHARS);
    let name = validate::display_opt(a.name.as_deref(), validate::MAX_NAME_CHARS);
    // Display name that contains an address other than the real one
    // ("PayPal <billing@paypal.com>" <evil@example.net>).
    let suspicious_name = name.as_deref().is_some_and(|n| {
        n.contains('@')
            && !n
                .to_ascii_lowercase()
                .contains(&address.to_ascii_lowercase())
    });
    AddressInfo {
        name,
        address,
        suspicious_name,
    }
}

fn addresses(list: &[Address]) -> Vec<AddressInfo> {
    list.iter().take(500).map(address_info).collect()
}

/// Whether an attachment is a plain-text or structured-text format that can
/// be safely previewed inline inside an HTML-escaped `<pre>` block.
fn is_inline_text_attachment(content_type: &str, filename: Option<&str>) -> bool {
    let base = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if matches!(
        base.as_str(),
        "text/plain"
            | "text/csv"
            | "text/markdown"
            | "text/tab-separated-values"
            | "text/xml"
            | "application/json"
            | "application/xml"
            | "chemical/x-mdl-sdfile"
            | "chemical/x-mdl-molfile"
    ) {
        return true;
    }
    let Some(name) = filename else {
        return false;
    };
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "txt"
            | "csv"
            | "tsv"
            | "md"
            | "json"
            | "xml"
            | "yaml"
            | "yml"
            | "log"
            | "ini"
            | "conf"
            | "cfg"
            | "sdf"
            | "mol"
            | "pdb"
            | "cif"
            | "py"
            | "rs"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "js"
            | "ts"
            | "sh"
            | "sql"
    )
}

/// Downloads an IMAP body into the store (via the account's fetch context),
/// retrying once on a fresh session if the cached one failed.
async fn fetch_imap(inner: &Arc<Inner>, account_id: i64, message_id: i64) -> FfiResult<()> {
    let ctx = {
        let mut map = lock(&inner.fetch);
        Arc::clone(map.entry(account_id).or_default())
    };
    let mut ctx = ctx.lock().await;
    if ctx.store.is_none() {
        ctx.store = Some(Store::open(&inner.data_dir)?);
    }
    let config = inner.account_config(account_id)?;
    let cfg = settings::imap_config(&config.incoming);
    let mut last = None;
    for _attempt in 0..2 {
        if ctx.session.is_none() {
            let cred = inner.credential(&config, account_id)?;
            ctx.session = Some(posthutch_imap::sync::connect(&cfg, &cred).await?);
        }
        let FetchCtx { store, session } = &mut *ctx;
        let (Some(store), Some(session)) = (store.as_mut(), session.as_mut()) else {
            return Err(FfiError::Internal);
        };
        match posthutch_imap::sync::fetch_body(session, store, message_id, MAX_BODY_BYTES).await {
            Ok(_) => return Ok(()),
            Err(e) => {
                ctx.session = None;
                if !e.is_transient() {
                    return Err(e.into());
                }
                last = Some(e);
            }
        }
    }
    Err(last.map_or(FfiError::Internal, Into::into))
}

/// Loads a cached body (under the store lock) and parses it after the lock
/// is released (remote content per `allow_remote`).
fn parse_cached(inner: &Inner, message_id: i64, allow_remote: bool) -> FfiResult<ParsedMessage> {
    let raw = lock(&inner.store)
        .load_body(message_id)?
        .ok_or(FfiError::BodyUnavailable)?;
    posthutch_mime::parse(
        &raw,
        &ParseOptions {
            allow_remote_content: allow_remote,
            ..ParseOptions::default()
        },
    )
    .map_err(|e| match e {
        posthutch_mime::MimeError::MessageTooLarge { .. } => FfiError::MessageTooLarge,
        _ => FfiError::failed(FailureKind::Protocol),
    })
}

#[allow(clippy::too_many_lines)]
pub(crate) async fn message_body(
    inner: Arc<Inner>,
    message_id: i64,
    allow_remote_once: bool,
) -> FfiResult<MessageBody> {
    let message_id = validate::id("message_id", message_id)?;
    let detail = lock(&inner.store)
        .message_detail(message_id)?
        .ok_or_else(|| FfiError::not_found("message"))?;
    if !detail.has_body {
        match detail.account_kind {
            // POP3 messages over the size cap are header-only (ADR-0027).
            AccountKind::Pop3 => return Err(FfiError::BodyUnavailable),
            AccountKind::Imap => fetch_imap(&inner, detail.account_id, message_id).await?,
        }
    }
    let sender_allowed = match detail.from_addr.as_deref() {
        Some(a) => lock(&inner.store).remote_content_allowed_from(a)?,
        None => false,
    };
    let allow_remote = allow_remote_once || sender_allowed;
    let worker = Arc::clone(&inner);
    let parsed = inner
        .handle
        .spawn_blocking(move || parse_cached(&worker, message_id, allow_remote))
        .await
        .unwrap_or(Err(FfiError::Internal))?;

    // Sync the cached `has_attachments` flag in SQLite with the parsed MIME
    // structure so the message list paperclip column is always accurate.
    let has_att = parsed
        .attachments
        .iter()
        .any(|a| !a.is_inline || a.filename.is_some());
    if lock(&inner.store)
        .set_has_attachments(message_id, has_att)
        .unwrap_or(false)
    {
        inner.emit_messages_changed(&[detail.mailbox_id]);
    }

    // Image attachments the body does not already show appear after it
    // (0.2), through the cid: handler like any inline image.
    let referenced = parsed
        .html
        .as_ref()
        .map(|h| h.as_str().to_ascii_lowercase())
        .unwrap_or_default();
    let gallery_items: Vec<(u32, Option<&str>)> = parsed
        .attachments
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            webview::inline_mime_type(&a.content_type).is_some()
                && posthutch_mime::sniff_inline_image_mime(&a.data).is_some()
        })
        .filter(|(_, a)| {
            !a.content_id.as_deref().is_some_and(|cid| {
                referenced.contains(&format!("cid:{}", cid.to_ascii_lowercase()))
            })
        })
        .filter_map(|(i, a)| Some((u32::try_from(i).ok()?, a.filename.as_deref())))
        .collect();
    let text_owned: Vec<(String, String, bool)> = parsed
        .attachments
        .iter()
        .filter(|a| is_inline_text_attachment(&a.content_type, a.filename.as_deref()))
        .filter_map(|a| {
            const MAX_PREVIEW: usize = 64 * 1024;
            let truncated = a.data.len() > MAX_PREVIEW;
            let slice = a.data.get(..a.data.len().min(MAX_PREVIEW))?;
            // Reject binary blobs (NUL bytes).
            if slice.contains(&0) {
                return None;
            }
            let text = std::str::from_utf8(slice).ok()?;
            let name =
                validate::display_text(a.filename.as_deref().unwrap_or("attachment.txt"), 255);
            Some((name, text.replace("\r\n", "\n"), truncated))
        })
        .take(8)
        .collect();
    let text_items: Vec<webview::InlineTextItem<'_>> = text_owned
        .iter()
        .map(|(name, content, truncated)| webview::InlineTextItem {
            name,
            content,
            truncated: *truncated,
        })
        .collect();
    let gallery = webview::attachment_gallery_full(&gallery_items, &text_items);
    let scroller = *lock(&inner.body_scroller);
    let (document_html, is_html) = match &parsed.html {
        Some(html) => (
            webview::html_document_with_gallery(html, allow_remote, &gallery, scroller),
            true,
        ),
        None => (
            webview::text_document_with_gallery(
                parsed.text_body.as_deref().unwrap_or(""),
                &gallery,
                scroller,
            ),
            false,
        ),
    };
    let remote_content = if sender_allowed {
        RemoteContentState::AllowedForSender
    } else if allow_remote_once {
        RemoteContentState::AllowedForMessage
    } else if parsed.render_stats.blocked_remote_resources > 0 {
        RemoteContentState::Blocked {
            count: u32::try_from(parsed.render_stats.blocked_remote_resources).unwrap_or(u32::MAX),
        }
    } else {
        RemoteContentState::NoneReferenced
    };
    let attachments = parsed
        .attachments
        .iter()
        .enumerate()
        .map(|(i, a)| AttachmentInfo {
            index: u32::try_from(i).unwrap_or(u32::MAX),
            filename: a.filename.clone(),
            content_type: validate::display_text(&a.content_type, 255),
            size: a.size as u64,
            is_inline: a.is_inline,
        })
        .collect();
    let e = &parsed.envelope;
    let body = MessageBody {
        id: message_id,
        subject: validate::display_text(
            e.subject.as_deref().unwrap_or(""),
            validate::MAX_SUBJECT_CHARS,
        ),
        from: addresses(&e.from),
        to: addresses(&e.to),
        cc: addresses(&e.cc),
        reply_to: addresses(&e.reply_to),
        date: e.date,
        document_html,
        is_html,
        remote_content,
        attachments,
    };
    *lock(&inner.parsed) = Some((message_id, Arc::new(parsed)));
    Ok(body)
}

/// The parsed message for `message_id` from the one-entry cache, or parsed
/// from the store (remote content blocked; only parts are needed).
fn parsed_for(inner: &Inner, message_id: i64) -> FfiResult<Arc<ParsedMessage>> {
    if let Some((id, p)) = lock(&inner.parsed).as_ref() {
        if *id == message_id {
            return Ok(Arc::clone(p));
        }
    }
    if lock(&inner.store).message_detail(message_id)?.is_none() {
        return Err(FfiError::not_found("message"));
    }
    let parsed = Arc::new(parse_cached(inner, message_id, false)?);
    *lock(&inner.parsed) = Some((message_id, Arc::clone(&parsed)));
    Ok(parsed)
}

pub(crate) fn inline_part(
    inner: &Inner,
    message_id: i64,
    content_id: &str,
) -> FfiResult<Option<InlinePart>> {
    let message_id = validate::id("message_id", message_id)?;
    let cid = validate::content_id(content_id)?;
    let parsed = parsed_for(inner, message_id)?;
    // A gallery image: resolved by attachment index (allow-listed types AND
    // verified raster image magic bytes only).
    if let Some(index) = cid
        .strip_prefix(webview::ATTACHMENT_CID_PREFIX)
        .and_then(|r| r.strip_suffix(webview::ATTACHMENT_CID_SUFFIX))
        .and_then(|n| n.parse::<usize>().ok())
    {
        return Ok(parsed.attachments.get(index).and_then(|a| {
            let _declared = webview::inline_mime_type(&a.content_type)?;
            let sniffed = posthutch_mime::sniff_inline_image_mime(&a.data)?;
            Some(InlinePart {
                mime_type: sniffed.to_owned(),
                data: a.data.clone(),
            })
        }));
    }
    Ok(parsed
        .attachments
        .iter()
        .find(|a| {
            a.content_id
                .as_deref()
                .map(str::to_ascii_lowercase)
                .as_deref()
                == Some(&cid)
        })
        .and_then(|a| {
            let _declared = webview::inline_mime_type(&a.content_type)?;
            let sniffed = posthutch_mime::sniff_inline_image_mime(&a.data)?;
            Some(InlinePart {
                mime_type: sniffed.to_owned(),
                data: a.data.clone(),
            })
        }))
}

/// Longest source shown, in bytes.
const MAX_SOURCE_BYTES: usize = 2 * 1024 * 1024;

pub(crate) fn message_source(
    inner: &Inner,
    message_id: i64,
    headers_only: bool,
) -> FfiResult<String> {
    let message_id = validate::id("message_id", message_id)?;
    let raw = lock(&inner.store)
        .load_body(message_id)?
        .ok_or(FfiError::BodyUnavailable)?;
    let end = if headers_only {
        raw.windows(4)
            .position(|w| w == b"\r\n\r\n")
            .or_else(|| raw.windows(2).position(|w| w == b"\n\n"))
            .unwrap_or(raw.len())
    } else {
        raw.len()
    };
    let cut = end.min(MAX_SOURCE_BYTES);
    let text = String::from_utf8_lossy(raw.get(..cut).unwrap_or(&[]));
    let mut out: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|&c| {
            (c == '\n' || c == '\t' || !c.is_control())
                && !matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    if end > cut {
        out.push_str("\n\n[… cut at 2 MB]");
    }
    Ok(out)
}

pub(crate) fn attachment_data(
    inner: &Inner,
    message_id: i64,
    index: u32,
) -> FfiResult<AttachmentData> {
    let message_id = validate::id("message_id", message_id)?;
    let parsed = parsed_for(inner, message_id)?;
    let a = parsed
        .attachments
        .get(usize::try_from(index).map_err(|_| FfiError::invalid("index"))?)
        .ok_or_else(|| FfiError::not_found("attachment"))?;
    Ok(AttachmentData {
        filename: a.filename.clone(),
        content_type: validate::display_text(&a.content_type, 255),
        data: a.data.clone(),
    })
}

pub(crate) fn set_remote_for_sender(
    inner: &Inner,
    message_id: i64,
    allowed: bool,
) -> FfiResult<()> {
    let message_id = validate::id("message_id", message_id)?;
    let store = lock(&inner.store);
    let detail = store
        .message_detail(message_id)?
        .ok_or_else(|| FfiError::not_found("message"))?;
    let from = detail
        .from_addr
        .as_deref()
        .ok_or_else(|| FfiError::invalid("message has no sender"))?;
    let from = validate::email("sender", from)?;
    if allowed {
        store.allow_remote_content_from(&from)?;
    } else {
        store.revoke_remote_content_from(&from)?;
    }
    Ok(())
}

fn format_address_list(list: &[Address]) -> String {
    list.iter()
        .take(500)
        .map(
            |a| match a.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                Some(name) => format!("{name} <{}>", a.address),
                None => a.address.clone(),
            },
        )
        .collect::<Vec<_>>()
        .join("; ")
}

/// Exports a message as raw RFC 5322 bytes (`"eml"`) or a Microsoft Outlook
/// CFBF / OLE2 v3 message (`"msg"`). Downloads the body on demand for IMAP.
pub(crate) async fn export_message(
    inner: Arc<Inner>,
    message_id: i64,
    format: &str,
) -> FfiResult<Vec<u8>> {
    let message_id = validate::id("message_id", message_id)?;
    let is_eml = format.eq_ignore_ascii_case("eml");
    let is_msg = format.eq_ignore_ascii_case("msg");
    if !is_eml && !is_msg {
        return Err(FfiError::invalid("format"));
    }

    let detail = lock(&inner.store)
        .message_detail(message_id)?
        .ok_or_else(|| FfiError::not_found("message"))?;
    if !detail.has_body {
        match detail.account_kind {
            AccountKind::Pop3 => return Err(FfiError::BodyUnavailable),
            AccountKind::Imap => fetch_imap(&inner, detail.account_id, message_id).await?,
        }
    }

    let raw = lock(&inner.store)
        .load_body(message_id)?
        .ok_or(FfiError::BodyUnavailable)?;
    if is_eml {
        return Ok(raw);
    }

    inner
        .handle
        .spawn_blocking(move || {
            let parsed = posthutch_mime::parse(
                &raw,
                &ParseOptions {
                    allow_remote_content: false,
                    ..ParseOptions::default()
                },
            )
            .map_err(|e| match e {
                posthutch_mime::MimeError::MessageTooLarge { .. } => FfiError::MessageTooLarge,
                _ => FfiError::failed(FailureKind::Protocol),
            })?;

            let headers_end = raw
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .or_else(|| raw.windows(2).position(|w| w == b"\n\n"))
                .unwrap_or(raw.len());
            let raw_headers = String::from_utf8_lossy(raw.get(..headers_end).unwrap_or(&[]));

            let e = &parsed.envelope;
            let subject = e.subject.as_deref().unwrap_or("");
            let from_first = e.from.first();
            let from_name = from_first.and_then(|a| a.name.as_deref()).unwrap_or("");
            let from_addr = from_first.map_or("", |a| a.address.as_str());
            let to_display = format_address_list(&e.to);
            let cc_display = format_address_list(&e.cc);
            let plain_body = parsed.text_body.as_deref().unwrap_or("");
            let html_body = parsed
                .html
                .as_ref()
                .map(posthutch_mime::SanitizedHtml::as_str);

            Ok(crate::msg_export::build_outlook_msg(
                subject,
                from_name,
                from_addr,
                &to_display,
                &cc_display,
                plain_body,
                html_body,
                &raw_headers,
            ))
        })
        .await
        .unwrap_or(Err(FfiError::Internal))
}
