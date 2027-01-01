//! Phase 6: search, the threaded list, basic filters, and the new-mail
//! arrival pass (ADR-0055..0058).
//!
//! Filters are the security-relevant part: they act on mail without the user
//! watching. A rule can only flag, mark read, or move to a mailbox of the
//! same account that is neither Trash nor the Inbox. Every move is re-planned
//! through the action policy at run time, and only a plain `Move` effect is
//! carried out; anything else is skipped and the mail stays in the Inbox.
//! Matching is case-insensitive substring search (no regex, so no ReDoS).

use std::sync::Arc;

use posthutch_core::destructive::Effect;
use posthutch_core::search::{self, SearchError};
use posthutch_core::threading::{self, ThreadRow};
use posthutch_store::{self as store, ArrivalRow, MailboxRow};

use crate::actions::{self, Op};
use crate::api::{guard, lock, role_of, summary_of, Inner, PosthutchCore};
use crate::error::{FfiError, FfiResult};
use crate::types::{
    CoreEvent, FilterAction, FilterField, FilterRule, MailboxRole, NewMailPreview, SearchHit,
    SearchScope, SpecialFolder, ThreadedSummary,
};
use crate::validate;

/// Longest filter text, in bytes.
const MAX_FILTER_TEXT_BYTES: usize = 256;
/// Most new messages handled in one arrival pass; the rest are settled
/// unfiltered and unannounced (a resync or a huge backlog).
const MAX_ARRIVALS_PER_PASS: usize = 1_000;
const MAX_PREVIEWS: usize = 3;

fn query_error(e: &SearchError) -> FfiError {
    // Names the problem, never echoes the user's text.
    FfiError::invalid(match e {
        SearchError::TooLong => "query (too long)",
        SearchError::TooManyTerms => "query (too many terms)",
        SearchError::ControlCharacter => "query (control character)",
        SearchError::BadDate(_) => "query (dates are YYYY-MM-DD)",
        SearchError::BadFlag(_) => "query (is: takes read, unread, flagged, or unflagged)",
    })
}

fn scope_of(inner: &Inner, scope: SearchScope) -> FfiResult<store::SearchScope> {
    Ok(match scope {
        SearchScope::Mailbox { mailbox_id } => {
            inner.mailbox_exists(mailbox_id)?;
            store::SearchScope::Mailbox(mailbox_id)
        }
        SearchScope::Account { account_id } => {
            let id = validate::id("account_id", account_id)?;
            lock(&inner.store)
                .account(id)?
                .ok_or_else(|| FfiError::not_found("account"))?;
            store::SearchScope::Account(id)
        }
        SearchScope::Everywhere => store::SearchScope::Everywhere,
    })
}

/// The cached threaded order of a mailbox, rebuilt when missing or when the
/// mailbox's visible count no longer matches (belt and braces: the cache is
/// also dropped on every `MessagesChanged`).
fn threads_of(inner: &Inner, mailbox_id: i64) -> FfiResult<Arc<Vec<ThreadRow>>> {
    inner.mailbox_exists(mailbox_id)?;
    let count = lock(&inner.store).filtered_count(mailbox_id, store::ListFilter::All)?;
    if let Some(cached) = lock(&inner.threads).get(&mailbox_id) {
        if i64::try_from(cached.len()).ok() == Some(count) {
            return Ok(Arc::clone(cached));
        }
    }
    let inputs = lock(&inner.store).thread_inputs(mailbox_id)?;
    let rows = Arc::new(threading::thread(&inputs));
    lock(&inner.threads).insert(mailbox_id, Arc::clone(&rows));
    Ok(rows)
}

fn window_bounds(offset: u64, limit: u32) -> FfiResult<(i64, i64)> {
    if limit == 0 || i64::from(limit) > store::MAX_WINDOW {
        return Err(FfiError::invalid("limit"));
    }
    let offset = i64::try_from(offset).map_err(|_| FfiError::invalid("offset"))?;
    Ok((offset, i64::from(limit)))
}

// ---- filters --------------------------------------------------------------

