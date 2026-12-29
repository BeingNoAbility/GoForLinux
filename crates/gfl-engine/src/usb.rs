//! Unified 3-OS pure-Rust GPT 3-Partition USB flashing, Tier-2 Raw ISO Pass-Through,
//! verification, and full-capacity FAT32/exFAT restore.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gfl_platform::{
    DiskService, PlatformError, RestoredUsb, disk_ids_match, normalize_disk_id,
    verify_disk_identity,
};
use gfl_schema::GeneratedPayload;
use gfl_usb::{
    EfiBootBinaries, UsbVerifyReport, UsbWriteOptions, WriteProgress, WriteReport,
    build_virtual_usb_with_options, open_regular_file_nofollow, restore_usb_device,
    verify_raw_iso_device_cancellable, verify_usb_image, verify_usb_image_aligned,
    verify_usb_image_aligned_cancellable, write_raw_iso_passthrough, write_usb_device,
};

use crate::EngineError;

#[derive(Debug, Clone)]
pub struct ResolvedTargetDisk {
    pub disk_id: String,
    pub size_bytes: u64,
    pub serial: Option<String>,
}

fn missing_disk_error(
    svc: &dyn DiskService,
    disk_id: &str,
    allow_fixed_usb: bool,
) -> PlatformError {
    if !allow_fixed_usb
        && let Ok(all_usb) = svc.list_usb_disks(true)
        && let Some(fixed) = all_usb
            .iter()
            .find(|d| disk_ids_match(&d.disk_id, disk_id) && !d.removable)
    {
        return PlatformError::UnsafeDisk {
            disk_id: fixed.disk_id.clone(),
            reason: format!(
                "{} is a fixed external USB/Thunderbolt SSD; re-run with `--allow-fixed-usb` to target it explicitly",
                fixed.model
            ),
        };
    }
    PlatformError::DiskNotFound(disk_id.to_string())
}

