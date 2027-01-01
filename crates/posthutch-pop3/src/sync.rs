//! POP3 download with UIDL tracking and the retention policy (plan 6.2).
//!
//! Crash/restart safety:
//! - A message row and its UIDL are committed in **one** SQLite transaction
//!   ([`Store::insert_pop3_message`]), so after any crash a UIDL is either
//!   known (and never downloaded again) or not (and downloaded once).
//! - Nothing is deleted from the server unless its full body is durably
//!   stored locally (or the user deleted it locally), and deletions are only
//!   recorded after the server confirmed `QUIT`. An interrupted session
//!   deletes nothing (RFC 1939: `DELE` takes effect only in UPDATE state).
//! - Messages over the size limit are stored header-only (`TOP n 0`) and
//!   are never deleted by retention.

use std::collections::HashSet;
use std::time::Duration;

use posthutch_auth::Credential;
use posthutch_mime::ParseOptions;
use posthutch_store::{NewMessage, Store};

use crate::error::{Pop3Error, Result};
use crate::session::{Client, ServerConfig, Session};

/// Seconds per day.
const DAY: i64 = 86_400;

/// What to do with downloaded messages on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retention {
    /// Delete from the server as soon as the message is stored locally.
    DeleteImmediately,
    /// Delete from the server this many days after the first download.
    DeleteAfterDays(u32),
    /// Never delete from the server.
    Never,
}

impl Default for Retention {
    /// Leave mail on the server for 14 days (plan 6.2: prevents accidental
    /// data loss).
    fn default() -> Self {
        Retention::DeleteAfterDays(14)
    }
}

/// Outcome of one POP3 account sync.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchReport {
    /// Messages on the server.
    pub server_count: usize,
    /// Newly downloaded (full body).
    pub downloaded: usize,
    /// Newly listed header-only because they exceed the size limit.
    pub header_only: usize,
    /// Already known (skipped).
    pub already_known: usize,
    /// Deleted from the server (confirmed by `QUIT`).
    pub deleted_on_server: usize,
    /// Connection attempts used.
    pub attempts: u32,
}

/// Connects and authenticates.
pub async fn connect(cfg: &ServerConfig, cred: &Credential) -> Result<Session> {
    Client::connect(cfg).await?.authenticate(cred).await
}

/// Builds the store row for a downloaded (or header-only) message.
fn new_message<'a>(
    inbox: i64,
    raw: &'a [u8],
    parsed: Option<&'a posthutch_mime::ParsedMessage>,
    recipients: &'a str,
    size: u64,
    full: bool,
) -> NewMessage<'a> {
    let envelope = parsed.map(|p| &p.envelope);
    let from = envelope.and_then(|e| e.from.first());
    NewMessage {
        mailbox_id: inbox,
        uid: None,
        message_id: envelope.and_then(|e| e.message_id.as_deref()),
        in_reply_to: envelope.and_then(|e| e.in_reply_to.as_deref()),
        thread_key: None,
        references: envelope.map(|e| e.references.clone()).unwrap_or_default(),
        subject: envelope.and_then(|e| e.subject.as_deref()),
        from_name: from.and_then(|a| a.name.as_deref()),
        from_addr: from.map(|a| a.address.as_str()),
        date: envelope.and_then(|e| e.date),
        flags: posthutch_core::MessageFlags::default(),
        body: full.then_some(raw),
        recipients_fts: Some(recipients),
        body_fts: if full {
            parsed.and_then(|p| p.text_body.as_deref())
        } else {
            None
        },
        size: Some(i64::try_from(size).unwrap_or(i64::MAX)),
        modseq: None,
        internal_date: None,
        has_attachments: parsed.is_some_and(|p| p.attachments.iter().any(|a| !a.is_inline)),
    }
}

