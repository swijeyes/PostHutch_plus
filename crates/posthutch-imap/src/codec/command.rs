//! Command construction with strict argument encoding.
//!
//! Every user- or server-derived token goes through a validating encoder:
//! CR, LF, and NUL are **rejected** (never stripped) in any argument, atoms
//! are checked against `ATOM-CHAR`, strings are quoted with escaping, and
//! anything else becomes a counted literal. Verbs and fixed keywords are
//! `&'static str` so they cannot carry runtime data. Text segments live in
//! [`Zeroizing`] buffers because SASL responses pass through here.

use zeroize::Zeroizing;

use crate::error::{ImapError, Result};

/// Longest mailbox name or string argument we will send.
const MAX_ARG_BYTES: usize = 4096;

/// One piece of a command.
#[derive(Debug)]
pub(crate) enum Segment {
    /// Command text (no CR/LF anywhere).
    Text(Zeroizing<Vec<u8>>),
    /// Literal data, announced as `{n}` (or `{n+}` with LITERAL+). Zeroizing
    /// because a `LOGIN` password with 8-bit characters travels as a literal.
    Literal(Zeroizing<Vec<u8>>),
}

/// A command under construction (without its tag).
#[derive(Debug)]
pub(crate) struct Command {
    /// Finished segments (text before each literal, and the literals).
    done: Vec<Segment>,
    /// Text after the last literal.
    cur: Zeroizing<Vec<u8>>,
}

/// RFC 3501 `ATOM-CHAR`: any CHAR except `( ) { SP CTL % * " \ ]`.
pub(crate) fn is_atom_char(b: u8) -> bool {
    b > 0x20 && b < 0x7f && !matches!(b, b'(' | b')' | b'{' | b'%' | b'*' | b'"' | b'\\' | b']')
}

/// Rejects CR, LF, and NUL — the bytes that would let an argument end the
/// command line early and smuggle a second command.
pub(crate) fn reject_ctl(field: &'static str, v: &[u8]) -> Result<()> {
    if v.iter().any(|&b| matches!(b, 0 | b'\r' | b'\n')) {
        return Err(ImapError::InvalidArgument(field));
    }
    Ok(())
}

impl Command {
    /// Starts a command with a fixed verb (e.g. `"UID FETCH"`).
    pub(crate) fn new(verb: &'static str) -> Self {
        Self {
            done: Vec::new(),
            cur: Zeroizing::new(verb.as_bytes().to_vec()),
        }
    }

    fn text_mut(&mut self) -> &mut Vec<u8> {
        &mut self.cur
    }

    fn push_literal(&mut self, data: Vec<u8>) {
        let text = std::mem::replace(&mut self.cur, Zeroizing::new(Vec::new()));
        self.done.push(Segment::Text(text));
        self.done.push(Segment::Literal(Zeroizing::new(data)));
    }

    /// The finished segments: text, then (literal, text)*.
    pub(crate) fn into_segments(mut self) -> Vec<Segment> {
        let text = std::mem::replace(&mut self.cur, Zeroizing::new(Vec::new()));
        self.done.push(Segment::Text(text));
        self.done
    }

    /// Appends ` <fixed keyword text>`.
    pub(crate) fn keyword(mut self, kw: &'static str) -> Self {
        let t = self.text_mut();
        t.push(b' ');
        t.extend_from_slice(kw.as_bytes());
        self
    }

    /// Appends ` <decimal>`.
    pub(crate) fn number(mut self, n: u64) -> Self {
        let t = self.text_mut();
        t.push(b' ');
        t.extend_from_slice(n.to_string().as_bytes());
        self
    }

