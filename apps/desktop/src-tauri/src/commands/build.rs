//! Thin streaming Tauri IPC build pipeline (`execute_build`, `cancel_build`) delegating core
//! download, offline staging, disk verification, and virtual image creation to `gfl-engine`,
//! plus privileged OS elevation bridging via `elevate`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gfl_adapter::{PayloadGenOptions, generate_payload_with_options};
use gfl_download::{DownloadEvent, OfflineCacheEvent};
use gfl_engine::EngineError;
use gfl_engine::download::{
    EfiAcquireRequest, MediaAcquireEvent, MediaAcquireRequest, acquire_paired_ubuntu_efi_binaries,
    acquire_verified_iso_stream,
};
use gfl_engine::offline::{OfflineCacheRequest, resolve_offline_cache};
use gfl_engine::usb::{build_virtual_usb_image_cancellable, resolve_and_verify_target_disk};
use gfl_platform::{PlatformError, native_disk_service};
use gfl_schema::{OutputMode, SEED_VOLUME_LABEL, UserIntent};
use gfl_usb::{UsbLayout, UsbWriteOptions, export_vm_seed_iso};
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri::ipc::Channel;
use zeroize::Zeroize;

use crate::commands::{
    BUILD_CANCELLED_MSG, ThroughputMeter, client_for_proxy, ensure_not_cancelled,
};
use crate::elevate::{
    FlashRawIsoJob, FlashUsbJob, flash_raw_iso_privileged, flash_usb_raw_privileged,
};
use crate::state::AppState;

#[derive(Clone, Deserialize)]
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
    /// Optional user-supplied 64-hex SHA-256 digest for Tier-2 Raw ISO Pass-Through verification.
    #[serde(default)]
    pub expected_iso_sha256: Option<String>,
    /// Optional login passphrase kept strictly in RAM to seal Wi-Fi/proxy credentials into
    /// `secrets.age` (`GFLSEC01`: Argon2id 64 MiB + ChaCha20-Poly1305) — NEVER logged or saved.
    #[serde(default)]
    pub secrets_passphrase: Option<String>,
}

