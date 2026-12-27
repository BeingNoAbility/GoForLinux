//! # gfl-usb
//!
//! Pure-Rust GPT 3-Partition UEFI USB builder, Tier-2 Raw ISO Pass-Through writer, VM seed ISO
//! exporter, and full-capacity FAT32/exFAT USB drive restoration.
//!
//! ## Wave-0-Proven GPT 3-Partition Layout (Secure Boot + Zero ISO Modification)
//! - **`P1` (`96 MiB`, `EF00` EFI System, FAT32 label `CIDATA`)**:
//!   Paired Canonical `shimx64.efi.dualsigned` + `mmx64.efi` + `grubx64.efi.signed`,
//!   `/EFI/ubuntu/grub.cfg`, `user-data`, `meta-data`, `gfl/payload/*`, `gfl/flash-manifest.json`.
//!   Hidden from Windows Explorer (zero "Format disk" popup).
//! - **`P2` (`LINUX_FILESYSTEM_DATA`, `iso_size.next_multiple_of(1 MiB)`)**:
//!   100% byte-for-byte **untouched raw official Ubuntu 26.04 LTS ISO** streamed directly from disk.
//!   Hidden from Windows Explorer.
//! - **`P3` (`BASIC_DATA`, remaining drive capacity >= `64 MiB`, label `GFL_VAULT`)**:
//!   Offline package vault (FAT32 when offline cache directory is staged in Wave 1; pure-Rust
//!   Microsoft `exFAT` when no offline cache is staged, or for SquashFS vaults in Wave 2).

pub mod exfat;
pub mod exporters;
pub mod fake_capacity;
pub mod fat32;
pub mod gpt;
pub mod iso;
pub mod l2g;
pub mod offline_stage;
pub mod restore;
pub mod target;
pub mod verify;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gfl_schema::{GeneratedPayload, SEED_VOLUME_LABEL, VAULT_VOLUME_LABEL};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub use exfat::{
    ExfatGeometry, ExfatRootFile, format_exfat, format_exfat_with_files,
    format_exfat_with_files_progress, sanitize_exfat_label,
};
pub use exporters::export_vm_seed_iso;
pub use fake_capacity::probe_fake_capacity_tail_lba;
pub use fat32::{Fat32Builder, Fat32Geometry};
pub use iso::{IsoAnalysis, IsoEntry, analyze};
pub use l2g::{L2G_MIN_P3_BYTES, L2gPlanParams, plan_gpt4_l2g_partitions, preflight_gpt4_l2g_iso};
pub use offline_stage::offline_cache_partition_bytes;
pub use restore::{
    MAX_RESTORE_FAT32_BYTES, RestoreReport, restore_usb_device, restore_usb_device_cancellable,
};
pub use target::{AlignedSectorDevice, DirTarget, PartitionSlice, TargetFs};
pub use verify::{
    FlashDigestManifest, UsbVerifyReport, sha256_reader_with_progress,
    sha256_reader_with_progress_cancellable, verify_raw_iso_device,
    verify_raw_iso_device_cancellable, verify_usb_image, verify_usb_image_aligned,
    verify_usb_image_aligned_cancellable,
};

use offline_stage::{
    OfflineCachePartitionSpec, collect_offline_cache_entries, open_regular_file_nofollow,
    populate_offline_cache_partition,
};
use verify::Sha256TeeReader;

/// Label of Partition 1 (`96 MiB` FAT32 `EF00` seed/boot volume): `CIDATA`.
pub const SEED_ESP_LABEL: &str = SEED_VOLUME_LABEL;
/// Label of Partition 3 (`GFL_VAULT` offline vault / spare storage partition).
pub const OFFLINE_CACHE_LABEL: &str = VAULT_VOLUME_LABEL;
/// Relative path of the embedded cryptographic post-flash verification manifest on `P1`.
pub const FLASH_MANIFEST_PATH: &str = "gfl/flash-manifest.json";
/// Byte size of Partition 1 (`96 MiB` >= 65,525 clusters @ 1 sector/cluster: valid FAT32!).
pub const DUAL_ESP_BYTES: u64 = 96 * 1024 * 1024;
/// Minimum byte size of Partition 3 (`64 MiB` for empty exFAT; `96 MiB+` for FAT32 offline cache).
pub const MIN_VAULT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsbLayout {
    /// GPT 3-Partition: `P1 (96 MiB EF00 FAT32 CIDATA)` + `P2 (Raw ISO)` + `P3 (GFL_VAULT)`.
    Gpt3Partition,
    /// GPT 4-Partition Linux To Go: `P1 (512 MiB EF00 CIDATA)` + `P2 (Raw ISO Rescue)` +
    /// `P3 (exFAT GFL_VAULT Share)` + `P4 (Unformatted ext4 Portable Root)`.
    Gpt4LinuxToGo,
    /// Tier-2 raw byte-for-byte ISO pass-through written directly to LBA 0.
    RawIsoPassThrough,
}

