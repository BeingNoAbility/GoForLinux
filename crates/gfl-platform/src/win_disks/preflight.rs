//! Windows internal disk geometry, ESP free-space, unallocated space, and BitLocker probes.

use std::mem::{offset_of, size_of};

use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FindFirstVolumeW, FindNextVolumeW, GetDiskFreeSpaceExW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DISK_GEOMETRY_EX, DRIVE_LAYOUT_INFORMATION_EX, DRIVE_LAYOUT_INFORMATION_GPT,
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, IOCTL_STORAGE_QUERY_PROPERTY,
    PARTITION_INFORMATION_EX, PARTITION_INFORMATION_GPT, PARTITION_INFORMATION_MBR,
    PARTITION_STYLE_GPT, PARTITION_STYLE_MBR, PARTITION_STYLE_RAW, PropertyStandardQuery,
    STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR, STORAGE_PROPERTY_QUERY, StorageAccessAlignmentProperty,
};

use crate::mapping::{clamp_sector_alignment, compute_largest_unallocated_extent};
use crate::{InternalDiskAnchor, StorageBus};

use super::{
    VolumeFindGuard, open_metadata_handle, probe_physical_disk, read_u32_ne, system_disk_numbers,
    volume_disk_extents, volume_disk_numbers, wide_nul,
};

pub(super) fn query_sector_geometry(handle: HANDLE) -> (usize, usize) {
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

/// Probe a single physical drive's `(largest_unallocated_bytes, has_gpt_esp)` via read-only
/// `IOCTL_DISK_GET_DRIVE_LAYOUT_EX`.
fn probe_disk_layout_stats(num: u32, size_bytes: u64) -> Option<(u64, bool)> {
    const ONE_MIB: u64 = 1024 * 1024;
    let path = format!(r"\\.\PhysicalDrive{num}");
    let handle = open_metadata_handle(&path)?;

    // 128-partition GPT layouts require ~18.5 KiB; start at 32 KiB and retry up to 128 KiB
    // on `ERROR_INSUFFICIENT_BUFFER` / `ERROR_MORE_DATA`.
    let mut buf_size = 32 * 1024usize;
    let mut buf = vec![0u8; buf_size];
    let mut returned = 0u32;
    let mut ok = 0;
    for _ in 0..3 {
        buf.resize(buf_size, 0);
        returned = 0;
        ok = unsafe {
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
        if ok != 0 {
            break;
        }
        let err = unsafe { GetLastError() };
        if (err == ERROR_INSUFFICIENT_BUFFER || err == ERROR_MORE_DATA) && buf_size < 128 * 1024 {
            buf_size = (buf_size * 2).min(128 * 1024);
        } else {
            break;
        }
    }
    if ok == 0 || (returned as usize) < offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry) {
        return None;
    }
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
        return Some((size_bytes, false));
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
            (ONE_MIB, size_bytes.saturating_sub(ONE_MIB))
        }
    } else {
        (ONE_MIB, size_bytes)
    };

    let entries_off = offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry);
    let entry_stride = size_of::<PARTITION_INFORMATION_EX>();
    let mut occupied = Vec::new();
    let mut has_esp = false;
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
            let guid_off = entry_union_off + offset_of!(PARTITION_INFORMATION_GPT, PartitionType);
            if let Some(guid_bytes) = valid.get(guid_off..guid_off + 16) {
                if guid_bytes.iter().all(|&b| b == 0) {
                    continue;
                }
                if guid_bytes == GPT_ESP_TYPE_GUID_BYTES.as_slice() {
                    has_esp = true;
                }
            }
        }
        occupied.push((start as u64, len as u64));
    }

    let gap = compute_largest_unallocated_extent(usable_start, usable_end, &occupied);
    Some((gap, has_esp))
}

/// Read-only, unprivileged scan across internal (non-USB) physical disks to find the largest
/// contiguous unallocated space available for a dual-boot Linux installation.
pub(crate) fn probe_max_internal_unallocated_bytes() -> Option<u64> {
    let sys_disks = system_disk_numbers().unwrap_or_default();
    let mut saw_internal = false;
    let mut max_unalloc = 0u64;

    for num in 0..64u32 {
        let Some(disk) = probe_physical_disk(num, &sys_disks) else {
            continue;
        };
        if matches!(
            disk.bus,
            StorageBus::Usb | StorageBus::Thunderbolt | StorageBus::Virtual
        ) || disk.size_bytes == 0
        {
            continue;
        }
        if let Some((gap, _)) = probe_disk_layout_stats(num, disk.size_bytes) {
            saw_internal = true;
            max_unalloc = max_unalloc.max(gap);
        }
    }

    saw_internal.then_some(max_unalloc)
}

