//! # gfl-platform-win
//!
//! Cross-platform physical USB disk enumeration, raw UEFI sector flashing, full-capacity USB
//! restoration, non-destructive 4K random write `Linux To Go` hardware qualification, and host
//! locale/keyboard/timezone/hardware pre-flight detection across:
//! - **Windows** (`win_disks`, `win_host`): Win32 `IOCTL_STORAGE_QUERY_PROPERTY`, `GetSystemDirectoryW`
//!   multi-extent system disk guard, volume lock/dismount, `FILE_FLAG_NO_BUFFERING` 4K benchmark,
//!   and `diskpart.exe` stdin restore.
//! - **Linux** (`linux_disks`, `udisks2_dbus`, `non_windows`): `/proc/self/mountinfo` +
//!   `/sys/class/block/*/slaves` recursive Fail-Closed root/live-boot guard, `/sys/block` USB bus
//!   topology filter, `UDisks2` D-Bus `OpenDevice("rw", O_EXCL)` Polkit `OwnedFd` / direct root raw
//!   opening, `O_DIRECT` 4K benchmark, `BLKRRPART` refresh, pure-Rust `gfl_usb::restore_usb_device`
//!   (`FAT32` / `exFAT`), and zero-privilege `/sys` + `/proc` hardware pre-flight scanner.
//! - **macOS** (`macos_disks`, `non_windows`): `diskutil -plist` + `APFSPhysicalStores` Fail-Closed
//!   boot-disk guard, `system_profiler SPUSBDataType` USB serial cross-check, `diskutil unmountDisk`,
//!   `/dev/rdiskN` `O_EXCL` + `F_NOCACHE` raw streaming & 4K benchmark, pure-Rust
//!   `gfl_usb::restore_usb_device`, and `sysctl` + `SPDisplaysDataType` host pre-flight scanner.

#[cfg(any(target_os = "linux", test))]
pub mod linux_disks;
#[cfg(any(target_os = "macos", test))]
pub mod macos_disks;
pub mod mapping;
#[cfg(any(target_os = "linux", test))]
pub mod udisks2_dbus;

#[cfg(not(windows))]
mod non_windows;
#[cfg(windows)]
pub(crate) mod win_disks;
#[cfg(windows)]
mod win_host;

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gfl_schema::{RegionProfile, WifiConfig};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Iron Law 1 (`Linux To Go`): `32 GB` (decimal) minimum capacity redline for portable live OS drives.
pub const MIN_LINUX_TO_GO_DISK_BYTES: u64 = 32_000_000_000;

/// Iron Law 1 (`Linux To Go`): `5.0 MB/s` minimum physical 4 KiB random write throughput redline.
/// Blocks cheap DRAM-less TLC/QLC USB thumb drives (`0.05..0.5 MB/s` 4K writes) that freeze under
/// desktop package updates, browser profiles, and journaled filesystem I/O.
pub const MIN_LINUX_TO_GO_RANDOM_4K_MBPS: f64 = 5.0;

/// Default wall-clock time budget (`900 ms`) for the cache-bypassed 4 KiB random write benchmark.
pub const DEFAULT_TOGO_BENCHMARK_BUDGET: Duration = Duration::from_millis(900);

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

/// Bus type reported by OS storage subsystem.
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
    /// Optional OS/bridge hint indicating an external USB SSD / UASP NVMe-SATA enclosure (`true`)
    /// vs. a conventional removable USB thumb drive (`false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_ssd_like: Option<bool>,
}

/// Convenience alias for [`PhysicalDisk`].
pub type UsbDisk = PhysicalDisk;

/// Hardware 4 KiB random write benchmark & capacity gate report for `Linux To Go` qualification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsbSpeedBenchmarkReport {
    pub disk_id: String,
    pub size_bytes: u64,
    pub random_4k_write_mbps: f64,
    pub iops_4k: f64,
    pub samples_written: u32,
    pub elapsed_ms: u64,
    pub is_usb_ssd_candidate: bool,
    pub passes_capacity_gate: bool,
    pub passes_speed_gate: bool,
    pub qualified_for_linux_to_go: bool,
    pub rejection_reason: Option<String>,
}

/// 4096-byte virtual-memory-aligned sector buffer satisfying `O_DIRECT` (Linux) and
/// `FILE_FLAG_NO_BUFFERING` (Windows) user-space buffer alignment requirements.
#[repr(C, align(4096))]
#[derive(Clone)]
pub struct AlignedBlock4K(pub [u8; 4096]);

