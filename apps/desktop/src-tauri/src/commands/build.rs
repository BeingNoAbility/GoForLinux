//! Thin streaming Tauri IPC build pipeline (`execute_build`, `cancel_build`) delegating core
//! download, offline staging, disk verification, Ventoy export, and virtual image creation to
//! `gfl-engine`, plus privileged OS elevation bridging via `elevate`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gfl_adapter::{
    generate_payload, generate_payload_with_pinned_hashes, generate_togo_seed_files,
};
use gfl_download::{DownloadEvent, OfflineCacheEvent};
use gfl_engine::download::{
    MediaAcquireEvent, MediaAcquireRequest, acquire_verified_iso_stream,
    acquire_verified_togo_image_stream,
};
use gfl_engine::offline::{OfflineCacheRequest, resolve_offline_cache};
use gfl_engine::usb::{
    build_virtual_usb_image_cancellable, copy_file_cancellable, resolve_and_verify_target_disk,
};
use gfl_engine::ventoy::export_ventoy_bundle_full;
use gfl_engine::{EngineError, MAX_WIN_FAT32_PART_BYTES};
use gfl_platform::{MIN_LINUX_TO_GO_DISK_BYTES, PlatformError, native_disk_service};
use gfl_schema::{OutputMode, UserIntent, VOLUME_LABEL};
use gfl_usb::{TOGO_ROOT_LABEL, UsbLayout, export_vm_seed_iso, normalize_ventoy_image_path};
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
    #[serde(default)]
    pub allow_slow_togo_override: bool,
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
        #[serde(skip_serializing_if = "Option::is_none")]
        bytes_done: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bytes_total: Option<u64>,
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

fn map_engine_err(err: EngineError) -> String {
    if err.is_cancelled() {
        BUILD_CANCELLED_MSG.to_string()
    } else {
        err.to_string()
    }
}

fn forward_media_event(
    ch: &Channel<PipelineEvent>,
    ev: MediaAcquireEvent,
    fallback_total_bytes: u64,
    current_mirror: &mut String,
) {
    match ev {
        MediaAcquireEvent::ResolvingChecksum { distro_id } => {
            let _ = ch.send(PipelineEvent::ResolvingChecksum { distro_id });
        }
        MediaAcquireEvent::VerifyingLocal { path } => {
            let _ = ch.send(PipelineEvent::VerifyingChecksum {
                path: path.to_string_lossy().into_owned(),
                bytes_done: None,
                bytes_total: None,
            });
        }
        MediaAcquireEvent::VerifyingLocalProgress {
            path,
            bytes_done,
            bytes_total,
        } => {
            let _ = ch.send(PipelineEvent::VerifyingChecksum {
                path: path.to_string_lossy().into_owned(),
                bytes_done: Some(bytes_done),
                bytes_total: Some(bytes_total),
            });
        }
        MediaAcquireEvent::Download(DownloadEvent::MirrorStarted { url, resume_from }) => {
            *current_mirror = url.clone();
            let _ = ch.send(PipelineEvent::DownloadingIso {
                mirror_url: url,
                downloaded_bytes: resume_from,
                total_bytes: fallback_total_bytes,
                speed_bps: None,
                eta_secs: None,
            });
        }
        MediaAcquireEvent::Download(DownloadEvent::Progress {
            downloaded,
            total,
            speed_bps,
            eta_secs,
        }) => {
            let _ = ch.send(PipelineEvent::DownloadingIso {
                mirror_url: current_mirror.clone(),
                downloaded_bytes: downloaded,
                total_bytes: total,
                speed_bps,
                eta_secs,
            });
        }
        MediaAcquireEvent::Download(DownloadEvent::MirrorFailed { url, reason }) => {
            let _ = ch.send(PipelineEvent::MirrorSwitched {
                failed_url: url,
                reason,
            });
        }
        MediaAcquireEvent::Download(DownloadEvent::Verified { sha256 }) => {
            let _ = ch.send(PipelineEvent::ChecksumVerified { sha256 });
        }
    }
}

fn make_offline_event_forwarder(ch: Channel<PipelineEvent>) -> impl FnMut(OfflineCacheEvent) {
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    move |ev| match ev {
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
    }
}

fn emit_verify_progress(
    ch: &Channel<PipelineEvent>,
    last_emit: &mut Instant,
    path: String,
    bytes_done: u64,
    bytes_total: u64,
) {
    if bytes_done == bytes_total || last_emit.elapsed() >= Duration::from_millis(120) {
        let _ = ch.send(PipelineEvent::VerifyingChecksum {
            path,
            bytes_done: Some(bytes_done),
            bytes_total: Some(bytes_total),
        });
        *last_emit = Instant::now();
    }
}

