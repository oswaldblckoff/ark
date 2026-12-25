use std::fmt;

use ark_types::{ArkError, DocumentId, PackageId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageFormat {
    Zim,
    Markdown,
    Epub,
    Pdf,
    Pmtiles,
}

impl PackageFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Zim => "zim",
            Self::Markdown => "markdown",
            Self::Epub => "epub",
            Self::Pdf => "pdf",
            Self::Pmtiles => "pmtiles",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineHeading {
    pub level: u8,
    pub text: String,
    pub anchor: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    InternalEntry,
    WikiConcept,
    ExternalUrl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedLink {
    pub target: String,
    pub label: String,
    pub kind: LinkKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceProvenance {
    pub package_id: PackageId,
    pub format: PackageFormat,
    pub entry_path: String,
    pub source_title: String,
    pub license: Option<String>,
    pub creator: Option<String>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedDocument {
    pub document_id: DocumentId,
    pub package_id: PackageId,
    pub title: String,
    pub entry_path: String,
    pub mime_type: String,
    pub safe_html: String,
    pub outline: Vec<OutlineHeading>,
    pub links: Vec<ExtractedLink>,
    pub provenance: SourceProvenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawAsset {
    pub entry_path: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntrySummary {
    pub entry_path: String,
    pub title: String,
    pub mime_type: String,
    pub is_redirect: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageMetadata {
    pub package_id: PackageId,
    pub format: PackageFormat,
    pub title: String,
    pub language: Option<String>,
    pub license: Option<String>,
    pub creator: Option<String>,
    pub entry_count: u32,
    pub main_entry_path: Option<String>,
    pub archive_bytes: u64,
}

/// Stable zero-copy package reader contract shared across ZIM archives, Markdown vaults, and future formats.
pub trait PackageReader: Send + Sync + fmt::Debug {
    fn metadata(&self) -> &PackageMetadata;

    fn read_document(&self, entry_path: &str) -> Result<NormalizedDocument, ArkError>;

    fn read_raw_asset(&self, asset_path: &str) -> Result<RawAsset, ArkError>;

    fn list_entries(&self, offset: u32, limit: u32) -> Result<Vec<EntrySummary>, ArkError>;
}

/// Generates a deterministic, URL-safe `DocumentId` scoped to `(package_id, entry_path)`.
pub fn derive_document_id(
    package_id: &PackageId,
    entry_path: &str,
) -> Result<DocumentId, ArkError> {
    let pkg_slug = package_id
        .as_str()
        .strip_prefix("ark:pkg:")
        .unwrap_or(package_id.as_str());
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in entry_path.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    DocumentId::parse(format!("{pkg_slug}:{hash:016x}"))
}
