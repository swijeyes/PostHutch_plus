//! The WebView hardening contract (plan 9.3), core side.
//!
//! The core builds the complete document the `WKWebView` loads, so the
//! Content-Security-Policy is not something the UI can forget:
//! - the CSP `<meta>` is the first element of `<head>`, before any content;
//! - `default-src 'none'`: no scripts, frames, objects, fonts, media,
//!   connections, forms, or base URL;
//! - images only from `cid:` (served by the app's scheme handler from the
//!   current message) and `data:` — plus `http:`/`https:` only when the user
//!   opted in for this message or sender;
//! - the one stylesheet is ours, allowed by its SHA-256 hash (the sanitiser
//!   strips every author style anyway, ADR-0009). It includes the themed
//!   scroll bar (0.5, ADR-0082), generated from the closed [`BodyScroller`]
//!   enums only — never from caller text or message content — with no URL
//!   of any kind;
//! - `<meta name="referrer" content="no-referrer">`.
//!
//! The body is either sanitised HTML ([`posthutch_mime::SanitizedHtml`],
//! the only type accepted) or HTML-escaped plain text. The Swift side
//! (`apps/macos/Posthutch/WebView/`) enforces the rest: JavaScript off,
//! non-persistent data store, no `file://`, navigation cancelled except the
//! initial load, the `cid:` handler, and a content blocker for remote loads.

use std::fmt::Write as _;
use std::sync::LazyLock;

use base64::Engine as _;
use posthutch_mime::SanitizedHtml;
use sha2::{Digest, Sha256};

/// The custom URL scheme for inline parts.
pub const CID_SCHEME: &str = "cid";

/// Inline part types the `cid:` handler may serve: `(accepted type,
/// canonical type sent to WebKit)`.
const INLINE_IMAGE_TYPES: &[(&str, &str)] = &[
    ("image/png", "image/png"),
    ("image/jpeg", "image/jpeg"),
    ("image/jpg", "image/jpeg"),
    ("image/pjpeg", "image/jpeg"),
    ("image/gif", "image/gif"),
    ("image/webp", "image/webp"),
    ("image/bmp", "image/bmp"),
];

/// Our only stylesheet (readability; no URLs, no imports). The body font is
/// the system sans (ADR-0091) on a bare type selector, the lowest-specificity
/// author rule, so anything a message may still say about fonts (e.g. a
/// `<font face>` on a descendant) wins; plain text keeps its monospace `pre`.
const BASE_CSS: &str = "html{color-scheme:light dark}\
body{font:13px/1.4 -apple-system,\"Helvetica Neue\",Helvetica,sans-serif;margin:12px;word-wrap:break-word;overflow-wrap:anywhere}\
pre{white-space:pre-wrap;font:12px ui-monospace,Menlo,monospace;margin:0}\
img{max-width:100%;height:auto}\
blockquote{margin:0 0 0 8px;padding-left:8px;border-left:2px solid #999}\
.xm-att{display:flex;flex-wrap:wrap;gap:12px;margin-top:16px;padding-top:12px;border-top:1px solid #9996}\
.xm-att figure{margin:0}\
.xm-att img{max-height:360px;border-radius:4px}\
.xm-att figcaption{font-size:11px;opacity:.7}\
.xm-att-text{width:100%;margin-top:10px;border:1px solid #9995;border-radius:6px;overflow:hidden}\
.xm-att-text-hdr{font-size:11px;font-weight:600;padding:5px 10px;background:#8882;border-bottom:1px solid #9994}\
.xm-att-text pre{padding:10px;max-height:320px;overflow:auto;font-size:11.5px;line-height:1.45}\
.xm-att-pdf{margin-top:16px;padding-top:12px;border-top:1px solid #9996}\
.xm-att-pdf figure{margin:0 0 12px 0}\
.xm-att-pdf img{max-width:100%;height:auto;border:1px solid #9995;border-radius:4px}\
.xm-att-pdf figcaption{font-size:11px;opacity:.7;margin-top:4px}";

/// `cid:` names the core gives image attachments it shows inline after the
/// body (0.2): `posthutch-attachment-<index>@local`. The handler resolves
/// them by attachment index of the current message, allow-listed types only.
pub const ATTACHMENT_CID_PREFIX: &str = "posthutch-attachment-";
pub const ATTACHMENT_CID_SUFFIX: &str = "@local";
/// Most attachments shown inline in one message.
pub const MAX_INLINE_ATTACHMENTS: usize = 24;

