//! Pure-Rust full-capacity USB drive restoration (`FAT32` <= 32,000 MiB, Microsoft `exFAT` > 32,000 MiB).

use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::exfat::{format_exfat, sanitize_exfat_label};
use crate::fat32::Fat32Builder;
use crate::target::AlignedSectorDevice;
use crate::{CancellableDevice, DUAL_ESP_BYTES, UsbError, gpt};

/// Threshold (`32,000 MiB`) up to which [`restore_usb_device`] formats a single `FAT32` partition;
/// drives larger than `32,000 MiB` are formatted as a single full-capacity `exFAT` partition.
pub const MAX_RESTORE_FAT32_BYTES: u64 = 32_000 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreReport {
    /// `"fat32"` (`<= 32,000 MiB`) or `"exfat"` (`> 32,000 MiB`).
    pub filesystem: &'static str,
    pub volume_label: String,
    pub partition_first_lba: u64,
    pub partition_bytes: u64,
}

fn sanitize_fat32_restore_label(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .map(|c| c.to_ascii_uppercase())
        .take(11)
        .collect();
    if cleaned.is_empty() {
        "USB_DRIVE".to_string()
    } else {
        cleaned
    }
}

/// Reclaim 100% of a physical USB drive or disk image as a single clean GPT Basic Data partition:
/// - `FAT32` when `device_bytes <= 32,000 MiB` ([`MAX_RESTORE_FAT32_BYTES`])
/// - Pure-Rust Microsoft `exFAT` when `device_bytes > 32,000 MiB`
///
/// Also scrubs stale `DualEspIso9660` (`96 MiB` Partition 1 + ISO 9660 PVD at `97 MiB` + `32 KiB`)
/// filesystem signatures so `blkid` / `udevd` / Finder / Windows Mount Manager never see ghost
/// dual-partition superblocks.
pub fn restore_usb_device<D: Read + Write + Seek>(
    dev: D,
    device_bytes: u64,
    sector_align: usize,
    label: &str,
) -> Result<RestoreReport, UsbError> {
    restore_usb_device_cancellable(dev, device_bytes, sector_align, label, None)
}

/// Same as [`restore_usb_device`] with cooperative cancellation checked at every device I/O boundary.
pub fn restore_usb_device_cancellable<D: Read + Write + Seek>(
    dev: D,
    device_bytes: u64,
    sector_align: usize,
    label: &str,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<RestoreReport, UsbError> {
    if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(UsbError::Cancelled);
    }
    let cancel_check = cancel.clone();
    restore_usb_device_inner(
        CancellableDevice { inner: dev, cancel },
        device_bytes,
        sector_align,
        label,
    )
    .map_err(|e| {
        if cancel_check
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
        {
            UsbError::Cancelled
        } else {
            e
        }
    })
}

fn restore_usb_device_inner<D: Read + Write + Seek>(
    dev: D,
    device_bytes: u64,
    sector_align: usize,
    label: &str,
) -> Result<RestoreReport, UsbError> {
    let align = sector_align.max(512);
    if !align.is_power_of_two() {
        return Err(UsbError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("sector_align ({sector_align}) must be a power of two"),
        )));
    }
    let usable_bytes = (device_bytes / gpt::LBA) * gpt::LBA;
    let mib = 1024 * 1024u64;
    if usable_bytes < 64 * mib {
        return Err(UsbError::Layout(format!(
            "device size ({usable_bytes} bytes) is too small to restore"
        )));
    }

    let use_exfat = usable_bytes > MAX_RESTORE_FAT32_BYTES;
    let clean_label = if use_exfat {
        sanitize_exfat_label(label)
    } else {
        sanitize_fat32_restore_label(label)
    };

    let mut aligned = AlignedSectorDevice::new(dev, usable_bytes, align)?;
    let total_lbas = usable_bytes / gpt::LBA;
    let part = gpt::single_partition(total_lbas, gpt::BASIC_DATA, &clean_label);
    let seed = format!("gfl-restore:{clean_label}:{usable_bytes}");

    // Clear LBA 34..2048 gap (between primary GPT entry array and Partition 1) so stale hybrid
    // ISO9660 / MBR bootloaders at 32 KiB (LBA 64) are completely erased.
    let pre_part_start = 34 * gpt::LBA;
    let pre_part_end = part.first_lba * gpt::LBA;
    if pre_part_end > pre_part_start {
        let zeros = vec![0u8; (pre_part_end - pre_part_start) as usize];
        aligned.seek(SeekFrom::Start(pre_part_start))?;
        aligned.write_all(&zeros)?;
    }

    // Scrub potential prior `DualEspIso9660` Partition 2 ISO 9660 descriptors (`1 MiB + 96 MiB`).
    let dual_p2_offset = mib + DUAL_ESP_BYTES;
    let wipe_span = 128 * 1024u64;
    if usable_bytes >= dual_p2_offset + wipe_span + mib {
        let zeros = vec![0u8; wipe_span as usize];
        aligned.seek(SeekFrom::Start(dual_p2_offset))?;
        aligned.write_all(&zeros)?;
    }

    gpt::write_gpt(&mut aligned, total_lbas, std::slice::from_ref(&part), &seed)?;

    let part_start_bytes = part.first_lba * gpt::LBA;
    let part_bytes = (part.last_lba - part.first_lba + 1) * gpt::LBA;

    let filesystem = if use_exfat {
        let (_, lbl) = format_exfat(
            &mut aligned,
            part.first_lba,
            part_bytes,
            &clean_label,
            &seed,
        )?;
        debug_assert_eq!(lbl, clean_label);
        "exfat"
    } else {
        let builder = Fat32Builder::new(
            &mut aligned,
            part_start_bytes,
            part_bytes,
            &clean_label,
            &seed,
        )?;
        builder.finish()?;
        "fat32"
    };

    aligned.flush()?;
    Ok(RestoreReport {
        filesystem,
        volume_label: clean_label,
        partition_first_lba: part.first_lba,
        partition_bytes: part_bytes,
    })
}
