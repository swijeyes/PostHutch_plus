//! In-process POP3 servers for tests (synthetic data only): runtime TLS
//! material from `rcgen` (nothing on disk), a stateful [`FakePop3`] with
//! knobs (capabilities, dropped connections, failing `QUIT`), and raw
//! scripted servers for hostile behaviour.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    dead_code,
    unreachable_pub
)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use posthutch_auth::tls::CertFingerprint;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

/// A server certificate + key.
pub(crate) struct TestCert {
    pub cert: CertificateDer<'static>,
    pub key: PrivatePkcs8KeyDer<'static>,
    pub fingerprint: CertFingerprint,
}

impl TestCert {
    pub fn acceptor(&self) -> TlsAcceptor {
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
        TlsAcceptor::from(Arc::new(cfg))
    }
}

/// Self-signed leaf for `hosts`.
pub(crate) fn self_signed(hosts: &[&str]) -> TestCert {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut p =
        rcgen::CertificateParams::new(hosts.iter().map(|h| (*h).to_owned()).collect::<Vec<_>>())
            .unwrap();
    p.distinguished_name
        .push(rcgen::DnType::CommonName, "posthutch pop3 test server");
    let now = time::OffsetDateTime::now_utc();
    p.not_before = now - time::Duration::days(1);
    p.not_after = now + time::Duration::days(30);
    let cert = p.self_signed(&key).unwrap();
    let der = cert.der().clone();
    TestCert {
        fingerprint: CertFingerprint::of_der(&der),
        cert: der,
        key: PrivatePkcs8KeyDer::from(key.serialize_der()),
    }
}

/// Accepts connections forever, handing each to `handler` with its index.
pub(crate) async fn listen<F, Fut>(handler: F) -> SocketAddr
where
    F: Fn(usize, TcpStream) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    tokio::spawn(async move {
        let mut idx = 0;
        while let Ok((tcp, _)) = listener.accept().await {
            let h = Arc::clone(&handler);
            tokio::spawn(async move { h(idx, tcp).await });
            idx += 1;
        }
    });
    addr
}

