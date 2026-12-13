//! Physical USB disk listing, non-destructive To-Go benchmarking (serial-keyed cache),
//! pure-Rust full-capacity restore, and ISO / offline package cache inspection.

use std::path::{Path, PathBuf};

use gfl_catalog::TRUSTED_CATALOG_PUBKEYS;
use gfl_download::{
    OfflineCacheStatus, clear_offline_cache_dir, inspect_offline_cache_dir,
    resolve_expected_sha256_verified, sha256_file,
};
use gfl_platform::{
    PhysicalDisk, PlatformError, RestoredUsb, UsbSpeedBenchmarkReport, native_disk_service,
};
use gfl_schema::{ProxyConfig, RemoteCatalog};
use gfl_usb::{UsbLayout, analyze, check_layout, select_usb_layout};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::client_for_proxy;
use crate::elevate::{benchmark_usb_privileged, restore_usb_privileged};
use crate::state::{AppState, BenchmarkCacheKey};

#[derive(Debug, Clone, Serialize)]
pub struct IsoInspectResult {
    pub path: String,
    pub volume_label: String,
    pub file_count: usize,
    pub total_file_bytes: u64,
    pub has_uefi_x64_loader: bool,
    pub oversized_files: Vec<String>,
    pub usb_layout: Option<UsbLayout>,
    pub layout_valid: bool,
    pub layout_error: Option<String>,
    pub sha256: Option<String>,
    pub expected_sha256: Option<String>,
    pub checksum_matched: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CachedIsoEntry {
    pub filename: String,
    pub distro_id: Option<String>,
    pub size_bytes: u64,
    pub expected_bytes: Option<u64>,
    pub is_partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IsoCacheStatus {
    pub cache_dir: String,
    pub total_bytes: u64,
    pub entries: Vec<CachedIsoEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BenchmarkUsbRequest {
    pub disk_id: String,
    #[serde(default)]
    pub allow_fixed_usb: bool,
    #[serde(default)]
    pub expected_disk_size: Option<u64>,
    #[serde(default)]
    pub expected_disk_serial: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RestoreUsbRequest {
    pub disk_id: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub allow_fixed_usb: bool,
    #[serde(default)]
    pub expected_disk_size: Option<u64>,
    #[serde(default)]
    pub expected_disk_serial: Option<String>,
}

pub fn is_safe_cached_iso_filename(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.len() > 160
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || trimmed
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':' | '\0') || c.is_control())
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.ends_with(".iso")
        || lower.ends_with(".iso.part")
        || lower.ends_with(".raw.zst")
        || lower.ends_with(".raw.zst.part")
        || lower.ends_with(".img.zst")
        || lower.ends_with(".img.zst.part")
}

pub fn inspect_iso_cache_dir(cache_dir: &Path, catalog: &RemoteCatalog) -> IsoCacheStatus {
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;

    if let Ok(rd) = std::fs::read_dir(cache_dir) {
        for item in rd.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(item.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            let filename = item.file_name().to_string_lossy().into_owned();
            if !is_safe_cached_iso_filename(&filename) {
                continue;
            }
            let is_partial = filename.to_ascii_lowercase().ends_with(".part");
            let base_name = filename.strip_suffix(".part").unwrap_or(&filename);
            let mut distro_id = None;
            let mut expected_bytes = None;
            for d in &catalog.distros {
                if d.iso.filename.eq_ignore_ascii_case(base_name) {
                    distro_id = Some(d.id.clone());
                    expected_bytes = (d.iso.size_bytes > 0).then_some(d.iso.size_bytes);
                    break;
                }
                if let Some(tg) = &d.togo
                    && tg.filename.eq_ignore_ascii_case(base_name)
                {
                    distro_id = Some(d.id.clone());
                    expected_bytes = (tg.compressed_bytes > 0).then_some(tg.compressed_bytes);
                    break;
                }
            }
            let size_bytes = meta.len();
            total_bytes = total_bytes.saturating_add(size_bytes);
            entries.push(CachedIsoEntry {
                filename,
                distro_id,
                size_bytes,
                expected_bytes,
                is_partial,
            });
        }
    }

    entries.sort_by(|a, b| a.filename.cmp(&b.filename));
    IsoCacheStatus {
        cache_dir: cache_dir.to_string_lossy().into_owned(),
        total_bytes,
        entries,
    }
}

#[tauri::command]
pub async fn list_usb_disks(include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, String> {
    tokio::task::spawn_blocking(move || {
        match native_disk_service().list_usb_disks(include_fixed_usb) {
            Ok(disks) => Ok(disks),
            Err(PlatformError::Unsupported(_)) => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn benchmark_usb_disk(
    request: BenchmarkUsbRequest,
    state: State<'_, AppState>,
) -> Result<UsbSpeedBenchmarkReport, String> {
    let _build_guard = state.build_lock.try_lock().map_err(|_| {
        "Another build, download, or USB task is currently running. Please wait for it to finish."
            .to_string()
    })?;
    let disk_id = request.disk_id.trim().to_string();
    if disk_id.is_empty() {
        return Err("Please select a target USB SSD to benchmark.".to_string());
    }
    let allow_fixed = request.allow_fixed_usb;
    let expected_size = request.expected_disk_size;
    let expected_serial = request.expected_disk_serial.clone();
    let serial_for_key = expected_serial.clone();

    let report = tokio::task::spawn_blocking(move || {
        benchmark_usb_privileged(
            &disk_id,
            allow_fixed,
            expected_size,
            expected_serial.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    // Cache strictly by `(canonical_disk_id, size_bytes, serial)` so swapping drives of equal size
    // NEVER reuses a previous drive's qualification report.
    let key = BenchmarkCacheKey::new(
        report.disk_id.clone(),
        report.size_bytes,
        serial_for_key.as_deref(),
    );
    state
        .togo_benchmarks
        .lock()
        .await
        .insert(key, report.clone());
    Ok(report)
}

#[tauri::command]
pub async fn restore_usb_disk(
    request: RestoreUsbRequest,
    state: State<'_, AppState>,
) -> Result<RestoredUsb, String> {
    let _build_guard = state.build_lock.try_lock().map_err(|_| {
        "Another build or USB flashing task is already in progress. Please wait for it to finish."
            .to_string()
    })?;
    let disk_id = request.disk_id.trim().to_string();
    if disk_id.is_empty() {
        return Err("Please select a target USB drive to restore.".to_string());
    }
    let label = request
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("USB_DRIVE")
        .to_string();
    let allow_fixed = request.allow_fixed_usb;
    let expected_size = request.expected_disk_size;
    let expected_serial = request.expected_disk_serial;

    tokio::task::spawn_blocking(move || {
        restore_usb_privileged(
            &disk_id,
            &label,
            allow_fixed,
            expected_size,
            expected_serial.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_iso_cache(state: State<'_, AppState>) -> Result<IsoCacheStatus, String> {
    let cache_dir = state.iso_cache_dir.clone();
    let cat = state.catalog.read().await.catalog.clone();
    tokio::task::spawn_blocking(move || inspect_iso_cache_dir(&cache_dir, &cat))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_cached_iso(
    filename: String,
    state: State<'_, AppState>,
) -> Result<IsoCacheStatus, String> {
    let _build_guard = state.build_lock.try_lock().map_err(|_| {
        "Cannot delete cached image files while a media build or download is active.".to_string()
    })?;
    let clean = filename.trim().to_string();
    if !is_safe_cached_iso_filename(&clean) {
        return Err(format!("Refusing unsafe cached image filename `{clean}`."));
    }
    let cache_dir = state.iso_cache_dir.clone();
    let cat = state.catalog.read().await.catalog.clone();
    tokio::task::spawn_blocking(move || {
        let target = cache_dir.join(&clean);
        match std::fs::remove_file(&target) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Failed to delete `{clean}`: {e}")),
        }
        Ok(inspect_iso_cache_dir(&cache_dir, &cat))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn inspect_offline_cache(
    state: State<'_, AppState>,
) -> Result<OfflineCacheStatus, String> {
    let cache_root = state.offline_cache_dir.clone();
    tokio::task::spawn_blocking(move || {
        inspect_offline_cache_dir(&cache_root).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn clear_offline_cache(state: State<'_, AppState>) -> Result<u64, String> {
    let _build_guard = state.build_lock.try_lock().map_err(|_| {
        "Cannot clear GFLCACHE while a media build or download is active.".to_string()
    })?;
    let cache_root = state.offline_cache_dir.clone();
    tokio::task::spawn_blocking(move || {
        clear_offline_cache_dir(&cache_root).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn inspect_local_iso(
    path: String,
    distro_id: String,
    verify_checksum: bool,
    proxy: Option<ProxyConfig>,
    state: State<'_, AppState>,
) -> Result<IsoInspectResult, String> {
    let iso_path = PathBuf::from(&path);
    let client = match proxy {
        Some(ref p) => client_for_proxy(&state.client, p)?,
        None => state.client.clone(),
    };
    let cat = state.catalog.read().await.catalog.clone();
    let expected_sha256 = match cat.distro(&distro_id).ok() {
        Some(d) if verify_checksum => {
            resolve_expected_sha256_verified(&client, &d.iso, TRUSTED_CATALOG_PUBKEYS, false)
                .await
                .ok()
                .or_else(|| d.iso.sha256.clone())
        }
        Some(d) => d.iso.sha256.clone(),
        None => None,
    };

    let p_clone = iso_path.clone();
    let (analysis, sha256) = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let (a, _) = analyze(&p_clone).map_err(|e| e.to_string())?;
        let digest = if verify_checksum {
            Some(sha256_file(&p_clone).map_err(|e| e.to_string())?)
        } else {
            None
        };
        Ok((a, digest))
    })
    .await
    .map_err(|e| e.to_string())??;

    let usb_layout = select_usb_layout(&analysis).ok();
    let layout_err = check_layout(&analysis).err().map(|e| e.to_string());
    let checksum_matched = match (&sha256, &expected_sha256) {
        (Some(a), Some(e)) => Some(a.eq_ignore_ascii_case(e)),
        _ => None,
    };

    Ok(IsoInspectResult {
        path,
        volume_label: analysis.volume_label,
        file_count: analysis.file_count,
        total_file_bytes: analysis.total_file_bytes,
        has_uefi_x64_loader: analysis.has_uefi_x64_loader,
        oversized_files: analysis.oversized_files,
        usb_layout,
        layout_valid: layout_err.is_none(),
        layout_error: layout_err,
        sha256,
        expected_sha256,
        checksum_matched,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_catalog::bundled_catalog;

    #[test]
    fn cached_iso_filename_guard_allows_isos_and_togo_zst_and_blocks_traversal() {
        assert!(is_safe_cached_iso_filename(
            "ubuntu-26.04.1-desktop-amd64.iso"
        ));
        assert!(is_safe_cached_iso_filename(
            "gfl-togo-ubuntu-26.04-amd64.raw.zst.part"
        ));
        assert!(!is_safe_cached_iso_filename("../ubuntu.iso"));
        assert!(!is_safe_cached_iso_filename("sub/ubuntu.iso"));
        assert!(!is_safe_cached_iso_filename("catalog.json"));
    }

    #[test]
    fn inspect_iso_cache_dir_matches_catalog_isos_togo_images_and_partials() {
        let cat = bundled_catalog();
        let ub_file = &cat.distros[0].iso.filename;
        let fed_part = format!("{}.part", cat.distros[1].iso.filename);
        let togo_file = &cat.distros[0].togo.as_ref().unwrap().filename;
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(ub_file), vec![0xAA; 1024]).unwrap();
        std::fs::write(tmp.path().join(&fed_part), vec![0xBB; 512]).unwrap();
        std::fs::write(tmp.path().join(togo_file), vec![0xCC; 2048]).unwrap();
        std::fs::write(tmp.path().join("unrelated.txt"), b"ignore").unwrap();

        let status = inspect_iso_cache_dir(tmp.path(), &cat);
        assert_eq!(status.total_bytes, 3584);
        assert_eq!(status.entries.len(), 3);
    }
}
