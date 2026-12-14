//! Windows physical USB disk enumeration, safe mounted-temp-file 4K random write benchmarking,
//! and locked/dismounted raw physical USB handle acquisition (zero `diskpart.exe` dependency).

use std::ffi::{OsStr, OsString};
use std::mem::{offset_of, size_of};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_MORE_DATA, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeNvme, BusTypeSata, BusTypeScsi, BusTypeUsb, BusTypeVirtual, CreateFileW,
    FILE_ATTRIBUTE_NORMAL, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetDiskFreeSpaceExW, GetLogicalDrives,
    GetVolumeInformationW, GetVolumeNameForVolumeMountPointW, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
    OPEN_EXISTING, STORAGE_BUS_TYPE,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    CREATE_DISK, DISK_EXTENT, DISK_GEOMETRY_EX, DRIVE_LAYOUT_INFORMATION_EX,
    DRIVE_LAYOUT_INFORMATION_GPT, FSCTL_ALLOW_EXTENDED_DASD_IO, FSCTL_DISMOUNT_VOLUME,
    FSCTL_LOCK_VOLUME, GET_LENGTH_INFORMATION, IOCTL_DISK_CREATE_DISK,
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, IOCTL_DISK_GET_LENGTH_INFO,
    IOCTL_DISK_UPDATE_PROPERTIES, IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY,
    PARTITION_INFORMATION_EX, PARTITION_INFORMATION_GPT, PARTITION_INFORMATION_MBR,
    PARTITION_STYLE_GPT, PARTITION_STYLE_MBR, PARTITION_STYLE_RAW, PropertyStandardQuery,
    STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR, STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER,
    STORAGE_PROPERTY_QUERY, StorageAccessAlignmentProperty, StorageDeviceProperty,
    VOLUME_DISK_EXTENTS,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

use crate::mapping::{
    clamp_sector_alignment, compute_largest_unallocated_extent, ensure_512b_logical_sector,
    sanitize_volume_label_or,
};
use crate::{
    DEFAULT_TOGO_BENCHMARK_BUDGET, DiskService, DiskVolumeInfo, MountedVentoyVolume, PhysicalDisk,
    PlatformError, RawUsbDevice, StorageBus, UsbSpeedBenchmarkReport, benchmark_4k_in_mounted_dir,
    check_disk_safety, filter_safe_usb_disks, hardware_bus_togo_report, parse_disk_number,
    verify_disk_identity,
};

pub struct WindowsDiskService;

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct VolumeFindGuard(HANDLE);

impl Drop for VolumeFindGuard {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe {
                FindVolumeClose(self.0);
            }
        }
    }
}

