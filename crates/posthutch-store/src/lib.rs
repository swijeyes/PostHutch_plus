//! Local storage for Posthutch+.
//!
//! Owns the SQLite database (WAL mode, `user_version` migrations, FTS5 search)
//! and a content-addressed on-disk blob store for message bodies and
//! attachments. All callers use parameterised statements only (plan,
//! Section 6.4).
#![forbid(unsafe_code)]

mod blob;
mod compose;
mod contacts;
mod error;
mod filters;
mod list;
mod migrations;
mod outbox;
mod pop3;
mod queue;
mod roles;
mod search;
mod smart;
mod sync;

use std::path::{Path, PathBuf};

use posthutch_core::MessageFlags;
use rusqlite::{params, Connection};

pub use blob::{BlobId, BlobStore};
pub use compose::{DraftRow, StagedAttachment};
pub use contacts::Contact;
pub use error::{Result, StoreError};
pub use filters::{ArrivalRow, FilterAction, FilterField, FilterRow, MAX_FILTERS};
pub use list::{
    AccountRow, Criteria, FlagCriterion, ListFilter, ListSort, MessageDetail, MessageListRow,
    MAX_WINDOW,
};
pub use migrations::SCHEMA_VERSION;
pub use outbox::{NewOutboxMessage, OutboxRow, OutboxState, SentCopy};
pub use pop3::{Pop3Uidl, LOCAL_FOLDERS};
pub use queue::{ActionState, PendingAction};
pub use search::{SearchHit, SearchScope};
pub use smart::SmartMailbox;
pub use sync::{MailboxRow, SyncState};

/// The local store: a SQLite index plus a content-addressed blob directory.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
    blobs: BlobStore,
    #[allow(dead_code)]
    data_dir: PathBuf,
}

/// A new account row.
#[derive(Debug, Clone)]
pub struct NewAccount<'a> {
    pub kind: AccountKind,
    pub email: &'a str,
    pub display_name: Option<&'a str>,
}

/// Account protocol kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountKind {
    Imap,
    Pop3,
}

impl AccountKind {
    fn as_str(self) -> &'static str {
        match self {
            AccountKind::Imap => "imap",
            AccountKind::Pop3 => "pop3",
        }
    }
}

/// A message to insert, with the fields needed for display, threading, search,
/// and blob storage.
#[derive(Debug, Clone, Default)]
pub struct NewMessage<'a> {
    pub mailbox_id: i64,
    pub uid: Option<i64>,
    pub message_id: Option<&'a str>,
    pub in_reply_to: Option<&'a str>,
    pub thread_key: Option<&'a str>,
    pub references: Vec<String>,
    pub subject: Option<&'a str>,
    pub from_name: Option<&'a str>,
    pub from_addr: Option<&'a str>,
    pub date: Option<i64>,
    pub flags: MessageFlags,
    /// Raw body bytes to store in the blob store (indexed by content address).
    pub body: Option<&'a [u8]>,
    /// Recipients, flattened for the FTS index (e.g. `"a@x, b@y"`).
    pub recipients_fts: Option<&'a str>,
    /// Plain-text body for the FTS index.
    pub body_fts: Option<&'a str>,
    /// Server-reported size (`RFC822.SIZE`); when `None`, the body length.
    pub size: Option<i64>,
    /// IMAP `MODSEQ` (CONDSTORE), if known.
    pub modseq: Option<i64>,
    /// IMAP `INTERNALDATE` as Unix seconds, if known.
    pub internal_date: Option<i64>,
    /// The message carries attachments (exact for full bodies; from the
    /// top-level `Content-Type` for IMAP header-only rows).
    pub has_attachments: bool,
}

impl Store {
    /// Opens (creating if needed) a store rooted at `data_dir`. The directory
    /// is created `0700`; migrations run automatically.
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self> {
        let data_dir = data_dir.as_ref().to_path_buf();
        create_dir_private(&data_dir)?;
        // The index holds headers and body text: create it `0600` before
        // SQLite opens it (SQLite gives the WAL and SHM files the database
        // file's mode), and tighten files left by older builds.
        let index = data_dir.join("index.sqlite");
        create_file_private(&index)?;
        for sidecar in ["index.sqlite-wal", "index.sqlite-shm"] {
            restrict_if_present(&data_dir.join(sidecar))?;
        }
        let conn = Connection::open(&index)?;
        migrations::migrate(&conn)?;
        let blobs = BlobStore::open(data_dir.join("blobs"))?;
        Ok(Self {
            conn,
            blobs,
            data_dir,
        })
    }

