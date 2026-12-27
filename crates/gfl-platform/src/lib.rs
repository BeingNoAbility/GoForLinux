//! # gfl-platform
//!
//! Cross-platform physical USB / Thunderbolt disk enumeration, raw verified sector access,
//! safe non-destructive 4K random write `Linux To Go` qualification, and host
//! locale/keyboard/timezone/hardware pre-flight detection across Windows, Linux, and macOS.
//!
//! Architectural invariant: `gfl-platform` sits strictly below `gfl-usb` and `gfl-engine` — it
//! owns OS device discovery, Fail-Closed boot-disk protection, exclusive raw handle acquisition,
//! and post-restore mount waits, while pure-Rust partition/filesystem formatting and flashing live
//! in `gfl-usb` and are orchestrated by `gfl-engine`.

pub mod dualboot_ops;
#[cfg(any(target_os = "linux", test))]
pub mod linux_disks;
#[cfg(any(target_os = "macos", test))]
pub mod macos_disks;
pub mod mapping;
#[cfg(any(target_os = "linux", test))]
pub mod udisks2_dbus;
#[cfg(windows)]
pub mod win_locks;

pub use dualboot_ops::{
    FastStartupResult, UefiBootOrderReport, fix_uefi_boot_order, set_fast_startup,
};

#[cfg(all(not(windows), any(not(target_os = "macos"), test)))]
pub(crate) mod linux_sysfs;
#[cfg(not(windows))]
mod non_windows;
#[cfg(windows)]
pub(crate) mod win_disks;
#[cfg(windows)]
mod win_host;

use std::io::Write;
use std::path::{Path, PathBuf};

use gfl_schema::{RegionProfile, WifiConfig};
use serde::{Deserialize, Serialize};
use thiserror::Error;

mod benchmark;
pub use benchmark::*;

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

/// Fast (<5 ms) probe indicating whether `org.freedesktop.UDisks2` is available on the Linux
/// system D-Bus (always returns `false` on non-Linux hosts).
pub fn linux_udisks2_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        udisks2_dbus::SystemDbusClient::is_service_available()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Bus type reported by OS storage subsystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageBus {
    Usb,
    Thunderbolt,
    Sata,
    Nvme,
    Scsi,
    Virtual,
    Other(u32),
}

/// Summary of a mounted partition/volume currently living on a physical drive so users can
/// recognize their USB drive by familiar drive letters (`E:`), mount paths, and volume labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskVolumeInfo {
    /// OS mount root (`E:\` on Windows, `/media/user/MY_USB` on Linux, `/Volumes/MY_USB` on macOS).
    pub mount_point: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fs_type: Option<String>,
}

/// Metadata for one physical whole drive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalDisk {
    /// Platform drive index (`PhysicalDrive{N}` on Windows, `disk{N}` on macOS, enumerator index on Linux).
    pub disk_number: u32,
    /// Canonical whole-disk identifier (`PhysicalDrive2`, `/dev/sdb`, `/dev/disk4`).
    pub disk_id: String,
    pub model: String,
    pub serial: Option<String>,
    pub size_bytes: u64,
    pub bus: StorageBus,
    pub removable: bool,
    pub is_system_disk: bool,
    /// Optional OS/bridge hint indicating an external USB/Thunderbolt SSD (`true`)
    /// vs. a conventional removable USB thumb drive (`false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_ssd_like: Option<bool>,
    /// Currently mounted volumes/drive letters on this drive (empty if unmounted or unformatted).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<DiskVolumeInfo>,
}

/// Convenience alias for [`PhysicalDisk`].
pub type UsbDisk = PhysicalDisk;

/// Result of restoring a USB stick back to a single full-capacity partition (`FAT32` or `exFAT`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoredUsb {
    pub disk_id: String,
    /// Root directory or partition node of the restored volume (e.g. `E:\`, `/Volumes/USB_DRIVE`, `/dev/sdb1`).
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
    /// Connected to an 802.1X Enterprise / campus Wi-Fi network (e.g. `eduroam`).
    EnterpriseUnsupported { ssid: String, auth: String },
    /// Windows 11 24H2+ denied `WlanQueryInterface` because Location Services are disabled for
    /// desktop apps (cannot be bypassed by UAC elevation).
    LocationPermissionRequired,
    /// No Wi-Fi adapter is currently associated with an access point.
    NoActiveWifi,
}

