//! Disk sector geometry, dual-boot unallocated gap computation, and FAT32/exFAT volume label helpers.

use crate::PlatformError;

/// Maximum FAT32 partition size (`32,000 MiB`) used as the threshold between FAT32 and exFAT
/// during full-capacity USB restoration (keeps wide Windows compatibility).
pub const WINDOWS_FAT32_CAP_MIB: u64 = 32_000;

/// Minimum free unallocated internal disk extent (`30 GiB`) for safe dual-boot installation
/// (or dynamic `max(30 GiB, 25 GiB + ceil(2.2 × vault_bytes))` when offline vaults are staged).
pub const MIN_DUALBOOT_UNALLOCATED_BYTES: u64 = 30 * 1024 * 1024 * 1024;

/// EFI System Partition (ESP) free-space warning threshold (`40 MiB`).
pub const ESP_WARN_FREE_BYTES: u64 = 40 * 1024 * 1024;
/// EFI System Partition (ESP) free-space critical blocker threshold (`30 MiB`).
pub const ESP_BLOCK_FREE_BYTES: u64 = 30 * 1024 * 1024;

/// Dynamic dual-boot unallocated space requirement:
/// `max(30 GiB, 25 GiB + ceil(2.2 × vault_bytes))` so target NVMe always fits Ubuntu 26.04 LTS
/// plus copied `GFL_VAULT` `.sqfs` staging images and expanded Flatpak/APT installations.
pub fn required_dualboot_free_bytes(vault_bytes: u64) -> u64 {
    const GIB: u64 = 1024 * 1024 * 1024;
    let base = 25 * GIB;
    let vault_overhead = (u128::from(vault_bytes) * 22).div_ceil(10) as u64;
    (30 * GIB).max(base.saturating_add(vault_overhead))
}

/// Maximum trusted physical sector alignment (1 MiB) accepted from USB storage bridge descriptors.
pub const MAX_SECTOR_ALIGN_BYTES: usize = 1024 * 1024;

/// Required logical LBA size (`512` bytes) for GoForLinux's pure-Rust GPT, FAT32, and exFAT writers.
pub const REQUIRED_LOGICAL_SECTOR_BYTES: usize = 512;

/// Fail-closed guard rejecting unknown (`0`) or native 4Kn (`!= 512`) logical sector sizes
/// before any raw sector write, restore, or partition table wipe can corrupt LBA geometry.
pub fn ensure_512b_logical_sector(
    disk_id: &str,
    logical_sector_bytes: usize,
) -> Result<(), PlatformError> {
    if logical_sector_bytes == 0 {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk_id.to_string(),
            reason: "could not determine logical sector size (reported 0); failing closed to protect LBA geometry".into(),
        });
    }
    if logical_sector_bytes != REQUIRED_LOGICAL_SECTOR_BYTES {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk_id.to_string(),
            reason: format!(
                "drive reports {logical_sector_bytes}-byte native logical sectors (4Kn); GoForLinux UEFI GPT/FAT32 images require 512-byte logical sector (512n/512e) USB drives"
            ),
        });
    }
    Ok(())
}

/// Clamp a raw physical/logical sector alignment value reported by a USB bridge descriptor into
/// a safe power of two in `4096..=1_048_576` (`4 KiB..=1 MiB`).
pub fn clamp_sector_alignment(raw_align: usize) -> usize {
    if raw_align == 0 || raw_align > MAX_SECTOR_ALIGN_BYTES {
        4096
    } else {
        raw_align
            .max(4096)
            .next_power_of_two()
            .min(MAX_SECTOR_ALIGN_BYTES)
    }
}

/// Compute the largest contiguous unallocated byte gap inside `[usable_start, usable_end]` given
/// a list of `(start_offset, length)` occupied partition extents.
pub fn compute_largest_unallocated_extent(
    usable_start: u64,
    usable_end: u64,
    occupied_extents: &[(u64, u64)],
) -> u64 {
    if usable_end <= usable_start {
        return 0;
    }
    let mut spans: Vec<(u64, u64)> = occupied_extents
        .iter()
        .filter_map(|&(start, len)| {
            if len == 0 {
                return None;
            }
            let end = start.saturating_add(len);
            let clamped_start = start.max(usable_start);
            let clamped_end = end.min(usable_end);
            (clamped_end > clamped_start).then_some((clamped_start, clamped_end))
        })
        .collect();
    if spans.is_empty() {
        return usable_end - usable_start;
    }
    spans.sort_unstable_by_key(|s| (s.0, s.1));

    let mut max_gap = spans[0].0.saturating_sub(usable_start);
    let mut cursor = spans[0].1;
    for &(s, e) in &spans[1..] {
        if s > cursor {
            max_gap = max_gap.max(s - cursor);
            cursor = e;
        } else if e > cursor {
            cursor = e;
        }
    }
    if usable_end > cursor {
        max_gap = max_gap.max(usable_end - cursor);
    }
    max_gap
}

/// Sanitize a FAT32/exFAT volume label to at most 11 uppercase ASCII characters (`A-Z0-9_-`),
/// returning `fallback` when `label` contains non-ASCII characters or yields no valid characters.
pub fn sanitize_volume_label_or(label: &str, fallback: &str) -> String {
    let clean_ascii = |s: &str| -> String {
        if !s.is_ascii() {
            return String::new();
        }
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(11)
            .collect::<String>()
            .to_ascii_uppercase()
    };
    let clean = clean_ascii(label);
    if !clean.is_empty() {
        return clean;
    }
    let clean_fb = clean_ascii(fallback);
    if clean_fb.is_empty() {
        "GOFORLINUX".to_string()
    } else {
        clean_fb
    }
}

/// Sanitize a FAT32/exFAT volume label to at most 11 uppercase ASCII characters (`A-Z0-9_-`).
pub fn sanitize_volume_label(label: &str) -> String {
    sanitize_volume_label_or(label, "GOFORLINUX")
}
