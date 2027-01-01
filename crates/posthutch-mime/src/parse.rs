//! Turns raw RFC 5322 bytes into a [`ParsedMessage`] under hard limits.
//!
//! Parsing is total: every error is a [`MimeError`], never a panic. Limits are
//! checked before and after `mail-parser` runs so a hostile message is
//! rejected rather than allowed to exhaust memory or the stack.

use std::collections::HashSet;

use mail_parser::{
    Address as MpAddress, HeaderName, Message, MessageParser, MimeHeaders, PartType,
};
use posthutch_core::{Address, Envelope};

use crate::error::MimeError;
use crate::limits::{Limits, ParseOptions};
use crate::model::{Attachment, ParsedMessage, RenderStats};
use crate::{fsname, sanitize};

/// Parses `raw` into a sanitised [`ParsedMessage`].
///
/// # Errors
/// Returns a [`MimeError`] if the message is over a size/depth/count limit or
/// cannot be parsed at all.
pub fn parse(raw: &[u8], options: &ParseOptions) -> Result<ParsedMessage, MimeError> {
    let limits = &options.limits;

    if raw.len() > limits.max_message_bytes {
        return Err(MimeError::MessageTooLarge {
            size: raw.len(),
            limit: limits.max_message_bytes,
        });
    }

    let message = MessageParser::default()
        .parse(raw)
        .ok_or(MimeError::Unparseable)?;

    // Structural limits (depth, part count, per-part header count).
    let mut part_count = 0usize;
    measure_parts(&message.parts, 0, 0, limits, &mut part_count)?;

    let envelope = extract_envelope(&message);

    // Attachments and inline parts first, so the sanitiser knows which `cid:`
    // references are legitimate for this message.
    let attachments = extract_attachments(&message, limits)?;
    let valid_cids: HashSet<String> = attachments
        .iter()
        .filter_map(|a| a.content_id.as_ref())
        .map(|id| id.to_ascii_lowercase())
        .collect();

    // `mail-parser` uses the text part as an HTML fallback (and vice versa), so
    // select by real content type: genuine text/plain for the text body,
    // genuine text/html for the HTML body.
    let text_body = message
        .text_bodies()
        .find(|p| p.is_text() && !p.is_text_html())
        .and_then(mail_parser::MessagePart::text_contents)
        .map(ToOwned::to_owned);

    let (html, render_stats) = match message
        .html_bodies()
        .find(|p| p.is_text_html())
        .and_then(mail_parser::MessagePart::text_contents)
    {
        Some(raw_html) => {
            if raw_html.len() > limits.max_html_bytes {
                return Err(MimeError::HtmlTooLarge {
                    size: raw_html.len(),
                    limit: limits.max_html_bytes,
                });
            }
            let (sanitized, blocked) =
                sanitize::sanitize_html(raw_html, &valid_cids, options.allow_remote_content);
            let stats = RenderStats {
                remote_allowed: options.allow_remote_content,
                blocked_remote_resources: blocked,
            };
            (Some(sanitized), stats)
        }
        None => (None, RenderStats::default()),
    };

    Ok(ParsedMessage {
        envelope,
        text_body,
        html,
        render_stats,
        attachments,
    })
}

