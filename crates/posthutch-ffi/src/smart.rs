//! Smart mailboxes (0.5, ADR-0080): All Inboxes, Flagged, and Unread across
//! every account. Local reads only; rows are real messages with their real
//! account and mailbox, so actions, undo, and the body path are unchanged.

use crate::api::{guard, lock, summary_of, PosthutchCore};
use crate::error::{FfiError, FfiResult};
use crate::types::{SearchHit, SmartMailboxInfo, SmartMailboxKind, SortOrder};

fn count(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

#[uniffi::export]
impl PosthutchCore {
    /// The smart mailboxes, in sidebar order (All Inboxes, Flagged, Unread),
    /// with their totals and unread counts. Re-read on
    /// `CoreEvent::SmartMailboxesChanged`.
    pub fn smart_mailboxes(&self) -> FfiResult<Vec<SmartMailboxInfo>> {
        guard(|| {
            let store = lock(&self.inner.store);
            [
                SmartMailboxKind::AllInboxes,
                SmartMailboxKind::Flagged,
                SmartMailboxKind::Unread,
            ]
            .into_iter()
            .map(|kind| {
                Ok(SmartMailboxInfo {
                    kind,
                    total: count(store.smart_count(kind.into())?),
                    unread: count(store.smart_unread_count(kind.into())?),
                })
            })
            .collect()
        })
    }

    /// Number of visible messages in a smart mailbox (the list's row count).
    pub fn smart_mailbox_count(&self, kind: SmartMailboxKind) -> FfiResult<u64> {
        guard(|| Ok(count(lock(&self.inner.store).smart_count(kind.into())?)))
    }

    /// `limit` (1..=1000) rows of a smart mailbox from `offset`, in `sort`
    /// order (date sorts walk an index; the others sort the members). Each
    /// hit carries the message's real `mailbox_id` and `account_id`.
    pub fn smart_mailbox_window(
        &self,
        kind: SmartMailboxKind,
        sort: SortOrder,
        offset: u64,
        limit: u32,
    ) -> FfiResult<Vec<SearchHit>> {
        guard(|| {
            if limit == 0 || i64::from(limit) > posthutch_store::MAX_WINDOW {
                return Err(FfiError::invalid("limit"));
            }
            let offset = i64::try_from(offset).map_err(|_| FfiError::invalid("offset"))?;
            let hits = lock(&self.inner.store).smart_window(
                kind.into(),
                sort.into(),
                offset,
                i64::from(limit),
            )?;
            Ok(hits
                .into_iter()
                .map(|h| SearchHit {
                    summary: summary_of(h.row),
                    mailbox_id: h.mailbox_id,
                    account_id: h.account_id,
                })
                .collect())
        })
    }
}
