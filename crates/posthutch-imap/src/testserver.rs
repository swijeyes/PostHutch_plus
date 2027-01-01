//! In-process IMAP servers for tests (synthetic data only):
//!
//! - TLS material generated at runtime with `rcgen` (self-signed leaves and
//!   a throwaway test CA; nothing is written to disk).
//! - [`ServerIo`]: line/literal helpers for hand-written hostile scripts.
//! - [`FakeImap`]: a small stateful server implementing the subset of
//!   IMAP4rev1 + IDLE/MOVE/UIDPLUS/CONDSTORE/QRESYNC/ESEARCH the client uses,
//!   with knobs for capabilities, dropped connections, and UIDVALIDITY
//!   changes.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::missing_panics_doc,
    clippy::too_many_lines,
    clippy::format_push_string,
    clippy::semicolon_if_nothing_returned,
    clippy::similar_names,
    clippy::single_match_else,
    dead_code,
    unreachable_pub,
    missing_debug_implementations,
    clippy::new_without_default,
    clippy::must_use_candidate,
    clippy::missing_errors_doc,
    clippy::return_self_not_must_use
)]

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio_rustls::TlsAcceptor;

use crate::tls::CertFingerprint;

// ---------------------------------------------------------------------------
// TLS material
// ---------------------------------------------------------------------------

/// A server certificate + key.
pub struct TestCert {
    pub cert: CertificateDer<'static>,
    pub key: PrivatePkcs8KeyDer<'static>,
    pub fingerprint: CertFingerprint,
}

impl TestCert {
    pub fn server_config(&self) -> Arc<rustls::ServerConfig> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![self.cert.clone()],
                PrivateKeyDer::Pkcs8(self.key.clone_key()),
            )
            .unwrap();
        Arc::new(cfg)
    }

    pub fn acceptor(&self) -> TlsAcceptor {
        TlsAcceptor::from(self.server_config())
    }
}

fn leaf_params(hosts: &[&str]) -> rcgen::CertificateParams {
    let mut p =
        rcgen::CertificateParams::new(hosts.iter().map(|h| (*h).to_owned()).collect::<Vec<_>>())
            .unwrap();
    p.distinguished_name
        .push(rcgen::DnType::CommonName, "posthutch test server");
    p.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    let now = time::OffsetDateTime::now_utc();
    p.not_before = now - time::Duration::days(1);
    p.not_after = now + time::Duration::days(30);
    p
}

/// Self-signed leaf for `hosts`.
pub fn self_signed(hosts: &[&str]) -> TestCert {
    let key = rcgen::KeyPair::generate().unwrap();
    let cert = leaf_params(hosts).self_signed(&key).unwrap();
    let der = cert.der().clone();
    TestCert {
        fingerprint: CertFingerprint::of_der(&der),
        cert: der,
        key: PrivatePkcs8KeyDer::from(key.serialize_der()),
    }
}

/// A throwaway CA.
pub struct TestCa {
    pub cert: CertificateDer<'static>,
    issuer: rcgen::Issuer<'static, rcgen::KeyPair>,
}

pub fn test_ca() -> TestCa {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut p = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
    p.distinguished_name
        .push(rcgen::DnType::CommonName, "posthutch test CA");
    p.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    p.key_usages = vec![
        rcgen::KeyUsagePurpose::KeyCertSign,
        rcgen::KeyUsagePurpose::CrlSign,
    ];
    let now = time::OffsetDateTime::now_utc();
    p.not_before = now - time::Duration::days(2);
    p.not_after = now + time::Duration::days(60);
    let cert = p.self_signed(&key).unwrap();
    TestCa {
        cert: cert.der().clone(),
        issuer: rcgen::Issuer::new(p, key),
    }
}

impl TestCa {
    /// A leaf for `hosts`; `expired` makes it valid only in the past.
    pub fn leaf(&self, hosts: &[&str], expired: bool) -> TestCert {
        let key = rcgen::KeyPair::generate().unwrap();
        let mut p = leaf_params(hosts);
        if expired {
            let now = time::OffsetDateTime::now_utc();
            p.not_before = now - time::Duration::days(20);
            p.not_after = now - time::Duration::days(10);
        }
        let cert = p.signed_by(&key, &self.issuer).unwrap();
        let der = cert.der().clone();
        TestCert {
            fingerprint: CertFingerprint::of_der(&der),
            cert: der,
            key: PrivatePkcs8KeyDer::from(key.serialize_der()),
        }
    }
}

