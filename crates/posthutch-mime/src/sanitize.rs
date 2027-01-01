//! HTML sanitiser (plan, Section 9.3) — the main attack surface.
//!
//! Built on `ammonia` with a strict allow-list, plus a custom attribute filter
//! that enforces Posthutch+'s URL policy:
//!
//! - **Scripts, handlers, and dangerous tags** (`script`, `style`, `iframe`,
//!   `object`, `embed`, forms/inputs, `meta`, `base`, `link`, `svg`, `math`)
//!   are removed along with their contents.
//! - **Links** (`a href`) may only be `http`, `https`, or `mailto`.
//! - **Images** (`img src`) may be:
//!   - `cid:` references to inline parts of *this* message (validated against a
//!     known set),
//!   - `data:image/<allowed>` inline images (no network),
//!   - `http`/`https` only when remote content is allowed; otherwise dropped
//!     and counted.
//! - **Relative URLs** are denied (there is no base; the WebView's `base` is
//!   disabled).
//! - No `style`/`class`/`id` attributes survive, so CSS-based exfiltration
//!   (`url()`, `@import`) has no vector here.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ammonia::{Builder, UrlRelative};

use crate::model::SanitizedHtml;

/// `image/*` subtypes permitted in `data:` URLs.
const ALLOWED_DATA_IMAGE_SUBTYPES: &[&str] = &["png", "jpeg", "jpg", "gif", "webp", "bmp"];

/// Allowed tags: structural and text markup only.
const TAGS: &str = "a abbr b blockquote br caption code col colgroup dd del div dl dt em \
    figcaption figure h1 h2 h3 h4 h5 h6 hr i img ins kbd li mark ol p pre q s samp small span \
    strong sub sup table tbody td tfoot th thead tr u ul var wbr";

/// Schemes ammonia lets through before the finer attribute filter runs.
const URL_SCHEMES: &str = "http https mailto cid data";

/// Tags whose *contents* are dropped too, not just the tag itself.
const CLEAN_CONTENT_TAGS: &str = "script style head title noscript iframe object embed form input \
    textarea select option button applet base link meta svg math frame frameset template";

