//! The normalised, already-sanitised render model the UI consumes. The UI
//! never sees raw MIME or raw HTML (plan, Sections 6.5 and 9.3).

use posthutch_core::Envelope;

/// HTML that has passed through [`crate::sanitize_html`]. The only way to
/// obtain one is from the sanitiser, so holding a `SanitizedHtml` is proof the
/// string is safe to hand to the (further hardened) `WKWebView`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedHtml(String);

impl SanitizedHtml {
    /// Wraps an already-sanitised string. Crate-private so no caller outside
    /// the sanitiser can forge the safety invariant.
    pub(crate) fn new_unchecked(html: String) -> Self {
        Self(html)
    }

    /// The sanitised HTML.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the wrapper, returning the sanitised HTML.
    pub fn into_string(self) -> String {
        self.0
    }
}

/// A decoded attachment or inline part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// Sanitised basename (path separators, control, and bidi chars removed),
    /// or `None` when no usable name was present.
    pub filename: Option<String>,
    /// MIME type, e.g. `application/pdf` or `image/png` (lowercased).
    pub content_type: String,
    /// `Content-ID` (angle brackets stripped) for inline `cid:` references.
    pub content_id: Option<String>,
    /// Whether the part is inline (referenced from the body) rather than a
    /// downloadable attachment.
    pub is_inline: bool,
    /// Decoded size in bytes (equals `data.len()`).
    pub size: usize,
    /// Decoded content.
    pub data: Vec<u8>,
}

/// What the sanitiser did with remote resources, for the UI's privacy banner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// Whether remote content was permitted for this render.
    pub remote_allowed: bool,
    /// Number of remote (`http`/`https`) resources removed because remote
    /// content was blocked.
    pub blocked_remote_resources: usize,
}

/// A fully parsed, sanitised message ready for display and storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMessage {
    /// Decoded header fields for display and threading.
    pub envelope: Envelope,
    /// The best plain-text body, decoded, if any.
    pub text_body: Option<String>,
    /// The sanitised HTML body, if the message had one.
    pub html: Option<SanitizedHtml>,
    /// Remote-content outcome for the HTML render.
    pub render_stats: RenderStats,
    /// Attachments and inline parts (distinguished by [`Attachment::is_inline`]).
    pub attachments: Vec<Attachment>,
}

impl ParsedMessage {
    /// Iterator over the downloadable (non-inline) attachments.
    pub fn downloadable(&self) -> impl Iterator<Item = &Attachment> {
        self.attachments.iter().filter(|a| !a.is_inline)
    }

    /// Iterator over the inline (`cid:`-referenced) parts.
    pub fn inline_parts(&self) -> impl Iterator<Item = &Attachment> {
        self.attachments.iter().filter(|a| a.is_inline)
    }
}