    /// Opens an in-memory store (tests, ephemeral use). Blobs still go to
    /// `blob_dir`.
    pub fn open_in_memory(blob_dir: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        migrations::migrate(&conn)?;
        let blobs = BlobStore::open(blob_dir.as_ref())?;
        Ok(Self {
            conn,
            blobs,
            data_dir: blob_dir.as_ref().to_path_buf(),
        })
    }

    /// The content-addressed blob store.
    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// Inserts an account, returning its id.
    pub fn add_account(&self, account: &NewAccount<'_>) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO accounts (kind, email, display_name, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                account.kind.as_str(),
                account.email,
                account.display_name,
                now()
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Inserts a mailbox, returning its id.
    pub fn add_mailbox(
        &self,
        account_id: i64,
        name: &str,
        special_use: Option<&str>,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO mailboxes (account_id, name, special_use) VALUES (?1, ?2, ?3)",
            params![account_id, name, special_use],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Inserts a message plus its references, FTS row, and (optional) body
    /// blob, all in one transaction. Returns the new message id.
    pub fn insert_message(&mut self, msg: &NewMessage<'_>) -> Result<i64> {
        // Store the body blob first (outside the txn is fine; it is content
        // addressed and idempotent).
        let body_blob = match msg.body {
            Some(bytes) => Some(self.blobs.put(bytes)?.as_str().to_owned()),
            None => None,
        };

        let tx = self.conn.transaction()?;
        let id = insert_message_tx(&tx, msg, body_blob.as_deref())?;
        tx.commit()?;
        Ok(id)
    }

    /// Inserts many messages in one transaction (bulk header sync, seeding).
    /// Bodies are stored in the blob store first. Returns the new ids.
    pub fn insert_messages(&mut self, msgs: &[NewMessage<'_>]) -> Result<Vec<i64>> {
        let mut blobs = Vec::with_capacity(msgs.len());
        for m in msgs {
            blobs.push(match m.body {
                Some(bytes) => Some(self.blobs.put(bytes)?.as_str().to_owned()),
                None => None,
            });
        }
        let tx = self.conn.transaction()?;
        let mut ids = Vec::with_capacity(msgs.len());
        for (m, blob) in msgs.iter().zip(&blobs) {
            ids.push(insert_message_tx(&tx, m, blob.as_deref())?);
        }
        tx.commit()?;
        Ok(ids)
    }

    /// Number of visible messages in a mailbox. Rows hidden by a pending
    /// (still undoable) move or delete are not counted.
    pub fn message_count(&self, mailbox_id: i64) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE mailbox_id = ?1 AND hidden = 0",
            params![mailbox_id],
            |r| r.get(0),
        )?)
    }

