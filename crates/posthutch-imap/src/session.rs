//! IMAP connection state machine: connect (implicit TLS or STARTTLS with no
//! downgrade), authenticate, and the mailbox/message commands used by sync.
//!
//! Invariants enforced here:
//! - Credentials are only ever sent over TLS ([`Client::authenticate`]
//!   refuses a plaintext stream even if called by mistake).
//! - Pre-TLS capabilities are discarded after STARTTLS; any byte buffered
//!   between the STARTTLS `OK` and the handshake aborts the connection.
//! - Every read is bounded by the [`Limits`] and two timeouts (per-read and
//!   per-command); after any framing/protocol error the connection is marked
//!   broken and never reused.
//! - Tagged responses must carry the tag we sent; a stray tag or unexpected
//!   continuation is a protocol violation (fail closed).
//! - Results of `UID FETCH` are only accepted for UIDs we asked for.

use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use posthutch_auth::{sasl, Credential, OAuth2Mechanism};
use posthutch_core::MessageFlags;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;
use zeroize::Zeroizing;

use crate::codec::command::{Command, Segment};
use crate::codec::framer::Framer;
use crate::codec::mutf7;
use crate::codec::response::{
    parse_response, Code, Fetch, Flag, Response, Status, StatusResponse, Untagged,
};
use crate::codec::uidset::UidSet;
use crate::error::{sanitize_server_text, ImapError, Result};
use crate::limits::{Limits, Timeouts};
use crate::tls::{self, TrustPolicy};

/// How the connection is secured. There is no plaintext option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// TLS from the first byte (port 993).
    ImplicitTls,
    /// Plain connect, then mandatory STARTTLS (port 143). Aborts if STARTTLS
    /// is not offered or fails; never continues in plaintext.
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

/// The server's capability set (upper-cased).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities(HashSet<String>);

impl Capabilities {
    fn from_list(list: Vec<String>) -> Self {
        Self(list.into_iter().map(|c| c.to_ascii_uppercase()).collect())
    }

    /// Whether `cap` (case-insensitive) is advertised.
    #[must_use]
    pub fn has(&self, cap: &str) -> bool {
        self.0.contains(&cap.to_ascii_uppercase())
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A completed command: its untagged responses and the tagged status.
#[derive(Debug)]
struct Completed {
    untagged: Vec<Untagged>,
    status: StatusResponse,
}

impl Completed {
    fn ok(self) -> Result<Self> {
        match self.status.status {
            Status::Ok => Ok(self),
            other => Err(ImapError::CommandFailed {
                status: other.as_str(),
                text: self.status.text,
            }),
        }
    }
}

/// One IMAP connection with bounded I/O.
#[derive(Debug)]
struct Connection {
    stream: Stream,
    framer: Framer,
    limits: Limits,
    timeouts: Timeouts,
    next_tag: u32,
    broken: bool,
}

impl Connection {
    fn new(stream: Stream, limits: Limits, timeouts: Timeouts) -> Self {
        Self {
            stream,
            framer: Framer::new(),
            limits,
            timeouts,
            next_tag: 1,
            broken: false,
        }
    }

    fn is_tls(&self) -> bool {
        matches!(self.stream, Stream::Tls(_))
    }

    fn tag(&mut self) -> Vec<u8> {
        let t = format!("X{:04}", self.next_tag);
        self.next_tag = self.next_tag.wrapping_add(1);
        t.into_bytes()
    }

    fn check_usable(&self) -> Result<()> {
        if self.broken {
            Err(ImapError::ConnectionClosed)
        } else {
            Ok(())
        }
    }

    /// Marks the connection broken on any error, so it is never reused in an
    /// unknown framing state.
    fn guard<T>(&mut self, r: Result<T>) -> Result<T> {
        if r.is_err() {
            self.broken = true;
        }
        r
    }

    async fn write(&mut self, bytes: &[u8], deadline: Instant) -> Result<()> {
        let io = self.timeouts.io;
        let fut = async {
            self.stream.write_all(bytes).await?;
            self.stream.flush().await?;
            Ok::<(), ImapError>(())
        };
        let r = match tokio::time::timeout_at(deadline, tokio::time::timeout(io, fut)).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) | Err(_) => Err(ImapError::Timeout("write")),
        };
        self.guard(r)
    }

    async fn read(&mut self, deadline: Instant, io: Duration) -> Result<Response> {
        let limits = self.limits;
        let r = match tokio::time::timeout_at(
            deadline,
            self.framer.read_response(&mut self.stream, &limits, io),
        )
        .await
        {
            Ok(r) => r.and_then(|bytes| parse_response(&bytes, &limits)),
            Err(_) => Err(ImapError::Timeout("command")),
        };
        self.guard(r)
    }

    fn deadline(&self) -> Instant {
        Instant::now() + self.timeouts.command
    }

