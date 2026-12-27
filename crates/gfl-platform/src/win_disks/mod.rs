//! Windows physical USB disk enumeration, safe mounted-temp-file 4K random write benchmarking,
//! and locked/dismounted raw physical USB handle acquisition (zero `diskpart.exe` dependency).

mod pnp;
mod preflight;
mod volumes;

pub(crate) use preflight::{
    has_locked_bitlocker_fixed_volume, probe_esp_free_bytes, probe_internal_disk_anchors,
    probe_max_internal_unallocated_bytes,
};
pub(crate) use volumes::update_disk_properties;

#[cfg(test)]
use pnp::classify_pnp_ancestor_ids;
use pnp::{is_external_thunderbolt_nvme, is_external_usb_uasp_scsi, system_disk_numbers};
use preflight::query_sector_geometry;
use volumes::{
    assign_drive_letter_to_restored_volume, find_mounted_volume,
    find_mounted_volume_infos_for_disk, find_mounted_volumes_for_disk,
    lock_and_dismount_usb_volumes,
};
#[cfg(test)]
use volumes::{free_drive_letters_from_mask, lock_and_dismount_volume_with_retries};

use std::ffi::{OsStr, OsString};
use std::mem::{offset_of, size_of};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(test)]
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_MORE_DATA, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeNvme, BusTypeSata, BusTypeScsi, BusTypeUsb, BusTypeVirtual, CreateFileW,
    FILE_ATTRIBUTE_NORMAL, FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FindVolumeClose, GetDiskFreeSpaceExW, GetLogicalDrives,
    GetVolumeInformationW, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, OPEN_EXISTING, STORAGE_BUS_TYPE,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DISK_EXTENT, DISK_GEOMETRY_EX, FSCTL_ALLOW_EXTENDED_DASD_IO, GET_LENGTH_INFORMATION,
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_GET_LENGTH_INFO, IOCTL_STORAGE_GET_DEVICE_NUMBER,
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY, StorageDeviceProperty, VOLUME_DISK_EXTENTS,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

use crate::mapping::{ensure_512b_logical_sector, sanitize_volume_label_or};
use crate::{
    DEFAULT_TOGO_BENCHMARK_BUDGET, DiskService, MountedVentoyVolume, PhysicalDisk, PlatformError,
    RawUsbDevice, StorageBus, UsbSpeedBenchmarkReport, benchmark_4k_in_mounted_dir,
    check_disk_safety, filter_safe_usb_disks, hardware_bus_togo_report, parse_disk_number,
    verify_disk_identity,
};

pub struct WindowsDiskService;

pub(super) struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

pub(super) struct VolumeFindGuard(pub(super) HANDLE);

impl Drop for VolumeFindGuard {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe {
                FindVolumeClose(self.0);
            }
        }
    }
}

pub(super) fn wide_nul(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Query free available bytes on the volume hosting `%LOCALAPPDATA%` (or `temp_dir()`) for
/// pre-flight ISO cache readiness.
pub(crate) fn query_win_cache_free_bytes() -> Option<u64> {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .unwrap_or_else(std::env::temp_dir);
    let dir_w: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail = 0u64;
    let mut total_bytes = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            dir_w.as_ptr(),
            &raw mut free_avail,
            &raw mut total_bytes,
            std::ptr::null_mut(),
        )
    };
    (ok != 0 && total_bytes > 0).then_some(free_avail)
}

/// Resolve the kernel-authoritative `System32` directory via `GetSystemDirectoryW` rather than
/// environment variables (`%SystemRoot%` / `%SystemDrive%`), which an unprivileged caller could
/// override before spawning an elevated helper.
pub(super) fn trusted_system32_dir() -> Result<PathBuf, PlatformError> {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        let code = unsafe { GetLastError() };
        return Err(PlatformError::Win32 {
            api: "GetSystemDirectoryW",
            code,
        });
    }
    Ok(PathBuf::from(OsString::from_wide(&buf[..len])))
}

