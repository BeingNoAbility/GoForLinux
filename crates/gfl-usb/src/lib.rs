//! # gfl-usb
//!
//! Turns an **untouched official ISO** + a [`GeneratedPayload`] into a bootable UEFI medium:
//!
//! - [`write_usb_device`]: stream GPT + adaptive [`UsbLayout`] (`SingleFat32` when all ISO files
//!   are `< 4 GiB`, or `DualEspIso9660` with a `96 MiB` `GFLBOOT` FAT32 boot partition +
//!   ISO 9660 Level 3 + Rock Ridge `GOFORLINUX` data partition when any file is `>= 4 GiB`)
//!   directly into any `Read + Write + Seek` block device or image file through
//!   [`AlignedSectorDevice`].
//! - [`write_linux_togo_device`]: stream-decompress a `.raw.zst` Golden Portable Linux GPT image
//!   directly onto a USB SSD, relocate Backup GPT, expand `GFLROOT`, and append `GFLSEED` +
//!   optional `GFLCACHE`.
//! - [`verify_usb_image`]: post-flash Primary & Backup GPT CRC32 + `/gfl/flash-manifest.json`
//!   cryptographic SHA-256 verification across all partitions.
//! - [`restore_usb_device`]: reclaim 100% of a USB drive's capacity as a single clean GPT
//!   partition (`FAT32` up to `32,000 MiB`, or pure-Rust Microsoft `exFAT` above `32,000 MiB`)
//!   with zero external `mkfs.vfat` / `mkfs.exfat` binary dependencies.
//! - [`build_virtual_usb`]: build a complete GPT UEFI disk image in user space
//!   (no root, no `mount`, no `mcopy`) — for QEMU/OVMF testing, CI and `dd`.
//! - [`write_to_directory`]: populate an already mounted FAT32 volume (`< 4 GiB` ISOs only).
//! - [`export_vm_seed_iso`] / [`export_ventoy_bundle`]: tiny alternatives that pair with
//!   the official ISO in a hypervisor or on an existing Ventoy stick.
//!
//! The official, Microsoft-signed `shim`/`grub` binaries are copied byte-for-byte, so
//! Secure Boot keeps working; only the plain-text `grub.cfg` is regenerated.

pub mod exfat;
pub mod exporters;
pub mod fat32;
pub mod gpt;
pub mod iso;
pub mod iso9660;
pub mod offline_stage;
pub mod restore;
pub mod target;
pub mod togo;
pub mod verify;

use std::fs::OpenOptions;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gfl_adapter::grub::{extract_prefix_dir, parse_original, render_grub_cfg};
use gfl_schema::{GeneratedPayload, VOLUME_LABEL};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use exfat::{ExfatGeometry, format_exfat, sanitize_exfat_label};
pub use exporters::{
    VentoyInstalledRecipe, VentoyRecipeMeta, export_offline_cache_to_ventoy, export_ventoy_bundle,
    export_ventoy_bundle_with_mode, export_ventoy_bundle_with_options, export_vm_seed_iso,
    inspect_ventoy_recipes, list_ventoy_templates_for_images, normalize_ventoy_image_path,
    remove_ventoy_recipe, rewrite_ventoy_json_image, scan_ventoy_dir_isos,
};
pub use fat32::{Fat32Builder, Fat32Geometry};
pub use iso::{IsoAnalysis, IsoEntry, analyze};
pub use iso9660::{ISO_SECTOR, ISO9660_MAX_EXTENT_BYTES, Iso9660Builder};
pub use offline_stage::offline_cache_partition_bytes;
pub use restore::{
    MAX_RESTORE_FAT32_BYTES, RestoreReport, restore_usb_device, restore_usb_device_cancellable,
};
pub use target::{AlignedSectorDevice, DirTarget, PartitionSlice, TargetFs};
pub use togo::{
    LinuxToGoWriteReport, LocalToGoSource, MIN_TOGO_DISK_BYTES, MultiPartFileReader,
    TOGO_ROOT_LABEL, TOGO_SEED_BYTES, TOGO_SEED_LABEL, ToGoDeviceGeometry, ToGoPreflightReport,
    ToGoVerifyReport, ToGoWriteOptions, ZSTD_FRAME_MAGIC, preflight_linux_togo_from_reader,
    preflight_linux_togo_image, resolve_local_togo_parts, sha256_local_togo_source,
    verify_linux_togo_device, verify_linux_togo_standalone, write_linux_togo_device,
    write_linux_togo_from_reader,
};
pub use verify::{
    FlashDigestManifest, UsbVerifyReport, sha256_reader_with_progress,
    sha256_reader_with_progress_cancellable, verify_usb_image, verify_usb_image_aligned,
};

pub(crate) use offline_stage::{
    OfflineCachePartitionSpec, collect_offline_cache_entries, open_regular_file_nofollow,
    populate_offline_cache_partition,
};
pub(crate) use verify::{
    AlignedReadDevice, FlashDigestManifestPlan, ReadOnlyFatSlice, Sha256TeeReader,
    sanity_walk_fat_root,
};

/// Label of Partition 1 (`96 MiB` FAT32 UEFI boot volume) in [`UsbLayout::DualEspIso9660`].
pub const DUAL_ESP_LABEL: &str = "GFLBOOT";
/// Label of the optional offline package & Flatpak OSTree sideload partition (`GFLCACHE`).
pub const OFFLINE_CACHE_LABEL: &str = "GFLCACHE";
/// Relative path of the embedded cryptographic post-flash verification manifest.
pub const FLASH_MANIFEST_PATH: &str = "gfl/flash-manifest.json";
/// Byte size of Partition 1 (`96 MiB` >= 65,525 clusters @ 1 sector/cluster: valid FAT32!).
pub const DUAL_ESP_BYTES: u64 = 96 * 1024 * 1024;

const MAX_ESP_BOOT_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ESP_BOOT_TOTAL_BYTES: u64 = 80 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsbLayout {
    /// GPT + single FAT32 partition (`GOFORLINUX`) when all ISO files are `< 4 GiB`.
    SingleFat32,
    /// GPT + 96 MiB FAT32 ESP (`GFLBOOT`) + streaming ISO 9660 Level 3 data partition (`GOFORLINUX`)
    /// when the ISO contains any file `>= 4 GiB`.
    DualEspIso9660,
}

#[derive(Debug, Clone, Default)]
pub struct UsbWriteOptions {
    /// Optional cap on Partition 1 size in [`UsbLayout::SingleFat32`] (e.g. `32_000 MiB` on
    /// 64 GB / 128 GB sticks for maximum Windows FAT32 compatibility and fast FAT table writes).
    pub max_single_fat32_bytes: Option<u64>,
    /// Optional explicit layout override (e.g. force `DualEspIso9660` during testing).
    pub force_layout: Option<UsbLayout>,
    /// Optional ISO 9660 Level 3 extent split threshold override (defaults to `ISO9660_MAX_EXTENT_BYTES`).
    pub iso9660_max_extent_bytes: Option<u64>,
    /// Optional host directory containing pre-downloaded direct `.deb`/`.rpm` installers and
    /// `.ostree/repo` Flatpak static deltas to write into a dedicated `GFLCACHE` FAT32 partition.
    pub offline_cache_dir: Option<PathBuf>,
    /// Optional cooperative cancellation flag polled on every sector-aligned device I/O boundary.
    pub cancel: Option<Arc<AtomicBool>>,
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
            // NEVER use `ErrorKind::Interrupted` here: Rust's `write_all` / `read_exact` /
            // `io::copy` silently retry `Interrupted` in an infinite loop!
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
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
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
    pub analysis: IsoAnalysis,
    pub layout: UsbLayout,
    pub files_written: usize,
    pub bytes_written: u64,
    pub grub_cfgs_written: Vec<String>,
    /// `(first_lba, byte_len)` of the `GFLCACHE` offline package partition when written.
    pub offline_cache_partition: Option<(u64, u64)>,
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

/// Structural POSIX relative path check for ISO 9660 + Rock Ridge trees (where `:` or `\` may
/// legitimately appear in Rock Ridge POSIX filenames on Partition 2).
fn check_posix_rel_path(p: &str) -> Result<(), UsbError> {
    let bad = p.is_empty()
        || p.starts_with('/')
        || p.contains('\0')
        || p.split('/').any(|c| c.is_empty() || c == "." || c == "..");
    if bad {
        Err(UsbError::UnsafePath(p.to_string()))
    } else {
        Ok(())
    }
}

/// Returns `true` when every `/` component of `path` is legal on VFAT/FAT32
/// (no `:*?"<>|\/`, no control chars `<= 0x1F`, no trailing space/dot, and `<= 255` UTF-16 units).
fn is_vfat_safe_rel_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|name| {
            !name.is_empty()
                && name != "."
                && name != ".."
                && !name.ends_with([' ', '.'])
                && !name
                    .chars()
                    .any(|c| (c as u32) <= 0x1F || ":*?\"<>|\\/".contains(c))
                && name.encode_utf16().count() <= 255
        })
}

pub(crate) fn parent_of(p: &str) -> Option<&str> {
    p.rsplit_once('/').map(|(d, _)| d)
}

pub(crate) fn strip_grub_device_prefix(boot_path: &str) -> &str {
    let s = boot_path.trim();
    let without_dev = if let Some(after_paren) = s.strip_prefix('(')
        && let Some((_, rest)) = after_paren.split_once(')')
    {
        rest
    } else {
        s
    };
    without_dev.trim_start_matches('/')
}

/// Automatically select [`UsbLayout::SingleFat32`] (`< 4 GiB` files) or
/// [`UsbLayout::DualEspIso9660`] (`>= 4 GiB` files), rejecting non-UEFI or UDF-only ISOs.
pub fn select_usb_layout(a: &IsoAnalysis) -> Result<UsbLayout, UsbError> {
    if !a.has_uefi_x64_loader {
        if a.has_udf_descriptors {
            return Err(UsbError::Layout(
                "the ISO uses a UDF-only filesystem bridge with no ISO 9660 EFI/BOOT/BOOTX64.EFI tree".into(),
            ));
        }
        return Err(UsbError::Layout(
            "the ISO has no EFI/BOOT/BOOTX64.EFI (not UEFI-bootable on x86-64)".into(),
        ));
    }
    if a.oversized_files.is_empty() {
        Ok(UsbLayout::SingleFat32)
    } else {
        Ok(UsbLayout::DualEspIso9660)
    }
}

/// Verify that an ISO is UEFI-bootable on x86-64 (supports both `< 4 GiB` [`UsbLayout::SingleFat32`]
/// and `>= 4 GiB` [`UsbLayout::DualEspIso9660`] layouts).
pub fn check_layout(a: &IsoAnalysis) -> Result<(), UsbError> {
    select_usb_layout(a).map(|_| ())
}

/// Reject ISOs that cannot be extracted onto a single mounted FAT32 directory (`>= 4 GiB` files).
pub fn check_fat32_single_layout(a: &IsoAnalysis) -> Result<(), UsbError> {
    if select_usb_layout(a)? != UsbLayout::SingleFat32 {
        return Err(UsbError::Layout(format!(
            "files of 4 GiB or more cannot live on FAT32 ({}); this ISO needs the dual-partition layout",
            a.oversized_files.join(", ")
        )));
    }
    Ok(())
}

