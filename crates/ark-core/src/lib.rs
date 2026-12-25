pub mod hardware;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ark_formats::{
    EntrySummary, EpubPackageReader, MarkdownPackageReader, NormalizedDocument, PackageFormat,
    PackageMetadata, PackageReader, PdfPackageReader, RawAsset, ZimPackageReader,
};
use ark_packages::{
    ActivatedPackage, InstallationPlan, MirrorCatalogStore, MirrorEndpoint, OptionalModuleId,
    OverlayPackageManifest, PackageInstaller, PendingTransaction, plan_installation_budget,
};
use ark_search::{
    CatalogDocumentRecord, FusedSearchResult, IndexProgress, SearchCoordinator, SearchQuery,
};
use ark_types::{
    ArkError, BudgetMeter, BudgetReport, DevicePowerState, PackageId, ResourceBudget, ResourceMode,
};
use ark_vault::{
    AnnotationKind, AnnotationRecord, BacklinkRecord, ClippedArticle, PersonalVault,
    SavedNoteSummary,
};
pub use hardware::HardwareTelemetry;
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
    pub mirror_catalog_count: usize,
    pub vault_enabled: bool,
    pub micro_format_version: u16,
    pub budget_report: BudgetReport,
}

/// Core UI-agnostic ARK coordinator managing modes, package inventory, zero-copy readers
/// (`.zim`, `.epub`, `.pdf`, Markdown), JSON+SQLite mirror feeds, Personal Vault, Web Clipper,
/// hybrid search indexes, and resource budgets.
#[derive(Debug)]
pub struct ArkEngine {
    active_mode: WorkspaceMode,
    budget: ResourceBudget,
    power_state: DevicePowerState,
    data_root: Option<PathBuf>,
    installer: Option<PackageInstaller>,
    mirror_store: MirrorCatalogStore,
    vault: Option<PersonalVault>,
    packages: BTreeMap<PackageId, InstalledPackageRecord>,
    readers: BTreeMap<PackageId, Arc<dyn PackageReader>>,
    search: SearchCoordinator,
}

impl ArkEngine {
    pub fn new(budget: ResourceBudget) -> Self {
        let search =
            SearchCoordinator::new_in_memory().expect("in-memory SQLite search catalog init");
        let mirror_store =
            MirrorCatalogStore::open_in_memory_seeded().expect("in-memory mirror registry init");
        Self {
            active_mode: WorkspaceMode::Library,
            budget,
            power_state: DevicePowerState::default(),
            data_root: None,
            installer: None,
            mirror_store,
            vault: None,
            packages: BTreeMap::new(),
            readers: BTreeMap::new(),
            search,
        }
    }

    pub fn open_with_data_dir(
        budget: ResourceBudget,
        data_root: impl AsRef<Path>,
    ) -> Result<Self, ArkError> {
        let root_buf = data_root.as_ref().to_path_buf();
        let installer = PackageInstaller::new(&root_buf)?;
        let _ = installer.recover_interrupted_transactions()?;

        let catalogs_dir = root_buf.join("catalogs");
        std::fs::create_dir_all(&catalogs_dir)?;
        let mirror_store =
            MirrorCatalogStore::open_file_seeded(catalogs_dir.join("mirror-registry.sqlite"))?;
        let _ = mirror_store.import_feeds_dir(&catalogs_dir);

        let vault = PersonalVault::open(&root_buf)?;
        let search = SearchCoordinator::open_persistent(&root_buf)?;

        let mut engine = Self {
            active_mode: WorkspaceMode::Library,
            budget,
            power_state: DevicePowerState::default(),
            data_root: Some(root_buf),
            installer: Some(installer),
            mirror_store,
            vault: Some(vault),
            packages: BTreeMap::new(),
            readers: BTreeMap::new(),
            search,
        };
        let _ = engine.refresh_vault_reader_and_index();
        Ok(engine)
    }

