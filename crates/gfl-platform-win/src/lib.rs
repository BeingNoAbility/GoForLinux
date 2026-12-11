//! # gfl-platform-win
//!
//! Isolates all Windows-specific disk and host-detection calls behind small cross-platform
//! traits so the rest of GoForLinux compiles and tests cleanly on Linux/CI while still
//! cross-compiling every Win32 call for `x86_64-pc-windows-gnu` and MSVC.
//!
//! Safety invariants enforced for USB flashing:
//! 1. Only `BusTypeUsb` drives are ever eligible.
//! 2. The physical disk hosting `%SystemDrive%` is **always** blocked (even on Windows To Go).
//! 3. Non-removable USB disks (external SSDs/HDDs) are hidden unless the caller explicitly
//!    opts in with `include_fixed_usb = true` and passes `allow_fixed_usb = true` to format.
//! 4. Immediately before formatting, the target disk is re-probed to prevent TOCTOU swaps.

pub mod mapping;

#[cfg(not(windows))]
mod non_windows;
#[cfg(windows)]
mod win_disks;
#[cfg(windows)]
mod win_host;

use std::path::PathBuf;

use gfl_schema::{RegionProfile, WifiConfig};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("operation not supported on this platform: {0}")]
    Unsupported(&'static str),
    #[error("disk `{disk_id}` refused by safety guard: {reason}")]
    UnsafeDisk { disk_id: String, reason: String },
    #[error("disk `{0}` not found")]
    DiskNotFound(String),
    #[error("Windows API `{api}` failed (code {code})")]
    Win32 { api: &'static str, code: u32 },
    #[error("command `{cmd}` failed: {detail}")]
    Command { cmd: &'static str, detail: String },
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// Bus type reported by Windows `STORAGE_BUS_TYPE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageBus {
    Usb,
    Sata,
    Nvme,
    Scsi,
    Virtual,
    Other(u32),
}

/// Metadata for one physical drive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalDisk {
    /// Windows physical drive number (`\\.\PhysicalDrive{disk_number}`).
    pub disk_number: u32,
    /// Stable identifier used in `UserIntent.output.target_disk_id` (e.g. `PhysicalDrive2`).
    pub disk_id: String,
    pub model: String,
    pub serial: Option<String>,
    pub size_bytes: u64,
    pub bus: StorageBus,
    pub removable: bool,
    pub is_system_disk: bool,
}

/// Result of formatting a USB stick into GPT + FAT32.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedUsb {
    pub disk_id: String,
    /// Root directory of the mounted FAT32 volume (e.g. `E:\`).
    pub mount_root: PathBuf,
    pub volume_label: String,
    pub partition_size_bytes: u64,
}

/// Host settings detected on the current machine to pre-fill the wizard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDefaults {
    /// Raw OS locale tag (e.g. `en-US`, `de-DE`, `zh-CN`).
    pub os_locale: String,
    /// POSIX UTF-8 locale (e.g. `en_US.UTF-8`).
    pub posix_locale: String,
    /// IANA timezone (e.g. `Europe/Berlin`).
    pub timezone: String,
    /// XKB keyboard layout (e.g. `de`, `us`).
    pub keyboard_layout: String,
    pub keyboard_variant: Option<String>,
    pub region_profile: RegionProfile,
}

/// Hard safety gate shared by both the enumerator and the formatter.
pub fn check_disk_safety(disk: &PhysicalDisk, allow_fixed_usb: bool) -> Result<(), PlatformError> {
    if disk.is_system_disk {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk.disk_id.clone(),
            reason: "cannot touch the physical disk hosting the operating system".into(),
        });
    }
    if disk.bus != StorageBus::Usb {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk.disk_id.clone(),
            reason: format!("disk bus is {:?}, not USB", disk.bus),
        });
    }
    if !disk.removable && !allow_fixed_usb {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk.disk_id.clone(),
            reason: "external fixed USB drives (HDD/SSD) require explicit opt-in".into(),
        });
    }
    // Reject tiny (< 4 GiB) drives that cannot hold a desktop Linux ISO.
    const MIN_USB_BYTES: u64 = 4 * 1024 * 1024 * 1024;
    if disk.size_bytes < MIN_USB_BYTES {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk.disk_id.clone(),
            reason: format!(
                "drive is too small ({:.1} GiB); at least 8 GiB is recommended",
                disk.size_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
            ),
        });
    }
    Ok(())
}

