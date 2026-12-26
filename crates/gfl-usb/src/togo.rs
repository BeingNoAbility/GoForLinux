//! # Linux To Go (`.raw.zst` Streaming Direct-Flash + Pure-Rust Adaptive GPT Relocation)
//!
//! Streams a compressed `.raw.zst` (including multi-frame `zstd -T0` archives and RFC 8878
//! skippable frames, or uncompressed `.raw` / `.img` images) pre-installed Golden Portable Linux
//! GPT image directly onto a USB SSD (`Read + Write + Seek`) through [`AlignedSectorDevice`],
//! validates UEFI removable-media bootability (`EFI/BOOT/BOOTX64.EFI`), appends 1 MiB-aligned tail
//! `GFLSEED` (`32 MiB`) and optional `GFLCACHE` partitions, expands Partition 2 (`GFLROOT`) across
//! the entire middle of the SSD, zeroes the embedded base-image backup GPT, and relocates the
//! Backup GPT header + partition array to the physical end of the SSD.

use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use gfl_schema::OverlayFile;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::gpt::LBA;
use crate::{
    AlignedReadDevice, AlignedSectorDevice, OFFLINE_CACHE_LABEL, OfflineCachePartitionSpec,
    ReadOnlyFatSlice, UsbError, WriteProgress, check_rel_path, collect_offline_cache_entries,
    fat32, gpt, offline_cache_partition_bytes, open_regular_file_nofollow,
    populate_offline_cache_partition, sanity_walk_fat_root,
};

/// Default minimum target USB SSD capacity (`32 GB` decimal) for `Linux To Go`.
pub const MIN_TOGO_DISK_BYTES: u64 = 32_000_000_000;
/// Volume & GPT partition label for Partition 3 (`32 MiB` VFAT first-boot seed volume).
pub const TOGO_SEED_LABEL: &str = "GFLSEED";
/// Default GPT partition name for Partition 2 (expandable Linux root volume).
pub const TOGO_ROOT_LABEL: &str = "GFLROOT";
/// Default byte size (`32 MiB`) of Partition 3 (`GFLSEED`).
pub const TOGO_SEED_BYTES: u64 = 32 * 1024 * 1024;
/// RFC 8878 Zstandard frame magic number (`0xFD2FB528`, little-endian `[0x28, 0xB5, 0x2F, 0xFD]`).
pub const ZSTD_FRAME_MAGIC: u32 = 0xFD2F_B528;

const SKIPPABLE_MAGIC_BASE: u32 = 0x184D_2A50;
const SKIPPABLE_MAGIC_MASK: u32 = 0xFFFF_FFF0;
const MIB: u64 = 1024 * 1024;
const MIB_ALIGN_LBAS: u64 = MIB / LBA; // 2048 LBAs
const STREAM_WRITE_CHUNK: usize = 1024 * 1024; // 1 MiB aligned write buffer
const GPT_ENTRY_SIZE: usize = 128;
const GPT_NUM_ENTRIES: usize = 128;
const GPT_ENTRY_ARRAY_BYTES: usize = GPT_NUM_ENTRIES * GPT_ENTRY_SIZE; // 16 KiB = 32 LBAs
const GPT_ENTRY_LBAS: u64 = (GPT_ENTRY_ARRAY_BYTES as u64) / LBA; // 32 LBAs
const GPT_TAIL_RESERVED_LBAS: u64 = GPT_ENTRY_LBAS + 1; // 33 LBAs at end of disk

/// Physical capacity and sector alignment of a `Linux To Go` target block device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToGoDeviceGeometry {
    pub disk_bytes: u64,
    pub sector_align: usize,
}

#[derive(Debug, Clone)]
pub struct ToGoWriteOptions {
    /// Minimum required target disk capacity in bytes (defaults to [`MIN_TOGO_DISK_BYTES`]).
    pub min_target_bytes: u64,
    /// Optional expected SHA-256 hex digest of the compressed `.raw.zst` (or input) stream.
    pub expected_compressed_sha256: Option<String>,
    /// Optional expected SHA-256 hex digest of the decompressed `.raw` image stream.
    pub expected_raw_sha256: Option<String>,
    /// Optional host staging directory for Partition 4 (`GFLCACHE` offline packages & Flatpaks).
    pub offline_cache_dir: Option<PathBuf>,
    /// Byte size of Partition 3 (`GFLSEED`, 1 MiB-aligned; defaults to [`TOGO_SEED_BYTES`] = `32 MiB`).
    pub seed_partition_bytes: u64,
    /// Optional source compressed byte length hint for smoother streaming progress percentages.
    pub source_size_hint: Option<u64>,
}

impl Default for ToGoWriteOptions {
    fn default() -> Self {
        Self {
            min_target_bytes: MIN_TOGO_DISK_BYTES,
            expected_compressed_sha256: None,
            expected_raw_sha256: None,
            offline_cache_dir: None,
            seed_partition_bytes: TOGO_SEED_BYTES,
            source_size_hint: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinuxToGoWriteReport {
    pub total_disk_bytes: u64,
    pub raw_image_bytes: u64,
    pub expanded_root_bytes: u64,
    pub seed_partition_bytes: u64,
    pub cache_partition_bytes: u64,
    pub has_offline_cache: bool,
}

/// Non-destructive pre-wipe validation summary produced by [`preflight_linux_togo_image`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToGoPreflightReport {
    pub is_zstd: bool,
    pub base_partition_count: usize,
    pub esp_first_lba: u64,
    pub esp_last_lba: u64,
    pub root_last_lba: u64,
    pub seed_partition_bytes: u64,
    pub cache_partition_bytes: u64,
    pub verified_compressed_sha256: Option<String>,
}

#[inline]
fn check_cancel(cancel_flag: Option<&AtomicBool>) -> Result<(), UsbError> {
    if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
        Err(UsbError::Cancelled)
    } else {
        Ok(())
    }
}

fn validate_optional_sha256(label: &str, digest: Option<&str>) -> Result<(), UsbError> {
    if let Some(h) = digest
        && (h.len() != 64 || !h.chars().all(|c| c.is_ascii_hexdigit()))
    {
        return Err(UsbError::Layout(format!(
            "invalid {label} SHA-256 hex digest `{h}`"
        )));
    }
    Ok(())
}

/// Reader wrapper that optionally hashes every byte consumed from the compressed/source stream.
struct HashingSource<R> {
    inner: R,
    hasher: Option<Sha256>,
    bytes_read: u64,
}

impl<R: Read> HashingSource<R> {
    fn new(inner: R, enable_hash: bool) -> Self {
        Self {
            inner,
            hasher: enable_hash.then(Sha256::new),
            bytes_read: 0,
        }
    }

    fn finalize_hex(self) -> Option<String> {
        self.hasher.map(|h| hex::encode(h.finalize()))
    }
}

impl<R: Read> Read for HashingSource<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            if let Some(ref mut h) = self.hasher {
                h.update(&buf[..n]);
            }
            self.bytes_read = self.bytes_read.saturating_add(n as u64);
        }
        Ok(n)
    }
}

#[inline]
fn is_zstd_or_skippable_magic(magic_le: u32) -> bool {
    magic_le == ZSTD_FRAME_MAGIC || (magic_le & SKIPPABLE_MAGIC_MASK) == SKIPPABLE_MAGIC_BASE
}

/// Aligned 1 MiB streaming accumulator writing decompressed raw image bytes to `LBA 0..` while
/// enforcing `max_raw_bytes` and optionally computing the raw SHA-256 digest only when requested.
struct RawImageSink<'a, W: Write + Seek> {
    dev: &'a mut W,
    buf: Vec<u8>,
    filled: usize,
    written_total: u64,
    max_raw_bytes: u64,
    raw_hasher: Option<Sha256>,
}

impl<'a, W: Write + Seek> RawImageSink<'a, W> {
    fn new(dev: &'a mut W, max_raw_bytes: u64, compute_raw_hash: bool) -> io::Result<Self> {
        dev.seek(SeekFrom::Start(0))?;
        Ok(Self {
            dev,
            buf: vec![0u8; STREAM_WRITE_CHUNK],
            filled: 0,
            written_total: 0,
            max_raw_bytes,
            raw_hasher: compute_raw_hash.then(Sha256::new),
        })
    }

    fn push_bytes(&mut self, mut data: &[u8]) -> Result<(), UsbError> {
        let next_total = self
            .written_total
            .checked_add(data.len() as u64)
            .ok_or_else(|| UsbError::Layout("raw image byte length overflow".into()))?;
        if next_total > self.max_raw_bytes {
            return Err(UsbError::Layout(format!(
                "decompressed Linux To Go base image exceeds available partition region ({next_total} > {} bytes); use a larger USB SSD",
                self.max_raw_bytes
            )));
        }
        if let Some(ref mut h) = self.raw_hasher {
            h.update(data);
        }
        self.written_total = next_total;

        while !data.is_empty() {
            let space = self.buf.len() - self.filled;
            let take = space.min(data.len());
            self.buf[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
            if self.filled == self.buf.len() {
                self.dev.write_all(&self.buf)?;
                self.filled = 0;
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(u64, Option<String>), UsbError> {
        if self.written_total == 0 {
            return Err(UsbError::Layout(
                "Linux To Go source image decompressed to 0 bytes".into(),
            ));
        }
        if !self.written_total.is_multiple_of(LBA) {
            return Err(UsbError::Layout(format!(
                "decompressed Linux To Go base image ({} bytes) is not a multiple of 512-byte sectors",
                self.written_total
            )));
        }
        if self.filled > 0 {
            self.dev.write_all(&self.buf[..self.filled])?;
            self.filled = 0;
        }
        let digest = self.raw_hasher.map(|h| hex::encode(h.finalize()));
        Ok((self.written_total, digest))
    }
}

fn derived_part_guid(disk_guid: &[u8; 16], tag: &str) -> [u8; 16] {
    let mut h = Sha256::new();
    h.update(disk_guid);
    h.update(b":");
    h.update(tag.as_bytes());
    let digest = h.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    b[7] = (b[7] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    b
}

/// Resolved local Linux To Go image input: either a single `.raw.zst`/`.raw`/`.img` file or a
/// contiguous multi-part sequence (`.raw.zst.part00`, `.part01`, ...) streamed directly without
/// creating a merged temporary copy on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LocalToGoSource {
    Single {
        path: PathBuf,
        total_bytes: u64,
    },
    MultiPart {
        base_name: String,
        parts: Vec<PathBuf>,
        total_bytes: u64,
    },
}

impl LocalToGoSource {
    pub fn paths(&self) -> &[PathBuf] {
        match self {
            Self::Single { path, .. } => std::slice::from_ref(path),
            Self::MultiPart { parts, .. } => parts,
        }
    }

    pub fn part_count(&self) -> usize {
        self.paths().len()
    }

    pub fn is_multipart(&self) -> bool {
        matches!(self, Self::MultiPart { .. })
    }

    pub fn primary_path(&self) -> &Path {
        &self.paths()[0]
    }

    pub fn total_bytes(&self) -> u64 {
        match self {
            Self::Single { total_bytes, .. } | Self::MultiPart { total_bytes, .. } => *total_bytes,
        }
    }

    pub fn display_name(&self) -> String {
        match self {
            Self::Single { path, .. } => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned()),
            Self::MultiPart { base_name, .. } => base_name.clone(),
        }
    }
}

/// Inspect a filename for a numeric split-part suffix `<base>.part<digits>` (e.g.
/// `gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00`), returning `(base_name, index, digit_width)`.
///
/// Deliberately ignores `.part` (no digits, an incomplete download temp file).
fn split_numeric_part_filename(name: &str) -> Option<(&str, usize, usize)> {
    let (base, digits) = name.rsplit_once(".part")?;
    if base.is_empty() || digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let idx = digits.parse::<usize>().ok()?;
    Some((base, idx, digits.len()))
}

/// Resolve a user-selected Linux To Go image path into either a single regular file or a validated,
/// contiguous multi-part `.part00..partNN` sequence in the same directory.
///
/// Fail-closed invariants:
/// - Every file is verified as a regular non-symlink file via `open_regular_file_nofollow`.
/// - Multi-part sequences MUST start at index `0`, contain at least 2 parts, have zero gaps
///   (e.g. `part00` + `part02` missing `part01` errors immediately naming the missing file), and
///   have no duplicate numeric indices.
pub fn resolve_local_togo_parts(path: &Path) -> Result<LocalToGoSource, UsbError> {
    let file_name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
        UsbError::Layout(format!("invalid Linux To Go path `{}`", path.display()))
    })?;

    let Some((base_name, _selected_idx, width)) = split_numeric_part_filename(file_name) else {
        let (_, meta) = open_regular_file_nofollow(path)?;
        return Ok(LocalToGoSource::Single {
            path: path.to_path_buf(),
            total_bytes: meta.len(),
        });
    };

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let prefix = format!("{base_name}.part");
    let mut by_index: std::collections::BTreeMap<usize, PathBuf> =
        std::collections::BTreeMap::new();
    let rd = std::fs::read_dir(parent).map_err(|e| {
        UsbError::Io(io::Error::new(
            e.kind(),
            format!(
                "cannot read directory `{}` for split To-Go parts: {e}",
                parent.display()
            ),
        ))
    })?;
    for entry in rd {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if let Some(digits) = name_str.strip_prefix(&prefix)
            && !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_digit())
            && let Ok(idx) = digits.parse::<usize>()
            && by_index.insert(idx, entry.path()).is_some()
        {
            return Err(UsbError::Layout(format!(
                "ambiguous duplicate split part index {idx} for `{base_name}` in `{}`",
                parent.display()
            )));
        }
    }