/// Verified raw physical USB/Thunderbolt device handle with locked/dismounted volume guards held
/// alive for the entire duration of direct sector writing.
#[derive(Debug)]
pub struct RawUsbDevice {
    pub disk_id: String,
    pub disk_number: u32,
    pub size_bytes: u64,
    pub sector_align: usize,
    pub file: std::fs::File,
    locked_volumes: Vec<std::fs::File>,
    is_physical_disk: bool,
    is_writable: bool,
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
            is_writable: true,
        }
    }

    #[cfg(windows)]
    pub(crate) fn new_readonly(
        disk_id: String,
        disk_number: u32,
        size_bytes: u64,
        sector_align: usize,
        file: std::fs::File,
    ) -> Self {
        Self {
            disk_id,
            disk_number,
            size_bytes,
            sector_align,
            file,
            locked_volumes: Vec::new(),
            is_physical_disk: true,
            is_writable: false,
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) fn new_unix(
        disk_id: String,
        disk_number: u32,
        size_bytes: u64,
        sector_align: usize,
        file: std::fs::File,
        is_physical_disk: bool,
        is_writable: bool,
    ) -> Self {
        Self {
            disk_id,
            disk_number,
            size_bytes,
            sector_align,
            file,
            locked_volumes: Vec::new(),
            is_physical_disk,
            is_writable,
        }
    }

    /// Flush dirty OS buffers AND drop kernel block-device read cache (`BLKFLSBUF` on Linux,
    /// `FlushFileBuffers` / `sync_all` on Windows/macOS) before post-flash read-back verification.
    pub fn flush_os_cache(&mut self) -> Result<(), PlatformError> {
        flush_raw_file_cache(&mut self.file, self.is_physical_disk)?;
        Ok(())
    }

    /// Flush pending writes, ask the OS partition manager to re-read the newly written GPT table
    /// (`IOCTL_DISK_UPDATE_PROPERTIES` on Windows, `BLKRRPART` on Linux), and drop locked guards.
    /// For read-only handles opened via [`DiskService::open_raw_usb_readonly`], this is a safe no-op.
    pub fn finish(mut self) -> Result<(), PlatformError> {
        if !self.is_writable {
            drop(self.locked_volumes);
            return Ok(());
        }
        self.file.flush()?;
        let _ = self.file.sync_all();
        let is_phys = self.is_physical_disk;

        #[cfg(windows)]
        if is_phys {
            // Drop locked/dismounted volume handles FIRST so `partmgr.sys` can tear down stale
            // volume PDOs cleanly before refreshing the newly written GPT layout.
            drop(self.locked_volumes);
            let mut last_err = None;
            for attempt in 0..5u32 {
                match win_disks::update_disk_properties(&self.file) {
                    Ok(()) => return Ok(()),
                    Err(e) => {
                        last_err = Some(e);
                        if attempt < 4 {
                            std::thread::sleep(std::time::Duration::from_millis(100));
                        }
                    }
                }
            }
            return Err(last_err.expect("at least one update_disk_properties attempt"));
        }

        #[cfg(target_os = "linux")]
        if is_phys {
            linux_disks::refresh_linux_partition_table(&self.file);
        }

        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = is_phys;

        drop(self.locked_volumes);
        Ok(())
    }
}