/// `'sha256-…'` of a stylesheet, for the CSP's `style-src`.
fn style_hash(css: &str) -> String {
    let digest = Sha256::digest(css.as_bytes());
    format!(
        "'sha256-{}'",
        base64::engine::general_purpose::STANDARD.encode(digest)
    )
}

static DEFAULT_STYLESHEET: LazyLock<String> = LazyLock::new(|| stylesheet(BodyScroller::default()));

/// The CSP for a render with the default scroll bar. `allow_remote` adds
/// `http:`/`https:` images only.
#[must_use]
pub fn content_security_policy(allow_remote: bool) -> String {
    csp_for(&DEFAULT_STYLESHEET, allow_remote)
}

/// The CSP for a render whose only stylesheet is `css`. Every directive is
/// fixed; only the stylesheet's hash varies with the scroll-bar choice.
fn csp_for(css: &str, allow_remote: bool) -> String {
    let img = if allow_remote {
        "cid: data: https: http:"
    } else {
        "cid: data:"
    };
    format!(
        "default-src 'none'; img-src {img}; style-src {}; script-src 'none'; \
         object-src 'none'; frame-src 'none'; child-src 'none'; font-src 'none'; \
         media-src 'none'; connect-src 'none'; form-action 'none'; base-uri 'none'",
        style_hash(css)
    )
}

// ---- themed scroll bar (0.5, ADR-0082) ------------------------------------

/// Scroll-bar look inside message bodies, matching the app's NSScroller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, uniffi::Enum)]
pub enum ScrollerStyle {
    /// Muted 10.x blue gel (default).
    #[default]
    Aqua,
    /// The same gel in greys.
    Graphite,
    /// Flat fills; arrow buttons follow [`ScrollerWeight`].
    Flat,
}

/// Arrow-button fill weight of the Flat style (ignored by the gel styles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, uniffi::Enum)]
pub enum ScrollerWeight {
    Lightest,
    #[default]
    Light,
    Medium,
    Solid,
}

/// Light or dark colours, or both by `prefers-color-scheme` (the web
/// view's effective appearance).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, uniffi::Enum)]
pub enum ScrollerScheme {
    #[default]
    Auto,
    Light,
    Dark,
}

/// Where the two arrow buttons sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, uniffi::Enum)]
pub enum ScrollerArrows {
    /// Both at the bottom / right end (default).
    #[default]
    Together,
    /// One at each end.
    Split,
}

/// The message-body scroll bar: a closed choice (style × weight × scheme ×
/// arrows). Set with `PosthutchCore::set_body_scroller`; applies to bodies
/// rendered afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, uniffi::Record)]
pub struct BodyScroller {
    pub style: ScrollerStyle,
    pub weight: ScrollerWeight,
    pub scheme: ScrollerScheme,
    pub arrows: ScrollerArrows,
}

/// Every colour of one scroll-bar variant (`#rrggbb` literals from this
/// file only).
struct ScrollPalette {
    /// Knob gradient stops across the bar (gel) or one flat fill.
    knob: &'static [&'static str],
    /// Arrow-button fill stops (gel: same as the knob).
    button: &'static [&'static str],
    border: &'static str,
    glyph: &'static str,
    /// Glyph colour when there is nothing to scroll.
    glyph_disabled: &'static str,
    track: [&'static str; 2],
    track_border: &'static str,
}

const AQUA_LIGHT: &[&str] = &[
    "#6a8ec2", "#93b3dd", "#d3e2f4", "#b3cbea", "#87a8d6", "#6d90c3",
];
const AQUA_DARK: &[&str] = &[
    "#3d5a86", "#5a78a6", "#8aa6cb", "#6f8db8", "#4a6894", "#3d5a86",
];
const GRAPHITE_LIGHT: &[&str] = &[
    "#6f7782", "#a3a9b1", "#d6dade", "#b9bec5", "#8c939c", "#727a85",
];
const GRAPHITE_DARK: &[&str] = &[
    "#45494f", "#6a6f76", "#8f959c", "#777c83", "#55595f", "#45494f",
];
static FLAT_FILLS_LIGHT: [&str; 4] = ["#dcebff", "#b6daff", "#78bbff", "#0a84ff"];
static FLAT_FILLS_DARK: [&str; 4] = ["#363638", "#505053", "#7b7b7f", "#c9c9cf"];
const TRACK_LIGHT: ([&str; 2], &str) = (["#dedede", "#f7f7f7"], "#b9b9b9");
const TRACK_DARK: ([&str; 2], &str) = (["#1a1a1c", "#2a2a2d"], "#0d0d0e");