    const MAX_SPLIT_PARTS: usize = 256;
    if by_index.is_empty() {
        return Err(UsbError::Layout(format!(
            "no split parts found for `{base_name}` in `{}`",
            parent.display()
        )));
    }
    let max_idx = *by_index.keys().next_back().unwrap();
    if max_idx >= MAX_SPLIT_PARTS {
        return Err(UsbError::Layout(format!(
            "split part index {max_idx} for `{base_name}` exceeds maximum supported {MAX_SPLIT_PARTS} parts"
        )));
    }
    let mut parts = Vec::with_capacity(by_index.len());
    let mut total_bytes = 0u64;
    for expected in 0..=max_idx {
        let Some(part_path) = by_index.remove(&expected) else {
            let missing_name = format!("{base_name}.part{expected:0width$}");
            return Err(UsbError::Layout(format!(
                "missing split part `{missing_name}` (found parts 0..={max_idx} in `{}`; place all contiguous `.partNN` files in the same folder)",
                parent.display()
            )));
        };
        let (_, meta) = open_regular_file_nofollow(&part_path)?;
        if meta.len() == 0 {
            return Err(UsbError::Layout(format!(
                "split part `{}` is empty (0 bytes)",
                part_path.display()
            )));
        }
        total_bytes = total_bytes
            .checked_add(meta.len())
            .ok_or_else(|| UsbError::Layout("split Linux To Go total size overflow".into()))?;
        parts.push(part_path);
    }

    if parts.len() < 2 {
        let next_name = format!("{base_name}.part{:0width$}", 1);
        return Err(UsbError::Layout(format!(
            "incomplete split Linux To Go image: only `{file_name}` was found (missing `{next_name}` in `{}`)",
            parent.display()
        )));
    }

    Ok(LocalToGoSource::MultiPart {
        base_name: base_name.to_string(),
        parts,
        total_bytes,
    })
}

/// Zero-copy sequential & seekable reader over one or more ordered regular files (e.g.
/// `.raw.zst.part00`, `.part01`, `.part02`), presenting them as a single contiguous byte stream
/// without writing a merged copy to disk.
pub struct MultiPartFileReader {
    files: Vec<(std::fs::File, u64)>,
    current_idx: usize,
    current_offset: u64,
    global_pos: u64,
    total_len: u64,
}

impl MultiPartFileReader {
    pub fn open_source(source: &LocalToGoSource) -> Result<Self, UsbError> {
        let mut open_files = Vec::with_capacity(source.part_count());
        for p in source.paths() {
            let (f, _) = open_regular_file_nofollow(p)?;
            open_files.push(f);
        }
        Self::from_open_files(open_files).map_err(UsbError::Io)
    }

    pub fn from_open_files(files: Vec<std::fs::File>) -> io::Result<Self> {
        let mut entries = Vec::with_capacity(files.len());
        let mut total_len = 0u64;
        for mut f in files {
            let len = f.metadata()?.len();
            f.seek(SeekFrom::Start(0))?;
            total_len = total_len.checked_add(len).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "multi-part file length overflow",
                )
            })?;
            entries.push((f, len));
        }
        Ok(Self {
            files: entries,
            current_idx: 0,
            current_offset: 0,
            global_pos: 0,
            total_len,
        })
    }

    pub fn total_len(&self) -> u64 {
        self.total_len
    }
}

impl Read for MultiPartFileReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.current_idx < self.files.len() {
            let (ref mut file, len) = self.files[self.current_idx];
            if self.current_offset >= len {
                self.current_idx += 1;
                self.current_offset = 0;
                if let Some((next_f, _)) = self.files.get_mut(self.current_idx) {
                    next_f.seek(SeekFrom::Start(0))?;
                }
                continue;
            }
            let remaining = (len - self.current_offset) as usize;
            let want = buf.len().min(remaining);
            let n = file.read(&mut buf[..want])?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "split part file was truncated during read",
                ));
            }
            self.current_offset += n as u64;
            self.global_pos += n as u64;
            return Ok(n);
        }
        Ok(0)
    }
}

impl Seek for MultiPartFileReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target: i128 = match pos {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::End(o) => self.total_len as i128 + o as i128,
            SeekFrom::Current(o) => self.global_pos as i128 + o as i128,
        };
        if target < 0 || target > self.total_len as i128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek outside multi-part stream bounds",
            ));
        }
        let target_u64 = target as u64;
        let mut rem = target_u64;
        let mut idx = 0usize;
        while idx < self.files.len() && rem >= self.files[idx].1 {
            if self.files[idx].1 == 0 {
                idx += 1;
                continue;
            }
            rem -= self.files[idx].1;
            idx += 1;
        }
        self.current_idx = idx;
        self.current_offset = rem;
        self.global_pos = target_u64;
        if let Some((f, _)) = self.files.get_mut(idx) {
            f.seek(SeekFrom::Start(rem))?;
        }
        Ok(self.global_pos)
    }
}