fn field_in(f: FilterField) -> store::FilterField {
    match f {
        FilterField::From => store::FilterField::From,
        FilterField::To => store::FilterField::To,
        FilterField::Subject => store::FilterField::Subject,
    }
}

fn field_out(f: store::FilterField) -> FilterField {
    match f {
        store::FilterField::From => FilterField::From,
        store::FilterField::To => FilterField::To,
        store::FilterField::Subject => FilterField::Subject,
    }
}

/// Whether a mailbox may receive filtered mail.
fn allowed_target(m: &MailboxRow) -> bool {
    !matches!(role_of(m), MailboxRole::Trash | MailboxRole::Inbox)
        && !m.name.eq_ignore_ascii_case("INBOX")
}

fn check_rule(
    inner: &Inner,
    account_id: i64,
    r: &FilterRule,
) -> FfiResult<(bool, store::FilterField, String, store::FilterAction)> {
    let text = r.contains.trim();
    if text.is_empty()
        || text.len() > MAX_FILTER_TEXT_BYTES
        || text.chars().any(char::is_control)
        || validate::display_text(text, MAX_FILTER_TEXT_BYTES) != text
    {
        return Err(FfiError::invalid("contains"));
    }
    let action = match r.action.ok_or_else(|| FfiError::invalid("action"))? {
        FilterAction::Move { mailbox_id } => {
            let m = lock(&inner.store)
                .mailbox(validate::id("mailbox_id", mailbox_id)?)?
                .ok_or_else(|| FfiError::invalid("mailbox_id"))?;
            if m.account_id != account_id || !allowed_target(&m) {
                return Err(FfiError::invalid("mailbox_id (not a filter target)"));
            }
            store::FilterAction::Move { mailbox_id }
        }
        FilterAction::Flag => store::FilterAction::Flag,
        FilterAction::MarkRead => store::FilterAction::MarkRead,
    };
    Ok((r.enabled, field_in(r.field), text.to_owned(), action))
}

/// What the rules decide for one message.
#[derive(Default)]
struct Decision {
    flag: bool,
    mark_read: bool,
    move_to: Option<i64>,
}

fn decide(rules: &[store::FilterRow], m: &ArrivalRow) -> Decision {
    let from = format!(
        "{} {}",
        m.from_name.as_deref().unwrap_or(""),
        m.from_addr.as_deref().unwrap_or("")
    )
    .to_lowercase();
    let to = m.recipients.as_deref().unwrap_or("").to_lowercase();
    let subject = m.subject.as_deref().unwrap_or("").to_lowercase();
    let mut d = Decision::default();
    for rule in rules.iter().filter(|r| r.enabled) {
        let Some(action) = rule.action else { continue };
        let haystack = match rule.field {
            store::FilterField::From => &from,
            store::FilterField::To => &to,
            store::FilterField::Subject => &subject,
        };
        if !haystack.contains(&rule.pattern.to_lowercase()) {
            continue;
        }
        match action {
            store::FilterAction::Flag => d.flag = true,
            store::FilterAction::MarkRead => d.mark_read = true,
            store::FilterAction::Move { mailbox_id } => {
                d.move_to = Some(mailbox_id);
                break; // the first move wins; later rules do not run
            }
        }
    }
    d
}

/// Carries out a filter's flag change or move on `ids` (all in the Inbox).
/// The rule stands in for the user's confirmation only after the action
/// policy, re-run now, says the effect is exactly what a filter may do.
fn run_filter_action(
    inner: &Inner,
    op: Op,
    ids: &[i64],
    destination: Option<i64>,
) -> FfiResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let effect = actions::planned_effect(inner, op, ids, destination)?;
    let permitted = match (op, effect) {
        (Op::Flag | Op::MarkRead, Effect::SetFlags) => true,
        (Op::Move, Effect::Move) => {
            let target = destination.ok_or(FfiError::Internal)?;
            lock(&inner.store)
                .mailbox(target)?
                .is_some_and(|m| allowed_target(&m))
        }
        _ => false,
    };
    if !permitted {
        return Err(FfiError::invalid("filter action"));
    }
    actions::perform(inner, op, ids, destination, true, false).map(|_| ())
}