pub(super) fn open_metadata_handle(path: &str) -> Option<OwnedHandle> {
    let w = wide_nul(path);
    // Access = 0 allows FILE_ANY_ACCESS IOCTLs (STORAGE_QUERY_PROPERTY, GET_DEVICE_NUMBER,
    // DISK_GET_DRIVE_GEOMETRY_EX, VOLUME_GET_VOLUME_DISK_EXTENTS) without requiring UAC
    // elevation for the drive picker UI.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        None
    } else {
        Some(OwnedHandle(h))
    }
}

/// Return `(disk_number, extent_key)` pairs for a volume handle so callers can identify all
/// backing disks AND deduplicate symbolic links (`\\?\Volume{GUID}`, `\\.\E:`, and SetupAPI
/// `\\?\storage#volume#...` interface paths) that resolve to the exact same disk partition.
pub(super) fn volume_disk_extents(handle: &OwnedHandle) -> Vec<(u32, u64)> {
    let mut raw = vec![0u8; 512];
    let mut returned = 0u32;
    let mut ok = unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            std::ptr::null(),
            0,
            raw.as_mut_ptr().cast(),
            raw.len() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 && unsafe { GetLastError() } == ERROR_MORE_DATA {
        raw.resize(4096, 0);
        returned = 0;
        ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                std::ptr::null(),
                0,
                raw.as_mut_ptr().cast(),
                raw.len() as u32,
                &raw mut returned,
                std::ptr::null_mut(),
            )
        };
    }
    let valid_bytes = (returned as usize).min(raw.len());
    if ok != 0 && valid_bytes >= size_of::<VOLUME_DISK_EXTENTS>() {
        let count_off = offset_of!(VOLUME_DISK_EXTENTS, NumberOfDiskExtents);
        let extents_off = offset_of!(VOLUME_DISK_EXTENTS, Extents);
        let count = u32::from_ne_bytes(raw[count_off..count_off + 4].try_into().unwrap_or_default())
            as usize;
        let stride = size_of::<DISK_EXTENT>();
        let mut out = Vec::new();
        for i in 0..count {
            let Some(base) = i
                .checked_mul(stride)
                .and_then(|o| extents_off.checked_add(o))
            else {
                break;
            };
            if base.saturating_add(size_of::<DISK_EXTENT>()) > valid_bytes {
                break;
            }
            let disk_off = base + offset_of!(DISK_EXTENT, DiskNumber);
            let start_off = base + offset_of!(DISK_EXTENT, StartingOffset);
            let num = u32::from_ne_bytes(raw[disk_off..disk_off + 4].try_into().unwrap());
            let start = i64::from_ne_bytes(raw[start_off..start_off + 8].try_into().unwrap());
            let entry = (num, start as u64);
            if !out.contains(&entry) {
                out.push(entry);
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    let mut num: STORAGE_DEVICE_NUMBER = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            std::ptr::null(),
            0,
            (&raw mut num).cast(),
            size_of::<STORAGE_DEVICE_NUMBER>() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        // Distinguish partition-number fallback key from byte offsets by tagging the top bit.
        vec![(
            num.DeviceNumber,
            (1u64 << 63) | (num.PartitionNumber as u64),
        )]
    } else {
        Vec::new()
    }
}

pub(super) fn volume_disk_numbers(handle: &OwnedHandle) -> Vec<u32> {
    let mut out = Vec::new();
    for (num, _) in volume_disk_extents(handle) {
        if !out.contains(&num) {
            out.push(num);
        }
    }
    out
}

fn cstr_at(buf: &[u8], offset: u32) -> Option<String> {
    let off = offset as usize;
    if off == 0 || off >= buf.len() {
        return None;
    }
    let slice = &buf[off..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let s = String::from_utf8_lossy(&slice[..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub(super) fn read_u32_ne(buf: &[u8], offset: usize) -> u32 {
    buf.get(offset..offset + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_ne_bytes)
        .unwrap_or(0)
}

/// Query `StorageDeviceSeekPenaltyProperty` (`PropertyId = 7`) to check whether the device incurs
/// mechanical rotational seek penalty (`Some(true)` = HDD, `Some(false)` = flash/SSD).
fn query_incurs_seek_penalty(handle: HANDLE) -> Option<bool> {
    const STORAGE_DEVICE_SEEK_PENALTY_PROPERTY: i32 = 7;
    let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    query.PropertyId = STORAGE_DEVICE_SEEK_PENALTY_PROPERTY;
    query.QueryType = PropertyStandardQuery;
    let mut out = [0u8; 16];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            out.as_mut_ptr().cast(),
            out.len() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    // `DEVICE_SEEK_PENALTY_DESCRIPTOR`: `Version: u32` (0..4), `Size: u32` (4..8), `IncursSeekPenalty: u8` (8)
    (ok != 0 && returned >= 9).then(|| out[8] != 0)
}

/// Query physical disk size in bytes using `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX` (`FILE_ANY_ACCESS`,
/// works without elevation on `dwDesiredAccess = 0` handles), falling back to
/// `IOCTL_DISK_GET_LENGTH_INFO` if needed.
fn query_disk_size_bytes(handle: HANDLE) -> u64 {
    #[repr(C, align(8))]
    struct AlignedGeoBuf([u8; 256]);
    let mut geo_buf = AlignedGeoBuf([0u8; 256]);
    let mut returned = 0u32;
    let geo_ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            std::ptr::null(),
            0,
            geo_buf.0.as_mut_ptr().cast(),
            geo_buf.0.len() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    let disk_size_end = offset_of!(DISK_GEOMETRY_EX, DiskSize) + size_of::<i64>();
    if geo_ok != 0 && (returned as usize) >= disk_size_end {
        let off = offset_of!(DISK_GEOMETRY_EX, DiskSize);
        let sz = i64::from_ne_bytes(geo_buf.0[off..off + 8].try_into().unwrap());
        if sz > 0 {
            return sz as u64;
        }
    }

    let mut len_info: GET_LENGTH_INFORMATION = unsafe { std::mem::zeroed() };
    let len_ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_DISK_GET_LENGTH_INFO,
            std::ptr::null(),
            0,
            (&raw mut len_info).cast(),
            size_of::<GET_LENGTH_INFORMATION>() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if len_ok != 0 && len_info.Length > 0 {
        len_info.Length as u64
    } else {
        0
    }
}

fn probe_physical_disk_handle(num: u32, handle: HANDLE, sys_disks: &[u32]) -> Option<PhysicalDisk> {
    let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    query.PropertyId = StorageDeviceProperty;
    query.QueryType = PropertyStandardQuery;
    let mut buf = vec![0u8; 4096];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || (returned as usize) < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
        return None;
    }
    let valid_buf = &buf[..(returned as usize).min(buf.len())];

    // Parse fields by ABI offset rather than `read_unaligned::<STORAGE_DEVICE_DESCRIPTOR>` so
    // non-0/1 Win32 `BOOLEAN` bytes in `RemovableMedia` can never trigger Rust `bool` UB.
    let removable = valid_buf
        .get(offset_of!(STORAGE_DEVICE_DESCRIPTOR, RemovableMedia))
        .copied()
        .unwrap_or(0)
        != 0;
    let vendor_off = read_u32_ne(
        valid_buf,
        offset_of!(STORAGE_DEVICE_DESCRIPTOR, VendorIdOffset),
    );
    let product_off = read_u32_ne(
        valid_buf,
        offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductIdOffset),
    );
    let serial_off = read_u32_ne(
        valid_buf,
        offset_of!(STORAGE_DEVICE_DESCRIPTOR, SerialNumberOffset),
    );
    let raw_bus =
        read_u32_ne(valid_buf, offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType)) as STORAGE_BUS_TYPE;

    let size_bytes = query_disk_size_bytes(handle);

    let is_system_disk = sys_disks.contains(&num);
    let bus = match raw_bus {
        x if x == BusTypeUsb => StorageBus::Usb,
        x if x == BusTypeSata => StorageBus::Sata,
        x if x == BusTypeNvme => {
            if !is_system_disk && is_external_thunderbolt_nvme(num) {
                StorageBus::Thunderbolt
            } else {
                StorageBus::Nvme
            }
        }
        x if x == BusTypeScsi => {
            if !is_system_disk && is_external_usb_uasp_scsi(num) {
                StorageBus::Usb
            } else {
                StorageBus::Scsi
            }
        }
        x if x == BusTypeVirtual => StorageBus::Virtual,
        x => StorageBus::Other(x as u32),
    };
    let vendor = cstr_at(valid_buf, vendor_off);
    let product = cstr_at(valid_buf, product_off);
    let model = match (vendor, product) {
        (Some(v), Some(p)) => format!("{v} {p}"),
        (Some(v), None) => v,
        (None, Some(p)) => p,
        (None, None) => format!("USB Drive #{num}"),
    };
    let serial = cstr_at(valid_buf, serial_off);
    let is_ssd_like = classify_win_disk_is_ssd(
        bus,
        removable,
        size_bytes,
        &model,
        query_incurs_seek_penalty(handle),
    );

    Some(PhysicalDisk {
        disk_number: num,
        disk_id: format!("PhysicalDrive{num}"),
        model,
        serial,
        size_bytes,
        bus,
        removable,
        is_system_disk,
        is_ssd_like,
        volumes: Vec::new(),
    })
}

pub(super) fn probe_physical_disk(num: u32, sys_disks: &[u32]) -> Option<PhysicalDisk> {
    let path = format!(r"\\.\PhysicalDrive{num}");
    let handle = open_metadata_handle(&path)?;
    probe_physical_disk_handle(num, handle.0, sys_disks)
}

impl DiskService for WindowsDiskService {
    fn list_usb_disks(&self, include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError> {
        let sys_disks = system_disk_numbers()?;
        let mut all = Vec::new();
        for num in 0..64u32 {
            if let Some(d) = probe_physical_disk(num, &sys_disks) {
                all.push(d);
            }
        }
        let mut safe = filter_safe_usb_disks(all, include_fixed_usb);
        for d in &mut safe {
            d.volumes = find_mounted_volume_infos_for_disk(d.disk_number);
        }
        Ok(safe)
    }

    fn list_ventoy_volumes(&self) -> Vec<MountedVentoyVolume> {
        let Ok(sys_disks) = system_disk_numbers() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mask = unsafe { GetLogicalDrives() };
        for bit in 0..26u32 {
            if (mask & (1 << bit)) == 0 {
                continue;
            }
            let letter = (b'A' + bit as u8) as char;
            let vol_dev = format!(r"\\.\{letter}:");
            let Some(handle) = open_metadata_handle(&vol_dev) else {
                continue;
            };
            let backing = volume_disk_numbers(&handle);
            if backing.is_empty() || backing.iter().any(|n| sys_disks.contains(n)) {
                continue;
            }
            let is_usb = backing.iter().all(|&n| {
                probe_physical_disk(n, &sys_disks)
                    .is_some_and(|d| matches!(d.bus, StorageBus::Usb | StorageBus::Thunderbolt))
            });
            if !is_usb {
                continue;
            }
            let root = format!(r"{letter}:\");
            let root_w = wide_nul(&root);
            let mut label_buf = [0u16; 64];
            let vol_ok = unsafe {
                GetVolumeInformationW(
                    root_w.as_ptr(),
                    label_buf.as_mut_ptr(),
                    label_buf.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            };
            if vol_ok == 0 {
                continue;
            }
            let end = label_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(label_buf.len());
            let lbl = String::from_utf16_lossy(&label_buf[..end])
                .trim()
                .to_string();
            if lbl.eq_ignore_ascii_case("VTOYEFI") {
                continue;
            }
            let is_ventoy =
                lbl.eq_ignore_ascii_case("Ventoy") || Path::new(&root).join("ventoy").is_dir();
            if !is_ventoy {
                continue;
            }
            let mut free_bytes = 0u64;
            let mut total_bytes = 0u64;
            unsafe {
                GetDiskFreeSpaceExW(
                    root_w.as_ptr(),
                    &raw mut free_bytes,
                    &raw mut total_bytes,
                    std::ptr::null_mut(),
                );
            }
            out.push(MountedVentoyVolume {
                root_path: PathBuf::from(root),
                volume_label: if lbl.is_empty() {
                    "Ventoy".to_string()
                } else {
                    lbl
                },
                free_bytes,
                total_bytes,
            });
        }
        out
    }

    fn post_restore_mount(&self, disk_id: &str, expected_label: &str) -> PathBuf {
        let clean_label = sanitize_volume_label_or(expected_label, "USB_DRIVE");
        if let Ok(num) = parse_disk_number(disk_id) {
            for attempt in 0..30u32 {
                if let Some(mount_root) = find_mounted_volume(num, &clean_label) {
                    return mount_root;
                }
                // After giving Windows Mount Manager ~2s (and retrying at ~4s) to auto-assign a
                // drive letter, explicitly mount any letterless restored volume on fixed USB SSDs.
                if matches!(attempt, 8 | 16)
                    && let Some(mount_root) =
                        assign_drive_letter_to_restored_volume(num, &clean_label)
                {
                    return mount_root;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        PathBuf::from(disk_id)
    }

    fn open_raw_usb_verified(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<RawUsbDevice, PlatformError> {
        let num = parse_disk_number(disk_id)?;
        let sys_disks = system_disk_numbers()?;
        let disk = probe_physical_disk(num, &sys_disks)
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
        check_disk_safety(&disk, allow_fixed_usb)?;
        verify_disk_identity(&disk, expected_size, expected_serial)?;

        let dev_path = format!(r"\\.\PhysicalDrive{num}");
        if let Some(meta_h) = open_metadata_handle(&dev_path) {
            let (logical_bytes, _) = query_sector_geometry(meta_h.0);
            ensure_512b_logical_sector(&disk.disk_id, logical_bytes)?;
        }

        let locked_volumes = lock_and_dismount_usb_volumes(num, &disk.disk_id)?;

        let dev_w = wide_nul(&dev_path);
        let raw_h = unsafe {
            CreateFileW(
                dev_w.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_WRITE_THROUGH | FILE_FLAG_NO_BUFFERING,
                std::ptr::null_mut(),
            )
        };
        if raw_h == INVALID_HANDLE_VALUE {
            let code = unsafe { GetLastError() };
            return Err(PlatformError::Win32 {
                api: "CreateFileW(PhysicalDrive)",
                code,
            });
        }
        let phys_file = unsafe { std::fs::File::from_raw_handle(raw_h as RawHandle) };
        let phys_handle = phys_file.as_raw_handle() as HANDLE;

        // Re-verify bus, system-disk membership, removability, exact size, and serial DIRECTLY on
        // the opened `phys_handle` AFTER locking/dismounting volumes and BEFORE returning the
        // writable handle to eliminate hot-plug TOCTOU races.
        let post_sys_disks = system_disk_numbers()?;
        let pinned_size = expected_size.unwrap_or(disk.size_bytes);
        let pinned_serial = expected_serial.or(disk.serial.as_deref());
        let post_disk =
            probe_physical_disk_handle(num, phys_handle, &post_sys_disks).ok_or_else(|| {
                PlatformError::UnsafeDisk {
                    disk_id: disk.disk_id.clone(),
                    reason: "USB drive disappeared or failed descriptor re-check after volume lock"
                        .into(),
                }
            })?;
        check_disk_safety(&post_disk, allow_fixed_usb)?;
        verify_disk_identity(&post_disk, Some(pinned_size), pinned_serial)?;

        // Verify 512-byte logical sector size on the opened handle BEFORE any raw sector write
        // so a 4Kn enclosure never has its partition table touched.
        let (logical_bytes, sector_align) = query_sector_geometry(phys_handle);
        ensure_512b_logical_sector(&post_disk.disk_id, logical_bytes)?;

        let mut returned = 0u32;
        let _ = unsafe {
            DeviceIoControl(
                phys_handle,
                FSCTL_ALLOW_EXTENDED_DASD_IO,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &raw mut returned,
                std::ptr::null_mut(),
            )
        };

        // Do NOT issue `IOCTL_DISK_CREATE_DISK(PARTITION_STYLE_RAW)` here:
        // On Windows 10 (19045+), switching an already-GPT removable USB disk to RAW while
        // holding locked/dismounted volume handles causes `partmgr.sys` to deny EVERY subsequent
        // `WriteFile` (including LBA 0) with `ERROR_ACCESS_DENIED (5)`. Keeping every volume on
        // the disk locked and dismounted in `locked_volumes` already grants unrestricted raw
        // sector writes across the whole disk, and `RawUsbDevice::finish()` refreshes the new
        // partition table via `IOCTL_DISK_UPDATE_PROPERTIES` once all writes are flushed.

        Ok(RawUsbDevice::new(
            post_disk.disk_id,
            num,
            post_disk.size_bytes,
            sector_align,
            phys_file,
            locked_volumes,
        ))
    }

    fn open_raw_usb_readonly(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<RawUsbDevice, PlatformError> {
        let num = parse_disk_number(disk_id)?;
        let sys_disks = system_disk_numbers()?;
        let disk = probe_physical_disk(num, &sys_disks)
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
        check_disk_safety(&disk, allow_fixed_usb)?;
        verify_disk_identity(&disk, expected_size, expected_serial)?;

        let dev_path = format!(r"\\.\PhysicalDrive{num}");
        let dev_w = wide_nul(&dev_path);
        // Strictly read-only cache-bypassed handle (`FILE_FLAG_NO_BUFFERING`): reads directly
        // from physical USB flash media rather than Windows RAM file cache (4K aligned buffers).
        let raw_h = unsafe {
            CreateFileW(
                dev_w.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_NO_BUFFERING,
                std::ptr::null_mut(),
            )
        };
        if raw_h == INVALID_HANDLE_VALUE {
            let code = unsafe { GetLastError() };
            return Err(PlatformError::Win32 {
                api: "CreateFileW(PhysicalDrive, ReadOnly)",
                code,
            });
        }
        let phys_file = unsafe { std::fs::File::from_raw_handle(raw_h as RawHandle) };
        let phys_handle = phys_file.as_raw_handle() as HANDLE;

        let post_disk =
            probe_physical_disk_handle(num, phys_handle, &sys_disks).ok_or_else(|| {
                PlatformError::UnsafeDisk {
                    disk_id: disk.disk_id.clone(),
                    reason: "USB drive disappeared during read-only open".into(),
                }
            })?;
        check_disk_safety(&post_disk, allow_fixed_usb)?;
        verify_disk_identity(&post_disk, expected_size, expected_serial)?;

        let (logical_bytes, sector_align) = query_sector_geometry(phys_handle);
        ensure_512b_logical_sector(&post_disk.disk_id, logical_bytes)?;

        Ok(RawUsbDevice::new_readonly(
            post_disk.disk_id,
            num,
            post_disk.size_bytes,
            sector_align,
            phys_file,
        ))
    }

    fn benchmark_usb_for_togo(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<UsbSpeedBenchmarkReport, PlatformError> {
        let num = parse_disk_number(disk_id)?;
        let sys_disks = system_disk_numbers()?;
        let disk = probe_physical_disk(num, &sys_disks)
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
        check_disk_safety(&disk, allow_fixed_usb)?;
        verify_disk_identity(&disk, expected_size, expected_serial)?;

        // Safe non-destructive path: prefer the mounted writable volume with the largest free
        // space (skipping tiny EFI/recovery volumes) and benchmark inside a hidden temp file.
        let mut mounts: Vec<(PathBuf, u64)> = find_mounted_volumes_for_disk(num)
            .into_iter()
            .filter_map(|(mount_root, _)| {
                let root_w = wide_nul(&mount_root.to_string_lossy());
                let mut free_avail = 0u64;
                let mut total_bytes = 0u64;
                let ok = unsafe {
                    GetDiskFreeSpaceExW(
                        root_w.as_ptr(),
                        &raw mut free_avail,
                        &raw mut total_bytes,
                        std::ptr::null_mut(),
                    )
                };
                (ok != 0 && free_avail >= 8 * 1024 * 1024).then_some((mount_root, free_avail))
            })
            .collect();
        mounts.sort_by_key(|(_, free)| std::cmp::Reverse(*free));
        for (mount_root, _) in mounts {
            if let Ok(rep) =
                benchmark_4k_in_mounted_dir(&mount_root, &disk, DEFAULT_TOGO_BENCHMARK_BUDGET)
            {
                return Ok(rep);
            }
        }

        // No mounted writable volume: return read-only hardware bus/SSD qualification without
        // modifying raw disk sectors.
        Ok(hardware_bus_togo_report(&disk))
    }
}

/// Classify whether a Windows physical disk is SSD-like without misclassifying USB-SATA 5400 RPM
/// portable HDDs whose bridges omit `StorageDeviceSeekPenaltyProperty`.
fn classify_win_disk_is_ssd(
    bus: StorageBus,
    removable: bool,
    size_bytes: u64,
    model: &str,
    incurs_seek_penalty: Option<bool>,
) -> Option<bool> {
    if bus == StorageBus::Thunderbolt {
        return Some(true);
    }
    let model_hints_ssd = crate::model_hints_external_ssd(model);
    match incurs_seek_penalty {
        Some(true) if !model_hints_ssd => Some(false),
        Some(false) if !removable || model_hints_ssd || size_bytes >= 120_000_000_000 => Some(true),
        Some(false) => Some(false),
        _ if model_hints_ssd => Some(true),
        None => None,
        _ => Some(false),
    }
}

pub(super) const VOLUME_LOCK_MAX_ATTEMPTS: u32 = 25;
pub(super) const VOLUME_LOCK_RETRY_SLEEP: Duration = Duration::from_millis(200);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_mechanical_hdd_with_unknown_seek_penalty_is_not_misclassified_as_ssd() {
        // Fixed external 5400 RPM USB-SATA HDD whose bridge doesn't report seek penalty:
        assert_eq!(
            classify_win_disk_is_ssd(
                StorageBus::Usb,
                false,
                1_000_000_000_000,
                "WD Elements 2621",
                None,
            ),
            None
        );
        // Spinning disk explicitly reporting seek penalty:
        assert_eq!(
            classify_win_disk_is_ssd(
                StorageBus::Usb,
                false,
                1_000_000_000_000,
                "Seagate Expansion HDD",
                Some(true),
            ),
            Some(false)
        );
        // Known external SSD model even if bridge omits seek penalty:
        assert_eq!(
            classify_win_disk_is_ssd(
                StorageBus::Usb,
                false,
                500_000_000_000,
                "Samsung PSSD T7",
                None,
            ),
            Some(true)
        );
        // External USB SSD reporting no seek penalty:
        assert_eq!(
            classify_win_disk_is_ssd(
                StorageBus::Usb,
                false,
                500_000_000_000,
                "Generic UASP Enclosure",
                Some(false),
            ),
            Some(true)
        );
        // Small removable USB thumb drive reporting no seek penalty:
        assert_eq!(
            classify_win_disk_is_ssd(
                StorageBus::Usb,
                true,
                32_000_000_000,
                "SanDisk Ultra",
                Some(false),
            ),
            Some(false)
        );
        // Thunderbolt external drive:
        assert_eq!(
            classify_win_disk_is_ssd(
                StorageBus::Thunderbolt,
                false,
                512_000_000_000,
                "External NVMe",
                None,
            ),
            Some(true)
        );
    }

    #[test]
    fn volume_lock_retries_5s_and_recovers_via_forced_dismount_on_access_denied() {
        let mut lock_calls = 0u32;
        let mut dismount_calls = 0u32;
        let mut slept = Duration::ZERO;

        // Succeeds after 15 retries (beyond old 12-attempt window):
        lock_and_dismount_volume_with_retries(
            "PhysicalDrive2",
            "E:\\",
            || {
                lock_calls += 1;
                if lock_calls < 16 {
                    Err(ERROR_ACCESS_DENIED)
                } else {
                    Ok(())
                }
            },
            || {
                dismount_calls += 1;
                Ok(())
            },
            |d| slept += d,
        )
        .expect("should lock within 5s window");
        assert_eq!(lock_calls, 16);
        assert_eq!(dismount_calls, 1);
        assert_eq!(slept, Duration::from_millis(15 * 200));

        // Exhausts all 25 lock attempts with ERROR_ACCESS_DENIED, then forced dismount frees lock:
        let mut lock_calls2 = 0u32;
        let dismount_calls2 = std::cell::Cell::new(0u32);
        lock_and_dismount_volume_with_retries(
            "PhysicalDrive2",
            "E:\\",
            || {
                lock_calls2 += 1;
                if dismount_calls2.get() > 0 {
                    Ok(())
                } else {
                    Err(ERROR_ACCESS_DENIED)
                }
            },
            || {
                dismount_calls2.set(dismount_calls2.get() + 1);
                Ok(())
            },
            |_| {},
        )
        .expect("forced dismount should recover volume lock");
        assert_eq!(lock_calls2, VOLUME_LOCK_MAX_ATTEMPTS + 1);
        assert_eq!(dismount_calls2.get(), 2);

        // Fails cleanly when even forced dismount + re-lock fails:
        let err = lock_and_dismount_volume_with_retries(
            "PhysicalDrive2",
            "E:\\",
            || Err(ERROR_ACCESS_DENIED),
            || Err(ERROR_ACCESS_DENIED),
            |_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("FSCTL_LOCK_VOLUME"));
    }

    #[test]
    fn free_drive_letters_skips_abc_and_assigned_bits() {
        // C: (bit 2), D: (bit 3), E: (bit 4) occupied -> first free letter must be F.
        let mask = (1u32 << 2) | (1u32 << 3) | (1u32 << 4);
        let free = free_drive_letters_from_mask(mask);
        assert_eq!(free.first().copied(), Some('F'));
        assert!(!free.contains(&'A'));
        assert!(!free.contains(&'B'));
        assert!(!free.contains(&'C'));
        assert!(!free.contains(&'D'));
        assert!(!free.contains(&'E'));
        assert_eq!(free.last().copied(), Some('Z'));
        // Even when A:/B:/C: are all zero, D is still the first candidate.
        assert_eq!(free_drive_letters_from_mask(0).first().copied(), Some('D'));
        // When D..=Z are all occupied, returns empty.
        assert!(free_drive_letters_from_mask(0x03FF_FFF8).is_empty());
    }

    #[test]
    fn classify_pnp_ancestors_admits_usb_uasp_and_blocks_hyperv_and_internal_scsi() {
        // Real UASP USB-NVMe enclosure reporting BusTypeScsi: parent chain has USB\ -> admitted.
        let (usb, virt) = classify_pnp_ancestor_ids(
            r"\\?\scsi#disk&ven_realtek&prod_rtl9210b#000000#{53f56307}",
            &[
                r"SCSI\DISK&VEN_REALTEK&PROD_RTL9210B\000000".into(),
                r"USB\VID_0BDA&PID_9210\0123456789".into(),
                r"PCI\VEN_1022&DEV_149C".into(),
            ],
        );
        assert!(usb && !virt);

        // Hyper-V virtual SCSI disk: VMBUS ancestor -> blocked as virtual!
        let (usb_hv, virt_hv) = classify_pnp_ancestor_ids(
            r"\\?\scsi#disk&ven_msft&prod_virtual_disk#000000#{53f56307}",
            &[
                r"SCSI\DISK&VEN_MSFT&PROD_VIRTUAL_DISK\000000".into(),
                r"VMBUS\{ba6163d9-04a1-4d29-b605-72e2ffb1dc7f}".into(),
            ],
        );
        assert!(!usb_hv && virt_hv);

        // Internal PCIe NVMe / SCSI controller: neither USB nor virtual.
        let (usb_int, virt_int) = classify_pnp_ancestor_ids(
            r"\\?\scsi#disk&ven_nvme&prod_samsung#000000#{53f56307}",
            &[
                r"SCSI\DISK&VEN_NVME&PROD_SAMSUNG\000000".into(),
                r"PCI\VEN_144D&DEV_A80A".into(),
            ],
        );
        assert!(!usb_int && !virt_int);
    }
}
