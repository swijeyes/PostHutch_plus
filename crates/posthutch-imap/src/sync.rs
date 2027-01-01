//! Mailbox discovery, header sync (QRESYNC / CONDSTORE / full), on-demand
//! body download, and the account-level run with reconnect + backoff.
//!
//! Crash/interrupt safety: message rows are upserted idempotently by
//! `(mailbox, uid)`, new mail is fetched in ascending UID batches,
//! `UIDVALIDITY` is checkpointed immediately after invalidation, and
//! `HIGHESTMODSEQ`/`UIDNEXT` are written only after a mailbox finished
//! syncing. An interrupted sync therefore keeps already-cached headers and
//! resumes without wiping, skipping, or duplicating messages.
//!
//! On a `UIDVALIDITY` change only that mailbox's cache is invalidated.

use std::time::Duration;

use posthutch_auth::Credential;
use posthutch_mime::ParseOptions;
use posthutch_store::{MailboxRow, NewMessage, Store, SyncState};

use crate::codec::uidset::UidSet;
use crate::error::{ImapError, Result};
use crate::queue::{self, ReplayReport};
use crate::session::{Client, MailboxInfo, MessageMeta, QresyncParams, ServerConfig, Session};

/// Messages fetched per header batch.
pub const HEADER_BATCH: u32 = 100;

/// What one mailbox sync did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub new_messages: usize,
    pub flag_updates: usize,
    pub removed: usize,
    /// The cache was dropped because `UIDVALIDITY` changed.
    pub invalidated: bool,
    /// QRESYNC delta sync was used.
    pub used_qresync: bool,
}

/// Connects and authenticates.
pub async fn connect(cfg: &ServerConfig, cred: &Credential) -> Result<Session> {
    Client::connect(cfg).await?.authenticate(cred).await
}

/// LISTs the server and mirrors the mailbox set into the store (adding,
/// updating, and removing). Returns the server's mailboxes with their rows.
pub async fn sync_mailbox_list(
    session: &mut Session,
    store: &mut Store,
    account_id: i64,
) -> Result<Vec<(MailboxRow, MailboxInfo)>> {
    let infos = session.list().await?;
    let mut out = Vec::with_capacity(infos.len());
    for info in infos {
        let delim = info.delimiter.map(String::from);
        let id = store.upsert_mailbox(
            account_id,
            &info.name,
            Some(&info.display_name),
            delim.as_deref(),
            info.special_use.as_deref(),
        )?;
        if let Some(row) = store.mailbox(id)? {
            out.push((row, info));
        }
    }
    for row in store.mailboxes(account_id)? {
        if !out.iter().any(|(r, _)| r.id == row.id) {
            store.remove_mailbox(row.id)?;
        }
    }
    Ok(out)
}

/// Parses and stores a batch of fetched headers in a single transaction.
/// Unparseable or oversized headers still produce a row so the UID is tracked
/// and not refetched forever.
fn store_metas(
    store: &mut Store,
    mailbox_id: i64,
    metas: &[MessageMeta],
    max_header: usize,
) -> Result<usize> {
    let parsed: Vec<(posthutch_core::Envelope, String)> = metas
        .iter()
        .map(|meta| parse_meta(meta, max_header))
        .collect();
    let batch_msgs: Vec<NewMessage<'_>> = metas
        .iter()
        .zip(&parsed)
        .map(|(meta, (envelope, recipients))| {
            let from = envelope.from.first();
            NewMessage {
                mailbox_id,
                uid: Some(i64::from(meta.uid)),
                message_id: envelope.message_id.as_deref(),
                in_reply_to: envelope.in_reply_to.as_deref(),
                thread_key: None,
                references: envelope.references.clone(),
                subject: envelope.subject.as_deref(),
                from_name: from.and_then(|a| a.name.as_deref()),
                from_addr: from.map(|a| a.address.as_str()),
                date: envelope.date.or(meta.internal_date),
                flags: meta.flags,
                body: None,
                recipients_fts: Some(recipients.as_str()),
                body_fts: None,
                size: meta.size.map(i64::from),
                modseq: meta.modseq.and_then(|m| i64::try_from(m).ok()),
                internal_date: meta.internal_date,
                // Header-only heuristic: multipart/mixed, multipart/related,
                // multipart/signed, multipart/report or Content-Disposition: attachment.
                has_attachments: header_has_attachments(&meta.header),
            }
        })
        .collect();
    Ok(store.upsert_messages(&batch_msgs)?)
}