    /// Sends `cmd` and collects responses until its tagged completion.
    async fn run(&mut self, cmd: Command, caps: &Capabilities) -> Result<Completed> {
        self.check_usable()?;
        let deadline = self.deadline();
        let tag = self.tag();
        let literal_plus = caps.has("LITERAL+");
        let literal_minus = caps.has("LITERAL-");
        let max_line = self.limits.max_command_line_bytes;
        let mut untagged = Vec::new();

        let mut line: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(128));
        line.extend_from_slice(&tag);
        line.push(b' ');
        for seg in cmd.into_segments() {
            match seg {
                Segment::Text(t) => line.extend_from_slice(&t),
                Segment::Literal(data) => {
                    let nonsync = literal_plus || (literal_minus && data.len() <= 4096);
                    let marker =
                        format!("{{{}{}}}\r\n", data.len(), if nonsync { "+" } else { "" });
                    line.extend_from_slice(marker.as_bytes());
                    if line.len() > max_line {
                        return Err(ImapError::InvalidArgument("command too long"));
                    }
                    self.write(&line, deadline).await?;
                    line.clear();
                    if !nonsync {
                        self.await_continuation(&tag, deadline, &mut untagged)
                            .await?;
                    }
                    self.write(&data, deadline).await?;
                }
            }
        }
        line.extend_from_slice(b"\r\n");
        if line.len() > max_line {
            return Err(ImapError::InvalidArgument("command too long"));
        }
        self.write(&line, deadline).await?;
        drop(line);
        self.collect(&tag, deadline, untagged).await
    }

    /// Waits for a `+` continuation; a tagged reply instead means refusal.
    async fn await_continuation(
        &mut self,
        tag: &[u8],
        deadline: Instant,
        untagged: &mut Vec<Untagged>,
    ) -> Result<()> {
        loop {
            match self.read(deadline, self.timeouts.io).await? {
                Response::Continuation(_) => return Ok(()),
                Response::Untagged(u) => self.push_untagged(untagged, u)?,
                Response::Tagged { tag: t, status } if t == tag => {
                    return Err(ImapError::CommandFailed {
                        status: status.status.as_str(),
                        text: status.text,
                    });
                }
                Response::Tagged { .. } => {
                    self.broken = true;
                    return Err(ImapError::Protocol("response with an unknown tag"));
                }
            }
        }
    }

    fn push_untagged(&mut self, untagged: &mut Vec<Untagged>, u: Untagged) -> Result<()> {
        if untagged.len() >= self.limits.max_responses_per_command {
            self.broken = true;
            return Err(ImapError::TooManyResponses {
                limit: self.limits.max_responses_per_command,
            });
        }
        untagged.push(u);
        Ok(())
    }

    /// Reads until the tagged completion for `tag`.
    async fn collect(
        &mut self,
        tag: &[u8],
        deadline: Instant,
        mut untagged: Vec<Untagged>,
    ) -> Result<Completed> {
        let mut bye: Option<String> = None;
        loop {
            match self.read(deadline, self.timeouts.io).await {
                Ok(Response::Untagged(Untagged::Status(s))) if s.status == Status::Bye => {
                    bye = Some(s.text.clone());
                    self.push_untagged(&mut untagged, Untagged::Status(s))?;
                }
                Ok(Response::Untagged(u)) => self.push_untagged(&mut untagged, u)?,
                Ok(Response::Tagged { tag: t, status }) if t == tag => {
                    if let Some(text) = bye {
                        self.broken = true;
                        if status.status != Status::Ok {
                            return Err(ImapError::Bye(text));
                        }
                    }
                    return Ok(Completed { untagged, status });
                }
                Ok(Response::Tagged { .. }) => {
                    self.broken = true;
                    return Err(ImapError::Protocol("response with an unknown tag"));
                }
                Ok(Response::Continuation(_)) => {
                    self.broken = true;
                    return Err(ImapError::Protocol("unexpected continuation request"));
                }
                Err(ImapError::ConnectionClosed) if bye.is_some() => {
                    return Err(ImapError::Bye(bye.unwrap_or_default()));
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// Reads the server greeting. Returns capabilities from a `[CAPABILITY]`
/// code, if any.
async fn read_greeting(conn: &mut Connection, plaintext: bool) -> Result<Capabilities> {
    let deadline = Instant::now() + conn.timeouts.io;
    match conn.read(deadline, conn.timeouts.io).await? {
        Response::Untagged(Untagged::Status(s)) => match s.status {
            Status::Ok => Ok(match s.code {
                Some(Code::Capability(c)) if !plaintext => Capabilities::from_list(c),
                _ => Capabilities::default(),
            }),
            Status::PreAuth if plaintext => Err(ImapError::PlaintextPreauth),
            Status::PreAuth => Err(ImapError::Protocol("unexpected PREAUTH greeting")),
            Status::Bye => Err(ImapError::Bye(s.text)),
            Status::No | Status::Bad => Err(ImapError::Protocol("invalid greeting")),
        },
        _ => Err(ImapError::Protocol("invalid greeting")),
    }
}

async fn fetch_capabilities(conn: &mut Connection) -> Result<Capabilities> {
    let done = conn
        .run(Command::new("CAPABILITY"), &Capabilities::default())
        .await?
        .ok()?;
    let mut caps = None;
    for u in done.untagged {
        if let Untagged::Capability(c) = u {
            caps = Some(Capabilities::from_list(c));
        }
    }
    caps.ok_or(ImapError::Protocol("no CAPABILITY response"))
}

/// A connected, TLS-protected, not yet authenticated client.
#[derive(Debug)]
pub struct Client {
    conn: Connection,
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
        .map_err(|_| ImapError::Timeout("connect"))??;
        let _ = tcp.set_nodelay(true);

        let (mut conn, mut caps) = match cfg.security {
            Security::ImplicitTls => {
                let tls =
                    tls::handshake(tcp, &cfg.host, &cfg.trust, cfg.timeouts.tls_handshake).await?;
                let mut conn =
                    Connection::new(Stream::Tls(Box::new(tls)), cfg.limits, cfg.timeouts);
                let caps = read_greeting(&mut conn, false).await?;
                (conn, caps)
            }
            Security::StartTls => {
                let mut plain = Connection::new(Stream::Plain(tcp), cfg.limits, cfg.timeouts);
                read_greeting(&mut plain, true).await?;
                let pre = fetch_capabilities(&mut plain).await?;
                if !pre.has("STARTTLS") {
                    return Err(ImapError::StartTlsUnavailable);
                }
                let done = plain.run(Command::new("STARTTLS"), &pre).await?;
                if done.status.status != Status::Ok {
                    return Err(ImapError::StartTlsRefused(done.status.text));
                }
                if plain.framer.has_buffered() {
                    return Err(ImapError::StartTlsInjection);
                }
                let Stream::Plain(tcp) = plain.stream else {
                    return Err(ImapError::Protocol("STARTTLS on a TLS stream"));
                };
                let tls =
                    tls::handshake(tcp, &cfg.host, &cfg.trust, cfg.timeouts.tls_handshake).await?;
                // Fresh framer and tag space; pre-TLS capabilities discarded.
                (
                    Connection::new(Stream::Tls(Box::new(tls)), cfg.limits, cfg.timeouts),
                    Capabilities::default(),
                )
            }
        };
        if caps.is_empty() {
            caps = fetch_capabilities(&mut conn).await?;
        }
        if !caps.has("IMAP4REV1") && !caps.has("IMAP4REV2") {
            return Err(ImapError::MissingCapability("IMAP4rev1"));
        }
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

    /// Authenticates. Passwords use SASL `PLAIN` (or `LOGIN` when `PLAIN` is
    /// not offered and `LOGINDISABLED` is absent); OAuth2 tokens use
    /// `XOAUTH2`/`OAUTHBEARER`. Never sent unless the stream is TLS.
    pub async fn authenticate(mut self, cred: &Credential) -> Result<Session> {
        if !self.conn.is_tls() {
            return Err(ImapError::Protocol("refusing to authenticate without TLS"));
        }
        let done = match cred {
            Credential::Password { username, password } => {
                if self.caps.has("AUTH=PLAIN") {
                    let raw = sasl::plain(None, username, password)?;
                    self.sasl("PLAIN", &raw, false).await?
                } else if !self.caps.has("LOGINDISABLED") {
                    let cmd = Command::new("LOGIN")
                        .astring("username", username.as_bytes())?
                        .astring(
                            "password",
                            posthutch_auth::ExposeSecret::expose_secret(password).as_bytes(),
                        )?;
                    let done = self.conn.run(cmd, &self.caps).await?;
                    if done.status.status != Status::Ok {
                        return Err(ImapError::AuthFailed(done.status.text));
                    }
                    done
                } else {
                    return Err(ImapError::NoAuthMechanism);
                }
            }
            Credential::OAuth2 {
                username,
                access_token,
                mechanism,
            } => {
                let name = mechanism.sasl_name();
                if !self.caps.has(&format!("AUTH={name}")) {
                    return Err(ImapError::NoAuthMechanism);
                }
                let raw = match mechanism {
                    OAuth2Mechanism::XOAuth2 => sasl::xoauth2(username, access_token)?,
                    OAuth2Mechanism::OAuthBearer => {
                        sasl::oauthbearer(username, &self.host, self.port, access_token)?
                    }
                };
                self.sasl(name, &raw, *mechanism == OAuth2Mechanism::XOAuth2)
                    .await?
            }
        };

        // Capabilities may change after login; prefer the tagged code.
        let mut caps = match &done.status.code {
            Some(Code::Capability(c)) => Some(Capabilities::from_list(c.clone())),
            _ => None,
        };
        for u in done.untagged {
            if let Untagged::Capability(c) = u {
                caps = Some(Capabilities::from_list(c));
            }
        }
        let caps = match caps {
            Some(c) => c,
            None => fetch_capabilities(&mut self.conn).await?,
        };

        let mut session = Session {
            conn: self.conn,
            caps,
            enabled: HashSet::new(),
            selected: None,
            events: VecDeque::new(),
            events_overflowed: false,
        };
        session.enable_extensions().await?;
        Ok(session)
    }

    /// Runs `AUTHENTICATE <mech>` with a (secret) client response.
    async fn sasl(
        &mut self,
        mech: &'static str,
        raw: &[u8],
        empty_reply_on_error: bool,
    ) -> Result<Completed> {
        let conn = &mut self.conn;
        conn.check_usable()?;
        let deadline = conn.deadline();
        let b64 = sasl::base64_encode(raw);
        let sasl_ir = self.caps.has("SASL-IR");
        let tag = conn.tag();

        let mut line: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(b64.len() + 32));
        line.extend_from_slice(&tag);
        line.extend_from_slice(b" AUTHENTICATE ");
        line.extend_from_slice(mech.as_bytes());
        if sasl_ir {
            line.push(b' ');
            line.extend_from_slice(if b64.is_empty() { b"=" } else { &b64 });
        }
        line.extend_from_slice(b"\r\n");
        conn.write(&line, deadline).await?;
        drop(line);

        let mut sent_response = sasl_ir;
        let mut aborted = false;
        let mut untagged = Vec::new();
        loop {
            match conn.read(deadline, conn.timeouts.io).await? {
                Response::Continuation(_) if !sent_response => {
                    let mut reply: Zeroizing<Vec<u8>> =
                        Zeroizing::new(Vec::with_capacity(b64.len() + 2));
                    reply.extend_from_slice(&b64);
                    reply.extend_from_slice(b"\r\n");
                    conn.write(&reply, deadline).await?;
                    sent_response = true;
                }
                Response::Continuation(_) if !aborted => {
                    // A challenge after our response is an error report
                    // (XOAUTH2 sends JSON). Finish or cancel the exchange.
                    let reply: &[u8] = if empty_reply_on_error {
                        b"\r\n"
                    } else {
                        b"*\r\n"
                    };
                    conn.write(reply, deadline).await?;
                    aborted = true;
                }
                Response::Continuation(_) => {
                    conn.broken = true;
                    return Err(ImapError::Protocol("unexpected SASL challenge"));
                }
                Response::Untagged(u) => conn.push_untagged(&mut untagged, u)?,
                Response::Tagged { tag: t, status } if t == tag => {
                    if status.status != Status::Ok {
                        return Err(ImapError::AuthFailed(status.text));
                    }
                    return Ok(Completed { untagged, status });
                }
                Response::Tagged { .. } => {
                    conn.broken = true;
                    return Err(ImapError::Protocol("response with an unknown tag"));
                }
            }
        }
    }
}

/// QRESYNC parameters for SELECT (RFC 7162).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QresyncParams {
    pub uidvalidity: u32,
    pub modseq: u64,
}

/// State of the selected mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    pub name: String,
    pub uidvalidity: u32,
    pub uidnext: Option<u32>,
    pub highestmodseq: Option<u64>,
    pub exists: u32,
    pub read_only: bool,
}

/// Result of SELECT/EXAMINE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectResult {
    pub mailbox: Selected,
    /// QRESYNC: UIDs expunged since the given modseq (only when the
    /// `UIDVALIDITY` matched the one we sent).
    pub vanished: UidSet,
    /// QRESYNC: flag changes since the given modseq.
    pub changed: Vec<FlagUpdate>,
    /// Whether QRESYNC data was requested and is valid for our cache.
    pub qresync_applied: bool,
}

