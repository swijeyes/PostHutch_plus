//! Validation of mailbox names the **user** types for a new folder (0.5,
//! ADR-0081), and building the wire name under a parent.
//!
//! The name is one hierarchy component, checked before anything reaches a
//! server or the store; nothing is silently changed except trimming
//! surrounding whitespace. Refused:
//! - empty (after trimming), longer than [`MAX_COMPONENT_CHARS`], or a wire
//!   name longer than [`MAX_WIRE_BYTES`];
//! - control characters (C0, DEL, C1) and invisible / direction-changing
//!   format characters (bidi overrides and isolates, zero-width characters,
//!   line/paragraph separators, BOM, noncharacters) — a folder name must
//!   look like what it is;
//! - the hierarchy delimiter (a name is one level; nesting uses the parent),
//!   or both `/` and `.` when the delimiter is unknown;
//! - the LIST wildcards `*` and `%` (RFC 3501 5.1), and a leading `#` or `~`
//!   (namespace / home-directory prefixes on common servers);
//! - `.` and `..`, and `INBOX` at the top level (any case).
//!
//! The component is then encoded to modified UTF-7 ([`super::mutf7`]); the
//! command encoder still rejects CR/LF/NUL as a second line of defence.

use super::mutf7;

/// Longest single folder name, in characters.
pub const MAX_COMPONENT_CHARS: usize = 100;
/// Longest full wire name (parent + delimiter + encoded component), bytes.
pub const MAX_WIRE_BYTES: usize = 512;

/// Why a new folder name was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameProblem {
    Empty,
    TooLong,
    /// A control or invisible/format character.
    ControlCharacter,
    /// The hierarchy delimiter, a LIST wildcard, or a reserved leading
    /// character.
    ReservedCharacter,
    /// `.`, `..`, or `INBOX` at the top level.
    ReservedName,
}

/// Invisible or direction-changing characters a folder name must not hide.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}'                      // soft hyphen
        | '\u{061C}'                    // Arabic letter mark
        | '\u{180E}'                    // Mongolian vowel separator
        | '\u{200B}'..='\u{200F}'       // zero-width, LRM/RLM
        | '\u{2028}'..='\u{202E}'       // separators, bidi embeddings/overrides
        | '\u{2060}'..='\u{206F}'       // word joiner, isolates, deprecated formats
        | '\u{FEFF}'                    // BOM / ZWNBSP
        | '\u{FFF9}'..='\u{FFFB}'       // interlinear annotation
        | '\u{FFFE}' | '\u{FFFF}'
        | '\u{E0000}'..='\u{E007F}'     // tags
    )
}

/// Validates one new folder name (see the module docs) and returns it
/// trimmed. `top_level` is true when it has no parent; `delimiter` is the
/// account's hierarchy delimiter if known.
pub fn validate_component(
    name: &str,
    delimiter: Option<char>,
    top_level: bool,
) -> Result<String, NameProblem> {
    let name = name.trim();
    if name.is_empty() {
        return Err(NameProblem::Empty);
    }
    if name.chars().count() > MAX_COMPONENT_CHARS {
        return Err(NameProblem::TooLong);
    }
    if name.chars().any(|c| c.is_control() || is_invisible(c)) {
        return Err(NameProblem::ControlCharacter);
    }
    let reserved = |c: char| match delimiter {
        Some(d) => c == d,
        None => c == '/' || c == '.',
    };
    if name.chars().any(|c| c == '*' || c == '%' || reserved(c))
        || name.starts_with('#')
        || name.starts_with('~')
    {
        return Err(NameProblem::ReservedCharacter);
    }
    if name == "." || name == ".." || (top_level && name.eq_ignore_ascii_case("INBOX")) {
        return Err(NameProblem::ReservedName);
    }
    Ok(name.to_owned())
}

