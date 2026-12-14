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

use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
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

/// Size of the temporary benchmark file (`4 MiB`) created on a mounted partition for 100%
/// non-destructive 4 KiB random write testing (zero raw sectors of existing files are touched).
const TEMP_BENCHMARK_FILE_BYTES: u64 = 4 * 1024 * 1024;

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

/// How the `Linux To Go` speed qualification report was gathered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BenchmarkMethod {
    /// Safe 4 KiB random writes inside a temporary file on a mounted partition (zero user sector risk).
    #[default]
    TempFileDirectIo,
    /// Read-only hardware bus / UASP / SSD attribute probe (used when no writable partition is mounted).
    HardwareBusProbe,
    /// Raw block device 4 KiB benchmark run *only* after explicit wipe confirmation right before flashing.
    PostWipeRawDevice,
}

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
    #[serde(default)]
    pub method: BenchmarkMethod,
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

fn select_scattered_4k_offsets(window_bytes: u64, max_slots: usize) -> std::io::Result<Vec<u64>> {
    const BLOCK_4K: u64 = 4096;
    let total_blocks = window_bytes / BLOCK_4K;
    if total_blocks < 8 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("benchmark window ({window_bytes} B) is too small for 4K random writes"),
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
        offsets.push(idx * BLOCK_4K);
    }
    let mut rng = window_bytes ^ 0xD1B5_4A32_D192_ED03;
    for i in (1..offsets.len()).rev() {
        let j = (splitmix64_next(&mut rng) as usize) % (i + 1);
        offsets.swap(i, j);
    }
    Ok(offsets)
}

