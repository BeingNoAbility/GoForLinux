//! Unified 3-OS pure-Rust USB flashing, Linux To Go SSD streaming, verification, atomic file
//! staging, and full-capacity restore.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gfl_platform::{
    DiskService, MIN_LINUX_TO_GO_DISK_BYTES, PlatformError, RestoredUsb, disk_ids_match,
    normalize_disk_id, verify_disk_identity,
};
use gfl_schema::{GeneratedPayload, OverlayFile};
use gfl_usb::{
    LinuxToGoWriteReport, MIN_TOGO_DISK_BYTES, ToGoDeviceGeometry, ToGoVerifyReport,
    ToGoWriteOptions, UsbVerifyReport, UsbWriteOptions, WriteProgress, WriteReport,
    build_virtual_usb_with_cache_cancellable, preflight_iso_with_options,
    preflight_linux_togo_image, restore_usb_device, verify_linux_togo_device,
    verify_linux_togo_standalone, verify_usb_image, verify_usb_image_aligned,
    write_linux_togo_device, write_usb_device_with_options,
};
use serde::{Deserialize, Serialize};

use crate::{EngineError, MAX_WIN_FAT32_PART_BYTES};

/// Verified physical USB target identity resolved from the host OS before preflight / elevation.
#[derive(Debug, Clone)]
pub struct ResolvedTargetDisk {
    pub disk_id: String,
    pub size_bytes: u64,
    pub serial: Option<String>,
}

/// Normalize `disk_id`, locate it in the live removable/USB disk list, verify its size & serial
/// against caller expectations, and optionally enforce a minimum capacity (e.g. 32 GB for To-Go).
pub fn resolve_and_verify_target_disk(
    svc: &dyn DiskService,
    disk_id: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
    min_bytes: Option<u64>,
) -> Result<ResolvedTargetDisk, EngineError> {
    let _ = normalize_disk_id(disk_id)?;
    let disks = svc.list_usb_disks(allow_fixed_usb)?;
    let found = disks
        .iter()
        .find(|d| disk_ids_match(&d.disk_id, disk_id))
        .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
    verify_disk_identity(found, expected_size, expected_serial)?;
    if let Some(min_sz) = min_bytes
        && found.size_bytes < min_sz
    {
        return Err(EngineError::Msg(format!(
            "Linux To Go requires a >= {:.0} GB USB SSD (selected drive `{}` is {:.1} GB).",
            min_sz as f64 / 1_000_000_000.0,
            found.disk_id,
            found.size_bytes as f64 / 1_000_000_000.0
        )));
    }
    Ok(ResolvedTargetDisk {
        disk_id: found.disk_id.clone(),
        size_bytes: found.size_bytes,
        serial: expected_serial
            .map(str::to_string)
            .or_else(|| found.serial.clone()),
    })
}

