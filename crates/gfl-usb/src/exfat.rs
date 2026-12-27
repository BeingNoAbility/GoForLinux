//! Pure-Rust Microsoft exFAT formatter for full-capacity USB drive restoration (`> 32,000 MiB`).
//!
//! Implements the official Microsoft exFAT specification (Revision 1.00) with zero external
//! `mkfs.exfat` / `newfs_exfat` binary dependencies so GoForLinux can restore 64 GB – 2 TB+ USB
//! drives identically across Linux, macOS, and user-space disk image tests.

use std::io::{Seek, SeekFrom, Write};

use sha2::{Digest, Sha256};

use crate::{UsbError, WriteProgress};

const SECTOR_SHIFT: u8 = 9;
const SECTOR_BYTES: u64 = 1 << SECTOR_SHIFT; // 512
const FAT_OFFSET_SECTORS: u32 = 128; // 64 KiB aligned (>= 24 required by spec)
const MAX_EXFAT_CLUSTERS: u64 = 0xFFFF_FFF4;
const MAX_VOLUME_LABEL_CHARS: usize = 11;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExfatGeometry {
    pub partition_offset_lba: u64,
    pub total_sectors: u64,
    pub spc_shift: u8,
    pub sectors_per_cluster: u32,
    pub fat_offset: u32,
    pub fat_length: u32,
    pub cluster_heap_offset: u32,
    pub cluster_count: u32,
    pub bitmap_first_cluster: u32,
    pub bitmap_clusters: u32,
    pub upcase_first_cluster: u32,
    pub upcase_clusters: u32,
    pub root_dir_cluster: u32,
}

impl ExfatGeometry {
    pub fn cluster_bytes(&self) -> u64 {
        u64::from(self.sectors_per_cluster) * SECTOR_BYTES
    }

    pub fn cluster_byte_offset(&self, cluster: u32) -> u64 {
        (u64::from(self.cluster_heap_offset)
            + u64::from(cluster - 2) * u64::from(self.sectors_per_cluster))
            * SECTOR_BYTES
    }

    /// Compute spec-compliant exFAT layout parameters for a partition of `volume_bytes` starting
    /// at `partition_offset_lba` (in 512-byte sectors) and storing an Up-case Table of
    /// `upcase_len_bytes`.
    pub fn for_size(
        partition_offset_lba: u64,
        volume_bytes: u64,
        upcase_len_bytes: usize,
    ) -> Result<Self, UsbError> {
        let total_sectors = volume_bytes / SECTOR_BYTES;
        // Minimum viable exFAT volume: boot regions (24) + aligned FAT + >= 16 clusters.
        if total_sectors < 4096 {
            return Err(UsbError::Layout(format!(
                "a {volume_bytes}-byte partition is too small for exFAT"
            )));
        }

        // Microsoft recommended cluster sizes:
        //   <= 32 GiB  ->  32 KiB (spc_shift = 6, 64 sectors)
        //   <= 256 GiB -> 128 KiB (spc_shift = 8, 256 sectors)
        //   > 256 GiB  -> 512 KiB (spc_shift = 10, 1024 sectors; scales up if > MAX_EXFAT_CLUSTERS)
        let mut spc_shift: u8 = if volume_bytes <= 32 * 1024 * 1024 * 1024 {
            6
        } else if volume_bytes <= 256 * 1024 * 1024 * 1024 {
            8
        } else {
            10
        };

        while spc_shift <= 16 {
            let spc = 1u32 << spc_shift;
            let spc_u64 = u64::from(spc);
            let fat_offset = FAT_OFFSET_SECTORS;

            // Upper-bound cluster estimate to size FAT, then refine to exact fixed point.
            let usable_after_fat_start = total_sectors.saturating_sub(u64::from(fat_offset));
            let mut est_clusters = usable_after_fat_start / spc_u64;
            if est_clusters > MAX_EXFAT_CLUSTERS {
                spc_shift += 1;
                continue;
            }

            let (fat_length, cluster_heap_offset, cluster_count) = loop {
                let fat_bytes = (est_clusters + 2) * 4;
                let fat_secs = fat_bytes.div_ceil(SECTOR_BYTES);
                let heap_unaligned = u64::from(fat_offset) + fat_secs;
                let heap_aligned = heap_unaligned.div_ceil(spc_u64) * spc_u64;
                if heap_aligned >= total_sectors {
                    return Err(UsbError::Layout(format!(
                        "a {volume_bytes}-byte partition cannot fit exFAT metadata"
                    )));
                }
                let actual_clusters = (total_sectors - heap_aligned) / spc_u64;
                if actual_clusters < est_clusters {
                    est_clusters = actual_clusters;
                    continue;
                }
                // Lowering `est_clusters` can shrink `fat_secs` across an `spc` boundary and
                // drop `heap_aligned` by `spc`, yielding `actual_clusters == est_clusters + 1`.
                // Clamp to the exact FAT table capacity so `(ClusterCount + 2) * 4 <= FatLength * 512`
                // strictly holds (Microsoft exFAT Rev 1.00 §3.1.6).
                let max_clusters_in_fat = (fat_secs * SECTOR_BYTES / 4).saturating_sub(2);
                let final_clusters = actual_clusters.min(max_clusters_in_fat);
                let fat_secs_u32 = u32::try_from(fat_secs)
                    .map_err(|_| UsbError::Layout("exFAT FAT length exceeds u32".into()))?;
                let heap_u32 = u32::try_from(heap_aligned)
                    .map_err(|_| UsbError::Layout("exFAT ClusterHeapOffset exceeds u32".into()))?;
                let clusters_u32 = u32::try_from(final_clusters)
                    .map_err(|_| UsbError::Layout("exFAT ClusterCount exceeds u32".into()))?;
                debug_assert!(
                    u64::from(clusters_u32 + 2) * 4 <= u64::from(fat_secs_u32) * SECTOR_BYTES
                );
                break (fat_secs_u32, heap_u32, clusters_u32);
            };

            let cluster_bytes = spc_u64 * SECTOR_BYTES;
            let bitmap_bytes = u64::from(cluster_count).div_ceil(8);
            let bitmap_clusters = u32::try_from(bitmap_bytes.div_ceil(cluster_bytes).max(1))
                .map_err(|_| UsbError::Layout("exFAT bitmap cluster count overflow".into()))?;
            let upcase_clusters =
                u32::try_from((upcase_len_bytes as u64).div_ceil(cluster_bytes).max(1))
                    .map_err(|_| UsbError::Layout("exFAT upcase cluster count overflow".into()))?;

            let reserved_system_clusters = bitmap_clusters + upcase_clusters + 1;
            if cluster_count < reserved_system_clusters + 8 {
                if spc_shift > 3 {
                    spc_shift -= 1;
                    continue;
                }
                return Err(UsbError::Layout(format!(
                    "a {volume_bytes}-byte partition has too few exFAT clusters ({cluster_count})"
                )));
            }

            let bitmap_first_cluster = 2;
            let upcase_first_cluster = bitmap_first_cluster + bitmap_clusters;
            let root_dir_cluster = upcase_first_cluster + upcase_clusters;

            return Ok(Self {
                partition_offset_lba,
                total_sectors,
                spc_shift,
                sectors_per_cluster: spc,
                fat_offset,
                fat_length,
                cluster_heap_offset,
                cluster_count,
                bitmap_first_cluster,
                bitmap_clusters,
                upcase_first_cluster,
                upcase_clusters,
                root_dir_cluster,
            });
        }

        Err(UsbError::Layout(format!(
            "a {volume_bytes}-byte partition exceeds maximum exFAT geometry"
        )))
    }
}