    /// Full-text search over subject/sender/recipients/body. The query is
    /// escaped into a quoted FTS5 expression, so user input cannot inject FTS
    /// operators. Returns matching message ids, newest first.
    pub fn search(&self, query: &str) -> Result<Vec<i64>> {
        let match_expr = fts_escape(query);
        if match_expr.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT m.id FROM messages_fts f
             JOIN messages m ON m.id = f.rowid
             WHERE messages_fts MATCH ?1
             ORDER BY m.date DESC",
        )?;
        let ids = stmt
            .query_map(params![match_expr], |r| r.get::<_, i64>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// SQLite's `PRAGMA integrity_check` (soak and recovery checks): `true`
    /// when the database reports "ok".
    pub fn integrity_ok(&self) -> Result<bool> {
        let v: String = self
            .conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        Ok(v == "ok")
    }

    /// Loads a message's body bytes from the blob store, if it has one.
    pub fn load_body(&self, message_id: i64) -> Result<Option<Vec<u8>>> {
        let blob: Option<String> = self
            .conn
            .query_row(
                "SELECT body_blob FROM messages WHERE id = ?1",
                params![message_id],
                |r| r.get(0),
            )
            .map_err(StoreError::from)
            .or_else(|e| match e {
                StoreError::Sqlite(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                other => Err(other),
            })?;
        match blob {
            Some(hex) => Ok(Some(self.blobs.get(&BlobId::from_hex(&hex)?)?)),
            None => Ok(None),
        }
    }

    /// Queues an offline action (delete/move/flag/send) for later replay.
    pub fn enqueue_action(&self, account_id: i64, kind: &str, payload: &str) -> Result<i64> {
        self.enqueue_action_at(account_id, kind, payload, 0)
    }

    /// Queues an action that must not be replayed before `not_before` (Unix
    /// seconds): the undo window of a destructive action. Until then it can
    /// be withdrawn with [`Store::cancel_unstarted_action`].
    pub fn enqueue_action_at(
        &self,
        account_id: i64,
        kind: &str,
        payload: &str,
        not_before: i64,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO pending_actions (account_id, kind, payload, created_at, not_before)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![account_id, kind, payload, now(), not_before],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Number of queued (pending, not failed) actions.
    pub fn pending_action_count(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM pending_actions WHERE state = 'pending'",
            [],
            |r| r.get(0),
        )?)
    }
}

/// Inserts a message row, its references and FTS row inside `tx`. The body
/// blob (if any) must already be stored; `body_blob` is its id.
pub(crate) fn insert_message_tx(
    tx: &rusqlite::Transaction<'_>,
    msg: &NewMessage<'_>,
    body_blob: Option<&str>,
) -> Result<i64> {
    tx.execute(
        "INSERT INTO messages
            (mailbox_id, uid, message_id, in_reply_to, thread_key, subject,
             from_name, from_addr, date, size, flags, body_blob, modseq,
             internal_date, has_attachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            msg.mailbox_id,
            msg.uid,
            msg.message_id,
            msg.in_reply_to,
            msg.thread_key,
            msg.subject,
            msg.from_name,
            msg.from_addr,
            msg.date,
            msg.size.unwrap_or_else(|| {
                i64::try_from(msg.body.map_or(0, <[u8]>::len)).unwrap_or(i64::MAX)
            }),
            flags_to_bits(msg.flags),
            body_blob,
            msg.modseq,
            msg.internal_date,
            msg.has_attachments,
        ],
    )?;
    let id = tx.last_insert_rowid();

    for (pos, r) in msg.references.iter().enumerate() {
        tx.execute(
            "INSERT INTO message_refs (message_id, position, ref_id) VALUES (?1, ?2, ?3)",
            params![id, i64::try_from(pos).unwrap_or(i64::MAX), r],
        )?;
    }

    tx.execute(
        "INSERT INTO messages_fts (rowid, subject, sender, recipients, body)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            id,
            msg.subject.unwrap_or(""),
            sender_fts(msg.from_name, msg.from_addr),
            msg.recipients_fts.unwrap_or(""),
            msg.body_fts.unwrap_or(""),
        ],
    )?;
    Ok(id)
}

/// Current Unix time in seconds.
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Packs [`MessageFlags`] into the stored bitmask.
pub(crate) fn flags_to_bits(f: MessageFlags) -> i64 {
    let mut bits = 0i64;
    if f.seen {
        bits |= 1;
    }
    if f.answered {
        bits |= 2;
    }
    if f.flagged {
        bits |= 4;
    }
    if f.draft {
        bits |= 8;
    }
    if f.deleted {
        bits |= 16;
    }
    if f.forwarded {
        bits |= 32;
    }
    bits
}

/// Unpacks the stored bitmask into [`MessageFlags`].
#[must_use]
pub fn flags_from_bits(bits: i64) -> MessageFlags {
    MessageFlags {
        seen: bits & 1 != 0,
        answered: bits & 2 != 0,
        flagged: bits & 4 != 0,
        draft: bits & 8 != 0,
        deleted: bits & 16 != 0,
        forwarded: bits & 32 != 0,
    }
}

/// The FTS `sender` text: display name and address (`from:` matches either).
fn sender_fts(name: Option<&str>, addr: Option<&str>) -> String {
    format!("{} {}", name.unwrap_or(""), addr.unwrap_or(""))
        .trim()
        .to_owned()
}

/// Escapes a free-text query into a safe FTS5 `MATCH` expression: each
/// whitespace-separated term is wrapped in double quotes (with inner quotes
/// doubled), so FTS5 operators in user input are treated as literal text.
fn fts_escape(query: &str) -> String {
    query
        .split_whitespace()
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Creates `path` if missing (never truncating it) and makes it `0600` on
/// Unix.
fn create_file_private(path: &Path) -> Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    drop(opts.open(path)?);
    restrict_if_present(path)
}

