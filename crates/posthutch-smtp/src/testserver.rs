//! In-process SMTP submission servers for tests (synthetic data only):
//! runtime TLS material from `rcgen`, a stateful [`FakeSmtp`] sink with
//! knobs (extensions, refused recipients, final reply, dropped connections),
//! and raw scripted servers for hostile behaviour. Nothing is relayed.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    dead_code,
    unreachable_pub,
    missing_debug_implementations,
    clippy::new_without_default
)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use posthutch_auth::tls::CertFingerprint;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

pub struct TestCert {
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

pub fn self_signed(hosts: &[&str]) -> TestCert {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut p =
        rcgen::CertificateParams::new(hosts.iter().map(|h| (*h).to_owned()).collect::<Vec<_>>())
            .unwrap();
    p.distinguished_name
        .push(rcgen::DnType::CommonName, "posthutch smtp test server");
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

pub async fn listen<F, Fut>(handler: F) -> SocketAddr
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

pub struct ServerIo<S> {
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

    pub async fn line(&mut self) -> Option<String> {
        let mut s = String::new();
        match self.r.read_line(&mut s).await {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(s.trim_end_matches(['\r', '\n']).to_owned()),
        }
    }

    /// Raw line including CRLF (for DATA).
    pub async fn raw_line(&mut self) -> Option<Vec<u8>> {
        let mut v = Vec::new();
        match self.r.read_until(b'\n', &mut v).await {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(v),
        }
    }
}

pub fn b64(s: &[u8]) -> String {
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
    out
}

/// One accepted message.
#[derive(Clone, Debug)]
pub struct Delivered {
    pub from: String,
    pub rcpts: Vec<String>,
    /// Data after dot-unstuffing, CRLF line endings.
    pub data: Vec<u8>,
}

pub struct State {
    /// EHLO extension lines after TLS.
    pub ext: Vec<String>,
    pub user: String,
    pub pass: String,
    pub delivered: Vec<Delivered>,
    pub log: Vec<String>,
    /// Recipient → reply line for RCPT (default `250 ok`).
    pub rcpt_reply: HashMap<String, String>,
    /// Reply after the terminating dot (default `250 queued`).
    pub data_reply: String,
    /// Drop connection `idx` when a line containing the string arrives.
    pub drop_when: Option<(usize, &'static str)>,
    /// Drop the connection after receiving the full message data but
    /// before replying (the "unknown outcome" crash window); the message
    /// still counts as delivered.
    pub drop_after_data: bool,
    pub connections: usize,
}

#[derive(Clone)]
pub struct FakeSmtp {
    pub state: Arc<Mutex<State>>,
    pub cert: Arc<TestCert>,
}

pub const DEFAULT_EXT: &[&str] = &["AUTH PLAIN LOGIN", "SIZE 10485760", "8BITMIME"];

impl FakeSmtp {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                ext: DEFAULT_EXT.iter().map(|s| (*s).to_owned()).collect(),
                user: "alice@example.com".into(),
                pass: "correct horse".into(),
                delivered: Vec::new(),
                log: Vec::new(),
                rcpt_reply: HashMap::new(),
                data_reply: "250 2.0.0 queued as ABC123".into(),
                drop_when: None,
                drop_after_data: false,
                connections: 0,
            })),
            cert: Arc::new(self_signed(&["localhost"])),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.state.lock().unwrap())
    }

    /// Implicit-TLS listener (port 465 style).
    pub async fn start(&self) -> SocketAddr {
        let me = self.clone();
        listen(move |idx, tcp| {
            let me = me.clone();
            async move {
                me.with(|s| s.connections += 1);
                if let Ok(tls) = me.cert.acceptor().accept(tcp).await {
                    let mut io = ServerIo::new(tls);
                    io.send(b"220 fake.example ESMTP ready\r\n").await;
                    me.serve(idx, io).await;
                }
            }
        })
        .await
    }

    /// Plaintext listener requiring STARTTLS (port 587 style).
    pub async fn start_starttls(&self) -> SocketAddr {
        let me = self.clone();
        listen(move |idx, tcp| {
            let me = me.clone();
            async move {
                me.with(|s| s.connections += 1);
                let mut io = ServerIo::new(tcp);
                io.send(b"220 fake.example ESMTP (plaintext)\r\n").await;
                loop {
                    let Some(line) = io.line().await else { return };
                    me.with(|s| s.log.push(line.clone()));
                    let up = line.to_ascii_uppercase();
                    if up.starts_with("EHLO") {
                        io.send(b"250-fake.example\r\n250-STARTTLS\r\n250 8BITMIME\r\n")
                            .await;
                    } else if up == "STARTTLS" {
                        io.send(b"220 2.0.0 go ahead\r\n").await;
                        let tcp = io.r.into_inner();
                        if let Ok(tls) = me.cert.acceptor().accept(tcp).await {
                            me.serve(idx, ServerIo::new(tls)).await;
                        }
                        return;
                    } else if up == "QUIT" {
                        io.send(b"221 bye\r\n").await;
                        return;
                    } else {
                        io.send(b"530 5.7.0 must issue STARTTLS first\r\n").await;
                    }
                }
            }
        })
        .await
    }

    async fn serve<S: AsyncRead + AsyncWrite + Unpin>(&self, idx: usize, mut io: ServerIo<S>) {
        let mut authed = false;
        let mut from: Option<String> = None;
        let mut rcpts: Vec<String> = Vec::new();
        loop {
            let Some(line) = io.line().await else { return };
            self.with(|s| s.log.push(line.clone()));
            if self.with(|s| {
                s.drop_when
                    .is_some_and(|(i, pat)| i == idx && line.contains(pat))
            }) {
                return;
            }
            let up = line.to_ascii_uppercase();
            if up.starts_with("EHLO") {
                let ext = self.with(|s| s.ext.clone());
                let mut out = String::from("250-fake.example greets you\r\n");
                for (i, e) in ext.iter().enumerate() {
                    let sep = if i + 1 == ext.len() { ' ' } else { '-' };
                    out.push_str("250");
                    out.push(sep);
                    out.push_str(e);
                    out.push_str("\r\n");
                }
                if ext.is_empty() {
                    out = String::from("250 fake.example\r\n");
                }
                io.send(out.as_bytes()).await;
            } else if up.starts_with("AUTH PLAIN") {
                let ir = line.get(11..).unwrap_or("").to_owned();
                let ok = self.with(|s| ir == b64(format!("\0{}\0{}", s.user, s.pass).as_bytes()));
                authed = ok;
                io.send(if ok {
                    &b"235 2.7.0 ok\r\n"[..]
                } else {
                    &b"535 5.7.8 bad credentials\r\n"[..]
                })
                .await;
            } else if up == "AUTH LOGIN" {
                io.send(b"334 VXNlcm5hbWU6\r\n").await;
                let u = io.line().await.unwrap_or_default();
                io.send(b"334 UGFzc3dvcmQ6\r\n").await;
                let p = io.line().await.unwrap_or_default();
                let ok = self.with(|s| u == b64(s.user.as_bytes()) && p == b64(s.pass.as_bytes()));
                authed = ok;
                io.send(if ok {
                    &b"235 ok\r\n"[..]
                } else {
                    &b"535 bad\r\n"[..]
                })
                .await;
            } else if up.starts_with("MAIL FROM:") {
                if authed {
                    from = Some(line[10..].split(' ').next().unwrap().to_owned());
                    rcpts.clear();
                    io.send(b"250 2.1.0 ok\r\n").await;
                } else {
                    io.send(b"530 5.7.0 authentication required\r\n").await;
                }
            } else if up.starts_with("RCPT TO:") {
                let addr = line[8..].trim_matches(['<', '>']).to_owned();
                let reply = self.with(|s| s.rcpt_reply.get(&addr).cloned());
                if let Some(r) = reply {
                    io.send(format!("{r}\r\n").as_bytes()).await;
                } else {
                    rcpts.push(addr);
                    io.send(b"250 2.1.5 ok\r\n").await;
                }
            } else if up == "DATA" {
                if from.is_none() || rcpts.is_empty() {
                    io.send(b"503 5.5.1 bad sequence\r\n").await;
                    continue;
                }
                io.send(b"354 go ahead\r\n").await;
                let mut data = Vec::new();
                loop {
                    let Some(l) = io.raw_line().await else { return };
                    if l == b".\r\n" {
                        break;
                    }
                    let l = if l.starts_with(b".") { &l[1..] } else { &l[..] };
                    data.extend_from_slice(l);
                }
                let f = from.take().unwrap_or_default();
                let f = f.trim_matches(['<', '>']).to_owned();
                self.with(|s| {
                    s.delivered.push(Delivered {
                        from: f,
                        rcpts: std::mem::take(&mut rcpts),
                        data,
                    });
                });
                if self.with(|s| s.drop_after_data) {
                    return;
                }
                let reply = self.with(|s| s.data_reply.clone());
                io.send(format!("{reply}\r\n").as_bytes()).await;
            } else if up == "RSET" {
                from = None;
                rcpts.clear();
                io.send(b"250 ok\r\n").await;
            } else if up == "NOOP" {
                io.send(b"250 ok\r\n").await;
            } else if up == "QUIT" {
                io.send(b"221 2.0.0 bye\r\n").await;
                return;
            } else {
                io.send(b"502 5.5.2 unknown command\r\n").await;
            }
        }
    }
}

/// Scripted implicit-TLS server: `handler` gets the stream after the
/// handshake and sends its own greeting.
pub async fn tls_script<F, Fut>(handler: F) -> (SocketAddr, CertFingerprint)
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
