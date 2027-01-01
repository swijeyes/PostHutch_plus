//! A bounded tokenizer that turns one framed response into a small value
//! tree (atoms, strings, lists, NIL). Typed interpretation happens in
//! [`super::response`].
//!
//! Bounds: nesting depth and total token count are capped, so a
//! parenthesis bomb fails with [`ImapError::TooDeep`] instead of exhausting
//! the stack. All indexing is checked; malformed input is an error, never a
//! panic.

use std::borrow::Cow;

use crate::error::{ImapError, Result};
use crate::limits::Limits;

/// One parsed token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value<'a> {
    /// `NIL`.
    Nil,
    /// A bare atom (also numbers, flags like `\Seen`, and section specs
    /// like `BODY[HEADER.FIELDS (FROM)]<0>`).
    Atom(&'a [u8]),
    /// A quoted string (unescaped) or a literal.
    Str(Cow<'a, [u8]>),
    /// A parenthesised list.
    List(Vec<Value<'a>>),
}

impl Value<'_> {
    /// The bytes of an atom or string.
    pub(crate) fn bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Atom(a) => Some(a),
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Case-insensitive atom comparison.
    pub(crate) fn is_atom(&self, name: &str) -> bool {
        matches!(self, Value::Atom(a) if a.eq_ignore_ascii_case(name.as_bytes()))
    }
}

/// Cursor over one response's bytes.
#[derive(Debug)]
pub(crate) struct Cursor<'a> {
    s: &'a [u8],
    pos: usize,
    depth: usize,
    tokens: usize,
    max_depth: usize,
    max_tokens: usize,
}