/// The arrival pass, run after each successful sync of an account: filters
/// on new unread Inbox mail, then one `NewMail` event for what stayed.
/// Failures leave mail where it is; they never stop the sync.
pub(crate) fn process_arrivals(inner: &Arc<Inner>, account_id: i64) {
    let Ok((rows, high, primed, rules)) = (|| -> FfiResult<_> {
        let store = lock(&inner.store);
        let (rows, high) = store.arrivals(account_id, MAX_ARRIVALS_PER_PASS)?;
        let primed = store.arrivals_primed(account_id)?;
        let rules = store.filters(account_id)?;
        Ok((rows, high, primed, rules))
    })() else {
        return;
    };
    if !primed || rows.is_empty() {
        let _ = lock(&inner.store).settle_arrivals(account_id, high);
        return;
    }

    let decisions: Vec<(&ArrivalRow, Decision)> =
        rows.iter().map(|m| (m, decide(&rules, m))).collect();
    let pick = |f: &dyn Fn(&Decision) -> bool| -> Vec<i64> {
        decisions
            .iter()
            .filter(|(_, d)| f(d))
            .map(|(m, _)| m.id)
            .collect()
    };
    // Settle only what was read (F-011): when the pass hit its cap, rows
    // after the last one read stay pending for the next pass instead of
    // skipping filters and the notification.
    let settle_to = if rows.len() >= MAX_ARRIVALS_PER_PASS {
        rows.last().map(|r| r.id)
    } else {
        high
    };
    // Flags first (on the Inbox rows), then moves.
    let _ = run_filter_action(inner, Op::Flag, &pick(&|d| d.flag), None);
    let _ = run_filter_action(inner, Op::MarkRead, &pick(&|d| d.mark_read), None);
    let mut targets: Vec<i64> = decisions.iter().filter_map(|(_, d)| d.move_to).collect();
    targets.sort_unstable();
    targets.dedup();
    let mut moved: Vec<i64> = Vec::new();
    for target in targets {
        let ids = pick(&|d| d.move_to == Some(target));
        if run_filter_action(inner, Op::Move, &ids, Some(target)).is_ok() {
            moved.extend(ids);
        }
    }
    let _ = lock(&inner.store).settle_arrivals(account_id, settle_to);

    let stayed: Vec<&ArrivalRow> = decisions
        .iter()
        .filter(|(m, d)| !d.mark_read && !moved.contains(&m.id))
        .map(|(m, _)| *m)
        .collect();
    let Some(first) = stayed.first() else { return };
    let previews = stayed
        .iter()
        .rev()
        .take(MAX_PREVIEWS)
        .map(|m| NewMailPreview {
            message_id: m.id,
            // The address is always shown next to a display name, which
            // the sender controls (F-008).
            from: match (
                validate::display_opt(m.from_name.as_deref(), validate::MAX_NAME_CHARS),
                validate::display_opt(m.from_addr.as_deref(), validate::MAX_NAME_CHARS),
            ) {
                (Some(name), Some(addr)) if !name.eq_ignore_ascii_case(&addr) => {
                    format!("{name} <{addr}>")
                }
                (Some(name), _) => name,
                (None, Some(addr)) => addr,
                (None, None) => String::new(),
            },
            subject: validate::display_text(
                m.subject.as_deref().unwrap_or(""),
                validate::MAX_SUBJECT_CHARS,
            ),
        })
        .collect();
    inner.emit(CoreEvent::NewMail {
        account_id,
        mailbox_id: first.mailbox_id,
        count: stayed.len() as u64,
        previews,
    });
}

// ---- special folders (ADR-0072) --------------------------------------------

fn special_name(role: MailboxRole) -> FfiResult<&'static str> {
    match role {
        MailboxRole::Archive => Ok("\\Archive"),
        MailboxRole::Trash => Ok("\\Trash"),
        MailboxRole::Junk => Ok("\\Junk"),
        _ => Err(FfiError::invalid("role (only Archive, Trash, or Junk)")),
    }
}