/// Scan candidate GRUB config paths on the ISO and return the first config containing a
/// parseable `linux` + `initrd` pair (handling Kiwi ISOs where `EFI/BOOT/grub.cfg` is a
/// `configfile` redirect stub pointing to `boot/grub2/grub.cfg`), and verify that the
/// resulting kernel and initrd files (plus any per-entry `kernel_override` / `initrd_override`)
/// actually exist inside the ISO.
#[derive(Debug, Clone)]
pub(crate) struct GrubTargetPlan {
    cfg_path: String,
    actual_path: Option<String>,
    original: Option<String>,
}

fn resolve_grub_source(
    iso_path: &Path,
    entries: &[IsoEntry],
    payload: &GeneratedPayload,
) -> Result<(Option<String>, Vec<GrubTargetPlan>), UsbError> {
    let mut per_target = Vec::with_capacity(payload.boot_menu.grub_cfg_paths.len());
    let mut best_parseable: Option<String> = None;

    for cfg_path in &payload.boot_menu.grub_cfg_paths {
        let actual = entries
            .iter()
            .find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(cfg_path))
            .map(|e| e.path.clone());
        let original = iso::read_iso_file(iso_path, entries, cfg_path)?
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        if best_parseable.is_none()
            && let Some(ref txt) = original
            && parse_original(txt, payload.boot_menu.uses_triple_dash).is_some()
        {
            best_parseable = Some(txt.clone());
        }
        per_target.push(GrubTargetPlan {
            cfg_path: cfg_path.clone(),
            actual_path: actual,
            original,
        });
    }

    let parsed = best_parseable
        .as_deref()
        .and_then(|txt| parse_original(txt, payload.boot_menu.uses_triple_dash));
    let (kernel, initrds): (String, Vec<String>) = match parsed {
        Some(p) => (p.kernel, p.initrds),
        None => (
            payload.boot_menu.default_kernel.clone(),
            vec![payload.boot_menu.default_initrd.clone()],
        ),
    };

    let has_iso_file = |boot_path: &str| -> bool {
        let rel = strip_grub_device_prefix(boot_path);
        !rel.is_empty()
            && entries
                .iter()
                .any(|e| !e.is_dir && e.path.eq_ignore_ascii_case(rel))
    };

    let needs_default_kernel = payload.boot_menu.entries.is_empty()
        || payload
            .boot_menu
            .entries
            .iter()
            .any(|e| e.kernel_override.is_none());
    if needs_default_kernel && !has_iso_file(&kernel) {
        return Err(UsbError::Layout(format!(
            "ISO does not contain expected kernel `{kernel}` for `{}` (did you select a local ISO for a different distribution?)",
            payload.distro_id
        )));
    }

    let needs_default_initrd = payload.boot_menu.entries.is_empty()
        || payload
            .boot_menu
            .entries
            .iter()
            .any(|e| e.initrd_override.is_none());
    if needs_default_initrd {
        for initrd in &initrds {
            if !has_iso_file(initrd) {
                return Err(UsbError::Layout(format!(
                    "ISO does not contain expected initrd `{initrd}` for `{}`",
                    payload.distro_id
                )));
            }
        }
    }

    let has_overlay_file = |boot_path: &str| -> bool {
        let rel = strip_grub_device_prefix(boot_path);
        !rel.is_empty()
            && payload
                .overlay_files
                .iter()
                .any(|f| f.path.eq_ignore_ascii_case(rel))
    };

    for entry in &payload.boot_menu.entries {
        if let Some(ref k_ov) = entry.kernel_override
            && !has_iso_file(k_ov)
        {
            return Err(UsbError::Layout(format!(
                "ISO does not contain overridden kernel `{k_ov}` for boot entry `{}` (`{}`)",
                entry.title, payload.distro_id
            )));
        }
        if let Some(ref i_ov) = entry.initrd_override
            && !has_iso_file(i_ov)
        {
            return Err(UsbError::Layout(format!(
                "ISO does not contain overridden initrd `{i_ov}` for boot entry `{}` (`{}`)",
                entry.title, payload.distro_id
            )));
        }
        for extra in &entry.extra_initrds {
            if !has_overlay_file(extra) && !has_iso_file(extra) {
                return Err(UsbError::Layout(format!(
                    "neither overlay nor ISO contains extra initrd `{extra}` for boot entry `{}` (`{}`)",
                    entry.title, payload.distro_id
                )));
            }
        }
    }

    Ok((best_parseable, per_target))
}

pub(crate) fn render_grub_outputs(
    analysis: &IsoAnalysis,
    payload: &GeneratedPayload,
    best_grub_source: Option<&str>,
    grub_plan: &[GrubTargetPlan],
) -> Vec<(String, String)> {
    let mut outputs = Vec::new();
    for (
        idx,
        GrubTargetPlan {
            cfg_path,
            actual_path,
            original,
        },
    ) in grub_plan.iter().enumerate()
    {
        if original.is_none() && idx > 0 {
            continue; // secondary config (e.g. BIOS grub2) not present on this ISO
        }
        // If `EFI/BOOT/grub.cfg` is a Kiwi `configfile` stub without kernel lines, render it
        // using `best_grub_source` (e.g. `boot/grub2/grub.cfg`) so UEFI GRUB boots directly.
        let merged_with_stub_prefix: Option<String> = match (original, best_grub_source) {
            (Some(stub), Some(best))
                if parse_original(stub, payload.boot_menu.uses_triple_dash).is_none() =>
            {
                if let Some(p) = extract_prefix_dir(stub)
                    && extract_prefix_dir(best).is_none()
                {
                    Some(format!("set prefix={p}\n{best}"))
                } else {
                    None
                }
            }
            _ => None,
        };
        let effective_orig = match original {
            Some(txt) if parse_original(txt, payload.boot_menu.uses_triple_dash).is_some() => {
                Some(txt.as_str())
            }
            _ => merged_with_stub_prefix
                .as_deref()
                .or(best_grub_source)
                .or(original.as_deref()),
        };
        let rendered = render_grub_cfg(
            &payload.boot_menu,
            effective_orig,
            Some(&analysis.volume_label),
        );
        let path = actual_path.clone().unwrap_or_else(|| cfg_path.clone());
        outputs.push((path, rendered));
    }
    outputs
}

fn validate_tier0_efi_budget(
    entries: &[IsoEntry],
    grub_targets: &[String],
) -> Result<(), UsbError> {
    let mut efi_total = 0u64;
    for e in entries {
        let lower = e.path.to_ascii_lowercase();
        if lower == "efi" || lower.starts_with("efi/") {
            if !is_vfat_safe_rel_path(&e.path) {
                return Err(UsbError::Layout(format!(
                    "mandatory UEFI `EFI/` entry `{}` contains characters prohibited on FAT32",
                    e.path
                )));
            }
            if !e.is_dir && !grub_targets.contains(&lower) {
                if e.size > MAX_ESP_BOOT_FILE_BYTES {
                    return Err(UsbError::Layout(format!(
                        "mandatory UEFI loader `{}` ({} bytes) exceeds {} MiB ESP single-file limit",
                        e.path,
                        e.size,
                        MAX_ESP_BOOT_FILE_BYTES / (1024 * 1024)
                    )));
                }
                efi_total = efi_total.saturating_add(e.size);
                if efi_total > MAX_ESP_BOOT_TOTAL_BYTES {
                    return Err(UsbError::Layout(format!(
                        "mandatory UEFI `EFI/` files exceed {} MiB ESP capacity budget at `{}` ({} bytes)",
                        MAX_ESP_BOOT_TOTAL_BYTES / (1024 * 1024),
                        e.path,
                        e.size
                    )));
                }
            }
        }
    }
    Ok(())
}

fn preflight_analyzed(
    analysis: &IsoAnalysis,
    entries: &[IsoEntry],
    iso_path: &Path,
    payload: &GeneratedPayload,
    available_bytes: Option<u64>,
    forced_layout: Option<UsbLayout>,
) -> Result<(UsbLayout, Option<String>, Vec<GrubTargetPlan>), UsbError> {
    let natural_layout = select_usb_layout(analysis)?;
    let layout = forced_layout.unwrap_or(natural_layout);
    if layout == UsbLayout::SingleFat32 && !analysis.oversized_files.is_empty() {
        check_fat32_single_layout(analysis)?;
    }
    match layout {
        UsbLayout::SingleFat32 => {
            for e in entries {
                check_rel_path(&e.path)?;
            }
        }
        UsbLayout::DualEspIso9660 => {
            for e in entries {
                check_posix_rel_path(&e.path)?;
            }
            let grub_targets: Vec<String> = payload
                .boot_menu
                .grub_cfg_paths
                .iter()
                .map(|p| p.to_ascii_lowercase())
                .collect();
            validate_tier0_efi_budget(entries, &grub_targets)?;
        }
    }
    for f in &payload.overlay_files {
        check_rel_path(&f.path)?;
    }
    let (best_src, plan) = resolve_grub_source(iso_path, entries, payload)?;
    let overlay_bytes: u64 = payload
        .overlay_files
        .iter()
        .map(|f| f.contents.len() as u64)
        .sum();
    let required = image_size_for_layout(analysis, overlay_bytes, layout);
    if let Some(avail) = available_bytes
        && avail < required
    {
        let gib = 1024.0 * 1024.0 * 1024.0;
        return Err(UsbError::Layout(format!(
            "target USB capacity ({:.2} GiB) is smaller than required ({:.2} GiB) for this ISO",
            avail as f64 / gib,
            required as f64 / gib
        )));
    }
    Ok((layout, best_src, plan))
}

/// Pre-flight an ISO + [`GeneratedPayload`] **before** erasing/formatting a physical USB drive.
///
/// Verifies UEFI x64 bootloader presence, safe relative paths, distro-matching kernel/initrd
/// existence, and (when `available_bytes` is given) sufficient single- or dual-partition capacity.
pub fn preflight_iso(
    iso_path: &Path,
    payload: &GeneratedPayload,
    available_bytes: Option<u64>,
) -> Result<IsoAnalysis, UsbError> {
    let (analysis, entries) = analyze(iso_path)?;
    let _ = preflight_analyzed(
        &analysis,
        &entries,
        iso_path,
        payload,
        available_bytes,
        None,
    )?;
    Ok(analysis)
}