/// EFI System Partition GPT type GUID (`C12A7328-F81F-11D2-BA4B-00A0C93EC93B`, mixed-endian).
const GPT_ESP_TYPE_GUID_BYTES: [u8; 16] = [
    0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
];

/// Read-only scan of the Windows system disk's EFI System Partition (`EF00`) free & total bytes
/// using `FindFirstVolumeW` + `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` + `GetDiskFreeSpaceExW` on
/// the GUID volume path (zero drive-letter assignment, zero disk mutations!).
pub(crate) fn probe_esp_free_bytes() -> Option<(u64, u64)> {
    let sys_disks = system_disk_numbers().ok()?;
    let mut esp_extents: Vec<(u32, u64)> = Vec::new();
    for &num in &sys_disks {
        let path = format!(r"\\.\PhysicalDrive{num}");
        let Some(handle) = open_metadata_handle(&path) else {
            continue;
        };
        let mut buf = vec![0u8; 64 * 1024];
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
        let valid = &buf[..(returned as usize).min(buf.len())];
        if read_u32_ne(
            valid,
            offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionStyle),
        ) != PARTITION_STYLE_GPT as u32
        {
            continue;
        }
        let part_count = read_u32_ne(
            valid,
            offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionCount),
        ) as usize;
        let entries_off = offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry);
        let stride = size_of::<PARTITION_INFORMATION_EX>();
        for idx in 0..part_count.min(128) {
            let base = entries_off + idx * stride;
            if base + stride > valid.len() {
                break;
            }
            let guid_off = base
                + offset_of!(PARTITION_INFORMATION_EX, Anonymous)
                + offset_of!(PARTITION_INFORMATION_GPT, PartitionType);
            if valid.get(guid_off..guid_off + 16) == Some(GPT_ESP_TYPE_GUID_BYTES.as_slice()) {
                let start = read_i64_ne(
                    valid,
                    base + offset_of!(PARTITION_INFORMATION_EX, StartingOffset),
                );
                if start >= 0 {
                    esp_extents.push((num, start as u64));
                }
            }
        }
    }
    if esp_extents.is_empty() {
        return None;
    }

    let mut name_buf = [0u16; 260];
    let fh = unsafe { FindFirstVolumeW(name_buf.as_mut_ptr(), name_buf.len() as u32) };
    if fh == INVALID_HANDLE_VALUE {
        return None;
    }
    let _guard = VolumeFindGuard(fh);
    loop {
        let len = name_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(name_buf.len());
        let vol_guid_slash = String::from_utf16_lossy(&name_buf[..len]);
        let vol_dev = vol_guid_slash.trim_end_matches('\\');
        if let Some(vh) = open_metadata_handle(vol_dev) {
            let exts = volume_disk_extents(&vh);
            if exts.iter().any(|e| esp_extents.contains(e)) {
                let mut free_avail = 0u64;
                let mut total_bytes = 0u64;
                let vol_w = wide_nul(&vol_guid_slash);
                let ok = unsafe {
                    GetDiskFreeSpaceExW(
                        vol_w.as_ptr(),
                        &raw mut free_avail,
                        &raw mut total_bytes,
                        std::ptr::null_mut(),
                    )
                };
                if ok != 0 && total_bytes > 0 {
                    return Some((free_avail, total_bytes));
                }
            }
        }
        let next = unsafe { FindNextVolumeW(fh, name_buf.as_mut_ptr(), name_buf.len() as u32) };
        if next == 0 {
            break;
        }
    }
    None
}

/// Read-only hardware anchor list for all internal physical drives (`preflight-report.json`).
pub(crate) fn probe_internal_disk_anchors() -> Vec<InternalDiskAnchor> {
    let sys_disks = system_disk_numbers().unwrap_or_default();
    let mut anchors = Vec::new();
    for num in 0..64u32 {
        let Some(disk) = probe_physical_disk(num, &sys_disks) else {
            continue;
        };
        if matches!(
            disk.bus,
            StorageBus::Usb | StorageBus::Thunderbolt | StorageBus::Virtual
        ) || disk.size_bytes == 0
        {
            continue;
        }
        let (unallocated_bytes, has_esp) =
            probe_disk_layout_stats(num, disk.size_bytes).unwrap_or((0, disk.is_system_disk));
        anchors.push(InternalDiskAnchor {
            disk_number: disk.disk_number,
            model: disk.model,
            serial: disk.serial,
            size_bytes: disk.size_bytes,
            unallocated_bytes,
            has_esp,
        });
    }
    anchors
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
            .is_some_and(|d| !matches!(d.bus, StorageBus::Usb | StorageBus::Thunderbolt));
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
