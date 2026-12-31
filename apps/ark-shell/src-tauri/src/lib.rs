use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use ark_core::{
    AppLifecycleState, ArkEngine, EngineSnapshot, FormFactor, HardwareTelemetry,
    InstalledPackageRecord, RandomArticleHit, StorageRootProbe, ThermalState,
    WorkspaceDiskBreakdown, WorkspaceMode,
};
use ark_formats::{EntrySummary, NormalizedDocument, PackageMetadata};
use ark_graph::{GraphNode, GraphSubgraph, PathStep};
use ark_learn::{
    CourseDetailView, CourseProgressSummary, DeckStats, FlashcardRecord, OfflineCourseManifest,
    QuizGradeReport, ReviewRating,
};
use ark_maps::{DecodedMapViewport, GeoPin, NearbyGeoHit, PmTilesHeaderInfo};
use ark_packages::{
    ActivatedPackage, DownloadProgressEvent, InstallationPlan, MirrorEndpoint, OptionalModuleId,
    OverlayPackageManifest, ReleaseUpdateCheckReport, check_github_major_release,
    fetch_remote_catalog_feed_json,
};
use ark_porter::{
    BundleImportReport, LocalTransferSessionInfo, LocalTransferStats, MicroCompileConfig,
    MicroCompileReport, MicroScreenPreview, PortableBundleManifest, PorterBudgetPreview,
    PorterSelection,
};
use ark_search::{
    CatalogDocumentRecord, FusedSearchResult, IndexProgress, SearchMode, SearchQuery,
};
use ark_toolbox::{
    CalcEvaluation, CyberOperation, CyberOutput, ReferenceEntry, UnitConversionResult,
};
use ark_types::{DevicePowerState, PackageId, ResourceBudget, ResourceMode};
use ark_vault::{
    AnnotationKind, AnnotationRecord, BacklinkRecord, ClippedArticle, ReadingProgressRecord,
    SavedNoteSummary, TrashedNoteSummary,
};
use ark_vfs::VirtualPath;
use tauri::http::{Response, StatusCode};
use tauri::{Emitter, Manager, State};

const FALLBACK_STORAGE_BUDGET_BYTES: u64 = 32 * 1024 * 1024 * 1024;

#[derive(Debug)]
struct ActiveDownloadFlags {
    cancel: Arc<AtomicBool>,
    discard: Arc<AtomicBool>,
}

#[derive(Debug)]
struct AudioTrackEntry {
    file_path: PathBuf,
    mime_type: &'static str,
    cover_path: Option<PathBuf>,
    cover_mime: Option<&'static str>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AudioFolderInfo {
    pub path: String,
    pub label: String,
    pub is_internal: bool,
    pub track_count: usize,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AudioTrackInfo {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub folder_path: String,
    pub folder_label: String,
    pub is_internal: bool,
    pub ext: String,
    pub size_bytes: u64,
    pub has_cover: bool,
    pub stream_url: String,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AudioLibrarySnapshot {
    pub internal_media_dir: String,
    pub folders: Vec<AudioFolderInfo>,
    pub tracks: Vec<AudioTrackInfo>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct AudioLibraryConfig {
    #[serde(default)]
    folders: Vec<String>,
}

#[derive(Debug)]
pub struct AppState {
    engine: Arc<RwLock<ArkEngine>>,
    active_downloads: Mutex<HashMap<String, ActiveDownloadFlags>>,
    audio_index: RwLock<HashMap<String, AudioTrackEntry>>,
    default_data_dir: PathBuf,
    pointer_file_path: PathBuf,
    storage_mode: String,
    close_to_tray: AtomicBool,
    quitting: AtomicBool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WorkspacePointer {
    pub data_dir: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceStorageInfo {
    pub current_data_dir: String,
    pub default_data_dir: String,
    pub is_custom: bool,
    pub storage_mode: String,
    pub pointer_file_path: String,
    pub free_disk_bytes: u64,
}

fn resolve_os_user_data_root() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA")
            && !local_app_data.trim().is_empty()
        {
            return Some(PathBuf::from(local_app_data).join("ARK").join("ark-data"));
        }
        if let Ok(app_data) = std::env::var("APPDATA")
            && !app_data.trim().is_empty()
        {
            return Some(PathBuf::from(app_data).join("ARK").join("ark-data"));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Some(
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("ARK")
                    .join("ark-data"),
            );
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return Some(PathBuf::from(xdg).join("ark").join("ark-data"));
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Some(
                PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("ark")
                    .join("ark-data"),
            );
        }
    }

    None
}

fn is_protected_system_install_dir(dir: &Path) -> bool {
    let lower = dir.to_string_lossy().to_ascii_lowercase();
    lower.contains("\\program files")
        || lower.starts_with("/applications")
        || lower.starts_with("/usr/")
        || lower.starts_with("/opt/")
        || lower == "/"
}

fn resolve_pointer_file_path(fallback_dir: &Path) -> PathBuf {
    if let Ok(app_data) = std::env::var("APPDATA")
        && !app_data.trim().is_empty()
    {
        return PathBuf::from(app_data)
            .join("ARK")
            .join("workspace-pointer.json");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        #[cfg(target_os = "macos")]
        {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("ARK")
                .join("workspace-pointer.json");
        }
        #[cfg(not(target_os = "macos"))]
        {
            return PathBuf::from(home)
                .join(".config")
                .join("ark")
                .join("workspace-pointer.json");
        }
    }
    fallback_dir.join("ark-workspace-pointer.json")
}

/// Determines the safe default data directory, pointer file path, and active storage mode:
/// 1. `portable_usb` if `ark-portable` / `ark-portable.txt` sits next to the executable (self-contained USB drive mode).
/// 2. `dev_workspace` during `cargo tauri dev` inside the ARK Git repository.
/// 3. `installed_os_user` in installed production builds (`%LOCALAPPDATA%\ARK\ark-data`, `~/Library/Application Support/ARK/ark-data`, `~/.local/share/ark/ark-data`), avoiding read-only `Program Files` or `/Applications`.
fn resolve_storage_bootstrap() -> (PathBuf, PathBuf, String) {
    // 1. Check Portable USB stick marker next to executable
    if let Ok(exe_path) = std::env::current_exe()
        && let Some(exe_dir) = exe_path.parent()
        && !is_protected_system_install_dir(exe_dir)
    {
        let has_marker =
            exe_dir.join("ark-portable").exists() || exe_dir.join("ark-portable.txt").exists();
        if has_marker {
            return (
                exe_dir.join("ark-data"),
                exe_dir.join("ark-workspace-pointer.json"),
                "portable_usb".to_owned(),
            );
        }
    }

    // 2. In debug builds inside the repository, keep `<repo_root>/ark-data` convenience
    if cfg!(debug_assertions) {
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir());
        let repo_candidate = if cwd.ends_with("apps/ark-shell/src-tauri")
            || cwd.ends_with("apps\\ark-shell\\src-tauri")
        {
            cwd.parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.parent())
                .unwrap_or(&cwd)
                .to_path_buf()
        } else if cwd.ends_with("src-tauri") {
            cwd.parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.parent())
                .unwrap_or(&cwd)
                .to_path_buf()
        } else {
            cwd
        };
        if repo_candidate.join("Cargo.toml").exists() {
            let pointer = resolve_pointer_file_path(&repo_candidate);
            return (
                repo_candidate.join("ark-data"),
                pointer,
                "dev_workspace".to_owned(),
            );
        }
    }

    // 3. Installed production OS user application directory
    let fallback_tmp = std::env::temp_dir().join("ark-data");
    let os_data_dir = resolve_os_user_data_root().unwrap_or_else(|| fallback_tmp.clone());
    let pointer = resolve_pointer_file_path(&os_data_dir);
    (os_data_dir, pointer, "installed_os_user".to_owned())
}

fn copy_dir_recursive_skip_existing(src: &Path, dst: &Path) -> std::io::Result<usize> {
    if !src.exists() {
        return Ok(0);
    }
    std::fs::create_dir_all(dst)?;
    let mut copied = 0usize;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        // Skip volatile SQLite shm/wal lock files once checkpointed
        if name_str.ends_with("-shm") || name_str.ends_with(".tmp") {
            continue;
        }
        let dst_path = dst.join(&file_name);
        if src_path.is_dir() {
            copied += copy_dir_recursive_skip_existing(&src_path, &dst_path)?;
        } else {
            let need_copy = match (std::fs::metadata(&src_path), std::fs::metadata(&dst_path)) {
                (Ok(sm), Ok(dm)) => sm.len() != dm.len(),
                (Ok(_), Err(_)) => true,
                _ => false,
            };
            if need_copy {
                std::fs::copy(&src_path, &dst_path)?;
                copied += 1;
            }
        }
    }
    Ok(copied)
}

impl AppState {
    fn read_engine(&self) -> std::sync::RwLockReadGuard<'_, ArkEngine> {
        self.engine
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write_engine(&self) -> std::sync::RwLockWriteGuard<'_, ArkEngine> {
        self.engine
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Default for AppState {
    fn default() -> Self {
        let hw = HardwareTelemetry::detect(None);
        let initial_storage = if hw.free_disk_bytes > 0 {
            hw.free_disk_bytes
        } else {
            FALLBACK_STORAGE_BUDGET_BYTES
        };
        let budget = ResourceBudget::preset(ResourceMode::Balanced, initial_storage);
        let fallback_dir = std::env::temp_dir().join("ark-default");
        Self {
            engine: Arc::new(RwLock::new(ArkEngine::new(budget))),
            active_downloads: Mutex::new(HashMap::new()),
            audio_index: RwLock::new(HashMap::new()),
            pointer_file_path: fallback_dir.join("workspace-pointer.json"),
            default_data_dir: fallback_dir,
            storage_mode: "in_memory_test".to_owned(),
            close_to_tray: AtomicBool::new(true),
            quitting: AtomicBool::new(false),
        }
    }
}

#[tauri::command]
fn get_engine_snapshot(state: State<'_, AppState>) -> Result<EngineSnapshot, String> {
    let guard = state.read_engine();
    Ok(guard.snapshot())
}

#[tauri::command]
fn set_tray_preferences(close_to_tray: bool, state: State<'_, AppState>) -> Result<bool, String> {
    state.close_to_tray.store(close_to_tray, Ordering::Relaxed);
    Ok(close_to_tray)
}

#[tauri::command]
fn hide_to_system_tray(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(desktop)]
    if let Some(win) = app.get_webview_window("main") {
        win.hide().map_err(|e| e.to_string())?;
    }
    #[cfg(not(desktop))]
    let _ = app;
    Ok(())
}

#[tauri::command]
fn quit_ark_app(app: tauri::AppHandle, state: State<'_, AppState>) {
    let _ = state.write_engine().flush_background_indexing();
    state.quitting.store(true, Ordering::Relaxed);
    app.exit(0);
}

