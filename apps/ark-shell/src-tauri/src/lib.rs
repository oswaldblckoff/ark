use std::sync::Mutex;

use ark_core::{
    ArkEngine, EngineSnapshot, HardwareTelemetry, InstalledPackageRecord, WorkspaceMode,
};
use ark_formats::{EntrySummary, NormalizedDocument, PackageMetadata};
use ark_packages::{
    ActivatedPackage, InstallationPlan, MirrorEndpoint, OptionalModuleId, OverlayPackageManifest,
};
use ark_search::{
    CatalogDocumentRecord, FusedSearchResult, IndexProgress, SearchMode, SearchQuery,
};
use ark_types::{PackageId, ResourceBudget, ResourceMode};
use ark_vault::{
    AnnotationKind, AnnotationRecord, BacklinkRecord, ClippedArticle, SavedNoteSummary,
};
use ark_vfs::VirtualPath;
use tauri::http::{Response, StatusCode};
use tauri::{Manager, State};

const FALLBACK_STORAGE_BUDGET_BYTES: u64 = 32 * 1024 * 1024 * 1024;

#[derive(Debug)]
pub struct AppState {
    engine: Mutex<ArkEngine>,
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
        Self {
            engine: Mutex::new(ArkEngine::new(budget)),
        }
    }
}

#[tauri::command]
fn get_engine_snapshot(state: State<'_, AppState>) -> Result<EngineSnapshot, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    Ok(guard.snapshot())
}

#[tauri::command]
fn get_hardware_telemetry(state: State<'_, AppState>) -> Result<HardwareTelemetry, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    Ok(guard.detect_hardware())
}

