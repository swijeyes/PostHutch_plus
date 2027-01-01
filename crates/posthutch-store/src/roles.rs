//! The user's Archive / Trash / Junk folder choices (ADR-0072). Reads of
//! mailboxes (`mailboxes`, `mailbox`, `mailbox_by_name`, `message_detail`)
//! report the effective role; this module stores the choices and exposes
//! the server's own flags so the UI can show "Automatic (server: …)".

use rusqlite::{params, OptionalExtension};

use crate::{Result, Store, StoreError};

/// SPECIAL-USE names the user may assign.
pub(crate) const ASSIGNABLE_ROLES: [&str; 3] = ["\\Archive", "\\Trash", "\\Junk"];

impl Store {
    /// Assigns `special` (one of [`ASSIGNABLE_ROLES`]) to `mailbox_id`, or
    /// with `None` returns the role to the server's choice. The mailbox
    /// must belong to the account and must not already hold another chosen
    /// role.
    pub fn set_mailbox_role(
        &mut self,
        account_id: i64,
        special: &str,
        mailbox_id: Option<i64>,
    ) -> Result<()> {
        let special = ASSIGNABLE_ROLES
            .iter()
            .find(|r| r.eq_ignore_ascii_case(special))
            .ok_or(StoreError::Invalid("mailbox role"))?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM mailbox_roles WHERE account_id = ?1 AND special = ?2",
            params![account_id, special],
        )?;
        if let Some(id) = mailbox_id {
            let owner: Option<i64> = tx
                .query_row(
                    "SELECT account_id FROM mailboxes WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            if owner != Some(account_id) {
                return Err(StoreError::Invalid("mailbox_id"));
            }
            let taken: Option<String> = tx
                .query_row(
                    "SELECT special FROM mailbox_roles WHERE mailbox_id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            if taken.is_some() {
                return Err(StoreError::Invalid("mailbox_id (already has another role)"));
            }
            tx.execute(
                "INSERT INTO mailbox_roles (account_id, special, mailbox_id) VALUES (?1, ?2, ?3)",
                params![account_id, special, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The user's choices for an account: (special, mailbox id).
    pub fn mailbox_role_choices(&self, account_id: i64) -> Result<Vec<(String, i64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT special, mailbox_id FROM mailbox_roles WHERE account_id = ?1")?;
        let rows = stmt
            .query_map(params![account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The folder the server itself flags with `special`, ignoring the
    /// user's choices.
    pub fn server_role_mailbox(&self, account_id: i64, special: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM mailboxes WHERE account_id = ?1 AND special_use = ?2 COLLATE NOCASE
                 ORDER BY id LIMIT 1",
                params![account_id, special],
                |r| r.get(0),
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::assert_is_empty)]
    use crate::{AccountKind, NewAccount, Store};

    #[test]
    fn a_chosen_folder_takes_the_role_and_the_server_flag_yields() {
        let dir = std::env::temp_dir().join(format!("posthutch-roles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Store::open(&dir).unwrap();
        let a = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me@x",
                display_name: None,
            })
            .unwrap();
        let b = s
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me2@x",
                display_name: None,
            })
            .unwrap();
        let server_trash = s.add_mailbox(a, "Deleted Items", Some("\\Trash")).unwrap();
        let bin = s.add_mailbox(a, "Bin", None).unwrap();
        let old = s.add_mailbox(a, "Old", None).unwrap();
        let foreign = s.add_mailbox(b, "Elsewhere", None).unwrap();
        let role = |s: &Store, id| s.mailbox(id).unwrap().unwrap().special_use;

        assert_eq!(role(&s, server_trash).as_deref(), Some("\\Trash"));
        s.set_mailbox_role(a, "\\Trash", Some(bin)).unwrap();
        assert_eq!(role(&s, bin).as_deref(), Some("\\Trash"));
        assert_eq!(role(&s, server_trash), None, "the server's Trash yields");
        assert_eq!(
            s.mailboxes(a)
                .unwrap()
                .iter()
                .filter(|m| m.special_use.as_deref() == Some("\\Trash"))
                .count(),
            1
        );
        assert_eq!(
            s.server_role_mailbox(a, "\\Trash").unwrap(),
            Some(server_trash)
        );
        // One role per folder, same account only, known roles only.
        assert!(s.set_mailbox_role(a, "\\Archive", Some(bin)).is_err());
        assert!(s.set_mailbox_role(a, "\\Archive", Some(foreign)).is_err());
        assert!(s.set_mailbox_role(a, "\\Sent", Some(old)).is_err());
        s.set_mailbox_role(a, "\\Archive", Some(old)).unwrap();
        assert_eq!(s.mailbox_role_choices(a).unwrap().len(), 2);
        // Back to automatic.
        s.set_mailbox_role(a, "\\Trash", None).unwrap();
        assert_eq!(role(&s, server_trash).as_deref(), Some("\\Trash"));
        assert_eq!(role(&s, bin), None);
        // A deleted folder drops its choice.
        s.remove_mailbox(old).unwrap();
        assert!(s.mailbox_role_choices(a).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
