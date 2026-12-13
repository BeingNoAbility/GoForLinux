//! Typed Tauri v2 IPC commands exposing the GoForLinux core engine to the wizard UI.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gfl_adapter::grub::render_grub_cfg;
use gfl_adapter::{
    generate_payload, generate_payload_with_pinned_hashes, generate_togo_seed_files,
};
use gfl_catalog::flathub::{FlathubAppCard, FlathubClient};
use gfl_download::{
    DownloadEvent, DownloadOptions, OfflineCacheEvent, OfflineCacheStatus, clear_offline_cache_dir,
    download_iso_with_fallback_cancellable, inspect_offline_cache_dir,
    intent_has_offline_bundle_targets, prefetch_offline_bundle, resolve_expected_sha256,
    sha256_file, sha256_file_cancellable,
};
use gfl_mirror::{ProbeConfig, rank_pool, safe_redirect_policy};
use gfl_platform_win::{
    HostDefaults, HostPreflightReport, MIN_LINUX_TO_GO_DISK_BYTES, PhysicalDisk, PlatformError,
    RestoredUsb, UsbSpeedBenchmarkReport, WifiImportOutcome, disk_ids_match, native_disk_service,
    native_host_service, normalize_disk_id, verify_disk_identity,
};
use gfl_schema::{
    DistroSpec, GflRecipe, IsoSourceKind, IsoSpec, MirrorSpeedReport, OutputMode, ProxyConfig,
    ProxyMode, RegionProfile, RemoteCatalog, ToGoImageSpec, UserIntent, VOLUME_LABEL,
    ValidationError, hash_password_sha512, region_tags,
};
use gfl_usb::{
    TOGO_ROOT_LABEL, TOGO_SEED_LABEL, UsbLayout, VentoyInstalledRecipe, analyze,
    build_virtual_usb_with_cache, check_layout, export_offline_cache_to_ventoy,
    export_ventoy_bundle_with_mode, export_vm_seed_iso, inspect_ventoy_recipes,
    list_ventoy_templates_for_images, normalize_ventoy_image_path, preflight_iso,
    remove_ventoy_recipe as remove_ventoy_recipe_entry, scan_ventoy_dir_isos, select_usb_layout,
    verify_usb_image,
};
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri::ipc::Channel;

use crate::elevate::{
    FlashToGoJob, FlashUsbJob, benchmark_usb_privileged, flash_togo_raw_privileged,
    flash_usb_raw_privileged, read_wifi_detailed_privileged, read_wifi_privileged,
    restore_usb_privileged,
};
use crate::state::AppState;

/// Maximum single FAT32 partition size (`32_000 MiB`) used for `UsbLayout::SingleFat32`.
const MAX_WIN_FAT32_PART_BYTES: u64 = 32_000 * 1024 * 1024;
const BUILD_CANCELLED_MSG: &str = "Build cancelled.";

#[derive(Debug, Clone, Serialize)]
pub struct CatalogResponse {
    pub catalog: RemoteCatalog,
    pub source: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostInfoResponse {
    #[serde(flatten)]
    pub defaults: HostDefaults,
    pub host_os: &'static str,
    pub supports_usb_flashing: bool,
    pub supports_wifi_import: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpeedtestBundle {
    pub distro_id: String,
    pub iso: MirrorSpeedReport,
    pub pkg: MirrorSpeedReport,
    pub flathub: MirrorSpeedReport,
    pub rpmfusion: Option<MirrorSpeedReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FieldValidationError {
    pub field: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PayloadPreview {
    pub adapter_id: String,
    pub distro_id: String,
    pub volume_label: String,
    pub overlay_paths: Vec<String>,
    pub grub_cfg_preview: String,
    pub primary_manifest_path: String,
    pub primary_manifest_preview: String,
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VentoyTargetCandidate {
    pub root_path: String,
    pub volume_label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub matching_isos: Vec<String>,
    pub existing_templates: Vec<String>,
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
pub struct BuildRequest {
    pub intent: UserIntent,
    /// Destination file or directory path for `virtual_usb_image`, `vm_seed`, or `ventoy_bundle`.
    #[serde(default)]
    pub output_path: Option<String>,
    /// Explicit opt-in required when flashing an external non-removable USB SSD/HDD.
    #[serde(default)]
    pub allow_fixed_usb: bool,
    /// Expected USB byte size captured when the user selected the drive (TOCTOU protection).
    #[serde(default)]
    pub expected_disk_size: Option<u64>,
    /// Expected USB hardware serial captured when the user selected the drive (TOCTOU protection).
    #[serde(default)]
    pub expected_disk_serial: Option<String>,
    /// Skip SHA-256 verification for custom/modified local ISOs/images if user explicitly chose to.
    #[serde(default)]
    pub skip_local_checksum: bool,
    /// Optional explicit Ventoy ISO path on the Ventoy stick (e.g. `"/ISO/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso"`).
    #[serde(default)]
    pub ventoy_image_path: Option<String>,
    /// Optional: also copy the verified official ISO onto the Ventoy stick if not already present.
    #[serde(default)]
    pub copy_iso_to_ventoy: bool,
    /// Optional: replace existing Ventoy `auto_install` templates for the target ISO instead of appending.
    #[serde(default)]
    pub replace_ventoy_templates: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BuildResult {
    pub mode: OutputMode,
    pub output_location: String,
    pub files_written: usize,
    pub bytes_written: u64,
    pub sha256_verified: Option<String>,
    pub usb_layout: Option<UsbLayout>,
    pub summary: String,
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

#[derive(Debug, Clone, Serialize)]
pub struct RecipeExportResponse {
    pub recipe: GflRecipe,
    pub json: String,
    pub share_code: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum PipelineEvent {
    ResolvingChecksum {
        distro_id: String,
    },
    DownloadingIso {
        mirror_url: String,
        downloaded_bytes: u64,
        total_bytes: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        speed_bps: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        eta_secs: Option<u64>,
    },
    MirrorSwitched {
        failed_url: String,
        reason: String,
    },
    VerifyingChecksum {
        path: String,
    },
    ChecksumVerified {
        sha256: String,
    },
    GeneratingPayload {
        adapter_id: String,
    },
    DownloadingOfflinePackages {
        label: String,
        item_index: usize,
        item_total: usize,
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    FormattingUsb {
        disk_id: String,
    },
    WritingFiles {
        current_file: String,
        bytes_done: u64,
        bytes_total: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        speed_bps: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        eta_secs: Option<u64>,
    },
    Completed {
        result: BuildResult,
    },
}

/// Sliding-window EWMA throughput & ETA estimator for streaming disk/image writes.
struct ThroughputMeter {
    started: Instant,
    last_sample_at: Instant,
    last_bytes: u64,
    smoothed_bps: Option<f64>,
}

impl ThroughputMeter {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last_sample_at: now,
            last_bytes: 0,
            smoothed_bps: None,
        }
    }

    fn sample(&mut self, bytes_done: u64, bytes_total: u64) -> (Option<u64>, Option<u64>) {
        let dt = self.last_sample_at.elapsed().as_secs_f64();
        let gained = bytes_done.saturating_sub(self.last_bytes);
        if dt >= 0.05 && gained > 0 {
            let inst = gained as f64 / dt;
            self.smoothed_bps = Some(match self.smoothed_bps {
                Some(prev) => 0.35 * inst + 0.65 * prev,
                None => inst,
            });
            self.last_sample_at = Instant::now();
            self.last_bytes = bytes_done;
        } else if self.smoothed_bps.is_none() {
            let total_dt = self.started.elapsed().as_secs_f64();
            if total_dt >= 0.01 && bytes_done > 0 {
                self.smoothed_bps = Some(bytes_done as f64 / total_dt);
            }
        }
        let speed_bps = self
            .smoothed_bps
            .map(|v| v.round() as u64)
            .filter(|&v| v > 0);
        let eta_secs = match speed_bps {
            Some(bps) if bytes_total > bytes_done => Some((bytes_total - bytes_done).div_ceil(bps)),
            Some(_) if bytes_total > 0 => Some(0),
            _ => None,
        };
        (speed_bps, eta_secs)
    }
}

fn ensure_not_cancelled(flag: &AtomicBool) -> Result<(), String> {
    if flag.load(Ordering::Relaxed) {
        Err(BUILD_CANCELLED_MSG.to_string())
    } else {
        Ok(())
    }
}

fn is_safe_cached_iso_filename(name: &str) -> bool {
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

fn inspect_iso_cache_dir(cache_dir: &Path, catalog: &RemoteCatalog) -> IsoCacheStatus {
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

/// Stream-copy an ISO file to `dest` via `<dest>.part`, checking `cancel_flag` every 1 MiB chunk
/// and flushing via `sync_all()` before atomically renaming to `dest`.
fn copy_file_cancellable(
    src: &Path,
    dest: &Path,
    cancel_flag: &AtomicBool,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<u64, String> {
    ensure_not_cancelled(cancel_flag)?;
    let total = std::fs::metadata(src)
        .map_err(|e| format!("cannot read source ISO `{}`: {e}", src.display()))?
        .len();
    if let Ok(dest_meta) = std::fs::metadata(dest)
        && dest_meta.is_file()
        && dest_meta.len() == total
    {
        on_progress(total, total);
        return Ok(0);
    }
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let part = dest.with_file_name(format!(
        "{}.gfl-copy.part",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("linux.iso")
    ));
    let mut reader = std::fs::File::open(src).map_err(|e| e.to_string())?;
    let mut writer = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&part)
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 1 << 20];
    let mut copied = 0u64;
    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(writer);
            let _ = std::fs::remove_file(&part);
            return Err(BUILD_CANCELLED_MSG.to_string());
        }
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            e.to_string()
        })?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n]).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            e.to_string()
        })?;
        copied += n as u64;
        on_progress(copied, total);
    }
    writer.flush().map_err(|e| e.to_string())?;
    writer.sync_all().map_err(|e| e.to_string())?;
    drop(writer);
    std::fs::rename(&part, dest).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        e.to_string()
    })?;
    Ok(copied)
}