/// Bytes that end an atom.
fn is_atom_end(b: u8, in_code: bool) -> bool {
    matches!(b, b' ' | b'(' | b')' | b'{' | b'"' | b'\r' | b'\n')
        || b < 0x20
        || b == 0x7f
        || (in_code && b == b']')
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(s: &'a [u8], limits: &Limits) -> Self {
        Self {
            s,
            pos: 0,
            depth: 0,
            tokens: 0,
            max_depth: limits.max_nesting_depth,
            max_tokens: limits.max_tokens_per_response,
        }
    }

    pub(crate) fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn bump(&mut self) {
        self.pos += 1;
    }

    /// Consumes `b` if it is next.
    pub(crate) fn eat(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.bump();
            true
        } else {
            false
        }
    }

    /// Requires one or more spaces.
    pub(crate) fn sp(&mut self) -> Result<()> {
        if !self.eat(b' ') {
            return Err(ImapError::Protocol("expected a space"));
        }
        while self.eat(b' ') {}
        Ok(())
    }

    /// Skips spaces, if any.
    pub(crate) fn skip_sp(&mut self) {
        while self.eat(b' ') {}
    }

    /// Whether only the line terminator (or nothing) remains.
    pub(crate) fn at_eol(&self) -> bool {
        matches!(self.peek(), None | Some(b'\r' | b'\n'))
    }

    /// Requires that only the terminator remains.
    pub(crate) fn expect_eol(&mut self) -> Result<()> {
        self.skip_sp();
        if self.at_eol() {
            Ok(())
        } else {
            Err(ImapError::Protocol("unexpected trailing data"))
        }
    }

    /// The rest of the line, without the terminator.
    pub(crate) fn rest_of_line(&mut self) -> &'a [u8] {
        let start = self.pos.min(self.s.len());
        let rest = self.s.get(start..).unwrap_or(&[]);
        let end = rest
            .iter()
            .position(|&b| b == b'\r' || b == b'\n')
            .unwrap_or(rest.len());
        self.pos = start + end;
        rest.get(..end).unwrap_or(&[])
    }

    fn count_token(&mut self) -> Result<()> {
        self.tokens += 1;
        if self.tokens > self.max_tokens {
            return Err(ImapError::TooManyTokens {
                limit: self.max_tokens,
            });
        }
        Ok(())
    }

    /// Reads an atom. Inside an atom, a `[` opens a section spec that runs to
    /// the matching `]` (it may contain spaces, parens, and quoted strings),
    /// optionally followed by a `<partial>` suffix.
    pub(crate) fn atom(&mut self, in_code: bool) -> Result<&'a [u8]> {
        self.count_token()?;
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b == b'[' && !in_code {
                self.section()?;
                if self.peek() == Some(b'<') {
                    while let Some(c) = self.peek() {
                        self.bump();
                        if c == b'>' {
                            break;
                        }
                        if !c.is_ascii_digit() && c != b'<' && c != b'.' {
                            return Err(ImapError::Protocol("bad partial specifier"));
                        }
                    }
                }
                continue;
            }
            if is_atom_end(b, in_code) {
                break;
            }
            self.bump();
        }
        if self.pos == start {
            return Err(ImapError::Protocol("expected an atom"));
        }
        Ok(self.s.get(start..self.pos).unwrap_or(&[]))
    }

    /// Skips a `[...]` section spec (positioned on `[`).
    fn section(&mut self) -> Result<()> {
        self.bump(); // '['
        let mut in_quote = false;
        loop {
            let Some(b) = self.peek() else {
                return Err(ImapError::Protocol("unterminated section"));
            };
            if matches!(b, b'\r' | b'\n') {
                return Err(ImapError::Protocol("unterminated section"));
            }
            self.bump();
            match (in_quote, b) {
                (true, b'\\') => self.bump(),
                (_, b'"') => in_quote = !in_quote,
                (false, b']') => return Ok(()),
                _ => {}
            }
        }
    }

    /// Reads a quoted string (positioned on `"`).
    fn quoted(&mut self) -> Result<Cow<'a, [u8]>> {
        self.bump();
        let start = self.pos;
        let mut owned: Option<Vec<u8>> = None;
        loop {
            let Some(b) = self.peek() else {
                return Err(ImapError::Protocol("unterminated quoted string"));
            };
            match b {
                b'"' => {
                    let slice = self.s.get(start..self.pos).unwrap_or(&[]);
                    self.bump();
                    return Ok(owned.map_or(Cow::Borrowed(slice), Cow::Owned));
                }
                b'\\' => {
                    let buf = owned
                        .get_or_insert_with(|| self.s.get(start..self.pos).unwrap_or(&[]).to_vec());
                    self.bump();
                    match self.peek() {
                        Some(e @ (b'\\' | b'"')) => {
                            buf.push(e);
                            self.bump();
                        }
                        _ => return Err(ImapError::Protocol("bad escape in quoted string")),
                    }
                }
                b'\r' | b'\n' | 0 => {
                    return Err(ImapError::Protocol("line break in quoted string"));
                }
                _ => {
                    if let Some(buf) = owned.as_mut() {
                        buf.push(b);
                    }
                    self.bump();
                }
            }
        }
    }

    /// Reads a literal (positioned on `{` or `~{`). The framer already
    /// validated the size against the limits; here we only check it fits.
    fn literal(&mut self) -> Result<&'a [u8]> {
        self.eat(b'~');
        if !self.eat(b'{') {
            return Err(ImapError::Protocol("expected a literal"));
        }
        let mut n: usize = 0;
        let mut digits = 0;
        while let Some(b) = self.peek() {
            if b == b'}' {
                break;
            }
            if !b.is_ascii_digit() {
                return Err(ImapError::Protocol("bad literal length"));
            }
            n = n
                .checked_mul(10)
                .and_then(|n| n.checked_add(usize::from(b - b'0')))
                .ok_or(ImapError::Protocol("literal length overflow"))?;
            digits += 1;
            self.bump();
        }
        if digits == 0 || !self.eat(b'}') {
            return Err(ImapError::Protocol("bad literal length"));
        }
        self.eat(b'\r');
        if !self.eat(b'\n') {
            return Err(ImapError::Protocol("literal marker not at end of line"));
        }
        let start = self.pos;
        let end = start
            .checked_add(n)
            .filter(|&e| e <= self.s.len())
            .ok_or(ImapError::Protocol("literal shorter than declared"))?;
        self.pos = end;
        Ok(self.s.get(start..end).unwrap_or(&[]))
    }

    /// Reads a string (quoted or literal) or `NIL`: IMAP `nstring`.
    pub(crate) fn nstring(&mut self) -> Result<Option<Cow<'a, [u8]>>> {
        match self.value(false)? {
            Value::Nil => Ok(None),
            Value::Str(s) => Ok(Some(s)),
            Value::Atom(_) | Value::List(_) => Err(ImapError::Protocol("expected a string")),
        }
    }

    /// Reads an `astring` (atom, quoted, or literal).
    pub(crate) fn astring(&mut self) -> Result<Cow<'a, [u8]>> {
        match self.value(false)? {
            Value::Atom(a) => Ok(Cow::Borrowed(a)),
            Value::Str(s) => Ok(s),
            // `NIL` as a mailbox name is the atom "NIL".
            Value::Nil => Ok(Cow::Borrowed(b"NIL")),
            Value::List(_) => Err(ImapError::Protocol("expected a string")),
        }
    }

    /// Reads any value.
    pub(crate) fn value(&mut self, in_code: bool) -> Result<Value<'a>> {
        match self.peek() {
            Some(b'(') => self.list(in_code),
            Some(b'"') => {
                self.count_token()?;
                Ok(Value::Str(self.quoted()?))
            }
            Some(b'{' | b'~') => {
                self.count_token()?;
                Ok(Value::Str(Cow::Borrowed(self.literal()?)))
            }
            Some(_) => {
                let a = self.atom(in_code)?;
                if a.eq_ignore_ascii_case(b"NIL") {
                    Ok(Value::Nil)
                } else {
                    Ok(Value::Atom(a))
                }
            }
            None => Err(ImapError::Protocol("unexpected end of response")),
        }
    }

    /// Reads a parenthesised list.
    pub(crate) fn list(&mut self, in_code: bool) -> Result<Value<'a>> {
        if !self.eat(b'(') {
            return Err(ImapError::Protocol("expected a list"));
        }
        self.count_token()?;
        self.depth += 1;
        if self.depth > self.max_depth {
            return Err(ImapError::TooDeep {
                limit: self.max_depth,
            });
        }
        let mut items = Vec::new();
        loop {
            self.skip_sp();
            match self.peek() {
                Some(b')') => {
                    self.bump();
                    break;
                }
                None | Some(b'\r' | b'\n') => {
                    return Err(ImapError::Protocol("unterminated list"));
                }
                Some(_) => items.push(self.value(in_code)?),
            }
        }
        self.depth -= 1;
        Ok(Value::List(items))
    }

    /// Reads a non-zero `u32` (`nz-number`).
    pub(crate) fn nz_number(&mut self) -> Result<u32> {
        let a = self.atom(true)?;
        parse_nz_u32(a)
    }

    /// Reads a `u32` (`number`, may be zero).
    pub(crate) fn number(&mut self) -> Result<u32> {
        let a = self.atom(true)?;
        parse_u32(a)
    }
}