/// Filter a list of all physical disks down to safe USB targets.
pub fn filter_safe_usb_disks(
    disks: Vec<PhysicalDisk>,
    include_fixed_usb: bool,
) -> Vec<PhysicalDisk> {
    disks
        .into_iter()
        .filter(|d| check_disk_safety(d, include_fixed_usb).is_ok())
        .collect()
}

/// Parse `PhysicalDrive2` (case-insensitive) or `"2"` into a drive number.
pub fn parse_disk_number(disk_id: &str) -> Result<u32, PlatformError> {
    let trimmed = disk_id.trim();
    let num_str = trimmed.strip_prefix(r"\\.\").unwrap_or(trimmed);
    let num_str = if num_str.len() >= 13 && num_str[..13].eq_ignore_ascii_case("physicaldrive") {
        &num_str[13..]
    } else {
        num_str
    };
    num_str
        .parse::<u32>()
        .map_err(|_| PlatformError::DiskNotFound(disk_id.to_string()))
}

pub trait DiskService: Send + Sync {
    /// List physical USB disks that pass safety checks.
    fn list_usb_disks(&self, include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError>;

    /// Wipe and format the specified USB disk as GPT + FAT32 (`VOLUME_LABEL`), returning
    /// its mounted drive root so `gfl_usb::write_to_directory` can populate it.
    fn format_usb_gpt_fat32(
        &self,
        disk_id: &str,
        label: &str,
        allow_fixed_usb: bool,
    ) -> Result<FormattedUsb, PlatformError>;
}

pub trait HostInfoService: Send + Sync {
    /// Detect locale, timezone, keyboard layout and region profile from the host OS.
    fn detect_host_defaults(&self) -> HostDefaults;

    /// Opt-in: read the currently connected Wi-Fi SSID and WPA passphrase from the host OS.
    /// Returns `Ok(None)` if not connected to Wi-Fi.
    fn read_current_wifi(&self) -> Result<Option<WifiConfig>, PlatformError>;
}

pub fn native_disk_service() -> Box<dyn DiskService> {
    #[cfg(windows)]
    {
        Box::new(win_disks::WindowsDiskService)
    }
    #[cfg(not(windows))]
    {
        Box::new(non_windows::StubDiskService)
    }
}

pub fn native_host_service() -> Box<dyn HostInfoService> {
    #[cfg(windows)]
    {
        Box::new(win_host::WindowsHostInfoService)
    }
    #[cfg(not(windows))]
    {
        Box::new(non_windows::UnixHostInfoService)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(num: u32, bus: StorageBus, removable: bool, system: bool, gib: u64) -> PhysicalDisk {
        PhysicalDisk {
            disk_number: num,
            disk_id: format!("PhysicalDrive{num}"),
            model: format!("Drive {num}"),
            serial: None,
            size_bytes: gib * 1024 * 1024 * 1024,
            bus,
            removable,
            is_system_disk: system,
        }
    }

    #[test]
    fn safety_filter_blocks_system_nvme_and_tiny_drives() {
        let all = vec![
            disk(0, StorageBus::Nvme, false, true, 1000),
            disk(1, StorageBus::Sata, false, false, 2000),
            disk(2, StorageBus::Usb, true, true, 64), // Windows To Go: MUST be blocked
            disk(3, StorageBus::Usb, false, false, 512), // External USB SSD
            disk(4, StorageBus::Usb, true, false, 32), // Normal USB stick
            disk(5, StorageBus::Usb, true, false, 2), // Too small
        ];
        let safe: Vec<u32> = filter_safe_usb_disks(all.clone(), false)
            .iter()
            .map(|d| d.disk_number)
            .collect();
        assert_eq!(safe, [4]);
        let with_fixed: Vec<u32> = filter_safe_usb_disks(all, true)
            .iter()
            .map(|d| d.disk_number)
            .collect();
        assert_eq!(with_fixed, [3, 4]);
    }

    #[test]
    fn parses_disk_ids() {
        assert_eq!(parse_disk_number("PhysicalDrive2").unwrap(), 2);
        assert_eq!(parse_disk_number("PHYSICALDRIVE10").unwrap(), 10);
        assert_eq!(parse_disk_number(r"\\.\PhysicalDrive3").unwrap(), 3);
        assert_eq!(parse_disk_number("4").unwrap(), 4);
        assert!(parse_disk_number("C:").is_err());
    }
}
