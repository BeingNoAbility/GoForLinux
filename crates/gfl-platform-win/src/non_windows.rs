//! Unix host detection (`UnixHostInfoService`) and fallback `StubDiskService` for non-Linux/macOS
//! Unix targets.

#[cfg(not(target_os = "macos"))]
use std::path::Path;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
use std::path::PathBuf;

use gfl_schema::WifiConfig;

#[cfg(not(target_os = "macos"))]
use crate::mapping::infer_oem_boot_hotkey;
use crate::mapping::{evaluate_preflight_advisories_with_storage, windows_locale_to_posix};
use crate::{
    DetectedGpu, FirmwareMode, GpuVendor, HostDefaults, HostInfoService, HostPreflightReport,
    PlatformError,
};
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
use crate::{
    DiskService, FormattedUsb, MountedVentoyVolume, PhysicalDisk, RawUsbDevice, RestoredUsb,
};

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub struct StubDiskService;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl DiskService for StubDiskService {
    fn list_usb_disks(&self, _include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError> {
        Err(PlatformError::Unsupported(
            "USB physical disk enumeration is supported on Windows, Linux, and macOS",
        ))
    }

    fn list_ventoy_volumes(&self) -> Vec<MountedVentoyVolume> {
        let mut out = Vec::new();
        for base in ["/media", "/run/media", "/mnt"] {
            let Ok(entries) = std::fs::read_dir(base) else {
                continue;
            };
            for entry in entries.flatten().take(32) {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.eq_ignore_ascii_case("ventoy") && path.is_dir() {
                    out.push(MountedVentoyVolume {
                        root_path: path,
                        volume_label: name,
                        free_bytes: 0,
                        total_bytes: 0,
                    });
                    continue;
                }
                if let Ok(sub_entries) = std::fs::read_dir(&path) {
                    for sub in sub_entries.flatten().take(16) {
                        let sub_name = sub.file_name().to_string_lossy().into_owned();
                        let sub_path: PathBuf = sub.path();
                        if sub_name.eq_ignore_ascii_case("ventoy") && sub_path.is_dir() {
                            out.push(MountedVentoyVolume {
                                root_path: sub_path,
                                volume_label: sub_name,
                                free_bytes: 0,
                                total_bytes: 0,
                            });
                        }
                    }
                }
            }
        }
        out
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
            "USB formatting is supported on Windows, Linux, and macOS",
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
            "raw physical USB writing is supported on Windows, Linux, and macOS",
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
            "USB full-capacity restore is supported on Windows, Linux, and macOS",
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

fn detect_unix_xkb_layout() -> (String, Option<String>) {
    if let Ok(kb) = std::fs::read_to_string("/etc/default/keyboard") {
        let mut layout = None;
        let mut variant = None;
        for line in kb.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("XKBLAYOUT=") {
                let val = rest
                    .trim_matches('"')
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim();
                if !val.is_empty()
                    && val.len() <= 16
                    && val
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    layout = Some(val.to_string());
                }
            } else if let Some(rest) = trimmed.strip_prefix("XKBVARIANT=") {
                let val = rest
                    .trim_matches('"')
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim();
                if !val.is_empty()
                    && val.len() <= 24
                    && val
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    variant = Some(val.to_string());
                }
            }
        }
        if let Some(l) = layout {
            return (l, variant);
        }
    }
    if let Ok(vc) = std::fs::read_to_string("/etc/vconsole.conf") {
        for line in vc.lines() {
            if let Some(rest) = line.trim().strip_prefix("KEYMAP=") {
                let val = rest
                    .trim_matches('"')
                    .split('-')
                    .next()
                    .unwrap_or("")
                    .trim();
                if !val.is_empty() && val.len() <= 8 && val.chars().all(|c| c.is_ascii_alphabetic())
                {
                    return (val.to_ascii_lowercase(), None);
                }
            }
        }
    }
    ("us".to_string(), None)
}

fn detect_unix_efi_and_secure_boot() -> (FirmwareMode, Option<bool>) {
    #[cfg(target_os = "macos")]
    {
        (FirmwareMode::Uefi, None)
    }

    #[cfg(not(target_os = "macos"))]
    {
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
}

fn detect_linux_pci_gpus() -> Vec<DetectedGpu> {
    let Ok(entries) = std::fs::read_dir("/sys/bus/pci/devices") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(class_hex) = std::fs::read_to_string(dir.join("class")) else {
            continue;
        };
        let class_trimmed = class_hex.trim();
        // PCI Base Class `0x03` = Display controller (`0x0300xx` VGA, `0x0302xx` 3D, `0x0380xx` Display).
        if !class_trimmed.starts_with("0x03") {
            continue;
        }
        let vendor_hex = std::fs::read_to_string(dir.join("vendor"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let device_hex = std::fs::read_to_string(dir.join("device"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let (vendor, label) = match vendor_hex.as_str() {
            "0x10de" => (GpuVendor::Nvidia, "NVIDIA PCI Graphics Adapter"),
            "0x1002" => (GpuVendor::Amd, "AMD Radeon PCI Graphics Adapter"),
            "0x8086" => (GpuVendor::Intel, "Intel Graphics Adapter"),
            _ => (GpuVendor::Other, "PCI Display Controller"),
        };
        let bdf = entry.file_name().to_string_lossy().into_owned();
        let pnp = if !vendor_hex.is_empty() && !device_hex.is_empty() {
            Some(format!("PCI\\{bdf}:{vendor_hex}:{device_hex}"))
        } else {
            Some(bdf)
        };
        out.push(DetectedGpu {
            name: format!("{label} ({device_hex})"),
            vendor,
            pnp_id: pnp,
        });
    }
    out
}

fn detect_linux_dmi_oem_hotkey() -> (Option<String>, Option<String>) {
    #[cfg(target_os = "macos")]
    {
        (
            Some("Apple".to_string()),
            Some("Option (Alt) / Power Hold".to_string()),
        )
    }

    #[cfg(not(target_os = "macos"))]
    {
        let read_dmi = |name: &str| -> Option<String> {
            std::fs::read_to_string(Path::new("/sys/class/dmi/id").join(name))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let vendor = read_dmi("sys_vendor").or_else(|| read_dmi("board_vendor"));
        let product = read_dmi("product_name");
        let Some(raw_vendor) = vendor else {
            return (None, None);
        };
        if let Some((brand, key)) = infer_oem_boot_hotkey(&raw_vendor, product.as_deref()) {
            (Some(brand.to_string()), Some(key.to_string()))
        } else {
            (Some(raw_vendor), None)
        }
    }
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

        let (keyboard_layout, keyboard_variant) = detect_unix_xkb_layout();

        HostDefaults {
            os_locale: bcp,
            posix_locale,
            timezone,
            keyboard_layout,
            keyboard_variant,
            region_profile,
        }
    }

    fn read_current_wifi(&self) -> Result<Option<WifiConfig>, PlatformError> {
        Ok(None)
    }

    fn run_preflight_scan(&self) -> HostPreflightReport {
        let (firmware, secure_boot) = detect_unix_efi_and_secure_boot();
        let (system_manufacturer, boot_menu_hotkey) = detect_linux_dmi_oem_hotkey();
        let gpus = detect_linux_pci_gpus();
        let wifi_adapters = Vec::new();
        let advisories = evaluate_preflight_advisories_with_storage(
            firmware,
            secure_boot,
            &gpus,
            false,
            None,
            None,
            &wifi_adapters,
            None,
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
            system_manufacturer,
            boot_menu_hotkey,
            max_internal_unallocated_bytes: None,
        }
    }
}