impl fmt::Debug for BuildRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuildRequest")
            .field("intent", &self.intent.redacted())
            .field("output_path", &self.output_path)
            .field("allow_fixed_usb", &self.allow_fixed_usb)
            .field("expected_disk_size", &self.expected_disk_size)
            .field("expected_disk_serial", &self.expected_disk_serial)
            .field("skip_local_checksum", &self.skip_local_checksum)
            .field("expected_iso_sha256", &self.expected_iso_sha256)
            .field(
                "secrets_passphrase",
                &self.secrets_passphrase.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

impl Drop for BuildRequest {
    fn drop(&mut self) {
        if let Some(ref mut pass) = self.secrets_passphrase {
            pass.zeroize();
        }
        if let Some(ref mut wifi) = self.intent.network.wifi
            && let Some(ref mut psk) = wifi.psk
        {
            psk.zeroize();
        }
        if let Some(ref mut url) = self.intent.network.proxy.http_url {
            url.zeroize();
        }
        if let Some(ref mut url) = self.intent.network.proxy.https_url {
            url.zeroize();
        }
    }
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
        crate::logging::redact_secrets(&err.to_string())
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

    let mode = request.intent.output.mode;

    // For Tier-2 Raw ISO Pass-Through, skip full UserIntent identity/account validation since no
    // pre-configuration payload is injected.
    if mode != OutputMode::RawIsoPassThrough
        && let Err(errs) = request.intent.validate()
    {
        let msg = errs
            .into_iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(msg);
    }

    let http_client = client_for_proxy(&state.client, &request.intent.network.proxy)?;
    let cat = state.catalog.read().await.catalog.clone();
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
        let payload = generate_payload_with_options(
            &request.intent,
            &cat,
            &PayloadGenOptions {
                secrets_passphrase: request.secrets_passphrase.as_deref(),
                vault_sha256: BTreeMap::new(),
                l2g_seed_override: None,
            },
        )
        .map_err(|e| e.to_string())?;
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

    if mode == OutputMode::RawIsoPassThrough {
        let disk_id = request
            .intent
            .output
            .target_disk_id
            .clone()
            .filter(|d| !d.trim().is_empty())
            .ok_or_else(|| "Please select a target USB drive.".to_string())?;
        let raw_iso = request
            .intent
            .output
            .iso_source
            .local_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .ok_or_else(|| {
                "Please choose a local ISO file for Raw ISO Pass-Through.".to_string()
            })?;
        let iso_path = PathBuf::from(raw_iso);
        if !iso_path.is_file() {
            return Err(format!("Local ISO file not found: {}", iso_path.display()));
        }

        let allow_fixed = request.allow_fixed_usb;
        let expected_size = request.expected_disk_size;
        let expected_serial = request.expected_disk_serial.clone();
        let disk_for_pre = disk_id.clone();
        let serial_for_pre = expected_serial.clone();
        let (pinned_size, pinned_serial) =
            tokio::task::spawn_blocking(move || -> Result<_, String> {
                let svc = native_disk_service();
                match resolve_and_verify_target_disk(
                    svc.as_ref(),
                    &disk_for_pre,
                    allow_fixed,
                    expected_size,
                    serial_for_pre.as_deref(),
                ) {
                    Ok(t) => Ok((Some(t.size_bytes), t.serial)),
                    Err(EngineError::Platform(PlatformError::Unsupported(_))) => {
                        Ok((expected_size, serial_for_pre))
                    }
                    Err(e) => Err(map_engine_err(e)),
                }
            })
            .await
            .map_err(|e| e.to_string())??;
        ensure_not_cancelled(&state.cancel_flag)?;

        let expected_iso_sha256 = match request
            .expected_iso_sha256
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => {
                let norm = raw.to_ascii_lowercase();
                if norm.len() != 64 || !norm.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(
                        "Expected SHA-256 must be a valid 64-character hexadecimal string."
                            .to_string(),
                    );
                }
                Some(norm)
            }
            None => None,
        };

        let job = FlashRawIsoJob {
            disk_id: disk_id.clone(),
            iso_path,
            allow_fixed_usb: allow_fixed,
            expected_size: pinned_size,
            expected_serial: pinned_serial,
            expected_iso_sha256,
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
            let _ = ch.send(PipelineEvent::FormattingUsb {
                disk_id: disk_id_for_fmt.clone(),
            });
            flash_raw_iso_privileged(job, Some(cancel_for_flash), &mut |hp| {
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

        let result = BuildResult {
            mode,
            output_location: outcome.disk_id.clone(),
            files_written: 1,
            bytes_written: outcome.bytes_written,
            sha256_verified: Some(outcome.iso_sha256.clone()),
            usb_layout: Some(UsbLayout::RawIsoPassThrough),
            summary: format!(
                "Flashed & SHA-256 verified Raw ISO Pass-Through onto {} ({:.2} GiB)",
                outcome.disk_id,
                outcome.bytes_written as f64 / (1024.0 * 1024.0 * 1024.0)
            ),
        };
        let _ = on_event.send(PipelineEvent::Completed {
            result: result.clone(),
        });
        drop_guard.disarm();
        return Ok(result);
    }

    let spec = cat
        .distro(&request.intent.target.distro_id)
        .map_err(|e| e.to_string())?
        .clone();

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
            iso_path: Some(&iso_path),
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

    let vault_sha256 = resolved_cache
        .manifest
        .as_ref()
        .map(|m| m.vault_sha256.clone())
        .unwrap_or_default();
    let payload = generate_payload_with_options(
        &request.intent,
        &cat,
        &PayloadGenOptions {
            secrets_passphrase: request.secrets_passphrase.as_deref(),
            vault_sha256,
            l2g_seed_override: None,
        },
    )
    .map_err(|e| e.to_string())?;
    let _ = on_event.send(PipelineEvent::GeneratingPayload {
        adapter_id: payload.adapter_id.clone(),
    });

    // Mandatory GPG-verified paired same-repo Ubuntu 26.04 APT `shim-signed` +
    // `grub-efi-amd64-signed` binaries (cached under `state.iso_cache_dir/efi-boot/`).
    // Never silently fall back to the ISO's CD-ROM-prefix `grubx64.efi` (`U-02`).
    let paired_efi = acquire_paired_ubuntu_efi_binaries(
        &http_client,
        &EfiAcquireRequest {
            cat: &cat,
            spec: &spec,
            cache_dir: Some(&state.iso_cache_dir),
            region: request.intent.localization.region_profile,
            timezone: &request.intent.localization.timezone,
            preferred_pkg_mirrors: &request.intent.mirrors.pkg,
            use_mirrors: request.intent.mirrors.use_mirrors,
        },
    )
    .await
    .map_err(map_engine_err)?;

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
            let efi_clone = Some(paired_efi.clone());
            let cancel_for_img = Arc::clone(&state.cancel_flag);
            let ch = on_event.clone();
            let (report, _) = tokio::task::spawn_blocking(move || {
                let mut meter = ThroughputMeter::new();
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                build_virtual_usb_image_cancellable(
                    &iso_clone,
                    &payload_clone,
                    &out_clone,
                    efi_clone,
                    stage_clone,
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

            let result = BuildResult {
                mode,
                output_location: out_img.to_string_lossy().into_owned(),
                files_written: report.files_written,
                bytes_written: report.bytes_written,
                sha256_verified: verified_sha.or(Some(report.iso_sha256)),
                usb_layout: Some(report.layout),
                summary: format!(
                    "Created & verified GPT 3-Partition UEFI image ({} files)",
                    report.files_written
                ),
            };
            let _ = on_event.send(PipelineEvent::Completed {
                result: result.clone(),
            });
            drop_guard.disarm();
            Ok(result)
        }
        OutputMode::UsbUefi | OutputMode::LinuxToGo => {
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
            let payload_for_preflight = payload.for_usb_flash();
            let stage_for_preflight = resolved_cache.stage_dir.clone();
            let efi_for_preflight = Some(paired_efi.clone());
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
                    ) {
                        Ok(t) => (Some(t.size_bytes), t.serial),
                        Err(EngineError::Platform(PlatformError::Unsupported(_))) => {
                            (expected_size, exp_serial_for_preflight)
                        }
                        Err(e) => return Err(map_engine_err(e)),
                    };
                    gfl_usb::preflight_usb_iso(
                        &iso_for_preflight,
                        &payload_for_preflight,
                        pin_sz,
                        &UsbWriteOptions {
                            efi_binaries: efi_for_preflight,
                            offline_cache_dir: stage_for_preflight,
                            cancel: None,
                            ..Default::default()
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
                efi_binaries: Some(paired_efi),
                offline_cache_dir: resolved_cache.stage_dir.clone(),
                expected_iso_sha256: verified_sha.clone(),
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
                let _ = ch.send(PipelineEvent::FormattingUsb {
                    disk_id: disk_id_for_fmt.clone(),
                });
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

            let summary = if outcome.layout == UsbLayout::Gpt4LinuxToGo {
                format!(
                    "Flashed & verified Portable Linux To Go (GPT-4) SSD on {} ({} files, {} verified)",
                    outcome.disk_id, outcome.files_written, outcome.verified_files_count
                )
            } else {
                format!(
                    "Flashed & verified GPT 3-Partition UEFI USB on {} ({} files, {} verified)",
                    outcome.disk_id, outcome.files_written, outcome.verified_files_count
                )
            };
            let result = BuildResult {
                mode,
                output_location: format!("{} ({})", outcome.disk_id, SEED_VOLUME_LABEL),
                files_written: outcome.files_written,
                bytes_written: outcome.bytes_written,
                sha256_verified: verified_sha.or(Some(outcome.iso_sha256)),
                usb_layout: Some(outcome.layout),
                summary,
            };
            let _ = on_event.send(PipelineEvent::Completed {
                result: result.clone(),
            });
            drop_guard.disarm();
            Ok(result)
        }
        OutputMode::VmSeed | OutputMode::RawIsoPassThrough => unreachable!(),
    }
}
