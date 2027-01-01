//! The Pine-style keymap of the message list (plan Section 5) as data.
//!
//! SECURITY-SENSITIVE (Opus-tier; listed in `scripts/check-model-routing.sh`):
//! this decides which key fires which command, including the destructive
//! ones. The UI never hard-codes a key: it asks [`Keymap::resolve`] which
//! [`Command`] a key press means, and it builds the cheat-sheet from
//! [`Keymap::entries`], so the two cannot diverge. Whether a command needs a
//! confirmation or can be undone is decided by [`crate::destructive`], never
//! here and never by the UI.
//!
//! Rules:
//! - Keys are case-insensitive, as in Pine (`D` = `d`).
//! - A key is one printable ASCII character (not space) or one of the named
//!   keys `Tab`, `Space`, `Up`, `Down`. No modifiers: Cmd shortcuts belong
//!   to the menus.
//! - Remapping ([`Keymap::with_overrides`]) is strict: an unknown command, a
//!   malformed key, a key bound twice, or a repeated command line rejects
//!   the whole file (the previous keymap stays). Destructive commands may
//!   only be bound to character keys, never to `Tab`/`Space`/arrows, which
//!   are pressed while reading and navigating.
//! - The keys are active only when the message list has focus and no text
//!   field or sheet is being edited; that gating is the UI's job (Phase 8
//!   checklist item 11).

use std::fmt;

/// Every command of the Pine keymap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    Delete,
    Undelete,
    Reply,
    Forward,
    Archive,
    SaveToFolder,
    NextMessage,
    PreviousMessage,
    NextUnread,
    PageDown,
    PageUp,
    ToggleFlag,
    SelectByCriteria,
    SelectAll,
    Expunge,
    Compose,
    GoToFolder,
    FocusSearch,
    CycleSort,
    Zoom,
    CheatSheet,
}

/// Cheat-sheet grouping, and what kind of core call the command makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// Removes messages from view (move, delete, expunge); goes through the
    /// core's confirmation and undo policy.
    Destructive,
    /// Changes message state (flags); undoable, never confirmed.
    Flags,
    /// Opens the compose window.
    Compose,
    /// Moves the cursor or scrolls.
    Navigation,
    /// Changes the selection.
    Selection,
    /// Changes what the list shows (sort, filter, search, help).
    View,
}

/// What the cheat-sheet shows for a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandInfo {
    pub command: Command,
    /// Stable identifier used in `keymap.toml`.
    pub id: &'static str,
    /// Short title for the cheat-sheet.
    pub title: &'static str,
    /// One-line description.
    pub description: &'static str,
    pub category: Category,
    /// Acts on the whole multi-selection when there is one, else the
    /// current row.
    pub acts_on_selection: bool,
    /// Only meaningful in Pine-purist mode.
    pub purist_only: bool,
}

const fn info(
    command: Command,
    id: &'static str,
    title: &'static str,
    description: &'static str,
    category: Category,
    acts_on_selection: bool,
) -> CommandInfo {
    CommandInfo {
        command,
        id,
        title,
        description,
        category,
        acts_on_selection,
        purist_only: false,
    }
}

