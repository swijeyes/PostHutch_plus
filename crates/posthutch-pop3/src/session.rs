//! POP3 connection state machine: connect (implicit TLS or mandatory STLS
//! with no downgrade), authenticate, and the transaction-state commands.
//!
//! Invariants enforced here:
//! - Credentials are only ever sent over TLS ([`Client::authenticate`]
//!   refuses a plaintext stream even if called by mistake).
//! - Pre-TLS `CAPA` is discarded after `STLS`; any byte buffered between the
//!   `STLS` `+OK` and the handshake aborts the connection.
//! - Every read is bounded by [`Limits`] and two timeouts (per read and per
//!   command); after any framing/protocol error the connection is marked
//!   broken and never reused.
//! - Every argument placed in a command is validated (no CR/LF/NUL, no
//!   spaces in user names for `USER`); nothing is stripped or truncated.

use std::collections::HashSet;
use std::pin::Pin;
use std::task::{Context, Poll};

use posthutch_auth::tls::{self, TrustPolicy};
use posthutch_auth::{sasl, Credential, ExposeSecret, OAuth2Mechanism};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;
use zeroize::Zeroizing;

use crate::codec::{self, Status};
use crate::error::{sanitize_server_text, Pop3Error, Result};
use crate::limits::{Limits, Timeouts};

/// How the connection is secured. There is no plaintext option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// TLS from the first byte (port 995).
    ImplicitTls,
    /// Plain connect, then mandatory `STLS` (port 110). Aborts if `STLS` is
    /// not advertised or fails; never continues in plaintext.
    StartTls,
}

/// Where and how to connect.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub trust: TrustPolicy,
    pub limits: Limits,
    pub timeouts: Timeouts,
}

impl ServerConfig {
    /// System trust, default limits and timeouts.
    pub fn new(host: impl Into<String>, port: u16, security: Security) -> Self {
        Self {
            host: host.into(),
            port,
            security,
            trust: TrustPolicy::System,
            limits: Limits::default(),
            timeouts: Timeouts::default(),
        }
    }
}

