//! Thin Tauri IPC wrappers for Ventoy drive discovery, recipe listing, and removal via `gfl-engine`.

use std::path::Path;

pub use gfl_engine::ventoy::VentoyTargetCandidate;
use gfl_engine::ventoy::{
    delete_ventoy_recipe, list_ventoy_recipes as engine_list_ventoy_recipes,
    scan_ventoy_targets_for_distro,
};
use gfl_platform::native_disk_service;
use gfl_usb::VentoyInstalledRecipe;
use tauri::State;

use crate::state::AppState;

#[tauri::command]
pub async fn scan_ventoy_targets(
    distro_id: String,
    custom_dir: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<VentoyTargetCandidate>, String> {
    let cat = state.catalog.read().await.catalog.clone();
    let expected_filename = cat
        .distro(&distro_id)
        .map(|d| d.iso.filename.clone())
        .unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        let svc = native_disk_service();
        scan_ventoy_targets_for_distro(
            svc.as_ref(),
            &distro_id,
            &expected_filename,
            custom_dir.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_ventoy_recipes(
    ventoy_root: String,
) -> Result<Vec<VentoyInstalledRecipe>, String> {
    let trimmed = ventoy_root.trim().to_string();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    tokio::task::spawn_blocking(move || {
        engine_list_ventoy_recipes(Path::new(&trimmed)).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn remove_ventoy_recipe(
    ventoy_root: String,
    template_path: String,
) -> Result<Vec<VentoyInstalledRecipe>, String> {
    let root = ventoy_root.trim().to_string();
    let tpl = template_path.trim().to_string();
    if root.is_empty() || tpl.is_empty() {
        return Err("Ventoy root path and template path are required.".into());
    }
    tokio::task::spawn_blocking(move || {
        let dir = Path::new(&root);
        let removed = delete_ventoy_recipe(dir, &tpl).map_err(|e| e.to_string())?;
        if !removed {
            return Err(format!("Ventoy recipe `{tpl}` was not found."));
        }
        engine_list_ventoy_recipes(dir).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