/// Microsoft exFAT Boot Sector checksum (Section 3.4):
/// 32-bit right-rotate-by-1 checksum over Sectors 0..=10 (`11 << BytesPerSectorShift` bytes),
/// skipping `VolumeFlags` (`106`, `107`) and `PercentInUse` (`112`).
pub fn compute_boot_checksum(sectors_0_to_10: &[u8]) -> u32 {
    debug_assert!(sectors_0_to_10.len() >= 11 * 512 && sectors_0_to_10.len().is_multiple_of(11));
    let mut sum = 0u32;
    for (idx, &byte) in sectors_0_to_10.iter().enumerate() {
        if idx == 106 || idx == 107 || idx == 112 {
            continue;
        }
        sum = sum.rotate_right(1).wrapping_add(u32::from(byte));
    }
    sum
}

/// Microsoft exFAT Up-case Table checksum (Section 7.2.2):
/// 32-bit right-rotate-by-1 checksum across every byte of the serialized Up-case Table.
pub fn compute_upcase_checksum(table_bytes: &[u8]) -> u32 {
    let mut sum = 0u32;
    for &byte in table_bytes {
        sum = sum.rotate_right(1).wrapping_add(u32::from(byte));
    }
    sum
}

/// Frozen official Microsoft exFAT Revision 1.00 §7.2 compressed Up-case Table (5,836 bytes,
/// checksum `0xE619D30D`), matching `mkfs.exfat` / Windows `format.com` byte-for-byte regardless
/// of Rust's bundled Unicode version.
const OFFICIAL_UPCASE_TABLE: &[u8] = include_bytes!("exfat_upcase.bin");
pub const OFFICIAL_UPCASE_CHECKSUM: u32 = 0xE619_D30D;

/// Return the frozen Microsoft exFAT Revision 1.00 §7.2 compressed Up-case Table covering all
/// `0x0000..=0xFFFF` UTF-16 BMP code units (`5,836` bytes, checksum `0xE619D30D`).
pub fn build_compressed_upcase_table() -> Vec<u8> {
    OFFICIAL_UPCASE_TABLE.to_vec()
}

/// Sanitize a volume label for exFAT (`<= 11` UTF-16 code units, disallowing control chars and
/// FAT/exFAT reserved punctuation `:*?"<>|\/`). Counts UTF-16 code units so supplementary-plane
/// characters (surrogate pairs) are never split mid-pair.
pub fn sanitize_exfat_label(raw: &str) -> String {
    let mut cleaned = String::new();
    let mut utf16_units = 0usize;
    for c in raw
        .trim()
        .chars()
        .filter(|&c| (c as u32) > 0x1F && !":*?\"<>|\\/".contains(c))
    {
        let need = c.len_utf16();
        if utf16_units + need > MAX_VOLUME_LABEL_CHARS {
            break;
        }
        cleaned.push(c);
        utf16_units += need;
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "USB_DRIVE".to_string()
    } else {
        trimmed.to_string()
    }
}

fn derived_serial(seed: &str, label: &str) -> u32 {
    let digest = Sha256::digest(format!("exfat:{seed}:{label}").as_bytes());
    u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]).max(1)
}