/// Plain TCP (only before STLS) or TLS.
#[derive(Debug)]
enum Stream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_flush(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

/// Bytes read per socket read.
const READ_CHUNK: usize = 16 * 1024;

/// A bounded line-oriented connection.
#[derive(Debug)]
struct Conn {
    stream: Stream,
    /// Bytes received but not yet consumed. Never holds more than one read
    /// chunk plus one partial line (itself bounded by the line limit).
    buf: Vec<u8>,
    limits: Limits,
    timeouts: Timeouts,
    broken: bool,
}

impl Conn {
    fn new(stream: Stream, limits: Limits, timeouts: Timeouts) -> Self {
        Self {
            stream,
            buf: Vec::new(),
            limits,
            timeouts,
            broken: false,
        }
    }

    fn is_tls(&self) -> bool {
        matches!(self.stream, Stream::Tls(_))
    }

    fn deadline(&self) -> Instant {
        Instant::now() + self.timeouts.command
    }

    fn check_usable(&self) -> Result<()> {
        if self.broken {
            Err(Pop3Error::Protocol("connection is no longer usable"))
        } else {
            Ok(())
        }
    }

    /// Marks the connection broken on any error, so it is never reused after
    /// a framing problem or timeout.
    fn guard<T>(&mut self, r: Result<T>) -> Result<T> {
        if r.is_err() {
            self.broken = true;
        }
        r
    }

    fn io_budget(&self, deadline: Instant) -> Result<std::time::Duration> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Pop3Error::Timeout("command"));
        }
        Ok(left.min(self.timeouts.io))
    }

    async fn write(&mut self, bytes: &[u8], deadline: Instant) -> Result<()> {
        let r = async {
            let budget = self.io_budget(deadline)?;
            tokio::time::timeout(budget, async {
                self.stream.write_all(bytes).await?;
                self.stream.flush().await
            })
            .await
            .map_err(|_| Pop3Error::Timeout("write"))??;
            Ok(())
        }
        .await;
        self.guard(r)
    }

    async fn fill(&mut self, deadline: Instant) -> Result<()> {
        let budget = self.io_budget(deadline)?;
        // Reads into spare capacity; `buf` itself is bounded by the line
        // limit plus one chunk, so this cannot grow without bound.
        self.buf.reserve(READ_CHUNK);
        let n = tokio::time::timeout(budget, self.stream.read_buf(&mut self.buf))
            .await
            .map_err(|_| Pop3Error::Timeout("read"))??;
        if n == 0 {
            return Err(Pop3Error::ConnectionClosed);
        }
        Ok(())
    }

    /// Reads one line of at most `max` bytes (terminator included) and
    /// returns it without the terminator. Accepts CRLF or a bare LF. A line
    /// that grows past `max` without a terminator is rejected as soon as
    /// that is known, so memory stays bounded.
    async fn read_line(&mut self, max: usize, deadline: Instant) -> Result<Vec<u8>> {
        let r = async {
            loop {
                let window = self.buf.get(..self.buf.len().min(max)).unwrap_or_default();
                if let Some(pos) = window.iter().position(|&b| b == b'\n') {
                    let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
                    line.pop(); // '\n'
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    return Ok(line);
                }
                if self.buf.len() >= max {
                    return Err(Pop3Error::LineTooLong { limit: max });
                }
                self.fill(deadline).await?;
            }
        }
        .await;
        self.guard(r)
    }

    async fn read_status_line(&mut self, deadline: Instant) -> Result<Vec<u8>> {
        let max = self.limits.max_status_line_bytes;
        self.read_line(max, deadline).await
    }

    /// Reads a status line and requires `+OK`; returns the `+OK` text.
    async fn expect_ok(&mut self, deadline: Instant) -> Result<Vec<u8>> {
        let line = self.read_status_line(deadline).await?;
        let status = codec::parse_status(&line);
        match self.guard(status)? {
            Status::Ok(text) => Ok(text.to_vec()),
            Status::Err(text) => Err(Pop3Error::CommandFailed(sanitize_server_text(text))),
        }
    }

    /// Reads the body of a multi-line response (after its `+OK` line) up to
    /// the terminating `.` line, un-stuffing dots. Lines are re-joined with
    /// CRLF. The total is bounded by `max_total`.
    async fn read_multiline(
        &mut self,
        max_line: usize,
        max_total: usize,
        deadline: Instant,
    ) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let line = self.read_line(max_line, deadline).await?;
            if line == b"." {
                return Ok(out);
            }
            let data = codec::unstuff(&line);
            if out.len().saturating_add(data.len()).saturating_add(2) > max_total {
                self.broken = true;
                return Err(Pop3Error::MessageTooLarge {
                    size: u64::try_from(out.len().saturating_add(data.len())).unwrap_or(u64::MAX),
                    limit: max_total,
                });
            }
            out.extend_from_slice(data);
            out.extend_from_slice(b"\r\n");
        }
    }

    /// Reads a multi-line listing: each line handed to `parse`, at most
    /// `max_listing_entries` entries.
    async fn read_listing<T>(
        &mut self,
        deadline: Instant,
        mut parse: impl FnMut(&[u8]) -> Result<T>,
    ) -> Result<Vec<T>> {
        let max_line = self.limits.max_status_line_bytes;
        let max_entries = self.limits.max_listing_entries;
        let mut out = Vec::new();
        loop {
            let line = self.read_line(max_line, deadline).await?;
            if line == b"." {
                return Ok(out);
            }
            if out.len() >= max_entries {
                self.broken = true;
                return Err(Pop3Error::TooManyEntries { limit: max_entries });
            }
            let item = parse(codec::unstuff(&line));
            out.push(self.guard(item)?);
        }
    }

    /// Sends one command line built from validated parts.
    async fn send(&mut self, line: &[u8], deadline: Instant) -> Result<()> {
        self.check_usable()?;
        if line.len() + 2 > self.limits.max_command_bytes {
            return Err(Pop3Error::InvalidArgument("command too long"));
        }
        if line.iter().any(|&b| matches!(b, b'\r' | b'\n' | 0)) {
            return Err(Pop3Error::InvalidArgument("command contains CR/LF/NUL"));
        }
        let mut buf = Zeroizing::new(Vec::with_capacity(line.len() + 2));
        buf.extend_from_slice(line);
        buf.extend_from_slice(b"\r\n");
        self.write(&buf, deadline).await
    }

    /// Sends a command and requires `+OK`.
    async fn simple(&mut self, line: &[u8]) -> Result<Vec<u8>> {
        let deadline = self.deadline();
        self.send(line, deadline).await?;
        self.expect_ok(deadline).await
    }
}

