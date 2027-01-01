//! Typed interpretation of framed server responses.
//!
//! [`parse_response`] is total over arbitrary bytes: it returns an error for
//! anything malformed and never panics (it is a fuzz target). Unknown but
//! well-formed responses become [`Untagged::Other`] and are ignored by the
//! session. Server-supplied free text is sanitised before it is kept.

use crate::codec::uidset::UidSet;
use crate::codec::value::{parse_modseq, parse_u32, Cursor, Value};
use crate::error::{sanitize_server_text, ImapError, Result};
use crate::limits::Limits;

/// Status of a status response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    No,
    Bad,
    PreAuth,
    Bye,
}

impl Status {
    /// Wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "OK",
            Status::No => "NO",
            Status::Bad => "BAD",
            Status::PreAuth => "PREAUTH",
            Status::Bye => "BYE",
        }
    }
}

/// A message flag.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Flag {
    Seen,
    Answered,
    Flagged,
    Deleted,
    Draft,
    Recent,
    /// `$Forwarded` keyword.
    Forwarded,
    /// `\*` in PERMANENTFLAGS: new keywords may be created.
    Wildcard,
    /// Any other keyword or extension flag (sanitised, as sent).
    Keyword(String),
}

impl Flag {
    fn parse(raw: &[u8]) -> Self {
        let lower = raw.to_ascii_lowercase();
        match lower.as_slice() {
            b"\\seen" => Flag::Seen,
            b"\\answered" => Flag::Answered,
            b"\\flagged" => Flag::Flagged,
            b"\\deleted" => Flag::Deleted,
            b"\\draft" => Flag::Draft,
            b"\\recent" => Flag::Recent,
            b"$forwarded" => Flag::Forwarded,
            b"\\*" => Flag::Wildcard,
            _ => Flag::Keyword(sanitize_server_text(raw)),
        }
    }
}

/// Response code (`[...]` in a status response).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Code {
    Alert,
    Capability(Vec<String>),
    PermanentFlags(Vec<Flag>),
    UidValidity(u32),
    UidNext(u32),
    HighestModSeq(u64),
    NoModSeq,
    AppendUid {
        uidvalidity: u32,
        uids: UidSet,
    },
    CopyUid {
        uidvalidity: u32,
        source: UidSet,
        destination: UidSet,
    },
    ReadOnly,
    ReadWrite,
    Closed,
    TryCreate,
    /// Any other code (name only, sanitised).
    Other(String),
}

/// A status response (`OK`/`NO`/`BAD`/`PREAUTH`/`BYE`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusResponse {
    pub status: Status,
    pub code: Option<Code>,
    /// Human-readable text, sanitised.
    pub text: String,
}

/// One `LIST` entry. The name is kept as raw wire bytes; the session
/// validates and decodes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry {
    /// Attributes, lowercased (e.g. `\noselect`, `\sent`).
    pub attributes: Vec<String>,
    pub delimiter: Option<char>,
    pub name: Vec<u8>,
}

/// One `FETCH` response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fetch {
    pub seq: u32,
    pub uid: Option<u32>,
    pub flags: Option<Vec<Flag>>,
    pub modseq: Option<u64>,
    /// `INTERNALDATE` as Unix seconds (None if absent or unparseable).
    pub internal_date: Option<i64>,
    pub size: Option<u32>,
    /// `BODY[HEADER...]` / `RFC822.HEADER` data.
    pub header: Option<Vec<u8>>,
    /// `BODY[]` / `BODY[]<n>` / `RFC822` data.
    pub body: Option<Vec<u8>>,
}

/// Untagged data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Untagged {
    Status(StatusResponse),
    Capability(Vec<String>),
    Enabled(Vec<String>),
    List(ListEntry),
    Flags(Vec<Flag>),
    Exists(u32),
    Recent(u32),
    Expunge(u32),
    Fetch(Box<Fetch>),
    Search {
        uids: Vec<u32>,
        modseq: Option<u64>,
    },
    ESearch {
        uid: bool,
        all: Option<UidSet>,
        count: Option<u32>,
    },
    Vanished {
        earlier: bool,
        uids: UidSet,
    },
    /// A well-formed response we do not use.
    Other,
}

/// A complete server response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Tagged {
        tag: Vec<u8>,
        status: StatusResponse,
    },
    Untagged(Untagged),
    /// `+ ...` continuation request; the payload is the raw text after `+ `.
    Continuation(Vec<u8>),
}