/// Builds a `HashSet` from a space-separated word list.
fn words(list: &'static str) -> HashSet<&'static str> {
    list.split_whitespace().collect()
}

/// Per-tag attribute allow-list. No `style`/`class`/`id` anywhere.
fn tag_attributes() -> HashMap<&'static str, HashSet<&'static str>> {
    HashMap::from([
        ("a", words("href title")),
        ("img", words("src alt title width height")),
        ("td", words("colspan rowspan align valign")),
        ("th", words("colspan rowspan align valign scope")),
        ("col", words("span")),
        ("colgroup", words("span")),
        ("ol", words("start type")),
    ])
}

/// Returns `true` if `value` (already lowercased, leading space trimmed) is a
/// `data:` URL for an allowed inline image type.
fn is_allowed_data_image(value_lower: &str) -> bool {
    let Some(rest) = value_lower.strip_prefix("data:image/") else {
        return false;
    };
    let subtype = rest.split([';', ',']).next().unwrap_or("");
    ALLOWED_DATA_IMAGE_SUBTYPES.contains(&subtype)
}

/// Returns `true` if `value_lower` begins with one of the given schemes.
fn has_scheme(value_lower: &str, schemes: &[&str]) -> bool {
    schemes.iter().any(|s| value_lower.starts_with(s))
}

/// Sanitises an HTML body, enforcing the URL policy above.
///
/// `valid_cids` holds the `Content-ID`s (lowercased, no angle brackets) of this
/// message's inline parts. `allow_remote` permits `http`/`https` resources.
///
/// Returns the sanitised HTML and the number of remote resources that were
/// blocked (always `0` when `allow_remote` is `true`).
// A concrete `HashSet<String>` keeps the public/FFI surface simpler than a
// generic hasher parameter; callers always use the default hasher.
#[allow(clippy::implicit_hasher)]
pub fn sanitize_html(
    raw_html: &str,
    valid_cids: &HashSet<String>,
    allow_remote: bool,
) -> (SanitizedHtml, usize) {
    let blocked = Arc::new(AtomicUsize::new(0));
    let cids: Arc<HashSet<String>> = Arc::new(valid_cids.clone());

    let filter_blocked = Arc::clone(&blocked);
    let filter_cids = Arc::clone(&cids);

    let mut builder = Builder::default();
    builder
        .tags(words(TAGS))
        .tag_attributes(tag_attributes())
        .generic_attributes(words("dir lang title alt"))
        .url_schemes(words(URL_SCHEMES))
        .clean_content_tags(words(CLEAN_CONTENT_TAGS))
        .url_relative(UrlRelative::Deny)
        .link_rel(Some("noopener noreferrer nofollow"))
        .strip_comments(true)
        .attribute_filter(move |element, attribute, value| {
            enforce_url_policy(
                element,
                attribute,
                value,
                allow_remote,
                &filter_cids,
                &filter_blocked,
            )
        });

    let cleaned = builder.clean(raw_html).to_string();
    let count = blocked.load(Ordering::Relaxed);
    (SanitizedHtml::new_unchecked(cleaned), count)
}

/// The attribute-level URL policy. Returns `Some(value)` to keep an attribute,
/// `None` to drop it.
fn enforce_url_policy<'u>(
    element: &str,
    attribute: &str,
    value: &'u str,
    allow_remote: bool,
    valid_cids: &HashSet<String>,
    blocked: &AtomicUsize,
) -> Option<std::borrow::Cow<'u, str>> {
    use std::borrow::Cow;

    let keep = Some(Cow::Borrowed(value));
    let trimmed = value.trim_start();
    let lower = trimmed.to_ascii_lowercase();

    match (element, attribute) {
        // Image sources: cid (local), data:image (local), or remote if allowed.
        // Only `img` legitimately carries `src`; counting here keeps the
        // blocked-resource tally to resources that would actually load.
        ("img", "src") => {
            if let Some(cid) = lower.strip_prefix("cid:") {
                if valid_cids.contains(cid) {
                    keep
                } else {
                    None
                }
            } else if lower.starts_with("data:") {
                if is_allowed_data_image(&lower) {
                    keep
                } else {
                    None
                }
            } else if has_scheme(&lower, &["http://", "https://"]) {
                if allow_remote {
                    keep
                } else {
                    blocked.fetch_add(1, Ordering::Relaxed);
                    None
                }
            } else {
                // Relative, javascript:, vbscript:, anything else.
                None
            }
        }
        // Links: only http/https/mailto. No data:/cid:/javascript:.
        ("a", "href") => {
            if has_scheme(&lower, &["http://", "https://", "mailto:"]) {
                keep
            } else {
                None
            }
        }
        // A `src` or `href` on any other element is not something we render;
        // drop it rather than trust it.
        (_, "src" | "href") => None,
        // Non-URL attributes already passed the allow-list.
        _ => keep,
    }
}

/// Safe CSS property names allowed in outgoing composed / pasted rich-text HTML.
const ALLOWED_COMPOSE_CSS_PROPS: &[&str] = &[
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "text-decoration",
    "text-align",
    "color",
    "background-color",
    "background",
    "margin",
    "margin-left",
    "margin-right",
    "margin-top",
    "margin-bottom",
    "padding",
    "padding-left",
    "padding-right",
    "padding-top",
    "padding-bottom",
    "line-height",
    "list-style-type",
    "border",
    "border-left",
    "border-radius",
    "vertical-align",
    "max-width",
    "height",
    "display",
    "align-items",
    "gap",
];