// ---------------------------------------------------------------------------
// Listener + line I/O
// ---------------------------------------------------------------------------

/// Any duplex byte stream.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// Binds 127.0.0.1:0 and runs `handler(connection_index, tcp)` per client.
pub async fn listen<F, Fut>(handler: F) -> SocketAddr
where
    F: Fn(usize, TcpStream) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    tokio::spawn(async move {
        let mut n = 0;
        while let Ok((tcp, _)) = listener.accept().await {
            let h = Arc::clone(&handler);
            tokio::spawn(h(n, tcp));
            n += 1;
        }
    });
    addr
}

/// Server-side line I/O over any stream.
pub struct ServerIo<S> {
    pub io: BufReader<S>,
}

impl<S: Io> ServerIo<S> {
    pub fn new(s: S) -> Self {
        Self {
            io: BufReader::new(s),
        }
    }

    pub async fn send(&mut self, data: &[u8]) {
        let _ = self.io.get_mut().write_all(data).await;
        let _ = self.io.get_mut().flush().await;
    }

    /// Reads one CRLF line (without terminator). `None` on EOF.
    pub async fn line(&mut self) -> Option<String> {
        let mut buf = Vec::new();
        let n = self.io.read_until(b'\n', &mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        while buf.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
            buf.pop();
        }
        Some(String::from_utf8_lossy(&buf).into_owned())
    }

    pub async fn exact(&mut self, n: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0; n];
        self.io.read_exact(&mut buf).await.ok()?;
        Some(buf)
    }

    /// Reads a command and returns `(tag, rest)`.
    pub async fn command(&mut self) -> Option<(String, String)> {
        let l = self.line().await?;
        let (tag, rest) = l.split_once(' ').unwrap_or((l.as_str(), ""));
        Some((tag.to_owned(), rest.to_owned()))
    }

    pub fn into_inner(self) -> S {
        self.io.into_inner()
    }
}

/// Accepts TLS on `tcp` with `cert`.
pub async fn accept_tls(
    tcp: TcpStream,
    cert: &TestCert,
) -> Option<tokio_rustls::server::TlsStream<TcpStream>> {
    cert.acceptor().accept(tcp).await.ok()
}