/// Compute the streaming SHA-256 of a local single-file or multi-part `.part00..partNN` Linux To
/// Go image without creating any merged temporary copy.
pub fn sha256_local_togo_source(
    image_path: &Path,
    cancel_flag: Option<&AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<(LocalToGoSource, String), UsbError> {
    let source = resolve_local_togo_parts(image_path)?;
    let mut reader = MultiPartFileReader::open_source(&source)?;
    let total = reader.total_len();
    let label = format!("Verifying {}", source.display_name());
    let sha = crate::sha256_reader_with_progress_cancellable(
        &mut reader,
        total,
        &label,
        cancel_flag,
        progress,
    )?;
    Ok((source, sha))
}

/// Stream-flash a `.raw.zst` (or uncompressed `.raw`, including contiguous `.part00..partNN` split
/// releases) Golden Portable Linux GPT image from `image_path` onto `dev`, relocate Backup GPT,
/// expand `GFLROOT`, and append `GFLSEED` (+ optional `GFLCACHE`).
pub fn write_linux_togo_device<D: Read + Write + Seek>(
    dev: D,
    geom: ToGoDeviceGeometry,
    image_path: &Path,
    seed_files: &[OverlayFile],
    mut options: ToGoWriteOptions,
    cancel_flag: Option<&AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<LinuxToGoWriteReport, UsbError> {
    let source = resolve_local_togo_parts(image_path)?;
    let reader = MultiPartFileReader::open_source(&source)?;
    options.source_size_hint = Some(reader.total_len());
    write_linux_togo_from_reader(
        dev,
        geom,
        reader,
        seed_files,
        options,
        cancel_flag,
        progress,
    )
}

/// Same as [`write_linux_togo_device`], streaming from any `Read` source (with optional known
/// `options.source_size_hint` for progress reporting).
pub fn write_linux_togo_from_reader<D: Read + Write + Seek, R: Read>(
    dev: D,
    geom: ToGoDeviceGeometry,
    source: R,
    seed_files: &[OverlayFile],
    options: ToGoWriteOptions,
    cancel_flag: Option<&AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<LinuxToGoWriteReport, UsbError> {
    check_cancel(cancel_flag)?;
    let target_disk_bytes = geom.disk_bytes;
    let sector_align = geom.sector_align;
    let source_size_hint = options.source_size_hint.unwrap_or(0);

    let align = sector_align.max(512);
    if !align.is_power_of_two() {
        return Err(UsbError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("sector_align ({sector_align}) must be a power of two"),
        )));
    }
    if target_disk_bytes < options.min_target_bytes {
        return Err(UsbError::Layout(format!(
            "target USB SSD ({target_disk_bytes} bytes) is smaller than minimum required Linux To Go capacity ({} bytes)",
            options.min_target_bytes
        )));
    }
    validate_optional_sha256(
        "compressed `.raw.zst`",
        options.expected_compressed_sha256.as_deref(),
    )?;
    validate_optional_sha256(
        "decompressed `.raw`",
        options.expected_raw_sha256.as_deref(),
    )?;

    for f in seed_files {
        check_rel_path(&f.path)?;
    }
    let seed_payload_bytes: u64 = seed_files.iter().map(|f| f.contents.len() as u64).sum();
    let requested_seed_bytes = options.seed_partition_bytes.max(4 * MIB);
    let seed_part_bytes = requested_seed_bytes
        .max(seed_payload_bytes.saturating_add(4 * MIB))
        .div_ceil(MIB)
        * MIB;

    let cache_plan = if let Some(ref cache_dir) = options.offline_cache_dir {
        let entries = collect_offline_cache_entries(cache_dir)?;
        if entries.is_empty() {
            None
        } else {
            let part_bytes = offline_cache_partition_bytes(&entries)?;
            let raw_bytes: u64 = entries.iter().map(|(_, _, sz)| *sz).sum();
            Some((cache_dir.clone(), entries, part_bytes, raw_bytes))
        }
    } else {
        None
    };
    let cache_part_bytes = cache_plan.as_ref().map_or(0, |(_, _, pb, _)| *pb);
    let cache_raw_bytes = cache_plan.as_ref().map_or(0, |(_, _, _, rb)| *rb);

    let usable_bytes = (target_disk_bytes / LBA) * LBA;
    let total_lbas = usable_bytes / LBA;
    if total_lbas <= 2 * GPT_TAIL_RESERVED_LBAS + MIB_ALIGN_LBAS * 4 {
        return Err(UsbError::Layout(format!(
            "target USB SSD ({usable_bytes} bytes) is too small for GPT + Linux To Go layout"
        )));
    }

    // Reserve trailing 34 LBAs (`total_lbas - 33 ..= total_lbas - 1` for Backup GPT entries + header,
    // so `last_usable_lba = total_lbas - 34`). Align tail partition end down to 1 MiB (2048 LBAs).
    let last_usable_lba = total_lbas - (GPT_TAIL_RESERVED_LBAS + 1);
    let tail_end_exclusive_lba = ((last_usable_lba + 1) / MIB_ALIGN_LBAS) * MIB_ALIGN_LBAS;

    let seed_lbas = seed_part_bytes / LBA;
    let cache_lbas = cache_part_bytes / LBA;
    let tail_needed_lbas = seed_lbas.saturating_add(cache_lbas);
    if tail_end_exclusive_lba <= MIB_ALIGN_LBAS.saturating_add(tail_needed_lbas) {
        return Err(UsbError::Layout(format!(
            "target USB SSD ({usable_bytes} bytes) cannot fit base image + GFLSEED ({seed_part_bytes} B) + GFLCACHE ({cache_part_bytes} B)"
        )));
    }

    let (gflseed_start_lba, gflseed_last_lba, gflcache_range) = if cache_lbas > 0 {
        let cache_start = tail_end_exclusive_lba - cache_lbas;
        let cache_last = tail_end_exclusive_lba - 1;
        let seed_start = cache_start - seed_lbas;
        let seed_last = cache_start - 1;
        (seed_start, seed_last, Some((cache_start, cache_last)))
    } else {
        let seed_start = tail_end_exclusive_lba - seed_lbas;
        let seed_last = tail_end_exclusive_lba - 1;
        (seed_start, seed_last, None)
    };

    let max_raw_image_bytes = gflseed_start_lba * LBA;
    let mut aligned = AlignedSectorDevice::new(dev, usable_bytes, align)?;

    // -------------------------------------------------------------------------
    // Step 1: Stream-decompress `.raw.zst` (or stream `.raw`) to `LBA 0..`
    // -------------------------------------------------------------------------
    let compute_compressed_hash = options.expected_compressed_sha256.is_some();
    let compute_raw_hash = options.expected_raw_sha256.is_some();
    let mut hashing_source = HashingSource::new(source, compute_compressed_hash);
    let mut magic_bytes = [0u8; 4];
    let mut magic_filled = 0usize;
    while magic_filled < 4 {
        let n = hashing_source.read(&mut magic_bytes[magic_filled..])?;
        if n == 0 {
            return Err(UsbError::Layout(
                "Linux To Go source image is truncated (< 4 bytes)".into(),
            ));
        }
        magic_filled += n;
    }
    let magic_le = u32::from_le_bytes(magic_bytes);
    let is_zstd = is_zstd_or_skippable_magic(magic_le);
    let chained = io::Cursor::new(magic_bytes).chain(hashing_source);
    let mut reader = BufReader::with_capacity(256 * 1024, chained);

    let (raw_image_bytes, actual_raw_sha) = {
        let mut sink = RawImageSink::new(&mut aligned, max_raw_image_bytes, compute_raw_hash)?;
        if is_zstd {
            // Static C99 `libzstd` streaming decoder: 4-5x faster than pure-Rust `ruzstd`,
            // natively supports concatenated multi-frame (`zstd -T0`) and RFC 8878 skippable frames.
            let mut decoder =
                zstd::stream::read::Decoder::with_buffer(&mut reader).map_err(|e| {
                    UsbError::Layout(format!("failed to initialize `.raw.zst` decoder: {e}"))
                })?;
            let mut decode_buf = vec![0u8; 256 * 1024];
            let mut decoded_any = false;

            loop {
                check_cancel(cancel_flag)?;
                let n = decoder.read(&mut decode_buf).map_err(|e| {
                    UsbError::Layout(format!("corrupt `.raw.zst` Zstandard stream: {e}"))
                })?;
                if n == 0 {
                    break;
                }
                decoded_any = true;
                sink.push_bytes(&decode_buf[..n])?;
                let src_done = decoder.get_ref().get_ref().get_ref().1.bytes_read;
                let src_tot = source_size_hint
                    .max(src_done)
                    .saturating_add(seed_payload_bytes)
                    .saturating_add(cache_raw_bytes);
                progress(WriteProgress {
                    bytes_done: src_done,
                    bytes_total: src_tot.max(1),
                    current: "Linux To Go (.raw.zst)".into(),
                });
            }
            drop(decoder);
            if !decoded_any {
                return Err(UsbError::Layout(
                    "`.raw.zst` archive contained only skippable metadata frames with zero image data"
                        .into(),
                ));
            }
        } else {
            let mut copy_buf = vec![0u8; 256 * 1024];
            loop {
                check_cancel(cancel_flag)?;
                let n = reader.read(&mut copy_buf)?;
                if n == 0 {
                    break;
                }
                sink.push_bytes(&copy_buf[..n])?;
                let src_done = reader.get_ref().get_ref().1.bytes_read;
                let src_tot = source_size_hint
                    .max(src_done)
                    .saturating_add(seed_payload_bytes)
                    .saturating_add(cache_raw_bytes);
                progress(WriteProgress {
                    bytes_done: src_done,
                    bytes_total: src_tot.max(1),
                    current: "Linux To Go (.raw)".into(),
                });
            }
        }
        sink.finish()?
    };

    let (_, hashing_src) = reader.into_inner().into_inner();
    let compressed_bytes_read = hashing_src.bytes_read;
    let actual_compressed_sha = hashing_src.finalize_hex();

    if let Some(ref exp_c) = options.expected_compressed_sha256 {
        let actual_c = actual_compressed_sha.as_deref().unwrap_or("");
        if !actual_c.eq_ignore_ascii_case(exp_c) {
            return Err(UsbError::Layout(format!(
                "compressed `.raw.zst` SHA-256 mismatch: expected {}, got {actual_c}",
                exp_c.to_ascii_lowercase()
            )));
        }
    }
    if let Some(ref exp_r) = options.expected_raw_sha256 {
        let actual_r = actual_raw_sha.as_deref().unwrap_or("");
        if !actual_r.eq_ignore_ascii_case(exp_r) {
            return Err(UsbError::Layout(format!(
                "decompressed `.raw` SHA-256 mismatch: expected {}, got {actual_r}",
                exp_r.to_ascii_lowercase()
            )));
        }
    }

    let raw_image_lbas = raw_image_bytes / LBA;
    if raw_image_lbas < 68 {
        return Err(UsbError::Layout(format!(
            "base Linux To Go image ({raw_image_bytes} bytes) is too small to contain a valid GPT"
        )));
    }

    // -------------------------------------------------------------------------
    // Step 2: Parse & Validate Base Image Primary GPT (`LBA 0..33`) + UEFI ESP
    // -------------------------------------------------------------------------
    let gpt_prefix_bytes = (2 + GPT_ENTRY_LBAS) as usize * (LBA as usize);
    let mut prefix = vec![0u8; gpt_prefix_bytes];
    aligned.seek(SeekFrom::Start(0))?;
    aligned.read_exact(&mut prefix)?;
    let parsed_gpt = validate_base_gpt_prefix_bytes(&prefix, Some(raw_image_lbas))?;

    let mut mbr = [0u8; 512];
    mbr.copy_from_slice(&prefix[0..512]);
    let mut pri_hdr = [0u8; 512];
    pri_hdr.copy_from_slice(&prefix[512..1024]);
    let hdr_size = parsed_gpt.hdr_size;
    let old_alternate_lba = parsed_gpt.old_alternate_lba;
    let base_first_usable = parsed_gpt.base_first_usable;
    let disk_guid = parsed_gpt.disk_guid;
    let mut entries_raw = parsed_gpt.entries_raw;
    let base_part_count = parsed_gpt.base_part_count;
    let esp_first_lba = parsed_gpt.esp_first_lba;
    let esp_last_lba = parsed_gpt.esp_last_lba;

    // The trailing base partition (`GFLROOT`) is expanded across the middle of the USB SSD.
    let root_idx = base_part_count - 1;
    let p2_off = root_idx * GPT_ENTRY_SIZE;
    let p2_first_lba = parsed_gpt.root_first_lba;
    let p2_old_last_lba = parsed_gpt.root_last_lba;
    if p2_old_last_lba >= gflseed_start_lba {
        return Err(UsbError::Layout(format!(
            "target USB SSD has insufficient room after Partition {} (ends at LBA {p2_old_last_lba}, GFLSEED starts at LBA {gflseed_start_lba})",
            root_idx + 1
        )));
    }

    // Mount the ESP read-only via `fatfs` to guarantee removable-media `/EFI/BOOT/BOOTX64.EFI`
    // is present and has a valid PE/COFF `MZ` header (no host UEFI NVRAM modification required).
    {
        let esp_byte_off = esp_first_lba * LBA;
        let esp_byte_len = (esp_last_lba - esp_first_lba + 1) * LBA;
        verify_esp_has_removable_bootx64(ReadOnlyFatSlice::new(
            &mut aligned,
            esp_byte_off,
            esp_byte_len,
        ))?;
    }

    // -------------------------------------------------------------------------
    // Step 3: Scrub Stale Base Backup GPT + Populate `GFLSEED` & `GFLCACHE`
    // -------------------------------------------------------------------------
    check_cancel(cancel_flag)?;
    if old_alternate_lba >= raw_image_lbas || old_alternate_lba <= p2_old_last_lba {
        return Err(UsbError::Layout(format!(
            "base Linux To Go GPT alternate_lba ({old_alternate_lba}) is out of bounds (root ends at LBA {p2_old_last_lba}, raw image has {raw_image_lbas} LBAs)"
        )));
    }
    let wipe_start_lba = (p2_old_last_lba + 1).max(
        old_alternate_lba
            .saturating_sub(GPT_ENTRY_LBAS)
            .min(raw_image_lbas.saturating_sub(GPT_TAIL_RESERVED_LBAS + 1)),
    );
    let wipe_end_lba = raw_image_lbas
        .max(old_alternate_lba.saturating_add(1))
        .min(gflseed_start_lba);
    if wipe_end_lba > wipe_start_lba {
        let mut remaining = (wipe_end_lba - wipe_start_lba) * LBA;
        let zeros = vec![0u8; STREAM_WRITE_CHUNK];
        aligned.seek(SeekFrom::Start(wipe_start_lba * LBA))?;
        while remaining > 0 {
            check_cancel(cancel_flag)?;
            let n = remaining.min(zeros.len() as u64) as usize;
            aligned.write_all(&zeros[..n])?;
            remaining -= n as u64;
        }
    }

    progress(WriteProgress {
        bytes_done: compressed_bytes_read,
        bytes_total: compressed_bytes_read
            .saturating_add(seed_payload_bytes)
            .saturating_add(cache_raw_bytes)
            .max(1),
        current: "GFLSEED".into(),
    });
    aligned = fat32::format_and_populate(
        aligned,
        gflseed_start_lba * LBA,
        seed_part_bytes,
        TOGO_SEED_LABEL,
        "gfl-togo:gflseed",
        seed_files,
    )?;

    let has_offline_cache = if let (Some((cache_root, c_entries, _, _)), Some((c_start, _))) =
        (&cache_plan, gflcache_range)
    {
        check_cancel(cancel_flag)?;
        let base_done = compressed_bytes_read.saturating_add(seed_payload_bytes);
        let grand_total = base_done.saturating_add(cache_raw_bytes).max(1);
        let spec = OfflineCachePartitionSpec {
            part_offset: c_start * LBA,
            part_len: cache_part_bytes,
            distro_id: "linux-togo",
            cache_root,
            entries: c_entries,
            cancel_flag,
            base_done,
            grand_total,
        };
        let _ = populate_offline_cache_partition(&mut aligned, &spec, None, progress)?;
        true
    } else {
        false
    };

    // -------------------------------------------------------------------------
    // Step 4: Expand Partition 2 (`GFLROOT`) & Relocate Backup GPT to SSD End
    // -------------------------------------------------------------------------
    let p2_new_last_lba = gflseed_start_lba - 1;
    entries_raw[p2_off + 40..p2_off + 48].copy_from_slice(&p2_new_last_lba.to_le_bytes());
    if entries_raw[p2_off + 56..p2_off + 128]
        .iter()
        .all(|&b| b == 0)
    {
        for (j, u) in TOGO_ROOT_LABEL.encode_utf16().take(36).enumerate() {
            entries_raw[p2_off + 56 + j * 2..p2_off + 58 + j * 2].copy_from_slice(&u.to_le_bytes());
        }
    }
    let expanded_root_bytes = (p2_new_last_lba - p2_first_lba + 1) * LBA;

    let basic_data_guid = gpt::guid_bytes(gpt::BASIC_DATA);
    let seed_slot = base_part_count;
    let seed_guid = derived_part_guid(&disk_guid, "gflseed");
    gpt::encode_gpt_entry(
        &mut entries_raw[seed_slot * GPT_ENTRY_SIZE..(seed_slot + 1) * GPT_ENTRY_SIZE],
        &basic_data_guid,
        &seed_guid,
        gflseed_start_lba,
        gflseed_last_lba,
        TOGO_SEED_LABEL,
    );

    if let Some((c_start, c_last)) = gflcache_range {
        let cache_slot = seed_slot + 1;
        let cache_guid = derived_part_guid(&disk_guid, "gflcache");
        gpt::encode_gpt_entry(
            &mut entries_raw[cache_slot * GPT_ENTRY_SIZE..(cache_slot + 1) * GPT_ENTRY_SIZE],
            &basic_data_guid,
            &cache_guid,
            c_start,
            c_last,
            OFFLINE_CACHE_LABEL,
        );
    }

    // Update Protective MBR `0xEE` partition record sector span to match expanded disk size.
    for i in 0..4 {
        let rec = &mut mbr[446 + i * 16..446 + (i + 1) * 16];
        if rec[4] == 0xEE {
            let lba_start = u32::from_le_bytes(rec[8..12].try_into().unwrap()).max(1);
            let span = total_lbas
                .saturating_sub(u64::from(lba_start))
                .min(u64::from(u32::MAX)) as u32;
            rec[12..16].copy_from_slice(&span.to_le_bytes());
            break;
        }
    }

    let entries_crc = crc32fast::hash(&entries_raw);
    let backup_hdr_lba = total_lbas - 1;
    let backup_entries_lba = backup_hdr_lba - GPT_ENTRY_LBAS; // `total_lbas - 33`
    let final_last_usable_lba = backup_entries_lba - 1; // `total_lbas - 34`

    let new_primary_hdr = gpt::build_gpt_header_sector(&gpt::GptHeaderSpec {
        template: Some(&pri_hdr),
        hdr_size,
        current_lba: 1,
        alternate_lba: backup_hdr_lba,
        first_usable_lba: base_first_usable,
        last_usable_lba: final_last_usable_lba,
        disk_guid: &disk_guid,
        entries_lba: 2,
        entries_crc,
    });
    let new_backup_hdr = gpt::build_gpt_header_sector(&gpt::GptHeaderSpec {
        template: Some(&pri_hdr),
        hdr_size,
        current_lba: backup_hdr_lba,
        alternate_lba: 1,
        first_usable_lba: base_first_usable,
        last_usable_lba: final_last_usable_lba,
        disk_guid: &disk_guid,
        entries_lba: backup_entries_lba,
        entries_crc,
    });

    aligned.seek(SeekFrom::Start(0))?;
    aligned.write_all(&mbr)?;
    aligned.write_all(&new_primary_hdr)?;
    aligned.write_all(&entries_raw)?;

    aligned.seek(SeekFrom::Start(backup_entries_lba * LBA))?;
    aligned.write_all(&entries_raw)?;
    aligned.write_all(&new_backup_hdr)?;
    aligned.flush()?;

    let done_final = compressed_bytes_read
        .saturating_add(seed_payload_bytes)
        .saturating_add(cache_raw_bytes)
        .max(1);
    progress(WriteProgress {
        bytes_done: done_final,
        bytes_total: done_final,
        current: String::new(),
    });

    Ok(LinuxToGoWriteReport {
        total_disk_bytes: usable_bytes,
        raw_image_bytes,
        expanded_root_bytes,
        seed_partition_bytes: seed_part_bytes,
        cache_partition_bytes: cache_part_bytes,
        has_offline_cache,
    })
}

/// Sparse 64 KiB page buffer capturing `[window_start .. window_start + window_len)` from a
/// sequential decompressed stream while skipping allocation for all-zero pages (typical 512 MiB
/// EFI System Partitions allocate `< 25 MiB` of RAM).
struct SparseRangeCapture {
    window_start: u64,
    window_len: u64,
    stream_pos: u64,
    pages: std::collections::BTreeMap<u64, Box<[u8; 65536]>>,
    read_pos: u64,
}

impl SparseRangeCapture {
    const PAGE_BYTES: u64 = 65536;
    /// Hard RAM cap (`128 MiB` = 2048 non-zero 64 KiB pages) so crafted `.raw.zst` images with
    /// non-zero ESPs cannot exhaust host RAM during preflight.
    const MAX_ALLOCATED_PAGES: usize = 2048;

    fn new(window_start: u64, window_len: u64) -> Self {
        Self {
            window_start,
            window_len,
            stream_pos: 0,
            pages: std::collections::BTreeMap::new(),
            read_pos: 0,
        }
    }

    fn ingest(&mut self, chunk: &[u8]) -> Result<(), UsbError> {
        let chunk_start = self.stream_pos;
        let chunk_end = chunk_start.saturating_add(chunk.len() as u64);
        self.stream_pos = chunk_end;

        let win_end = self.window_start.saturating_add(self.window_len);
        let ov_start = chunk_start.max(self.window_start);
        let ov_end = chunk_end.min(win_end);
        if ov_start >= ov_end {
            return Ok(());
        }

        let mut cur = ov_start;
        while cur < ov_end {
            let rel = cur - self.window_start;
            let page_idx = rel / Self::PAGE_BYTES;
            let page_off = (rel % Self::PAGE_BYTES) as usize;
            let take = ((Self::PAGE_BYTES - (page_off as u64)).min(ov_end - cur)) as usize;
            let src_off = (cur - chunk_start) as usize;
            let slice = &chunk[src_off..src_off + take];

            if self.pages.contains_key(&page_idx) || slice.iter().any(|&b| b != 0) {
                if !self.pages.contains_key(&page_idx)
                    && self.pages.len() >= Self::MAX_ALLOCATED_PAGES
                {
                    return Err(UsbError::Layout(
                        "base Linux To Go ESP non-zero payload exceeds 128 MiB preflight memory cap"
                            .into(),
                    ));
                }
                let page = self
                    .pages
                    .entry(page_idx)
                    .or_insert_with(|| Box::new([0u8; 65536]));
                page[page_off..page_off + take].copy_from_slice(slice);
            }
            cur += take as u64;
        }
        Ok(())
    }
}

impl Read for SparseRangeCapture {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.read_pos >= self.window_len {
            return Ok(0);
        }
        let max_n = (out.len() as u64).min(self.window_len - self.read_pos) as usize;
        let mut done = 0usize;
        while done < max_n {
            let rel = self.read_pos;
            let page_idx = rel / Self::PAGE_BYTES;
            let page_off = (rel % Self::PAGE_BYTES) as usize;
            let take = ((Self::PAGE_BYTES as usize - page_off).min(max_n - done))
                .min((self.window_len - rel) as usize);
            if let Some(page) = self.pages.get(&page_idx) {
                out[done..done + take].copy_from_slice(&page[page_off..page_off + take]);
            } else {
                out[done..done + take].fill(0);
            }
            self.read_pos += take as u64;
            done += take;
        }
        Ok(done)
    }
}