impl Default for AlignedBlock4K {
    fn default() -> Self {
        Self([0u8; 4096])
    }
}

fn splitmix64_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn fill_high_entropy_4k(block: &mut AlignedBlock4K, seed: u64) {
    let mut state = seed ^ 0x4746_4C5F_544F_474F;
    for chunk in block.0.as_chunks_mut::<8>().0 {
        *chunk = splitmix64_next(&mut state).to_le_bytes();
    }
}

/// Select up to `max_slots` (`64`) distinct, spread-out 4096-byte aligned byte offsets inside
/// `usable_bytes`, avoiding MBR / primary GPT (`first 1 MiB`, `LBA 0..2048`) and backup GPT
/// (`last 1 MiB`) whenever `usable_bytes >= 4 MiB`, then deterministically permute their order so
/// consecutive writes jump across distant NAND FTL blocks.
fn select_benchmark_4k_offsets(usable_bytes: u64, max_slots: usize) -> std::io::Result<Vec<u64>> {
    const BLOCK_4K: u64 = 4096;
    const ONE_MIB: u64 = 1024 * 1024;
    const FOUR_MIB: u64 = 4 * ONE_MIB;
    const FOUR_GIB: u64 = 4 * 1024 * ONE_MIB;

    if usable_bytes < 8 * BLOCK_4K {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("device usable size ({usable_bytes} B) is too small for 4K benchmark"),
        ));
    }

    let (region_start, region_end) = if usable_bytes >= FOUR_MIB {
        // Probe within `[LBA 2048 (1 MiB), min(usable_bytes, 4 GiB) - 1 MiB)`, keeping primary
        // and backup GPT headers 100% untouched.
        let capped_end = usable_bytes.min(FOUR_GIB).saturating_sub(ONE_MIB);
        let aligned_end = (capped_end / BLOCK_4K) * BLOCK_4K;
        (ONE_MIB, aligned_end)
    } else {
        // Small test buffers (< 4 MiB): skip block 0 and align down to 4 KiB.
        (BLOCK_4K, (usable_bytes / BLOCK_4K) * BLOCK_4K)
    };

    let total_blocks = region_end.saturating_sub(region_start) / BLOCK_4K;
    if total_blocks == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "no 4 KiB aligned blocks available in benchmark window",
        ));
    }

    let count = (max_slots as u64).min(total_blocks) as usize;
    let mut offsets = Vec::with_capacity(count);
    for i in 0..count {
        let idx = if count <= 1 {
            0
        } else {
            ((i as u128) * ((total_blocks - 1) as u128) / ((count - 1) as u128)) as u64
        };
        offsets.push(region_start + idx * BLOCK_4K);
    }

    // Deterministic SplitMix64 Fisher-Yates shuffle so writes scatter across distant NAND pages.
    let mut rng = usable_bytes ^ 0xD1B5_4A32_D192_ED03;
    for i in (1..offsets.len()).rev() {
        let j = (splitmix64_next(&mut rng) as usize) % (i + 1);
        offsets.swap(i, j);
    }
    Ok(offsets)
}

struct NonDestructiveRestoreGuard<'a, T: Write + Seek> {
    dev: &'a mut T,
    saved: &'a [(u64, AlignedBlock4K)],
    armed: bool,
}

impl<T: Write + Seek> Drop for NonDestructiveRestoreGuard<'_, T> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        for (offset, orig) in self.saved {
            if self.dev.seek(SeekFrom::Start(*offset)).is_ok() {
                let _ = self.dev.write_all(&orig.0);
            }
        }
        let _ = self.dev.flush();
    }
}