fn recipients_of(parsed: Option<&posthutch_mime::ParsedMessage>) -> String {
    parsed
        .map(|p| {
            p.envelope
                .to
                .iter()
                .chain(p.envelope.cc.iter())
                .map(|a| a.address.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

/// Whether retention allows deleting a message first seen at `first_seen`.
fn due_for_deletion(retention: Retention, first_seen: i64, now: i64) -> bool {
    match retention {
        Retention::Never => false,
        Retention::DeleteImmediately => true,
        Retention::DeleteAfterDays(days) => {
            now.saturating_sub(first_seen) >= i64::from(days).saturating_mul(DAY)
        }
    }
}

/// Downloads new messages into the account's local INBOX and applies the
/// retention policy, on an authenticated session. Consumes the session
/// (ends with `QUIT`, which commits deletions).
pub async fn fetch_new(
    mut session: Session,
    store: &mut Store,
    account_id: i64,
    retention: Retention,
    now: i64,
) -> Result<FetchReport> {
    let folders = store.ensure_local_folders(account_id)?;
    let inbox = *folders
        .first()
        .ok_or(Pop3Error::Protocol("no local INBOX"))?;
    let entries = session.entries().await?;
    let mut report = FetchReport {
        server_count: entries.len(),
        ..FetchReport::default()
    };
    let known = store.pop3_uidls(account_id)?;
    let max = session.limits().max_message_bytes;

    for e in &entries {
        if known.contains_key(&e.uidl) {
            report.already_known += 1;
            continue;
        }
        let too_large = usize::try_from(e.size).map_or(true, |s| s > max);
        let (raw, full) = if too_large {
            (session.top(e.msgno, 0).await?, false)
        } else {
            // If LIST under-reported the size, RETR fails with
            // MessageTooLarge and the (now unusable) session is abandoned.
            (session.retr(e.msgno, max).await?, true)
        };
        let parsed = posthutch_mime::parse(&raw, &ParseOptions::default()).ok();
        let recipients = recipients_of(parsed.as_ref());
        let msg = new_message(inbox, &raw, parsed.as_ref(), &recipients, e.size, full);
        let (_, inserted) = store.insert_pop3_message(account_id, &e.uidl, &msg, now)?;
        if inserted {
            if full {
                report.downloaded += 1;
            } else {
                report.header_only += 1;
            }
        }
    }

    let present: Vec<&str> = entries.iter().map(|e| e.uidl.as_str()).collect();
    store.pop3_set_presence(account_id, &present)?;

    // Retention: only messages whose body is stored (or that the user
    // deleted locally) are ever deleted from the server.
    let known = store.pop3_uidls(account_id)?;
    let mut deleting: Vec<&str> = Vec::new();
    for e in &entries {
        let Some(k) = known.get(&e.uidl) else {
            continue;
        };
        let safe = match k.message_id {
            Some(id) => store.has_body(id)?,
            None => true, // deleted locally by the user
        };
        if safe && due_for_deletion(retention, k.first_seen, now) {
            session.dele(e.msgno).await?;
            deleting.push(e.uidl.as_str());
        }
    }
    session.quit().await?;
    if !deleting.is_empty() {
        store.pop3_mark_deleted(account_id, &deleting)?;
    }
    report.deleted_on_server = deleting.len();
    Ok(report)
}

/// Retry policy for [`sync_account_with_retry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            base_delay: Duration::from_secs(2),
            max_delay: Duration::from_secs(300),
        }
    }
}

impl RetryPolicy {
    /// Exponential backoff with ±50% jitter for attempt `n` (1-based).
    #[must_use]
    pub fn delay(&self, attempt: u32) -> Duration {
        let exp = self
            .base_delay
            .saturating_mul(1u32 << attempt.saturating_sub(1).min(16))
            .min(self.max_delay);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let factor = 0.5 + f64::from(nanos % 1000) / 1000.0;
        exp.mul_f64(factor).min(self.max_delay)
    }
}

/// One full pass: connect, authenticate, download, retention, `QUIT`.
pub async fn sync_account(
    cfg: &ServerConfig,
    cred: &Credential,
    store: &mut Store,
    account_id: i64,
    retention: Retention,
    now: i64,
) -> Result<FetchReport> {
    let session = connect(cfg, cred).await?;
    fetch_new(session, store, account_id, retention, now).await
}

/// [`sync_account`] with reconnect on transient (network) errors.
/// Non-transient errors (TLS, auth, protocol violations, limits) fail
/// immediately.
pub async fn sync_account_with_retry(
    cfg: &ServerConfig,
    cred: &Credential,
    store: &mut Store,
    account_id: i64,
    retention: Retention,
    now: i64,
    policy: RetryPolicy,
) -> Result<FetchReport> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match sync_account(cfg, cred, store, account_id, retention, now).await {
            Ok(mut r) => {
                r.attempts = attempt;
                return Ok(r);
            }
            Err(e) if e.is_transient() && attempt < policy.max_attempts => {
                tokio::time::sleep(policy.delay(attempt)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Downloads the full body of a message that was stored header-only
/// (oversized), with an explicit, larger cap chosen by the user.
pub async fn fetch_full_body(
    cfg: &ServerConfig,
    cred: &Credential,
    store: &mut Store,
    account_id: i64,
    message_id: i64,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    if let Some(body) = store.load_body(message_id)? {
        return Ok(body);
    }
    let uidl = store
        .pop3_uidls(account_id)?
        .into_values()
        .find(|k| k.message_id == Some(message_id))
        .map(|k| k.uidl)
        .ok_or(Pop3Error::InvalidArgument("message id"))?;
    let mut cfg = cfg.clone();
    cfg.limits.max_message_bytes = max_bytes;
    let mut session = connect(&cfg, cred).await?;
    let entry = session
        .entries()
        .await?
        .into_iter()
        .find(|e| e.uidl == uidl)
        .ok_or_else(|| Pop3Error::CommandFailed("message no longer on the server".into()))?;
    let raw = session.retr(entry.msgno, max_bytes).await?;
    session.quit().await?;
    let text = posthutch_mime::parse(&raw, &ParseOptions::default())
        .ok()
        .and_then(|p| p.text_body);
    store.set_body(message_id, &raw, text.as_deref())?;
    Ok(raw)
}

/// UIDLs for which the account has a local record (test/diagnostic helper).
pub fn known_uidls(store: &Store, account_id: i64) -> Result<HashSet<String>> {
    Ok(store.pop3_uidls(account_id)?.into_keys().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_rules() {
        let day = DAY;
        assert!(!due_for_deletion(Retention::Never, 0, i64::MAX));
        assert!(due_for_deletion(Retention::DeleteImmediately, 100, 100));
        let r = Retention::default();
        assert_eq!(r, Retention::DeleteAfterDays(14));
        assert!(!due_for_deletion(r, 0, 14 * day - 1));
        assert!(due_for_deletion(r, 0, 14 * day));
        // Clock going backwards never deletes.
        assert!(!due_for_deletion(r, 1000, 0));
    }
}