/// Flush dirty write buffers and invalidate the OS kernel block read cache (`BLKFLSBUF` on Linux)
/// on an already-opened raw block device handle.
pub fn flush_raw_file_cache(
    file: &mut std::fs::File,
    is_physical_disk: bool,
) -> std::io::Result<()> {
    file.flush()?;
    let _ = file.sync_all();
    #[cfg(target_os = "linux")]
    if is_physical_disk {
        linux_disks::flush_linux_block_cache(file);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = is_physical_disk;
    Ok(())
}

/// Host settings detected on the current machine to pre-fill the wizard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDefaults {
    pub os_locale: String,
    pub posix_locale: String,
    pub timezone: String,
    pub keyboard_layout: String,
    pub keyboard_variant: Option<String>,
    pub region_profile: RegionProfile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirmwareMode {
    Uefi,
    LegacyBios,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedGpu {
    pub name: String,
    pub vendor: GpuVendor,
    pub pnp_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiSupportLevel {
    Supported,
    NeedsTetheringOrDongle,
    UnsupportedNoDriver,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedWifiAdapter {
    pub name: String,
    pub pnp_id: Option<String>,
    pub support: WifiSupportLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorySeverity {
    Info,
    Warning,
    Blocker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisoryCode {
    LegacyBiosDetected,
    IntelRstVmdActive,
    NvidiaSecureBoot,
    FastStartupEnabled,
    BitLockerEnabled,
    UnsupportedWifiChipset,
    LowEspFreeSpace,
    LowUnallocatedDiskSpace,
    LowSystemRam,
    AppleSiliconTargetPcNote,
}

/// Hardware anchor for one internal drive (`preflight-report.json`), letting `target_disk_serial`
/// unambiguously pin a single internal disk before unattended wipe installs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InternalDiskAnchor {
    pub disk_number: u32,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    pub size_bytes: u64,
    pub unallocated_bytes: u64,
    pub has_esp: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightAdvisory {
    pub code: AdvisoryCode,
    pub severity: AdvisorySeverity,
    pub title: String,
    pub detail: String,
    pub recommended_distro_id: Option<String>,
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub esp_free_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub esp_total_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub internal_disks: Vec<InternalDiskAnchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_arch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_ram_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_free_bytes: Option<u64>,
}

/// Hard safety gate shared by both the enumerator and the raw disk opener.
///
/// Permits external USB drives and (when `allow_fixed_usb` is true) external non-system
/// Thunderbolt / USB4 enclosures, while unconditionally rejecting any system/boot disk,
/// internal SATA/NVMe drive, virtual disk image, or tiny (< 4 GiB) drive.
pub fn check_disk_safety(disk: &PhysicalDisk, allow_fixed_usb: bool) -> Result<(), PlatformError> {
    if disk.is_system_disk {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk.disk_id.clone(),
            reason: "cannot touch the physical disk hosting the operating system".into(),
        });
    }
    if !matches!(disk.bus, StorageBus::Usb | StorageBus::Thunderbolt) {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk.disk_id.clone(),
            reason: format!(
                "disk bus is {:?}, not external USB or Thunderbolt",
                disk.bus
            ),
        });
    }
    if !disk.removable && !allow_fixed_usb {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk.disk_id.clone(),
            reason: "external fixed USB / Thunderbolt drives (HDD/SSD) require explicit opt-in"
                .into(),
        });
    }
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
/// between UI selection and elevated flashing.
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
            reason: "USB device serial number changed since selection; refusing to write".into(),
        });
    }
    Ok(())
}

/// Filter a list of all physical disks down to safe external USB / Thunderbolt targets.
pub fn filter_safe_usb_disks(
    disks: Vec<PhysicalDisk>,
    include_fixed_usb: bool,
) -> Vec<PhysicalDisk> {
    disks
        .into_iter()
        .filter(|d| check_disk_safety(d, include_fixed_usb).is_ok())
        .collect()
}

/// Parse a Windows physical drive identifier (`PhysicalDrive2`, `\\.\PhysicalDrive2`, or `"2"`).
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

pub(crate) fn is_valid_linux_whole_disk_kname(kname: &str) -> bool {
    if kname.is_empty()
        || kname.len() > 32
        || !kname
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    {
        return false;
    }
    if kname.starts_with("sd")
        || kname.starts_with("hd")
        || kname.starts_with("vd")
        || kname.starts_with("xvd")
    {
        let suffix = &kname[2..];
        let suffix = suffix
            .strip_prefix('d')
            .filter(|_| kname.starts_with("xvd"))
            .unwrap_or(suffix);
        !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_lowercase())
    } else if let Some(rest) = kname.strip_prefix("mmcblk") {
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
    } else if let Some(rest) = kname.strip_prefix("nvme") {
        let Some((ctrl, ns)) = rest.split_once('n') else {
            return false;
        };
        !ctrl.is_empty()
            && ctrl.chars().all(|c| c.is_ascii_digit())
            && !ns.is_empty()
            && ns.chars().all(|c| c.is_ascii_digit())
    } else {
        false
    }
}