/// Format a partition starting at `partition_first_lba` (byte offset `partition_first_lba * 512`)
/// and spanning `volume_bytes` as a clean Microsoft exFAT volume.
pub fn format_exfat<W: Write + Seek>(
    dev: &mut W,
    partition_first_lba: u64,
    volume_bytes: u64,
    label: &str,
    seed: &str,
) -> Result<(ExfatGeometry, String), UsbError> {
    let clean_label = sanitize_exfat_label(label);
    let upcase_table = build_compressed_upcase_table();
    let upcase_crc = compute_upcase_checksum(&upcase_table);
    let geo = ExfatGeometry::for_size(partition_first_lba, volume_bytes, upcase_table.len())?;
    let part_byte_offset = partition_first_lba * SECTOR_BYTES;

    // 1. Build Main Boot Region (Sectors 0..=11, 6,144 bytes).
    let mut boot_region = vec![0u8; 12 * 512];
    {
        let bs = &mut boot_region[0..512];
        bs[0..3].copy_from_slice(&[0xEB, 0x76, 0x90]);
        bs[3..11].copy_from_slice(b"EXFAT   ");
        // 11..64 MustBeZero (already 0)
        bs[64..72].copy_from_slice(&geo.partition_offset_lba.to_le_bytes());
        bs[72..80].copy_from_slice(&geo.total_sectors.to_le_bytes());
        bs[80..84].copy_from_slice(&geo.fat_offset.to_le_bytes());
        bs[84..88].copy_from_slice(&geo.fat_length.to_le_bytes());
        bs[88..92].copy_from_slice(&geo.cluster_heap_offset.to_le_bytes());
        bs[92..96].copy_from_slice(&geo.cluster_count.to_le_bytes());
        bs[96..100].copy_from_slice(&geo.root_dir_cluster.to_le_bytes());
        bs[100..104].copy_from_slice(&derived_serial(seed, &clean_label).to_le_bytes());
        bs[104..106].copy_from_slice(&0x0100u16.to_le_bytes()); // Revision 1.00
        bs[106..108].copy_from_slice(&0u16.to_le_bytes()); // VolumeFlags
        bs[108] = SECTOR_SHIFT;
        bs[109] = geo.spc_shift;
        bs[110] = 1; // NumberOfFats
        bs[111] = 0x80; // DriveSelect
        bs[112] = 0; // PercentInUse
        // Minimal safe x86 boot stub (`cli; hlt; jmp $`) in case legacy BIOS ever jumps here.
        bs[120..124].copy_from_slice(&[0xFA, 0xF4, 0xEB, 0xFD]);
        bs[510] = 0x55;
        bs[511] = 0xAA;
    }
    // Extended Boot Sectors 1..=8 carry the 32-bit `0xAA550000` signature at offset 508..512.
    for sec in 1..=8usize {
        let base = sec * 512;
        boot_region[base + 508..base + 512].copy_from_slice(&0xAA55_0000u32.to_le_bytes());
    }
    // Sectors 9 (OEM Parameters) and 10 (Reserved) stay zeroed.
    let boot_crc = compute_boot_checksum(&boot_region[0..11 * 512]);
    let crc_bytes = boot_crc.to_le_bytes();
    for slot in boot_region[11 * 512..12 * 512].as_chunks_mut::<4>().0 {
        *slot = crc_bytes;
    }

    // Write Main Boot Region (0..12), Backup Boot Region (12..24), and zero alignment gap `24..fat_offset`.
    dev.seek(SeekFrom::Start(part_byte_offset))?;
    dev.write_all(&boot_region)?;
    dev.write_all(&boot_region)?;
    let gap_sectors = u64::from(geo.fat_offset).saturating_sub(24);
    if gap_sectors > 0 {
        let zero_gap = vec![0u8; (gap_sectors * SECTOR_BYTES) as usize];
        dev.write_all(&zero_gap)?;
    }

    // 2. Write complete FAT (`fat_offset .. fat_offset + fat_length`) in clean 1 MiB chunks.
    let total_fat_bytes = u64::from(geo.fat_length) * SECTOR_BYTES;
    let allocated_end = geo.root_dir_cluster; // last initial metadata cluster
    let prefix_entries = (allocated_end + 1) as usize;
    let mut fat_prefix = vec![0u8; (prefix_entries * 4).div_ceil(512) * 512];
    let write_fat_entry = |buf: &mut [u8], idx: u32, val: u32| {
        let off = idx as usize * 4;
        buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
    };
    write_fat_entry(&mut fat_prefix, 0, 0xFFFF_FFF8);
    write_fat_entry(&mut fat_prefix, 1, 0xFFFF_FFFF);
    for i in 0..geo.bitmap_clusters {
        let cur = geo.bitmap_first_cluster + i;
        let next = if i + 1 < geo.bitmap_clusters {
            cur + 1
        } else {
            0xFFFF_FFFF
        };
        write_fat_entry(&mut fat_prefix, cur, next);
    }
    for i in 0..geo.upcase_clusters {
        let cur = geo.upcase_first_cluster + i;
        let next = if i + 1 < geo.upcase_clusters {
            cur + 1
        } else {
            0xFFFF_FFFF
        };
        write_fat_entry(&mut fat_prefix, cur, next);
    }
    write_fat_entry(&mut fat_prefix, geo.root_dir_cluster, 0xFFFF_FFFF);

    let fat_byte_start = part_byte_offset + u64::from(geo.fat_offset) * SECTOR_BYTES;
    dev.seek(SeekFrom::Start(fat_byte_start))?;
    let prefix_to_write = (fat_prefix.len() as u64).min(total_fat_bytes) as usize;
    dev.write_all(&fat_prefix[..prefix_to_write])?;

    let mut remaining_fat = total_fat_bytes.saturating_sub(prefix_to_write as u64);
    let zero_chunk = vec![0u8; 1024 * 1024];
    while remaining_fat > 0 {
        let n = remaining_fat.min(zero_chunk.len() as u64) as usize;
        dev.write_all(&zero_chunk[..n])?;
        remaining_fat -= n as u64;
    }

    // Zero any alignment padding between FAT end and `ClusterHeapOffset`.
    let post_fat_gap_sectors = u64::from(geo.cluster_heap_offset)
        .saturating_sub(u64::from(geo.fat_offset + geo.fat_length));
    if post_fat_gap_sectors > 0 {
        let mut rem = post_fat_gap_sectors * SECTOR_BYTES;
        while rem > 0 {
            let n = rem.min(zero_chunk.len() as u64) as usize;
            dev.write_all(&zero_chunk[..n])?;
            rem -= n as u64;
        }
    }

    let cluster_bytes = geo.cluster_bytes() as usize;

    // 3. Write Allocation Bitmap clusters starting at Cluster 2.
    let bitmap_data_len = u64::from(geo.cluster_count).div_ceil(8);
    let total_bitmap_alloc_bytes = u64::from(geo.bitmap_clusters) as usize * cluster_bytes;
    let mut bitmap_buf = vec![0u8; total_bitmap_alloc_bytes];
    let used_clusters = geo.bitmap_clusters + geo.upcase_clusters + 1;
    for bit in 0..used_clusters {
        bitmap_buf[(bit / 8) as usize] |= 1u8 << (bit % 8);
    }
    dev.seek(SeekFrom::Start(
        part_byte_offset + geo.cluster_byte_offset(geo.bitmap_first_cluster),
    ))?;
    dev.write_all(&bitmap_buf)?;

    // 4. Write Up-case Table clusters.
    let total_upcase_alloc_bytes = u64::from(geo.upcase_clusters) as usize * cluster_bytes;
    let mut upcase_buf = vec![0u8; total_upcase_alloc_bytes];
    upcase_buf[..upcase_table.len()].copy_from_slice(&upcase_table);
    dev.seek(SeekFrom::Start(
        part_byte_offset + geo.cluster_byte_offset(geo.upcase_first_cluster),
    ))?;
    dev.write_all(&upcase_buf)?;

    // 5. Write Root Directory cluster (`0x83` Volume Label, `0x81` Allocation Bitmap, `0x82` Up-case Table).
    let mut root_buf = vec![0u8; cluster_bytes];
    {
        // Entry 0: Volume Label (0x83)
        let e0 = &mut root_buf[0..32];
        let utf16_units: Vec<u16> = clean_label
            .encode_utf16()
            .take(MAX_VOLUME_LABEL_CHARS)
            .collect();
        e0[0] = 0x83;
        e0[1] = utf16_units.len() as u8;
        for (idx, &unit) in utf16_units.iter().enumerate() {
            let off = 2 + idx * 2;
            e0[off..off + 2].copy_from_slice(&unit.to_le_bytes());
        }
    }
    {
        // Entry 1: Allocation Bitmap (0x81)
        let e1 = &mut root_buf[32..64];
        e1[0] = 0x81;
        e1[1] = 0x00; // 1st Allocation Bitmap
        e1[20..24].copy_from_slice(&geo.bitmap_first_cluster.to_le_bytes());
        e1[24..32].copy_from_slice(&bitmap_data_len.to_le_bytes());
    }
    {
        // Entry 2: Up-case Table (0x82)
        let e2 = &mut root_buf[64..96];
        e2[0] = 0x82;
        e2[4..8].copy_from_slice(&upcase_crc.to_le_bytes());
        e2[20..24].copy_from_slice(&geo.upcase_first_cluster.to_le_bytes());
        e2[24..32].copy_from_slice(&(upcase_table.len() as u64).to_le_bytes());
    }
    dev.seek(SeekFrom::Start(
        part_byte_offset + geo.cluster_byte_offset(geo.root_dir_cluster),
    ))?;
    dev.write_all(&root_buf)?;
    dev.flush()?;

    Ok((geo, clean_label))
}

