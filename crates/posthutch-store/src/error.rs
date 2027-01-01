//! Store errors.

/// Anything that can go wrong talking to the local store.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// A SQLite-level error.
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// A filesystem error from the blob store.
    #[error("blob store I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// A blob was requested whose contents do not match its content-address
    /// (on-disk corruption or tampering).
    #[error("blob {0} failed its content-address check")]
    BlobCorrupt(String),

    /// A caller-supplied value was rejected (names the field, never echoes
    /// the value).
    #[error("invalid value: {0}")]
    Invalid(&'static str),

    /// The database schema is newer than this build understands.
    #[error("database schema version {found} is newer than supported version {supported}")]
    SchemaTooNew { found: i64, supported: i64 },
}

/// Convenient result alias.
pub type Result<T> = std::result::Result<T, StoreError>;
