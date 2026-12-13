//! Mounted Ventoy drive discovery, installed recipe listing, and granular removal.

use std::path::{Path, PathBuf};

use gfl_platform::{MountedVentoyVolume, native_disk_service};
use gfl_usb::{
    VentoyInstalledRecipe, inspect_ventoy_recipes, list_ventoy_templates_for_images,
    remove_ventoy_recipe as remove_ventoy_recipe_entry, scan_ventoy_dir_isos,
};
use serde::Serialize;
use tauri::State;

use crate::state::AppState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VentoyTargetCandidate {
    pub root_path: String,
    pub volume_label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub matching_isos: Vec<String>,
    pub existing_templates: Vec<String>,
}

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
        let mut volumes = native_disk_service().list_ventoy_volumes();
        if let Some(raw_custom) = custom_dir
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            let custom_path = PathBuf::from(&raw_custom);
            if custom_path.is_dir()
                && !volumes.iter().any(|v| {
                    v.root_path
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&raw_custom)
                })
            {
                volumes.push(MountedVentoyVolume {
                    root_path: custom_path,
                    volume_label: "Ventoy".into(),
                    free_bytes: 0,
                    total_bytes: 0,
                });
            }
        }
        volumes
            .into_iter()
            .map(|vol| {
                let matching_isos =
                    scan_ventoy_dir_isos(&vol.root_path, &distro_id, &expected_filename);
                let mut probe_imgs = matching_isos.clone();
                if !expected_filename.is_empty() {
                    probe_imgs.push(format!("/{expected_filename}"));
                    probe_imgs.push(format!("/ISO/{expected_filename}"));
                }
                let existing_templates =
                    list_ventoy_templates_for_images(&vol.root_path, &distro_id, &probe_imgs);
                VentoyTargetCandidate {
                    root_path: vol.root_path.to_string_lossy().into_owned(),
                    volume_label: vol.volume_label,
                    free_bytes: vol.free_bytes,
                    total_bytes: vol.total_bytes,
                    matching_isos,
                    existing_templates,
                }
            })
            .collect()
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
        inspect_ventoy_recipes(Path::new(&trimmed)).map_err(|e| e.to_string())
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
        let removed = remove_ventoy_recipe_entry(dir, &tpl).map_err(|e| e.to_string())?;
        if !removed {
            return Err(format!("Ventoy recipe `{tpl}` was not found."));
        }
        inspect_ventoy_recipes(dir).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
