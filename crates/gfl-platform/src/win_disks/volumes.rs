//! Windows USB volume enumeration, drive-letter assignment, lock/dismount with Restart Manager
//! diagnostics, and partition-table property refresh.

use std::mem::{offset_of, size_of};
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_FUNCTION, ERROR_NOT_READY, ERROR_UNRECOGNIZED_VOLUME,
    GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, FindFirstVolumeW,
    FindNextVolumeW, GetLogicalDrives, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
    GetVolumePathNamesForVolumeNameW, OPEN_EXISTING, SetVolumeMountPointW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, GUID_DEVINTERFACE_VOLUME,
    IOCTL_DISK_UPDATE_PROPERTIES,
};

use crate::{DiskVolumeInfo, PlatformError, StorageBus};

use super::{
    VOLUME_LOCK_MAX_ATTEMPTS, VOLUME_LOCK_RETRY_SLEEP, VolumeFindGuard, open_metadata_handle,
    probe_physical_disk, system_disk_numbers, volume_disk_extents, volume_disk_numbers, wide_nul,
};

pub(super) fn find_mounted_volume_infos_for_disk(disk_number: u32) -> Vec<DiskVolumeInfo> {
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
pub(super) fn find_mounted_volumes_for_disk(disk_number: u32) -> Vec<(PathBuf, String)> {
    find_mounted_volume_infos_for_disk(disk_number)
        .into_iter()
        .map(|v| (PathBuf::from(v.mount_point), v.label.unwrap_or_default()))
        .collect()
}

/// Find the drive root (`E:\`) currently mounted on `disk_number` with volume label `expected_label`.
pub(super) fn find_mounted_volume(disk_number: u32, expected_label: &str) -> Option<PathBuf> {
    let mounts = find_mounted_volumes_for_disk(disk_number);
    mounts
        .iter()
        .find(|(_, lbl)| lbl.eq_ignore_ascii_case(expected_label))
        .or_else(|| mounts.first())
        .map(|(p, _)| p.clone())
}

/// Candidate unused Windows drive letters (`D`..=`Z`, never touching `A`/`B`/`C`) given the
/// bitmask returned by `GetLogicalDrives()`.
pub(super) fn free_drive_letters_from_mask(logical_drives_mask: u32) -> Vec<char> {
    (3..26u32)
        .filter(|&bit| (logical_drives_mask & (1 << bit)) == 0)
        .map(|bit| (b'A' + bit as u8) as char)
        .collect()
}

/// Query the first existing drive mount path (e.g. `F:\`) for a volume GUID (`\\?\Volume{...}\`).
fn first_mount_path_for_volume_guid(vol_guid_trailing_slash: &str) -> Option<PathBuf> {
    let vol_w = wide_nul(vol_guid_trailing_slash);
    let mut buf = vec![0u16; 512];
    let mut ret_len = 0u32;
    let ok = unsafe {
        GetVolumePathNamesForVolumeNameW(
            vol_w.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            &raw mut ret_len,
        )
    };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(0);
    if end == 0 {
        return None;
    }
    let first = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    (!first.is_empty()).then(|| PathBuf::from(first))
}

/// When Windows Mount Manager creates a newly restored GPT volume on a fixed external USB SSD
/// (`removable == false`) without auto-assigning a drive letter (common after replacing a
/// multi-partition GPT in-place), explicitly mount the letterless volume via `SetVolumeMountPointW`
/// onto the first free drive letter (`D:\`..=`Z:\`) so File Explorer shows the restored drive.
pub(super) fn assign_drive_letter_to_restored_volume(
    disk_number: u32,
    expected_label: &str,
) -> Option<PathBuf> {
    let sys_disks = system_disk_numbers().ok()?;
    let disk = probe_physical_disk(disk_number, &sys_disks)?;
    // Strict Article II safety guard: never assign/mutate mount points on non-USB or system disks.
    if disk.is_system_disk || !matches!(disk.bus, StorageBus::Usb | StorageBus::Thunderbolt) {
        return None;
    }

    let mut preferred_guid: Option<String> = None;
    let mut fallback_guid: Option<String> = None;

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
                let backing = open_metadata_handle(&vol_dev)
                    .map(|meta| volume_disk_numbers(&meta))
                    .unwrap_or_default();
                if backing == [disk_number] {
                    if let Some(existing) = first_mount_path_for_volume_guid(&raw_vol) {
                        return Some(existing);
                    }
                    let vol_w = wide_nul(&raw_vol);
                    let mut label_buf = [0u16; 64];
                    let mut fs_buf = [0u16; 32];
                    let info_ok = unsafe {
                        GetVolumeInformationW(
                            vol_w.as_ptr(),
                            label_buf.as_mut_ptr(),
                            label_buf.len() as u32,
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                            fs_buf.as_mut_ptr(),
                            fs_buf.len() as u32,
                        )
                    };
                    if info_ok != 0 {
                        let lbl_end = label_buf
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(label_buf.len());
                        let lbl = String::from_utf16_lossy(&label_buf[..lbl_end])
                            .trim()
                            .to_string();
                        if lbl.eq_ignore_ascii_case(expected_label) {
                            preferred_guid = Some(raw_vol);
                            break;
                        }
                        if fallback_guid.is_none() {
                            fallback_guid = Some(raw_vol);
                        }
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

    let target_guid = preferred_guid.or(fallback_guid)?;
    let target_w = wide_nul(&target_guid);
    let mask = unsafe { GetLogicalDrives() };
    for letter in free_drive_letters_from_mask(mask) {
        let mount_point = format!(r"{letter}:\");
        let mount_w = wide_nul(&mount_point);
        let ok = unsafe { SetVolumeMountPointW(mount_w.as_ptr(), target_w.as_ptr()) };
        if ok != 0 {
            return Some(PathBuf::from(mount_point));
        }
    }
    None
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
fn register_volume_if_on_disk(
    disk_number: u32,
    vol_dev: String,
    display_name: String,
    targets: &mut Vec<(String, String)>,
    seen_devs: &mut Vec<String>,
    seen_extents: &mut Vec<(u32, u64)>,
) {
    let key = vol_dev.to_ascii_lowercase();
    if seen_devs.contains(&key) {
        return;
    }
    let Some(meta) = open_metadata_handle(&vol_dev) else {
        return;
    };
    let extents = volume_disk_extents(&meta);
    if !extents.iter().any(|&(d, _)| d == disk_number) {
        return;
    }
    if extents.iter().any(|e| seen_extents.contains(e)) {
        return;
    }
    seen_devs.push(key);
    seen_extents.extend(extents);
    targets.push((vol_dev, display_name));
}

pub(super) fn lock_and_dismount_usb_volumes(
    disk_number: u32,
    disk_id: &str,
) -> Result<Vec<std::fs::File>, PlatformError> {
    let mut targets: Vec<(String, String)> = Vec::new();
    let mut seen_devs: Vec<String> = Vec::new();
    let mut seen_extents: Vec<(u32, u64)> = Vec::new();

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
                register_volume_if_on_disk(
                    disk_number,
                    vol_dev.clone(),
                    vol_dev,
                    &mut targets,
                    &mut seen_devs,
                    &mut seen_extents,
                );
            }
            vol_buf.fill(0);
            let next_ok =
                unsafe { FindNextVolumeW(find_h, vol_buf.as_mut_ptr(), vol_buf.len() as u32) };
            if next_ok == 0 {
                break;
            }
        }
    }

    // 2. Also check logical drive letters (`A:`..=`Z:`), deduplicating against volume GUIDs & extents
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
        register_volume_if_on_disk(
            disk_number,
            vol_dev,
            format!("{letter}:"),
            &mut targets,
            &mut seen_devs,
            &mut seen_extents,
        );
    }

    // 3. Also enumerate `GUID_DEVINTERFACE_VOLUME` via SetupAPI to catch non-MountMgr GPT EFI
    //    System Partitions (`GFLBOOT`, `GFLTOGOEFI`, `VTOYEFI`) and hidden volumes that
    //    `FindFirstVolumeW` omits even though `volmgr.sys` created a `\Device\HarddiskVolumeX`.
    let vol_guid = GUID_DEVINTERFACE_VOLUME;
    let hdev = unsafe {
        SetupDiGetClassDevsW(
            &raw const vol_guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if hdev != -1 && hdev != 0 {
        struct VolDevInfoGuard(windows_sys::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO);
        impl Drop for VolDevInfoGuard {
            fn drop(&mut self) {
                unsafe {
                    SetupDiDestroyDeviceInfoList(self.0);
                }
            }
        }
        let _vol_guard = VolDevInfoGuard(hdev);
        let mut idx = 0u32;
        loop {
            let mut iface: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
            iface.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if unsafe {
                SetupDiEnumDeviceInterfaces(
                    hdev,
                    std::ptr::null(),
                    &raw const vol_guid,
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
            let cb_size = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            detail_buf[0..4].copy_from_slice(&cb_size.to_ne_bytes());
            if unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    hdev,
                    &raw const iface,
                    detail_buf.as_mut_ptr().cast(),
                    required,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            } == 0
            {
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
            let vol_dev = String::from_utf16_lossy(&wide_slice)
                .trim_end_matches('\\')
                .to_string();
            if !vol_dev.is_empty() {
                register_volume_if_on_disk(
                    disk_number,
                    vol_dev.clone(),
                    vol_dev,
                    &mut targets,
                    &mut seen_devs,
                    &mut seen_extents,
                );
            }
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

        let try_lock = || -> Result<(), u32> {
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
                Ok(())
            } else {
                Err(unsafe { GetLastError() })
            }
        };
        let try_dismount = || -> Result<(), u32> {
            let mut returned = 0u32;
            let ok = unsafe {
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
            if ok != 0 {
                Ok(())
            } else {
                Err(unsafe { GetLastError() })
            }
        };

        if let Err(err) = lock_and_dismount_volume_with_retries(
            disk_id,
            &display_name,
            try_lock,
            try_dismount,
            std::thread::sleep,
        ) {
            let lockers = if display_name.len() == 2 && display_name.ends_with(':') {
                let root = format!(r"{display_name}\");
                crate::win_locks::find_locking_processes_under_volume(Path::new(&root))
            } else {
                Vec::new()
            };
            if !lockers.is_empty() {
                return Err(PlatformError::UnsafeDisk {
                    disk_id: disk_id.to_string(),
                    reason: format!(
                        "{err} — processes currently holding files open on {display_name}: {}",
                        lockers.join(", ")
                    ),
                });
            }
            return Err(PlatformError::UnsafeDisk {
                disk_id: disk_id.to_string(),
                reason: format!(
                    "{err} — no specific file handles were reported by Restart Manager; close any File Explorer windows, PowerShell/Terminal tabs whose working directory is on {display_name}, or active antivirus scanners and retry"
                ),
            });
        }

        locked_volumes.push(vol_file);
    }

    Ok(locked_volumes)
}

fn is_benign_dismount_error(code: u32) -> bool {
    matches!(
        code,
        ERROR_INVALID_FUNCTION | ERROR_NOT_READY | ERROR_UNRECOGNIZED_VOLUME
    )
}

/// Acquire `FSCTL_LOCK_VOLUME` (retrying up to 5s: 25×200ms) and dismount the volume.
/// If Explorer/Defender holds a transient read handle (`ERROR_ACCESS_DENIED`), attempt a forced
/// `FSCTL_DISMOUNT_VOLUME` and re-lock before returning an actionable error.
pub(super) fn lock_and_dismount_volume_with_retries(
    disk_id: &str,
    display_name: &str,
    mut try_lock: impl FnMut() -> Result<(), u32>,
    mut try_dismount: impl FnMut() -> Result<(), u32>,
    mut sleep_fn: impl FnMut(Duration),
) -> Result<(), PlatformError> {
    let mut locked = false;
    let mut last_code = 0u32;
    for attempt in 0..VOLUME_LOCK_MAX_ATTEMPTS {
        match try_lock() {
            Ok(()) => {
                locked = true;
                break;
            }
            Err(code) => {
                last_code = code;
                if attempt + 1 < VOLUME_LOCK_MAX_ATTEMPTS {
                    sleep_fn(VOLUME_LOCK_RETRY_SLEEP);
                }
            }
        }
    }

    if !locked {
        // Forced dismount fallback when a light handle (Explorer thumbnailer / Defender scan)
        // returned `ERROR_ACCESS_DENIED` on lock attempts.
        if last_code == ERROR_ACCESS_DENIED {
            let forced_ok = match try_dismount() {
                Ok(()) => true,
                Err(code) => is_benign_dismount_error(code),
            };
            if forced_ok {
                sleep_fn(Duration::from_millis(150));
                if try_lock().is_ok() {
                    // Re-dismount while holding the lock in case Explorer triggered a transient
                    // auto-remount during the 150ms sleep window.
                    if let Err(code) = try_dismount()
                        && !is_benign_dismount_error(code)
                    {
                        return Err(PlatformError::Win32 {
                            api: "FSCTL_DISMOUNT_VOLUME",
                            code,
                        });
                    }
                    return Ok(());
                }
            }
        }
        return Err(PlatformError::Command {
            cmd: "FSCTL_LOCK_VOLUME",
            detail: format!(
                "volume {display_name} on {disk_id} is busy (Win32 error {last_code}); close Explorer windows, terminals, or antivirus scans accessing {display_name} and try again"
            ),
        });
    }

    if let Err(code) = try_dismount()
        && !is_benign_dismount_error(code)
    {
        return Err(PlatformError::Win32 {
            api: "FSCTL_DISMOUNT_VOLUME",
            code,
        });
    }
    Ok(())
}
