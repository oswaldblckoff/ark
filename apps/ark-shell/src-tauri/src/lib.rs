use std::sync::Mutex;

use ark_core::{ArkEngine, EngineSnapshot, WorkspaceMode};
use ark_types::{ResourceBudget, ResourceMode};
use ark_vfs::VirtualPath;
use tauri::State;
use tauri::http::{Response, StatusCode};

const DEFAULT_STORAGE_BUDGET_BYTES: u64 = 64 * 1024 * 1024 * 1024;

#[derive(Debug)]
pub struct AppState {
    engine: Mutex<ArkEngine>,
}

impl Default for AppState {
    fn default() -> Self {
        let budget = ResourceBudget::preset(ResourceMode::Balanced, DEFAULT_STORAGE_BUDGET_BYTES);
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
    let budget = ResourceBudget::preset(mode, DEFAULT_STORAGE_BUDGET_BYTES);
    guard.set_resource_budget(budget);
    Ok(guard.snapshot())
}

fn build_ark_vfs_response(raw_path: &str) -> Response<Vec<u8>> {
    let parsed = match VirtualPath::parse(raw_path) {
        Ok(p) => p,
        Err(err) => {
            return Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .header("Content-Type", "text/plain; charset=utf-8")
                .header("Access-Control-Allow-Origin", "*")
                .body(err.to_string().into_bytes())
                .unwrap_or_else(|_| Response::new(Vec::new()));
        }
    };

    let (status, body) = if parsed.as_str() == "system/probe.txt" {
        (StatusCode::OK, b"ark-vfs zero-copy stream active".to_vec())
    } else {
        (
            StatusCode::NOT_FOUND,
            format!("virtual path '{}' not mounted", parsed.as_str()).into_bytes(),
        )
    };

    Response::builder()
        .status(status)
        .header("Content-Type", "text/plain; charset=utf-8")
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", "default-src 'none'")
        .header("Access-Control-Allow-Origin", "*")
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .manage(AppState::default())
        .register_uri_scheme_protocol("ark", |_ctx, request| {
            let path = request.uri().path();
            build_ark_vfs_response(path)
        })
        .invoke_handler(tauri::generate_handler![
            get_engine_snapshot,
            set_workspace_mode,
            set_resource_mode,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        eprintln!("failed to launch ARK shell: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_ark_protocol_blocks_traversal_and_serves_probe() {
        let ok_res = build_ark_vfs_response("/system/probe.txt");
        assert_eq!(ok_res.status(), StatusCode::OK);
        assert_eq!(ok_res.body(), b"ark-vfs zero-copy stream active");

        let blocked = build_ark_vfs_response("/../../Windows/win.ini");
        assert_eq!(blocked.status(), StatusCode::BAD_REQUEST);
    }
}
