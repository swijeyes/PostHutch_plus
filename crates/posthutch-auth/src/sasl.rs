//! SASL client mechanisms: `PLAIN` (RFC 4616), `XOAUTH2` (Google/Microsoft),
//! and `OAUTHBEARER` (RFC 7628).
//!
//! Every function returns the *raw* (un-base64'd) client response in a
//! [`Zeroizing`] buffer; [`base64_encode`] turns it into the wire form, also
//! zeroizing. Inputs are validated and rejected (never stripped) if they
//! contain characters that would let a value break out of its field.
//!
//! No mechanism here is safe without TLS; callers must only invoke them on a
//! verified TLS channel (enforced by the protocol crates' state machines).

use base64::Engine as _;
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use crate::AuthError;

/// Rejects NUL, CR, and LF in `value`.
fn check_no_ctl(field: &'static str, value: &str) -> Result<(), AuthError> {
    if value.bytes().any(|b| matches!(b, 0 | b'\r' | b'\n')) {
        return Err(AuthError::ForbiddenCharacter { field });
    }
    Ok(())
}

/// Rejects NUL, CR, LF, and `0x01` (the OAuth mechanisms' field separator).
fn check_oauth_field(field: &'static str, value: &str) -> Result<(), AuthError> {
    if value.bytes().any(|b| matches!(b, 0 | 1 | b'\r' | b'\n')) {
        return Err(AuthError::ForbiddenCharacter { field });
    }
    Ok(())
}

fn check_non_empty(field: &'static str, value: &str) -> Result<(), AuthError> {
    if value.is_empty() {
        return Err(AuthError::Empty { field });
    }
    Ok(())
}

/// `PLAIN`: `[authzid] NUL authcid NUL passwd`.
///
/// The password may contain any character except NUL/CR/LF (NUL is the field
/// separator; CR/LF are rejected as defence in depth).
pub fn plain(
    authzid: Option<&str>,
    username: &str,
    password: &SecretString,
) -> Result<Zeroizing<Vec<u8>>, AuthError> {
    let pw = password.expose_secret();
    if let Some(z) = authzid {
        check_no_ctl("authzid", z)?;
    }
    check_non_empty("username", username)?;
    check_no_ctl("username", username)?;
    check_no_ctl("password", pw)?;

    let mut out = Zeroizing::new(Vec::with_capacity(
        authzid.map_or(0, str::len) + username.len() + pw.len() + 2,
    ));
    out.extend_from_slice(authzid.unwrap_or("").as_bytes());
    out.push(0);
    out.extend_from_slice(username.as_bytes());
    out.push(0);
    out.extend_from_slice(pw.as_bytes());
    Ok(out)
}

/// `XOAUTH2`: `user=<user>^Aauth=Bearer <token>^A^A`.
pub fn xoauth2(username: &str, token: &SecretString) -> Result<Zeroizing<Vec<u8>>, AuthError> {
    let tok = token.expose_secret();
    check_non_empty("username", username)?;
    check_oauth_field("username", username)?;
    check_non_empty("access token", tok)?;
    check_oauth_field("access token", tok)?;

    let mut out = Zeroizing::new(Vec::with_capacity(username.len() + tok.len() + 24));
    out.extend_from_slice(b"user=");
    out.extend_from_slice(username.as_bytes());
    out.extend_from_slice(b"\x01auth=Bearer ");
    out.extend_from_slice(tok.as_bytes());
    out.extend_from_slice(b"\x01\x01");
    Ok(out)
}

/// RFC 5801 `saslname` escaping for the GS2 header: `=` → `=3D`, `,` → `=2C`.
fn gs2_escape(name: &str) -> String {
    let mut s = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '=' => s.push_str("=3D"),
            ',' => s.push_str("=2C"),
            other => s.push(other),
        }
    }
    s
}

