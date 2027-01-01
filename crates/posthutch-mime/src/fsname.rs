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
        // Path separators and Windows-forbidden filename characters.
        '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' |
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

/// Windows reserved device basenames (case-insensitive, with or without extension).
fn is_windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("");
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Sanitises a raw attachment filename to a safe basename.
///
/// Returns `None` when the input is empty, becomes empty after stripping, or
/// reduces to `.`/`..`. Preserves the final file extension when truncating
/// overly long names so a double-extension payload cannot hide its real type.
pub fn sanitize_filename(raw: &str) -> Option<String> {
    // Drop forbidden characters entirely (do not replace with a separator).
    let cleaned_raw: String = raw.chars().filter(|c| !is_forbidden(*c)).collect();

    // Trim surrounding whitespace and dots so we cannot produce "." / ".." or
    // a hidden dotfile.
    let trimmed = cleaned_raw.trim().trim_matches('.').trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }

    let mut cleaned = if trimmed.chars().count() > MAX_LEN {
        // Preserve the last extension (up to 16 chars) so truncation cannot
        // chop off `.exe` / `.command` / `.sh` from a padded filename.
        if let Some((stem, ext)) = trimmed.rsplit_once('.') {
            let ext_chars = ext.chars().count();
            if !stem.is_empty() && !ext.is_empty() && ext_chars <= 16 && ext_chars + 2 < MAX_LEN {
                let keep_stem = MAX_LEN - ext_chars - 1;
                let mut out: String = stem.chars().take(keep_stem).collect();
                out.push('.');
                out.push_str(ext);
                out
            } else {
                trimmed.chars().take(MAX_LEN).collect()
            }
        } else {
            trimmed.chars().take(MAX_LEN).collect()
        }
    } else {
        trimmed.to_owned()
    };

    if is_windows_reserved(&cleaned) {
        cleaned.insert(0, '_');
        if cleaned.chars().count() > MAX_LEN {
            cleaned = cleaned.chars().take(MAX_LEN).collect();
        }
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

    #[test]
    fn preserves_extension_when_truncating_long_name() {
        let padded = format!("{}.pdf.exe", "a".repeat(250));
        let got = sanitize_filename(&padded).unwrap();
        assert_eq!(got.chars().count(), super::MAX_LEN);
        assert!(
            std::path::Path::new(&got)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
            "extension was lost: {got}"
        );
    }

    #[test]
    fn prefixes_windows_reserved_device_names() {
        assert_eq!(sanitize_filename("CON.txt").as_deref(), Some("_CON.txt"));
        assert_eq!(sanitize_filename("nul").as_deref(), Some("_nul"));
        assert_eq!(sanitize_filename("COM1.exe").as_deref(), Some("_COM1.exe"));
        assert_eq!(
            sanitize_filename("a<b>c:d\"e|f?g*h.txt").as_deref(),
            Some("abcdefgh.txt")
        );
    }
}