/// Normalize a cross-platform whole-disk identifier into its canonical form while rejecting
/// partition/slice identifiers (`sdb1`, `nvme0n1p1`, `disk4s1`, `C:`) and unsafe paths.
pub fn normalize_disk_id(disk_id: &str) -> Result<String, PlatformError> {
    let trimmed = disk_id.trim();
    if trimmed.is_empty() || trimmed.contains("..") || trimmed.chars().any(char::is_control) {
        return Err(PlatformError::DiskNotFound(disk_id.to_string()));
    }

    if let Ok(win_num) = parse_disk_number(trimmed) {
        return Ok(format!("PhysicalDrive{win_num}"));
    }

    let unix_name = trimmed.strip_prefix("/dev/").unwrap_or(trimmed);
    if unix_name.contains('/') || unix_name.contains('\\') || unix_name.contains(':') {
        return Err(PlatformError::DiskNotFound(disk_id.to_string()));
    }

    if let Some(num_str) = unix_name
        .strip_prefix("rdisk")
        .or_else(|| unix_name.strip_prefix("disk"))
    {
        if !num_str.is_empty() && num_str.chars().all(|c| c.is_ascii_digit()) {
            let num = num_str
                .parse::<u32>()
                .map_err(|_| PlatformError::DiskNotFound(disk_id.to_string()))?;
            return Ok(format!("/dev/disk{num}"));
        }
        return Err(PlatformError::DiskNotFound(disk_id.to_string()));
    }

    if is_valid_linux_whole_disk_kname(unix_name) {
        return Ok(format!("/dev/{unix_name}"));
    }

    Err(PlatformError::DiskNotFound(disk_id.to_string()))
}