/// A flag change for one UID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagUpdate {
    pub uid: u32,
    pub flags: MessageFlags,
    pub modseq: Option<u64>,
}

/// Header data for one message (from a header-sync fetch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageMeta {
    pub uid: u32,
    pub flags: MessageFlags,
    pub modseq: Option<u64>,
    pub internal_date: Option<i64>,
    pub size: Option<u32>,
    /// Raw header block (selected fields), to be parsed by `posthutch-mime`.
    pub header: Vec<u8>,
}

/// A mailbox from LIST.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailboxInfo {
    /// Wire name (identity; modified UTF-7).
    pub name: String,
    /// Decoded, sanitised display name.
    pub display_name: String,
    pub delimiter: Option<char>,
    /// SPECIAL-USE attribute (`\Sent`, `\Trash`, ...), if any.
    pub special_use: Option<String>,
    /// `false` for `\Noselect`/`\NonExistent` entries.
    pub selectable: bool,
}

/// Unsolicited server changes observed during commands or IDLE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Exists(u32),
    /// A sequence number was expunged (non-QRESYNC servers).
    Expunge(u32),
    /// UIDs expunged (QRESYNC).
    Vanished(UidSet),
    /// Flags changed for a message.
    Flags {
        seq: u32,
        uid: Option<u32>,
        flags: MessageFlags,
        modseq: Option<u64>,
    },
    /// `[ALERT]` text the user must see (sanitised).
    Alert(String),
}

