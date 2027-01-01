//! Content-addressed blob store for message bodies and attachments.
//!
//! Each blob is stored at `blobs/<aa>/<sha256-hex>`, where `aa` is the first
//! byte of the hash. Content addressing deduplicates identical parts and lets
//! us verify integrity on read. Directories are created `0700` and files
//! `0600` (plan, Section 6.4 / 9.4).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{Result, StoreError};

/// The content address of a blob: a lowercase SHA-256 hex string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlobId(String);

impl BlobId {
    /// The hex digest.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Reconstructs a `BlobId` from a stored hex digest. The value must be
    /// exactly 64 hex digits, so a tampered or corrupt id (e.g. `../../x`)
    /// can never become a path outside the blob directory. Content integrity
    /// is verified when the blob is read via [`BlobStore::get`].
    pub fn from_hex(hex: &str) -> Result<Self> {
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(StoreError::BlobCorrupt(String::from("invalid blob id")));
        }
        Ok(Self(hex.to_ascii_lowercase()))
    }
}

impl std::fmt::Display for BlobId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A directory of content-addressed blobs.
#[derive(Debug, Clone)]
pub struct BlobStore {
    root: PathBuf,
}

impl BlobStore {
    /// Opens (creating if needed) a blob store rooted at `root`.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        create_dir_private(&root)?;
        Ok(Self { root })
    }

    /// Stores `data`, returning its content address. Writing the same bytes
    /// twice is a no-op the second time.
    ///
    /// The bytes go to a private temporary file in the shard directory that
    /// is renamed into place only after `fsync`, so a crash or a full disk
    /// never leaves a short file at the blob's address. A file already there
    /// is trusted only if it is a regular file of the right length; anything
    /// else (left by an older build or damaged) is replaced.
    pub fn put(&self, data: &[u8]) -> Result<BlobId> {
        let hex = hex_sha256(data);
        let (dir, path) = self.paths_for(&hex);
        let intact = fs::symlink_metadata(&path)
            .is_ok_and(|m| m.is_file() && u64::try_from(data.len()).is_ok_and(|n| n == m.len()));
        if !intact {
            create_dir_private(&dir)?;
            write_file_atomic(&dir, &path, &hex, data)?;
        }
        Ok(BlobId(hex))
    }

    /// Reads a blob, verifying its content address.
    pub fn get(&self, id: &BlobId) -> Result<Vec<u8>> {
        let (_, path) = self.paths_for(&id.0);
        let data = fs::read(&path)?;
        if hex_sha256(&data) != id.0 {
            return Err(StoreError::BlobCorrupt(id.0.clone()));
        }
        Ok(data)
    }

    /// Whether a blob exists.
    pub fn contains(&self, id: &BlobId) -> bool {
        self.paths_for(&id.0).1.exists()
    }

    /// Computes the sharded directory and file path for a hex digest.
    fn paths_for(&self, hex: &str) -> (PathBuf, PathBuf) {
        let shard = hex.get(0..2).unwrap_or("00");
        let dir = self.root.join(shard);
        let path = dir.join(hex);
        (dir, path)
    }
}

/// Lowercase SHA-256 hex of `data`.
fn hex_sha256(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        // Two lowercase hex nibbles per byte.
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
    }
    out
}

/// Creates a directory (and parents) with `0700` permissions on Unix.
fn create_dir_private(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    set_private_dir(dir)?;
    Ok(())
}

/// Writes a file atomically-ish with `0600` permissions on Unix.
/// Writes `data` to a fresh `0600` temporary file next to `path`, syncs it,
/// and renames it over `path`. The temporary file is removed on failure.
fn write_file_atomic(dir: &Path, path: &Path, hex: &str, data: &[u8]) -> Result<()> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".{hex}.{}.{n}.tmp", std::process::id()));
    let result = write_file_private(&tmp, data).and_then(|()| Ok(fs::rename(&tmp, path)?));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Creates a new `0600` file (never following or reusing an existing path)
/// and writes `data` to it durably.
fn write_file_private(path: &Path, data: &[u8]) -> Result<()> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(unix)]
fn set_private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_private_dir(_dir: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn put_get_roundtrip_and_dedup() {
        let tmp = std::env::temp_dir().join(format!("posthutch-blob-{}", std::process::id()));
        let store = BlobStore::open(&tmp).unwrap();

        let id1 = store.put(b"hello world").unwrap();
        let id2 = store.put(b"hello world").unwrap();
        assert_eq!(id1, id2, "identical bytes get the same address");
        assert!(store.contains(&id1));
        assert_eq!(store.get(&id1).unwrap(), b"hello world");

        // Ids that are not 64 hex digits are rejected (no path traversal).
        assert!(BlobId::from_hex("../../../../etc/passwd").is_err());
        assert!(BlobId::from_hex(&"a".repeat(63)).is_err());
        assert!(BlobId::from_hex(&format!("{}/", "a".repeat(63))).is_err());
        assert_eq!(
            BlobId::from_hex(&id1.as_str().to_ascii_uppercase()).unwrap(),
            id1
        );

        // Known SHA-256 of "hello world".
        assert_eq!(
            id1.as_str(),
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    /// Phase 8 #9/#12: a short file at a blob's address (a crash or a full
    /// disk during an older build's in-place write) is repaired by the next
    /// `put` of the same bytes instead of being trusted forever.
    #[test]
    fn a_truncated_blob_is_rewritten_not_trusted() {
        let tmp = std::env::temp_dir().join(format!("posthutch-blob-trunc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let store = BlobStore::open(&tmp).unwrap();
        let data = b"a message body that was cut short by a crash".repeat(100);
        let hex = hex_sha256(&data);
        let (dir, path) = store.paths_for(&hex);
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, data.get(..100).unwrap()).unwrap();
        let id = BlobId::from_hex(&hex).unwrap();
        assert!(matches!(store.get(&id), Err(StoreError::BlobCorrupt(_))));

        assert_eq!(store.put(&data).unwrap(), id);
        assert_eq!(store.get(&id).unwrap(), data);
        // No temporary files are left behind.
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![hex]);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = std::env::temp_dir().join(format!("posthutch-blob-perm-{}", std::process::id()));
        let store = BlobStore::open(&tmp).unwrap();
        let id = store.put(b"secret").unwrap();
        let (_, path) = store.paths_for(id.as_str());
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(&tmp);
    }
}
