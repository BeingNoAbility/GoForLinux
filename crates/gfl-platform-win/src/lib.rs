//! # gfl-platform-win
//!
//! Isolates all Windows-specific disk and host-detection calls behind small cross-platform
//! traits so the rest of GoForLinux compiles and tests cleanly on Linux/CI while still
//! cross-compiling every Win32 call for `x86_64-pc-windows-gnu` and MSVC.
//!
//! Safety invariants enforced for USB flashing and raw block writing:
//! 1. Only `BusTypeUsb` drives are ever eligible.
//! 2. Every physical disk backing the Windows system volume (resolved via `GetSystemDirectoryW`,
//!    never spoofable environment variables) is **always** blocked (even on Windows To Go or
//!    multi-extent spanned/RAID system volumes), failing closed if the system volume cannot be
//!    resolved.
//! 3. Non-removable USB disks (external SSDs/HDDs) are hidden unless the caller explicitly
//!    opts in with `include_fixed_usb = true` and passes `allow_fixed_usb = true`.
//! 4. Immediately before formatting, restoring, or opening a raw physical USB handle, the target
//!    disk is re-probed and checked against any expected byte size and hardware serial number to
//!    eliminate TOCTOU device swaps, and `diskpart.exe` receives its script over piped stdin
//!    (zero `%TEMP%` script files).

pub mod mapping;

#[cfg(not(windows))]
mod non_windows;
#[cfg(windows)]
pub(crate) mod win_disks;
#[cfg(windows)]
mod win_host;

use std::io::Write;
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormattedUsb {
    pub disk_id: String,
    /// Root directory of the mounted FAT32 volume (e.g. `E:\`).
    pub mount_root: PathBuf,
    pub volume_label: String,
    pub partition_size_bytes: u64,
}

/// Result of restoring a USB stick back to a single full-capacity partition (`FAT32` or `exFAT`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoredUsb {
    pub disk_id: String,
    /// Root directory of the restored mounted volume (e.g. `E:\`).
    pub mount_root: PathBuf,
    /// Filesystem formatted onto the restored partition (`"fat32"` or `"exfat"`).
    pub filesystem: String,
    pub volume_label: String,
    pub size_bytes: u64,
}

/// Mounted Ventoy data volume discovered on the host (read-only inspection).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountedVentoyVolume {
    pub root_path: PathBuf,
    pub volume_label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

/// Detailed result of reading the currently connected Wi-Fi profile from the host OS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WifiImportOutcome {
    /// Personal or open Wi-Fi profile imported cleanly.
    Imported { wifi: WifiConfig },
    /// Connected to an 802.1X Enterprise / campus Wi-Fi network (e.g. `eduroam`) that requires
    /// per-user EAP credentials after reaching the Linux desktop rather than a WPA pre-shared key.
    EnterpriseUnsupported { ssid: String, auth: String },
    /// No Wi-Fi adapter is currently associated with an access point.
    NoActiveWifi,
}

/// Verified raw physical USB device handle with locked/dismounted volume guards held alive
/// for the entire duration of direct sector writing.
#[derive(Debug)]
pub struct RawUsbDevice {
    pub disk_id: String,
    pub disk_number: u32,
    pub size_bytes: u64,
    pub sector_align: usize,
    pub file: std::fs::File,
    locked_volumes: Vec<std::fs::File>,
    is_physical_disk: bool,
}

impl RawUsbDevice {
    #[cfg(windows)]
    pub(crate) fn new(
        disk_id: String,
        disk_number: u32,
        size_bytes: u64,
        sector_align: usize,
        file: std::fs::File,
        locked_volumes: Vec<std::fs::File>,
    ) -> Self {
        Self {
            disk_id,
            disk_number,
            size_bytes,
            sector_align,
            file,
            locked_volumes,
            is_physical_disk: true,
        }
    }