impl Seek for SparseRangeCapture {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::End(o) => self.window_len as i128 + o as i128,
            SeekFrom::Current(o) => self.read_pos as i128 + o as i128,
        };
        if next < 0 || next > self.window_len as i128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek outside captured ESP slice",
            ));
        }
        self.read_pos = next as u64;
        Ok(self.read_pos)
    }
}

impl Write for SparseRangeCapture {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "read-only sparse ESP slice",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct ParsedBaseGptPrefix {
    hdr_size: usize,
    old_alternate_lba: u64,
    base_first_usable: u64,
    disk_guid: [u8; 16],
    entries_raw: Vec<u8>,
    base_part_count: usize,
    esp_first_lba: u64,
    esp_last_lba: u64,
    root_first_lba: u64,
    root_last_lba: u64,
}

fn validate_base_gpt_prefix_bytes(
    prefix: &[u8],
    known_raw_lbas: Option<u64>,
) -> Result<ParsedBaseGptPrefix, UsbError> {
    let min_bytes = (2 + GPT_ENTRY_LBAS) as usize * (LBA as usize);
    if prefix.len() < min_bytes {
        return Err(UsbError::Layout(format!(
            "base Linux To Go image ({} bytes) is too small to contain a valid GPT",
            prefix.len()
        )));
    }
    let mbr = &prefix[0..512];
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return Err(UsbError::Layout(
            "base Linux To Go image lacks Protective MBR 0x55AA signature".into(),
        ));
    }
    if !(0..4).any(|i| mbr[446 + i * 16 + 4] == 0xEE) {
        return Err(UsbError::Layout(
            "base Linux To Go image Protective MBR lacks 0xEE GPT record".into(),
        ));
    }

    let pri_hdr = &prefix[512..1024];
    if &pri_hdr[0..8] != b"EFI PART" {
        return Err(UsbError::Layout(
            "base Linux To Go image lacks `EFI PART` Primary GPT header at LBA 1".into(),
        ));
    }
    let hdr_size = u32::from_le_bytes(pri_hdr[12..16].try_into().unwrap()) as usize;
    if !(92..=512).contains(&hdr_size) {
        return Err(UsbError::Layout(format!(
            "base Linux To Go GPT header size ({hdr_size}) is invalid"
        )));
    }
    let stored_hdr_crc = u32::from_le_bytes(pri_hdr[16..20].try_into().unwrap());
    let mut hdr_zeroed = [0u8; 512];
    hdr_zeroed.copy_from_slice(pri_hdr);
    hdr_zeroed[16..20].fill(0);
    let actual_hdr_crc = crc32fast::hash(&hdr_zeroed[..hdr_size]);
    if actual_hdr_crc != stored_hdr_crc {
        return Err(UsbError::Layout(format!(
            "base Linux To Go Primary GPT header CRC32 mismatch (expected {stored_hdr_crc:#x}, got {actual_hdr_crc:#x})"
        )));
    }

    let old_alternate_lba = u64::from_le_bytes(pri_hdr[32..40].try_into().unwrap());
    let base_first_usable = u64::from_le_bytes(pri_hdr[40..48].try_into().unwrap());
    let mut disk_guid = [0u8; 16];
    disk_guid.copy_from_slice(&pri_hdr[56..72]);
    let base_entries_lba = u64::from_le_bytes(pri_hdr[72..80].try_into().unwrap());
    let base_num_entries = u32::from_le_bytes(pri_hdr[80..84].try_into().unwrap()) as usize;
    let base_entry_size = u32::from_le_bytes(pri_hdr[84..88].try_into().unwrap()) as usize;
    let base_entries_crc = u32::from_le_bytes(pri_hdr[88..92].try_into().unwrap());

    if base_entry_size != GPT_ENTRY_SIZE || !(4..=GPT_NUM_ENTRIES).contains(&base_num_entries) {
        return Err(UsbError::Layout(format!(
            "unsupported base GPT entry table geometry ({base_num_entries} x {base_entry_size} bytes)"
        )));
    }
    let base_array_bytes = base_num_entries * base_entry_size;
    let base_array_lbas = (base_array_bytes as u64).div_ceil(LBA);
    if base_entries_lba < 2
        || base_entries_lba.saturating_add(base_array_lbas) > base_first_usable
        || base_first_usable < 2 + GPT_ENTRY_LBAS
    {
        return Err(UsbError::Layout(format!(
            "unsupported base GPT primary entry layout (entries_lba={base_entries_lba}, first_usable={base_first_usable})"
        )));
    }
    let arr_start = usize::try_from(base_entries_lba.saturating_mul(LBA)).map_err(|_| {
        UsbError::Layout(format!(
            "base GPT entries_lba ({base_entries_lba}) out of range"
        ))
    })?;
    let arr_end = arr_start
        .checked_add(base_array_bytes)
        .ok_or_else(|| UsbError::Layout("base GPT entry array offset overflow".into()))?;
    if arr_end > prefix.len() {
        return Err(UsbError::Layout(format!(
            "base GPT primary entry array (LBAs {base_entries_lba}..{}) exceeds captured prefix ({} bytes)",
            base_entries_lba + base_array_lbas,
            prefix.len()
        )));
    }
    let base_entries_raw = &prefix[arr_start..arr_end];
    if crc32fast::hash(base_entries_raw) != base_entries_crc {
        return Err(UsbError::Layout(
            "base Linux To Go GPT partition entry array CRC32 mismatch".into(),
        ));
    }

    let mut entries_raw = [0u8; GPT_ENTRY_ARRAY_BYTES];
    entries_raw[..base_array_bytes].copy_from_slice(base_entries_raw);

    let mut base_part_count = 0usize;
    for slot_idx in 0..GPT_NUM_ENTRIES {
        let off = slot_idx * GPT_ENTRY_SIZE;
        if entries_raw[off..off + 16] != [0u8; 16] {
            if slot_idx != base_part_count {
                return Err(UsbError::Layout(format!(
                    "base Linux To Go image has non-contiguous GPT slot {} after empty slot",
                    slot_idx + 1
                )));
            }
            base_part_count += 1;
        }
    }
    if base_part_count < 2 {
        return Err(UsbError::Layout(
            "base Linux To Go image is missing Partition 2 (`GFLROOT` Linux root filesystem)"
                .into(),
        ));
    }
    if base_part_count > 4 {
        return Err(UsbError::Layout(format!(
            "base Linux To Go image unexpectedly defines {base_part_count} partitions (expected 2..=4 partitions)"
        )));
    }

    let esp_guid = gpt::guid_bytes(gpt::EFI_SYSTEM);
    let mut prev_last_lba: Option<u64> = None;
    let mut esp_range: Option<(u64, u64)> = None;
    for slot_idx in 0..base_part_count {
        let off = slot_idx * GPT_ENTRY_SIZE;
        let first_lba = u64::from_le_bytes(entries_raw[off + 32..off + 40].try_into().unwrap());
        let last_lba = u64::from_le_bytes(entries_raw[off + 40..off + 48].try_into().unwrap());
        let min_lba = prev_last_lba.map_or(base_first_usable, |prev| prev.saturating_add(1));
        if first_lba < min_lba
            || first_lba > last_lba
            || known_raw_lbas.is_some_and(|tot| last_lba >= tot)
        {
            return Err(UsbError::Layout(format!(
                "base Linux To Go Partition {} LBA range ({first_lba}..={last_lba}) is out of bounds",
                slot_idx + 1
            )));
        }
        if slot_idx + 1 < base_part_count && entries_raw[off..off + 16] == esp_guid {
            esp_range = Some((first_lba, last_lba));
        }
        prev_last_lba = Some(last_lba);
    }

    let Some((esp_first_lba, esp_last_lba)) = esp_range else {
        return Err(UsbError::Layout(
            "base Linux To Go Partition 1 is not an EFI System Partition (C12A7328-F81F-11D2-BA4B-00A0C93EC93B)"
                .into(),
        ));
    };
    let root_off = (base_part_count - 1) * GPT_ENTRY_SIZE;
    let root_first_lba = u64::from_le_bytes(
        entries_raw[root_off + 32..root_off + 40]
            .try_into()
            .unwrap(),
    );
    let root_last_lba = u64::from_le_bytes(
        entries_raw[root_off + 40..root_off + 48]
            .try_into()
            .unwrap(),
    );
    if old_alternate_lba <= root_last_lba
        || known_raw_lbas.is_some_and(|tot| old_alternate_lba >= tot)
    {
        return Err(UsbError::Layout(format!(
            "base Linux To Go GPT alternate_lba ({old_alternate_lba}) is out of bounds (root ends at LBA {root_last_lba})"
        )));
    }

    Ok(ParsedBaseGptPrefix {
        hdr_size,
        old_alternate_lba,
        base_first_usable,
        disk_guid,
        entries_raw: entries_raw.to_vec(),
        base_part_count,
        esp_first_lba,
        esp_last_lba,
        root_first_lba,
        root_last_lba,
    })
}

fn verify_esp_has_removable_bootx64<T: fatfs::ReadWriteSeek>(esp_slice: T) -> Result<(), UsbError> {
    let esp_fs = fatfs::FileSystem::new(esp_slice, fatfs::FsOptions::new()).map_err(|e| {
        UsbError::Layout(format!(
            "base Linux To Go ESP is not a readable FAT filesystem: {e}"
        ))
    })?;
    let mut loader = esp_fs
        .root_dir()
        .open_file("EFI/BOOT/BOOTX64.EFI")
        .map_err(|_| {
            UsbError::Layout(
                "base Linux To Go ESP is missing `/EFI/BOOT/BOOTX64.EFI` removable UEFI bootloader"
                    .into(),
            )
        })?;
    let mut mz = [0u8; 2];
    if loader.read_exact(&mut mz).is_err() || &mz != b"MZ" {
        return Err(UsbError::Layout(
            "base Linux To Go `/EFI/BOOT/BOOTX64.EFI` is empty, truncated, or lacks PE/COFF `MZ` header"
                .into(),
        ));
    }
    Ok(())
}

