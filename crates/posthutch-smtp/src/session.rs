//! SMTP submission client (RFC 6409): connect (implicit TLS on 465 or
//! mandatory STARTTLS on 587, no downgrade), EHLO, AUTH over TLS only, and
//! one-message-at-a-time transactions (`MAIL`, `RCPT`, `DATA`).
//!
//! Invariants enforced here:
//! - Credentials are only ever sent over TLS.
//! - Pre-TLS EHLO extensions are discarded after STARTTLS; any byte buffered
//!   between the STARTTLS `220` and the handshake aborts the connection
//!   (the client-side STARTTLS response-injection class).
//! - Every reply is bounded by [`Limits`] and two timeouts; after any
//!   framing/protocol error or timeout the connection is marked broken.
//! - Every address placed in a command is validated (no CR/LF/NUL, strict
//!   ASCII `dot-atom@domain`); message data must be CRLF-only with lines of
//!   at most 998 octets, and is dot-stuffed on the wire.
//! - No PIPELINING: one command, one reply, so a hostile server cannot
//!   desynchronise reply attribution.

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use posthutch_auth::tls::{self, TrustPolicy};
use posthutch_auth::{sasl, Credential, ExposeSecret, OAuth2Mechanism};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;
use zeroize::Zeroizing;

use crate::address::validate_address;
use crate::codec::{Extensions, Reply, ReplyBuilder};
use crate::error::{RecipientError, Result, SmtpError};
use crate::limits::{Limits, Timeouts};

/// How the connection is secured. There is no plaintext option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// TLS from the first byte (submissions on port 465, RFC 8314).
    ImplicitTls,
    /// Plain connect, then mandatory STARTTLS (port 587). Aborts if
    /// STARTTLS is not offered or fails; never continues in plaintext.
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
    /// The EHLO name. Defaults to the address literal `[127.0.0.1]` so the
    /// machine's host name is never disclosed (ADR-0026).
    pub ehlo_name: String,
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
            ehlo_name: String::from("[127.0.0.1]"),
        }
    }
}

/// Plain TCP (only before STARTTLS) or TLS.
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

const READ_CHUNK: usize = 8 * 1024;
/// Longest text line in message data (RFC 5321 §4.5.3.1.6), CRLF excluded.
const MAX_DATA_LINE: usize = 998;

#[derive(Debug)]
struct Conn {
    stream: Stream,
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

    fn guard<T>(&mut self, r: Result<T>) -> Result<T> {
        if r.is_err() {
            self.broken = true;
        }
        r
    }

    fn check_usable(&self) -> Result<()> {
        if self.broken {
            Err(SmtpError::Protocol("connection is no longer usable"))
        } else {
            Ok(())
        }
    }

    fn budget(&self, deadline: Instant) -> Result<Duration> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(SmtpError::Timeout("command"));
        }
        Ok(left.min(self.timeouts.io))
    }

    async fn write(&mut self, bytes: &[u8], deadline: Instant) -> Result<()> {
        let r = async {
            let budget = self.budget(deadline)?;
            tokio::time::timeout(budget, async {
                self.stream.write_all(bytes).await?;
                self.stream.flush().await
            })
            .await
            .map_err(|_| SmtpError::Timeout("write"))??;
            Ok(())
        }
        .await;
        self.guard(r)
    }

    async fn fill(&mut self, deadline: Instant) -> Result<()> {
        let budget = self.budget(deadline)?;
        self.buf.reserve(READ_CHUNK);
        let n = tokio::time::timeout(budget, self.stream.read_buf(&mut self.buf))
            .await
            .map_err(|_| SmtpError::Timeout("read"))??;
        if n == 0 {
            return Err(SmtpError::ConnectionClosed);
        }
        Ok(())
    }

    async fn read_line(&mut self, deadline: Instant) -> Result<Vec<u8>> {
        let max = self.limits.max_reply_line_bytes;
        let r = async {
            loop {
                let window = self.buf.get(..self.buf.len().min(max)).unwrap_or_default();
                if let Some(pos) = window.iter().position(|&b| b == b'\n') {
                    let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
                    line.pop();
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    return Ok(line);
                }
                if self.buf.len() >= max {
                    return Err(SmtpError::LineTooLong { limit: max });
                }
                self.fill(deadline).await?;
            }
        }
        .await;
        self.guard(r)
    }

    /// Reads one complete (possibly multi-line) reply.
    async fn read_reply(&mut self, deadline: Instant) -> Result<Reply> {
        let mut builder = ReplyBuilder::default();
        let max_lines = self.limits.max_reply_lines;
        loop {
            let line = self.read_line(deadline).await?;
            let pushed = builder.push(&line, max_lines);
            if let Some(reply) = self.guard(pushed)? {
                return Ok(reply);
            }
        }
    }

    /// Sends a command line (validated: no CR/LF/NUL) and reads its reply.
    async fn command(&mut self, line: &[u8]) -> Result<Reply> {
        self.check_usable()?;
        if line.iter().any(|&b| matches!(b, b'\r' | b'\n' | 0)) {
            return Err(SmtpError::InvalidArgument("command contains CR/LF/NUL"));
        }
        let deadline = Instant::now() + self.timeouts.command;
        let mut buf = Zeroizing::new(Vec::with_capacity(line.len() + 2));
        buf.extend_from_slice(line);
        buf.extend_from_slice(b"\r\n");
        self.write(&buf, deadline).await?;
        drop(buf);
        self.read_reply(deadline).await
    }

    /// A command whose reply must have code `expect` (else an error).
    async fn expect(&mut self, line: &[u8], expect: u16) -> Result<Reply> {
        let reply = self.command(line).await?;
        if reply.code == expect {
            Ok(reply)
        } else {
            Err(reply.into_error())
        }
    }
}