    /// Flush pending writes, ask Windows Partition/Mount Manager to re-read the newly written
    /// partition table via `IOCTL_DISK_UPDATE_PROPERTIES`, and drop all locked volume guards.
    pub fn finish(mut self) -> Result<(), PlatformError> {
        self.file.flush()?;
        let _ = self.file.sync_all();
        let is_phys = self.is_physical_disk;

        #[cfg(windows)]
        if is_phys {
            let first_update = win_disks::update_disk_properties(&self.file);
            drop(self.locked_volumes);
            if first_update.is_err() {
                win_disks::update_disk_properties(&self.file)?;
            } else {
                let _ = win_disks::update_disk_properties(&self.file);
            }
            return Ok(());
        }

        #[cfg(not(windows))]
        let _ = is_phys;

        drop(self.locked_volumes);
        Ok(())
    }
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

/// Host firmware boot mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirmwareMode {
    Uefi,
    LegacyBios,
    Unknown,
}

/// Graphics processor vendor detected on the host machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

/// Graphics adapter detected during pre-flight inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedGpu {
    pub name: String,
    pub vendor: GpuVendor,
    pub pnp_id: Option<String>,
}

/// Out-of-the-box Linux kernel driver support classification for a detected Wi-Fi adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiSupportLevel {
    Supported,
    NeedsTetheringOrDongle,
    UnsupportedNoDriver,
}

/// Wireless network adapter detected during pre-flight inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedWifiAdapter {
    pub name: String,
    pub pnp_id: Option<String>,
    pub support: WifiSupportLevel,
}

/// Severity level for a pre-flight hardware or dual-boot compatibility advisory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorySeverity {
    Info,
    Warning,
    Blocker,
}

/// Machine-readable identifier for a pre-flight compatibility advisory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisoryCode {
    LegacyBiosDetected,
    IntelRstVmdActive,
    NvidiaSecureBoot,
    FastStartupEnabled,
    BitLockerEnabled,
    UnsupportedWifiChipset,
    LowUnallocatedDiskSpace,
}

/// Actionable hardware or Windows configuration advisory shown before flashing/rebooting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightAdvisory {
    pub code: AdvisoryCode,
    pub severity: AdvisorySeverity,
    pub title: String,
    pub detail: String,
    pub recommended_distro_id: Option<String>,
}

/// Complete read-only pre-flight hardware & dual-boot readiness report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPreflightReport {
    pub firmware: FirmwareMode,
    pub secure_boot: Option<bool>,
    pub gpus: Vec<DetectedGpu>,
    pub intel_rst_vmd_active: bool,
    pub fast_startup_enabled: Option<bool>,
    pub bitlocker_active: Option<bool>,
    pub wifi_adapters: Vec<DetectedWifiAdapter>,
    pub advisories: Vec<PreflightAdvisory>,
    #[serde(default)]
    pub system_manufacturer: Option<String>,
    #[serde(default)]
    pub boot_menu_hotkey: Option<String>,
    #[serde(default)]
    pub max_internal_unallocated_bytes: Option<u64>,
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