fn weight_index(w: ScrollerWeight) -> usize {
    match w {
        ScrollerWeight::Lightest => 0,
        ScrollerWeight::Light => 1,
        ScrollerWeight::Medium => 2,
        ScrollerWeight::Solid => 3,
    }
}

fn palette(style: ScrollerStyle, weight: ScrollerWeight, dark: bool) -> ScrollPalette {
    let (track, track_border) = if dark { TRACK_DARK } else { TRACK_LIGHT };
    match style {
        ScrollerStyle::Aqua | ScrollerStyle::Graphite => {
            let (stops, border, glyph, glyph_disabled) = match (style, dark) {
                (ScrollerStyle::Aqua, false) => (AQUA_LIGHT, "#5a7bab", "#2a4670", "#8fa3c0"),
                (ScrollerStyle::Aqua, true) => (AQUA_DARK, "#22385a", "#eaf1fb", "#7d8ea8"),
                (_, false) => (GRAPHITE_LIGHT, "#5d646d", "#2b3036", "#9a9fa6"),
                (_, true) => (GRAPHITE_DARK, "#202326", "#eceef0", "#7c8086"),
            };
            ScrollPalette {
                knob: stops,
                button: stops,
                border,
                glyph,
                glyph_disabled,
                track,
                track_border,
            }
        }
        ScrollerStyle::Flat => {
            let i = weight_index(weight);
            let fills: &'static [&'static str] = if dark {
                &FLAT_FILLS_DARK
            } else {
                &FLAT_FILLS_LIGHT
            };
            // Soft glyph on the two lighter fills, strong on the others
            // (as `Palette.scrollGlyph` in the app).
            let glyph = match (dark, i <= 1) {
                (false, true) => "#0a84ff",
                (false, false) => "#ffffff",
                (true, true) => "#e9e9ee",
                (true, false) => "#1c1c1e",
            };
            let knob: &'static [&'static str] = if dark { &["#7b7b7f"] } else { &["#78bbff"] };
            ScrollPalette {
                knob,
                button: fills.get(i..=i).unwrap_or(knob),
                // Flat: no outline (the border takes the knob's colour).
                border: knob.first().copied().unwrap_or("#808080"),
                glyph,
                glyph_disabled: if dark { "#6e6e73" } else { "#9cc8f5" },
                track,
                track_border,
            }
        }
    }
}

/// Maps a part's declared type to the canonical type the `cid:` handler may
/// serve, or `None` if inline serving is not allowed for it.
#[must_use]
pub fn inline_mime_type(declared: &str) -> Option<&'static str> {
    let base = declared
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    INLINE_IMAGE_TYPES
        .iter()
        .find(|(t, _)| *t == base)
        .map(|(_, canonical)| *canonical)
}

/// HTML-escapes text for element content and attribute values.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Gel stop positions (percent across the bar).
const GEL_POSITIONS: [u8; 6] = [0, 30, 45, 55, 80, 100];

/// A `linear-gradient` across the bar from palette stops (one stop: flat).
fn gradient(direction: &str, stops: &[&str]) -> String {
    let parts: Vec<String> = match stops {
        [one] => vec![(*one).to_owned(), (*one).to_owned()],
        _ if stops.len() == GEL_POSITIONS.len() => stops
            .iter()
            .zip(GEL_POSITIONS)
            .map(|(c, p)| format!("{c} {p}%"))
            .collect(),
        _ => stops.iter().map(|c| (*c).to_owned()).collect(),
    };
    format!("linear-gradient({direction},{})", parts.join(","))
}

/// An arrow glyph drawn with a conic gradient (no image, no URL): a
/// triangle with its apex at `at`, opening over 78 degrees from `from`.
fn glyph(from: i16, at: &str, size: &str, color: &str) -> String {
    format!("conic-gradient(from {from}deg at {at},{color} 0 78deg,transparent 0) center/{size} no-repeat")
}

