//! Core domain for Posthutch+.
//!
//! This crate holds portable, UI-agnostic logic: domain types, the sync
//! engine, the offline action queue, and message threading. It depends on no
//! network or UI code so it can be shared by every platform shell.
//!
//! Phase 1 adds the shared domain model ([`model`]); later phases fill in the
//! sync engine, action queue, and threading (see `plan/plan_posthutch.md`,
//! Section 6).
#![forbid(unsafe_code)]

pub mod actions;
pub mod destructive;
pub mod keymap;
pub mod model;
pub mod search;
pub mod threading;

pub use actions::{Action, ActionDecodeError};
pub use model::{Address, Envelope, MessageFlags};

/// Human-facing product name. Use this for every display string: window
/// titles, menus, the About box, the Dock label, and notifications.
///
/// The `+` is deliberately *not* used in machine identifiers; see
/// [`SYSTEM_ID`].
pub const DISPLAY_NAME: &str = "Posthutch+";

/// Machine identifier stem. Use this for everything the system registers:
/// crate names, the executable name, bundle identifiers, keychain service
/// names, data/cache/log directories, and URL-scheme registration.
pub const SYSTEM_ID: &str = "posthutch";

/// Reverse-DNS bundle identifier.
pub const BUNDLE_ID: &str = "org.posthutch.desktop";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_name_is_branded_and_system_id_is_safe() {
        assert_eq!(DISPLAY_NAME, "Posthutch+");
        assert_eq!(SYSTEM_ID, "posthutch");
        // The system id must never contain the `+` that makes Posthutch+ unsafe in
        // identifiers, paths, and URLs.
        assert!(!SYSTEM_ID.contains('+'));
        assert!(!BUNDLE_ID.contains('+'));
    }
}
