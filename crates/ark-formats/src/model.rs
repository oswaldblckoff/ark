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
    #[serde(default)]
    pub tags: Vec<String>,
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

    /// Adjusts any internal decompression/page cache ceiling (in bytes) when power/RAM mode changes.
    fn set_cache_budget_bytes(&self, _max_bytes: usize) {}

    /// Reads up to `limit` directory entries starting at `offset`, returning all readable
    /// documents plus the exact number of directory entries scanned (`<= limit`).
    /// Archive formats with solid clusters (e.g. OpenZIM) override this to decode clusters once.
    fn read_searchable_batch(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<(Vec<NormalizedDocument>, u32), ArkError> {
        let total = self.metadata().entry_count;
        let scanned = limit.min(total.saturating_sub(offset));
        if scanned == 0 {
            return Ok((Vec::new(), 0));
        }
        let entries = self.list_entries(offset, scanned)?;
        let mut docs = Vec::new();
        for item in &entries {
            if item.is_redirect {
                continue;
            }
            let lower = item.mime_type.to_ascii_lowercase();
            let searchable = lower.starts_with("text/html")
                || lower.starts_with("text/markdown")
                || lower.starts_with("text/plain")
                || lower.starts_with("application/xhtml");
            if !searchable {
                continue;
            }
            if let Ok(doc) = self.read_document(&item.entry_path) {
                docs.push(doc);
            }
        }
        Ok((docs, scanned))
    }

    /// Fast zero-index title/entry lookup (`O(log N)` on ZIM B-trees, in-memory scan on EPUB/Markdown).
    fn search_titles_fast(&self, query: &str, limit: usize) -> Result<Vec<EntrySummary>, ArkError> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let entries = self.list_entries(0, 200)?;
        let mut out: Vec<EntrySummary> = entries
            .into_iter()
            .filter(|e| {
                !e.is_redirect
                    && (e.title.to_lowercase().contains(&needle)
                        || e.entry_path.to_lowercase().contains(&needle))
            })
            .collect();
        out.sort_by_key(|e| {
            let tl = e.title.to_lowercase();
            let rank = if tl == needle {
                0u8
            } else if tl.starts_with(&needle) {
                1
            } else {
                2
            };
            (rank, e.title.len())
        });
        out.truncate(limit);
        Ok(out)
    }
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