async fn read_greeting(conn: &mut Conn) -> Result<()> {
    let deadline = Instant::now() + conn.timeouts.command;
    let reply = conn.read_reply(deadline).await?;
    if reply.code == 220 {
        Ok(())
    } else {
        Err(reply.into_error())
    }
}

async fn ehlo(conn: &mut Conn, name: &str) -> Result<Extensions> {
    let reply = conn.expect(format!("EHLO {name}").as_bytes(), 250).await?;
    Ok(Extensions::from_ehlo(&reply))
}

/// Validates the EHLO name: a domain or an address literal, no spaces or
/// control characters.
fn valid_ehlo_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-.[]:".contains(&b))
}

/// A connected, TLS-protected, not yet authenticated client.
#[derive(Debug)]
pub struct Client {
    conn: Conn,
    ext: Extensions,
    host: String,
    port: u16,
}

impl Client {
    /// Connects, reads the greeting, says EHLO, and secures the connection.
    pub async fn connect(cfg: &ServerConfig) -> Result<Client> {
        tls::server_name(&cfg.host)?;
        if !valid_ehlo_name(&cfg.ehlo_name) {
            return Err(SmtpError::InvalidArgument("EHLO name"));
        }
        let tcp = tokio::time::timeout(
            cfg.timeouts.connect,
            TcpStream::connect((cfg.host.as_str(), cfg.port)),
        )
        .await
        .map_err(|_| SmtpError::Timeout("connect"))??;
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
                let pre = ehlo(&mut plain, &cfg.ehlo_name).await?;
                if !pre.has("STARTTLS") {
                    return Err(SmtpError::StartTlsUnavailable);
                }
                let reply = plain.command(b"STARTTLS").await?;
                if reply.code != 220 {
                    return Err(SmtpError::StartTlsRefused(reply.sanitized_text()));
                }
                if !plain.buf.is_empty() {
                    return Err(SmtpError::StartTlsInjection);
                }
                let Stream::Plain(tcp) = plain.stream else {
                    return Err(SmtpError::Protocol("STARTTLS on a TLS stream"));
                };
                let tls =
                    tls::handshake(tcp, &cfg.host, &cfg.trust, cfg.timeouts.tls_handshake).await?;
                // Fresh buffer; pre-TLS extensions discarded (RFC 3207 §4.2).
                Conn::new(Stream::Tls(Box::new(tls)), cfg.limits, cfg.timeouts)
            }
        };
        let ext = ehlo(&mut conn, &cfg.ehlo_name).await?;
        Ok(Client {
            conn,
            ext,
            host: cfg.host.clone(),
            port: cfg.port,
        })
    }

    /// EHLO extensions advertised over TLS.
    pub fn extensions(&self) -> &Extensions {
        &self.ext
    }

    /// Authenticates. OAuth2 tokens use `XOAUTH2`/`OAUTHBEARER`; passwords
    /// use `PLAIN`, or `LOGIN` when `PLAIN` is not offered. `CRAM-MD5` is
    /// never used. Nothing is sent unless the stream is TLS.
    pub async fn authenticate(mut self, cred: &Credential) -> Result<Session> {
        if !self.conn.is_tls() {
            return Err(SmtpError::Protocol("refusing to authenticate without TLS"));
        }
        match cred {
            Credential::Password { username, password } => {
                if self.ext.has_auth("PLAIN") {
                    let raw = sasl::plain(None, username, password)?;
                    self.sasl("PLAIN", &raw, false).await?;
                } else if self.ext.has_auth("LOGIN") {
                    self.login(username, password.expose_secret()).await?;
                } else {
                    return Err(SmtpError::NoAuthMechanism);
                }
            }
            Credential::OAuth2 {
                username,
                access_token,
                mechanism,
            } => {
                let name = mechanism.sasl_name();
                if !self.ext.has_auth(name) {
                    return Err(SmtpError::NoAuthMechanism);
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
        Ok(Session {
            conn: self.conn,
            ext: self.ext,
        })
    }

    /// `AUTH <mech> <initial-response>` (RFC 4954). A `334` challenge after
    /// our response is an error report: answered with `*` (cancel), or an
    /// empty line for XOAUTH2, after which the failure is reported.
    async fn sasl(&mut self, mech: &'static str, raw: &[u8], empty_reply: bool) -> Result<()> {
        let b64 = sasl::base64_encode(raw);
        let mut line: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(b64.len() + 16));
        line.extend_from_slice(b"AUTH ");
        line.extend_from_slice(mech.as_bytes());
        line.push(b' ');
        line.extend_from_slice(if b64.is_empty() { b"=" } else { &b64 });
        let mut reply = self.conn.command(&line).await?;
        drop(line);
        if reply.code == 334 {
            let cancel: &[u8] = if empty_reply { b"" } else { b"*" };
            reply = self.conn.command(cancel).await?;
            if reply.code == 334 {
                self.conn.broken = true;
                return Err(SmtpError::Protocol("unexpected SASL challenge"));
            }
            return Err(SmtpError::AuthFailed(reply.sanitized_text()));
        }
        if reply.code == 235 {
            Ok(())
        } else {
            Err(SmtpError::AuthFailed(reply.sanitized_text()))
        }
    }

    /// `AUTH LOGIN`: user name and password each answer one `334` prompt.
    async fn login(&mut self, username: &str, password: &str) -> Result<()> {
        if username.is_empty() || username.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0)) {
            return Err(SmtpError::InvalidArgument("username"));
        }
        if password.is_empty() || password.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0)) {
            return Err(SmtpError::InvalidArgument("password"));
        }
        let reply = self.conn.command(b"AUTH LOGIN").await?;
        if reply.code != 334 {
            return Err(SmtpError::AuthFailed(reply.sanitized_text()));
        }
        let user = sasl::base64_encode(username.as_bytes());
        let reply = self.conn.command(&user).await?;
        if reply.code != 334 {
            return Err(SmtpError::AuthFailed(reply.sanitized_text()));
        }
        let pass = sasl::base64_encode(password.as_bytes());
        let reply = self.conn.command(&pass).await?;
        drop(pass);
        if reply.code == 235 {
            Ok(())
        } else {
            Err(SmtpError::AuthFailed(reply.sanitized_text()))
        }
    }
}