fn wide_nul(s: &str) -> Vec<u16> {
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
fn trusted_system32_dir() -> Result<PathBuf, PlatformError> {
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

fn open_metadata_handle(path: &str) -> Option<OwnedHandle> {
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

/// Read all physical drive numbers backing a volume handle (`\\.\C:`, `\\.\E:`, or `\\?\Volume{...}`),
/// supporting multi-extent dynamic / Storage Spaces volumes as well as single-disk partitions.
fn volume_disk_numbers(handle: &OwnedHandle) -> Vec<u32> {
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
            let num = u32::from_ne_bytes(raw[disk_off..disk_off + 4].try_into().unwrap());
            if !out.contains(&num) {
                out.push(num);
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
        vec![num.DeviceNumber]
    } else {
        Vec::new()
    }
}

/// Find every physical drive number hosting the Windows system volume (usually `C:`).
/// Fails closed if the system volume cannot be resolved so we never guess `is_system_disk = false`.
fn system_disk_numbers() -> Result<Vec<u32>, PlatformError> {
    let sys32 = trusted_system32_dir()?;
    let drive_letter = sys32
        .components()
        .find_map(|c| match c {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) if d.is_ascii_alphabetic() => {
                    Some(d as char)
                }
                _ => None,
            },
            _ => None,
        })
        .ok_or(PlatformError::Win32 {
            api: "GetSystemDirectoryW(drive prefix)",
            code: 0,
        })?;
    let path = format!(r"\\.\{drive_letter}:");
    let Some(handle) = open_metadata_handle(&path) else {
        let code = unsafe { GetLastError() };
        return Err(PlatformError::Win32 {
            api: "CreateFileW(SystemVolume)",
            code,
        });
    };
    let nums = volume_disk_numbers(&handle);
    if nums.is_empty() {
        let code = unsafe { GetLastError() };
        return Err(PlatformError::Win32 {
            api: "IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS(SystemVolume)",
            code,
        });
    }
    Ok(nums)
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

fn read_u32_ne(buf: &[u8], offset: usize) -> u32 {
    buf.get(offset..offset + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_ne_bytes)
        .unwrap_or(0)
}

/// Query `IOCTL_STORAGE_GET_HOTPLUG_INFO` (`0x002D0C14`, `FILE_ANY_ACCESS`) to identify external
/// hot-pluggable PCIe/Thunderbolt/USB4 NVMe enclosures on Windows.
fn query_device_hotplug_info(handle: HANDLE) -> Option<bool> {
    const IOCTL_STORAGE_GET_HOTPLUG_INFO: u32 = 0x002D_0C14;
    // `STORAGE_HOTPLUG_INFO`: `Size: u32` (0..4), `MediaRemovable: u8` (4),
    // `MediaHotplug: u8` (5), `DeviceHotplug: u8` (6), `WriteCacheEnableOverride: u8` (7).
    let mut out = [0u8; 8];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_GET_HOTPLUG_INFO,
            std::ptr::null(),
            0,
            out.as_mut_ptr().cast(),
            out.len() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    (ok != 0 && returned >= 7).then(|| out[6] != 0)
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
            if !is_system_disk && query_device_hotplug_info(handle) == Some(true) {
                StorageBus::Thunderbolt
            } else {
                StorageBus::Nvme
            }
        }
        x if x == BusTypeScsi => StorageBus::Scsi,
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
    let model_hints_ssd = crate::model_hints_external_ssd(&model);
    let is_ssd_like = if bus == StorageBus::Thunderbolt {
        Some(true)
    } else {
        match query_incurs_seek_penalty(handle) {
            Some(true) if !model_hints_ssd => Some(false),
            Some(false) if !removable || model_hints_ssd || size_bytes >= 120_000_000_000 => {
                Some(true)
            }
            _ if model_hints_ssd || !removable => Some(true),
            _ => Some(false),
        }
    };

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

fn probe_physical_disk(num: u32, sys_disks: &[u32]) -> Option<PhysicalDisk> {
    let path = format!(r"\\.\PhysicalDrive{num}");
    let handle = open_metadata_handle(&path)?;
    probe_physical_disk_handle(num, handle.0, sys_disks)
}

/// Find all drive roots (`E:\`, `F:\`) with volume labels & filesystems currently mounted on `disk_number`.
fn find_mounted_volume_infos_for_disk(disk_number: u32) -> Vec<DiskVolumeInfo> {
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
        if !volume_disk_numbers(&handle).contains(&disk_number) {
            continue;
        }
        let root = format!(r"{letter}:\");
        let root_w = wide_nul(&root);
        let mut label_buf = [0u16; 64];
        let mut fs_buf = [0u16; 32];
        let vol_ok = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                label_buf.as_mut_ptr(),
                label_buf.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_buf.as_mut_ptr(),
                fs_buf.len() as u32,
            )
        };
        let (label, fs_type) = if vol_ok != 0 {
            let end_l = label_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(label_buf.len());
            let lbl = String::from_utf16_lossy(&label_buf[..end_l])
                .trim()
                .to_string();
            let end_f = fs_buf.iter().position(|&c| c == 0).unwrap_or(fs_buf.len());
            let fs = String::from_utf16_lossy(&fs_buf[..end_f])
                .trim()
                .to_string();
            (
                (!lbl.is_empty()).then_some(lbl),
                (!fs.is_empty()).then_some(fs),
            )
        } else {
            (None, None)
        };
        out.push(DiskVolumeInfo {
            mount_point: root,
            label,
            fs_type,
        });
    }
    out
}

