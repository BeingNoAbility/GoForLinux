//! # Linux To Go (`.raw.zst` Streaming Direct-Flash + Pure-Rust Adaptive GPT Relocation)
//!
//! Streams a compressed `.raw.zst` (including multi-frame `zstd -T0` archives and RFC 8878
//! skippable frames, or uncompressed `.raw` / `.img` images) pre-installed Golden Portable Linux
//! GPT image directly onto a USB SSD (`Read + Write + Seek`) through [`AlignedSectorDevice`],
//! validates UEFI removable-media bootability (`EFI/BOOT/BOOTX64.EFI`), appends 1 MiB-aligned tail
//! `GFLSEED` (`32 MiB`) and optional `GFLCACHE` partitions, expands Partition 2 (`GFLROOT`) across
//! the entire middle of the SSD, zeroes the embedded base-image backup GPT, and relocates the
//! Backup GPT header + partition array to the physical end of the SSD.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use gfl_schema::OverlayFile;
use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::gpt::LBA;
use crate::{
    AlignedSectorDevice, OFFLINE_CACHE_LABEL, ReadOnlyFatSlice, UsbError, WriteProgress,
    check_rel_path, collect_offline_cache_entries, fat32, gpt, offline_cache_partition_bytes,
    populate_offline_cache_partition,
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
}

impl Default for ToGoWriteOptions {
    fn default() -> Self {
        Self {
            min_target_bytes: MIN_TOGO_DISK_BYTES,
            expected_compressed_sha256: None,
            expected_raw_sha256: None,
            offline_cache_dir: None,
            seed_partition_bytes: TOGO_SEED_BYTES,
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

#[inline]
fn check_cancel(cancel_flag: Option<&AtomicBool>) -> Result<(), UsbError> {
    if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
        Err(UsbError::Io(io::Error::new(
            io::ErrorKind::Interrupted,
            "Linux To Go write cancelled by user",
        )))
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

/// Reader wrapper that hashes every byte consumed from the compressed/source stream.
struct HashingSource<R> {
    inner: R,
    hasher: Sha256,
    bytes_read: u64,
}

impl<R: Read> HashingSource<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
            bytes_read: 0,
        }
    }
}

impl<R: Read> Read for HashingSource<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.hasher.update(&buf[..n]);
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
/// enforcing `max_raw_bytes` and computing the raw SHA-256 digest.
struct RawImageSink<'a, W: Write + Seek> {
    dev: &'a mut W,
    buf: Vec<u8>,
    filled: usize,
    written_total: u64,
    max_raw_bytes: u64,
    raw_hasher: Sha256,
}

