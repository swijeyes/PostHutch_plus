//! Attachment filename sanitisation (plan, Section 9.3).
//!
//! A filename from a message is attacker-controlled. Before it is ever shown
//! or used on disk we strip path separators, control characters, and bidi
//! override characters (which can disguise an extension, e.g.
//! `invoice\u{202E}cod.exe`), and cap the length. The result is a plain
//! basename or `None` if nothing usable survives.

/// Maximum length of a sanitised filename, in characters.
const MAX_LEN: usize = 200;

/// Characters that must never appear in a stored/displayed filename.
fn is_forbidden(c: char) -> bool {
    matches!(c,
        // Path separators.
        '/' | '\\' |
        // NUL and other C0/C1 control characters, plus DEL.
        '\u{0000}'..='\u{001F}' | '\u{007F}'..='\u{009F}' |
        // Bidirectional formatting/override characters, incl. the Arabic
        // letter mark.
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' |
        // Invisible characters that hide or fake an extension (F-013):
        // zero-width space/joiners, word joiner, line/paragraph separators,
        // and the byte-order mark.
        '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{2028}' | '\u{2029}' | '\u{FEFF}'
    )
}

/// Sanitises a raw attachment filename to a safe basename.
///
/// Returns `None` when the input is empty, becomes empty after stripping, or
/// reduces to `.`/`..`.
pub fn sanitize_filename(raw: &str) -> Option<String> {
    // Drop forbidden characters entirely (do not replace with a separator).
    let mut cleaned: String = raw.chars().filter(|c| !is_forbidden(*c)).collect();

    // Trim surrounding whitespace and dots so we cannot produce "." / ".." or
    // a hidden dotfile.
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }

    // Cap the length at a char boundary.
    if trimmed.chars().count() > MAX_LEN {
        cleaned = trimmed.chars().take(MAX_LEN).collect();
    } else {
        cleaned = trimmed.to_owned();
    }

    Some(cleaned)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::sanitize_filename;

    #[test]
    fn strips_path_separators() {
        assert_eq!(
            sanitize_filename("../../etc/passwd").as_deref(),
            Some("etcpasswd")
        );
        assert_eq!(sanitize_filename("a/b\\c.txt").as_deref(), Some("abc.txt"));
    }

    #[test]
    fn strips_invisible_and_arabic_mark() {
        for c in [
            '\u{061C}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{2060}', '\u{2028}', '\u{2029}',
            '\u{FEFF}',
        ] {
            let got = sanitize_filename(&format!("report{c}.pdf{c}.exe")).unwrap();
            assert!(!got.contains(c), "{c:?} kept in {got:?}");
            assert_eq!(
                std::path::Path::new(&got)
                    .extension()
                    .and_then(|e| e.to_str()),
                Some("exe")
            );
        }
    }

    #[test]
    fn strips_bidi_override() {
        // The RLO between "invoice" and "cod.exe" would visually reverse the
        // tail; after stripping it the real extension is visible.
        let got = sanitize_filename("invoice\u{202E}cod.exe").unwrap();
        assert!(!got.contains('\u{202E}'));
        assert_eq!(got, "invoicecod.exe");
    }

    #[test]
    fn strips_control_chars() {
        assert_eq!(
            sanitize_filename("re\u{0000}port\n.pdf").as_deref(),
            Some("report.pdf")
        );
    }

    #[test]
    fn rejects_empty_and_dot_names() {
        assert_eq!(sanitize_filename(""), None);
        assert_eq!(sanitize_filename("..."), None);
        assert_eq!(sanitize_filename("   "), None);
        assert_eq!(sanitize_filename("/"), None);
    }

    #[test]
    fn caps_length() {
        let long = "a".repeat(5000);
        let got = sanitize_filename(&long).unwrap();
        assert_eq!(got.chars().count(), super::MAX_LEN);
    }
}