/// Makes an existing file `0600` on Unix; a missing file is fine.
fn restrict_if_present(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            other => other?,
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Creates a directory (and parents) with `0700` permissions on Unix.
fn create_dir_private(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("posthutch-store-{tag}-{}", std::process::id()))
    }

    #[test]
    fn migrates_and_reports_version() {
        let dir = temp_dir("mig");
        let store = Store::open(&dir).unwrap();
        let v: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn insert_search_and_body_roundtrip() {
        let dir = temp_dir("insert");
        let mut store = Store::open(&dir).unwrap();
        let account = store
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me@x",
                display_name: None,
            })
            .unwrap();
        let mbox = store
            .add_mailbox(account, "INBOX", Some("\\Inbox"))
            .unwrap();

        let id = store
            .insert_message(&NewMessage {
                mailbox_id: mbox,
                uid: Some(1),
                message_id: Some("abc@x"),
                subject: Some("Quarterly report"),
                from_addr: Some("alice@x"),
                from_name: Some("Alice"),
                date: Some(1_000),
                body: Some(b"the full report body"),
                recipients_fts: Some("me@x"),
                body_fts: Some("the full report body"),
                ..NewMessage::default()
            })
            .unwrap();

        assert_eq!(store.message_count(mbox).unwrap(), 1);
        assert_eq!(
            store.load_body(id).unwrap().as_deref(),
            Some(&b"the full report body"[..])
        );

        // FTS finds it by subject and by body.
        assert_eq!(store.search("report").unwrap(), vec![id]);
        assert_eq!(store.search("quarterly").unwrap(), vec![id]);
        assert_eq!(store.search("nonexistent").unwrap(), Vec::<i64>::new());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fts_operators_are_literal() {
        // A query full of FTS5 syntax must not error or inject; it just matches
        // nothing here.
        let dir = temp_dir("fts");
        let store = Store::open(&dir).unwrap();
        assert_eq!(
            store.search("foo OR bar AND (baz*)").unwrap(),
            Vec::<i64>::new()
        );
        assert_eq!(
            store.search("\"; DROP TABLE messages;--").unwrap(),
            Vec::<i64>::new()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flags_roundtrip() {
        let f = MessageFlags {
            seen: true,
            flagged: true,
            deleted: true,
            ..MessageFlags::default()
        };
        assert_eq!(flags_from_bits(flags_to_bits(f)), f);
    }

    #[test]
    fn pending_actions_queue() {
        let dir = temp_dir("pending");
        let store = Store::open(&dir).unwrap();
        let account = store
            .add_account(&NewAccount {
                kind: AccountKind::Pop3,
                email: "p@x",
                display_name: None,
            })
            .unwrap();
        store
            .enqueue_action(account, "delete", "{\"uid\":5}")
            .unwrap();
        assert_eq!(store.pending_action_count().unwrap(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Phase 8 #9: the index, its WAL and SHM, and the data directory are
    /// private to the user, also for a database an older build left `0644`.
    #[cfg(unix)]
    #[test]
    fn index_wal_and_shm_are_private_also_after_upgrade() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = temp_dir("perms");
        let _ = std::fs::remove_dir_all(&dir);
        let check = |dir: &Path| {
            assert_eq!(mode(dir), 0o700);
            for name in ["index.sqlite", "index.sqlite-wal", "index.sqlite-shm"] {
                let p = dir.join(name);
                assert!(p.exists(), "{name} missing");
                assert_eq!(mode(&p), 0o600, "{name}");
            }
        };
        {
            let store = Store::open(&dir).unwrap();
            store
                .add_account(&NewAccount {
                    kind: AccountKind::Imap,
                    email: "me@x",
                    display_name: None,
                })
                .unwrap();
            check(&dir);
        }
        // A store left world-readable by an older build is tightened on open.
        for name in ["index.sqlite", "index.sqlite-wal", "index.sqlite-shm"] {
            let p = dir.join(name);
            if p.exists() {
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
        }
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        {
            let store = Store::open(&dir).unwrap();
            assert_eq!(store.accounts().unwrap().len(), 1);
            check(&dir);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
