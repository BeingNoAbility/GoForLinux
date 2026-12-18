//! Thin Tauri IPC wrappers for physical USB disk listing, non-destructive To-Go benchmarking,
//! pure-Rust full-capacity restore, and ISO / offline package cache inspection via `gfl-engine`.

use std::path::PathBuf;

use gfl_download::{OfflineCacheStatus, clear_offline_cache_dir, inspect_offline_cache_dir};
pub use gfl_engine::download::{
    CachedIsoEntry, IsoCacheStatus, LocalIsoInspection as IsoInspectResult,
    LocalToGoInspection as ToGoInspectResult, delete_cached_iso_file, inspect_iso_cache_dir,
    inspect_local_iso as engine_inspect_local_iso,
    inspect_local_togo_image as engine_inspect_local_togo_image, is_safe_cached_iso_filename,
};
use gfl_platform::{
    PhysicalDisk, PlatformError, RestoredUsb, UsbSpeedBenchmarkReport, native_disk_service,
};
use gfl_schema::ProxyConfig;
use serde::Deserialize;
use tauri::State;

use crate::commands::client_for_proxy;
use crate::elevate::{benchmark_usb_privileged, restore_usb_privileged};
use crate::state::{AppState, BenchmarkCacheKey};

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
    let _build_guard = state.build_lock.clone().try_lock_owned().map_err(|_| {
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

    let (report, canonical_serial) = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let resolved_serial = gfl_engine::usb::resolve_and_verify_target_disk(
            native_disk_service().as_ref(),
            &disk_id,
            allow_fixed,
            expected_size,
            expected_serial.as_deref(),
            None,
        )
        .ok()
        .and_then(|t| t.serial)
        .or_else(|| expected_serial.clone());
        let rep = benchmark_usb_privileged(
            &disk_id,
            allow_fixed,
            expected_size,
            resolved_serial.as_deref(),
        )?;
        Ok((rep, resolved_serial))
    })
    .await
    .map_err(|e| e.to_string())??;

    // Cache strictly by `(canonical_disk_id, size_bytes, canonical_serial)` so swapping drives of
    // equal size NEVER reuses a previous drive's qualification report.
    let key = BenchmarkCacheKey::new(
        report.disk_id.clone(),
        report.size_bytes,
        canonical_serial.as_deref(),
    );
    let mut cache = state.togo_benchmarks.lock().await;
    if cache.len() >= 32 {
        cache.clear();
    }
    cache.insert(key, report.clone());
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
    let cache_dir = state.iso_cache_dir.clone();
    let cat = state.catalog.read().await.catalog.clone();
    tokio::task::spawn_blocking(move || {
        delete_cached_iso_file(&cache_dir, &filename, &cat).map_err(|e| e.to_string())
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
    github_mirror: Option<String>,
    state: State<'_, AppState>,
) -> Result<IsoInspectResult, String> {
    let iso_path = PathBuf::from(&path);
    let client = match proxy {
        Some(ref p) => client_for_proxy(&state.client, p)?,
        None => state.client.clone(),
    };
    let clean_gm = github_mirror
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let cat = state.catalog.read().await.catalog.clone();
    engine_inspect_local_iso(
        &client,
        &cat,
        &iso_path,
        &distro_id,
        verify_checksum,
        clean_gm,
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn inspect_local_togo_image(
    path: String,
    distro_id: String,
    verify_checksum: bool,
    proxy: Option<ProxyConfig>,
    github_mirror: Option<String>,
    state: State<'_, AppState>,
) -> Result<ToGoInspectResult, String> {
    let img_path = PathBuf::from(&path);
    let client = match proxy {
        Some(ref p) => client_for_proxy(&state.client, p)?,
        None => state.client.clone(),
    };
    let clean_gm = github_mirror
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let cat = state.catalog.read().await.catalog.clone();
    engine_inspect_local_togo_image(
        &client,
        &cat,
        &img_path,
        &distro_id,
        verify_checksum,
        clean_gm,
    )
    .await
    .map_err(|e| e.to_string())
}