/// Run a non-destructive 4 KiB random write benchmark on `dev` (`Read + Write + Seek`), saving up
/// to `64` spread-out 4 KiB sectors (`256 KiB` total) before the timed random write phase and
/// restoring every probed sector bit-for-bit identically afterward (including via a `Drop` guard
/// if an error occurs mid-probe).
///
/// Evaluates **Iron Law 1 of `Linux To Go`**:
/// - Capacity gate: `usable_bytes >= MIN_LINUX_TO_GO_DISK_BYTES` (`32 GB`)
/// - Physical 4K random write gate: `random_4k_write_mbps >= MIN_LINUX_TO_GO_RANDOM_4K_MBPS` (`5.0 MB/s`)
pub fn benchmark_4k_random_writes_on_device<T: Read + Write + Seek>(
    dev: &mut T,
    usable_bytes: u64,
    duration_budget: Duration,
    disk_id: &str,
    is_usb_ssd_candidate: bool,
    mut sync_fn: impl FnMut(&mut T) -> std::io::Result<()>,
) -> std::io::Result<UsbSpeedBenchmarkReport> {
    const MAX_SAVED_SLOTS: usize = 64;
    const MIN_WRITE_SAMPLES: u32 = 8;
    const MAX_WRITE_SAMPLES: u32 = 256;

    let offsets = select_benchmark_4k_offsets(usable_bytes, MAX_SAVED_SLOTS)?;

    // Phase 1 (Untimed): Snapshot original 4 KiB sectors into 4096-byte-aligned buffers.
    let mut saved: Vec<(u64, AlignedBlock4K)> = Vec::with_capacity(offsets.len());
    for &offset in &offsets {
        let mut orig = AlignedBlock4K::default();
        dev.seek(SeekFrom::Start(offset))?;
        dev.read_exact(&mut orig.0)?;
        saved.push((offset, orig));
    }

    // Pre-generate 4 distinct high-entropy 4096-byte-aligned write patterns outside the timer.
    let mut patterns = [
        AlignedBlock4K::default(),
        AlignedBlock4K::default(),
        AlignedBlock4K::default(),
        AlignedBlock4K::default(),
    ];
    for (idx, pat) in patterns.iter_mut().enumerate() {
        fill_high_entropy_4k(pat, (idx as u64).wrapping_add(1).wrapping_mul(0x517C_C1B7));
    }

    // Phase 2 (Timed): Scattered 4 KiB random writes with caller-supplied cache-bypass/sync hook.
    let min_samples = MIN_WRITE_SAMPLES.min(saved.len() as u32).max(1);
    let mut samples_written = 0u32;
    let start_ts;
    let elapsed = {
        let mut guard = NonDestructiveRestoreGuard {
            dev,
            saved: &saved,
            armed: true,
        };
        start_ts = Instant::now();
        while samples_written < MAX_WRITE_SAMPLES {
            let slot_idx = (samples_written as usize) % guard.saved.len();
            let offset = guard.saved[slot_idx].0;
            let pat = &patterns[(samples_written as usize) & 3];

            guard.dev.seek(SeekFrom::Start(offset))?;
            guard.dev.write_all(&pat.0)?;
            sync_fn(guard.dev)?;
            samples_written += 1;

            if samples_written >= min_samples && start_ts.elapsed() >= duration_budget {
                break;
            }
        }
        let measured = start_ts.elapsed();

        // Phase 3 (Untimed): Restore every touched 4 KiB sector back to its exact original bytes.
        let touched_slots = (samples_written as usize).min(guard.saved.len());
        for (offset, orig) in &guard.saved[..touched_slots] {
            guard.dev.seek(SeekFrom::Start(*offset))?;
            guard.dev.write_all(&orig.0)?;
        }
        guard.dev.flush()?;
        sync_fn(guard.dev)?;
        guard.armed = false;
        measured
    };

    let secs = elapsed.as_secs_f64().max(1e-6);
    let total_written_bytes = u64::from(samples_written) * 4096;
    let random_4k_write_mbps = (total_written_bytes as f64) / secs / 1_000_000.0;
    let iops_4k = f64::from(samples_written) / secs;
    let elapsed_ms = elapsed.as_millis() as u64;

    let passes_capacity_gate = usable_bytes >= MIN_LINUX_TO_GO_DISK_BYTES;
    let passes_speed_gate = random_4k_write_mbps >= MIN_LINUX_TO_GO_RANDOM_4K_MBPS;
    let qualified_for_linux_to_go = passes_capacity_gate && passes_speed_gate;

    let rejection_reason = if qualified_for_linux_to_go {
        None
    } else {
        let mut reasons = Vec::new();
        if !passes_capacity_gate {
            let cap_gb = usable_bytes as f64 / 1_000_000_000.0;
            let min_gb = MIN_LINUX_TO_GO_DISK_BYTES as f64 / 1_000_000_000.0;
            reasons.push(format!(
                "drive capacity ({cap_gb:.1} GB) is below the {min_gb:.0} GB Linux To Go minimum"
            ));
        }
        if !passes_speed_gate {
            reasons.push(format!(
                "physical 4K random write speed ({random_4k_write_mbps:.2} MB/s, {iops_4k:.0} IOPS) is below the {MIN_LINUX_TO_GO_RANDOM_4K_MBPS:.1} MB/s Linux To Go redline (use a USB 3.2 external SSD / fast UASP drive, or choose standard Installer Mode)"
            ));
        }
        Some(reasons.join("; "))
    };

    Ok(UsbSpeedBenchmarkReport {
        disk_id: disk_id.to_string(),
        size_bytes: usable_bytes,
        random_4k_write_mbps,
        iops_4k,
        samples_written,
        elapsed_ms,
        is_usb_ssd_candidate,
        passes_capacity_gate,
        passes_speed_gate,
        qualified_for_linux_to_go,
        rejection_reason,
    })
}

