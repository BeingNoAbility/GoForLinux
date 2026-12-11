//! Windows physical USB disk enumeration and safe GPT + FAT32 formatting.

use std::ffi::OsStr;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeNvme, BusTypeSata, BusTypeScsi, BusTypeUsb, BusTypeVirtual, CreateFileW,
    FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, GetLogicalDrives,
    GetVolumeInformationW, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    GET_LENGTH_INFORMATION, IOCTL_DISK_GET_LENGTH_INFO, IOCTL_STORAGE_GET_DEVICE_NUMBER,
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
};

use crate::mapping::build_diskpart_script;
use crate::{
    DiskService, FormattedUsb, PhysicalDisk, PlatformError, StorageBus, check_disk_safety,
    filter_safe_usb_disks, parse_disk_number,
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

fn wide_nul(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn open_metadata_handle(path: &str) -> Option<OwnedHandle> {
    let w = wide_nul(path);
    // Access = 0 allows metadata-only IOCTLs (STORAGE_QUERY_PROPERTY, GET_DEVICE_NUMBER)
    // without requiring UAC elevation for the drive picker UI.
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

/// Find the physical drive number hosting `%SystemDrive%` (usually `C:`), so it can
/// never be touched even on Windows To Go USB installs.
fn system_disk_number() -> Option<u32> {
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let path = format!(r"\\.\{}", sys.trim_end_matches('\\'));
    let handle = open_metadata_handle(&path)?;
    let mut num: STORAGE_DEVICE_NUMBER = unsafe { std::mem::zeroed() };
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            std::ptr::null(),
            0,
            (&raw mut num).cast(),
            std::mem::size_of::<STORAGE_DEVICE_NUMBER>() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(num.DeviceNumber)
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

fn probe_physical_disk(num: u32, sys_disk: Option<u32>) -> Option<PhysicalDisk> {
    let path = format!(r"\\.\PhysicalDrive{num}");
    let handle = open_metadata_handle(&path)?;

    let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    query.PropertyId = StorageDeviceProperty;
    query.QueryType = PropertyStandardQuery;
    let mut buf = vec![0u8; 4096];
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || (returned as usize) < std::mem::size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
        return None;
    }
    let desc: STORAGE_DEVICE_DESCRIPTOR = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };

    let mut len_info: GET_LENGTH_INFORMATION = unsafe { std::mem::zeroed() };
    let mut len_ret = 0u32;
    let len_ok = unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_DISK_GET_LENGTH_INFO,
            std::ptr::null(),
            0,
            (&raw mut len_info).cast(),
            std::mem::size_of::<GET_LENGTH_INFORMATION>() as u32,
            &raw mut len_ret,
            std::ptr::null_mut(),
        )
    };
    let size_bytes = if len_ok != 0 && len_info.Length > 0 {
        len_info.Length as u64
    } else {
        0
    };

    let bus = match desc.BusType {
        x if x == BusTypeUsb => StorageBus::Usb,
        x if x == BusTypeSata => StorageBus::Sata,
        x if x == BusTypeNvme => StorageBus::Nvme,
        x if x == BusTypeScsi => StorageBus::Scsi,
        x if x == BusTypeVirtual => StorageBus::Virtual,
        x => StorageBus::Other(x as u32),
    };
    let vendor = cstr_at(&buf, desc.VendorIdOffset);
    let product = cstr_at(&buf, desc.ProductIdOffset);
    let model = match (vendor, product) {
        (Some(v), Some(p)) => format!("{v} {p}"),
        (Some(v), None) => v,
        (None, Some(p)) => p,
        (None, None) => format!("USB Drive #{num}"),
    };
    let serial = cstr_at(&buf, desc.SerialNumberOffset);

    Some(PhysicalDisk {
        disk_number: num,
        disk_id: format!("PhysicalDrive{num}"),
        model,
        serial,
        size_bytes,
        bus,
        removable: desc.RemovableMedia,
        is_system_disk: sys_disk == Some(num),
    })
}

/// Find the drive root (`E:\`) currently mounted on `disk_number` with volume label `label`.
fn find_mounted_volume(disk_number: u32, expected_label: &str) -> Option<PathBuf> {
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
        let mut num: STORAGE_DEVICE_NUMBER = unsafe { std::mem::zeroed() };
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_STORAGE_GET_DEVICE_NUMBER,
                std::ptr::null(),
                0,
                (&raw mut num).cast(),
                std::mem::size_of::<STORAGE_DEVICE_NUMBER>() as u32,
                &raw mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || num.DeviceNumber != disk_number {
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
        if vol_ok != 0 {
            let end = label_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(label_buf.len());
            let lbl = String::from_utf16_lossy(&label_buf[..end]);
            if lbl.eq_ignore_ascii_case(expected_label) {
                return Some(PathBuf::from(root));
            }
        }
    }
    None
}

impl DiskService for WindowsDiskService {
    fn list_usb_disks(&self, include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError> {
        let sys = system_disk_number();
        let mut all = Vec::new();
        for num in 0..32u32 {
            if let Some(d) = probe_physical_disk(num, sys) {
                all.push(d);
            }
        }
        Ok(filter_safe_usb_disks(all, include_fixed_usb))
    }

    fn format_usb_gpt_fat32(
        &self,
        disk_id: &str,
        label: &str,
        allow_fixed_usb: bool,
    ) -> Result<FormattedUsb, PlatformError> {
        let num = parse_disk_number(disk_id)?;
        let sys = system_disk_number();
        // Re-probe immediately before wiping to eliminate TOCTOU device-swap risks.
        let disk = probe_physical_disk(num, sys)
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
        check_disk_safety(&disk, allow_fixed_usb)?;

        let (script, part_bytes) = build_diskpart_script(num, disk.size_bytes, label);
        let mut child = Command::new("diskpart.exe")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(script.as_bytes())?;
        }
        let output = child.wait_with_output()?;
        if !output.status.success() {
            return Err(PlatformError::Command {
                cmd: "diskpart.exe",
                detail: format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                ),
            });
        }

        // Wait briefly for Windows mount manager to expose the freshly assigned drive letter.
        for _ in 0..20 {
            if let Some(mount_root) = find_mounted_volume(num, label) {
                return Ok(FormattedUsb {
                    disk_id: disk.disk_id,
                    mount_root,
                    volume_label: label.to_ascii_uppercase(),
                    partition_size_bytes: part_bytes,
                });
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }

        let code = unsafe { GetLastError() };
        Err(PlatformError::Win32 {
            api: "GetVolumeInformationW (USB mount wait)",
            code,
        })
    }
}