/// Parses a fetched header block into its envelope and flattened recipients
/// string. Unparseable or oversized headers return defaults so the UID is
/// still tracked and not refetched forever.
fn parse_meta(meta: &MessageMeta, max_header: usize) -> (posthutch_core::Envelope, String) {
    let envelope = if meta.header.len() > max_header {
        // Oversized (hostile) header block: keep the row so the UID is
        // tracked, but do not parse it.
        posthutch_core::Envelope::default()
    } else {
        let mut header = meta.header.clone();
        if !header.ends_with(b"\r\n\r\n") && !header.ends_with(b"\n\n") {
            header.extend_from_slice(b"\r\n");
        }
        posthutch_mime::parse(&header, &ParseOptions::default())
            .map(|p| p.envelope)
            .unwrap_or_default()
    };
    let recipients = envelope
        .to
        .iter()
        .chain(envelope.cc.iter())
        .map(|a| a.address.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    (envelope, recipients)
}

/// Whether a raw header block indicates the message likely carries
/// attachments (bounded scan; header text is server data).
fn header_has_attachments(header: &[u8]) -> bool {
    let head = header.get(..header.len().min(64 * 1024)).unwrap_or(&[]);
    let text = String::from_utf8_lossy(head).to_ascii_lowercase();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("content-type:") {
            let v = v.trim_start();
            if v.starts_with("multipart/mixed")
                || v.starts_with("multipart/related")
                || v.starts_with("multipart/signed")
                || v.starts_with("multipart/report")
            {
                return true;
            }
        } else if let Some(v) = line.strip_prefix("content-disposition:") {
            if v.trim_start().starts_with("attachment") {
                return true;
            }
        }
    }
    false
}

/// Synchronises one mailbox's headers and flags.
pub async fn sync_mailbox(
    session: &mut Session,
    store: &mut Store,
    mailbox_id: i64,
) -> Result<SyncReport> {
    let row = store
        .mailbox(mailbox_id)?
        .ok_or(ImapError::InvalidArgument("mailbox id"))?;
    let mut report = SyncReport::default();

    let qresync = match (row.sync.uidvalidity, row.sync.highestmodseq) {
        (Some(uidvalidity), Some(modseq)) if session.qresync_enabled() => Some(QresyncParams {
            uidvalidity,
            modseq,
        }),
        _ => None,
    };
    let sel = session.select(&row.name, qresync).await?;
    let server_uv = sel.mailbox.uidvalidity;

    let mut have_cache = row.sync.uidvalidity.is_some();
    if row.sync.uidvalidity != Some(server_uv) {
        // Unknown or changed UIDVALIDITY: cached UIDs are meaningless.
        let dropped = store.invalidate_mailbox(mailbox_id)?;
        store.set_sync_state(
            mailbox_id,
            &SyncState {
                uidvalidity: Some(server_uv),
                highestmodseq: None,
                uidnext: None,
            },
        )?;
        report.invalidated = row.sync.uidvalidity.is_some() || dropped > 0;
        have_cache = false;
    }

    let local_max = store.max_uid(mailbox_id)?;
    let new = if have_cache && sel.qresync_applied {
        // QRESYNC delta: VANISHED + changed flags came with SELECT.
        report.used_qresync = true;
        for &(lo, hi) in sel.vanished.ranges() {
            report.removed += store.delete_uid_range(mailbox_id, lo, hi)?;
        }
        let updates: Vec<_> = sel
            .changed
            .iter()
            .map(|u| (u.uid, u.flags, u.modseq))
            .collect();
        report.flag_updates += store.update_flags_batch(mailbox_id, &updates)?;
        let floor = store.max_uid(mailbox_id)?.unwrap_or(0);
        session.uid_search_from(floor.saturating_add(1)).await?
    } else {
        // Full reconciliation: flags (CHANGEDSINCE when possible), then the
        // complete UID set, which yields both expunged and missing messages
        // (including ones a failed offline action removed only locally).
        if let (true, Some(local_max)) = (have_cache, local_max) {
            let known = UidSet::range(1, local_max);
            let since = row.sync.highestmodseq.filter(|_| session.condstore());
            let fetched = session.uid_fetch_flags(&known, since).await?;
            let updates: Vec<_> = fetched.iter().map(|u| (u.uid, u.flags, u.modseq)).collect();
            report.flag_updates += store.update_flags_batch(mailbox_id, &updates)?;
        }
        // Bounded by EXISTS inside the session (hostile ranges rejected).
        let server = session.uid_search_all().await?;
        let local = store.uids(mailbox_id)?;
        for uid in local.iter().copied().filter(|&u| !server.contains(u)) {
            report.removed += store.delete_uid_range(mailbox_id, uid, uid)?;
        }
        server.minus_sorted(&local)
    };

    // Missing/new messages, ascending, in bounded batches.
    let max_header = session.limits().max_header_bytes;
    for batch in new.batches(HEADER_BATCH) {
        let metas = session.uid_fetch_headers(&batch).await?;
        report.new_messages += store_metas(store, mailbox_id, &metas, max_header)?;
    }

    store.set_sync_state(
        mailbox_id,
        &SyncState {
            uidvalidity: Some(server_uv),
            highestmodseq: sel.mailbox.highestmodseq,
            uidnext: sel.mailbox.uidnext,
        },
    )?;
    Ok(report)
}

