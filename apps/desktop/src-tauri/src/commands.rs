//! Typed Tauri v2 IPC commands exposing the GoForLinux core engine to the wizard UI.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gfl_adapter::generate_payload;
use gfl_adapter::grub::render_grub_cfg;
use gfl_catalog::flathub::{FlathubAppCard, FlathubClient};
use gfl_download::{
    DownloadEvent, DownloadOptions, download_iso_with_fallback, resolve_expected_sha256,
    sha256_file,
};
use gfl_mirror::{ProbeConfig, rank_pool};
use gfl_platform_win::{
    HostDefaults, HostPreflightReport, PhysicalDisk, PlatformError, RestoredUsb,
    native_disk_service, native_host_service, parse_disk_number, verify_disk_identity,
};
use gfl_schema::{
    GflRecipe, IsoSourceKind, MirrorSpeedReport, OutputMode, ProxyConfig, ProxyMode, RegionProfile,
    RemoteCatalog, UserIntent, VOLUME_LABEL, ValidationError, hash_password_sha512, region_tags,
};
use gfl_usb::{
    UsbLayout, analyze, build_virtual_usb, check_layout, export_ventoy_bundle, export_vm_seed_iso,
    preflight_iso, select_usb_layout,
};
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri::ipc::Channel;

use crate::elevate::{
    FlashUsbJob, flash_usb_raw_privileged, read_wifi_privileged, restore_usb_privileged,
};
use crate::state::AppState;

/// Maximum single FAT32 partition size (`32_000 MiB`) used for `UsbLayout::SingleFat32`.
const MAX_WIN_FAT32_PART_BYTES: u64 = 32_000 * 1024 * 1024;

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
    /// Skip SHA-256 verification for custom/modified local ISOs if user explicitly chose to.
    #[serde(default)]
    pub skip_local_checksum: bool,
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
    FormattingUsb {
        disk_id: String,
    },
    WritingFiles {
        current_file: String,
        bytes_done: u64,
        bytes_total: u64,
    },
    Completed {
        result: BuildResult,
    },
}

/// Build an HTTP client honoring an explicit `ProxyConfig` if `Manual` mode is active.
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
        supports_usb_flashing: cfg!(windows),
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
///
/// Intentionally validates only the secret-free [`GflRecipe`] (not `intent.validate()`), so the
/// wizard UI can pass a placeholder password hash when previewing or exporting recipes without
/// running 5,000-round SHA-512 hashing.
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

    // Probe all pools concurrently so the entire multi-pool speedtest completes in < 3s.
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