/// Colour rules for one palette.
fn scroller_colors(p: &ScrollPalette, out: &mut String) {
    let [t0, t1] = p.track;
    let _ = write!(
        out,
        "::-webkit-scrollbar-track:vertical{{background:linear-gradient(to right,{t0},{t1});box-shadow:inset 1px 0 0 {tb}}}\
::-webkit-scrollbar-track:horizontal{{background:linear-gradient(to bottom,{t0},{t1});box-shadow:inset 0 1px 0 {tb}}}\
::-webkit-scrollbar-corner{{background:{t1}}}\
::-webkit-scrollbar-thumb{{box-shadow:inset 0 0 0 1px {b}}}\
::-webkit-scrollbar-thumb:vertical{{background-image:{kv}}}\
::-webkit-scrollbar-thumb:horizontal{{background-image:{kh}}}\
::-webkit-scrollbar-button{{box-shadow:inset 0 0 0 1px {b}}}",
        tb = p.track_border,
        b = p.border,
        kv = gradient("to right", p.knob),
        kh = gradient("to bottom", p.knob),
    );
    for (state, color) in [("", p.glyph), (":disabled", p.glyph_disabled)] {
        let bv = gradient("to right", p.button);
        let bh = gradient("to bottom", p.button);
        let _ = write!(
            out,
            "::-webkit-scrollbar-button:vertical:decrement{state}{{background:{},{bv}}}\
::-webkit-scrollbar-button:vertical:increment{state}{{background:{},{bv}}}\
::-webkit-scrollbar-button:horizontal:decrement{state}{{background:{},{bh}}}\
::-webkit-scrollbar-button:horizontal:increment{state}{{background:{},{bh}}}",
            glyph(141, "50% 0", "8px 5px", color),
            glyph(-39, "50% 100%", "8px 5px", color),
            glyph(51, "0 50%", "5px 8px", color),
            glyph(231, "100% 50%", "5px 8px", color),
        );
    }
}

/// The scroll-bar stylesheet for a choice. Built only from the enums and
/// this file's colour literals; contains no URL and nothing from a message.
/// `overflow-y: scroll` keeps the bar (and its 15 px gutter) always there,
/// so text never runs under it; WebKit draws no knob while there is
/// nothing to scroll and marks the buttons `:disabled` (dimmed glyphs).
#[must_use]
pub fn scroller_css(sc: BodyScroller) -> String {
    let mut out = String::from(
        "html{overflow-y:scroll}\
::-webkit-scrollbar{width:15px;height:15px}\
::-webkit-scrollbar-thumb{border:2px solid transparent;border-radius:8px;background-clip:padding-box}\
::-webkit-scrollbar-thumb:vertical{min-height:24px}\
::-webkit-scrollbar-thumb:horizontal{min-width:24px}\
::-webkit-scrollbar-button{display:none;width:15px;height:15px}",
    );
    out.push_str(match sc.arrows {
        ScrollerArrows::Together => {
            "::-webkit-scrollbar-button:end:decrement,::-webkit-scrollbar-button:end:increment{display:block}"
        }
        ScrollerArrows::Split => {
            "::-webkit-scrollbar-button:start:decrement,::-webkit-scrollbar-button:end:increment{display:block}"
        }
    });
    match sc.scheme {
        ScrollerScheme::Light => scroller_colors(&palette(sc.style, sc.weight, false), &mut out),
        ScrollerScheme::Dark => scroller_colors(&palette(sc.style, sc.weight, true), &mut out),
        ScrollerScheme::Auto => {
            scroller_colors(&palette(sc.style, sc.weight, false), &mut out);
            out.push_str("@media (prefers-color-scheme:dark){");
            scroller_colors(&palette(sc.style, sc.weight, true), &mut out);
            out.push('}');
        }
    }
    out
}

/// Our one stylesheet: readability rules plus the scroll bar.
fn stylesheet(sc: BodyScroller) -> String {
    format!("{BASE_CSS}{}", scroller_css(sc))
}

fn document(body: &str, allow_remote: bool, scroller: BodyScroller) -> String {
    let css = stylesheet(scroller);
    format!(
        "<!DOCTYPE html><html><head>\
<meta http-equiv=\"Content-Security-Policy\" content=\"{}\">\
<meta charset=\"utf-8\">\
<meta name=\"referrer\" content=\"no-referrer\">\
<style>{css}</style></head><body>{body}</body></html>",
        csp_for(&css, allow_remote)
    )
}