/// Core 4 KiB random write benchmark engine operating on an isolated target (`temp_file` or a
/// freshly wipe-authorized raw disk). Never reads/modifies live user filesystem sectors in place!
#[allow(clippy::too_many_arguments)]
pub fn run_4k_random_write_probe<T: Write + Seek>(
    target: &mut T,
    window_start: u64,
    window_bytes: u64,
    reported_disk_bytes: u64,
    duration_budget: Duration,
    disk_id: &str,
    is_usb_ssd_candidate: bool,
    method: BenchmarkMethod,
    mut sync_fn: impl FnMut(&mut T) -> std::io::Result<()>,
) -> std::io::Result<UsbSpeedBenchmarkReport> {
    const MAX_SLOTS: usize = 64;
    const MIN_WRITE_SAMPLES: u32 = 8;
    const MAX_WRITE_SAMPLES: u32 = 256;

    let rel_offsets = select_scattered_4k_offsets(window_bytes, MAX_SLOTS)?;

    let mut patterns = [
        AlignedBlock4K::default(),
        AlignedBlock4K::default(),
        AlignedBlock4K::default(),
        AlignedBlock4K::default(),
    ];
    for (idx, pat) in patterns.iter_mut().enumerate() {
        fill_high_entropy_4k(pat, (idx as u64).wrapping_add(1).wrapping_mul(0x517C_C1B7));
    }

    let min_samples = MIN_WRITE_SAMPLES.min(rel_offsets.len() as u32).max(1);
    let mut samples_written = 0u32;
    let start_ts = Instant::now();

    while samples_written < MAX_WRITE_SAMPLES {
        let slot_idx = (samples_written as usize) % rel_offsets.len();
        let offset = window_start + rel_offsets[slot_idx];
        let pat = &patterns[(samples_written as usize) & 3];

        target.seek(SeekFrom::Start(offset))?;
        target.write_all(&pat.0)?;
        sync_fn(target)?;
        samples_written += 1;

        if samples_written >= min_samples && start_ts.elapsed() >= duration_budget {
            break;
        }
    }
    let elapsed = start_ts.elapsed();

    let secs = elapsed.as_secs_f64().max(1e-6);
    let total_written_bytes = u64::from(samples_written) * 4096;
    let random_4k_write_mbps = (total_written_bytes as f64) / secs / 1_000_000.0;
    let iops_4k = f64::from(samples_written) / secs;
    let elapsed_ms = elapsed.as_millis() as u64;

    Ok(build_togo_benchmark_report(
        disk_id,
        reported_disk_bytes,
        random_4k_write_mbps,
        iops_4k,
        samples_written,
        elapsed_ms,
        is_usb_ssd_candidate,
        method,
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_togo_benchmark_report(
    disk_id: &str,
    size_bytes: u64,
    random_4k_write_mbps: f64,
    iops_4k: f64,
    samples_written: u32,
    elapsed_ms: u64,
    is_usb_ssd_candidate: bool,
    method: BenchmarkMethod,
) -> UsbSpeedBenchmarkReport {
    let passes_capacity_gate = size_bytes >= MIN_LINUX_TO_GO_DISK_BYTES;
    let passes_speed_gate = match method {
        BenchmarkMethod::HardwareBusProbe => is_usb_ssd_candidate,
        BenchmarkMethod::TempFileDirectIo | BenchmarkMethod::PostWipeRawDevice => {
            random_4k_write_mbps >= MIN_LINUX_TO_GO_RANDOM_4K_MBPS
        }
    };
    let qualified_for_linux_to_go = passes_capacity_gate && passes_speed_gate;

    let rejection_reason = if qualified_for_linux_to_go {
        None
    } else {
        let mut reasons = Vec::new();
        if !passes_capacity_gate {
            let cap_gb = size_bytes as f64 / 1_000_000_000.0;
            let min_gb = MIN_LINUX_TO_GO_DISK_BYTES as f64 / 1_000_000_000.0;
            reasons.push(format!(
                "drive capacity ({cap_gb:.1} GB) is below the {min_gb:.0} GB Linux To Go minimum"
            ));
        }
        if !passes_speed_gate {
            match method {
                BenchmarkMethod::HardwareBusProbe => reasons.push(
                    "no writable partition is mounted for a safe non-destructive 4K file benchmark, and hardware bus attributes indicate a removable thumb drive rather than a UASP/Thunderbolt external SSD (mount a FAT32/exFAT partition to run a live 4K speed test, or use an external SSD)".into(),
                ),
                BenchmarkMethod::TempFileDirectIo | BenchmarkMethod::PostWipeRawDevice => {
                    reasons.push(format!(
                        "physical 4K random write speed ({random_4k_write_mbps:.2} MB/s, {iops_4k:.0} IOPS) is below the {MIN_LINUX_TO_GO_RANDOM_4K_MBPS:.1} MB/s Linux To Go redline (use a USB 3.2/USB4 external SSD / fast UASP drive, or choose standard Installer Mode)"
                    ));
                }
            }
        }
        Some(reasons.join("; "))
    };

    UsbSpeedBenchmarkReport {
        disk_id: disk_id.to_string(),
        size_bytes,
        random_4k_write_mbps,
        iops_4k,
        samples_written,
        elapsed_ms,
        is_usb_ssd_candidate,
        passes_capacity_gate,
        passes_speed_gate,
        qualified_for_linux_to_go,
        rejection_reason,
        method,
    }
}

struct TempFileCleanup(PathBuf);

impl Drop for TempFileCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 100% non-destructive 4 KiB random write benchmark inside a temporary hidden file on a mounted
/// partition (`mount_dir`) of `disk`.
///
/// Even if the drive is yanked or power is lost mid-benchmark, ZERO existing user files,
/// filesystem metadata of other files, or partition tables are ever overwritten.
pub fn benchmark_4k_in_mounted_dir(
    mount_dir: &Path,
    disk: &PhysicalDisk,
    duration_budget: Duration,
) -> std::io::Result<UsbSpeedBenchmarkReport> {
    let probe_path = mount_dir.join(format!(".gfl-4k-bench-{}.tmp", std::process::id()));
    let _cleanup = TempFileCleanup(probe_path.clone());

    // Pre-allocate the 4 MiB temporary file before enabling cache-bypass flags.
    {
        let mut init_file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&probe_path)?;
        let zero = vec![0u8; 64 * 1024];
        let mut remaining = TEMP_BENCHMARK_FILE_BYTES;
        while remaining > 0 {
            let chunk = remaining.min(zero.len() as u64) as usize;
            init_file.write_all(&zero[..chunk])?;
            remaining -= chunk as u64;
        }
        init_file.sync_all()?;
    }

    let mut file = open_direct_io_temp_file(&probe_path)?;
    let is_ssd = disk.is_ssd_like.unwrap_or(!disk.removable);

    #[cfg(target_os = "macos")]
    let res = run_4k_random_write_probe(
        &mut file,
        0,
        TEMP_BENCHMARK_FILE_BYTES,
        disk.size_bytes,
        duration_budget,
        &disk.disk_id,
        is_ssd,
        BenchmarkMethod::TempFileDirectIo,
        |f| {
            use std::os::fd::AsRawFd;
            if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_FULLFSYNC) } < 0 {
                f.sync_all()?;
            }
            Ok(())
        },
    );

    #[cfg(not(target_os = "macos"))]
    let res = run_4k_random_write_probe(
        &mut file,
        0,
        TEMP_BENCHMARK_FILE_BYTES,
        disk.size_bytes,
        duration_budget,
        &disk.disk_id,
        is_ssd,
        BenchmarkMethod::TempFileDirectIo,
        |f| f.sync_data(),
    );

    drop(file);
    res
}