/// Guard against TOCTOU drive-number shifts when a USB drive is unplugged/reinserted
/// between UI selection and elevated formatting.
pub fn verify_disk_identity(
    disk: &PhysicalDisk,
    expected_size: Option<u64>,
    expected_serial: Option<&str>,
) -> Result<(), PlatformError> {
    if let Some(size) = expected_size
        && size > 0
        && disk.size_bytes != size
    {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk.disk_id.clone(),
            reason: format!(
                "disk size changed ({} -> {} bytes); please refresh the USB drive list",
                size, disk.size_bytes
            ),
        });
    }
    if let Some(exp_serial) = expected_serial.map(str::trim).filter(|s| !s.is_empty())
        && disk.serial.as_deref().map(str::trim) != Some(exp_serial)
    {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk.disk_id.clone(),
            reason: "USB device serial number changed since selection; refusing to format".into(),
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

    /// List mounted non-system Ventoy volumes discovered on the host (unprivileged).
    fn list_ventoy_volumes(&self) -> Vec<MountedVentoyVolume> {
        Vec::new()
    }

    /// Wipe and format the specified USB disk as GPT + FAT32 (`VOLUME_LABEL`), atomically
    /// verifying `expected_size` and `expected_serial` against the freshly re-probed device
    /// before executing `diskpart.exe`.
    fn format_usb_verified(
        &self,
        disk_id: &str,
        label: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<FormattedUsb, PlatformError>;

    /// Convenience wrapper around [`DiskService::format_usb_verified`] without pinned size/serial.
    fn format_usb_gpt_fat32(
        &self,
        disk_id: &str,
        label: &str,
        allow_fixed_usb: bool,
    ) -> Result<FormattedUsb, PlatformError> {
        self.format_usb_verified(disk_id, label, allow_fixed_usb, None, None)
    }

    /// Lock and dismount all mounted logical volumes on `disk_id`, verify safety and identity
    /// (`expected_size` / `expected_serial`), clear Windows Partition Manager write guards, and
    /// open `\\.\PhysicalDrive{N}` for direct sector-aligned raw USB writing.
    fn open_raw_usb_verified(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<RawUsbDevice, PlatformError>;

    /// Reclaim 100% of a USB drive's capacity as a single clean GPT partition (`FAT32` up to
    /// 32,000 MiB, `exFAT` above 32,000 MiB) after verifying safety and TOCTOU identity.
    fn restore_usb_full_capacity(
        &self,
        disk_id: &str,
        label: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<RestoredUsb, PlatformError>;
}

pub trait HostInfoService: Send + Sync {
    /// Detect locale, timezone, keyboard layout and region profile from the host OS.
    fn detect_host_defaults(&self) -> HostDefaults;

    /// Opt-in: read the currently connected Wi-Fi SSID and WPA passphrase from the host OS.
    /// Returns `Ok(None)` if not connected to a personal/open Wi-Fi network.
    fn read_current_wifi(&self) -> Result<Option<WifiConfig>, PlatformError>;

    /// Opt-in: read the currently connected Wi-Fi profile while distinguishing 802.1X
    /// Enterprise/campus networks (e.g. `eduroam`) from having no active Wi-Fi connection.
    fn read_current_wifi_detailed(&self) -> Result<WifiImportOutcome, PlatformError> {
        match self.read_current_wifi()? {
            Some(wifi) => Ok(WifiImportOutcome::Imported { wifi }),
            None => Ok(WifiImportOutcome::NoActiveWifi),
        }
    }

    /// Run a read-only, unprivileged pre-flight scan for firmware boot mode, Secure Boot,
    /// GPUs, Intel RST/VMD RAID, Fast Startup, BitLocker, Wi-Fi chipsets, OEM boot hotkey,
    /// and internal disk unallocated space.
    fn run_preflight_scan(&self) -> HostPreflightReport;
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

/// Build a safely quoted Windows shell open command (`"C:\...\goforlinux.exe" --open-url "%1"`)
/// for the per-user `goforlinux://` custom URI scheme, rejecting paths with embedded quotes or
/// control characters to prevent registry command-line injection.
pub fn format_protocol_open_command(exe_path: &std::path::Path) -> Result<String, PlatformError> {
    let raw = exe_path.to_str().ok_or_else(|| {
        PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "executable path is not valid UTF-8",
        ))
    })?;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('"') || trimmed.chars().any(char::is_control) {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "executable path contains invalid characters for URL protocol registration",
        )));
    }
    Ok(format!("\"{trimmed}\" --open-url \"%1\""))
}