#[cfg(desktop)]
fn show_and_focus_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

#[cfg(desktop)]
fn setup_system_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    const DEDICATED_TRAY_ICON: tauri::image::Image<'_> =
        tauri::include_image!("../../../assets/logo/tray-icon.png");

    let show_item = MenuItemBuilder::with_id("show", "Open ARK").build(app)?;
    let hide_item = MenuItemBuilder::with_id("hide", "Hide to System Tray").build(app)?;
    let omnibar_item = MenuItemBuilder::with_id("omnibar", "Quick Search & Commands").build(app)?;
    let capture_item =
        MenuItemBuilder::with_id("quick_capture", "Quick Capture Thought").build(app)?;
    let note_item = MenuItemBuilder::with_id("new_note", "New Vault Note").build(app)?;
    let library_item =
        MenuItemBuilder::with_id("library", "Library & Knowledge Graph").build(app)?;
    let eco_item = MenuItemBuilder::with_id("mode_eco", "Power: Battery Saver (Eco)").build(app)?;
    let bal_item = MenuItemBuilder::with_id("mode_balanced", "Power: Balanced").build(app)?;
    let perf_item = MenuItemBuilder::with_id("mode_perf", "Power: Maximum Speed").build(app)?;
    let quit_item = MenuItemBuilder::with_id("quit", "Quit ARK Completely").build(app)?;

    let menu = MenuBuilder::new(app)
        .item(&show_item)
        .item(&hide_item)
        .separator()
        .item(&omnibar_item)
        .item(&capture_item)
        .item(&note_item)
        .item(&library_item)
        .separator()
        .item(&eco_item)
        .item(&bal_item)
        .item(&perf_item)
        .separator()
        .item(&quit_item)
        .build()?;

    let tray_builder = TrayIconBuilder::with_id("ark-main-tray")
        .icon(DEDICATED_TRAY_ICON)
        .icon_as_template(true)
        .menu(&menu)
        .tooltip("ARK — Offline Knowledge Ecosystem")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_and_focus_main_window(app),
            "hide" => {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.hide();
                }
            }
            "omnibar" => {
                show_and_focus_main_window(app);
                let _ = app.emit("ark://tray-action", "omnibar");
            }
            "quick_capture" => {
                show_and_focus_main_window(app);
                let _ = app.emit("ark://tray-action", "quick_capture");
            }
            "new_note" => {
                show_and_focus_main_window(app);
                let _ = app.emit("ark://tray-action", "new_note");
            }
            "library" => {
                show_and_focus_main_window(app);
                let _ = app.emit("ark://tray-action", "library");
            }
            "mode_eco" | "mode_balanced" | "mode_perf" => {
                let target_mode = match event.id().as_ref() {
                    "mode_eco" => ResourceMode::Eco,
                    "mode_perf" => ResourceMode::Performance,
                    _ => ResourceMode::Balanced,
                };
                let state = app.state::<AppState>();
                let snap = {
                    let mut guard = state.write_engine();
                    let current_storage = guard.resource_budget().storage_limit_bytes;
                    let budget = ResourceBudget::preset(target_mode, current_storage);
                    guard.set_resource_budget(budget);
                    guard.snapshot()
                };
                let _ = app.emit("ark://tray-snapshot", snap);
            }
            "quit" => {
                let state = app.state::<AppState>();
                state.quitting.store(true, Ordering::Relaxed);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(win) = app.get_webview_window("main") {
                    if win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false) {
                        let _ = win.set_focus();
                    } else {
                        show_and_focus_main_window(app);
                    }
                }
            }
        });

    let _ = tray_builder.build(app)?;
    Ok(())
}

#[tauri::command]
fn get_hardware_telemetry(state: State<'_, AppState>) -> Result<HardwareTelemetry, String> {
    let guard = state.read_engine();
    Ok(guard.detect_hardware())
}

#[tauri::command]
fn get_seed_catalog(
    category: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<OverlayPackageManifest>, String> {
    let guard = state.read_engine();
    guard
        .catalog_packages(category.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn import_catalog_feed_json(raw_json: String, state: State<'_, AppState>) -> Result<usize, String> {
    let guard = state.read_engine();
    let count = guard
        .import_catalog_feed_json(&raw_json)
        .map_err(|e| e.to_string())?;
    if let Some(root) = guard.data_root() {
        let cat_dir = root.join("catalogs");
        let _ = std::fs::create_dir_all(&cat_dir);
        let _ = std::fs::write(cat_dir.join("remote-mirrors.json"), &raw_json);
    }
    Ok(count)
}

#[tauri::command]
async fn refresh_remote_mirror_catalog(
    url: Option<String>,
    app: tauri::AppHandle,
) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let raw_json = fetch_remote_catalog_feed_json(url.as_deref(), env!("CARGO_PKG_VERSION"))
            .map_err(|e| e.to_string())?;
        let state = app.state::<AppState>();
        let guard = state.read_engine();
        let count = guard
            .import_catalog_feed_json(&raw_json)
            .map_err(|e| e.to_string())?;
        if let Some(root) = guard.data_root() {
            let cat_dir = root.join("catalogs");
            let _ = std::fs::create_dir_all(&cat_dir);
            let _ = std::fs::write(cat_dir.join("remote-mirrors.json"), &raw_json);
        }
        Ok(count)
    })
    .await
    .map_err(|e| format!("catalog update worker failed: {e}"))?
}

#[tauri::command]
fn import_mirror_catalog_from_file(
    file_path: String,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let raw_json = std::fs::read_to_string(file_path.trim())
        .map_err(|e| format!("Cannot read catalog JSON file: {e}"))?;
    import_catalog_feed_json(raw_json, state)
}

#[tauri::command]
async fn check_app_release_update(
    repo_slug: Option<String>,
) -> Result<ReleaseUpdateCheckReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        check_github_major_release(env!("CARGO_PKG_VERSION"), repo_slug.as_deref())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("release check task failed: {e}"))?
}

#[tauri::command]
fn add_custom_package_mirror(
    package_id: String,
    url: String,
    priority: Option<u16>,
    region: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let endpoint = MirrorEndpoint {
        url,
        priority: priority.unwrap_or(0),
        region,
    };
    let guard = state.read_engine();
    guard
        .add_custom_mirror(&id, &endpoint)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn preview_resource_plan(
    package_ids: Vec<String>,
    modules: Vec<OptionalModuleId>,
    build_indexes: bool,
    state: State<'_, AppState>,
) -> Result<InstallationPlan, String> {
    let guard = state.read_engine();
    let catalog = guard.catalog_packages(None).map_err(|e| e.to_string())?;

    let mut chosen = Vec::new();
    for raw_id in package_ids {
        let parsed = PackageId::parse(raw_id).map_err(|e| e.to_string())?;
        if let Some(m) = catalog.iter().find(|item| item.package_id == parsed) {
            chosen.push(m.clone());
        }
    }

    Ok(guard.plan_catalog_selection(&chosen, &modules, build_indexes))
}

#[tauri::command]
fn set_custom_budget_limits(
    storage_limit_bytes: u64,
    staging_limit_bytes: u64,
    ram_ceiling_bytes: u64,
    state: State<'_, AppState>,
) -> Result<EngineSnapshot, String> {
    let mut guard = state.write_engine();
    let mut next = guard.resource_budget().clone();
    next.mode = ResourceMode::Custom;
    next.storage_limit_bytes = storage_limit_bytes.max(16 * 1024 * 1024);
    next.staging_limit_bytes = staging_limit_bytes.max(16 * 1024 * 1024);
    next.ram_ceiling_bytes = ram_ceiling_bytes.max(32 * 1024 * 1024);
    guard.set_resource_budget(next);
    Ok(guard.snapshot())
}

#[tauri::command]
fn cancel_overlay_download(
    package_id: String,
    discard_partial: Option<bool>,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let should_discard = discard_partial.unwrap_or(false);
    let was_active = {
        let map = state
            .active_downloads
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if let Some(flags) = map.get(&package_id) {
            if should_discard {
                flags.discard.store(true, Ordering::Relaxed);
            }
            flags.cancel.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    };

    if should_discard && !was_active {
        let parsed = PackageId::parse(&package_id).map_err(|e| e.to_string())?;
        let guard = state.read_engine();
        let removed = guard
            .discard_package_staging(&parsed)
            .map_err(|e| e.to_string())?;
        return Ok(removed);
    }

    Ok(was_active)
}

#[tauri::command]
async fn install_overlay_package(
    package_id: Option<String>,
    manifest: Option<OverlayPackageManifest>,
    app: tauri::AppHandle,
) -> Result<ActivatedPackage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();

        // Phase 1: Lock briefly (<0.1ms) to resolve manifest & validate storage/staging budget
        let (resolved_manifest, installer) = {
            let guard = state.read_engine();
            let resolved = if let Some(m) = manifest {
                m
            } else if let Some(raw_id) = package_id {
                let parsed_id = PackageId::parse(raw_id).map_err(|e| e.to_string())?;
                let catalog = guard.catalog_packages(None).map_err(|e| e.to_string())?;
                catalog
                    .into_iter()
                    .find(|item| item.package_id == parsed_id)
                    .ok_or_else(|| format!("package '{}' not found in mirror catalog", parsed_id))?
            } else {
                return Err("either packageId or manifest must be provided".to_owned());
            };
            let inst = guard
                .prepare_overlay_install(&resolved)
                .map_err(|e| e.to_string())?;
            (resolved, inst)
        };

        let pkg_key = resolved_manifest.package_id.to_string();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let discard_flag = Arc::new(AtomicBool::new(false));
        {
            let mut active = state
                .active_downloads
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            active.insert(
                pkg_key.clone(),
                ActiveDownloadFlags {
                    cancel: Arc::clone(&cancel_flag),
                    discard: Arc::clone(&discard_flag),
                },
            );
        }

        let app_for_cb = app.clone();
        let progress_cb = move |evt: DownloadProgressEvent| {
            let _ = app_for_cb.emit("ark://download-progress", &evt);
        };

        // Phase 2: Stream HTTPS download & verify SHA-256 WITHOUT holding the engine mutex!
        let result = installer.install_from_mirrors_with_progress(
            &resolved_manifest,
            Some(&cancel_flag),
            Some(&progress_cb),
        );

        let activated = match result {
            Ok(act) => act,
            Err(err) => {
                let should_discard = discard_flag.load(Ordering::Relaxed);
                {
                    let mut active = state
                        .active_downloads
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    active.remove(&pkg_key);
                }
                if should_discard {
                    let _ = installer.abort_staging_for_package(&resolved_manifest.package_id);
                    return Err("Download cancelled and partial file removed".to_owned());
                }
                return Err(err.to_string());
            }
        };

        let _ = app.emit(
            "ark://download-progress",
            &DownloadProgressEvent {
                package_id: pkg_key.clone(),
                stage: "indexing".to_owned(),
                received_bytes: resolved_manifest.download_bytes,
                total_bytes: resolved_manifest.download_bytes,
                percent: 100.0,
                speed_bytes_per_sec: 0,
                eta_seconds: Some(0),
                mirror_url: Some(activated.used_mirror_url.clone()),
            },
        );

        // Phase 3: Re-lock briefly to mount reader & index initial batch
        {
            let mut guard = state.write_engine();
            guard.finalize_overlay_install(&resolved_manifest, &activated);
        }

        {
            let mut active = state
                .active_downloads
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            active.remove(&pkg_key);
        }

        let _ = app.emit(
            "ark://download-progress",
            &DownloadProgressEvent {
                package_id: pkg_key,
                stage: "done".to_owned(),
                received_bytes: resolved_manifest.download_bytes,
                total_bytes: resolved_manifest.download_bytes,
                percent: 100.0,
                speed_bytes_per_sec: 0,
                eta_seconds: Some(0),
                mirror_url: Some(activated.used_mirror_url.clone()),
            },
        );

        Ok(activated)
    })
    .await
    .map_err(|e| format!("installer worker failed: {e}"))?
}

