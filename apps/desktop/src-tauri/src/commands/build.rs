//! Streaming build pipeline (`execute_build`, `cancel_build`) delegating to `gfl-engine` & `elevate`.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gfl_adapter::{
    generate_payload, generate_payload_with_pinned_hashes, generate_togo_seed_files,
};
use gfl_catalog::TRUSTED_CATALOG_PUBKEYS;
use gfl_download::{
    DownloadEvent, DownloadOptions, OfflineCacheEvent, download_iso_with_fallback_cancellable,
    intent_has_offline_bundle_targets, prefetch_offline_bundle, resolve_expected_sha256_verified,
    sha256_file_cancellable,
};
use gfl_engine::MAX_WIN_FAT32_PART_BYTES;
use gfl_engine::download::togo_as_iso_spec;
use gfl_mirror::{ProbeConfig, rank_pool};
use gfl_platform::{
    MIN_LINUX_TO_GO_DISK_BYTES, PlatformError, disk_ids_match, native_disk_service,
    normalize_disk_id, verify_disk_identity,
};
use gfl_schema::{
    DistroSpec, IsoSourceKind, OutputMode, RemoteCatalog, UserIntent, VOLUME_LABEL, region_tags,
};
use gfl_usb::{
    TOGO_ROOT_LABEL, UsbLayout, build_virtual_usb_with_cache, export_offline_cache_to_ventoy,
    export_ventoy_bundle_with_mode, export_vm_seed_iso, normalize_ventoy_image_path, preflight_iso,
    verify_usb_image,
};
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri::ipc::Channel;

use crate::commands::{
    BUILD_CANCELLED_MSG, ThroughputMeter, client_for_proxy, ensure_not_cancelled,
};
use crate::elevate::{
    FlashToGoJob, FlashUsbJob, benchmark_usb_privileged, flash_togo_raw_privileged,
    flash_usb_raw_privileged,
};
use crate::state::{AppState, BenchmarkCacheKey};

#[derive(Debug, Clone, Deserialize)]
pub struct BuildRequest {
    pub intent: UserIntent,
    #[serde(default)]
    pub output_path: Option<String>,
    #[serde(default)]
    pub allow_fixed_usb: bool,
    #[serde(default)]
    pub expected_disk_size: Option<u64>,
    #[serde(default)]
    pub expected_disk_serial: Option<String>,
    #[serde(default)]
    pub skip_local_checksum: bool,
    #[serde(default)]
    pub ventoy_image_path: Option<String>,
    #[serde(default)]
    pub copy_iso_to_ventoy: bool,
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

#[tauri::command]
pub fn cancel_build(state: State<'_, AppState>) -> bool {
    state.cancel_flag.store(true, Ordering::SeqCst);
    true
}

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
                let expected = resolve_expected_sha256_verified(
                    http_client,
                    &spec.iso,
                    TRUSTED_CATALOG_PUBKEYS,
                    false,
                )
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
            let expected = resolve_expected_sha256_verified(
                http_client,
                &spec.iso,
                TRUSTED_CATALOG_PUBKEYS,
                false,
            )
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
                    "Please select a local `.raw.zst` or `.raw` Linux To Go image.".to_string()
                })?;
            let p = PathBuf::from(raw);
            if !p.exists() {
                return Err(format!(
                    "Local Linux To Go image not found: {}",
                    p.display()
                ));
            }
            if let Some(tg) = spec.togo.as_ref().filter(|_| !request.skip_local_checksum) {
                let dl_spec = togo_as_iso_spec(tg);
                let _ = on_event.send(PipelineEvent::ResolvingChecksum {
                    distro_id: spec.id.clone(),
                });
                let expected = resolve_expected_sha256_verified(
                    http_client,
                    &dl_spec,
                    TRUSTED_CATALOG_PUBKEYS,
                    false,
                )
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
                        "Linux To Go image SHA-256 mismatch (expected {expected}, got {actual})."
                    ));
                }
                let _ = on_event.send(PipelineEvent::ChecksumVerified {
                    sha256: actual.clone(),
                });
                Ok((p, Some(actual)))
            } else {
                Ok((p, None))
            }
        }
        IsoSourceKind::Download => {
            let tg = spec.togo.as_ref().ok_or_else(|| {
                format!(
                    "Distribution `{}` does not publish an official Linux To Go golden image; choose a local `.raw.zst` file.",
                    spec.id
                )
            })?;
            let dl_spec = togo_as_iso_spec(tg);
            let _ = on_event.send(PipelineEvent::ResolvingChecksum {
                distro_id: spec.id.clone(),
            });
            let expected = resolve_expected_sha256_verified(
                http_client,
                &dl_spec,
                TRUSTED_CATALOG_PUBKEYS,
                false,
            )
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
                None,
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
            format!("Exported Ventoy auto-install bundle + official ISO ({total_files} files)")
        } else {
            format!("Exported Ventoy auto-install bundle ({total_files} files)")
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
                    found.size_bytes,
                    serial_for_check.or_else(|| found.serial.clone()),
                ))
            })
            .await
            .map_err(|e| e.to_string())??;

        let bench_key = BenchmarkCacheKey::new(
            canonical_disk_id.clone(),
            pinned_size,
            pinned_serial.as_deref(),
        );
        let cached_bench = state.togo_benchmarks.lock().await.get(&bench_key).cloned();
        let bench_report = match cached_bench {
            Some(rep) => rep,
            None => {
                let d_id = canonical_disk_id.clone();
                let p_ser = pinned_serial.clone();
                let fresh = tokio::task::spawn_blocking(move || {
                    benchmark_usb_privileged(
                        &d_id,
                        allow_fixed,
                        Some(pinned_size),
                        p_ser.as_deref(),
                    )
                })
                .await
                .map_err(|e| e.to_string())??;
                state
                    .togo_benchmarks
                    .lock()
                    .await
                    .insert(bench_key, fresh.clone());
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
                    Some(pinned_size),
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
            expected_size: Some(pinned_size),
            expected_serial: pinned_serial,
            expected_compressed_sha256: verified_sha.clone(),
            offline_cache_dir: offline_stage_dir,
            expected_offline_direct_sha256: pinned_direct_shas,
        };
        let ch = on_event.clone();
        let cancel_for_flash = Arc::clone(&state.cancel_flag);
        let outcome = tokio::task::spawn_blocking(move || {
            let mut meter = ThroughputMeter::new();
            let mut last_emit = Instant::now() - Duration::from_secs(1);
            flash_togo_raw_privileged(job, Some(cancel_for_flash), &mut |wp| {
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
            let cancel_for_flash = Arc::clone(&state.cancel_flag);
            let outcome = tokio::task::spawn_blocking(move || {
                let mut meter = ThroughputMeter::new();
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                flash_usb_raw_privileged(job, Some(cancel_for_flash), &mut |wp| {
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
}