/// Non-destructive pre-flight check for a local `.raw.zst` or `.raw` (or contiguous
/// `.part00..partNN` split) `Linux To Go` image **before** opening or wiping the target USB SSD.
pub fn preflight_linux_togo_image(
    image_path: &Path,
    seed_files: &[OverlayFile],
    options: &ToGoWriteOptions,
    target_disk_bytes: Option<u64>,
    cancel_flag: Option<&AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<ToGoPreflightReport, UsbError> {
    let source = resolve_local_togo_parts(image_path)?;
    let mut reader = MultiPartFileReader::open_source(&source)?;
    let total_len = reader.total_len();
    preflight_linux_togo_from_reader(
        &mut reader,
        total_len,
        seed_files,
        options,
        target_disk_bytes,
        cancel_flag,
        progress,
    )
}

/// Reader-backed variant of [`preflight_linux_togo_image`] allowing elevated helpers to pass
/// pre-locked file descriptors (e.g. [`MultiPartFileReader::from_open_files`]) with zero TOCTOU.
pub fn preflight_linux_togo_from_reader<R: Read + Seek>(
    file: &mut R,
    file_len: u64,
    seed_files: &[OverlayFile],
    options: &ToGoWriteOptions,
    target_disk_bytes: Option<u64>,
    cancel_flag: Option<&AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<ToGoPreflightReport, UsbError> {
    check_cancel(cancel_flag)?;
    validate_optional_sha256(
        "compressed `.raw.zst`",
        options.expected_compressed_sha256.as_deref(),
    )?;
    validate_optional_sha256(
        "decompressed `.raw`",
        options.expected_raw_sha256.as_deref(),
    )?;

    for f in seed_files {
        check_rel_path(&f.path)?;
    }
    let seed_payload_bytes: u64 = seed_files.iter().map(|f| f.contents.len() as u64).sum();
    let requested_seed_bytes = options.seed_partition_bytes.max(4 * MIB);
    let seed_part_bytes = requested_seed_bytes
        .max(seed_payload_bytes.saturating_add(4 * MIB))
        .div_ceil(MIB)
        * MIB;

    let cache_part_bytes = if let Some(ref cache_dir) = options.offline_cache_dir {
        let entries = collect_offline_cache_entries(cache_dir)?;
        if entries.is_empty() {
            0
        } else {
            offline_cache_partition_bytes(&entries)?
        }
    } else {
        0
    };

    let gflseed_start_opt = if let Some(disk_bytes) = target_disk_bytes {
        if disk_bytes < options.min_target_bytes {
            return Err(UsbError::Layout(format!(
                "target USB SSD ({disk_bytes} bytes) is smaller than minimum required Linux To Go capacity ({} bytes)",
                options.min_target_bytes
            )));
        }
        let usable_bytes = (disk_bytes / LBA) * LBA;
        let total_lbas = usable_bytes / LBA;
        if total_lbas <= 2 * GPT_TAIL_RESERVED_LBAS + MIB_ALIGN_LBAS * 4 {
            return Err(UsbError::Layout(format!(
                "target USB SSD ({usable_bytes} bytes) is too small for GPT + Linux To Go layout"
            )));
        }
        let last_usable_lba = total_lbas - (GPT_TAIL_RESERVED_LBAS + 1);
        let tail_end_exclusive_lba = ((last_usable_lba + 1) / MIB_ALIGN_LBAS) * MIB_ALIGN_LBAS;
        let seed_lbas = seed_part_bytes / LBA;
        let cache_lbas = cache_part_bytes / LBA;
        let tail_needed_lbas = seed_lbas.saturating_add(cache_lbas);
        if tail_end_exclusive_lba <= MIB_ALIGN_LBAS.saturating_add(tail_needed_lbas) {
            return Err(UsbError::Layout(format!(
                "target USB SSD ({usable_bytes} bytes) cannot fit base image + GFLSEED ({seed_part_bytes} B) + GFLCACHE ({cache_part_bytes} B)"
            )));
        }
        Some(tail_end_exclusive_lba - tail_needed_lbas)
    } else {
        None
    };

    file.seek(SeekFrom::Start(0))?;
    if file_len < 4 {
        return Err(UsbError::Layout(
            "Linux To Go source image is truncated (< 4 bytes)".into(),
        ));
    }

    let mut verified_compressed_sha256 = None;
    if let Some(ref exp_c) = options.expected_compressed_sha256 {
        let actual_c = crate::sha256_reader_with_progress_cancellable(
            file,
            file_len,
            "Verifying Linux To Go archive SHA-256",
            cancel_flag,
            progress,
        )
        .map_err(|e| {
            if cancel_flag.is_some_and(|c| c.load(Ordering::Relaxed)) {
                UsbError::Cancelled
            } else {
                UsbError::Io(e)
            }
        })?;
        if !actual_c.eq_ignore_ascii_case(exp_c) {
            return Err(UsbError::Layout(format!(
                "compressed `.raw.zst` SHA-256 mismatch: expected {}, got {actual_c}",
                exp_c.to_ascii_lowercase()
            )));
        }
        verified_compressed_sha256 = Some(actual_c);
        file.seek(SeekFrom::Start(0))?;
    }

    let mut magic_buf = [0u8; 4];
    file.read_exact(&mut magic_buf)?;
    file.seek(SeekFrom::Start(0))?;
    let is_zstd = is_zstd_or_skippable_magic(u32::from_le_bytes(magic_buf));

    let gpt_prefix_bytes = (2 + GPT_ENTRY_LBAS) as usize * (LBA as usize); // 17,408 bytes

    if !is_zstd {
        if !file_len.is_multiple_of(LBA) {
            return Err(UsbError::Layout(format!(
                "decompressed Linux To Go base image ({file_len} bytes) is not a multiple of 512-byte sectors"
            )));
        }
        let raw_lbas = file_len / LBA;
        if raw_lbas < 68 {
            return Err(UsbError::Layout(format!(
                "base Linux To Go image ({file_len} bytes) is too small to contain a valid GPT"
            )));
        }
        let mut prefix = vec![0u8; gpt_prefix_bytes];
        file.read_exact(&mut prefix)?;
        let parsed = validate_base_gpt_prefix_bytes(&prefix, Some(raw_lbas))?;
        if let Some(gflseed_start_lba) = gflseed_start_opt
            && (file_len > gflseed_start_lba * LBA
                || parsed.root_last_lba >= gflseed_start_lba
                || parsed.old_alternate_lba >= gflseed_start_lba)
        {
            return Err(UsbError::Layout(format!(
                "target USB SSD has insufficient room for base image + GFLSEED + GFLCACHE (root ends at LBA {}, base image ends at LBA {}, GFLSEED starts at LBA {gflseed_start_lba})",
                parsed.root_last_lba, parsed.old_alternate_lba
            )));
        }
        let esp_off = parsed.esp_first_lba * LBA;
        let esp_len = (parsed.esp_last_lba - parsed.esp_first_lba + 1) * LBA;
        verify_esp_has_removable_bootx64(ReadOnlyFatSlice::new(&mut *file, esp_off, esp_len))?;

        if let Some(ref exp_r) = options.expected_raw_sha256 {
            file.seek(SeekFrom::Start(0))?;
            let actual_r = crate::sha256_reader_with_progress_cancellable(
                file,
                file_len,
                "Verifying raw Linux To Go image SHA-256",
                cancel_flag,
                &mut |_| {},
            )
            .map_err(|e| {
                if cancel_flag.is_some_and(|c| c.load(Ordering::Relaxed)) {
                    UsbError::Cancelled
                } else {
                    UsbError::Io(e)
                }
            })?;
            if !actual_r.eq_ignore_ascii_case(exp_r) {
                return Err(UsbError::Layout(format!(
                    "decompressed `.raw` SHA-256 mismatch: expected {}, got {actual_r}",
                    exp_r.to_ascii_lowercase()
                )));
            }
        }

        return Ok(ToGoPreflightReport {
            is_zstd: false,
            base_partition_count: parsed.base_part_count,
            esp_first_lba: parsed.esp_first_lba,
            esp_last_lba: parsed.esp_last_lba,
            root_last_lba: parsed.root_last_lba,
            seed_partition_bytes: seed_part_bytes,
            cache_partition_bytes: cache_part_bytes,
            verified_compressed_sha256,
        });
    }

    // Zstandard `.raw.zst`: stream-decompress prefix through ESP end (`<= 2 GiB` cap) unless
    // `expected_raw_sha256` also requests full raw hashing.
    let reader = BufReader::with_capacity(256 * 1024, file);
    let mut decoder = zstd::stream::read::Decoder::with_buffer(reader)
        .map_err(|e| UsbError::Layout(format!("failed to initialize `.raw.zst` decoder: {e}")))?;
    let mut decode_buf = vec![0u8; 256 * 1024];
    let mut decoded_any = false;
    let mut prefix_buf = Vec::with_capacity(gpt_prefix_bytes);
    let mut parsed_opt: Option<ParsedBaseGptPrefix> = None;
    let mut esp_capture: Option<SparseRangeCapture> = None;
    let mut raw_bytes_seen = 0u64;
    let need_full_raw_hash = options.expected_raw_sha256.is_some();
    let mut raw_hasher = Sha256::new();
    const MAX_PREFLIGHT_ESP_BYTES: u64 = 2 * 1024 * 1024 * 1024;

    loop {
        check_cancel(cancel_flag)?;
        let n = decoder
            .read(&mut decode_buf)
            .map_err(|e| UsbError::Layout(format!("corrupt `.raw.zst` Zstandard stream: {e}")))?;
        if n == 0 {
            break;
        }
        decoded_any = true;
        let chunk = &decode_buf[..n];
        if need_full_raw_hash {
            raw_hasher.update(chunk);
        }
        let prev_seen = raw_bytes_seen;
        raw_bytes_seen = raw_bytes_seen.saturating_add(n as u64);
        // Enforce decompressed stream upper bound per chunk so a crafted `.raw.zst` bomb cannot
        // spin through terabytes during preflight.
        let max_preflight_raw_bytes = gflseed_start_opt
            .and_then(|s| s.checked_mul(LBA))
            .unwrap_or(64 * 1024 * 1024 * 1024);
        if raw_bytes_seen > max_preflight_raw_bytes {
            return Err(UsbError::Layout(format!(
                "decompressed Linux To Go base image ({raw_bytes_seen} bytes) exceeds preflight bound ({max_preflight_raw_bytes} bytes)"
            )));
        }

        if prefix_buf.len() < gpt_prefix_bytes {
            let need = gpt_prefix_bytes - prefix_buf.len();
            let take = need.min(n);
            prefix_buf.extend_from_slice(&chunk[..take]);
            if prefix_buf.len() == gpt_prefix_bytes {
                let parsed = validate_base_gpt_prefix_bytes(&prefix_buf, None)?;
                if let Some(gflseed_start_lba) = gflseed_start_opt
                    && (parsed.root_last_lba >= gflseed_start_lba
                        || parsed.old_alternate_lba >= gflseed_start_lba)
                {
                    return Err(UsbError::Layout(format!(
                        "target USB SSD has insufficient room after Partition {} (root ends at LBA {}, base image ends at LBA {}, GFLSEED starts at LBA {gflseed_start_lba})",
                        parsed.base_part_count, parsed.root_last_lba, parsed.old_alternate_lba
                    )));
                }
                let esp_off = parsed.esp_first_lba.checked_mul(LBA).ok_or_else(|| {
                    UsbError::Layout("base Linux To Go ESP offset overflow".into())
                })?;
                let esp_lbas = parsed
                    .esp_last_lba
                    .checked_sub(parsed.esp_first_lba)
                    .and_then(|d| d.checked_add(1))
                    .ok_or_else(|| {
                        UsbError::Layout("base Linux To Go ESP LBA span overflow".into())
                    })?;
                let esp_len = esp_lbas.checked_mul(LBA).ok_or_else(|| {
                    UsbError::Layout("base Linux To Go ESP length overflow".into())
                })?;
                if esp_len > MAX_PREFLIGHT_ESP_BYTES {
                    return Err(UsbError::Layout(format!(
                        "base Linux To Go ESP ({esp_len} bytes) exceeds 2 GiB safety limit"
                    )));
                }
                let mut cap = SparseRangeCapture::new(esp_off, esp_len);
                cap.stream_pos = prev_seen;
                cap.ingest(chunk)?;
                esp_capture = Some(cap);
                parsed_opt = Some(parsed);
                continue;
            }
        }

        if let Some(ref mut cap) = esp_capture {
            cap.ingest(chunk)?;
        }

        if !need_full_raw_hash
            && let Some(ref parsed) = parsed_opt
            && let Some(esp_end_b) = parsed
                .esp_last_lba
                .checked_add(1)
                .and_then(|l| l.checked_mul(LBA))
            && raw_bytes_seen >= esp_end_b
        {
            break;
        }
    }

    if !decoded_any {
        return Err(UsbError::Layout(
            "`.raw.zst` archive contained only skippable metadata frames with zero image data"
                .into(),
        ));
    }
    let Some(parsed) = parsed_opt else {
        return Err(UsbError::Layout(format!(
            "base Linux To Go image ({raw_bytes_seen} bytes) is too small to contain a valid GPT"
        )));
    };
    let esp_end_bytes = parsed
        .esp_last_lba
        .checked_add(1)
        .and_then(|l| l.checked_mul(LBA))
        .ok_or_else(|| UsbError::Layout("base Linux To Go ESP end offset overflow".into()))?;
    if raw_bytes_seen < esp_end_bytes {
        return Err(UsbError::Layout(format!(
            "truncated Linux To Go image: decompressed {raw_bytes_seen} bytes, but ESP ends at {esp_end_bytes} bytes"
        )));
    }
    if need_full_raw_hash {
        if !raw_bytes_seen.is_multiple_of(LBA) {
            return Err(UsbError::Layout(format!(
                "decompressed Linux To Go base image ({raw_bytes_seen} bytes) is not a multiple of 512-byte sectors"
            )));
        }
        if let Some(gflseed_start_lba) = gflseed_start_opt
            && raw_bytes_seen > gflseed_start_lba * LBA
        {
            return Err(UsbError::Layout(format!(
                "decompressed Linux To Go base image ({raw_bytes_seen} bytes) exceeds available partition region ({} bytes)",
                gflseed_start_lba * LBA
            )));
        }
        if let Some(ref exp_r) = options.expected_raw_sha256 {
            let actual_r = hex::encode(raw_hasher.finalize());
            if !actual_r.eq_ignore_ascii_case(exp_r) {
                return Err(UsbError::Layout(format!(
                    "decompressed `.raw` SHA-256 mismatch: expected {}, got {actual_r}",
                    exp_r.to_ascii_lowercase()
                )));
            }
        }
    }

    let cap = esp_capture.expect("esp_capture initialized with parsed_opt");
    verify_esp_has_removable_bootx64(cap)?;

    Ok(ToGoPreflightReport {
        is_zstd: true,
        base_partition_count: parsed.base_part_count,
        esp_first_lba: parsed.esp_first_lba,
        esp_last_lba: parsed.esp_last_lba,
        root_last_lba: parsed.root_last_lba,
        seed_partition_bytes: seed_part_bytes,
        cache_partition_bytes: cache_part_bytes,
        verified_compressed_sha256,
    })
}

/// Post-flash read-back verification for a `Linux To Go` USB SSD:
/// 1. Validates Protective MBR, Primary GPT (`LBA 1`), and relocated Backup GPT (`total_lbas - 1`)
///    headers & entry array CRC-32s through [`AlignedReadDevice`].
/// 2. Verifies `/EFI/BOOT/BOOTX64.EFI` is readable on the EFI System Partition.
/// 3. Verifies the `GFLSEED` FAT32 partition mounts cleanly and contains every written seed file.
/// 4. When `expected_has_cache` is `true`, verifies the `GFLCACHE` FAT32 partition mounts cleanly.
pub fn verify_linux_togo_device<T: Read + Seek>(
    device: &mut T,
    device_len: u64,
    sector_align: usize,
    seed_files: &[OverlayFile],
    expected_has_cache: bool,
) -> Result<Vec<gpt::VerifiedGptPartition>, UsbError> {
    let usable_len = (device_len / LBA) * LBA;
    let mut reader = AlignedReadDevice::with_align(device, usable_len, sector_align)?;
    let parts = gpt::verify_gpt(&mut reader, usable_len)
        .map_err(|e| UsbError::Layout(format!("Linux To Go GPT verification failed: {e}")))?;
    if parts.len() < 3 {
        return Err(UsbError::Layout(format!(
            "Linux To Go GPT contains only {} partitions (expected >= 3)",
            parts.len()
        )));
    }

    let esp_guid = gpt::guid_bytes(gpt::EFI_SYSTEM);
    let esp_part = parts
        .iter()
        .find(|p| p.type_guid == esp_guid)
        .ok_or_else(|| {
            UsbError::Layout("Linux To Go GPT is missing EFI System Partition".into())
        })?;
    verify_esp_has_removable_bootx64(ReadOnlyFatSlice::new(
        &mut reader,
        esp_part.byte_offset(),
        esp_part.byte_len(),
    ))?;

    let seed_part = parts
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(TOGO_SEED_LABEL))
        .ok_or_else(|| {
            UsbError::Layout(format!(
                "Linux To Go GPT is missing `{TOGO_SEED_LABEL}` partition"
            ))
        })?;
    {
        let seed_fs = fatfs::FileSystem::new(
            ReadOnlyFatSlice::new(&mut reader, seed_part.byte_offset(), seed_part.byte_len()),
            fatfs::FsOptions::new(),
        )
        .map_err(|e| UsbError::Layout(format!("`{TOGO_SEED_LABEL}` FAT32 mount failed: {e}")))?;
        sanity_walk_fat_root(&seed_fs)?;
        for f in seed_files {
            let clean = f.path.trim_start_matches('/');
            let mut fh = seed_fs.root_dir().open_file(clean).map_err(|e| {
                UsbError::Layout(format!(
                    "missing seed file `{clean}` on `{TOGO_SEED_LABEL}`: {e}"
                ))
            })?;
            let mut got = Vec::with_capacity(f.contents.len());
            fh.read_to_end(&mut got)?;
            if got != f.contents {
                return Err(UsbError::Layout(format!(
                    "seed file `{clean}` byte mismatch on `{TOGO_SEED_LABEL}`"
                )));
            }
        }
    }

    if expected_has_cache {
        let cache_part = parts
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(OFFLINE_CACHE_LABEL))
            .ok_or_else(|| {
                UsbError::Layout(format!(
                    "Linux To Go GPT is missing `{OFFLINE_CACHE_LABEL}` partition"
                ))
            })?;
        let cache_fs = fatfs::FileSystem::new(
            ReadOnlyFatSlice::new(&mut reader, cache_part.byte_offset(), cache_part.byte_len()),
            fatfs::FsOptions::new(),
        )
        .map_err(|e| {
            UsbError::Layout(format!("`{OFFLINE_CACHE_LABEL}` FAT32 mount failed: {e}"))
        })?;
        sanity_walk_fat_root(&cache_fs)?;
    }

    Ok(parts)
}