/// Atomically copy `src` to `dest` via a temporary `.gfl-copy.part` file, checking `cancel_flag`
/// at every 1 MiB chunk and removing the temporary file if cancelled or failed.
///
/// Returns `0` immediately (after firing `on_progress(total, total)`) if `dest` already exists
/// with the exact byte length of `src`.
pub fn copy_file_cancellable<F>(
    src: &Path,
    dest: &Path,
    cancel_flag: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<u64, EngineError>
where
    F: FnMut(u64, u64),
{
    if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
        return Err(EngineError::Cancelled);
    }
    let total = std::fs::metadata(src)
        .map_err(|e| EngineError::Msg(format!("cannot read source ISO `{}`: {e}", src.display())))?
        .len();
    if let Ok(dest_meta) = std::fs::metadata(dest)
        && dest_meta.is_file()
        && dest_meta.len() == total
    {
        // Verify exact SHA-256 parity before skipping so a corrupted equal-length destination
        // ISO on an existing Ventoy stick is always cleanly replaced.
        let src_sha = gfl_download::sha256_file_cancellable(src, cancel_flag)?;
        let dest_sha = gfl_download::sha256_file_cancellable(dest, cancel_flag)?;
        if src_sha.eq_ignore_ascii_case(&dest_sha) {
            on_progress(total, total);
            return Ok(0);
        }
    }
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let part = dest.with_file_name(format!(
        "{}.gfl-copy.part",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("linux.iso")
    ));
    let mut reader = std::fs::File::open(src)?;
    let mut writer = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&part)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut copied = 0u64;
    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
            drop(writer);
            let _ = std::fs::remove_file(&part);
            return Err(EngineError::Cancelled);
        }
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                drop(writer);
                let _ = std::fs::remove_file(&part);
                return Err(e.into());
            }
        };
        if n == 0 {
            break;
        }
        if let Err(e) = writer.write_all(&buf[..n]) {
            drop(writer);
            let _ = std::fs::remove_file(&part);
            return Err(e.into());
        }
        copied += n as u64;
        on_progress(copied, total);
    }
    if let Err(e) = writer.flush().and_then(|()| writer.sync_all()) {
        drop(writer);
        let _ = std::fs::remove_file(&part);
        return Err(e.into());
    }
    drop(writer);
    if let Err(e) = std::fs::rename(&part, dest) {
        let _ = std::fs::remove_file(&part);
        return Err(e.into());
    }
    Ok(copied)
}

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

/// Unified read-only verification report covering both GoForLinux UEFI installer USBs and
/// `Linux To Go` portable SSDs / `.img` files.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VerifiedMediaReport {
    InstallerUsb(UsbVerifyReport),
    LinuxToGo(ToGoVerifyReport),
}

fn combine_media_verify_error(
    installer_err: gfl_usb::UsbError,
    togo_err: gfl_usb::UsbError,
) -> EngineError {
    EngineError::Msg(format!(
        "failed UEFI installer verification ({installer_err}) and Linux To Go verification ({togo_err})"
    ))
}

fn verify_media_stream<T: Read + Seek>(
    reader: &mut T,
    len: u64,
    installer_align: usize,
    togo_align: usize,
) -> Result<VerifiedMediaReport, EngineError> {
    match verify_usb_image_aligned(reader, len, installer_align) {
        Ok(rep) => Ok(VerifiedMediaReport::InstallerUsb(rep)),
        Err(installer_err) => {
            reader.seek(SeekFrom::Start(0))?;
            match verify_linux_togo_standalone(reader, len, togo_align) {
                Ok(togo_rep) => Ok(VerifiedMediaReport::LinuxToGo(togo_rep)),
                Err(togo_err) => Err(combine_media_verify_error(installer_err, togo_err)),
            }
        }
    }
}

/// Verify a flashed GoForLinux UEFI installer USB OR a `Linux To Go` portable SSD / `.img` file.
pub fn verify_media_path_or_device(
    svc: &dyn DiskService,
    disk_or_img: &str,
    allow_fixed_usb: bool,
) -> Result<VerifiedMediaReport, EngineError> {
    let as_path = Path::new(disk_or_img);
    if let Ok(meta) = std::fs::metadata(as_path)
        && meta.is_file()
    {
        let mut f = std::fs::File::open(as_path)?;
        return verify_media_stream(&mut f, meta.len(), 4096, 512);
    }
    let mut raw = svc.open_raw_usb_readonly(disk_or_img, allow_fixed_usb, None, None)?;
    let res = verify_media_stream(
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        raw.sector_align,
    );
    raw.finish()?;
    res
}

/// Verify a flashed GoForLinux UEFI USB stick or `.img` file against GPT CRC-32s and
/// `/gfl/flash-manifest.json`.
///
/// Uses `open_raw_usb_readonly` + `verify_usb_image_aligned(..., raw.sector_align)` on raw physical
/// disks so read-only verification never dismounts or mutates the partition table.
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
    let mut raw = svc.open_raw_usb_readonly(disk_or_img, allow_fixed_usb, None, None)?;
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

