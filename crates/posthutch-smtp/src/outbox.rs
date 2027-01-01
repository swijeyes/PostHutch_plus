//! The outbox: persist first, then submit, then file the Sent copy.
//!
//! - [`queue_message`] stores the composed message in `posthutch-store`
//!   before anything touches the network.
//! - [`process_outbox`] submits due messages. Each attempt is recorded
//!   (`sending`) before it starts. On acceptance, the row is marked `sent`
//!   **and** the Sent copy is recorded in the same transaction
//!   ([`Store::outbox_complete`]), so a crash or retry can never file a
//!   second copy: an IMAP copy is a queued `APPEND` that first looks the
//!   `Message-ID` up (also catching providers that file their own copy); a
//!   POP3 copy goes into the local Sent folder, de-duplicated by
//!   `Message-ID`.
//! - Transient failures (network, 4xx) are retried with exponential backoff
//!   and jitter; permanent message faults (5xx, refused recipients, too
//!   large) park the row as `failed` for the UI; account faults (TLS, auth)
//!   leave rows queued and stop the run.
//! - A row found in `sending` state was interrupted by a crash with an
//!   unknown outcome; it is retried with the same `Message-ID`
//!   (at-least-once, ADR-0026), and its Sent copy is still filed once.

use posthutch_auth::Credential;
use posthutch_core::{Action, MessageFlags};
use posthutch_mime::ParseOptions;
use posthutch_store::{BlobId, NewMessage, NewOutboxMessage, OutboxRow, SentCopy, Store};

use crate::compose::Composed;
use crate::error::{Result, SmtpError};
use crate::session::{Client, ServerConfig, Session};

/// Where the Sent copy of a submitted message goes (per account).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SentCopyPolicy {
    /// The provider files its own copy (e.g. Gmail): do nothing.
    ProviderSaves,
    /// Queue an IMAP `APPEND` to this mailbox (wire name).
    ImapAppend { mailbox: String },
    /// Store in the account's local `Sent` folder (POP3 accounts).
    LocalFolder,
}

/// Retry policy for the outbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutboxPolicy {
    /// Attempts after which a row is parked as failed.
    pub max_attempts: i64,
    /// First retry delay, in seconds (doubles per attempt).
    pub base_delay_secs: i64,
    /// Cap on the retry delay, in seconds.
    pub max_delay_secs: i64,
}

impl Default for OutboxPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 8,
            base_delay_secs: 60,
            max_delay_secs: 6 * 3600,
        }
    }
}

impl OutboxPolicy {
    /// Backoff for the given (1-based) attempt, with ±25% jitter.
    #[must_use]
    pub fn delay_secs(&self, attempt: i64) -> i64 {
        let shift = u32::try_from(attempt.saturating_sub(1).clamp(0, 20)).unwrap_or(20);
        let exp = self
            .base_delay_secs
            .saturating_mul(1i64 << shift)
            .min(self.max_delay_secs);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let jitter = i64::from(nanos % 500) - 250; // per-mille, ±25%
        (exp + exp.saturating_mul(jitter) / 1000).clamp(1, self.max_delay_secs.max(1))
    }
}

/// What one outbox run did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutboxReport {
    pub sent: usize,
    pub retry_later: usize,
    pub failed: usize,
}

/// Persists a composed message in the outbox (before any send attempt).
/// Idempotent per `Message-ID`.
pub fn queue_message(
    store: &mut Store,
    account_id: i64,
    composed: &Composed,
    now: i64,
) -> Result<i64> {
    Ok(store.outbox_enqueue(&NewOutboxMessage {
        account_id,
        message_id: &composed.message_id,
        raw: &composed.raw,
        envelope_from: &composed.envelope_from,
        recipients: &composed.recipients,
        now,
    })?)
}

/// Connects and authenticates.
pub async fn connect(cfg: &ServerConfig, cred: &Credential) -> Result<Session> {
    Client::connect(cfg).await?.authenticate(cred).await
}

