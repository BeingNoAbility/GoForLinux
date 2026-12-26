//! Safe non-destructive 4 KiB random write USB speed qualification for Linux To Go.

use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{PhysicalDisk, StorageBus};

/// Iron Law 1 (`Linux To Go`): `32 GB` (decimal) minimum capacity redline for portable live OS drives.
pub const MIN_LINUX_TO_GO_DISK_BYTES: u64 = 32_000_000_000;

/// Iron Law 1 (`Linux To Go`): `5.0 MB/s` minimum physical 4 KiB random write throughput redline.
/// Blocks cheap DRAM-less TLC/QLC USB thumb drives (`0.05..1.5 MB/s` 4K writes) that freeze under
/// desktop package updates, browser profiles, and journaled filesystem I/O.
pub const MIN_LINUX_TO_GO_RANDOM_4K_MBPS: f64 = 5.0;

/// Default wall-clock time budget (`1000 ms`) for the cache-bypassed 4 KiB random write benchmark.
pub const DEFAULT_TOGO_BENCHMARK_BUDGET: Duration = Duration::from_millis(1000);

/// Primary size of the temporary benchmark file (`16 MiB`) created on a mounted partition for
/// 100% non-destructive 4 KiB random write testing (zero raw sectors of existing files are touched).
const TEMP_BENCHMARK_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Fallback temporary benchmark file size (`4 MiB`) when a partition has tight free space.
const FALLBACK_BENCHMARK_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Concurrent worker queue depth (`QD4`) used when OS-cache-bypassed Direct I/O is active,
/// matching real UASP/NVMe OS workloads without forcing hardware `NVMe FLUSH` on every 4 KiB write.
const DIRECT_IO_QUEUE_DEPTH: usize = 4;
/// Number of untimed 4 KiB warmup writes issued before starting the timer to wake USB 3.x / NVMe
/// drives out of Selective Suspend / APST low-power states.
const WARMUP_4K_WRITES: usize = 16;
/// Number of scattered 4 KiB writes per `fdatasync`/`FlushFileBuffers` batch when Direct I/O is
/// unavailable on a mounted filesystem (e.g. Linux FUSE `ntfs-3g`), amortizing hardware FLUSH
/// latency while still defeating sequential write coalescing.
pub(crate) const BUFFERED_SYNC_BATCH_WRITES: u32 = 32;
/// High sample ceiling (`65,536 × 4 KiB = 256 MiB`) so fast USB4/NVMe SSDs run for the full
/// `duration_budget` steady-state window instead of stopping prematurely at 1 MiB.
const MAX_BENCHMARK_4K_SAMPLES: u32 = 65_536;

/// Shared heuristic recognizing common external NVMe / SATA portable SSDs and USB-to-NVMe
/// bridge controllers whose reported model string may omit literal `"SSD"` or `"NVME"`.
pub(crate) fn model_hints_external_ssd(model: &str) -> bool {
    let up = model.to_ascii_uppercase();
    [
        "SSD",
        "NVME",
        "PSSD",
        "RTL9210",
        "ASM2362",
        "ASM2364",
        "ASM2464",
        "JMS583",
        "VL716",
        "SN850",
        "SN770",
        "SN580",
        "990 PRO",
        "980 PRO",
        "970 EVO",
        "T7 SHIELD",
        "T7 TOUCH",
        "SAMSUNG T7",
        "SAMSUNG T9",
        "EXTREME PRO",
        "SANDISK EXTREME",
        "CRUCIAL X9",
        "CRUCIAL X10",
        "CRUCIAL X8",
        "SOLIDIGM",
        "SK HYNIX",
        "KC3000",
        "FURY RENEGADE",
    ]
    .iter()
    .any(|kw| up.contains(kw))
}

/// How the `Linux To Go` speed qualification report was gathered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BenchmarkMethod {
    /// Safe QD4 4 KiB direct-I/O random writes inside a temporary file on a mounted partition
    /// (bypasses OS page cache without per-write hardware FLUSH barriers; finishes with a single
    /// media-commit flush inside the timed window).
    #[default]
    TempFileDirectIo,
    /// Safe batched 4 KiB random writes (flushing every 32 scattered 4 KiB writes + final flush)
    /// when the mounted filesystem rejects `O_DIRECT` / `FILE_FLAG_NO_BUFFERING` (e.g. FUSE).
    TempFileBuffered,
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

