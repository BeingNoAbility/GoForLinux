//! Windows PnP locality, Thunderbolt/USB-UASP bridge classification, GPT ESP, and system-disk protection.

use std::mem::{offset_of, size_of};
use std::path::{Component, Prefix};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_IDW, CM_Get_Parent, CR_SUCCESS, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, SetupDiGetDevicePropertyW,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_InLocalMachineContainer, DEVPROP_TYPE_BOOLEAN,
};
use windows_sys::Win32::Foundation::{GetLastError, HANDLE};
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeNvme, BusTypeScsi, BusTypeUsb, STORAGE_BUS_TYPE,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DRIVE_LAYOUT_INFORMATION_EX, GUID_DEVINTERFACE_DISK, IOCTL_DISK_GET_DRIVE_LAYOUT_EX,
    IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY, PARTITION_INFORMATION_EX,
    PARTITION_INFORMATION_GPT, PARTITION_STYLE_GPT, PropertyStandardQuery,
    STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY,
    StorageDeviceProperty,
};
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};

use crate::PlatformError;

use super::{
    open_metadata_handle, read_u32_ne, trusted_system32_dir, volume_disk_numbers, wide_nul,
};

/// EFI System Partition GPT type GUID (`C12A7328-F81F-11D2-BA4B-00A0C93EC93B`) in mixed-endian
/// on-disk / Win32 `GUID` byte layout.
const GPT_EFI_SYSTEM_GUID_BYTES: [u8; 16] = [
    0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
];

#[derive(Debug, Clone, Copy, Default)]
struct DiskPnpLocality {
    /// `DEVPKEY_Device_InLocalMachineContainer == DEVPROP_FALSE` (device sits outside chassis).
    external_container: bool,
    /// At least one PnP ancestor has a USB / UASP / USB4 enumerator (`USB\`, `USBSTOR\`, etc.).
    parent_is_usb: bool,
    /// Device or ancestor belongs to a virtual/synthetic bus (`VMBUS\`, `ROOT\`, `SWD\`).
    is_virtual_bus: bool,
}

pub(super) fn classify_pnp_ancestor_ids(dev_path: &str, ancestor_ids: &[String]) -> (bool, bool) {
    let mut parent_is_usb = false;
    let mut is_virtual_bus = false;
    let path_up = dev_path.to_ascii_uppercase();
    if path_up.contains("VMBUS") || path_up.contains("SWD#") {
        is_virtual_bus = true;
    }
    if path_up.contains("USBSTOR#") || path_up.contains("UASPSTOR#") {
        parent_is_usb = true;
    }
    for id in ancestor_ids {
        let up = id.trim().to_ascii_uppercase();
        if up.starts_with("VMBUS\\")
            || up.starts_with("ROOT\\ISCSIPRT")
            || up.starts_with("ROOT\\SPACEPORT")
            || up.starts_with("SWD\\")
        {
            is_virtual_bus = true;
        }
        if up.starts_with("USB\\")
            || up.starts_with("USBSTOR\\")
            || up.starts_with("USB4\\")
            || up.starts_with("UASPSTOR\\")
        {
            parent_is_usb = true;
        }
    }
    (parent_is_usb, is_virtual_bus)
}

fn collect_pnp_ancestor_ids(start_dev_inst: u32) -> Vec<String> {
    let mut ids = Vec::new();
    let mut cur = start_dev_inst;
    for _ in 0..8 {
        let mut buf = [0u16; 260];
        if unsafe { CM_Get_Device_IDW(cur, buf.as_mut_ptr(), buf.len() as u32, 0) } == CR_SUCCESS {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..end]);
            if !s.is_empty() {
                ids.push(s);
            }
        }
        let mut parent = 0u32;
        if unsafe { CM_Get_Parent(&raw mut parent, cur, 0) } != CR_SUCCESS || parent == cur {
            break;
        }
        cur = parent;
    }
    ids
}