/// Every command, in cheat-sheet order.
pub const COMMANDS: &[CommandInfo] = &[
    info(Command::Delete, "delete", "Delete",
        "Move the selected messages to Trash (Pine-purist mode: mark them deleted). Undo with Cmd-Z.",
        Category::Destructive, true),
    info(Command::Undelete, "undelete", "Undelete",
        "Clear the deleted mark, or move the selected messages from Trash back to the Inbox.",
        Category::Destructive, true),
    info(Command::Archive, "archive", "Archive",
        "Move the selected messages to the Archive folder.",
        Category::Destructive, true),
    info(Command::SaveToFolder, "save", "Save to folder",
        "Move the selected messages to a folder you pick.",
        Category::Destructive, true),
    CommandInfo {
        purist_only: true,
        ..info(Command::Expunge, "expunge", "Expunge",
            "Permanently remove the messages marked deleted in this folder. Always asks first.",
            Category::Destructive, false)
    },
    info(Command::ToggleFlag, "toggle_flag", "Flag",
        "Flag the selected messages, or unflag them if all are flagged.",
        Category::Flags, true),
    info(Command::Reply, "reply", "Reply",
        "Reply to the current message (asks whether to reply to all).",
        Category::Compose, false),
    info(Command::Forward, "forward", "Forward",
        "Forward the current message (asks: inline or as attachment).",
        Category::Compose, false),
    info(Command::Compose, "compose", "Compose", "Write a new message.",
        Category::Compose, false),
    info(Command::NextMessage, "next", "Next", "Next message.", Category::Navigation, false),
    info(Command::PreviousMessage, "previous", "Previous", "Previous message.",
        Category::Navigation, false),
    info(Command::NextUnread, "next_unread", "Next unread", "Next unread message.",
        Category::Navigation, false),
    info(Command::PageDown, "page_down", "Page down", "Scroll the viewer down a page.",
        Category::Navigation, false),
    info(Command::PageUp, "page_up", "Page up", "Scroll the viewer up a page.",
        Category::Navigation, false),
    info(Command::GoToFolder, "go_to_folder", "Go to folder", "Open a folder you pick.",
        Category::Navigation, false),
    info(Command::SelectByCriteria, "select", "Select",
        "Select by sender, subject, date, or flag state.", Category::Selection, false),
    info(Command::SelectAll, "select_all", "Select all", "Select every message in the folder.",
        Category::Selection, false),
    info(Command::FocusSearch, "search", "Search", "Focus the search field.",
        Category::View, false),
    info(Command::CycleSort, "sort", "Sort", "Cycle the sort order.", Category::View, false),
    info(Command::Zoom, "zoom", "Zoom", "Show only unread or flagged messages (toggle).",
        Category::View, false),
    info(Command::CheatSheet, "help", "Help", "Show this cheat-sheet.", Category::View, false),
];

impl Command {
    /// The command's cheat-sheet data.
    #[must_use]
    pub fn info(self) -> &'static CommandInfo {
        COMMANDS
            .iter()
            .find(|i| i.command == self)
            .unwrap_or(&FALLBACK_INFO)
    }

    /// Looks a command up by its `keymap.toml` identifier.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Command> {
        COMMANDS.iter().find(|i| i.id == id).map(|i| i.command)
    }

    /// Whether the command removes messages from view (move/delete/expunge).
    #[must_use]
    pub fn is_destructive(self) -> bool {
        self.info().category == Category::Destructive
    }
}

// Every command is in COMMANDS (checked by a test); this only satisfies the
// no-panic rule.
const FALLBACK_INFO: CommandInfo = info(
    Command::CheatSheet,
    "help",
    "Help",
    "Show this cheat-sheet.",
    Category::View,
    false,
);

/// A key of the message-list keymap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// A printable ASCII character other than space, lowercased.
    Char(char),
    Tab,
    Space,
    Up,
    Down,
}

impl Key {
    /// Parses a key: one printable ASCII character (case-insensitive) or a
    /// named key (`Tab`, `Space`, `Up`, `Down`, case-insensitive).
    #[must_use]
    pub fn parse(s: &str) -> Option<Key> {
        let mut chars = s.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            return match c {
                ' ' => Some(Key::Space),
                '\t' => Some(Key::Tab),
                c if c.is_ascii_graphic() => Some(Key::Char(c.to_ascii_lowercase())),
                _ => None,
            };
        }
        match s.to_ascii_lowercase().as_str() {
            "tab" => Some(Key::Tab),
            "space" => Some(Key::Space),
            "up" => Some(Key::Up),
            "down" => Some(Key::Down),
            _ => None,
        }
    }

    /// Whether this is a character key (not `Tab`/`Space`/arrows).
    #[must_use]
    pub fn is_char(self) -> bool {
        matches!(self, Key::Char(_))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Char(c) => write!(f, "{c}"),
            Key::Tab => f.write_str("Tab"),
            Key::Space => f.write_str("Space"),
            Key::Up => f.write_str("Up"),
            Key::Down => f.write_str("Down"),
        }
    }
}