/// Find all drive roots (`E:\`, `F:\`) currently mounted on `disk_number`.
fn find_mounted_volumes_for_disk(disk_number: u32) -> Vec<(PathBuf, String)> {
    find_mounted_volume_infos_for_disk(disk_number)
        .into_iter()
        .map(|v| (PathBuf::from(v.mount_point), v.label.unwrap_or_default()))
        .collect()
}

/// Find the drive root (`E:\`) currently mounted on `disk_number` with volume label `expected_label`.
fn find_mounted_volume(disk_number: u32, expected_label: &str) -> Option<PathBuf> {
    let mounts = find_mounted_volumes_for_disk(disk_number);
    mounts
        .iter()
        .find(|(_, lbl)| lbl.eq_ignore_ascii_case(expected_label))
        .or_else(|| mounts.first())
        .map(|(p, _)| p.clone())
}

/// Ask Windows Partition Manager to re-enumerate partitions on an open `PhysicalDrive{N}` handle.
pub(crate) fn update_disk_properties(file: &std::fs::File) -> Result<(), PlatformError> {
    let handle = file.as_raw_handle() as HANDLE;
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_DISK_UPDATE_PROPERTIES,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        return Err(PlatformError::Win32 {
            api: "IOCTL_DISK_UPDATE_PROPERTIES",
            code,
        });
    }
    Ok(())
}

