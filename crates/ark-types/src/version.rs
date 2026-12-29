use serde::{Deserialize, Serialize};

use crate::ArkError;

/// Portable external `<data_root>/ark-workspace.json` directory layout & config contract.
pub const WORKSPACE_SCHEMA_VERSION: u32 = 1;

/// Personal Vault SQLite (`vault/vault.sqlite`) schema version stored in `PRAGMA user_version`.
pub const VAULT_SQLITE_SCHEMA_VERSION: u32 = 1;

/// ARK Learn SQLite (`vault/learn.sqlite`) schema version stored in `PRAGMA user_version`.
pub const LEARN_SQLITE_SCHEMA_VERSION: u32 = 1;

/// ARK Porter portable USB / Wi-Fi LAN bundle manifest (`ark-bundle.json`) contract.
pub const PORTER_BUNDLE_SCHEMA_VERSION: u32 = 1;

/// Mirror & downloadable package catalog feed JSON (`default-mirrors.json`) contract.
pub const CATALOG_FEED_SCHEMA_VERSION: u32 = 1;

/// Installed overlay archive receipt (`manifest.arkpack.json`) contract.
pub const OVERLAY_MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Complete matrix of independent data, database, and wire-format schema versions
/// supported by the running ARK engine binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionContractsReport {
    pub workspace_schema_version: u32,
    pub vault_sqlite_schema_version: u32,
    pub learn_sqlite_schema_version: u32,
    pub porter_bundle_schema_version: u32,
    pub catalog_feed_schema_version: u32,
    pub overlay_manifest_schema_version: u32,
    pub micro_format_version: u16,
}

impl VersionContractsReport {
    pub const fn current(micro_format_version: u16) -> Self {
        Self {
            workspace_schema_version: WORKSPACE_SCHEMA_VERSION,
            vault_sqlite_schema_version: VAULT_SQLITE_SCHEMA_VERSION,
            learn_sqlite_schema_version: LEARN_SQLITE_SCHEMA_VERSION,
            porter_bundle_schema_version: PORTER_BUNDLE_SCHEMA_VERSION,
            catalog_feed_schema_version: CATALOG_FEED_SCHEMA_VERSION,
            overlay_manifest_schema_version: OVERLAY_MANIFEST_SCHEMA_VERSION,
            micro_format_version,
        }
    }
}

/// On-disk stamp written to `<data_root>/ark-workspace.json` so ARK can safely
/// detect, validate, and migrate external portable folders across app upgrades.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFormatStamp {
    pub workspace_schema_version: u32,
    pub created_by_app_version: String,
    pub last_opened_app_version: String,
    pub updated_unix: u64,
}

/// Strict SemVer 2.0.0 parser (`MAJOR.MINOR.PATCH[-prerelease]`) used for release
/// validation and manifest lockstep checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemVer {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub prerelease: Option<String>,
}

impl SemVer {
    pub fn parse(raw: &str) -> Result<Self, ArkError> {
        let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
        let (core, pre_opt) = match trimmed.split_once('-') {
            Some((c, p)) => {
                let p_clean = p.split('+').next().unwrap_or(p).trim();
                if p_clean.is_empty()
                    || !p_clean
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-'))
                {
                    return Err(ArkError::InvalidManifest(format!(
                        "invalid SemVer prerelease in '{raw}'"
                    )));
                }
                (c, Some(p_clean.to_owned()))
            }
            None => (trimmed.split('+').next().unwrap_or(trimmed), None),
        };

        let mut parts = core.split('.');
        let (Some(maj_s), Some(min_s), Some(pat_s), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(ArkError::InvalidManifest(format!(
                "expected MAJOR.MINOR.PATCH SemVer, got '{raw}'"
            )));
        };

        let major = maj_s
            .parse::<u32>()
            .map_err(|_| ArkError::InvalidManifest(format!("invalid major version in '{raw}'")))?;
        let minor = min_s
            .parse::<u32>()
            .map_err(|_| ArkError::InvalidManifest(format!("invalid minor version in '{raw}'")))?;
        let patch = pat_s
            .parse::<u32>()
            .map_err(|_| ArkError::InvalidManifest(format!("invalid patch version in '{raw}'")))?;

        Ok(Self {
            major,
            minor,
            patch,
            prerelease: pre_opt,
        })
    }

    pub fn channel(&self, is_debug_build: bool) -> &'static str {
        if let Some(ref pre) = self.prerelease {
            let lower = pre.to_ascii_lowercase();
            if lower.starts_with("alpha") {
                return "alpha";
            }
            if lower.starts_with("beta") {
                return "beta";
            }
            if lower.starts_with("rc") {
                return "rc";
            }
            return "prerelease";
        }
        if is_debug_build { "dev" } else { "stable" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_semver_and_detects_release_channels() {
        let stable = SemVer::parse("0.1.0").expect("parse 0.1.0");
        assert_eq!(stable.major, 0);
        assert_eq!(stable.minor, 1);
        assert_eq!(stable.patch, 0);
        assert_eq!(stable.channel(false), "stable");
        assert_eq!(stable.channel(true), "dev");

        let alpha = SemVer::parse("v0.2.0-alpha.1").expect("parse alpha");
        assert_eq!(alpha.prerelease.as_deref(), Some("alpha.1"));
        assert_eq!(alpha.channel(false), "alpha");

        assert!(SemVer::parse("0.1").is_err());
        assert!(SemVer::parse("1.2.x").is_err());
    }
}