// --- Atlas Mode: Knowledge Graph & Offline PMTiles Maps Commands ---

#[tauri::command]
fn mount_pmtiles_map(
    map_id: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<PmTilesHeaderInfo, String> {
    let id = PackageId::parse(map_id).map_err(|e| e.to_string())?;
    let mut guard = state.write_engine();
    guard.mount_pmtiles_map(id, path).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_mounted_maps(state: State<'_, AppState>) -> Result<Vec<PmTilesHeaderInfo>, String> {
    let guard = state.read_engine();
    Ok(guard.list_mounted_maps())
}

#[tauri::command]
async fn query_vector_map_viewport(
    center_lat: f64,
    center_lon: f64,
    lat_span_deg: f64,
    lon_span_deg: f64,
    state: State<'_, AppState>,
) -> Result<DecodedMapViewport, String> {
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = engine.read().unwrap_or_else(|p| p.into_inner());
        guard.decode_vector_map_viewport(center_lat, center_lon, lat_span_deg, lon_span_deg)
    })
    .await
    .map_err(|e| format!("map viewport task failed: {e}"))
}

#[tauri::command]
async fn step_background_indexing(
    state: State<'_, AppState>,
) -> Result<Option<IndexProgress>, String> {
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        // 1. Short read lock to grab the next pending job handle.
        let Some(job) = engine
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .next_background_index_job()
        else {
            return Ok(None);
        };
        // 2. Decode and sanitize the entire cluster-sequential batch completely lock-free!
        let (docs, scanned) = job
            .reader
            .read_searchable_batch(job.resume_offset, job.batch_size)
            .map_err(|e| e.to_string())?;
        // 3. Brief write lock to commit prepared batch into Tantivy + SQLite catalog.
        let mut guard = engine.write().unwrap_or_else(|p| p.into_inner());
        guard
            .commit_background_index_batch(&job, &docs, scanned)
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("background indexer task failed: {e}"))?
}