#[tauri::command]
fn get_seed_catalog(
    category: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<OverlayPackageManifest>, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard
        .catalog_packages(category.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn import_catalog_feed_json(raw_json: String, state: State<'_, AppState>) -> Result<usize, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard
        .import_catalog_feed_json(&raw_json)
        .map_err(|e| e.to_string())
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
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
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
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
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
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    let mut next = guard.resource_budget().clone();
    next.mode = ResourceMode::Custom;
    next.storage_limit_bytes = storage_limit_bytes.max(16 * 1024 * 1024);
    next.staging_limit_bytes = staging_limit_bytes.max(16 * 1024 * 1024);
    next.ram_ceiling_bytes = ram_ceiling_bytes.max(32 * 1024 * 1024);
    guard.set_resource_budget(next);
    Ok(guard.snapshot())
}

#[tauri::command]
fn install_overlay_package(
    manifest: OverlayPackageManifest,
    state: State<'_, AppState>,
) -> Result<ActivatedPackage, String> {
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard
        .install_overlay_manifest(&manifest)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_vault_note(
    note_rel_path: String,
    title: String,
    markdown_body: String,
    state: State<'_, AppState>,
) -> Result<SavedNoteSummary, String> {
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard
        .save_vault_note(&note_rel_path, &title, &markdown_body)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn clip_web_url(url: String, state: State<'_, AppState>) -> Result<ClippedArticle, String> {
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard.clip_web_url(&url).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_vault_notes(state: State<'_, AppState>) -> Result<Vec<SavedNoteSummary>, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard.list_vault_notes().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_vault_backlinks(
    target_ref: String,
    state: State<'_, AppState>,
) -> Result<Vec<BacklinkRecord>, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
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
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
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
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard
        .list_annotations(&id, &entry_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_workspace_mode(
    mode: WorkspaceMode,
    state: State<'_, AppState>,
) -> Result<EngineSnapshot, String> {
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard.set_active_mode(mode);
    Ok(guard.snapshot())
}

#[tauri::command]
fn set_resource_mode(
    mode: ResourceMode,
    state: State<'_, AppState>,
) -> Result<EngineSnapshot, String> {
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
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
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard.mount_local_path(id, path).map_err(|e| e.to_string())
}

#[tauri::command]
fn index_mounted_package(
    package_id: String,
    batch_size: Option<u32>,
    state: State<'_, AppState>,
) -> Result<IndexProgress, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let mut guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard
        .index_package(&id, batch_size.unwrap_or(100), false)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn search_knowledge(
    text: String,
    mode: Option<SearchMode>,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<FusedSearchResult>, String> {
    let query = SearchQuery {
        text,
        mode: mode.unwrap_or(SearchMode::Hybrid),
        package_filter: Vec::new(),
        languages: Vec::new(),
        limit: limit.unwrap_or(25).min(100),
    };
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard.search(&query).map_err(|e| e.to_string())
}

#[tauri::command]
fn suggest_document_titles(
    prefix: String,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<CatalogDocumentRecord>, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
    guard
        .suggest_titles(&prefix, limit.unwrap_or(10).min(50))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_installed_packages(
    state: State<'_, AppState>,
) -> Result<Vec<InstalledPackageRecord>, String> {
    let guard = state
        .engine
        .lock()
        .map_err(|_| "engine state mutex poisoned".to_owned())?;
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
        let guard = state
            .engine
            .lock()
            .map_err(|_| "engine state mutex poisoned".to_owned())?;
        guard.reader_handle(&id).map_err(|e| e.to_string())?
    };
    reader
        .list_entries(offset, limit)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_package_document(
    package_id: String,
    entry_path: String,
    state: State<'_, AppState>,
) -> Result<NormalizedDocument, String> {
    let id = PackageId::parse(package_id).map_err(|e| e.to_string())?;
    let reader = {
        let guard = state
            .engine
            .lock()
            .map_err(|_| "engine state mutex poisoned".to_owned())?;
        guard.reader_handle(&id).map_err(|e| e.to_string())?
    };
    reader.read_document(&entry_path).map_err(|e| e.to_string())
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

fn serve_ark_uri(state: &AppState, raw_path: &str) -> Response<Vec<u8>> {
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
            let Ok(guard) = state.engine.lock() else {
                return plain_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "text/plain; charset=utf-8",
                    b"engine state mutex poisoned".to_vec(),
                );
            };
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
    let data_dir = std::env::current_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("ark-data");
    let hw = HardwareTelemetry::detect(None);
    let storage_limit = if hw.free_disk_bytes > 0 {
        hw.free_disk_bytes
    } else {
        FALLBACK_STORAGE_BUDGET_BYTES
    };
    let initial_budget = ResourceBudget::preset(ResourceMode::Balanced, storage_limit);
    let engine = ArkEngine::open_with_data_dir(initial_budget.clone(), &data_dir)
        .unwrap_or_else(|_| ArkEngine::new(initial_budget));

    let builder = tauri::Builder::default()
        .manage(AppState {
            engine: Mutex::new(engine),
        })
        .register_uri_scheme_protocol("ark", |ctx, request| {
            let state = ctx.app_handle().state::<AppState>();
            serve_ark_uri(&state, request.uri().path())
        })
        .invoke_handler(tauri::generate_handler![
            get_engine_snapshot,
            get_hardware_telemetry,
            get_seed_catalog,
            import_catalog_feed_json,
            add_custom_package_mirror,
            preview_resource_plan,
            set_custom_budget_limits,
            install_overlay_package,
            save_vault_note,
            clip_web_url,
            list_vault_notes,
            get_vault_backlinks,
            add_document_annotation,
            list_document_annotations,
            set_workspace_mode,
            set_resource_mode,
            mount_local_package,
            index_mounted_package,
            search_knowledge,
            suggest_document_titles,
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

    use super::*;

    #[test]
    fn custom_ark_protocol_blocks_traversal_and_streams_mounted_assets() {
        let state = AppState::default();

        let ok_res = serve_ark_uri(&state, "/system/probe.txt");
        assert_eq!(ok_res.status(), StatusCode::OK);
        assert_eq!(ok_res.body(), b"ark-vfs zero-copy stream active");

        let blocked = serve_ark_uri(&state, "/../../Windows/win.ini");
        assert_eq!(blocked.status(), StatusCode::BAD_REQUEST);

        let tmp = std::env::temp_dir().join("ark_shell_protocol_asset_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("img")).expect("create test asset dir");
        fs::write(tmp.join("README.md"), "# Test").expect("write md");
        fs::write(tmp.join("img/diagram.svg"), b"<svg></svg>").expect("write svg");

        {
            let mut guard = state.engine.lock().expect("lock engine");
            let id = PackageId::parse("demo.pack").expect("valid id");
            guard
                .mount_local_path(id, &tmp)
                .expect("mount demo markdown pack");
        }

        let streamed = serve_ark_uri(&state, "/pkg/demo.pack/asset/img/diagram.svg");
        assert_eq!(streamed.status(), StatusCode::OK);
        assert_eq!(streamed.body(), b"<svg></svg>");
        assert_eq!(
            streamed
                .headers()
                .get("Content-Type")
                .and_then(|h| h.to_str().ok()),
            Some("image/svg+xml")
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