/// Capabilities from `CAPA` (upper-cased names, with arguments).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    names: HashSet<String>,
    sasl: HashSet<String>,
}

impl Capabilities {
    /// Whether a capability (e.g. `UIDL`, `TOP`, `STLS`) is listed.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.names.contains(&name.to_ascii_uppercase())
    }

    /// Whether `SASL <mech>` is listed.
    #[must_use]
    pub fn has_sasl(&self, mech: &str) -> bool {
        self.sasl.contains(&mech.to_ascii_uppercase())
    }
}

/// Reads the greeting; anything but `+OK` aborts.
async fn read_greeting(conn: &mut Conn) -> Result<()> {
    let deadline = Instant::now() + conn.timeouts.io;
    let line = conn.read_status_line(deadline).await?;
    match conn.guard(codec::parse_status(&line))? {
        Status::Ok(_) => Ok(()),
        Status::Err(text) => Err(Pop3Error::CommandFailed(sanitize_server_text(text))),
    }
}

/// `CAPA`; a server without `CAPA` (`-ERR`) yields empty capabilities.
async fn fetch_capabilities(conn: &mut Conn) -> Result<Capabilities> {
    let deadline = conn.deadline();
    conn.send(b"CAPA", deadline).await?;
    match conn.expect_ok(deadline).await {
        Ok(_) => {}
        Err(Pop3Error::CommandFailed(_)) => return Ok(Capabilities::default()),
        Err(e) => return Err(e),
    }
    let lines = conn.read_listing(deadline, codec::parse_capa_line).await?;
    let mut caps = Capabilities::default();
    for (name, args) in lines {
        if name == "SASL" {
            caps.sasl.extend(args);
        }
        caps.names.insert(name);
    }
    Ok(caps)
}

/// A connected, TLS-protected, not yet authenticated client.
#[derive(Debug)]
pub struct Client {
    conn: Conn,
    caps: Capabilities,
    host: String,
    port: u16,
}

impl Client {
    /// Connects and secures the connection. With [`Security::StartTls`], the
    /// upgrade is mandatory and any anomaly aborts.
    pub async fn connect(cfg: &ServerConfig) -> Result<Client> {
        tls::server_name(&cfg.host)?;
        let tcp = tokio::time::timeout(
            cfg.timeouts.connect,
            TcpStream::connect((cfg.host.as_str(), cfg.port)),
        )
        .await
        .map_err(|_| Pop3Error::Timeout("connect"))??;
        let _ = tcp.set_nodelay(true);

        let mut conn = match cfg.security {
            Security::ImplicitTls => {
                let tls =
                    tls::handshake(tcp, &cfg.host, &cfg.trust, cfg.timeouts.tls_handshake).await?;
                let mut conn = Conn::new(Stream::Tls(Box::new(tls)), cfg.limits, cfg.timeouts);
                read_greeting(&mut conn).await?;
                conn
            }
            Security::StartTls => {
                let mut plain = Conn::new(Stream::Plain(tcp), cfg.limits, cfg.timeouts);
                read_greeting(&mut plain).await?;
                let pre = fetch_capabilities(&mut plain).await?;
                if !pre.has("STLS") {
                    return Err(Pop3Error::StlsUnavailable);
                }
                let deadline = plain.deadline();
                plain.send(b"STLS", deadline).await?;
                match plain.expect_ok(deadline).await {
                    Ok(_) => {}
                    Err(Pop3Error::CommandFailed(text)) => {
                        return Err(Pop3Error::StlsRefused(text))
                    }
                    Err(e) => return Err(e),
                }
                if !plain.buf.is_empty() {
                    return Err(Pop3Error::StlsInjection);
                }
                let Stream::Plain(tcp) = plain.stream else {
                    return Err(Pop3Error::Protocol("STLS on a TLS stream"));
                };
                let tls =
                    tls::handshake(tcp, &cfg.host, &cfg.trust, cfg.timeouts.tls_handshake).await?;
                // Fresh buffer; pre-TLS capabilities discarded.
                Conn::new(Stream::Tls(Box::new(tls)), cfg.limits, cfg.timeouts)
            }
        };
        let caps = fetch_capabilities(&mut conn).await?;
        Ok(Client {
            conn,
            caps,
            host: cfg.host.clone(),
            port: cfg.port,
        })
    }

