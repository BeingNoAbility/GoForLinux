//! Ventoy multi-ISO bundle export, recipe inspection, removal, and ISO discovery helpers.

use std::path::Path;

use gfl_platform::DiskService;
use gfl_schema::GeneratedPayload;
use gfl_usb::{
    VentoyInstalledRecipe, export_offline_cache_to_ventoy, export_ventoy_bundle_with_mode,
    inspect_ventoy_recipes, remove_ventoy_recipe,
};
use serde::{Deserialize, Serialize};

use crate::EngineError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VentoyExportSummary {
    pub bundle_files_written: Vec<String>,
    pub offline_cache_files_written: usize,
    pub offline_cache_bytes_written: u64,
}

/// Export a GoForLinux Ventoy bundle (plus optional `GFLCACHE` sideload merge) into `out_dir`.
pub fn export_ventoy_bundle_full(
    payload: &GeneratedPayload,
    out_dir: &Path,
    image_path: Option<&str>,
    replace_templates: bool,
    offline_cache_dir: Option<&Path>,
) -> Result<VentoyExportSummary, EngineError> {
    let bundle_files_written =
        export_ventoy_bundle_with_mode(payload, out_dir, image_path, replace_templates)?;
    let (offline_cache_files_written, offline_cache_bytes_written) = match offline_cache_dir {
        Some(cdir) => export_offline_cache_to_ventoy(cdir, out_dir)?,
        None => (0, 0),
    };
    Ok(VentoyExportSummary {
        bundle_files_written,
        offline_cache_files_written,
        offline_cache_bytes_written,
    })
}

pub fn list_ventoy_recipes(dir: &Path) -> Result<Vec<VentoyInstalledRecipe>, EngineError> {
    Ok(inspect_ventoy_recipes(dir)?)
}

pub fn delete_ventoy_recipe(dir: &Path, template: &str) -> Result<bool, EngineError> {
    Ok(remove_ventoy_recipe(dir, template)?)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VentoyIsoFile {
    /// Ventoy-style forward-slash path relative to volume root (e.g. `"/ISO/ubuntu-26.04.iso"`).
    pub ventoy_path: String,
    pub filename: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VentoyScanTarget {
    pub root_path: String,
    pub volume_label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub existing_isos: Vec<VentoyIsoFile>,
    pub matched_iso_path: Option<String>,
    pub existing_recipes: Vec<VentoyInstalledRecipe>,
}

/// Discover mounted non-system Ventoy volumes, recursively scan up to depth 3 for `.iso` files,
/// and match an optional `expected_iso_filename`.
pub fn scan_ventoy_volumes_with_isos(
    svc: &dyn DiskService,
    expected_iso_filename: Option<&str>,
) -> Vec<VentoyScanTarget> {
    let vols = svc.list_ventoy_volumes();
    vols.into_iter()
        .map(|v| {
            let mut isos = Vec::new();
            collect_isos_bounded(&v.root_path, &v.root_path, 0, &mut isos);
            isos.sort_by(|a, b| a.ventoy_path.cmp(&b.ventoy_path));
            let matched = expected_iso_filename.and_then(|want| {
                let want_lc = want.to_ascii_lowercase();
                isos.iter()
                    .find(|i| i.filename.to_ascii_lowercase() == want_lc)
                    .map(|i| i.ventoy_path.clone())
            });
            let existing_recipes = inspect_ventoy_recipes(&v.root_path).unwrap_or_default();
            VentoyScanTarget {
                root_path: v.root_path.to_string_lossy().into_owned(),
                volume_label: v.volume_label,
                free_bytes: v.free_bytes,
                total_bytes: v.total_bytes,
                existing_isos: isos,
                matched_iso_path: matched,
                existing_recipes,
            }
        })
        .collect()
}

fn collect_isos_bounded(root: &Path, cur: &Path, depth: usize, out: &mut Vec<VentoyIsoFile>) {
    if depth > 3 || out.len() >= 128 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(cur) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if meta.is_dir() {
            let lower = name.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "ventoy" | "gfl" | "$recycle.bin" | "system volume information" | ".trashes"
            ) {
                continue;
            }
            collect_isos_bounded(root, &p, depth + 1, out);
        } else if meta.is_file() && name.to_ascii_lowercase().ends_with(".iso") {
            let rel = p
                .strip_prefix(root)
                .ok()
                .map(|r| {
                    let s = r.to_string_lossy().replace('\\', "/");
                    format!("/{}", s.trim_start_matches('/'))
                })
                .unwrap_or_else(|| format!("/{name}"));
            out.push(VentoyIsoFile {
                ventoy_path: rel,
                filename: name,
                size_bytes: meta.len(),
            });
            if out.len() >= 128 {
                break;
            }
        }
    }
}