/// Depth/part-count/header-count guard. Recurses over the multipart graph and
/// into nested `message/rfc822` parts. The depth limit bounds recursion, so a
/// crafted cyclic graph terminates with [`MimeError::TooDeep`] rather than a
/// stack overflow.
fn measure_parts(
    parts: &[mail_parser::MessagePart<'_>],
    idx: usize,
    depth: usize,
    limits: &Limits,
    count: &mut usize,
) -> Result<(), MimeError> {
    if depth > limits.max_depth {
        return Err(MimeError::TooDeep {
            limit: limits.max_depth,
        });
    }
    let Some(part) = parts.get(idx) else {
        return Ok(());
    };

    *count += 1;
    if *count > limits.max_parts {
        return Err(MimeError::TooManyParts {
            limit: limits.max_parts,
        });
    }
    if part.headers().len() > limits.max_headers {
        return Err(MimeError::TooManyHeaders {
            limit: limits.max_headers,
        });
    }

    match &part.body {
        PartType::Multipart(children) => {
            for &child in children {
                measure_parts(parts, child as usize, depth + 1, limits, count)?;
            }
        }
        PartType::Message(nested) => {
            measure_parts(&nested.parts, 0, depth + 1, limits, count)?;
        }
        _ => {}
    }
    Ok(())
}

/// Collects decoded attachments and inline parts, enforcing the per-attachment
/// size limit.
fn extract_attachments(
    message: &Message<'_>,
    limits: &Limits,
) -> Result<Vec<Attachment>, MimeError> {
    let mut out = Vec::new();
    let mut total_bytes = 0usize;
    for part in message.attachments() {
        let data = part.contents();
        if data.len() > limits.max_attachment_bytes {
            return Err(MimeError::AttachmentTooLarge {
                size: data.len(),
                limit: limits.max_attachment_bytes,
            });
        }
        total_bytes =
            total_bytes
                .checked_add(data.len())
                .ok_or(MimeError::TotalAttachmentsTooLarge {
                    size: usize::MAX,
                    limit: limits.max_total_attachment_bytes,
                })?;
        if total_bytes > limits.max_total_attachment_bytes {
            return Err(MimeError::TotalAttachmentsTooLarge {
                size: total_bytes,
                limit: limits.max_total_attachment_bytes,
            });
        }

        let content_type = part.content_type().map_or_else(
            || "application/octet-stream".to_owned(),
            |ct| {
                let mut s = ct.ctype().to_ascii_lowercase();
                if let Some(sub) = ct.subtype() {
                    s.push('/');
                    s.push_str(&sub.to_ascii_lowercase());
                }
                s
            },
        );

        let filename = part.attachment_name().and_then(fsname::sanitize_filename);
        let content_id = content_id_of(part).map(strip_angle_brackets);
        let disposition_inline = part
            .content_disposition()
            .is_some_and(mail_parser::ContentType::is_inline);
        let is_inline = content_id.is_some() || disposition_inline;

        out.push(Attachment {
            filename,
            content_type,
            content_id,
            is_inline,
            size: data.len(),
            data: data.to_vec(),
        });
    }
    Ok(out)
}

/// Reads a part's `Content-ID` header, if present.
fn content_id_of<'a>(part: &'a mail_parser::MessagePart<'_>) -> Option<&'a str> {
    part.headers()
        .iter()
        .find(|h| matches!(h.name, HeaderName::ContentId))
        .and_then(|h| h.value.as_text())
}

/// Strips a single pair of surrounding angle brackets and trims whitespace,
/// e.g. `<logo@host>` → `logo@host`.
fn strip_angle_brackets(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_owned()
}

/// Builds the display/threading envelope from the parsed headers.
fn extract_envelope(message: &Message<'_>) -> Envelope {
    Envelope {
        message_id: message.message_id().map(ToOwned::to_owned),
        in_reply_to: message.in_reply_to().as_text().map(strip_angle_brackets),
        references: reference_ids(message),
        from: collect_addresses(message.from()),
        reply_to: collect_addresses(message.reply_to()),
        to: collect_addresses(message.to()),
        cc: collect_addresses(message.cc()),
        bcc: collect_addresses(message.bcc()),
        subject: message.subject().map(ToOwned::to_owned),
        date: message
            .date()
            .filter(|d| d.is_valid())
            .map(mail_parser::DateTime::to_timestamp),
    }
}

/// Collects `References` ids (brackets stripped), handling both the list and
/// single-value forms.
fn reference_ids(message: &Message<'_>) -> Vec<String> {
    let refs = message.references();
    if let Some(list) = refs.as_text_list() {
        list.iter().map(|r| strip_angle_brackets(r)).collect()
    } else if let Some(one) = refs.as_text() {
        vec![strip_angle_brackets(one)]
    } else {
        Vec::new()
    }
}

/// Converts a `mail-parser` address field into core [`Address`]es, flattening
/// groups and dropping entries with no addr-spec.
fn collect_addresses(field: Option<&MpAddress<'_>>) -> Vec<Address> {
    let Some(field) = field else {
        return Vec::new();
    };
    field
        .iter()
        .filter_map(|addr| {
            addr.address.as_ref().map(|a| Address {
                name: addr
                    .name
                    .as_ref()
                    .map(|n| n.trim().to_owned())
                    .filter(|n| !n.is_empty()),
                address: a.trim().to_owned(),
            })
        })
        .filter(|a| !a.address.is_empty())
        .collect()
}
