//! Secret storage: the OS keychain in production, an in-memory map in tests.
//!
//! Secrets are addressed by a [`SecretId`] (account key + kind), mapped to a
//! keychain item with service `posthutch.<kind>` and account `<account key>`.
//! Values are returned only as [`SecretString`].

use std::collections::HashMap;
use std::sync::Mutex;

use secrecy::{ExposeSecret, SecretString};

use crate::AuthError;

/// What kind of secret an item holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretKind {
    /// An account password.
    Password,
    /// An OAuth2 refresh token.
    OAuthRefreshToken,
}

impl SecretKind {
    fn label(self) -> &'static str {
        match self {
            SecretKind::Password => "password",
            SecretKind::OAuthRefreshToken => "oauth-refresh",
        }
    }
}

/// Identifies one stored secret. The account key is an opaque, non-secret
/// string such as `imap:alice@example.com@imap.example.com`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretId {
    account_key: String,
    kind: SecretKind,
}

impl SecretId {
    /// Builds an id. The account key must be non-empty and free of control
    /// characters (it becomes a keychain attribute).
    pub fn new(account_key: impl Into<String>, kind: SecretKind) -> Result<Self, AuthError> {
        let account_key = account_key.into();
        if account_key.is_empty() {
            return Err(AuthError::Empty {
                field: "account key",
            });
        }
        if account_key.chars().any(char::is_control) {
            return Err(AuthError::ForbiddenCharacter {
                field: "account key",
            });
        }
        Ok(Self { account_key, kind })
    }

    /// Keychain service name: `posthutch.<kind>`.
    #[must_use]
    pub fn service(&self) -> String {
        format!("{}.{}", posthutch_core::SYSTEM_ID, self.kind.label())
    }

    /// Legacy keychain service name from before the Posthutch+ re-brand.
    #[must_use]
    pub fn legacy_service(&self) -> String {
        format!("xmailplus.{}", self.kind.label())
    }

    /// Keychain account attribute.
    #[must_use]
    pub fn account(&self) -> &str {
        &self.account_key
    }
}

/// A place secrets live. Implementations must never log values.
pub trait SecretStore: Send + Sync {
    /// Reads a secret, or `None` if absent.
    fn get(&self, id: &SecretId) -> Result<Option<SecretString>, AuthError>;
    /// Creates or replaces a secret.
    fn set(&self, id: &SecretId, value: &SecretString) -> Result<(), AuthError>;
    /// Deletes a secret (no error if absent).
    fn delete(&self, id: &SecretId) -> Result<(), AuthError>;
}

/// The OS keychain via the `keyring-core` ecosystem (macOS Keychain today;
/// other platforms report [`AuthError::Keychain`] until their store is wired
/// up). Items are generic passwords: service `posthutch.<kind>`, account
/// `<account key>`.
#[derive(Debug, Clone)]
pub struct KeychainStore {
    #[cfg(target_os = "macos")]
    inner: std::sync::Arc<apple_native_keyring_store::keychain::Store>,
    #[cfg(target_os = "windows")]
    inner: std::sync::Arc<windows_native_keyring_store::Store>,
}