/// Parses one framed response.
pub fn parse_response(bytes: &[u8], limits: &Limits) -> Result<Response> {
    let mut c = Cursor::new(bytes, limits);
    match c.peek() {
        Some(b'+') => {
            c.eat(b'+');
            c.eat(b' ');
            Ok(Response::Continuation(c.rest_of_line().to_vec()))
        }
        Some(b'*') => {
            c.eat(b'*');
            c.sp()?;
            let u = untagged(&mut c, limits)?;
            Ok(Response::Untagged(u))
        }
        Some(_) => {
            let tag = c.atom(true)?.to_vec();
            if tag.iter().any(|&b| b == b'+' || b == b'[' || b == b']') {
                return Err(ImapError::Protocol("invalid tag"));
            }
            c.sp()?;
            let name = c.atom(true)?;
            let status = match name.to_ascii_uppercase().as_slice() {
                b"OK" => Status::Ok,
                b"NO" => Status::No,
                b"BAD" => Status::Bad,
                _ => return Err(ImapError::Protocol("invalid tagged status")),
            };
            let status = resp_text(&mut c, status, limits)?;
            Ok(Response::Tagged { tag, status })
        }
        None => Err(ImapError::Protocol("empty response")),
    }
}

fn status_of(name: &[u8]) -> Option<Status> {
    Some(match name.to_ascii_uppercase().as_slice() {
        b"OK" => Status::Ok,
        b"NO" => Status::No,
        b"BAD" => Status::Bad,
        b"PREAUTH" => Status::PreAuth,
        b"BYE" => Status::Bye,
        _ => return None,
    })
}

fn untagged(c: &mut Cursor<'_>, limits: &Limits) -> Result<Untagged> {
    if c.peek().is_some_and(|b| b.is_ascii_digit()) {
        let n = c.number()?;
        c.sp()?;
        let name = c.atom(true)?.to_ascii_uppercase();
        return match name.as_slice() {
            b"EXISTS" => Ok(Untagged::Exists(n)),
            b"RECENT" => Ok(Untagged::Recent(n)),
            b"EXPUNGE" => {
                nonzero(n)?;
                Ok(Untagged::Expunge(n))
            }
            b"FETCH" => {
                nonzero(n)?;
                c.sp()?;
                Ok(Untagged::Fetch(Box::new(fetch(c, n, limits)?)))
            }
            _ => Ok(Untagged::Other),
        };
    }

    let name = c.atom(true)?;
    if let Some(status) = status_of(name) {
        return Ok(Untagged::Status(resp_text(c, status, limits)?));
    }
    match name.to_ascii_uppercase().as_slice() {
        b"CAPABILITY" => Ok(Untagged::Capability(atoms_to_eol(c)?)),
        b"ENABLED" => Ok(Untagged::Enabled(atoms_to_eol(c)?)),
        b"FLAGS" => {
            c.sp()?;
            Ok(Untagged::Flags(flag_list(c)?))
        }
        b"LIST" | b"LSUB" => {
            c.sp()?;
            Ok(Untagged::List(list_entry(c)?))
        }
        b"SEARCH" => search(c),
        b"ESEARCH" => esearch(c, limits),
        b"VANISHED" => {
            c.sp()?;
            let mut earlier = false;
            if c.peek() == Some(b'(') {
                let v = c.list(true)?;
                earlier =
                    matches!(&v, Value::List(items) if items.iter().any(|i| i.is_atom("EARLIER")));
                c.sp()?;
            }
            let set = c.atom(true)?;
            let uids = UidSet::parse(set, limits.max_uid_ranges)?;
            c.expect_eol()?;
            Ok(Untagged::Vanished { earlier, uids })
        }
        _ => Ok(Untagged::Other),
    }
}

fn nonzero(n: u32) -> Result<()> {
    if n == 0 {
        Err(ImapError::Protocol("zero message sequence number"))
    } else {
        Ok(())
    }
}

/// `resp-text = ["[" resp-text-code "]" SP] text`.
fn resp_text(c: &mut Cursor<'_>, status: Status, limits: &Limits) -> Result<StatusResponse> {
    let mut code = None;
    if !c.at_eol() {
        c.sp()?;
        if c.eat(b'[') {
            code = Some(resp_code(c, limits)?);
            if !c.eat(b']') {
                return Err(ImapError::Protocol("unterminated response code"));
            }
            c.skip_sp();
        }
    }
    let text = sanitize_server_text(c.rest_of_line());
    Ok(StatusResponse { status, code, text })
}