/// An authenticated submission session.
#[derive(Debug)]
pub struct Session {
    conn: Conn,
    ext: Extensions,
}

/// The server's acceptance of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    /// Sanitised text of the final `250` reply (often a queue id).
    pub reply: String,
}

/// Checks message data: CRLF-only line endings, lines ≤ 998 octets. Returns
/// whether it contains 8-bit bytes.
fn check_data(data: &[u8]) -> Result<bool> {
    let mut eight_bit = false;
    let mut line_len = 0usize;
    let mut prev_cr = false;
    for &b in data {
        match b {
            b'\n' if prev_cr => line_len = 0,
            b'\n' => return Err(SmtpError::InvalidArgument("message line endings")),
            _ if prev_cr => return Err(SmtpError::InvalidArgument("message line endings")),
            b'\r' => {}
            0 => return Err(SmtpError::InvalidArgument("message contains NUL")),
            _ => {
                line_len += 1;
                if line_len > MAX_DATA_LINE {
                    return Err(SmtpError::InvalidArgument("message line length"));
                }
                eight_bit |= b >= 0x80;
            }
        }
        prev_cr = b == b'\r';
    }
    if prev_cr {
        return Err(SmtpError::InvalidArgument("message line endings"));
    }
    Ok(eight_bit)
}

/// Dot-stuffs message data and appends the terminating `.` line.
fn dot_stuff(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 64 + 5);
    let mut at_line_start = true;
    for &b in data {
        if at_line_start && b == b'.' {
            out.push(b'.');
        }
        out.push(b);
        at_line_start = b == b'\n';
    }
    if !data.is_empty() && !data.ends_with(b"\r\n") {
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b".\r\n");
    out
}

impl Session {
    /// EHLO extensions (after TLS).
    pub fn extensions(&self) -> &Extensions {
        &self.ext
    }