    /// Capabilities advertised over TLS before authentication.
    pub fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    /// Authenticates. Passwords use SASL `PLAIN` when advertised, otherwise
    /// `USER`/`PASS`; OAuth2 tokens use `XOAUTH2`/`OAUTHBEARER` and require
    /// the mechanism to be advertised. `APOP` is never used. Nothing is sent
    /// unless the stream is TLS.
    pub async fn authenticate(mut self, cred: &Credential) -> Result<Session> {
        if !self.conn.is_tls() {
            return Err(Pop3Error::Protocol("refusing to authenticate without TLS"));
        }
        match cred {
            Credential::Password { username, password } => {
                if self.caps.has_sasl("PLAIN") {
                    let raw = sasl::plain(None, username, password)?;
                    self.sasl("PLAIN", &raw, false).await?;
                } else {
                    self.user_pass(username, password.expose_secret()).await?;
                }
            }
            Credential::OAuth2 {
                username,
                access_token,
                mechanism,
            } => {
                let name = mechanism.sasl_name();
                if !self.caps.has_sasl(name) {
                    return Err(Pop3Error::NoAuthMechanism);
                }
                let raw = match mechanism {
                    OAuth2Mechanism::XOAuth2 => sasl::xoauth2(username, access_token)?,
                    OAuth2Mechanism::OAuthBearer => {
                        sasl::oauthbearer(username, &self.host, self.port, access_token)?
                    }
                };
                self.sasl(name, &raw, *mechanism == OAuth2Mechanism::XOAuth2)
                    .await?;
            }
        }
        // Capabilities may change after login (RFC 2449); refresh them.
        let caps = fetch_capabilities(&mut self.conn).await?;
        let caps = if caps == Capabilities::default() {
            self.caps
        } else {
            caps
        };
        Ok(Session {
            conn: self.conn,
            caps,
        })
    }