fn resp_code(c: &mut Cursor<'_>, limits: &Limits) -> Result<Code> {
    let name = c.atom(true)?.to_ascii_uppercase();
    let code = match name.as_slice() {
        b"ALERT" => Code::Alert,
        b"READ-ONLY" => Code::ReadOnly,
        b"READ-WRITE" => Code::ReadWrite,
        b"CLOSED" => Code::Closed,
        b"TRYCREATE" => Code::TryCreate,
        b"NOMODSEQ" => Code::NoModSeq,
        b"UIDVALIDITY" => {
            c.sp()?;
            Code::UidValidity(c.nz_number()?)
        }
        b"UIDNEXT" => {
            c.sp()?;
            Code::UidNext(c.nz_number()?)
        }
        b"HIGHESTMODSEQ" => {
            c.sp()?;
            Code::HighestModSeq(parse_modseq(c.atom(true)?)?)
        }
        b"CAPABILITY" => {
            let mut caps = Vec::new();
            while c.eat(b' ') {
                if c.peek() == Some(b']') {
                    break;
                }
                caps.push(String::from_utf8_lossy(c.atom(true)?).to_ascii_uppercase());
            }
            Code::Capability(caps)
        }
        b"PERMANENTFLAGS" => {
            c.sp()?;
            Code::PermanentFlags(flag_list(c)?)
        }
        b"APPENDUID" => {
            c.sp()?;
            let uidvalidity = c.nz_number()?;
            c.sp()?;
            let uids = UidSet::parse(c.atom(true)?, limits.max_uid_ranges)?;
            Code::AppendUid { uidvalidity, uids }
        }
        b"COPYUID" => {
            c.sp()?;
            let uidvalidity = c.nz_number()?;
            c.sp()?;
            let source = UidSet::parse(c.atom(true)?, limits.max_uid_ranges)?;
            c.sp()?;
            let destination = UidSet::parse(c.atom(true)?, limits.max_uid_ranges)?;
            Code::CopyUid {
                uidvalidity,
                source,
                destination,
            }
        }
        other => {
            // Unknown code: skip its arguments up to ']' on this line.
            while let Some(b) = c.peek() {
                if b == b']' || b == b'\r' || b == b'\n' {
                    break;
                }
                c.eat(b);
            }
            Code::Other(sanitize_server_text(other))
        }
    };
    Ok(code)
}

fn atoms_to_eol(c: &mut Cursor<'_>) -> Result<Vec<String>> {
    let mut out = Vec::new();
    loop {
        c.skip_sp();
        if c.at_eol() {
            return Ok(out);
        }
        out.push(String::from_utf8_lossy(c.atom(true)?).to_ascii_uppercase());
    }
}

fn flag_list(c: &mut Cursor<'_>) -> Result<Vec<Flag>> {
    match c.list(true)? {
        Value::List(items) => items
            .iter()
            .map(|v| match v {
                Value::Atom(a) => Ok(Flag::parse(a)),
                _ => Err(ImapError::Protocol("flag must be an atom")),
            })
            .collect(),
        _ => Err(ImapError::Protocol("expected a flag list")),
    }
}

fn list_entry(c: &mut Cursor<'_>) -> Result<ListEntry> {
    let attributes = match c.list(true)? {
        Value::List(items) => items
            .iter()
            .filter_map(Value::bytes)
            .map(|a| sanitize_server_text(a).to_ascii_lowercase())
            .collect(),
        _ => return Err(ImapError::Protocol("expected LIST attributes")),
    };
    c.sp()?;
    let delimiter = match c.nstring()? {
        None => None,
        Some(d) => match d.as_ref() {
            [b] if b.is_ascii() && !b.is_ascii_control() => Some(char::from(*b)),
            _ => return Err(ImapError::Protocol("invalid hierarchy delimiter")),
        },
    };
    c.sp()?;
    let name = c.astring()?.into_owned();
    // Optional LIST-EXTENDED data follows; it is ignored.
    Ok(ListEntry {
        attributes,
        delimiter,
        name,
    })
}