#[tauri::command]
fn flush_background_indexing(state: State<'_, AppState>) -> Result<(), String> {
    state
        .write_engine()
        .flush_background_indexing()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn quick_capture_vault_note(
    destination: String,
    markdown_text: String,
    custom_title: Option<String>,
    state: State<'_, AppState>,
) -> Result<SavedNoteSummary, String> {
    let mut guard = state.write_engine();
    guard
        .quick_capture_note(&destination, &markdown_text, custom_title.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_reading_progress_cmd(
    package_id: String,
    entry_path: String,
    title: String,
    scroll_ratio: f64,
    heading_anchor: Option<String>,
    state: State<'_, AppState>,
) -> Result<ReadingProgressRecord, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let guard = state.read_engine();
    guard
        .save_reading_progress(
            &id,
            &entry_path,
            &title,
            scroll_ratio,
            heading_anchor.as_deref(),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_reading_progress_cmd(
    package_id: String,
    entry_path: String,
    state: State<'_, AppState>,
) -> Result<Option<ReadingProgressRecord>, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let guard = state.read_engine();
    guard
        .get_reading_progress(&id, &entry_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_recent_reading_progress_cmd(
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<ReadingProgressRecord>, String> {
    let guard = state.read_engine();
    guard
        .list_recent_reading_progress(limit.unwrap_or(8))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn explore_knowledge_graph(
    center_query: String,
    max_depth: Option<usize>,
    max_nodes: Option<usize>,
    include_candidates: Option<bool>,
    state: State<'_, AppState>,
) -> Result<GraphSubgraph, String> {
    let guard = state.read_engine();
    let default_max = if center_query.trim().is_empty() {
        220
    } else {
        80
    };
    guard
        .explore_graph(
            &center_query,
            max_depth.unwrap_or(2),
            max_nodes.unwrap_or(default_max),
            include_candidates.unwrap_or(true),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn suggest_graph_nodes(
    query: String,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<GraphNode>, String> {
    let guard = state.read_engine();
    guard
        .suggest_graph_nodes(&query, limit.unwrap_or(10))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn explain_knowledge_path(
    from_query: String,
    to_query: String,
    max_hops: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<PathStep>, String> {
    let guard = state.read_engine();
    guard
        .explain_graph_connection(&from_query, &to_query, max_hops.unwrap_or(4))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn review_candidate_edge(
    edge_id: i64,
    accept: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let guard = state.read_engine();
    guard
        .review_graph_edge(edge_id, accept)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn pin_document_coordinates(
    package_id: String,
    entry_path: String,
    title: String,
    lat: f64,
    lon: f64,
    label: Option<String>,
    state: State<'_, AppState>,
) -> Result<GeoPin, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let guard = state.read_engine();
    guard
        .pin_document_location(&id, &entry_path, &title, lat, lon, label.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn query_map_nearby(
    lat: f64,
    lon: f64,
    radius_km: Option<f64>,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<NearbyGeoHit>, String> {
    let guard = state.read_engine();
    guard
        .query_map_near(lat, lon, radius_km.unwrap_or(50.0), limit.unwrap_or(25))
        .map_err(|e| e.to_string())
}

// --- ARK Learn & ARK Toolbox Commands ---

#[tauri::command]
fn create_flashcard(
    deck_name: String,
    front_prompt: String,
    back_answer: String,
    source_package_id: Option<String>,
    source_entry_path: Option<String>,
    source_quote: Option<String>,
    state: State<'_, AppState>,
) -> Result<FlashcardRecord, String> {
    let pkg_opt = match source_package_id {
        Some(raw) if !raw.trim().is_empty() => {
            Some(PackageId::parse(raw).map_err(|e| e.to_string())?)
        }
        _ => None,
    };
    let guard = state.read_engine();
    guard
        .create_flashcard(
            &deck_name,
            &front_prompt,
            &back_answer,
            pkg_opt.as_ref(),
            source_entry_path.as_deref(),
            source_quote.as_deref(),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_due_flashcards(
    deck_filter: Option<String>,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<FlashcardRecord>, String> {
    let guard = state.read_engine();
    guard
        .due_flashcards(deck_filter.as_deref(), limit.unwrap_or(20))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn review_flashcard(
    card_id: i64,
    rating: ReviewRating,
    state: State<'_, AppState>,
) -> Result<FlashcardRecord, String> {
    let guard = state.read_engine();
    guard
        .review_flashcard(card_id, rating)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_learn_stats(state: State<'_, AppState>) -> Result<DeckStats, String> {
    let guard = state.read_engine();
    guard.learn_stats().map_err(|e| e.to_string())
}

#[tauri::command]
fn import_offline_course(
    raw_json: String,
    state: State<'_, AppState>,
) -> Result<OfflineCourseManifest, String> {
    let guard = state.read_engine();
    guard
        .import_course_json(&raw_json)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn submit_course_quiz(
    course_id: String,
    lesson_id: String,
    selected_indices: Vec<usize>,
    state: State<'_, AppState>,
) -> Result<QuizGradeReport, String> {
    let guard = state.read_engine();
    guard
        .submit_lesson_quiz(&course_id, &lesson_id, &selected_indices)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_course_progress(state: State<'_, AppState>) -> Result<Vec<CourseProgressSummary>, String> {
    let guard = state.read_engine();
    guard.list_course_progress().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_offline_course_detail(
    course_id: String,
    state: State<'_, AppState>,
) -> Result<CourseDetailView, String> {
    let guard = state.read_engine();
    guard
        .get_course_detail(&course_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_offline_course(course_id: String, state: State<'_, AppState>) -> Result<(), String> {
    let guard = state.read_engine();
    guard.delete_course(&course_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn eval_scientific_calc(
    expression: String,
    state: State<'_, AppState>,
) -> Result<CalcEvaluation, String> {
    let guard = state.read_engine();
    guard
        .eval_calculator(&expression)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn convert_units_tool(
    value: f64,
    from_unit: String,
    to_unit: String,
    state: State<'_, AppState>,
) -> Result<UnitConversionResult, String> {
    let guard = state.read_engine();
    guard
        .convert_units(value, &from_unit, &to_unit)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn execute_cyber_tool(
    operation: CyberOperation,
    input: String,
    state: State<'_, AppState>,
) -> Result<CyberOutput, String> {
    let guard = state.read_engine();
    guard
        .run_cyber_tool(&operation, &input)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn lookup_quick_reference(
    query: String,
    state: State<'_, AppState>,
) -> Result<Vec<ReferenceEntry>, String> {
    let guard = state.read_engine();
    Ok(guard.lookup_quick_reference(&query))
}

// --- ARK Porter & Mobile Runtime Commands ---

#[tauri::command]
fn preview_porter_budget(
    selection: PorterSelection,
    state: State<'_, AppState>,
) -> Result<PorterBudgetPreview, String> {
    let guard = state.read_engine();
    Ok(guard.preview_porter_budget(&selection))
}

#[tauri::command]
fn export_porter_bundle(
    selection: PorterSelection,
    dest_dir: String,
    enforce_budget: Option<bool>,
    state: State<'_, AppState>,
) -> Result<PortableBundleManifest, String> {
    let guard = state.read_engine();
    guard
        .export_porter_bundle(&selection, dest_dir, enforce_budget.unwrap_or(true))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn import_porter_bundle(
    bundle_dir: String,
    state: State<'_, AppState>,
) -> Result<BundleImportReport, String> {
    let mut guard = state.write_engine();
    guard
        .import_porter_bundle(bundle_dir)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn start_porter_lan_server(
    bundle_dir: String,
    bind_addr: Option<String>,
    state: State<'_, AppState>,
) -> Result<LocalTransferSessionInfo, String> {
    let mut guard = state.write_engine();
    let addr = bind_addr.unwrap_or_else(|| "0.0.0.0:0".to_owned());
    guard
        .start_porter_lan_server(bundle_dir, &addr)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_porter_lan_stats(state: State<'_, AppState>) -> Result<Option<LocalTransferStats>, String> {
    let guard = state.read_engine();
    Ok(guard.porter_lan_server_stats())
}

#[tauri::command]
fn stop_porter_lan_server(state: State<'_, AppState>) -> Result<(), String> {
    let mut guard = state.write_engine();
    guard.stop_porter_lan_server();
    Ok(())
}

#[tauri::command]
fn pull_porter_lan_bundle(
    pairing_url: String,
    state: State<'_, AppState>,
) -> Result<BundleImportReport, String> {
    let mut guard = state.write_engine();
    guard
        .pull_porter_lan_bundle(&pairing_url)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn update_mobile_runtime_state(
    form_factor: Option<FormFactor>,
    lifecycle: AppLifecycleState,
    thermal: ThermalState,
    prefers_reduced_motion: bool,
    power: Option<DevicePowerState>,
    state: State<'_, AppState>,
) -> Result<EngineSnapshot, String> {
    let mut guard = state.write_engine();
    guard.update_mobile_runtime(form_factor, lifecycle, thermal, prefers_reduced_motion);
    if let Some(power_state) = power {
        guard.set_power_state(power_state);
    }
    Ok(guard.snapshot())
}

#[tauri::command]
fn probe_storage_directory_cmd(
    path: String,
    state: State<'_, AppState>,
) -> Result<StorageRootProbe, String> {
    let guard = state.read_engine();
    Ok(guard.probe_storage_root(path))
}

#[tauri::command]
fn compile_esp32_arkmicro(
    package_ids: Vec<String>,
    include_vault: bool,
    sd_budget_bytes: u64,
    max_entry_bytes: Option<usize>,
    output_path: String,
    state: State<'_, AppState>,
) -> Result<MicroCompileReport, String> {
    let mut parsed_ids = Vec::with_capacity(package_ids.len());
    for raw in package_ids {
        parsed_ids.push(PackageId::parse(raw).map_err(|e| e.to_string())?);
    }
    let cfg = MicroCompileConfig {
        sd_budget_bytes,
        max_entry_uncompressed_bytes: max_entry_bytes.unwrap_or(16 * 1024),
        max_entries: 25_000,
    };
    let guard = state.read_engine();
    guard
        .compile_arkmicro_package(&parsed_ids, include_vault, &cfg, output_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn preview_esp32_portal_html(
    arkmicro_path: String,
    request_uri: Option<String>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let guard = state.read_engine();
    let uri = request_uri.unwrap_or_else(|| "/".to_owned());
    let (_, html) = guard
        .preview_arkmicro_wifi_portal(arkmicro_path, &uri)
        .map_err(|e| e.to_string())?;
    Ok(html)
}

#[tauri::command]
fn preview_esp32_eink_page(
    arkmicro_path: String,
    key: String,
    cols: Option<usize>,
    rows: Option<usize>,
    page_index: Option<usize>,
    state: State<'_, AppState>,
) -> Result<MicroScreenPreview, String> {
    let guard = state.read_engine();
    guard
        .preview_arkmicro_eink_page(
            arkmicro_path,
            &key,
            cols.unwrap_or(36),
            rows.unwrap_or(10),
            page_index.unwrap_or(0),
        )
        .map_err(|e| e.to_string())
}

// --- Vault & Document Commands ---

#[tauri::command]
fn save_vault_note(
    note_rel_path: String,
    title: String,
    markdown_body: String,
    state: State<'_, AppState>,
) -> Result<SavedNoteSummary, String> {
    let mut guard = state.write_engine();
    guard
        .save_vault_note(&note_rel_path, &title, &markdown_body)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn clip_web_url(url: String, state: State<'_, AppState>) -> Result<ClippedArticle, String> {
    let mut guard = state.write_engine();
    guard.clip_web_url(&url).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_vault_notes(state: State<'_, AppState>) -> Result<Vec<SavedNoteSummary>, String> {
    let guard = state.read_engine();
    guard.list_vault_notes().map_err(|e| e.to_string())
}

#[tauri::command]
fn read_vault_note_raw(entry_path: String, state: State<'_, AppState>) -> Result<String, String> {
    let guard = state.read_engine();
    guard
        .read_vault_note_markdown(&entry_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_vault_note(
    entry_path: String,
    state: State<'_, AppState>,
) -> Result<TrashedNoteSummary, String> {
    let mut guard = state.write_engine();
    guard
        .trash_vault_note(&entry_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_vault_trash(state: State<'_, AppState>) -> Result<Vec<TrashedNoteSummary>, String> {
    let guard = state.read_engine();
    guard.list_trashed_vault_notes().map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_vault_trash_item(
    trash_id: String,
    state: State<'_, AppState>,
) -> Result<SavedNoteSummary, String> {
    let mut guard = state.write_engine();
    guard
        .restore_trashed_vault_note(&trash_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn purge_vault_trash_item(trash_id: String, state: State<'_, AppState>) -> Result<(), String> {
    let guard = state.read_engine();
    guard
        .purge_trashed_vault_note(&trash_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn empty_vault_trash_cmd(state: State<'_, AppState>) -> Result<usize, String> {
    let guard = state.read_engine();
    guard.empty_vault_trash().map_err(|e| e.to_string())
}

#[tauri::command]
fn create_vault_folder_cmd(
    folder_rel_path: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let guard = state.read_engine();
    guard
        .create_vault_folder(&folder_rel_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_vault_folders_cmd(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let guard = state.read_engine();
    guard.list_vault_folders().map_err(|e| e.to_string())
}

#[tauri::command]
fn move_vault_note_cmd(
    from_entry_path: String,
    to_rel_path: String,
    state: State<'_, AppState>,
) -> Result<SavedNoteSummary, String> {
    let mut guard = state.write_engine();
    guard
        .move_vault_note(&from_entry_path, &to_rel_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_vault_folder_cmd(
    folder_rel_path: String,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let mut guard = state.write_engine();
    guard
        .delete_vault_folder(&folder_rel_path)
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct StorageCleanupResult {
    pub freed_bytes: u64,
    pub removed_count: usize,
}

#[tauri::command]
fn get_workspace_disk_breakdown(
    state: State<'_, AppState>,
) -> Result<WorkspaceDiskBreakdown, String> {
    Ok(state.read_engine().disk_breakdown())
}

#[tauri::command]
fn clear_staging_cache_cmd(state: State<'_, AppState>) -> Result<StorageCleanupResult, String> {
    let has_active = state
        .active_downloads
        .lock()
        .map(|m| !m.is_empty())
        .unwrap_or(false);
    if has_active {
        return Err("Pause or cancel active downloads before clearing staging.".to_owned());
    }
    let (freed_bytes, removed_count) = state
        .read_engine()
        .clear_staging_cache()
        .map_err(|e| e.to_string())?;
    Ok(StorageCleanupResult {
        freed_bytes,
        removed_count,
    })
}

#[tauri::command]
fn rebuild_compact_indexes_cmd(state: State<'_, AppState>) -> Result<StorageCleanupResult, String> {
    let (freed_bytes, removed_count) = state
        .write_engine()
        .rebuild_compact_indexes()
        .map_err(|e| e.to_string())?;
    Ok(StorageCleanupResult {
        freed_bytes,
        removed_count,
    })
}

#[tauri::command]
fn get_workspace_storage_info(state: State<'_, AppState>) -> Result<WorkspaceStorageInfo, String> {
    let guard = state.read_engine();
    let current = guard
        .data_root()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| state.default_data_dir.clone());
    let hw = HardwareTelemetry::detect(Some(&current));
    let is_custom = current != state.default_data_dir;
    let mode_label = if is_custom {
        "custom_external".to_owned()
    } else {
        state.storage_mode.clone()
    };
    Ok(WorkspaceStorageInfo {
        current_data_dir: current.to_string_lossy().into_owned(),
        default_data_dir: state.default_data_dir.to_string_lossy().into_owned(),
        is_custom,
        storage_mode: mode_label,
        pointer_file_path: state.pointer_file_path.to_string_lossy().into_owned(),
        free_disk_bytes: hw.free_disk_bytes,
    })
}

#[tauri::command]
fn switch_workspace_data_dir(
    new_dir: String,
    migrate_existing: bool,
    state: State<'_, AppState>,
) -> Result<EngineSnapshot, String> {
    let trimmed = new_dir.trim();
    if trimmed.is_empty() {
        return Err("Target workspace folder path cannot be empty.".to_owned());
    }
    let dst_dir = PathBuf::from(trimmed);
    std::fs::create_dir_all(&dst_dir)
        .map_err(|e| format!("Cannot create target folder '{}': {e}", dst_dir.display()))?;

    let mut guard = state.write_engine();
    let _ = guard.flush_background_indexing();
    guard.flush_all_databases();
    let old_dir = guard.data_root().map(Path::to_path_buf);

    if migrate_existing
        && let Some(src_root) = old_dir.as_ref()
        && src_root != &dst_dir
    {
        for sub in ["vault", "packages", "indexes", "catalogs", "config"] {
            let _ = copy_dir_recursive_skip_existing(&src_root.join(sub), &dst_dir.join(sub));
        }
    }

    let hw = HardwareTelemetry::detect(Some(&dst_dir));
    let storage_limit = if hw.free_disk_bytes > 0 {
        hw.free_disk_bytes
    } else {
        FALLBACK_STORAGE_BUDGET_BYTES
    };
    let next_budget = ResourceBudget::preset(guard.resource_budget().mode, storage_limit);
    let next_engine = ArkEngine::open_with_data_dir(next_budget, &dst_dir).map_err(|e| {
        format!(
            "Failed to initialize workspace in '{}': {e}",
            dst_dir.display()
        )
    })?;

    if let Some(parent) = state.pointer_file_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let pointer = WorkspacePointer {
        data_dir: dst_dir.to_string_lossy().into_owned(),
    };
    if let Ok(json) = serde_json::to_string_pretty(&pointer) {
        let _ = std::fs::write(&state.pointer_file_path, json);
    }

    *guard = next_engine;
    Ok(guard.snapshot())
}

#[tauri::command]
fn read_portable_config(key: String, state: State<'_, AppState>) -> Result<Option<String>, String> {
    let guard = state.read_engine();
    guard
        .read_portable_config_json(&key)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn write_portable_config(
    key: String,
    json_value: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let guard = state.read_engine();
    guard
        .write_portable_config_json(&key, &json_value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_all_flashcards_cmd(
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<FlashcardRecord>, String> {
    let guard = state.read_engine();
    guard
        .list_all_flashcards(limit.unwrap_or(100))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_flashcard_cmd(card_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    let guard = state.read_engine();
    guard.delete_flashcard(card_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn update_flashcard_cmd(
    card_id: i64,
    deck_name: String,
    front_prompt: String,
    back_answer: String,
    state: State<'_, AppState>,
) -> Result<FlashcardRecord, String> {
    let guard = state.read_engine();
    guard
        .update_flashcard(card_id, &deck_name, &front_prompt, &back_answer)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_installed_package(
    package_id: String,
    state: State<'_, AppState>,
) -> Result<InstalledPackageRecord, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let mut guard = state.write_engine();
    guard.remove_package(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_vault_backlinks(
    target_ref: String,
    state: State<'_, AppState>,
) -> Result<Vec<BacklinkRecord>, String> {
    let guard = state.read_engine();
    guard
        .vault_backlinks(&target_ref)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn add_document_annotation(
    package_id: String,
    entry_path: String,
    kind: AnnotationKind,
    selected_quote: Option<String>,
    note_body: Option<String>,
    state: State<'_, AppState>,
) -> Result<AnnotationRecord, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let guard = state.read_engine();
    guard
        .add_annotation(
            &id,
            &entry_path,
            kind,
            selected_quote.as_deref(),
            note_body.as_deref(),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_document_annotations(
    package_id: String,
    entry_path: String,
    state: State<'_, AppState>,
) -> Result<Vec<AnnotationRecord>, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let guard = state.read_engine();
    guard
        .list_annotations(&id, &entry_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_document_annotation(
    annotation_id: i64,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let guard = state.read_engine();
    guard
        .delete_annotation(annotation_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_all_annotations_cmd(
    kind: Option<AnnotationKind>,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<AnnotationRecord>, String> {
    let guard = state.read_engine();
    guard
        .list_all_annotations(kind, limit.unwrap_or(100))
        .map_err(|e| e.to_string())
}

// --- Native OS File & Folder Dialog Commands (Zero External Crate Dependencies) ---

#[cfg(target_os = "windows")]
fn run_windows_dialog_script(
    script: &str,
    envs: &[(&str, &str)],
) -> Result<Option<String>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-Sta", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("failed to launch native dialog: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if stdout.is_empty() {
        Ok(None)
    } else {
        Ok(Some(stdout))
    }
}

#[tauri::command]
async fn pick_directory_dialog(
    title: Option<String>,
    initial_dir: Option<String>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let prompt = title.unwrap_or_else(|| "Select Folder".to_owned());
        let init = initial_dir.unwrap_or_default();

        #[cfg(target_os = "windows")]
        {
            let script = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Application]::EnableVisualStyles()
$dlg = New-Object System.Windows.Forms.FolderBrowserDialog
$dlg.Description = $env:ARK_DLG_TITLE
$dlg.ShowNewFolderButton = $true
if ($env:ARK_DLG_INIT -and (Test-Path -LiteralPath $env:ARK_DLG_INIT)) {
    $dlg.SelectedPath = $env:ARK_DLG_INIT
}
$owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {
    [Console]::Out.Write($dlg.SelectedPath)
}
$owner.Dispose()
"#;
            run_windows_dialog_script(
                script,
                &[("ARK_DLG_TITLE", &prompt), ("ARK_DLG_INIT", &init)],
            )
        }

        #[cfg(target_os = "macos")]
        {
            let _ = init;
            let osa = format!(
                "POSIX path of (choose folder with prompt {:?})",
                prompt.replace('"', "'")
            );
            let out = std::process::Command::new("osascript")
                .args(["-e", &osa])
                .output()
                .map_err(|e| e.to_string())?;
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            return Ok((!path.is_empty()).then_some(path));
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = init;
            let out = std::process::Command::new("zenity")
                .args(["--file-selection", "--directory", "--title", &prompt])
                .output()
                .map_err(|e| e.to_string())?;
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            Ok((!path.is_empty()).then_some(path))
        }
    })
    .await
    .map_err(|e| format!("dialog task failed: {e}"))?
}

#[tauri::command]
async fn pick_open_file_dialog(
    title: Option<String>,
    filter_label: Option<String>,
    extensions: Option<Vec<String>>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let prompt = title.unwrap_or_else(|| "Select File".to_owned());
        let label = filter_label.unwrap_or_else(|| "Supported Files".to_owned());
        let exts = extensions.unwrap_or_default();

        #[cfg(target_os = "windows")]
        {
            let filter_str = if exts.is_empty() {
                "All Files (*.*)|*.*".to_owned()
            } else {
                let globs = exts
                    .iter()
                    .map(|e| format!("*.{}", e.trim_start_matches('.')))
                    .collect::<Vec<_>>()
                    .join(";");
                format!("{label} ({globs})|{globs}|All Files (*.*)|*.*")
            };
            let script = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Application]::EnableVisualStyles()
$dlg = New-Object System.Windows.Forms.OpenFileDialog
$dlg.Title = $env:ARK_DLG_TITLE
$dlg.Filter = $env:ARK_DLG_FILTER
$owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {
    [Console]::Out.Write($dlg.FileName)
}
$owner.Dispose()
"#;
            run_windows_dialog_script(
                script,
                &[("ARK_DLG_TITLE", &prompt), ("ARK_DLG_FILTER", &filter_str)],
            )
        }

        #[cfg(target_os = "macos")]
        {
            let _ = (label, exts);
            let osa = format!(
                "POSIX path of (choose file with prompt {:?})",
                prompt.replace('"', "'")
            );
            let out = std::process::Command::new("osascript")
                .args(["-e", &osa])
                .output()
                .map_err(|e| e.to_string())?;
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            return Ok((!path.is_empty()).then_some(path));
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = (label, exts);
            let out = std::process::Command::new("zenity")
                .args(["--file-selection", "--title", &prompt])
                .output()
                .map_err(|e| e.to_string())?;
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            Ok((!path.is_empty()).then_some(path))
        }
    })
    .await
    .map_err(|e| format!("dialog task failed: {e}"))?
}

#[tauri::command]
async fn pick_save_file_dialog(
    title: Option<String>,
    default_name: Option<String>,
    filter_label: Option<String>,
    extensions: Option<Vec<String>>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let prompt = title.unwrap_or_else(|| "Save File".to_owned());
        let def_name = default_name.unwrap_or_else(|| "ark-export.arkmicro".to_owned());
        let label = filter_label.unwrap_or_else(|| "ARK Micro Archive".to_owned());
        let exts = extensions.unwrap_or_default();

        #[cfg(target_os = "windows")]
        {
            let filter_str = if exts.is_empty() {
                "All Files (*.*)|*.*".to_owned()
            } else {
                let globs = exts
                    .iter()
                    .map(|e| format!("*.{}", e.trim_start_matches('.')))
                    .collect::<Vec<_>>()
                    .join(";");
                format!("{label} ({globs})|{globs}|All Files (*.*)|*.*")
            };
            let script = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Application]::EnableVisualStyles()
$dlg = New-Object System.Windows.Forms.SaveFileDialog
$dlg.Title = $env:ARK_DLG_TITLE
$dlg.FileName = $env:ARK_DLG_DEFAULT
$dlg.Filter = $env:ARK_DLG_FILTER
$owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {
    [Console]::Out.Write($dlg.FileName)
}
$owner.Dispose()
"#;
            run_windows_dialog_script(
                script,
                &[
                    ("ARK_DLG_TITLE", &prompt),
                    ("ARK_DLG_DEFAULT", &def_name),
                    ("ARK_DLG_FILTER", &filter_str),
                ],
            )
        }

        #[cfg(target_os = "macos")]
        {
            let _ = (label, exts);
            let osa = format!(
                "POSIX path of (choose file name with prompt {:?} default name {:?})",
                prompt.replace('"', "'"),
                def_name.replace('"', "'")
            );
            let out = std::process::Command::new("osascript")
                .args(["-e", &osa])
                .output()
                .map_err(|e| e.to_string())?;
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            return Ok((!path.is_empty()).then_some(path));
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = (label, exts);
            let out = std::process::Command::new("zenity")
                .args([
                    "--file-selection",
                    "--save",
                    "--confirm-overwrite",
                    "--title",
                    &prompt,
                    "--filename",
                    &def_name,
                ])
                .output()
                .map_err(|e| e.to_string())?;
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            Ok((!path.is_empty()).then_some(path))
        }
    })
    .await
    .map_err(|e| format!("dialog task failed: {e}"))?
}

#[tauri::command]
fn set_workspace_mode(
    mode: WorkspaceMode,
    state: State<'_, AppState>,
) -> Result<EngineSnapshot, String> {
    let mut guard = state.write_engine();
    guard.set_active_mode(mode);
    Ok(guard.snapshot())
}

#[tauri::command]
fn set_resource_mode(
    mode: ResourceMode,
    state: State<'_, AppState>,
) -> Result<EngineSnapshot, String> {
    let mut guard = state.write_engine();
    let current_storage = guard.resource_budget().storage_limit_bytes;
    let budget = ResourceBudget::preset(mode, current_storage);
    guard.set_resource_budget(budget);
    Ok(guard.snapshot())
}

#[tauri::command]
fn mount_local_package(
    package_id: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<PackageMetadata, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let mut guard = state.write_engine();
    guard.mount_local_path(id, path).map_err(|e| e.to_string())
}

#[tauri::command]
fn index_mounted_package(
    package_id: String,
    batch_size: Option<u32>,
    state: State<'_, AppState>,
) -> Result<IndexProgress, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let mut guard = state.write_engine();
    guard
        .index_package(&id, batch_size.unwrap_or(100), false)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_knowledge(
    text: String,
    mode: Option<SearchMode>,
    package_filter: Option<Vec<String>>,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<FusedSearchResult>, String> {
    let mut parsed_filter = Vec::new();
    if let Some(list) = package_filter {
        for raw in list {
            if let Ok(id) = PackageId::parse(raw) {
                parsed_filter.push(id);
            }
        }
    }
    let query = SearchQuery {
        text,
        mode: mode.unwrap_or(SearchMode::Hybrid),
        package_filter: parsed_filter,
        languages: Vec::new(),
        limit: limit.unwrap_or(25).min(100),
    };
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = engine.read().unwrap_or_else(|p| p.into_inner());
        guard.search(&query).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("search task failed: {e}"))?
}

#[tauri::command]
fn suggest_document_titles(
    prefix: String,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<CatalogDocumentRecord>, String> {
    let guard = state.read_engine();
    guard
        .suggest_titles(&prefix, limit.unwrap_or(10).min(50))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn pick_random_article_cmd(
    package_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<RandomArticleHit, String> {
    let pkg_filter = match package_id {
        Some(raw) if !raw.trim().is_empty() => {
            Some(PackageId::parse(raw).map_err(|e| e.to_string())?)
        }
        _ => None,
    };
    let guard = state.read_engine();
    guard
        .pick_random_article(pkg_filter.as_ref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_installed_packages(
    state: State<'_, AppState>,
) -> Result<Vec<InstalledPackageRecord>, String> {
    let guard = state.read_engine();
    Ok(guard.list_packages())
}

#[tauri::command]
fn list_package_entries(
    package_id: String,
    offset: u32,
    limit: u32,
    state: State<'_, AppState>,
) -> Result<Vec<EntrySummary>, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let reader = {
        let guard = state.read_engine();
        guard.reader_handle(&id).map_err(|e| e.to_string())?
    };
    reader
        .list_entries(offset, limit)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_package_document(
    package_id: String,
    entry_path: String,
    state: State<'_, AppState>,
) -> Result<NormalizedDocument, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = engine.read().unwrap_or_else(|p| p.into_inner());
        guard
            .open_document(&id, &entry_path)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("document open task failed: {e}"))?
}

fn plain_response(status: StatusCode, mime: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", "default-src 'none'")
        .header("Access-Control-Allow-Origin", "*")
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn strip_tile_extension(segment: &str) -> &str {
    for ext in [".pbf", ".mvt", ".png", ".jpg", ".jpeg", ".webp", ".avif"] {
        if let Some(stem) = segment.strip_suffix(ext) {
            return stem;
        }
    }
    segment
}

fn audio_mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "flac" => Some("audio/flac"),
        "mp3" => Some("audio/mpeg"),
        "ogg" | "oga" => Some("audio/ogg"),
        "opus" => Some("audio/opus"),
        "wav" => Some("audio/wav"),
        "m4a" | "mp4" => Some("audio/mp4"),
        "aac" => Some("audio/aac"),
        "webm" => Some("audio/webm"),
        _ => None,
    }
}

fn find_folder_cover(dir: &Path) -> Option<(PathBuf, &'static str)> {
    const CANDIDATES: &[(&str, &str)] = &[
        ("cover.jpg", "image/jpeg"),
        ("cover.jpeg", "image/jpeg"),
        ("cover.png", "image/png"),
        ("cover.webp", "image/webp"),
        ("folder.jpg", "image/jpeg"),
        ("folder.png", "image/png"),
        ("front.jpg", "image/jpeg"),
        ("front.png", "image/png"),
        ("album.jpg", "image/jpeg"),
    ];
    for &(name, mime) in CANDIDATES {
        let p = dir.join(name);
        if p.is_file() {
            return Some((p, mime));
        }
    }
    None
}

fn hash_audio_track_id(path: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn parse_track_title_artist(stem: &str) -> (String, String) {
    let trimmed = stem.trim();
    // Strip leading numeric track index like "01 - ", "02. ", "03 "
    let digits_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    let without_num = if digits_len > 0 && digits_len <= 3 {
        let rest = trimmed[digits_len..].trim_start();
        rest.strip_prefix('-')
            .or_else(|| rest.strip_prefix('.'))
            .or_else(|| rest.strip_prefix('–'))
            .map(str::trim_start)
            .unwrap_or(trimmed)
    } else {
        trimmed
    };
    if let Some((artist, title)) = without_num
        .split_once(" - ")
        .or_else(|| without_num.split_once(" – "))
    {
        let a = artist.trim();
        let t = title.trim();
        if !a.is_empty() && !t.is_empty() {
            return (t.to_owned(), a.to_owned());
        }
    }
    (without_num.to_owned(), String::new())
}

struct AudioScanRoot<'a> {
    dir: &'a Path,
    label: &'a str,
    is_internal: bool,
}

fn walk_audio_dir(
    root: &AudioScanRoot<'_>,
    cur_dir: &Path,
    depth: usize,
    tracks: &mut Vec<AudioTrackInfo>,
    index: &mut HashMap<String, AudioTrackEntry>,
    count: &mut usize,
) {
    const MAX_DEPTH: usize = 6;
    const MAX_TRACKS: usize = 5_000;
    if depth > MAX_DEPTH || tracks.len() >= MAX_TRACKS {
        return;
    }
    let Ok(entries) = std::fs::read_dir(cur_dir) else {
        return;
    };
    let cover = find_folder_cover(cur_dir);
    let mut subdirs = Vec::new();
    let mut files = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
        } else if path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    subdirs.sort();

    let album_name = if cur_dir == root.dir {
        root.label.to_owned()
    } else {
        cur_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(root.label)
            .to_owned()
    };
    let folder_str = root.dir.to_string_lossy().into_owned();

    for file_path in files {
        if tracks.len() >= MAX_TRACKS {
            break;
        }
        let ext = file_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let Some(mime_type) = audio_mime_for_ext(&ext) else {
            continue;
        };
        let size_bytes = file_path.metadata().map(|m| m.len()).unwrap_or(0);
        let stem = file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Track");
        let (title, artist) = parse_track_title_artist(stem);
        let id = hash_audio_track_id(&file_path);
        let has_cover = cover.is_some();
        let stream_url = format!("http://ark.localhost/media/{id}");
        let cover_url = has_cover.then(|| format!("http://ark.localhost/media/{id}/cover"));

        index.insert(
            id.clone(),
            AudioTrackEntry {
                file_path,
                mime_type,
                cover_path: cover.as_ref().map(|(p, _)| p.clone()),
                cover_mime: cover.as_ref().map(|(_, m)| *m),
            },
        );
        tracks.push(AudioTrackInfo {
            id,
            title,
            artist,
            album: album_name.clone(),
            folder_path: folder_str.clone(),
            folder_label: root.label.to_owned(),
            is_internal: root.is_internal,
            ext,
            size_bytes,
            has_cover,
            stream_url,
            cover_url,
        });
        *count += 1;
    }

    for sub in subdirs {
        walk_audio_dir(root, &sub, depth + 1, tracks, index, count);
    }
}

fn load_audio_config(engine: &ArkEngine) -> AudioLibraryConfig {
    engine
        .read_portable_config_json("audio-library")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<AudioLibraryConfig>(&raw).ok())
        .unwrap_or_default()
}

fn save_audio_config(engine: &ArkEngine, cfg: &AudioLibraryConfig) -> Result<(), String> {
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    engine
        .write_portable_config_json("audio-library", &json)
        .map_err(|e| e.to_string())
}

fn rescan_audio_library_inner(state: &AppState) -> Result<AudioLibrarySnapshot, String> {
    let (internal_dir, cfg) = {
        let guard = state.read_engine();
        let root = guard
            .data_root()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| state.default_data_dir.clone());
        (root.join("media"), load_audio_config(&guard))
    };
    let _ = std::fs::create_dir_all(&internal_dir);

    let mut folders = Vec::new();
    let mut tracks = Vec::new();
    let mut index = HashMap::new();

    let mut internal_count = 0usize;
    let internal_root = AudioScanRoot {
        dir: &internal_dir,
        label: "ARK Library",
        is_internal: true,
    };
    walk_audio_dir(
        &internal_root,
        &internal_dir,
        0,
        &mut tracks,
        &mut index,
        &mut internal_count,
    );
    folders.push(AudioFolderInfo {
        path: internal_dir.to_string_lossy().into_owned(),
        label: "ARK Library".to_owned(),
        is_internal: true,
        track_count: internal_count,
    });

    for ext_str in &cfg.folders {
        let ext_path = PathBuf::from(ext_str);
        if !ext_path.is_dir() {
            continue;
        }
        let label = ext_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(ext_str)
            .to_owned();
        let mut ext_count = 0usize;
        let ext_root = AudioScanRoot {
            dir: &ext_path,
            label: &label,
            is_internal: false,
        };
        walk_audio_dir(
            &ext_root,
            &ext_path,
            0,
            &mut tracks,
            &mut index,
            &mut ext_count,
        );
        folders.push(AudioFolderInfo {
            path: ext_path.to_string_lossy().into_owned(),
            label,
            is_internal: false,
            track_count: ext_count,
        });
    }

    if let Ok(mut guard) = state.audio_index.write() {
        *guard = index;
    }

    Ok(AudioLibrarySnapshot {
        internal_media_dir: internal_dir.to_string_lossy().into_owned(),
        folders,
        tracks,
    })
}

#[tauri::command]
async fn list_audio_library(state: State<'_, AppState>) -> Result<AudioLibrarySnapshot, String> {
    rescan_audio_library_inner(&state)
}

#[tauri::command]
async fn add_audio_folder(
    path: String,
    state: State<'_, AppState>,
) -> Result<AudioLibrarySnapshot, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Folder path cannot be empty.".to_owned());
    }
    let dir = PathBuf::from(trimmed);
    if !dir.is_dir() {
        return Err(format!("Folder does not exist: {}", dir.display()));
    }
    let canonical = dir.to_string_lossy().into_owned();
    {
        let guard = state.read_engine();
        let mut cfg = load_audio_config(&guard);
        if !cfg
            .folders
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&canonical))
        {
            cfg.folders.push(canonical);
            save_audio_config(&guard, &cfg)?;
        }
    }
    rescan_audio_library_inner(&state)
}

#[tauri::command]
async fn remove_audio_folder(
    path: String,
    state: State<'_, AppState>,
) -> Result<AudioLibrarySnapshot, String> {
    let trimmed = path.trim();
    {
        let guard = state.read_engine();
        let mut cfg = load_audio_config(&guard);
        cfg.folders.retain(|p| !p.eq_ignore_ascii_case(trimmed));
        save_audio_config(&guard, &cfg)?;
    }
    rescan_audio_library_inner(&state)
}

#[tauri::command]
async fn import_audio_file_to_internal(
    source_path: String,
    state: State<'_, AppState>,
) -> Result<AudioLibrarySnapshot, String> {
    let src = PathBuf::from(source_path.trim());
    if !src.is_file() {
        return Err(format!("Audio file not found: {}", src.display()));
    }
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if audio_mime_for_ext(&ext).is_none() {
        return Err(format!("Unsupported audio format '.{ext}'."));
    }

    let internal_dir = {
        let guard = state.read_engine();
        guard
            .data_root()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| state.default_data_dir.clone())
            .join("media")
    };
    std::fs::create_dir_all(&internal_dir).map_err(|e| e.to_string())?;

    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track")
        .to_owned();
    let mut dst = internal_dir.join(format!("{stem}.{ext}"));
    let mut n = 1usize;
    while dst.exists() {
        dst = internal_dir.join(format!("{stem}-{n}.{ext}"));
        n += 1;
    }
    std::fs::copy(&src, &dst).map_err(|e| format!("Failed to copy audio file: {e}"))?;
    rescan_audio_library_inner(&state)
}

fn parse_byte_range(header: &str, total_len: u64) -> Option<(u64, u64)> {
    const MAX_CHUNK: u64 = 2 * 1024 * 1024;
    if total_len == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;
    if start_s.is_empty() {
        let suffix = end_s.parse::<u64>().ok()?.min(total_len);
        if suffix == 0 {
            return None;
        }
        return Some((total_len - suffix, total_len - 1));
    }
    let start = start_s.parse::<u64>().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_s.is_empty() {
        (start.saturating_add(MAX_CHUNK).saturating_sub(1)).min(total_len - 1)
    } else {
        end_s
            .parse::<u64>()
            .ok()?
            .min(total_len - 1)
            .min(start.saturating_add(MAX_CHUNK).saturating_sub(1))
    };
    (end >= start).then_some((start, end))
}

fn stream_audio_file(
    file_path: &Path,
    mime_type: &'static str,
    range_header: Option<&str>,
) -> Response<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};

    const FULL_RESPONSE_CAP: u64 = 32 * 1024 * 1024;
    const INITIAL_RANGE_CAP: u64 = 2 * 1024 * 1024;

    let mut file = match std::fs::File::open(file_path) {
        Ok(f) => f,
        Err(err) => {
            return plain_response(
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8",
                err.to_string().into_bytes(),
            );
        }
    };
    let total_len = match file.metadata() {
        Ok(m) => m.len(),
        Err(err) => {
            return plain_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "text/plain; charset=utf-8",
                err.to_string().into_bytes(),
            );
        }
    };

    let (status, start, end) = if let Some(rh) = range_header {
        match parse_byte_range(rh, total_len) {
            Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, e),
            None => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header("Content-Range", format!("bytes */{total_len}"))
                    .header("Access-Control-Allow-Origin", "*")
                    .body(Vec::new())
                    .unwrap_or_else(|_| Response::new(Vec::new()));
            }
        }
    } else if total_len > FULL_RESPONSE_CAP {
        (
            StatusCode::PARTIAL_CONTENT,
            0,
            (INITIAL_RANGE_CAP - 1).min(total_len.saturating_sub(1)),
        )
    } else {
        (StatusCode::OK, 0, total_len.saturating_sub(1))
    };

    let chunk_len = if total_len == 0 {
        0usize
    } else {
        usize::try_from(end.saturating_sub(start).saturating_add(1)).unwrap_or(0)
    };
    let mut buf = vec![0u8; chunk_len];
    if chunk_len > 0 {
        if let Err(err) = file.seek(SeekFrom::Start(start)) {
            return plain_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "text/plain; charset=utf-8",
                err.to_string().into_bytes(),
            );
        }
        if let Err(err) = file.read_exact(&mut buf) {
            return plain_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "text/plain; charset=utf-8",
                err.to_string().into_bytes(),
            );
        }
    }

    let mut builder = Response::builder()
        .status(status)
        .header("Content-Type", mime_type)
        .header("Accept-Ranges", "bytes")
        .header("Content-Length", buf.len().to_string())
        .header("X-Content-Type-Options", "nosniff")
        .header("Access-Control-Allow-Origin", "*");
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header("Content-Range", format!("bytes {start}-{end}/{total_len}"));
    }
    builder
        .body(buf)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
fn serve_ark_uri(state: &AppState, raw_path: &str) -> Response<Vec<u8>> {
    serve_ark_uri_with_range(state, raw_path, None)
}

fn serve_ark_uri_with_range(
    state: &AppState,
    raw_path: &str,
    range_header: Option<&str>,
) -> Response<Vec<u8>> {
    let parsed = match VirtualPath::parse(raw_path) {
        Ok(p) => p,
        Err(err) => {
            return plain_response(
                StatusCode::BAD_REQUEST,
                "text/plain; charset=utf-8",
                err.to_string().into_bytes(),
            );
        }
    };

    if parsed.as_str() == "system/probe.txt" {
        return plain_response(
            StatusCode::OK,
            "text/plain; charset=utf-8",
            b"ark-vfs zero-copy stream active".to_vec(),
        );
    }

    // Route `media/<track_id>` and `media/<track_id>/cover` with HTTP 206 Range streaming!
    if let Some(after_media) = parsed.as_str().strip_prefix("media/") {
        let (track_id, is_cover) = if let Some(id) = after_media.strip_suffix("/cover") {
            (id, true)
        } else {
            (after_media, false)
        };
        let lookup = state
            .audio_index
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(track_id)
            .map(|e| {
                (
                    e.file_path.clone(),
                    e.mime_type,
                    e.cover_path.clone(),
                    e.cover_mime,
                )
            });
        let Some((file_path, mime_type, cover_path, cover_mime)) = lookup else {
            return plain_response(
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8",
                format!("audio track '{track_id}' not found").into_bytes(),
            );
        };
        if is_cover {
            if let (Some(cp), Some(cm)) = (cover_path, cover_mime)
                && let Ok(bytes) = std::fs::read(&cp)
            {
                return plain_response(StatusCode::OK, cm, bytes);
            }
            return plain_response(
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8",
                b"cover art not found".to_vec(),
            );
        }
        return stream_audio_file(&file_path, mime_type, range_header);
    }

    // Route `maps/<map_slug>/metadata.json` and `maps/<map_slug>/tiles/<z>/<x>/<y>[.pbf|.png]` lock-free!
    if let Some(after_maps) = parsed.as_str().strip_prefix("maps/")
        && let Some((map_slug, tail)) = after_maps.split_once('/')
    {
        let map_id = match PackageId::parse(map_slug) {
            Ok(id) => id,
            Err(err) => {
                return plain_response(
                    StatusCode::BAD_REQUEST,
                    "text/plain; charset=utf-8",
                    err.to_string().into_bytes(),
                );
            }
        };
        let map_reader = {
            let guard = state.read_engine();
            match guard.map_handle(&map_id) {
                Ok(m) => m,
                Err(err) => {
                    return plain_response(
                        StatusCode::NOT_FOUND,
                        "text/plain; charset=utf-8",
                        err.to_string().into_bytes(),
                    );
                }
            }
        };

        if tail == "metadata.json" {
            return match map_reader.read_metadata_json() {
                Ok(json) => plain_response(
                    StatusCode::OK,
                    "application/json; charset=utf-8",
                    json.into_bytes(),
                ),
                Err(err) => plain_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "text/plain; charset=utf-8",
                    err.to_string().into_bytes(),
                ),
            };
        }

        if let Some(coords_str) = tail.strip_prefix("tiles/") {
            let parts: Vec<&str> = coords_str.split('/').collect();
            if parts.len() == 3
                && let (Ok(z), Ok(x), Ok(y)) = (
                    parts[0].parse::<u8>(),
                    parts[1].parse::<u32>(),
                    strip_tile_extension(parts[2]).parse::<u32>(),
                )
            {
                return match map_reader.read_tile(z, x, y) {
                    Ok(Some(tile)) => plain_response(StatusCode::OK, tile.content_type, tile.bytes),
                    Ok(None) => plain_response(
                        StatusCode::NO_CONTENT,
                        "application/octet-stream",
                        Vec::new(),
                    ),
                    Err(err) => plain_response(
                        StatusCode::BAD_REQUEST,
                        "text/plain; charset=utf-8",
                        err.to_string().into_bytes(),
                    ),
                };
            }
        }
    }

    if let Some(after_pkg) = parsed.as_str().strip_prefix("pkg/")
        && let Some((pkg_slug, asset_rel)) = after_pkg.split_once("/asset/")
    {
        let pkg_id = match PackageId::parse(pkg_slug) {
            Ok(id) => id,
            Err(err) => {
                return plain_response(
                    StatusCode::BAD_REQUEST,
                    "text/plain; charset=utf-8",
                    err.to_string().into_bytes(),
                );
            }
        };

        let reader = {
            let guard = state.read_engine();
            match guard.reader_handle(&pkg_id) {
                Ok(r) => r,
                Err(err) => {
                    return plain_response(
                        StatusCode::NOT_FOUND,
                        "text/plain; charset=utf-8",
                        err.to_string().into_bytes(),
                    );
                }
            }
        };

        return match reader.read_raw_asset(asset_rel) {
            Ok(asset) => plain_response(StatusCode::OK, &asset.mime_type, asset.bytes),
            Err(err) => plain_response(
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8",
                err.to_string().into_bytes(),
            ),
        };
    }

    plain_response(
        StatusCode::NOT_FOUND,
        "text/plain; charset=utf-8",
        format!("virtual path '{}' not mounted", parsed.as_str()).into_bytes(),
    )
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let (default_data_dir, pointer_file_path, storage_mode) = resolve_storage_bootstrap();
    let data_dir = std::fs::read_to_string(&pointer_file_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<WorkspacePointer>(&raw).ok())
        .map(|p| PathBuf::from(p.data_dir))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| default_data_dir.clone());
    let first_boot = !data_dir.join("vault").join("vault.sqlite").exists();

    let hw = HardwareTelemetry::detect(Some(&data_dir));
    let storage_limit = if hw.free_disk_bytes > 0 {
        hw.free_disk_bytes
    } else {
        FALLBACK_STORAGE_BUDGET_BYTES
    };
    let initial_budget = ResourceBudget::preset(ResourceMode::Balanced, storage_limit);
    let mut engine = ArkEngine::open_with_data_dir(initial_budget.clone(), &data_dir)
        .unwrap_or_else(|_| ArkEngine::new(initial_budget));

    if first_boot
        && engine
            .list_vault_notes()
            .map(|n| n.is_empty())
            .unwrap_or(false)
    {
        let _ = engine.save_vault_note(
            "welcome/ark-handbook",
            "Welcome to ARK Ecosystem",
            "# Preserve. Connect. Explore.\n\nARK unifies offline encyclopaedias (`.zim`), books (`.epub`, `.pdf`), vector maps (`.pmtiles`), personal Markdown notes, spaced-repetition flashcards, and device-to-device transfer in one low-resource Rust workspace.\n\n## Quick Start\n- Press `Ctrl+K` anywhere to search documents, run live calculations (`sin(pi/4) * 2^8` or `150 psi to bar`), or execute `:commands` (`:split v`, `:theme graphite`, `:mode performance`).\n- Select any phrase in this reader to **Highlight**, turn into an **FSRS Flashcard**, or quote into a **Vault Note**.\n- Follow connected knowledge via [[Hybrid Tiling & Knowledge Graph]].\n- Sample spatial anchor: `geo:51.4769,0.0005` (Royal Observatory, Greenwich).",
        );
        let _ = engine.save_vault_note(
            "welcome/tiling-and-graph",
            "Hybrid Tiling & Knowledge Graph",
            "# Tiling Workspace & Atlas\n\nSplit any pane horizontally or vertically using header buttons, tab drag-to-edge snapping, or Linux tiling hotkeys (`Alt+\\`, `Alt+-`, `Alt+Arrows`, `Alt+F`).\n\nSwitch between **Everyday** and **Linux / Operator** profiles in Settings, or customize corner radius, tile gaps, and JSON color themes.\n\nBack-reference: [[Welcome to ARK Ecosystem]].",
        );
        let _ = engine.create_flashcard(
            "ARK Quickstart",
            "Which shortcut opens the ARK Command & Search Palette from anywhere?",
            "Ctrl+K (or Ctrl+P) — searches all mounted books/wikis/notes, evaluates math & unit conversions, and runs :commands.",
            None,
            None,
            None,
        );
        let _ = engine.import_course_json(
            r#"{
                "course_id": "ark.course.foundations",
                "title": "Offline Knowledge & Radio Foundations",
                "category": "resilience",
                "passing_score_pct": 75,
                "lessons": [{
                    "lesson_id": "vhf-propagation",
                    "title": "1. VHF Line-of-Sight & Emergency Channels",
                    "summary_markdown": "Very High Frequency (VHF, 30-300 MHz) signals travel primarily by line-of-sight. Marine VHF Channel 16 (156.800 MHz) is monitored globally for distress, safety, and calling.",
                    "linked_package_id": "ark:pkg:user.vault",
                    "linked_entry_path": "notes/welcome/ark-handbook.md",
                    "quiz": [{
                        "prompt": "Which Marine VHF channel (156.800 MHz) is designated globally for distress and calling?",
                        "options": ["Channel 6", "Channel 16", "Channel 72"],
                        "correct_index": 1,
                        "explanation": "Marine VHF Channel 16 (156.800 MHz) is the international distress, safety, and calling channel."
                    }]
                }]
            }"#,
        );
    }

    let (initial_close_to_tray, initial_start_minimized) =
        std::fs::read_to_string(data_dir.join("config").join("ui-settings.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .map(|val| {
                let close_tray = val
                    .get("closeToTray")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(true);
                let start_min = val
                    .get("startMinimizedToTray")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                (close_tray, start_min)
            })
            .unwrap_or((true, false));

    let builder = tauri::Builder::default()
        .manage(AppState {
            engine: Arc::new(RwLock::new(engine)),
            active_downloads: Mutex::new(HashMap::new()),
            audio_index: RwLock::new(HashMap::new()),
            default_data_dir,
            pointer_file_path,
            storage_mode,
            close_to_tray: AtomicBool::new(initial_close_to_tray),
            quitting: AtomicBool::new(false),
        })
        .setup(move |app| {
            #[cfg(desktop)]
            {
                let _ = setup_system_tray(app);
                if initial_start_minimized && let Some(win) = app.get_webview_window("main") {
                    let _ = win.hide();
                }
            }
            #[cfg(not(desktop))]
            let _ = (app, initial_start_minimized);
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if !state.quitting.load(Ordering::Relaxed)
                    && state.close_to_tray.load(Ordering::Relaxed)
                {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            #[cfg(not(desktop))]
            let _ = (window, event);
        })
        .register_uri_scheme_protocol("ark", |ctx, request| {
            let state = ctx.app_handle().state::<AppState>();
            let range_hdr = request.headers().get("range").and_then(|v| v.to_str().ok());
            serve_ark_uri_with_range(&state, request.uri().path(), range_hdr)
        })
        .invoke_handler(tauri::generate_handler![
            get_engine_snapshot,
            set_tray_preferences,
            hide_to_system_tray,
            quit_ark_app,
            get_hardware_telemetry,
            get_seed_catalog,
            import_catalog_feed_json,
            refresh_remote_mirror_catalog,
            import_mirror_catalog_from_file,
            check_app_release_update,
            add_custom_package_mirror,
            preview_resource_plan,
            set_custom_budget_limits,
            install_overlay_package,
            cancel_overlay_download,
            mount_pmtiles_map,
            list_mounted_maps,
            query_vector_map_viewport,
            step_background_indexing,
            flush_background_indexing,
            quick_capture_vault_note,
            save_reading_progress_cmd,
            get_reading_progress_cmd,
            list_recent_reading_progress_cmd,
            explore_knowledge_graph,
            suggest_graph_nodes,
            explain_knowledge_path,
            review_candidate_edge,
            pin_document_coordinates,
            query_map_nearby,
            create_flashcard,
            get_due_flashcards,
            review_flashcard,
            get_learn_stats,
            import_offline_course,
            submit_course_quiz,
            list_course_progress,
            get_offline_course_detail,
            delete_offline_course,
            eval_scientific_calc,
            convert_units_tool,
            execute_cyber_tool,
            lookup_quick_reference,
            preview_porter_budget,
            export_porter_bundle,
            import_porter_bundle,
            start_porter_lan_server,
            get_porter_lan_stats,
            stop_porter_lan_server,
            pull_porter_lan_bundle,
            update_mobile_runtime_state,
            probe_storage_directory_cmd,
            compile_esp32_arkmicro,
            preview_esp32_portal_html,
            preview_esp32_eink_page,
            save_vault_note,
            clip_web_url,
            list_vault_notes,
            read_vault_note_raw,
            delete_vault_note,
            list_vault_trash,
            restore_vault_trash_item,
            purge_vault_trash_item,
            empty_vault_trash_cmd,
            create_vault_folder_cmd,
            list_vault_folders_cmd,
            move_vault_note_cmd,
            delete_vault_folder_cmd,
            get_workspace_storage_info,
            get_workspace_disk_breakdown,
            clear_staging_cache_cmd,
            rebuild_compact_indexes_cmd,
            list_audio_library,
            add_audio_folder,
            remove_audio_folder,
            import_audio_file_to_internal,
            switch_workspace_data_dir,
            read_portable_config,
            write_portable_config,
            list_all_flashcards_cmd,
            delete_flashcard_cmd,
            update_flashcard_cmd,
            remove_installed_package,
            get_vault_backlinks,
            add_document_annotation,
            list_document_annotations,
            delete_document_annotation,
            list_all_annotations_cmd,
            pick_directory_dialog,
            pick_open_file_dialog,
            pick_save_file_dialog,
            set_workspace_mode,
            set_resource_mode,
            mount_local_package,
            index_mounted_package,
            search_knowledge,
            suggest_document_titles,
            pick_random_article_cmd,
            list_installed_packages,
            list_package_entries,
            open_package_document,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        eprintln!("failed to launch ARK shell: {err}");
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;

    use ark_maps::PmTilesReader;
    use ark_vfs::MemoryArchiveSource;

    use super::*;

    #[test]
    fn custom_ark_protocol_blocks_traversal_and_streams_mounted_assets_and_pmtiles() {
        let state = AppState::default();

        let ok_res = serve_ark_uri(&state, "/system/probe.txt");
        assert_eq!(ok_res.status(), StatusCode::OK);

        let blocked = serve_ark_uri(&state, "/../../Windows/win.ini");
        assert_eq!(blocked.status(), StatusCode::BAD_REQUEST);

        let tmp = std::env::temp_dir().join("ark_shell_protocol_asset_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("img")).expect("create test asset dir");
        fs::write(tmp.join("README.md"), "# Test").expect("write md");
        fs::write(tmp.join("img/diagram.svg"), b"<svg></svg>").expect("write svg");

        // Build minimal uncompressed PMTiles v3 with 1 root tile (0,0,0) = b"MVT_OK"
        let mut pm = vec![0u8; 127];
        // root dir: count=1, delta=0, run_length=1, len=6, offset=1 (offset 0)
        let dir_bytes = [1u8, 0, 1, 6, 1];
        let root_off = pm.len() as u64;
        pm.extend_from_slice(&dir_bytes);
        let tile_off = pm.len() as u64;
        pm.extend_from_slice(b"MVT_OK");
        pm[0..7].copy_from_slice(b"PMTiles");
        pm[7] = 3;
        pm[8..16].copy_from_slice(&root_off.to_le_bytes());
        pm[16..24].copy_from_slice(&(dir_bytes.len() as u64).to_le_bytes());
        pm[56..64].copy_from_slice(&tile_off.to_le_bytes());
        pm[64..72].copy_from_slice(&6u64.to_le_bytes());
        pm[97] = 1; // uncompressed dir
        pm[98] = 1; // uncompressed tile
        pm[99] = 1; // MVT

        {
            let mut guard = state.write_engine();
            let id = PackageId::parse("demo.pack").expect("valid id");
            guard
                .mount_local_path(id, &tmp)
                .expect("mount demo markdown pack");

            let map_id = PackageId::parse("world.basemap").expect("map id");
            let pm_reader =
                PmTilesReader::open_source(map_id, Arc::new(MemoryArchiveSource::new(pm)))
                    .expect("open memory pmtiles");
            guard.mount_pmtiles_reader(Arc::new(pm_reader));
        }

        let streamed = serve_ark_uri(&state, "/pkg/demo.pack/asset/img/diagram.svg");
        assert_eq!(streamed.status(), StatusCode::OK);
        assert_eq!(streamed.body(), b"<svg></svg>");

        let tile_res = serve_ark_uri(&state, "/maps/world.basemap/tiles/0/0/0.pbf");
        assert_eq!(tile_res.status(), StatusCode::OK);
        assert_eq!(tile_res.body(), b"MVT_OK");
        assert_eq!(
            tile_res
                .headers()
                .get("Content-Type")
                .and_then(|h| h.to_str().ok()),
            Some("application/vnd.mapbox-vector-tile")
        );

        let empty_tile = serve_ark_uri(&state, "/maps/world.basemap/tiles/2/1/1.pbf");
        assert_eq!(empty_tile.status(), StatusCode::NO_CONTENT);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn custom_ark_protocol_streams_audio_range_206_and_blocks_unknown_ids() {
        let state = AppState::default();
        let tmp = std::env::temp_dir().join("ark_shell_audio_range_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("mkdir");
        let audio_file = tmp.join("01 - Artist - Sample.flac");
        fs::write(&audio_file, b"fLaC0123456789ABCDEF").expect("write audio");

        let (title, artist) = parse_track_title_artist("01 - Artist - Sample");
        assert_eq!(title, "Sample");
        assert_eq!(artist, "Artist");

        let id = "abcdef0123456789".to_owned();
        state.audio_index.write().expect("write audio idx").insert(
            id.clone(),
            AudioTrackEntry {
                file_path: audio_file,
                mime_type: "audio/flac",
                cover_path: None,
                cover_mime: None,
            },
        );

        let ranged = serve_ark_uri_with_range(&state, &format!("/media/{id}"), Some("bytes=4-9"));
        assert_eq!(ranged.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(ranged.body(), b"012345");
        assert_eq!(
            ranged
                .headers()
                .get("Accept-Ranges")
                .and_then(|h| h.to_str().ok()),
            Some("bytes")
        );
        assert_eq!(
            ranged
                .headers()
                .get("Content-Range")
                .and_then(|h| h.to_str().ok()),
            Some("bytes 4-9/20")
        );

        let missing = serve_ark_uri_with_range(&state, "/media/doesnotexist", None);
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        let _ = fs::remove_dir_all(&tmp);
    }
}