    async fn user_pass(&mut self, username: &str, password: &str) -> Result<()> {
        if username.is_empty()
            || username
                .bytes()
                .any(|b| b.is_ascii_control() || b == b' ' || b == 0x7f)
        {
            return Err(Pop3Error::InvalidArgument("username"));
        }
        if password.is_empty() || password.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0)) {
            return Err(Pop3Error::InvalidArgument("password"));
        }
        let deadline = self.conn.deadline();
        let mut line = Zeroizing::new(Vec::with_capacity(username.len() + 5));
        line.extend_from_slice(b"USER ");
        line.extend_from_slice(username.as_bytes());
        self.conn.send(&line, deadline).await?;
        match self.conn.expect_ok(deadline).await {
            Ok(_) => {}
            Err(Pop3Error::CommandFailed(t)) => return Err(Pop3Error::AuthFailed(t)),
            Err(e) => return Err(e),
        }
        let mut line = Zeroizing::new(Vec::with_capacity(password.len() + 5));
        line.extend_from_slice(b"PASS ");
        line.extend_from_slice(password.as_bytes());
        self.conn.send(&line, deadline).await?;
        drop(line);
        match self.conn.expect_ok(deadline).await {
            Ok(_) => Ok(()),
            Err(Pop3Error::CommandFailed(t)) => Err(Pop3Error::AuthFailed(t)),
            Err(e) => Err(e),
        }
    }

    /// `AUTH <mech> <initial-response>` (RFC 5034). A challenge after our
    /// response is an error report: answered with `*` (cancel), or an empty
    /// line for XOAUTH2, then the failure is reported.
    async fn sasl(
        &mut self,
        mech: &'static str,
        raw: &[u8],
        empty_reply_on_error: bool,
    ) -> Result<()> {
        let conn = &mut self.conn;
        let deadline = conn.deadline();
        let b64 = sasl::base64_encode(raw);
        let mut line: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(b64.len() + 16));
        line.extend_from_slice(b"AUTH ");
        line.extend_from_slice(mech.as_bytes());
        line.push(b' ');
        line.extend_from_slice(if b64.is_empty() { b"=" } else { &b64 });
        conn.send(&line, deadline).await?;
        drop(line);
        let mut answered_error = false;
        loop {
            let reply = conn.read_status_line(deadline).await?;
            if codec::is_continuation(&reply) {
                if answered_error {
                    conn.broken = true;
                    return Err(Pop3Error::Protocol("unexpected SASL challenge"));
                }
                let cancel: &[u8] = if empty_reply_on_error { b"" } else { b"*" };
                conn.send(cancel, deadline).await?;
                answered_error = true;
                continue;
            }
            return match conn.guard(codec::parse_status(&reply))? {
                Status::Ok(_) if !answered_error => Ok(()),
                Status::Ok(_) => Err(Pop3Error::Protocol("SASL success after an error")),
                Status::Err(text) => Err(Pop3Error::AuthFailed(sanitize_server_text(text))),
            };
        }
    }
}

/// An authenticated POP3 session (TRANSACTION state).
#[derive(Debug)]
pub struct Session {
    conn: Conn,
    caps: Capabilities,
}

/// One `LIST`/`UIDL` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub msgno: u32,
    pub size: u64,
    pub uidl: String,
}

impl Session {
    /// Capabilities after authentication.
    pub fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    /// The configured limits.
    pub fn limits(&self) -> &Limits {
        &self.conn.limits
    }

    /// `STAT`: message count and total size.
    pub async fn stat(&mut self) -> Result<(u32, u64)> {
        let text = self.conn.simple(b"STAT").await?;
        let parsed = codec::parse_stat(&text);
        self.conn.guard(parsed)
    }

    /// `LIST`: message numbers and sizes. Duplicate numbers are a protocol
    /// violation.
    pub async fn list(&mut self) -> Result<Vec<(u32, u64)>> {
        let deadline = self.conn.deadline();
        self.conn.send(b"LIST", deadline).await?;
        self.conn.expect_ok(deadline).await?;
        let items = self
            .conn
            .read_listing(deadline, codec::parse_list_line)
            .await?;
        let mut seen = HashSet::with_capacity(items.len());
        if !items.iter().all(|(n, _)| seen.insert(*n)) {
            self.conn.broken = true;
            return Err(Pop3Error::Protocol("duplicate message number in LIST"));
        }
        Ok(items)
    }