/// The document for a sanitised HTML body.
#[must_use]
pub fn html_document(html: &SanitizedHtml, allow_remote: bool, scroller: BodyScroller) -> String {
    document(html.as_str(), allow_remote, scroller)
}

/// A plain-text attachment rendered safely inline as escaped `<pre>`.
#[derive(Debug, Clone, Copy)]
pub struct InlineTextItem<'a> {
    pub name: &'a str,
    pub content: &'a str,
    pub truncated: bool,
}

/// The inline gallery for image attachments: `(index, file name)`. Built
/// entirely by the core; names are escaped; images load only via `cid:`.
#[must_use]
pub fn attachment_gallery(items: &[(u32, Option<&str>)]) -> String {
    attachment_gallery_full(items, &[])
}

/// Inline gallery for both image attachments (`cid:`) and safe escaped
/// plain-text attachments (`<pre>`).
#[must_use]
pub fn attachment_gallery_full(
    images: &[(u32, Option<&str>)],
    texts: &[InlineTextItem<'_>],
) -> String {
    if images.is_empty() && texts.is_empty() {
        return String::new();
    }
    let mut out = String::from("<div class=\"xm-att\">");
    for (index, name) in images.iter().take(MAX_INLINE_ATTACHMENTS) {
        let name = escape(name.unwrap_or("image"));
        let _ = write!(
            out,
            "<figure><img src=\"cid:{ATTACHMENT_CID_PREFIX}{index}{ATTACHMENT_CID_SUFFIX}\" alt=\"{name}\"><figcaption>{name}</figcaption></figure>"
        );
    }
    for item in texts.iter().take(8) {
        let name = escape(item.name);
        let body = escape(item.content);
        let suffix = if item.truncated {
            "\n\n[… truncated]"
        } else {
            ""
        };
        let _ = write!(
            out,
            "<div class=\"xm-att-text\"><div class=\"xm-att-text-hdr\">{name}</div><pre>{body}{suffix}</pre></div>"
        );
    }
    out.push_str("</div>");
    out
}

/// [`html_document`] followed by a core-built attachment gallery.
#[must_use]
pub fn html_document_with_gallery(
    html: &SanitizedHtml,
    allow_remote: bool,
    gallery: &str,
    scroller: BodyScroller,
) -> String {
    document(
        &format!("{}{gallery}", html.as_str()),
        allow_remote,
        scroller,
    )
}

/// [`text_document`] followed by a core-built attachment gallery.
#[must_use]
pub fn text_document_with_gallery(text: &str, gallery: &str, scroller: BodyScroller) -> String {
    document(
        &format!("<pre>{}</pre>{gallery}", escape(text)),
        false,
        scroller,
    )
}

/// The document for a plain-text body (escaped; remote never allowed).
#[must_use]
pub fn text_document(text: &str, scroller: BodyScroller) -> String {
    document(&format!("<pre>{}</pre>", escape(text)), false, scroller)
}

/// Builds a hardened Live Preview document for outgoing composed HTML.
///
/// Always sanitises `raw_html` via [`posthutch_mime::sanitize_compose_html`]
/// first and wraps it with a strict Content-Security-Policy (`script-src 'none'`,
/// `default-src 'none'`, `img-src cid: data:`, no remote fetches, no forms,
/// no frames). Inline style attributes that survived `sanitize_compose_html`
/// (which already strips `url()`, `@import`, `expression()`, etc.) are allowed
/// for preview rendering.
#[must_use]
pub fn compose_preview_document(raw_html: &str) -> String {
    let cleaned = posthutch_mime::sanitize_compose_html(raw_html);
    let csp = "default-src 'none'; img-src cid: data:; style-src 'unsafe-inline'; \
               script-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; \
               font-src 'none'; media-src 'none'; connect-src 'none'; form-action 'none'; \
               base-uri 'none'";
    format!(
        "<!DOCTYPE html><html><head>\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
         <meta charset=\"utf-8\">\
         <meta name=\"referrer\" content=\"no-referrer\">\
         <style>{BASE_CSS}</style>\
         </head><body>{cleaned}</body></html>"
    )
}

/// The WebView rules, exported so the Swift side can assert at runtime that
/// its configuration matches the core's contract.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WebViewPolicy {
    pub javascript_enabled: bool,
    pub persistent_data_store: bool,
    pub file_urls_allowed: bool,
    pub cid_scheme: String,
    /// Canonical MIME types the `cid:` handler may serve.
    pub inline_mime_types: Vec<String>,
    /// URL schemes a clicked link may open (outside the WebView, after the
    /// UI showed the real destination).
    pub openable_link_schemes: Vec<String>,
    pub csp_remote_blocked: String,
    pub csp_remote_allowed: String,
}