fn emit_write_progress(
    ch: &Channel<PipelineEvent>,
    meter: &mut ThroughputMeter,
    last_emit: &mut Instant,
    current_file: String,
    bytes_done: u64,
    bytes_total: u64,
) {
    if bytes_done == bytes_total || last_emit.elapsed() >= Duration::from_millis(120) {
        let (speed_bps, eta_secs) = meter.sample(bytes_done, bytes_total);
        let _ = ch.send(PipelineEvent::WritingFiles {
            current_file,
            bytes_done,
            bytes_total,
            speed_bps,
            eta_secs,
        });
        *last_emit = Instant::now();
    }
}

struct CancelOnDrop {
    flag: Arc<AtomicBool>,
    armed: bool,
}

impl CancelOnDrop {
    fn new(flag: Arc<AtomicBool>) -> Self {
        Self { flag, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.armed {
            self.flag.store(true, Ordering::SeqCst);
        }
    }
}

#[tauri::command]
pub async fn execute_build(
    request: BuildRequest,
    on_event: Channel<PipelineEvent>,
    state: State<'_, AppState>,
) -> Result<BuildResult, String> {
    let mut build_guard = Some(state.build_lock.clone().try_lock_owned().map_err(|_| {
        "Another build or USB flashing task is already in progress. Please wait for it to finish."
            .to_string()
    })?);
    state.cancel_flag.store(false, Ordering::SeqCst);
    let mut drop_guard = CancelOnDrop::new(Arc::clone(&state.cancel_flag));

    // Cheap upfront validation before touching network or disk (eliminates double payload builds).
    if let Err(errs) = request.intent.validate() {
        let msg = errs
            .into_iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(msg);
    }

    let http_client = client_for_proxy(&state.client, &request.intent.network.proxy)?;
    let cat = state.catalog.read().await.catalog.clone();
    let spec = cat
        .distro(&request.intent.target.distro_id)
        .map_err(|e| e.to_string())?
        .clone();
    let mode = request.intent.output.mode;
    ensure_not_cancelled(&state.cancel_flag)?;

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
        let payload = generate_payload(&request.intent, &cat).map_err(|e| e.to_string())?;
        let _ = on_event.send(PipelineEvent::GeneratingPayload {
            adapter_id: payload.adapter_id.clone(),
        });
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
        drop_guard.disarm();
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
            let mut mirror = String::new();
            let (iso_src, sha) = acquire_verified_iso_stream(
                &http_client,
                &MediaAcquireRequest {
                    cat: &cat,
                    spec: &spec,
                    iso_source: &request.intent.output.iso_source,
                    skip_local_checksum: request.skip_local_checksum,
                    iso_cache_dir: &state.iso_cache_dir,
                    region: request.intent.localization.region_profile,
                    timezone: &request.intent.localization.timezone,
                    preferred_mirrors: &request.intent.mirrors.iso,
                    use_mirrors: request.intent.mirrors.use_mirrors,
                    github_mirror: request.intent.network.github_mirror.as_deref(),
                    cancel: Some(Arc::clone(&state.cancel_flag)),
                },
                |ev| forward_media_event(&on_event, ev, spec.iso.size_bytes, &mut mirror),
            )
            .await
            .map_err(map_engine_err)?;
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
            let cancel_for_copy = Arc::clone(&state.cancel_flag);
            let ch = on_event.clone();
            copied_iso_bytes = tokio::task::spawn_blocking(move || {
                let mut meter = ThroughputMeter::new();
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                copy_file_cancellable(
                    &iso_src,
                    &dest_iso,
                    Some(cancel_for_copy.as_ref()),
                    |done, total| {
                        emit_write_progress(
                            &ch,
                            &mut meter,
                            &mut last_emit,
                            display_name.clone(),
                            done,
                            total,
                        );
                    },
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(map_engine_err)?;
        }

        let resolved_cache = resolve_offline_cache(
            &http_client,
            OfflineCacheRequest {
                intent: &request.intent,
                cat: &cat,
                cache_root: &state.offline_cache_dir,
                bundle_flag: false,
                explicit_dir: None,
                cancel: Some(state.cancel_flag.as_ref()),
            },
            make_offline_event_forwarder(on_event.clone()),
        )
        .await
        .map_err(map_engine_err)?;

        let payload = generate_payload_with_pinned_hashes(
            &request.intent,
            &cat,
            &resolved_cache.pinned_direct_shas,
        )
        .map_err(|e| e.to_string())?;
        let _ = on_event.send(PipelineEvent::GeneratingPayload {
            adapter_id: payload.adapter_id.clone(),
        });

        let p_clone = payload.clone();
        let out_clone = out_dir.clone();
        let img_override = custom_ventoy_image.clone();
        let replace_tpls = request.replace_ventoy_templates;
        let stage_dir = resolved_cache.stage_dir.clone();
        let export_summary = tokio::task::spawn_blocking(move || {
            export_ventoy_bundle_full(
                &p_clone,
                &out_clone,
                img_override.as_deref(),
                replace_tpls,
                stage_dir.as_deref(),
            )
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(map_engine_err)?;

        let cfg_bytes: u64 = payload.ventoy_json.len() as u64
            + payload
                .ventoy_files
                .iter()
                .map(|f| f.contents.len() as u64)
                .sum::<u64>();
        let total_files = export_summary.bundle_files_written.len()
            + export_summary.offline_cache_files_written
            + usize::from(copied_iso_bytes > 0);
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
                .saturating_add(export_summary.offline_cache_bytes_written),
            sha256_verified: verified_sha,
            usb_layout: None,
            summary,
        };
        let _ = on_event.send(PipelineEvent::Completed {
            result: result.clone(),
        });
        drop_guard.disarm();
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
        let target = tokio::task::spawn_blocking(move || {
            let svc = native_disk_service();
            resolve_and_verify_target_disk(
                svc.as_ref(),
                &disk_for_check,
                allow_fixed,
                expected_size,
                serial_for_check.as_deref(),
                Some(MIN_LINUX_TO_GO_DISK_BYTES),
            )
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(map_engine_err)?;

        let bench_key = BenchmarkCacheKey::new(
            target.disk_id.clone(),
            target.size_bytes,
            target.serial.as_deref(),
        );
        // Reuse a cached benchmark if it previously PASSED, OR if it failed the speed gate while
        // the user explicitly enabled `allow_slow_togo_override` (avoiding a duplicate UAC prompt).
        let cached_bench = state
            .togo_benchmarks
            .lock()
            .await
            .get(&bench_key)
            .filter(|rep| {
                rep.qualified_for_linux_to_go
                    || (request.allow_slow_togo_override && rep.passes_capacity_gate)
            })
            .cloned();
        let bench_report = match cached_bench {
            Some(rep) => rep,
            None => {
                let d_id = target.disk_id.clone();
                let p_ser = target.serial.clone();
                let p_sz = target.size_bytes;
                let fresh = tokio::task::spawn_blocking(move || {
                    benchmark_usb_privileged(&d_id, allow_fixed, Some(p_sz), p_ser.as_deref())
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
        ensure_not_cancelled(&state.cancel_flag)?;
        if !bench_report.passes_capacity_gate {
            return Err(bench_report.rejection_reason.unwrap_or_else(|| {
                format!(
                    "Target drive `{}` is below the 32 GB Linux To Go capacity minimum.",
                    target.disk_id
                )
            }));
        }
        if !bench_report.qualified_for_linux_to_go && !request.allow_slow_togo_override {
            return Err(bench_report.rejection_reason.unwrap_or_else(|| {
                format!(
                    "Target drive `{}` failed the Linux To Go 5.0 MB/s 4K random-write SSD qualification gate ({:.2} MB/s).",
                    target.disk_id, bench_report.random_4k_write_mbps
                )
            }));
        }

        let fallback_total = spec.togo.as_ref().map(|t| t.compressed_bytes).unwrap_or(0);
        let mut mirror = String::new();
        let (togo_image_path, verified_sha) = acquire_verified_togo_image_stream(
            &http_client,
            &MediaAcquireRequest {
                cat: &cat,
                spec: &spec,
                iso_source: &request.intent.output.iso_source,
                skip_local_checksum: request.skip_local_checksum,
                iso_cache_dir: &state.iso_cache_dir,
                region: request.intent.localization.region_profile,
                timezone: &request.intent.localization.timezone,
                preferred_mirrors: &[],
                use_mirrors: request.intent.mirrors.use_mirrors,
                github_mirror: request.intent.network.github_mirror.as_deref(),
                cancel: Some(Arc::clone(&state.cancel_flag)),
            },
            |ev| forward_media_event(&on_event, ev, fallback_total, &mut mirror),
        )
        .await
        .map_err(map_engine_err)?;
        ensure_not_cancelled(&state.cancel_flag)?;

        let resolved_cache = resolve_offline_cache(
            &http_client,
            OfflineCacheRequest {
                intent: &request.intent,
                cat: &cat,
                cache_root: &state.offline_cache_dir,
                bundle_flag: false,
                explicit_dir: None,
                cancel: Some(state.cancel_flag.as_ref()),
            },
            make_offline_event_forwarder(on_event.clone()),
        )
        .await
        .map_err(map_engine_err)?;
        ensure_not_cancelled(&state.cancel_flag)?;

        let seed_files = generate_togo_seed_files(
            &request.intent,
            &spec,
            &cat,
            &resolved_cache.pinned_direct_shas,
        )
        .map_err(|e| e.to_string())?;
        let _ = on_event.send(PipelineEvent::GeneratingPayload {
            adapter_id: format!("linux-togo ({})", spec.adapter),
        });

        {
            let img_for_pre = togo_image_path.clone();
            let seeds_for_pre = seed_files.clone();
            let stage_for_pre = resolved_cache.stage_dir.clone();
            let cancel_for_pre = Arc::clone(&state.cancel_flag);
            let target_sz = target.size_bytes;
            tokio::task::spawn_blocking(move || {
                gfl_usb::preflight_linux_togo_image(
                    &img_for_pre,
                    &seeds_for_pre,
                    &gfl_usb::ToGoWriteOptions {
                        offline_cache_dir: stage_for_pre,
                        ..gfl_usb::ToGoWriteOptions::default()
                    },
                    Some(target_sz),
                    Some(&cancel_for_pre),
                    &mut |_| {},
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        }
        ensure_not_cancelled(&state.cancel_flag)?;

        let job = FlashToGoJob {
            disk_id: target.disk_id.clone(),
            image_path: togo_image_path,
            seed_files,
            allow_fixed_usb: allow_fixed,
            expected_size: Some(target.size_bytes),
            expected_serial: target.serial,
            expected_compressed_sha256: verified_sha.clone(),
            offline_cache_dir: resolved_cache.stage_dir.clone(),
            expected_offline_direct_sha256: resolved_cache.pinned_direct_shas.clone(),
        };
        let disk_id_for_fmt = target.disk_id.clone();
        let ch = on_event.clone();
        let cancel_for_flash = Arc::clone(&state.cancel_flag);
        let flash_lock = build_guard.take();
        let outcome = tokio::task::spawn_blocking(move || {
            let _lock = flash_lock;
            let mut meter = ThroughputMeter::new();
            let mut last_emit = Instant::now() - Duration::from_secs(1);
            let mut last_verify_emit = Instant::now() - Duration::from_secs(1);
            let mut emitted_formatting = false;
            flash_togo_raw_privileged(job, Some(cancel_for_flash), &mut |hp| {
                let wp = hp.progress;
                if hp.is_verify {
                    emit_verify_progress(
                        &ch,
                        &mut last_verify_emit,
                        wp.current,
                        wp.bytes_done,
                        wp.bytes_total,
                    );
                } else {
                    if !emitted_formatting {
                        emitted_formatting = true;
                        let _ = ch.send(PipelineEvent::FormattingUsb {
                            disk_id: disk_id_for_fmt.clone(),
                        });
                    }
                    emit_write_progress(
                        &ch,
                        &mut meter,
                        &mut last_emit,
                        wp.current,
                        wp.bytes_done,
                        wp.bytes_total,
                    );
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
        drop_guard.disarm();
        return Ok(result);
    }

    let mut mirror = String::new();
    let (iso_path, verified_sha) = acquire_verified_iso_stream(
        &http_client,
        &MediaAcquireRequest {
            cat: &cat,
            spec: &spec,
            iso_source: &request.intent.output.iso_source,
            skip_local_checksum: request.skip_local_checksum,
            iso_cache_dir: &state.iso_cache_dir,
            region: request.intent.localization.region_profile,
            timezone: &request.intent.localization.timezone,
            preferred_mirrors: &request.intent.mirrors.iso,
            use_mirrors: request.intent.mirrors.use_mirrors,
            github_mirror: request.intent.network.github_mirror.as_deref(),
            cancel: Some(Arc::clone(&state.cancel_flag)),
        },
        |ev| forward_media_event(&on_event, ev, spec.iso.size_bytes, &mut mirror),
    )
    .await
    .map_err(map_engine_err)?;
    ensure_not_cancelled(&state.cancel_flag)?;

    let resolved_cache = resolve_offline_cache(
        &http_client,
        OfflineCacheRequest {
            intent: &request.intent,
            cat: &cat,
            cache_root: &state.offline_cache_dir,
            bundle_flag: false,
            explicit_dir: None,
            cancel: Some(state.cancel_flag.as_ref()),
        },
        make_offline_event_forwarder(on_event.clone()),
    )
    .await
    .map_err(map_engine_err)?;
    ensure_not_cancelled(&state.cancel_flag)?;

    let payload = generate_payload_with_pinned_hashes(
        &request.intent,
        &cat,
        &resolved_cache.pinned_direct_shas,
    )
    .map_err(|e| e.to_string())?;
    let _ = on_event.send(PipelineEvent::GeneratingPayload {
        adapter_id: payload.adapter_id.clone(),
    });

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
            let stage_clone = resolved_cache.stage_dir.clone();
            let cancel_for_img = Arc::clone(&state.cancel_flag);
            let ch = on_event.clone();
            let (report, _) = tokio::task::spawn_blocking(move || {
                let mut meter = ThroughputMeter::new();
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                build_virtual_usb_image_cancellable(
                    &iso_clone,
                    &payload_clone,
                    &out_clone,
                    stage_clone.as_deref(),
                    Some(cancel_for_img),
                    &mut |wp| {
                        emit_write_progress(
                            &ch,
                            &mut meter,
                            &mut last_emit,
                            wp.current,
                            wp.bytes_done,
                            wp.bytes_total,
                        );
                    },
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(map_engine_err)?;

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
            drop_guard.disarm();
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
            let stage_for_preflight = resolved_cache.stage_dir.clone();
            let disk_for_preflight = disk_id.clone();
            let exp_serial_for_preflight = expected_serial.clone();
            let (pinned_size, pinned_serial) =
                tokio::task::spawn_blocking(move || -> Result<_, String> {
                    let svc = native_disk_service();
                    let (pin_sz, pin_ser) = match resolve_and_verify_target_disk(
                        svc.as_ref(),
                        &disk_for_preflight,
                        allow_fixed,
                        expected_size,
                        exp_serial_for_preflight.as_deref(),
                        None,
                    ) {
                        Ok(t) => (Some(t.size_bytes), t.serial),
                        Err(EngineError::Platform(PlatformError::Unsupported(_))) => {
                            (expected_size, exp_serial_for_preflight)
                        }
                        Err(e) => return Err(map_engine_err(e)),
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
                            cancel: None,
                        },
                    )
                    .map_err(|e| e.to_string())?;
                    Ok((pin_sz, pin_ser))
                })
                .await
                .map_err(|e| e.to_string())??;

            ensure_not_cancelled(&state.cancel_flag)?;

            let job = FlashUsbJob {
                disk_id: disk_id.clone(),
                iso_path,
                payload: payload.for_usb_flash(),
                allow_fixed_usb: allow_fixed,
                expected_size: pinned_size,
                expected_serial: pinned_serial,
                max_single_fat32_bytes: Some(MAX_WIN_FAT32_PART_BYTES),
                offline_cache_dir: resolved_cache.stage_dir.clone(),
                expected_iso_sha256: verified_sha.clone(),
                expected_offline_direct_sha256: resolved_cache.pinned_direct_shas.clone(),
            };
            let disk_id_for_fmt = disk_id.clone();
            let ch = on_event.clone();
            let cancel_for_flash = Arc::clone(&state.cancel_flag);
            let flash_lock = build_guard.take();
            let outcome = tokio::task::spawn_blocking(move || {
                let _lock = flash_lock;
                let mut meter = ThroughputMeter::new();
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                let mut last_verify_emit = Instant::now() - Duration::from_secs(1);
                let mut emitted_formatting = false;
                flash_usb_raw_privileged(job, Some(cancel_for_flash), &mut |hp| {
                    let wp = hp.progress;
                    if hp.is_verify {
                        emit_verify_progress(
                            &ch,
                            &mut last_verify_emit,
                            wp.current,
                            wp.bytes_done,
                            wp.bytes_total,
                        );
                    } else {
                        if !emitted_formatting {
                            emitted_formatting = true;
                            let _ = ch.send(PipelineEvent::FormattingUsb {
                                disk_id: disk_id_for_fmt.clone(),
                            });
                        }
                        emit_write_progress(
                            &ch,
                            &mut meter,
                            &mut last_emit,
                            wp.current,
                            wp.bytes_done,
                            wp.bytes_total,
                        );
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
            drop_guard.disarm();
            Ok(result)
        }
        OutputMode::VmSeed | OutputMode::VentoyBundle | OutputMode::LinuxToGo => unreachable!(),
    }
}