#[tauri::command]
pub async fn preview_payload(
    intent: UserIntent,
    state: State<'_, AppState>,
) -> Result<PayloadPreview, String> {
    let cat = state.catalog.read().await.catalog.clone();
    let payload = generate_payload(&intent, &cat).map_err(|e| e.to_string())?;
    let grub_cfg_preview = render_grub_cfg(&payload.boot_menu, None, None);
    // Prefer the first UTF-8 text manifest (skipping binary archives like `updates-safe.img`).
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

    let http_client = client_for_proxy(&state.client, &request.intent.network.proxy)?;
    let cat = state.catalog.read().await.catalog.clone();
    let spec = cat
        .distro(&request.intent.target.distro_id)
        .map_err(|e| e.to_string())?
        .clone();

    let payload = generate_payload(&request.intent, &cat).map_err(|e| e.to_string())?;
    let _ = on_event.send(PipelineEvent::GeneratingPayload {
        adapter_id: payload.adapter_id.clone(),
    });

    let mode = request.intent.output.mode;

    // Modes that do NOT require an ISO file (tiny VM seed ISO or Ventoy config bundle):
    if mode == OutputMode::VmSeed {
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
        let p_clone = payload.clone();
        let out_clone = out_dir.clone();
        let written =
            tokio::task::spawn_blocking(move || export_ventoy_bundle(&p_clone, &out_clone))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
        let bytes: u64 = payload.ventoy_json.len() as u64
            + payload
                .ventoy_files
                .iter()
                .map(|f| f.contents.len() as u64)
                .sum::<u64>();
        let result = BuildResult {
            mode,
            output_location: out_dir.to_string_lossy().into_owned(),
            files_written: written.len(),
            bytes_written: bytes,
            sha256_verified: None,
            usb_layout: None,
            summary: format!(
                "Exported Ventoy auto-install bundle ({} files)",
                written.len()
            ),
        };
        let _ = on_event.send(PipelineEvent::Completed {
            result: result.clone(),
        });
        return Ok(result);
    }

    // Modes requiring a verified official ISO (`UsbUefi` and `VirtualUsbImage`):
    let (iso_path, verified_sha): (PathBuf, Option<String>) = match request
        .intent
        .output
        .iso_source
        .kind
    {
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
                (p, None)
            } else {
                let _ = on_event.send(PipelineEvent::ResolvingChecksum {
                    distro_id: spec.id.clone(),
                });
                let expected = resolve_expected_sha256(&http_client, &spec.iso)
                    .await
                    .map_err(|e| e.to_string())?;
                let _ = on_event.send(PipelineEvent::VerifyingChecksum {
                    path: p.to_string_lossy().into_owned(),
                });
                let p_hash = p.clone();
                let actual = tokio::task::spawn_blocking(move || sha256_file(&p_hash))
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                if !actual.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "ISO SHA-256 mismatch (expected {expected}, got {actual}). Re-download the official ISO or explicitly bypass verification."
                    ));
                }
                let _ = on_event.send(PipelineEvent::ChecksumVerified {
                    sha256: actual.clone(),
                });
                (p, Some(actual))
            }
        }
        IsoSourceKind::Download => {
            let _ = on_event.send(PipelineEvent::ResolvingChecksum {
                distro_id: spec.id.clone(),
            });
            let expected = resolve_expected_sha256(&http_client, &spec.iso)
                .await
                .map_err(|e| e.to_string())?;
            let dest = state.iso_cache_dir.join(&spec.iso.filename);

            let mirrors = if !request.intent.mirrors.iso.is_empty() {
                request.intent.mirrors.iso.clone()
            } else {
                let tags = region_tags(
                    request.intent.localization.region_profile,
                    &request.intent.localization.timezone,
                );
                let iso_pool = cat
                    .pool(&spec, &spec.pools.iso)
                    .map_err(|e| e.to_string())?;
                rank_pool(
                    &http_client,
                    &spec.pools.iso,
                    iso_pool,
                    Some(&spec.iso.relative_path),
                    &tags,
                    &ProbeConfig::default(),
                )
                .await
                .ordered_fallback_urls
            };

            let mut current_mirror = mirrors.first().cloned().unwrap_or_default();
            let ch = on_event.clone();
            let mut verified_digest = expected.clone();
            let path = download_iso_with_fallback(
                &http_client,
                &spec.iso,
                &mirrors,
                &dest,
                &expected,
                &DownloadOptions::default(),
                |ev| match ev {
                    DownloadEvent::MirrorStarted { url, .. } => {
                        current_mirror = url.clone();
                        let _ = ch.send(PipelineEvent::DownloadingIso {
                            mirror_url: url,
                            downloaded_bytes: 0,
                            total_bytes: spec.iso.size_bytes,
                        });
                    }
                    DownloadEvent::Progress { downloaded, total } => {
                        let _ = ch.send(PipelineEvent::DownloadingIso {
                            mirror_url: current_mirror.clone(),
                            downloaded_bytes: downloaded,
                            total_bytes: total,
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
            .map_err(|e| e.to_string())?;
            (path, Some(verified_digest))
        }
    };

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
            let ch = on_event.clone();
            let report = tokio::task::spawn_blocking(move || {
                preflight_iso(&iso_clone, &payload_clone, None)?;
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                build_virtual_usb(&iso_clone, &payload_clone, &out_clone, &mut |wp| {
                    if wp.bytes_done == wp.bytes_total
                        || last_emit.elapsed() >= Duration::from_millis(120)
                    {
                        let _ = ch.send(PipelineEvent::WritingFiles {
                            current_file: wp.current,
                            bytes_done: wp.bytes_done,
                            bytes_total: wp.bytes_total,
                        });
                        last_emit = Instant::now();
                    }
                })
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;

            let summary = match report.layout {
                UsbLayout::SingleFat32 => format!(
                    "Created bootable GPT+FAT32 UEFI image ({} files)",
                    report.files_written
                ),
                UsbLayout::DualEspIso9660 => format!(
                    "Created bootable Dual-Partition (FAT32 ESP + ISO9660 >=4GiB) UEFI image ({} files)",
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

            // Pre-flight ISO layout, distro kernel/initrd match, and USB capacity BEFORE
            // triggering UAC or locking/wiping the physical USB drive!
            let iso_for_preflight = iso_path.clone();
            let payload_for_preflight = payload.clone();
            let disk_for_preflight = disk_id.clone();
            let exp_serial_for_preflight = expected_serial.clone();
            let (pinned_size, pinned_serial) =
                tokio::task::spawn_blocking(move || -> Result<_, String> {
                    let target_num =
                        parse_disk_number(&disk_for_preflight).map_err(|e| e.to_string())?;
                    let (a, _) = analyze(&iso_for_preflight).map_err(|e| e.to_string())?;
                    let planned_layout = select_usb_layout(&a).map_err(|e| e.to_string())?;
                    let effective_avail = |sz: u64| match planned_layout {
                        UsbLayout::SingleFat32 => sz.min(MAX_WIN_FAT32_PART_BYTES),
                        UsbLayout::DualEspIso9660 => sz,
                    };

                    let (avail_cap, pin_sz, pin_ser) =
                        match native_disk_service().list_usb_disks(allow_fixed) {
                            Ok(disks) => {
                                let found = disks
                                    .iter()
                                    .find(|d| d.disk_number == target_num)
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
                                    Some(effective_avail(found.size_bytes)),
                                    Some(found.size_bytes),
                                    exp_serial_for_preflight.or_else(|| found.serial.clone()),
                                )
                            }
                            Err(PlatformError::Unsupported(_)) => (
                                expected_size.map(effective_avail),
                                expected_size,
                                exp_serial_for_preflight,
                            ),
                            Err(e) => return Err(e.to_string()),
                        };
                    preflight_iso(&iso_for_preflight, &payload_for_preflight, avail_cap)
                        .map_err(|e| e.to_string())?;
                    Ok((pin_sz, pin_ser))
                })
                .await
                .map_err(|e| e.to_string())??;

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
            };
            let ch = on_event.clone();
            let outcome = tokio::task::spawn_blocking(move || {
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                flash_usb_raw_privileged(job, &mut |wp| {
                    if wp.bytes_done == wp.bytes_total
                        || last_emit.elapsed() >= Duration::from_millis(120)
                    {
                        let _ = ch.send(PipelineEvent::WritingFiles {
                            current_file: wp.current,
                            bytes_done: wp.bytes_done,
                            bytes_total: wp.bytes_total,
                        });
                        last_emit = Instant::now();
                    }
                })
            })
            .await
            .map_err(|e| e.to_string())??;

            let summary = match outcome.layout {
                UsbLayout::SingleFat32 => format!(
                    "Flashed bootable GPT+FAT32 UEFI USB on {} ({} files)",
                    outcome.disk_id, outcome.files_written
                ),
                UsbLayout::DualEspIso9660 => format!(
                    "Flashed bootable Dual-Partition (FAT32 ESP + ISO9660 >=4GiB) UEFI USB on {} ({} files)",
                    outcome.disk_id, outcome.files_written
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
        OutputMode::VmSeed | OutputMode::VentoyBundle => unreachable!(),
    }
}