fn search(c: &mut Cursor<'_>) -> Result<Untagged> {
    let mut uids = Vec::new();
    let mut modseq = None;
    loop {
        c.skip_sp();
        if c.at_eol() {
            break;
        }
        if c.peek() == Some(b'(') {
            // (MODSEQ n)
            if let Value::List(items) = c.list(true)? {
                if let [m, Value::Atom(n)] = items.as_slice() {
                    if m.is_atom("MODSEQ") {
                        modseq = Some(parse_modseq(n)?);
                    }
                }
            }
            continue;
        }
        uids.push(c.nz_number()?);
    }
    Ok(Untagged::Search { uids, modseq })
}

fn esearch(c: &mut Cursor<'_>, limits: &Limits) -> Result<Untagged> {
    let mut uid = false;
    let mut all = None;
    let mut count = None;
    loop {
        c.skip_sp();
        if c.at_eol() {
            break;
        }
        if c.peek() == Some(b'(') {
            // (TAG "...") correlator
            c.list(true)?;
            continue;
        }
        let name = c.atom(true)?.to_ascii_uppercase();
        match name.as_slice() {
            b"UID" => uid = true,
            b"ALL" => {
                c.sp()?;
                all = Some(UidSet::parse(c.atom(true)?, limits.max_uid_ranges)?);
            }
            b"COUNT" => {
                c.sp()?;
                count = Some(c.number()?);
            }
            _ => {
                c.sp()?;
                c.value(true)?;
            }
        }
    }
    Ok(Untagged::ESearch { uid, all, count })
}

/// Classifies a FETCH data item name.
enum Item {
    Uid,
    Flags,
    ModSeq,
    InternalDate,
    Size,
    Header,
    Body,
    Ignored,
}

fn classify(name: &[u8]) -> Item {
    let up = name.to_ascii_uppercase();
    match up.as_slice() {
        b"UID" => return Item::Uid,
        b"FLAGS" => return Item::Flags,
        b"MODSEQ" => return Item::ModSeq,
        b"INTERNALDATE" => return Item::InternalDate,
        b"RFC822.SIZE" => return Item::Size,
        b"RFC822" => return Item::Body,
        b"RFC822.HEADER" => return Item::Header,
        _ => {}
    }
    let section = up
        .strip_prefix(b"BODY[")
        .or_else(|| up.strip_prefix(b"BINARY["));
    match section {
        Some(rest) if rest.starts_with(b"]") => Item::Body,
        Some(rest) if rest.starts_with(b"HEADER") => Item::Header,
        _ => Item::Ignored,
    }
}

fn fetch(c: &mut Cursor<'_>, seq: u32, limits: &Limits) -> Result<Fetch> {
    let _ = limits;
    let mut f = Fetch {
        seq,
        ..Fetch::default()
    };
    if !c.eat(b'(') {
        return Err(ImapError::Protocol("expected FETCH data list"));
    }
    loop {
        c.skip_sp();
        if c.eat(b')') {
            break;
        }
        if c.at_eol() {
            return Err(ImapError::Protocol("unterminated FETCH data"));
        }
        let name = c.atom(false)?;
        c.sp()?;
        match classify(name) {
            Item::Uid => f.uid = Some(c.nz_number()?),
            Item::Flags => f.flags = Some(flag_list(c)?),
            Item::ModSeq => match c.list(true)? {
                Value::List(items) => match items.as_slice() {
                    [Value::Atom(n)] => f.modseq = Some(parse_modseq(n)?),
                    _ => return Err(ImapError::Protocol("bad MODSEQ")),
                },
                _ => return Err(ImapError::Protocol("bad MODSEQ")),
            },
            Item::InternalDate => {
                f.internal_date = c.nstring()?.and_then(|d| parse_internal_date(&d));
            }
            Item::Size => f.size = Some(parse_u32(c.atom(true)?)?),
            Item::Header => f.header = c.nstring()?.map(std::borrow::Cow::into_owned),
            Item::Body => f.body = c.nstring()?.map(std::borrow::Cow::into_owned),
            Item::Ignored => {
                c.value(false)?;
            }
        }
    }
    c.expect_eol()?;
    Ok(f)
}

