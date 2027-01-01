//! Building outgoing RFC 5322 messages with `mail-builder`.
//!
//! Every user-supplied value is validated **before** it reaches the
//! builder: addresses must be strict ASCII `dot-atom@domain`, and display
//! names, subject, file names and references must not contain CR, LF, NUL
//! or any other control character (TAB excepted). Values are rejected, not
//! stripped, so header injection cannot be smuggled through normalisation
//! (plan 6.3). `Bcc` recipients go only into the envelope, never a header.
//! The `Message-ID` uses the sender's domain and 128 random bits.

use mail_builder::headers::address::Address as MbAddress;
use mail_builder::MessageBuilder;
use rustls::crypto::CryptoProvider;

use crate::address::{
    domain_of, validate_address, validate_content_type, validate_header_text, validate_message_id,
};
use crate::error::{Result, SmtpError};

/// Longest subject / display name / file name we accept.
const MAX_TEXT: usize = 998;

/// A mailbox (`Name <addr>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mailbox {
    pub name: Option<String>,
    pub address: String,
}

impl Mailbox {
    /// Bare address.
    pub fn new(address: impl Into<String>) -> Self {
        Self {
            name: None,
            address: address.into(),
        }
    }

    /// Address with a display name.
    pub fn named(name: impl Into<String>, address: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            address: address.into(),
        }
    }
}

/// A file attached to an outgoing message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingAttachment {
    pub filename: String,
    pub content_type: String,
    pub data: Vec<u8>,
    /// When set, emitted as an inline MIME part with `Content-ID: <inline_cid>`.
    pub inline_cid: Option<String>,
}

/// What the user composed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutgoingMessage {
    pub from: Option<Mailbox>,
    pub to: Vec<Mailbox>,
    pub cc: Vec<Mailbox>,
    /// Envelope-only recipients; never written to a header.
    pub bcc: Vec<Mailbox>,
    pub reply_to: Option<Mailbox>,
    pub subject: String,
    pub text_body: String,
    pub html_body: Option<String>,
    /// `Message-ID`s (without brackets) of the message being replied to.
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<OutgoingAttachment>,
}

/// A message ready for the outbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composed {
    /// The RFC 5322 bytes (CRLF line endings).
    pub raw: Vec<u8>,
    /// Generated `Message-ID` without brackets.
    pub message_id: String,
    /// `MAIL FROM` address.
    pub envelope_from: String,
    /// `RCPT TO` addresses (To + Cc + Bcc, de-duplicated, in order).
    pub recipients: Vec<String>,
}