fn decode_upcase_table(raw: &[u8]) -> Vec<u16> {
    let mut decoded = Vec::with_capacity(0x1_0000);
    let mut i = 0usize;
    while i + 1 < raw.len() && decoded.len() < 0x1_0000 {
        let word = u16::from_le_bytes([raw[i], raw[i + 1]]);
        i += 2;
        if word == 0xFFFF && i + 1 < raw.len() {
            let run_len = u16::from_le_bytes([raw[i], raw[i + 1]]) as usize;
            i += 2;
            let base = decoded.len();
            for offset in 0..run_len {
                if decoded.len() < 0x1_0000 {
                    decoded.push((base + offset) as u16);
                }
            }
        } else {
            decoded.push(word);
        }
    }
    while decoded.len() < 0x1_0000 {
        decoded.push(decoded.len() as u16);
    }
    decoded
}

/// Microsoft exFAT §7.6.4 NameHash over up-cased UTF-16LE filename code units.
pub fn compute_exfat_name_hash(utf16_units: &[u16], upcase_map: &[u16]) -> u16 {
    let mut hash = 0u16;
    for &unit in utf16_units {
        let up = upcase_map.get(unit as usize).copied().unwrap_or(unit);
        for b in up.to_le_bytes() {
            hash = hash.rotate_right(1).wrapping_add(u16::from(b));
        }
    }
    hash
}

/// Microsoft exFAT §7.4.1.2 16-bit Directory Entry Set checksum (skipping bytes 2 and 3).
pub fn compute_entry_set_checksum(entry_set: &[u8]) -> u16 {
    let mut sum = 0u16;
    for (idx, &b) in entry_set.iter().enumerate() {
        if idx == 2 || idx == 3 {
            continue;
        }
        sum = sum.rotate_right(1).wrapping_add(u16::from(b));
    }
    sum
}

/// A root-directory file streamed contiguously (`NoFatChain=1`) into an exFAT `GFL_VAULT` volume.
pub struct ExfatRootFile<'a, R: std::io::Read> {
    pub name: &'a str,
    pub size: u64,
    pub reader: &'a mut R,
}