pub fn resolve_and_verify_target_disk(
    svc: &dyn DiskService,
    disk_id: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<ResolvedTargetDisk, EngineError> {
    let _ = normalize_disk_id(disk_id)?;
    let disks = svc.list_usb_disks(allow_fixed_usb)?;
    let found = disks
        .iter()
        .find(|d| disk_ids_match(&d.disk_id, disk_id))
        .ok_or_else(|| missing_disk_error(svc, disk_id, allow_fixed_usb))?;
    verify_disk_identity(found, expected_size, expected_serial)?;
    Ok(ResolvedTargetDisk {
        disk_id: found.disk_id.clone(),
        size_bytes: found.size_bytes,
        serial: expected_serial
            .map(str::to_string)
            .or_else(|| found.serial.clone()),
    })
}

pub fn restore_usb_full_capacity(
    svc: &dyn DiskService,
    disk_id: &str,
    label: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<RestoredUsb, EngineError> {
    let target = resolve_and_verify_target_disk(
        svc,
        disk_id,
        allow_fixed_usb,
        expected_size,
        expected_serial,
    )?;
    let mut raw = svc.open_raw_usb_verified(
        &target.disk_id,
        allow_fixed_usb,
        Some(target.size_bytes),
        target.serial.as_deref(),
    )?;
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

pub fn verify_usb_device_checked(
    svc: &dyn DiskService,
    disk_id: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<UsbVerifyReport, EngineError> {
    verify_usb_device_checked_with_progress(
        svc,
        disk_id,
        allow_fixed_usb,
        expected_size,
        expected_serial,
        &mut |_| {},
    )
}

pub fn verify_usb_device_checked_with_progress<F>(
    svc: &dyn DiskService,
    disk_id: &str,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
    on_progress: &mut F,
) -> Result<UsbVerifyReport, EngineError>
where
    F: FnMut(WriteProgress),
{
    let mut raw =
        match svc.open_raw_usb_readonly(disk_id, allow_fixed_usb, expected_size, expected_serial) {
            Ok(r) => r,
            Err(PlatformError::DiskNotFound(_)) if !allow_fixed_usb => {
                return Err(missing_disk_error(svc, disk_id, allow_fixed_usb).into());
            }
            Err(e) => return Err(e.into()),
        };
    let rep =
        verify_usb_image_aligned(&mut raw.file, raw.size_bytes, raw.sector_align, on_progress)?;
    raw.finish()?;
    Ok(rep)
}

/// Verify a local virtual USB `.img` regular file strictly without following symlinks and
/// without ever falling back to unpinned block-device access.
pub fn verify_usb_image_file(path: &Path) -> Result<UsbVerifyReport, EngineError> {
    verify_usb_image_file_with_progress(path, &mut |_| {})
}

pub fn verify_usb_image_file_with_progress<F>(
    path: &Path,
    on_progress: &mut F,
) -> Result<UsbVerifyReport, EngineError>
where
    F: FnMut(WriteProgress),
{
    let (mut f, meta) = open_regular_file_nofollow(path)?;
    Ok(verify_usb_image(&mut f, meta.len(), on_progress)?)
}

pub fn verify_usb_path_or_device(
    svc: &dyn DiskService,
    disk_or_img: &str,
    allow_fixed_usb: bool,
) -> Result<UsbVerifyReport, EngineError> {
    verify_usb_path_or_device_with_progress(svc, disk_or_img, allow_fixed_usb, &mut |_| {})
}

pub fn verify_usb_path_or_device_with_progress<F>(
    svc: &dyn DiskService,
    disk_or_img: &str,
    allow_fixed_usb: bool,
    on_progress: &mut F,
) -> Result<UsbVerifyReport, EngineError>
where
    F: FnMut(WriteProgress),
{
    let as_path = Path::new(disk_or_img);
    if let Ok(meta) = std::fs::symlink_metadata(as_path) {
        if meta.file_type().is_symlink() {
            return Err(EngineError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("refusing to verify symbolic link `{}`", as_path.display()),
            )));
        }
        if meta.file_type().is_file() {
            return verify_usb_image_file_with_progress(as_path, on_progress);
        }
    }
    verify_usb_device_checked_with_progress(
        svc,
        disk_or_img,
        allow_fixed_usb,
        None,
        None,
        on_progress,
    )
}

#[derive(Debug, Clone)]
pub struct FlashUsbReport {
    pub disk_id: String,
    pub write: WriteReport,
    pub verified: UsbVerifyReport,
}

pub struct UsbFlashSpec<'a> {
    pub disk_id: &'a str,
    pub iso: &'a Path,
    pub payload: &'a GeneratedPayload,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<&'a str>,
    pub efi_binaries: Option<EfiBootBinaries>,
    pub offline_cache_dir: Option<PathBuf>,
    pub cancel: Option<Arc<AtomicBool>>,
}

pub fn flash_usb_direct_cancellable<F>(
    svc: &dyn DiskService,
    spec: UsbFlashSpec<'_>,
    on_progress: &mut F,
) -> Result<FlashUsbReport, EngineError>
where
    F: FnMut(WriteProgress),
{
    let target = resolve_and_verify_target_disk(
        svc,
        spec.disk_id,
        spec.allow_fixed_usb,
        spec.expected_size,
        spec.expected_serial,
    )?;

    let cancel_for_verify = spec.cancel.clone();
    let opts = UsbWriteOptions {
        efi_binaries: spec.efi_binaries,
        offline_cache_dir: spec.offline_cache_dir,
        cancel: spec.cancel,
        ..Default::default()
    };

    let mut raw = svc.open_raw_usb_verified(
        &target.disk_id,
        spec.allow_fixed_usb,
        Some(target.size_bytes),
        target.serial.as_deref(),
    )?;
    let canon_id = raw.disk_id.clone();
    // Pre-flash tail-LBA counterfeit / fake-capacity probe (catches wrap-around sticks in <1s,
    // flushing OS block caches including Linux `BLKFLSBUF` before read-back).
    gfl_usb::probe_fake_capacity_tail_lba(&mut raw.file, raw.size_bytes, raw.sector_align, |f| {
        gfl_platform::flush_raw_file_cache(f, true)
    })?;
    let write = write_usb_device(
        spec.iso,
        spec.payload,
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        &opts,
        on_progress,
    )?;
    raw.flush_os_cache()?;
    let verified = verify_usb_image_aligned_cancellable(
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        cancel_for_verify.as_deref(),
        on_progress,
    )?;
    raw.finish()?;
    Ok(FlashUsbReport {
        disk_id: canon_id,
        write,
        verified,
    })
}

pub struct RawIsoFlashSpec<'a> {
    pub disk_id: &'a str,
    pub iso: &'a Path,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<&'a str>,
    pub cancel: Option<Arc<AtomicBool>>,
}

pub fn flash_raw_iso_passthrough<F>(
    svc: &dyn DiskService,
    spec: RawIsoFlashSpec<'_>,
    on_progress: &mut F,
) -> Result<(String, WriteReport), EngineError>
where
    F: FnMut(WriteProgress),
{
    let target = resolve_and_verify_target_disk(
        svc,
        spec.disk_id,
        spec.allow_fixed_usb,
        spec.expected_size,
        spec.expected_serial,
    )?;
    let mut raw = svc.open_raw_usb_verified(
        &target.disk_id,
        spec.allow_fixed_usb,
        Some(target.size_bytes),
        target.serial.as_deref(),
    )?;
    let canon_id = raw.disk_id.clone();
    let cancel_for_verify = spec.cancel.clone();
    gfl_usb::probe_fake_capacity_tail_lba(&mut raw.file, raw.size_bytes, raw.sector_align, |f| {
        gfl_platform::flush_raw_file_cache(f, true)
    })?;
    let write = write_raw_iso_passthrough(
        spec.iso,
        &mut raw.file,
        raw.size_bytes,
        raw.sector_align,
        spec.cancel,
        on_progress,
    )?;
    raw.flush_os_cache()?;
    let _ = verify_raw_iso_device_cancellable(
        &mut raw.file,
        raw.size_bytes,
        write.iso_size_bytes,
        &write.iso_sha256,
        raw.sector_align,
        cancel_for_verify.as_deref(),
        on_progress,
    )?;
    raw.finish()?;
    Ok((canon_id, write))
}