/// Query Windows SetupAPI / PnP topology for `PhysicalDrive{disk_number}` to distinguish:
/// - External Thunderbolt / USB4 NVMe enclosures (`external_container && !is_virtual_bus`, even
///   when `DeviceHotplug == false` under Windows "Better performance" policy);
/// - External USB UASP SSD enclosures reporting `BusTypeScsi` (`external_container && parent_is_usb
///   && !is_virtual_bus`), while keeping Hyper-V SCSI (`VMBUS\`), iSCSI, and internal SCSI blocked.
///
/// Fails closed (`None`) whenever SetupAPI cannot prove external locality.
fn query_disk_pnp_locality(disk_number: u32) -> Option<DiskPnpLocality> {
    let disk_guid = GUID_DEVINTERFACE_DISK;
    let hdev = unsafe {
        SetupDiGetClassDevsW(
            &raw const disk_guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if hdev == -1 || hdev == 0 {
        return None;
    }

    struct DevInfoGuard(windows_sys::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO);
    impl Drop for DevInfoGuard {
        fn drop(&mut self) {
            unsafe {
                SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }
    let _guard = DevInfoGuard(hdev);

    let mut idx = 0u32;
    loop {
        let mut iface: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
        iface.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        if unsafe {
            SetupDiEnumDeviceInterfaces(
                hdev,
                std::ptr::null(),
                &raw const disk_guid,
                idx,
                &raw mut iface,
            )
        } == 0
        {
            break;
        }
        idx += 1;

        let mut required = 0u32;
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                hdev,
                &raw const iface,
                std::ptr::null_mut(),
                0,
                &raw mut required,
                std::ptr::null_mut(),
            );
        }
        if required == 0 || required > 65_536 {
            continue;
        }
        let mut detail_buf = vec![0u8; required as usize];
        let mut dev_info: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
        dev_info.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        let cb_size = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        detail_buf[0..4].copy_from_slice(&cb_size.to_ne_bytes());

        let ok = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                hdev,
                &raw const iface,
                detail_buf.as_mut_ptr().cast(),
                required,
                std::ptr::null_mut(),
                &raw mut dev_info,
            )
        };
        if ok == 0 {
            continue;
        }
        let path_off = offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        if path_off >= detail_buf.len() {
            continue;
        }
        let wide_slice: Vec<u16> = detail_buf[path_off..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_ne_bytes(c))
            .take_while(|&u| u != 0)
            .collect();
        let dev_path = String::from_utf16_lossy(&wide_slice);
        let Some(handle) = open_metadata_handle(&dev_path) else {
            continue;
        };
        let mut dev_num: STORAGE_DEVICE_NUMBER = unsafe { std::mem::zeroed() };
        let mut ret = 0u32;
        let num_ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_STORAGE_GET_DEVICE_NUMBER,
                std::ptr::null(),
                0,
                (&raw mut dev_num).cast(),
                size_of::<STORAGE_DEVICE_NUMBER>() as u32,
                &raw mut ret,
                std::ptr::null_mut(),
            )
        };
        if num_ok == 0 || dev_num.DeviceNumber != disk_number {
            continue;
        }

        let mut prop_type = 0u32;
        let mut in_local_container = 1u8;
        let prop_key = DEVPKEY_Device_InLocalMachineContainer;
        let prop_ok = unsafe {
            SetupDiGetDevicePropertyW(
                hdev,
                &raw const dev_info,
                &raw const prop_key,
                &raw mut prop_type,
                &raw mut in_local_container,
                1,
                std::ptr::null_mut(),
                0,
            )
        };
        let external_container =
            prop_ok != 0 && prop_type == DEVPROP_TYPE_BOOLEAN && in_local_container == 0;
        let ancestors = collect_pnp_ancestor_ids(dev_info.DevInst);
        let (parent_is_usb, is_virtual_bus) = classify_pnp_ancestor_ids(&dev_path, &ancestors);
        return Some(DiskPnpLocality {
            external_container,
            parent_is_usb,
            is_virtual_bus,
        });
    }
    None
}

pub(super) fn is_external_thunderbolt_nvme(disk_number: u32) -> bool {
    query_disk_pnp_locality(disk_number)
        .is_some_and(|loc| loc.external_container && !loc.is_virtual_bus)
}

pub(super) fn is_external_usb_uasp_scsi(disk_number: u32) -> bool {
    query_disk_pnp_locality(disk_number)
        .is_some_and(|loc| loc.external_container && loc.parent_is_usb && !loc.is_virtual_bus)
}

