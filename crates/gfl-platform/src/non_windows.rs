//! Zero-privilege Unix (Linux & macOS) host pre-flight hardware & locale scanner
//! (`UnixHostInfoService`), plus fallback `StubDiskService` for non-Linux/macOS Unix targets.

use std::path::{Path, PathBuf};

use gfl_schema::WifiConfig;

#[cfg(any(not(target_os = "macos"), test))]
use crate::linux_sysfs::{
    detect_linux_dmi_oem_hotkey_at, detect_linux_intel_vmd_at, parse_proc_meminfo_total_bytes,
    scan_linux_internal_disks_at, scan_linux_pci_gpus_at, scan_linux_wifi_adapters_at,
};
#[cfg(any(target_os = "macos", test))]
use crate::macos_disks::parse_plist_xml;
use crate::mapping::{
    PreflightSignals, evaluate_preflight_advisories_from_signals, windows_locale_to_posix,
};
#[cfg(any(target_os = "macos", test))]
use crate::{DetectedGpu, GpuVendor};
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
use crate::{
    DiskService, MountedVentoyVolume, PhysicalDisk, RawUsbDevice, UsbSpeedBenchmarkReport,
};
use crate::{FirmwareMode, HostDefaults, HostInfoService, HostPreflightReport, PlatformError};
#[cfg(any(target_os = "macos", test))]
use plist::Value as PlistValue;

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

    fn open_raw_usb_readonly(
        &self,
        _disk_id: &str,
        _allow_fixed_usb: bool,
        _expected_size: Option<u64>,
        _expected_serial: Option<&str>,
    ) -> Result<RawUsbDevice, PlatformError> {
        Err(PlatformError::Unsupported(
            "raw physical USB verification is supported on Windows, Linux, and macOS",
        ))
    }

    fn benchmark_usb_for_togo(
        &self,
        _disk_id: &str,
        _allow_fixed_usb: bool,
        _expected_size: Option<u64>,
        _expected_serial: Option<&str>,
    ) -> Result<UsbSpeedBenchmarkReport, PlatformError> {
        Err(PlatformError::Unsupported(
            "USB 4K benchmark is supported on Windows, Linux, and macOS",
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

/// Normalize a POSIX `LC_ALL`/`LANG` or macOS `AppleLocale` string (`"zh_CN.UTF-8"`,
/// `"zh_CN@currency=CNY"`, `"zh-Hans_CN"`, `"ja_JP"`, `"ko_KR"`) into a BCP-47 tag (`"zh-CN"`,
/// `"ja-JP"`, `"ko-KR"`), returning `None` for non-regional placeholders (`"C"`, `"POSIX"`, `"UTF-8"`).
pub(crate) fn normalize_unix_or_apple_locale(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    let without_enc = trimmed.split('.').next().unwrap_or("");
    let base = without_enc.split('@').next().unwrap_or("").trim();
    if base.is_empty()
        || base.eq_ignore_ascii_case("C")
        || base.eq_ignore_ascii_case("POSIX")
        || base.eq_ignore_ascii_case("UTF-8")
        || base.eq_ignore_ascii_case("UTF8")
    {
        return None;
    }
    Some(base.replace('_', "-"))
}

#[cfg(target_os = "macos")]
fn query_macos_apple_locale() -> Option<String> {
    let out = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLocale"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    normalize_unix_or_apple_locale(&text)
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
        const EFI_SECURE_BOOT_VAR: &str = "SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";
        if let Ok(entries) = std::fs::read_dir(efivars) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_string_lossy() == EFI_SECURE_BOOT_VAR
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

#[cfg(any(target_os = "macos", test))]
fn parse_pci_hex4(raw: &str) -> Option<String> {
    let stripped = raw
        .trim()
        .strip_prefix("0x")
        .or_else(|| raw.trim().strip_prefix("0X"))
        .unwrap_or(raw.trim());
    if stripped.is_empty() || stripped.len() > 4 || !stripped.chars().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    Some(format!("{:0>4}", stripped.to_ascii_uppercase()))
}

#[cfg(test)]
pub(crate) fn scan_linux_max_internal_unallocated_at(sys_root: &Path) -> Option<u64> {
    scan_linux_internal_disks_at(sys_root).0
}

#[cfg(any(target_os = "macos", test))]
fn collect_spdisplays_gpus_rec(node: &PlistValue, out: &mut Vec<DetectedGpu>) {
    match node {
        PlistValue::Array(items) => {
            for item in items {
                collect_spdisplays_gpus_rec(item, out);
            }
        }
        PlistValue::Dictionary(dict) => {
            let dev_type = dict
                .get("sppci_device_type")
                .and_then(PlistValue::as_string);
            let model = dict.get("sppci_model").and_then(PlistValue::as_string);
            if dev_type == Some("spdisplays_gpu") || model.is_some() {
                let name = model
                    .or_else(|| dict.get("_name").and_then(PlistValue::as_string))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Apple Graphics")
                    .to_string();
                let vendor_raw = dict
                    .get("spdisplays_vendor")
                    .and_then(PlistValue::as_string)
                    .unwrap_or("");
                let combined_up = format!("{name} {vendor_raw}").to_ascii_uppercase();
                let vendor = if combined_up.contains("NVIDIA")
                    || combined_up.contains("GEFORCE")
                    || combined_up.contains("0X10DE")
                {
                    GpuVendor::Nvidia
                } else if combined_up.contains("AMD")
                    || combined_up.contains("RADEON")
                    || combined_up.contains("0X1002")
                {
                    GpuVendor::Amd
                } else if combined_up.contains("INTEL") || combined_up.contains("0X8086") {
                    GpuVendor::Intel
                } else {
                    GpuVendor::Other
                };

                let pnp_id = dict
                    .get("spdisplays_vendor-id")
                    .and_then(PlistValue::as_string)
                    .and_then(parse_pci_hex4)
                    .zip(
                        dict.get("spdisplays_device-id")
                            .and_then(PlistValue::as_string)
                            .and_then(parse_pci_hex4),
                    )
                    .map(|(v, d)| format!("PCI\\VEN_{v}&DEV_{d}"));

                if !out
                    .iter()
                    .any(|g| g.name == name && g.vendor == vendor && g.pnp_id == pnp_id)
                {
                    out.push(DetectedGpu {
                        name,
                        vendor,
                        pnp_id,
                    });
                }
            }

            // Recurse into `_items`, skipping `spdisplays_ndrvs` monitor arrays.
            if let Some(items) = dict.get("_items") {
                collect_spdisplays_gpus_rec(items, out);
            }
        }
        _ => {}
    }
}

/// Parse `/usr/sbin/system_profiler SPDisplaysDataType -xml -detailLevel mini` XML output into
/// physical [`DetectedGpu`] records (`Apple M-series`, `AMD Radeon`, `Intel`, `NVIDIA`).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse_macos_spdisplays_xml(xml: &str) -> Vec<DetectedGpu> {
    let mut gpus = Vec::new();
    if let Ok(plist) = parse_plist_xml(xml) {
        collect_spdisplays_gpus_rec(&plist, &mut gpus);
    }
    gpus
}

fn statvfs_available_bytes(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let mut candidate = Some(path);
    while let Some(p) = candidate {
        if p.exists() {
            let c_path = CString::new(p.as_os_str().as_bytes()).ok()?;
            let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
            if unsafe { libc::statvfs(c_path.as_ptr(), &raw mut st) } == 0 {
                let unit = if st.f_frsize > 0 {
                    st.f_frsize as u64
                } else {
                    st.f_bsize as u64
                };
                return (st.f_bavail as u64).checked_mul(unit);
            }
        }
        candidate = p.parent();
    }
    None
}

fn query_unix_cache_free_bytes() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
            && let Some(free) = statvfs_available_bytes(&PathBuf::from(home).join("Library/Caches"))
        {
            return Some(free);
        }
        statvfs_available_bytes(Path::new("/tmp"))
    }

    #[cfg(not(target_os = "macos"))]
    {
        if let Ok(xdg) = std::env::var("XDG_CACHE_HOME")
            && !xdg.trim().is_empty()
            && let Some(free) = statvfs_available_bytes(Path::new(&xdg))
        {
            return Some(free);
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
            && let Some(free) = statvfs_available_bytes(&PathBuf::from(home).join(".cache"))
        {
            return Some(free);
        }
        statvfs_available_bytes(Path::new("/tmp"))
    }
}

#[cfg(target_os = "macos")]
fn macos_sysctl_u64(name: &std::ffi::CStr) -> Option<u64> {
    let mut val: u64 = 0;
    let mut len: libc::size_t = std::mem::size_of::<u64>();
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut val).cast::<libc::c_void>(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && len == std::mem::size_of::<u64>() && val > 0).then_some(val)
}

#[cfg(target_os = "macos")]
fn macos_sysctl_i32(name: &std::ffi::CStr) -> Option<i32> {
    let mut val: i32 = 0;
    let mut len: libc::size_t = std::mem::size_of::<i32>();
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut val).cast::<libc::c_void>(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && len == std::mem::size_of::<i32>()).then_some(val)
}