/// Filters an inline `style="..."` attribute for outgoing/pasted compose HTML.
/// Rejects any declaration whose property is not allow-listed or whose value
/// contains URL/script/CSS-escape/import vectors (`url(`, `expression(`,
/// `@import`, `javascript:`, `vbscript:`, `data:`, `behavior:`, `-moz-binding`,
/// `\`, `/*`).
fn filter_compose_style(raw_style: &str) -> Option<String> {
    let mut kept = Vec::new();
    for decl in raw_style.split(';') {
        let Some((prop_raw, val_raw)) = decl.split_once(':') else {
            continue;
        };
        let prop = prop_raw.trim().to_ascii_lowercase();
        let val = val_raw.trim();
        if prop.is_empty()
            || val.is_empty()
            || val.len() > 256
            || !ALLOWED_COMPOSE_CSS_PROPS.contains(&prop.as_str())
        {
            continue;
        }
        let lower_val = val.to_ascii_lowercase();
        let dangerous = lower_val.contains("url(")
            || lower_val.contains("expression(")
            || lower_val.contains("@import")
            || lower_val.contains("javascript:")
            || lower_val.contains("vbscript:")
            || lower_val.contains("data:")
            || lower_val.contains("behavior:")
            || lower_val.contains("-moz-binding")
            || lower_val.contains("/*")
            || val.contains('\\')
            || val.contains('<')
            || val.contains('>')
            || val.chars().any(char::is_control);
        if dangerous {
            continue;
        }
        kept.push(format!("{prop}:{val}"));
    }
    if kept.is_empty() {
        None
    } else {
        Some(kept.join(";"))
    }
}