/// How a move was carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveOutcome {
    /// Atomic `UID MOVE`.
    Moved,
    /// `UID COPY` + `\Deleted` + `UID EXPUNGE` (UIDPLUS).
    CopiedAndExpunged,
    /// `UID COPY` + `\Deleted`; the originals stay until an expunge, because
    /// a mailbox-wide `EXPUNGE` could remove other messages.
    CopiedAndFlagged,
}

/// Outcome of IDLE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdleOutcome {
    pub events: Vec<Event>,
    /// The caller's stop signal fired.
    pub stopped: bool,
}

/// Add or remove flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreOp {
    Add,
    Remove,
}

/// Header fields fetched during header sync.
const HEADER_FIELDS: &str = "BODY.PEEK[HEADER.FIELDS (DATE FROM SENDER REPLY-TO TO CC BCC SUBJECT MESSAGE-ID IN-REPLY-TO REFERENCES CONTENT-TYPE CONTENT-DISPOSITION)]";

/// Most UID ranges per command line.
const MAX_RANGES_PER_COMMAND: usize = 500;

fn flags_to_core(flags: &[Flag]) -> MessageFlags {
    let mut f = MessageFlags::default();
    for flag in flags {
        match flag {
            Flag::Seen => f.seen = true,
            Flag::Answered => f.answered = true,
            Flag::Flagged => f.flagged = true,
            Flag::Deleted => f.deleted = true,
            Flag::Draft => f.draft = true,
            Flag::Forwarded => f.forwarded = true,
            Flag::Recent | Flag::Wildcard | Flag::Keyword(_) => {}
        }
    }
    f
}

/// `(\Seen \Flagged ...)` for the `true` fields; `None` if no flag is set.
fn flag_list(f: MessageFlags) -> Option<String> {
    let mut names = Vec::new();
    if f.seen {
        names.push("\\Seen");
    }
    if f.answered {
        names.push("\\Answered");
    }
    if f.flagged {
        names.push("\\Flagged");
    }
    if f.deleted {
        names.push("\\Deleted");
    }
    if f.draft {
        names.push("\\Draft");
    }
    if f.forwarded {
        names.push("$Forwarded");
    }
    if names.is_empty() {
        None
    } else {
        Some(format!("({})", names.join(" ")))
    }
}

/// Validates a server-sent mailbox name for storage and later use in
/// commands: UTF-8, no control characters, bounded length.
fn valid_mailbox_name(raw: &[u8]) -> Option<String> {
    if raw.is_empty() || raw.len() > 1000 {
        return None;
    }
    let s = std::str::from_utf8(raw).ok()?;
    if s.chars().any(char::is_control) {
        return None;
    }
    if s.eq_ignore_ascii_case("INBOX") {
        return Some("INBOX".to_owned());
    }
    Some(s.to_owned())
}

const SPECIAL_USE: &[&str] = &[
    "\\all",
    "\\archive",
    "\\drafts",
    "\\flagged",
    "\\junk",
    "\\sent",
    "\\trash",
];

/// An authenticated IMAP session.
#[derive(Debug)]
pub struct Session {
    conn: Connection,
    caps: Capabilities,
    enabled: HashSet<String>,
    selected: Option<Selected>,
    events: VecDeque<Event>,
    events_overflowed: bool,
}

impl Session {
    /// Post-authentication capabilities.
    pub fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    /// Whether QRESYNC is enabled for this session.
    pub fn qresync_enabled(&self) -> bool {
        self.enabled.contains("QRESYNC")
    }

    /// Whether CONDSTORE (MODSEQ) is available.
    pub fn condstore(&self) -> bool {
        self.qresync_enabled() || self.caps.has("CONDSTORE")
    }

    /// The selected mailbox, if any.
    pub fn selected(&self) -> Option<&Selected> {
        self.selected.as_ref()
    }

    /// Drains buffered unsolicited events. The flag is `true` if events were
    /// dropped because the buffer overflowed (do a full resync).
    pub fn take_events(&mut self) -> (Vec<Event>, bool) {
        let overflowed = std::mem::take(&mut self.events_overflowed);
        (self.events.drain(..).collect(), overflowed)
    }

    async fn enable_extensions(&mut self) -> Result<()> {
        if self.caps.has("ENABLE") && self.caps.has("QRESYNC") {
            let done = self
                .run(Command::new("ENABLE").keyword("QRESYNC"))
                .await?
                .ok()?;
            for u in done.untagged {
                if let Untagged::Enabled(list) = u {
                    self.enabled.extend(list);
                }
            }
        }
        Ok(())
    }

    async fn run(&mut self, cmd: Command) -> Result<Completed> {
        self.conn.run(cmd, &self.caps).await
    }

    /// Records unsolicited data as events (bounded).
    fn absorb(&mut self, u: Untagged) {
        let event = match u {
            Untagged::Exists(n) => {
                if let Some(s) = self.selected.as_mut() {
                    s.exists = n;
                }
                Event::Exists(n)
            }
            Untagged::Expunge(n) => {
                if let Some(s) = self.selected.as_mut() {
                    s.exists = s.exists.saturating_sub(1);
                }
                Event::Expunge(n)
            }
            Untagged::Vanished {
                earlier: false,
                uids,
            } => Event::Vanished(uids),
            Untagged::Fetch(f) => match f.flags {
                Some(flags) => Event::Flags {
                    seq: f.seq,
                    uid: f.uid,
                    flags: flags_to_core(&flags),
                    modseq: f.modseq,
                },
                None => return,
            },
            Untagged::Status(StatusResponse {
                code: Some(Code::Alert),
                text,
                ..
            }) => Event::Alert(text),
            // Unsolicited CAPABILITY mid-session is ignored: capabilities only
            // change at well-defined points (no downgrade games).
            _ => return,
        };
        if self.events.len() >= self.conn.limits.max_pending_events {
            self.events.clear();
            self.events_overflowed = true;
        }
        self.events.push_back(event);
    }

