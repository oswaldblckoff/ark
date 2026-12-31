use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ark_formats::{NormalizedDocument, PackageMetadata, PackageReader};
use ark_types::{ArkError, PackageId};
use serde::{Deserialize, Serialize};

use crate::catalog::GlobalCatalog;
use crate::index::PackageTextIndex;
use crate::manifest::{ArkIdxManifest, IndexBuildState};
use crate::{
    DEFAULT_RRF_K, FusedSearchResult, SearchHit, SearchQuery, fuse_ranked_results,
    parse_search_operators,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexProgress {
    pub package_id: PackageId,
    pub state: IndexBuildState,
    pub indexed_doc_count: u32,
    pub next_resume_offset: u32,
    pub total_entries: u32,
}

/// Coordinates independent per-package Tantivy `.arkidx` indexes, pausable background indexing,
/// and the SQLite Global Metadata Catalog.
#[derive(Debug)]
pub struct SearchCoordinator {
    catalog: GlobalCatalog,
    index_root_dir: Option<PathBuf>,
    package_indexes: BTreeMap<PackageId, Arc<PackageTextIndex>>,
    manifests: BTreeMap<PackageId, ArkIdxManifest>,
}

impl SearchCoordinator {
    pub fn new_in_memory() -> Result<Self, ArkError> {
        Ok(Self {
            catalog: GlobalCatalog::open_in_memory()?,
            index_root_dir: None,
            package_indexes: BTreeMap::new(),
            manifests: BTreeMap::new(),
        })
    }

    pub fn open_persistent(data_root: impl AsRef<Path>) -> Result<Self, ArkError> {
        let indexes_dir = data_root.as_ref().join("indexes");
        fs::create_dir_all(&indexes_dir)?;
        let catalog = GlobalCatalog::open_file(indexes_dir.join("global-catalog.sqlite"))?;
        let mut package_indexes = BTreeMap::new();
        let mut manifests = BTreeMap::new();

        if let Ok(entries) = fs::read_dir(&indexes_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("arkidx"))
                    && let Ok(manifest) = ArkIdxManifest::load_from_dir(&path)
                    && let Ok(opened) =
                        PackageTextIndex::open_or_create_dir(manifest.package_id.clone(), &path)
                {
                    let _ = opened.reload();
                    package_indexes.insert(manifest.package_id.clone(), Arc::new(opened));
                    manifests.insert(manifest.package_id.clone(), manifest);
                }
            }
        }

        Ok(Self {
            catalog,
            index_root_dir: Some(indexes_dir),
            package_indexes,
            manifests,
        })
    }

    pub fn catalog(&self) -> &GlobalCatalog {
        &self.catalog
    }

    pub fn indexed_package_count(&self) -> usize {
        self.package_indexes.len()
    }

    pub fn package_progress(&self, package_id: &PackageId) -> Option<IndexProgress> {
        self.manifests.get(package_id).map(|m| IndexProgress {
            package_id: m.package_id.clone(),
            state: m.state,
            indexed_doc_count: m.indexed_doc_count,
            next_resume_offset: m.next_resume_offset,
            total_entries: m.total_entries,
        })
    }

    pub fn next_resume_offset(&self, package_id: &PackageId) -> u32 {
        self.manifests
            .get(package_id)
            .map_or(0, |m| m.next_resume_offset)
    }

    fn ensure_package_index(
        &mut self,
        meta: &PackageMetadata,
    ) -> Result<Arc<PackageTextIndex>, ArkError> {
        let pkg_id = &meta.package_id;
        if !self.package_indexes.contains_key(pkg_id) {
            let (idx, manifest) = if let Some(dir) = self.arkidx_path_for(pkg_id) {
                let existing = ArkIdxManifest::load_from_dir(&dir).unwrap_or_else(|_| {
                    ArkIdxManifest::new(pkg_id.clone(), meta.entry_count, meta.archive_bytes)
                });
                let opened = PackageTextIndex::open_or_create_dir(pkg_id.clone(), &dir)?;
                (opened, existing)
            } else {
                (
                    PackageTextIndex::open_in_memory(pkg_id.clone())?,
                    ArkIdxManifest::new(pkg_id.clone(), meta.entry_count, meta.archive_bytes),
                )
            };
            self.package_indexes.insert(pkg_id.clone(), Arc::new(idx));
            self.manifests.insert(pkg_id.clone(), manifest);
        }
        self.package_indexes
            .get(pkg_id)
            .cloned()
            .ok_or_else(|| ArkError::PackageNotFound(pkg_id.to_string()))
    }

    /// Commits a pre-decoded batch of documents (read outside any engine lock via
    /// `PackageReader::read_searchable_batch`) into Tantivy and the SQLite catalog.
    pub fn commit_prepared_batch(
        &mut self,
        meta: &PackageMetadata,
        docs: &[NormalizedDocument],
        entries_scanned: u32,
    ) -> Result<IndexProgress, ArkError> {
        let pkg_id = meta.package_id.clone();
        let idx = self.ensure_package_index(meta)?;
        let mut manifest = self.manifests.get(&pkg_id).cloned().unwrap_or_else(|| {
            ArkIdxManifest::new(pkg_id.clone(), meta.entry_count, meta.archive_bytes)
        });

        manifest.state = IndexBuildState::Building;
        self.catalog.upsert_package(meta, manifest.state)?;
        if !docs.is_empty() {
            let writer = idx.writer()?;
            for doc in docs {
                idx.add_normalized_document(&writer, doc);
            }
            let mut writer = writer;
            writer
                .commit()
                .map_err(|e| ArkError::IndexFailure(format!("tantivy commit failed: {e}")))?;
            idx.reload()?;
            self.catalog.upsert_documents_batch(docs)?;
        }

        manifest.indexed_doc_count = manifest
            .indexed_doc_count
            .saturating_add(u32::try_from(docs.len()).unwrap_or(0));
        manifest.next_resume_offset = manifest
            .next_resume_offset
            .saturating_add(entries_scanned.max(u32::from(entries_scanned == 0)))
            .min(meta.entry_count);

        if manifest.next_resume_offset >= meta.entry_count {
            manifest.state = IndexBuildState::Ready;
        }
        if let Some(dir) = idx.disk_dir() {
            manifest.save_to_dir(dir)?;
        }
        self.catalog.upsert_package(meta, manifest.state)?;

        let progress = IndexProgress {
            package_id: pkg_id.clone(),
            state: manifest.state,
            indexed_doc_count: manifest.indexed_doc_count,
            next_resume_offset: manifest.next_resume_offset,
            total_entries: manifest.total_entries,
        };
        self.manifests.insert(pkg_id, manifest);
        Ok(progress)
    }

    /// Executes at most ONE bounded batch (`batch_size` entries) of full-text indexing and checkpoints
    /// progress to disk so large multi-gigabyte archives index smoothly in the background without blocking.
    pub fn index_package_single_batch(
        &mut self,
        reader: &dyn PackageReader,
        batch_size: u32,
    ) -> Result<IndexProgress, ArkError> {
        let done_one = std::sync::atomic::AtomicBool::new(false);
        self.index_package_incremental(reader, batch_size, || {
            done_one.swap(true, std::sync::atomic::Ordering::SeqCst)
        })
    }

    fn arkidx_path_for(&self, package_id: &PackageId) -> Option<PathBuf> {
        let root = self.index_root_dir.as_ref()?;
        let slug = package_id
            .as_str()
            .strip_prefix("ark:pkg:")
            .unwrap_or(package_id.as_str())
            .replace(':', "_");
        Some(root.join(format!("{slug}.arkidx")))
    }

    /// Attaches a pre-built `.arkidx` companion package directory without re-indexing source files.
    pub fn attach_prebuilt_arkidx(
        &mut self,
        reader: &dyn PackageReader,
        arkidx_dir: impl AsRef<Path>,
    ) -> Result<IndexProgress, ArkError> {
        let manifest = ArkIdxManifest::load_from_dir(arkidx_dir.as_ref())?;
        if manifest.package_id != reader.metadata().package_id {
            return Err(ArkError::IndexFailure(format!(
                ".arkidx package id '{}' does not match mounted package '{}'",
                manifest.package_id,
                reader.metadata().package_id
            )));
        }
        let text_idx =
            PackageTextIndex::open_or_create_dir(manifest.package_id.clone(), arkidx_dir)?;
        text_idx.reload()?;
        self.catalog
            .upsert_package(reader.metadata(), manifest.state)?;

        let progress = IndexProgress {
            package_id: manifest.package_id.clone(),
            state: manifest.state,
            indexed_doc_count: manifest.indexed_doc_count,
            next_resume_offset: manifest.next_resume_offset,
            total_entries: manifest.total_entries,
        };
        self.package_indexes
            .insert(manifest.package_id.clone(), Arc::new(text_idx));
        self.manifests.insert(manifest.package_id.clone(), manifest);
        Ok(progress)
    }

    /// Incrementally indexes a mounted package in bounded batches.
    /// Automatically pauses and commits checkpoint progress when `should_pause()` returns `true`,
    /// allowing seamless continuation from `next_resume_offset` later.
    pub fn index_package_incremental(
        &mut self,
        reader: &dyn PackageReader,
        batch_size: u32,
        should_pause: impl Fn() -> bool,
    ) -> Result<IndexProgress, ArkError> {
        let meta = reader.metadata();
        let pkg_id = meta.package_id.clone();
        let step = batch_size.clamp(1, 200);

        let idx = self.ensure_package_index(meta)?;
        let mut manifest = self.manifests.get(&pkg_id).cloned().unwrap_or_else(|| {
            ArkIdxManifest::new(pkg_id.clone(), meta.entry_count, meta.archive_bytes)
        });

        if manifest.state == IndexBuildState::Ready
            && manifest.next_resume_offset >= meta.entry_count
        {
            return Ok(IndexProgress {
                package_id: pkg_id,
                state: IndexBuildState::Ready,
                indexed_doc_count: manifest.indexed_doc_count,
                next_resume_offset: manifest.next_resume_offset,
                total_entries: manifest.total_entries,
            });
        }

        manifest.state = IndexBuildState::Building;
        self.catalog.upsert_package(meta, manifest.state)?;

        let mut writer = idx.writer()?;

        while manifest.next_resume_offset < meta.entry_count {
            if should_pause() {
                manifest.state = IndexBuildState::Paused;
                break;
            }

            let (normalized_batch, scanned) =
                reader.read_searchable_batch(manifest.next_resume_offset, step)?;
            for doc in &normalized_batch {
                idx.add_normalized_document(&writer, doc);
            }

            writer
                .commit()
                .map_err(|e| ArkError::IndexFailure(format!("tantivy commit failed: {e}")))?;
            idx.reload()?;
            self.catalog.upsert_documents_batch(&normalized_batch)?;

            manifest.indexed_doc_count = manifest
                .indexed_doc_count
                .saturating_add(u32::try_from(normalized_batch.len()).unwrap_or(0));
            let advance = if scanned == 0 { step } else { scanned };
            manifest.next_resume_offset = manifest
                .next_resume_offset
                .saturating_add(advance)
                .min(meta.entry_count);

            if let Some(dir) = idx.disk_dir() {
                manifest.save_to_dir(dir)?;
            }
        }

        if manifest.next_resume_offset >= meta.entry_count {
            manifest.state = IndexBuildState::Ready;
        }
        if let Some(dir) = idx.disk_dir() {
            manifest.save_to_dir(dir)?;
        }
        self.catalog.upsert_package(meta, manifest.state)?;

        let progress = IndexProgress {
            package_id: pkg_id.clone(),
            state: manifest.state,
            indexed_doc_count: manifest.indexed_doc_count,
            next_resume_offset: manifest.next_resume_offset,
            total_entries: manifest.total_entries,
        };
        self.manifests.insert(pkg_id, manifest);
        Ok(progress)
    }

    /// Queries all matching independent package indexes in parallel (up to 4 scoped workers)
    /// and fuses rankings via Reciprocal Rank Fusion (RRF).
    pub fn search(&self, query: &SearchQuery) -> Result<Vec<FusedSearchResult>, ArkError> {
        if query.text.trim().is_empty() || query.limit == 0 {
            return Ok(Vec::new());
        }

        let parsed = parse_search_operators(&query.text);
        if parsed.positive_terms.is_empty() && parsed.phrases.is_empty() {
            return Ok(Vec::new());
        }

        let matching: Vec<&Arc<PackageTextIndex>> = self
            .package_indexes
            .iter()
            .filter(|(pkg_id, _)| {
                if !query.package_filter.is_empty() && !query.package_filter.contains(pkg_id) {
                    return false;
                }
                if !parsed.package_hints.is_empty() {
                    let id_low = pkg_id.as_str().to_lowercase();
                    if !parsed.package_hints.iter().any(|h| id_low.contains(h)) {
                        return false;
                    }
                }
                true
            })
            .map(|(_, idx)| idx)
            .collect();

        if matching.is_empty() {
            return Ok(Vec::new());
        }

        let ranked_lists: Vec<Vec<SearchHit>> = if matching.len() == 1 {
            let hits = matching[0].search(query)?;
            if hits.is_empty() {
                Vec::new()
            } else {
                vec![hits]
            }
        } else {
            let worker_count = matching.len().min(4);
            let chunk_size = matching.len().div_ceil(worker_count);
            let chunk_results: Vec<Result<Vec<Vec<SearchHit>>, ArkError>> =
                std::thread::scope(|s| {
                    let handles: Vec<_> = matching
                        .chunks(chunk_size)
                        .map(|slice| {
                            s.spawn(move || {
                                let mut local = Vec::new();
                                for idx in slice {
                                    let hits = idx.search(query)?;
                                    if !hits.is_empty() {
                                        local.push(hits);
                                    }
                                }
                                Ok(local)
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| {
                            h.join().unwrap_or_else(|_| {
                                Err(ArkError::IndexFailure(
                                    "parallel search worker panicked".into(),
                                ))
                            })
                        })
                        .collect()
                });

            let mut all_lists = Vec::new();
            for chunk_res in chunk_results {
                all_lists.extend(chunk_res?);
            }
            all_lists
        };

        Ok(fuse_ranked_results(
            &ranked_lists,
            DEFAULT_RRF_K,
            query.limit,
        ))
    }

    /// Removes one package's index and catalog metadata without touching any other package's index.
    pub fn remove_package_index(&mut self, package_id: &PackageId) -> Result<(), ArkError> {
        let removed = self.package_indexes.remove(package_id);
        self.manifests.remove(package_id);
        self.catalog.remove_package(package_id)?;

        if let Some(idx) = removed
            && let Some(dir) = idx.disk_dir().map(Path::to_path_buf)
        {
            drop(idx);
            let _ = fs::remove_dir_all(dir);
        }
        Ok(())
    }
}