/// `OAUTHBEARER` (RFC 7628):
/// `n,a=<user>,^Ahost=<host>^Aport=<port>^Aauth=Bearer <token>^A^A`.
pub fn oauthbearer(
    username: &str,
    host: &str,
    port: u16,
    token: &SecretString,
) -> Result<Zeroizing<Vec<u8>>, AuthError> {
    let tok = token.expose_secret();
    check_non_empty("username", username)?;
    check_oauth_field("username", username)?;
    check_oauth_field("host", host)?;
    check_non_empty("access token", tok)?;
    check_oauth_field("access token", tok)?;

    let mut out = Zeroizing::new(Vec::with_capacity(
        username.len() + host.len() + tok.len() + 48,
    ));
    out.extend_from_slice(b"n,a=");
    out.extend_from_slice(gs2_escape(username).as_bytes());
    out.extend_from_slice(b",\x01host=");
    out.extend_from_slice(host.as_bytes());
    out.extend_from_slice(b"\x01port=");
    out.extend_from_slice(port.to_string().as_bytes());
    out.extend_from_slice(b"\x01auth=Bearer ");
    out.extend_from_slice(tok.as_bytes());
    out.extend_from_slice(b"\x01\x01");
    Ok(out)
}

/// Standard base64 of a (secret) SASL response, in a zeroizing buffer.
#[must_use]
pub fn base64_encode(raw: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut out = Zeroizing::new(vec![0u8; base64::encoded_len(raw.len(), true).unwrap_or(0)]);
    let written = base64::engine::general_purpose::STANDARD
        .encode_slice(raw, out.as_mut_slice())
        .unwrap_or(0);
    out.truncate(written);
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn s(v: &str) -> SecretString {
        SecretString::from(v.to_owned())
    }

    #[test]
    fn plain_layout_and_base64() {
        let raw = plain(None, "tim", &s("tanstaaftanstaaf")).unwrap();
        assert_eq!(raw.as_slice(), b"\0tim\0tanstaaftanstaaf");
        // RFC 4616 example.
        assert_eq!(
            base64_encode(&raw).as_slice(),
            b"AHRpbQB0YW5zdGFhZnRhbnN0YWFm"
        );
    }

    #[test]
    fn plain_rejects_separator_and_line_breaks() {
        assert!(plain(None, "a\0b", &s("p")).is_err());
        assert!(plain(None, "a", &s("p\0q")).is_err());
        assert!(plain(None, "a\r\nA2 DELETE INBOX", &s("p")).is_err());
        assert!(plain(None, "a", &s("p\r\n")).is_err());
        assert!(plain(Some("z\n"), "a", &s("p")).is_err());
        assert!(plain(None, "", &s("p")).is_err());
    }

    #[test]
    fn error_never_contains_the_secret() {
        let err = plain(None, "a", &s("sekrit\n")).unwrap_err();
        assert!(!err.to_string().contains("sekrit"));
    }

    #[test]
    fn xoauth2_layout() {
        let raw = xoauth2(
            "someuser@example.com",
            &s("ya29.vF9dft4qmTc2Nvb3RlckBhdHRhdmlzdGEuY29tCg"),
        )
        .unwrap();
        assert_eq!(
            raw.as_slice(),
            b"user=someuser@example.com\x01auth=Bearer ya29.vF9dft4qmTc2Nvb3RlckBhdHRhdmlzdGEuY29tCg\x01\x01"
        );
        assert!(xoauth2("a\x01b", &s("t")).is_err());
        assert!(xoauth2("a", &s("t\x01auth=evil")).is_err());
        assert!(xoauth2("a", &s("")).is_err());
    }

    #[test]
    fn oauthbearer_layout_and_gs2_escaping() {
        let raw = oauthbearer("u=s,er@example.com", "imap.example.com", 993, &s("tok")).unwrap();
        assert_eq!(
            raw.as_slice(),
            b"n,a=u=3Ds=2Cer@example.com,\x01host=imap.example.com\x01port=993\x01auth=Bearer tok\x01\x01"
        );
        assert!(oauthbearer("a", "h\x01", 1, &s("t")).is_err());
    }
}