/// Format an exFAT partition and write contiguous root-directory files (supporting > 4 GiB files
/// such as `apt-local.sqfs` and `flatpak-repo.sqfs` with `NoFatChain=1`).
pub fn format_exfat_with_files<W: Write + Seek, R: std::io::Read>(
    dev: &mut W,
    partition_first_lba: u64,
    volume_bytes: u64,
    label: &str,
    seed: &str,
    files: &mut [ExfatRootFile<'_, R>],
) -> Result<(ExfatGeometry, String), UsbError> {
    format_exfat_with_files_progress(
        dev,
        partition_first_lba,
        volume_bytes,
        label,
        seed,
        files,
        &mut |_, _| {},
    )
}

/// Same as [`format_exfat_with_files`] with per-chunk `(file_name, bytes_written_for_file)` progress.
pub fn format_exfat_with_files_progress<W: Write + Seek, R: std::io::Read>(
    dev: &mut W,
    partition_first_lba: u64,
    volume_bytes: u64,
    label: &str,
    seed: &str,
    files: &mut [ExfatRootFile<'_, R>],
    on_chunk: &mut dyn FnMut(&str, u64),
) -> Result<(ExfatGeometry, String), UsbError> {
    let (geo, clean_label) = format_exfat(dev, partition_first_lba, volume_bytes, label, seed)?;
    if files.is_empty() {
        return Ok((geo, clean_label));
    }

    let part_byte_offset = partition_first_lba * SECTOR_BYTES;
    let cluster_bytes = geo.cluster_bytes();
    let upcase_map = decode_upcase_table(OFFICIAL_UPCASE_TABLE);

    let mut seen_names: std::collections::BTreeSet<Vec<u16>> = std::collections::BTreeSet::new();
    let mut next_cluster = geo.root_dir_cluster + 1;
    let max_cluster_exclusive = geo.cluster_count + 2;
    let mut dir_entries: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 1024 * 1024];
    const DOS_TS: u32 = ((2026 - 1980) << 25) | (4 << 21) | (23 << 16);

    for file in files.iter_mut() {
        if file.name.is_empty()
            || file
                .name
                .contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        {
            return Err(UsbError::UnsafePath(format!(
                "invalid exFAT root filename `{}`",
                file.name
            )));
        }
        let utf16: Vec<u16> = file.name.encode_utf16().collect();
        if utf16.is_empty() || utf16.len() > 255 {
            return Err(UsbError::UnsafePath(format!(
                "exFAT filename `{}` length {} out of 1..=255 range",
                file.name,
                utf16.len()
            )));
        }
        let upcased: Vec<u16> = utf16
            .iter()
            .map(|&u| upcase_map.get(u as usize).copied().unwrap_or(u))
            .collect();
        if !seen_names.insert(upcased) {
            return Err(UsbError::UnsafePath(format!(
                "duplicate case-insensitive exFAT root filename `{}`",
                file.name
            )));
        }

        let need_clusters = if file.size == 0 {
            0u32
        } else {
            u32::try_from(file.size.div_ceil(cluster_bytes))
                .map_err(|_| UsbError::Layout("exFAT file cluster count overflow".into()))?
        };
        if u64::from(next_cluster) + u64::from(need_clusters) > u64::from(max_cluster_exclusive) {
            return Err(UsbError::Layout(format!(
                "exFAT partition out of clusters while writing `{}` ({} bytes)",
                file.name, file.size
            )));
        }

        let first_cluster = if file.size == 0 { 0 } else { next_cluster };
        if file.size > 0 {
            dev.seek(SeekFrom::Start(
                part_byte_offset + geo.cluster_byte_offset(first_cluster),
            ))?;
            let mut written = 0u64;
            while written < file.size {
                let want = buf.len().min((file.size - written) as usize);
                let n = file.reader.read(&mut buf[..want])?;
                if n == 0 {
                    return Err(UsbError::Io(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        format!("unexpected EOF writing exFAT file `{}`", file.name),
                    )));
                }
                dev.write_all(&buf[..n])?;
                written += n as u64;
                on_chunk(file.name, n as u64);
            }
            let total_alloc = u64::from(need_clusters) * cluster_bytes;
            let mut pad = total_alloc - file.size;
            let zeros = [0u8; 65536];
            while pad > 0 {
                let n = pad.min(zeros.len() as u64) as usize;
                dev.write_all(&zeros[..n])?;
                pad -= n as u64;
            }
            next_cluster += need_clusters;
        }

        let name_entry_count = utf16.len().div_ceil(15);
        let secondary_count = (1 + name_entry_count) as u8;
        let mut set = vec![0u8; (1 + usize::from(secondary_count)) * 32];

        // Primary 0x85 File Directory Entry
        set[0] = 0x85;
        set[1] = secondary_count;
        set[4..6].copy_from_slice(&0x0020u16.to_le_bytes()); // Archive attribute
        set[8..12].copy_from_slice(&DOS_TS.to_le_bytes());
        set[12..16].copy_from_slice(&DOS_TS.to_le_bytes());
        set[16..20].copy_from_slice(&DOS_TS.to_le_bytes());

        // Stream Extension 0xC0 Entry
        let st = &mut set[32..64];
        st[0] = 0xC0;
        st[1] = if file.size > 0 { 0x03 } else { 0x01 }; // AllocationPossible | NoFatChain
        st[3] = utf16.len() as u8;
        let name_hash = compute_exfat_name_hash(&utf16, &upcase_map);
        st[4..6].copy_from_slice(&name_hash.to_le_bytes());
        st[8..16].copy_from_slice(&file.size.to_le_bytes()); // ValidDataLength
        st[20..24].copy_from_slice(&first_cluster.to_le_bytes());
        st[24..32].copy_from_slice(&file.size.to_le_bytes()); // DataLength

        // File Name 0xC1 Entries (15 UTF-16LE chars per entry)
        for (chunk_idx, chunk) in utf16.chunks(15).enumerate() {
            let base = (2 + chunk_idx) * 32;
            set[base] = 0xC1;
            set[base + 1] = 0x00;
            for (i, &u) in chunk.iter().enumerate() {
                let off = base + 2 + i * 2;
                set[off..off + 2].copy_from_slice(&u.to_le_bytes());
            }
        }

        let set_crc = compute_entry_set_checksum(&set);
        set[2..4].copy_from_slice(&set_crc.to_le_bytes());
        dir_entries.extend_from_slice(&set);
    }

    // Root directory starts with 3 system entries (96 bytes): 0x83 Volume Label, 0x81 Bitmap, 0x82 Upcase.
    if 96 + dir_entries.len() > cluster_bytes as usize {
        return Err(UsbError::Layout(
            "exFAT root directory exceeded single-cluster limit".into(),
        ));
    }

    // Update Allocation Bitmap with all newly allocated contiguous file clusters.
    let total_used_clusters = next_cluster - 2;
    let total_bitmap_alloc_bytes = u64::from(geo.bitmap_clusters) as usize * cluster_bytes as usize;
    let mut bitmap_buf = vec![0u8; total_bitmap_alloc_bytes];
    for bit in 0..total_used_clusters {
        bitmap_buf[(bit / 8) as usize] |= 1u8 << (bit % 8);
    }
    dev.seek(SeekFrom::Start(
        part_byte_offset + geo.cluster_byte_offset(geo.bitmap_first_cluster),
    ))?;
    dev.write_all(&bitmap_buf)?;

    // Append file directory entry sets immediately after the 3 system entries (offset 96).
    dev.seek(SeekFrom::Start(
        part_byte_offset + geo.cluster_byte_offset(geo.root_dir_cluster) + 96,
    ))?;
    dev.write_all(&dir_entries)?;

    // Update `PercentInUse` (byte 112 in Main & Backup Boot Sectors; skipped by boot checksum).
    let pct_in_use = ((u64::from(total_used_clusters) * 100) / u64::from(geo.cluster_count.max(1)))
        .min(100) as u8;
    dev.seek(SeekFrom::Start(part_byte_offset + 112))?;
    dev.write_all(&[pct_in_use])?;
    dev.seek(SeekFrom::Start(part_byte_offset + 12 * SECTOR_BYTES + 112))?;
    dev.write_all(&[pct_in_use])?;
    dev.flush()?;

    Ok((geo, clean_label))
}