/// Parses decimal ASCII into `u32` (zero allowed).
pub(crate) fn parse_u32(a: &[u8]) -> Result<u32> {
    parse_u64(a)
        .and_then(|n| u32::try_from(n).map_err(|_| ImapError::Protocol("number out of range")))
}

/// Parses decimal ASCII into a non-zero `u32`.
pub(crate) fn parse_nz_u32(a: &[u8]) -> Result<u32> {
    match parse_u32(a)? {
        0 => Err(ImapError::Protocol(
            "zero where a non-zero number is required",
        )),
        n => Ok(n),
    }
}

/// Parses decimal ASCII into `u64`.
pub(crate) fn parse_u64(a: &[u8]) -> Result<u64> {
    if a.is_empty() || a.len() > 20 || !a.iter().all(u8::is_ascii_digit) {
        return Err(ImapError::Protocol("expected a number"));
    }
    let mut n: u64 = 0;
    for &d in a {
        n = n
            .checked_mul(10)
            .and_then(|n| n.checked_add(u64::from(d - b'0')))
            .ok_or(ImapError::Protocol("number out of range"))?;
    }
    Ok(n)
}

/// Largest valid `mod-sequence-value` (2^63-1, RFC 7162).
pub(crate) const MAX_MODSEQ: u64 = 0x7FFF_FFFF_FFFF_FFFF;

