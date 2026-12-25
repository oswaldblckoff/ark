use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use ark_formats::{
    EntrySummary, MarkdownPackageReader, NormalizedDocument, PackageFormat, PackageMetadata,
    PackageReader, RawAsset, ZimPackageReader,
};
use ark_search::{
    CatalogDocumentRecord, FusedSearchResult, IndexProgress, SearchCoordinator, SearchQuery,
};
use ark_types::{
    ArkError, BudgetMeter, BudgetReport, DevicePowerState, PackageId, ResourceBudget, ResourceMode,
};
use serde::{Deserialize, Serialize};

/// Primary ARK user workspace modes unifying offline libraries and everyday workflows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceMode {
    Library,
    Atlas,
    VaultLearn,
    Toolbox,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPackageRecord {
    pub id: PackageId,
    pub display_name: String,
    pub version: String,
    pub format: String,
    pub archive_bytes: u64,
    pub index_bytes: u64,
    pub license_spdx: String,
}

impl InstalledPackageRecord {
    pub fn total_disk_bytes(&self) -> u64 {
        self.archive_bytes.saturating_add(self.index_bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub engine_version: String,
    pub active_mode: WorkspaceMode,
    pub resource_mode: ResourceMode,
    pub installed_package_count: usize,
    pub mounted_reader_count: usize,
    pub indexed_package_count: usize,
    pub catalog_document_count: u64,
    pub micro_format_version: u16,
    pub budget_report: BudgetReport,
}

/// Core UI-agnostic ARK coordinator managing modes, package inventory, zero-copy readers,
/// hybrid search indexes, and resource budgets.
#[derive(Debug)]
pub struct ArkEngine {
    active_mode: WorkspaceMode,
    budget: ResourceBudget,
    power_state: DevicePowerState,
    packages: BTreeMap<PackageId, InstalledPackageRecord>,
    readers: BTreeMap<PackageId, Arc<dyn PackageReader>>,
    search: SearchCoordinator,
}

impl ArkEngine {
    pub fn new(budget: ResourceBudget) -> Self {
        let search =
            SearchCoordinator::new_in_memory().expect("in-memory SQLite search catalog init");
        Self {
            active_mode: WorkspaceMode::Library,
            budget,
            power_state: DevicePowerState::default(),
            packages: BTreeMap::new(),
            readers: BTreeMap::new(),
            search,
        }
    }

    pub fn open_with_data_dir(
        budget: ResourceBudget,
        data_root: impl AsRef<Path>,
    ) -> Result<Self, ArkError> {
        let search = SearchCoordinator::open_persistent(data_root)?;
        Ok(Self {
            active_mode: WorkspaceMode::Library,
            budget,
            power_state: DevicePowerState::default(),
            packages: BTreeMap::new(),
            readers: BTreeMap::new(),
            search,
        })
    }

    pub fn active_mode(&self) -> WorkspaceMode {
        self.active_mode
    }

    pub fn set_active_mode(&mut self, mode: WorkspaceMode) {
        self.active_mode = mode;
    }

    pub fn set_power_state(&mut self, state: DevicePowerState) {
        self.power_state = state;
    }

    pub fn set_resource_budget(&mut self, budget: ResourceBudget) {
        self.budget = budget;
    }

    pub fn register_package(&mut self, record: InstalledPackageRecord) -> Result<(), ArkError> {
        if self.packages.contains_key(&record.id) {
            return Err(ArkError::PackageAlreadyRegistered(record.id.to_string()));
        }
        let projected_storage = self
            .total_installed_bytes()
            .saturating_add(record.total_disk_bytes());
        if projected_storage > self.budget.storage_limit_bytes {
            return Err(ArkError::BudgetExceeded {
                dimension: "storage",
                required: projected_storage,
                limit: self.budget.storage_limit_bytes,
            });
        }
        self.packages.insert(record.id.clone(), record);
        Ok(())
    }

    /// Mounts an already opened `PackageReader`, registering its metadata if not yet tracked.
    pub fn mount_reader(
        &mut self,
        reader: Arc<dyn PackageReader>,
    ) -> Result<PackageMetadata, ArkError> {
        let meta = reader.metadata().clone();
        if !self.packages.contains_key(&meta.package_id) {
            let format_label = match meta.format {
                PackageFormat::Zim => "zim",
                PackageFormat::Markdown => "markdown",
            };
            self.register_package(InstalledPackageRecord {
                id: meta.package_id.clone(),
                display_name: meta.title.clone(),
                version: "local".to_owned(),
                format: format_label.to_owned(),
                archive_bytes: meta.archive_bytes,
                index_bytes: 0,
                license_spdx: meta.license.clone().unwrap_or_else(|| "UNKNOWN".to_owned()),
            })?;
        }
        self.readers.insert(meta.package_id.clone(), reader);
        Ok(meta)
    }

    /// Auto-detects and mounts either a `.zim` archive or a local Markdown file/folder without unpacking.
    pub fn mount_local_path(
        &mut self,
        package_id: PackageId,
        path: impl AsRef<Path>,
    ) -> Result<PackageMetadata, ArkError> {
        let path_ref = path.as_ref();
        let is_zim = path_ref
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zim"));

        let reader: Arc<dyn PackageReader> = if is_zim {
            Arc::new(ZimPackageReader::open_file(package_id, path_ref)?)
        } else {
            Arc::new(MarkdownPackageReader::open_path(package_id, path_ref)?)
        };
        self.mount_reader(reader)
    }

    /// Returns a cloned `Arc` handle to a mounted reader so concurrent asset/document reads
    /// can execute outside engine locks.
    pub fn reader_handle(&self, id: &PackageId) -> Result<Arc<dyn PackageReader>, ArkError> {
        self.readers
            .get(id)
            .cloned()
            .ok_or_else(|| ArkError::PackageNotFound(id.to_string()))
    }

    pub fn open_document(
        &self,
        package_id: &PackageId,
        entry_path: &str,
    ) -> Result<NormalizedDocument, ArkError> {
        self.reader_handle(package_id)?.read_document(entry_path)
    }

    pub fn read_package_asset(
        &self,
        package_id: &PackageId,
        asset_path: &str,
    ) -> Result<RawAsset, ArkError> {
        self.reader_handle(package_id)?.read_raw_asset(asset_path)
    }

    pub fn list_package_entries(
        &self,
        package_id: &PackageId,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<EntrySummary>, ArkError> {
        self.reader_handle(package_id)?.list_entries(offset, limit)
    }

    /// Indexes a mounted package incrementally. When `respect_governor` is `true`, indexing
    /// pauses automatically if battery/resource policy forbids background CPU activity.
    pub fn index_package(
        &mut self,
        package_id: &PackageId,
        batch_size: u32,
        respect_governor: bool,
    ) -> Result<IndexProgress, ArkError> {
        let reader = self.reader_handle(package_id)?;
        let should_pause = respect_governor && !self.background_jobs_allowed();
        self.search
            .index_package_incremental(reader.as_ref(), batch_size, || should_pause)
    }

    /// Attaches a pre-built `.arkidx` directory to a mounted package without re-indexing.
    pub fn attach_prebuilt_index(
        &mut self,
        package_id: &PackageId,
        arkidx_dir: impl AsRef<Path>,
    ) -> Result<IndexProgress, ArkError> {
        let reader = self.reader_handle(package_id)?;
        self.search
            .attach_prebuilt_arkidx(reader.as_ref(), arkidx_dir)
    }

    pub fn search(&self, query: &SearchQuery) -> Result<Vec<FusedSearchResult>, ArkError> {
        self.search.search(query)
    }

    pub fn suggest_titles(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<CatalogDocumentRecord>, ArkError> {
        self.search.catalog().lookup_title_prefix(prefix, limit)
    }

    pub fn remove_package(&mut self, id: &PackageId) -> Result<InstalledPackageRecord, ArkError> {
        self.readers.remove(id);
        self.search.remove_package_index(id)?;
        self.packages
            .remove(id)
            .ok_or_else(|| ArkError::PackageNotFound(id.to_string()))
    }

    pub fn list_packages(&self) -> Vec<InstalledPackageRecord> {
        self.packages.values().cloned().collect()
    }

    pub fn total_installed_bytes(&self) -> u64 {
        self.packages
            .values()
            .fold(0u64, |acc, pkg| acc.saturating_add(pkg.total_disk_bytes()))
    }

    pub fn background_jobs_allowed(&self) -> bool {
        if self.power_state.low_power_saver {
            return false;
        }
        if let Some(pct) = self.power_state.battery_percent
            && self.power_state.on_battery
            && pct <= 20
        {
            return false;
        }
        if self.power_state.on_battery && !self.budget.allow_background_on_battery {
            return false;
        }
        true
    }

    pub fn evaluate_budget(
        &self,
        planned_additional_storage: u64,
        planned_staging_bytes: u64,
        estimated_ram_bytes: u64,
    ) -> BudgetReport {
        let total_storage = self
            .total_installed_bytes()
            .saturating_add(planned_additional_storage);
        BudgetReport {
            storage: BudgetMeter::compute(total_storage, self.budget.storage_limit_bytes),
            staging: BudgetMeter::compute(planned_staging_bytes, self.budget.staging_limit_bytes),
            ram: BudgetMeter::compute(estimated_ram_bytes, self.budget.ram_ceiling_bytes),
            background_jobs_allowed: self.background_jobs_allowed(),
        }
    }

    pub fn snapshot(&self) -> EngineSnapshot {
        let baseline_ram_bytes = 32 * 1024 * 1024;
        EngineSnapshot {
            engine_version: env!("CARGO_PKG_VERSION").to_owned(),
            active_mode: self.active_mode,
            resource_mode: self.budget.mode,
            installed_package_count: self.packages.len(),
            mounted_reader_count: self.readers.len(),
            indexed_package_count: self.search.indexed_package_count(),
            catalog_document_count: self.search.catalog().document_count().unwrap_or(0),
            micro_format_version: ark_micro::MICRO_FORMAT_VERSION,
            budget_report: self.evaluate_budget(0, 0, baseline_ram_bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use ark_search::SearchMode;

    use super::*;

    #[test]
    fn enforces_storage_budget_and_battery_governor() {
        let budget = ResourceBudget::preset(ResourceMode::Balanced, 500 * 1024 * 1024);
        let mut engine = ArkEngine::new(budget);

        let pkg = InstalledPackageRecord {
            id: PackageId::parse("kiwix.ifixit.en").expect("valid id"),
            display_name: "iFixit Repair Guides".into(),
            version: "2026.04".into(),
            format: "zim".into(),
            archive_bytes: 200 * 1024 * 1024,
            index_bytes: 25 * 1024 * 1024,
            license_spdx: "CC-BY-NC-SA-3.0".into(),
        };
        engine.register_package(pkg).expect("fits within 500 MiB");
        assert_eq!(engine.list_packages().len(), 1);

        let oversized = InstalledPackageRecord {
            id: PackageId::parse("kiwix.wikipedia.full").expect("valid id"),
            display_name: "Wikipedia Full".into(),
            version: "2026.04".into(),
            format: "zim".into(),
            archive_bytes: 400 * 1024 * 1024,
            index_bytes: 50 * 1024 * 1024,
            license_spdx: "CC-BY-SA-4.0".into(),
        };
        assert!(matches!(
            engine.register_package(oversized),
            Err(ArkError::BudgetExceeded { .. })
        ));

        assert!(engine.background_jobs_allowed());
        engine.set_power_state(DevicePowerState {
            on_battery: true,
            battery_percent: Some(75),
            low_power_saver: false,
        });
        assert!(!engine.background_jobs_allowed());
    }

    #[test]
    fn mounts_indexes_searches_and_cleanly_removes_packages() {
        let tmp = std::env::temp_dir().join("ark_core_m2_search_test");
        let _ = fs::remove_dir_all(&tmp);
        let p1 = tmp.join("nav");
        let p2 = tmp.join("med");
        fs::create_dir_all(&p1).expect("create nav dir");
        fs::create_dir_all(&p2).expect("create med dir");

        fs::write(
            p1.join("README.md"),
            "# Offline Navigation\n\nMagnetic compasses indicate bearing toward magnetic north.",
        )
        .expect("write nav");
        fs::write(
            p2.join("first_aid.md"),
            "# Emergency Hydration\n\nClean drinking water prevents severe dehydration.",
        )
        .expect("write med");

        let mut engine = ArkEngine::new(ResourceBudget::preset(
            ResourceMode::Balanced,
            64 * 1024 * 1024,
        ));
        let id1 = PackageId::parse("field.navigation").expect("valid id");
        let id2 = PackageId::parse("field.medicine").expect("valid id");

        engine.mount_local_path(id1.clone(), &p1).expect("mount p1");
        engine.mount_local_path(id2.clone(), &p2).expect("mount p2");

        engine.index_package(&id1, 50, false).expect("index p1");
        engine.index_package(&id2, 50, false).expect("index p2");
        assert_eq!(engine.snapshot().indexed_package_count, 2);
        assert_eq!(engine.snapshot().catalog_document_count, 2);

        let hits = engine
            .search(&SearchQuery {
                text: "magnetic north".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("search works across mounted packages");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].package_id, id1);

        // Removing id1 leaves id2 indexed and searchable
        engine.remove_package(&id1).expect("remove id1");
        assert_eq!(engine.snapshot().catalog_document_count, 1);

        let remaining = engine
            .search(&SearchQuery {
                text: "dehydration".into(),
                mode: SearchMode::Lexical,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("search p2");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].package_id, id2);

        let _ = fs::remove_dir_all(&tmp);
    }
}