/// Why a keymap file was rejected (no file content is echoed beyond the
/// line number).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeymapError {
    TooLarge,
    /// A line is not `[keys]`, a comment, or `command = "keys"`.
    Syntax {
        line: usize,
    },
    UnknownCommand {
        line: usize,
    },
    BadKey {
        line: usize,
    },
    /// The same command appears on two lines.
    RepeatedCommand {
        line: usize,
    },
    /// A key is bound to two commands.
    KeyConflict {
        key: String,
    },
    /// A destructive command was bound to `Tab`, `Space`, or an arrow.
    UnsafeBinding {
        line: usize,
    },
}

impl fmt::Display for KeymapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeymapError::TooLarge => f.write_str("keymap file too large"),
            KeymapError::Syntax { line } => write!(f, "line {line}: syntax error"),
            KeymapError::UnknownCommand { line } => write!(f, "line {line}: unknown command"),
            KeymapError::BadKey { line } => write!(f, "line {line}: invalid key"),
            KeymapError::RepeatedCommand { line } => write!(f, "line {line}: command repeated"),
            KeymapError::KeyConflict { key } => write!(f, "key {key} bound twice"),
            KeymapError::UnsafeBinding { line } => {
                write!(f, "line {line}: destructive commands need a character key")
            }
        }
    }
}

impl std::error::Error for KeymapError {}

/// Largest keymap file accepted.
pub const MAX_KEYMAP_BYTES: usize = 16 * 1024;
/// Most keys per command.
pub const MAX_KEYS_PER_COMMAND: usize = 4;

/// One cheat-sheet row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub info: CommandInfo,
    pub keys: Vec<Key>,
}

/// The active key bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    /// `(command, keys)` in [`COMMANDS`] order.
    bindings: Vec<(Command, Vec<Key>)>,
}

impl Default for Keymap {
    /// Plan Section 5.
    fn default() -> Self {
        use Command as C;
        use Key::Char as K;
        let table: &[(Command, &[Key])] = &[
            (C::Delete, &[K('d')]),
            (C::Undelete, &[K('u')]),
            (C::Archive, &[K('a')]),
            (C::SaveToFolder, &[K('s')]),
            (C::Expunge, &[K('x')]),
            (C::ToggleFlag, &[K('*')]),
            (C::Reply, &[K('r')]),
            (C::Forward, &[K('f')]),
            (C::Compose, &[K('c')]),
            (C::NextMessage, &[K('n'), Key::Down]),
            (C::PreviousMessage, &[K('p'), Key::Up]),
            (C::NextUnread, &[Key::Tab]),
            (C::PageDown, &[Key::Space]),
            (C::PageUp, &[K('-')]),
            (C::GoToFolder, &[K('g')]),
            (C::SelectByCriteria, &[K(';')]),
            (C::SelectAll, &[K(':')]),
            (C::FocusSearch, &[K('/')]),
            (C::CycleSort, &[K('$')]),
            (C::Zoom, &[K('z')]),
            (C::CheatSheet, &[K('?')]),
        ];
        Self {
            bindings: COMMANDS
                .iter()
                .map(|i| {
                    let keys = table
                        .iter()
                        .find(|(c, _)| *c == i.command)
                        .map(|(_, k)| k.to_vec())
                        .unwrap_or_default();
                    (i.command, keys)
                })
                .collect(),
        }
    }
}

impl Keymap {
    /// The command bound to `key`, if any (case-insensitive).
    #[must_use]
    pub fn resolve(&self, key: Key) -> Option<Command> {
        let key = match key {
            Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
            k => k,
        };
        self.bindings
            .iter()
            .find(|(_, keys)| keys.contains(&key))
            .map(|(c, _)| *c)
    }

    /// The keys bound to `command`.
    #[must_use]
    pub fn keys_for(&self, command: Command) -> &[Key] {
        self.bindings
            .iter()
            .find(|(c, _)| *c == command)
            .map_or(&[], |(_, k)| k.as_slice())
    }