/// Result of formatting a USB stick into GPT + FAT32.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormattedUsb {
    pub disk_id: String,
    /// Root directory or partition path of the formatted FAT32 volume (e.g. `E:\`, `/dev/sdb1`).
    pub mount_root: PathBuf,
    pub volume_label: String,
    pub partition_size_bytes: u64,
}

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

    #[cfg(any(target_os = "linux", target_os = "macos", test))]
    pub(crate) fn new_unix(
        disk_id: String,
        disk_number: u32,
        size_bytes: u64,
        sector_align: usize,
        file: std::fs::File,
        is_physical_disk: bool,
    ) -> Self {
        Self {
            disk_id,
            disk_number,
            size_bytes,
            sector_align,
            file,
            locked_volumes: Vec::new(),
            is_physical_disk,
        }
    }

    /// Run a `< 1s` pre-flash 4 KiB random write benchmark directly on this verified raw USB handle.
    pub fn benchmark_4k_for_togo(
        &mut self,
        duration_budget: Duration,
        is_usb_ssd_candidate: bool,
    ) -> std::io::Result<UsbSpeedBenchmarkReport> {
        let id = self.disk_id.clone();
        let sz = self.size_bytes;
        benchmark_4k_random_writes_on_device(
            &mut self.file,
            sz,
            duration_budget,
            &id,
            is_usb_ssd_candidate,
            |f| f.sync_data(),
        )
    }

    /// Flush pending writes, ask the OS partition manager to re-read the newly written GPT table
    /// (`IOCTL_DISK_UPDATE_PROPERTIES` on Windows, `BLKRRPART` on Linux), and drop locked guards.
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
    LowSystemRam,
    AppleSiliconTargetPcNote,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_arch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_ram_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_free_bytes: Option<u64>,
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

/// Parse a Windows physical drive identifier (`PhysicalDrive2`, `\\.\PhysicalDrive2`, or `"2"`)
/// into its numeric drive index.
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

/// Normalize a cross-platform whole-disk identifier into its canonical form:
/// - Windows: `PhysicalDrive2` / `\\.\PhysicalDrive2` / `"2"` -> `"PhysicalDrive2"`
/// - macOS: `/dev/disk4` / `/dev/rdisk4` / `disk4` / `rdisk4` -> `"/dev/disk4"`
/// - Linux: `/dev/sdb` / `sdb` / `/dev/mmcblk1` / `/dev/nvme1n1` -> `"/dev/sdb"` (etc.)
///
/// Rejects partition/slice identifiers (`sdb1`, `nvme0n1p1`, `disk4s1`, `C:`) and unsafe paths.
pub fn normalize_disk_id(disk_id: &str) -> Result<String, PlatformError> {
    let trimmed = disk_id.trim();
    if trimmed.is_empty() || trimmed.contains("..") || trimmed.chars().any(char::is_control) {
        return Err(PlatformError::DiskNotFound(disk_id.to_string()));
    }

    // 1. Windows `PhysicalDriveN` / `\\.\PhysicalDriveN` / bare integer `"N"`
    if let Ok(win_num) = parse_disk_number(trimmed) {
        return Ok(format!("PhysicalDrive{win_num}"));
    }

    let unix_name = trimmed.strip_prefix("/dev/").unwrap_or(trimmed);
    if unix_name.contains('/') || unix_name.contains('\\') || unix_name.contains(':') {
        return Err(PlatformError::DiskNotFound(disk_id.to_string()));
    }

    // 2. macOS whole disk (`diskN` / `rdiskN`, rejecting slice `diskNsM`)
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

    // 3. Linux whole disk (`sdb`, `mmcblk1`, `nvme1n1`, rejecting partitions `sdb1`, `nvme1n1p1`)
    if is_valid_linux_whole_disk_kname(unix_name) {
        return Ok(format!("/dev/{unix_name}"));
    }

    Err(PlatformError::DiskNotFound(disk_id.to_string()))
}

