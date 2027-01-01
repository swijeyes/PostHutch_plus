//! Errors returned by the parser. Every failure mode is explicit; the parser
//! never panics on untrusted input (plan, Section 9.2).

/// Why a message could not be turned into a [`crate::ParsedMessage`].
///
/// All variants mean "rejected" — the parser rejects rather than silently
/// truncating hostile input.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum MimeError {
    /// The raw message exceeded [`crate::Limits::max_message_bytes`].
    #[error("message is {size} bytes, over the {limit}-byte limit")]
    MessageTooLarge { size: usize, limit: usize },

    /// MIME nesting exceeded [`crate::Limits::max_depth`].
    #[error("MIME nesting deeper than the limit of {limit}")]
    TooDeep { limit: usize },

    /// The part count exceeded [`crate::Limits::max_parts`].
    #[error("more than {limit} MIME parts")]
    TooManyParts { limit: usize },

    /// A single part's header count exceeded [`crate::Limits::max_headers`].
    #[error("a part has more than {limit} headers")]
    TooManyHeaders { limit: usize },

    /// A decoded attachment exceeded [`crate::Limits::max_attachment_bytes`].
    #[error("an attachment is {size} bytes, over the {limit}-byte limit")]
    AttachmentTooLarge { size: usize, limit: usize },

    /// Total decoded attachment bytes exceeded [`crate::Limits::max_total_attachment_bytes`].
    #[error("total attachments are {size} bytes, over the {limit}-byte limit")]
    TotalAttachmentsTooLarge { size: usize, limit: usize },

    /// The raw HTML body exceeded [`crate::Limits::max_html_bytes`].
    #[error("HTML body is {size} bytes, over the {limit}-byte limit")]
    HtmlTooLarge { size: usize, limit: usize },

    /// `mail-parser` could not parse the bytes as a message at all.
    #[error("the message could not be parsed")]
    Unparseable,
}
