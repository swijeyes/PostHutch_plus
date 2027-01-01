//! Hard limits applied to every message. Treat the network as hostile: bound
//! sizes, depth, and counts, and reject anything over the limit rather than
//! truncating (plan, Section 9.2).

/// Resource limits for parsing one message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum raw message size in bytes, checked before parsing.
    pub max_message_bytes: usize,
    /// Maximum MIME nesting depth (multipart within multipart, nested
    /// `message/rfc822`).
    pub max_depth: usize,
    /// Maximum total number of MIME parts, across nested messages.
    pub max_parts: usize,
    /// Maximum header count for any single part.
    pub max_headers: usize,
    /// Maximum decoded size of any single attachment, in bytes.
    pub max_attachment_bytes: usize,
    /// Maximum total decoded bytes across all attachments in one message.
    pub max_total_attachment_bytes: usize,
    /// Maximum raw HTML body size passed to the HTML sanitiser, in bytes.
    pub max_html_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            // 50 MiB whole message; generous but bounded.
            max_message_bytes: 50 * 1024 * 1024,
            // Deeply nested MIME beyond this is almost certainly an attack.
            max_depth: 20,
            max_parts: 1_000,
            max_headers: 1_000,
            // 25 MiB per decoded attachment.
            max_attachment_bytes: 25 * 1024 * 1024,
            // 50 MiB total decoded attachments across all parts.
            max_total_attachment_bytes: 50 * 1024 * 1024,
            // 4 MiB raw HTML body cap before running the HTML5 sanitiser.
            max_html_bytes: 4 * 1024 * 1024,
        }
    }
}

/// How to turn a raw message into a render model.
///
/// `Default` gives default [`Limits`] and `allow_remote_content = false`
/// (remote content blocked until the user opts in per message or per sender;
/// plan, Section 9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ParseOptions {
    /// Resource limits.
    pub limits: Limits,
    /// Whether remote (`http`/`https`) resources in HTML are allowed.
    pub allow_remote_content: bool,
}