    fn absorb_all(&mut self, untagged: Vec<Untagged>) {
        for u in untagged {
            self.absorb(u);
        }
    }

    /// `NOOP`: lets the server report pending changes as events.
    pub async fn noop(&mut self) -> Result<()> {
        let done = self.run(Command::new("NOOP")).await?.ok()?;
        self.absorb_all(done.untagged);
        Ok(())
    }

    /// Lists all mailboxes. Entries with invalid names (control characters,
    /// non-UTF-8) are skipped rather than stored.
    pub async fn list(&mut self) -> Result<Vec<MailboxInfo>> {
        let mut cmd = Command::new("LIST")
            .quoted("reference", b"")?
            .quoted("pattern", b"*")?;
        if self.caps.has("SPECIAL-USE") && self.caps.has("LIST-EXTENDED") {
            cmd = cmd.params("RETURN (SPECIAL-USE)")?;
        }
        let done = self.run(cmd).await?.ok()?;
        let mut out = Vec::new();
        let mut rest = Vec::new();
        for u in done.untagged {
            match u {
                Untagged::List(entry) => {
                    let Some(name) = valid_mailbox_name(&entry.name) else {
                        continue;
                    };
                    let display_name = if name == "INBOX" {
                        name.clone()
                    } else {
                        mutf7::decode(&name)
                            .unwrap_or_else(|_| sanitize_server_text(name.as_bytes()))
                    };
                    let selectable = !entry
                        .attributes
                        .iter()
                        .any(|a| a == "\\noselect" || a == "\\nonexistent");
                    let special_use = entry
                        .attributes
                        .iter()
                        .find(|a| SPECIAL_USE.contains(&a.as_str()))
                        .map(|a| special_use_name(a));
                    out.push(MailboxInfo {
                        name,
                        display_name,
                        delimiter: entry.delimiter,
                        special_use,
                        selectable,
                    });
                }
                other => rest.push(other),
            }
        }
        self.absorb_all(rest);
        Ok(out)
    }

    /// `SELECT` (read-write).
    pub async fn select(
        &mut self,
        mailbox: &str,
        qresync: Option<QresyncParams>,
    ) -> Result<SelectResult> {
        self.open_mailbox("SELECT", mailbox, qresync).await
    }

    /// `EXAMINE` (read-only).
    pub async fn examine(&mut self, mailbox: &str) -> Result<SelectResult> {
        self.open_mailbox("EXAMINE", mailbox, None).await
    }

    async fn open_mailbox(
        &mut self,
        verb: &'static str,
        mailbox: &str,
        qresync: Option<QresyncParams>,
    ) -> Result<SelectResult> {
        let mut cmd = Command::new(verb).astring("mailbox", mailbox.as_bytes())?;
        let qresync = qresync.filter(|_| self.qresync_enabled());
        if let Some(q) = qresync {
            cmd = cmd.params(&format!("(QRESYNC ({} {}))", q.uidvalidity, q.modseq))?;
        } else if self.caps.has("CONDSTORE") && !self.qresync_enabled() {
            cmd = cmd.params("(CONDSTORE)")?;
        }
        // Per RFC 3501, a failed SELECT leaves no mailbox selected.
        self.selected = None;
        let done = self.run(cmd).await?.ok()?;

        // Responses before `[CLOSED]` belong to the previously selected
        // mailbox (RFC 7162 3.2.11); drop them.
        let start = done
            .untagged
            .iter()
            .rposition(|u| {
                matches!(
                    u,
                    Untagged::Status(StatusResponse {
                        code: Some(Code::Closed),
                        ..
                    })
                )
            })
            .map_or(0, |i| i + 1);

        let mut uidvalidity: Option<u32> = None;
        let mut uidnext = None;
        let mut highestmodseq = None;
        let mut exists = 0;
        let mut vanished = UidSet::new();
        let mut fetches: Vec<Box<Fetch>> = Vec::new();
        let max_ranges = self.conn.limits.max_uid_ranges;
        for u in done.untagged.into_iter().skip(start) {
            match u {
                Untagged::Exists(n) => exists = n,
                Untagged::Status(StatusResponse {
                    code: Some(code), ..
                }) => match code {
                    Code::UidValidity(v) => {
                        if uidvalidity.is_some_and(|old| old != v) {
                            self.conn.broken = true;
                            return Err(ImapError::Protocol("conflicting UIDVALIDITY"));
                        }
                        uidvalidity = Some(v);
                    }
                    Code::UidNext(n) => uidnext = Some(n),
                    Code::HighestModSeq(m) => highestmodseq = Some(m),
                    Code::NoModSeq => highestmodseq = None,
                    _ => {}
                },
                Untagged::Vanished { uids, .. } => vanished.union(&uids, max_ranges)?,
                Untagged::Fetch(f)
                    if fetches.len() < self.conn.limits.max_responses_per_command =>
                {
                    fetches.push(f);
                }
                _ => {}
            }
        }
        let uidvalidity = uidvalidity.ok_or(ImapError::Protocol("SELECT without UIDVALIDITY"))?;
        if exists > self.conn.limits.max_mailbox_messages {
            return Err(ImapError::Protocol(
                "mailbox reports more messages than the limit",
            ));
        }
        let read_only = matches!(done.status.code, Some(Code::ReadOnly)) || verb == "EXAMINE";
        let qresync_applied = qresync.is_some_and(|q| q.uidvalidity == uidvalidity);
        let (vanished, changed) = if qresync_applied {
            let changed = fetches
                .into_iter()
                .filter_map(|f| {
                    Some(FlagUpdate {
                        uid: f.uid?,
                        flags: flags_to_core(f.flags.as_deref()?),
                        modseq: f.modseq,
                    })
                })
                .collect();
            (vanished, changed)
        } else {
            (UidSet::new(), Vec::new())
        };
        let mailbox = Selected {
            name: mailbox.to_owned(),
            uidvalidity,
            uidnext,
            highestmodseq,
            exists,
            read_only,
        };
        self.selected = Some(mailbox.clone());
        Ok(SelectResult {
            mailbox,
            vanished,
            changed,
            qresync_applied,
        })
    }