/// Lock and dismount every volume backed by `disk_number` — first enumerating all system volume
/// GUIDs via `FindFirstVolumeW` / `FindNextVolumeW` (catching letterless EFI System Partitions
/// left behind by Etcher, Fedora Media Writer, Rufus, or Ventoy), deduplicating against
/// `GetLogicalDrives()` (`A:`..=`Z:`), and returning the open locked volume handles so Windows
/// cannot re-mount or write to those volumes during raw I/O.
fn lock_and_dismount_usb_volumes(
    disk_number: u32,
    disk_id: &str,
) -> Result<Vec<std::fs::File>, PlatformError> {
    let mut targets: Vec<(String, String)> = Vec::new();
    let mut seen_devs: Vec<String> = Vec::new();

    // 1. Enumerate every mounted or letterless volume GUID (`\\?\Volume{...}\`) on the system.
    let mut vol_buf = [0u16; 260];
    let find_h = unsafe { FindFirstVolumeW(vol_buf.as_mut_ptr(), vol_buf.len() as u32) };
    if find_h != INVALID_HANDLE_VALUE && !find_h.is_null() {
        let _find_guard = VolumeFindGuard(find_h);
        loop {
            let end = vol_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(vol_buf.len());
            let raw_vol = String::from_utf16_lossy(&vol_buf[..end]);
            let vol_dev = raw_vol.trim_end_matches('\\').to_string();
            if !vol_dev.is_empty() {
                let key = vol_dev.to_ascii_lowercase();
                if !seen_devs.contains(&key) {
                    let is_on_disk = open_metadata_handle(&vol_dev)
                        .map(|meta| volume_disk_numbers(&meta).contains(&disk_number))
                        .unwrap_or(false);
                    if is_on_disk {
                        seen_devs.push(key);
                        targets.push((vol_dev.clone(), vol_dev));
                    }
                }
            }
            vol_buf.fill(0);
            let next_ok =
                unsafe { FindNextVolumeW(find_h, vol_buf.as_mut_ptr(), vol_buf.len() as u32) };
            if next_ok == 0 {
                break;
            }
        }
    }

    // 2. Also check logical drive letters (`A:`..=`Z:`), deduplicating against volume GUIDs
    //    so we never open a second conflicting handle to an already-discovered volume.
    let mask = unsafe { GetLogicalDrives() };
    for bit in 0..26u32 {
        if (mask & (1 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let mount_root = format!(r"{letter}:\");
        let mount_w = wide_nul(&mount_root);
        let mut guid_buf = [0u16; 260];
        let guid_ok = unsafe {
            GetVolumeNameForVolumeMountPointW(
                mount_w.as_ptr(),
                guid_buf.as_mut_ptr(),
                guid_buf.len() as u32,
            )
        };
        if guid_ok != 0 {
            let end = guid_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(guid_buf.len());
            let guid_dev = String::from_utf16_lossy(&guid_buf[..end])
                .trim_end_matches('\\')
                .to_string();
            let key = guid_dev.to_ascii_lowercase();
            if let Some(existing_idx) = seen_devs.iter().position(|k| k == &key) {
                targets[existing_idx].1 = format!("{letter}:");
                continue;
            }
        }

        let vol_dev = format!(r"\\.\{letter}:");
        let key = vol_dev.to_ascii_lowercase();
        if seen_devs.contains(&key) {
            continue;
        }
        let is_on_disk = open_metadata_handle(&vol_dev)
            .map(|h| volume_disk_numbers(&h).contains(&disk_number))
            .unwrap_or(false);
        if is_on_disk {
            seen_devs.push(key);
            targets.push((vol_dev, format!("{letter}:")));
        }
    }

    let mut locked_volumes = Vec::with_capacity(targets.len());
    for (vol_dev, display_name) in targets {
        let vol_w = wide_nul(&vol_dev);
        let h = unsafe {
            CreateFileW(
                vol_w.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            let code = unsafe { GetLastError() };
            return Err(PlatformError::Win32 {
                api: "CreateFileW(UsbVolume)",
                code,
            });
        }
        let vol_file = unsafe { std::fs::File::from_raw_handle(h as RawHandle) };
        let vol_handle = vol_file.as_raw_handle() as HANDLE;

        let mut locked = false;
        let mut last_code = 0u32;
        for attempt in 0..12u32 {
            let mut returned = 0u32;
            let ok = unsafe {
                DeviceIoControl(
                    vol_handle,
                    FSCTL_LOCK_VOLUME,
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    &raw mut returned,
                    std::ptr::null_mut(),
                )
            };
            if ok != 0 {
                locked = true;
                break;
            }
            last_code = unsafe { GetLastError() };
            if attempt + 1 < 12 {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        if !locked {
            return Err(PlatformError::Command {
                cmd: "FSCTL_LOCK_VOLUME",
                detail: format!(
                    "volume {display_name} on {disk_id} is busy (Win32 error {last_code}); close Explorer windows, terminals, or antivirus scans accessing {display_name} and try again"
                ),
            });
        }

        let mut returned = 0u32;
        let dismount_ok = unsafe {
            DeviceIoControl(
                vol_handle,
                FSCTL_DISMOUNT_VOLUME,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &raw mut returned,
                std::ptr::null_mut(),
            )
        };
        if dismount_ok == 0 {
            let code = unsafe { GetLastError() };
            return Err(PlatformError::Win32 {
                api: "FSCTL_DISMOUNT_VOLUME",
                code,
            });
        }

        locked_volumes.push(vol_file);
    }

    Ok(locked_volumes)
}

/// Query physical sector alignment via `IOCTL_STORAGE_QUERY_PROPERTY`, clamping to a safe
/// power of two in `4096..=1_048_576` so buffer sizes satisfy both 512e and 4Kn USB storage
/// bridges while rejecting bogus descriptors.
/// Query `(logical_sector_bytes, clamped_io_align)` from `StorageAccessAlignmentProperty`,
/// falling back to `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX` for `BytesPerSector` when needed.
fn query_sector_geometry(handle: HANDLE) -> (usize, usize) {
    let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    query.PropertyId = StorageAccessAlignmentProperty;
    query.QueryType = PropertyStandardQuery;
    let mut desc: STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR = unsafe { std::mem::zeroed() };
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            (&raw mut desc).cast(),
            size_of::<STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR>() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    let mut logical = 0usize;
    let mut raw_align = 4096usize;
    if ok != 0 && (returned as usize) >= size_of::<STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR>() {
        logical = desc.BytesPerLogicalSector as usize;
        raw_align = desc.BytesPerPhysicalSector.max(desc.BytesPerLogicalSector) as usize;
    }
    if logical == 0 {
        #[repr(C, align(8))]
        struct AlignedGeoBuf([u8; 256]);
        let mut geo_buf = AlignedGeoBuf([0u8; 256]);
        let mut geo_ret = 0u32;
        let geo_ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
                std::ptr::null(),
                0,
                geo_buf.0.as_mut_ptr().cast(),
                geo_buf.0.len() as u32,
                &raw mut geo_ret,
                std::ptr::null_mut(),
            )
        };
        if geo_ok != 0 && (geo_ret as usize) >= size_of::<DISK_GEOMETRY_EX>() {
            let geo =
                unsafe { std::ptr::read_unaligned(geo_buf.0.as_ptr().cast::<DISK_GEOMETRY_EX>()) };
            logical = geo.Geometry.BytesPerSector as usize;
        }
    }
    // Never fabricate 512 when both IOCTLs fail: returning 0 makes `ensure_512b_logical_sector`
    // fail closed instead of silently writing 512-byte GPT/FAT tables onto an unknown device.
    (logical, clamp_sector_alignment(raw_align))
}

/// Win32 `FVE_E_LOCKED_VOLUME` (`0x80310000`) returned when querying a locked BitLocker volume.
const ERROR_FVE_LOCKED_VOLUME_CODE: u32 = 0x8031_0000;

fn read_i64_ne(buf: &[u8], offset: usize) -> i64 {
    buf.get(offset..offset + 8)
        .and_then(|s| s.try_into().ok())
        .map(i64::from_ne_bytes)
        .unwrap_or(0)
}

/// Read-only, unprivileged scan across internal (non-USB) physical disks to find the largest
/// contiguous unallocated space available for a dual-boot Linux installation.
pub(crate) fn probe_max_internal_unallocated_bytes() -> Option<u64> {
    const ONE_MIB: u64 = 1024 * 1024;
    let sys_disks = system_disk_numbers().unwrap_or_default();
    let mut saw_internal = false;
    let mut max_unalloc = 0u64;

    for num in 0..16u32 {
        let Some(disk) = probe_physical_disk(num, &sys_disks) else {
            continue;
        };
        if disk.bus == StorageBus::Usb || disk.bus == StorageBus::Virtual || disk.size_bytes == 0 {
            continue;
        }
        let path = format!(r"\\.\PhysicalDrive{num}");
        let Some(handle) = open_metadata_handle(&path) else {
            continue;
        };

        let mut buf = vec![0u8; 16 * 1024];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_DISK_GET_DRIVE_LAYOUT_EX,
                std::ptr::null(),
                0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &raw mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || (returned as usize) < offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry)
        {
            continue;
        }
        saw_internal = true;
        let valid = &buf[..(returned as usize).min(buf.len())];
        let part_style = read_u32_ne(
            valid,
            offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionStyle),
        );
        let part_count = read_u32_ne(
            valid,
            offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionCount),
        ) as usize;

        if part_style == PARTITION_STYLE_RAW as u32 || part_count == 0 {
            max_unalloc = max_unalloc.max(disk.size_bytes);
            continue;
        }

        let (usable_start, usable_end) = if part_style == PARTITION_STYLE_GPT as u32 {
            let union_off = offset_of!(DRIVE_LAYOUT_INFORMATION_EX, Anonymous);
            let start = read_i64_ne(
                valid,
                union_off + offset_of!(DRIVE_LAYOUT_INFORMATION_GPT, StartingUsableOffset),
            );
            let len = read_i64_ne(
                valid,
                union_off + offset_of!(DRIVE_LAYOUT_INFORMATION_GPT, UsableLength),
            );
            if start >= 0 && len > 0 {
                (start as u64, (start as u64).saturating_add(len as u64))
            } else {
                (ONE_MIB, disk.size_bytes.saturating_sub(ONE_MIB))
            }
        } else {
            (ONE_MIB, disk.size_bytes)
        };

        let entries_off = offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry);
        let entry_stride = size_of::<PARTITION_INFORMATION_EX>();
        let mut occupied = Vec::new();
        for idx in 0..part_count.min(128) {
            let Some(base) = idx
                .checked_mul(entry_stride)
                .and_then(|o| entries_off.checked_add(o))
            else {
                break;
            };
            if base.saturating_add(entry_stride) > valid.len() {
                break;
            }
            let start = read_i64_ne(
                valid,
                base + offset_of!(PARTITION_INFORMATION_EX, StartingOffset),
            );
            let len = read_i64_ne(
                valid,
                base + offset_of!(PARTITION_INFORMATION_EX, PartitionLength),
            );
            if start < 0 || len <= 0 {
                continue;
            }
            let entry_union_off = base + offset_of!(PARTITION_INFORMATION_EX, Anonymous);
            if part_style == PARTITION_STYLE_MBR as u32 {
                let mbr_type = valid
                    .get(entry_union_off + offset_of!(PARTITION_INFORMATION_MBR, PartitionType))
                    .copied()
                    .unwrap_or(0);
                // Skip unused MBR slots (0x00) and extended container envelopes (0x05, 0x0F).
                if matches!(mbr_type, 0x00 | 0x05 | 0x0F) {
                    continue;
                }
            } else if part_style == PARTITION_STYLE_GPT as u32 {
                let guid_off =
                    entry_union_off + offset_of!(PARTITION_INFORMATION_GPT, PartitionType);
                if let Some(guid_bytes) = valid.get(guid_off..guid_off + 16)
                    && guid_bytes.iter().all(|&b| b == 0)
                {
                    continue;
                }
            }
            occupied.push((start as u64, len as u64));
        }

        let gap = compute_largest_unallocated_extent(usable_start, usable_end, &occupied);
        max_unalloc = max_unalloc.max(gap);
    }

    saw_internal.then_some(max_unalloc)
}