pub fn build_virtual_usb_image_cancellable(
    iso: &Path,
    payload: &GeneratedPayload,
    out: &Path,
    efi_binaries: Option<EfiBootBinaries>,
    offline_cache_dir: Option<PathBuf>,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<(WriteReport, UsbVerifyReport), EngineError> {
    build_virtual_usb_image_with_options(
        iso,
        payload,
        out,
        UsbWriteOptions {
            efi_binaries,
            offline_cache_dir,
            cancel,
            ..Default::default()
        },
        on_progress,
    )
}

pub fn build_virtual_usb_image_with_options(
    iso: &Path,
    payload: &GeneratedPayload,
    out: &Path,
    opts: UsbWriteOptions,
    on_progress: &mut dyn FnMut(WriteProgress),
) -> Result<(WriteReport, UsbVerifyReport), EngineError> {
    let cancel = opts.cancel.clone();
    let report = build_virtual_usb_with_options(iso, payload, out, &opts, on_progress)?;
    if cancel.as_ref().is_some_and(|f| f.load(Ordering::Relaxed)) {
        return Err(EngineError::Cancelled);
    }
    let mut vf = std::fs::File::open(out)?;
    let vlen = vf.metadata()?.len();
    let vrep =
        verify_usb_image_aligned_cancellable(&mut vf, vlen, 512, cancel.as_deref(), on_progress)?;
    Ok((report, vrep))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_platform::{PhysicalDisk, PlatformError, RawUsbDevice};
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
    }

    #[test]
    fn missing_fixed_usb_returns_actionable_allow_fixed_usb_hint_without_leaking_internal_disks() {
        struct FixedUsbMockDiskService;
        impl DiskService for FixedUsbMockDiskService {
            fn list_usb_disks(
                &self,
                include_fixed_usb: bool,
            ) -> Result<Vec<PhysicalDisk>, PlatformError> {
                if include_fixed_usb {
                    Ok(vec![PhysicalDisk {
                        disk_number: 2,
                        disk_id: r"\\.\PhysicalDrive2".into(),
                        model: "SSK USB NVMe SSD".into(),
                        serial: Some("SSK-001".into()),
                        size_bytes: 256 * 1024 * 1024 * 1024,
                        bus: gfl_platform::StorageBus::Usb,
                        removable: false,
                        is_system_disk: false,
                        is_ssd_like: Some(true),
                        volumes: vec![],
                    }])
                } else {
                    Ok(vec![])
                }
            }
            fn open_raw_usb_verified(
                &self,
                _: &str,
                _: bool,
                _: Option<u64>,
                _: Option<&str>,
            ) -> Result<RawUsbDevice, PlatformError> {
                unreachable!()
            }
            fn open_raw_usb_readonly(
                &self,
                disk_id: &str,
                _: bool,
                _: Option<u64>,
                _: Option<&str>,
            ) -> Result<RawUsbDevice, PlatformError> {
                Err(PlatformError::DiskNotFound(disk_id.to_string()))
            }
        }

        let err = resolve_and_verify_target_disk(
            &FixedUsbMockDiskService,
            "PhysicalDrive2",
            false,
            None,
            None,
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("--allow-fixed-usb"), "{msg}");
        assert!(msg.contains("SSK USB NVMe SSD"), "{msg}");

        let verify_err = verify_usb_device_checked(
            &FixedUsbMockDiskService,
            "PhysicalDrive2",
            false,
            None,
            None,
        )
        .unwrap_err();
        assert!(verify_err.to_string().contains("--allow-fixed-usb"));

        let missing_err = resolve_and_verify_target_disk(
            &FixedUsbMockDiskService,
            "PhysicalDrive0",
            false,
            None,
            None,
        )
        .unwrap_err();
        assert!(!missing_err.to_string().contains("--allow-fixed-usb"));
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
    fn verify_usb_image_file_rejects_directories_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let dir_err = verify_usb_image_file(dir.path()).unwrap_err();
        assert!(matches!(dir_err, EngineError::Io(_)));

        let target = dir.path().join("real.img");
        std::fs::write(&target, b"not-a-gpt").unwrap();
        let link = dir.path().join("link.img");
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&target, &link).is_ok();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&target, &link).is_ok();
        if linked {
            let link_err = verify_usb_image_file(&link).unwrap_err();
            assert!(
                matches!(link_err, EngineError::Io(_)),
                "symlinked .img must fail closed before GPT parsing: {link_err:?}"
            );
            let spy = ReadOnlySpyDiskService {
                readonly_called: AtomicBool::new(false),
            };
            let path_err =
                verify_usb_path_or_device(&spy, link.to_str().unwrap(), false).unwrap_err();
            assert!(matches!(path_err, EngineError::Io(_)));
            assert!(
                !spy.readonly_called
                    .load(std::sync::atomic::Ordering::SeqCst),
                "symlinked .img must never fall back to block-device verification"
            );
        }
    }
}