    fn require_selected(&self) -> Result<()> {
        if self.selected.is_none() {
            return Err(ImapError::NoMailboxSelected);
        }
        Ok(())
    }

    /// UIDs in the selected mailbox greater than or equal to `from`.
    pub async fn uid_search_from(&mut self, from: u32) -> Result<UidSet> {
        self.require_selected()?;
        let from = from.max(1);
        self.uid_search(&format!("UID {from}:*"))
            .await
            .map(|s| s.above(from - 1))
    }

    /// All UIDs in the selected mailbox.
    pub async fn uid_search_all(&mut self) -> Result<UidSet> {
        self.require_selected()?;
        self.uid_search("ALL").await
    }

    async fn uid_search(&mut self, criteria: &str) -> Result<UidSet> {
        let esearch = self.caps.has("ESEARCH");
        let mut cmd = Command::new("UID SEARCH");
        if esearch {
            cmd = cmd.params("RETURN (ALL)")?;
        }
        cmd = cmd.params(criteria)?;
        let done = self.run(cmd).await?.ok()?;
        self.collect_search(done)
    }

    fn collect_search(&mut self, done: Completed) -> Result<UidSet> {
        let max = self.conn.limits.max_uid_ranges;
        let mut set = UidSet::new();
        let mut rest = Vec::new();
        for u in done.untagged {
            match u {
                Untagged::Search { uids, .. } => set.union(&UidSet::from_uids(&uids), max)?,
                Untagged::ESearch { all: Some(all), .. } => set.union(&all, max)?,
                Untagged::ESearch { .. } => {}
                other => rest.push(other),
            }
        }
        self.absorb_all(rest);
        // A mailbox cannot contain more UIDs than messages: bound the result
        // by EXISTS (as updated during the search) and the hard cap.
        let exists = self.selected.as_ref().map_or(0, |s| s.exists);
        if set.len() > u64::from(exists.min(self.conn.limits.max_mailbox_messages)) {
            self.conn.broken = true;
            return Err(ImapError::Protocol(
                "SEARCH returned more UIDs than the mailbox holds",
            ));
        }
        Ok(set)
    }

    /// The limits this session enforces.
    pub fn limits(&self) -> &Limits {
        &self.conn.limits
    }

    /// UIDs of messages whose `Message-ID` header equals `message_id` (no
    /// angle brackets). Used to make APPEND replay idempotent.
    pub async fn uid_search_message_id(&mut self, message_id: &str) -> Result<UidSet> {
        self.require_selected()?;
        let value = format!("<{message_id}>");
        let mut cmd = Command::new("UID SEARCH");
        if self.caps.has("ESEARCH") {
            cmd = cmd.params("RETURN (ALL)")?;
        }
        let cmd = cmd
            .keyword("HEADER")
            .quoted("header name", b"Message-ID")?
            .quoted("message id", value.as_bytes())?;
        let done = self.run(cmd).await?.ok()?;
        self.collect_search(done)
    }

    /// Fetches header metadata for `uids` (in chunks). Responses for UIDs we
    /// did not ask for are ignored.
    pub async fn uid_fetch_headers(&mut self, uids: &UidSet) -> Result<Vec<MessageMeta>> {
        self.require_selected()?;
        let modseq = if self.condstore() { " MODSEQ" } else { "" };
        let items = format!("(UID FLAGS INTERNALDATE RFC822.SIZE{modseq} {HEADER_FIELDS})");
        let mut out = Vec::new();
        for chunk in uids.to_command_chunks(MAX_RANGES_PER_COMMAND) {
            let cmd = Command::new("UID FETCH")
                .sequence_set(&chunk)?
                .params(&items)?;
            let done = self.run(cmd).await?.ok()?;
            let mut rest = Vec::new();
            for u in done.untagged {
                match u {
                    Untagged::Fetch(f)
                        if f.uid.is_some_and(|uid| uids.contains(uid)) && f.header.is_some() =>
                    {
                        let f = *f;
                        out.push(MessageMeta {
                            uid: f.uid.unwrap_or_default(),
                            flags: flags_to_core(f.flags.as_deref().unwrap_or(&[])),
                            modseq: f.modseq,
                            internal_date: f.internal_date,
                            size: f.size,
                            header: f.header.unwrap_or_default(),
                        });
                    }
                    other => rest.push(other),
                }
            }
            self.absorb_all(rest);
        }
        Ok(out)
    }

    /// Fetches flags for `uids`, optionally only those changed since a
    /// modseq (CONDSTORE).
    pub async fn uid_fetch_flags(
        &mut self,
        uids: &UidSet,
        changed_since: Option<u64>,
    ) -> Result<Vec<FlagUpdate>> {
        self.require_selected()?;
        let changed_since = changed_since.filter(|_| self.condstore());
        let items = match changed_since {
            Some(m) => format!("(UID FLAGS) (CHANGEDSINCE {m})"),
            None if self.condstore() => "(UID FLAGS MODSEQ)".to_owned(),
            None => "(UID FLAGS)".to_owned(),
        };
        let mut out = Vec::new();
        for chunk in uids.to_command_chunks(MAX_RANGES_PER_COMMAND) {
            let cmd = Command::new("UID FETCH")
                .sequence_set(&chunk)?
                .params(&items)?;
            let done = self.run(cmd).await?.ok()?;
            let mut rest = Vec::new();
            for u in done.untagged {
                match u {
                    Untagged::Fetch(f)
                        if f.uid.is_some_and(|uid| uids.contains(uid)) && f.flags.is_some() =>
                    {
                        out.push(FlagUpdate {
                            uid: f.uid.unwrap_or_default(),
                            flags: flags_to_core(f.flags.as_deref().unwrap_or(&[])),
                            modseq: f.modseq,
                        });
                    }
                    other => rest.push(other),
                }
            }
            self.absorb_all(rest);
        }
        Ok(out)
    }

