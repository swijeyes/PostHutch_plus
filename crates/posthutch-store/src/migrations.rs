//! Schema migrations driven by SQLite's `user_version`.
//!
//! `MIGRATIONS[i]` upgrades the database from `user_version = i` to `i + 1`.
//! Migrations run inside a transaction and are append-only: never edit an
//! existing migration, only add a new one.

use rusqlite::Connection;

use crate::error::{Result, StoreError};

/// The schema version this build targets (equals `MIGRATIONS.len()`).
pub const SCHEMA_VERSION: i64 = 11;

/// Ordered migration scripts. Index 0 takes a fresh (version 0) database to
/// version 1.
const MIGRATIONS: &[&str] = &[
    // v0 -> v1: initial schema.
    r"
    CREATE TABLE accounts (
        id           INTEGER PRIMARY KEY,
        kind         TEXT    NOT NULL CHECK (kind IN ('imap', 'pop3')),
        email        TEXT    NOT NULL,
        display_name TEXT,
        created_at   INTEGER NOT NULL
    );

    CREATE TABLE mailboxes (
        id          INTEGER PRIMARY KEY,
        account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        name        TEXT    NOT NULL,
        special_use TEXT,
        uidvalidity INTEGER,
        UNIQUE (account_id, name)
    );

    CREATE TABLE messages (
        id          INTEGER PRIMARY KEY,
        mailbox_id  INTEGER NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
        uid         INTEGER,
        message_id  TEXT,
        in_reply_to TEXT,
        thread_key  TEXT,
        subject     TEXT,
        from_name   TEXT,
        from_addr   TEXT,
        date        INTEGER,
        size        INTEGER NOT NULL DEFAULT 0,
        flags       INTEGER NOT NULL DEFAULT 0,
        body_blob   TEXT,
        UNIQUE (mailbox_id, uid)
    );
    CREATE INDEX idx_messages_mailbox ON messages(mailbox_id, date);
    CREATE INDEX idx_messages_msgid   ON messages(message_id);
    CREATE INDEX idx_messages_thread  ON messages(thread_key);

    CREATE TABLE message_refs (
        message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
        position   INTEGER NOT NULL,
        ref_id     TEXT    NOT NULL,
        PRIMARY KEY (message_id, position)
    );

    CREATE TABLE attachments (
        id           INTEGER PRIMARY KEY,
        message_id   INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
        filename     TEXT,
        content_type TEXT    NOT NULL,
        content_id   TEXT,
        is_inline    INTEGER NOT NULL DEFAULT 0,
        size         INTEGER NOT NULL DEFAULT 0,
        blob_id      TEXT    NOT NULL
    );
    CREATE INDEX idx_attachments_message ON attachments(message_id);

    CREATE TABLE pending_actions (
        id         INTEGER PRIMARY KEY,
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        kind       TEXT    NOT NULL,
        payload    TEXT    NOT NULL,
        created_at INTEGER NOT NULL,
        attempts   INTEGER NOT NULL DEFAULT 0
    );

    CREATE TABLE seen_contacts (
        address   TEXT PRIMARY KEY,
        name      TEXT,
        last_seen INTEGER NOT NULL,
        uses      INTEGER NOT NULL DEFAULT 1
    );

    CREATE VIRTUAL TABLE messages_fts USING fts5 (
        subject,
        sender,
        recipients,
        body,
        tokenize = 'unicode61 remove_diacritics 2'
    );
    ",
    // v1 -> v2: IMAP sync state (Phase 2) and action-queue bookkeeping.
    r"
    ALTER TABLE mailboxes ADD COLUMN display_name  TEXT;
    ALTER TABLE mailboxes ADD COLUMN delimiter     TEXT;
    ALTER TABLE mailboxes ADD COLUMN highestmodseq INTEGER;
    ALTER TABLE mailboxes ADD COLUMN uidnext       INTEGER;
    ALTER TABLE messages  ADD COLUMN modseq        INTEGER;
    ALTER TABLE messages  ADD COLUMN internal_date INTEGER;
    ALTER TABLE pending_actions ADD COLUMN state TEXT NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending', 'failed'));
    ALTER TABLE pending_actions ADD COLUMN last_error TEXT;
    CREATE INDEX idx_pending_actions_account ON pending_actions(account_id, state, id);
    ",
    // v2 -> v3: POP3 UIDL tracking and the SMTP outbox (Phase 3).
    r"
    CREATE TABLE pop3_uidls (
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        uidl       TEXT    NOT NULL,
        message_id INTEGER REFERENCES messages(id) ON DELETE SET NULL,
        first_seen INTEGER NOT NULL,
        on_server  INTEGER NOT NULL DEFAULT 1,
        PRIMARY KEY (account_id, uidl)
    );

    CREATE TABLE outbox (
        id              INTEGER PRIMARY KEY,
        account_id      INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        message_id      TEXT    NOT NULL,
        blob            TEXT    NOT NULL,
        envelope_from   TEXT    NOT NULL,
        recipients      TEXT    NOT NULL,
        state           TEXT    NOT NULL DEFAULT 'queued'
            CHECK (state IN ('queued', 'sending', 'sent', 'failed')),
        attempts        INTEGER NOT NULL DEFAULT 0,
        next_attempt_at INTEGER NOT NULL,
        last_error      TEXT,
        created_at      INTEGER NOT NULL,
        sent_at         INTEGER,
        UNIQUE (account_id, message_id)
    );
    CREATE INDEX idx_outbox_due ON outbox(account_id, state, next_attempt_at);
    ",
    // v3 -> v4: account settings, hidden rows (optimistic moves/deletes that
    // can still be undone), held actions (undo window), the paged-list index,
    // and per-sender remote-content opt-in (Phase 4).
    r"
    ALTER TABLE accounts ADD COLUMN settings TEXT;
    ALTER TABLE messages ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE pending_actions ADD COLUMN not_before INTEGER NOT NULL DEFAULT 0;
    CREATE INDEX idx_messages_list ON messages(mailbox_id, hidden, date DESC, id DESC);
    CREATE TABLE remote_content_senders (
        address  TEXT    PRIMARY KEY COLLATE NOCASE,
        added_at INTEGER NOT NULL
    );
    ",
    // v4 -> v5: indexes for the other list sort orders and unread counts, so
    // every window of a 100k mailbox is an index walk (perf_100k benchmark).
    // The expressions match `ListSort::order_by` exactly.
    r"
    CREATE INDEX idx_messages_list_from ON messages
        (mailbox_id, hidden, COALESCE(from_name, from_addr) COLLATE NOCASE, id);
    CREATE INDEX idx_messages_list_subject ON messages
        (mailbox_id, hidden, subject COLLATE NOCASE, id);
    CREATE INDEX idx_messages_list_size ON messages (mailbox_id, hidden, size, id);
    CREATE INDEX idx_messages_flags ON messages (mailbox_id, hidden, flags);
    ",
    // v5 -> v6: compose (Phase 5): drafts (the typed draft is the source of
    // truth; a rendered copy is filed in the Drafts mailbox), attachments
    // staged for compose, per-account plain-text signatures, and app
    // preferences (send-undo delay, Pine-purist mode). No secrets.
    r"
    CREATE TABLE drafts (
        id               INTEGER PRIMARY KEY,
        account_id       INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        payload          TEXT    NOT NULL,
        message_id       TEXT,
        append_action_id INTEGER,
        outbox_id        INTEGER REFERENCES outbox(id) ON DELETE SET NULL,
        created_at       INTEGER NOT NULL,
        updated_at       INTEGER NOT NULL
    );
    CREATE INDEX idx_drafts_account ON drafts(account_id, updated_at);
    CREATE INDEX idx_drafts_outbox ON drafts(outbox_id);

    CREATE TABLE staged_attachments (
        id           INTEGER PRIMARY KEY,
        blob         TEXT    NOT NULL,
        filename     TEXT    NOT NULL,
        content_type TEXT    NOT NULL,
        size         INTEGER NOT NULL,
        created_at   INTEGER NOT NULL
    );

    CREATE TABLE signatures (
        account_id INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
        body       TEXT    NOT NULL,
        updated_at INTEGER NOT NULL
    );

    CREATE TABLE preferences (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    ",
    // v6 -> v7: address completion (ADR-0048). The unused global
    // `seen_contacts` becomes per-account `contacts` (removed with the
    // account). Senders of stored mail arrive by trigger with `uses = 0`;
    // each send adds one use per recipient. Addresses are kept lower-case.
    r"
    DROP TABLE seen_contacts;
    CREATE TABLE contacts (
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        address    TEXT    NOT NULL,
        name       TEXT,
        last_seen  INTEGER NOT NULL,
        uses       INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (account_id, address)
    ) WITHOUT ROWID;
    CREATE INDEX idx_contacts_rank ON contacts(account_id, uses DESC, last_seen DESC);

    CREATE TRIGGER contacts_from_message AFTER INSERT ON messages
    WHEN NEW.from_addr IS NOT NULL AND NEW.from_addr <> ''
    BEGIN
        INSERT INTO contacts (account_id, address, name, last_seen, uses)
        SELECT account_id, lower(NEW.from_addr), NEW.from_name, COALESCE(NEW.date, 0), 0
        FROM mailboxes WHERE id = NEW.mailbox_id
        ON CONFLICT (account_id, address) DO UPDATE SET
            name = COALESCE(excluded.name, contacts.name),
            last_seen = MAX(contacts.last_seen, excluded.last_seen);
    END;

    INSERT INTO contacts (account_id, address, name, last_seen, uses)
    SELECT mb.account_id, lower(m.from_addr), MAX(m.from_name), MAX(COALESCE(m.date, 0)), 0
    FROM messages m JOIN mailboxes mb ON mb.id = m.mailbox_id
    WHERE m.from_addr IS NOT NULL AND m.from_addr <> ''
    GROUP BY mb.account_id, lower(m.from_addr);
    ",
    // v7 -> v8: Phase 6. The FTS `sender` column gets the display name too
    // (`from:ann` finds "Ann Smith"). New-mail detection (ADR-0058): rows
    // inserted from now on are `arrival_pending` until the arrival pass
    // (filters, then notification) has seen them; existing rows and existing
    // accounts are already settled, so nothing old is filtered or announced.
    // Basic filters (ADR-0057): match a header, then move, flag, or mark read.
    r"
    UPDATE messages_fts SET sender = (
        SELECT trim(COALESCE(m.from_name, '') || ' ' || COALESCE(m.from_addr, ''))
        FROM messages m WHERE m.id = messages_fts.rowid);

    ALTER TABLE messages ADD COLUMN arrival_pending INTEGER NOT NULL DEFAULT 1;
    UPDATE messages SET arrival_pending = 0;
    CREATE INDEX idx_messages_arrival ON messages(mailbox_id) WHERE arrival_pending = 1;
    ALTER TABLE accounts ADD COLUMN arrivals_primed INTEGER NOT NULL DEFAULT 0;
    UPDATE accounts SET arrivals_primed = 1;

    CREATE TABLE filters (
        id                INTEGER PRIMARY KEY,
        account_id        INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        position          INTEGER NOT NULL,
        enabled           INTEGER NOT NULL DEFAULT 1,
        field             TEXT    NOT NULL CHECK (field IN ('from', 'to', 'subject')),
        pattern           TEXT    NOT NULL,
        action            TEXT    NOT NULL CHECK (action IN ('move', 'flag', 'mark_read')),
        target_mailbox_id INTEGER REFERENCES mailboxes(id) ON DELETE SET NULL
    );
    CREATE INDEX idx_filters_account ON filters(account_id, position);
    ",
    // v8 -> v9: the user's choice of Archive / Trash / Junk folder per
    // account (ADR-0072). A chosen folder takes the role; the server's
    // SPECIAL-USE flag for that role on any other folder is then ignored.
    // One folder holds at most one chosen role.
    r"
    CREATE TABLE mailbox_roles (
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        special    TEXT    NOT NULL CHECK (special IN ('\Archive', '\Trash', '\Junk')),
        mailbox_id INTEGER NOT NULL UNIQUE REFERENCES mailboxes(id) ON DELETE CASCADE,
        PRIMARY KEY (account_id, special)
    );
    ",
    // v9 -> v10 (0.2): an attachment flag for the list's Attachments column.
    // Rows stored before 0.2 read as "no attachments" until re-synced.
    r"
    ALTER TABLE messages ADD COLUMN has_attachments INTEGER NOT NULL DEFAULT 0;
    ",
    // v10 -> v11 (0.5): smart mailboxes (ADR-0080). Date-ordered partial
    // indexes over visible rows, visible unread rows, and visible flagged
    // rows, each carrying `mailbox_id`, so a cross-account window walks one
    // index. The predicates match `SmartMailbox::clause` term for term. The
    // other sort orders get one covering index each over visible rows
    // (sort key, id, mailbox, flags), expressions matching
    // `ListSort::order_by` exactly.
    r"
    CREATE INDEX idx_messages_smart_from ON messages
        (COALESCE(from_name, from_addr) COLLATE NOCASE, id, mailbox_id, flags) WHERE hidden = 0;
    CREATE INDEX idx_messages_smart_subject ON messages
        (subject COLLATE NOCASE, id, mailbox_id, flags) WHERE hidden = 0;
    CREATE INDEX idx_messages_smart_size ON messages
        (size, id, mailbox_id, flags) WHERE hidden = 0;
    CREATE INDEX idx_messages_smart_all ON messages
        (date DESC, id DESC, mailbox_id) WHERE hidden = 0;
    CREATE INDEX idx_messages_smart_unread ON messages
        (date DESC, id DESC, mailbox_id) WHERE hidden = 0 AND (flags & 1) = 0;
    CREATE INDEX idx_messages_smart_flagged ON messages
        (date DESC, id DESC, mailbox_id) WHERE hidden = 0 AND (flags & 4) != 0;
    ",
];

/// Applies pragmas and any outstanding migrations. Idempotent.
pub(crate) fn migrate(conn: &Connection) -> Result<()> {
    apply_pragmas(conn)?;

    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if current > SCHEMA_VERSION {
        return Err(StoreError::SchemaTooNew {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }

    for (idx, script) in MIGRATIONS.iter().enumerate() {
        let target = i64::try_from(idx).unwrap_or(i64::MAX) + 1;
        if current < target {
            // The version bump is inside the same transaction as the script,
            // so a crash can never leave a half-applied migration recorded as
            // done (or a done migration re-run). `user_version` cannot be
            // parameterised; `target` is a trusted i64 we computed, never
            // user input.
            if let Err(e) = conn.execute_batch(&format!(
                "BEGIN;\n{script}\nPRAGMA user_version = {target};\nCOMMIT;"
            )) {
                // Leave no open transaction behind on failure.
                let _ = conn.execute_batch("ROLLBACK;");
                return Err(e.into());
            }
        }
    }
    Ok(())
}

/// Security and durability pragmas (plan, Section 9.4).
fn apply_pragmas(conn: &Connection) -> Result<()> {
    // trusted_schema OFF: do not run functions/vtabs referenced by the schema
    // unless explicitly allow-listed.
    conn.pragma_update(None, "trusted_schema", "OFF")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(())
}
