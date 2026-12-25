pub mod hardware;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ark_formats::{
    EntrySummary, EpubPackageReader, MarkdownPackageReader, NormalizedDocument, PackageFormat,
    PackageMetadata, PackageReader, PdfPackageReader, RawAsset, ZimPackageReader,
};
use ark_graph::{GraphSubgraph, PathStep, PersistentKnowledgeGraph};
use ark_learn::{
    CourseProgressSummary, DeckStats, FlashcardRecord, LearnStore, OfflineCourseManifest,
    QuizGradeReport, ReviewRating,
};
use ark_maps::{GeoKnowledgeStore, GeoPin, NearbyGeoHit, PmTilesHeaderInfo, PmTilesReader};
use ark_packages::{
    ActivatedPackage, InstallationPlan, MirrorCatalogStore, MirrorEndpoint, OptionalModuleId,
    OverlayPackageManifest, PackageInstaller, PendingTransaction, plan_installation_budget,
};
use ark_search::{
    CatalogDocumentRecord, FusedSearchResult, IndexProgress, SearchCoordinator, SearchQuery,
};
use ark_toolbox::{
    CalcEvaluation, CyberOperation, CyberOutput, ReferenceEntry, UnitConversionResult,
    convert_physical_unit, evaluate_scientific, execute_cyber_operation, search_quick_reference,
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
    pub budget_report: BudgetReport,
}

/// Core UI-agnostic ARK coordinator managing modes, package inventory, zero-copy readers
/// (`.zim`, `.epub`, `.pdf`, `.pmtiles`, Markdown), JSON+SQLite mirror feeds, Personal Vault,
/// Web Clipper, Hybrid Knowledge Graph, Spatial Geo-Index, and resource budgets.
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
    maps: BTreeMap<PackageId, Arc<PmTilesReader>>,
    search: SearchCoordinator,
    graph: PersistentKnowledgeGraph,
    geo: GeoKnowledgeStore,
    learn: LearnStore,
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
            data_root: None,
            installer: None,
            mirror_store,
            vault: None,
            packages: BTreeMap::new(),
            readers: BTreeMap::new(),
            maps: BTreeMap::new(),
            search,
            graph,
            geo,
            learn,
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

        let indexes_dir = root_buf.join("indexes");
        std::fs::create_dir_all(&indexes_dir)?;
        let graph =
            PersistentKnowledgeGraph::open_file(indexes_dir.join("knowledge-graph.sqlite"))?;
        let geo = GeoKnowledgeStore::open_file(indexes_dir.join("geo-pins.sqlite"))?;

        let vault = PersonalVault::open(&root_buf)?;
        let learn = LearnStore::open_file(root_buf.join("vault").join("learn.sqlite"))?;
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
            maps: BTreeMap::new(),
            search,
            graph,
            geo,
            learn,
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
            PackageFormat::Pmtiles => Err(ArkError::UnsupportedFormat {
                format: "pmtiles",
                detail: "use mount_pmtiles_map for vector/raster map archives".into(),
            }),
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

    /// Mounts a zero-copy `.pmtiles` v3 offline map archive so tiles stream via `ark://`.
    pub fn mount_pmtiles_map(
        &mut self,
        map_id: PackageId,
        path: impl AsRef<Path>,
    ) -> Result<PmTilesHeaderInfo, ArkError> {
        let reader = Arc::new(PmTilesReader::open_file(map_id.clone(), path.as_ref())?);
        let info = reader.info().clone();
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
        let progress =
            self.search
                .index_package_incremental(reader.as_ref(), batch_size, || should_pause)?;
        if !should_pause {
            self.enrich_graph_and_geo_for_reader(reader.as_ref(), batch_size.min(200));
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
        self.maps.remove(id);
        self.search.remove_package_index(id)?;
        self.graph.remove_package_nodes(id)?;
        self.geo.remove_package_pins(id)?;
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
        let deck_stats = self.learn.stats(None).unwrap_or(DeckStats {
            total_cards: 0,
            due_cards: 0,
            mastered_cards: 0,
        });
        EngineSnapshot {
            engine_version: env!("CARGO_PKG_VERSION").to_owned(),
            active_mode: self.active_mode,
            resource_mode: self.budget.mode,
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
            "---\ntitle: Gobustan Petroglyphs\n---\n# Ancient Rock Art\nLocated at geo:40.1128,49.3781 near the Caspian coast.",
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

        // Save a Personal Vault note referencing `[[Gobustan Petroglyphs]]`!
        engine
            .save_vault_note(
                "trips/caspian",
                "Caspian Field Trip",
                "Planning visit to [[Gobustan Petroglyphs]] with offline maps.",
            )
            .expect("save vault note");

        let snap = engine.snapshot();
        assert!(snap.graph_node_count >= 3);
        assert!(snap.graph_edge_count >= 2);

        // Verify cross-package path between Personal Note and External Encyclopedia Article!
        let path = engine
            .explain_graph_connection("Caspian Field Trip", "Gobustan Petroglyphs", 3)
            .expect("explain path");
        assert!(!path.is_empty());

        // Verify geo-coordinates extracted from article are searchable on the offline map!
        let near = engine
            .query_map_near(40.11, 49.38, 10.0, 10)
            .expect("query map near Gobustan");
        assert_eq!(near.len(), 1);
        assert_eq!(near[0].pin.title, "Gobustan Petroglyphs");

        // Verify hybrid search fuses both the external article (rank #1) and the personal note (rank #2)
        let hits = engine
            .search(&SearchQuery {
                text: "Caspian coast".into(),
                mode: SearchMode::Hybrid,
                package_filter: Vec::new(),
                languages: Vec::new(),
                limit: 10,
            })
            .expect("search");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Gobustan Petroglyphs");

        let _ = fs::remove_dir_all(&tmp);
    }
}