fn build_high_entropy_patterns() -> [AlignedBlock4K; 4] {
    let mut patterns = [
        AlignedBlock4K::default(),
        AlignedBlock4K::default(),
        AlignedBlock4K::default(),
        AlignedBlock4K::default(),
    ];
    for (idx, pat) in patterns.iter_mut().enumerate() {
        fill_high_entropy_4k(pat, (idx as u64).wrapping_add(1).wrapping_mul(0x517C_C1B7));
    }
    patterns
}

/// Input specification for [`run_4k_random_write_probe`].
#[derive(Debug, Clone, Copy)]
pub struct Probe4KSpec<'a> {
    pub window_start: u64,
    pub window_bytes: u64,
    pub reported_disk_bytes: u64,
    pub duration_budget: Duration,
    pub disk_id: &'a str,
    pub is_usb_ssd_candidate: bool,
    pub method: BenchmarkMethod,
}

#[derive(Debug, Clone, Copy)]
struct BenchmarkSampleStats<'a> {
    disk_id: &'a str,
    size_bytes: u64,
    random_4k_write_mbps: f64,
    iops_4k: f64,
    samples_written: u32,
    elapsed_ms: u64,
    is_usb_ssd_candidate: bool,
    method: BenchmarkMethod,
}

/// Core 4 KiB random write benchmark engine operating on an isolated target (`temp_file` or a
/// freshly wipe-authorized raw disk). Never reads/modifies live user filesystem sectors in place!
pub fn run_4k_random_write_probe<T: Write + Seek>(
    target: &mut T,
    spec: &Probe4KSpec<'_>,
    mut sync_fn: impl FnMut(&mut T) -> std::io::Result<()>,
) -> std::io::Result<UsbSpeedBenchmarkReport> {
    const MAX_SLOTS: usize = 1024;
    const MIN_WRITE_SAMPLES: u32 = 8;

    let batch_sync_every = match spec.method {
        BenchmarkMethod::TempFileBuffered => BUFFERED_SYNC_BATCH_WRITES,
        BenchmarkMethod::TempFileDirectIo
        | BenchmarkMethod::PostWipeRawDevice
        | BenchmarkMethod::HardwareBusProbe => 0,
    };

    let rel_offsets = select_scattered_4k_offsets(spec.window_bytes, MAX_SLOTS)?;
    let patterns = build_high_entropy_patterns();

    // Untimed warmup to wake USB 3.x Selective Suspend / NVMe APST links.
    let warmup_count = WARMUP_4K_WRITES.min(rel_offsets.len());
    for (i, &rel) in rel_offsets.iter().take(warmup_count).enumerate() {
        target.seek(SeekFrom::Start(spec.window_start + rel))?;
        target.write_all(&patterns[i & 3].0)?;
    }
    if batch_sync_every > 0 {
        sync_fn(target)?;
    }

    let min_samples = MIN_WRITE_SAMPLES.min(rel_offsets.len() as u32).max(1);
    let mut samples_written = 0u32;
    let start_ts = Instant::now();

    while samples_written < MAX_BENCHMARK_4K_SAMPLES {
        let slot_idx = ((samples_written as usize) + warmup_count) % rel_offsets.len();
        let offset = spec.window_start + rel_offsets[slot_idx];
        let pat = &patterns[(samples_written as usize) & 3];

        target.seek(SeekFrom::Start(offset))?;
        target.write_all(&pat.0)?;
        samples_written += 1;

        if batch_sync_every > 0 && samples_written.is_multiple_of(batch_sync_every) {
            sync_fn(target)?;
        }

        if samples_written >= min_samples && start_ts.elapsed() >= spec.duration_budget {
            break;
        }
    }
    // Force final media commit inside the timed window so drive write-back buffers cannot fake pass.
    sync_fn(target)?;
    let elapsed = start_ts.elapsed();

    let secs = elapsed.as_secs_f64().max(1e-6);
    let total_written_bytes = u64::from(samples_written) * 4096;
    let random_4k_write_mbps = (total_written_bytes as f64) / secs / 1_000_000.0;
    let iops_4k = f64::from(samples_written) / secs;
    let elapsed_ms = elapsed.as_millis() as u64;

    Ok(build_togo_benchmark_report(BenchmarkSampleStats {
        disk_id: spec.disk_id,
        size_bytes: spec.reported_disk_bytes,
        random_4k_write_mbps,
        iops_4k,
        samples_written,
        elapsed_ms,
        is_usb_ssd_candidate: spec.is_usb_ssd_candidate,
        method: spec.method,
    }))
}