/// Sanitises outgoing composed HTML or clipboard-pasted rich HTML.
///
/// Preserves standard word-processor formatting tags and a strict allow-list of
/// safe inline CSS properties while stripping `<script>`, `<iframe>`, `<object>`,
/// `<embed>`, `<form>`, `<svg>`, `<math>`, `<style>`, `<?php ... ?>`, all `on*`
/// event handlers, CSS `url()`/`@import`/`expression()` and dangerous URL schemes.
#[must_use]
pub fn sanitize_compose_html(raw_html: &str) -> String {
    let mut attrs = tag_attributes();
    attrs.insert("font", words("face size color"));
    attrs.insert("hr", words("width size"));

    let mut builder = Builder::default();
    builder
        .tags(words(TAGS))
        .add_tags(["font"])
        .tag_attributes(attrs)
        .generic_attributes(words("dir lang title alt style"))
        .url_schemes(words(URL_SCHEMES))
        .clean_content_tags(words(CLEAN_CONTENT_TAGS))
        .url_relative(UrlRelative::Deny)
        .link_rel(Some("noopener noreferrer"))
        .strip_comments(true)
        .attribute_filter(|element, attribute, value| {
            use std::borrow::Cow;
            if attribute == "style" {
                return filter_compose_style(value).map(Cow::Owned);
            }
            let trimmed = value.trim_start();
            let lower = trimmed.to_ascii_lowercase();
            match (element, attribute) {
                ("img", "src") => {
                    if (lower.starts_with("cid:") && lower.len() > 4)
                        || (lower.starts_with("data:") && is_allowed_data_image(&lower))
                    {
                        Some(Cow::Borrowed(value))
                    } else {
                        None
                    }
                }
                ("a", "href") => {
                    if has_scheme(&lower, &["http://", "https://", "mailto:"]) {
                        Some(Cow::Borrowed(value))
                    } else {
                        None
                    }
                }
                (_, "src" | "href") => None,
                _ => Some(Cow::Borrowed(value)),
            }
        });

    builder.clean(raw_html).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(html: &str, allow_remote: bool) -> String {
        let cids = HashSet::new();
        sanitize_html(html, &cids, allow_remote).0.into_string()
    }

    #[test]
    fn removes_scripts_and_contents() {
        let out = clean("<p>hi</p><script>alert(1)</script>", false);
        assert!(out.contains("hi"));
        assert!(!out.contains("alert"));
        assert!(!out.contains("<script"));
    }

    #[test]
    fn removes_php_processing_instructions() {
        let out = clean("<p>ok</p><?php system('id'); ?>", false);
        assert!(out.contains("ok"));
        assert!(!out.contains("php"));
        assert!(!out.contains("system"));
    }

    #[test]
    fn compose_sanitizer_keeps_safe_styles_and_strips_attacks() {
        let raw = r#"<p style="font-family:Helvetica;color:#112233;background:url(https://evil.test/x);text-align:center" onclick="alert(1)">Hello <strong>world</strong></p><script>evil()</script><?php echo 1; ?><a href="javascript:alert(1)">bad</a><a href="https://example.com">good</a><img src="https://tracker.test/p.gif"><img src="cid:img1@local">"#;
        let out = sanitize_compose_html(raw);
        assert!(out.contains("font-family:Helvetica"));
        assert!(out.contains("color:#112233"));
        assert!(out.contains("text-align:center"));
        assert!(out.contains("<strong>world</strong>"));
        assert!(out.contains("https://example.com"));
        assert!(out.contains("cid:img1@local"));
        assert!(!out.contains("evil.test"));
        assert!(!out.contains("onclick"));
        assert!(!out.contains("script"));
        assert!(!out.contains("php"));
        assert!(!out.contains("javascript:"));
        assert!(!out.contains("tracker.test"));
    }

    #[test]
    fn removes_event_handlers() {
        let out = clean(r#"<p onclick="evil()">x</p>"#, false);
        assert!(!out.contains("onclick"));
        assert!(!out.contains("evil"));
    }

    #[test]
    fn drops_javascript_links() {
        let out = clean(r#"<a href="javascript:alert(1)">x</a>"#, false);
        assert!(!out.contains("javascript"));
    }

    #[test]
    fn keeps_https_links_with_rel() {
        let out = clean(r#"<a href="https://example.com/">x</a>"#, false);
        assert!(out.contains("https://example.com/"));
        assert!(out.contains("noopener"));
    }

    #[test]
    fn blocks_remote_images_by_default_and_counts() {
        let cids = HashSet::new();
        let (html, blocked) = sanitize_html(
            r#"<img src="https://tracker.example/pixel.gif">"#,
            &cids,
            false,
        );
        assert_eq!(blocked, 1);
        assert!(!html.as_str().contains("tracker.example"));
    }

    #[test]
    fn allows_remote_images_when_opted_in() {
        let cids = HashSet::new();
        let (html, blocked) =
            sanitize_html(r#"<img src="https://cdn.example/a.png">"#, &cids, true);
        assert_eq!(blocked, 0);
        assert!(html.as_str().contains("cdn.example"));
    }

    #[test]
    fn allows_known_cid_images_only() {
        let mut cids = HashSet::new();
        cids.insert("logo@xmail".to_string());
        let (html, _) = sanitize_html(
            r#"<img src="cid:logo@xmail"><img src="cid:unknown@evil">"#,
            &cids,
            false,
        );
        assert!(html.as_str().contains("cid:logo@xmail"));
        assert!(!html.as_str().contains("unknown@evil"));
    }

    #[test]
    fn allows_inline_data_image_but_not_data_html() {
        let cids = HashSet::new();
        let (html, _) = sanitize_html(
            r#"<img src="data:image/png;base64,iVBOR"><img src="data:text/html,<b>x">"#,
            &cids,
            false,
        );
        assert!(html.as_str().contains("data:image/png"));
        assert!(!html.as_str().contains("text/html"));
    }

    #[test]
    fn strips_iframes_meta_and_svg() {
        let out = clean(
            r#"<iframe src="https://evil"></iframe><meta http-equiv="refresh" content="0">"#,
            false,
        );
        assert!(!out.contains("iframe"));
        assert!(!out.contains("refresh"));
    }

    #[test]
    fn drops_style_attribute() {
        let out = clean(r#"<p style="background:url(https://evil/x)">x</p>"#, false);
        assert!(!out.contains("style"));
        assert!(!out.contains("evil"));
    }
}