    /// The cheat-sheet: every command with its keys, in [`COMMANDS`] order.
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        COMMANDS
            .iter()
            .map(|i| Entry {
                info: *i,
                keys: self.keys_for(i.command).to_vec(),
            })
            .collect()
    }

    /// The default keymap with the overrides of a `keymap.toml` applied.
    ///
    /// Accepted syntax (a strict TOML subset): blank lines, `#` comments, an
    /// optional `[keys]` header, and `command = "k1 k2"` lines, where the
    /// value lists up to four space-separated keys (`""` unbinds). Commands
    /// not mentioned keep their default keys.
    ///
    /// # Errors
    /// Any malformed line, unknown command, bad key, repeated command, key
    /// conflict, or unsafe destructive binding rejects the whole file.
    pub fn with_overrides(text: &str) -> Result<Keymap, KeymapError> {
        if text.len() > MAX_KEYMAP_BYTES {
            return Err(KeymapError::TooLarge);
        }
        let mut map = Keymap::default();
        let mut seen: Vec<Command> = Vec::new();
        for (idx, raw) in text.lines().enumerate() {
            let line = idx + 1;
            let l = raw.trim();
            if l.is_empty() || l.starts_with('#') || l == "[keys]" {
                continue;
            }
            let (name, value) = l.split_once('=').ok_or(KeymapError::Syntax { line })?;
            let name = name.trim();
            let value = value.trim();
            let inner = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .filter(|v| !v.contains(['"', '\\']))
                .ok_or(KeymapError::Syntax { line })?;
            let command = Command::from_id(name).ok_or(KeymapError::UnknownCommand { line })?;
            if seen.contains(&command) {
                return Err(KeymapError::RepeatedCommand { line });
            }
            seen.push(command);
            let mut keys = Vec::new();
            for k in inner.split(' ').filter(|k| !k.is_empty()) {
                let key = Key::parse(k).ok_or(KeymapError::BadKey { line })?;
                if command.is_destructive() && !key.is_char() {
                    return Err(KeymapError::UnsafeBinding { line });
                }
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
            if keys.len() > MAX_KEYS_PER_COMMAND {
                return Err(KeymapError::BadKey { line });
            }
            if let Some(slot) = map.bindings.iter_mut().find(|(c, _)| *c == command) {
                slot.1 = keys;
            }
        }
        // No key may mean two things.
        let mut all: Vec<Key> = Vec::new();
        for (_, keys) in &map.bindings {
            for k in keys {
                if all.contains(k) {
                    return Err(KeymapError::KeyConflict { key: k.to_string() });
                }
                all.push(*k);
            }
        }
        Ok(map)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::assert_is_empty)]
    use super::*;

    #[test]
    fn every_command_has_info_and_a_unique_id() {
        let all = [
            Command::Delete,
            Command::Undelete,
            Command::Reply,
            Command::Forward,
            Command::Archive,
            Command::SaveToFolder,
            Command::NextMessage,
            Command::PreviousMessage,
            Command::NextUnread,
            Command::PageDown,
            Command::PageUp,
            Command::ToggleFlag,
            Command::SelectByCriteria,
            Command::SelectAll,
            Command::Expunge,
            Command::Compose,
            Command::GoToFolder,
            Command::FocusSearch,
            Command::CycleSort,
            Command::Zoom,
            Command::CheatSheet,
        ];
        assert_eq!(COMMANDS.len(), all.len());
        for c in all {
            assert_eq!(c.info().command, c);
            assert_eq!(Command::from_id(c.info().id), Some(c));
        }
    }

    #[test]
    fn default_keymap_matches_plan_section_5_and_is_case_insensitive() {
        let m = Keymap::default();
        let r = |s: &str| m.resolve(Key::parse(s).unwrap());
        assert_eq!(r("d"), Some(Command::Delete));
        assert_eq!(r("D"), Some(Command::Delete));
        assert_eq!(r("u"), Some(Command::Undelete));
        assert_eq!(r("r"), Some(Command::Reply));
        assert_eq!(r("f"), Some(Command::Forward));
        assert_eq!(r("a"), Some(Command::Archive));
        assert_eq!(r("s"), Some(Command::SaveToFolder));
        assert_eq!(r("n"), Some(Command::NextMessage));
        assert_eq!(r("Down"), Some(Command::NextMessage));
        assert_eq!(r("p"), Some(Command::PreviousMessage));
        assert_eq!(r("up"), Some(Command::PreviousMessage));
        assert_eq!(r("Tab"), Some(Command::NextUnread));
        assert_eq!(r(" "), Some(Command::PageDown));
        assert_eq!(r("Space"), Some(Command::PageDown));
        assert_eq!(r("-"), Some(Command::PageUp));
        assert_eq!(r("*"), Some(Command::ToggleFlag));
        assert_eq!(r(";"), Some(Command::SelectByCriteria));
        assert_eq!(r(":"), Some(Command::SelectAll));
        assert_eq!(r("x"), Some(Command::Expunge));
        assert_eq!(r("c"), Some(Command::Compose));
        assert_eq!(r("g"), Some(Command::GoToFolder));
        assert_eq!(r("/"), Some(Command::FocusSearch));
        assert_eq!(r("$"), Some(Command::CycleSort));
        assert_eq!(r("z"), Some(Command::Zoom));
        assert_eq!(r("?"), Some(Command::CheatSheet));
        assert_eq!(r("q"), None);
        // The defaults themselves pass the override rules.
        assert_eq!(Keymap::with_overrides("").unwrap(), m);
        assert_eq!(m.entries().len(), COMMANDS.len());
        assert!(m.entries().iter().all(|e| !e.keys.is_empty()));
    }

    #[test]
    fn keys_parse_strictly() {
        for bad in [
            "", "dd", "ctrl+d", "\u{7f}", "é", "\n", "\0", "cmd-d", "Enter",
        ] {
            assert_eq!(Key::parse(bad), None, "{bad:?}");
        }
        assert_eq!(Key::parse("TAB"), Some(Key::Tab));
        assert_eq!(Key::parse("Q"), Some(Key::Char('q')));
    }

    #[test]
    fn overrides_apply_and_bad_files_are_rejected_whole() {
        let m = Keymap::with_overrides(
            "# mine\n[keys]\ndelete = \"k\"\nnext = \"j Down\"\nzoom = \"\"\n",
        )
        .unwrap();
        assert_eq!(m.resolve(Key::Char('k')), Some(Command::Delete));
        assert_eq!(m.resolve(Key::Char('d')), None);
        assert_eq!(m.resolve(Key::Char('j')), Some(Command::NextMessage));
        assert_eq!(m.resolve(Key::Char('z')), None);
        assert!(m.keys_for(Command::Zoom).is_empty());

        let err = |t: &str| Keymap::with_overrides(t).unwrap_err();
        assert_eq!(err("delete"), KeymapError::Syntax { line: 1 });
        assert_eq!(err("delete = d"), KeymapError::Syntax { line: 1 });
        assert_eq!(err("delete = \"d\\\"\""), KeymapError::Syntax { line: 1 });
        assert_eq!(
            err("\nnuke = \"n\""),
            KeymapError::UnknownCommand { line: 2 }
        );
        assert_eq!(err("delete = \"ctrl+d\""), KeymapError::BadKey { line: 1 });
        assert_eq!(err("zoom = \"a b c e h\""), KeymapError::BadKey { line: 1 });
        assert_eq!(
            err("delete = \"k\"\ndelete = \"d\""),
            KeymapError::RepeatedCommand { line: 2 }
        );
        // Binding `d` to compose while delete keeps `d` is a conflict.
        assert_eq!(
            err("compose = \"d\""),
            KeymapError::KeyConflict { key: "d".into() }
        );
        // Destructive commands never on Space/Tab/arrows.
        for k in ["Space", "Tab", "Up", "Down"] {
            for c in ["delete", "expunge", "archive", "save", "undelete"] {
                let t = format!("page_down = \"\"\nnext_unread = \"\"\n{c} = \"{k}\"");
                assert_eq!(err(&t), KeymapError::UnsafeBinding { line: 3 }, "{c} {k}");
            }
        }
        assert_eq!(
            err(&"#".repeat(MAX_KEYMAP_BYTES + 1)),
            KeymapError::TooLarge
        );
        assert!(err("delete = \"k\"\nreply = \"k\"")
            .to_string()
            .contains('k'));
    }
}