mod serde_b64_bytes {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let b64 = String::deserialize(d)?;
        STANDARD.decode(&b64).map_err(serde::de::Error::custom)
    }
}

/// Paired same-repo Canonical UEFI Secure Boot binaries (`shim-signed` + `grub-efi-amd64-signed`)
/// placed onto `P1 (/EFI/BOOT/*)` so GRUB loads `/EFI/ubuntu/grub.cfg` cleanly under Secure Boot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EfiBootBinaries {
    #[serde(with = "serde_b64_bytes")]
    pub shim_x64: Vec<u8>,
    #[serde(with = "serde_b64_bytes")]
    pub mm_x64: Vec<u8>,
    #[serde(with = "serde_b64_bytes")]
    pub grub_x64: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct UsbWriteOptions {
    /// Paired same-repo Ubuntu 26.04 APT `shim-signed` + `grub-efi-amd64-signed` binaries.
    /// When `None`, falls back to extracting `/EFI/BOOT/*` from the ISO (for unit tests).
    pub efi_binaries: Option<EfiBootBinaries>,
    /// Optional host directory containing pre-downloaded offline packages / Flatpak OSTree deltas
    /// to write onto `P3 (GFL_VAULT)`.
    pub offline_cache_dir: Option<PathBuf>,
    /// Optional cooperative cancellation flag polled on every sector-aligned device I/O boundary.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Test/virtual-image override for the `64 GiB` physical disk floor in [`UsbLayout::Gpt4LinuxToGo`].
    pub l2g_min_disk_bytes_override: Option<u64>,
    /// Explicit disk size used by [`build_virtual_usb_with_options`] for Linux To Go virtual disks.
    pub l2g_virtual_disk_bytes: Option<u64>,
}

#[derive(Debug, Error)]
pub enum UsbError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not a usable ISO image: {0}")]
    NotAnIso(String),
    #[error("unsupported layout: {0}")]
    Layout(String),
    #[error("unsafe path in payload: {0}")]
    UnsafePath(String),
    #[error("USB write cancelled by user")]
    Cancelled,
}

pub(crate) struct CancellableDevice<D> {
    pub(crate) inner: D,
    pub(crate) cancel: Option<Arc<AtomicBool>>,
}

impl<D> CancellableDevice<D> {
    fn check(&self) -> std::io::Result<()> {
        if self
            .cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
        {
            return Err(std::io::Error::other("USB write cancelled by user"));
        }
        Ok(())
    }
}

impl<D: Read> Read for CancellableDevice<D> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.check()?;
        self.inner.read(buf)
    }
}

impl<D: Write> Write for CancellableDevice<D> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.check()?;
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.check()?;
        self.inner.flush()
    }
}

impl<D: Seek> Seek for CancellableDevice<D> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.check()?;
        self.inner.seek(pos)
    }
}

fn map_cancelled_err(err: UsbError, cancel: Option<&Arc<AtomicBool>>) -> UsbError {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return UsbError::Cancelled;
    }
    err
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteProgress {
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: String,
}

#[derive(Debug, Clone)]
pub struct WriteReport {
    pub layout: UsbLayout,
    pub iso_size_bytes: u64,
    pub iso_sha256: String,
    pub files_written: usize,
    pub bytes_written: u64,
    pub grub_cfgs_written: Vec<String>,
    /// `(first_lba, byte_len)` of `P3 (GFL_VAULT)`.
    pub vault_partition: Option<(u64, u64)>,
}

/// Overlay and host-directory paths must be relative, forward-slash, without `..`, `\`, or `:`.
pub(crate) fn check_rel_path(p: &str) -> Result<(), UsbError> {
    let bad = p.is_empty()
        || p.starts_with('/')
        || p.contains('\\')
        || p.contains(':')
        || p.split('/').any(|c| c.is_empty() || c == "." || c == "..");
    if bad {
        Err(UsbError::UnsafePath(p.to_string()))
    } else {
        Ok(())
    }
}