/// Pre-flight an ISO + [`GeneratedPayload`] + [`UsbWriteOptions`] (including optional `GFLCACHE`
/// offline package/Flatpak partition sizing) against `raw_device_bytes` **before** opening or
/// erasing a physical USB drive.
pub fn preflight_iso_with_options(
    iso_path: &Path,
    payload: &GeneratedPayload,
    raw_device_bytes: Option<u64>,
    options: &UsbWriteOptions,
) -> Result<IsoAnalysis, UsbError> {
    let (analysis, entries) = analyze(iso_path)?;
    let candidate_layout = options
        .force_layout
        .unwrap_or(select_usb_layout(&analysis)?);

    let usable_opt = raw_device_bytes.map(|b| (b / gpt::LBA) * gpt::LBA);
    let effective_avail =
        usable_opt.map(
            |usable| match (candidate_layout, options.max_single_fat32_bytes) {
                (UsbLayout::SingleFat32, Some(cap)) => usable.min(cap),
                _ => usable,
            },
        );

    let (layout, _, _) = preflight_analyzed(
        &analysis,
        &entries,
        iso_path,
        payload,
        effective_avail,
        options.force_layout,
    )?;

    let cache_part_bytes = if let Some(ref cache_dir) = options.offline_cache_dir {
        let c_entries = collect_offline_cache_entries(cache_dir)?;
        if c_entries.is_empty() {
            None
        } else {
            Some(offline_cache_partition_bytes(&c_entries)?)
        }
    } else {
        None
    };

    if let (Some(usable_bytes), Some(c_bytes)) = (usable_opt, cache_part_bytes) {
        let total_lbas = usable_bytes / gpt::LBA;
        if total_lbas < 128 {
            return Err(UsbError::Layout(format!(
                "target USB capacity ({usable_bytes} bytes) is too small for GPT partition table"
            )));
        }
        let (_, last_usable_lba) = gpt::usable_range(total_lbas);
        let max_aligned_last_lba = ((last_usable_lba + 1) / 2048)
            .saturating_mul(2048)
            .saturating_sub(1);
        let overlay_bytes: u64 = payload
            .overlay_files
            .iter()
            .map(|f| f.contents.len() as u64)
            .sum::<u64>()
            .saturating_add(64 * 1024);
        let cache_lbas = c_bytes / gpt::LBA;
        let gib = 1024.0 * 1024.0 * 1024.0;

        match layout {
            UsbLayout::SingleFat32 => {
                let mut p1 = gpt::single_partition(total_lbas, gpt::BASIC_DATA, VOLUME_LABEL);
                let effective_cap = single_fat32_p1_bytes_with_cache(
                    &analysis,
                    overlay_bytes,
                    options.max_single_fat32_bytes,
                );
                let cap_last = p1
                    .first_lba
                    .saturating_add(effective_cap / gpt::LBA)
                    .saturating_sub(1);
                if p1.last_lba > cap_last && cap_last >= p1.first_lba {
                    p1.last_lba = cap_last;
                }
                let p2_first = p1.last_lba + 1;
                let p2_last = p2_first.saturating_add(cache_lbas).saturating_sub(1);
                if p2_last > max_aligned_last_lba {
                    let needed_bytes = (p2_last + 35) * gpt::LBA;
                    return Err(UsbError::Layout(format!(
                        "target USB capacity ({:.2} GiB) is too small for ISO + GFLCACHE offline packages ({:.2} GiB required)",
                        usable_bytes as f64 / gib,
                        needed_bytes as f64 / gib
                    )));
                }
            }
            UsbLayout::DualEspIso9660 => {
                let base_parts = gpt::dual_partitions(
                    total_lbas,
                    DUAL_ESP_BYTES,
                    gpt::EFI_SYSTEM,
                    DUAL_ESP_LABEL,
                    gpt::LINUX_FILESYSTEM_DATA,
                    VOLUME_LABEL,
                )?;
                let mut p2_last = base_parts[1].last_lba;
                let p2_target_bytes = dual_iso_p2_bytes(&analysis, overlay_bytes);
                let p2_cap_last = base_parts[1]
                    .first_lba
                    .saturating_add(p2_target_bytes / gpt::LBA)
                    .saturating_sub(1);
                if p2_last > p2_cap_last && p2_cap_last >= base_parts[1].first_lba {
                    p2_last = p2_cap_last;
                }
                let p3_first = p2_last + 1;
                let p3_last = p3_first.saturating_add(cache_lbas).saturating_sub(1);
                if p3_last > max_aligned_last_lba {
                    let needed_bytes = (p3_last + 35) * gpt::LBA;
                    return Err(UsbError::Layout(format!(
                        "target USB capacity ({:.2} GiB) is too small for ISO + GFLCACHE offline packages ({:.2} GiB required)",
                        usable_bytes as f64 / gib,
                        needed_bytes as f64 / gib
                    )));
                }
            }
        }
    }

    Ok(analysis)
}

/// Copy the ISO tree + overlay into `target` and write the regenerated GRUB configs.
pub fn populate<T: TargetFs>(
    target: &mut T,
    iso_path: &Path,
    analysis: &IsoAnalysis,
    entries: &[IsoEntry],
    payload: &GeneratedPayload,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    populate_inner(target, iso_path, analysis, entries, payload, None, progress)
}