fn build_togo_benchmark_report(stats: BenchmarkSampleStats<'_>) -> UsbSpeedBenchmarkReport {
    let BenchmarkSampleStats {
        disk_id,
        size_bytes,
        random_4k_write_mbps,
        iops_4k,
        samples_written,
        elapsed_ms,
        is_usb_ssd_candidate,
        method,
    } = stats;
    let passes_capacity_gate = size_bytes >= MIN_LINUX_TO_GO_DISK_BYTES;
    let passes_speed_gate = match method {
        BenchmarkMethod::HardwareBusProbe => is_usb_ssd_candidate,
        BenchmarkMethod::TempFileDirectIo
        | BenchmarkMethod::TempFileBuffered
        | BenchmarkMethod::PostWipeRawDevice => {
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
                    "no writable partition is mounted for a safe non-destructive 4K file benchmark, and hardware bus attributes indicate a removable thumb drive rather than a UASP/Thunderbolt external SSD (mount a FAT32/exFAT/NTFS partition to run a live 4K speed test, or use an external SSD)".into(),
                ),
                BenchmarkMethod::TempFileDirectIo
                | BenchmarkMethod::TempFileBuffered
                | BenchmarkMethod::PostWipeRawDevice => {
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
        #[cfg(windows)]
        {
            for attempt in 0..5 {
                match std::fs::remove_file(&self.0) {
                    Ok(()) => return,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                    Err(_) if attempt < 4 => {
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    Err(_) => return,
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

fn sync_file_media(file: &std::fs::File) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_FULLFSYNC) } < 0 {
            file.sync_all()?;
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        file.sync_all()
    }
}

fn create_benchmark_temp_file_exclusive(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_TEMPORARY, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        opts.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .attributes(FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_TEMPORARY)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let f = opts.open(path)?;
    if !f.metadata()?.file_type().is_file() {
        let _ = std::fs::remove_file(path);
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing non-regular benchmark temp file",
        ));
    }
    Ok(f)
}

fn preallocate_benchmark_file(
    mount_dir: &Path,
    target_bytes: u64,
) -> std::io::Result<(PathBuf, u64)> {
    let mut last_err = None;
    let mut chosen_path = None;
    let mut created_file = None;
    for _ in 0..8 {
        let mut rnd = [0u8; 16];
        getrandom::fill(&mut rnd).map_err(|e| std::io::Error::other(e.to_string()))?;
        let candidate = mount_dir.join(format!(".gfl-4k-bench-{}.tmp", hex::encode(rnd)));
        match create_benchmark_temp_file_exclusive(&candidate) {
            Ok(f) => {
                chosen_path = Some(candidate);
                created_file = Some(f);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(e);
            }
            Err(e) => return Err(e),
        }
    }
    let (path, mut init_file) = match (chosen_path, created_file) {
        (Some(p), Some(f)) => (p, f),
        _ => {
            return Err(last_err.unwrap_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "failed to allocate unique benchmark temp file",
                )
            }));
        }
    };

    let fill_file = |f: &mut std::fs::File, len: u64| -> std::io::Result<()> {
        f.set_len(0)?;
        f.seek(SeekFrom::Start(0))?;
        let zero = vec![0u8; 64 * 1024];
        let mut remaining = len;
        while remaining > 0 {
            let chunk = remaining.min(zero.len() as u64) as usize;
            f.write_all(&zero[..chunk])?;
            remaining -= chunk as u64;
        }
        sync_file_media(f)?;
        Ok(())
    };

    match fill_file(&mut init_file, target_bytes) {
        Ok(()) => Ok((path, target_bytes)),
        Err(_) if target_bytes > FALLBACK_BENCHMARK_FILE_BYTES => {
            if let Err(e) = fill_file(&mut init_file, FALLBACK_BENCHMARK_FILE_BYTES) {
                drop(init_file);
                let _ = std::fs::remove_file(&path);
                return Err(e);
            }
            Ok((path, FALLBACK_BENCHMARK_FILE_BYTES))
        }
        Err(e) => {
            drop(init_file);
            let _ = std::fs::remove_file(&path);
            Err(e)
        }
    }
}