/// Parses a `mod-sequence-value` (1..=2^63-1, RFC 7162).
pub(crate) fn parse_modseq(a: &[u8]) -> Result<u64> {
    let n = parse_u64(a)?;
    if n == 0 || n > MAX_MODSEQ {
        return Err(ImapError::Protocol("mod-sequence out of range"));
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn lim() -> Limits {
        Limits::default()
    }

    #[test]
    fn parses_nested_lists_strings_literals() {
        let s = b"(a \"q\\\"x\" {3}\r\nlit NIL (b (c)))";
        let mut c = Cursor::new(s, &lim());
        let v = c.value(false).unwrap();
        let Value::List(items) = v else {
            unreachable!()
        };
        assert_eq!(items.len(), 5);
        assert_eq!(items.first(), Some(&Value::Atom(b"a")));
        assert_eq!(
            items.get(1),
            Some(&Value::Str(Cow::Owned(b"q\"x".to_vec())))
        );
        assert_eq!(items.get(2), Some(&Value::Str(Cow::Borrowed(b"lit"))));
        assert_eq!(items.get(3), Some(&Value::Nil));
    }

    #[test]
    fn section_atoms_keep_brackets_and_partial() {
        let s = b"BODY[HEADER.FIELDS (FROM \"X-A]\")]<0> rest";
        let mut c = Cursor::new(s, &lim());
        assert_eq!(
            c.atom(false).unwrap(),
            b"BODY[HEADER.FIELDS (FROM \"X-A]\")]<0>"
        );
    }

    #[test]
    fn nesting_bomb_is_bounded() {
        let mut s = vec![b'('; 100_000];
        s.extend(vec![b')'; 100_000]);
        let mut c = Cursor::new(&s, &lim());
        assert!(matches!(
            c.value(false),
            Err(ImapError::TooDeep { limit: 32 })
        ));
    }

    #[test]
    fn token_flood_is_bounded() {
        let l = Limits {
            max_tokens_per_response: 10,
            ..lim()
        };
        let s = b"(a a a a a a a a a a a a a a a)";
        let mut c = Cursor::new(s, &l);
        assert!(matches!(
            c.value(false),
            Err(ImapError::TooManyTokens { .. })
        ));
    }

    #[test]
    fn malformed_inputs_error_without_panic() {
        for s in [
            &b"\"unterminated"[..],
            b"\"bad\\escape\"",
            b"\"line\r\nbreak\"",
            b"{5}\r\nab",
            b"{x}\r\n",
            b"{3}abc",
            b"(a b",
            b"[unterminated",
            b"",
        ] {
            let mut c = Cursor::new(s, &lim());
            assert!(c.value(false).is_err(), "{s:?}");
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(parse_nz_u32(b"4294967295").unwrap(), u32::MAX);
        assert!(parse_nz_u32(b"4294967296").is_err());
        assert!(parse_nz_u32(b"0").is_err());
        assert!(parse_u32(b"-1").is_err());
        assert!(parse_u64(b"99999999999999999999999").is_err());
        assert!(parse_modseq(b"9223372036854775808").is_err());
        assert_eq!(parse_modseq(b"9223372036854775807").unwrap(), MAX_MODSEQ);
    }
}