/// Build an HTTP client honoring an explicit `ProxyConfig` if `Manual` mode is active, while
/// enforcing `safe_redirect_policy(5)` (`https -> http` downgrade protection).
fn client_for_proxy(
    default_client: &reqwest::Client,
    proxy: &ProxyConfig,
) -> Result<reqwest::Client, String> {
    if proxy.mode != ProxyMode::Manual {
        return Ok(default_client.clone());
    }
    let http = proxy.http_url.as_deref().filter(|s| !s.trim().is_empty());
    let https = proxy
        .https_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(http);
    if http.is_none() && https.is_none() {
        return Ok(default_client.clone());
    }
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("GoForLinux/{}", env!("CARGO_PKG_VERSION")))
        .redirect(safe_redirect_policy(5))
        .connect_timeout(Duration::from_secs(10));
    let no_proxy = reqwest::NoProxy::from_string(&proxy.no_proxy);
    if let Some(u) = http {
        let p = reqwest::Proxy::http(u)
            .map_err(|e| format!("invalid HTTP proxy `{u}`: {e}"))?
            .no_proxy(no_proxy.clone());
        builder = builder.proxy(p);
    }
    if let Some(u) = https {
        let p = reqwest::Proxy::https(u)
            .map_err(|e| format!("invalid HTTPS proxy `{u}`: {e}"))?
            .no_proxy(no_proxy);
        builder = builder.proxy(p);
    }
    builder.build().map_err(|e| e.to_string())
}

const MAX_STARTUP_RECIPE_ARG_BYTES: usize = 24_576;
const MAX_STARTUP_RECIPE_FILE_BYTES: u64 = 65_536;

fn parse_single_startup_recipe_arg(arg: &str, catalog: &RemoteCatalog) -> Option<GflRecipe> {
    let trimmed = arg.trim().trim_matches('"');
    if trimmed.is_empty() || trimmed.len() > MAX_STARTUP_RECIPE_ARG_BYTES {
        return None;
    }
    if trimmed.starts_with("goforlinux://")
        || trimmed.starts_with("#r=")
        || trimmed.starts_with("r=")
        || trimmed.contains("#r=")
        || trimmed.contains("?r=")
    {
        return GflRecipe::from_share_code(trimmed, Some(catalog)).ok();
    }
    if trimmed.ends_with(".gfl.json") || trimmed.ends_with(".json") {
        let p = Path::new(trimmed);
        let meta = std::fs::metadata(p).ok()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_STARTUP_RECIPE_FILE_BYTES {
            return None;
        }
        let raw = std::fs::read_to_string(p).ok()?;
        return GflRecipe::parse_json_or_redacted_intent(
            raw.trim_start_matches('\u{feff}').trim(),
            Some(catalog),
        )
        .ok();
    }
    None
}

fn extract_startup_recipe_from_args<I, S>(args: I, catalog: &RemoteCatalog) -> Option<GflRecipe>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter();
    while let Some(item) = iter.next() {
        let s = item.as_ref();
        if s == "--open-url" {
            if let Some(url_arg) = iter.next()
                && let Some(recipe) = parse_single_startup_recipe_arg(url_arg.as_ref(), catalog)
            {
                return Some(recipe);
            }
            continue;
        }
        if s.starts_with('-') {
            continue;
        }
        if let Some(recipe) = parse_single_startup_recipe_arg(s, catalog) {
            return Some(recipe);
        }
    }
    None
}

#[tauri::command]
pub async fn get_startup_recipe(state: State<'_, AppState>) -> Result<Option<GflRecipe>, String> {
    if state.startup_recipe_consumed.load(Ordering::SeqCst) {
        return Ok(None);
    }
    let catalog = state.catalog.read().await.catalog.clone();
    let args: Vec<String> = std::env::args().skip(1).collect();
    Ok(extract_startup_recipe_from_args(args, &catalog))
}