fn open_direct_io_temp_file(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH,
        };
        if let Ok(f) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH)
            .open(path)
        {
            return Ok(f);
        }
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(f) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_DIRECT | libc::O_SYNC)
            .open(path)
        {
            return Ok(f);
        }
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
    }

    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        unsafe {
            let _ = libc::fcntl(f.as_raw_fd(), libc::F_NOCACHE, 1);
        }
        Ok(f)
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
    }
}

/// Read-only hardware qualification report used when a drive has no mounted writable partition
/// (so we NEVER touch raw sectors on an unconfirmed user drive).
pub fn hardware_bus_togo_report(disk: &PhysicalDisk) -> UsbSpeedBenchmarkReport {
    let is_ssd = disk.is_ssd_like.unwrap_or(!disk.removable) || disk.bus == StorageBus::Thunderbolt;
    build_togo_benchmark_report(
        &disk.disk_id,
        disk.size_bytes,
        0.0,
        0.0,
        0,
        0,
        is_ssd,
        BenchmarkMethod::HardwareBusProbe,
    )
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
    /// Connected to an 802.1X Enterprise / campus Wi-Fi network (e.g. `eduroam`).
    EnterpriseUnsupported { ssid: String, auth: String },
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

    /// Run a `< 1s` raw 4 KiB random write benchmark **ONLY AFTER** the user has explicitly
    /// confirmed wiping the drive and right before streaming the `Linux To Go` image.
    ///
    /// Probes `[1 MiB, min(size_bytes, 4 GiB) - 1 MiB]` directly on the authorized raw handle.
    pub fn benchmark_4k_after_wipe_consent(
        &mut self,
        duration_budget: Duration,
        is_usb_ssd_candidate: bool,
    ) -> std::io::Result<UsbSpeedBenchmarkReport> {
        if !self.is_writable {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "cannot run post-wipe write benchmark on a read-only USB handle",
            ));
        }
        const ONE_MIB: u64 = 1024 * 1024;
        const FOUR_GIB: u64 = 4 * 1024 * ONE_MIB;
        let window_start = if self.size_bytes >= 4 * ONE_MIB {
            ONE_MIB
        } else {
            4096
        };
        let window_end = if self.size_bytes >= 4 * ONE_MIB {
            (self.size_bytes.min(FOUR_GIB).saturating_sub(ONE_MIB) / 4096) * 4096
        } else {
            (self.size_bytes / 4096) * 4096
        };
        let window_bytes = window_end.saturating_sub(window_start);
        let id = self.disk_id.clone();
        let sz = self.size_bytes;
        run_4k_random_write_probe(
            &mut self.file,
            window_start,
            window_bytes,
            sz,
            duration_budget,
            &id,
            is_usb_ssd_candidate,
            BenchmarkMethod::PostWipeRawDevice,
            |f| f.sync_data(),
        )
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
    LowUnallocatedDiskSpace,
    LowSystemRam,
    AppleSiliconTargetPcNote,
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
            benchmark_4k_in_mounted_dir(tmp.path(), &fast_ssd, Duration::from_millis(20)).unwrap();
        assert_eq!(rep.method, BenchmarkMethod::TempFileDirectIo);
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