/// The WebView hardening contract.
#[uniffi::export]
pub fn webview_policy() -> WebViewPolicy {
    let mut types: Vec<String> = INLINE_IMAGE_TYPES
        .iter()
        .map(|(_, c)| (*c).to_owned())
        .collect();
    types.sort();
    types.dedup();
    WebViewPolicy {
        javascript_enabled: false,
        persistent_data_store: false,
        file_urls_allowed: false,
        cid_scheme: CID_SCHEME.to_owned(),
        inline_mime_types: types,
        openable_link_schemes: vec!["http".into(), "https".into(), "mailto".into()],
        csp_remote_blocked: content_security_policy(false),
        csp_remote_allowed: content_security_policy(true),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn csp_is_first_in_head_and_strict() {
        let doc = text_document("x", BodyScroller::default());
        let head = doc.split("<head>").nth(1).unwrap();
        assert!(head.starts_with("<meta http-equiv=\"Content-Security-Policy\""));
        let csp = content_security_policy(false);
        for d in [
            "default-src 'none'",
            "script-src 'none'",
            "img-src cid: data:;",
            "base-uri 'none'",
            "form-action 'none'",
            "connect-src 'none'",
        ] {
            assert!(csp.contains(d), "{d}");
        }
        assert!(!csp.contains("http"));
        assert!(!csp.contains("unsafe"));
        assert!(content_security_policy(true).contains("img-src cid: data: https: http:"));
        assert!(doc.contains("<meta name=\"referrer\" content=\"no-referrer\">"));
        // The stylesheet hash matches the stylesheet.
        let style = doc
            .split("<style>")
            .nth(1)
            .and_then(|r| r.split("</style>").next())
            .unwrap();
        assert!(csp.contains(&style_hash(style)));
    }

    #[test]
    fn plain_text_is_escaped() {
        let doc = text_document("<script>alert(1)</script> & \"q\"", BodyScroller::default());
        assert!(!doc.contains("<script>"));
        assert!(doc.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; &quot;q&quot;"));
    }

    #[test]
    fn sanitised_html_cannot_relax_the_policy() {
        let raw = "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src *\">\
<script>x()</script><img src=\"http://track.example/p.gif\"><p onclick=\"x()\">hi</p>";
        let (clean, blocked) =
            posthutch_mime::sanitize_html(raw, &std::collections::HashSet::default(), false);
        assert_eq!(blocked, 1);
        let doc = html_document(&clean, false, BodyScroller::default());
        assert_eq!(doc.matches("Content-Security-Policy").count(), 1);
        let body = doc.split("<body>").nth(1).unwrap();
        assert!(!body.contains("script") && !body.contains("onclick") && !body.contains("track."));
    }

    #[test]
    fn inline_types_are_an_allow_list_with_canonical_names() {
        assert_eq!(inline_mime_type("IMAGE/JPG; name=x"), Some("image/jpeg"));
        assert_eq!(inline_mime_type("image/png"), Some("image/png"));
        for bad in ["text/html", "image/svg+xml", "application/javascript", ""] {
            assert_eq!(inline_mime_type(bad), None, "{bad}");
        }
        let p = webview_policy();
        assert!(!p.javascript_enabled && !p.persistent_data_store && !p.file_urls_allowed);
        assert!(!p.inline_mime_types.iter().any(|t| t.contains("svg")));
    }

    fn every_scroller() -> Vec<BodyScroller> {
        let mut all = Vec::new();
        for style in [
            ScrollerStyle::Aqua,
            ScrollerStyle::Graphite,
            ScrollerStyle::Flat,
        ] {
            for weight in [
                ScrollerWeight::Lightest,
                ScrollerWeight::Light,
                ScrollerWeight::Medium,
                ScrollerWeight::Solid,
            ] {
                for scheme in [
                    ScrollerScheme::Auto,
                    ScrollerScheme::Light,
                    ScrollerScheme::Dark,
                ] {
                    for arrows in [ScrollerArrows::Together, ScrollerArrows::Split] {
                        all.push(BodyScroller {
                            style,
                            weight,
                            scheme,
                            arrows,
                        });
                    }
                }
            }
        }
        all
    }

    fn parts(doc: &str) -> (String, String) {
        let csp = doc
            .split("Content-Security-Policy\" content=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .unwrap()
            .to_owned();
        let style = doc
            .split("<style>")
            .nth(1)
            .and_then(|r| r.split("</style>").next())
            .unwrap()
            .to_owned();
        (csp, style)
    }

    /// 0.5 themed scroll bar (ADR-0082): for every enum combination the CSP
    /// is the fixed policy (only our stylesheet's hash differs, and it
    /// matches), the stylesheet loads nothing, and it never depends on the
    /// message.
    #[test]
    fn scroller_css_never_loosens_the_policy() {
        let fixed = |csp: &str| -> String {
            let start = csp.find("'sha256-").unwrap();
            let end = start + csp[start + 1..].find('\'').unwrap() + 2;
            format!("{}<hash>{}", &csp[..start], &csp[end..])
        };
        let baseline = fixed(&content_security_policy(false));
        let baseline_remote = fixed(&content_security_policy(true));
        let combos = every_scroller();
        assert_eq!(combos.len(), 72);
        let mut sheets = std::collections::HashSet::new();
        for sc in combos {
            let doc = text_document("hello", sc);
            let (csp, style) = parts(&doc);
            assert_eq!(fixed(&csp), baseline, "{sc:?}");
            assert_eq!(csp.matches("'sha256-").count(), 1);
            assert!(csp.contains(&style_hash(&style)), "{sc:?}");
            assert!(!csp.contains("unsafe"));
            assert_eq!(doc.matches("<style>").count(), 1);
            assert_eq!(doc.matches("Content-Security-Policy").count(), 1);
            let lower = style.to_ascii_lowercase();
            for bad in [
                "url(",
                "@import",
                "image-set",
                "http",
                "//",
                "\\",
                "expression",
                "@font-face",
                "</",
            ] {
                assert!(!lower.contains(bad), "{sc:?}: {bad}");
            }
            // Same stylesheet whatever the message says.
            let clean = posthutch_mime::sanitize_html(
                "<style>::-webkit-scrollbar{display:none}</style><p style=\"overflow:hidden\">x</p>",
                &std::collections::HashSet::default(),
                false,
            )
            .0;
            let other = html_document_with_gallery(&clean, true, "", sc);
            let (csp2, style2) = parts(&other);
            assert_eq!(style2, style);
            assert_eq!(fixed(&csp2), baseline_remote);
            assert!(!other.split("<body>").nth(1).unwrap().contains("scrollbar"));
            sheets.insert(style);
        }
        // Weight only changes Flat: 3 schemes x 2 arrows x (2 gel + 4 flat).
        assert_eq!(sheets.len(), 36);
    }

    #[test]
    fn scroller_css_has_the_expected_rules() {
        use ScrollerArrows::{Split, Together};
        use ScrollerScheme::{Auto, Dark, Light};
        use ScrollerStyle::{Aqua, Flat, Graphite};
        use ScrollerWeight as W;
        let css = |style, weight, scheme, arrows| {
            scroller_css(BodyScroller {
                style,
                weight,
                scheme,
                arrows,
            })
        };

        let aqua = css(Aqua, W::Light, Light, Together);
        for rule in [
            "html{overflow-y:scroll}",
            "::-webkit-scrollbar{width:15px;height:15px}",
            "border:2px solid transparent;border-radius:8px;background-clip:padding-box",
            "::-webkit-scrollbar-button{display:none;width:15px;height:15px}",
            "::-webkit-scrollbar-button:end:decrement,::-webkit-scrollbar-button:end:increment{display:block}",
            "linear-gradient(to right,#6a8ec2 0%,#93b3dd 30%,#d3e2f4 45%,#b3cbea 55%,#87a8d6 80%,#6d90c3 100%)",
            "inset 0 0 0 1px #5a7bab",
            "linear-gradient(to right,#dedede,#f7f7f7);box-shadow:inset 1px 0 0 #b9b9b9",
            "#2a4670 0 78deg",
            ":disabled{background:conic-gradient",
        ] {
            assert!(aqua.contains(rule), "aqua light missing {rule}");
        }
        assert!(!aqua.contains("@media") && !aqua.contains("#3d5a86"));

        let split = css(Aqua, W::Light, Light, Split);
        assert!(split.contains(
            "::-webkit-scrollbar-button:start:decrement,::-webkit-scrollbar-button:end:increment{display:block}"
        ));
        assert!(!split.contains(":end:decrement,"));

        let aqua_dark = css(Aqua, W::Light, Dark, Together);
        for rule in [
            "#3d5a86 0%",
            "#8aa6cb 45%",
            "inset 0 0 0 1px #22385a",
            "#eaf1fb 0 78deg",
            "#1a1a1c,#2a2a2d",
            "#0d0d0e",
        ] {
            assert!(aqua_dark.contains(rule), "aqua dark missing {rule}");
        }
        let auto = css(Aqua, W::Light, Auto, Together);
        let (light_part, dark_part) = auto
            .split_once("@media (prefers-color-scheme:dark){")
            .unwrap();
        assert!(light_part.contains("#6a8ec2") && !light_part.contains("#3d5a86"));
        assert!(dark_part.contains("#3d5a86") && dark_part.ends_with('}'));

        let graphite = css(Graphite, W::Solid, Light, Together);
        for rule in [
            "#6f7782 0%",
            "#d6dade 45%",
            "#727a85 100%",
            "#5d646d",
            "#2b3036 0 78deg",
        ] {
            assert!(graphite.contains(rule), "graphite missing {rule}");
        }
        let graphite_dark = css(Graphite, W::Light, Dark, Together);
        for rule in ["#45494f 0%", "#8f959c 45%", "#202326", "#eceef0 0 78deg"] {
            assert!(graphite_dark.contains(rule), "graphite dark missing {rule}");
        }
        // Gel styles ignore the weight.
        assert_eq!(
            css(Graphite, W::Lightest, Light, Split),
            css(Graphite, W::Solid, Light, Split)
        );

        // Flat: flat knob, arrow fill and glyph by weight.
        let fills = [
            (W::Lightest, "#dcebff", "#0a84ff"),
            (W::Light, "#b6daff", "#0a84ff"),
            (W::Medium, "#78bbff", "#ffffff"),
            (W::Solid, "#0a84ff", "#ffffff"),
        ];
        for (w, fill, glyph) in fills {
            let flat = css(Flat, w, Light, Together);
            assert!(flat.contains("background-image:linear-gradient(to right,#78bbff,#78bbff)"));
            assert!(
                flat.contains(&format!("{glyph} 0 78deg,transparent 0) center/8px 5px no-repeat,linear-gradient(to right,{fill},{fill})")),
                "flat {w:?}"
            );
        }
        let flat_dark = css(Flat, W::Light, Dark, Together);
        assert!(flat_dark.contains("linear-gradient(to right,#7b7b7f,#7b7b7f)"));
        assert!(flat_dark.contains("#e9e9ee 0 78deg,transparent 0) center/8px 5px no-repeat,linear-gradient(to right,#505053,#505053)"));
    }

    /// 0.5 (ADR-0091): bodies default to the system sans at 13px/1.4, not
    /// the WebKit serif; plain text stays monospace; no font is fetched.
    #[test]
    fn base_css_sets_a_local_sans_body_font() {
        assert!(BASE_CSS
            .contains("body{font:13px/1.4 -apple-system,\"Helvetica Neue\",Helvetica,sans-serif;"));
        assert!(
            BASE_CSS.contains("pre{white-space:pre-wrap;font:12px ui-monospace,Menlo,monospace;")
        );
        for sc in every_scroller() {
            for doc in [
                text_document("x", sc),
                html_document(
                    &posthutch_mime::sanitize_html(
                        "<p>x</p>",
                        &std::collections::HashSet::default(),
                        false,
                    )
                    .0,
                    false,
                    sc,
                ),
            ] {
                let (csp, style) = parts(&doc);
                assert!(style.starts_with(BASE_CSS));
                assert!(csp.contains(&style_hash(&style)));
                assert!(csp.contains("font-src 'none'"));
                assert!(!style.to_ascii_lowercase().contains("@font-face"));
            }
        }
    }

    #[test]
    fn webview_policy_csp_matches_the_default_document() {
        let p = webview_policy();
        let (csp, _) = parts(&text_document("x", BodyScroller::default()));
        assert_eq!(p.csp_remote_blocked, csp);
        assert_eq!(BodyScroller::default().style, ScrollerStyle::Aqua);
        assert_eq!(BodyScroller::default().arrows, ScrollerArrows::Together);
    }
}