    /// Submits one message. All recipients must be accepted; if any is
    /// refused the transaction is reset and nothing is sent
    /// ([`SmtpError::RecipientsRejected`]).
    pub async fn send(
        &mut self,
        envelope_from: &str,
        recipients: &[String],
        data: &[u8],
    ) -> Result<Accepted> {
        self.conn.check_usable()?;
        let from = validate_address(envelope_from, "envelope sender")?;
        if recipients.is_empty() || recipients.len() > self.conn.limits.max_recipients {
            return Err(SmtpError::InvalidArgument("recipient count"));
        }
        for r in recipients {
            validate_address(r, "recipient")?;
        }
        let size = u64::try_from(data.len()).unwrap_or(u64::MAX);
        let ours = u64::try_from(self.conn.limits.max_message_bytes).unwrap_or(u64::MAX);
        if size > ours {
            return Err(SmtpError::MessageTooLarge { size, limit: ours });
        }
        if let Some(limit) = self.ext.size.filter(|&l| l > 0) {
            if size > limit {
                return Err(SmtpError::MessageTooLarge { size, limit });
            }
        }
        let eight_bit = check_data(data)?;
        if eight_bit && !self.ext.has("8BITMIME") {
            return Err(SmtpError::MissingCapability("8BITMIME"));
        }

        let mut mail = format!("MAIL FROM:<{from}>");
        if self.ext.size.is_some() {
            mail.push_str(" SIZE=");
            mail.push_str(&size.to_string());
        }
        if eight_bit {
            mail.push_str(" BODY=8BITMIME");
        }
        self.conn.expect(mail.as_bytes(), 250).await?;

        let mut refused = Vec::new();
        for r in recipients {
            let reply = self
                .conn
                .command(format!("RCPT TO:<{r}>").as_bytes())
                .await?;
            if !matches!(reply.code, 250 | 251) {
                refused.push(RecipientError {
                    recipient: r.clone(),
                    code: reply.code,
                    text: reply.sanitized_text(),
                });
            }
        }
        if !refused.is_empty() {
            // Abandon the transaction; nothing has been sent.
            let _ = self.conn.command(b"RSET").await;
            return Err(SmtpError::RecipientsRejected(refused));
        }

        self.conn.expect(b"DATA", 354).await?;
        let deadline = Instant::now() + self.conn.timeouts.data;
        let wire = dot_stuff(data);
        for chunk in wire.chunks(64 * 1024) {
            self.conn.write(chunk, deadline).await?;
        }
        let reply = self.conn.read_reply(deadline).await?;
        if reply.code == 250 {
            Ok(Accepted {
                reply: reply.sanitized_text(),
            })
        } else {
            Err(reply.into_error())
        }
    }

    /// `RSET`.
    pub async fn reset(&mut self) -> Result<()> {
        self.conn.expect(b"RSET", 250).await.map(|_| ())
    }

    /// `NOOP`.
    pub async fn noop(&mut self) -> Result<()> {
        self.conn.expect(b"NOOP", 250).await.map(|_| ())
    }

    /// `QUIT` (best effort; the connection is closed either way).
    pub async fn quit(mut self) -> Result<()> {
        let r = self.conn.command(b"QUIT").await;
        let _ = self.conn.stream.shutdown().await;
        match r {
            Ok(_) | Err(SmtpError::ConnectionClosed) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn data_checks() {
        assert!(!check_data(b"a\r\nb\r\n").unwrap());
        assert!(check_data("é\r\n".as_bytes()).unwrap());
        for bad in [&b"a\nb"[..], b"a\rb", b"a\r", b"a\0b"] {
            assert!(check_data(bad).is_err(), "{bad:?}");
        }
        let long = [vec![b'x'; 999], b"\r\n".to_vec()].concat();
        assert!(check_data(&long).is_err());
        let ok = [vec![b'x'; 998], b"\r\n".to_vec()].concat();
        assert!(check_data(&ok).is_ok());
    }

    #[test]
    fn dot_stuffing() {
        assert_eq!(dot_stuff(b".a\r\nb\r\n.\r\n"), b"..a\r\nb\r\n..\r\n.\r\n");
        assert_eq!(dot_stuff(b"x"), b"x\r\n.\r\n");
        assert_eq!(dot_stuff(b""), b".\r\n");
    }

    #[test]
    fn ehlo_names() {
        assert!(valid_ehlo_name("[127.0.0.1]"));
        assert!(valid_ehlo_name("host.example.com"));
        assert!(!valid_ehlo_name("a b"));
        assert!(!valid_ehlo_name("a\r\nMAIL FROM:<x>"));
        assert!(!valid_ehlo_name(""));
    }
}
