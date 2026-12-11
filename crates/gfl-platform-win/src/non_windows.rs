//! Non-Windows fallback implementation (used on Linux/macOS during development & CI).

use std::path::Path;

use gfl_schema::WifiConfig;

use crate::mapping::{evaluate_preflight_advisories, windows_locale_to_posix};
use crate::{
    DiskService, FirmwareMode, FormattedUsb, HostDefaults, HostInfoService, HostPreflightReport,
    PhysicalDisk, PlatformError, RawUsbDevice, RestoredUsb,
};

pub struct StubDiskService;

impl DiskService for StubDiskService {
    fn list_usb_disks(&self, _include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError> {
        Err(PlatformError::Unsupported(
            "USB physical disk enumeration is Windows-only; on Linux use `build-virtual-usb` or `write-dir`",
        ))
    }

    fn format_usb_verified(
        &self,
        _disk_id: &str,
        _label: &str,
        _allow_fixed_usb: bool,
        _expected_size: Option<u64>,
        _expected_serial: Option<&str>,
    ) -> Result<FormattedUsb, PlatformError> {
        Err(PlatformError::Unsupported(
            "USB formatting is Windows-only; on Linux use `build-virtual-usb`",
        ))
    }

    fn open_raw_usb_verified(
        &self,
        _disk_id: &str,
        _allow_fixed_usb: bool,
        _expected_size: Option<u64>,
        _expected_serial: Option<&str>,
    ) -> Result<RawUsbDevice, PlatformError> {
        Err(PlatformError::Unsupported(
            "raw Win32 physical USB writing is Windows-only; on Linux use `build-virtual-usb`",
        ))
    }

    fn restore_usb_full_capacity(
        &self,
        _disk_id: &str,
        _label: &str,
        _allow_fixed_usb: bool,
        _expected_size: Option<u64>,
        _expected_serial: Option<&str>,
    ) -> Result<RestoredUsb, PlatformError> {
        Err(PlatformError::Unsupported(
            "USB full-capacity restore via diskpart is Windows-only",
        ))
    }
}

fn is_safe_iana_tz(s: &str) -> bool {
    if s == "UTC" || s == "Etc/UTC" {
        return true;
    }
    !s.is_empty()
        && s.len() <= 64
        && s.contains('/')
        && !s.starts_with('/')
        && !s.ends_with('/')
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
}

fn timezone_from_localtime_symlink() -> Option<String> {
    let target = std::fs::read_link("/etc/localtime").ok()?;
    let lossy = target.to_string_lossy();
    let (_, tz) = lossy.split_once("zoneinfo/")?;
    let tz = tz.trim().to_string();
    is_safe_iana_tz(&tz).then_some(tz)
}

fn detect_linux_efi_and_secure_boot() -> (FirmwareMode, Option<bool>) {
    let efi_dir = Path::new("/sys/firmware/efi");
    if !efi_dir.exists() {
        let mode = if Path::new("/sys/firmware/acpi").exists()
            || Path::new("/sys/firmware/dmi").exists()
        {
            FirmwareMode::LegacyBios
        } else {
            FirmwareMode::Unknown
        };
        return (mode, None);
    }

    let efivars = efi_dir.join("efivars");
    let mut secure_boot = None;
    if let Ok(entries) = std::fs::read_dir(efivars) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("SecureBoot-")
                && let Ok(bytes) = std::fs::read(entry.path())
                && bytes.len() >= 5
            {
                // First 4 bytes are EFI variable attributes; 5th byte is the boolean value.
                secure_boot = Some(bytes[4] == 1);
                break;
            }
        }
    }
    (FirmwareMode::Uefi, secure_boot)
}

pub struct UnixHostInfoService;

impl HostInfoService for UnixHostInfoService {
    fn detect_host_defaults(&self) -> HostDefaults {
        let raw_lang = std::env::var("LC_ALL")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("LANG").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "en_US.UTF-8".to_string());
        let bcp = raw_lang
            .split('.')
            .next()
            .unwrap_or("en_US")
            .replace('_', "-");
        let (posix_locale, region_profile) = windows_locale_to_posix(&bcp);

        let timezone = std::env::var("TZ")
            .ok()
            .map(|s| s.trim_start_matches(':').trim().to_string())
            .filter(|s| is_safe_iana_tz(s))
            .or_else(|| {
                std::fs::read_to_string("/etc/timezone")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| is_safe_iana_tz(s))
            })
            .or_else(timezone_from_localtime_symlink)
            .unwrap_or_else(|| "UTC".to_string());

        HostDefaults {
            os_locale: bcp,
            posix_locale,
            timezone,
            keyboard_layout: "us".to_string(),
            keyboard_variant: None,
            region_profile,
        }
    }

    fn read_current_wifi(&self) -> Result<Option<WifiConfig>, PlatformError> {
        Ok(None)
    }

    fn run_preflight_scan(&self) -> HostPreflightReport {
        let (firmware, secure_boot) = detect_linux_efi_and_secure_boot();
        let gpus = Vec::new();
        let wifi_adapters = Vec::new();
        let advisories = evaluate_preflight_advisories(
            firmware,
            secure_boot,
            &gpus,
            false,
            None,
            None,
            &wifi_adapters,
        );
        HostPreflightReport {
            firmware,
            secure_boot,
            gpus,
            intel_rst_vmd_active: false,
            fast_startup_enabled: None,
            bitlocker_active: None,
            wifi_adapters,
            advisories,
        }
    }
}
