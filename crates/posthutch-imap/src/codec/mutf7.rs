//! Modified UTF-7 mailbox names (RFC 3501, Section 5.1.3).
//!
//! Decoding is strict: anything malformed (stray bytes, bad base64, odd
//! UTF-16 length, unpaired surrogates, non-zero padding bits, non-canonical
//! encodings of printable ASCII) is an error, and callers fall back to
//! showing the raw (sanitised) wire name rather than guessing.

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";

fn b64_value(b: u8) -> Option<u32> {
    B64.iter()
        .position(|&c| c == b)
        .and_then(|p| u32::try_from(p).ok())
}

fn is_direct(c: char) -> bool {
    ('\u{20}'..='\u{7e}').contains(&c)
}

/// Encodes a Unicode mailbox name to modified UTF-7.
#[must_use]
pub fn encode(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut pending: Vec<u16> = Vec::new();
    for c in name.chars() {
        if is_direct(c) {
            flush(&mut out, &mut pending);
            if c == '&' {
                out.push_str("&-");
            } else {
                out.push(c);
            }
        } else {
            let mut units = [0u16; 2];
            pending.extend_from_slice(c.encode_utf16(&mut units));
        }
    }
    flush(&mut out, &mut pending);
    out
}

fn flush(out: &mut String, pending: &mut Vec<u16>) {
    if pending.is_empty() {
        return;
    }
    out.push('&');
    let bytes: Vec<u8> = pending.iter().flat_map(|u| u.to_be_bytes()).collect();
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 6 {
            bits -= 6;
            push_b64(out, (acc >> bits) & 0x3f);
        }
    }
    if bits > 0 {
        push_b64(out, (acc << (6 - bits)) & 0x3f);
    }
    out.push('-');
    pending.clear();
}

fn push_b64(out: &mut String, v: u32) {
    if let Some(&c) = usize::try_from(v).ok().and_then(|i| B64.get(i)) {
        out.push(char::from(c));
    }
}

/// Malformed modified UTF-7.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mutf7Error;

/// Decodes a modified UTF-7 mailbox name.
pub fn decode(wire: &str) -> Result<String, Mutf7Error> {
    let bytes = wire.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    // Set right after a non-empty shift run; a second run directly after it
    // is non-canonical (it should have been one run) and rejected, so every
    // accepted name has exactly one wire form.
    let mut after_run = false;
    while let Some(&b) = bytes.get(i) {
        if !(0x20..=0x7e).contains(&b) {
            return Err(Mutf7Error);
        }
        if b != b'&' {
            out.push(char::from(b));
            i += 1;
            after_run = false;
            continue;
        }
        // '&' starts a shift sequence ending at '-'.
        let rest = bytes.get(i + 1..).ok_or(Mutf7Error)?;
        let end = rest.iter().position(|&c| c == b'-').ok_or(Mutf7Error)?;
        let run = rest.get(..end).ok_or(Mutf7Error)?;
        i += end + 2;
        if run.is_empty() {
            out.push('&');
            after_run = false;
            continue;
        }
        if after_run {
            return Err(Mutf7Error);
        }
        after_run = true;
        let mut units: Vec<u16> = Vec::new();
        let mut acc: u32 = 0;
        let mut bits = 0u32;
        let mut hi: Option<u8> = None;
        for &c in run {
            let v = b64_value(c).ok_or(Mutf7Error)?;
            acc = ((acc << 6) | v) & 0x00FF_FFFF;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                let byte = u8::try_from((acc >> bits) & 0xff).map_err(|_| Mutf7Error)?;
                match hi.take() {
                    None => hi = Some(byte),
                    Some(h) => units.push(u16::from_be_bytes([h, byte])),
                }
            }
        }
        // Leftover bits must be zero padding (< 6 bits) and bytes paired.
        if hi.is_some() || bits >= 6 || (acc & ((1 << bits) - 1)) != 0 {
            return Err(Mutf7Error);
        }
        let decoded = String::from_utf16(&units).map_err(|_| Mutf7Error)?;
        // Printable ASCII must be encoded directly, never shifted.
        if decoded.chars().any(is_direct) {
            return Err(Mutf7Error);
        }
        out.push_str(&decoded);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn rfc_examples_roundtrip() {
        // RFC 3501: "~peter/mail/台北/日本語"
        let wire = "~peter/mail/&U,BTFw-/&ZeVnLIqe-";
        let name = decode(wire).unwrap();
        assert_eq!(name, "~peter/mail/台北/日本語");
        assert_eq!(encode(&name), wire);
        assert_eq!(decode("A&-B").unwrap(), "A&B");
        assert_eq!(encode("A&B"), "A&-B");
        assert_eq!(encode("Entwürfe"), "Entw&APw-rfe");
        assert_eq!(decode("Entw&APw-rfe").unwrap(), "Entwürfe");
        // Astral plane (surrogate pair).
        assert_eq!(decode(&encode("x😀y")).unwrap(), "x😀y");
    }

    #[test]
    fn malformed_names_are_rejected() {
        for bad in [
            "&",          // unterminated
            "&U,BTFw",    // unterminated
            "&U,BTF!-",   // bad base64
            "&AGE-",      // encodes printable ASCII 'a'
            "&2D0-",      // lone high surrogate
            "&APx-",      // non-zero padding bits
            "&AP-",       // odd byte count
            "tab\there",  // control char
            "&AOk-&AOk-", // two adjacent runs (non-canonical)
        ] {
            assert_eq!(decode(bad), Err(Mutf7Error), "{bad:?}");
        }
    }
}