pub(crate) fn is_vfat_safe_rel_path(rel: &str) -> bool {
    rel.split('/').all(|comp| {
        !comp.is_empty()
            && !comp.ends_with([' ', '.'])
            && !comp.chars().any(|c| {
                (c as u32) < 0x20
                    || matches!(c, '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|')
            })
    })
}

pub(crate) fn parent_of(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(p, _)| p)
}

fn sha256_hex_slice(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(crate) fn resolve_efi_binaries(
    iso_path: &Path,
    options: &UsbWriteOptions,
) -> Result<EfiBootBinaries, UsbError> {
    if let Some(ref bins) = options.efi_binaries {
        if bins.shim_x64.is_empty() || bins.grub_x64.is_empty() {
            return Err(UsbError::Layout(
                "provided EfiBootBinaries must contain non-empty shim_x64 and grub_x64".into(),
            ));
        }
        return Ok(bins.clone());
    }
    let (_, entries) = iso::analyze(iso_path)?;
    let shim = iso::read_iso_file(iso_path, &entries, "EFI/BOOT/BOOTX64.EFI")?
        .ok_or_else(|| UsbError::Layout("ISO is missing EFI/BOOT/BOOTX64.EFI".into()))?;
    let grub = iso::read_iso_file(iso_path, &entries, "EFI/BOOT/grubx64.efi")?
        .ok_or_else(|| UsbError::Layout("ISO is missing EFI/BOOT/grubx64.efi".into()))?;
    let mm = iso::read_iso_file(iso_path, &entries, "EFI/BOOT/mmx64.efi")?.unwrap_or_default();
    Ok(EfiBootBinaries {
        shim_x64: shim,
        mm_x64: mm,
        grub_x64: grub,
    })
}

/// Build the GPT 3-Partition table (`P1 96 MiB EF00 CIDATA`, `P2 LINUX_FILESYSTEM_DATA Raw ISO`,
/// `P3 BASIC_DATA GFL_VAULT`) for a disk of `total_lbas`.
/// When `cap_p3_bytes` is `Some(cap)`, `P3` itself is capped at `cap` (aligned to 1 MiB) so the
/// GPT partition length and legacy FAT32 BPB `BPB_TotSec32` never diverge.
fn plan_gpt3_partitions(
    total_lbas: u64,
    iso_size_bytes: u64,
    min_p3_bytes: u64,
    cap_p3_bytes: Option<u64>,
) -> Result<[gpt::GptPartition; 3], UsbError> {
    let mib = 1024 * 1024u64;
    let p1_first = 2048u64; // 1 MiB
    let p1_lbas = DUAL_ESP_BYTES / gpt::LBA;
    let p1_last = p1_first + p1_lbas - 1;

    let p2_bytes = iso_size_bytes.div_ceil(mib).max(1) * mib;
    let p2_lbas = p2_bytes / gpt::LBA;
    let p2_first = p1_last + 1;
    let p2_last = p2_first + p2_lbas - 1;

    let (first_usable, last_usable) = gpt::usable_range(total_lbas);
    let p3_first = p2_last + 1;
    let mut p3_last = ((last_usable + 1) / 2048)
        .saturating_mul(2048)
        .saturating_sub(1);
    if let Some(cap) = cap_p3_bytes {
        let max_p3_lbas = (cap / mib).max(64) * (mib / gpt::LBA);
        if p3_last >= p3_first && (p3_last - p3_first + 1) > max_p3_lbas {
            p3_last = p3_first + max_p3_lbas - 1;
        }
    }
    let p3_min_lbas = min_p3_bytes.div_ceil(mib).max(64) * (mib / gpt::LBA);

    if p1_first < first_usable
        || p3_first > p3_last
        || p3_last > last_usable
        || (p3_last - p3_first + 1) < p3_min_lbas
    {
        let needed_mib = (mib + DUAL_ESP_BYTES + p2_bytes + min_p3_bytes + 2 * mib).div_ceil(mib);
        return Err(UsbError::Layout(format!(
            "target drive ({} MiB) is too small for GPT 3-partition layout (need at least {needed_mib} MiB)",
            (total_lbas * gpt::LBA) / mib
        )));
    }

    Ok([
        gpt::GptPartition {
            type_guid: gpt::EFI_SYSTEM,
            name: SEED_ESP_LABEL.into(),
            first_lba: p1_first,
            last_lba: p1_last,
        },
        gpt::GptPartition {
            type_guid: gpt::LINUX_FILESYSTEM_DATA,
            name: "GFL_ISO".into(),
            first_lba: p2_first,
            last_lba: p2_last,
        },
        gpt::GptPartition {
            type_guid: gpt::BASIC_DATA,
            name: OFFLINE_CACHE_LABEL.into(),
            first_lba: p3_first,
            last_lba: p3_last,
        },
    ])
}

/// Validate ISO readability, UEFI loader presence, offline cache entries, and target drive size
/// BEFORE prompting elevation or touching a physical block device (auto-dispatches GPT-3 vs GPT-4).
pub fn preflight_usb_iso(
    iso_path: &Path,
    payload: &GeneratedPayload,
    target_device_bytes: Option<u64>,
    options: &UsbWriteOptions,
) -> Result<u64, UsbError> {
    if let Some(ref l2g_spec) = payload.l2g {
        preflight_gpt4_l2g_iso(
            iso_path,
            target_device_bytes,
            l2g_spec.shared_exfat_gib,
            options,
        )
    } else {
        preflight_gpt3_iso(iso_path, target_device_bytes, options)
    }
}

/// Validate ISO readability, UEFI loader presence, offline cache entries, and target drive size
/// BEFORE prompting elevation or touching a physical block device.
pub fn preflight_gpt3_iso(
    iso_path: &Path,
    target_device_bytes: Option<u64>,
    options: &UsbWriteOptions,
) -> Result<u64, UsbError> {
    let (_, iso_meta) = open_regular_file_nofollow(iso_path)?;
    let iso_size_bytes = iso_meta.len();
    if iso_size_bytes == 0 {
        return Err(UsbError::NotAnIso("ISO file is empty".into()));
    }
    let _ = resolve_efi_binaries(iso_path, options)?;
    let (min_p3_bytes, cap_p3_bytes) = match &options.offline_cache_dir {
        Some(dir) => {
            let entries = collect_offline_cache_entries(dir)?;
            if entries.is_empty() {
                (MIN_VAULT_BYTES, None)
            } else {
                let cap = (!offline_stage::is_flat_sqfs_vault(&entries))
                    .then_some(MAX_RESTORE_FAT32_BYTES);
                (offline_cache_partition_bytes(&entries)?, cap)
            }
        }
        None => (MIN_VAULT_BYTES, None),
    };
    if let Some(dev_bytes) = target_device_bytes {
        let total_lbas = (dev_bytes / gpt::LBA) * gpt::LBA / gpt::LBA;
        let _ = plan_gpt3_partitions(total_lbas, iso_size_bytes, min_p3_bytes, cap_p3_bytes)?;
    }
    Ok(iso_size_bytes)
}

/// Stream our Wave-0-proven GPT 3-Partition layout directly onto any `Read + Write + Seek` block
/// device or disk image via [`AlignedSectorDevice`].
pub fn write_usb_device<D: Read + Write + Seek>(
    iso_path: &Path,
    payload: &GeneratedPayload,
    dev: D,
    device_bytes: u64,
    sector_align: usize,
    options: &UsbWriteOptions,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    if options
        .cancel
        .as_ref()
        .is_some_and(|c| c.load(Ordering::Relaxed))
    {
        return Err(UsbError::Cancelled);
    }
    let cancel_check = options.cancel.clone();
    write_usb_device_inner(
        iso_path,
        payload,
        CancellableDevice {
            inner: dev,
            cancel: options.cancel.clone(),
        },
        device_bytes,
        sector_align,
        options,
        progress,
    )
    .map_err(|e| map_cancelled_err(e, cancel_check.as_ref()))
}

/// Case-insensitive reserved P1 (`CIDATA` / ESP) path guard: prevents any `overlay_files` entry
/// crossing the IPC boundary from overwriting verified Secure Boot EFI binaries or the embedded
/// post-flash verification manifest.
pub fn is_reserved_p1_overlay_path(rel: &str) -> bool {
    let norm = rel.replace('\\', "/");
    let trimmed = norm.trim_start_matches('/').to_ascii_lowercase();
    let manifest_lower = FLASH_MANIFEST_PATH.to_ascii_lowercase();
    trimmed == "efi/boot"
        || trimmed.starts_with("efi/boot/")
        || trimmed.ends_with(".efi")
        || trimmed == manifest_lower
        || trimmed.starts_with(&format!("{manifest_lower}/"))
}

fn write_usb_device_inner<D: Read + Write + Seek>(
    iso_path: &Path,
    payload: &GeneratedPayload,
    dev: D,
    device_bytes: u64,
    sector_align: usize,
    options: &UsbWriteOptions,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    let align = sector_align.max(512);
    let usable_bytes = (device_bytes / gpt::LBA) * gpt::LBA;
    let total_lbas = usable_bytes / gpt::LBA;

    let (iso_file_probe, iso_meta) = open_regular_file_nofollow(iso_path)?;
    drop(iso_file_probe);
    let iso_size_bytes = iso_meta.len();
    if iso_size_bytes == 0 {
        return Err(UsbError::NotAnIso("ISO file is empty".into()));
    }

    let efi_bins = resolve_efi_binaries(iso_path, options)?;
    for f in &payload.overlay_files {
        check_rel_path(&f.path)?;
        if is_reserved_p1_overlay_path(&f.path) {
            return Err(UsbError::Layout(format!(
                "refusing reserved P1 overlay path `{}` (cannot overwrite Secure Boot EFI or flash manifest)",
                f.path
            )));
        }
    }

    let cache_entries = match &options.offline_cache_dir {
        Some(dir) => {
            let entries = collect_offline_cache_entries(dir)?;
            if entries.is_empty() {
                None
            } else {
                Some((dir.as_path(), entries))
            }
        }
        None => None,
    };
    let (min_p3_bytes, cap_p3_bytes) = match &cache_entries {
        Some((_, entries)) => {
            let cap =
                (!offline_stage::is_flat_sqfs_vault(entries)).then_some(MAX_RESTORE_FAT32_BYTES);
            (offline_cache_partition_bytes(entries)?, cap)
        }
        None => (MIN_VAULT_BYTES, None),
    };

    let (layout, parts, seed, l2g_disk_guid) = if let Some(ref l2g_spec) = payload.l2g {
        if let Some((_, entries)) = &cache_entries
            && !offline_stage::is_flat_sqfs_vault(entries)
        {
            return Err(UsbError::Layout(
                "Linux To Go P3 (GFL_VAULT) requires flat SquashFS vault files (`*.sqfs` + `gfl-cache-manifest.json`); nested directories are not supported".into(),
            ));
        }
        let p4_parts = l2g::plan_gpt4_l2g_partitions(&L2gPlanParams {
            total_lbas,
            iso_size_bytes,
            min_p3_bytes,
            requested_p3_gib: l2g_spec.shared_exfat_gib,
            min_disk_bytes_override: options.l2g_min_disk_bytes_override,
        })?;
        let ids = gfl_schema::L2gGptIds::from_seed(&l2g_spec.gpt_seed);
        (
            UsbLayout::Gpt4LinuxToGo,
            p4_parts.to_vec(),
            l2g_spec.gpt_seed.clone(),
            Some(ids.disk_guid),
        )
    } else {
        let p3_parts =
            plan_gpt3_partitions(total_lbas, iso_size_bytes, min_p3_bytes, cap_p3_bytes)?;
        (
            UsbLayout::Gpt3Partition,
            p3_parts.to_vec(),
            format!("gfl-gpt3:{}:{}", payload.distro_id, iso_size_bytes),
            None,
        )
    };
    let p1_offset = parts[0].first_lba * gpt::LBA;
    let p1_len = (parts[0].last_lba - parts[0].first_lba + 1) * gpt::LBA;
    let p2_offset = parts[1].first_lba * gpt::LBA;
    let p2_len = (parts[1].last_lba - parts[1].first_lba + 1) * gpt::LBA;
    let p3_offset = parts[2].first_lba * gpt::LBA;
    let p3_len = (parts[2].last_lba - parts[2].first_lba + 1) * gpt::LBA;

    let cache_total_bytes: u64 = cache_entries
        .as_ref()
        .map(|(_, e)| e.iter().map(|(_, _, sz)| *sz).sum())
        .unwrap_or(0);
    let p1_payload_bytes: u64 = payload
        .overlay_files
        .iter()
        .map(|f| f.contents.len() as u64)
        .sum::<u64>()
        + efi_bins.shim_x64.len() as u64
        + efi_bins.mm_x64.len() as u64
        + efi_bins.grub_x64.len() as u64;
    let grand_total = iso_size_bytes + p1_payload_bytes + cache_total_bytes;

    let mut aligned = AlignedSectorDevice::new(dev, usable_bytes, align)?;

    // Scrub LBA 34..2048 gap so stale hybrid ISO/MBR artifacts never linger before P1.
    let gap_start = 34 * gpt::LBA;
    let gap_end = p1_offset;
    if gap_end > gap_start {
        let zeros = vec![0u8; (gap_end - gap_start) as usize];
        aligned.seek(SeekFrom::Start(gap_start))?;
        aligned.write_all(&zeros)?;
    }

    gpt::write_gpt(&mut aligned, total_lbas, &parts, &seed)?;

    // 1. Stream the untouched raw official ISO directly into P2 while computing SHA-256 on the fly!
    aligned.seek(SeekFrom::Start(p2_offset))?;
    let (mut iso_file, _) = open_regular_file_nofollow(iso_path)?;
    // Explicitly rewind to offset 0 because passed FD paths (`/dev/fd/N` on macOS) share the
    // underlying open-file description offset with any prior metadata/analysis pass.
    iso_file.seek(SeekFrom::Start(0))?;
    let mut iso_tee = Sha256TeeReader::new(iso_file);
    let mut buf = vec![0u8; 1024 * 1024];
    let mut copied = 0u64;
    while copied < iso_size_bytes {
        if options
            .cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
        {
            return Err(UsbError::Cancelled);
        }
        let want = buf.len().min((iso_size_bytes - copied) as usize);
        let n = iso_tee.read(&mut buf[..want])?;
        if n == 0 {
            return Err(UsbError::Io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "ISO file truncated while streaming to P2",
            )));
        }
        aligned.write_all(&buf[..n])?;
        copied += n as u64;
        progress(WriteProgress {
            bytes_done: copied,
            bytes_total: grand_total,
            current: iso_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "ubuntu.iso".into()),
        });
    }
    // Zero trailing MiB-alignment padding bytes at end of P2.
    if p2_len > iso_size_bytes {
        let pad_len = (p2_len - iso_size_bytes) as usize;
        let zeros = vec![0u8; pad_len.min(1024 * 1024)];
        let mut rem = pad_len;
        while rem > 0 {
            let chunk = rem.min(zeros.len());
            aligned.write_all(&zeros[..chunk])?;
            rem -= chunk;
        }
    }
    let iso_sha256 = iso_tee.finalize_hex();

    // 2. Populate P3 (`GFL_VAULT`): pure-Rust exFAT when staging flat SquashFS vaults (supports >4 GiB
    //    files natively!) or empty spare vault; FAT32 when staging nested legacy directories.
    let mut verified_files: BTreeMap<String, String> = BTreeMap::new();
    let mut files_written = 1usize; // raw ISO on P2
    let mut bytes_written = iso_size_bytes;
    let has_offline_cache = if let Some((cache_root, entries)) = cache_entries {
        if offline_stage::is_flat_sqfs_vault(&entries) {
            let mut opened: Vec<(String, u64, Sha256TeeReader<std::fs::File>)> = Vec::new();
            for (rel, full_path, sz) in &entries {
                let (f, meta) = offline_stage::open_staged_file_under_root(cache_root, full_path)?;
                if meta.len() != *sz {
                    return Err(UsbError::Io(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("staged vault `{rel}` changed size"),
                    )));
                }
                opened.push((rel.clone(), *sz, Sha256TeeReader::new(f)));
            }
            let mut exfat_files: Vec<ExfatRootFile<'_, Sha256TeeReader<std::fs::File>>> = opened
                .iter_mut()
                .map(|(name, size, reader)| ExfatRootFile {
                    name: name.as_str(),
                    size: *size,
                    reader,
                })
                .collect();
            let mut exfat_done = copied;
            let _ = format_exfat_with_files_progress(
                &mut aligned,
                parts[2].first_lba,
                p3_len,
                OFFLINE_CACHE_LABEL,
                &format!("{seed}:vault"),
                &mut exfat_files,
                &mut |name, chunk_bytes| {
                    exfat_done = exfat_done.saturating_add(chunk_bytes);
                    progress(WriteProgress {
                        bytes_done: exfat_done,
                        bytes_total: grand_total.max(exfat_done),
                        current: format!("{OFFLINE_CACHE_LABEL}/{name}"),
                    });
                },
            )?;
            drop(exfat_files);
            for (rel, sz, tee) in opened {
                if verify::is_manifest_verified_cache_file(&rel) {
                    verified_files
                        .insert(format!("{OFFLINE_CACHE_LABEL}/{rel}"), tee.finalize_hex());
                }
                files_written += 1;
                bytes_written += sz;
            }
        } else {
            let spec = OfflineCachePartitionSpec {
                part_offset: p3_offset,
                part_len: p3_len,
                distro_id: &payload.distro_id,
                cache_root,
                entries: &entries,
                cancel_flag: options.cancel.as_deref(),
                base_done: copied,
                grand_total,
            };
            let (cnt, b) = populate_offline_cache_partition(
                &mut aligned,
                &spec,
                Some(&mut verified_files),
                progress,
            )?;
            files_written += cnt;
            bytes_written += b;
        }
        true
    } else {
        let _ = format_exfat(
            &mut aligned,
            parts[2].first_lba,
            p3_len,
            OFFLINE_CACHE_LABEL,
            &format!("{seed}:vault"),
        )?;
        false
    };

    // 2b. For GPT-4 Linux To Go, wipe ONLY the first and last 4 MiB of unformatted P4 (`GFL_ROOT`).
    if layout == UsbLayout::Gpt4LinuxToGo
        && let Some(p4) = parts.get(3)
    {
        let p4_offset = p4.first_lba * gpt::LBA;
        let p4_len = (p4.last_lba - p4.first_lba + 1) * gpt::LBA;
        l2g::zero_p4_edges(&mut aligned, p4_offset, p4_len)?;
    }

    // 3. Populate P1 (`96 MiB` GPT-3 or `512 MiB` GPT-4 L2G, `EF00` FAT32 label `CIDATA`) with
    //    paired EFI binaries, `/EFI/ubuntu/grub.cfg`, `user-data`/`meta-data`/`gfl/payload/*`,
    //    and `gfl/flash-manifest.json`.
    let mut p1_builder = Fat32Builder::new(
        &mut aligned,
        p1_offset,
        p1_len,
        SEED_ESP_LABEL,
        &format!("{seed}:cidata"),
    )?;
    let mut created_dirs: BTreeSet<String> = BTreeSet::new();
    let mut write_p1_file = |rel: &str, data: &[u8]| -> Result<(), UsbError> {
        check_rel_path(rel)?;
        if let Some(parent) = parent_of(rel)
            && created_dirs.insert(parent.to_string())
        {
            p1_builder.create_dir_all(parent)?;
        }
        let mut cursor = std::io::Cursor::new(data);
        p1_builder.write_file(rel, &mut cursor, data.len() as u64)?;
        verified_files.insert(rel.to_string(), sha256_hex_slice(data));
        files_written += 1;
        bytes_written += data.len() as u64;
        Ok(())
    };

    write_p1_file("EFI/BOOT/BOOTX64.EFI", &efi_bins.shim_x64)?;
    if !efi_bins.mm_x64.is_empty() {
        write_p1_file("EFI/BOOT/mmx64.efi", &efi_bins.mm_x64)?;
    }
    write_p1_file("EFI/BOOT/grubx64.efi", &efi_bins.grub_x64)?;

    let mut grub_cfgs_written = Vec::new();
    for f in &payload.overlay_files {
        write_p1_file(&f.path, &f.contents)?;
        if payload
            .boot_menu
            .grub_cfg_paths
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&f.path))
        {
            grub_cfgs_written.push(f.path.clone());
        }
    }

    let manifest = FlashDigestManifest {
        schema_version: 2,
        distro_id: payload.distro_id.clone(),
        adapter_id: payload.adapter_id.clone(),
        layout,
        iso_size_bytes,
        iso_sha256: iso_sha256.clone(),
        has_offline_cache,
        l2g_disk_guid,
        verified_files,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| UsbError::Layout(format!("serialize flash manifest: {e}")))?;
    if let Some(parent) = parent_of(FLASH_MANIFEST_PATH)
        && created_dirs.insert(parent.to_string())
    {
        p1_builder.create_dir_all(parent)?;
    }
    let mut m_cursor = std::io::Cursor::new(manifest_bytes.as_slice());
    p1_builder.write_file(
        FLASH_MANIFEST_PATH,
        &mut m_cursor,
        manifest_bytes.len() as u64,
    )?;
    files_written += 1;
    bytes_written += manifest_bytes.len() as u64;
    p1_builder.finish()?;

    aligned.flush()?;
    progress(WriteProgress {
        bytes_done: grand_total,
        bytes_total: grand_total,
        current: String::new(),
    });

    Ok(WriteReport {
        layout,
        iso_size_bytes,
        iso_sha256,
        files_written,
        bytes_written,
        grub_cfgs_written,
        vault_partition: Some((parts[2].first_lba, p3_len)),
    })
}