fn populate_inner<T: TargetFs>(
    target: &mut T,
    iso_path: &Path,
    analysis: &IsoAnalysis,
    entries: &[IsoEntry],
    payload: &GeneratedPayload,
    mut manifest_plan: Option<&mut FlashDigestManifestPlan>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    let layout = select_usb_layout(analysis)?;
    for e in entries {
        check_posix_rel_path(&e.path)?;
    }
    for f in &payload.overlay_files {
        check_rel_path(&f.path)?;
    }
    let (best_grub_source, grub_plan) = resolve_grub_source(iso_path, entries, payload)?;

    let grub_targets: Vec<String> = payload
        .boot_menu
        .grub_cfg_paths
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect();
    let total = analysis.total_file_bytes
        + payload
            .overlay_files
            .iter()
            .map(|f| f.contents.len() as u64)
            .sum::<u64>();
    let mut done = 0u64;
    let mut files = 0usize;

    for e in entries.iter().filter(|e| e.is_dir) {
        target.create_dir_all(&e.path)?;
    }
    for e in entries.iter().filter(|e| !e.is_dir) {
        if grub_targets.contains(&e.path.to_ascii_lowercase()) {
            continue; // regenerated below
        }
        progress(WriteProgress {
            bytes_done: done,
            bytes_total: total.max(done),
            current: e.path.clone(),
        });
        let r = iso::IsoFileReader::open(iso_path, e)?;
        if let Some(ref mut plan) = manifest_plan
            && plan.should_hash_iso_entry(&e.path)
        {
            let mut tee = Sha256TeeReader::new(r);
            target.write_file(&e.path, &mut tee, e.size)?;
            plan.record_digest(&e.path, tee.finalize_hex());
        } else {
            let mut r = r;
            target.write_file(&e.path, &mut r, e.size)?;
        }
        done += e.size;
        files += 1;
    }

    for f in &payload.overlay_files {
        if let Some(d) = parent_of(&f.path) {
            target.create_dir_all(d)?;
        }
        target.write_file(&f.path, &mut f.contents.as_slice(), f.contents.len() as u64)?;
        done += f.contents.len() as u64;
        files += 1;
    }

    let grub_outputs =
        render_grub_outputs(analysis, payload, best_grub_source.as_deref(), &grub_plan);
    let mut grub_written = Vec::with_capacity(grub_outputs.len());
    for (path, rendered) in grub_outputs {
        if let Some(d) = parent_of(&path) {
            target.create_dir_all(d)?;
        }
        target.write_file(&path, &mut rendered.as_bytes(), rendered.len() as u64)?;
        done += rendered.len() as u64;
        grub_written.push(path);
        files += 1;
    }

    let final_total = total.max(done);
    progress(WriteProgress {
        bytes_done: final_total,
        bytes_total: final_total,
        current: String::new(),
    });

    Ok(WriteReport {
        analysis: analysis.clone(),
        layout,
        files_written: files,
        bytes_written: done,
        grub_cfgs_written: grub_written,
        offline_cache_partition: None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EspBootTier {
    /// Tier 0: `efi/**` — mandatory UEFI bootloaders (`BOOTX64.EFI`, `grubx64.efi`, etc.).
    Tier0Efi,
    /// Tier 1: `boot/grub/**` and `boot/grub2/**` — GRUB modules, fonts, and themes.
    Tier1Grub,
    /// Tier 2: other `boot/**` opportunistic small files if ESP space remains.
    Tier2BootOther,
}

struct DualEspSpec<'a> {
    part_offset: u64,
    part_len: u64,
    iso_path: &'a Path,
    analysis: &'a IsoAnalysis,
    entries: &'a [IsoEntry],
    payload: &'a GeneratedPayload,
    best_grub_source: Option<&'a str>,
    grub_plan: &'a [GrubTargetPlan],
}

/// Populate Partition 1 (`GFLBOOT`, `96 MiB` FAT32) in [`UsbLayout::DualEspIso9660`]:
/// copies Tier 0 (`efi/**` — mandatory UEFI loaders, failing closed if oversized),
/// Tier 1 (`boot/grub/**` and `boot/grub2/**`), and Tier 2 (`boot/**` opportunistic small files,
/// skipping VFAT-prohibited names since Partition 2's Rock Ridge ISO 9660 volume holds the
/// authoritative `/boot` tree), plus `gfl/README.txt` + `gfl/intent.redacted.json` and all
/// regenerated GRUB configs (which start with `search --no-floppy --set=root --label GOFORLINUX`).
fn populate_dual_esp<W: Write + Seek>(dev: &mut W, spec: &DualEspSpec<'_>) -> Result<(), UsbError> {
    let DualEspSpec {
        part_offset,
        part_len,
        iso_path,
        analysis,
        entries,
        payload,
        best_grub_source,
        grub_plan,
    } = *spec;
    let mut esp = Fat32Builder::new(
        dev,
        part_offset,
        part_len,
        DUAL_ESP_LABEL,
        &format!("{}:esp", payload.distro_id),
    )?;

    let grub_targets: Vec<String> = payload
        .boot_menu
        .grub_cfg_paths
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect();

    validate_tier0_efi_budget(entries, &grub_targets)?;

    for e in entries.iter().filter(|e| e.is_dir) {
        let lower = e.path.to_ascii_lowercase();
        let is_efi_dir = lower == "efi" || lower.starts_with("efi/");
        let is_safe_boot_dir =
            (lower == "boot" || lower.starts_with("boot/")) && is_vfat_safe_rel_path(&e.path);
        if is_efi_dir || is_safe_boot_dir {
            esp.create_dir_all(&e.path)?;
        }
    }

    let classify_esp_tier = |e: &IsoEntry| -> Option<EspBootTier> {
        if e.is_dir {
            return None;
        }
        let lower = e.path.to_ascii_lowercase();
        if grub_targets.contains(&lower) {
            return None;
        }
        if lower.starts_with("efi/") {
            Some(EspBootTier::Tier0Efi)
        } else if lower.starts_with("boot/grub/") || lower.starts_with("boot/grub2/") {
            Some(EspBootTier::Tier1Grub)
        } else if lower.starts_with("boot/") {
            Some(EspBootTier::Tier2BootOther)
        } else {
            None
        }
    };

    // Tier 0 (`efi/**` — mandatory UEFI loaders): copied FIRST; fails closed if oversized.
    let mut esp_used = 0u64;
    for e in entries {
        if classify_esp_tier(e) != Some(EspBootTier::Tier0Efi) {
            continue;
        }
        if e.size > MAX_ESP_BOOT_FILE_BYTES {
            return Err(UsbError::Layout(format!(
                "mandatory UEFI loader `{}` ({} bytes) exceeds {} MiB ESP single-file limit",
                e.path,
                e.size,
                MAX_ESP_BOOT_FILE_BYTES / (1024 * 1024)
            )));
        }
        if esp_used.saturating_add(e.size) > MAX_ESP_BOOT_TOTAL_BYTES {
            return Err(UsbError::Layout(format!(
                "mandatory UEFI `EFI/` files exceed {} MiB ESP capacity budget at `{}` ({} bytes)",
                MAX_ESP_BOOT_TOTAL_BYTES / (1024 * 1024),
                e.path,
                e.size
            )));
        }
        if let Some(d) = parent_of(&e.path) {
            esp.create_dir_all(d)?;
        }
        let mut r = iso::IsoFileReader::open(iso_path, e)?;
        esp.write_file(&e.path, &mut r, e.size)?;
        esp_used += e.size;
    }

    // Tier 1 (`boot/grub/**`, `boot/grub2/**`) then Tier 2 (`boot/**` opportunistic small files):
    // skip files with VFAT-prohibited names or files that exceed remaining ESP budget.
    for tier in [EspBootTier::Tier1Grub, EspBootTier::Tier2BootOther] {
        for e in entries {
            if classify_esp_tier(e) != Some(tier) {
                continue;
            }
            if !is_vfat_safe_rel_path(&e.path) {
                continue;
            }
            if e.size > MAX_ESP_BOOT_FILE_BYTES
                || esp_used.saturating_add(e.size) > MAX_ESP_BOOT_TOTAL_BYTES
            {
                continue;
            }
            if let Some(d) = parent_of(&e.path) {
                esp.create_dir_all(d)?;
            }
            let mut r = iso::IsoFileReader::open(iso_path, e)?;
            esp.write_file(&e.path, &mut r, e.size)?;
            esp_used += e.size;
        }
    }

    for f in &payload.overlay_files {
        if f.path.eq_ignore_ascii_case("gfl/README.txt")
            || f.path.eq_ignore_ascii_case("gfl/intent.redacted.json")
        {
            if let Some(d) = parent_of(&f.path) {
                esp.create_dir_all(d)?;
            }
            esp.write_file(&f.path, &mut f.contents.as_slice(), f.contents.len() as u64)?;
        }
    }

    let grub_outputs = render_grub_outputs(analysis, payload, best_grub_source, grub_plan);
    let has_efi_boot_cfg = grub_outputs
        .iter()
        .any(|(p, _)| p.eq_ignore_ascii_case("EFI/BOOT/grub.cfg"));
    let first_rendered = grub_outputs.first().map(|(_, c)| c.clone());

    for (path, rendered) in &grub_outputs {
        if let Some(d) = parent_of(path) {
            esp.create_dir_all(d)?;
        }
        esp.write_file(path, &mut rendered.as_bytes(), rendered.len() as u64)?;
    }
    if !has_efi_boot_cfg && let Some(rendered) = first_rendered {
        esp.create_dir_all("EFI/BOOT")?;
        esp.write_file(
            "EFI/BOOT/grub.cfg",
            &mut rendered.as_bytes(),
            rendered.len() as u64,
        )?;
    }

    esp.finish()?;
    Ok(())
}

/// Populate a mounted, freshly formatted FAT32 volume directory (e.g. `E:\`).
///
/// Only supports `< 4 GiB` ISOs ([`UsbLayout::SingleFat32`]); for `>= 4 GiB` ISOs, use
/// [`write_usb_device`] or [`build_virtual_usb`].
pub fn write_to_directory(
    iso_path: &Path,
    payload: &GeneratedPayload,
    mount_root: &Path,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    let (analysis, entries) = analyze(iso_path)?;
    check_fat32_single_layout(&analysis)?;
    let mut t = DirTarget::new(mount_root);
    populate(&mut t, iso_path, &analysis, &entries, payload, progress)
}

/// Size a disk image for the given [`UsbLayout`] (+ overlay + filesystem overhead + headroom).
pub fn image_size_for_layout(a: &IsoAnalysis, overlay_bytes: u64, layout: UsbLayout) -> u64 {
    let mib = 1024 * 1024;
    let data = a.total_file_bytes + overlay_bytes;
    match layout {
        UsbLayout::SingleFat32 => {
            let cluster = 32 * 1024u64;
            let slack = (a.file_count as u64 + a.dir_count as u64 + 64) * cluster;
            let raw = data + data / 50 + slack + 64 * mib;
            raw.div_ceil(mib).max(96) * mib
        }
        UsbLayout::DualEspIso9660 => {
            let iso_meta = (a.file_count as u64 * 2 + a.dir_count as u64 + 128) * ISO_SECTOR;
            let raw = DUAL_ESP_BYTES + data + iso_meta + 32 * mib;
            raw.div_ceil(mib).max(128) * mib
        }
    }
}

/// Shared Partition 1 sizing for `SingleFat32` when a trailing `GFLCACHE` partition is appended.
fn single_fat32_p1_bytes_with_cache(
    analysis: &IsoAnalysis,
    overlay_bytes: u64,
    max_single_fat32_bytes: Option<u64>,
) -> u64 {
    let mib = 1024 * 1024u64;
    let p1_needed = (image_size_for_layout(analysis, overlay_bytes, UsbLayout::SingleFat32)
        + 64 * mib)
        .div_ceil(mib)
        * mib;
    max_single_fat32_bytes.map_or(p1_needed, |cap| cap.min(p1_needed))
}

/// Shared Partition 2 sizing for `DualEspIso9660` (ISO 9660 Level 3 volume).
fn dual_iso_p2_bytes(analysis: &IsoAnalysis, overlay_bytes: u64) -> u64 {
    let mib = 1024 * 1024u64;
    (image_size_for_layout(analysis, overlay_bytes, UsbLayout::DualEspIso9660)
        .saturating_sub(DUAL_ESP_BYTES)
        + 32 * mib)
        .div_ceil(mib)
        * mib
}

/// Shared total virtual-disk image size calculation matching `preflight` and `write_usb_device`
/// identically for both `SingleFat32` and `DualEspIso9660`, with or without `GFLCACHE`.
fn virtual_usb_image_size(
    analysis: &IsoAnalysis,
    overlay_bytes: u64,
    layout: UsbLayout,
    cache_part_bytes: u64,
) -> u64 {
    let mib = 1024 * 1024u64;
    if cache_part_bytes == 0 {
        return image_size_for_layout(analysis, overlay_bytes, layout);
    }
    // 1 MiB GPT primary header/alignment + 1 MiB backup GPT tail + 2 MiB margin for
    // `gfl/flash-manifest.json` JSON sizing difference vs preflight estimate.
    let gpt_and_manifest_overhead = 4 * mib;
    match layout {
        UsbLayout::SingleFat32 => single_fat32_p1_bytes_with_cache(analysis, overlay_bytes, None)
            .saturating_add(cache_part_bytes)
            .saturating_add(gpt_and_manifest_overhead),
        UsbLayout::DualEspIso9660 => DUAL_ESP_BYTES
            .saturating_add(dual_iso_p2_bytes(analysis, overlay_bytes))
            .saturating_add(cache_part_bytes)
            .saturating_add(gpt_and_manifest_overhead),
    }
}

/// Size a disk image for the ISO contents (+ overlay + FAT32 or Dual ESP/ISO9660 headroom).
pub fn image_size_for(a: &IsoAnalysis, overlay_bytes: u64) -> u64 {
    let layout = if a.oversized_files.is_empty() {
        UsbLayout::SingleFat32
    } else {
        UsbLayout::DualEspIso9660
    };
    image_size_for_layout(a, overlay_bytes, layout)
}

/// Stream a complete bootable GPT + [`UsbLayout`] (`SingleFat32` or `DualEspIso9660`) image
/// onto a raw block device or disk image file through [`AlignedSectorDevice`].
pub fn write_usb_device<D: Read + Write + Seek>(
    dev: D,
    device_bytes: u64,
    sector_align: usize,
    iso_path: &Path,
    payload: &GeneratedPayload,
    max_single_fat32_bytes: Option<u64>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    write_usb_device_with_options(
        dev,
        device_bytes,
        sector_align,
        iso_path,
        payload,
        UsbWriteOptions {
            max_single_fat32_bytes,
            force_layout: None,
            iso9660_max_extent_bytes: None,
            offline_cache_dir: None,
            cancel: None,
        },
        progress,
    )
}

/// Same as [`write_usb_device`], with configurable [`UsbWriteOptions`] (layout override and
/// Level 3 extent split threshold for deterministic integration tests).
pub fn write_usb_device_with_options<D: Read + Write + Seek>(
    dev: D,
    device_bytes: u64,
    sector_align: usize,
    iso_path: &Path,
    payload: &GeneratedPayload,
    options: UsbWriteOptions,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    let cancel = options.cancel.clone();
    write_usb_device_with_options_inner(
        CancellableDevice {
            inner: dev,
            cancel: cancel.clone(),
        },
        device_bytes,
        sector_align,
        iso_path,
        payload,
        options,
        progress,
    )
    .map_err(|e| map_cancelled_err(e, cancel.as_ref()))
}

fn write_usb_device_with_options_inner<D: Read + Write + Seek>(
    dev: D,
    device_bytes: u64,
    sector_align: usize,
    iso_path: &Path,
    payload: &GeneratedPayload,
    options: UsbWriteOptions,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    if options
        .cancel
        .as_ref()
        .is_some_and(|c| c.load(Ordering::Relaxed))
    {
        return Err(UsbError::Cancelled);
    }
    let align = sector_align.max(512);
    if !align.is_power_of_two() {
        return Err(UsbError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("sector_align ({sector_align}) must be a power of two"),
        )));
    }
    let usable_bytes = (device_bytes / gpt::LBA) * gpt::LBA;

    let (analysis, entries) = analyze(iso_path)?;
    let candidate_layout = options
        .force_layout
        .unwrap_or(select_usb_layout(&analysis)?);
    let effective_avail = match (candidate_layout, options.max_single_fat32_bytes) {
        (UsbLayout::SingleFat32, Some(cap)) => usable_bytes.min(cap),
        _ => usable_bytes,
    };
    let (layout, best_grub_source, grub_plan) = preflight_analyzed(
        &analysis,
        &entries,
        iso_path,
        payload,
        Some(effective_avail),
        options.force_layout,
    )?;

    let cache_plan = if let Some(ref cache_dir) = options.offline_cache_dir {
        let c_entries = collect_offline_cache_entries(cache_dir)?;
        if c_entries.is_empty() {
            None
        } else {
            let part_bytes = offline_cache_partition_bytes(&c_entries)?;
            let raw_bytes: u64 = c_entries.iter().map(|(_, _, sz)| *sz).sum();
            Some((cache_dir.clone(), c_entries, part_bytes, raw_bytes))
        }
    } else {
        None
    };

    // Zero-I/O manifest planner: determines exact JSON size via 64-hex placeholders and
    // collects real SHA-256 digests on the fly while streaming ISO & GFLCACHE files once.
    let mut manifest_plan = FlashDigestManifestPlan::build(
        &analysis,
        &entries,
        payload,
        layout,
        best_grub_source.as_deref(),
        &grub_plan,
        cache_plan.as_ref().map(|(_, ce, _, _)| ce.as_slice()),
    )?;

    let overlay_bytes: u64 = payload
        .overlay_files
        .iter()
        .map(|f| f.contents.len() as u64)
        .sum::<u64>()
        .saturating_add(manifest_plan.expected_json_bytes());

    let mut aligned = AlignedSectorDevice::new(dev, usable_bytes, align)?;
    let total_lbas = usable_bytes / gpt::LBA;
    let (_, last_usable_lba) = gpt::usable_range(total_lbas);
    let max_aligned_last_lba = ((last_usable_lba + 1) / 2048)
        .saturating_mul(2048)
        .saturating_sub(1);

    // Scrub pre-partition gap (`LBA 34..2048`, including LBA 64 / 32 KiB) so any stale whole-disk
    // hybrid ISO 9660 `\x01CD001\x01` PVD from prior `dd`/Etcher/Rufus flashes is completely wiped
    // before writing the new GPT (matching `restore.rs`).
    let scrub_gap_len = ((2048u64 - 34) * gpt::LBA) as usize;
    let scrub_zero = vec![0u8; scrub_gap_len];

    let report = match layout {
        UsbLayout::SingleFat32 => {
            let mut part = gpt::single_partition(total_lbas, gpt::BASIC_DATA, VOLUME_LABEL);
            if let Some(cap) = options.max_single_fat32_bytes {
                let cap_aligned_lbas = ((cap / gpt::LBA) / 2048) * 2048;
                if cap_aligned_lbas > 0 {
                    let max_last = part.first_lba + cap_aligned_lbas - 1;
                    if part.last_lba > max_last {
                        part.last_lba = max_last;
                    }
                }
            }

            let mut parts_vec = vec![part.clone()];
            let mut cache_part_range = None;
            if let Some((_, _, cache_part_bytes, _)) = &cache_plan {
                let effective_p1_bytes = single_fat32_p1_bytes_with_cache(
                    &analysis,
                    overlay_bytes,
                    options.max_single_fat32_bytes,
                );
                let p1_last = parts_vec[0]
                    .first_lba
                    .saturating_add(effective_p1_bytes / gpt::LBA)
                    .saturating_sub(1);
                let cache_lbas = cache_part_bytes / gpt::LBA;
                let p2_first = p1_last + 1;
                let p2_last = p2_first.saturating_add(cache_lbas).saturating_sub(1);
                if p2_last > max_aligned_last_lba {
                    return Err(UsbError::Layout(format!(
                        "USB drive ({usable_bytes} bytes) is too small for ISO + GFLCACHE offline packages"
                    )));
                }
                parts_vec[0].last_lba = p1_last;
                parts_vec.push(gpt::GptPartition {
                    type_guid: gpt::BASIC_DATA,
                    name: OFFLINE_CACHE_LABEL.into(),
                    first_lba: p2_first,
                    last_lba: p2_last,
                });
                cache_part_range = Some((p2_first, *cache_part_bytes));
            }

            let start = parts_vec[0].first_lba * gpt::LBA;
            let len = (parts_vec[0].last_lba - parts_vec[0].first_lba + 1) * gpt::LBA;
            if len > 2 * 1024 * 1024 * 1024 * 1024 {
                return Err(UsbError::Layout(format!(
                    "FAT32 partition length ({len} bytes) exceeds 2 TiB FAT32 limit"
                )));
            }

            aligned.seek(std::io::SeekFrom::Start(34 * gpt::LBA))?;
            aligned.write_all(&scrub_zero)?;
            gpt::write_gpt(&mut aligned, total_lbas, &parts_vec, &payload.distro_id)?;

            let cache_raw_bytes = cache_plan.as_ref().map_or(0u64, |(_, _, _, raw)| *raw);
            let iso_plus_overlay_total = analysis.total_file_bytes.saturating_add(overlay_bytes);
            let grand_total = iso_plus_overlay_total.saturating_add(cache_raw_bytes);

            // Write GFLCACHE first (when present) so its verified SHA-256 digests are collected
            // on the fly before `gfl/flash-manifest.json` is written onto Partition 1.
            let (cache_files_written, cache_bytes_written, cache_part_written) =
                if let (Some((cache_root, c_entries, _, _)), Some((c_first_lba, c_len))) =
                    (&cache_plan, cache_part_range)
                {
                    let spec = OfflineCachePartitionSpec {
                        part_offset: c_first_lba * gpt::LBA,
                        part_len: c_len,
                        distro_id: &payload.distro_id,
                        cache_root,
                        entries: c_entries,
                        cancel_flag: options.cancel.as_deref(),
                        base_done: 0,
                        grand_total,
                    };
                    let (cf, cb) = populate_offline_cache_partition(
                        &mut aligned,
                        &spec,
                        Some(&mut manifest_plan.verified_files),
                        progress,
                    )?;
                    (cf, cb, Some((c_first_lba, c_len)))
                } else {
                    (0, 0, None)
                };

            let mut part1_progress = |mut p: WriteProgress| {
                if cache_bytes_written > 0 {
                    p.bytes_done = p.bytes_done.saturating_add(cache_bytes_written);
                    p.bytes_total = p.bytes_total.saturating_add(cache_bytes_written);
                }
                progress(p);
            };
            let mut builder =
                Fat32Builder::new(&mut aligned, start, len, VOLUME_LABEL, &payload.distro_id)?;
            let mut r = populate_inner(
                &mut builder,
                iso_path,
                &analysis,
                &entries,
                payload,
                Some(&mut manifest_plan),
                &mut part1_progress,
            )?;
            let flash_manifest = manifest_plan.finish()?;
            let flash_manifest_bytes = serde_json::to_vec_pretty(&flash_manifest).map_err(|e| {
                UsbError::Layout(format!("failed to serialize flash manifest: {e}"))
            })?;
            builder.create_dir_all("gfl")?;
            builder.write_file(
                FLASH_MANIFEST_PATH,
                &mut flash_manifest_bytes.as_slice(),
                flash_manifest_bytes.len() as u64,
            )?;
            r.files_written += 1 + cache_files_written;
            r.bytes_written += flash_manifest_bytes.len() as u64 + cache_bytes_written;
            r.layout = UsbLayout::SingleFat32;
            r.offline_cache_partition = cache_part_written;
            builder.finish()?;
            r
        }
        UsbLayout::DualEspIso9660 => {
            let base_parts = gpt::dual_partitions(
                total_lbas,
                DUAL_ESP_BYTES,
                gpt::EFI_SYSTEM,
                DUAL_ESP_LABEL,
                gpt::LINUX_FILESYSTEM_DATA,
                VOLUME_LABEL,
            )?;
            let mut parts_vec = base_parts.to_vec();
            let p2_target_bytes = dual_iso_p2_bytes(&analysis, overlay_bytes);
            let p2_cap_last = parts_vec[1]
                .first_lba
                .saturating_add(p2_target_bytes / gpt::LBA)
                .saturating_sub(1);
            if parts_vec[1].last_lba > p2_cap_last && p2_cap_last >= parts_vec[1].first_lba {
                parts_vec[1].last_lba = p2_cap_last;
            }

            let mut cache_part_range = None;
            if let Some((_, _, cache_part_bytes, _)) = &cache_plan {
                let cache_lbas = cache_part_bytes / gpt::LBA;
                let p3_first = parts_vec[1].last_lba + 1;
                let p3_last = p3_first.saturating_add(cache_lbas).saturating_sub(1);
                if p3_last > max_aligned_last_lba {
                    return Err(UsbError::Layout(format!(
                        "USB drive ({usable_bytes} bytes) is too small for DualEspIso9660 + GFLCACHE ({cache_part_bytes} bytes)"
                    )));
                }
                parts_vec.push(gpt::GptPartition {
                    type_guid: gpt::BASIC_DATA,
                    name: OFFLINE_CACHE_LABEL.into(),
                    first_lba: p3_first,
                    last_lba: p3_last,
                });
                cache_part_range = Some((p3_first, *cache_part_bytes));
            }

            if let Some(max_ext) = options.iso9660_max_extent_bytes
                && (max_ext == 0 || !max_ext.is_multiple_of(iso9660::ISO_SECTOR))
            {
                return Err(UsbError::Layout(format!(
                    "iso9660_max_extent_bytes ({max_ext}) must be a non-zero multiple of 2048"
                )));
            }

            aligned.seek(std::io::SeekFrom::Start(34 * gpt::LBA))?;
            aligned.write_all(&scrub_zero)?;
            gpt::write_gpt(&mut aligned, total_lbas, &parts_vec, &payload.distro_id)?;

            let cache_raw_bytes = cache_plan.as_ref().map_or(0u64, |(_, _, _, raw)| *raw);
            let iso_plus_overlay_total = analysis.total_file_bytes.saturating_add(overlay_bytes);
            let grand_total = iso_plus_overlay_total.saturating_add(cache_raw_bytes);

            // Write GFLCACHE first (when present) so its verified SHA-256 digests are collected
            // on the fly before `gfl/flash-manifest.json` is written onto Partition 2.
            let (cache_files_written, cache_bytes_written, cache_part_written) =
                if let (Some((cache_root, c_entries, _, _)), Some((c_first_lba, c_len))) =
                    (&cache_plan, cache_part_range)
                {
                    let spec = OfflineCachePartitionSpec {
                        part_offset: c_first_lba * gpt::LBA,
                        part_len: c_len,
                        distro_id: &payload.distro_id,
                        cache_root,
                        entries: c_entries,
                        cancel_flag: options.cancel.as_deref(),
                        base_done: 0,
                        grand_total,
                    };
                    let (cf, cb) = populate_offline_cache_partition(
                        &mut aligned,
                        &spec,
                        Some(&mut manifest_plan.verified_files),
                        progress,
                    )?;
                    (cf, cb, Some((c_first_lba, c_len)))
                } else {
                    (0, 0, None)
                };

            let p1_start = parts_vec[0].first_lba * gpt::LBA;
            let p1_len = (parts_vec[0].last_lba - parts_vec[0].first_lba + 1) * gpt::LBA;
            populate_dual_esp(
                &mut aligned,
                &DualEspSpec {
                    part_offset: p1_start,
                    part_len: p1_len,
                    iso_path,
                    analysis: &analysis,
                    entries: &entries,
                    payload,
                    best_grub_source: best_grub_source.as_deref(),
                    grub_plan: &grub_plan,
                },
            )?;

            let p2_start = parts_vec[1].first_lba * gpt::LBA;
            let p2_len = (parts_vec[1].last_lba - parts_vec[1].first_lba + 1) * gpt::LBA;
            let mut iso_builder =
                Iso9660Builder::new(&mut aligned, p2_start, p2_len, VOLUME_LABEL)?;
            if let Some(max_ext) = options.iso9660_max_extent_bytes {
                iso_builder = iso_builder.with_max_extent_bytes(max_ext)?;
            }
            let mut part2_progress = |mut p: WriteProgress| {
                if cache_bytes_written > 0 {
                    p.bytes_done = p.bytes_done.saturating_add(cache_bytes_written);
                    p.bytes_total = p.bytes_total.saturating_add(cache_bytes_written);
                }
                progress(p);
            };
            let mut r = populate_inner(
                &mut iso_builder,
                iso_path,
                &analysis,
                &entries,
                payload,
                Some(&mut manifest_plan),
                &mut part2_progress,
            )?;
            let flash_manifest = manifest_plan.finish()?;
            let flash_manifest_bytes = serde_json::to_vec_pretty(&flash_manifest).map_err(|e| {
                UsbError::Layout(format!("failed to serialize flash manifest: {e}"))
            })?;
            iso_builder.create_dir_all("gfl")?;
            iso_builder.write_file(
                FLASH_MANIFEST_PATH,
                &mut flash_manifest_bytes.as_slice(),
                flash_manifest_bytes.len() as u64,
            )?;
            r.files_written += 1 + cache_files_written;
            r.bytes_written += flash_manifest_bytes.len() as u64 + cache_bytes_written;
            r.layout = UsbLayout::DualEspIso9660;
            r.offline_cache_partition = cache_part_written;
            iso_builder.finish()?;
            r
        }
    };

    aligned.flush()?;
    Ok(report)
}