/// Detect whether any mounted fixed internal drive is a locked BitLocker volume.
pub(crate) fn has_locked_bitlocker_fixed_volume() -> bool {
    let sys_disks = system_disk_numbers().unwrap_or_default();
    let mask = unsafe { GetLogicalDrives() };
    for bit in 0..26u32 {
        if (mask & (1 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let vol_dev = format!(r"\\.\{letter}:");
        let is_internal = open_metadata_handle(&vol_dev)
            .and_then(|h| volume_disk_numbers(&h).into_iter().next())
            .and_then(|num| probe_physical_disk(num, &sys_disks))
            .is_some_and(|d| d.bus != StorageBus::Usb);
        if !is_internal {
            continue;
        }
        let root = format!(r"{letter}:\");
        let root_w = wide_nul(&root);
        let mut label_buf = [0u16; 64];
        let ok = unsafe {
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
        if ok == 0 && unsafe { GetLastError() } == ERROR_FVE_LOCKED_VOLUME_CODE {
            return true;
        }
    }
    false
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
            let is_usb = backing
                .iter()
                .filter_map(|&n| probe_physical_disk(n, &sys_disks))
                .all(|d| d.bus == StorageBus::Usb);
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
            for _ in 0..30 {
                if let Some(mount_root) = find_mounted_volume(num, &clean_label) {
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
                FILE_FLAG_WRITE_THROUGH,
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
        // the opened `phys_handle` AFTER locking/dismounting volumes and BEFORE calling
        // `IOCTL_DISK_CREATE_DISK(RAW)` to eliminate hot-plug TOCTOU races.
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

        // Verify 512-byte logical sector size on the opened handle BEFORE calling
        // `IOCTL_DISK_CREATE_DISK(RAW)` so a 4Kn enclosure never has its partition table wiped!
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

        // Reset Windows Partition Manager's partition table view to RAW so kernel write guards
        // on previously mounted partition extents do not block raw sector writes.
        let mut create_disk: CREATE_DISK = unsafe { std::mem::zeroed() };
        create_disk.PartitionStyle = PARTITION_STYLE_RAW;
        let create_ok = unsafe {
            DeviceIoControl(
                phys_handle,
                IOCTL_DISK_CREATE_DISK,
                (&raw const create_disk).cast(),
                size_of::<CREATE_DISK>() as u32,
                std::ptr::null_mut(),
                0,
                &raw mut returned,
                std::ptr::null_mut(),
            )
        };
        if create_ok == 0 {
            let code = unsafe { GetLastError() };
            return Err(PlatformError::Win32 {
                api: "IOCTL_DISK_CREATE_DISK",
                code,
            });
        }
        update_disk_properties(&phys_file)?;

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
        // Strictly read-only handle: NO volume dismount, NO write access, NO `IOCTL_DISK_CREATE_DISK`.
        let raw_h = unsafe {
            CreateFileW(
                dev_w.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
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