/// Tier-2 Raw ISO Pass-Through: stream any verified official ISO image byte-for-byte to LBA 0
/// of a USB device or disk image via [`AlignedSectorDevice`].
pub fn write_raw_iso_passthrough<D: Read + Write + Seek>(
    iso_path: &Path,
    dev: D,
    device_bytes: u64,
    sector_align: usize,
    cancel: Option<Arc<AtomicBool>>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(UsbError::Cancelled);
    }
    let (mut iso_file, iso_meta) = open_regular_file_nofollow(iso_path)?;
    iso_file.seek(SeekFrom::Start(0))?;
    let iso_size_bytes = iso_meta.len();
    if iso_size_bytes == 0 {
        return Err(UsbError::NotAnIso("ISO file is empty".into()));
    }
    let usable_bytes = (device_bytes / gpt::LBA) * gpt::LBA;
    if iso_size_bytes > usable_bytes {
        return Err(UsbError::Layout(format!(
            "ISO ({iso_size_bytes} bytes) exceeds target drive capacity ({usable_bytes} bytes)"
        )));
    }

    let cancel_check = cancel.clone();
    let mut aligned = AlignedSectorDevice::new(
        CancellableDevice { inner: dev, cancel },
        usable_bytes,
        sector_align.max(512),
    )?;
    aligned.seek(SeekFrom::Start(0))?;
    let mut tee = Sha256TeeReader::new(iso_file);
    let mut buf = vec![0u8; 1024 * 1024];
    let mut copied = 0u64;
    let label = iso_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image.iso".into());
    while copied < iso_size_bytes {
        let want = buf.len().min((iso_size_bytes - copied) as usize);
        let n = tee
            .read(&mut buf[..want])
            .map_err(|e| map_cancelled_err(UsbError::Io(e), cancel_check.as_ref()))?;
        if n == 0 {
            return Err(UsbError::Io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "ISO truncated during raw pass-through flash",
            )));
        }
        aligned
            .write_all(&buf[..n])
            .map_err(|e| map_cancelled_err(UsbError::Io(e), cancel_check.as_ref()))?;
        copied += n as u64;
        progress(WriteProgress {
            bytes_done: copied,
            bytes_total: iso_size_bytes,
            current: label.clone(),
        });
    }
    aligned
        .flush()
        .map_err(|e| map_cancelled_err(UsbError::Io(e), cancel_check.as_ref()))?;
    let iso_sha256 = tee.finalize_hex();

    Ok(WriteReport {
        layout: UsbLayout::RawIsoPassThrough,
        iso_size_bytes,
        iso_sha256,
        files_written: 1,
        bytes_written: iso_size_bytes,
        grub_cfgs_written: Vec::new(),
        vault_partition: None,
    })
}