    /// Downloads one full message (`BODY.PEEK[]`, does not set `\Seen`).
    /// Returns `None` if the server has no such UID.
    pub async fn uid_fetch_body(&mut self, uid: u32) -> Result<Option<Vec<u8>>> {
        self.require_selected()?;
        if uid == 0 {
            return Err(ImapError::InvalidArgument("uid"));
        }
        let cmd = Command::new("UID FETCH")
            .number(u64::from(uid))
            .params("(UID BODY.PEEK[])")?;
        let done = self.run(cmd).await?.ok()?;
        let mut body = None;
        let mut rest = Vec::new();
        for u in done.untagged {
            match u {
                Untagged::Fetch(f) if f.uid == Some(uid) && f.body.is_some() => body = f.body,
                other => rest.push(other),
            }
        }
        self.absorb_all(rest);
        if let Some(b) = &body {
            if b.len() > self.conn.limits.max_message_bytes {
                return Err(ImapError::MessageTooLarge {
                    size: u64::try_from(b.len()).unwrap_or(u64::MAX),
                    limit: self.conn.limits.max_message_bytes,
                });
            }
        }
        Ok(body)
    }

    /// Adds or removes flags (`.SILENT`).
    pub async fn uid_store(
        &mut self,
        uids: &UidSet,
        op: StoreOp,
        flags: &MessageFlags,
    ) -> Result<()> {
        self.require_selected()?;
        let Some(list) = flag_list(*flags) else {
            return Ok(());
        };
        let verb = match op {
            StoreOp::Add => "+FLAGS.SILENT",
            StoreOp::Remove => "-FLAGS.SILENT",
        };
        for chunk in uids.to_command_chunks(MAX_RANGES_PER_COMMAND) {
            let cmd = Command::new("UID STORE")
                .sequence_set(&chunk)?
                .params(&format!("{verb} {list}"))?;
            let done = self.run(cmd).await?.ok()?;
            self.absorb_all(done.untagged);
        }
        Ok(())
    }

    /// `UID COPY` to `destination`.
    pub async fn uid_copy(&mut self, uids: &UidSet, destination: &str) -> Result<()> {
        self.require_selected()?;
        for chunk in uids.to_command_chunks(MAX_RANGES_PER_COMMAND) {
            let cmd = Command::new("UID COPY")
                .sequence_set(&chunk)?
                .astring("mailbox", destination.as_bytes())?;
            let done = self.run(cmd).await?.ok()?;
            self.absorb_all(done.untagged);
        }
        Ok(())
    }

    /// `UID EXPUNGE` of exactly these UIDs (requires UIDPLUS).
    pub async fn uid_expunge(&mut self, uids: &UidSet) -> Result<()> {
        self.require_selected()?;
        if !self.caps.has("UIDPLUS") {
            return Err(ImapError::MissingCapability("UIDPLUS"));
        }
        for chunk in uids.to_command_chunks(MAX_RANGES_PER_COMMAND) {
            let cmd = Command::new("UID EXPUNGE").sequence_set(&chunk)?;
            let done = self.run(cmd).await?.ok()?;
            self.absorb_all(done.untagged);
        }
        Ok(())
    }

    /// Moves messages, using `MOVE` when available, else COPY + `\Deleted`
    /// (+ `UID EXPUNGE` with UIDPLUS). Never issues a mailbox-wide EXPUNGE.
    pub async fn uid_move(&mut self, uids: &UidSet, destination: &str) -> Result<MoveOutcome> {
        self.require_selected()?;
        if self.caps.has("MOVE") {
            for chunk in uids.to_command_chunks(MAX_RANGES_PER_COMMAND) {
                let cmd = Command::new("UID MOVE")
                    .sequence_set(&chunk)?
                    .astring("mailbox", destination.as_bytes())?;
                let done = self.run(cmd).await?.ok()?;
                self.absorb_all(done.untagged);
            }
            return Ok(MoveOutcome::Moved);
        }
        self.uid_copy(uids, destination).await?;
        let deleted = MessageFlags {
            deleted: true,
            ..MessageFlags::default()
        };
        self.uid_store(uids, StoreOp::Add, &deleted).await?;
        if self.caps.has("UIDPLUS") {
            self.uid_expunge(uids).await?;
            Ok(MoveOutcome::CopiedAndExpunged)
        } else {
            Ok(MoveOutcome::CopiedAndFlagged)
        }
    }

    /// Uploads a message. Returns `(uidvalidity, uid)` when the server
    /// reports `APPENDUID` (UIDPLUS).
    pub async fn append(
        &mut self,
        mailbox: &str,
        flags: &MessageFlags,
        message: Vec<u8>,
    ) -> Result<Option<(u32, u32)>> {
        if message.len() > self.conn.limits.max_message_bytes {
            return Err(ImapError::MessageTooLarge {
                size: u64::try_from(message.len()).unwrap_or(u64::MAX),
                limit: self.conn.limits.max_message_bytes,
            });
        }
        let mut cmd = Command::new("APPEND").astring("mailbox", mailbox.as_bytes())?;
        if let Some(list) = flag_list(*flags) {
            cmd = cmd.params(&list)?;
        }
        let cmd = cmd.literal("message", message)?;
        let done = self.run(cmd).await?.ok()?;
        let appended = match &done.status.code {
            Some(Code::AppendUid { uidvalidity, uids }) => {
                uids.ranges().first().map(|&(lo, _)| (*uidvalidity, lo))
            }
            _ => None,
        };
        self.absorb_all(done.untagged);
        Ok(appended)
    }

