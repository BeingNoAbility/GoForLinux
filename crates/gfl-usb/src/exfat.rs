//! Pure-Rust Microsoft exFAT formatter for full-capacity USB drive restoration (`> 32,000 MiB`).
//!
//! Implements the official Microsoft exFAT specification (Revision 1.00) with zero external
//! `mkfs.exfat` / `newfs_exfat` binary dependencies so GoForLinux can restore 64 GB – 2 TB+ USB
//! drives identically across Linux, macOS, and user-space disk image tests.

use std::io::{Seek, SeekFrom, Write};

use sha2::{Digest, Sha256};

use crate::UsbError;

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
                let fat_secs_u32 = u32::try_from(fat_secs)
                    .map_err(|_| UsbError::Layout("exFAT FAT length exceeds u32".into()))?;
                let heap_u32 = u32::try_from(heap_aligned)
                    .map_err(|_| UsbError::Layout("exFAT ClusterHeapOffset exceeds u32".into()))?;
                let clusters_u32 = u32::try_from(actual_clusters)
                    .map_err(|_| UsbError::Layout("exFAT ClusterCount exceeds u32".into()))?;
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
/// 32-bit right-rotate-by-1 checksum over Sectors 0..=10 (`5,632` bytes), skipping
/// `VolumeFlags` (`106`, `107`) and `PercentInUse` (`112`).
pub fn compute_boot_checksum(sectors_0_to_10: &[u8]) -> u32 {
    debug_assert_eq!(sectors_0_to_10.len(), 11 * 512);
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

fn bmp_upcase(cp: u16) -> u16 {
    let Some(ch) = char::from_u32(u32::from(cp)) else {
        return cp;
    };
    let mut upper = ch.to_uppercase();
    let Some(first) = upper.next() else {
        return cp;
    };
    // exFAT maps strictly 1-to-1 within the Basic Multilingual Plane (`<= 0xFFFF`).
    if upper.next().is_none() && (first as u32) <= 0xFFFF {
        first as u16
    } else {
        cp
    }
}

/// Build a Microsoft exFAT compressed Up-case Table covering all `0x0000..=0xFFFF` UTF-16 BMP
/// code units using the standard `0xFFFF, run_len` identity-run compression format accepted by
/// Windows `exfat.sys`, Linux `fs/exfat/nls.c`, and macOS `exfat`.
pub fn build_compressed_upcase_table() -> Vec<u8> {
    let mut u16s = Vec::with_capacity(3072);
    let mut cp: u32 = 0;
    while cp <= 0xFFFF {
        let mapped = bmp_upcase(cp as u16);
        if mapped == cp as u16 {
            let run_start = cp;
            while cp <= 0xFFFF && bmp_upcase(cp as u16) == cp as u16 {
                cp += 1;
            }
            let run_len = (cp - run_start) as u16;
            // `0xFFFF` itself is an identity noncharacter, so always compress any run that
            // reaches `0xFFFF` (as well as runs >= 3 units where RLE saves space).
            if run_len >= 3 || cp > 0xFFFF {
                u16s.push(0xFFFF);
                u16s.push(run_len);
            } else {
                for ident in run_start..cp {
                    u16s.push(ident as u16);
                }
            }
        } else {
            u16s.push(mapped);
            cp += 1;
        }
    }

    let mut bytes = Vec::with_capacity(u16s.len() * 2);
    for word in u16s {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// Sanitize a volume label for exFAT (`<= 11` UTF-16 code units, disallowing control chars and
/// FAT/exFAT reserved punctuation `:*?"<>|\/`).
pub fn sanitize_exfat_label(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|&c| (c as u32) > 0x1F && !":*?\"<>|\\/".contains(c))
        .take(MAX_VOLUME_LABEL_CHARS)
        .collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_upcase_table_decodes_to_exact_65536_bmp_entries() {
        let raw = build_compressed_upcase_table();
        assert!(
            raw.len() < 8192,
            "compressed exFAT up-case table should fit comfortably under 8 KiB, got {}B",
            raw.len()
        );
        assert_eq!(raw.len() % 2, 0);

        // Decode with the exact Linux `fs/exfat/nls.c` state machine!
        let mut decoded = Vec::with_capacity(0x1_0000);
        let mut i = 0usize;
        while i < raw.len() && decoded.len() < 0x1_0000 {
            let word = u16::from_le_bytes([raw[i], raw[i + 1]]);
            i += 2;
            if word == 0xFFFF {
                assert!(
                    i + 1 < raw.len(),
                    "truncated 0xFFFF RLE run in up-case table"
                );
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
    }
}