impl KeychainStore {
    /// Opens the user's OS credential store (macOS Keychain / Windows Credential Manager).
    pub fn new() -> Result<Self, AuthError> {
        #[cfg(target_os = "macos")]
        {
            let inner =
                apple_native_keyring_store::keychain::Store::new().map_err(|e| keychain_err(&e))?;
            Ok(Self { inner })
        }
        #[cfg(target_os = "windows")]
        {
            let inner = windows_native_keyring_store::Store::new().map_err(|e| keychain_err(&e))?;
            Ok(Self { inner })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Err(AuthError::Keychain(
                "no keychain backend for this platform yet".to_owned(),
            ))
        }
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn entry_for_service(
        &self,
        service: &str,
        account: &str,
    ) -> Result<keyring_core::Entry, AuthError> {
        use keyring_core::api::CredentialStoreApi as _;
        self.inner
            .build(service, account, None)
            .map_err(|e| keychain_err(&e))
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn entry(&self, id: &SecretId) -> Result<keyring_core::Entry, AuthError> {
        self.entry_for_service(&id.service(), id.account())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[allow(clippy::unused_self)]
    fn entry(&self, _id: &SecretId) -> Result<keyring_core::Entry, AuthError> {
        Err(AuthError::Keychain(
            "no keychain backend for this platform yet".to_owned(),
        ))
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn legacy_entry(&self, id: &SecretId) -> Result<keyring_core::Entry, AuthError> {
        self.entry_for_service(&id.legacy_service(), id.account())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[allow(clippy::unused_self)]
    fn legacy_entry(&self, _id: &SecretId) -> Result<keyring_core::Entry, AuthError> {
        Err(AuthError::Keychain(
            "no keychain backend for this platform yet".to_owned(),
        ))
    }
}

/// Converts a keychain error to a fixed description. Variants that carry data
/// bytes (which could be secret material) are never formatted.
fn keychain_err(e: &keyring_core::Error) -> AuthError {
    use keyring_core::Error as E;
    let what = match e {
        E::PlatformFailure(_) => "platform failure",
        E::NoStorageAccess(_) => "no access to the keychain",
        E::NoEntry => "no such item",
        E::BadEncoding(_) => "stored value is not UTF-8",
        E::BadDataFormat(..) | E::BadStoreFormat(_) => "stored data is malformed",
        E::TooLong(..) => "value too long for the keychain",
        E::Invalid(..) => "invalid keychain attribute",
        E::Ambiguous(_) => "ambiguous keychain item",
        E::NoDefaultStore => "no keychain available on this platform",
        _ => "unsupported keychain operation",
    };
    AuthError::Keychain(what.to_owned())
}

impl SecretStore for KeychainStore {
    fn get(&self, id: &SecretId) -> Result<Option<SecretString>, AuthError> {
        match self.entry(id)?.get_password() {
            Ok(v) => Ok(Some(SecretString::from(v))),
            Err(keyring_core::Error::NoEntry) => {
                // Fall back to legacy XMail+ keychain service name for seamless migration.
                match self.legacy_entry(id)?.get_password() {
                    Ok(v) => Ok(Some(SecretString::from(v))),
                    Err(keyring_core::Error::NoEntry) => Ok(None),
                    Err(keyring_core::Error::BadEncoding(mut bytes)) => {
                        zeroize::Zeroize::zeroize(&mut bytes);
                        Err(AuthError::NotUtf8)
                    }
                    Err(e) => Err(keychain_err(&e)),
                }
            }
            Err(keyring_core::Error::BadEncoding(mut bytes)) => {
                zeroize::Zeroize::zeroize(&mut bytes);
                Err(AuthError::NotUtf8)
            }
            Err(e) => Err(keychain_err(&e)),
        }
    }

    fn set(&self, id: &SecretId, value: &SecretString) -> Result<(), AuthError> {
        self.entry(id)?
            .set_password(value.expose_secret())
            .map_err(|e| keychain_err(&e))
    }

    fn delete(&self, id: &SecretId) -> Result<(), AuthError> {
        match self.entry(id)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(keychain_err(&e)),
        }
    }
}

/// An in-memory store for tests and ephemeral sessions. Values are
/// [`SecretString`]s, zeroized on drop.
#[derive(Debug, Default)]
pub struct MemoryStore {
    inner: Mutex<HashMap<SecretId, SecretString>>,
}

impl MemoryStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<SecretId, SecretString>>, AuthError> {
        self.inner
            .lock()
            .map_err(|_| AuthError::Keychain("memory store lock poisoned".into()))
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, id: &SecretId) -> Result<Option<SecretString>, AuthError> {
        Ok(self.lock()?.get(id).cloned())
    }

    fn set(&self, id: &SecretId, value: &SecretString) -> Result<(), AuthError> {
        self.lock()?.insert(id.clone(), value.clone());
        Ok(())
    }

    fn delete(&self, id: &SecretId) -> Result<(), AuthError> {
        self.lock()?.remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn ids_use_the_system_stem_and_reject_controls() {
        let id = SecretId::new("imap:a@x", SecretKind::Password).unwrap();
        assert_eq!(id.service(), "posthutch.password");
        assert!(!id.service().contains('+'));
        assert!(SecretId::new("a\nb", SecretKind::Password).is_err());
        assert!(SecretId::new("", SecretKind::Password).is_err());
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryStore::new();
        let id = SecretId::new("imap:a@x", SecretKind::Password).unwrap();
        assert!(store.get(&id).unwrap().is_none());
        store.set(&id, &SecretString::from("pw")).unwrap();
        assert_eq!(store.get(&id).unwrap().unwrap().expose_secret(), "pw");
        store.delete(&id).unwrap();
        assert!(store.get(&id).unwrap().is_none());
        // Debug output of the store never shows the value.
        store.set(&id, &SecretString::from("pw-visible?")).unwrap();
        assert!(!format!("{store:?}").contains("pw-visible?"));
    }

    /// Touches the real login keychain; opt-in only (may prompt).
    #[test]
    #[ignore = "touches the real OS keychain; run with POSTHUTCH_KEYCHAIN_TEST=1 --ignored"]
    fn keychain_roundtrip() {
        if std::env::var_os("POSTHUTCH_KEYCHAIN_TEST").is_none() {
            return;
        }
        let store = KeychainStore::new().unwrap();
        let id = SecretId::new("test:keychain-roundtrip", SecretKind::Password).unwrap();
        store
            .set(&id, &SecretString::from("synthetic-test-secret"))
            .unwrap();
        assert_eq!(
            store.get(&id).unwrap().unwrap().expose_secret(),
            "synthetic-test-secret"
        );
        store.delete(&id).unwrap();
        assert!(store.get(&id).unwrap().is_none());
    }
}
