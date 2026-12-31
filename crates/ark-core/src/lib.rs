pub mod hardware;
pub mod mobile;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ark_formats::{
    EntrySummary, EpubPackageReader, MarkdownPackageReader, NormalizedDocument, PackageFormat,
    PackageMetadata, PackageReader, PdfPackageReader, RawAsset, ZimPackageReader,
    derive_document_id,
};
use ark_graph::{GraphNode, GraphSubgraph, PathStep, PersistentKnowledgeGraph};
use ark_learn::{
    CourseDetailView, CourseProgressSummary, DeckStats, FlashcardRecord, LearnStore,
    OfflineCourseManifest, QuizGradeReport, ReviewRating,
};
use ark_maps::{
    DecodedMapViewport, GeoKnowledgeStore, GeoPin, NearbyGeoHit, PmTilesHeaderInfo, PmTilesReader,
    decode_viewport_from_readers,
};
use ark_packages::{
    ActivatedPackage, InstallationPlan, MirrorCatalogStore, MirrorEndpoint, OptionalModuleId,
    OverlayPackageManifest, PackageInstaller, PendingTransaction, plan_installation_budget,
};
use ark_porter::{
    AppSeedSpec, BundleImportReport, LocalTransferServer, LocalTransferSessionInfo,
    LocalTransferStats, MicroCompileConfig, MicroCompileReport, MicroScreenPreview,
    PortableBundleManifest, PorterBudgetPreview, PorterPackageSpec, PorterSelection,
    PorterSourceRoots, TargetDeviceClass, compile_readers_to_arkmicro, export_portable_bundle,
    import_portable_bundle, plan_porter_budget, preview_esp32_eink_screen,
    preview_esp32_wifi_portal, pull_bundle_over_lan, read_bundle_manifest,
};
use ark_search::{
    CatalogDocumentRecord, FusedSearchResult, IndexBuildState, IndexProgress, SearchCoordinator,
    SearchQuery, strip_html_to_plain_text,
};
pub use ark_toolbox::{
    AudioFolderInfo, AudioLibraryManager, AudioLibrarySnapshot, AudioTrackHandle, AudioTrackInfo,
    CalcEvaluation, CyberOperation, CyberOutput, ReferenceEntry, UnitConversionResult,
    convert_physical_unit, evaluate_scientific, execute_cyber_operation, search_quick_reference,
};
use ark_types::{
    ArkError, BudgetMeter, BudgetReport, DevicePowerState, PackageId, ResourceBudget, ResourceMode,
    SemVer, VersionContractsReport, WORKSPACE_SCHEMA_VERSION, WorkspaceFormatStamp,
};
use ark_vault::{
    AnnotationKind, AnnotationRecord, BacklinkRecord, ClippedArticle, PersonalVault,
    ReadingProgressRecord, SavedNoteSummary, TrashedNoteSummary,
};
pub use hardware::HardwareTelemetry;
pub use mobile::{
    AppLifecycleState, FormFactor, MobileRuntimeState, MotionTier, StorageRootProbe, ThermalState,
    probe_storage_directory,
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

#[derive(Debug, Clone)]
pub struct BackgroundIndexJob {
    pub package_id: PackageId,
    pub metadata: PackageMetadata,
    pub reader: Arc<dyn PackageReader>,
    pub resume_offset: u32,
    pub batch_size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDiskBreakdown {
    pub packages_bytes: u64,
    pub indexes_bytes: u64,
    pub staging_bytes: u64,
    pub staging_file_count: usize,
    pub vault_bytes: u64,
    pub catalogs_bytes: u64,
    pub total_bytes: u64,
    pub in_cloud_sync_folder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RandomArticleHit {
    pub package_id: PackageId,
    pub entry_path: String,
    pub title: String,
    pub source_title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub engine_version: String,
    pub git_commit: String,
    pub build_channel: String,
    pub workspace_schema_version: u32,
    pub contracts: VersionContractsReport,
    pub active_mode: WorkspaceMode,
    pub resource_mode: ResourceMode,
    pub form_factor: FormFactor,
    pub motion_tier: MotionTier,
    pub porter_lan_active: bool,
    pub installed_package_count: usize,
    pub mounted_reader_count: usize,
    pub mounted_map_count: usize,
    pub indexed_package_count: usize,
    pub catalog_document_count: u64,
    pub graph_node_count: u64,
    pub graph_edge_count: u64,
    pub flashcard_total_count: u64,
    pub flashcard_due_count: u64,
    pub mirror_catalog_count: usize,
    pub vault_enabled: bool,
    pub micro_format_version: u16,
    pub data_root_path: Option<String>,
    pub budget_report: BudgetReport,
}

/// Core UI-agnostic ARK coordinator managing modes, package inventory, zero-copy readers
/// (`.zim`, `.epub`, `.pdf`, `.pmtiles`, Markdown), JSON+SQLite mirror feeds, Personal Vault,
/// Web Clipper, Hybrid Knowledge Graph, Spatial Geo-Index, ARK Porter, and mobile resource budgets.
#[derive(Debug)]
pub struct ArkEngine {
    active_mode: WorkspaceMode,
    budget: ResourceBudget,
    power_state: DevicePowerState,
    mobile_state: MobileRuntimeState,
    data_root: Option<PathBuf>,
    installer: Option<PackageInstaller>,
    mirror_store: MirrorCatalogStore,
    vault: Option<PersonalVault>,
    packages: BTreeMap<PackageId, InstalledPackageRecord>,
    package_paths: BTreeMap<PackageId, PathBuf>,
    readers: BTreeMap<PackageId, Arc<dyn PackageReader>>,
    maps: BTreeMap<PackageId, Arc<PmTilesReader>>,
    search: SearchCoordinator,
    graph: PersistentKnowledgeGraph,
    geo: GeoKnowledgeStore,
    learn: LearnStore,
    media: AudioLibraryManager,
    lan_server: Option<LocalTransferServer>,
}

impl ArkEngine {
    pub fn new(budget: ResourceBudget) -> Self {
        let search =
            SearchCoordinator::new_in_memory().expect("in-memory SQLite search catalog init");
        let mirror_store =
            MirrorCatalogStore::open_in_memory_seeded().expect("in-memory mirror registry init");
        let graph =
            PersistentKnowledgeGraph::open_in_memory().expect("in-memory knowledge graph init");
        let geo = GeoKnowledgeStore::open_in_memory().expect("in-memory geo store init");
        let learn = LearnStore::open_in_memory().expect("in-memory learn store init");

        Self {
            active_mode: WorkspaceMode::Library,
            budget,
            power_state: DevicePowerState::default(),
            mobile_state: MobileRuntimeState::default(),
            data_root: None,
            installer: None,
            mirror_store,
            vault: None,
            packages: BTreeMap::new(),
            package_paths: BTreeMap::new(),
            readers: BTreeMap::new(),
            maps: BTreeMap::new(),
            search,
            graph,
            geo,
            learn,
            media: AudioLibraryManager::new(),
            lan_server: None,
        }
    }

    pub fn open_with_data_dir(
        budget: ResourceBudget,
        data_root: impl AsRef<Path>,
    ) -> Result<Self, ArkError> {
        let root_buf = data_root.as_ref().to_path_buf();
        std::fs::create_dir_all(&root_buf)?;
        Self::verify_and_stamp_workspace_schema(&root_buf)?;

        let installer = PackageInstaller::new(&root_buf)?;
        let _ = installer.recover_interrupted_transactions()?;

        let catalogs_dir = root_buf.join("catalogs");
        std::fs::create_dir_all(&catalogs_dir)?;
        let mirror_store =
            MirrorCatalogStore::open_file_seeded(catalogs_dir.join("mirror-registry.sqlite"))?;
        let _ = mirror_store.import_feeds_dir(&catalogs_dir);

        let indexes_dir = root_buf.join("indexes");
        std::fs::create_dir_all(&indexes_dir)?;
        let graph =
            PersistentKnowledgeGraph::open_file(indexes_dir.join("knowledge-graph.sqlite"))?;
        let geo = GeoKnowledgeStore::open_file(indexes_dir.join("geo-pins.sqlite"))?;

        let vault = PersonalVault::open(&root_buf)?;
        let learn = LearnStore::open_file(root_buf.join("vault").join("learn.sqlite"))?;
        let search = SearchCoordinator::open_persistent(&root_buf)?;

        let restored_budget =
            std::fs::read_to_string(root_buf.join("config").join("resource-budget.json"))
                .ok()
                .and_then(|raw| serde_json::from_str::<ResourceBudget>(&raw).ok())
                .map(|saved| match saved.mode {
                    ResourceMode::Custom => saved,
                    mode => ResourceBudget::preset(mode, budget.storage_limit_bytes),
                })
                .unwrap_or(budget);

        let mut engine = Self {
            active_mode: WorkspaceMode::Library,
            budget: restored_budget,
            power_state: DevicePowerState::default(),
            mobile_state: MobileRuntimeState::default(),
            data_root: Some(root_buf),
            installer: Some(installer),
            mirror_store,
            vault: Some(vault),
            packages: BTreeMap::new(),
            package_paths: BTreeMap::new(),
            readers: BTreeMap::new(),
            maps: BTreeMap::new(),
            search,
            graph,
            geo,
            learn,
            media: AudioLibraryManager::new(),
            lan_server: None,
        };
        let _ = engine.scan_and_mount_installed_packages();
        let _ = engine.refresh_vault_reader_and_index();
        Ok(engine)
    }

    pub fn data_root(&self) -> Option<&Path> {
        self.data_root.as_deref()
    }

    /// Validates `<data_root>/ark-workspace.json` so an older ARK binary never corrupts a
    /// newer portable folder, runs forward schema migrations when upgrading, and records the
    /// active application & schema stamp atomically.
    pub fn verify_and_stamp_workspace_schema(
        root: &Path,
    ) -> Result<WorkspaceFormatStamp, ArkError> {
        let stamp_path = root.join("ark-workspace.json");
        let app_ver = env!("CARGO_PKG_VERSION").to_owned();
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let created_by = if stamp_path.exists() {
            let raw = std::fs::read_to_string(&stamp_path)?;
            if let Ok(existing) = serde_json::from_str::<WorkspaceFormatStamp>(&raw) {
                if existing.workspace_schema_version > WORKSPACE_SCHEMA_VERSION {
                    return Err(ArkError::InvalidManifest(format!(
                        "Portable workspace folder '{}' uses schema v{}, which requires a newer version of ARK (this build supports up to schema v{}).",
                        root.display(),
                        existing.workspace_schema_version,
                        WORKSPACE_SCHEMA_VERSION
                    )));
                }
                existing.created_by_app_version
            } else {
                app_ver.clone()
            }
        } else {
            app_ver.clone()
        };

        let next_stamp = WorkspaceFormatStamp {
            workspace_schema_version: WORKSPACE_SCHEMA_VERSION,
            created_by_app_version: created_by,
            last_opened_app_version: app_ver,
            updated_unix: now_secs,
        };
        let json = serde_json::to_string_pretty(&next_stamp).map_err(|e| {
            ArkError::InvalidManifest(format!("workspace stamp encode failed: {e}"))
        })?;
        let tmp = stamp_path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &stamp_path)?;
        Ok(next_stamp)
    }

    pub fn flush_all_databases(&self) {
        if let Some(ref v) = self.vault {
            let _ = v.flush_wal();
        }
        let _ = self.learn.flush_wal();
    }

    /// Commits and releases any open reusable Tantivy `IndexWriter` session so buffered docs
    /// and checkpoint offsets are durably flushed before pause, workspace switch, or exit.
    pub fn flush_background_indexing(&mut self) -> Result<(), ArkError> {
        self.search.flush_active_session()
    }

    fn walk_dir_bytes(path: &Path) -> u64 {
        if !path.exists() {
            return 0;
        }
        let mut total = 0u64;
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    total = total.saturating_add(Self::walk_dir_bytes(&p));
                } else if let Ok(meta) = p.metadata() {
                    total = total.saturating_add(meta.len());
                }
            }
        }
        total
    }

    /// Computes live disk usage per ARK data folder (`packages`, `indexes`, `staging`, `vault`, `catalogs`)
    /// and detects whether the workspace resides inside a cloud-sync folder (e.g. OneDrive/Dropbox).
    pub fn disk_breakdown(&self) -> WorkspaceDiskBreakdown {
        let Some(root) = self.data_root.as_deref() else {
            return WorkspaceDiskBreakdown {
                packages_bytes: 0,
                indexes_bytes: 0,
                staging_bytes: 0,
                staging_file_count: 0,
                vault_bytes: 0,
                catalogs_bytes: 0,
                total_bytes: 0,
                in_cloud_sync_folder: false,
            };
        };
        let packages_bytes = Self::walk_dir_bytes(&root.join("packages"));
        let indexes_bytes = Self::walk_dir_bytes(&root.join("indexes"));
        let (staging_bytes, staging_file_count) = self
            .installer
            .as_ref()
            .map(PackageInstaller::staging_usage)
            .unwrap_or((0, 0));
        let vault_bytes = Self::walk_dir_bytes(&root.join("vault"));
        let catalogs_bytes = Self::walk_dir_bytes(&root.join("catalogs"));
        let media_bytes = Self::walk_dir_bytes(&root.join("media"));
        let total_bytes = packages_bytes
            .saturating_add(indexes_bytes)
            .saturating_add(staging_bytes)
            .saturating_add(vault_bytes)
            .saturating_add(catalogs_bytes)
            .saturating_add(media_bytes);
        let root_low = root.to_string_lossy().to_ascii_lowercase();
        let in_cloud_sync_folder = root_low.contains("onedrive")
            || root_low.contains("dropbox")
            || root_low.contains("icloud")
            || root_low.contains("google drive");

        WorkspaceDiskBreakdown {
            packages_bytes,
            indexes_bytes,
            staging_bytes,
            staging_file_count,
            vault_bytes,
            catalogs_bytes,
            total_bytes,
            in_cloud_sync_folder,
        }
    }

    /// Purges all leftover partial downloads inside `staging/`, returning `(freed_bytes, removed_files)`.
    pub fn clear_staging_cache(&self) -> Result<(u64, usize), ArkError> {
        match self.installer {
            Some(ref inst) => inst.clear_all_staging(),
            None => Ok((0, 0)),
        }
    }

    /// Clears all `.arkidx` indexes so background indexing rebuilds fresh compact v2 indexes,
    /// immediately keeping personal Vault notes indexed and searchable.
    pub fn rebuild_compact_indexes(&mut self) -> Result<(u64, usize), ArkError> {
        let res = self.search.clear_all_indexes()?;
        let _ = self.refresh_vault_reader_and_index();
        Ok(res)
    }

    fn sanitize_config_key(key: &str) -> Result<String, ArkError> {
        let safe: String = key
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect();
        if safe.is_empty() {
            return Err(ArkError::InvalidManifest(
                "config key must not be empty".into(),
            ));
        }
        Ok(safe)
    }

    pub fn read_portable_config_json(&self, key: &str) -> Result<Option<String>, ArkError> {
        let Some(root) = &self.data_root else {
            return Ok(None);
        };
        let safe = Self::sanitize_config_key(key)?;
        let path = root.join("config").join(format!("{safe}.json"));
        if !path.exists() {
            return Ok(None);
        }
        let content = std::fs::read_to_string(path)?;
        Ok(Some(content))
    }

    pub fn write_portable_config_json(&self, key: &str, raw_json: &str) -> Result<(), ArkError> {
        let Some(root) = &self.data_root else {
            return Ok(());
        };
        let safe = Self::sanitize_config_key(key)?;
        let dir = root.join("config");
        std::fs::create_dir_all(&dir)?;
        let dst = dir.join(format!("{safe}.json"));
        let tmp = dst.with_extension("json.tmp");
        std::fs::write(&tmp, raw_json)?;
        std::fs::rename(&tmp, &dst)?;
        Ok(())
    }

    /// Walks `<data_root>/packages/*/*/manifest.arkpack.json` on startup so every downloaded
    /// `.zim`, `.epub`, `.pdf`, or `.pmtiles` archive automatically remounts across restarts
    /// and portable workspace switches.
    pub fn scan_and_mount_installed_packages(&mut self) -> Result<usize, ArkError> {
        let Some(root) = self.data_root.clone() else {
            return Ok(0);
        };
        let packages_root = root.join("packages");
        if !packages_root.exists() {
            return Ok(0);
        }
        let mut mounted = 0usize;
        let Ok(pkg_dirs) = std::fs::read_dir(&packages_root) else {
            return Ok(0);
        };
        for pkg_entry in pkg_dirs.flatten() {
            let pkg_path = pkg_entry.path();
            if !pkg_path.is_dir() {
                continue;
            }
            let Ok(ver_dirs) = std::fs::read_dir(&pkg_path) else {
                continue;
            };
            for ver_entry in ver_dirs.flatten() {
                let ver_path = ver_entry.path();
                if !ver_path.is_dir() {
                    continue;
                }
                let manifest_path = ver_path.join("manifest.arkpack.json");
                if !manifest_path.exists() {
                    continue;
                }
                let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
                    continue;
                };
                let Ok(manifest) = serde_json::from_str::<OverlayPackageManifest>(&raw) else {
                    continue;
                };
                let archive_path = ver_path.join(&manifest.file_name);
                if !archive_path.exists() {
                    continue;
                }
                if self.packages.contains_key(&manifest.package_id) {
                    continue;
                }
                self.package_paths
                    .insert(manifest.package_id.clone(), archive_path.clone());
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
                if manifest.format == PackageFormat::Pmtiles {
                    if let Ok(map_reader) =
                        PmTilesReader::open_file(manifest.package_id.clone(), &archive_path)
                    {
                        self.maps
                            .insert(manifest.package_id.clone(), Arc::new(map_reader));
                        mounted += 1;
                    }
                } else if let Ok(reader) = Self::open_reader_for_format(
                    manifest.package_id.clone(),
                    manifest.format,
                    &archive_path,
                ) {
                    reader.set_cache_budget_bytes(Self::reader_cache_budget_bytes(&self.budget));
                    if self
                        .graph
                        .package_node_count(&manifest.package_id)
                        .unwrap_or(0)
                        == 0
                    {
                        self.enrich_graph_and_geo_for_reader(reader.as_ref(), 120);
                    }
                    self.readers.insert(manifest.package_id.clone(), reader);
                    mounted += 1;
                }
            }
        }
        Ok(mounted)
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

    fn reader_cache_budget_bytes(budget: &ResourceBudget) -> usize {
        let raw = match budget.mode {
            ResourceMode::Eco => (budget.ram_ceiling_bytes / 8).min(16 * 1024 * 1024),
            ResourceMode::Balanced | ResourceMode::Custom => {
                (budget.ram_ceiling_bytes / 6).min(64 * 1024 * 1024)
            }
            ResourceMode::Performance => (budget.ram_ceiling_bytes / 4).min(256 * 1024 * 1024),
        };
        usize::try_from(raw).unwrap_or(64 * 1024 * 1024)
    }

    pub fn set_resource_budget(&mut self, budget: ResourceBudget) {
        self.budget = budget;
        let cache_bytes = Self::reader_cache_budget_bytes(&self.budget);
        for reader in self.readers.values() {
            reader.set_cache_budget_bytes(cache_bytes);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.budget) {
            let _ = self.write_portable_config_json("resource-budget", &json);
        }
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
            PackageFormat::Pmtiles => Err(ArkError::UnsupportedFormat {
                format: "pmtiles",
                detail: "use mount_pmtiles_map for vector/raster map archives".into(),
            }),
        }
    }

    /// Validates storage & staging budgets and returns a cloneable `PackageInstaller`
    /// so network transfers can run without holding a lock on `ArkEngine`.
    pub fn prepare_overlay_install(
        &self,
        manifest: &OverlayPackageManifest,
    ) -> Result<PackageInstaller, ArkError> {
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
        Ok(installer)
    }

    /// Discards any paused/in-flight `.part` staging files for `package_id`.
    pub fn discard_package_staging(&self, package_id: &PackageId) -> Result<bool, ArkError> {
        match self.installer {
            Some(ref inst) => inst.abort_staging_for_package(package_id),
            None => Ok(false),
        }
    }

    /// Registers, mounts, and indexes an already-downloaded & SHA-256-verified overlay package.
    pub fn finalize_overlay_install(
        &mut self,
        manifest: &OverlayPackageManifest,
        activated: &ActivatedPackage,
    ) {
        let _ = self.mirror_store.record_mirror_outcome(
            &manifest.package_id,
            &activated.used_mirror_url,
            true,
            None,
        );

        self.package_paths
            .insert(manifest.package_id.clone(), activated.archive_path.clone());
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

        if manifest.format == PackageFormat::Pmtiles {
            if let Ok(map_reader) =
                PmTilesReader::open_file(manifest.package_id.clone(), &activated.archive_path)
            {
                self.maps
                    .insert(manifest.package_id.clone(), Arc::new(map_reader));
            }
        } else if let Ok(reader) = Self::open_reader_for_format(
            manifest.package_id.clone(),
            manifest.format,
            &activated.archive_path,
        ) {
            reader.set_cache_budget_bytes(Self::reader_cache_budget_bytes(&self.budget));
            self.enrich_graph_and_geo_for_reader(reader.as_ref(), 120);
            let _ = self.search.index_package_single_batch(reader.as_ref(), 160);
            self.readers.insert(manifest.package_id.clone(), reader);
        }
    }

    pub fn install_overlay_manifest(
        &mut self,
        manifest: &OverlayPackageManifest,
    ) -> Result<ActivatedPackage, ArkError> {
        let installer = self.prepare_overlay_install(manifest)?;
        let activated = installer.install_from_mirrors(manifest)?;
        self.finalize_overlay_install(manifest, &activated);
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
        reader.set_cache_budget_bytes(Self::reader_cache_budget_bytes(&self.budget));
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

    /// Mounts a zero-copy `.pmtiles` v3 offline map archive so tiles stream via `ark://`.
    pub fn mount_pmtiles_map(
        &mut self,
        map_id: PackageId,
        path: impl AsRef<Path>,
    ) -> Result<PmTilesHeaderInfo, ArkError> {
        let path_buf = path.as_ref().to_path_buf();
        let reader = Arc::new(PmTilesReader::open_file(map_id.clone(), &path_buf)?);
        let info = reader.info().clone();
        self.package_paths.insert(map_id.clone(), path_buf);
        self.packages.insert(
            map_id.clone(),
            InstalledPackageRecord {
                id: map_id.clone(),
                display_name: map_id.as_str().to_owned(),
                version: "pmtiles-v3".to_owned(),
                format: "pmtiles".to_owned(),
                archive_bytes: info.archive_bytes,
                index_bytes: 0,
                license_spdx: "ODbL-1.0".to_owned(),
            },
        );
        self.maps.insert(map_id, reader);
        Ok(info)
    }

    pub fn mount_pmtiles_reader(&mut self, reader: Arc<PmTilesReader>) -> PmTilesHeaderInfo {
        let info = reader.info().clone();
        self.packages.insert(
            info.map_id.clone(),
            InstalledPackageRecord {
                id: info.map_id.clone(),
                display_name: info.map_id.as_str().to_owned(),
                version: "pmtiles-v3".to_owned(),
                format: "pmtiles".to_owned(),
                archive_bytes: info.archive_bytes,
                index_bytes: 0,
                license_spdx: "ODbL-1.0".to_owned(),
            },
        );
        self.maps.insert(info.map_id.clone(), reader);
        info
    }

    pub fn map_handle(&self, id: &PackageId) -> Result<Arc<PmTilesReader>, ArkError> {
        self.maps
            .get(id)
            .cloned()
            .ok_or_else(|| ArkError::PackageNotFound(id.to_string()))
    }

    pub fn list_mounted_maps(&self) -> Vec<PmTilesHeaderInfo> {
        self.maps.values().map(|m| m.info().clone()).collect()
    }

    /// Decodes street, water, building, boundary, and place-label vector geometries across mounted `.pmtiles` archives.
    pub fn decode_vector_map_viewport(
        &self,
        center_lat: f64,
        center_lon: f64,
        lat_span_deg: f64,
        lon_span_deg: f64,
    ) -> DecodedMapViewport {
        let readers: Vec<Arc<PmTilesReader>> = self.maps.values().cloned().collect();
        decode_viewport_from_readers(&readers, center_lat, center_lon, lat_span_deg, lon_span_deg)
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
        let reader = Self::open_reader_for_format(package_id.clone(), format, path_ref)?;
        reader.set_cache_budget_bytes(Self::reader_cache_budget_bytes(&self.budget));
        if self.graph.package_node_count(&package_id).unwrap_or(0) == 0 {
            self.enrich_graph_and_geo_for_reader(reader.as_ref(), 120);
        }
        self.package_paths
            .insert(package_id, path_ref.to_path_buf());
        self.mount_reader(reader)
    }

    // --- Hybrid Knowledge Graph & Spatial Geo-Index ---

    fn enrich_graph_and_geo_for_reader(&self, reader: &dyn PackageReader, max_entries: u32) {
        if let Ok(entries) = reader.list_entries(0, max_entries) {
            for item in entries {
                if item.is_redirect {
                    continue;
                }
                if let Ok(doc) = reader.read_document(&item.entry_path) {
                    let _ = self.graph.ingest_document(&doc);
                    let _ = self.geo.ingest_document_coordinates(&doc);
                }
            }
        }
    }

    pub fn explore_graph(
        &self,
        center_query: &str,
        max_depth: usize,
        max_nodes: usize,
        include_candidates: bool,
    ) -> Result<GraphSubgraph, ArkError> {
        self.graph
            .explore_neighborhood(center_query, max_depth, max_nodes, include_candidates)
    }

    pub fn suggest_graph_nodes(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<GraphNode>, ArkError> {
        self.graph.suggest_nodes(query, limit)
    }

    pub fn explain_graph_connection(
        &self,
        from_query: &str,
        to_query: &str,
        max_hops: usize,
    ) -> Result<Vec<PathStep>, ArkError> {
        self.graph
            .explain_shortest_path(from_query, to_query, max_hops)
    }

    pub fn review_graph_edge(&self, edge_id: i64, accept: bool) -> Result<(), ArkError> {
        self.graph.review_candidate_edge(edge_id, accept)
    }

    pub fn pin_document_location(
        &self,
        package_id: &PackageId,
        entry_path: &str,
        title: &str,
        lat: f64,
        lon: f64,
        label: Option<&str>,
    ) -> Result<GeoPin, ArkError> {
        self.geo
            .add_user_pin(package_id, entry_path, title, lat, lon, label)
    }

    pub fn document_geo_pins(
        &self,
        package_id: &PackageId,
        entry_path: &str,
    ) -> Result<Vec<GeoPin>, ArkError> {
        self.geo.pins_for_document(package_id, entry_path)
    }

    pub fn query_map_near(
        &self,
        lat: f64,
        lon: f64,
        radius_km: f64,
        limit: usize,
    ) -> Result<Vec<NearbyGeoHit>, ArkError> {
        self.geo.query_near_point(lat, lon, radius_km, limit)
    }

    pub fn query_map_bounds(
        &self,
        min_lat: f64,
        min_lon: f64,
        max_lat: f64,
        max_lon: f64,
        limit: usize,
    ) -> Result<Vec<GeoPin>, ArkError> {
        self.geo
            .query_bounding_box(min_lat, min_lon, max_lat, max_lon, limit)
    }

    // --- ARK Learn (FSRS Spaced Repetition & Offline Courses) & ARK Toolbox ---

    pub fn create_flashcard(
        &self,
        deck_name: &str,
        front_prompt: &str,
        back_answer: &str,
        source_package_id: Option<&PackageId>,
        source_entry_path: Option<&str>,
        source_quote: Option<&str>,
    ) -> Result<FlashcardRecord, ArkError> {
        self.learn.create_flashcard(
            deck_name,
            front_prompt,
            back_answer,
            source_package_id,
            source_entry_path,
            source_quote,
        )
    }

    pub fn due_flashcards(
        &self,
        deck_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<FlashcardRecord>, ArkError> {
        self.learn.list_due_cards(None, deck_filter, limit)
    }

    pub fn review_flashcard(
        &self,
        card_id: i64,
        rating: ReviewRating,
    ) -> Result<FlashcardRecord, ArkError> {
        self.learn.review_flashcard(card_id, rating, None)
    }

    pub fn learn_stats(&self) -> Result<DeckStats, ArkError> {
        self.learn.stats(None)
    }

    pub fn import_course_json(&self, raw_json: &str) -> Result<OfflineCourseManifest, ArkError> {
        self.learn.import_course_json(raw_json)
    }

    pub fn submit_lesson_quiz(
        &self,
        course_id: &str,
        lesson_id: &str,
        selected_indices: &[usize],
    ) -> Result<QuizGradeReport, ArkError> {
        self.learn
            .submit_lesson_quiz(course_id, lesson_id, selected_indices)
    }

    pub fn list_course_progress(&self) -> Result<Vec<CourseProgressSummary>, ArkError> {
        self.learn.list_course_progress()
    }

    pub fn get_course_detail(&self, course_id: &str) -> Result<CourseDetailView, ArkError> {
        self.learn.get_course_detail(course_id)
    }

    pub fn delete_course(&self, course_id: &str) -> Result<(), ArkError> {
        self.learn.delete_course(course_id)
    }

    pub fn eval_calculator(&self, expression: &str) -> Result<CalcEvaluation, ArkError> {
        evaluate_scientific(expression)
    }

    pub fn convert_units(
        &self,
        value: f64,
        from_unit: &str,
        to_unit: &str,
    ) -> Result<UnitConversionResult, ArkError> {
        convert_physical_unit(value, from_unit, to_unit)
    }

    pub fn run_cyber_tool(
        &self,
        op: &CyberOperation,
        input: &str,
    ) -> Result<CyberOutput, ArkError> {
        execute_cyber_operation(op, input)
    }

    pub fn lookup_quick_reference(&self, query: &str) -> Vec<ReferenceEntry> {
        search_quick_reference(query)
    }

    // --- Offline Audio & Media Library (delegated to `ark-toolbox::media`) ---

    fn internal_media_dir(&self) -> PathBuf {
        self.data_root
            .as_deref()
            .map(|r| r.join("media"))
            .unwrap_or_else(|| std::env::temp_dir().join("ark-in-memory-media"))
    }

    fn load_audio_folder_list(&self) -> Vec<String> {
        #[derive(Deserialize)]
        struct AudioCfg {
            #[serde(default)]
            folders: Vec<String>,
        }
        self.read_portable_config_json("audio-library")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<AudioCfg>(&raw).ok())
            .map(|c| c.folders)
            .unwrap_or_default()
    }

    fn save_audio_folder_list(&self, folders: &[String]) -> Result<(), ArkError> {
        #[derive(Serialize)]
        struct AudioCfg<'a> {
            folders: &'a [String],
        }
        let json = serde_json::to_string_pretty(&AudioCfg { folders })
            .map_err(|e| ArkError::InvalidManifest(format!("audio config encode error: {e}")))?;
        self.write_portable_config_json("audio-library", &json)
    }

    pub fn list_audio_library(&self) -> Result<AudioLibrarySnapshot, ArkError> {
        let internal = self.internal_media_dir();
        let external = self.load_audio_folder_list();
        self.media.scan(&internal, &external)
    }

    pub fn add_audio_folder(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<AudioLibrarySnapshot, ArkError> {
        let dir = path.as_ref();
        if !dir.is_dir() {
            return Err(ArkError::EntryNotFound {
                package: "media".to_owned(),
                path: dir.display().to_string(),
            });
        }
        let canonical = dir.to_string_lossy().into_owned();
        let mut folders = self.load_audio_folder_list();
        if !folders.iter().any(|p| p.eq_ignore_ascii_case(&canonical)) {
            folders.push(canonical);
            self.save_audio_folder_list(&folders)?;
        }
        self.list_audio_library()
    }

    pub fn remove_audio_folder(&self, path: &str) -> Result<AudioLibrarySnapshot, ArkError> {
        let trimmed = path.trim();
        let mut folders = self.load_audio_folder_list();
        folders.retain(|p| !p.eq_ignore_ascii_case(trimmed));
        self.save_audio_folder_list(&folders)?;
        self.list_audio_library()
    }

    pub fn import_audio_file(
        &self,
        source_path: impl AsRef<Path>,
    ) -> Result<AudioLibrarySnapshot, ArkError> {
        let internal = self.internal_media_dir();
        self.media
            .import_file_to_internal(source_path.as_ref(), &internal)?;
        self.list_audio_library()
    }

    pub fn resolve_audio_track(&self, track_id: &str) -> Option<AudioTrackHandle> {
        self.media.resolve(track_id)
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
            self.enrich_graph_and_geo_for_reader(reader.as_ref(), 200);
        } else {
            let _ = self.remove_package(&pkg_id);
        }
        Ok(())
    }

    pub fn read_vault_note_markdown(&self, entry_path: &str) -> Result<String, ArkError> {
        let vault = self.vault.as_ref().ok_or_else(|| {
            ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
        })?;
        vault.read_note_markdown(entry_path)
    }

    pub fn delete_vault_note(&mut self, entry_path: &str) -> Result<(), ArkError> {
        {
            let vault = self.vault.as_ref().ok_or_else(|| {
                ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
            })?;
            vault.delete_note(entry_path)?;
        }
        self.refresh_vault_reader_and_index()?;
        Ok(())
    }

    pub fn trash_vault_note(&mut self, entry_path: &str) -> Result<TrashedNoteSummary, ArkError> {
        let item = {
            let vault = self.vault.as_ref().ok_or_else(|| {
                ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
            })?;
            vault.trash_note(entry_path)?
        };
        self.refresh_vault_reader_and_index()?;
        Ok(item)
    }

    pub fn list_trashed_vault_notes(&self) -> Result<Vec<TrashedNoteSummary>, ArkError> {
        match self.vault {
            Some(ref v) => v.list_trashed_notes(),
            None => Ok(Vec::new()),
        }
    }

    pub fn restore_trashed_vault_note(
        &mut self,
        trash_id: &str,
    ) -> Result<SavedNoteSummary, ArkError> {
        let restored = {
            let vault = self.vault.as_ref().ok_or_else(|| {
                ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
            })?;
            vault.restore_trashed_note(trash_id)?
        };
        self.refresh_vault_reader_and_index()?;
        Ok(restored)
    }

    pub fn purge_trashed_vault_note(&self, trash_id: &str) -> Result<(), ArkError> {
        let vault = self.vault.as_ref().ok_or_else(|| {
            ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
        })?;
        vault.purge_trashed_note(trash_id)
    }

    pub fn empty_vault_trash(&self) -> Result<usize, ArkError> {
        let vault = self.vault.as_ref().ok_or_else(|| {
            ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
        })?;
        vault.empty_trash()
    }

    pub fn create_vault_folder(&self, folder_rel_path: &str) -> Result<String, ArkError> {
        let vault = self.vault.as_ref().ok_or_else(|| {
            ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
        })?;
        vault.create_folder(folder_rel_path)
    }

    pub fn list_vault_folders(&self) -> Result<Vec<String>, ArkError> {
        match self.vault {
            Some(ref v) => v.list_folders(),
            None => Ok(Vec::new()),
        }
    }

    pub fn move_vault_note(
        &mut self,
        from_entry_path: &str,
        to_rel_path: &str,
    ) -> Result<SavedNoteSummary, ArkError> {
        let moved = {
            let vault = self.vault.as_ref().ok_or_else(|| {
                ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
            })?;
            vault.move_note(from_entry_path, to_rel_path)?
        };
        self.refresh_vault_reader_and_index()?;
        Ok(moved)
    }

    pub fn delete_vault_folder(&mut self, folder_rel_path: &str) -> Result<usize, ArkError> {
        let trashed = {
            let vault = self.vault.as_ref().ok_or_else(|| {
                ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
            })?;
            vault.delete_folder(folder_rel_path)?
        };
        self.refresh_vault_reader_and_index()?;
        Ok(trashed)
    }

    pub fn list_all_flashcards(&self, limit: usize) -> Result<Vec<FlashcardRecord>, ArkError> {
        self.learn.list_all_flashcards(limit)
    }

    pub fn delete_flashcard(&self, card_id: i64) -> Result<(), ArkError> {
        self.learn.delete_flashcard(card_id)
    }

    pub fn update_flashcard(
        &self,
        card_id: i64,
        deck_name: &str,
        front_prompt: &str,
        back_answer: &str,
    ) -> Result<FlashcardRecord, ArkError> {
        self.learn
            .update_flashcard(card_id, deck_name, front_prompt, back_answer)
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

    pub fn quick_capture_note(
        &mut self,
        destination: &str,
        markdown_text: &str,
        custom_title: Option<&str>,
    ) -> Result<SavedNoteSummary, ArkError> {
        let summary = {
            let vault = self.vault.as_ref().ok_or_else(|| {
                ArkError::CatalogFailure("Personal Vault requires persistent data_root".into())
            })?;
            vault.quick_capture(destination, markdown_text, custom_title)?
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

    pub fn delete_annotation(&self, annotation_id: i64) -> Result<(), ArkError> {
        let vault = self.vault.as_ref().ok_or_else(|| {
            ArkError::CatalogFailure("Annotations require persistent data_root".into())
        })?;
        vault.remove_annotation(annotation_id)
    }

    pub fn list_all_annotations(
        &self,
        kind_filter: Option<AnnotationKind>,
        limit: usize,
    ) -> Result<Vec<AnnotationRecord>, ArkError> {
        match self.vault {
            Some(ref v) => v.list_all_annotations(kind_filter, limit),
            None => Ok(Vec::new()),
        }
    }

    pub fn save_reading_progress(
        &self,
        package_id: &PackageId,
        entry_path: &str,
        title: &str,
        scroll_ratio: f64,
        heading_anchor: Option<&str>,
    ) -> Result<ReadingProgressRecord, ArkError> {
        let vault = self.vault.as_ref().ok_or_else(|| {
            ArkError::CatalogFailure("Reading progress requires persistent data_root".into())
        })?;
        vault.save_reading_progress(package_id, entry_path, title, scroll_ratio, heading_anchor)
    }

    pub fn get_reading_progress(
        &self,
        package_id: &PackageId,
        entry_path: &str,
    ) -> Result<Option<ReadingProgressRecord>, ArkError> {
        match self.vault {
            Some(ref v) => v.get_reading_progress(package_id, entry_path),
            None => Ok(None),
        }
    }

    pub fn list_recent_reading_progress(
        &self,
        limit: usize,
    ) -> Result<Vec<ReadingProgressRecord>, ArkError> {
        match self.vault {
            Some(ref v) => v.list_recent_reading_progress(limit),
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
        let doc = self.reader_handle(package_id)?.read_document(entry_path)?;
        // Opportunistically enrich graph & geo-coordinates on read as well!
        let _ = self.graph.ingest_document(&doc);
        let _ = self.geo.ingest_document_coordinates(&doc);
        Ok(doc)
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
        let adaptive_batch = if respect_governor {
            u32::try_from(self.mobile_state.recommended_index_batch_size(
                batch_size as usize,
                self.budget.mode,
                &self.power_state,
            ))
            .unwrap_or(batch_size)
        } else {
            batch_size
        };
        let progress =
            self.search
                .index_package_incremental(reader.as_ref(), adaptive_batch, || should_pause)?;
        if !should_pause {
            self.enrich_graph_and_geo_for_reader(reader.as_ref(), adaptive_batch.min(200));
        }
        Ok(progress)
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

    /// Selects the next non-vault archive batch eligible for background full-text indexing.
    /// Callers can execute `job.reader.read_searchable_batch(job.resume_offset, job.batch_size)`
    /// completely outside any engine lock, then pass the result to `commit_background_index_batch`.
    pub fn next_background_index_job(&self) -> Option<BackgroundIndexJob> {
        if !self.background_jobs_allowed() || self.budget.mode == ResourceMode::Eco {
            return None;
        }
        let batch_size = match self.budget.mode {
            ResourceMode::Performance => 1000u32,
            _ => 400u32,
        };

        self.readers.iter().find_map(|(pkg_id, reader)| {
            if pkg_id.as_str() == "ark:pkg:user.vault" {
                return None;
            }
            let meta = reader.metadata();
            if meta.entry_count == 0 {
                return None;
            }
            match self.search.package_progress(pkg_id) {
                Some(p)
                    if p.state == IndexBuildState::Ready
                        && p.next_resume_offset >= meta.entry_count =>
                {
                    None
                }
                _ => Some(BackgroundIndexJob {
                    package_id: pkg_id.clone(),
                    metadata: meta.clone(),
                    reader: Arc::clone(reader),
                    resume_offset: self.search.next_resume_offset(pkg_id),
                    batch_size,
                }),
            }
        })
    }

    /// Commits a pre-decoded background indexing batch into Tantivy and SQLite catalog.
    pub fn commit_background_index_batch(
        &mut self,
        job: &BackgroundIndexJob,
        docs: &[NormalizedDocument],
        entries_scanned: u32,
    ) -> Result<IndexProgress, ArkError> {
        self.search
            .commit_prepared_batch(&job.metadata, docs, entries_scanned)
    }

    /// Advances full-text Tantivy indexing by one gentle background batch for the next mounted
    /// archive that is not yet `Ready`. Automatically yields (`Ok(None)`) in `Eco` mode or when
    /// battery/governor policy disallows background jobs.
    pub fn step_background_indexing(&mut self) -> Result<Option<IndexProgress>, ArkError> {
        let Some(job) = self.next_background_index_job() else {
            return Ok(None);
        };
        let (docs, scanned) = job
            .reader
            .read_searchable_batch(job.resume_offset, job.batch_size)?;
        let progress = self.commit_background_index_batch(&job, &docs, scanned)?;
        Ok(Some(progress))
    }

    pub fn search(&self, query: &SearchQuery) -> Result<Vec<FusedSearchResult>, ArkError> {
        let mut results = self.search.search(query)?;
        let trimmed = query.text.trim();
        if trimmed.is_empty() || query.limit == 0 {
            return Ok(results);
        }

        let parsed = ark_search::parse_search_operators(trimmed);
        if parsed.clean_text.is_empty() {
            return Ok(results);
        }

        // Fuse zero-index O(log N) archive title matches (e.g. unindexed multi-million-entry ZIMs!)
        // respecting `pkg:`, `in:`, `lang:`, and `-exclude` operators in parallel.
        let matching_readers: Vec<(&PackageId, &Arc<dyn PackageReader>)> = self
            .readers
            .iter()
            .filter(|(pkg_id, reader)| {
                if !query.package_filter.is_empty() && !query.package_filter.contains(pkg_id) {
                    return false;
                }
                if !parsed.package_hints.is_empty() {
                    let id_low = pkg_id.as_str().to_lowercase();
                    if !parsed.package_hints.iter().any(|h| id_low.contains(h)) {
                        return false;
                    }
                }
                if !parsed.language_hints.is_empty() {
                    let pkg_lang = reader
                        .metadata()
                        .language
                        .as_deref()
                        .unwrap_or("und")
                        .to_ascii_lowercase();
                    if !parsed.language_hints.iter().any(|l| l == &pkg_lang) {
                        return false;
                    }
                }
                true
            })
            .collect();

        let fast_batches: Vec<(&PackageId, &Arc<dyn PackageReader>, Vec<EntrySummary>)> =
            if matching_readers.len() <= 1 {
                matching_readers
                    .into_iter()
                    .filter_map(|(pkg_id, reader)| {
                        let hits = reader.search_titles_fast(&parsed.clean_text, 8).ok()?;
                        (!hits.is_empty()).then_some((pkg_id, reader, hits))
                    })
                    .collect()
            } else {
                let needle = &parsed.clean_text;
                let worker_count = matching_readers.len().min(4);
                let chunk_size = matching_readers.len().div_ceil(worker_count);
                let chunks = std::thread::scope(|s| {
                    let handles: Vec<_> = matching_readers
                        .chunks(chunk_size)
                        .map(|slice| {
                            s.spawn(move || {
                                let mut local = Vec::new();
                                for &(pkg_id, reader) in slice {
                                    if let Ok(hits) = reader.search_titles_fast(needle, 8)
                                        && !hits.is_empty()
                                    {
                                        local.push((pkg_id, reader, hits));
                                    }
                                }
                                local
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .filter_map(|h| h.join().ok())
                        .collect::<Vec<_>>()
                });
                chunks.into_iter().flatten().collect()
            };

        let mut seen_docs: HashSet<String> = results
            .iter()
            .map(|r| format!("{}|{}", r.package_id.as_str(), r.entry_path))
            .collect();
        let needle_lower = parsed.clean_text.to_lowercase();
        let mut snippet_budget = 3usize;

        for (pkg_id, reader, fast_hits) in fast_batches {
            let lang = reader
                .metadata()
                .language
                .clone()
                .unwrap_or_else(|| "en".to_owned());

            for (rank_idx, entry) in fast_hits.into_iter().enumerate() {
                let title_lower = entry.title.to_lowercase();
                if parsed
                    .excluded_terms
                    .iter()
                    .any(|ex| title_lower.contains(ex))
                {
                    continue;
                }
                let key = format!("{}|{}", pkg_id.as_str(), entry.entry_path);
                if !seen_docs.insert(key) {
                    continue;
                }
                let Ok(doc_id) = derive_document_id(pkg_id, &entry.entry_path) else {
                    continue;
                };
                let is_exact = title_lower == needle_lower;
                let snippet = if snippet_budget > 0
                    && let Ok(doc) = reader.read_document(&entry.entry_path)
                {
                    snippet_budget -= 1;
                    let plain = strip_html_to_plain_text(&doc.safe_html);
                    let preview: String = plain.chars().take(210).collect();
                    if plain.chars().count() > 210 {
                        format!("{preview}…")
                    } else {
                        preview
                    }
                } else {
                    format!("Instant archive lookup in {}", reader.metadata().title)
                };

                let rrf_score = if is_exact {
                    0.042
                } else {
                    1.0 / (48.0 + (rank_idx + 1) as f32)
                };

                results.push(FusedSearchResult {
                    document_id: doc_id,
                    package_id: pkg_id.clone(),
                    entry_path: entry.entry_path,
                    title: entry.title,
                    snippet,
                    language: lang.clone(),
                    rrf_score,
                    contributing_indexes: 1,
                    match_signals: vec!["instant_title".to_owned()],
                });
            }
        }

        results.sort_by(|a, b| {
            b.rrf_score
                .total_cmp(&a.rrf_score)
                .then_with(|| a.document_id.cmp(&b.document_id))
        });
        results.truncate(query.limit);
        Ok(results)
    }

    pub fn suggest_titles(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<CatalogDocumentRecord>, ArkError> {
        self.search.catalog().lookup_title_prefix(prefix, limit)
    }

    /// Picks a random readable article across all mounted archives (or a single package)
    /// using bounded pointer sampling (`O(1)` regardless of archive size).
    pub fn pick_random_article(
        &self,
        package_filter: Option<&PackageId>,
    ) -> Result<RandomArticleHit, ArkError> {
        let candidates: Vec<(PackageId, Arc<dyn PackageReader>)> = self
            .readers
            .iter()
            .filter(|(pkg_id, reader)| {
                reader.metadata().entry_count > 0
                    && package_filter.is_none_or(|wanted| wanted == *pkg_id)
            })
            .map(|(pkg_id, reader)| (pkg_id.clone(), Arc::clone(reader)))
            .collect();

        if candidates.is_empty() {
            return Err(ArkError::EntryNotFound {
                package: package_filter
                    .map(|p| p.as_str().to_owned())
                    .unwrap_or_else(|| "all".to_owned()),
                path: "<random>".to_owned(),
            });
        }

        let mut rng = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x517c_c1b7_2722_0a95)
            ^ 0x9E37_79B9_7F4A_7C15;
        if rng == 0 {
            rng = 0x2545_F491_4F6C_DD1D;
        }
        let mut next_u64 = || -> u64 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let is_readable = |mime: &str| {
            let lower = mime.to_ascii_lowercase();
            lower.starts_with("text/html")
                || lower.starts_with("text/markdown")
                || lower.starts_with("text/plain")
                || lower.starts_with("application/xhtml")
        };

        for _ in 0..16 {
            let r_idx = (next_u64() as usize) % candidates.len();
            let (pkg_id, reader) = &candidates[r_idx];
            let total = reader.metadata().entry_count;
            let offset = (next_u64() as u32) % total;
            let Ok(batch) = reader.list_entries(offset, 24) else {
                continue;
            };
            let readable: Vec<_> = batch
                .into_iter()
                .filter(|e| !e.is_redirect && is_readable(&e.mime_type))
                .collect();
            if !readable.is_empty() {
                let pick = &readable[(next_u64() as usize) % readable.len()];
                let title = if pick.title.trim().is_empty() {
                    pick.entry_path.clone()
                } else {
                    pick.title.clone()
                };
                return Ok(RandomArticleHit {
                    package_id: pkg_id.clone(),
                    entry_path: pick.entry_path.clone(),
                    title,
                    source_title: reader.metadata().title.clone(),
                });
            }
        }

        // Deterministic fallback from offset 0
        for (pkg_id, reader) in &candidates {
            if let Ok(batch) = reader.list_entries(0, 50)
                && let Some(pick) = batch
                    .into_iter()
                    .find(|e| !e.is_redirect && is_readable(&e.mime_type))
            {
                let title = if pick.title.trim().is_empty() {
                    pick.entry_path.clone()
                } else {
                    pick.title
                };
                return Ok(RandomArticleHit {
                    package_id: pkg_id.clone(),
                    entry_path: pick.entry_path,
                    title,
                    source_title: reader.metadata().title.clone(),
                });
            }
        }

        Err(ArkError::EntryNotFound {
            package: "all".to_owned(),
            path: "<random>".to_owned(),
        })
    }

    pub fn remove_package(&mut self, id: &PackageId) -> Result<InstalledPackageRecord, ArkError> {
        self.readers.remove(id);
        self.maps.remove(id);
        self.package_paths.remove(id);
        self.search.remove_package_index(id)?;
        self.graph.remove_package_nodes(id)?;
        self.geo.remove_package_pins(id)?;
        self.packages
            .remove(id)
            .ok_or_else(|| ArkError::PackageNotFound(id.to_string()))
    }

    // --- Mobile Runtime Governor & ARK Porter Device Transfer ---

    pub fn mobile_runtime_state(&self) -> &MobileRuntimeState {
        &self.mobile_state
    }

    pub fn active_motion_tier(&self) -> MotionTier {
        self.mobile_state
            .compute_motion_tier(self.budget.mode, &self.power_state)
    }

    pub fn update_mobile_runtime(
        &mut self,
        form_factor: Option<FormFactor>,
        lifecycle: AppLifecycleState,
        thermal: ThermalState,
        prefers_reduced_motion: bool,
    ) {
        if let Some(ff) = form_factor {
            self.mobile_state.form_factor = ff;
        }
        self.mobile_state.lifecycle = lifecycle;
        self.mobile_state.thermal = thermal;
        self.mobile_state.prefers_reduced_motion = prefers_reduced_motion;
    }

    pub fn set_external_storage_root(
        &mut self,
        path: Option<PathBuf>,
    ) -> Result<Option<StorageRootProbe>, ArkError> {
        match path {
            Some(p) => {
                let probe = probe_storage_directory(&p);
                if !probe.exists {
                    return Err(ArkError::TransferFailure(format!(
                        "external storage root '{}' does not exist",
                        p.display()
                    )));
                }
                self.mobile_state.external_storage_root = Some(p);
                Ok(Some(probe))
            }
            None => {
                self.mobile_state.external_storage_root = None;
                Ok(None)
            }
        }
    }

    pub fn probe_storage_root(&self, path: impl AsRef<Path>) -> StorageRootProbe {
        probe_storage_directory(path.as_ref())
    }

    fn arkidx_dir_for(&self, package_id: &PackageId) -> Option<PathBuf> {
        let root = self.data_root.as_ref()?;
        let slug = package_id
            .as_str()
            .strip_prefix("ark:pkg:")
            .unwrap_or(package_id.as_str())
            .replace(':', "_");
        let dir = root.join("indexes").join(format!("{slug}.arkidx"));
        if dir.exists() { Some(dir) } else { None }
    }

    fn hydrate_porter_selection(&self, selection: &PorterSelection) -> PorterSelection {
        let mut hydrated = selection.clone();
        for pkg in &mut hydrated.packages {
            if pkg.archive_source_path.is_none() {
                pkg.archive_source_path = self.package_paths.get(&pkg.package_id).cloned();
            }
            if pkg.index_source_dir.is_none() {
                pkg.index_source_dir = self.arkidx_dir_for(&pkg.package_id);
            }
        }
        hydrated
    }

    pub fn preview_porter_budget(&self, selection: &PorterSelection) -> PorterBudgetPreview {
        let _ = (
            AppSeedSpec::clone,
            PorterPackageSpec::clone,
            TargetDeviceClass::clone,
        );
        plan_porter_budget(selection)
    }

    pub fn export_porter_bundle(
        &self,
        selection: &PorterSelection,
        dest_bundle_dir: impl AsRef<Path>,
        enforce_budget: bool,
    ) -> Result<PortableBundleManifest, ArkError> {
        if let Some(vault) = &self.vault {
            let _ = vault.flush_wal();
        }
        let _ = self.learn.flush_wal();

        let hydrated = self.hydrate_porter_selection(selection);
        let sources = if let Some(root) = &self.data_root {
            PorterSourceRoots {
                vault_dir: Some(root.join("vault")),
                learn_sqlite_path: Some(root.join("vault").join("learn.sqlite")),
            }
        } else {
            PorterSourceRoots::default()
        };
        export_portable_bundle(&hydrated, &sources, dest_bundle_dir, enforce_budget)
    }

    fn release_personal_databases_for_import(&mut self, root: &Path) -> Result<(), ArkError> {
        self.vault = None;
        self.learn = LearnStore::open_in_memory()?;
        let vault_dir = root.join("vault");
        for sidecar in [
            "vault.sqlite-wal",
            "vault.sqlite-shm",
            "learn.sqlite-wal",
            "learn.sqlite-shm",
        ] {
            let _ = std::fs::remove_file(vault_dir.join(sidecar));
        }
        Ok(())
    }

    fn restore_personal_databases(&mut self, root: &Path) -> Result<(), ArkError> {
        self.vault = Some(PersonalVault::open(root)?);
        let learn_db = root.join("vault").join("learn.sqlite");
        if learn_db.exists() {
            self.learn = LearnStore::open_file(learn_db)?;
        }
        Ok(())
    }

    fn activate_imported_bundle_contents(
        &mut self,
        manifest: &PortableBundleManifest,
    ) -> Result<(), ArkError> {
        let Some(root) = self.data_root.clone() else {
            return Ok(());
        };
        self.restore_personal_databases(&root)?;
        for pkg in &manifest.packages {
            let local_archive = root.join(&pkg.archive_file.rel_path);
            if pkg.format == "pmtiles" {
                let _ = self.mount_pmtiles_map(pkg.package_id.clone(), &local_archive);
            } else {
                // For multi-file directory packages (e.g. Markdown), mount the package directory
                let mount_target = if pkg.format == "markdown" {
                    local_archive
                        .parent()
                        .unwrap_or(&local_archive)
                        .to_path_buf()
                } else {
                    local_archive
                };
                if self
                    .mount_local_path(pkg.package_id.clone(), &mount_target)
                    .is_ok()
                    && !pkg.index_files.is_empty()
                    && pkg.format != "markdown"
                    && let Some(first_idx) = pkg.index_files.first()
                    && let Some(idx_parent) = root.join(&first_idx.rel_path).parent()
                {
                    let _ = self.attach_prebuilt_index(&pkg.package_id, idx_parent);
                }
            }
        }
        let _ = self.refresh_vault_reader_and_index();
        Ok(())
    }

    pub fn import_porter_bundle(
        &mut self,
        bundle_dir: impl AsRef<Path>,
    ) -> Result<BundleImportReport, ArkError> {
        let root = self.data_root.clone().ok_or_else(|| {
            ArkError::TransferFailure(
                "cannot import portable bundle into an engine without a persistent data_root"
                    .into(),
            )
        })?;
        let manifest = read_bundle_manifest(bundle_dir.as_ref())?;
        self.release_personal_databases_for_import(&root)?;
        let report = match import_portable_bundle(bundle_dir, &root) {
            Ok(rep) => rep,
            Err(err) => {
                let _ = self.restore_personal_databases(&root);
                return Err(err);
            }
        };
        self.activate_imported_bundle_contents(&manifest)?;
        Ok(report)
    }

    pub fn start_porter_lan_server(
        &mut self,
        bundle_dir: impl AsRef<Path>,
        bind_addr: &str,
    ) -> Result<LocalTransferSessionInfo, ArkError> {
        self.stop_porter_lan_server();
        let server = LocalTransferServer::start(bundle_dir, bind_addr, None)?;
        let info = server.info().clone();
        self.lan_server = Some(server);
        Ok(info)
    }

    pub fn porter_lan_server_stats(&self) -> Option<LocalTransferStats> {
        self.lan_server.as_ref().map(LocalTransferServer::stats)
    }

    pub fn stop_porter_lan_server(&mut self) {
        if let Some(mut srv) = self.lan_server.take() {
            srv.stop();
        }
    }

    pub fn pull_porter_lan_bundle(
        &mut self,
        pairing_or_manifest_url: &str,
    ) -> Result<BundleImportReport, ArkError> {
        let root = self.data_root.clone().ok_or_else(|| {
            ArkError::TransferFailure(
                "cannot pull LAN bundle into an engine without a persistent data_root".into(),
            )
        })?;
        self.release_personal_databases_for_import(&root)?;
        let report = match pull_bundle_over_lan(pairing_or_manifest_url, &root) {
            Ok(rep) => rep,
            Err(err) => {
                let _ = self.restore_personal_databases(&root);
                return Err(err);
            }
        };
        let receipt_slug = report
            .profile_id
            .as_str()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let receipt_path = root.join("profiles").join(format!("{receipt_slug}.json"));
        if let Ok(raw) = std::fs::read_to_string(receipt_path)
            && let Ok(manifest) = serde_json::from_str::<PortableBundleManifest>(&raw)
        {
            self.activate_imported_bundle_contents(&manifest)?;
        } else {
            let _ = self.restore_personal_databases(&root);
        }
        Ok(report)
    }

    // --- ESP32 .arkmicro Compilation & Dual-Mode Preview ---

    pub fn compile_arkmicro_package(
        &self,
        package_ids: &[PackageId],
        include_vault: bool,
        config: &MicroCompileConfig,
        output_path: impl AsRef<Path>,
    ) -> Result<MicroCompileReport, ArkError> {
        let mut reader_arcs = Vec::new();
        let mut seen = HashSet::new();

        for id in package_ids {
            if seen.insert(id.clone()) {
                reader_arcs.push(self.reader_handle(id)?);
            }
        }
        if include_vault
            && let Ok(vault_id) = PersonalVault::package_id()
            && seen.insert(vault_id.clone())
            && let Ok(vault_reader) = self.reader_handle(&vault_id)
        {
            reader_arcs.push(vault_reader);
        }

        let reader_refs: Vec<&dyn PackageReader> = reader_arcs.iter().map(AsRef::as_ref).collect();
        compile_readers_to_arkmicro(&reader_refs, config, output_path)
    }

    pub fn preview_arkmicro_wifi_portal(
        &self,
        arkmicro_path: impl AsRef<Path>,
        request_path_and_query: &str,
    ) -> Result<(u16, String), ArkError> {
        preview_esp32_wifi_portal(arkmicro_path, request_path_and_query)
    }

    pub fn preview_arkmicro_eink_page(
        &self,
        arkmicro_path: impl AsRef<Path>,
        key: &str,
        cols: usize,
        rows: usize,
        page_index: usize,
    ) -> Result<MicroScreenPreview, ArkError> {
        preview_esp32_eink_screen(arkmicro_path, key, cols, rows, page_index)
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
        let power_ok = if self.power_state.low_power_saver {
            false
        } else if let Some(pct) = self.power_state.battery_percent
            && self.power_state.on_battery
            && pct <= 20
        {
            false
        } else {
            !self.power_state.on_battery || self.budget.allow_background_on_battery
        };
        self.mobile_state.allows_background_work(power_ok)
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
        let deck_stats = self.learn.stats(None).unwrap_or(DeckStats {
            total_cards: 0,
            due_cards: 0,
            mastered_cards: 0,
        });
        let pkg_ver = env!("CARGO_PKG_VERSION");
        let is_debug = option_env!("ARK_BUILD_PROFILE").unwrap_or("debug") != "release";
        let build_channel = SemVer::parse(pkg_ver)
            .map(|sv| sv.channel(is_debug))
            .unwrap_or(if is_debug { "dev" } else { "stable" })
            .to_owned();
        let git_commit = option_env!("ARK_GIT_COMMIT").unwrap_or("local").to_owned();

        EngineSnapshot {
            engine_version: pkg_ver.to_owned(),
            git_commit,
            build_channel,
            workspace_schema_version: WORKSPACE_SCHEMA_VERSION,
            contracts: VersionContractsReport::current(ark_micro::MICRO_FORMAT_VERSION),
            active_mode: self.active_mode,
            resource_mode: self.budget.mode,
            form_factor: self.mobile_state.form_factor,
            motion_tier: self.active_motion_tier(),
            porter_lan_active: self.lan_server.as_ref().is_some_and(|s| s.stats().running),
            installed_package_count: self.packages.len(),
            mounted_reader_count: self.readers.len(),
            mounted_map_count: self.maps.len(),
            indexed_package_count: self.search.indexed_package_count(),
            catalog_document_count: self.search.catalog().document_count().unwrap_or(0),
            graph_node_count: self.graph.node_count().unwrap_or(0),
            graph_edge_count: self.graph.edge_count().unwrap_or(0),
            flashcard_total_count: deck_stats.total_cards,
            flashcard_due_count: deck_stats.due_cards,
            mirror_catalog_count: self.mirror_store.package_count().unwrap_or(0),
            vault_enabled: self.vault.is_some(),
            micro_format_version: ark_micro::MICRO_FORMAT_VERSION,
            data_root_path: self
                .data_root
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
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
    }

    #[test]
    fn end_to_end_atlas_graph_discovery_and_geo_coordinates_from_packages_and_vault() {
        let tmp = std::env::temp_dir().join("ark_core_m5_atlas_test");
        let _ = fs::remove_dir_all(&tmp);
        let ext_pack_dir = tmp.join("ext_encyc");
        fs::create_dir_all(&ext_pack_dir).expect("create ext dir");
        fs::write(
            ext_pack_dir.join("gobustan.md"),
            "---\ntitle: Stonehenge Monument\n---\n# Ancient Megalith\nLocated at geo:51.1789,-1.8262 on the Salisbury Plain.",
        )
        .expect("write external article");

        let mut engine = ArkEngine::open_with_data_dir(
            ResourceBudget::preset(ResourceMode::Balanced, 256 * 1024 * 1024),
            &tmp,
        )
        .expect("open engine");

        let ext_id = PackageId::parse("atlas.history").expect("id");
        engine
            .mount_local_path(ext_id.clone(), &ext_pack_dir)
            .expect("mount ext");
        engine.index_package(&ext_id, 50, false).expect("index ext");

        // Save a Personal Vault note referencing `[[Stonehenge Monument]]`!
        engine
            .save_vault_note(
                "trips/salisbury",
                "Salisbury Field Trip",
                "Planning visit to [[Stonehenge Monument]] with offline maps.",
            )
            .expect("save vault note");

        let snap = engine.snapshot();
        assert!(snap.graph_node_count >= 3);
        assert!(snap.graph_edge_count >= 2);

        // Verify cross-package path between Personal Note and External Encyclopedia Article!
        let path = engine
            .explain_graph_connection("Salisbury Field Trip", "Stonehenge Monument", 3)
            .expect("explain path");
        assert!(!path.is_empty());

        // Verify geo-coordinates extracted from article are searchable on the offline map!
        let near = engine
            .query_map_near(51.18, -1.83, 10.0, 10)
            .expect("query map near Stonehenge");
        assert_eq!(near.len(), 1);
        assert_eq!(near[0].pin.title, "Stonehenge Monument");

        // Verify hybrid search fuses both the external article (rank #1) and the personal note (rank #2)
        let hits = engine
            .search(&SearchQuery {
                text: "Salisbury Plain".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("search");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Stonehenge Monument");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn end_to_end_porter_transfers_program_vault_learn_and_packages_from_desktop_to_phone_over_lan()
    {
        let tmp = std::env::temp_dir().join("ark_core_m7_porter_e2e_test");
        let _ = fs::remove_dir_all(&tmp);
        let desktop_root = tmp.join("desktop_ark");
        let phone_root = tmp.join("phone_ark");
        let staged_bundle = tmp.join("porter_staged");

        // 1. Desktop engine creates a personal note, a flashcard, and mounts a Markdown knowledge pack
        let mut desktop = ArkEngine::open_with_data_dir(
            ResourceBudget::preset(ResourceMode::Performance, 512 * 1024 * 1024),
            &desktop_root,
        )
        .expect("open desktop engine");

        assert_eq!(desktop.active_motion_tier(), MotionTier::FullTactile);

        let md_pack_dir = tmp.join("radio_guide");
        fs::create_dir_all(&md_pack_dir).expect("create pack");
        fs::write(
            md_pack_dir.join("vhf.md"),
            "---\ntitle: Marine VHF Channel 16\n---\nInternational distress frequency 156.8 MHz.",
        )
        .expect("write vhf.md");

        let pkg_id = PackageId::parse("field.radio").expect("pkg id");
        desktop
            .mount_local_path(pkg_id.clone(), &md_pack_dir)
            .expect("mount radio pack");
        desktop
            .save_vault_note(
                "expedition/checklist",
                "Expedition Radio Checklist",
                "Tune to [[Marine VHF Channel 16]].",
            )
            .expect("save note");
        desktop
            .create_flashcard(
                "radio",
                "VHF distress channel?",
                "Channel 16 (156.8 MHz)",
                Some(&pkg_id),
                Some("vhf.md"),
                None,
            )
            .expect("create card");

        let apk_seed = tmp.join("ark-android-arm64.apk");
        fs::write(&apk_seed, b"ARK_ANDROID_APK_BINARY_SEED").expect("write apk seed");

        let selection = PorterSelection {
            profile_id: ark_types::ProfileId::parse("phone.expedition").expect("profile id"),
            profile_name: "Phone Expedition Kit".into(),
            target_device: TargetDeviceClass::MobileAndroid,
            target_storage_limit_bytes: 128 * 1024 * 1024,
            target_ram_limit_bytes: 256 * 1024 * 1024,
            app_installer: Some(AppSeedSpec {
                target_class: TargetDeviceClass::MobileAndroid,
                file_name: "ark-android-arm64.apk".into(),
                version: "0.1.0".into(),
                size_bytes: 27,
                source_path: Some(apk_seed),
            }),
            enabled_modules: vec![
                OptionalModuleId::FullTextSearch,
                OptionalModuleId::PersonalVault,
                OptionalModuleId::LearnFlashcards,
            ],
            packages: vec![PorterPackageSpec {
                package_id: pkg_id.clone(),
                name: "Field Radio Guide".into(),
                version: "1.0".into(),
                format: "markdown".into(),
                license_spdx: "CC-BY-SA-4.0".into(),
                archive_bytes: 95,
                index_bytes: 0,
                archive_source_path: None, // auto-hydrated from desktop engine!
                index_source_dir: None,
            }],
            include_prebuilt_indexes: true,
            include_personal_vault: true,
            estimated_vault_bytes: 128,
            include_learn_progress: true,
            estimated_learn_bytes: 8192,
        };

        desktop
            .export_porter_bundle(&selection, &staged_bundle, true)
            .expect("export bundle");
        let lan_info = desktop
            .start_porter_lan_server(&staged_bundle, "127.0.0.1:0")
            .expect("start LAN pairing server");
        assert!(desktop.snapshot().porter_lan_active);

        // 2. Phone engine pulls the entire bundle over LAN Wi-Fi pairing URL and activates everything!
        let mut phone = ArkEngine::open_with_data_dir(
            ResourceBudget::preset(ResourceMode::Balanced, 128 * 1024 * 1024),
            &phone_root,
        )
        .expect("open phone engine");
        phone.update_mobile_runtime(
            Some(FormFactor::Phone),
            AppLifecycleState::Foreground,
            ThermalState::Nominal,
            false,
        );

        let report = phone
            .pull_porter_lan_bundle(&lan_info.pairing_url)
            .expect("pull bundle onto phone");
        assert!(report.app_installer_staged_at.expect("staged apk").exists());
        assert_eq!(phone.snapshot().flashcard_total_count, 1);
        assert_eq!(phone.list_vault_notes().expect("phone notes").len(), 1);
        let doc = phone
            .open_document(&pkg_id, "vhf.md")
            .expect("read transferred radio doc on phone");
        assert_eq!(doc.title, "Marine VHF Channel 16");

        // 3. Backgrounding phone suspends background indexing and disables UI motion
        phone.update_mobile_runtime(
            Some(FormFactor::Phone),
            AppLifecycleState::Background,
            ThermalState::Nominal,
            false,
        );
        assert!(!phone.background_jobs_allowed());
        assert_eq!(phone.active_motion_tier(), MotionTier::Off);

        desktop.stop_porter_lan_server();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn end_to_end_compiles_packages_and_vault_into_esp32_arkmicro_and_renders_portal_and_eink() {
        let tmp = std::env::temp_dir().join("ark_core_m8_esp32_e2e_test");
        let _ = fs::remove_dir_all(&tmp);
        let root = tmp.join("ark_root");
        let pack_dir = tmp.join("solar_pack");
        fs::create_dir_all(&pack_dir).expect("create solar pack");
        fs::write(
            pack_dir.join("offgrid.md"),
            "---\ntitle: Off-Grid Solar Sizing\n---\n# Battery Bank\nMultiply daily watt-hours by 3 days of autonomy.",
        )
        .expect("write offgrid.md");

        let mut engine = ArkEngine::open_with_data_dir(
            ResourceBudget::preset(ResourceMode::Balanced, 128 * 1024 * 1024),
            &root,
        )
        .expect("open engine");

        let pkg_id = PackageId::parse("field.solar").expect("pkg id");
        engine
            .mount_local_path(pkg_id.clone(), &pack_dir)
            .expect("mount solar");
        engine
            .save_vault_note(
                "shelter/power",
                "Полевое питание ESP32",
                "Используем LiFePO4 3.2V напрямую. См. [[Off-Grid Solar Sizing]].",
            )
            .expect("save vault note");

        let micro_file = tmp.join("esp32-sd.arkmicro");
        let report = engine
            .compile_arkmicro_package(
                std::slice::from_ref(&pkg_id),
                true,
                &MicroCompileConfig {
                    sd_budget_bytes: 64 * 1024,
                    max_entry_uncompressed_bytes: 8 * 1024,
                    max_entries: 100,
                },
                &micro_file,
            )
            .expect("compile .arkmicro");

        assert_eq!(report.entry_count, 2);
        assert!(report.budget_meter.within_budget);

        let (code, html) = engine
            .preview_arkmicro_wifi_portal(&micro_file, "/?q=питание")
            .expect("wifi portal search");
        assert_eq!(code, 200);
        assert!(html.contains("Полевое питание ESP32"));

        let eink = engine
            .preview_arkmicro_eink_page(&micro_file, "Off-Grid Solar Sizing", 32, 4, 0)
            .expect("eink page");
        assert!(eink.page_text.contains("Battery Bank"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn workspace_manifests_stay_in_lockstep_and_schema_guard_protects_future_folders() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(Path::parent)
            .expect("resolve repository root");

        let expected_ver = env!("CARGO_PKG_VERSION");
        SemVer::parse(expected_ver).expect("valid SemVer in Cargo.toml");

        let pkg_json_raw = fs::read_to_string(repo_root.join("apps/ark-shell/package.json"))
            .expect("read apps/ark-shell/package.json");
        let pkg_json: serde_json::Value =
            serde_json::from_str(&pkg_json_raw).expect("parse package.json");
        assert_eq!(
            pkg_json.get("version").and_then(serde_json::Value::as_str),
            Some(expected_ver),
            "apps/ark-shell/package.json version drifted from Cargo.toml ({expected_ver}) — run `npm --prefix apps/ark-shell run version:set -- {expected_ver}`"
        );

        let tauri_raw =
            fs::read_to_string(repo_root.join("apps/ark-shell/src-tauri/tauri.conf.json"))
                .expect("read tauri.conf.json");
        let tauri_json: serde_json::Value =
            serde_json::from_str(&tauri_raw).expect("parse tauri.conf.json");
        assert_eq!(
            tauri_json
                .get("version")
                .and_then(serde_json::Value::as_str),
            Some(expected_ver),
            "tauri.conf.json version drifted from Cargo.toml ({expected_ver}) — run `npm --prefix apps/ark-shell run version:set -- {expected_ver}`"
        );

        let changelog =
            fs::read_to_string(repo_root.join("CHANGELOG.md")).expect("read CHANGELOG.md");
        assert!(
            changelog.contains("## [Unreleased]"),
            "CHANGELOG.md must maintain an [Unreleased] header"
        );

        // Verify portable workspace schema stamp & future-schema protection guard
        let tmp = std::env::temp_dir().join("ark_core_workspace_schema_guard_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create schema guard temp dir");

        let stamp = ArkEngine::verify_and_stamp_workspace_schema(&tmp).expect("stamp workspace v1");
        assert_eq!(stamp.workspace_schema_version, WORKSPACE_SCHEMA_VERSION);
        assert_eq!(stamp.created_by_app_version, expected_ver);

        // Simulate a folder created by a future incompatible schema v999
        let future_stamp = WorkspaceFormatStamp {
            workspace_schema_version: WORKSPACE_SCHEMA_VERSION + 99,
            created_by_app_version: "9.0.0".to_owned(),
            last_opened_app_version: "9.0.0".to_owned(),
            updated_unix: 1_900_000_000,
        };
        fs::write(
            tmp.join("ark-workspace.json"),
            serde_json::to_string_pretty(&future_stamp).expect("serialize future stamp"),
        )
        .expect("write future stamp");

        let blocked = ArkEngine::open_with_data_dir(
            ResourceBudget::preset(ResourceMode::Balanced, 64 * 1024 * 1024),
            &tmp,
        );
        assert!(
            blocked.is_err(),
            "opening a future incompatible workspace schema must fail safely instead of corrupting data"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn persists_resource_mode_across_engine_restarts() {
        let tmp = std::env::temp_dir().join("ark_core_persist_resource_mode_test");
        let _ = fs::remove_dir_all(&tmp);

        {
            let mut engine = ArkEngine::open_with_data_dir(
                ResourceBudget::preset(ResourceMode::Balanced, 8 * 1024 * 1024 * 1024),
                &tmp,
            )
            .expect("open persistent engine");
            assert_eq!(engine.resource_budget().mode, ResourceMode::Balanced);

            engine.set_resource_budget(ResourceBudget::preset(
                ResourceMode::Eco,
                8 * 1024 * 1024 * 1024,
            ));
            assert_eq!(engine.snapshot().resource_mode, ResourceMode::Eco);
        }

        {
            // Reopen with default Balanced fallback — must restore saved Eco mode from config/resource-budget.json!
            let mut reopened = ArkEngine::open_with_data_dir(
                ResourceBudget::preset(ResourceMode::Balanced, 16 * 1024 * 1024 * 1024),
                &tmp,
            )
            .expect("reopen persistent engine");
            assert_eq!(reopened.resource_budget().mode, ResourceMode::Eco);
            assert_eq!(
                reopened.resource_budget().storage_limit_bytes,
                16 * 1024 * 1024 * 1024
            );

            reopened.set_resource_budget(ResourceBudget::preset(
                ResourceMode::Performance,
                16 * 1024 * 1024 * 1024,
            ));
        }

        let reopened_perf = ArkEngine::open_with_data_dir(
            ResourceBudget::preset(ResourceMode::Balanced, 16 * 1024 * 1024 * 1024),
            &tmp,
        )
        .expect("reopen performance engine");
        assert_eq!(
            reopened_perf.resource_budget().mode,
            ResourceMode::Performance
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn picks_random_article_from_mounted_reader() {
        let tmp = std::env::temp_dir().join("ark_core_random_article_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create random test dir");
        fs::write(tmp.join("alpha.md"), "# Alpha\n\nContent").expect("write alpha");
        fs::write(tmp.join("beta.md"), "# Beta\n\nContent").expect("write beta");

        let mut engine = ArkEngine::new(ResourceBudget::preset(
            ResourceMode::Balanced,
            64 * 1024 * 1024,
        ));
        assert!(engine.pick_random_article(None).is_err());

        let pkg = PackageId::parse("demo.random").expect("valid pkg");
        engine
            .mount_local_path(pkg.clone(), &tmp)
            .expect("mount local markdown dir");

        let hit = engine
            .pick_random_article(None)
            .expect("returns random article");
        assert_eq!(hit.package_id, pkg);
        assert!(!hit.entry_path.is_empty());

        let filtered = engine
            .pick_random_article(Some(&pkg))
            .expect("returns filtered random article");
        assert_eq!(filtered.package_id, pkg);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn split_background_indexing_decodes_outside_lock_and_completes() {
        let tmp = std::env::temp_dir().join("ark_core_split_bg_index_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create test dir");
        fs::write(
            tmp.join("solar.md"),
            "---\ntitle: Solar Concentrator\n---\nMirrors focus sunlight onto a thermal receiver.",
        )
        .expect("write solar");
        fs::write(
            tmp.join("wind.md"),
            "---\ntitle: Wind Turbine\n---\nBlades convert aerodynamic lift into torque.",
        )
        .expect("write wind");

        let mut engine = ArkEngine::new(ResourceBudget::preset(
            ResourceMode::Balanced,
            64 * 1024 * 1024,
        ));
        let pkg = PackageId::parse("demo.energy").expect("valid pkg");
        engine
            .mount_local_path(pkg.clone(), &tmp)
            .expect("mount energy dir");

        let job = engine
            .next_background_index_job()
            .expect("finds pending background job");
        assert_eq!(job.package_id, pkg);

        // Simulate lock-free batch decoding outside engine lock
        let (docs, scanned) = job
            .reader
            .read_searchable_batch(job.resume_offset, job.batch_size)
            .expect("decode batch");
        assert_eq!(docs.len(), 2);

        let progress = engine
            .commit_background_index_batch(&job, &docs, scanned)
            .expect("commit batch");
        assert_eq!(progress.state, IndexBuildState::Ready);
        assert_eq!(progress.indexed_doc_count, 2);
        assert!(engine.next_background_index_job().is_none());

        let hits = engine
            .search(&SearchQuery {
                text: "aerodynamic torque".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 5,
            })
            .expect("search indexed doc");
        assert!(!hits.is_empty());
        assert_eq!(hits[0].title, "Wind Turbine");

        let _ = fs::remove_dir_all(&tmp);
    }
}