const ASSIGNABLE: [MailboxRole; 3] = [MailboxRole::Archive, MailboxRole::Trash, MailboxRole::Junk];

fn special_folders(inner: &Inner, account_id: i64) -> FfiResult<Vec<SpecialFolder>> {
    let store = lock(&inner.store);
    store
        .account(account_id)?
        .ok_or_else(|| FfiError::not_found("account"))?;
    let boxes = store.mailboxes(account_id)?;
    let chosen = store.mailbox_role_choices(account_id)?;
    ASSIGNABLE
        .iter()
        .map(|&role| {
            let name = special_name(role)?;
            Ok(SpecialFolder {
                role,
                mailbox_id: boxes.iter().find(|m| role_of(m) == role).map(|m| m.id),
                chosen: chosen.iter().any(|(s, _)| s.eq_ignore_ascii_case(name)),
                server_mailbox_id: store.server_role_mailbox(account_id, name)?,
            })
        })
        .collect()
}

/// Assigns (or with `None` returns to automatic) a special folder. Refused:
/// the Inbox, Sent, Drafts; All Mail as Trash (deleting there would remove
/// mail everywhere); and a folder that currently plays another assignable
/// role (free that role first, so no role silently disappears: a lost Trash
/// would turn Delete into permanent delete).
fn set_special_folder(
    inner: &Inner,
    account_id: i64,
    role: MailboxRole,
    mailbox_id: Option<i64>,
) -> FfiResult<()> {
    let name = special_name(role)?;
    let mut store = lock(&inner.store);
    store
        .account(account_id)?
        .ok_or_else(|| FfiError::not_found("account"))?;
    if let Some(id) = mailbox_id {
        let m = store
            .mailbox(validate::id("mailbox_id", id)?)?
            .filter(|m| m.account_id == account_id)
            .ok_or_else(|| FfiError::invalid("mailbox_id"))?;
        let current = role_of(&m);
        let refused = match current {
            MailboxRole::Inbox | MailboxRole::Sent | MailboxRole::Drafts => true,
            MailboxRole::All => role == MailboxRole::Trash,
            r if ASSIGNABLE.contains(&r) => r != role,
            _ => false,
        };
        if refused || m.name.eq_ignore_ascii_case("INBOX") {
            return Err(FfiError::invalid("mailbox_id (not allowed for this role)"));
        }
    }
    store.set_mailbox_role(account_id, name, mailbox_id)?;
    drop(store);
    inner.emit(CoreEvent::MailboxesChanged { account_id });
    Ok(())
}

// UniFFI passes owned values across the boundary.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
impl PosthutchCore {
    /// Number of messages in `scope` matching `query` (operators: `from:`,
    /// `to:`, `subject:`, `before:`/`after:`/`since:` with YYYY-MM-DD,
    /// `is:read|unread|flagged|unflagged`; anything else is text). An empty
    /// query gives 0. Local only.
    pub fn search_count(&self, scope: SearchScope, query: String) -> FfiResult<u64> {
        guard(|| {
            let q = search::parse(&query).map_err(|e| query_error(&e))?;
            let scope = scope_of(&self.inner, scope)?;
            let n = lock(&self.inner.store).search_count(scope, &q)?;
            Ok(u64::try_from(n).unwrap_or(0))
        })
    }