/// Records the completion and the Sent copy atomically.
fn complete(
    store: &mut Store,
    row: &OutboxRow,
    raw: &[u8],
    copy: &SentCopyPolicy,
    now: i64,
) -> Result<()> {
    let seen = MessageFlags {
        seen: true,
        ..MessageFlags::default()
    };
    match copy {
        SentCopyPolicy::ProviderSaves => {
            store.outbox_complete(row.id, now, &SentCopy::None)?;
        }
        SentCopyPolicy::ImapAppend { mailbox } => {
            let action = Action::Append {
                mailbox: mailbox.clone(),
                blob: row.blob.clone(),
                flags: seen,
                message_id: Some(row.message_id.clone()),
            };
            let payload = action.to_payload();
            store.outbox_complete(
                row.id,
                now,
                &SentCopy::Enqueue {
                    kind: action.kind(),
                    payload: &payload,
                },
            )?;
        }
        SentCopyPolicy::LocalFolder => {
            let sent = store
                .ensure_local_folders(row.account_id)?
                .get(3)
                .copied()
                .ok_or(SmtpError::Protocol("no local Sent folder"))?;
            let parsed = posthutch_mime::parse(raw, &ParseOptions::default()).ok();
            let env = parsed.as_ref().map(|p| &p.envelope);
            let from = env.and_then(|e| e.from.first());
            let recipients = row.recipients.join(", ");
            let msg = NewMessage {
                mailbox_id: sent,
                message_id: Some(row.message_id.as_str()),
                in_reply_to: env.and_then(|e| e.in_reply_to.as_deref()),
                references: env.map(|e| e.references.clone()).unwrap_or_default(),
                subject: env.and_then(|e| e.subject.as_deref()),
                from_name: from.and_then(|a| a.name.as_deref()),
                from_addr: from.map(|a| a.address.as_str()),
                date: env.and_then(|e| e.date).or(Some(now)),
                flags: seen,
                body: Some(raw),
                recipients_fts: Some(&recipients),
                body_fts: parsed.as_ref().and_then(|p| p.text_body.as_deref()),
                ..NewMessage::default()
            };
            store.outbox_complete(row.id, now, &SentCopy::Local(Box::new(msg)))?;
        }
    }
    Ok(())
}

/// Submits every due outbox row of an account over one session (opened
/// lazily). Returns an error only for account-level failures (TLS, auth,
/// store); per-message outcomes are in the report and the store.
pub async fn process_outbox(
    cfg: &ServerConfig,
    cred: &Credential,
    store: &mut Store,
    account_id: i64,
    copy: &SentCopyPolicy,
    now: i64,
    policy: OutboxPolicy,
) -> Result<OutboxReport> {
    let mut report = OutboxReport::default();
    let mut session: Option<Session> = None;
    for row in store.outbox_due(account_id, now)? {
        if row.attempts >= policy.max_attempts {
            store.outbox_fail(row.id, "too many attempts")?;
            report.failed += 1;
            continue;
        }
        let Ok(raw) = BlobId::from_hex(&row.blob).and_then(|id| store.blobs().get(&id)) else {
            store.outbox_fail(row.id, "message data missing or corrupt")?;
            report.failed += 1;
            continue;
        };
        // The row may have been withdrawn (send-undo) or finished by
        // another sender since it was listed: skip it, never abort the run.
        let attempt = match store.outbox_begin_attempt(row.id) {
            Ok(a) => a,
            Err(posthutch_store::StoreError::Invalid(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let s = match session.as_mut() {
            Some(s) => s,
            None => match connect(cfg, cred).await {
                Ok(s) => session.insert(s),
                Err(e) => {
                    let next = now.saturating_add(policy.delay_secs(attempt));
                    store.outbox_retry_later(row.id, next, &e.to_string())?;
                    if e.is_transient() {
                        report.retry_later += 1;
                        return Ok(report);
                    }
                    return Err(e); // TLS/auth: an account problem
                }
            },
        };
        match s.send(&row.envelope_from, &row.recipients, &raw).await {
            Ok(_) => {
                complete(store, &row, &raw, copy, now)?;
                report.sent += 1;
            }
            Err(e) if e.is_message_fault() => {
                store.outbox_fail(row.id, &e.to_string())?;
                report.failed += 1;
            }
            Err(e) => {
                let next = now.saturating_add(policy.delay_secs(attempt));
                store.outbox_retry_later(row.id, next, &e.to_string())?;
                report.retry_later += 1;
                // The session may be broken (or the server unhappy): drop it
                // and reconnect for the next row.
                session = None;
            }
        }
    }
    if let Some(s) = session {
        let _ = s.quit().await;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_with_jitter_and_cap() {
        let p = OutboxPolicy::default();
        let d1 = p.delay_secs(1);
        assert!((45..=75).contains(&d1), "{d1}");
        let d3 = p.delay_secs(3);
        assert!((180..=300).contains(&d3), "{d3}");
        assert!(p.delay_secs(100) <= p.max_delay_secs);
        assert!(p.delay_secs(0) >= 1);
    }
}