fn checked_mailbox(m: &Mailbox, field: &'static str) -> Result<MbAddress<'static>> {
    let addr = validate_address(&m.address, field)?.to_owned();
    match &m.name {
        Some(name) if !name.is_empty() => {
            let name = validate_header_text(name, "display name", MAX_TEXT)?.to_owned();
            Ok(MbAddress::new_address(Some(name), addr))
        }
        _ => Ok(MbAddress::new_address(None::<String>, addr)),
    }
}

fn checked_list(list: &[Mailbox], field: &'static str) -> Result<Option<MbAddress<'static>>> {
    match list {
        [] => Ok(None),
        [one] => checked_mailbox(one, field).map(Some),
        many => Ok(Some(MbAddress::new_list(
            many.iter()
                .map(|m| checked_mailbox(m, field))
                .collect::<Result<Vec<_>>>()?,
        ))),
    }
}

/// 128 random bits as hex, from the TLS crypto provider's CSPRNG.
fn random_hex() -> Result<String> {
    let mut buf = [0u8; 16];
    let provider: CryptoProvider = rustls::crypto::ring::default_provider();
    provider
        .secure_random
        .fill(&mut buf)
        .map_err(|_| SmtpError::InvalidArgument("random source"))?;
    let mut out = String::with_capacity(32);
    for b in buf {
        for nibble in [b >> 4, b & 0x0f] {
            out.push(char::from_digit(u32::from(nibble), 16).unwrap_or('0'));
        }
    }
    Ok(out)
}

/// Generates `<random>@<sender domain>` (without brackets).
pub fn new_message_id(from: &str) -> Result<String> {
    let domain =
        domain_of(validate_address(from, "sender")?).ok_or(SmtpError::InvalidArgument("sender"))?;
    Ok(format!("{}.posthutch@{domain}", random_hex()?))
}

/// Validates and builds the message. `date` is Unix seconds.
pub fn build(msg: &OutgoingMessage, date: i64) -> Result<Composed> {
    let from = msg
        .from
        .as_ref()
        .ok_or(SmtpError::InvalidArgument("sender"))?;
    let message_id = new_message_id(&from.address)?;
    build_with(msg, date, message_id, true)
}

/// Builds the copy of a draft filed in a Drafts mailbox: the same
/// validation as [`build`], but recipients are optional and the caller
/// supplies the `Message-ID` (a fresh one per saved version). `Bcc` is
/// never written to a header here either; the typed draft keeps it.
pub fn build_draft(msg: &OutgoingMessage, date: i64, message_id: &str) -> Result<Composed> {
    let message_id = validate_message_id(message_id, "Message-ID")?.to_owned();
    build_with(msg, date, message_id, false)
}

fn build_with(
    msg: &OutgoingMessage,
    date: i64,
    message_id: String,
    require_recipients: bool,
) -> Result<Composed> {
    let from = msg
        .from
        .as_ref()
        .ok_or(SmtpError::InvalidArgument("sender"))?;
    let from_hdr = checked_mailbox(from, "sender")?;
    let to = checked_list(&msg.to, "recipient")?;
    let cc = checked_list(&msg.cc, "recipient")?;
    for b in &msg.bcc {
        validate_address(&b.address, "recipient")?;
    }
    let reply_to = msg
        .reply_to
        .as_ref()
        .map(|m| checked_mailbox(m, "reply-to"))
        .transpose()?;
    let subject = validate_header_text(&msg.subject, "subject", MAX_TEXT)?;
    if msg.text_body.contains('\0') || msg.html_body.as_deref().is_some_and(|h| h.contains('\0')) {
        return Err(SmtpError::InvalidArgument("body"));
    }

    let mut recipients: Vec<String> = Vec::new();
    for m in msg.to.iter().chain(&msg.cc).chain(&msg.bcc) {
        if !recipients
            .iter()
            .any(|r| r.eq_ignore_ascii_case(&m.address))
        {
            recipients.push(m.address.clone());
        }
    }
    if require_recipients && recipients.is_empty() {
        return Err(SmtpError::InvalidArgument("recipient count"));
    }

    let mut b = MessageBuilder::new()
        .from(from_hdr)
        .subject(subject.to_owned())
        .date(date)
        .message_id(message_id.clone())
        .text_body(msg.text_body.clone());
    if let Some(to) = to {
        b = b.to(to);
    }
    if let Some(cc) = cc {
        b = b.cc(cc);
    }
    if let Some(rt) = reply_to {
        b = b.reply_to(rt);
    }
    if let Some(irt) = &msg.in_reply_to {
        b = b.in_reply_to(validate_message_id(irt, "In-Reply-To")?.to_owned());
    }
    if !msg.references.is_empty() {
        let refs = msg
            .references
            .iter()
            .map(|r| validate_message_id(r, "References").map(str::to_owned))
            .collect::<Result<Vec<_>>>()?;
        b = b.references(refs);
    }
    if let Some(html) = &msg.html_body {
        b = b.html_body(html.clone());
    }
    for a in &msg.attachments {
        let name = validate_header_text(&a.filename, "attachment file name", 255)?;
        if name.is_empty() || name.contains(['/', '\\']) {
            return Err(SmtpError::InvalidArgument("attachment file name"));
        }
        let ct = validate_content_type(&a.content_type)?;
        if let Some(cid) = &a.inline_cid {
            let cid = validate_header_text(cid, "content id", 255)?;
            if cid.is_empty()
                || cid
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '<' | '>'))
            {
                return Err(SmtpError::InvalidArgument("content id"));
            }
            b = b.inline(ct.to_owned(), cid.to_owned(), a.data.clone());
        } else {
            b = b.attachment(ct.to_owned(), name.to_owned(), a.data.clone());
        }
    }
    let raw = b
        .write_to_vec()
        .map_err(|_| SmtpError::InvalidArgument("message"))?;
    Ok(Composed {
        raw,
        message_id,
        envelope_from: from.address.clone(),
        recipients,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn base() -> OutgoingMessage {
        OutgoingMessage {
            from: Some(Mailbox::named("Alice Example", "alice@example.com")),
            to: vec![Mailbox::new("bob@example.org")],
            cc: vec![Mailbox::named("Carol", "carol@example.net")],
            bcc: vec![Mailbox::new("dave@example.net")],
            subject: "Quarterly report — ünïcode".into(),
            text_body: "Hello Bob,\n.\nline with lone dot above\n".into(),
            ..OutgoingMessage::default()
        }
    }

    fn headers(raw: &[u8]) -> String {
        let s = String::from_utf8_lossy(raw);
        s.split("\r\n\r\n").next().unwrap().to_owned()
    }

    #[test]
    fn builds_a_parseable_message_without_bcc_header() {
        let c = build(&base(), 1_700_000_000).unwrap();
        assert_eq!(
            c.recipients,
            ["bob@example.org", "carol@example.net", "dave@example.net"]
        );
        assert!(c.message_id.ends_with("@example.com"));
        let h = headers(&c.raw);
        assert!(!h.to_ascii_lowercase().contains("bcc"), "{h}");
        assert!(!h.contains("dave@"), "{h}");
        assert!(h.contains(&format!("<{}>", c.message_id)));
        let parsed =
            posthutch_mime::parse(&c.raw, &posthutch_mime::ParseOptions::default()).unwrap();
        assert_eq!(
            parsed.envelope.subject.as_deref(),
            Some("Quarterly report — ünïcode")
        );
        assert_eq!(
            parsed.envelope.message_id.as_deref(),
            Some(c.message_id.as_str())
        );
        assert_eq!(parsed.envelope.to[0].address, "bob@example.org");
        // CRLF only, no line over 998 octets.
        assert!(c
            .raw
            .split(|&b| b == b'\n')
            .all(|l| l.len() <= 999 && !l[..l.len().saturating_sub(1)].contains(&b'\r')));
    }

    #[test]
    fn header_injection_is_rejected_not_stripped() {
        let mut m = base();
        m.subject = "hi\r\nBcc: victim@example.com".into();
        assert!(matches!(
            build(&m, 0),
            Err(SmtpError::InvalidArgument("subject"))
        ));
        let mut m = base();
        m.to[0].name = Some("Bob\nX-Evil: 1".into());
        assert!(build(&m, 0).is_err());
        let mut m = base();
        m.to[0].address = "bob@example.org>\r\nRCPT TO:<x@evil".into();
        assert!(build(&m, 0).is_err());
        let mut m = base();
        m.bcc[0].address = "x@evil\r\n".into();
        assert!(build(&m, 0).is_err());
        let mut m = base();
        m.in_reply_to = Some("a@b>\r\nX: y".into());
        assert!(build(&m, 0).is_err());
        let mut m = base();
        m.attachments.push(OutgoingAttachment {
            filename: "../../etc/passwd".into(),
            content_type: "text/plain".into(),
            data: b"x".to_vec(),
            inline_cid: None,
        });
        assert!(build(&m, 0).is_err());
        let mut m = base();
        m.attachments.push(OutgoingAttachment {
            filename: "a.txt".into(),
            content_type: "text/plain\r\nX: y".into(),
            data: b"x".to_vec(),
            inline_cid: None,
        });
        assert!(build(&m, 0).is_err());
        let mut m = base();
        m.from = None;
        assert!(build(&m, 0).is_err());
        let mut m = base();
        m.to.clear();
        m.cc.clear();
        m.bcc.clear();
        assert!(build(&m, 0).is_err());
    }

    #[test]
    fn attachments_and_html_are_encoded() {
        let mut m = base();
        m.text_body = "Grüße aus Köln — naïve café\n".into();
        m.html_body = Some("<p>Hello</p>".into());
        m.attachments.push(OutgoingAttachment {
            filename: "rapport été.pdf".into(),
            content_type: "application/pdf".into(),
            data: vec![0u8, 255, 1, 2, 3],
            inline_cid: None,
        });
        let c = build(&m, 0).unwrap();
        let parsed =
            posthutch_mime::parse(&c.raw, &posthutch_mime::ParseOptions::default()).unwrap();
        assert_eq!(parsed.attachments.len(), 1);
        assert_eq!(parsed.attachments[0].data, vec![0u8, 255, 1, 2, 3]);
        assert!(c.raw.is_ascii(), "7-bit safe output");
    }

    #[test]
    fn drafts_need_no_recipients_but_keep_every_other_rule() {
        let mut m = base();
        m.to.clear();
        m.cc.clear();
        let c = build_draft(&m, 0, "v1.posthutch@example.com").unwrap();
        assert_eq!(c.message_id, "v1.posthutch@example.com");
        let h = headers(&c.raw);
        assert!(h.contains("<v1.posthutch@example.com>"));
        assert!(!h.to_ascii_lowercase().contains("bcc"), "{h}");
        assert!(build_draft(&m, 0, "bad id\r\nX: y").is_err());
        m.subject = "x\r\nBcc: a@b".into();
        assert!(build_draft(&m, 0, "v2.posthutch@example.com").is_err());
    }

    #[test]
    fn long_body_lines_are_encoded_within_the_smtp_line_limit() {
        let mut m = base();
        m.text_body = format!("{}\n{}\n", "x".repeat(5000), "ü".repeat(3000));
        let c = build(&m, 0).unwrap();
        assert!(c.raw.split(|&b| b == b'\n').all(|l| l.len() <= 999));
        let parsed =
            posthutch_mime::parse(&c.raw, &posthutch_mime::ParseOptions::default()).unwrap();
        assert!(parsed.text_body.unwrap().contains(&"x".repeat(5000)));
    }

    #[test]
    fn display_names_cannot_add_header_addresses() {
        // A display name (e.g. copied from hostile mail into a reply) with
        // quotes, commas, and an address is quoted, never parsed as more
        // recipients.
        let mut m = base();
        m.to = vec![
            Mailbox::named("Bob\" <evil@x.example>, \"y", "bob@example.org"),
            Mailbox::named("a,b;c<d>@e\\", "c@example.org"),
        ];
        let c = build(&m, 0).unwrap();
        let parsed =
            posthutch_mime::parse(&c.raw, &posthutch_mime::ParseOptions::default()).unwrap();
        let to: Vec<&str> = parsed
            .envelope
            .to
            .iter()
            .map(|a| a.address.as_str())
            .collect();
        assert_eq!(to, ["bob@example.org", "c@example.org"]);
        assert!(headers(&c.raw).contains(r#""Bob\" <evil@x.example>, \"y" <bob@example.org>"#));
    }

    #[test]
    fn message_ids_are_unique_and_use_the_sender_domain() {
        let a = new_message_id("x@example.com").unwrap();
        let b = new_message_id("x@example.com").unwrap();
        assert_ne!(a, b);
        assert!(a.ends_with("@example.com"));
        assert!(validate_message_id(&a, "id").is_ok());
    }
}