impl<'a, W: Write + Seek> RawImageSink<'a, W> {
    fn new(dev: &'a mut W, max_raw_bytes: u64) -> io::Result<Self> {
        dev.seek(SeekFrom::Start(0))?;
        Ok(Self {
            dev,
            buf: vec![0u8; STREAM_WRITE_CHUNK],
            filled: 0,
            written_total: 0,
            max_raw_bytes,
            raw_hasher: Sha256::new(),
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
        self.raw_hasher.update(data);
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

    fn finish(mut self) -> Result<(u64, String), UsbError> {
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
        Ok((self.written_total, hex::encode(self.raw_hasher.finalize())))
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

fn encode_gpt_entry(
    slot: &mut [u8],
    type_guid: &[u8; 16],
    unique_guid: &[u8; 16],
    first_lba: u64,
    last_lba: u64,
    name: &str,
) {
    slot.fill(0);
    slot[0..16].copy_from_slice(type_guid);
    slot[16..32].copy_from_slice(unique_guid);
    slot[32..40].copy_from_slice(&first_lba.to_le_bytes());
    slot[40..48].copy_from_slice(&last_lba.to_le_bytes());
    for (j, u) in name.encode_utf16().take(36).enumerate() {
        slot[56 + j * 2..58 + j * 2].copy_from_slice(&u.to_le_bytes());
    }
}

#[allow(clippy::too_many_arguments)]
fn build_gpt_header_sector(
    template: &[u8; 512],
    hdr_size: usize,
    current_lba: u64,
    alternate_lba: u64,
    first_usable_lba: u64,
    last_usable_lba: u64,
    disk_guid: &[u8; 16],
    entries_lba: u64,
    entries_crc: u32,
) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..hdr_size].copy_from_slice(&template[..hdr_size]);
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&(hdr_size as u32).to_le_bytes());
    h[16..20].fill(0);
    h[20..24].fill(0);
    h[24..32].copy_from_slice(&current_lba.to_le_bytes());
    h[32..40].copy_from_slice(&alternate_lba.to_le_bytes());
    h[40..48].copy_from_slice(&first_usable_lba.to_le_bytes());
    h[48..56].copy_from_slice(&last_usable_lba.to_le_bytes());
    h[56..72].copy_from_slice(disk_guid);
    h[72..80].copy_from_slice(&entries_lba.to_le_bytes());
    h[80..84].copy_from_slice(&(GPT_NUM_ENTRIES as u32).to_le_bytes());
    h[84..88].copy_from_slice(&(GPT_ENTRY_SIZE as u32).to_le_bytes());
    h[88..92].copy_from_slice(&entries_crc.to_le_bytes());
    let crc = crc32fast::hash(&h[..hdr_size]);
    h[16..20].copy_from_slice(&crc.to_le_bytes());
    h
}

/// Stream-flash a `.raw.zst` (or uncompressed `.raw`) Golden Portable Linux GPT image from
/// `image_path` onto `dev`, relocate Backup GPT, expand `GFLROOT`, and append `GFLSEED` (+
/// optional `GFLCACHE`).
#[allow(clippy::too_many_arguments)]
pub fn write_linux_togo_device<D: Read + Write + Seek>(
    dev: D,
    target_disk_bytes: u64,
    sector_align: usize,
    image_path: &Path,
    seed_files: &[OverlayFile],
    options: ToGoWriteOptions,
    cancel_flag: Option<&AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<LinuxToGoWriteReport, UsbError> {
    let file = std::fs::File::open(image_path)?;
    let source_len = file.metadata().ok().map(|m| m.len()).unwrap_or(0);
    write_linux_togo_from_reader(
        dev,
        target_disk_bytes,
        sector_align,
        file,
        source_len,
        seed_files,
        options,
        cancel_flag,
        progress,
    )
}

/// Same as [`write_linux_togo_device`], streaming from any `Read` source (with optional known
/// `source_size_hint` for progress reporting).
#[allow(clippy::too_many_arguments)]
pub fn write_linux_togo_from_reader<D: Read + Write + Seek, R: Read>(
    dev: D,
    target_disk_bytes: u64,
    sector_align: usize,
    source: R,
    source_size_hint: u64,
    seed_files: &[OverlayFile],
    options: ToGoWriteOptions,
    cancel_flag: Option<&AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<LinuxToGoWriteReport, UsbError> {
    check_cancel(cancel_flag)?;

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
            Some((entries, part_bytes, raw_bytes))
        }
    } else {
        None
    };
    let cache_part_bytes = cache_plan.as_ref().map_or(0, |(_, pb, _)| *pb);
    let cache_raw_bytes = cache_plan.as_ref().map_or(0, |(_, _, rb)| *rb);

    let usable_bytes = (target_disk_bytes / align as u64) * (align as u64);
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
    let mut reader = BufReader::with_capacity(256 * 1024, HashingSource::new(source));
    let first_chunk = reader.fill_buf()?;
    if first_chunk.len() < 4 {
        return Err(UsbError::Layout(
            "Linux To Go source image is truncated (< 4 bytes)".into(),
        ));
    }
    let magic_le = u32::from_le_bytes([
        first_chunk[0],
        first_chunk[1],
        first_chunk[2],
        first_chunk[3],
    ]);
    let is_zstd = is_zstd_or_skippable_magic(magic_le);

    let (raw_image_bytes, actual_raw_sha) = {
        let mut sink = RawImageSink::new(&mut aligned, max_raw_image_bytes)?;
        if is_zstd {
            let mut decoder = FrameDecoder::new();
            let mut decode_buf = vec![0u8; 256 * 1024];
            let mut saw_zstd_frame = false;

            loop {
                check_cancel(cancel_flag)?;
                if reader.fill_buf()?.is_empty() {
                    break;
                }
                match decoder.reset(&mut reader) {
                    Ok(()) => {
                        saw_zstd_frame = true;
                        while !decoder.is_finished() || decoder.can_collect() > 0 {
                            check_cancel(cancel_flag)?;
                            if !decoder.is_finished() {
                                decoder
                                    .decode_blocks(
                                        &mut reader,
                                        BlockDecodingStrategy::UptoBytes(decode_buf.len()),
                                    )
                                    .map_err(|e| {
                                        UsbError::Layout(format!(
                                            "corrupt `.raw.zst` Zstandard frame: {e}"
                                        ))
                                    })?;
                            }
                            while decoder.can_collect() > 0 {
                                let n = decoder.read(&mut decode_buf)?;
                                if n == 0 {
                                    break;
                                }
                                sink.push_bytes(&decode_buf[..n])?;
                            }
                            let src_done = reader.get_ref().bytes_read;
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
                    }
                    Err(FrameDecoderError::ReadFrameHeaderError(
                        ReadFrameHeaderError::SkipFrame { length, .. },
                    )) => {
                        let skip_len = u64::from(length);
                        let skipped = io::copy(&mut (&mut reader).take(skip_len), &mut io::sink())?;
                        if skipped != skip_len {
                            return Err(UsbError::Layout(format!(
                                "truncated Zstandard skippable frame (read {skipped} of {skip_len} bytes)"
                            )));
                        }
                    }
                    Err(e) => {
                        return Err(UsbError::Layout(format!(
                            "invalid `.raw.zst` Zstandard frame header: {e}"
                        )));
                    }
                }
            }
            if !saw_zstd_frame {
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
                let src_done = reader.get_ref().bytes_read;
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

    let hashing_src = reader.into_inner();
    let compressed_bytes_read = hashing_src.bytes_read;
    let actual_compressed_sha = hex::encode(hashing_src.hasher.finalize());

    if let Some(ref exp_c) = options.expected_compressed_sha256
        && !actual_compressed_sha.eq_ignore_ascii_case(exp_c)
    {
        return Err(UsbError::Layout(format!(
            "compressed `.raw.zst` SHA-256 mismatch: expected {}, got {actual_compressed_sha}",
            exp_c.to_ascii_lowercase()
        )));
    }
    if let Some(ref exp_r) = options.expected_raw_sha256
        && !actual_raw_sha.eq_ignore_ascii_case(exp_r)
    {
        return Err(UsbError::Layout(format!(
            "decompressed `.raw` SHA-256 mismatch: expected {}, got {actual_raw_sha}",
            exp_r.to_ascii_lowercase()
        )));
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
    let mut mbr = [0u8; 512];
    aligned.seek(SeekFrom::Start(0))?;
    aligned.read_exact(&mut mbr)?;
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return Err(UsbError::Layout(
            "base Linux To Go image lacks Protective MBR 0x55AA signature".into(),
        ));
    }
    let has_ee = (0..4).any(|i| mbr[446 + i * 16 + 4] == 0xEE);
    if !has_ee {
        return Err(UsbError::Layout(
            "base Linux To Go image Protective MBR lacks 0xEE GPT record".into(),
        ));
    }

    let mut pri_hdr = [0u8; 512];
    aligned.seek(SeekFrom::Start(LBA))?;
    aligned.read_exact(&mut pri_hdr)?;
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
    let mut hdr_zeroed = pri_hdr;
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
    if base_entries_lba != 2 || base_first_usable < 2 + GPT_ENTRY_LBAS {
        return Err(UsbError::Layout(format!(
            "unsupported base GPT primary entry layout (entries_lba={base_entries_lba}, first_usable={base_first_usable})"
        )));
    }

    let mut base_entries_raw = vec![0u8; base_array_bytes];
    aligned.seek(SeekFrom::Start(base_entries_lba * LBA))?;
    aligned.read_exact(&mut base_entries_raw)?;
    if crc32fast::hash(&base_entries_raw) != base_entries_crc {
        return Err(UsbError::Layout(
            "base Linux To Go GPT partition entry array CRC32 mismatch".into(),
        ));
    }

    let mut entries_raw = vec![0u8; GPT_ENTRY_ARRAY_BYTES];
    entries_raw[..base_array_bytes].copy_from_slice(&base_entries_raw);

    // Discover contiguous leading base partitions (`2..=4`, e.g. `[ESP, GFLROOT]` or
    // `bootc install to-disk`'s `[BIOS-Boot, ESP, GFLROOT]`), verify an EFI System Partition exists
    // ahead of the trailing expandable Linux root partition, and verify remaining slots are free.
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
        if first_lba < min_lba || first_lba > last_lba || last_lba >= raw_image_lbas {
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

    // The trailing base partition (`GFLROOT`) is expanded across the middle of the USB SSD.
    let root_idx = base_part_count - 1;
    let p2_off = root_idx * GPT_ENTRY_SIZE;
    let p2_first_lba =
        u64::from_le_bytes(entries_raw[p2_off + 32..p2_off + 40].try_into().unwrap());
    let p2_old_last_lba =
        u64::from_le_bytes(entries_raw[p2_off + 40..p2_off + 48].try_into().unwrap());
    if p2_old_last_lba >= gflseed_start_lba {
        return Err(UsbError::Layout(format!(
            "target USB SSD has insufficient room after Partition {} (ends at LBA {p2_old_last_lba}, GFLSEED starts at LBA {gflseed_start_lba})",
            root_idx + 1
        )));
    }

    // Mount the ESP read-only via `fatfs` to guarantee removable-media `/EFI/BOOT/BOOTX64.EFI`
    // is present (no host UEFI NVRAM modification required).
    {
        let esp_byte_off = esp_first_lba * LBA;
        let esp_byte_len = (esp_last_lba - esp_first_lba + 1) * LBA;
        let esp_fs = fatfs::FileSystem::new(
            ReadOnlyFatSlice::new(&mut aligned, esp_byte_off, esp_byte_len),
            fatfs::FsOptions::new(),
        )
        .map_err(|e| {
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
        if loader.read_exact(&mut mz).is_err() {
            return Err(UsbError::Layout(
                "base Linux To Go `/EFI/BOOT/BOOTX64.EFI` is empty or truncated".into(),
            ));
        }
    }

    // -------------------------------------------------------------------------
    // Step 3: Scrub Stale Base Backup GPT + Populate `GFLSEED` & `GFLCACHE`
    // -------------------------------------------------------------------------
    check_cancel(cancel_flag)?;
    let wipe_start_lba = (p2_old_last_lba + 1).max(
        old_alternate_lba
            .saturating_sub(GPT_ENTRY_LBAS)
            .min(raw_image_lbas.saturating_sub(GPT_TAIL_RESERVED_LBAS + 1)),
    );
    let wipe_end_lba = raw_image_lbas
        .max(old_alternate_lba.saturating_add(1))
        .min(gflseed_start_lba);
    if wipe_end_lba > wipe_start_lba {
        let wipe_bytes = ((wipe_end_lba - wipe_start_lba) * LBA) as usize;
        let zeros = vec![0u8; wipe_bytes];
        aligned.seek(SeekFrom::Start(wipe_start_lba * LBA))?;
        aligned.write_all(&zeros)?;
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

    let has_offline_cache =
        if let (Some((c_entries, _, _)), Some((c_start, _))) = (&cache_plan, gflcache_range) {
            check_cancel(cancel_flag)?;
            let base_done = compressed_bytes_read.saturating_add(seed_payload_bytes);
            let grand_total = base_done.saturating_add(cache_raw_bytes).max(1);
            let _ = populate_offline_cache_partition(
                &mut aligned,
                c_start * LBA,
                cache_part_bytes,
                "linux-togo",
                c_entries,
                progress,
                base_done,
                grand_total,
            )?;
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
    encode_gpt_entry(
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
        encode_gpt_entry(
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

    let new_primary_hdr = build_gpt_header_sector(
        &pri_hdr,
        hdr_size,
        1,
        backup_hdr_lba,
        base_first_usable,
        final_last_usable_lba,
        &disk_guid,
        2,
        entries_crc,
    );
    let new_backup_hdr = build_gpt_header_sector(
        &pri_hdr,
        hdr_size,
        backup_hdr_lba,
        1,
        base_first_usable,
        final_last_usable_lba,
        &disk_guid,
        backup_entries_lba,
        entries_crc,
    );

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PartitionSlice;
    use crate::fat32::Fat32Builder;
    use crate::target::TargetFs;
    use crate::tests::SparseMemDisk;
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};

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
        let frame1 = compress_to_vec(&raw[..mid], CompressionLevel::Fastest);
        let frame2 = compress_to_vec(&raw[mid..], CompressionLevel::Uncompressed);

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
            16 * 1024 * 1024 * 1024,
            4096,
            &b"unused"[..],
            6,
            &[],
            ToGoWriteOptions::default(),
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
            ssd_bytes,
            4096,
            &zst_path,
            &seed_files,
            ToGoWriteOptions {
                min_target_bytes: 256 * MIB,
                expected_compressed_sha256: Some(expected_zst_sha),
                expected_raw_sha256: Some(expected_raw_sha),
                offline_cache_dir: Some(cache_stage),
                seed_partition_bytes: TOGO_SEED_BYTES,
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
        let zst_bytes = compress_to_vec(&raw_img[..], CompressionLevel::Fastest);
        let ssd_bytes = 512 * MIB;
        let mut ssd = SparseMemDisk::new(ssd_bytes);

        let report = write_linux_togo_from_reader(
            &mut ssd,
            ssd_bytes,
            4096,
            &zst_bytes[..],
            zst_bytes.len() as u64,
            &[OverlayFile::text("gfl/togo/gfl.env", "GFL_TOGO='1'\n")],
            ToGoWriteOptions {
                min_target_bytes: 256 * MIB,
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
}