/// Line helpers over any stream.
pub(crate) struct ServerIo<S> {
    pub r: BufReader<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> ServerIo<S> {
    pub fn new(s: S) -> Self {
        Self {
            r: BufReader::new(s),
        }
    }

    pub async fn send(&mut self, b: &[u8]) {
        let _ = self.r.get_mut().write_all(b).await;
        let _ = self.r.get_mut().flush().await;
    }

    /// Next line without CRLF; `None` on EOF.
    pub async fn line(&mut self) -> Option<String> {
        let mut s = String::new();
        match self.r.read_line(&mut s).await {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(s.trim_end_matches(['\r', '\n']).to_owned()),
        }
    }
}

pub(crate) fn b64(s: &[u8]) -> String {
    use std::fmt::Write;
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in s.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    let _ = write!(out, "");
    out
}

/// One message in the fake maildrop.
#[derive(Clone)]
pub(crate) struct Msg {
    pub uidl: String,
    pub data: Vec<u8>,
}

pub(crate) struct State {
    /// `CAPA` lines; `None` means `CAPA` is answered with `-ERR`.
    pub capa: Option<Vec<String>>,
    pub user: String,
    pub pass: String,
    pub msgs: Vec<Msg>,
    /// Every command line received (passwords included: tests assert on
    /// where credentials were *not* sent).
    pub log: Vec<String>,
    /// Drop connection `idx` when a command containing the string arrives.
    pub drop_when: Option<(usize, &'static str)>,
    /// Answer `QUIT` with `-ERR` and commit nothing.
    pub quit_fails: bool,
    /// Bytes actually delivered by `RETR`/`TOP`, per command (for
    /// re-download assertions).
    pub retr_count: usize,
    pub connections: usize,
}

#[derive(Clone)]
pub(crate) struct FakePop3 {
    pub state: Arc<Mutex<State>>,
    pub cert: Arc<TestCert>,
}

pub(crate) fn sample(n: u32) -> Vec<u8> {
    format!(
        "From: Alice <alice@example.com>\r\nTo: bob@example.com\r\nSubject: Hello {n}\r\n\
Message-ID: <pop{n}@example.com>\r\nDate: Mon, 1 Jan 2024 10:00:00 +0000\r\n\r\n\
Body {n}\r\n.leading dot line\r\n.\r\nafter lone dot zebra{n}\r\n"
    )
    .into_bytes()
}

pub(crate) const DEFAULT_CAPA: &[&str] = &["USER", "UIDL", "TOP", "SASL PLAIN", "PIPELINING"];

impl FakePop3 {
    /// A maildrop with three messages.
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                capa: Some(DEFAULT_CAPA.iter().map(|s| (*s).to_owned()).collect()),
                user: "alice@example.com".into(),
                pass: "correct horse".into(),
                msgs: (1..=3)
                    .map(|n| Msg {
                        uidl: format!("UID{n}-abc"),
                        data: sample(n),
                    })
                    .collect(),
                log: Vec::new(),
                drop_when: None,
                quit_fails: false,
                retr_count: 0,
                connections: 0,
            })),
            cert: Arc::new(self_signed(&["localhost"])),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.state.lock().unwrap())
    }

    pub fn add(&self, uidl: &str, data: Vec<u8>) {
        self.with(|s| {
            s.msgs.push(Msg {
                uidl: uidl.into(),
                data,
            });
        });
    }

    /// Implicit-TLS listener.
    pub async fn start(&self) -> SocketAddr {
        let me = self.clone();
        listen(move |idx, tcp| {
            let me = me.clone();
            async move {
                me.with(|s| s.connections += 1);
                if let Ok(tls) = me.cert.acceptor().accept(tcp).await {
                    me.serve(idx, ServerIo::new(tls)).await;
                }
            }
        })
        .await
    }

    /// Plaintext listener offering `STLS`.
    pub async fn start_stls(&self) -> SocketAddr {
        let me = self.clone();
        listen(move |idx, tcp| {
            let me = me.clone();
            async move {
                me.with(|s| s.connections += 1);
                let mut io = ServerIo::new(tcp);
                io.send(b"+OK fake POP3 (plaintext)\r\n").await;
                loop {
                    let Some(line) = io.line().await else { return };
                    me.with(|s| s.log.push(line.clone()));
                    match line.to_ascii_uppercase().as_str() {
                        "CAPA" => io.send(b"+OK\r\nSTLS\r\nUSER\r\n.\r\n").await,
                        "STLS" => {
                            io.send(b"+OK begin TLS\r\n").await;
                            let tcp = io.r.into_inner();
                            if let Ok(tls) = me.cert.acceptor().accept(tcp).await {
                                // Fresh session over TLS, no new greeting.
                                me.serve_after_greeting(idx, ServerIo::new(tls)).await;
                            }
                            return;
                        }
                        _ => io.send(b"-ERR say STLS first\r\n").await,
                    }
                }
            }
        })
        .await
    }

    async fn serve<S: AsyncRead + AsyncWrite + Unpin>(&self, idx: usize, mut io: ServerIo<S>) {
        io.send(b"+OK fake POP3 ready\r\n").await;
        self.serve_after_greeting(idx, io).await;
    }

    async fn serve_after_greeting<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        idx: usize,
        mut io: ServerIo<S>,
    ) {
        let mut user_ok: Option<String> = None;
        let mut authed = false;
        // Maildrop snapshot for this session (msgno = index + 1).
        let mut drop: Vec<Msg> = Vec::new();
        let mut deleted: Vec<bool> = Vec::new();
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
            let mut parts = line.splitn(3, ' ');
            let verb = parts.next().unwrap_or("").to_ascii_uppercase();
            let a1 = parts.next().map(str::to_owned);
            let a2 = parts.next().map(str::to_owned);
            let mut out: Vec<u8> = Vec::new();
            match verb.as_str() {
                "CAPA" => match self.with(|s| s.capa.clone()) {
                    Some(lines) => {
                        out.extend(b"+OK caps\r\n");
                        for l in lines {
                            out.extend(format!("{l}\r\n").bytes());
                        }
                        out.extend(b".\r\n");
                    }
                    None => out.extend(b"-ERR no CAPA\r\n"),
                },
                "USER" => {
                    user_ok = a1;
                    out.extend(b"+OK send PASS\r\n");
                }
                "PASS" => {
                    let rest = line.get(5..).unwrap_or("");
                    let ok = self
                        .with(|s| user_ok.as_deref() == Some(s.user.as_str()) && rest == s.pass);
                    if ok {
                        authed = true;
                    }
                    out.extend(if ok {
                        &b"+OK logged in\r\n"[..]
                    } else {
                        &b"-ERR [AUTH] invalid credentials\r\n"[..]
                    });
                }
                "AUTH" => {
                    let mech = a1.unwrap_or_default().to_ascii_uppercase();
                    let ir = if let Some(ir) = a2 {
                        ir
                    } else {
                        io.send(b"+ \r\n").await;
                        io.line().await.unwrap_or_default()
                    };
                    let ok = mech == "PLAIN"
                        && self.with(|s| ir == b64(format!("\0{}\0{}", s.user, s.pass).as_bytes()));
                    if ok {
                        authed = true;
                        out.extend(b"+OK authenticated\r\n");
                    } else {
                        out.extend(b"-ERR [AUTH] authentication failed\r\n");
                    }
                }
                "QUIT" => {
                    if !authed {
                        io.send(b"+OK bye\r\n").await;
                        return;
                    }
                    if self.with(|s| s.quit_fails) {
                        io.send(b"-ERR could not commit\r\n").await;
                        return;
                    }
                    let gone: Vec<String> = drop
                        .iter()
                        .zip(&deleted)
                        .filter(|(_, d)| **d)
                        .map(|(m, _)| m.uidl.clone())
                        .collect();
                    self.with(|s| s.msgs.retain(|m| !gone.contains(&m.uidl)));
                    io.send(b"+OK bye\r\n").await;
                    return;
                }
                _ if !authed => out.extend(b"-ERR authenticate first\r\n"),
                _ => {
                    if drop.is_empty() && deleted.is_empty() {
                        drop = self.with(|s| s.msgs.clone());
                        deleted = vec![false; drop.len()];
                    }
                    let idx_of = |a: &Option<String>| -> Option<usize> {
                        a.as_deref()
                            .and_then(|n| n.parse::<usize>().ok())
                            .filter(|&n| n >= 1 && n <= drop.len() && !deleted[n - 1])
                            .map(|n| n - 1)
                    };
                    match verb.as_str() {
                        "STAT" => {
                            let alive_msgs: Vec<&Msg> = drop
                                .iter()
                                .zip(&deleted)
                                .filter(|(_, d)| !**d)
                                .map(|(m, _)| m)
                                .collect();
                            let size: usize = alive_msgs.iter().map(|m| m.data.len()).sum();
                            out.extend(format!("+OK {} {size}\r\n", alive_msgs.len()).bytes());
                        }
                        "LIST" | "UIDL" => {
                            out.extend(b"+OK listing\r\n");
                            for (i, m) in drop.iter().enumerate() {
                                if deleted[i] {
                                    continue;
                                }
                                if verb == "LIST" {
                                    out.extend(format!("{} {}\r\n", i + 1, m.data.len()).bytes());
                                } else {
                                    out.extend(format!("{} {}\r\n", i + 1, m.uidl).bytes());
                                }
                            }
                            out.extend(b".\r\n");
                        }
                        "RETR" | "TOP" => match idx_of(&a1) {
                            Some(i) => {
                                self.with(|s| s.retr_count += 1);
                                let data = &drop[i].data;
                                let data = if verb == "TOP" {
                                    let end = data
                                        .windows(4)
                                        .position(|w| w == b"\r\n\r\n")
                                        .map_or(data.len(), |p| p + 4);
                                    &data[..end]
                                } else {
                                    &data[..]
                                };
                                out.extend(b"+OK message follows\r\n");
                                for l in data.split_inclusive(|&b| b == b'\n') {
                                    if l.starts_with(b".") {
                                        out.push(b'.');
                                    }
                                    out.extend(l);
                                }
                                if !out.ends_with(b"\r\n") {
                                    out.extend(b"\r\n");
                                }
                                out.extend(b".\r\n");
                            }
                            None => out.extend(b"-ERR no such message\r\n"),
                        },
                        "DELE" => match idx_of(&a1) {
                            Some(i) => {
                                deleted[i] = true;
                                out.extend(b"+OK marked\r\n");
                            }
                            None => out.extend(b"-ERR no such message\r\n"),
                        },
                        "RSET" => {
                            deleted.fill(false);
                            out.extend(b"+OK reset\r\n");
                        }
                        "NOOP" => out.extend(b"+OK\r\n"),
                        _ => out.extend(b"-ERR unknown command\r\n"),
                    }
                }
            }
            io.send(&out).await;
        }
    }
}

/// A scripted implicit-TLS server: `handler` gets the raw TLS stream after
/// the handshake (it sends its own greeting).
pub(crate) async fn tls_script<F, Fut>(handler: F) -> (SocketAddr, CertFingerprint)
where
    F: Fn(ServerIo<tokio_rustls::server::TlsStream<TcpStream>>) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let cert = Arc::new(self_signed(&["localhost"]));
    let fp = cert.fingerprint;
    let handler = Arc::new(handler);
    let addr = listen(move |_, tcp| {
        let cert = Arc::clone(&cert);
        let handler = Arc::clone(&handler);
        async move {
            if let Ok(tls) = cert.acceptor().accept(tcp).await {
                handler(ServerIo::new(tls)).await;
            }
        }
    })
    .await;
    (addr, fp)
}