/// The wire name of a validated component under `parent` (a wire name from
/// the server), joined with `delimiter`. A parent needs a known delimiter.
pub fn child_wire_name(
    parent: Option<&str>,
    delimiter: Option<char>,
    component: &str,
) -> Result<String, NameProblem> {
    let encoded = mutf7::encode(component);
    // Encoding adds `&`, `-`, `+`, `,` and base64 letters; with a delimiter
    // among them the wire name would split into levels the user never typed.
    if delimiter.is_some_and(|d| encoded.contains(d)) {
        return Err(NameProblem::ReservedCharacter);
    }
    let wire = match (parent, delimiter) {
        (None, _) => encoded,
        (Some(p), Some(d)) => format!("{p}{d}{encoded}"),
        (Some(_), None) => return Err(NameProblem::ReservedName),
    };
    if wire.len() > MAX_WIRE_BYTES {
        return Err(NameProblem::TooLong);
    }
    Ok(wire)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn ordinary_names_pass_trimmed_and_encode() {
        assert_eq!(
            validate_component("  Projects 2026 ", Some('/'), true).unwrap(),
            "Projects 2026"
        );
        // A dot is fine when the delimiter is '/', and vice versa.
        assert!(validate_component("v2.0", Some('/'), true).is_ok());
        assert!(validate_component("a/b", Some('.'), true).is_ok());
        assert_eq!(
            child_wire_name(Some("Work"), Some('/'), "Café & Co").unwrap(),
            "Work/Caf&AOk- &- Co"
        );
        assert_eq!(child_wire_name(None, None, "日本").unwrap(), "&ZeVnLA-");
        // INBOX is reserved at the top only.
        assert!(validate_component("Inbox", Some('/'), false).is_ok());
    }

    /// Hostile fixtures: every one is refused, none is "fixed up".
    #[test]
    fn hostile_names_are_refused() {
        use NameProblem as P;
        let cases: &[(&str, Option<char>, P)] = &[
            ("", Some('/'), P::Empty),
            ("   \t ", Some('/'), P::Empty),
            ("a\r\nA1 DELETE INBOX", Some('/'), P::ControlCharacter),
            ("a\0b", Some('/'), P::ControlCharacter),
            ("a\u{7f}", Some('/'), P::ControlCharacter),
            ("a\u{85}b", Some('/'), P::ControlCharacter),
            ("a\tb", Some('/'), P::ControlCharacter),
            ("Invoice\u{202e}fdp.exe", Some('/'), P::ControlCharacter),
            ("a\u{2066}b", Some('/'), P::ControlCharacter),
            ("pay\u{200b}pal", Some('/'), P::ControlCharacter),
            ("\u{feff}x", Some('/'), P::ControlCharacter),
            ("x\u{2028}y", Some('/'), P::ControlCharacter),
            ("tag\u{e0041}", Some('/'), P::ControlCharacter),
            ("a/b", Some('/'), P::ReservedCharacter),
            ("a.b", Some('.'), P::ReservedCharacter),
            ("a/b", None, P::ReservedCharacter),
            ("a.b", None, P::ReservedCharacter),
            ("*", Some('/'), P::ReservedCharacter),
            ("100%", Some('/'), P::ReservedCharacter),
            ("#news", Some('/'), P::ReservedCharacter),
            ("~user", Some('/'), P::ReservedCharacter),
            (".", Some('/'), P::ReservedName),
            ("..", Some('/'), P::ReservedName),
            ("INBOX", Some('/'), P::ReservedName),
            ("inbox", Some('/'), P::ReservedName),
        ];
        for (name, delim, want) in cases {
            assert_eq!(
                validate_component(name, *delim, true),
                Err(*want),
                "{name:?}"
            );
        }
        let long = "x".repeat(MAX_COMPONENT_CHARS + 1);
        assert_eq!(validate_component(&long, Some('/'), true), Err(P::TooLong));
        assert!(validate_component(&"é".repeat(MAX_COMPONENT_CHARS), Some('/'), true).is_ok());
        // The wire bound counts the encoded parent path too.
        let parent = "p".repeat(MAX_WIRE_BYTES);
        assert_eq!(
            child_wire_name(Some(&parent), Some('/'), "x"),
            Err(P::TooLong)
        );
        // The delimiter must not appear in the encoded name either.
        for d in ['-', '&'] {
            assert_eq!(
                child_wire_name(None, Some(d), "日本"),
                Err(P::ReservedCharacter),
                "{d}"
            );
        }
        assert_eq!(
            child_wire_name(None, Some('&'), "a & b"),
            Err(P::ReservedCharacter)
        );
        assert_eq!(
            child_wire_name(None, Some('-'), "plain"),
            Ok("plain".to_owned())
        );
        assert_eq!(
            child_wire_name(Some("Work"), None, "x"),
            Err(P::ReservedName)
        );
    }
}
