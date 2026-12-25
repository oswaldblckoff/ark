use ark_formats::PackageFormat;
use ark_types::{ArkError, PackageId};
use serde::{Deserialize, Serialize};

pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorEndpoint {
    pub url: String,
    pub priority: u16,
    pub region: Option<String>,
}

/// Overlay package manifest referencing upstream public mirrors (Kiwix `.zim`, OSM, local media)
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

/// Curated reference catalog entries illustrating size tiers for the Resource Configurator UI.
/// (Real SHA-256 digests are validated strictly whenever an actual download is executed.)
pub fn builtin_seed_catalog() -> Vec<OverlayPackageManifest> {
    let entries = [
        (
            "kiwix.wikipedia.en.mini",
            "Wikipedia (English — Lead Summaries)",
            "2026-04",
            "Compact offline encyclopaedia covering every topic with concise intros and infoboxes.",
            "encyclopedia",
            "en",
            "wikipedia_en_all_mini.zim",
            1_450_000_000u64,
            180_000_000u64,
            "CC-BY-SA-4.0",
            "https://download.kiwix.org/zim/wikipedia/",
        ),
        (
            "kiwix.wikipedia.ru.nopic",
            "Wikipedia (Русский — Полный текст без фото)",
            "2026-04",
            "Full Russian Wikipedia articles and formulas optimized for constrained storage.",
            "encyclopedia",
            "ru",
            "wikipedia_ru_all_nopic.zim",
            9_800_000_000u64,
            850_000_000u64,
            "CC-BY-SA-4.0",
            "https://download.kiwix.org/zim/wikipedia/",
        ),
        (
            "kiwix.ifixit.en",
            "iFixit Hardware & Electronics Repair Guides",
            "2026-03",
            "Step-by-step illustrated repair and teardown manuals for devices, tools, and vehicles.",
            "engineering",
            "en",
            "ifixit_en_all.zim",
            3_200_000_000u64,
            140_000_000u64,
            "CC-BY-NC-SA-3.0",
            "https://download.kiwix.org/zim/ifixit/",
        ),
        (
            "kiwix.mdwiki.en",
            "WikiProject Medicine Reference",
            "2026-03",
            "Offline clinical, anatomical, pharmacological, and emergency first-aid reference.",
            "medicine",
            "en",
            "mdwiki_en_all.zim",
            1_950_000_000u64,
            120_000_000u64,
            "CC-BY-SA-4.0",
            "https://download.kiwix.org/zim/other/",
        ),
        (
            "kiwix.devdocs.all",
            "DevDocs Programming & Systems Reference",
            "2026-04",
            "Offline API manuals for Rust, C, Python, Linux, Posix, SQLite, Web, and Electronics.",
            "computing",
            "en",
            "devdocs_en_all.zim",
            720_000_000u64,
            95_000_000u64,
            "MPL-2.0",
            "https://download.kiwix.org/zim/devdocs/",
        ),
    ];

    entries
        .into_iter()
        .filter_map(
            |(id, name, ver, desc, cat, lang, file, size, idx_size, lic, base_url)| {
                let package_id = PackageId::parse(id).ok()?;
                Some(OverlayPackageManifest {
                    schema_version: MANIFEST_SCHEMA_VERSION,
                    package_id,
                    name: name.to_owned(),
                    version: ver.to_owned(),
                    description: desc.to_owned(),
                    category: cat.to_owned(),
                    languages: vec![lang.to_owned()],
                    format: PackageFormat::Zim,
                    file_name: file.to_owned(),
                    publisher: "OpenZIM / Kiwix Mirror Network".to_owned(),
                    license_spdx: lic.to_owned(),
                    download_bytes: size,
                    installed_bytes: size,
                    estimated_index_bytes: idx_size,
                    // Zero-copy ZIM reading consumes fixed small RAM regardless of archive disk size!
                    estimated_ram_bytes: 12 * 1024 * 1024,
                    sha256_hex: "0".repeat(64),
                    mirrors: vec![MirrorEndpoint {
                        url: format!("{base_url}{file}"),
                        priority: 1,
                        region: Some("global".to_owned()),
                    }],
                })
            },
        )
        .collect()
}
