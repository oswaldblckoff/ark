use std::fs;
use std::path::{Path, PathBuf};

use ark_types::{ArkError, PackageId};
use serde::{Deserialize, Serialize};

pub const ARKIDX_SCHEMA_VERSION: u32 = 2;
pub const ARKIDX_MANIFEST_FILE: &str = "arkidx.manifest.json";
pub const ARKIDX_TANTIVY_SUBDIR: &str = "tantivy";
pub const ARK_ANALYZER_NAME: &str = "ark_multilingual_v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexBuildState {
    Queued,
    Building,
    Paused,
    Ready,
}

/// Companion `.arkidx` metadata manifest enabling portable pre-built indexes
/// and pausable/resumable incremental background indexing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArkIdxManifest {
    pub schema_version: u32,
    pub package_id: PackageId,
    pub engine: String,
    pub analyzer_profile: String,
    pub state: IndexBuildState,
    pub indexed_doc_count: u32,
    pub total_entries: u32,
    pub next_resume_offset: u32,
    pub source_archive_bytes: u64,
}

impl ArkIdxManifest {
    pub fn new(package_id: PackageId, total_entries: u32, source_archive_bytes: u64) -> Self {
        Self {
            schema_version: ARKIDX_SCHEMA_VERSION,
            package_id,
            engine: "tantivy-0.27".to_owned(),
            analyzer_profile: ARK_ANALYZER_NAME.to_owned(),
            state: IndexBuildState::Queued,
            indexed_doc_count: 0,
            total_entries,
            next_resume_offset: 0,
            source_archive_bytes,
        }
    }

    pub fn load_from_dir(index_dir: &Path) -> Result<Self, ArkError> {
        let manifest_path = index_dir.join(ARKIDX_MANIFEST_FILE);
        let raw = fs::read_to_string(&manifest_path)?;
        let parsed: Self = serde_json::from_str(&raw)
            .map_err(|e| ArkError::IndexFailure(format!("invalid .arkidx manifest JSON: {e}")))?;
        if parsed.schema_version != ARKIDX_SCHEMA_VERSION {
            return Err(ArkError::IndexFailure(format!(
                "incompatible .arkidx schema version {} (expected {})",
                parsed.schema_version, ARKIDX_SCHEMA_VERSION
            )));
        }
        Ok(parsed)
    }

    pub fn save_to_dir(&self, index_dir: &Path) -> Result<(), ArkError> {
        fs::create_dir_all(index_dir)?;
        let tmp_path = index_dir.join("arkidx.manifest.json.tmp");
        let final_path = index_dir.join(ARKIDX_MANIFEST_FILE);
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| ArkError::IndexFailure(format!("manifest serialize error: {e}")))?;
        fs::write(&tmp_path, json)?;
        fs::rename(&tmp_path, &final_path)?;
        Ok(())
    }

    pub fn tantivy_dir(index_dir: &Path) -> PathBuf {
        index_dir.join(ARKIDX_TANTIVY_SUBDIR)
    }
}
