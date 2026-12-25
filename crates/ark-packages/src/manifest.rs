use ark_formats::PackageFormat;
use ark_types::{ArkError, PackageId};
use serde::{Deserialize, Serialize};

pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

const DEFAULT_SEED_CATALOG_JSON: &str = include_str!("../../../catalogs/default-mirrors.json");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorEndpoint {
    pub url: String,
    pub priority: u16,
    pub region: Option<String>,
}

/// External JSON feed envelope (`catalogs/*.json` or remote mirror index URL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogFeed {
    pub feed_id: String,
    pub feed_name: String,
    pub generation: u64,
    pub updated_at: String,
    pub packages: Vec<OverlayPackageManifest>,
}

/// Overlay package manifest referencing upstream public mirrors (Kiwix `.zim`, EPUB, PDF, OSM)
/// with cryptographic SHA-256 digests and decoupled storage/RAM resource declarations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayPackageManifest {
    pub schema_version: u32,
    pub package_id: PackageId,
    pub name: String,
    pub version: String,
    pub description: String,
    pub category: String,
    pub languages: Vec<String>,
    pub format: PackageFormat,
    pub file_name: String,
    pub publisher: String,
    pub license_spdx: String,
    pub download_bytes: u64,
    pub installed_bytes: u64,
    pub estimated_index_bytes: u64,
    pub estimated_ram_bytes: u64,
    pub sha256_hex: String,
    pub mirrors: Vec<MirrorEndpoint>,
}

impl OverlayPackageManifest {
    pub fn validate(&self) -> Result<(), ArkError> {
        if self.schema_version != MANIFEST_SCHEMA_VERSION {
            return Err(ArkError::InvalidManifest(format!(
                "unsupported manifest schema version {} (expected {})",
                self.schema_version, MANIFEST_SCHEMA_VERSION
            )));
        }
        if self.name.trim().is_empty() {
            return Err(ArkError::InvalidManifest(
                "package display name must not be empty".into(),
            ));
        }
        if self.license_spdx.trim().is_empty() {
            return Err(ArkError::InvalidManifest(
                "license_spdx declaration is required".into(),
            ));
        }
        if self.file_name.trim().is_empty()
            || self.file_name.contains('/')
            || self.file_name.contains('\\')
            || self.file_name.contains("..")
        {
            return Err(ArkError::InvalidManifest(format!(
                "unsafe or empty package file_name '{}'",
                self.file_name
            )));
        }
        if self.download_bytes == 0 || self.installed_bytes == 0 {
            return Err(ArkError::InvalidManifest(
                "download_bytes and installed_bytes must be greater than zero".into(),
            ));
        }
        if self.sha256_hex.len() != 64 || !self.sha256_hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(ArkError::InvalidManifest(
                "sha256_hex must be a 64-character hexadecimal SHA-256 digest".into(),
            ));
        }
        if self.mirrors.is_empty() {
            return Err(ArkError::InvalidManifest(
                "at least one mirror endpoint is required".into(),
            ));
        }
        for m in &self.mirrors {
            let trimmed = m.url.trim();
            if !(trimmed.starts_with("https://")
                || trimmed.starts_with("http://")
                || trimmed.starts_with("file://"))
            {
                return Err(ArkError::InvalidManifest(format!(
                    "unsupported mirror URL scheme in '{}'",
                    m.url
                )));
            }
        }
        Ok(())
    }

    pub fn sorted_mirrors(&self) -> Vec<MirrorEndpoint> {
        let mut sorted = self.mirrors.clone();
        sorted.sort_by_key(|m| m.priority);
        sorted
    }
}

/// Parses the external `catalogs/default-mirrors.json` bootstrap feed.
pub fn builtin_seed_catalog() -> Vec<OverlayPackageManifest> {
    serde_json::from_str::<CatalogFeed>(DEFAULT_SEED_CATALOG_JSON)
        .map(|feed| feed.packages)
        .unwrap_or_default()
}

pub fn default_seed_feed_json() -> &'static str {
    DEFAULT_SEED_CATALOG_JSON
}
