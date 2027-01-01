//! Auth errors. No variant ever carries a secret value.

/// Anything that can go wrong building SASL data or touching the keychain.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AuthError {
    /// A field contained a forbidden character (NUL, CR, LF, or a mechanism
    /// separator). `field` names the field, never its value.
    #[error("{field} contains a forbidden control character")]
    ForbiddenCharacter {
        /// Which field (e.g. `"username"`, `"password"`).
        field: &'static str,
    },

    /// A field was empty where a value is required.
    #[error("{field} must not be empty")]
    Empty {
        /// Which field.
        field: &'static str,
    },

    /// The OS keychain reported an error. The message comes from the keychain
    /// layer and contains no secret.
    #[error("keychain error: {0}")]
    Keychain(String),

    /// The stored secret was not valid UTF-8.
    #[error("stored secret is not valid UTF-8")]
    NotUtf8,
}