/// Build a complete GPT UEFI disk image (`SingleFat32` or `DualEspIso9660`) without root privileges.
pub fn build_virtual_usb(
    iso_path: &Path,
    payload: &GeneratedPayload,
    out_img: &Path,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    build_virtual_usb_with_cache(iso_path, payload, out_img, None, progress)
}

/// Same as [`build_virtual_usb`], optionally appending a `GFLCACHE` offline package partition
/// populated from `offline_cache_dir`.
pub fn build_virtual_usb_with_cache(
    iso_path: &Path,
    payload: &GeneratedPayload,
    out_img: &Path,
    offline_cache_dir: Option<&Path>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    build_virtual_usb_with_cache_cancellable(
        iso_path,
        payload,
        out_img,
        offline_cache_dir,
        None,
        progress,
    )
}

/// Same as [`build_virtual_usb_with_cache`] with cooperative cancellation checked at every device I/O boundary.
pub fn build_virtual_usb_with_cache_cancellable(
    iso_path: &Path,
    payload: &GeneratedPayload,
    out_img: &Path,
    offline_cache_dir: Option<&Path>,
    cancel: Option<Arc<AtomicBool>>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    let (analysis, entries) = analyze(iso_path)?;
    let layout = select_usb_layout(&analysis)?;
    let _ = preflight_analyzed(&analysis, &entries, iso_path, payload, None, Some(layout))?;
    let overlay: u64 = payload
        .overlay_files
        .iter()
        .map(|f| f.contents.len() as u64)
        .sum::<u64>()
        .saturating_add(64 * 1024);
    let cache_part_bytes = if let Some(dir) = offline_cache_dir {
        let c_entries = collect_offline_cache_entries(dir)?;
        if c_entries.is_empty() {
            0
        } else {
            offline_cache_partition_bytes(&c_entries)?
        }
    } else {
        0
    };
    let size = virtual_usb_image_size(&analysis, overlay, layout, cache_part_bytes);

    if let Some(parent) = out_img.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(out_img)?;
    file.set_len(size)?;
    let report = write_usb_device_with_options(
        &file,
        size,
        512,
        iso_path,
        payload,
        UsbWriteOptions {
            max_single_fat32_bytes: None,
            force_layout: None,
            iso9660_max_extent_bytes: None,
            offline_cache_dir: offline_cache_dir.map(Path::to_path_buf),
            cancel,
        },
        progress,
    )?;
    file.sync_all()?;
    Ok(report)
}