    /// IDLE until the server reports a change, `max_wait` elapses (capped at
    /// the configured IDLE timeout), or `stop` completes.
    pub async fn idle<F: Future<Output = ()>>(
        &mut self,
        max_wait: Duration,
        stop: F,
    ) -> Result<IdleOutcome> {
        self.require_selected()?;
        if !self.caps.has("IDLE") {
            return Err(ImapError::MissingCapability("IDLE"));
        }
        self.conn.check_usable()?;
        let deadline = self.conn.deadline();
        let tag = self.conn.tag();
        let mut line = tag.clone();
        line.extend_from_slice(b" IDLE\r\n");
        self.conn.write(&line, deadline).await?;

        let mut pre = Vec::new();
        self.conn
            .await_continuation(&tag, deadline, &mut pre)
            .await?;
        self.absorb_all(pre);

        let wait = max_wait.min(self.conn.timeouts.idle);
        let io = wait + self.conn.timeouts.io;
        let sleep = tokio::time::sleep(wait);
        tokio::pin!(sleep);
        tokio::pin!(stop);
        let mut stopped = false;
        let before = self.events.len();
        loop {
            let limits = self.conn.limits;
            tokio::select! {
                r = self.conn.framer.read_response(&mut self.conn.stream, &limits, io) => {
                    let resp = r.and_then(|b| parse_response(&b, &limits));
                    match self.conn.guard(resp)? {
                        Response::Untagged(Untagged::Status(s)) if s.status == Status::Bye => {
                            self.conn.broken = true;
                            return Err(ImapError::Bye(s.text));
                        }
                        Response::Untagged(u) => {
                            self.absorb(u);
                            if self.events.len() != before || self.events_overflowed {
                                break;
                            }
                        }
                        _ => {
                            self.conn.broken = true;
                            return Err(ImapError::Protocol("unexpected response during IDLE"));
                        }
                    }
                }
                () = &mut sleep => break,
                () = &mut stop => { stopped = true; break; }
            }
        }

        let deadline = self.conn.deadline();
        self.conn.write(b"DONE\r\n", deadline).await?;
        let done = self.conn.collect(&tag, deadline, Vec::new()).await?.ok()?;
        self.absorb_all(done.untagged);
        let (events, _) = self.take_events();
        Ok(IdleOutcome { events, stopped })
    }

    /// `CREATE` a mailbox (wire name, e.g. from [`crate::codec::mutf7::encode`]).
    pub async fn create_mailbox(&mut self, mailbox: &str) -> Result<()> {
        let cmd = Command::new("CREATE").astring("mailbox", mailbox.as_bytes())?;
        let done = self.run(cmd).await?.ok()?;
        self.absorb_all(done.untagged);
        Ok(())
    }

    /// `SUBSCRIBE` to a mailbox (RFC 3501 6.3.6), so clients that show only
    /// subscribed folders see it too.
    pub async fn subscribe(&mut self, mailbox: &str) -> Result<()> {
        let cmd = Command::new("SUBSCRIBE").astring("mailbox", mailbox.as_bytes())?;
        let done = self.run(cmd).await?.ok()?;
        self.absorb_all(done.untagged);
        Ok(())
    }

    /// `UNSUBSCRIBE` from a mailbox (`DELETE` does not remove the
    /// subscription, RFC 3501 6.3.4).
    pub async fn unsubscribe(&mut self, mailbox: &str) -> Result<()> {
        let cmd = Command::new("UNSUBSCRIBE").astring("mailbox", mailbox.as_bytes())?;
        let done = self.run(cmd).await?.ok()?;
        self.absorb_all(done.untagged);
        Ok(())
    }

    /// Messages in a mailbox right now, read-only: `EXAMINE` (never marks
    /// anything `\Seen`) and its `EXISTS`. Leaves the mailbox examined.
    pub async fn message_count_of(&mut self, mailbox: &str) -> Result<u32> {
        Ok(self.examine(mailbox).await?.mailbox.exists)
    }

    /// `DELETE` a mailbox. Refuses `INBOX` (which IMAP servers either reject
    /// or treat specially); callers confirm destructive actions in the UI.
    ///
    /// Deleting the *selected* mailbox makes some servers (Dovecot) send
    /// `BYE` and drop the session, so it is deselected first: with
    /// `UNSELECT` (RFC 3691) when available, else by `EXAMINE INBOX`
    /// (selecting another mailbox closes the current one **without**
    /// expunging, RFC 3501 6.3.1). `CLOSE` is never used for this: it would
    /// silently expunge every `\Deleted` message (ADR-0018).
    pub async fn delete_mailbox(&mut self, mailbox: &str) -> Result<()> {
        if mailbox.eq_ignore_ascii_case("INBOX") {
            return Err(ImapError::InvalidArgument("cannot delete INBOX"));
        }
        if self.selected.as_ref().is_some_and(|s| s.name == mailbox) {
            if self.caps.has("UNSELECT") {
                let done = self.run(Command::new("UNSELECT")).await?.ok()?;
                self.absorb_all(done.untagged);
                self.selected = None;
            } else {
                self.examine("INBOX").await?;
            }
        }
        let cmd = Command::new("DELETE").astring("mailbox", mailbox.as_bytes())?;
        let done = self.run(cmd).await?.ok()?;
        self.absorb_all(done.untagged);
        Ok(())
    }

    /// `LOGOUT` (best effort; the connection is closed either way).
    pub async fn logout(mut self) -> Result<()> {
        let r = self.run(Command::new("LOGOUT")).await;
        let _ = self.conn.stream.shutdown().await;
        match r {
            Ok(_) | Err(ImapError::Bye(_) | ImapError::ConnectionClosed) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

fn special_use_name(lower: &str) -> String {
    match lower {
        "\\all" => "\\All",
        "\\archive" => "\\Archive",
        "\\drafts" => "\\Drafts",
        "\\flagged" => "\\Flagged",
        "\\junk" => "\\Junk",
        "\\sent" => "\\Sent",
        _ => "\\Trash",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mailbox_names_are_validated() {
        assert_eq!(valid_mailbox_name(b"inbox").as_deref(), Some("INBOX"));
        assert_eq!(
            valid_mailbox_name(b"Sent Items").as_deref(),
            Some("Sent Items")
        );
        assert_eq!(valid_mailbox_name(b"a\r\nb"), None);
        assert_eq!(valid_mailbox_name(b"a\tb"), None);
        assert_eq!(valid_mailbox_name(b"\xff"), None);
        assert_eq!(valid_mailbox_name(b""), None);
    }

    #[test]
    fn flag_mapping() {
        let f = flags_to_core(&[Flag::Seen, Flag::Keyword("x".into()), Flag::Forwarded]);
        assert!(f.seen && f.forwarded && !f.deleted);
        assert_eq!(flag_list(f).as_deref(), Some("(\\Seen $Forwarded)"));
        assert_eq!(flag_list(MessageFlags::default()), None);
    }
}