/// Read a contiguous root-directory file from an exFAT partition and return its lowercase SHA-256.
/// Strictly validates boot checksum (for 512B..4096B sectors), shift bounds, entry-set checksum,
/// `NoFatChain`, and partition bounds.
pub fn verify_exfat_root_file_sha256<R: std::io::Read + Seek>(
    dev: &mut R,
    part_byte_offset: u64,
    part_byte_len: u64,
    filename: &str,
) -> Result<String, UsbError> {
    verify_exfat_root_file_sha256_cancellable(
        dev,
        part_byte_offset,
        part_byte_len,
        filename,
        None,
        &mut |_| {},
    )
}

/// Same as [`verify_exfat_root_file_sha256`] with cooperative cancellation and streaming progress.
pub fn verify_exfat_root_file_sha256_cancellable<R: std::io::Read + Seek>(
    dev: &mut R,
    part_byte_offset: u64,
    part_byte_len: u64,
    filename: &str,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<String, UsbError> {
    if part_byte_len < 24 * SECTOR_BYTES {
        return Err(UsbError::Layout(
            "exFAT P3 partition too small for boot region".into(),
        ));
    }
    let mut header = [0u8; 512];
    dev.seek(SeekFrom::Start(part_byte_offset))?;
    dev.read_exact(&mut header)?;
    if &header[3..11] != b"EXFAT   " {
        return Err(UsbError::Layout("P3 is not a valid exFAT volume".into()));
    }
    let sector_shift = header[108];
    let spc_shift = header[109];
    if !(9..=12).contains(&sector_shift) || spc_shift > 16 {
        return Err(UsbError::Layout(format!(
            "corrupt exFAT P3 shift parameters (sector_shift={sector_shift}, spc_shift={spc_shift})"
        )));
    }
    let sector_bytes = 1u64 << sector_shift;
    let boot_region_bytes = 12usize
        .checked_mul(sector_bytes as usize)
        .ok_or_else(|| UsbError::Layout("corrupt exFAT P3 boot region size overflow".into()))?;
    if part_byte_len < 24 * sector_bytes {
        return Err(UsbError::Layout(
            "exFAT P3 partition too small for sector-scaled boot region".into(),
        ));
    }
    let mut boot_region = vec![0u8; boot_region_bytes];
    dev.seek(SeekFrom::Start(part_byte_offset))?;
    dev.read_exact(&mut boot_region)?;
    let bs = &boot_region[0..512];
    let checksum_span = 11 * (sector_bytes as usize);
    let expected_crc = compute_boot_checksum(&boot_region[0..checksum_span]);
    let stored_crc = u32::from_le_bytes(
        boot_region[checksum_span..checksum_span + 4]
            .try_into()
            .unwrap(),
    );
    if stored_crc != expected_crc {
        return Err(UsbError::Layout(format!(
            "exFAT P3 boot region checksum mismatch (stored {stored_crc:#010x}, expected {expected_crc:#010x})"
        )));
    }
    let heap_off = u64::from(u32::from_le_bytes(bs[88..92].try_into().unwrap()));
    let cluster_count = u32::from_le_bytes(bs[92..96].try_into().unwrap());
    let root_cluster = u32::from_le_bytes(bs[96..100].try_into().unwrap());
    let spc = 1u64 << spc_shift;
    let cluster_bytes = sector_bytes
        .checked_mul(spc)
        .ok_or_else(|| UsbError::Layout("corrupt exFAT P3 cluster size overflow".into()))?;
    const MAX_EXFAT_CLUSTER_BYTES: u64 = 32 * 1024 * 1024;
    if cluster_bytes == 0 || cluster_bytes > MAX_EXFAT_CLUSTER_BYTES {
        return Err(UsbError::Layout(format!(
            "corrupt exFAT P3 cluster size ({cluster_bytes} bytes)"
        )));
    }
    let max_cluster_excl = u64::from(cluster_count).saturating_add(2);
    let cluster_rel_off = |c: u32| -> Result<u64, UsbError> {
        if c < 2 || u64::from(c) >= max_cluster_excl {
            return Err(UsbError::Layout(format!(
                "corrupt exFAT P3 cluster index {c} out of range 2..{max_cluster_excl}"
            )));
        }
        let sec = heap_off
            .checked_add(u64::from(c - 2).checked_mul(spc).ok_or_else(|| {
                UsbError::Layout("corrupt exFAT P3 cluster sector overflow".into())
            })?)
            .ok_or_else(|| UsbError::Layout("corrupt exFAT P3 heap offset overflow".into()))?;
        sec.checked_mul(sector_bytes)
            .ok_or_else(|| UsbError::Layout("corrupt exFAT P3 byte offset overflow".into()))
    };

    let root_rel = cluster_rel_off(root_cluster)?;
    if root_rel
        .checked_add(cluster_bytes)
        .is_none_or(|end| end > part_byte_len)
    {
        return Err(UsbError::Layout(
            "corrupt exFAT P3 root directory extends past partition end".into(),
        ));
    }

    let mut root_buf = vec![0u8; cluster_bytes as usize];
    dev.seek(SeekFrom::Start(part_byte_offset + root_rel))?;
    dev.read_exact(&mut root_buf)?;

    let mut idx = 0usize;
    while idx + 32 <= root_buf.len() {
        let etype = root_buf[idx];
        if etype == 0x00 {
            break;
        }
        if etype == 0x85 {
            let sec_count = usize::from(root_buf[idx + 1]);
            let set_len = (1 + sec_count) * 32;
            if sec_count >= 2 && idx + set_len <= root_buf.len() && root_buf[idx + 32] == 0xC0 {
                let set_slice = &root_buf[idx..idx + set_len];
                let stored_set_crc = u16::from_le_bytes([set_slice[2], set_slice[3]]);
                let computed_set_crc = compute_entry_set_checksum(set_slice);
                let st = &root_buf[idx + 32..idx + 64];
                let flags = st[1];
                let name_len = usize::from(st[3]);
                let valid_len = u64::from_le_bytes(st[8..16].try_into().unwrap());
                let first_cluster = u32::from_le_bytes(st[20..24].try_into().unwrap());
                let data_len = u64::from_le_bytes(st[24..32].try_into().unwrap());
                let mut units = Vec::with_capacity(name_len);
                for n_idx in 0..(sec_count - 1) {
                    let base = idx + (2 + n_idx) * 32;
                    if root_buf[base] != 0xC1 {
                        break;
                    }
                    for ch in 0..15 {
                        if units.len() >= name_len {
                            break;
                        }
                        let off = base + 2 + ch * 2;
                        units.push(u16::from_le_bytes([root_buf[off], root_buf[off + 1]]));
                    }
                }
                let entry_name = String::from_utf16_lossy(&units);
                if entry_name.eq_ignore_ascii_case(filename) {
                    if stored_set_crc != computed_set_crc {
                        return Err(UsbError::Layout(format!(
                            "exFAT P3 entry-set checksum mismatch for `{filename}`"
                        )));
                    }
                    if valid_len != data_len {
                        return Err(UsbError::Layout(format!(
                            "exFAT P3 ValidDataLength ({valid_len}) != DataLength ({data_len}) for `{filename}`"
                        )));
                    }
                    let mut hasher = Sha256::new();
                    if data_len > 0 {
                        if (flags & 0x02) == 0 {
                            return Err(UsbError::Layout(format!(
                                "exFAT P3 file `{filename}` is not contiguous (NoFatChain=0)"
                            )));
                        }
                        let file_rel = cluster_rel_off(first_cluster)?;
                        if file_rel
                            .checked_add(data_len)
                            .is_none_or(|end| end > part_byte_len)
                        {
                            return Err(UsbError::Layout(format!(
                                "exFAT P3 file `{filename}` extends past partition bounds"
                            )));
                        }
                        dev.seek(SeekFrom::Start(part_byte_offset + file_rel))?;
                        let mut rem = data_len;
                        let mut done = 0u64;
                        let mut buf = vec![0u8; 256 * 1024];
                        let label = format!("Verifying GFL_VAULT/{filename}");
                        while rem > 0 {
                            if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
                            {
                                return Err(UsbError::Cancelled);
                            }
                            let want = buf.len().min(rem as usize);
                            dev.read_exact(&mut buf[..want])?;
                            hasher.update(&buf[..want]);
                            rem -= want as u64;
                            done += want as u64;
                            progress(WriteProgress {
                                bytes_done: done,
                                bytes_total: data_len,
                                current: label.clone(),
                            });
                        }
                    }
                    return Ok(hex::encode(hasher.finalize()));
                }
            }
            idx += set_len;
        } else {
            idx += 32;
        }
    }
    Err(UsbError::Layout(format!(
        "exFAT P3 verification failed: missing file `{filename}`"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_upcase_table_matches_ms_rev1_spec_and_decodes_to_65536_entries() {
        let raw = build_compressed_upcase_table();
        assert_eq!(
            raw.len(),
            5836,
            "official MS exFAT Rev 1.00 table is 5,836B"
        );
        assert_eq!(
            compute_upcase_checksum(&raw),
            OFFICIAL_UPCASE_CHECKSUM,
            "official MS exFAT Rev 1.00 up-case checksum must be 0xE619D30D"
        );

        // Decode with the exact Linux `fs/exfat/nls.c` state machine!
        let mut decoded = Vec::with_capacity(0x1_0000);
        let mut i = 0usize;
        while i < raw.len() && decoded.len() < 0x1_0000 {
            let word = u16::from_le_bytes([raw[i], raw[i + 1]]);
            i += 2;
            if word == 0xFFFF && i + 1 < raw.len() {
                let run_len = u16::from_le_bytes([raw[i], raw[i + 1]]) as usize;
                i += 2;
                let base = decoded.len();
                for offset in 0..run_len {
                    decoded.push((base + offset) as u16);
                }
            } else {
                decoded.push(word);
            }
        }
        assert_eq!(i, raw.len(), "up-case table must have zero trailing bytes");
        assert_eq!(decoded.len(), 0x1_0000);
        assert_eq!(decoded[b'a' as usize], u16::from(b'A'));
        assert_eq!(decoded[b'z' as usize], u16::from(b'Z'));
        assert_eq!(decoded[b'A' as usize], u16::from(b'A'));
        assert_eq!(decoded[0x00E9], 0x00C9); // 'é' -> 'É'
        assert_eq!(decoded[0xFFFF], 0xFFFF);
    }

    #[test]
    fn format_exfat_with_files_writes_valid_directory_sets_and_contiguous_payload() {
        let vol_bytes = 64 * 1024 * 1024u64;
        let mut img = std::io::Cursor::new(vec![0u8; vol_bytes as usize]);
        let f1_bytes = b"{\"schema_version\":2}".to_vec();
        let f2_bytes = vec![0x5Au8; 100_000]; // spans > 3 clusters at 32 KiB
        let mut r1 = std::io::Cursor::new(f1_bytes.as_slice());
        let mut r2 = std::io::Cursor::new(f2_bytes.as_slice());
        let mut files = [
            ExfatRootFile {
                name: "gfl-cache-manifest.json",
                size: f1_bytes.len() as u64,
                reader: &mut r1,
            },
            ExfatRootFile {
                name: "apt-local.sqfs",
                size: f2_bytes.len() as u64,
                reader: &mut r2,
            },
        ];
        let (geo, label) =
            format_exfat_with_files(&mut img, 0, vol_bytes, "GFL_VAULT", "seed", &mut files)
                .unwrap();
        assert_eq!(label, "GFL_VAULT");

        let buf = img.into_inner();
        let root_off = geo.cluster_byte_offset(geo.root_dir_cluster) as usize;
        // Entry 3 (offset 96): primary 0x85 for gfl-cache-manifest.json (23 chars -> 2 name entries -> secondary_count = 3)
        assert_eq!(buf[root_off + 96], 0x85);
        assert_eq!(buf[root_off + 97], 3);
        let set1 = &buf[root_off + 96..root_off + 96 + 4 * 32];
        let stored_crc1 = u16::from_le_bytes([set1[2], set1[3]]);
        assert_eq!(stored_crc1, compute_entry_set_checksum(set1));
        let f1_cluster = u32::from_le_bytes(set1[32 + 20..32 + 24].try_into().unwrap());
        assert_eq!(f1_cluster, geo.root_dir_cluster + 1);
        let f1_off = geo.cluster_byte_offset(f1_cluster) as usize;
        assert_eq!(&buf[f1_off..f1_off + f1_bytes.len()], f1_bytes.as_slice());

        // Entry set 2 starts immediately after set 1 (offset 96 + 128 = 224)
        let set2 = &buf[root_off + 224..root_off + 224 + 3 * 32];
        assert_eq!(set2[0], 0x85);
        assert_eq!(set2[1], 2); // 14 chars -> 1 name entry -> secondary_count = 2
        let stored_crc2 = u16::from_le_bytes([set2[2], set2[3]]);
        assert_eq!(stored_crc2, compute_entry_set_checksum(set2));
        let f2_cluster = u32::from_le_bytes(set2[32 + 20..32 + 24].try_into().unwrap());
        let f2_off = geo.cluster_byte_offset(f2_cluster) as usize;
        assert_eq!(&buf[f2_off..f2_off + f2_bytes.len()], f2_bytes.as_slice());
    }

    #[test]
    fn sanitize_exfat_label_enforces_utf16_unit_budget_without_splitting_surrogates() {
        // 6 emojis = 12 UTF-16 code units -> must keep 5 emojis (10 UTF-16 code units), never 11.
        let emojis = sanitize_exfat_label("🐧🐧🐧🐧🐧🐧");
        assert_eq!(emojis.encode_utf16().count(), 10);
        assert_eq!(emojis, "🐧🐧🐧🐧🐧");

        // 10 ASCII chars + 1 emoji (2 UTF-16 units) -> 10 ASCII chars (fits <= 11).
        let mixed = sanitize_exfat_label("1234567890🐧");
        assert_eq!(mixed, "1234567890");
        assert!(mixed.encode_utf16().count() <= MAX_VOLUME_LABEL_CHARS);
    }

    #[test]
    fn exfat_geometry_scales_cleanly_from_64gib_to_2tib() {
        let upcase = build_compressed_upcase_table();
        let g64 = ExfatGeometry::for_size(2048, 64 * 1024 * 1024 * 1024, upcase.len()).unwrap();
        assert_eq!(g64.sectors_per_cluster, 256); // 128 KiB clusters
        assert_eq!(g64.bitmap_clusters, 1);
        assert_eq!(g64.upcase_clusters, 1);
        assert_eq!(g64.root_dir_cluster, 4);
        assert!(
            u64::from(g64.cluster_heap_offset)
                + u64::from(g64.cluster_count) * u64::from(g64.sectors_per_cluster)
                <= g64.total_sectors
        );

        let g2t =
            ExfatGeometry::for_size(2048, 2 * 1024 * 1024 * 1024 * 1024, upcase.len()).unwrap();
        assert_eq!(g2t.sectors_per_cluster, 1024); // 512 KiB clusters
        assert!(u64::from(g2t.cluster_count + 2) * 4 <= u64::from(g2t.fat_length) * SECTOR_BYTES);

        // Regression test for exact MiB-aligned & arbitrary boundary sizes where lowering
        // `est_clusters` crosses an `spc` alignment boundary (`(ClusterCount + 2) * 4 <= FatLength * 512`).
        let mib = 1024 * 1024u64;
        for &sz in &[
            32_516 * mib,
            34_817 * mib,
            67_586 * mib,
            100_355 * mib,
            66_573_959_168u64,
        ] {
            let g = ExfatGeometry::for_size(2048, sz, upcase.len()).unwrap();
            assert!(
                u64::from(g.cluster_count + 2) * 4 <= u64::from(g.fat_length) * SECTOR_BYTES,
                "FAT undersized for volume_bytes={sz}: clusters={}, fat_length={}",
                g.cluster_count,
                g.fat_length
            );
            assert!(
                u64::from(g.cluster_heap_offset)
                    + u64::from(g.cluster_count) * u64::from(g.sectors_per_cluster)
                    <= g.total_sectors
            );
        }
    }

    #[test]
    fn exfat_verifier_rejects_corrupt_boot_or_oob_clusters_and_formatter_rejects_duplicate_names() {
        let vol_bytes = 64 * 1024 * 1024u64;
        let mut img = std::io::Cursor::new(vec![0u8; vol_bytes as usize]);
        let mut r1 = std::io::Cursor::new(&b"a"[..]);
        let mut r2 = std::io::Cursor::new(&b"b"[..]);
        let mut dup_files = [
            ExfatRootFile {
                name: "apt-local.sqfs",
                size: 1,
                reader: &mut r1,
            },
            ExfatRootFile {
                name: "APT-LOCAL.SQFS",
                size: 1,
                reader: &mut r2,
            },
        ];
        assert!(
            format_exfat_with_files(&mut img, 0, vol_bytes, "GFL_VAULT", "s", &mut dup_files)
                .is_err(),
            "case-insensitive duplicate filenames must be rejected"
        );

        let data = b"hello-exfat-verified";
        let mut r3 = std::io::Cursor::new(data.as_slice());
        let mut ok_files = [ExfatRootFile {
            name: "apt-local.sqfs",
            size: data.len() as u64,
            reader: &mut r3,
        }];
        let _ = format_exfat_with_files(&mut img, 0, vol_bytes, "GFL_VAULT", "s", &mut ok_files)
            .unwrap();
        let sha = verify_exfat_root_file_sha256(&mut img, 0, vol_bytes, "apt-local.sqfs").unwrap();
        assert_eq!(sha, hex::encode(Sha256::digest(data)));

        // Corrupting sector_shift or boot checksum must return Err cleanly (never panic/OOM).
        let mut raw = img.into_inner();
        raw[109] = 99; // invalid spc_shift
        let mut corrupt_cur = std::io::Cursor::new(raw);
        assert!(
            verify_exfat_root_file_sha256(&mut corrupt_cur, 0, vol_bytes, "apt-local.sqfs")
                .is_err()
        );
    }
}