/// Returns `true` if `handle` has a GPT EFI System Partition on an internal (non-USB/non-Thunderbolt)
/// disk, so multi-disk Windows PCs whose UEFI ESP lives on a separate internal disk from `C:`
/// always protect that boot disk.
fn internal_disk_hosts_gpt_esp(num: u32, handle: HANDLE) -> bool {
    let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    query.PropertyId = StorageDeviceProperty;
    query.QueryType = PropertyStandardQuery;
    let mut desc_buf = vec![0u8; 4096];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            desc_buf.as_mut_ptr().cast(),
            desc_buf.len() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || (returned as usize) < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
        return false;
    }
    let valid_desc = &desc_buf[..(returned as usize).min(desc_buf.len())];
    let raw_bus =
        read_u32_ne(valid_desc, offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType)) as STORAGE_BUS_TYPE;
    if raw_bus == BusTypeUsb {
        return false;
    }
    if raw_bus == BusTypeNvme && is_external_thunderbolt_nvme(num) {
        return false;
    }
    if raw_bus == BusTypeScsi && is_external_usb_uasp_scsi(num) {
        return false;
    }

    // 32 KiB comfortably holds a full 128-partition GPT `DRIVE_LAYOUT_INFORMATION_EX` (~18.5 KiB).
    let mut layout_buf = vec![0u8; 32 * 1024];
    let mut layout_ret = 0u32;
    let layout_ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_DISK_GET_DRIVE_LAYOUT_EX,
            std::ptr::null(),
            0,
            layout_buf.as_mut_ptr().cast(),
            layout_buf.len() as u32,
            &raw mut layout_ret,
            std::ptr::null_mut(),
        )
    };
    if layout_ok == 0
        || (layout_ret as usize) < offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry)
    {
        return false;
    }
    let valid = &layout_buf[..(layout_ret as usize).min(layout_buf.len())];
    let part_style = read_u32_ne(
        valid,
        offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionStyle),
    );
    if part_style != PARTITION_STYLE_GPT as u32 {
        return false;
    }
    let part_count = read_u32_ne(
        valid,
        offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionCount),
    ) as usize;
    let entries_off = offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry);
    let entry_stride = size_of::<PARTITION_INFORMATION_EX>();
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
        let guid_off = base
            + offset_of!(PARTITION_INFORMATION_EX, Anonymous)
            + offset_of!(PARTITION_INFORMATION_GPT, PartitionType);
        if valid.get(guid_off..guid_off + 16) == Some(&GPT_EFI_SYSTEM_GUID_BYTES) {
            return true;
        }
    }
    false
}

/// Collect drive letters referenced by `ExistingPageFiles` (e.g., `\??\D:\pagefile.sys`).
fn active_pagefile_drive_letters() -> Vec<char> {
    let subkey = wide_nul(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management");
    let mut key = std::ptr::null_mut();
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            KEY_READ,
            &raw mut key,
        )
    } != 0
    {
        return Vec::new();
    }
    let val_name = wide_nul("ExistingPageFiles");
    let mut needed = 0u32;
    let mut ty = 0u32;
    let mut letters = Vec::new();
    if unsafe {
        RegQueryValueExW(
            key,
            val_name.as_ptr(),
            std::ptr::null(),
            &raw mut ty,
            std::ptr::null_mut(),
            &raw mut needed,
        )
    } == 0
        && (4..=16_384).contains(&needed)
    {
        let mut raw = vec![0u8; needed as usize];
        if unsafe {
            RegQueryValueExW(
                key,
                val_name.as_ptr(),
                std::ptr::null(),
                &raw mut ty,
                raw.as_mut_ptr(),
                &raw mut needed,
            )
        } == 0
        {
            let units: Vec<u16> = raw[..(needed as usize).min(raw.len())]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| u16::from_ne_bytes(c))
                .collect();
            for chunk in units.split(|&u| u == 0) {
                if chunk.is_empty() {
                    continue;
                }
                let s = String::from_utf16_lossy(chunk);
                let trimmed = s.trim().strip_prefix(r"\??\").unwrap_or(s.trim());
                let bytes = trimmed.as_bytes();
                if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                    let ch = (bytes[0] as char).to_ascii_uppercase();
                    if !letters.contains(&ch) {
                        letters.push(ch);
                    }
                }
            }
        }
    }
    unsafe {
        RegCloseKey(key);
    }
    letters
}

/// Find every physical drive number hosting the Windows system volume (usually `C:`), active
/// pagefiles, or an internal GPT EFI System Partition (ESP).
/// Fails closed if the system volume cannot be resolved so we never guess `is_system_disk = false`.
pub(super) fn system_disk_numbers() -> Result<Vec<u32>, PlatformError> {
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
    let mut nums = volume_disk_numbers(&handle);
    if nums.is_empty() {
        let code = unsafe { GetLastError() };
        return Err(PlatformError::Win32 {
            api: "IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS(SystemVolume)",
            code,
        });
    }

    for pf_letter in active_pagefile_drive_letters() {
        let pf_vol = format!(r"\\.\{pf_letter}:");
        if let Some(pf_h) = open_metadata_handle(&pf_vol) {
            for n in volume_disk_numbers(&pf_h) {
                if !nums.contains(&n) {
                    nums.push(n);
                }
            }
        }
    }

    for num in 0..64u32 {
        if nums.contains(&num) {
            continue;
        }
        let disk_path = format!(r"\\.\PhysicalDrive{num}");
        if let Some(dh) = open_metadata_handle(&disk_path)
            && internal_disk_hosts_gpt_esp(num, dh.0)
        {
            nums.push(num);
        }
    }

    Ok(nums)
}