    /// `limit` (1..=1000) matches from `offset`, newest first.
    pub fn search_window(
        &self,
        scope: SearchScope,
        query: String,
        offset: u64,
        limit: u32,
    ) -> FfiResult<Vec<SearchHit>> {
        guard(|| {
            let (offset, limit) = window_bounds(offset, limit)?;
            let q = search::parse(&query).map_err(|e| query_error(&e))?;
            let scope = scope_of(&self.inner, scope)?;
            let hits = lock(&self.inner.store).search_window(scope, &q, offset, limit)?;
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

    /// Rows of the mailbox's threaded view (JWZ; threads with the newest
    /// activity first, replies beneath their parent).
    pub fn thread_count(&self, mailbox_id: i64) -> FfiResult<u64> {
        guard(|| Ok(threads_of(&self.inner, mailbox_id)?.len() as u64))
    }

    /// `limit` (1..=1000) rows of the threaded view from `offset`.
    pub fn thread_window(
        &self,
        mailbox_id: i64,
        offset: u64,
        limit: u32,
    ) -> FfiResult<Vec<ThreadedSummary>> {
        guard(|| {
            let (offset, limit) = window_bounds(offset, limit)?;
            let rows = threads_of(&self.inner, mailbox_id)?;
            let start = usize::try_from(offset).unwrap_or(usize::MAX);
            let end = start.saturating_add(usize::try_from(limit).unwrap_or(0));
            let slice = rows.get(start..end.min(rows.len())).unwrap_or(&[]);
            let ids: Vec<i64> = slice.iter().map(|r| r.id).collect();
            let found = lock(&self.inner.store).rows_by_ids(&ids)?;
            Ok(slice
                .iter()
                .filter_map(|t| {
                    found
                        .iter()
                        .find(|r| r.id == t.id)
                        .map(|r| ThreadedSummary {
                            summary: summary_of(r.clone()),
                            depth: t.depth,
                            thread_id: t.thread_id,
                        })
                })
                .collect())
        })
    }

    /// Which folders are the account's Archive, Trash, and Junk, and whether
    /// each was chosen by the user or comes from the server.
    pub fn special_folders(&self, account_id: i64) -> FfiResult<Vec<SpecialFolder>> {
        guard(|| special_folders(&self.inner, validate::id("account_id", account_id)?))
    }

    /// Makes `mailbox_id` the account's Archive, Trash, or Junk folder, or
    /// with `None` goes back to the server's choice. Delete, Archive, and
    /// filters follow the choice at once.
    pub fn set_special_folder(
        &self,
        account_id: i64,
        role: MailboxRole,
        mailbox_id: Option<i64>,
    ) -> FfiResult<()> {
        guard(|| {
            set_special_folder(
                &self.inner,
                validate::id("account_id", account_id)?,
                role,
                mailbox_id,
            )
        })
    }

    /// The account's filter rules, in order.
    pub fn filters(&self, account_id: i64) -> FfiResult<Vec<FilterRule>> {
        guard(|| {
            let id = validate::id("account_id", account_id)?;
            let rows = lock(&self.inner.store).filters(id)?;
            Ok(rows
                .into_iter()
                .map(|r| FilterRule {
                    enabled: r.enabled,
                    field: field_out(r.field),
                    contains: r.pattern,
                    action: r.action.map(|a| match a {
                        store::FilterAction::Move { mailbox_id } => {
                            FilterAction::Move { mailbox_id }
                        }
                        store::FilterAction::Flag => FilterAction::Flag,
                        store::FilterAction::MarkRead => FilterAction::MarkRead,
                    }),
                })
                .collect())
        })
    }

    /// Replaces the account's filter rules (at most 100). Each needs 1 to 256
    /// bytes of plain text and an action; a move must go to a mailbox of
    /// this account that is not Trash or the Inbox. Rules apply to mail that
    /// arrives from now on, never to mail already there.
    pub fn set_filters(&self, account_id: i64, rules: Vec<FilterRule>) -> FfiResult<()> {
        guard(|| {
            let id = validate::id("account_id", account_id)?;
            lock(&self.inner.store)
                .account(id)?
                .ok_or_else(|| FfiError::not_found("account"))?;
            if rules.len() > store::MAX_FILTERS {
                return Err(FfiError::invalid("rules (too many)"));
            }
            let checked = rules
                .iter()
                .map(|r| check_rule(&self.inner, id, r))
                .collect::<FfiResult<Vec<_>>>()?;
            let borrowed: Vec<(bool, store::FilterField, &str, store::FilterAction)> = checked
                .iter()
                .map(|(e, f, t, a)| (*e, *f, t.as_str(), *a))
                .collect();
            lock(&self.inner.store).set_filters(id, &borrowed)?;
            Ok(())
        })
    }
}