/// Read a file back from a FAT32 partition inside an image (verification helper).
pub fn read_file_from_image(
    img: &Path,
    part_offset: u64,
    part_len: u64,
    path: &str,
) -> Result<Vec<u8>, UsbError> {
    let file = OpenOptions::new().read(true).open(img)?;
    let fs = fatfs::FileSystem::new(
        ReadOnlyFatSlice::new(&file, part_offset, part_len),
        fatfs::FsOptions::new(),
    )?;
    let mut buf = Vec::new();
    fs.root_dir().open_file(path)?.read_to_end(&mut buf)?;
    Ok(buf)
}

/// Read a file back from an ISO 9660 + Rock Ridge partition inside an image (verification helper).
pub fn read_file_from_iso_image(
    img: &Path,
    part_offset: u64,
    part_len: u64,
    path: &str,
) -> Result<Vec<u8>, UsbError> {
    let file = OpenOptions::new().read(true).open(img)?;
    let iso = hadris_iso::read::IsoImage::open(PartitionSlice::new(file, part_offset, part_len))
        .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;
    let entry = iso
        .find_path(path)
        .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?
        .ok_or_else(|| {
            UsbError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("ISO path `{path}` not found"),
            ))
        })?;
    iso.read_file(&entry)
        .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Cursor, SeekFrom};

    fn dummy_payload() -> GeneratedPayload {
        GeneratedPayload {
            adapter_id: "ubuntu-autoinstall".into(),
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            volume_label: VOLUME_LABEL.into(),
            overlay_files: vec![],
            boot_menu: gfl_schema::BootMenu {
                grub_cfg_paths: vec!["boot/grub/grub.cfg".into()],
                timeout_secs: 10,
                default_kernel: "/casper/vmlinuz".into(),
                default_initrd: "/casper/initrd".into(),
                default_base_args: vec![],
                default_post_args: vec![],
                uses_triple_dash: true,
                entries: vec![],
            },
            vm_seed_label: "CIDATA".into(),
            vm_seed_files: vec![],
            vm_seed_kernel_args: vec![],
            ventoy_json: "{}".into(),
            ventoy_files: vec![],
        }
    }

    fn dummy_analysis() -> IsoAnalysis {
        IsoAnalysis {
            volume_label: "Ubuntu".into(),
            file_count: 1,
            dir_count: 1,
            total_file_bytes: 1024,
            largest_file: None,
            oversized_files: vec!["casper/filesystem.squashfs".into()],
            has_uefi_x64_loader: true,
            has_udf_descriptors: false,
            symlinks_skipped: 0,
        }
    }

    #[test]
    fn rejects_unsafe_overlay_paths() {
        for bad in [
            "/etc/passwd",
            "../x",
            "gfl/../../x",
            "C:/x",
            "a\\b",
            "",
            "gfl//x",
        ] {
            assert!(check_rel_path(bad).is_err(), "{bad}");
        }
        assert!(check_rel_path("gfl/seed/user-data").is_ok());
    }

    #[test]
    fn strips_grub_device_prefixes_for_iso_lookup() {
        assert_eq!(
            strip_grub_device_prefix("($root)/boot/x86_64/loader/linux"),
            "boot/x86_64/loader/linux"
        );
        assert_eq!(
            strip_grub_device_prefix("(cd0)/casper/vmlinuz"),
            "casper/vmlinuz"
        );
        assert_eq!(strip_grub_device_prefix("/casper/initrd"), "casper/initrd");
    }

    #[test]
    fn resolve_grub_source_validates_per_entry_kernel_and_initrd_overrides() {
        let tmp = tempfile::tempdir().unwrap();
        let fake_iso = tmp.path().join("stub.iso");
        std::fs::write(&fake_iso, b"stub").unwrap();

        let entries = vec![
            IsoEntry {
                path: "live/vmlinuz-6.12".into(),
                is_dir: false,
                size: 10,
                extents: vec![(0, 4)],
            },
            IsoEntry {
                path: "live/initrd.img-6.12".into(),
                is_dir: false,
                size: 10,
                extents: vec![(0, 4)],
            },
            IsoEntry {
                path: "d-i/gtk/vmlinuz".into(),
                is_dir: false,
                size: 10,
                extents: vec![(0, 4)],
            },
            IsoEntry {
                path: "d-i/gtk/initrd.gz".into(),
                is_dir: false,
                size: 10,
                extents: vec![(0, 4)],
            },
        ];

        let mut p = dummy_payload();
        p.boot_menu.default_kernel = "/live/vmlinuz-6.12".into();
        p.boot_menu.default_initrd = "/live/initrd.img-6.12".into();
        p.boot_menu.entries = vec![
            gfl_schema::BootEntry {
                kind: gfl_schema::BootEntryKind::SafeInstall,
                title: "Safe Install".into(),
                extra_args: vec![],
                kernel_override: Some("/d-i/gtk/vmlinuz".into()),
                initrd_override: Some("/d-i/gtk/initrd.gz".into()),
                extra_initrds: vec![],
                base_args_override: None,
            },
            gfl_schema::BootEntry::standard(gfl_schema::BootEntryKind::TryLive, "Try Live", vec![]),
        ];

        assert!(resolve_grub_source(&fake_iso, &entries, &p).is_ok());

        p.boot_menu.entries[0].initrd_override = Some("/d-i/gtk/missing-initrd.gz".into());
        let err = resolve_grub_source(&fake_iso, &entries, &p).unwrap_err();
        assert!(
            err.to_string().contains("missing-initrd.gz"),
            "missing initrd_override must fail closed: {err}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn ipc01_populate_offline_cache_partition_rejects_swapped_symlink_via_o_nofollow() {
        let tmp = tempfile::tempdir().unwrap();
        let host_secret = tmp.path().join("host-secret.txt");
        std::fs::write(&host_secret, b"TOP_SECRET_HOST_KEY").unwrap();

        let stage = tmp.path().join("stage");
        std::fs::create_dir_all(stage.join("direct")).unwrap();
        let pkg_path = stage.join("direct/chrome.deb");
        std::fs::write(&pkg_path, b"!<arch>\nBENIGN_PKG!").unwrap();

        let collected = collect_offline_cache_entries(&stage).unwrap();
        assert_eq!(collected.len(), 1);

        // Simulate TOCTOU attacker swapping `direct/chrome.deb` with a symlink to `host_secret`
        // right after `collect_offline_cache_entries` and before `populate_offline_cache_partition`.
        std::fs::remove_file(&pkg_path).unwrap();
        std::os::unix::fs::symlink(&host_secret, &pkg_path).unwrap();

        let mut disk = SparseMemDisk::new(128 * 1024 * 1024);
        let spec = OfflineCachePartitionSpec {
            part_offset: 0,
            part_len: 96 * 1024 * 1024,
            distro_id: "ubuntu",
            cache_root: &stage,
            entries: &collected,
            cancel_flag: None,
            base_done: 0,
            grand_total: 100,
        };
        let res = populate_offline_cache_partition(&mut disk, &spec, None, &mut |_| {});
        assert!(
            res.is_err(),
            "O_NOFOLLOW must reject TOCTOU-swapped symlink in staging directory"
        );
    }

    #[test]
    fn populate_dual_esp_fails_closed_when_tier0_efi_exceeds_file_or_total_budget() {
        let payload = dummy_payload();
        let analysis = dummy_analysis();
        let mut dev = Cursor::new(vec![0u8; DUAL_ESP_BYTES as usize]);

        // Single `EFI/**` file exceeding 64 MiB must return `Err(UsbError::Layout(...))`.
        let single_oversized = vec![IsoEntry {
            path: "EFI/BOOT/BOOTX64.EFI".into(),
            is_dir: false,
            size: MAX_ESP_BOOT_FILE_BYTES + 1,
            extents: vec![],
        }];
        let err = populate_dual_esp(
            &mut dev,
            &DualEspSpec {
                part_offset: 0,
                part_len: DUAL_ESP_BYTES,
                iso_path: Path::new("unused.iso"),
                analysis: &analysis,
                entries: &single_oversized,
                payload: &payload,
                best_grub_source: None,
                grub_plan: &[],
            },
        )
        .unwrap_err();
        assert!(matches!(err, UsbError::Layout(_)), "{err:?}");

        // Multiple `EFI/**` files whose sum exceeds 80 MiB must also return `Err(UsbError::Layout(...))`.
        let cumulative_oversized = vec![
            IsoEntry {
                path: "EFI/BOOT/BOOTX64.EFI".into(),
                is_dir: false,
                size: 48 * 1024 * 1024,
                extents: vec![],
            },
            IsoEntry {
                path: "EFI/BOOT/grubx64.efi".into(),
                is_dir: false,
                size: 40 * 1024 * 1024,
                extents: vec![],
            },
        ];
        let err_sum = populate_dual_esp(
            &mut dev,
            &DualEspSpec {
                part_offset: 0,
                part_len: DUAL_ESP_BYTES,
                iso_path: Path::new("unused.iso"),
                analysis: &analysis,
                entries: &cumulative_oversized,
                payload: &payload,
                best_grub_source: None,
                grub_plan: &[],
            },
        )
        .unwrap_err();
        assert!(matches!(err_sum, UsbError::Layout(_)), "{err_sum:?}");
    }

    #[test]
    fn populate_dual_esp_prioritizes_tier0_and_skips_vfat_prohibited_boot_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let backing = tmp.path().join("fake.iso");
        let blob = b"MZ-efi-loader-bytes";
        std::fs::write(&backing, blob).unwrap();

        let payload = dummy_payload();
        let analysis = dummy_analysis();
        let entries = vec![
            IsoEntry {
                path: "boot/weird:dir".into(),
                is_dir: true,
                size: 0,
                extents: vec![],
            },
            IsoEntry {
                path: "boot/weird:dir/pci-0000:00:1f.2".into(),
                is_dir: false,
                size: 4,
                extents: vec![(0, 4)],
            },
            IsoEntry {
                path: "boot/grub/mod?bad.mod".into(),
                is_dir: false,
                size: 4,
                extents: vec![(0, 4)],
            },
            IsoEntry {
                path: "boot/trailing.".into(),
                is_dir: false,
                size: 4,
                extents: vec![(0, 4)],
            },
            IsoEntry {
                path: "boot/grub/unicode.pf2".into(),
                is_dir: false,
                size: 6,
                extents: vec![(0, 6)],
            },
            IsoEntry {
                path: "EFI/BOOT/BOOTX64.EFI".into(),
                is_dir: false,
                size: blob.len() as u64,
                extents: vec![(0, blob.len() as u64)],
            },
        ];

        let mut dev = Cursor::new(vec![0u8; DUAL_ESP_BYTES as usize]);
        populate_dual_esp(
            &mut dev,
            &DualEspSpec {
                part_offset: 0,
                part_len: DUAL_ESP_BYTES,
                iso_path: &backing,
                analysis: &analysis,
                entries: &entries,
                payload: &payload,
                best_grub_source: None,
                grub_plan: &[],
            },
        )
        .expect("opportunistic VFAT-incompatible /boot entries must be skipped cleanly");

        dev.set_position(0);
        let fs = fatfs::FileSystem::new(dev, fatfs::FsOptions::new()).unwrap();
        let mut efi_out = Vec::new();
        fs.root_dir()
            .open_file("EFI/BOOT/BOOTX64.EFI")
            .unwrap()
            .read_to_end(&mut efi_out)
            .unwrap();
        assert_eq!(efi_out, blob);

        let mut font_out = Vec::new();
        fs.root_dir()
            .open_file("boot/grub/unicode.pf2")
            .unwrap()
            .read_to_end(&mut font_out)
            .unwrap();
        assert_eq!(font_out, &blob[..6]);
        assert!(fs.root_dir().open_file("boot/trailing.").is_err());
    }

    #[test]
    fn restores_usb_device_to_full_capacity_fat32_and_clears_dual_partition_signatures() {
        let tmp = tempfile::tempdir().unwrap();
        let img_path = tmp.path().join("usb-128mib.img");
        let size = 128 * 1024 * 1024u64;
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&img_path)
            .unwrap();
        file.set_len(size).unwrap();

        // Plant fake stale ISO 9660 signatures at both LBA 64 (hybrid ISO) and 97 MiB + 32 KiB
        // (DualEspIso9660 Partition 2 PVD) to ensure `restore_usb_device` scrubs both!
        let dual_pvd_off = 1024 * 1024 + DUAL_ESP_BYTES + 32 * 1024;
        file.seek(SeekFrom::Start(32 * 1024)).unwrap();
        file.write_all(b"\x01CD001\x01").unwrap();
        file.seek(SeekFrom::Start(dual_pvd_off)).unwrap();
        file.write_all(b"\x01CD001\x01").unwrap();

        let rep = restore_usb_device(&file, size, 4096, "my_usb!").unwrap();
        assert_eq!(rep.filesystem, "fat32");
        assert_eq!(rep.volume_label, "MY_USB");
        assert_eq!(rep.partition_first_lba, 2048);
        assert_eq!(rep.partition_bytes, 126 * 1024 * 1024);

        // Both stale ISO 9660 signatures must be wiped to zero.
        let mut check_sig = [0u8; 7];
        file.seek(SeekFrom::Start(32 * 1024)).unwrap();
        file.read_exact(&mut check_sig).unwrap();
        assert_eq!(&check_sig, &[0u8; 7]);
        file.seek(SeekFrom::Start(dual_pvd_off)).unwrap();
        file.read_exact(&mut check_sig).unwrap();
        assert_eq!(&check_sig, &[0u8; 7]);

        // Verify GPT table via external `gpt` crate and mount FAT32 partition via `fatfs`.
        let gpt_cfg = ::gpt::GptConfig::new().writable(false);
        let disk = gpt_cfg.open(&img_path).unwrap();
        assert_eq!(disk.partitions().len(), 1);
        let p1 = disk.partitions().get(&1).unwrap();
        assert_eq!(p1.first_lba, 2048);

        let fs = fatfs::FileSystem::new(
            PartitionSlice::new(&file, rep.partition_first_lba * 512, rep.partition_bytes),
            fatfs::FsOptions::new(),
        )
        .unwrap();
        let mut hello = fs.root_dir().create_file("RESTORED.TXT").unwrap();
        hello.write_all(b"full capacity reclaimed").unwrap();
        hello.flush().unwrap();
    }

    #[derive(Debug)]
    pub(crate) struct SparseMemDisk {
        len: u64,
        pos: u64,
        pages: std::collections::BTreeMap<u64, Box<[u8; 4096]>>,
    }

    impl SparseMemDisk {
        pub(crate) fn new(len: u64) -> Self {
            Self {
                len,
                pos: 0,
                pages: std::collections::BTreeMap::new(),
            }
        }
    }

    impl Read for SparseMemDisk {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pos >= self.len {
                return Ok(0);
            }
            let max_n = (self.len - self.pos).min(buf.len() as u64) as usize;
            let mut done = 0usize;
            while done < max_n {
                let cur = self.pos + done as u64;
                let page_idx = cur / 4096;
                let page_off = (cur % 4096) as usize;
                let chunk = (4096 - page_off).min(max_n - done);
                if let Some(p) = self.pages.get(&page_idx) {
                    buf[done..done + chunk].copy_from_slice(&p[page_off..page_off + chunk]);
                } else {
                    buf[done..done + chunk].fill(0);
                }
                done += chunk;
            }
            self.pos += done as u64;
            Ok(done)
        }
    }

    impl Write for SparseMemDisk {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.pos >= self.len {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "write past end of virtual disk",
                ));
            }
            let max_n = (self.len - self.pos).min(buf.len() as u64) as usize;
            let mut done = 0usize;
            while done < max_n {
                let cur = self.pos + done as u64;
                let page_idx = cur / 4096;
                let page_off = (cur % 4096) as usize;
                let chunk = (4096 - page_off).min(max_n - done);
                let slice = &buf[done..done + chunk];
                if slice.iter().any(|&b| b != 0) || self.pages.contains_key(&page_idx) {
                    let page = self
                        .pages
                        .entry(page_idx)
                        .or_insert_with(|| Box::new([0u8; 4096]));
                    page[page_off..page_off + chunk].copy_from_slice(slice);
                }
                done += chunk;
            }
            self.pos += done as u64;
            Ok(done)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Seek for SparseMemDisk {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            let next: i128 = match pos {
                SeekFrom::Start(n) => n as i128,
                SeekFrom::Current(d) => self.pos as i128 + d as i128,
                SeekFrom::End(d) => self.len as i128 + d as i128,
            };
            if next < 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "negative seek",
                ));
            }
            self.pos = next as u64;
            Ok(self.pos)
        }
    }

    #[test]
    fn restores_large_64gib_usb_device_to_spec_compliant_exfat() {
        let size = 64 * 1024 * 1024 * 1024u64; // > 32,000 MiB -> exFAT (in-memory sparse!)
        let mut file = SparseMemDisk::new(size);

        let rep = restore_usb_device(&mut file, size, 4096, "USB_64G").unwrap();
        assert_eq!(rep.filesystem, "exfat");
        assert_eq!(rep.volume_label, "USB_64G");
        assert_eq!(rep.partition_first_lba, 2048);

        // 1. Validate Main & Backup exFAT Boot Regions and Boot Checksum.
        let part_off = rep.partition_first_lba * 512;
        let mut main_boot = vec![0u8; 12 * 512];
        let mut backup_boot = vec![0u8; 12 * 512];
        file.seek(SeekFrom::Start(part_off)).unwrap();
        file.read_exact(&mut main_boot).unwrap();
        file.read_exact(&mut backup_boot).unwrap();
        assert_eq!(
            main_boot, backup_boot,
            "main and backup exFAT boot regions must match"
        );
        assert_eq!(&main_boot[3..11], b"EXFAT   ");
        assert_eq!(&main_boot[11..64], &[0u8; 53]);
        assert_eq!(
            u64::from_le_bytes(main_boot[64..72].try_into().unwrap()),
            2048
        );
        let expected_boot_crc = exfat::compute_boot_checksum(&main_boot[0..11 * 512]);
        for chunk in main_boot[11 * 512..12 * 512].as_chunks::<4>().0 {
            assert_eq!(u32::from_le_bytes(*chunk), expected_boot_crc);
        }

        // 3. Validate Root Directory entries (`0x83` label, `0x81` bitmap, `0x82` up-case).
        let heap_off = u32::from_le_bytes(main_boot[88..92].try_into().unwrap()) as u64;
        let root_clu = u32::from_le_bytes(main_boot[96..100].try_into().unwrap()) as u64;
        let spc = 1u64 << main_boot[109];
        let root_byte_off = part_off + (heap_off + (root_clu - 2) * spc) * 512;
        let mut root_entries = [0u8; 128];
        file.seek(SeekFrom::Start(root_byte_off)).unwrap();
        file.read_exact(&mut root_entries).unwrap();
        assert_eq!(root_entries[0], 0x83); // Volume Label
        assert_eq!(root_entries[1], 7); // "USB_64G".len()
        assert_eq!(root_entries[32], 0x81); // Allocation Bitmap
        assert_eq!(root_entries[64], 0x82); // Up-case Table
        assert_eq!(root_entries[96], 0x00); // End-of-directory

        // Validate GPT header & backup GPT on 64 GiB virtual disk.
        file.seek(SeekFrom::Start(0)).unwrap();
        let gpt_cfg = ::gpt::GptConfig::new().writable(false);
        let disk = gpt_cfg.open_from_device(Box::new(file)).unwrap();
        assert_eq!(disk.partitions().len(), 1);
    }

    #[test]
    fn gflcache_partition_is_created_and_readable_via_fatfs_in_dual_layout() {
        use hadris_iso::read::PathSeparator;
        use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
        use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};
        use std::sync::Arc;

        let tmp = tempfile::tempdir().unwrap();
        let iso_p = tmp.path().join("mini.iso");
        let grub_cfg =
            b"menuentry 'Test' {\n  linux /casper/vmlinuz quiet ---\n  initrd /casper/initrd\n}\n";
        let files = vec![
            IsoFile::Directory {
                name: Arc::new("EFI".into()),
                children: vec![IsoFile::Directory {
                    name: Arc::new("BOOT".into()),
                    children: vec![IsoFile::File {
                        name: Arc::new("BOOTX64.EFI".into()),
                        contents: b"MZ_FAKE_SHIM".to_vec(),
                    }],
                }],
            },
            IsoFile::Directory {
                name: Arc::new("boot".into()),
                children: vec![IsoFile::Directory {
                    name: Arc::new("grub".into()),
                    children: vec![IsoFile::File {
                        name: Arc::new("grub.cfg".into()),
                        contents: grub_cfg.to_vec(),
                    }],
                }],
            },
            IsoFile::Directory {
                name: Arc::new("casper".into()),
                children: vec![
                    IsoFile::File {
                        name: Arc::new("vmlinuz".into()),
                        contents: b"KERNEL".to_vec(),
                    },
                    IsoFile::File {
                        name: Arc::new("initrd".into()),
                        contents: b"INITRD".to_vec(),
                    },
                ],
            },
        ];
        let mut iso_f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&iso_p)
            .unwrap();
        IsoImageWriter::create(
            &mut iso_f,
            InputFiles {
                path_separator: PathSeparator::ForwardSlash,
                files,
            },
            IsoFormatOptions {
                volume_name: "MINI_ISO".into(),
                system_id: None,
                volume_set_id: None,
                publisher_id: None,
                preparer_id: None,
                application_id: None,
                sector_size: 2048,
                path_separator: PathSeparator::ForwardSlash,
                features: CreationFeatures::extensions(),
                strict_charset: false,
            },
        )
        .unwrap();
        drop(iso_f);

        let cache_dir = tmp.path().join("offline-stage");
        std::fs::create_dir_all(cache_dir.join("direct")).unwrap();
        std::fs::create_dir_all(cache_dir.join(".ostree/repo")).unwrap();
        std::fs::write(cache_dir.join("direct/chrome.deb"), b"!<arch>\nCHROME_DEB").unwrap();
        std::fs::write(
            cache_dir.join(".ostree/repo/summary.idx"),
            b"SUMMARY_IDX_BYTES",
        )
        .unwrap();
        std::fs::write(
            cache_dir.join("gfl-cache-manifest.json"),
            br#"{"schema_version":1}"#,
        )
        .unwrap();

        let out_img = tmp.path().join("dual-with-cache.img");
        let img_size = 320 * 1024 * 1024u64;
        let mut out_f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&out_img)
            .unwrap();
        out_f.set_len(img_size).unwrap();

        let mut payload = dummy_payload();
        payload.overlay_files.push(gfl_schema::OverlayFile::text(
            "gfl/payload/00-gfl.env",
            "GFL_USERNAME='alex'\nGFL_REGION='global'\n",
        ));

        let report = write_usb_device_with_options(
            &out_f,
            img_size,
            512,
            &iso_p,
            &payload,
            UsbWriteOptions {
                max_single_fat32_bytes: None,
                force_layout: Some(UsbLayout::DualEspIso9660),
                iso9660_max_extent_bytes: None,
                offline_cache_dir: Some(cache_dir),
                cancel: None,
            },
            &mut |_| {},
        )
        .unwrap();
        out_f.sync_all().unwrap();

        let (cache_lba, cache_len) = report
            .offline_cache_partition
            .expect("GFLCACHE 3rd partition created");
        let deb_back =
            read_file_from_image(&out_img, cache_lba * 512, cache_len, "direct/chrome.deb")
                .unwrap();
        assert_eq!(deb_back, b"!<arch>\nCHROME_DEB");
        let idx_back = read_file_from_image(
            &out_img,
            cache_lba * 512,
            cache_len,
            ".ostree/repo/summary.idx",
        )
        .unwrap();
        assert_eq!(idx_back, b"SUMMARY_IDX_BYTES");

        // Post-flash verification succeeds across DualEspIso9660 + GFLCACHE!
        let verify_rep = verify_usb_image(&mut out_f, img_size).unwrap();
        assert!(verify_rep.gpt_valid);
        assert_eq!(verify_rep.layout, UsbLayout::DualEspIso9660);
        assert!(verify_rep.has_offline_cache);
        assert!(verify_rep.verified_files_count >= 5);
    }

    #[test]
    fn write_usb_device_aborts_immediately_when_cancel_flips_mid_write() {
        use hadris_iso::read::PathSeparator;
        use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
        use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

        let tmp = tempfile::tempdir().unwrap();
        let iso_p = tmp.path().join("cancel-test.iso");
        let files = vec![
            IsoFile::Directory {
                name: Arc::new("EFI".into()),
                children: vec![IsoFile::Directory {
                    name: Arc::new("BOOT".into()),
                    children: vec![IsoFile::File {
                        name: Arc::new("BOOTX64.EFI".into()),
                        contents: b"MZ\x90\x00FAKE_UEFI".to_vec(),
                    }],
                }],
            },
            IsoFile::Directory {
                name: Arc::new("boot".into()),
                children: vec![IsoFile::Directory {
                    name: Arc::new("grub".into()),
                    children: vec![IsoFile::File {
                        name: Arc::new("grub.cfg".into()),
                        contents: b"menuentry \"Ubuntu\" { linux /casper/vmlinuz }\n".to_vec(),
                    }],
                }],
            },
            IsoFile::Directory {
                name: Arc::new("casper".into()),
                children: vec![
                    IsoFile::File {
                        name: Arc::new("vmlinuz".into()),
                        contents: b"FAKE_KERNEL_BYTES".to_vec(),
                    },
                    IsoFile::File {
                        name: Arc::new("initrd".into()),
                        contents: b"FAKE_INITRD_BYTES".to_vec(),
                    },
                ],
            },
        ];
        let mut iso_f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&iso_p)
            .unwrap();
        IsoImageWriter::create(
            &mut iso_f,
            InputFiles {
                path_separator: PathSeparator::ForwardSlash,
                files,
            },
            IsoFormatOptions {
                volume_name: "CANCEL_ISO".into(),
                system_id: None,
                volume_set_id: None,
                publisher_id: None,
                preparer_id: None,
                application_id: None,
                sector_size: 2048,
                path_separator: PathSeparator::ForwardSlash,
                features: CreationFeatures::extensions(),
                strict_charset: false,
            },
        )
        .unwrap();
        drop(iso_f);

        let img_size = 160 * 1024 * 1024u64;
        let out_img = tmp.path().join("cancel-usb.img");
        let out_f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&out_img)
            .unwrap();
        out_f.set_len(img_size).unwrap();

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_cb = Arc::clone(&cancel);
        let err = write_usb_device_with_options(
            &out_f,
            img_size,
            512,
            &iso_p,
            &dummy_payload(),
            UsbWriteOptions {
                max_single_fat32_bytes: None,
                force_layout: Some(UsbLayout::SingleFat32),
                iso9660_max_extent_bytes: None,
                offline_cache_dir: None,
                cancel: Some(cancel),
            },
            &mut |_wp| {
                cancel_cb.store(true, Ordering::SeqCst);
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, UsbError::Cancelled),
            "expected UsbError::Cancelled, got {err:?}"
        );
    }

    #[test]
    fn build_virtual_usb_with_cache_succeeds_for_single_fat32_and_verifies() {
        use hadris_iso::read::PathSeparator;
        use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
        use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

        let tmp = tempfile::tempdir().unwrap();
        let iso_p = tmp.path().join("single-fat32-mini.iso");
        let files = vec![
            IsoFile::Directory {
                name: Arc::new("EFI".into()),
                children: vec![IsoFile::Directory {
                    name: Arc::new("BOOT".into()),
                    children: vec![IsoFile::File {
                        name: Arc::new("BOOTX64.EFI".into()),
                        contents: b"MZ\x90\x00FAKE_UEFI".to_vec(),
                    }],
                }],
            },
            IsoFile::Directory {
                name: Arc::new("boot".into()),
                children: vec![IsoFile::Directory {
                    name: Arc::new("grub".into()),
                    children: vec![IsoFile::File {
                        name: Arc::new("grub.cfg".into()),
                        contents: b"menuentry \"Ubuntu\" { linux /casper/vmlinuz }\n".to_vec(),
                    }],
                }],
            },
            IsoFile::Directory {
                name: Arc::new("casper".into()),
                children: vec![
                    IsoFile::File {
                        name: Arc::new("vmlinuz".into()),
                        contents: b"FAKE_KERNEL_BYTES".to_vec(),
                    },
                    IsoFile::File {
                        name: Arc::new("initrd".into()),
                        contents: b"FAKE_INITRD_BYTES".to_vec(),
                    },
                ],
            },
        ];
        let mut iso_f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&iso_p)
            .unwrap();
        IsoImageWriter::create(
            &mut iso_f,
            InputFiles {
                path_separator: PathSeparator::ForwardSlash,
                files,
            },
            IsoFormatOptions {
                volume_name: "SINGLE_ISO".into(),
                system_id: None,
                volume_set_id: None,
                publisher_id: None,
                preparer_id: None,
                application_id: None,
                sector_size: 2048,
                path_separator: PathSeparator::ForwardSlash,
                features: CreationFeatures::extensions(),
                strict_charset: false,
            },
        )
        .unwrap();
        drop(iso_f);

        let cache_dir = tmp.path().join("offline-stage");
        std::fs::create_dir_all(cache_dir.join("direct")).unwrap();
        std::fs::write(cache_dir.join("direct/app.deb"), b"!<arch>\nAPP_DEB").unwrap();
        std::fs::write(
            cache_dir.join("gfl-cache-manifest.json"),
            br#"{"schema_version":1}"#,
        )
        .unwrap();

        let out_img = tmp.path().join("single-fat32-with-cache.img");
        let report = build_virtual_usb_with_cache(
            &iso_p,
            &dummy_payload(),
            &out_img,
            Some(&cache_dir),
            &mut |_| {},
        )
        .expect(
            "build_virtual_usb_with_cache must allocate enough room for SingleFat32 + GFLCACHE",
        );
        assert_eq!(report.layout, UsbLayout::SingleFat32);
        let (cache_lba, cache_len) = report
            .offline_cache_partition
            .expect("GFLCACHE 2nd partition must be present");
        let deb_back =
            read_file_from_image(&out_img, cache_lba * 512, cache_len, "direct/app.deb").unwrap();
        assert_eq!(deb_back, b"!<arch>\nAPP_DEB");

        let img_len = std::fs::metadata(&out_img).unwrap().len();
        let mut f = OpenOptions::new().read(true).open(&out_img).unwrap();
        let verify_rep = verify_usb_image(&mut f, img_len).unwrap();
        assert!(verify_rep.gpt_valid);
        assert_eq!(verify_rep.layout, UsbLayout::SingleFat32);
        assert!(verify_rep.has_offline_cache);
    }
}