/// Ensures `row`'s mailbox is selected with a matching `UIDVALIDITY`.
pub(crate) async fn ensure_selected(
    session: &mut Session,
    name: &str,
    uidvalidity: Option<u32>,
) -> Result<u32> {
    let current = session
        .selected()
        .filter(|s| s.name == name && !s.read_only)
        .map(|s| s.uidvalidity);
    let uv = match current {
        Some(uv) => uv,
        None => session.select(name, None).await?.mailbox.uidvalidity,
    };
    if let Some(expected) = uidvalidity {
        if expected != uv {
            return Err(ImapError::UidValidityChanged);
        }
    }
    Ok(uv)
}

/// Downloads (if needed) and stores a message body, returning the raw bytes.
pub async fn fetch_body(
    session: &mut Session,
    store: &mut Store,
    message_id: i64,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    if let Some(body) = store.load_body(message_id)? {
        return Ok(body);
    }
    let (mailbox_id, uid, size) = store
        .message_location(message_id)?
        .ok_or(ImapError::InvalidArgument("message id"))?;
    let uid = uid.ok_or(ImapError::InvalidArgument("message has no UID"))?;
    if usize::try_from(size).map_or(true, |s| s > max_bytes) {
        return Err(ImapError::MessageTooLarge {
            size: u64::try_from(size).unwrap_or(0),
            limit: max_bytes,
        });
    }
    let row = store
        .mailbox(mailbox_id)?
        .ok_or(ImapError::InvalidArgument("mailbox id"))?;
    ensure_selected(session, &row.name, row.sync.uidvalidity).await?;
    let body = session
        .uid_fetch_body(uid)
        .await?
        .ok_or(ImapError::CommandFailed {
            status: "NO",
            text: String::from("message no longer exists on the server"),
        })?;
    if body.len() > max_bytes {
        return Err(ImapError::MessageTooLarge {
            size: u64::try_from(body.len()).unwrap_or(u64::MAX),
            limit: max_bytes,
        });
    }
    let parsed = posthutch_mime::parse(&body, &ParseOptions::default()).ok();
    let text = parsed.as_ref().and_then(|p| p.text_body.as_deref());
    store.set_body(message_id, &body, text)?;
    if let Some(p) = &parsed {
        let has_att = p
            .attachments
            .iter()
            .any(|a| !a.is_inline || a.filename.is_some());
        let _ = store.set_has_attachments(message_id, has_att);
    }
    Ok(body)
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
        // Jitter source: sub-second clock noise (not security-relevant; it
        // only de-synchronises reconnect storms).
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let factor = 0.5 + f64::from(nanos % 1000) / 1000.0;
        exp.mul_f64(factor).min(self.max_delay)
    }
}

/// Outcome of one account sync.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountReport {
    pub replay: ReplayReport,
    pub mailboxes: usize,
    pub totals: SyncReport,
    /// Mailboxes the server refused to open (name, sanitised reason).
    pub failed_mailboxes: Vec<(String, String)>,
    /// Connection attempts used.
    pub attempts: u32,
}

/// One full pass: connect, replay queued actions, list, sync every
/// selectable mailbox, logout.
pub async fn sync_account(
    cfg: &ServerConfig,
    cred: &Credential,
    store: &mut Store,
    account_id: i64,
) -> Result<AccountReport> {
    let mut session = connect(cfg, cred).await?;
    let mut report = AccountReport {
        replay: queue::replay(&mut session, store, account_id).await?,
        ..AccountReport::default()
    };
    let boxes = sync_mailbox_list(&mut session, store, account_id).await?;
    for (row, info) in boxes {
        if !info.selectable {
            continue;
        }
        match sync_mailbox(&mut session, store, row.id).await {
            Ok(r) => {
                report.mailboxes += 1;
                report.totals.new_messages += r.new_messages;
                report.totals.flag_updates += r.flag_updates;
                report.totals.removed += r.removed;
                report.totals.invalidated |= r.invalidated;
                report.totals.used_qresync |= r.used_qresync;
            }
            Err(ImapError::CommandFailed { text, .. }) => {
                report.failed_mailboxes.push((row.name, text));
            }
            Err(e) => return Err(e),
        }
    }
    session.logout().await?;
    Ok(report)
}

/// [`sync_account`] with reconnect on transient (network) errors, using
/// exponential backoff with jitter. Non-transient errors (TLS/certificate,
/// auth, protocol violations, limits) fail immediately.
pub async fn sync_account_with_retry(
    cfg: &ServerConfig,
    cred: &Credential,
    store: &mut Store,
    account_id: i64,
    policy: RetryPolicy,
) -> Result<AccountReport> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match sync_account(cfg, cred, store, account_id).await {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_is_capped() {
        let p = RetryPolicy {
            max_attempts: 10,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(1),
        };
        assert!(p.delay(1) <= Duration::from_millis(150));
        assert!(p.delay(1) >= Duration::from_millis(50));
        assert!(p.delay(30) <= Duration::from_secs(1));
    }
}