    /// Appends a pre-validated sequence set (digits, `,`, `:`, `*` only).
    pub(crate) fn sequence_set(mut self, set: &str) -> Result<Self> {
        if set.is_empty()
            || !set
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b',' | b':' | b'*'))
        {
            return Err(ImapError::InvalidArgument("sequence set"));
        }
        let t = self.text_mut();
        t.push(b' ');
        t.extend_from_slice(set.as_bytes());
        Ok(self)
    }

    /// Appends ` <params>`: a fragment built internally from fixed keywords
    /// and numbers, e.g. `(QRESYNC (67890007 20050715194045000))` or
    /// `+FLAGS.SILENT (\\Seen)`. Only a conservative character set is
    /// accepted (no quotes, braces, CR, LF, or NUL), so even a bug in a
    /// caller cannot smuggle a string or line break through here.
    pub(crate) fn params(mut self, p: &str) -> Result<Self> {
        let ok = !p.is_empty()
            && p.len() <= MAX_ARG_BYTES
            && p.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || matches!(
                        b,
                        b' ' | b'('
                            | b')'
                            | b':'
                            | b','
                            | b'*'
                            | b'.'
                            | b'['
                            | b']'
                            | b'\\'
                            | b'-'
                            | b'+'
                            | b'$'
                            | b'<'
                            | b'>'
                    )
            });
        if !ok {
            return Err(ImapError::InvalidArgument("command parameters"));
        }
        let t = self.text_mut();
        t.push(b' ');
        t.extend_from_slice(p.as_bytes());
        Ok(self)
    }

    /// Appends ` <astring>`: an atom when safe, else a quoted string, else
    /// (8-bit data) a literal. CR/LF/NUL are rejected.
    pub(crate) fn astring(mut self, field: &'static str, v: &[u8]) -> Result<Self> {
        reject_ctl(field, v)?;
        if v.len() > MAX_ARG_BYTES {
            return Err(ImapError::InvalidArgument(field));
        }
        if !v.is_empty() && v.iter().all(|&b| is_atom_char(b)) {
            let t = self.text_mut();
            t.push(b' ');
            t.extend_from_slice(v);
            return Ok(self);
        }
        if v.is_ascii() {
            return self.quoted(field, v);
        }
        self.text_mut().push(b' ');
        self.push_literal(v.to_vec());
        Ok(self)
    }

    /// Appends ` "<quoted>"` with `\` and `"` escaped. Only 7-bit text without
    /// CR/LF/NUL is accepted.
    pub(crate) fn quoted(mut self, field: &'static str, v: &[u8]) -> Result<Self> {
        reject_ctl(field, v)?;
        if !v.is_ascii() || v.len() > MAX_ARG_BYTES {
            return Err(ImapError::InvalidArgument(field));
        }
        let t = self.text_mut();
        t.extend_from_slice(b" \"");
        for &b in v {
            if b == b'"' || b == b'\\' {
                t.push(b'\\');
            }
            t.push(b);
        }
        t.push(b'"');
        Ok(self)
    }

    /// Appends ` <literal>` for message data (APPEND). NUL is rejected
    /// (a plain literal may not contain it; we do not use BINARY).
    pub(crate) fn literal(mut self, field: &'static str, data: Vec<u8>) -> Result<Self> {
        if data.contains(&0) {
            return Err(ImapError::InvalidArgument(field));
        }
        self.text_mut().push(b' ');
        self.push_literal(data);
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn text(c: Command) -> Vec<u8> {
        let mut out = Vec::new();
        for s in &c.into_segments() {
            match s {
                Segment::Text(t) => out.extend_from_slice(t),
                Segment::Literal(l) => {
                    out.extend_from_slice(format!("{{{}}}", l.len()).as_bytes());
                    out.extend_from_slice(l);
                }
            }
        }
        out
    }

    #[test]
    fn astring_chooses_atom_quoted_literal() {
        let c = Command::new("SELECT").astring("mailbox", b"INBOX").unwrap();
        assert_eq!(text(c), b"SELECT INBOX");
        let c = Command::new("SELECT")
            .astring("mailbox", b"Sent Items")
            .unwrap();
        assert_eq!(text(c), b"SELECT \"Sent Items\"");
        let c = Command::new("SELECT")
            .astring("mailbox", b"a\"b\\c")
            .unwrap();
        assert_eq!(text(c), b"SELECT \"a\\\"b\\\\c\"");
        let c = Command::new("SELECT")
            .astring("mailbox", "Entwürfe".as_bytes())
            .unwrap();
        assert_eq!(text(c), "SELECT {9}Entwürfe".as_bytes());
        let c = Command::new("SELECT").astring("mailbox", b"").unwrap();
        assert_eq!(text(c), b"SELECT \"\"");
    }

    #[test]
    fn injection_is_rejected_everywhere() {
        for evil in [
            &b"INBOX\r\nA2 DELETE INBOX"[..],
            b"INBOX\nX",
            b"INBOX\rX",
            b"IN\0BOX",
        ] {
            assert!(matches!(
                Command::new("SELECT").astring("mailbox", evil),
                Err(ImapError::InvalidArgument("mailbox"))
            ));
            assert!(Command::new("X").quoted("q", evil).is_err());
        }
        assert!(Command::new("X").sequence_set("1:5 FLAGS").is_err());
        assert!(Command::new("X").params("(A \"b\")").is_err());
        assert!(Command::new("X").params("(A {5}").is_err());
        assert!(Command::new("X").params("x\r\nA2 LOGOUT").is_err());
        assert!(Command::new("X").params("(QRESYNC (1 2))").is_ok());
        assert!(Command::new("X")
            .literal("message", b"a\0b".to_vec())
            .is_err());
        assert!(Command::new("X")
            .astring("big", &vec![b'a'; MAX_ARG_BYTES + 1])
            .is_err());
    }
}