// ---------------------------------------------------------------------------
// Fake stateful server
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Msg {
    pub uid: u32,
    pub flags: BTreeSet<String>,
    pub modseq: u64,
    pub raw: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Mailbox {
    pub uidvalidity: u32,
    pub uidnext: u32,
    pub modseq: u64,
    pub msgs: Vec<Msg>,
    /// (uid, modseq at expunge)
    pub expunged: Vec<(u32, u64)>,
    pub special: Option<&'static str>,
}

impl Mailbox {
    pub fn new(uidvalidity: u32) -> Self {
        Self {
            uidvalidity,
            uidnext: 1,
            modseq: 1,
            msgs: Vec::new(),
            expunged: Vec::new(),
            special: None,
        }
    }

    pub fn add(&mut self, raw: &[u8], flags: &[&str]) -> u32 {
        self.modseq += 1;
        let uid = self.uidnext;
        self.uidnext += 1;
        self.msgs.push(Msg {
            uid,
            flags: flags.iter().map(|f| (*f).to_owned()).collect(),
            modseq: self.modseq,
            raw: raw.to_vec(),
        });
        uid
    }

    pub fn set_flag(&mut self, uid: u32, flag: &str, on: bool) {
        self.modseq += 1;
        let m = self.modseq;
        if let Some(msg) = self.msgs.iter_mut().find(|x| x.uid == uid) {
            if on {
                msg.flags.insert(flag.to_owned());
            } else {
                msg.flags.remove(flag);
            }
            msg.modseq = m;
        }
    }

    pub fn expunge_uid(&mut self, uid: u32) -> Option<usize> {
        let pos = self.msgs.iter().position(|x| x.uid == uid)?;
        self.modseq += 1;
        self.msgs.remove(pos);
        self.expunged.push((uid, self.modseq));
        Some(pos + 1)
    }

    fn max_uid(&self) -> u32 {
        self.msgs.last().map_or(0, |m| m.uid)
    }
}

pub struct State {
    pub caps: Vec<&'static str>,
    pub user: String,
    pub pass: String,
    pub mailboxes: BTreeMap<String, Mailbox>,
    /// Subscribed mailbox names (SUBSCRIBE / UNSUBSCRIBE).
    pub subscribed: std::collections::BTreeSet<String>,
    /// Mailboxes that exist but answer SELECT/EXAMINE with NO.
    pub refuse_select: std::collections::BTreeSet<String>,
    /// Every command line received (for assertions).
    pub log: Vec<String>,
    /// Drop the connection with this index when a command containing the
    /// string arrives.
    pub drop_when: Option<(usize, &'static str)>,
    pub connections: usize,
}

#[derive(Clone)]
pub struct FakeImap {
    pub state: Arc<Mutex<State>>,
    pub notify: Arc<Notify>,
    pub cert: Arc<TestCert>,
}

pub const ALL_CAPS: &[&str] = &[
    "IMAP4rev1",
    "AUTH=PLAIN",
    "SASL-IR",
    "IDLE",
    "MOVE",
    "UIDPLUS",
    "CONDSTORE",
    "QRESYNC",
    "ENABLE",
    "ESEARCH",
    "LITERAL+",
    "SPECIAL-USE",
    "LIST-EXTENDED",
    "UNSELECT",
];

pub fn sample_message(n: u32, subject: &str) -> Vec<u8> {
    format!(
        "From: Alice Example <alice@example.com>\r\nTo: bob@example.com\r\nSubject: {subject}\r\n\
Message-ID: <msg{n}@example.com>\r\nDate: Mon, 1 Jan 2024 10:00:00 +0000\r\n\
Content-Type: text/plain\r\n\r\nBody of message {n} zebra{n}\r\n"
    )
    .into_bytes()
}

impl FakeImap {
    /// A fake with INBOX (3 messages) and Archive, all capabilities.
    pub fn new() -> Self {
        let mut inbox = Mailbox::new(1000);
        for i in 1..=3 {
            inbox.add(
                &sample_message(i, &format!("Hello {i}")),
                if i == 1 { &["\\Seen"] } else { &[] },
            );
        }
        let mut archive = Mailbox::new(2000);
        archive.special = Some("\\Archive");
        let mut mailboxes = BTreeMap::new();
        mailboxes.insert("INBOX".to_owned(), inbox);
        mailboxes.insert("Archive".to_owned(), archive);
        Self {
            state: Arc::new(Mutex::new(State {
                caps: ALL_CAPS.to_vec(),
                user: "alice@example.com".into(),
                pass: "correct horse".into(),
                mailboxes,
                subscribed: std::collections::BTreeSet::new(),
                refuse_select: std::collections::BTreeSet::new(),
                log: Vec::new(),
                drop_when: None,
                connections: 0,
            })),
            notify: Arc::new(Notify::new()),
            cert: Arc::new(self_signed(&["localhost"])),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.state.lock().unwrap())
    }

    /// Starts listening (implicit TLS).
    pub async fn start(&self) -> SocketAddr {
        let me = self.clone();
        listen(move |idx, tcp| {
            let me = me.clone();
            async move {
                me.with(|s| s.connections += 1);
                if let Some(tls) = accept_tls(tcp, &me.cert).await {
                    me.serve(idx, ServerIo::new(tls)).await;
                }
            }
        })
        .await
    }

    async fn serve<S: Io>(&self, idx: usize, mut io: ServerIo<S>) {
        io.send(b"* OK fake IMAP ready\r\n").await;
        let mut authed = false;
        let mut qresync = false;
        let mut selected: Option<String> = None;
        loop {
            let Some(line) = io.line().await else { return };
            self.with(|s| s.log.push(line.clone()));
            let drop_now = self.with(|s| {
                s.drop_when
                    .is_some_and(|(i, pat)| i == idx && line.contains(pat))
            });
            if drop_now {
                return;
            }
            let (tag, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
            let tag = tag.to_owned();
            let toks = tokens(rest);
            let verb = toks
                .first()
                .map(|t| t.to_ascii_uppercase())
                .unwrap_or_default();
            let verb2 = toks
                .get(1)
                .map(|t| t.to_ascii_uppercase())
                .unwrap_or_default();
            let mut out: Vec<u8> = Vec::new();
            match (verb.as_str(), verb2.as_str()) {
                ("CAPABILITY", _) => {
                    let caps = self.with(|s| s.caps.join(" "));
                    out.extend(format!("* CAPABILITY {caps}\r\n{tag} OK done\r\n").bytes());
                }
                ("NOOP", _) => out.extend(format!("{tag} OK noop\r\n").bytes()),
                ("LOGOUT", _) => {
                    io.send(format!("* BYE bye\r\n{tag} OK logout\r\n").as_bytes())
                        .await;
                    return;
                }
                ("AUTHENTICATE", _) => {
                    let b64 = match toks.get(2) {
                        Some(ir) => ir.clone(),
                        None => {
                            io.send(b"+ \r\n").await;
                            io.line().await.unwrap_or_default()
                        }
                    };
                    let ok = self.with(|s| b64 == plain_b64(&s.user, &s.pass));
                    if ok {
                        authed = true;
                        out.extend(format!("{tag} OK authenticated\r\n").bytes());
                    } else {
                        out.extend(
                            format!("{tag} NO [AUTHENTICATIONFAILED] invalid credentials\r\n")
                                .bytes(),
                        );
                    }
                }
                ("LOGIN", _) => {
                    let ok =
                        self.with(|s| toks.get(1) == Some(&s.user) && toks.get(2) == Some(&s.pass));
                    authed = ok;
                    out.extend(
                        if ok {
                            format!("{tag} OK logged in\r\n")
                        } else {
                            format!("{tag} NO bad\r\n")
                        }
                        .bytes(),
                    );
                }
                _ if !authed => out.extend(format!("{tag} BAD authenticate first\r\n").bytes()),
                ("ENABLE", _) => {
                    if toks.iter().any(|t| t.eq_ignore_ascii_case("QRESYNC")) {
                        qresync = true;
                        out.extend(b"* ENABLED QRESYNC\r\n");
                    }
                    out.extend(format!("{tag} OK enabled\r\n").bytes());
                }
                ("CREATE", _) => {
                    let name = toks.get(1).cloned().unwrap_or_default();
                    let created = self.with(|s| {
                        if s.mailboxes.contains_key(&name) {
                            return false;
                        }
                        let uv = 3000 + u32::try_from(s.mailboxes.len()).unwrap();
                        s.mailboxes.insert(name, Mailbox::new(uv));
                        true
                    });
                    let st = if created { "OK" } else { "NO [ALREADYEXISTS]" };
                    out.extend(format!("{tag} {st} create\r\n").bytes());
                }
                ("SUBSCRIBE" | "UNSUBSCRIBE", _) => {
                    let name = toks.get(1).cloned().unwrap_or_default();
                    self.with(|s| {
                        if verb == "SUBSCRIBE" {
                            s.subscribed.insert(name);
                        } else {
                            s.subscribed.remove(&name);
                        }
                    });
                    out.extend(format!("{tag} OK {verb}\r\n").bytes());
                }
                ("UNSELECT", _) => {
                    selected = None;
                    out.extend(format!("{tag} OK unselected\r\n").bytes());
                }
                ("DELETE", _) => {
                    let name = toks.get(1).cloned().unwrap_or_default();
                    if selected.as_deref() == Some(name.as_str()) {
                        // Dovecot's behaviour when the selected mailbox goes.
                        self.with(|s| s.mailboxes.remove(&name));
                        io.send(b"* BYE Selected mailbox was deleted, have to disconnect.\r\n")
                            .await;
                        return;
                    }
                    let gone = self.with(|s| s.mailboxes.remove(&name).is_some());
                    let st = if gone { "OK" } else { "NO [NONEXISTENT]" };
                    out.extend(format!("{tag} {st} delete\r\n").bytes());
                }
                ("LIST", _) => {
                    self.with(|s| {
                        for (name, mb) in &s.mailboxes {
                            let attrs = mb.special.unwrap_or("\\HasNoChildren");
                            out.extend(format!("* LIST ({attrs}) \"/\" \"{name}\"\r\n").bytes());
                        }
                    });
                    out.extend(format!("{tag} OK list\r\n").bytes());
                }
                ("SELECT" | "EXAMINE", _)
                    if self.with(|s| toks.get(1).is_some_and(|n| s.refuse_select.contains(n))) =>
                {
                    selected = None;
                    out.extend(format!("{tag} NO [NOPERM] cannot open\r\n").bytes());
                }
                ("SELECT" | "EXAMINE", _) => {
                    let name = toks.get(1).cloned().unwrap_or_default();
                    let q = toks.get(2).and_then(|p| parse_qresync(p));
                    let resp = self.with(|s| {
                        let condstore = s.caps.contains(&"CONDSTORE");
                        s.mailboxes.get(&name).map(|mb| {
                            let mut r = String::new();
                            if selected.is_some() && qresync {
                                r.push_str("* OK [CLOSED] previous mailbox closed\r\n");
                            }
                            r.push_str(
                                "* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)\r\n",
                            );
                            r.push_str(&format!("* {} EXISTS\r\n", mb.msgs.len()));
                            r.push_str(&format!("* OK [UIDVALIDITY {}] ok\r\n", mb.uidvalidity));
                            r.push_str(&format!("* OK [UIDNEXT {}] ok\r\n", mb.uidnext));
                            if condstore {
                                r.push_str(&format!("* OK [HIGHESTMODSEQ {}] ok\r\n", mb.modseq));
                            }
                            if let (Some((uv, since)), true) = (q, qresync) {
                                if uv == mb.uidvalidity {
                                    let gone: Vec<u32> = mb
                                        .expunged
                                        .iter()
                                        .filter(|(_, m)| *m > since)
                                        .map(|(u, _)| *u)
                                        .collect();
                                    if !gone.is_empty() {
                                        let list: Vec<String> =
                                            gone.iter().map(ToString::to_string).collect();
                                        r.push_str(&format!(
                                            "* VANISHED (EARLIER) {}\r\n",
                                            list.join(",")
                                        ));
                                    }
                                    for (i, m) in mb.msgs.iter().enumerate() {
                                        if m.modseq > since {
                                            r.push_str(&format!(
                                                "* {} FETCH (UID {} FLAGS ({}) MODSEQ ({}))\r\n",
                                                i + 1,
                                                m.uid,
                                                flags_str(&m.flags),
                                                m.modseq
                                            ));
                                        }
                                    }
                                }
                            }
                            r
                        })
                    });
                    match resp {
                        Some(r) => {
                            selected = Some(name);
                            out.extend(r.bytes());
                            let rw = if verb == "EXAMINE" {
                                "READ-ONLY"
                            } else {
                                "READ-WRITE"
                            };
                            out.extend(format!("{tag} OK [{rw}] selected\r\n").bytes());
                        }
                        None => {
                            selected = None;
                            out.extend(format!("{tag} NO no such mailbox\r\n").bytes());
                        }
                    }
                }
                ("UID", "SEARCH") => {
                    let sel = selected.clone().unwrap_or_default();
                    let esearch = toks.iter().any(|t| t.eq_ignore_ascii_case("RETURN"));
                    let uids: Vec<u32> = self.with(|s| {
                        let mb = &s.mailboxes[&sel];
                        let crit: Vec<&String> = toks
                            .iter()
                            .skip(2)
                            .filter(|t| !t.eq_ignore_ascii_case("RETURN") && !t.starts_with('('))
                            .collect();
                        match crit.first().map(|c| c.to_ascii_uppercase()).as_deref() {
                            Some("UID") => {
                                let set = parse_set(crit[1], mb.max_uid());
                                mb.msgs
                                    .iter()
                                    .filter(|m| in_set(&set, m.uid))
                                    .map(|m| m.uid)
                                    .collect()
                            }
                            Some("HEADER") => {
                                let want = crit[2].to_ascii_lowercase();
                                mb.msgs
                                    .iter()
                                    .filter(|m| {
                                        String::from_utf8_lossy(&m.raw)
                                            .to_ascii_lowercase()
                                            .contains(&want)
                                    })
                                    .map(|m| m.uid)
                                    .collect()
                            }
                            _ => mb.msgs.iter().map(|m| m.uid).collect(),
                        }
                    });
                    let list: Vec<String> = uids.iter().map(ToString::to_string).collect();
                    if esearch {
                        if list.is_empty() {
                            out.extend(format!("* ESEARCH (TAG \"{tag}\") UID\r\n").bytes());
                        } else {
                            out.extend(
                                format!("* ESEARCH (TAG \"{tag}\") UID ALL {}\r\n", list.join(","))
                                    .bytes(),
                            );
                        }
                    } else {
                        out.extend(
                            format!("* SEARCH {}\r\n", list.join(" "))
                                .trim_end()
                                .bytes(),
                        );
                        out.extend(b"\r\n");
                    }
                    out.extend(format!("{tag} OK search\r\n").bytes());
                }
                ("UID", "FETCH") => {
                    let sel = selected.clone().unwrap_or_default();
                    let items = toks
                        .get(3)
                        .cloned()
                        .unwrap_or_default()
                        .to_ascii_uppercase();
                    let since = toks.get(4).and_then(|p| {
                        p.trim_matches(|c| c == '(' || c == ')')
                            .strip_prefix("CHANGEDSINCE ")
                            .and_then(|n| n.parse::<u64>().ok())
                    });
                    self.with(|s| {
                        let condstore = s.caps.contains(&"CONDSTORE");
                        let mb = &s.mailboxes[&sel];
                        let set = parse_set(&toks[2], mb.max_uid());
                        for (i, m) in mb.msgs.iter().enumerate() {
                            if !in_set(&set, m.uid) || since.is_some_and(|c| m.modseq <= c) {
                                continue;
                            }
                            let mut parts = vec![format!("UID {}", m.uid)];
                            if items.contains("FLAGS") {
                                parts.push(format!("FLAGS ({})", flags_str(&m.flags)));
                            }
                            if condstore && (items.contains("MODSEQ") || since.is_some()) {
                                parts.push(format!("MODSEQ ({})", m.modseq));
                            }
                            if items.contains("INTERNALDATE") {
                                parts
                                    .push("INTERNALDATE \"01-Jan-2024 10:00:00 +0000\"".to_owned());
                            }
                            if items.contains("RFC822.SIZE") {
                                parts.push(format!("RFC822.SIZE {}", m.raw.len()));
                            }
                            let mut line =
                                format!("* {} FETCH ({}", i + 1, parts.join(" ")).into_bytes();
                            if items.contains("BODY.PEEK[HEADER") {
                                let end = m
                                    .raw
                                    .windows(4)
                                    .position(|w| w == b"\r\n\r\n")
                                    .map_or(m.raw.len(), |p| p + 4);
                                let hdr = &m.raw[..end];
                                line.extend(
                                    format!(" BODY[HEADER.FIELDS (SUBJECT)] {{{}}}\r\n", hdr.len())
                                        .bytes(),
                                );
                                line.extend_from_slice(hdr);
                            }
                            if items.contains("BODY.PEEK[]") {
                                line.extend(format!(" BODY[] {{{}}}\r\n", m.raw.len()).bytes());
                                line.extend_from_slice(&m.raw);
                            }
                            line.extend(b")\r\n");
                            out.extend(line);
                        }
                    });
                    out.extend(format!("{tag} OK fetch\r\n").bytes());
                }
                ("UID", "STORE") => {
                    let sel = selected.clone().unwrap_or_default();
                    let op = toks
                        .get(3)
                        .cloned()
                        .unwrap_or_default()
                        .to_ascii_uppercase();
                    let flags: Vec<String> = toks
                        .get(4)
                        .map(|l| {
                            l.trim_matches(|c| c == '(' || c == ')')
                                .split(' ')
                                .map(ToOwned::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    self.with(|s| {
                        let mb = s.mailboxes.get_mut(&sel).unwrap();
                        let set = parse_set(&toks[2], mb.max_uid());
                        let uids: Vec<u32> = mb
                            .msgs
                            .iter()
                            .filter(|m| in_set(&set, m.uid))
                            .map(|m| m.uid)
                            .collect();
                        for uid in uids {
                            for f in &flags {
                                mb.set_flag(uid, f, op.starts_with('+'));
                            }
                        }
                    });
                    out.extend(format!("{tag} OK store\r\n").bytes());
                }
                ("UID", "COPY" | "MOVE") => {
                    let sel = selected.clone().unwrap_or_default();
                    let dest = toks.get(3).cloned().unwrap_or_default();
                    let r = self.with(|s| {
                        if !s.mailboxes.contains_key(&dest) {
                            return None;
                        }
                        let src = s.mailboxes[&sel].clone();
                        let set = parse_set(&toks[2], src.max_uid());
                        let moving: Vec<Msg> = src
                            .msgs
                            .iter()
                            .filter(|m| in_set(&set, m.uid))
                            .cloned()
                            .collect();
                        let d = s.mailboxes.get_mut(&dest).unwrap();
                        for m in &moving {
                            let flags: Vec<&str> = m.flags.iter().map(String::as_str).collect();
                            d.add(&m.raw, &flags);
                        }
                        let mut resp = String::new();
                        if verb2 == "MOVE" {
                            let mb = s.mailboxes.get_mut(&sel).unwrap();
                            for m in &moving {
                                if let Some(seq) = mb.expunge_uid(m.uid) {
                                    if qresync {
                                        resp.push_str(&format!("* VANISHED {}\r\n", m.uid));
                                    } else {
                                        resp.push_str(&format!("* {seq} EXPUNGE\r\n"));
                                    }
                                }
                            }
                        }
                        Some(resp)
                    });
                    match r {
                        Some(resp) => {
                            out.extend(resp.bytes());
                            out.extend(format!("{tag} OK done\r\n").bytes());
                        }
                        None => {
                            out.extend(format!("{tag} NO [TRYCREATE] no such mailbox\r\n").bytes())
                        }
                    }
                }
                ("UID", "EXPUNGE") => {
                    let sel = selected.clone().unwrap_or_default();
                    let resp = self.with(|s| {
                        let mb = s.mailboxes.get_mut(&sel).unwrap();
                        let set = parse_set(&toks[2], mb.max_uid());
                        let uids: Vec<u32> = mb
                            .msgs
                            .iter()
                            .filter(|m| in_set(&set, m.uid) && m.flags.contains("\\Deleted"))
                            .map(|m| m.uid)
                            .collect();
                        let mut r = String::new();
                        for uid in uids {
                            if let Some(seq) = mb.expunge_uid(uid) {
                                if qresync {
                                    r.push_str(&format!("* VANISHED {uid}\r\n"));
                                } else {
                                    r.push_str(&format!("* {seq} EXPUNGE\r\n"));
                                }
                            }
                        }
                        r
                    });
                    out.extend(resp.bytes());
                    out.extend(format!("{tag} OK expunged\r\n").bytes());
                }
                ("APPEND", _) => {
                    let name = toks.get(1).cloned().unwrap_or_default();
                    let flags: Vec<String> = toks
                        .iter()
                        .find(|t| t.starts_with('('))
                        .map(|l| {
                            l.trim_matches(|c| c == '(' || c == ')')
                                .split(' ')
                                .map(ToOwned::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    let marker = toks.last().cloned().unwrap_or_default();
                    let inner = marker.trim_start_matches('{').trim_end_matches('}');
                    let (n, sync) = match inner.strip_suffix('+') {
                        Some(n) => (n.parse::<usize>().unwrap_or(0), false),
                        None => (inner.parse::<usize>().unwrap_or(0), true),
                    };
                    if sync {
                        io.send(b"+ go ahead\r\n").await;
                    }
                    let Some(data) = io.exact(n).await else {
                        return;
                    };
                    let _ = io.line().await;
                    let r = self.with(|s| {
                        let uidplus = s.caps.contains(&"UIDPLUS");
                        s.mailboxes.get_mut(&name).map(|mb| {
                            let f: Vec<&str> = flags
                                .iter()
                                .map(String::as_str)
                                .filter(|f| !f.is_empty())
                                .collect();
                            let uid = mb.add(&data, &f);
                            if uidplus {
                                format!(
                                    "{tag} OK [APPENDUID {} {uid}] appended\r\n",
                                    mb.uidvalidity
                                )
                            } else {
                                format!("{tag} OK appended\r\n")
                            }
                        })
                    });
                    out.extend(
                        r.unwrap_or_else(|| format!("{tag} NO [TRYCREATE] no mailbox\r\n"))
                            .bytes(),
                    );
                }
                ("IDLE", _) => {
                    io.send(b"+ idling\r\n").await;
                    let sel = selected.clone().unwrap_or_default();
                    let notify = Arc::clone(&self.notify);
                    tokio::select! {
                        l = io.line() => {
                            if l.is_none() { return; }
                        }
                        () = notify.notified() => {
                            let n = self.with(|s| s.mailboxes[&sel].msgs.len());
                            io.send(format!("* {n} EXISTS\r\n").as_bytes()).await;
                            if io.line().await.is_none() { return; }
                        }
                    }
                    out.extend(format!("{tag} OK idle done\r\n").bytes());
                }
                _ => out.extend(format!("{tag} BAD unknown command\r\n").bytes()),
            }
            io.send(&out).await;
        }
    }
}

fn flags_str(flags: &BTreeSet<String>) -> String {
    flags.iter().cloned().collect::<Vec<_>>().join(" ")
}

pub fn plain_b64(user: &str, pass: &str) -> String {
    let raw = format!("\0{user}\0{pass}");
    String::from_utf8(posthutch_auth::sasl::base64_encode(raw.as_bytes()).to_vec()).unwrap()
}

fn parse_qresync(p: &str) -> Option<(u32, u64)> {
    let inner = p.strip_prefix("(QRESYNC (")?.strip_suffix("))")?;
    let mut it = inner.split(' ');
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

/// Parses a sequence set; `*` is the largest UID (RFC 3501 semantics, so
/// `n:*` with n > max still matches the last message).
fn parse_set(s: &str, max: u32) -> Vec<(u32, u32)> {
    s.split(',')
        .filter_map(|item| {
            let val = |x: &str| if x == "*" { Some(max) } else { x.parse().ok() };
            let (a, b) = match item.split_once(':') {
                Some((a, b)) => (val(a)?, val(b)?),
                None => (val(item)?, val(item)?),
            };
            Some((a.min(b), a.max(b)))
        })
        .collect()
}

fn in_set(set: &[(u32, u32)], uid: u32) -> bool {
    set.iter().any(|&(a, b)| uid >= a && uid <= b)
}

/// Splits a command into tokens: quoted strings (unescaped), parenthesised
/// groups (raw), and atoms (with `[...]` sections kept intact).
pub fn tokens(s: &str) -> Vec<String> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b' ' => i += 1,
            b'"' => {
                let mut t = Vec::new();
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        i += 1;
                    }
                    t.push(b[i]);
                    i += 1;
                }
                i += 1;
                out.push(String::from_utf8_lossy(&t).into_owned());
            }
            b'(' => {
                let start = i;
                let mut depth = 0;
                while i < b.len() {
                    match b[i] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                out.push(s[start..i].to_owned());
            }
            _ => {
                let start = i;
                let mut in_br = false;
                while i < b.len() && (in_br || b[i] != b' ') {
                    if b[i] == b'[' {
                        in_br = true;
                    } else if b[i] == b']' {
                        in_br = false;
                    }
                    i += 1;
                }
                out.push(s[start..i].to_owned());
            }
        }
    }
    out
}