/// Build a complete GPT 3-Partition UEFI virtual USB disk image in user space (no root, no mount).
pub fn build_virtual_usb(
    iso_path: &Path,
    payload: &GeneratedPayload,
    out_img: &Path,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    build_virtual_usb_with_options(
        iso_path,
        payload,
        out_img,
        &UsbWriteOptions::default(),
        progress,
    )
}

/// Same as [`build_virtual_usb`] with explicit [`UsbWriteOptions`].
pub fn build_virtual_usb_with_options(
    iso_path: &Path,
    payload: &GeneratedPayload,
    out_img: &Path,
    options: &UsbWriteOptions,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    let mib = 1024 * 1024u64;
    let (_, iso_meta) = open_regular_file_nofollow(iso_path)?;
    let iso_mib = iso_meta.len().div_ceil(mib).max(1);
    let p3_bytes = match &options.offline_cache_dir {
        Some(dir) => {
            let entries = collect_offline_cache_entries(dir)?;
            if entries.is_empty() {
                MIN_VAULT_BYTES
            } else {
                offline_cache_partition_bytes(&entries)?
            }
        }
        None => MIN_VAULT_BYTES,
    };
    let total_bytes = if payload.l2g.is_some() {
        options
            .l2g_virtual_disk_bytes
            .unwrap_or(gfl_schema::L2G_MIN_DISK_BYTES)
    } else {
        mib + DUAL_ESP_BYTES + iso_mib * mib + p3_bytes + 4 * mib
    };

    if let Some(parent) = out_img.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(out_img)?;
    file.set_len(total_bytes)?;

    write_usb_device(iso_path, payload, file, total_bytes, 512, options, progress)
}