    /// `UIDL`: message numbers and unique ids. Requires `UIDL` support
    /// (without it, downloads cannot be de-duplicated, so we refuse rather
    /// than risk duplicates or skipped mail). Duplicate numbers or ids are a
    /// protocol violation (a hostile server could otherwise hide messages).
    pub async fn uidl(&mut self) -> Result<Vec<(u32, String)>> {
        let deadline = self.conn.deadline();
        self.conn.send(b"UIDL", deadline).await?;
        match self.conn.expect_ok(deadline).await {
            Ok(_) => {}
            Err(Pop3Error::CommandFailed(_)) => return Err(Pop3Error::MissingCapability("UIDL")),
            Err(e) => return Err(e),
        }
        let items = self
            .conn
            .read_listing(deadline, codec::parse_uidl_line)
            .await?;
        let mut nums = HashSet::with_capacity(items.len());
        let mut ids = HashSet::with_capacity(items.len());
        if !items
            .iter()
            .all(|(n, id)| nums.insert(*n) && ids.insert(id.as_str()))
        {
            self.conn.broken = true;
            return Err(Pop3Error::Protocol("duplicate entry in UIDL"));
        }
        Ok(items)
    }

    /// `LIST` + `UIDL` joined by message number, ascending.
    pub async fn entries(&mut self) -> Result<Vec<Entry>> {
        let ids = self.uidl().await?;
        let sizes: std::collections::HashMap<u32, u64> = self.list().await?.into_iter().collect();
        let mut out: Vec<Entry> = ids
            .into_iter()
            .map(|(msgno, uidl)| Entry {
                msgno,
                size: sizes.get(&msgno).copied().unwrap_or(0),
                uidl,
            })
            .collect();
        out.sort_by_key(|e| e.msgno);
        Ok(out)
    }

    /// `RETR n`: the full message, at most `max_bytes` (and never more than
    /// the configured `max_message_bytes`).
    pub async fn retr(&mut self, msgno: u32, max_bytes: usize) -> Result<Vec<u8>> {
        if msgno == 0 {
            return Err(Pop3Error::InvalidArgument("message number"));
        }
        let max = max_bytes.min(self.conn.limits.max_message_bytes);
        let deadline = self.conn.deadline();
        self.conn
            .send(format!("RETR {msgno}").as_bytes(), deadline)
            .await?;
        self.conn.expect_ok(deadline).await?;
        let max_line = self.conn.limits.max_data_line_bytes;
        self.conn.read_multiline(max_line, max, deadline).await
    }

    /// `TOP n lines`: the header plus the first `lines` body lines. Requires
    /// the `TOP` capability when `CAPA` was available.
    pub async fn top(&mut self, msgno: u32, lines: u32) -> Result<Vec<u8>> {
        if msgno == 0 {
            return Err(Pop3Error::InvalidArgument("message number"));
        }
        if self.caps != Capabilities::default() && !self.caps.has("TOP") {
            return Err(Pop3Error::MissingCapability("TOP"));
        }
        let deadline = self.conn.deadline();
        self.conn
            .send(format!("TOP {msgno} {lines}").as_bytes(), deadline)
            .await?;
        self.conn.expect_ok(deadline).await?;
        let max_line = self.conn.limits.max_data_line_bytes;
        let max = self.conn.limits.max_message_bytes;
        self.conn.read_multiline(max_line, max, deadline).await
    }

    /// `DELE n` (takes effect only at a successful [`Session::quit`]).
    pub async fn dele(&mut self, msgno: u32) -> Result<()> {
        if msgno == 0 {
            return Err(Pop3Error::InvalidArgument("message number"));
        }
        self.conn
            .simple(format!("DELE {msgno}").as_bytes())
            .await
            .map(|_| ())
    }

    /// `RSET`: un-marks every deletion of this session.
    pub async fn rset(&mut self) -> Result<()> {
        self.conn.simple(b"RSET").await.map(|_| ())
    }

    /// `NOOP`.
    pub async fn noop(&mut self) -> Result<()> {
        self.conn.simple(b"NOOP").await.map(|_| ())
    }

    /// `QUIT`: enters the UPDATE state, in which the server commits the
    /// deletions. Returns an error if the server did not confirm, in which
    /// case deletions must be assumed **not** to have happened.
    pub async fn quit(mut self) -> Result<()> {
        let r = self.conn.simple(b"QUIT").await.map(|_| ());
        let _ = self.conn.stream.shutdown().await;
        r
    }
}