/// Compare two whole-disk identifiers across user shorthand and canonical OS forms
/// (e.g. `"/dev/sdb"` == `"sdb"`, `"/dev/disk4"` == `"rdisk4"`, `"PhysicalDrive2"` == `"2"`).
pub fn disk_ids_match(a: &str, b: &str) -> bool {
    match (normalize_disk_id(a), normalize_disk_id(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

pub trait DiskService: Send + Sync {
    /// List physical USB disks that pass safety checks.
    fn list_usb_disks(&self, include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError>;

    /// List mounted non-system Ventoy volumes discovered on the host (unprivileged).
    fn list_ventoy_volumes(&self) -> Vec<MountedVentoyVolume> {
        Vec::new()
    }

    /// Wipe and format the specified USB disk as GPT + FAT32 (`VOLUME_LABEL`), atomically
    /// verifying `expected_size` and `expected_serial` against the freshly re-probed device.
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

    /// Unmount/lock all mounted volumes on `disk_id`, verify safety and TOCTOU identity
    /// (`expected_size` / `expected_serial`), and open the whole physical USB device for direct
    /// sector-aligned raw writing.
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

    /// Non-destructively benchmark physical 4 KiB random write speed (~900 ms, saving & restoring
    /// up to 64 spread-out 4 KiB sectors = 256 KiB with OS page-cache bypass) after enforcing full
    /// boot-disk and TOCTOU safety guards, returning `Linux To Go` qualification results.
    fn benchmark_usb_for_togo(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<UsbSpeedBenchmarkReport, PlatformError>;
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
    /// internal disk unallocated space, host architecture, RAM, and cache free space.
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
    use std::io::Cursor;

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
        }
    }

    /// Sparse in-memory block device simulator allowing tests to model 16 GB / 64 GB virtual USB
    /// drives while tracking every written 4 KiB page and optionally throttling writes.
    struct SparseSimUsbDevice {
        virtual_size: u64,
        pos: u64,
        pages: std::collections::BTreeMap<u64, [u8; 4096]>,
        fail_on_write_call: Option<u32>,
        write_calls: u32,
    }

    impl SparseSimUsbDevice {
        fn new(virtual_size: u64) -> Self {
            Self {
                virtual_size,
                pos: 0,
                pages: std::collections::BTreeMap::new(),
                fail_on_write_call: None,
                write_calls: 0,
            }
        }

        fn seed_pattern_page(&mut self, page_offset: u64, fill: u8) {
            assert_eq!(page_offset % 4096, 0);
            let mut page = [0u8; 4096];
            for (i, b) in page.iter_mut().enumerate() {
                *b = fill.wrapping_add((i & 0xFF) as u8);
            }
            self.pages.insert(page_offset, page);
        }
    }

    impl Read for SparseSimUsbDevice {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            assert_eq!(self.pos % 4096, 0, "unaligned read offset {}", self.pos);
            assert_eq!(buf.len(), 4096, "expected 4096-byte read");
            let page_base = self.pos;
            if let Some(p) = self.pages.get(&page_base) {
                buf.copy_from_slice(p);
            } else {
                // Deterministic baseline bytes per LBA so unwritten pages also verify integrity.
                let tag = ((page_base / 4096) & 0xFF) as u8;
                buf.fill(tag ^ 0x5A);
            }
            self.pos += 4096;
            Ok(4096)
        }
    }

    impl Write for SparseSimUsbDevice {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            assert_eq!(self.pos % 4096, 0, "unaligned write offset {}", self.pos);
            assert_eq!(buf.len(), 4096, "expected 4096-byte write");
            // Verify user-space buffer pointer alignment (`O_DIRECT` / `FILE_FLAG_NO_BUFFERING` contract)!
            assert_eq!(
                (buf.as_ptr() as usize) % 4096,
                0,
                "buffer pointer {:p} must be 4096-byte page-aligned for O_DIRECT / NO_BUFFERING",
                buf.as_ptr()
            );
            self.write_calls += 1;
            if self.fail_on_write_call == Some(self.write_calls) {
                return Err(std::io::Error::other("simulated USB write error"));
            }
            let mut arr = [0u8; 4096];
            arr.copy_from_slice(buf);
            self.pages.insert(self.pos, arr);
            self.pos += 4096;
            Ok(4096)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Seek for SparseSimUsbDevice {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            let next = match pos {
                SeekFrom::Start(o) => o as i128,
                SeekFrom::End(d) => (self.virtual_size as i128) + (d as i128),
                SeekFrom::Current(d) => (self.pos as i128) + (d as i128),
            };
            if next < 0 || (next as u64) > self.virtual_size {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "seek out of bounds",
                ));
            }
            self.pos = next as u64;
            Ok(self.pos)
        }
    }

    #[test]
    fn safety_filter_blocks_system_nvme_and_tiny_drives() {
        let all = vec![
            disk(0, StorageBus::Nvme, false, true, 1000),
            disk(1, StorageBus::Sata, false, false, 2000),
            disk(2, StorageBus::Usb, true, true, 64), // OS on USB: MUST be blocked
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
    fn parses_and_normalizes_cross_platform_disk_ids_while_rejecting_partitions() {
        assert_eq!(parse_disk_number("PhysicalDrive2").unwrap(), 2);
        assert_eq!(parse_disk_number("PHYSICALDRIVE10").unwrap(), 10);
        assert_eq!(parse_disk_number(r"\\.\PhysicalDrive3").unwrap(), 3);
        assert_eq!(parse_disk_number("4").unwrap(), 4);
        assert!(parse_disk_number("C:").is_err());

        // Cross-platform `normalize_disk_id` & `disk_ids_match`
        assert!(disk_ids_match("PhysicalDrive2", "2"));
        assert!(disk_ids_match(r"\\.\physicaldrive2", "PhysicalDrive2"));
        assert!(disk_ids_match("/dev/sdb", "sdb"));
        assert!(disk_ids_match("/dev/sdaa", "sdaa"));
        assert!(disk_ids_match("/dev/mmcblk1", "mmcblk1"));
        assert!(disk_ids_match("/dev/nvme1n1", "nvme1n1"));
        assert!(disk_ids_match("/dev/disk4", "disk4"));
        assert!(disk_ids_match("/dev/disk4", "/dev/rdisk4"));
        assert!(disk_ids_match("disk4", "rdisk4"));

        // Must reject partitions, slices, drive letters, and path traversal!
        for bad in [
            "",
            "C:",
            "/dev/sdb1",
            "sdb1",
            "/dev/nvme0n1p1",
            "/dev/mmcblk0p1",
            "/dev/mmcblk0boot0",
            "/dev/disk4s1",
            "disk4s2",
            "rdisk0s1",
            "/dev/../sdb",
            "loop0",
        ] {
            assert!(
                normalize_disk_id(bad).is_err(),
                "expected `{bad}` to be rejected"
            );
        }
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

        let file_unix = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&tmp_path)
            .unwrap();
        let raw_unix = RawUsbDevice::new_unix(
            "/dev/sdb".into(),
            1,
            32 * 1024 * 1024 * 1024,
            4096,
            file_unix,
            false,
        );
        raw_unix.finish().unwrap();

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
        assert_eq!(report.host_arch.as_deref(), Some(std::env::consts::ARCH));
        assert!(report.total_ram_bytes.is_some());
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

    #[test]
    fn togo_4k_benchmark_rejects_slow_thumb_drive_below_5_mbps_redline() {
        // 1. Slow simulated 64 GB thumb drive (~1.2 MB/s 4K random write => ~3.4 ms per 4096 B write)
        let mut slow_dev = SparseSimUsbDevice::new(64_000_000_000);
        let mut sync_calls = 0u32;
        let report = benchmark_4k_random_writes_on_device(
            &mut slow_dev,
            64_000_000_000,
            Duration::from_millis(25),
            "/dev/sdb",
            false,
            |_| {
                sync_calls += 1;
                // Sleep only during the 8 timed write syncs (`4096 B / 0.0034 s` ~= `1.20 MB/s`).
                if sync_calls <= 8 {
                    std::thread::sleep(Duration::from_micros(3400));
                }
                Ok(())
            },
        )
        .unwrap();

        assert!(report.passes_capacity_gate);
        assert!(
            !report.passes_speed_gate,
            "expected < 5.0 MB/s to fail speed gate, got {report:?}"
        );
        assert!(!report.qualified_for_linux_to_go);
        assert!(report.random_4k_write_mbps < MIN_LINUX_TO_GO_RANDOM_4K_MBPS);
        let reason = report
            .rejection_reason
            .as_deref()
            .expect("expected rejection reason");
        assert!(reason.contains("5.0 MB/s"), "{reason}");
    }

    #[test]
    fn togo_4k_benchmark_rejects_small_16gb_fast_drive_and_qualifies_64gb_fast_ssd() {
        // 2. Small 16 GB fast USB drive -> fails 32 GB capacity gate even with fast 4K writes
        let mut small_fast = SparseSimUsbDevice::new(16_000_000_000);
        let small_report = benchmark_4k_random_writes_on_device(
            &mut small_fast,
            16_000_000_000,
            Duration::from_millis(5),
            "/dev/sdc",
            true,
            |_| Ok(()),
        )
        .unwrap();
        assert!(!small_report.passes_capacity_gate);
        assert!(small_report.passes_speed_gate);
        assert!(!small_report.qualified_for_linux_to_go);
        assert!(
            small_report
                .rejection_reason
                .as_deref()
                .unwrap_or("")
                .contains("32 GB")
        );

        // 3. Fast 64 GB external USB SSD -> passes both capacity and 4K speed gates!
        let mut fast_ssd = SparseSimUsbDevice::new(64_000_000_000);
        let ok_report = benchmark_4k_random_writes_on_device(
            &mut fast_ssd,
            64_000_000_000,
            Duration::from_millis(5),
            "/dev/sdd",
            true,
            |_| Ok(()),
        )
        .unwrap();
        assert!(ok_report.passes_capacity_gate);
        assert!(ok_report.passes_speed_gate);
        assert!(ok_report.qualified_for_linux_to_go);
        assert!(ok_report.is_usb_ssd_candidate);
        assert!(ok_report.random_4k_write_mbps >= MIN_LINUX_TO_GO_RANDOM_4K_MBPS);
        assert!(ok_report.rejection_reason.is_none());
    }

    #[test]
    fn togo_4k_benchmark_non_destructively_preserves_every_byte_even_on_error() {
        // 4. Full dense 8 MiB disk image populated with unique non-repeating byte sequence:
        //    verify 100% bit-for-bit preservation after normal completion AND after mid-write I/O error!
        let disk_len = 8 * 1024 * 1024usize;
        let mut original = vec![0u8; disk_len];
        for (i, b) in original.iter_mut().enumerate() {
            *b = ((i.wrapping_mul(131) ^ (i >> 9)) & 0xFF) as u8;
        }

        let mut cursor = Cursor::new(original.clone());
        let rep = benchmark_4k_random_writes_on_device(
            &mut cursor,
            disk_len as u64,
            Duration::from_millis(10),
            "/dev/sdb",
            false,
            |_| Ok(()),
        )
        .unwrap();
        assert!(rep.samples_written >= 8);
        assert_eq!(
            cursor.into_inner(),
            original,
            "non-destructive 4K benchmark must restore 100% of disk bytes bit-for-bit!"
        );

        // Also test `Drop`-safe emergency restoration when a write fails mid-benchmark!
        let mut err_dev = SparseSimUsbDevice::new(64_000_000_000);
        let offsets = select_benchmark_4k_offsets(64_000_000_000, 64).unwrap();
        for (idx, &off) in offsets.iter().enumerate() {
            err_dev.seed_pattern_page(off, (idx as u8).wrapping_add(0x21));
        }
        let snapshot_before = err_dev.pages.clone();
        err_dev.fail_on_write_call = Some(5); // Fail on 5th 4K random write

        let res = benchmark_4k_random_writes_on_device(
            &mut err_dev,
            64_000_000_000,
            Duration::from_millis(50),
            "/dev/sdb",
            false,
            |_| Ok(()),
        );
        assert!(res.is_err());
        assert_eq!(
            err_dev.pages, snapshot_before,
            "Drop guard must restore all previously written 4 KiB sectors on mid-benchmark error"
        );
    }
}