#[tauri::command]
pub fn ack_startup_recipe(state: State<'_, AppState>) {
    state.startup_recipe_consumed.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn get_catalog(state: State<'_, AppState>) -> Result<CatalogResponse, String> {
    let snap = state.refresh_catalog().await;
    Ok(CatalogResponse {
        catalog: snap.catalog,
        source: snap.source.to_string(),
        warnings: snap.warnings,
    })
}

#[tauri::command]
pub fn get_host_defaults() -> HostInfoResponse {
    let defaults = native_host_service().detect_host_defaults();
    HostInfoResponse {
        defaults,
        host_os: std::env::consts::OS,
        supports_usb_flashing: cfg!(any(windows, target_os = "linux", target_os = "macos")),
        supports_wifi_import: cfg!(windows),
    }
}

#[tauri::command]
pub async fn get_host_preflight() -> Result<HostPreflightReport, String> {
    tokio::task::spawn_blocking(|| native_host_service().run_preflight_scan())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn read_current_wifi() -> Result<Option<gfl_schema::WifiConfig>, String> {
    tokio::task::spawn_blocking(read_wifi_privileged)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_current_wifi_detailed() -> Result<WifiImportOutcome, String> {
    tokio::task::spawn_blocking(read_wifi_detailed_privileged)
        .await
        .map_err(|e| e.to_string())?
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
    let expected_serial = request.expected_disk_serial;
    let raw_key = disk_id.clone();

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

    let mut cache = state.togo_benchmarks.lock().await;
    cache.insert(raw_key, report.clone());
    cache.insert(report.disk_id.clone(), report.clone());
    Ok(report)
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
                volumes.push(gfl_platform_win::MountedVentoyVolume {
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
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let _build_guard = state
        .build_lock
        .try_lock()
        .map_err(|_| "Cannot modify Ventoy recipes while a media build is active.".to_string())?;
    let root_trimmed = ventoy_root.trim().to_string();
    let tpl_trimmed = template_path.trim().to_string();
    if root_trimmed.is_empty() || tpl_trimmed.is_empty() {
        return Err("Both Ventoy root path and template path are required.".to_string());
    }
    tokio::task::spawn_blocking(move || {
        remove_ventoy_recipe_entry(Path::new(&root_trimmed), &tpl_trimmed)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn open_disk_management() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::ffi::{OsStr, OsString};
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let mut buf = [0u16; 1024];
        let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if len == 0 || len >= buf.len() {
            return Err("Could not resolve System32 directory.".into());
        }
        let sys32 = PathBuf::from(OsString::from_wide(&buf[..len]));
        let mmc = sys32.join("mmc.exe");
        let msc = sys32.join("diskmgmt.msc");
        let to_wide =
            |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
        let verb_w = to_wide(OsStr::new("open"));
        let file_w = to_wide(mmc.as_os_str());
        let param_str = format!("\"{}\"", msc.display());
        let params_w = to_wide(OsStr::new(&param_str));
        let dir_w = to_wide(sys32.as_os_str());
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb_w.as_ptr(),
                file_w.as_ptr(),
                params_w.as_ptr(),
                dir_w.as_ptr(),
                SW_SHOWNORMAL,
            )
        };
        if (rc as isize) <= 32 {
            return Err(format!(
                "Failed to launch Windows Disk Management (ShellExecuteW code {}).",
                rc as isize
            ));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("Windows Disk Management (diskmgmt.msc) is only available on Windows hosts.".into())
    }
}

#[tauri::command]
pub fn open_power_options() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::ffi::{OsStr, OsString};
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let mut buf = [0u16; 1024];
        let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if len == 0 || len >= buf.len() {
            return Err("Could not resolve System32 directory.".into());
        }
        let sys32 = PathBuf::from(OsString::from_wide(&buf[..len]));
        let control = sys32.join("control.exe");
        let cpl = sys32.join("powercfg.cpl");
        let to_wide =
            |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
        let verb_w = to_wide(OsStr::new("open"));
        let file_w = to_wide(control.as_os_str());
        let param_str = format!("\"{}\"", cpl.display());
        let params_w = to_wide(OsStr::new(&param_str));
        let dir_w = to_wide(sys32.as_os_str());
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb_w.as_ptr(),
                file_w.as_ptr(),
                params_w.as_ptr(),
                dir_w.as_ptr(),
                SW_SHOWNORMAL,
            )
        };
        if (rc as isize) <= 32 {
            return Err(format!(
                "Failed to launch Windows Power Options (ShellExecuteW code {}).",
                rc as isize
            ));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("Windows Power Options (powercfg.cpl) is only available on Windows hosts.".into())
    }
}

#[tauri::command]
pub fn cancel_build(state: State<'_, AppState>) -> bool {
    state.cancel_flag.store(true, Ordering::SeqCst);
    true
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

/// Export a shareable secret-free [`GflRecipe`] JSON + `#r=` share code from a [`UserIntent`].
#[tauri::command]
pub async fn export_recipe(
    intent: UserIntent,
    name: Option<String>,
    description: Option<String>,
    state: State<'_, AppState>,
) -> Result<RecipeExportResponse, String> {
    let cat = state.catalog.read().await.catalog.clone();
    let clean_name = name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let clean_desc = description
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let recipe = GflRecipe::from_intent(&intent, clean_name, clean_desc);
    recipe.validate(Some(&cat)).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&recipe).map_err(|e| e.to_string())?;
    let share_code = format!("#r={}", recipe.to_share_code().map_err(|e| e.to_string())?);
    Ok(RecipeExportResponse {
        recipe,
        json,
        share_code,
    })
}

#[tauri::command]
pub async fn import_recipe(input: String, state: State<'_, AppState>) -> Result<GflRecipe, String> {
    let cat = state.catalog.read().await.catalog.clone();
    let trimmed = input.trim_start_matches('\u{feff}').trim();
    if trimmed.starts_with('{') {
        GflRecipe::parse_json_or_redacted_intent(trimmed, Some(&cat)).map_err(|e| e.to_string())
    } else {
        GflRecipe::from_share_code(trimmed, Some(&cat)).map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn run_speedtest(
    distro_id: String,
    region: RegionProfile,
    timezone: String,
    proxy: Option<ProxyConfig>,
    state: State<'_, AppState>,
) -> Result<SpeedtestBundle, String> {
    let client = match proxy {
        Some(ref p) => client_for_proxy(&state.client, p)?,
        None => state.client.clone(),
    };
    let cat = state.catalog.read().await.catalog.clone();
    let spec = cat.distro(&distro_id).map_err(|e| e.to_string())?;
    let tags = region_tags(region, &timezone);
    let cfg = ProbeConfig::default();

    let iso_pool = cat.pool(spec, &spec.pools.iso).map_err(|e| e.to_string())?;
    let pkg_pool = cat.pool(spec, &spec.pools.pkg).map_err(|e| e.to_string())?;
    let fh_pool = cat
        .pool(spec, &spec.pools.flathub)
        .map_err(|e| e.to_string())?;
    let rf_pool = match spec.pools.rpmfusion.as_deref() {
        Some(rf_id) => Some((rf_id, cat.pool(spec, rf_id).map_err(|e| e.to_string())?)),
        None => None,
    };

    let iso_fut = rank_pool(
        &client,
        &spec.pools.iso,
        iso_pool,
        Some(spec.iso.relative_path.as_str()),
        &tags,
        &cfg,
    );
    let pkg_fut = rank_pool(&client, &spec.pools.pkg, pkg_pool, None, &tags, &cfg);
    let fh_fut = rank_pool(&client, &spec.pools.flathub, fh_pool, None, &tags, &cfg);
    let rf_fut = async {
        match rf_pool {
            Some((rf_id, pool)) => Some(rank_pool(&client, rf_id, pool, None, &tags, &cfg).await),
            None => None,
        }
    };

    let (iso, pkg, flathub, rpmfusion) = tokio::join!(iso_fut, pkg_fut, fh_fut, rf_fut);
    Ok(SpeedtestBundle {
        distro_id,
        iso,
        pkg,
        flathub,
        rpmfusion,
    })
}

#[tauri::command]
pub async fn flathub_search(
    query: String,
    limit: usize,
    proxy: Option<ProxyConfig>,
    state: State<'_, AppState>,
) -> Result<Vec<FlathubAppCard>, String> {
    let client = match proxy {
        Some(ref p) => client_for_proxy(&state.client, p)?,
        None => state.client.clone(),
    };
    let fh = FlathubClient::new(client);
    if query.trim().is_empty() {
        fh.popular(limit).await.map_err(|e| e.to_string())
    } else {
        fh.search(query.trim(), limit)
            .await
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn flathub_popular(
    limit: usize,
    proxy: Option<ProxyConfig>,
    state: State<'_, AppState>,
) -> Result<Vec<FlathubAppCard>, String> {
    let client = match proxy {
        Some(ref p) => client_for_proxy(&state.client, p)?,
        None => state.client.clone(),
    };
    let fh = FlathubClient::new(client);
    fh.popular(limit).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn hash_password(plain: String) -> Result<String, String> {
    hash_password_sha512(&plain).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn validate_intent(intent: UserIntent) -> Result<(), Vec<FieldValidationError>> {
    intent.validate().map_err(|errs| {
        errs.into_iter()
            .map(|e| match e {
                ValidationError::Field { field, reason } => FieldValidationError {
                    field: field.to_string(),
                    reason,
                },
                other => FieldValidationError {
                    field: "intent".to_string(),
                    reason: other.to_string(),
                },
            })
            .collect()
    })
}

fn render_togo_preview(
    intent: &UserIntent,
    spec: &DistroSpec,
    cat: &RemoteCatalog,
) -> Result<PayloadPreview, String> {
    let seed_files =
        generate_togo_seed_files(intent, spec, cat, &BTreeMap::new()).map_err(|e| e.to_string())?;
    let primary = seed_files
        .iter()
        .find(|f| f.path == "gfl.env" || f.path.ends_with("/gfl.env"))
        .and_then(|f| f.as_str().map(|txt| (f.path.clone(), txt.to_string())))
        .or_else(|| {
            seed_files
                .iter()
                .find_map(|f| f.as_str().map(|txt| (f.path.clone(), txt.to_string())))
        })
        .unwrap_or_default();
    let img_note = spec
        .togo
        .as_ref()
        .map(|tg| format!("{} ({})", tg.filename, tg.root_fs))
        .unwrap_or_else(|| "Custom local .raw.zst portable image".to_string());
    let boot_preview = format!(
        "# GoForLinux — Linux To Go Portable SSD Workstation ({})\n\
         # System Image : {}\n\
         # Partition 1  : ESP (FAT32) -> /EFI/BOOT/BOOTX64.EFI (UEFI removable boot path)\n\
         # Partition 2  : {} -> Expanded across full USB SSD capacity + Backup GPT relocated to end of disk\n\
         # Partition 3  : {} (32 MiB FAT32) -> First-boot configuration seed imported by gfl-togo-early.service\n\
         # Partition 4  : GFLCACHE (optional FAT32) -> Offline Flatpak & package repository\n",
        spec.name, img_note, TOGO_ROOT_LABEL, TOGO_SEED_LABEL
    );
    Ok(PayloadPreview {
        adapter_id: format!("linux-togo ({})", spec.adapter),
        distro_id: spec.id.clone(),
        volume_label: TOGO_SEED_LABEL.to_string(),
        overlay_paths: seed_files.iter().map(|f| f.path.clone()).collect(),
        grub_cfg_preview: boot_preview,
        primary_manifest_path: primary.0,
        primary_manifest_preview: primary.1,
    })
}

#[tauri::command]
pub async fn preview_payload(
    intent: UserIntent,
    state: State<'_, AppState>,
) -> Result<PayloadPreview, String> {
    let cat = state.catalog.read().await.catalog.clone();
    if intent.output.mode == OutputMode::LinuxToGo {
        let spec = cat
            .distro(&intent.target.distro_id)
            .map_err(|e| e.to_string())?;
        return render_togo_preview(&intent, spec, &cat);
    }
    let payload = generate_payload(&intent, &cat).map_err(|e| e.to_string())?;
    let grub_cfg_preview = render_grub_cfg(&payload.boot_menu, None, None);
    let primary = payload
        .overlay_files
        .iter()
        .find_map(|f| f.as_str().map(|txt| (f.path.clone(), txt.to_string())))
        .unwrap_or_default();
    Ok(PayloadPreview {
        adapter_id: payload.adapter_id,
        distro_id: payload.distro_id,
        volume_label: payload.volume_label,
        overlay_paths: payload
            .overlay_files
            .iter()
            .map(|f| f.path.clone())
            .collect(),
        grub_cfg_preview,
        primary_manifest_path: primary.0,
        primary_manifest_preview: primary.1,
    })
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
        Some(d) if verify_checksum => resolve_expected_sha256(&client, &d.iso)
            .await
            .ok()
            .or_else(|| d.iso.sha256.clone()),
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

fn togo_as_iso_spec(tg: &ToGoImageSpec) -> IsoSpec {
    // `tg.compressed_bytes` is an estimated UI storage hint; set `size_bytes: 0` so
    // `gfl-download` accepts actual HTTP `Content-Length` and verifies strictly via `SHA256SUMS`.
    IsoSpec {
        filename: tg.filename.clone(),
        size_bytes: 0,
        sha256: tg.sha256.clone(),
        checksum_url: tg.checksum_url.clone(),
        relative_path: tg.relative_path.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn acquire_verified_iso(
    request: &BuildRequest,
    spec: &DistroSpec,
    cat: &RemoteCatalog,
    http_client: &reqwest::Client,
    iso_cache_dir: &Path,
    cancel_flag: &Arc<AtomicBool>,
    on_event: &Channel<PipelineEvent>,
) -> Result<(PathBuf, Option<String>), String> {
    ensure_not_cancelled(cancel_flag)?;
    match request.intent.output.iso_source.kind {
        IsoSourceKind::Local => {
            let raw = request
                .intent
                .output
                .iso_source
                .local_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "Please select a local official ISO file.".to_string())?;
            let p = PathBuf::from(raw);
            if !p.exists() {
                return Err(format!("Local ISO file not found: {}", p.display()));
            }
            if request.skip_local_checksum {
                Ok((p, None))
            } else {
                let _ = on_event.send(PipelineEvent::ResolvingChecksum {
                    distro_id: spec.id.clone(),
                });
                let expected = resolve_expected_sha256(http_client, &spec.iso)
                    .await
                    .map_err(|e| e.to_string())?;
                ensure_not_cancelled(cancel_flag)?;
                let _ = on_event.send(PipelineEvent::VerifyingChecksum {
                    path: p.to_string_lossy().into_owned(),
                });
                let p_hash = p.clone();
                let cancel_clone = cancel_flag.clone();
                let actual = tokio::task::spawn_blocking(move || {
                    sha256_file_cancellable(&p_hash, Some(cancel_clone.as_ref()))
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| match e {
                    gfl_download::DownloadError::Cancelled => BUILD_CANCELLED_MSG.to_string(),
                    other => other.to_string(),
                })?;
                if !actual.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "ISO SHA-256 mismatch (expected {expected}, got {actual}). Re-download the official ISO or explicitly bypass verification."
                    ));
                }
                let _ = on_event.send(PipelineEvent::ChecksumVerified {
                    sha256: actual.clone(),
                });
                Ok((p, Some(actual)))
            }
        }
        IsoSourceKind::Download => {
            let _ = on_event.send(PipelineEvent::ResolvingChecksum {
                distro_id: spec.id.clone(),
            });
            let expected = resolve_expected_sha256(http_client, &spec.iso)
                .await
                .map_err(|e| e.to_string())?;
            ensure_not_cancelled(cancel_flag)?;
            let dest = iso_cache_dir.join(&spec.iso.filename);

            let mirrors = if !request.intent.mirrors.iso.is_empty() {
                request.intent.mirrors.iso.clone()
            } else {
                let tags = region_tags(
                    request.intent.localization.region_profile,
                    &request.intent.localization.timezone,
                );
                let iso_pool = cat.pool(spec, &spec.pools.iso).map_err(|e| e.to_string())?;
                rank_pool(
                    http_client,
                    &spec.pools.iso,
                    iso_pool,
                    Some(&spec.iso.relative_path),
                    &tags,
                    &ProbeConfig::default(),
                )
                .await
                .ordered_fallback_urls
            };
            ensure_not_cancelled(cancel_flag)?;

            let mut current_mirror = mirrors.first().cloned().unwrap_or_default();
            let ch = on_event.clone();
            let mut verified_digest = expected.clone();
            let path = download_iso_with_fallback_cancellable(
                http_client,
                &spec.iso,
                &mirrors,
                &dest,
                &expected,
                &DownloadOptions::default(),
                Some(cancel_flag.clone()),
                |ev| match ev {
                    DownloadEvent::MirrorStarted { url, resume_from } => {
                        current_mirror = url.clone();
                        let _ = ch.send(PipelineEvent::DownloadingIso {
                            mirror_url: url,
                            downloaded_bytes: resume_from,
                            total_bytes: spec.iso.size_bytes,
                            speed_bps: None,
                            eta_secs: None,
                        });
                    }
                    DownloadEvent::Progress {
                        downloaded,
                        total,
                        speed_bps,
                        eta_secs,
                    } => {
                        let _ = ch.send(PipelineEvent::DownloadingIso {
                            mirror_url: current_mirror.clone(),
                            downloaded_bytes: downloaded,
                            total_bytes: total,
                            speed_bps,
                            eta_secs,
                        });
                    }
                    DownloadEvent::MirrorFailed { url, reason } => {
                        let _ = ch.send(PipelineEvent::MirrorSwitched {
                            failed_url: url,
                            reason,
                        });
                    }
                    DownloadEvent::Verified { sha256 } => {
                        verified_digest = sha256.clone();
                        let _ = ch.send(PipelineEvent::ChecksumVerified { sha256 });
                    }
                },
            )
            .await
            .map_err(|e| match e {
                gfl_download::DownloadError::Cancelled => BUILD_CANCELLED_MSG.to_string(),
                other => other.to_string(),
            })?;
            Ok((path, Some(verified_digest)))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn acquire_verified_togo_image(
    request: &BuildRequest,
    spec: &DistroSpec,
    cat: &RemoteCatalog,
    http_client: &reqwest::Client,
    iso_cache_dir: &Path,
    cancel_flag: &Arc<AtomicBool>,
    on_event: &Channel<PipelineEvent>,
) -> Result<(PathBuf, Option<String>), String> {
    ensure_not_cancelled(cancel_flag)?;
    match request.intent.output.iso_source.kind {
        IsoSourceKind::Local => {
            let raw = request
                .intent
                .output
                .iso_source
                .local_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    "Please select a local Linux To Go golden image (.raw.zst / .img.zst / .raw)."
                        .to_string()
                })?;
            let p = PathBuf::from(raw);
            if !p.exists() {
                return Err(format!(
                    "Local Linux To Go image not found: {}",
                    p.display()
                ));
            }
            if request.skip_local_checksum {
                return Ok((p, None));
            }
            // If `spec.togo` defines a pinned hash (or matching official filename), verify SHA-256;
            // for custom local `.raw.zst` builds built via `scripts/build-togo-image.sh`, compute
            // and pin the local SHA-256 so the elevated flasher verifies TOCTOU stream integrity!
            let expected_opt = match spec.togo.as_ref() {
                Some(tg) => {
                    if tg.sha256.is_some() {
                        tg.sha256.clone()
                    } else if p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case(&tg.filename))
                    {
                        let _ = on_event.send(PipelineEvent::ResolvingChecksum {
                            distro_id: spec.id.clone(),
                        });
                        resolve_expected_sha256(http_client, &togo_as_iso_spec(tg))
                            .await
                            .ok()
                    } else {
                        None
                    }
                }
                None => None,
            };
            ensure_not_cancelled(cancel_flag)?;
            let _ = on_event.send(PipelineEvent::VerifyingChecksum {
                path: p.to_string_lossy().into_owned(),
            });
            let p_hash = p.clone();
            let cancel_clone = cancel_flag.clone();
            let actual = tokio::task::spawn_blocking(move || {
                sha256_file_cancellable(&p_hash, Some(cancel_clone.as_ref()))
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| match e {
                gfl_download::DownloadError::Cancelled => BUILD_CANCELLED_MSG.to_string(),
                other => other.to_string(),
            })?;
            if let Some(expected) = expected_opt
                && !actual.eq_ignore_ascii_case(&expected)
            {
                return Err(format!(
                    "Linux To Go image SHA-256 mismatch (expected {expected}, got {actual}). Re-download the official golden image or explicitly allow custom image."
                ));
            }
            let _ = on_event.send(PipelineEvent::ChecksumVerified {
                sha256: actual.clone(),
            });
            Ok((p, Some(actual)))
        }
        IsoSourceKind::Download => {
            let tg = spec.togo.as_ref().ok_or_else(|| {
                format!(
                    "Distribution `{}` does not define an official `.raw.zst` Linux To Go golden image in the catalog; choose a local `.raw.zst` image built with `scripts/build-togo-image.sh`.",
                    spec.id
                )
            })?;
            let dl_spec = togo_as_iso_spec(tg);
            let _ = on_event.send(PipelineEvent::ResolvingChecksum {
                distro_id: spec.id.clone(),
            });
            let expected = resolve_expected_sha256(http_client, &dl_spec)
                .await
                .map_err(|e| e.to_string())?;
            ensure_not_cancelled(cancel_flag)?;
            let dest = iso_cache_dir.join(&tg.filename);

            let tags = region_tags(
                request.intent.localization.region_profile,
                &request.intent.localization.timezone,
            );
            let togo_pool = cat.pool(spec, &tg.pool).map_err(|e| e.to_string())?;
            let mirrors = rank_pool(
                http_client,
                &tg.pool,
                togo_pool,
                Some(&tg.relative_path),
                &tags,
                &ProbeConfig::default(),
            )
            .await
            .ordered_fallback_urls;
            ensure_not_cancelled(cancel_flag)?;

            let mut current_mirror = mirrors.first().cloned().unwrap_or_default();
            let ch = on_event.clone();
            let mut verified_digest = expected.clone();
            let path = download_iso_with_fallback_cancellable(
                http_client,
                &dl_spec,
                &mirrors,
                &dest,
                &expected,
                &DownloadOptions::default(),
                Some(cancel_flag.clone()),
                |ev| match ev {
                    DownloadEvent::MirrorStarted { url, resume_from } => {
                        current_mirror = url.clone();
                        let _ = ch.send(PipelineEvent::DownloadingIso {
                            mirror_url: url,
                            downloaded_bytes: resume_from,
                            total_bytes: tg.compressed_bytes,
                            speed_bps: None,
                            eta_secs: None,
                        });
                    }
                    DownloadEvent::Progress {
                        downloaded,
                        total,
                        speed_bps,
                        eta_secs,
                    } => {
                        let _ = ch.send(PipelineEvent::DownloadingIso {
                            mirror_url: current_mirror.clone(),
                            downloaded_bytes: downloaded,
                            total_bytes: total,
                            speed_bps,
                            eta_secs,
                        });
                    }
                    DownloadEvent::MirrorFailed { url, reason } => {
                        let _ = ch.send(PipelineEvent::MirrorSwitched {
                            failed_url: url,
                            reason,
                        });
                    }
                    DownloadEvent::Verified { sha256 } => {
                        verified_digest = sha256.clone();
                        let _ = ch.send(PipelineEvent::ChecksumVerified { sha256 });
                    }
                },
            )
            .await
            .map_err(|e| match e {
                gfl_download::DownloadError::Cancelled => BUILD_CANCELLED_MSG.to_string(),
                other => other.to_string(),
            })?;
            Ok((path, Some(verified_digest)))
        }
    }
}

async fn acquire_offline_cache_stage(
    intent: &UserIntent,
    cat: &RemoteCatalog,
    http_client: &reqwest::Client,
    offline_cache_root: &Path,
    cancel_flag: &Arc<AtomicBool>,
    on_event: &Channel<PipelineEvent>,
) -> Result<
    (
        Option<PathBuf>,
        BTreeMap<String, String>,
        Option<tempfile::TempDir>,
    ),
    String,
> {
    if !intent.output.bundle_offline_packages {
        return Ok((None, BTreeMap::new(), None));
    }
    if !intent_has_offline_bundle_targets(intent, cat).map_err(|e| e.to_string())? {
        return Ok((None, BTreeMap::new(), None));
    }
    let temp_guard = tempfile::Builder::new()
        .prefix("gfl-offline-stage-")
        .tempdir()
        .map_err(|e| format!("failed to allocate secure 0700 staging directory: {e}"))?;
    let stage_dir = temp_guard.path().to_path_buf();
    let ch = on_event.clone();
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let manifest = prefetch_offline_bundle(
        http_client,
        intent,
        cat,
        offline_cache_root,
        &stage_dir,
        Some(cancel_flag.as_ref()),
        |ev| match ev {
            OfflineCacheEvent::ResolvingFlathubIndex { mirror_url } => {
                let _ = ch.send(PipelineEvent::DownloadingOfflinePackages {
                    label: format!("Flathub OSTree index ({mirror_url})"),
                    item_index: 0,
                    item_total: 1,
                    downloaded_bytes: 0,
                    total_bytes: 0,
                });
            }
            OfflineCacheEvent::DownloadingAsset {
                label,
                item_index,
                item_total,
                bytes_done,
                bytes_total,
            } => {
                if bytes_done == bytes_total
                    || bytes_done == 0
                    || last_emit.elapsed() >= Duration::from_millis(120)
                {
                    let _ = ch.send(PipelineEvent::DownloadingOfflinePackages {
                        label,
                        item_index,
                        item_total,
                        downloaded_bytes: bytes_done,
                        total_bytes: bytes_total,
                    });
                    last_emit = Instant::now();
                }
            }
            OfflineCacheEvent::Completed { .. } => {}
        },
    )
    .await
    .map_err(|e| match e {
        gfl_download::DownloadError::Cancelled => BUILD_CANCELLED_MSG.to_string(),
        other => other.to_string(),
    })?;

    let pinned_direct_shas: BTreeMap<String, String> = manifest
        .direct_packages
        .into_iter()
        .map(|p| (p.app_id, p.sha256))
        .collect();
    Ok((Some(stage_dir), pinned_direct_shas, Some(temp_guard)))
}

#[tauri::command]
pub async fn execute_build(
    request: BuildRequest,
    on_event: Channel<PipelineEvent>,
    state: State<'_, AppState>,
) -> Result<BuildResult, String> {
    let _build_guard = state.build_lock.try_lock().map_err(|_| {
        "Another build or USB flashing task is already in progress. Please wait for it to finish."
            .to_string()
    })?;
    state.cancel_flag.store(false, Ordering::SeqCst);

    let http_client = client_for_proxy(&state.client, &request.intent.network.proxy)?;
    let cat = state.catalog.read().await.catalog.clone();
    let spec = cat
        .distro(&request.intent.target.distro_id)
        .map_err(|e| e.to_string())?
        .clone();

    let mode = request.intent.output.mode;

    // Fast pre-flight validation before any network download:
    if mode == OutputMode::LinuxToGo {
        let _ = generate_togo_seed_files(&request.intent, &spec, &cat, &BTreeMap::new())
            .map_err(|e| e.to_string())?;
        let _ = on_event.send(PipelineEvent::GeneratingPayload {
            adapter_id: format!("linux-togo ({})", spec.adapter),
        });
    } else {
        let initial_payload = generate_payload(&request.intent, &cat).map_err(|e| e.to_string())?;
        let _ = on_event.send(PipelineEvent::GeneratingPayload {
            adapter_id: initial_payload.adapter_id.clone(),
        });
    }
    ensure_not_cancelled(&state.cancel_flag)?;

    // 1. Tiny VM seed ISO (no base ISO or GFLCACHE download needed):
    if mode == OutputMode::VmSeed {
        let payload = generate_payload(&request.intent, &cat).map_err(|e| e.to_string())?;
        let out_path = PathBuf::from(
            request
                .output_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .ok_or_else(|| {
                    "Please choose an output file path for the VM Seed ISO.".to_string()
                })?,
        );
        let p_clone = payload.clone();
        let out_clone = out_path.clone();
        tokio::task::spawn_blocking(move || export_vm_seed_iso(&p_clone, &out_clone))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
        let result = BuildResult {
            mode,
            output_location: out_path.to_string_lossy().into_owned(),
            files_written: payload.vm_seed_files.len(),
            bytes_written: size,
            sha256_verified: None,
            usb_layout: None,
            summary: format!(
                "Exported {} VM seed ISO ({} files)",
                payload.vm_seed_label,
                payload.vm_seed_files.len()
            ),
        };
        let _ = on_event.send(PipelineEvent::Completed {
            result: result.clone(),
        });
        return Ok(result);
    }

    // 2. Ventoy Auto-Install Bundle:
    if mode == OutputMode::VentoyBundle {
        let out_dir = PathBuf::from(
            request
                .output_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .ok_or_else(|| {
                    "Please choose a target folder for the Ventoy bundle.".to_string()
                })?,
        );

        let mut custom_ventoy_image = request
            .ventoy_image_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(normalize_ventoy_image_path)
            .transpose()
            .map_err(|e| e.to_string())?;

        let mut copied_iso_bytes = 0u64;
        let mut verified_sha: Option<String> = None;
        if request.copy_iso_to_ventoy {
            let (iso_src, sha) = acquire_verified_iso(
                &request,
                &spec,
                &cat,
                &http_client,
                &state.iso_cache_dir,
                &state.cancel_flag,
                &on_event,
            )
            .await?;
            verified_sha = sha;
            let rel_target = custom_ventoy_image.clone().unwrap_or_else(|| {
                if out_dir.join(&spec.iso.filename).is_file() {
                    format!("/{}", spec.iso.filename)
                } else {
                    format!("/ISO/{}", spec.iso.filename)
                }
            });
            custom_ventoy_image = Some(rel_target.clone());
            let dest_iso = rel_target
                .trim_start_matches('/')
                .split('/')
                .fold(out_dir.clone(), |acc, comp| acc.join(comp));
            let display_name = rel_target.clone();
            let cancel_for_copy = state.cancel_flag.clone();
            let ch = on_event.clone();
            copied_iso_bytes = tokio::task::spawn_blocking(move || {
                let mut meter = ThroughputMeter::new();
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                copy_file_cancellable(&iso_src, &dest_iso, &cancel_for_copy, |done, total| {
                    if done == total || last_emit.elapsed() >= Duration::from_millis(120) {
                        let (speed_bps, eta_secs) = meter.sample(done, total);
                        let _ = ch.send(PipelineEvent::WritingFiles {
                            current_file: display_name.clone(),
                            bytes_done: done,
                            bytes_total: total,
                            speed_bps,
                            eta_secs,
                        });
                        last_emit = Instant::now();
                    }
                })
            })
            .await
            .map_err(|e| e.to_string())??;
        }

        let (ventoy_cache_dir, pinned_direct_shas, _ventoy_cache_guard) =
            acquire_offline_cache_stage(
                &request.intent,
                &cat,
                &http_client,
                &state.offline_cache_dir,
                &state.cancel_flag,
                &on_event,
            )
            .await?;
        let payload =
            generate_payload_with_pinned_hashes(&request.intent, &cat, &pinned_direct_shas)
                .map_err(|e| e.to_string())?;
        let p_clone = payload.clone();
        let out_clone = out_dir.clone();
        let img_override = custom_ventoy_image.clone();
        let replace_tpls = request.replace_ventoy_templates;
        let (written, cached_files, cached_bytes) =
            tokio::task::spawn_blocking(move || -> Result<_, gfl_usb::UsbError> {
                let w = export_ventoy_bundle_with_mode(
                    &p_clone,
                    &out_clone,
                    img_override.as_deref(),
                    replace_tpls,
                )?;
                let (cf, cb) = if let Some(ref cdir) = ventoy_cache_dir {
                    export_offline_cache_to_ventoy(cdir, &out_clone)?
                } else {
                    (0, 0)
                };
                Ok((w, cf, cb))
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let cfg_bytes: u64 = payload.ventoy_json.len() as u64
            + payload
                .ventoy_files
                .iter()
                .map(|f| f.contents.len() as u64)
                .sum::<u64>();
        let total_files = written.len() + cached_files + usize::from(copied_iso_bytes > 0);
        let summary = if copied_iso_bytes > 0 {
            format!(
                "Exported Ventoy auto-install bundle + official ISO ({} files)",
                total_files
            )
        } else {
            format!(
                "Exported Ventoy auto-install bundle ({} files)",
                total_files
            )
        };
        let result = BuildResult {
            mode,
            output_location: out_dir.to_string_lossy().into_owned(),
            files_written: total_files,
            bytes_written: cfg_bytes
                .saturating_add(copied_iso_bytes)
                .saturating_add(cached_bytes),
            sha256_verified: verified_sha,
            usb_layout: None,
            summary,
        };
        let _ = on_event.send(PipelineEvent::Completed {
            result: result.clone(),
        });
        return Ok(result);
    }

    // 3. Linux To Go Portable SSD Workstation (`.raw.zst` streaming + 4 Engineering Iron Laws):
    if mode == OutputMode::LinuxToGo {
        let disk_id = request
            .intent
            .output
            .target_disk_id
            .clone()
            .filter(|d| !d.trim().is_empty())
            .ok_or_else(|| "Please select a target USB 3.2 SSD / NVMe Portable SSD.".to_string())?;
        let allow_fixed = request.allow_fixed_usb;
        let expected_size = request.expected_disk_size;
        let expected_serial = request.expected_disk_serial.clone();

        // Iron Law 1 pre-flight BEFORE downloading multi-GiB image: verify disk identity & >= 32 GB
        // capacity + 5.0 MB/s 4K random-write qualification!
        let disk_for_check = disk_id.clone();
        let serial_for_check = expected_serial.clone();
        let (canonical_disk_id, pinned_size, pinned_serial) =
            tokio::task::spawn_blocking(move || -> Result<_, String> {
                let _ = normalize_disk_id(&disk_for_check).map_err(|e| e.to_string())?;
                let disks = native_disk_service()
                    .list_usb_disks(allow_fixed)
                    .map_err(|e| e.to_string())?;
                let found = disks
                    .iter()
                    .find(|d| disk_ids_match(&d.disk_id, &disk_for_check))
                    .ok_or_else(|| format!("USB drive `{disk_for_check}` not found"))?;
                verify_disk_identity(found, expected_size, serial_for_check.as_deref())
                    .map_err(|e| e.to_string())?;
                if found.size_bytes < MIN_LINUX_TO_GO_DISK_BYTES {
                    return Err(format!(
                        "Linux To Go requires a >= 32 GB USB SSD (selected drive `{}` is {:.1} GB).",
                        found.disk_id,
                        found.size_bytes as f64 / 1_000_000_000.0
                    ));
                }
                Ok((
                    found.disk_id.clone(),
                    Some(found.size_bytes),
                    serial_for_check.or_else(|| found.serial.clone()),
                ))
            })
            .await
            .map_err(|e| e.to_string())??;

        let cached_bench = {
            let guard = state.togo_benchmarks.lock().await;
            guard
                .get(&canonical_disk_id)
                .or_else(|| guard.get(&disk_id))
                .cloned()
        };
        let bench_report = match cached_bench {
            Some(rep) if Some(rep.size_bytes) == pinned_size => rep,
            _ => {
                let d_id = canonical_disk_id.clone();
                let p_ser = pinned_serial.clone();
                let fresh = tokio::task::spawn_blocking(move || {
                    benchmark_usb_privileged(&d_id, allow_fixed, pinned_size, p_ser.as_deref())
                })
                .await
                .map_err(|e| e.to_string())??;
                let mut guard = state.togo_benchmarks.lock().await;
                guard.insert(canonical_disk_id.clone(), fresh.clone());
                guard.insert(disk_id.clone(), fresh.clone());
                fresh
            }
        };
        if !bench_report.qualified_for_linux_to_go {
            return Err(bench_report.rejection_reason.unwrap_or_else(|| {
                format!(
                    "Target drive `{}` failed the Linux To Go 5.0 MB/s 4K random-write SSD qualification gate ({:.2} MB/s).",
                    canonical_disk_id, bench_report.random_4k_write_mbps
                )
            }));
        }

        let (togo_image_path, verified_sha) = acquire_verified_togo_image(
            &request,
            &spec,
            &cat,
            &http_client,
            &state.iso_cache_dir,
            &state.cancel_flag,
            &on_event,
        )
        .await?;
        ensure_not_cancelled(&state.cancel_flag)?;

        let (offline_stage_dir, pinned_direct_shas, _offline_stage_guard) =
            acquire_offline_cache_stage(
                &request.intent,
                &cat,
                &http_client,
                &state.offline_cache_dir,
                &state.cancel_flag,
                &on_event,
            )
            .await?;
        ensure_not_cancelled(&state.cancel_flag)?;

        let seed_files =
            generate_togo_seed_files(&request.intent, &spec, &cat, &pinned_direct_shas)
                .map_err(|e| e.to_string())?;

        {
            let img_for_pre = togo_image_path.clone();
            let seeds_for_pre = seed_files.clone();
            let stage_for_pre = offline_stage_dir.clone();
            let cancel_for_pre = Arc::clone(&state.cancel_flag);
            tokio::task::spawn_blocking(move || {
                gfl_usb::preflight_linux_togo_image(
                    &img_for_pre,
                    &seeds_for_pre,
                    &gfl_usb::ToGoWriteOptions {
                        offline_cache_dir: stage_for_pre,
                        ..gfl_usb::ToGoWriteOptions::default()
                    },
                    pinned_size,
                    Some(&cancel_for_pre),
                    &mut |_| {},
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        }
        ensure_not_cancelled(&state.cancel_flag)?;

        let _ = on_event.send(PipelineEvent::FormattingUsb {
            disk_id: canonical_disk_id.clone(),
        });

        let job = FlashToGoJob {
            disk_id: canonical_disk_id.clone(),
            image_path: togo_image_path,
            seed_files,
            allow_fixed_usb: allow_fixed,
            expected_size: pinned_size,
            expected_serial: pinned_serial,
            expected_compressed_sha256: verified_sha.clone(),
            offline_cache_dir: offline_stage_dir,
            expected_offline_direct_sha256: pinned_direct_shas,
        };
        let ch = on_event.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            let mut meter = ThroughputMeter::new();
            let mut last_emit = Instant::now() - Duration::from_secs(1);
            flash_togo_raw_privileged(job, &mut |wp| {
                if wp.bytes_done == wp.bytes_total
                    || last_emit.elapsed() >= Duration::from_millis(120)
                {
                    let (speed_bps, eta_secs) = meter.sample(wp.bytes_done, wp.bytes_total);
                    let _ = ch.send(PipelineEvent::WritingFiles {
                        current_file: wp.current,
                        bytes_done: wp.bytes_done,
                        bytes_total: wp.bytes_total,
                        speed_bps,
                        eta_secs,
                    });
                    last_emit = Instant::now();
                }
            })
        })
        .await
        .map_err(|e| e.to_string())??;

        let expanded_gib = outcome.report.expanded_root_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let summary = format!(
            "Streamed Linux To Go Portable SSD on {} ({:.1} GiB Btrfs rootfs + {} seed files, 4K {:.1} MB/s)",
            outcome.disk_id,
            expanded_gib,
            outcome.seed_files_written,
            bench_report.random_4k_write_mbps
        );
        let result = BuildResult {
            mode,
            output_location: format!("{} ({})", outcome.disk_id, TOGO_ROOT_LABEL),
            files_written: outcome.seed_files_written,
            bytes_written: outcome
                .report
                .raw_image_bytes
                .saturating_add(outcome.report.seed_partition_bytes)
                .saturating_add(outcome.report.cache_partition_bytes),
            sha256_verified: verified_sha,
            usb_layout: None,
            summary,
        };
        let _ = on_event.send(PipelineEvent::Completed {
            result: result.clone(),
        });
        return Ok(result);
    }

    // 4. Modes requiring a verified official ISO (`UsbUefi` and `VirtualUsbImage`):
    let (iso_path, verified_sha) = acquire_verified_iso(
        &request,
        &spec,
        &cat,
        &http_client,
        &state.iso_cache_dir,
        &state.cancel_flag,
        &on_event,
    )
    .await?;
    ensure_not_cancelled(&state.cancel_flag)?;
    let (offline_stage_dir, pinned_direct_shas, _offline_stage_guard) =
        acquire_offline_cache_stage(
            &request.intent,
            &cat,
            &http_client,
            &state.offline_cache_dir,
            &state.cancel_flag,
            &on_event,
        )
        .await?;
    ensure_not_cancelled(&state.cancel_flag)?;
    let payload = generate_payload_with_pinned_hashes(&request.intent, &cat, &pinned_direct_shas)
        .map_err(|e| e.to_string())?;

    match mode {
        OutputMode::VirtualUsbImage => {
            let out_img = PathBuf::from(
                request
                    .output_path
                    .as_deref()
                    .filter(|p| !p.trim().is_empty())
                    .ok_or_else(|| {
                        "Please choose an output .img path for the Virtual UEFI Image.".to_string()
                    })?,
            );
            let out_clone = out_img.clone();
            let iso_clone = iso_path.clone();
            let payload_clone = payload.clone();
            let stage_clone = offline_stage_dir.clone();
            let ch = on_event.clone();
            let report = tokio::task::spawn_blocking(move || -> Result<_, gfl_usb::UsbError> {
                preflight_iso(&iso_clone, &payload_clone, None)?;
                let mut meter = ThroughputMeter::new();
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                let rep = build_virtual_usb_with_cache(
                    &iso_clone,
                    &payload_clone,
                    &out_clone,
                    stage_clone.as_deref(),
                    &mut |wp| {
                        if wp.bytes_done == wp.bytes_total
                            || last_emit.elapsed() >= Duration::from_millis(120)
                        {
                            let (speed_bps, eta_secs) = meter.sample(wp.bytes_done, wp.bytes_total);
                            let _ = ch.send(PipelineEvent::WritingFiles {
                                current_file: wp.current,
                                bytes_done: wp.bytes_done,
                                bytes_total: wp.bytes_total,
                                speed_bps,
                                eta_secs,
                            });
                            last_emit = Instant::now();
                        }
                    },
                )?;
                let mut verify_f = std::fs::File::open(&out_clone)?;
                let verify_len = verify_f.metadata()?.len();
                let _ = verify_usb_image(&mut verify_f, verify_len)?;
                Ok(rep)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;

            let summary = match report.layout {
                UsbLayout::SingleFat32 => format!(
                    "Created & verified bootable GPT+FAT32 UEFI image ({} files)",
                    report.files_written
                ),
                UsbLayout::DualEspIso9660 => format!(
                    "Created & verified Dual-Partition (FAT32 ESP + ISO9660 >=4GiB) UEFI image ({} files)",
                    report.files_written
                ),
            };
            let result = BuildResult {
                mode,
                output_location: out_img.to_string_lossy().into_owned(),
                files_written: report.files_written,
                bytes_written: report.bytes_written,
                sha256_verified: verified_sha,
                usb_layout: Some(report.layout),
                summary,
            };
            let _ = on_event.send(PipelineEvent::Completed {
                result: result.clone(),
            });
            Ok(result)
        }
        OutputMode::UsbUefi => {
            let disk_id = request
                .intent
                .output
                .target_disk_id
                .clone()
                .filter(|d| !d.trim().is_empty())
                .ok_or_else(|| "Please select a target USB drive.".to_string())?;

            let allow_fixed = request.allow_fixed_usb;
            let expected_size = request.expected_disk_size;
            let expected_serial = request.expected_disk_serial.clone();

            let iso_for_preflight = iso_path.clone();
            let payload_for_preflight = payload.clone();
            let stage_for_preflight = offline_stage_dir.clone();
            let disk_for_preflight = disk_id.clone();
            let exp_serial_for_preflight = expected_serial.clone();
            let (pinned_size, pinned_serial) =
                tokio::task::spawn_blocking(move || -> Result<_, String> {
                    let _ = normalize_disk_id(&disk_for_preflight).map_err(|e| e.to_string())?;
                    let (pin_sz, pin_ser) = match native_disk_service().list_usb_disks(allow_fixed)
                    {
                        Ok(disks) => {
                            let found = disks
                                .iter()
                                .find(|d| disk_ids_match(&d.disk_id, &disk_for_preflight))
                                .ok_or_else(|| {
                                    format!("USB drive `{disk_for_preflight}` not found")
                                })?;
                            verify_disk_identity(
                                found,
                                expected_size,
                                exp_serial_for_preflight.as_deref(),
                            )
                            .map_err(|e| e.to_string())?;
                            (
                                Some(found.size_bytes),
                                exp_serial_for_preflight.or_else(|| found.serial.clone()),
                            )
                        }
                        Err(PlatformError::Unsupported(_)) => {
                            (expected_size, exp_serial_for_preflight)
                        }
                        Err(e) => return Err(e.to_string()),
                    };
                    gfl_usb::preflight_iso_with_options(
                        &iso_for_preflight,
                        &payload_for_preflight,
                        pin_sz,
                        &gfl_usb::UsbWriteOptions {
                            max_single_fat32_bytes: Some(MAX_WIN_FAT32_PART_BYTES),
                            force_layout: None,
                            iso9660_max_extent_bytes: None,
                            offline_cache_dir: stage_for_preflight,
                        },
                    )
                    .map_err(|e| e.to_string())?;
                    Ok((pin_sz, pin_ser))
                })
                .await
                .map_err(|e| e.to_string())??;

            ensure_not_cancelled(&state.cancel_flag)?;

            let _ = on_event.send(PipelineEvent::FormattingUsb {
                disk_id: disk_id.clone(),
            });

            let job = FlashUsbJob {
                disk_id: disk_id.clone(),
                iso_path,
                payload,
                allow_fixed_usb: allow_fixed,
                expected_size: pinned_size,
                expected_serial: pinned_serial,
                max_single_fat32_bytes: Some(MAX_WIN_FAT32_PART_BYTES),
                offline_cache_dir: offline_stage_dir,
                expected_iso_sha256: verified_sha.clone(),
                expected_offline_direct_sha256: pinned_direct_shas,
            };
            let ch = on_event.clone();
            let outcome = tokio::task::spawn_blocking(move || {
                let mut meter = ThroughputMeter::new();
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                flash_usb_raw_privileged(job, &mut |wp| {
                    if wp.bytes_done == wp.bytes_total
                        || last_emit.elapsed() >= Duration::from_millis(120)
                    {
                        let (speed_bps, eta_secs) = meter.sample(wp.bytes_done, wp.bytes_total);
                        let _ = ch.send(PipelineEvent::WritingFiles {
                            current_file: wp.current,
                            bytes_done: wp.bytes_done,
                            bytes_total: wp.bytes_total,
                            speed_bps,
                            eta_secs,
                        });
                        last_emit = Instant::now();
                    }
                })
            })
            .await
            .map_err(|e| e.to_string())??;

            let summary = match outcome.layout {
                UsbLayout::SingleFat32 => format!(
                    "Flashed & verified GPT+FAT32 UEFI USB on {} ({} files, {} verified)",
                    outcome.disk_id, outcome.files_written, outcome.verified_files_count
                ),
                UsbLayout::DualEspIso9660 => format!(
                    "Flashed & verified Dual-Partition (FAT32 ESP + ISO9660 >=4GiB) UEFI USB on {} ({} files, {} verified)",
                    outcome.disk_id, outcome.files_written, outcome.verified_files_count
                ),
            };
            let result = BuildResult {
                mode,
                output_location: format!("{} ({})", outcome.disk_id, VOLUME_LABEL),
                files_written: outcome.files_written,
                bytes_written: outcome.bytes_written,
                sha256_verified: verified_sha,
                usb_layout: Some(outcome.layout),
                summary,
            };
            let _ = on_event.send(PipelineEvent::Completed {
                result: result.clone(),
            });
            Ok(result)
        }
        OutputMode::VmSeed | OutputMode::VentoyBundle | OutputMode::LinuxToGo => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_catalog::bundled_catalog;
    use gfl_schema::{
        ExperienceConfig, IdentityConfig, IsoSource, LocalizationConfig, OutputConfig, SafetyMode,
        SoftwareSelection, TargetConfig,
    };

    #[test]
    fn cached_iso_filename_guard_allows_isos_and_togo_zst_and_blocks_traversal() {
        assert!(is_safe_cached_iso_filename(
            "ubuntu-26.04.1-desktop-amd64.iso"
        ));
        assert!(is_safe_cached_iso_filename(
            "Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso.part"
        ));
        assert!(is_safe_cached_iso_filename(
            "gfl-togo-ubuntu-26.04-amd64.raw.zst"
        ));
        assert!(is_safe_cached_iso_filename(
            "gfl-togo-fedora-kde-45-x86_64.raw.zst.part"
        ));
        assert!(!is_safe_cached_iso_filename("../ubuntu.iso"));
        assert!(!is_safe_cached_iso_filename("sub/ubuntu.iso"));
        assert!(!is_safe_cached_iso_filename(r"C:\ubuntu.iso"));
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
        let full = status
            .entries
            .iter()
            .find(|e| e.filename == *ub_file)
            .unwrap();
        assert!(!full.is_partial);
        assert_eq!(full.distro_id.as_deref(), Some(cat.distros[0].id.as_str()));

        let togo_hit = status
            .entries
            .iter()
            .find(|e| e.filename == *togo_file)
            .unwrap();
        assert!(!togo_hit.is_partial);
        assert_eq!(
            togo_hit.distro_id.as_deref(),
            Some(cat.distros[0].id.as_str())
        );

        let part = status
            .entries
            .iter()
            .find(|e| e.filename == fed_part)
            .unwrap();
        assert!(part.is_partial);
        assert_eq!(part.distro_id.as_deref(), Some(cat.distros[1].id.as_str()));
    }

    #[test]
    fn render_togo_preview_generates_gflseed_files_and_removable_efi_summary() {
        let cat = bundled_catalog();
        let spec = cat.distro("ubuntu-26.04-lts-desktop").unwrap();
        let intent = UserIntent {
            schema_version: 1,
            target: TargetConfig {
                distro_id: spec.id.clone(),
                safety_mode: SafetyMode::InteractiveStorage,
                include_live_entry: true,
            },
            identity: IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: hash_password_sha512("secret123").unwrap(),
                hostname: "alex-togo".into(),
                auto_login: true,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
            },
            localization: LocalizationConfig {
                locale: "en_US.UTF-8".into(),
                timezone: "UTC".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: RegionProfile::Global,
            },
            network: Default::default(),
            mirrors: Default::default(),
            experience: ExperienceConfig::default(),
            software: SoftwareSelection::default(),
            output: OutputConfig {
                mode: OutputMode::LinuxToGo,
                iso_source: IsoSource {
                    kind: IsoSourceKind::Download,
                    local_path: None,
                },
                target_disk_id: Some("PhysicalDrive2".into()),
                bundle_offline_packages: false,
            },
        };
        let preview = render_togo_preview(&intent, spec, &cat).unwrap();
        assert_eq!(preview.volume_label, "GFLSEED");
        assert_eq!(preview.primary_manifest_path, "gfl/togo/gfl.env");
        assert!(
            preview
                .overlay_paths
                .contains(&"gfl/togo/gfl.env".to_string())
        );
        assert!(
            preview
                .overlay_paths
                .contains(&"gfl/togo/gfl-togo-init.sh".to_string())
        );
        assert!(preview.grub_cfg_preview.contains("BOOTX64.EFI"));
        assert!(preview.primary_manifest_preview.contains("GFL_TOGO='1'"));
    }

    #[test]
    fn copy_file_cancellable_cleans_up_temp_file_on_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("source.iso");
        let dst = tmp.path().join("dest.iso");
        std::fs::write(&src, vec![0x55; 3 * 1024 * 1024]).unwrap();

        let cancel = AtomicBool::new(false);
        let err = copy_file_cancellable(&src, &dst, &cancel, |done, _| {
            if done >= 1024 * 1024 {
                cancel.store(true, Ordering::SeqCst);
            }
        })
        .unwrap_err();
        assert_eq!(err, BUILD_CANCELLED_MSG);
        assert!(!dst.exists());
        assert!(!tmp.path().join("dest.iso.gfl-copy.part").exists());
    }

    #[test]
    fn extract_startup_recipe_accepts_deep_link_open_url_flag_and_ignores_bogus_args() {
        let cat = bundled_catalog();
        let recipe = GflRecipe {
            schema_version: 1,
            name: Some("Pages Deep Link".into()),
            description: None,
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            include_live_entry: true,
            region_profile: RegionProfile::Global,
            experience: gfl_schema::ExperienceConfig::for_region(RegionProfile::Global),
            software: gfl_schema::SoftwareSelection {
                preset_ids: vec!["everyday".into()],
                curated_ids: Vec::new(),
                flatpak_ids: Vec::new(),
            },
        };
        let deep = recipe.to_deep_link().unwrap();

        let matched =
            extract_startup_recipe_from_args(["--some-flag", "--open-url", &deep], &cat).unwrap();
        assert_eq!(matched, recipe);

        let direct = extract_startup_recipe_from_args([&deep], &cat).unwrap();
        assert_eq!(direct, recipe);

        assert!(
            extract_startup_recipe_from_args(
                ["--open-url", "goforlinux://recipe?r=not_valid_b64!!"],
                &cat
            )
            .is_none()
        );
    }
}