/// Register the unprivileged per-user `HKEY_CURRENT_USER\Software\Classes\goforlinux` URL
/// protocol handler on Windows so clicking `goforlinux://recipe?r=...` in a browser launches the
/// desktop app with `--open-url "%1"`. Validates `exe_path` and succeeds as a no-op on non-Windows.
pub fn ensure_url_protocol_registered(exe_path: &std::path::Path) -> Result<(), PlatformError> {
    let open_cmd = format_protocol_open_command(exe_path)?;
    #[cfg(windows)]
    {
        win_host::register_hkcu_url_protocol(&open_cmd)
    }
    #[cfg(not(windows))]
    {
        let _ = open_cmd;
        Ok(())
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
            serial: Some(format!("SN-{num}")),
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
    fn verifies_disk_identity_against_toctou_swaps() {
        let d = disk(4, StorageBus::Usb, true, false, 32);
        assert!(verify_disk_identity(&d, Some(d.size_bytes), Some("SN-4")).is_ok());
        assert!(verify_disk_identity(&d, Some(d.size_bytes + 512), Some("SN-4")).is_err());
        assert!(verify_disk_identity(&d, Some(d.size_bytes), Some("SN-99")).is_err());
    }

    #[test]
    fn parses_disk_ids() {
        assert_eq!(parse_disk_number("PhysicalDrive2").unwrap(), 2);
        assert_eq!(parse_disk_number("PHYSICALDRIVE10").unwrap(), 10);
        assert_eq!(parse_disk_number(r"\\.\PhysicalDrive3").unwrap(), 3);
        assert_eq!(parse_disk_number("4").unwrap(), 4);
        assert!(parse_disk_number("C:").is_err());
    }

    #[test]
    fn raw_usb_device_finish_flushes_and_releases_guards() {
        let tmp_path =
            std::env::temp_dir().join(format!("gfl-raw-usb-test-{}.bin", std::process::id()));
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&tmp_path)
            .unwrap();
        let guard = std::fs::File::open(&tmp_path).unwrap();
        let mut raw = RawUsbDevice {
            disk_id: "PhysicalDrive9".to_string(),
            disk_number: 9,
            size_bytes: 32 * 1024 * 1024 * 1024,
            sector_align: 4096,
            file,
            locked_volumes: vec![guard],
            is_physical_disk: false,
        };
        raw.file.write_all(&[0xAA; 4096]).unwrap();
        raw.finish().unwrap();
        assert_eq!(std::fs::metadata(&tmp_path).unwrap().len(), 4096);

        #[cfg(windows)]
        {
            let file_phys = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&tmp_path)
                .unwrap();
            let guard_phys = std::fs::File::open(&tmp_path).unwrap();
            let raw_phys = RawUsbDevice::new(
                "PhysicalDrive9".to_string(),
                9,
                32 * 1024 * 1024 * 1024,
                4096,
                file_phys,
                vec![guard_phys],
            );
            assert!(matches!(
                raw_phys.finish(),
                Err(PlatformError::Win32 {
                    api: "IOCTL_DISK_UPDATE_PROPERTIES",
                    ..
                })
            ));
        }

        std::fs::remove_file(&tmp_path).unwrap();
    }

    #[test]
    fn host_preflight_runs_cleanly_on_current_platform() {
        let svc = native_host_service();
        let report = svc.run_preflight_scan();
        assert!(matches!(
            report.firmware,
            FirmwareMode::Uefi | FirmwareMode::LegacyBios | FirmwareMode::Unknown
        ));
    }

    #[test]
    fn protocol_open_command_quotes_exe_and_rejects_injection_chars() {
        let ok = format_protocol_open_command(std::path::Path::new(
            r"C:\Users\Alex\AppData\Local\Programs\GoForLinux\GoForLinux.exe",
        ))
        .unwrap();
        assert_eq!(
            ok,
            r#""C:\Users\Alex\AppData\Local\Programs\GoForLinux\GoForLinux.exe" --open-url "%1""#
        );
        assert!(
            format_protocol_open_command(std::path::Path::new(r#"C:\bad"quote\gfl.exe"#)).is_err()
        );
        assert!(
            format_protocol_open_command(std::path::Path::new("C:\\bad\nline\\gfl.exe")).is_err()
        );
        assert!(format_protocol_open_command(std::path::Path::new("   ")).is_err());
    }
}