/// Parses `dd-Mon-yyyy hh:mm:ss +zzzz` (day may be space-padded) to Unix
/// seconds. Returns `None` on anything malformed.
pub(crate) fn parse_internal_date(raw: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(raw).ok()?.trim_start();
    let (date, rest) = s.split_once(' ')?;
    let (time, zone) = rest.split_once(' ')?;
    let mut dp = date.split('-');
    let day: i64 = dp.next()?.parse().ok()?;
    let month = match dp.next()?.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = dp.next()?.parse().ok()?;
    let mut tp = time.split(':');
    let h: i64 = tp.next()?.parse().ok()?;
    let m: i64 = tp.next()?.parse().ok()?;
    let sec: i64 = tp.next()?.parse().ok()?;
    if !(1..=31).contains(&day)
        || !(0..24).contains(&h)
        || !(0..60).contains(&m)
        || !(0..=60).contains(&sec)
        || !(1900..=9999).contains(&year)
    {
        return None;
    }
    let zb = zone.as_bytes();
    if zb.len() != 5 {
        return None;
    }
    let sign = match zb.first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let zh: i64 = zone.get(1..3)?.parse().ok()?;
    let zm: i64 = zone.get(3..5)?.parse().ok()?;
    let offset = sign * (zh * 3600 + zm * 60);
    Some(days_from_civil(year, month, day) * 86_400 + h * 3600 + m * 60 + sec - offset)
}

/// Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
    use super::*;

    fn p(s: &[u8]) -> Result<Response> {
        parse_response(s, &Limits::default())
    }

    fn untag(s: &[u8]) -> Untagged {
        match p(s).unwrap() {
            Response::Untagged(u) => u,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn status_and_codes() {
        let r = p(b"* OK [UIDVALIDITY 3857529045] UIDs valid\r\n").unwrap();
        assert_eq!(
            r,
            Response::Untagged(Untagged::Status(StatusResponse {
                status: Status::Ok,
                code: Some(Code::UidValidity(3_857_529_045)),
                text: "UIDs valid".into()
            }))
        );
        let r = p(b"A1 OK [CAPABILITY IMAP4rev1 IDLE MOVE] Logged in\r\n").unwrap();
        let Response::Tagged { tag, status } = r else {
            panic!()
        };
        assert_eq!(tag, b"A1");
        assert_eq!(
            status.code,
            Some(Code::Capability(vec![
                "IMAP4REV1".into(),
                "IDLE".into(),
                "MOVE".into()
            ]))
        );
        assert!(matches!(
            untag(b"* OK [PERMANENTFLAGS (\\Deleted \\Seen \\*)] Limited\r\n"),
            Untagged::Status(StatusResponse { code: Some(Code::PermanentFlags(f)), .. }) if f.contains(&Flag::Wildcard)
        ));
        assert!(matches!(
            p(b"A3 OK [APPENDUID 38505 3955] APPEND completed\r\n").unwrap(),
            Response::Tagged {
                status: StatusResponse {
                    code: Some(Code::AppendUid {
                        uidvalidity: 38505,
                        ..
                    }),
                    ..
                },
                ..
            }
        ));
        assert!(matches!(
            untag(b"* OK [HIGHESTMODSEQ 715194045007]\r\n"),
            Untagged::Status(StatusResponse {
                code: Some(Code::HighestModSeq(715_194_045_007)),
                ..
            })
        ));
        assert!(matches!(untag(b"* OK\r\n"), Untagged::Status(_)));
        assert!(matches!(
            untag(b"* BYE shutting down\r\n"),
            Untagged::Status(StatusResponse {
                status: Status::Bye,
                ..
            })
        ));
        assert!(matches!(
            untag(b"* NO [WEIRDCODE a b c] text\r\n"),
            Untagged::Status(StatusResponse {
                code: Some(Code::Other(_)),
                ..
            })
        ));
    }

    #[test]
    fn fetch_items() {
        let r = untag(
            b"* 12 FETCH (UID 4827 FLAGS (\\Seen $Forwarded custom) MODSEQ (12121231000) \
INTERNALDATE \"17-Jul-1996 02:44:25 -0700\" RFC822.SIZE 4286 \
BODY[HEADER.FIELDS (FROM SUBJECT)] {22}\r\nSubject: hi\r\nFrom: a\r\n \
BODYSTRUCTURE (\"text\" \"plain\" NIL NIL NIL \"7bit\" 3 1))\r\n",
        );
        let Untagged::Fetch(f) = r else { panic!() };
        assert_eq!(f.seq, 12);
        assert_eq!(f.uid, Some(4827));
        assert_eq!(
            f.flags,
            Some(vec![
                Flag::Seen,
                Flag::Forwarded,
                Flag::Keyword("custom".into())
            ])
        );
        assert_eq!(f.modseq, Some(12_121_231_000));
        assert_eq!(f.internal_date, Some(837_596_665));
        assert_eq!(f.size, Some(4286));
        assert_eq!(
            f.header.as_deref(),
            Some(&b"Subject: hi\r\nFrom: a\r\n"[..])
        );
        let r = untag(b"* 1 FETCH (UID 2 BODY[] NIL)\r\n");
        let Untagged::Fetch(f) = r else { panic!() };
        assert_eq!(f.body, None);
    }

    #[test]
    fn list_search_vanished_esearch() {
        let Untagged::List(l) = untag(b"* LIST (\\HasNoChildren \\Sent) \"/\" \"Sent Items\"\r\n")
        else {
            panic!()
        };
        assert_eq!(l.delimiter, Some('/'));
        assert_eq!(l.name, b"Sent Items");
        assert!(l.attributes.contains(&"\\sent".to_owned()));
        let Untagged::List(l) = untag(b"* LIST () NIL {5}\r\nINBOX\r\n") else {
            panic!()
        };
        assert_eq!(l.delimiter, None);
        assert_eq!(l.name, b"INBOX");
        assert!(p(b"* LIST () \"ab\" x\r\n").is_err());

        assert_eq!(
            untag(b"* SEARCH 2 3 6 (MODSEQ 917162500)\r\n"),
            Untagged::Search {
                uids: vec![2, 3, 6],
                modseq: Some(917_162_500)
            }
        );
        assert_eq!(
            untag(b"* SEARCH\r\n"),
            Untagged::Search {
                uids: vec![],
                modseq: None
            }
        );
        let Untagged::Vanished { earlier, uids } =
            untag(b"* VANISHED (EARLIER) 300:310,405,411\r\n")
        else {
            panic!()
        };
        assert!(earlier);
        assert_eq!(uids.len(), 13);
        let Untagged::ESearch { uid, all, count } =
            untag(b"* ESEARCH (TAG \"A282\") UID ALL 2,10:11 COUNT 3\r\n")
        else {
            panic!()
        };
        assert!(uid);
        assert_eq!(all.unwrap().len(), 3);
        assert_eq!(count, Some(3));
    }

    #[test]
    fn hostile_responses_are_rejected() {
        for bad in [
            &b"* 0 FETCH (UID 1)\r\n"[..],     // seq 0
            b"* 1 FETCH (UID 0)\r\n",          // UID 0
            b"* 1 FETCH (UID 4294967296)\r\n", // UID overflow
            b"* 1 FETCH (UID -1)\r\n",
            b"* 1 FETCH (MODSEQ (0))\r\n",
            b"* 1 FETCH (UID 5\r\n", // unterminated
            b"* 1 FETCH (UID 5) trailing\r\n",
            b"* OK [UIDVALIDITY 0] bad\r\n",
            b"* OK [UIDVALIDITY abc] bad\r\n",
            b"* OK [UIDNEXT 1\r\n",
            b"* VANISHED 1:*\r\n",
            b"* VANISHED 0\r\n",
            b"A1 PREAUTH x\r\n", // tagged PREAUTH invalid
            b"A+1 OK x\r\n",
            b"",
            b"* SEARCH 1 0\r\n",
        ] {
            assert!(p(bad).is_err(), "{:?}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn server_text_is_sanitized_in_status() {
        let r = p(b"A1 NO \x1b[2Jevil\xe2\x80\xae text\r\n").unwrap();
        let Response::Tagged { status, .. } = r else {
            panic!()
        };
        assert_eq!(status.text, "[2Jevil text");
    }

    #[test]
    fn internal_date() {
        assert_eq!(parse_internal_date(b" 1-Jan-1970 00:00:00 +0000"), Some(0));
        assert_eq!(parse_internal_date(b"01-Jan-1970 01:00:00 +0100"), Some(0));
        assert_eq!(parse_internal_date(b"32-Jan-1970 00:00:00 +0000"), None);
        assert_eq!(parse_internal_date(b"garbage"), None);
    }
}
