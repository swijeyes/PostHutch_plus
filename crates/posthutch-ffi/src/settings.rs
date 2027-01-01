//! Account settings: validation of an [`AccountConfig`] from Swift, its
//! stored JSON form (`accounts.settings`, never a secret), and conversion to
//! the protocol crates' connection configs.

use posthutch_auth::tls::{CertFingerprint, TrustPolicy};
use serde::{Deserialize, Serialize};

use crate::error::{FfiError, FfiResult};
use crate::types::{AccountConfig, AccountKind, ConnectionSecurity, Pop3Retention, ServerSettings};
use crate::validate;

/// Longest configurable POP3 retention.
const MAX_RETENTION_DAYS: u32 = 3_650;

/// Default automatic sync interval (2 minutes).
pub(crate) const DEFAULT_SYNC_INTERVAL_SECS: u32 = crate::types::DEFAULT_SYNC_INTERVAL_SECS;
/// Default IMAP IDLE push setting.
pub(crate) const DEFAULT_IMAP_PUSH: bool = crate::types::DEFAULT_IMAP_PUSH;
/// Shortest allowed non-zero automatic sync interval (30 seconds).
const MIN_SYNC_INTERVAL_SECS: u32 = 30;
/// Longest allowed automatic sync interval (24 hours).
const MAX_SYNC_INTERVAL_SECS: u32 = 86_400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredServer {
    host: String,
    port: u16,
    starttls: bool,
    username: String,
    pin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSettings {
    version: u32,
    incoming: StoredServer,
    smtp: Option<StoredServer>,
    /// `None` = never; `Some(0)` = delete immediately; `Some(n)` = n days.
    retention_days: Option<u32>,
    /// Account label (0.2); absent in settings written by 0.1.
    #[serde(default)]
    account_name: Option<String>,
    /// Automatic sync interval in seconds (`0` = manual only); absent in
    /// settings written before per-account sync cadence.
    #[serde(default)]
    sync_interval_secs: Option<u32>,
    /// Use IMAP IDLE push for instant INBOX updates; absent in settings
    /// written before IMAP push support.
    #[serde(default)]
    imap_push: Option<bool>,
}

fn server(field: &'static str, s: &ServerSettings) -> FfiResult<ServerSettings> {
    let _ = field;
    Ok(ServerSettings {
        host: validate::host("host", &s.host)?,
        port: validate::port("port", s.port)?,
        security: s.security,
        username: validate::username("username", &s.username)?,
        pinned_cert_sha256: s
            .pinned_cert_sha256
            .as_deref()
            .map(|p| validate::fingerprint("pinned_cert_sha256", p))
            .transpose()?,
    })
}

/// Validates and normalises a config coming from Swift. Rejects (never
/// fixes) anything invalid.
pub(crate) fn validate_config(c: &AccountConfig) -> FfiResult<AccountConfig> {
    let pop3_retention = match c.pop3_retention {
        Pop3Retention::DeleteAfterDays { days } if days == 0 || days > MAX_RETENTION_DAYS => {
            return Err(FfiError::invalid("pop3_retention"))
        }
        r => r,
    };
    if c.sync_interval_secs != 0
        && !(MIN_SYNC_INTERVAL_SECS..=MAX_SYNC_INTERVAL_SECS).contains(&c.sync_interval_secs)
    {
        return Err(FfiError::invalid("sync_interval_secs"));
    }
    Ok(AccountConfig {
        kind: c.kind,
        email: validate::email("email", &c.email)?,
        display_name: validate::display_name("display_name", c.display_name.as_deref())?,
        account_name: validate::display_name("account_name", c.account_name.as_deref())?,
        incoming: server("incoming", &c.incoming)?,
        smtp: c.smtp.as_ref().map(|s| server("smtp", s)).transpose()?,
        pop3_retention,
        sync_interval_secs: c.sync_interval_secs,
        imap_push: matches!(c.kind, AccountKind::Imap) && c.imap_push,
    })
}

fn to_stored_server(s: &ServerSettings) -> StoredServer {
    StoredServer {
        host: s.host.clone(),
        port: s.port,
        starttls: s.security == ConnectionSecurity::StartTls,
        username: s.username.clone(),
        pin: s.pinned_cert_sha256.clone(),
    }
}

fn from_stored_server(s: StoredServer) -> ServerSettings {
    ServerSettings {
        host: s.host,
        port: s.port,
        security: if s.starttls {
            ConnectionSecurity::StartTls
        } else {
            ConnectionSecurity::ImplicitTls
        },
        username: s.username,
        pinned_cert_sha256: s.pin,
    }
}

/// Serialises the non-identity part of a (validated) config.
pub(crate) fn to_json(c: &AccountConfig) -> String {
    let stored = StoredSettings {
        version: 1,
        incoming: to_stored_server(&c.incoming),
        smtp: c.smtp.as_ref().map(to_stored_server),
        retention_days: match c.pop3_retention {
            Pop3Retention::Never => None,
            Pop3Retention::DeleteImmediately => Some(0),
            Pop3Retention::DeleteAfterDays { days } => Some(days),
        },
        account_name: c.account_name.clone(),
        sync_interval_secs: Some(c.sync_interval_secs),
        imap_push: Some(c.imap_push),
    };
    serde_json::to_string(&stored).unwrap_or_default()
}

/// Rebuilds a config from a stored row, re-validating it (a tampered
/// database must not smuggle in what the boundary would reject).
pub(crate) fn from_row(row: &posthutch_store::AccountRow) -> FfiResult<AccountConfig> {
    let stored: StoredSettings = row
        .settings
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .filter(|s: &StoredSettings| s.version == 1)
        .ok_or_else(|| FfiError::invalid("stored account settings"))?;
    let kind = match row.kind {
        posthutch_store::AccountKind::Imap => AccountKind::Imap,
        posthutch_store::AccountKind::Pop3 => AccountKind::Pop3,
    };
    let config = AccountConfig {
        kind,
        email: row.email.clone(),
        display_name: row.display_name.clone(),
        account_name: stored.account_name.clone(),
        incoming: from_stored_server(stored.incoming),
        smtp: stored.smtp.map(from_stored_server),
        pop3_retention: match stored.retention_days {
            None => Pop3Retention::Never,
            Some(0) => Pop3Retention::DeleteImmediately,
            Some(days) => Pop3Retention::DeleteAfterDays { days },
        },
        sync_interval_secs: stored
            .sync_interval_secs
            .unwrap_or(DEFAULT_SYNC_INTERVAL_SECS),
        imap_push: stored
            .imap_push
            .unwrap_or(kind == AccountKind::Imap && DEFAULT_IMAP_PUSH),
    };
    validate_config(&config)
}

fn trust(s: &ServerSettings) -> TrustPolicy {
    match s
        .pinned_cert_sha256
        .as_deref()
        .and_then(CertFingerprint::from_hex)
    {
        Some(fp) => TrustPolicy::Pinned(fp),
        None => TrustPolicy::System,
    }
}

/// IMAP connection config (default limits and timeouts).
pub(crate) fn imap_config(s: &ServerSettings) -> posthutch_imap::ServerConfig {
    let security = match s.security {
        ConnectionSecurity::ImplicitTls => posthutch_imap::Security::ImplicitTls,
        ConnectionSecurity::StartTls => posthutch_imap::Security::StartTls,
    };
    let mut c = posthutch_imap::ServerConfig::new(s.host.clone(), s.port, security);
    c.trust = trust(s);
    c
}

/// POP3 connection config (default limits and timeouts).
pub(crate) fn pop3_config(s: &ServerSettings) -> posthutch_pop3::ServerConfig {
    let security = match s.security {
        ConnectionSecurity::ImplicitTls => posthutch_pop3::Security::ImplicitTls,
        ConnectionSecurity::StartTls => posthutch_pop3::Security::StartTls,
    };
    let mut c = posthutch_pop3::ServerConfig::new(s.host.clone(), s.port, security);
    c.trust = trust(s);
    c
}

/// SMTP submission config (default limits and timeouts).
pub(crate) fn smtp_config(s: &ServerSettings) -> posthutch_smtp::ServerConfig {
    let security = match s.security {
        ConnectionSecurity::ImplicitTls => posthutch_smtp::Security::ImplicitTls,
        ConnectionSecurity::StartTls => posthutch_smtp::Security::StartTls,
    };
    let mut c = posthutch_smtp::ServerConfig::new(s.host.clone(), s.port, security);
    c.trust = trust(s);
    c
}

/// POP3 retention for the sync engine.
pub(crate) fn retention(r: Pop3Retention) -> posthutch_pop3::Retention {
    match r {
        Pop3Retention::Never => posthutch_pop3::Retention::Never,
        Pop3Retention::DeleteImmediately => posthutch_pop3::Retention::DeleteImmediately,
        Pop3Retention::DeleteAfterDays { days } => posthutch_pop3::Retention::DeleteAfterDays(days),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    pub(crate) fn sample() -> AccountConfig {
        AccountConfig {
            kind: AccountKind::Imap,
            email: "alice@example.com".into(),
            display_name: Some("Alice".into()),
            account_name: None,
            incoming: ServerSettings {
                host: "IMAP.example.com".into(),
                port: 993,
                security: ConnectionSecurity::ImplicitTls,
                username: "alice".into(),
                pinned_cert_sha256: Some("AB".repeat(32)),
            },
            smtp: None,
            pop3_retention: Pop3Retention::DeleteAfterDays { days: 14 },
            sync_interval_secs: DEFAULT_SYNC_INTERVAL_SECS,
            imap_push: DEFAULT_IMAP_PUSH,
        }
    }

    /// 0.2: the account label is separate from the From name, validated
    /// like it, and settings written by 0.1 (no label) still load.
    #[test]
    fn account_name_is_separate_validated_and_optional() {
        let mut c = sample();
        c.account_name = Some("AOL".into());
        let c = validate_config(&c).unwrap();
        let json = to_json(&c);
        let row = posthutch_store::AccountRow {
            id: 1,
            kind: posthutch_store::AccountKind::Imap,
            email: c.email.clone(),
            display_name: c.display_name.clone(),
            settings: Some(json.clone()),
        };
        let back = from_row(&row).unwrap();
        assert_eq!(back.account_name.as_deref(), Some("AOL"));
        assert_eq!(back.display_name.as_deref(), Some("Alice"));
        let mut bad = sample();
        bad.account_name = Some("AOL\r\nBcc: x@y".into());
        assert!(validate_config(&bad).is_err());
        let old = posthutch_store::AccountRow {
            settings: Some(json.replace(",\"account_name\":\"AOL\"", "")),
            ..row
        };
        assert!(!old.settings.as_deref().unwrap().contains("account_name"));
        assert_eq!(from_row(&old).unwrap().account_name, None);
    }

    #[test]
    fn roundtrip_and_revalidation() {
        let c = validate_config(&sample()).unwrap();
        assert_eq!(c.incoming.host, "imap.example.com");
        let json = to_json(&c);
        assert!(!json.contains("password"));
        let row = posthutch_store::AccountRow {
            id: 1,
            kind: posthutch_store::AccountKind::Imap,
            email: c.email.clone(),
            display_name: c.display_name.clone(),
            settings: Some(json.clone()),
        };
        assert_eq!(from_row(&row).unwrap(), c);
        // Tampered rows are rejected, not trusted.
        let bad = posthutch_store::AccountRow {
            settings: Some(json.replace("imap.example.com", "evil host")),
            ..row.clone()
        };
        assert!(from_row(&bad).is_err());
        let extra = posthutch_store::AccountRow {
            settings: Some(json.replacen('{', "{\"plaintext\":true,", 1)),
            ..row
        };
        assert!(from_row(&extra).is_err());
    }

    #[test]
    fn invalid_configs_are_rejected() {
        let mut c = sample();
        c.incoming.port = 0;
        assert!(validate_config(&c).is_err());
        let mut c = sample();
        c.incoming.username = "a\r\nb".into();
        assert!(validate_config(&c).is_err());
        let mut c = sample();
        c.pop3_retention = Pop3Retention::DeleteAfterDays { days: 0 };
        assert!(validate_config(&c).is_err());
        let mut c = sample();
        c.incoming.pinned_cert_sha256 = Some("nope".into());
        assert!(validate_config(&c).is_err());
        let mut c = sample();
        c.sync_interval_secs = 5;
        assert!(validate_config(&c).is_err());
        let mut c = sample();
        c.sync_interval_secs = 100_000;
        assert!(validate_config(&c).is_err());
    }

    #[test]
    fn sync_interval_defaults_and_roundtrips() {
        for secs in [0, DEFAULT_SYNC_INTERVAL_SECS, 600] {
            let mut c = sample();
            c.sync_interval_secs = secs;
            let c = validate_config(&c).unwrap();
            let json = to_json(&c);
            let row = posthutch_store::AccountRow {
                id: 1,
                kind: posthutch_store::AccountKind::Imap,
                email: c.email.clone(),
                display_name: c.display_name.clone(),
                settings: Some(json),
            };
            assert_eq!(from_row(&row).unwrap().sync_interval_secs, secs);
        }

        // Legacy JSON without sync_interval_secs defaults to 120 seconds.
        let c = validate_config(&sample()).unwrap();
        let json = to_json(&c).replace(",\"sync_interval_secs\":120", "");
        assert!(!json.contains("sync_interval_secs"));
        let legacy = posthutch_store::AccountRow {
            id: 1,
            kind: posthutch_store::AccountKind::Imap,
            email: c.email.clone(),
            display_name: c.display_name.clone(),
            settings: Some(json),
        };
        assert_eq!(
            from_row(&legacy).unwrap().sync_interval_secs,
            DEFAULT_SYNC_INTERVAL_SECS
        );
    }

    #[test]
    fn imap_push_defaults_normalises_and_roundtrips() {
        for push in [true, false] {
            let mut c = sample();
            c.imap_push = push;
            let c = validate_config(&c).unwrap();
            assert_eq!(c.imap_push, push);
            let json = to_json(&c);
            let row = posthutch_store::AccountRow {
                id: 1,
                kind: posthutch_store::AccountKind::Imap,
                email: c.email.clone(),
                display_name: c.display_name.clone(),
                settings: Some(json),
            };
            assert_eq!(from_row(&row).unwrap().imap_push, push);
        }

        // POP3 always normalises imap_push to false.
        let mut pop = sample();
        pop.kind = AccountKind::Pop3;
        pop.imap_push = true;
        let pop = validate_config(&pop).unwrap();
        assert!(!pop.imap_push);

        // Legacy JSON without imap_push defaults to true for IMAP and false for POP3.
        let c = validate_config(&sample()).unwrap();
        let json = to_json(&c).replace(",\"imap_push\":true", "");
        assert!(!json.contains("imap_push"));
        let legacy_imap = posthutch_store::AccountRow {
            id: 1,
            kind: posthutch_store::AccountKind::Imap,
            email: c.email.clone(),
            display_name: c.display_name.clone(),
            settings: Some(json.clone()),
        };
        assert!(from_row(&legacy_imap).unwrap().imap_push);
        let legacy_pop = posthutch_store::AccountRow {
            id: 2,
            kind: posthutch_store::AccountKind::Pop3,
            email: c.email.clone(),
            display_name: c.display_name.clone(),
            settings: Some(json),
        };
        assert!(!from_row(&legacy_pop).unwrap().imap_push);
    }
}