/// 100% non-destructive 4 KiB random write benchmark inside a temporary hidden file on a mounted
/// partition (`mount_dir`) of `disk`.
///
/// Uses OS-cache-bypassed QD4 Direct I/O (`FILE_FLAG_NO_BUFFERING` on Windows, `O_DIRECT` on
/// Linux, `F_NOCACHE` on macOS) WITHOUT per-4K hardware `FLUSH` barriers, followed by a single
/// final media-commit `sync_all()` inside the timed window so real NVMe/SATA UASP enclosures
/// report accurate throughput (`30..250+ MB/s`) while cheap DRAM-less USB thumb drives remain
/// blocked (`0.1..1.5 MB/s`).
pub fn benchmark_4k_in_mounted_dir(
    mount_dir: &Path,
    disk: &PhysicalDisk,
    duration_budget: Duration,
) -> std::io::Result<UsbSpeedBenchmarkReport> {
    let (probe_path, file_bytes) =
        preallocate_benchmark_file(mount_dir, TEMP_BENCHMARK_FILE_BYTES)?;
    let _cleanup = TempFileCleanup(probe_path.clone());

    let (mut primary_file, mut direct_io_active) = open_direct_io_temp_file(&probe_path)?;
    let is_ssd = disk.is_ssd_like.unwrap_or(false) || disk.bus == StorageBus::Thunderbolt;

    let max_slots = if file_bytes >= TEMP_BENCHMARK_FILE_BYTES {
        1024
    } else {
        512
    };
    let rel_offsets = select_scattered_4k_offsets(file_bytes, max_slots)?;
    let patterns = build_high_entropy_patterns();

    // Untimed warmup also validates that 4 KiB Direct I/O writes are accepted by the underlying
    // filesystem/bridge; if `write_all` rejects `O_DIRECT`/`FILE_FLAG_NO_BUFFERING` (e.g. EINVAL
    // on exotic alignment or FUSE), fall back cleanly to batched buffered I/O.
    if direct_io_active {
        let warmup_count = WARMUP_4K_WRITES.min(rel_offsets.len());
        let mut direct_ok = true;
        for (i, &rel) in rel_offsets.iter().take(warmup_count).enumerate() {
            if primary_file.seek(SeekFrom::Start(rel)).is_err()
                || primary_file.write_all(&patterns[i & 3].0).is_err()
            {
                direct_ok = false;
                break;
            }
        }
        if !direct_ok {
            drop(primary_file);
            primary_file = open_buffered_temp_file(&probe_path)?;
            direct_io_active = false;
        }
    }

    if !direct_io_active {
        let spec = Probe4KSpec {
            window_start: 0,
            window_bytes: file_bytes,
            reported_disk_bytes: disk.size_bytes,
            duration_budget,
            disk_id: &disk.disk_id,
            is_usb_ssd_candidate: is_ssd,
            method: BenchmarkMethod::TempFileBuffered,
        };
        let res = run_4k_random_write_probe(&mut primary_file, &spec, |f| f.sync_data());
        // Ensure final media commit is also reflected (already synced at end of batched loop).
        drop(primary_file);
        return res;
    }

    // Open up to `DIRECT_IO_QUEUE_DEPTH` independent Direct I/O handles (QD4) before starting the
    // timer so UASP / NVMe command queuing is exercised cleanly without handle-open overhead.
    let mut handles = Vec::with_capacity(DIRECT_IO_QUEUE_DEPTH);
    handles.push(primary_file);
    for _ in 1..DIRECT_IO_QUEUE_DEPTH {
        if let Ok((extra, true)) = open_direct_io_temp_file(&probe_path) {
            handles.push(extra);
        } else {
            break;
        }
    }

    let worker_count = handles.len();
    let total_samples = AtomicU32::new(0);
    let any_failed = AtomicBool::new(false);
    let min_samples = 8u32.min(rel_offsets.len() as u32).max(1);
    let first_err: std::sync::Mutex<Option<std::io::Error>> = std::sync::Mutex::new(None);
    let start_barrier = std::sync::Barrier::new(worker_count);
    let flush_barrier = std::sync::Barrier::new(worker_count);

    let start_ts = Instant::now();
    std::thread::scope(|s| {
        for (w_idx, mut handle) in handles.into_iter().enumerate() {
            let offsets_ref = &rel_offsets;
            let patterns_ref = &patterns;
            let total_ref = &total_samples;
            let failed_ref = &any_failed;
            let err_ref = &first_err;
            let start_barrier_ref = &start_barrier;
            let flush_barrier_ref = &flush_barrier;
            s.spawn(move || {
                // Disjoint offset partition per worker so no two threads contend on the same 4K block.
                let mut local_step = 0usize;
                let stride = worker_count;
                let offset_count = offsets_ref.len();
                start_barrier_ref.wait();
                loop {
                    if failed_ref.load(Ordering::Relaxed) {
                        break;
                    }
                    let cur = total_ref.load(Ordering::Relaxed);
                    if cur >= MAX_BENCHMARK_4K_SAMPLES {
                        break;
                    }
                    if cur >= min_samples && start_ts.elapsed() >= duration_budget {
                        break;
                    }

                    let slot = (w_idx + local_step * stride) % offset_count;
                    let off = offsets_ref[slot];
                    let pat = &patterns_ref[(w_idx + local_step) & 3];
                    if let Err(e) = handle
                        .seek(SeekFrom::Start(off))
                        .and_then(|_| handle.write_all(&pat.0))
                    {
                        failed_ref.store(true, Ordering::Relaxed);
                        if let Ok(mut guard) = err_ref.lock()
                            && guard.is_none()
                        {
                            *guard = Some(e);
                        }
                        break;
                    }
                    local_step += 1;
                    total_ref.fetch_add(1, Ordering::Relaxed);
                }
                // Wait for every worker to finish its writes, then issue ONE media-commit barrier
                // directly on worker 0's already-open handle (avoiding a fresh CreateFileW open
                // inside the timed window that triggers Windows Defender on-open scan jitter).
                flush_barrier_ref.wait();
                if w_idx == 0
                    && !failed_ref.load(Ordering::Relaxed)
                    && let Err(e) = sync_file_media(&handle)
                {
                    failed_ref.store(true, Ordering::Relaxed);
                    if let Ok(mut guard) = err_ref.lock()
                        && guard.is_none()
                    {
                        *guard = Some(e);
                    }
                }
            });
        }
    });

    if let Some(err) = first_err.into_inner().ok().flatten() {
        return Err(err);
    }

    let elapsed = start_ts.elapsed();
    let samples_written = total_samples.load(Ordering::Relaxed);
    let secs = elapsed.as_secs_f64().max(1e-6);
    let total_written_bytes = u64::from(samples_written) * 4096;
    let random_4k_write_mbps = (total_written_bytes as f64) / secs / 1_000_000.0;
    let iops_4k = f64::from(samples_written) / secs;
    let elapsed_ms = elapsed.as_millis() as u64;

    Ok(build_togo_benchmark_report(BenchmarkSampleStats {
        disk_id: &disk.disk_id,
        size_bytes: disk.size_bytes,
        random_4k_write_mbps,
        iops_4k,
        samples_written,
        elapsed_ms,
        is_usb_ssd_candidate: is_ssd,
        method: BenchmarkMethod::TempFileDirectIo,
    }))
}