#[cfg(target_os = "macos")]
fn detect_macos_gpus() -> Vec<DetectedGpu> {
    let Ok(out) = std::process::Command::new("/usr/sbin/system_profiler")
        .args(["SPDisplaysDataType", "-xml", "-detailLevel", "mini"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_macos_spdisplays_xml(&String::from_utf8_lossy(&out.stdout))
}

pub struct UnixHostInfoService;

impl HostInfoService for UnixHostInfoService {
    fn detect_host_defaults(&self) -> HostDefaults {
        let env_bcp = std::env::var("LC_ALL")
            .ok()
            .and_then(|s| normalize_unix_or_apple_locale(&s))
            .or_else(|| {
                std::env::var("LANG")
                    .ok()
                    .and_then(|s| normalize_unix_or_apple_locale(&s))
            });

        #[cfg(target_os = "macos")]
        let bcp = env_bcp
            .or_else(query_macos_apple_locale)
            .unwrap_or_else(|| "en-US".to_string());

        #[cfg(not(target_os = "macos"))]
        let bcp = env_bcp.unwrap_or_else(|| "en-US".to_string());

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
        let cache_free_bytes = query_unix_cache_free_bytes();
        let host_arch = Some(std::env::consts::ARCH.to_string());

        #[cfg(target_os = "macos")]
        {
            let total_ram_bytes = macos_sysctl_u64(c"hw.memsize");
            let is_apple_silicon = macos_sysctl_i32(c"hw.optional.arm64")
                .map(|v| v != 0)
                .unwrap_or(cfg!(target_arch = "aarch64"));
            let system_manufacturer = Some("Apple".to_string());
            let boot_menu_hotkey = Some(if is_apple_silicon {
                "Hold Power (Startup Options)".to_string()
            } else {
                "Option (Alt)".to_string()
            });
            let gpus = detect_macos_gpus();
            let wifi_adapters = Vec::new();
            let advisories = evaluate_preflight_advisories_from_signals(&PreflightSignals {
                firmware,
                secure_boot,
                gpus: &gpus,
                intel_rst_vmd_active: false,
                fast_startup_enabled: None,
                bitlocker_active: None,
                wifi_adapters: &wifi_adapters,
                max_internal_unallocated_bytes: None,
                esp_free_bytes: None,
                total_ram_bytes,
                is_apple_silicon_mac: is_apple_silicon,
                vault_bytes: 0,
            });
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
                esp_free_bytes: None,
                esp_total_bytes: None,
                internal_disks: Vec::new(),
                host_arch,
                total_ram_bytes,
                cache_free_bytes,
            }
        }

        #[cfg(not(target_os = "macos"))]
        {
            let sys_root = Path::new("/sys");
            let pci_dir = sys_root.join("bus/pci/devices");
            let (system_manufacturer, boot_menu_hotkey) =
                detect_linux_dmi_oem_hotkey_at(Path::new("/sys/class/dmi/id"));
            let gpus = scan_linux_pci_gpus_at(&pci_dir);
            let wifi_adapters = scan_linux_wifi_adapters_at(sys_root);
            let intel_rst_vmd_active = detect_linux_intel_vmd_at(&pci_dir);
            let total_ram_bytes = std::fs::read_to_string("/proc/meminfo")
                .ok()
                .and_then(|s| parse_proc_meminfo_total_bytes(&s));
            let (max_internal_unallocated_bytes, internal_disks) =
                scan_linux_internal_disks_at(sys_root);
            let esp_free_bytes = statvfs_available_bytes(Path::new("/boot/efi"))
                .or_else(|| statvfs_available_bytes(Path::new("/efi")));
            let advisories = evaluate_preflight_advisories_from_signals(&PreflightSignals {
                firmware,
                secure_boot,
                gpus: &gpus,
                intel_rst_vmd_active,
                fast_startup_enabled: None,
                bitlocker_active: None,
                wifi_adapters: &wifi_adapters,
                max_internal_unallocated_bytes,
                esp_free_bytes,
                total_ram_bytes,
                is_apple_silicon_mac: false,
                vault_bytes: 0,
            });
            HostPreflightReport {
                firmware,
                secure_boot,
                gpus,
                intel_rst_vmd_active,
                fast_startup_enabled: None,
                bitlocker_active: None,
                wifi_adapters,
                advisories,
                system_manufacturer,
                boot_menu_hotkey,
                max_internal_unallocated_bytes,
                esp_free_bytes,
                esp_total_bytes: None,
                internal_disks,
                host_arch,
                total_ram_bytes,
                cache_free_bytes,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gfl_schema::RegionProfile;

    use super::*;
    use crate::{AdvisoryCode, WifiSupportLevel};

    #[test]
    fn parses_proc_meminfo_and_apple_locales() {
        let meminfo = "MemTotal:       16384000 kB\nMemFree:         4123000 kB\n";
        assert_eq!(
            parse_proc_meminfo_total_bytes(meminfo),
            Some(16_384_000 * 1024)
        );
        assert_eq!(parse_proc_meminfo_total_bytes("MemFree: 100 kB"), None);

        for (raw, exp_bcp, exp_region) in [
            ("zh_CN", "zh-CN", RegionProfile::Cn),
            ("zh_CN@currency=CNY", "zh-CN", RegionProfile::Cn),
            ("zh-Hans_CN", "zh-Hans-CN", RegionProfile::Cn),
            ("ja_JP", "ja-JP", RegionProfile::Jp),
            ("ko_KR.UTF-8", "ko-KR", RegionProfile::Kr),
            ("de_DE@euro", "de-DE", RegionProfile::Global),
        ] {
            let bcp = normalize_unix_or_apple_locale(raw).expect(raw);
            assert_eq!(bcp, exp_bcp);
            let (_, prof) = windows_locale_to_posix(&bcp);
            assert_eq!(prof, exp_region);
        }
        assert!(normalize_unix_or_apple_locale("C").is_none());
        assert!(normalize_unix_or_apple_locale("UTF-8").is_none());
        assert!(normalize_unix_or_apple_locale("").is_none());
    }

    #[test]
    fn parses_macos_spdisplays_xml_for_apple_silicon_and_intel_dual_gpu() {
        let m3_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<array>
  <dict>
    <key>_SPCommandLineArguments</key><array><string>/usr/sbin/system_profiler</string></array>
    <key>_items</key>
    <array>
      <dict>
        <key>_name</key><string>Apple M3 Pro</string>
        <key>spdisplays_ndrvs</key>
        <array>
          <dict><key>_name</key><string>Color LCD</string></dict>
        </array>
        <key>spdisplays_vendor</key><string>sppci_vendor_Apple</string>
        <key>sppci_bus</key><string>spdisplays_builtin</string>
        <key>sppci_cores</key><string>18</string>
        <key>sppci_device_type</key><string>spdisplays_gpu</string>
        <key>sppci_model</key><string>Apple M3 Pro</string>
      </dict>
    </array>
  </dict>
</array>
</plist>"#;
        let m3_gpus = parse_macos_spdisplays_xml(m3_xml);
        assert_eq!(m3_gpus.len(), 1);
        assert_eq!(m3_gpus[0].name, "Apple M3 Pro");
        assert_eq!(m3_gpus[0].vendor, GpuVendor::Other);

        let intel_amd_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<array><dict>
  <key>_items</key>
  <array>
    <dict>
      <key>_name</key><string>Intel UHD Graphics 630</string>
      <key>spdisplays_device-id</key><string>0x3e9b</string>
      <key>spdisplays_vendor</key><string>Intel</string>
      <key>spdisplays_vendor-id</key><string>0x8086</string>
      <key>sppci_device_type</key><string>spdisplays_gpu</string>
      <key>sppci_model</key><string>Intel UHD Graphics 630</string>
    </dict>
    <dict>
      <key>_name</key><string>AMD Radeon Pro 5500M</string>
      <key>spdisplays_device-id</key><string>0x7340</string>
      <key>spdisplays_vendor</key><string>sppci_vendor_amd</string>
      <key>spdisplays_vendor-id</key><string>0x1002</string>
      <key>sppci_device_type</key><string>spdisplays_gpu</string>
      <key>sppci_model</key><string>AMD Radeon Pro 5500M</string>
    </dict>
  </array>
</dict></array>
</plist>"#;
        let dual_gpus = parse_macos_spdisplays_xml(intel_amd_xml);
        assert_eq!(dual_gpus.len(), 2);
        assert_eq!(dual_gpus[0].vendor, GpuVendor::Intel);
        assert_eq!(
            dual_gpus[0].pnp_id.as_deref(),
            Some(r"PCI\VEN_8086&DEV_3E9B")
        );
        assert_eq!(dual_gpus[1].vendor, GpuVendor::Amd);
        assert_eq!(
            dual_gpus[1].pnp_id.as_deref(),
            Some(r"PCI\VEN_1002&DEV_7340")
        );
    }

    #[cfg(unix)]
    #[test]
    fn scans_synthetic_linux_sysfs_for_gpus_wifi_vmd_thinkpad_and_unallocated_space() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let sys = tmp.path().join("sys");
        let pci = sys.join("bus/pci/devices");
        let net = sys.join("class/net");
        let dmi = sys.join("class/dmi/id");
        let blk = sys.join("block");
        std::fs::create_dir_all(&pci).unwrap();
        std::fs::create_dir_all(&net).unwrap();
        std::fs::create_dir_all(&dmi).unwrap();
        std::fs::create_dir_all(&blk).unwrap();

        let write_pci = |bdf: &str, class: &str, ven: &str, dev: &str, driver: Option<&str>| {
            let d = pci.join(bdf);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("class"), format!("{class}\n")).unwrap();
            std::fs::write(d.join("vendor"), format!("{ven}\n")).unwrap();
            std::fs::write(d.join("device"), format!("{dev}\n")).unwrap();
            if let Some(drv) = driver {
                let drv_dir = sys.join("bus/pci/drivers").join(drv);
                std::fs::create_dir_all(&drv_dir).unwrap();
                symlink(&drv_dir, d.join("driver")).unwrap();
            }
            d
        };

        // Virtual QEMU / VirtIO / BMC GPUs -> MUST all be skipped!
        write_pci("0000:00:01.0", "0x030000", "0x1234", "0x1111", None);
        write_pci("0000:00:02.0", "0x030000", "0x1af4", "0x1050", None);
        write_pci("0000:00:03.0", "0x038000", "0x1a03", "0x2000", None);

        // Physical AMD + NVIDIA GPUs with bound kernel drivers
        write_pci(
            "0000:01:00.0",
            "0x030000",
            "0x1002",
            "0x747e",
            Some("amdgpu"),
        );
        write_pci(
            "0000:02:00.0",
            "0x030200",
            "0x10de",
            "0x2860",
            Some("nvidia"),
        );

        // Intel VMD RAID controller (`0x010400` + `0x8086`)
        write_pci("0000:00:0e.0", "0x010400", "0x8086", "0x467f", Some("vmd"));

        // Driverless MediaTek MT7902 (`14c3:7902`) + driver-bound Intel AX210 (`8086:2725`)
        write_pci("0000:03:00.0", "0x028000", "0x14c3", "0x7902", None);
        let ax210_dir = write_pci(
            "0000:04:00.0",
            "0x028000",
            "0x8086",
            "0x2725",
            Some("iwlwifi"),
        );

        // `/sys/class/net/wlan0` pointing to the same AX210 PCI dir -> must deduplicate!
        let wlan0 = net.join("wlan0");
        std::fs::create_dir_all(wlan0.join("wireless")).unwrap();
        symlink(&ax210_dir, wlan0.join("device")).unwrap();

        let gpus = scan_linux_pci_gpus_at(&pci);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].vendor, GpuVendor::Amd);
        assert!(
            gpus[0].name.contains("[driver: amdgpu]"),
            "{}",
            gpus[0].name
        );
        assert_eq!(gpus[1].vendor, GpuVendor::Nvidia);
        assert!(
            gpus[1].name.contains("[driver: nvidia]"),
            "{}",
            gpus[1].name
        );

        assert!(detect_linux_intel_vmd_at(&pci));

        let wifi = scan_linux_wifi_adapters_at(&sys);
        assert_eq!(wifi.len(), 2, "{wifi:?}");
        assert!(
            wifi.iter()
                .any(|w| w.support == WifiSupportLevel::UnsupportedNoDriver
                    && w.pnp_id.as_deref() == Some(r"PCI\VEN_14C3&DEV_7902"))
        );
        assert!(wifi.iter().any(|w| w.support == WifiSupportLevel::Supported
            && w.pnp_id.as_deref() == Some(r"PCI\VEN_8086&DEV_2725")));

        // DMI ThinkPad detection via `product_version`
        std::fs::write(dmi.join("sys_vendor"), "LENOVO\n").unwrap();
        std::fs::write(dmi.join("product_name"), "21HM002GUS\n").unwrap();
        std::fs::write(dmi.join("product_version"), "ThinkPad X1 Carbon Gen 11\n").unwrap();
        let (brand, hotkey) = detect_linux_dmi_oem_hotkey_at(&dmi);
        assert_eq!(brand.as_deref(), Some("ThinkPad"));
        assert_eq!(hotkey.as_deref(), Some("F12 (BIOS Setup: F1 / Enter)"));

        // Internal 512 GiB NVMe with 400 GiB occupied -> ~112 GiB unallocated, ignoring USB `sdb`
        let gib_sec = (1024 * 1024 * 1024u64) / 512;
        let mib_sec = (1024 * 1024u64) / 512;
        let nvme = blk.join("nvme0n1");
        std::fs::create_dir_all(nvme.join("nvme0n1p1")).unwrap();
        std::fs::write(nvme.join("ro"), "0").unwrap();
        std::fs::write(nvme.join("removable"), "0").unwrap();
        std::fs::write(nvme.join("size"), (512 * gib_sec).to_string()).unwrap();
        std::fs::write(nvme.join("nvme0n1p1/partition"), "1").unwrap();
        std::fs::write(nvme.join("nvme0n1p1/start"), mib_sec.to_string()).unwrap();
        std::fs::write(
            nvme.join("nvme0n1p1/size"),
            (400 * gib_sec - mib_sec).to_string(),
        )
        .unwrap();

        let usb_dev = sys.join("devices/pci0000:00/usb1/1-2/block/sdb");
        std::fs::create_dir_all(&usb_dev).unwrap();
        let sdb = blk.join("sdb");
        std::fs::create_dir_all(&sdb).unwrap();
        std::fs::write(sdb.join("ro"), "0").unwrap();
        std::fs::write(sdb.join("removable"), "0").unwrap(); // even fixed USB SSD must be skipped!
        std::fs::write(sdb.join("size"), (1000 * gib_sec).to_string()).unwrap();
        symlink(&usb_dev, sdb.join("device")).unwrap();

        let unalloc = scan_linux_max_internal_unallocated_at(&sys).unwrap();
        let expected_gap = (112 * 1024 - 1) * 1024 * 1024u64;
        assert_eq!(unalloc, expected_gap);

        // Verify LowSystemRam + UnsupportedWifiChipset + IntelRstVmdActive advisories wire together
        let advs = evaluate_preflight_advisories_from_signals(&PreflightSignals {
            firmware: FirmwareMode::Uefi,
            secure_boot: Some(true),
            gpus: &gpus,
            intel_rst_vmd_active: true,
            fast_startup_enabled: None,
            bitlocker_active: None,
            wifi_adapters: &wifi,
            max_internal_unallocated_bytes: Some(unalloc),
            esp_free_bytes: None,
            total_ram_bytes: Some(2 * 1024 * 1024 * 1024),
            is_apple_silicon_mac: false,
            vault_bytes: 0,
        });
        assert!(
            advs.iter()
                .any(|a| a.code == AdvisoryCode::IntelRstVmdActive)
        );
        assert!(
            advs.iter()
                .any(|a| a.code == AdvisoryCode::UnsupportedWifiChipset)
        );
        assert!(advs.iter().any(|a| a.code == AdvisoryCode::LowSystemRam));
    }
}