pub fn disk_ids_match(a: &str, b: &str) -> bool {
    match (normalize_disk_id(a), normalize_disk_id(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

pub trait DiskService: Send + Sync {
    /// List physical external USB / Thunderbolt disks that pass safety checks.
    fn list_usb_disks(&self, include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError>;

    /// List mounted non-system Ventoy volumes discovered on the host (unprivileged).
    fn list_ventoy_volumes(&self) -> Vec<MountedVentoyVolume> {
        Vec::new()
    }

    /// Unmount/lock all mounted volumes on `disk_id`, verify safety and TOCTOU identity
    /// (`expected_size` / `expected_serial`), and open the whole physical drive for direct
    /// sector-aligned raw writing.
    fn open_raw_usb_verified(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<RawUsbDevice, PlatformError>;

    /// Open `disk_id` strictly **read-only** for verification (`verify-usb`) without unmounting
    /// volumes, locking write handles, or issuing `IOCTL_DISK_CREATE_DISK` / destructive IOCTLs.
    fn open_raw_usb_readonly(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<RawUsbDevice, PlatformError>;

    /// Platform hook executed after pure-Rust `gfl_usb::restore_usb_device` + `RawUsbDevice::finish`
    /// to mount / wait for the newly written single partition and return its mount path or device node.
    fn post_restore_mount(&self, disk_id: &str, expected_label: &str) -> PathBuf {
        let _ = expected_label;
        PathBuf::from(disk_id)
    }

    /// 100% non-destructive `Linux To Go` qualification:
    /// - If a writable partition is mounted on `disk_id`, runs a 900 ms 4 KiB direct-I/O random
    ///   write benchmark inside an isolated temporary file on that filesystem and deletes it.
    /// - Otherwise returns a read-only hardware bus/SSD qualification report without ever
    ///   modifying raw disk sectors.
    fn benchmark_usb_for_togo(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<UsbSpeedBenchmarkReport, PlatformError>;
}

pub trait HostInfoService: Send + Sync {
    fn detect_host_defaults(&self) -> HostDefaults;
    fn read_current_wifi(&self) -> Result<Option<WifiConfig>, PlatformError>;
    fn read_current_wifi_detailed(&self) -> Result<WifiImportOutcome, PlatformError> {
        match self.read_current_wifi()? {
            Some(wifi) => Ok(WifiImportOutcome::Imported { wifi }),
            None => Ok(WifiImportOutcome::NoActiveWifi),
        }
    }
    fn run_preflight_scan(&self) -> HostPreflightReport;
}

pub fn native_disk_service() -> Box<dyn DiskService> {
    #[cfg(windows)]
    {
        Box::new(win_disks::WindowsDiskService)
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux_disks::LinuxDiskService)
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(macos_disks::MacOsDiskService)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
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

/// Build a safely quoted Windows shell open command (`"C:\...\goforlinux.exe" --open-url "%1"`).
pub fn format_protocol_open_command(exe_path: &Path) -> Result<String, PlatformError> {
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

pub fn ensure_url_protocol_registered(exe_path: &Path) -> Result<(), PlatformError> {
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
    use std::time::Duration;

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
            is_ssd_like: Some(!removable),
            volumes: Vec::new(),
        }
    }

    #[test]
    fn safety_filter_blocks_system_nvme_and_tiny_drives_while_allowing_thunderbolt_opt_in() {
        let all = vec![
            disk(0, StorageBus::Nvme, false, true, 1000),
            disk(1, StorageBus::Sata, false, false, 2000),
            disk(2, StorageBus::Usb, true, true, 64),
            disk(3, StorageBus::Usb, false, false, 512),
            disk(4, StorageBus::Usb, true, false, 32),
            disk(5, StorageBus::Usb, true, false, 2),
            disk(6, StorageBus::Thunderbolt, false, false, 1000),
            disk(7, StorageBus::Thunderbolt, false, true, 1000), // OS on TB4: MUST be blocked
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
        assert_eq!(with_fixed, [3, 4, 6]);
    }

    #[test]
    fn verifies_disk_identity_against_toctou_swaps() {
        let d = disk(4, StorageBus::Usb, true, false, 32);
        assert!(verify_disk_identity(&d, Some(d.size_bytes), Some("SN-4")).is_ok());
        assert!(verify_disk_identity(&d, Some(d.size_bytes + 512), Some("SN-4")).is_err());
        assert!(verify_disk_identity(&d, Some(d.size_bytes), Some("SN-99")).is_err());
    }

    #[test]
    fn parses_and_normalizes_cross_platform_disk_ids_while_rejecting_partitions() {
        assert_eq!(parse_disk_number("PhysicalDrive2").unwrap(), 2);
        assert_eq!(parse_disk_number(r"\\.\PhysicalDrive3").unwrap(), 3);
        assert!(disk_ids_match("/dev/sdb", "sdb"));
        assert!(disk_ids_match("/dev/disk4", "/dev/rdisk4"));
        for bad in [
            "",
            "C:",
            "/dev/sdb1",
            "/dev/nvme0n1p1",
            "/dev/disk4s1",
            "/dev/../sdb",
            "loop0",
        ] {
            assert!(normalize_disk_id(bad).is_err(), "expected `{bad}` rejected");
        }
    }

    #[test]
    fn temp_file_4k_benchmark_is_non_destructive_and_cleans_up_temp_file() {
        let tmp = tempfile::tempdir().unwrap();
        let existing = tmp.path().join("precious_photos.txt");
        std::fs::write(&existing, b"DO_NOT_TOUCH_USER_DATA").unwrap();

        let fast_ssd = disk(3, StorageBus::Usb, false, false, 64);
        let rep =
            benchmark_4k_in_mounted_dir(tmp.path(), &fast_ssd, Duration::from_millis(60)).unwrap();
        assert!(
            matches!(
                rep.method,
                BenchmarkMethod::TempFileDirectIo | BenchmarkMethod::TempFileBuffered
            ),
            "unexpected benchmark method: {:?}",
            rep.method
        );
        assert!(rep.samples_written >= 8);
        assert!(rep.passes_capacity_gate);
        assert_eq!(std::fs::read(&existing).unwrap(), b"DO_NOT_TOUCH_USER_DATA");
        // Verify temp file was deleted cleanly
        let remaining: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(remaining, vec!["precious_photos.txt"]);
    }

    #[test]
    fn probe_engine_does_not_call_per_write_flush_on_direct_io_and_batches_buffered() {
        let mut buf = std::io::Cursor::new(vec![0u8; 2 * 1024 * 1024]);
        let mut sync_calls = 0u32;
        let rep = run_4k_random_write_probe(
            &mut buf,
            &Probe4KSpec {
                window_start: 0,
                window_bytes: 2 * 1024 * 1024,
                reported_disk_bytes: 64 * 1024 * 1024 * 1024,
                duration_budget: Duration::from_millis(25),
                disk_id: "/dev/sdb",
                is_usb_ssd_candidate: true,
                method: BenchmarkMethod::TempFileDirectIo,
            },
            |_| {
                sync_calls += 1;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            sync_calls, 1,
            "direct I/O must issue only ONE final media flush"
        );
        assert!(rep.samples_written > 100);
        assert!(rep.qualified_for_linux_to_go);

        // Buffered fallback flushes once per 32 writes + warmup + final flush (far fewer than 1:1).
        let mut buf2 = std::io::Cursor::new(vec![0u8; 2 * 1024 * 1024]);
        let mut buffered_syncs = 0u32;
        let rep2 = run_4k_random_write_probe(
            &mut buf2,
            &Probe4KSpec {
                window_start: 0,
                window_bytes: 2 * 1024 * 1024,
                reported_disk_bytes: 64 * 1024 * 1024 * 1024,
                duration_budget: Duration::from_millis(15),
                disk_id: "/dev/sdb",
                is_usb_ssd_candidate: true,
                method: BenchmarkMethod::TempFileBuffered,
            },
            |_| {
                buffered_syncs += 1;
                Ok(())
            },
        )
        .unwrap();
        assert!(buffered_syncs >= 2);
        assert!(
            buffered_syncs <= (rep2.samples_written / BUFFERED_SYNC_BATCH_WRITES) + 3,
            "buffered syncs ({buffered_syncs}) should be ~1/32 of samples ({})",
            rep2.samples_written
        );
    }

    #[test]
    fn model_hints_recognize_common_usb_nvme_enclosures() {
        assert!(model_hints_external_ssd("Realtek RTL9210B-CG"));
        assert!(model_hints_external_ssd("Samsung PSSD T7 Shield"));
        assert!(model_hints_external_ssd("WD_BLACK SN850X 2TB"));
        assert!(model_hints_external_ssd("ASMT ASM2464PD"));
        assert!(!model_hints_external_ssd("SanDisk Cruzer Blade"));
    }

    #[test]
    fn hardware_bus_probe_qualifies_external_ssd_and_blocks_small_or_thumb_drive() {
        let thumb = disk(4, StorageBus::Usb, true, false, 64);
        let rep_thumb = hardware_bus_togo_report(&thumb);
        assert_eq!(rep_thumb.method, BenchmarkMethod::HardwareBusProbe);
        assert!(rep_thumb.passes_capacity_gate);
        assert!(!rep_thumb.qualified_for_linux_to_go);

        let small_ssd = disk(5, StorageBus::Thunderbolt, false, false, 16);
        let rep_small = hardware_bus_togo_report(&small_ssd);
        assert!(!rep_small.passes_capacity_gate);
        assert!(!rep_small.qualified_for_linux_to_go);

        let tb_ssd = disk(6, StorageBus::Thunderbolt, false, false, 512);
        let rep_tb = hardware_bus_togo_report(&tb_ssd);
        assert!(rep_tb.passes_capacity_gate);
        assert!(rep_tb.passes_speed_gate);
        assert!(rep_tb.qualified_for_linux_to_go);

        // Fixed external USB HDD with unknown seek-penalty (`is_ssd_like: None`) must NOT be
        // misclassified as an SSD or allowed to bypass the 4K speed gate.
        let mut usb_hdd = disk(7, StorageBus::Usb, false, false, 500);
        usb_hdd.is_ssd_like = None;
        let rep_hdd = hardware_bus_togo_report(&usb_hdd);
        assert!(!rep_hdd.is_usb_ssd_candidate);
        assert!(!rep_hdd.qualified_for_linux_to_go);
    }

    #[test]
    fn host_preflight_runs_cleanly_on_current_platform() {
        let svc = native_host_service();
        let report = svc.run_preflight_scan();
        assert!(matches!(
            report.firmware,
            FirmwareMode::Uefi | FirmwareMode::LegacyBios | FirmwareMode::Unknown
        ));
        assert_eq!(report.host_arch.as_deref(), Some(std::env::consts::ARCH));
        assert!(report.total_ram_bytes.is_some());
    }
}