/// Request payload for [`flash_usb_direct`] / [`flash_usb_direct_cancellable`].
pub struct UsbFlashSpec<'a> {
    pub disk_id: &'a str,
    pub iso: &'a Path,
    pub payload: &'a GeneratedPayload,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<&'a str>,
    pub offline_cache_dir: Option<PathBuf>,
    pub cancel: Option<Arc<AtomicBool>>,
}

/// Request payload for [`flash_togo_direct`].
pub struct ToGoFlashSpec<'a> {
    pub disk_id: &'a str,
    pub image_path: &'a Path,
    pub seed_files: &'a [OverlayFile],
    pub expected_compressed_sha256: Option<String>,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<&'a str>,
    pub offline_cache_dir: Option<PathBuf>,
    pub skip_speed_gate: bool,
    pub cancel: Option<&'a AtomicBool>,
}

/// Preflight, stream-flash, and post-flash verify a bootable UEFI installer USB drive.
pub fn flash_usb_direct<F>(
    svc: &dyn DiskService,
    spec: UsbFlashSpec<'_>,
    on_progress: &mut F,
) -> Result<FlashUsbReport, EngineError>
where
    F: FnMut(WriteProgress),
{
    flash_usb_direct_cancellable(svc, spec, on_progress)
}

pub fn flash_usb_direct_cancellable<F>(
    svc: &dyn DiskService,
    spec: UsbFlashSpec<'_>,
    on_progress: &mut F,
) -> Result<FlashUsbReport, EngineError>
where
    F: FnMut(WriteProgress),
{
    let UsbFlashSpec {
        disk_id,
        iso,
        payload,
        allow_fixed_usb,
        expected_size,
        expected_serial,
        offline_cache_dir,
        cancel,
    } = spec;
    let target = resolve_and_verify_target_disk(
        svc,
        disk_id,
        allow_fixed_usb,
        expected_size,
        expected_serial,
        None,
    )?;

    let opts = UsbWriteOptions {
        max_single_fat32_bytes: Some(MAX_WIN_FAT32_PART_BYTES),
        force_layout: None,
        iso9660_max_extent_bytes: None,
        offline_cache_dir,
        cancel,
    };
    preflight_iso_with_options(iso, payload, Some(target.size_bytes), &opts)?;

    let mut raw = svc.open_raw_usb_verified(
        &target.disk_id,
        allow_fixed_usb,
        Some(target.size_bytes),
        target.serial.as_deref(),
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
pub fn flash_togo_direct<F>(
    svc: &dyn DiskService,
    spec: ToGoFlashSpec<'_>,
    on_progress: &mut F,
) -> Result<FlashTogoReport, EngineError>
where
    F: FnMut(WriteProgress),
{
    let ToGoFlashSpec {
        disk_id,
        image_path,
        seed_files,
        expected_compressed_sha256,
        allow_fixed_usb,
        expected_size,
        expected_serial,
        offline_cache_dir,
        skip_speed_gate,
        cancel,
    } = spec;
    let target = resolve_and_verify_target_disk(
        svc,
        disk_id,
        allow_fixed_usb,
        expected_size,
        expected_serial,
        Some(MIN_LINUX_TO_GO_DISK_BYTES),
    )?;

    if !skip_speed_gate {
        let bench = svc.benchmark_usb_for_togo(
            &target.disk_id,
            allow_fixed_usb,
            Some(target.size_bytes),
            target.serial.as_deref(),
        )?;
        if !bench.qualified_for_linux_to_go {
            return Err(EngineError::Msg(bench.rejection_reason.unwrap_or_else(
                || {
                    format!(
                        "drive `{}` failed Linux To Go 5.0 MB/s 4K random-write gate ({:.2} MB/s)",
                        target.disk_id, bench.random_4k_write_mbps
                    )
                },
            )));
        }
    }

    let preflight_opts = ToGoWriteOptions {
        expected_compressed_sha256,
        offline_cache_dir: offline_cache_dir.clone(),
        ..ToGoWriteOptions::default()
    };
    preflight_linux_togo_image(
        image_path,
        seed_files,
        &preflight_opts,
        Some(target.size_bytes),
        cancel,
        &mut |_| {},
    )?;

    // Avoid redundant compressed SHA-256 rehash in same-process direct CLI write when preflight
    // just verified the exact image bytes immediately above.
    let write_opts = ToGoWriteOptions {
        expected_compressed_sha256: None,
        offline_cache_dir,
        ..ToGoWriteOptions::default()
    };

    let mut raw = svc.open_raw_usb_verified(
        &target.disk_id,
        allow_fixed_usb,
        Some(target.size_bytes),
        target.serial.as_deref(),
    )?;
    let canon_id = raw.disk_id.clone();
    let write = write_linux_togo_device(
        &mut raw.file,
        ToGoDeviceGeometry {
            disk_bytes: raw.size_bytes,
            sector_align: raw.sector_align,
        },
        image_path,
        seed_files,
        write_opts,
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

/// Build and immediately self-verify a rootless virtual UEFI USB `.img` file, with optional
/// cooperative cancellation checked at every write chunk boundary.
pub fn build_virtual_usb_image_cancellable(
    iso: &Path,
    payload: &GeneratedPayload,
    out: &Path,
    offline_cache_dir: Option<&Path>,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<(WriteReport, UsbVerifyReport), EngineError> {
    let report = build_virtual_usb_with_cache_cancellable(
        iso,
        payload,
        out,
        offline_cache_dir,
        cancel.clone(),
        on_progress,
    )?;
    if cancel.is_some_and(|f| f.load(Ordering::Relaxed)) {
        return Err(EngineError::Cancelled);
    }
    let mut vf = std::fs::File::open(out)?;
    let vlen = vf.metadata()?.len();
    let vrep = verify_usb_image(&mut vf, vlen)?;
    Ok((report, vrep))
}

/// Build and immediately self-verify a rootless virtual UEFI USB `.img` file.
pub fn build_virtual_usb_image(
    iso: &Path,
    payload: &GeneratedPayload,
    out: &Path,
    offline_cache_dir: Option<&Path>,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<(WriteReport, UsbVerifyReport), EngineError> {
    build_virtual_usb_image_cancellable(iso, payload, out, offline_cache_dir, None, on_progress)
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
        ToGoDeviceGeometry {
            disk_bytes: target_bytes,
            sector_align: 512,
        },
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

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_platform::{PhysicalDisk, PlatformError, RawUsbDevice, UsbSpeedBenchmarkReport};
    use std::sync::atomic::AtomicBool;

    struct ReadOnlySpyDiskService {
        readonly_called: AtomicBool,
    }

    impl DiskService for ReadOnlySpyDiskService {
        fn list_usb_disks(&self, _: bool) -> Result<Vec<PhysicalDisk>, PlatformError> {
            Ok(Vec::new())
        }

        fn open_raw_usb_verified(
            &self,
            _: &str,
            _: bool,
            _: Option<u64>,
            _: Option<&str>,
        ) -> Result<RawUsbDevice, PlatformError> {
            panic!("verify_usb_path_or_device MUST NEVER call destructive open_raw_usb_verified");
        }

        fn open_raw_usb_readonly(
            &self,
            disk_id: &str,
            _: bool,
            _: Option<u64>,
            _: Option<&str>,
        ) -> Result<RawUsbDevice, PlatformError> {
            self.readonly_called
                .store(true, std::sync::atomic::Ordering::SeqCst);
            Err(PlatformError::DiskNotFound(disk_id.to_string()))
        }

        fn benchmark_usb_for_togo(
            &self,
            disk_id: &str,
            _: bool,
            _: Option<u64>,
            _: Option<&str>,
        ) -> Result<UsbSpeedBenchmarkReport, PlatformError> {
            Err(PlatformError::DiskNotFound(disk_id.to_string()))
        }
    }

    #[test]
    fn verify_usb_uses_readonly_disk_opener_never_writable() {
        let spy = ReadOnlySpyDiskService {
            readonly_called: AtomicBool::new(false),
        };
        let err = verify_usb_path_or_device(&spy, "PhysicalDrive9", false).unwrap_err();
        assert!(matches!(err, EngineError::Platform(_)));
        assert!(
            spy.readonly_called
                .load(std::sync::atomic::Ordering::SeqCst)
        );
    }

    #[test]
    fn copy_file_cancellable_cleans_up_temp_file_on_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("source.iso");
        let dst = tmp.path().join("dest.iso");
        std::fs::write(&src, vec![0x55; 3 * 1024 * 1024]).unwrap();

        let cancel = AtomicBool::new(false);
        let err = copy_file_cancellable(&src, &dst, Some(&cancel), |done, _| {
            if done >= 1024 * 1024 {
                cancel.store(true, Ordering::SeqCst);
            }
        })
        .unwrap_err();
        assert!(err.is_cancelled());
        assert!(!dst.exists());
        assert!(!tmp.path().join("dest.iso.gfl-copy.part").exists());
    }

    #[test]
    fn verify_media_surfaces_togo_error_alongside_installer_error_for_corrupt_togo_img() {
        let tmp = tempfile::tempdir().unwrap();
        let img = tmp.path().join("corrupt-togo.img");

        // Build a minimal 8 MiB GPT image carrying Linux To Go partition markers (`GFLTOGOEFI` +
        // `GFLROOT`) with a zeroed/corrupt FAT32 ESP so BOTH UEFI installer verification and
        // Linux To Go verification fail for distinct reasons.
        let size_bytes: u64 = 8 * 1024 * 1024;
        let total_lbas = size_bytes / gfl_usb::gpt::LBA;
        let [p1, p2] = gfl_usb::gpt::dual_partitions(
            total_lbas,
            2 * 1024 * 1024,
            gfl_usb::gpt::EFI_SYSTEM,
            "GFLTOGOEFI",
            gfl_usb::gpt::LINUX_FILESYSTEM_DATA,
            gfl_usb::TOGO_ROOT_LABEL,
        )
        .unwrap();
        {
            let mut f = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .open(&img)
                .unwrap();
            f.set_len(size_bytes).unwrap();
            gfl_usb::gpt::write_gpt(&mut f, total_lbas, &[p1, p2], "corrupt-togo-test").unwrap();
        }

        let spy = ReadOnlySpyDiskService {
            readonly_called: AtomicBool::new(false),
        };
        let err = verify_media_path_or_device(&spy, img.to_str().unwrap(), false)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("failed UEFI installer verification"),
            "missing UEFI installer diagnostic: {err}"
        );
        assert!(
            err.contains("and Linux To Go verification"),
            "missing Linux To Go diagnostic wrapper: {err}"
        );
        assert!(
            err.contains("ESP") || err.contains("FAT32") || err.contains("BOOTX64"),
            "expected specific To-Go ESP verification failure reason, got: {err}"
        );

        // Also exercise the 4K-aligned stream path used for raw block devices directly.
        let mut f = std::fs::File::open(&img).unwrap();
        let aligned_err = verify_media_stream(&mut f, size_bytes, 4096, 4096)
            .unwrap_err()
            .to_string();
        assert!(
            aligned_err.contains("failed UEFI installer verification"),
            "{aligned_err}"
        );
        assert!(
            aligned_err.contains("and Linux To Go verification"),
            "{aligned_err}"
        );
        assert!(
            aligned_err.contains("ESP")
                || aligned_err.contains("FAT32")
                || aligned_err.contains("BOOTX64"),
            "{aligned_err}"
        );

        // Non-file disk ID routes through readonly raw opener (never destructive opener).
        let dev_err = verify_media_path_or_device(&spy, "PhysicalDrive9", false).unwrap_err();
        assert!(matches!(dev_err, EngineError::Platform(_)));
        assert!(spy.readonly_called.load(Ordering::SeqCst));
    }
}