    pub fn detect_hardware(&self) -> HardwareTelemetry {
        HardwareTelemetry::detect(self.data_root.as_deref())
    }

    pub fn catalog_packages(
        &self,
        category_filter: Option<&str>,
    ) -> Result<Vec<OverlayPackageManifest>, ArkError> {
        self.mirror_store.list_packages(category_filter)
    }

    pub fn seed_catalog(&self) -> Vec<OverlayPackageManifest> {
        self.mirror_store.list_packages(None).unwrap_or_default()
    }

    pub fn import_catalog_feed_json(&self, raw_json: &str) -> Result<usize, ArkError> {
        self.mirror_store.import_feed_json(raw_json, None)
    }

    pub fn refresh_catalog_feed_url(&self, url: &str) -> Result<usize, ArkError> {
        self.mirror_store.refresh_feed_from_url(url)
    }

    pub fn add_custom_mirror(
        &self,
        package_id: &PackageId,
        mirror: &MirrorEndpoint,
    ) -> Result<(), ArkError> {
        self.mirror_store.add_custom_mirror(package_id, mirror)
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

    pub fn resource_budget(&self) -> &ResourceBudget {
        &self.budget
    }

    pub fn set_resource_budget(&mut self, budget: ResourceBudget) {
        self.budget = budget;
    }

    pub fn pending_transactions(&self) -> Result<Vec<PendingTransaction>, ArkError> {
        match self.installer {
            Some(ref inst) => inst.recover_interrupted_transactions(),
            None => Ok(Vec::new()),
        }
    }

    pub fn plan_catalog_selection(
        &self,
        selected_manifests: &[OverlayPackageManifest],
        selected_modules: &[OptionalModuleId],
        build_search_indexes: bool,
    ) -> InstallationPlan {
        let installed_ids: HashSet<PackageId> = self.packages.keys().cloned().collect();
        plan_installation_budget(
            &installed_ids,
            self.total_installed_bytes(),
            selected_manifests,
            selected_modules,
            build_search_indexes,
            &self.budget,
            self.background_jobs_allowed(),
        )
    }

    fn open_reader_for_format(
        package_id: PackageId,
        format: PackageFormat,
        path: &Path,
    ) -> Result<Arc<dyn PackageReader>, ArkError> {
        match format {
            PackageFormat::Zim => Ok(Arc::new(ZimPackageReader::open_file(package_id, path)?)),
            PackageFormat::Epub => Ok(Arc::new(EpubPackageReader::open_file(package_id, path)?)),
            PackageFormat::Pdf => Ok(Arc::new(PdfPackageReader::open_file(package_id, path)?)),
            PackageFormat::Markdown => Ok(Arc::new(MarkdownPackageReader::open_path(
                package_id, path,
            )?)),
        }
    }

    pub fn install_overlay_manifest(
        &mut self,
        manifest: &OverlayPackageManifest,
    ) -> Result<ActivatedPackage, ArkError> {
        let installer = self.installer.clone().ok_or_else(|| {
            ArkError::TransferFailure(
                "engine was initialized without a persistent data_root".into(),
            )
        })?;

        let plan = self.plan_catalog_selection(std::slice::from_ref(manifest), &[], false);
        if !plan.budget_report.storage.within_budget {
            return Err(ArkError::BudgetExceeded {
                dimension: "storage",
                required: plan.budget_report.storage.used_bytes,
                limit: plan.budget_report.storage.limit_bytes,
            });
        }
        if !plan.budget_report.staging.within_budget {
            return Err(ArkError::BudgetExceeded {
                dimension: "staging",
                required: plan.budget_report.staging.used_bytes,
                limit: plan.budget_report.staging.limit_bytes,
            });
        }

        let activated = installer.install_from_mirrors(manifest)?;
        let _ = self.mirror_store.record_mirror_outcome(
            &manifest.package_id,
            &activated.used_mirror_url,
            true,
            None,
        );

        self.packages.insert(
            manifest.package_id.clone(),
            InstalledPackageRecord {
                id: manifest.package_id.clone(),
                display_name: manifest.name.clone(),
                version: manifest.version.clone(),
                format: manifest.format.as_str().to_owned(),
                archive_bytes: manifest.installed_bytes,
                index_bytes: 0,
                license_spdx: manifest.license_spdx.clone(),
            },
        );

        if let Ok(reader) = Self::open_reader_for_format(
            manifest.package_id.clone(),
            manifest.format,
            &activated.archive_path,
        ) {
            self.readers.insert(manifest.package_id.clone(), reader);
        }

        Ok(activated)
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

    pub fn mount_reader(
        &mut self,
        reader: Arc<dyn PackageReader>,
    ) -> Result<PackageMetadata, ArkError> {
        let meta = reader.metadata().clone();
        self.packages.insert(
            meta.package_id.clone(),
            InstalledPackageRecord {
                id: meta.package_id.clone(),
                display_name: meta.title.clone(),
                version: "local".to_owned(),
                format: meta.format.as_str().to_owned(),
                archive_bytes: meta.archive_bytes,
                index_bytes: 0,
                license_spdx: meta.license.clone().unwrap_or_else(|| "UNKNOWN".to_owned()),
            },
        );
        self.readers.insert(meta.package_id.clone(), reader);
        Ok(meta)
    }

    /// Auto-detects and mounts `.zim`, `.epub`, `.pdf`, or local Markdown folders/files without unpacking.
    pub fn mount_local_path(
        &mut self,
        package_id: PackageId,
        path: impl AsRef<Path>,
    ) -> Result<PackageMetadata, ArkError> {
        let path_ref = path.as_ref();
        let ext = path_ref
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let format = match ext.as_str() {
            "zim" => PackageFormat::Zim,
            "epub" => PackageFormat::Epub,
            "pdf" => PackageFormat::Pdf,
            _ => PackageFormat::Markdown,
        };
        let reader = Self::open_reader_for_format(package_id, format, path_ref)?;
        self.mount_reader(reader)
    }

    // --- Personal Vault, Backlinks, Annotations & Offline Web Clipper ---

    fn refresh_vault_reader_and_index(&mut self) -> Result<(), ArkError> {
        let Some(ref vault) = self.vault else {
            return Ok(());
        };
        let pkg_id = PersonalVault::package_id()?;
        let content_dir = vault.content_dir().to_path_buf();
        let reader = Arc::new(MarkdownPackageReader::open_path(
            pkg_id.clone(),
            &content_dir,
        )?);
        if reader.metadata().entry_count > 0 {
            self.mount_reader(reader.clone())?;
            self.search.remove_package_index(&pkg_id)?;
            self.search
                .index_package_incremental(reader.as_ref(), 200, || false)?;
        }
        Ok(())
    }

    pub fn save_vault_note(
        &mut self,
        note_rel_path: &str,
        title: &str,
        markdown_body: &str,
    ) -> Result<SavedNoteSummary, ArkError> {
        let summary = {
            let vault = self.vault.as_ref().ok_or_else(|| {
                ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
            })?;
            vault.save_note(note_rel_path, title, markdown_body)?
        };
        self.refresh_vault_reader_and_index()?;
        Ok(summary)
    }

    pub fn clip_web_url(&mut self, url: &str) -> Result<ClippedArticle, ArkError> {
        let clipped = {
            let vault = self.vault.as_ref().ok_or_else(|| {
                ArkError::CatalogFailure("Web Clipper requires persistent data_root".into())
            })?;
            vault.clip_from_url(url)?
        };
        self.refresh_vault_reader_and_index()?;
        Ok(clipped)
    }

    pub fn clip_web_html(
        &mut self,
        source_url: &str,
        raw_html: &str,
        title_override: Option<&str>,
    ) -> Result<ClippedArticle, ArkError> {
        let clipped = {
            let vault = self.vault.as_ref().ok_or_else(|| {
                ArkError::CatalogFailure("Web Clipper requires persistent data_root".into())
            })?;
            vault.clip_raw_html(source_url, raw_html, title_override)?
        };
        self.refresh_vault_reader_and_index()?;
        Ok(clipped)
    }

    pub fn list_vault_notes(&self) -> Result<Vec<SavedNoteSummary>, ArkError> {
        match self.vault {
            Some(ref v) => v.list_notes(),
            None => Ok(Vec::new()),
        }
    }

    pub fn vault_backlinks(&self, target_ref: &str) -> Result<Vec<BacklinkRecord>, ArkError> {
        match self.vault {
            Some(ref v) => v.backlinks_for(target_ref),
            None => Ok(Vec::new()),
        }
    }

    pub fn add_annotation(
        &self,
        package_id: &PackageId,
        entry_path: &str,
        kind: AnnotationKind,
        selected_quote: Option<&str>,
        note_body: Option<&str>,
    ) -> Result<AnnotationRecord, ArkError> {
        let vault = self.vault.as_ref().ok_or_else(|| {
            ArkError::CatalogFailure("Annotations require persistent data_root".into())
        })?;
        vault.add_annotation(package_id, entry_path, kind, selected_quote, note_body)
    }

    pub fn list_annotations(
        &self,
        package_id: &PackageId,
        entry_path: &str,
    ) -> Result<Vec<AnnotationRecord>, ArkError> {
        match self.vault {
            Some(ref v) => v.list_annotations_for_document(package_id, entry_path),
            None => Ok(Vec::new()),
        }
    }

    // --- Document & Search Operations ---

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
            mirror_catalog_count: self.mirror_store.package_count().unwrap_or(0),
            vault_enabled: self.vault.is_some(),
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
    fn detects_real_host_hardware_telemetry() {
        let engine = ArkEngine::new(ResourceBudget::preset(
            ResourceMode::Balanced,
            1024 * 1024 * 1024,
        ));
        let hw = engine.detect_hardware();
        assert!(hw.total_ram_bytes > 0);
        assert!(hw.logical_cpu_cores >= 1);
        assert!(engine.snapshot().mirror_catalog_count >= 5);
    }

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
    }

    #[test]
    fn end_to_end_vault_notes_and_web_clips_auto_index_into_hybrid_search() {
        let tmp = std::env::temp_dir().join("ark_core_m4_vault_search_test");
        let _ = fs::remove_dir_all(&tmp);

        let mut engine = ArkEngine::open_with_data_dir(
            ResourceBudget::preset(ResourceMode::Balanced, 256 * 1024 * 1024),
            &tmp,
        )
        .expect("open persistent engine");
        assert!(engine.snapshot().vault_enabled);

        engine
            .save_vault_note(
                "radio/antenna-dipole",
                "Half-Wave Dipole Antenna",
                "Formula for resonant dipole length connects to [[Radio Propagation]].",
            )
            .expect("save vault note");

        engine
            .clip_web_html(
                "https://example.org/water-solar",
                "<html><head><title>Solar Still Construction</title></head><body><p>Condensation collects potable distilled water in arid deserts.</p></body></html>",
                None,
            )
            .expect("clip html into vault");

        // Both the personal note and the web clip must now be immediately searchable via Tantivy!
        let hits_note = engine
            .search(&SearchQuery {
                text: "resonant dipole".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("search personal note");
        assert_eq!(hits_note.len(), 1);
        assert_eq!(hits_note[0].title, "Half-Wave Dipole Antenna");

        let hits_clip = engine
            .search(&SearchQuery {
                text: "potable distilled".into(),
                mode: SearchMode::Lexical,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("search web clip");
        assert_eq!(hits_clip.len(), 1);
        assert_eq!(hits_clip[0].title, "Solar Still Construction");

        let backlinks = engine
            .vault_backlinks("Radio Propagation")
            .expect("query backlinks");
        assert_eq!(backlinks.len(), 1);

        let _ = fs::remove_dir_all(&tmp);
    }
}
