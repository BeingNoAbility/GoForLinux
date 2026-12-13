//! Unified 3-OS pure-Rust USB flashing, Linux To Go SSD streaming, verification, and full-capacity restore.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use gfl_platform::{
    DiskService, MIN_LINUX_TO_GO_DISK_BYTES, PlatformError, RestoredUsb, disk_ids_match,
    normalize_disk_id, verify_disk_identity,
};
use gfl_schema::{GeneratedPayload, OverlayFile};
use gfl_usb::{
    LinuxToGoWriteReport, MIN_TOGO_DISK_BYTES, ToGoWriteOptions, UsbVerifyReport, UsbWriteOptions,
    WriteProgress, WriteReport, build_virtual_usb_with_cache, preflight_iso_with_options,
    preflight_linux_togo_image, restore_usb_device, verify_linux_togo_device, verify_usb_image,
    verify_usb_image_aligned, write_linux_togo_device, write_usb_device_with_options,
};

use crate::{EngineError, MAX_WIN_FAT32_PART_BYTES};

/// Unified 3-OS pure-Rust USB full-capacity restoration (`FAT32` <= 32,000 MiB, MS-spec `exFAT` > 32,000 MiB).
///
/// Completely retires Windows `diskpart.exe` and writes identical GPT + Backup GPT + FAT32/exFAT
/// structures on Windows, Linux, and macOS via `gfl-platform` + `gfl-usb`.
pub fn restore_usb_full_capacity(
    svc: &dyn DiskService,
    disk_id: &str,
    label: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<RestoredUsb, EngineError> {
    let mut raw =
        svc.open_raw_usb_verified(disk_id, allow_fixed_usb, expected_size, expected_serial)?;
    let canon_id = raw.disk_id.clone();
    let size_bytes = raw.size_bytes;
    let rep = restore_usb_device(&mut raw.file, raw.size_bytes, raw.sector_align, label)?;
    raw.finish()?;
    let mount_root = svc.post_restore_mount(&canon_id, &rep.volume_label);
    Ok(RestoredUsb {
        disk_id: canon_id,
        mount_root,
        filesystem: rep.filesystem.to_string(),
        volume_label: rep.volume_label,
        size_bytes,
    })
}

/// Verify a flashed GoForLinux UEFI USB stick or `.img` file against GPT CRC-32s and
/// `/gfl/flash-manifest.json`.
///
/// Uses `verify_usb_image_aligned(..., raw.sector_align)` on raw physical disks so Windows
/// `FILE_FLAG_NO_BUFFERING` / 4K-sector handles never encounter unaligned read failures.
pub fn verify_usb_path_or_device(
    svc: &dyn DiskService,
    disk_or_img: &str,
    allow_fixed_usb: bool,
) -> Result<UsbVerifyReport, EngineError> {
    let as_path = Path::new(disk_or_img);
    if let Ok(meta) = std::fs::metadata(as_path)
        && meta.is_file()
    {
        let mut f = std::fs::File::open(as_path)?;
        return Ok(verify_usb_image(&mut f, meta.len())?);
    }
    let mut raw = svc.open_raw_usb_verified(disk_or_img, allow_fixed_usb, None, None)?;
    let rep = verify_usb_image_aligned(&mut raw.file, raw.size_bytes, raw.sector_align)?;
    raw.finish()?;
    Ok(rep)
}

#[derive(Debug, Clone)]
pub struct FlashUsbReport {
    pub disk_id: String,
    pub write: WriteReport,
    pub verified: UsbVerifyReport,
}

/// Preflight, stream-flash, and post-flash verify a bootable UEFI installer USB drive.
#[allow(clippy::too_many_arguments)]
pub fn flash_usb_direct<F>(
    svc: &dyn DiskService,
    disk_id: &str,
    iso: &Path,
    payload: &GeneratedPayload,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
    offline_cache_dir: Option<PathBuf>,
    on_progress: &mut F,
) -> Result<FlashUsbReport, EngineError>
where
    F: FnMut(WriteProgress),
{
    let _ = normalize_disk_id(disk_id)?;
    let disks = svc.list_usb_disks(allow_fixed_usb)?;
    let found = disks
        .iter()
        .find(|d| disk_ids_match(&d.disk_id, disk_id))
        .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
    verify_disk_identity(found, expected_size, expected_serial)?;

    let opts = UsbWriteOptions {
        max_single_fat32_bytes: Some(MAX_WIN_FAT32_PART_BYTES),
        force_layout: None,
        iso9660_max_extent_bytes: None,
        offline_cache_dir,
    };
    preflight_iso_with_options(iso, payload, Some(found.size_bytes), &opts)?;

    let pinned_serial = expected_serial.or(found.serial.as_deref());
    let mut raw = svc.open_raw_usb_verified(
        disk_id,
        allow_fixed_usb,
        Some(found.size_bytes),
        pinned_serial,
    )?;
    let canon_id = raw.disk_id.clone();
    let write = write_usb_device_with_options(
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        iso,
        payload,
        opts,
        on_progress,
    )?;
    let verified = verify_usb_image_aligned(&mut raw.file, raw.size_bytes, raw.sector_align)?;
    raw.finish()?;
    Ok(FlashUsbReport {
        disk_id: canon_id,
        write,
        verified,
    })
}

#[derive(Debug, Clone)]
pub struct FlashTogoReport {
    pub disk_id: String,
    pub write: LinuxToGoWriteReport,
}

/// Preflight, optionally benchmark, stream-flash, and verify a Linux To Go portable SSD.
#[allow(clippy::too_many_arguments)]
pub fn flash_togo_direct<F>(
    svc: &dyn DiskService,
    disk_id: &str,
    image_path: &Path,
    seed_files: &[OverlayFile],
    expected_compressed_sha256: Option<String>,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
    offline_cache_dir: Option<PathBuf>,
    skip_speed_gate: bool,
    cancel: Option<&AtomicBool>,
    on_progress: &mut F,
) -> Result<FlashTogoReport, EngineError>
where
    F: FnMut(WriteProgress),
{
    let _ = normalize_disk_id(disk_id)?;
    let disks = svc.list_usb_disks(allow_fixed_usb)?;
    let found = disks
        .iter()
        .find(|d| disk_ids_match(&d.disk_id, disk_id))
        .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
    verify_disk_identity(found, expected_size, expected_serial)?;
    if found.size_bytes < MIN_LINUX_TO_GO_DISK_BYTES {
        return Err(EngineError::Msg(format!(
            "Linux To Go requires a >= 32 GB USB SSD (selected drive `{}` is {:.1} GB)",
            found.disk_id,
            found.size_bytes as f64 / 1_000_000_000.0
        )));
    }

    let pinned_serial = expected_serial.or(found.serial.as_deref());
    if !skip_speed_gate {
        let bench = svc.benchmark_usb_for_togo(
            disk_id,
            allow_fixed_usb,
            Some(found.size_bytes),
            pinned_serial,
        )?;
        if !bench.qualified_for_linux_to_go {
            return Err(EngineError::Msg(bench.rejection_reason.unwrap_or_else(
                || {
                    format!(
                        "drive `{}` failed Linux To Go 5.0 MB/s 4K random-write gate ({:.2} MB/s)",
                        found.disk_id, bench.random_4k_write_mbps
                    )
                },
            )));
        }
    }

    let opts = ToGoWriteOptions {
        expected_compressed_sha256,
        offline_cache_dir,
        ..ToGoWriteOptions::default()
    };
    preflight_linux_togo_image(
        image_path,
        seed_files,
        &opts,
        Some(found.size_bytes),
        cancel,
        &mut |_| {},
    )?;

    let mut raw = svc.open_raw_usb_verified(
        disk_id,
        allow_fixed_usb,
        Some(found.size_bytes),
        pinned_serial,
    )?;
    let canon_id = raw.disk_id.clone();
    let write = write_linux_togo_device(
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        image_path,
        seed_files,
        opts,
        cancel,
        on_progress,
    )?;
    verify_linux_togo_device(
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        seed_files,
        write.has_offline_cache,
    )?;
    raw.finish()?;
    Ok(FlashTogoReport {
        disk_id: canon_id,
        write,
    })
}

/// Build and immediately self-verify a rootless virtual UEFI USB `.img` file.
pub fn build_virtual_usb_image(
    iso: &Path,
    payload: &GeneratedPayload,
    out: &Path,
    offline_cache_dir: Option<&Path>,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<(WriteReport, UsbVerifyReport), EngineError> {
    let report = build_virtual_usb_with_cache(iso, payload, out, offline_cache_dir, on_progress)?;
    let mut vf = std::fs::File::open(out)?;
    let vlen = vf.metadata()?.len();
    let vrep = verify_usb_image(&mut vf, vlen)?;
    Ok((report, vrep))
}

/// Build a rootless virtual Linux To Go GPT Portable SSD `.img` file.
pub fn build_virtual_togo_image(
    image: &Path,
    seed_files: &[OverlayFile],
    out: &Path,
    size_gib: u64,
    offline_cache_dir: Option<PathBuf>,
    cancel: Option<&AtomicBool>,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<LinuxToGoWriteReport, EngineError> {
    let target_bytes = (size_gib.saturating_mul(1024 * 1024 * 1024)).max(MIN_TOGO_DISK_BYTES);
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(out)?;
    file.set_len(target_bytes)?;
    let report = write_linux_togo_device(
        &file,
        target_bytes,
        512,
        image,
        seed_files,
        ToGoWriteOptions {
            min_target_bytes: MIN_TOGO_DISK_BYTES,
            offline_cache_dir,
            ..ToGoWriteOptions::default()
        },
        cancel,
        on_progress,
    )?;
    file.sync_all()?;
    Ok(report)
}