fn verify_regular_benchmark_file(f: std::fs::File) -> std::io::Result<std::fs::File> {
    if !f.metadata()?.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing non-regular benchmark temp file",
        ));
    }
    Ok(f)
}

fn open_buffered_temp_file(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        verify_regular_benchmark_file(f)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        verify_regular_benchmark_file(f)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        verify_regular_benchmark_file(f)
    }
}

/// Open `path` with OS page-cache bypass (`FILE_FLAG_NO_BUFFERING` / `O_DIRECT` / `F_NOCACHE`)
/// WITHOUT write-through/O_SYNC so individual 4 KiB writes are not serialized by hardware
/// `NVMe FLUSH` barriers. Returns `(file, direct_io_active)`.
fn open_direct_io_temp_file(path: &Path) -> std::io::Result<(std::fs::File, bool)> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_NO_BUFFERING, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        if let Ok(f) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .and_then(verify_regular_benchmark_file)
        {
            return Ok((f, true));
        }
        Ok((open_buffered_temp_file(path)?, false))
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(f) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_DIRECT | libc::O_NOFOLLOW)
            .open(path)
            .and_then(verify_regular_benchmark_file)
        {
            return Ok((f, true));
        }
        Ok((open_buffered_temp_file(path)?, false))
    }

    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        let f = open_buffered_temp_file(path)?;
        let ok = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_NOCACHE, 1) } == 0;
        Ok((f, ok))
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Ok((open_buffered_temp_file(path)?, false))
    }
}

/// Read-only hardware qualification report used when a drive has no mounted writable partition
/// (so we NEVER touch raw sectors on an unconfirmed user drive).
pub fn hardware_bus_togo_report(disk: &PhysicalDisk) -> UsbSpeedBenchmarkReport {
    let is_ssd = disk.is_ssd_like.unwrap_or(false) || disk.bus == StorageBus::Thunderbolt;
    build_togo_benchmark_report(BenchmarkSampleStats {
        disk_id: &disk.disk_id,
        size_bytes: disk.size_bytes,
        random_4k_write_mbps: 0.0,
        iops_4k: 0.0,
        samples_written: 0,
        elapsed_ms: 0,
        is_usb_ssd_candidate: is_ssd,
        method: BenchmarkMethod::HardwareBusProbe,
    })
}