/// Read-only verification summary for a standalone `Linux To Go` SSD or `.img` file (works both
/// pre-first-boot while `GFLSEED` exists and post-first-boot after `GFLSEED` was wiped/deleted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToGoVerifyReport {
    pub distro_id: String,
    pub partition_count: usize,
    pub has_gflseed: bool,
    pub has_offline_cache: bool,
    pub verified_seed_files_count: usize,
}

/// Standalone read-only verification of a `Linux To Go` portable SSD or virtual `.img`:
/// validates Primary & Backup GPT CRC-32s, removable `/EFI/BOOT/BOOTX64.EFI`, `GFLROOT` partition
/// presence, plus `GFLSEED` (if still unbooted) and `GFLCACHE` (if present) FAT32 sanity.
pub fn verify_linux_togo_standalone<T: Read + Seek>(
    device: &mut T,
    device_len: u64,
    sector_align: usize,
) -> Result<ToGoVerifyReport, UsbError> {
    let usable_len = (device_len / LBA) * LBA;
    let mut reader = AlignedReadDevice::with_align(device, usable_len, sector_align)?;
    let parts = gpt::verify_gpt(&mut reader, usable_len)
        .map_err(|e| UsbError::Layout(format!("Linux To Go GPT verification failed: {e}")))?;

    let esp_guid = gpt::guid_bytes(gpt::EFI_SYSTEM);
    let esp_part = parts
        .iter()
        .find(|p| p.type_guid == esp_guid)
        .ok_or_else(|| {
            UsbError::Layout("Linux To Go GPT is missing EFI System Partition".into())
        })?;
    let has_togo_marker = parts.iter().any(|p| {
        p.name.eq_ignore_ascii_case(TOGO_ROOT_LABEL)
            || p.name.eq_ignore_ascii_case(TOGO_SEED_LABEL)
            || p.name.eq_ignore_ascii_case("GFLTOGOEFI")
    });
    if !has_togo_marker {
        return Err(UsbError::Layout(
            "GPT volume does not carry Linux To Go partition markers (`GFLROOT` / `GFLSEED` / `GFLTOGOEFI`)"
                .into(),
        ));
    }

    verify_esp_has_removable_bootx64(ReadOnlyFatSlice::new(
        &mut reader,
        esp_part.byte_offset(),
        esp_part.byte_len(),
    ))?;

    let mut distro_id = "linux-togo".to_string();
    let mut verified_seed_files_count = 0usize;
    let has_gflseed = if let Some(seed_part) = parts
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(TOGO_SEED_LABEL))
    {
        let seed_fs = fatfs::FileSystem::new(
            ReadOnlyFatSlice::new(&mut reader, seed_part.byte_offset(), seed_part.byte_len()),
            fatfs::FsOptions::new(),
        )
        .map_err(|e| UsbError::Layout(format!("`{TOGO_SEED_LABEL}` FAT32 mount failed: {e}")))?;
        sanity_walk_fat_root(&seed_fs)?;
        if let Ok(mut fh) = seed_fs.root_dir().open_file("gfl/togo/plan-meta.json") {
            let mut raw = String::new();
            if fh.read_to_string(&mut raw).is_ok()
                && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
                && let Some(d) = val.get("distro_id").and_then(|v| v.as_str())
            {
                distro_id = d.to_string();
                verified_seed_files_count += 1;
            }
        }
        if seed_fs.root_dir().open_file("gfl/togo/gfl-agent").is_ok() {
            verified_seed_files_count += 1;
        }
        true
    } else {
        false
    };

    let has_offline_cache = if let Some(cache_part) = parts
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(OFFLINE_CACHE_LABEL))
    {
        let cache_fs = fatfs::FileSystem::new(
            ReadOnlyFatSlice::new(&mut reader, cache_part.byte_offset(), cache_part.byte_len()),
            fatfs::FsOptions::new(),
        )
        .map_err(|e| {
            UsbError::Layout(format!("`{OFFLINE_CACHE_LABEL}` FAT32 mount failed: {e}"))
        })?;
        sanity_walk_fat_root(&cache_fs)?;
        true
    } else {
        false
    };

    Ok(ToGoVerifyReport {
        distro_id,
        partition_count: parts.len(),
        has_gflseed,
        has_offline_cache,
        verified_seed_files_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PartitionSlice;
    use crate::fat32::Fat32Builder;
    use crate::target::TargetFs;
    use crate::tests::SparseMemDisk;

    /// Build a valid 144 MiB GPT base image (`96 MiB` FAT32 ESP with `/EFI/BOOT/BOOTX64.EFI` +
    /// `44 MiB` `GFLROOT` Linux root partition with synthetic Btrfs superblock magic).
    fn build_synthetic_base_raw_image() -> Vec<u8> {
        let raw_bytes = 144 * MIB;
        let total_lbas = raw_bytes / LBA;
        let mut cur = io::Cursor::new(vec![0u8; raw_bytes as usize]);

        let esp_bytes = 96 * MIB;
        let [p1, mut p2] = gpt::dual_partitions(
            total_lbas,
            esp_bytes,
            gpt::EFI_SYSTEM,
            "EFI-SYSTEM",
            gpt::LINUX_FILESYSTEM_DATA,
            TOGO_ROOT_LABEL,
        )
        .unwrap();
        // Leave 1 MiB margin before base backup GPT.
        p2.last_lba = total_lbas - 2048 - 1;
        gpt::write_gpt(
            &mut cur,
            total_lbas,
            &[p1.clone(), p2.clone()],
            "golden-seed",
        )
        .unwrap();

        let p1_off = p1.first_lba * LBA;
        let p1_len = (p1.last_lba - p1.first_lba + 1) * LBA;
        {
            let mut esp =
                Fat32Builder::new(&mut cur, p1_off, p1_len, "GFL_TOGO_ESP", "esp-seed").unwrap();
            esp.create_dir_all("EFI/BOOT").unwrap();
            esp.write_file(
                "EFI/BOOT/BOOTX64.EFI",
                &mut &b"MZ\x90\x00_SIGNED_SHIM_X64"[..],
                20,
            )
            .unwrap();
            esp.finish().unwrap();
        }

        // Plant recognizable root filesystem marker at Partition 2 start + 64 KiB (Btrfs superblock offset).
        let p2_off = p2.first_lba * LBA;
        cur.seek(SeekFrom::Start(p2_off + 64 * 1024)).unwrap();
        cur.write_all(b"_BHRfS_M_GOLDEN_ROOT_MARKER").unwrap();

        cur.into_inner()
    }

    /// Encode `raw` as a multi-frame `.raw.zst` archive with an RFC 8878 skippable metadata frame.
    fn encode_multiframe_zst_with_skippable(raw: &[u8]) -> Vec<u8> {
        let mid = raw.len() / 2;
        let frame1 = zstd::bulk::compress(&raw[..mid], 1).unwrap();
        let frame2 = zstd::bulk::compress(&raw[mid..], 1).unwrap();

        let mut out = Vec::new();
        // Leading skippable frame (`0x184D2A50` + u32 length + payload).
        let meta = b"GFL-TOGO-SEEK-META";
        out.extend_from_slice(&0x184D_2A50u32.to_le_bytes());
        out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
        out.extend_from_slice(meta);

        out.extend_from_slice(&frame1);
        out.extend_from_slice(&frame2);

        // Trailing skippable frame (`0x184D2A5E`, e.g. zstd seekable footer).
        let tail = [0x11u8, 0x22, 0x33, 0x44];
        out.extend_from_slice(&0x184D_2A5Eu32.to_le_bytes());
        out.extend_from_slice(&(tail.len() as u32).to_le_bytes());
        out.extend_from_slice(&tail);
        out
    }

    #[test]
    fn rejects_ssd_smaller_than_default_32gb_min_togo_capacity() {
        let mut small_disk = SparseMemDisk::new(16 * 1024 * 1024 * 1024); // 16 GiB < 32 GB
        let err = write_linux_togo_from_reader(
            &mut small_disk,
            ToGoDeviceGeometry {
                disk_bytes: 16 * 1024 * 1024 * 1024,
                sector_align: 4096,
            },
            &b"unused"[..],
            &[],
            ToGoWriteOptions {
                source_size_hint: Some(6),
                ..ToGoWriteOptions::default()
            },
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("32000000000"),
            "expected MIN_TOGO_DISK_BYTES guard error, got: {err}"
        );
    }

    #[test]
    fn streams_raw_zst_relocates_gpt_expands_gflroot_and_populates_gflseed_and_gflcache() {
        let tmp = tempfile::tempdir().unwrap();
        let base_raw = build_synthetic_base_raw_image();
        let expected_raw_sha = hex::encode(Sha256::digest(&base_raw));

        // Record original Partition 1 & Partition 2 unique GUIDs from base image to verify preservation.
        let mut orig_p1_guid = [0u8; 16];
        let mut orig_p2_guid = [0u8; 16];
        orig_p1_guid.copy_from_slice(&base_raw[1024 + 16..1024 + 32]);
        orig_p2_guid.copy_from_slice(&base_raw[1024 + 128 + 16..1024 + 128 + 32]);

        let zst_bytes = encode_multiframe_zst_with_skippable(&base_raw);
        let expected_zst_sha = hex::encode(Sha256::digest(&zst_bytes));
        let zst_path = tmp.path().join("golden-portable.raw.zst");
        std::fs::write(&zst_path, &zst_bytes).unwrap();

        // Prepare staged offline cache (`GFLCACHE`).
        let cache_stage = tmp.path().join("cache-stage");
        std::fs::create_dir_all(cache_stage.join("direct")).unwrap();
        std::fs::write(
            cache_stage.join("direct/chrome.deb"),
            b"!<arch>\nOFFLINE_CHROME_DEB_PAYLOAD",
        )
        .unwrap();
        std::fs::write(
            cache_stage.join("gfl-cache-manifest.json"),
            br#"{"schema_version":1,"distro_id":"bazzite-kde"}"#,
        )
        .unwrap();

        let seed_files = vec![
            OverlayFile::text("gfl.env", "GFL_USERNAME='alex'\nGFL_HOSTNAME='alex-togo'\n"),
            OverlayFile::text(
                "network/goforlinux-wifi.nmconnection",
                "[connection]\nid=HomeWiFi\n",
            ),
            OverlayFile::text("gfl-seed-manifest.json", "{\"mode\":\"linux_to_go\"}\n"),
        ];

        // Target virtual SSD: 1.25 GiB (1280 MiB), 4096-byte aligned physical sectors!
        let ssd_bytes = 1280 * MIB;
        let mut ssd = SparseMemDisk::new(ssd_bytes);
        let mut progress_calls = 0usize;

        let report = write_linux_togo_device(
            &mut ssd,
            ToGoDeviceGeometry {
                disk_bytes: ssd_bytes,
                sector_align: 4096,
            },
            &zst_path,
            &seed_files,
            ToGoWriteOptions {
                min_target_bytes: 256 * MIB,
                expected_compressed_sha256: Some(expected_zst_sha),
                expected_raw_sha256: Some(expected_raw_sha),
                offline_cache_dir: Some(cache_stage),
                seed_partition_bytes: TOGO_SEED_BYTES,
                source_size_hint: None,
            },
            None,
            &mut |_| {
                progress_calls += 1;
            },
        )
        .expect("Linux To Go streaming direct-flash must succeed");

        assert!(progress_calls > 0);
        assert_eq!(report.total_disk_bytes, ssd_bytes);
        assert_eq!(report.raw_image_bytes, base_raw.len() as u64);
        assert_eq!(report.seed_partition_bytes, 32 * MIB);
        assert!(report.has_offline_cache);
        assert_eq!(report.cache_partition_bytes, 96 * MIB);
        // 1280 MiB total - 1 MiB GPT lead - 96 MiB ESP - 32 MiB GFLSEED - 96 MiB GFLCACHE - ~1 MiB tail = ~1054 MiB!
        assert!(
            report.expanded_root_bytes >= 1000 * MIB,
            "Partition 2 (GFLROOT) must expand across the ~1 GiB middle of the SSD, got {}",
            report.expanded_root_bytes
        );

        // 1. Stale embedded backup GPT at the end of the 144 MiB base image must be scrubbed to zero!
        let old_backup_hdr_off = base_raw.len() as u64 - LBA;
        let mut stale_probe = [0u8; 8];
        ssd.seek(SeekFrom::Start(old_backup_hdr_off)).unwrap();
        ssd.read_exact(&mut stale_probe).unwrap();
        assert_eq!(
            &stale_probe, &[0u8; 8],
            "old embedded backup GPT signature must be wiped"
        );

        // 2. Pure-Rust Primary & Backup GPT CRC-32 verifier must pass!
        let verified_parts = gpt::verify_gpt(&mut ssd, ssd_bytes).unwrap();
        assert_eq!(verified_parts.len(), 4);
        assert_eq!(verified_parts[2].name, "GFLSEED");
        assert_eq!(verified_parts[3].name, "GFLCACHE");

        // 3. Verify Partition 1 (`EFI/BOOT/BOOTX64.EFI`), Partition 2 (`GFLROOT` marker + expansion),
        //    Partition 3 (`GFLSEED` files), and Partition 4 (`GFLCACHE` files).
        {
            let esp_fs = fatfs::FileSystem::new(
                PartitionSlice::new(
                    &mut ssd,
                    verified_parts[0].byte_offset(),
                    verified_parts[0].byte_len(),
                ),
                fatfs::FsOptions::new(),
            )
            .unwrap();
            let mut shim = Vec::new();
            esp_fs
                .root_dir()
                .open_file("EFI/BOOT/BOOTX64.EFI")
                .unwrap()
                .read_to_end(&mut shim)
                .unwrap();
            assert_eq!(shim, b"MZ\x90\x00_SIGNED_SHIM_X64");
        }

        {
            let mut marker = [0u8; 27];
            ssd.seek(SeekFrom::Start(verified_parts[1].byte_offset() + 64 * 1024))
                .unwrap();
            ssd.read_exact(&mut marker).unwrap();
            assert_eq!(&marker, b"_BHRfS_M_GOLDEN_ROOT_MARKER");
            assert_eq!(verified_parts[1].byte_len(), report.expanded_root_bytes);
            assert_eq!(verified_parts[1].last_lba + 1, verified_parts[2].first_lba);
        }

        // Partition 1 & 2 unique PARTUUIDs preserved in rewritten Primary GPT entry table!
        let mut new_p1_guid = [0u8; 16];
        let mut new_p2_guid = [0u8; 16];
        ssd.seek(SeekFrom::Start(1024 + 16)).unwrap();
        ssd.read_exact(&mut new_p1_guid).unwrap();
        ssd.seek(SeekFrom::Start(1024 + 128 + 16)).unwrap();
        ssd.read_exact(&mut new_p2_guid).unwrap();
        assert_eq!(new_p1_guid, orig_p1_guid);
        assert_eq!(new_p2_guid, orig_p2_guid);

        // Partition 3 (`GFLSEED`) mounts cleanly via `fatfs` and holds all `seed_files` byte-for-byte!
        {
            let seed_fs = fatfs::FileSystem::new(
                PartitionSlice::new(
                    &mut ssd,
                    verified_parts[2].byte_offset(),
                    verified_parts[2].byte_len(),
                ),
                fatfs::FsOptions::new(),
            )
            .unwrap();
            assert_eq!(seed_fs.volume_label(), "GFLSEED");
            for sf in &seed_files {
                let mut got = Vec::new();
                seed_fs
                    .root_dir()
                    .open_file(&sf.path)
                    .unwrap()
                    .read_to_end(&mut got)
                    .unwrap();
                assert_eq!(got, sf.contents, "mismatch on GFLSEED/{}", sf.path);
            }
        }

        // Partition 4 (`GFLCACHE`) mounts cleanly via `fatfs` and holds `gfl-cache-manifest.json` + `direct/chrome.deb`!
        {
            let cache_fs = fatfs::FileSystem::new(
                PartitionSlice::new(
                    &mut ssd,
                    verified_parts[3].byte_offset(),
                    verified_parts[3].byte_len(),
                ),
                fatfs::FsOptions::new(),
            )
            .unwrap();
            assert_eq!(cache_fs.volume_label(), "GFLCACHE");
            let mut mf = String::new();
            cache_fs
                .root_dir()
                .open_file("gfl-cache-manifest.json")
                .unwrap()
                .read_to_string(&mut mf)
                .unwrap();
            assert!(mf.contains("\"bazzite-kde\""));
            let mut deb = Vec::new();
            cache_fs
                .root_dir()
                .open_file("direct/chrome.deb")
                .unwrap()
                .read_to_end(&mut deb)
                .unwrap();
            assert_eq!(deb, b"!<arch>\nOFFLINE_CHROME_DEB_PAYLOAD");
        }

        // 4. External `gpt` crate independently validates Primary + Relocated Backup GPT headers!
        ssd.seek(SeekFrom::Start(0)).unwrap();
        let ext_disk = ::gpt::GptConfig::new()
            .writable(false)
            .open_from_device(Box::new(ssd))
            .expect("external `gpt` crate must accept relocated Linux To Go GPT");
        assert_eq!(ext_disk.partitions().len(), 4);
        assert_eq!(ext_disk.partitions()[&3].name, "GFLSEED");
        assert_eq!(ext_disk.partitions()[&4].name, "GFLCACHE");
    }

    #[test]
    fn streams_three_partition_bootc_base_image_and_expands_trailing_root() {
        let raw_bytes = 160 * MIB;
        let total_lbas = raw_bytes / LBA;
        let mut cur = io::Cursor::new(vec![0u8; raw_bytes as usize]);

        // Simulate `bootc install to-disk` x86_64 layout:
        //   p1: 1 MiB BIOS Boot (2048..=4095)
        //   p2: 96 MiB FAT32 ESP (4096..=200703)
        //   p3: Btrfs Root (200704..=total_lbas - 2049)
        let p1 = gpt::GptPartition {
            type_guid: "21686148-6449-6E6F-744E-656564454649",
            name: "BIOS-BOOT".into(),
            first_lba: 2048,
            last_lba: 4095,
        };
        let p2 = gpt::GptPartition {
            type_guid: gpt::EFI_SYSTEM,
            name: "EFI-SYSTEM".into(),
            first_lba: 4096,
            last_lba: 4096 + (96 * MIB / LBA) - 1,
        };
        let p3 = gpt::GptPartition {
            type_guid: gpt::LINUX_FILESYSTEM_DATA,
            name: TOGO_ROOT_LABEL.into(),
            first_lba: p2.last_lba + 1,
            last_lba: total_lbas - 2048 - 1,
        };
        gpt::write_gpt(
            &mut cur,
            total_lbas,
            &[p1, p2.clone(), p3.clone()],
            "bootc-golden",
        )
        .unwrap();

        {
            let mut esp = Fat32Builder::new(
                &mut cur,
                p2.first_lba * LBA,
                (p2.last_lba - p2.first_lba + 1) * LBA,
                "GFLTOGOEFI",
                "bootc-esp",
            )
            .unwrap();
            esp.create_dir_all("EFI/BOOT").unwrap();
            esp.write_file(
                "EFI/BOOT/BOOTX64.EFI",
                &mut &b"MZ\x90\x00_BOOTC_SHIM_X64"[..],
                19,
            )
            .unwrap();
            esp.finish().unwrap();
        }

        cur.seek(SeekFrom::Start(p3.first_lba * LBA + 64 * 1024))
            .unwrap();
        cur.write_all(b"_BHRfS_M_BOOTC_OSTREE_ROOT").unwrap();

        let raw_img = cur.into_inner();
        let zst_bytes = zstd::bulk::compress(&raw_img[..], 1).unwrap();
        let ssd_bytes = 512 * MIB;
        let mut ssd = SparseMemDisk::new(ssd_bytes);

        let report = write_linux_togo_from_reader(
            &mut ssd,
            ToGoDeviceGeometry {
                disk_bytes: ssd_bytes,
                sector_align: 4096,
            },
            &zst_bytes[..],
            &[OverlayFile::text("gfl/togo/gfl.env", "GFL_TOGO='1'\n")],
            ToGoWriteOptions {
                min_target_bytes: 256 * MIB,
                source_size_hint: Some(zst_bytes.len() as u64),
                ..ToGoWriteOptions::default()
            },
            None,
            &mut |_| {},
        )
        .expect("3-partition bootc To-Go image must stream and expand cleanly");

        let parts = gpt::verify_gpt(&mut ssd, ssd_bytes).unwrap();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0].name, "BIOS-BOOT");
        assert_eq!(parts[1].name, "EFI-SYSTEM");
        assert_eq!(parts[2].name, "GFLROOT");
        assert_eq!(parts[2].byte_len(), report.expanded_root_bytes);
        assert_eq!(parts[2].last_lba + 1, parts[3].first_lba);
        assert_eq!(parts[3].name, "GFLSEED");
    }

    #[test]
    fn preflight_rejects_bad_sha256_and_undersized_ssd_before_touching_disk_and_verifies_odd_512e_tail()
     {
        let raw_img = build_synthetic_base_raw_image();
        let zst_bytes = zstd::bulk::compress(&raw_img[..], 1).unwrap();
        let good_sha = hex::encode(Sha256::digest(&zst_bytes));

        let tmp = tempfile::tempdir().unwrap();
        let zst_path = tmp.path().join("golden.raw.zst");
        std::fs::write(&zst_path, &zst_bytes).unwrap();

        let seeds = vec![OverlayFile::text(
            "gfl/togo/gfl.env",
            "GFL_TOGO='1'
",
        )];

        // 1. Mismatched SHA-256 rejected non-destructively in preflight
        let bad_opts = ToGoWriteOptions {
            min_target_bytes: 256 * MIB,
            expected_compressed_sha256: Some(
                "0000000000000000000000000000000000000000000000000000000000000000".into(),
            ),
            ..ToGoWriteOptions::default()
        };
        let err = preflight_linux_togo_image(
            &zst_path,
            &seeds,
            &bad_opts,
            Some(512 * MIB),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"), "{err}");

        // 2. Undersized target SSD (cannot fit base root + GFLSEED) rejected in preflight
        let tight_opts = ToGoWriteOptions {
            min_target_bytes: 160 * MIB,
            expected_compressed_sha256: Some(good_sha.clone()),
            ..ToGoWriteOptions::default()
        };
        let cap_err = preflight_linux_togo_image(
            &zst_path,
            &seeds,
            &tight_opts,
            Some(165 * MIB),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(
            cap_err.to_string().contains("insufficient room"),
            "{cap_err}"
        );

        // 3. Valid preflight + flash onto non-4K-multiple 512e SSD (`512 MiB + 3 * 512`) + post-flash verify
        let good_opts = ToGoWriteOptions {
            min_target_bytes: 256 * MIB,
            expected_compressed_sha256: Some(good_sha),
            ..ToGoWriteOptions::default()
        };
        let odd_ssd_bytes = 512 * MIB + 3 * LBA;
        let pre = preflight_linux_togo_image(
            &zst_path,
            &seeds,
            &good_opts,
            Some(odd_ssd_bytes),
            None,
            &mut |_| {},
        )
        .expect("valid preflight should succeed");
        assert!(pre.is_zstd);
        assert_eq!(pre.base_partition_count, 2);

        let mut ssd = SparseMemDisk::new(odd_ssd_bytes);
        let rep = write_linux_togo_device(
            &mut ssd,
            ToGoDeviceGeometry {
                disk_bytes: odd_ssd_bytes,
                sector_align: 4096,
            },
            &zst_path,
            &seeds,
            good_opts,
            None,
            &mut |_| {},
        )
        .expect("odd-tail 512e SSD To-Go write must succeed");
        assert_eq!(rep.total_disk_bytes, odd_ssd_bytes);

        let verified_parts = verify_linux_togo_device(&mut ssd, odd_ssd_bytes, 4096, &seeds, false)
            .expect("post-flash To-Go verification must pass at exact physical disk length");
        assert_eq!(verified_parts.len(), 3);
    }

    #[test]
    fn rejects_non_mz_bootx64_efi_and_malicious_old_alternate_lba() {
        // 1. Corrupt BOOTX64.EFI magic (`MZ` -> `XX`) must fail both preflight and write!
        let mut bad_efi_raw = build_synthetic_base_raw_image();
        let needle = b"MZ\x90\x00_SIGNED_SHIM_X64";
        let pos = bad_efi_raw
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap();
        bad_efi_raw[pos] = b'X';
        bad_efi_raw[pos + 1] = b'X';

        let tmp = tempfile::tempdir().unwrap();
        let bad_efi_path = tmp.path().join("bad-efi.raw");
        std::fs::write(&bad_efi_path, &bad_efi_raw).unwrap();
        let pre_err = preflight_linux_togo_image(
            &bad_efi_path,
            &[],
            &ToGoWriteOptions {
                min_target_bytes: 256 * MIB,
                ..ToGoWriteOptions::default()
            },
            Some(512 * MIB),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(
            pre_err.to_string().contains("MZ"),
            "expected MZ check failure, got: {pre_err}"
        );

        // 2. Malicious huge `old_alternate_lba` (with valid Primary GPT header CRC32) must be
        //    rejected cleanly instead of causing an OOM wipe allocation!
        let mut bad_alt_raw = build_synthetic_base_raw_image();
        let huge_alt: u64 = 0x0000_0001_0000_0000;
        bad_alt_raw[512 + 32..512 + 40].copy_from_slice(&huge_alt.to_le_bytes());
        bad_alt_raw[512 + 16..512 + 20].fill(0);
        let crc = crc32fast::hash(&bad_alt_raw[512..512 + 92]);
        bad_alt_raw[512 + 16..512 + 20].copy_from_slice(&crc.to_le_bytes());

        let mut ssd = SparseMemDisk::new(512 * MIB);
        let err = write_linux_togo_from_reader(
            &mut ssd,
            ToGoDeviceGeometry {
                disk_bytes: 512 * MIB,
                sector_align: 4096,
            },
            &bad_alt_raw[..],
            &[],
            ToGoWriteOptions {
                min_target_bytes: 256 * MIB,
                source_size_hint: Some(bad_alt_raw.len() as u64),
                ..ToGoWriteOptions::default()
            },
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("alternate_lba"),
            "expected out-of-bounds alternate_lba error, got: {err}"
        );
    }

    #[test]
    fn togo_flash_never_mutates_stock_esp_grub_cfg() {
        let raw_bytes = 160 * MIB;
        let total_lbas = raw_bytes / LBA;
        let mut cur = io::Cursor::new(vec![0u8; raw_bytes as usize]);
        let p1 = gpt::GptPartition {
            type_guid: gpt::EFI_SYSTEM,
            name: "GFLTOGOEFI".into(),
            first_lba: 2048,
            last_lba: 2048 + (96 * MIB / LBA) - 1,
        };
        let p2 = gpt::GptPartition {
            type_guid: gpt::LINUX_FILESYSTEM_DATA,
            name: TOGO_ROOT_LABEL.into(),
            first_lba: p1.last_lba + 1,
            last_lba: total_lbas - 2048 - 1,
        };
        gpt::write_gpt(&mut cur, total_lbas, &[p1.clone(), p2], "stock-esp").unwrap();
        let stock_cfg =
            b"search --no-floppy --label --set=dev GFLROOT\nset prefix=($dev)/boot/grub2\nconfigfile $prefix/grub.cfg\n";
        let files = vec![
            OverlayFile::binary("EFI/BOOT/BOOTX64.EFI", b"MZ\x90\x00_SHIM".to_vec()),
            OverlayFile::binary("EFI/BOOT/grub.cfg", stock_cfg.to_vec()),
            OverlayFile::binary("EFI/fedora/grub.cfg", stock_cfg.to_vec()),
        ];
        cur = fat32::format_and_populate(
            cur,
            p1.first_lba * LBA,
            (p1.last_lba - p1.first_lba + 1) * LBA,
            "GFLTOGOEFI",
            "stock-esp-fs",
            &files,
        )
        .unwrap();
        let raw_img = cur.into_inner();
        let ssd_bytes = 512 * MIB;
        let mut ssd = SparseMemDisk::new(ssd_bytes);
        write_linux_togo_from_reader(
            &mut ssd,
            ToGoDeviceGeometry {
                disk_bytes: ssd_bytes,
                sector_align: 4096,
            },
            &raw_img[..],
            &[OverlayFile::text("gfl/togo/plan-meta.json", "{}\n")],
            ToGoWriteOptions {
                min_target_bytes: 256 * MIB,
                source_size_hint: Some(raw_img.len() as u64),
                ..ToGoWriteOptions::default()
            },
            None,
            &mut |_| {},
        )
        .unwrap();

        let esp_fs = fatfs::FileSystem::new(
            PartitionSlice::new(
                &mut ssd,
                p1.first_lba * LBA,
                (p1.last_lba - p1.first_lba + 1) * LBA,
            ),
            fatfs::FsOptions::new(),
        )
        .unwrap();
        let mut got_boot = Vec::new();
        esp_fs
            .root_dir()
            .open_file("EFI/BOOT/grub.cfg")
            .unwrap()
            .read_to_end(&mut got_boot)
            .unwrap();
        let mut got_fed = Vec::new();
        esp_fs
            .root_dir()
            .open_file("EFI/fedora/grub.cfg")
            .unwrap()
            .read_to_end(&mut got_fed)
            .unwrap();
        assert_eq!(got_boot, stock_cfg);
        assert_eq!(got_fed, stock_cfg);
    }

    #[test]
    fn resolve_local_togo_parts_handles_contiguous_split_gaps_and_lonely_part00() {
        let tmp = tempfile::tempdir().unwrap();
        let single = tmp.path().join("bazzite.raw.zst");
        std::fs::write(&single, b"single-payload").unwrap();
        assert_eq!(
            resolve_local_togo_parts(&single).unwrap(),
            LocalToGoSource::Single {
                path: single.clone(),
                total_bytes: 14,
            }
        );

        let p0 = tmp.path().join("gfl-togo-bazzite.raw.zst.part00");
        let p1 = tmp.path().join("gfl-togo-bazzite.raw.zst.part01");
        let p2 = tmp.path().join("gfl-togo-bazzite.raw.zst.part02");

        // Lonely `.part00` must fail-closed (never flash truncated chunk 0!).
        std::fs::write(&p0, b"chunk-0").unwrap();
        let lonely_err = resolve_local_togo_parts(&p0).unwrap_err();
        assert!(
            lonely_err.to_string().contains("part01"),
            "expected lonely part00 error mentioning part01, got: {lonely_err}"
        );

        // Gap (`part00` + `part02`, missing `part01`) must fail-closed naming exact missing file!
        std::fs::write(&p2, b"chunk-2").unwrap();
        let gap_err = resolve_local_togo_parts(&p0).unwrap_err();
        assert!(
            gap_err
                .to_string()
                .contains("gfl-togo-bazzite.raw.zst.part01"),
            "expected gap error naming exact missing part01, got: {gap_err}"
        );

        // Contiguous `part00..part02` resolves identically whether user picked `part00` or `part01`.
        std::fs::write(&p1, b"chunk-1").unwrap();
        let from_p0 = resolve_local_togo_parts(&p0).unwrap();
        let from_p1 = resolve_local_togo_parts(&p1).unwrap();
        assert_eq!(from_p0, from_p1);
        match from_p0 {
            LocalToGoSource::MultiPart {
                base_name,
                parts,
                total_bytes,
            } => {
                assert_eq!(base_name, "gfl-togo-bazzite.raw.zst");
                assert_eq!(parts, vec![p0, p1, p2]);
                assert_eq!(total_bytes, 21);
            }
            other => panic!("expected MultiPart, got {other:?}"),
        }

        // Huge bogus part index must fail closed cleanly (never OOM-panic via Vec::with_capacity).
        let huge = tmp.path().join("bogus.raw.zst.part9999999999");
        std::fs::write(&huge, b"x").unwrap();
        let huge_err = resolve_local_togo_parts(&huge).unwrap_err().to_string();
        assert!(
            huge_err.contains("exceeds maximum"),
            "expected bounded part index error, got: {huge_err}"
        );
    }

    #[test]
    fn multipart_reader_streams_preflights_flashes_and_verifies_standalone_togo() {
        let tmp = tempfile::tempdir().unwrap();
        let base_raw = build_synthetic_base_raw_image();
        let zst_bytes = encode_multiframe_zst_with_skippable(&base_raw);
        let expected_zst_sha = hex::encode(Sha256::digest(&zst_bytes));

        // Split `.raw.zst` into 3 uneven chunks across arbitrary byte boundaries.
        let cut1 = zst_bytes.len() / 3;
        let cut2 = (zst_bytes.len() * 2) / 3 + 7;
        let p0 = tmp.path().join("gfl-togo-bazzite.raw.zst.part00");
        let p1 = tmp.path().join("gfl-togo-bazzite.raw.zst.part01");
        let p2 = tmp.path().join("gfl-togo-bazzite.raw.zst.part02");
        std::fs::write(&p0, &zst_bytes[..cut1]).unwrap();
        std::fs::write(&p1, &zst_bytes[cut1..cut2]).unwrap();
        std::fs::write(&p2, &zst_bytes[cut2..]).unwrap();

        // 1. MultiPartFileReader Read + Seek across boundaries matches concatenated bytes.
        let source = resolve_local_togo_parts(&p1).unwrap();
        let mut mp = MultiPartFileReader::open_source(&source).unwrap();
        assert_eq!(mp.total_len(), zst_bytes.len() as u64);
        mp.seek(SeekFrom::Start((cut1 - 5) as u64)).unwrap();
        let mut cross = [0u8; 16];
        mp.read_exact(&mut cross).unwrap();
        assert_eq!(&cross, &zst_bytes[cut1 - 5..cut1 + 11]);
        mp.seek(SeekFrom::End(-12)).unwrap();
        let mut tail = [0u8; 12];
        mp.read_exact(&mut tail).unwrap();
        assert_eq!(&tail, &zst_bytes[zst_bytes.len() - 12..]);

        // 2. sha256_local_togo_source matches full archive SHA-256 without merging.
        let (got_src, got_sha) = sha256_local_togo_source(&p1, None, &mut |_| {}).unwrap();
        assert_eq!(got_sha, expected_zst_sha);
        assert_eq!(got_src.total_bytes(), zst_bytes.len() as u64);

        // 3. Preflight + direct-flash directly from `.part00` with zero temporary merged file.
        let seeds = vec![
            OverlayFile::text(
                "gfl/togo/plan-meta.json",
                "{\"distro_id\":\"bazzite-kde\"}\n",
            ),
            OverlayFile::binary("gfl/togo/gfl-agent", b"\x7fELF_FAKE_AGENT".to_vec()),
        ];
        let opts = ToGoWriteOptions {
            min_target_bytes: 256 * MIB,
            expected_compressed_sha256: Some(expected_zst_sha),
            ..ToGoWriteOptions::default()
        };
        let ssd_bytes = 512 * MIB;
        let pre =
            preflight_linux_togo_image(&p0, &seeds, &opts, Some(ssd_bytes), None, &mut |_| {})
                .expect("multipart preflight must succeed");
        assert!(pre.is_zstd);
        assert_eq!(pre.base_partition_count, 2);

        let mut ssd = SparseMemDisk::new(ssd_bytes);
        write_linux_togo_device(
            &mut ssd,
            ToGoDeviceGeometry {
                disk_bytes: ssd_bytes,
                sector_align: 4096,
            },
            &p0,
            &seeds,
            opts,
            None,
            &mut |_| {},
        )
        .expect("multipart direct flash must succeed");

        // 4. Standalone read-only verifier recognizes pre-first-boot To-Go volume with GFLSEED.
        let rep = verify_linux_togo_standalone(&mut ssd, ssd_bytes, 4096)
            .expect("standalone To-Go verification must pass");
        assert_eq!(rep.distro_id, "bazzite-kde");
        assert_eq!(rep.partition_count, 3);
        assert!(rep.has_gflseed);
        assert!(!rep.has_offline_cache);
        assert_eq!(rep.verified_seed_files_count, 2);

        // 5. Simulate post-first-boot disk (only ESP + GFLROOT, GFLSEED removed): still verifies!
        let mut post_boot = io::Cursor::new(base_raw);
        let post_len = post_boot.get_ref().len() as u64;
        let post_rep = verify_linux_togo_standalone(&mut post_boot, post_len, 512)
            .expect("post-first-boot To-Go disk without GFLSEED must still pass");
        assert_eq!(post_rep.partition_count, 2);
        assert!(!post_rep.has_gflseed);
    }

    #[test]
    fn togo_preflight_rejects_zst_when_base_alternate_lba_reaches_gflseed_before_wiping() {
        let tmp = tempfile::tempdir().unwrap();
        let base_raw = build_synthetic_base_raw_image();
        let zst_bytes = encode_multiframe_zst_with_skippable(&base_raw);
        let zst_path = tmp.path().join("edge-togo.raw.zst");
        std::fs::write(&zst_path, &zst_bytes).unwrap();

        let parsed = validate_base_gpt_prefix_bytes(&base_raw[..17_408], None).unwrap();
        assert!(
            parsed.root_last_lba < parsed.old_alternate_lba,
            "synthetic base image must have trailing sectors after root_last_lba"
        );

        let seeds = vec![
            OverlayFile::text(
                "gfl/togo/plan-meta.json",
                "{\"distro_id\":\"ubuntu-26.04-lts-desktop\"}\n",
            ),
            OverlayFile::binary("gfl/togo/gfl-agent", b"\x7fELF_FAKE_AGENT".to_vec()),
        ];
        // Choose a target disk size whose `gflseed_start_lba` lands strictly between
        // `parsed.root_last_lba` and `parsed.old_alternate_lba`!
        let opts = ToGoWriteOptions {
            min_target_bytes: 64 * MIB,
            ..ToGoWriteOptions::default()
        };
        let seed_part_bytes = opts.seed_partition_bytes.max(4 * MIB);
        let raw_bytes = base_raw.len() as u64;
        // `gflseed_start_lba` is aligned down to 1 MiB from `last_usable - seed_lbas`; picking
        // `target_bytes = raw_bytes + seed_part_bytes` places `gflseed_start_lba <= old_alternate_lba`
        // while `root_last_lba < gflseed_start_lba`.
        let tight_disk_bytes = raw_bytes + seed_part_bytes;
        let err = preflight_linux_togo_image(
            &zst_path,
            &seeds,
            &opts,
            Some(tight_disk_bytes),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("insufficient room"),
            "preflight must reject tight target where old_alternate_lba >= gflseed_start_lba: {err}"
        );
    }
}
