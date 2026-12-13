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
pub mod target;
pub mod togo;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use gfl_adapter::grub::{extract_prefix_dir, parse_original, render_grub_cfg};
use gfl_schema::{GeneratedPayload, VOLUME_LABEL};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
pub use target::{AlignedSectorDevice, DirTarget, PartitionSlice, TargetFs};
pub use togo::{
    LinuxToGoWriteReport, MIN_TOGO_DISK_BYTES, TOGO_ROOT_LABEL, TOGO_SEED_BYTES, TOGO_SEED_LABEL,
    ToGoPreflightReport, ToGoWriteOptions, ZSTD_FRAME_MAGIC, preflight_linux_togo_image,
    verify_linux_togo_device, write_linux_togo_device, write_linux_togo_from_reader,
};

/// Label of Partition 1 (`96 MiB` FAT32 UEFI boot volume) in [`UsbLayout::DualEspIso9660`].
pub const DUAL_ESP_LABEL: &str = "GFLBOOT";
/// Label of the optional offline package & Flatpak OSTree sideload partition (`GFLCACHE`).
pub const OFFLINE_CACHE_LABEL: &str = "GFLCACHE";
/// Relative path of the embedded cryptographic post-flash verification manifest.
pub const FLASH_MANIFEST_PATH: &str = "gfl/flash-manifest.json";
/// Byte size of Partition 1 (`96 MiB` >= 65,525 clusters @ 1 sector/cluster: valid FAT32!).
pub const DUAL_ESP_BYTES: u64 = 96 * 1024 * 1024;
/// Threshold (`32,000 MiB`) up to which [`restore_usb_device`] formats a single `FAT32` partition;
/// drives larger than `32,000 MiB` are formatted as a single full-capacity `exFAT` partition.
pub const MAX_RESTORE_FAT32_BYTES: u64 = 32_000 * 1024 * 1024;

const MAX_ESP_BOOT_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ESP_BOOT_TOTAL_BYTES: u64 = 80 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreReport {
    /// `"fat32"` (`<= 32,000 MiB`) or `"exfat"` (`> 32,000 MiB`).
    pub filesystem: &'static str,
    pub volume_label: String,
    pub partition_first_lba: u64,
    pub partition_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsbLayout {
    /// GPT + single FAT32 partition (`GOFORLINUX`) when all ISO files are `< 4 GiB`.
    SingleFat32,
    /// GPT + 96 MiB FAT32 ESP (`GFLBOOT`) + streaming ISO 9660 Level 3 data partition (`GOFORLINUX`)
    /// when the ISO contains any file `>= 4 GiB`.
    DualEspIso9660,
}

/// Embedded cryptographic post-flash verification manifest (`/gfl/flash-manifest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashDigestManifest {
    pub schema_version: u32,
    pub distro_id: String,
    pub adapter_id: String,
    pub layout: UsbLayout,
    pub has_offline_cache: bool,
    pub verified_files: BTreeMap<String, String>,
}

/// Result returned by [`verify_usb_image`] after validating Primary & Backup GPT CRC-32s and
/// re-hashing all listed files across partitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbVerifyReport {
    pub layout: UsbLayout,
    pub distro_id: String,
    pub adapter_id: String,
    pub has_offline_cache: bool,
    pub verified_files_count: usize,
    pub gpt_valid: bool,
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

fn parent_of(p: &str) -> Option<&str> {
    p.rsplit_once('/').map(|(d, _)| d)
}

fn strip_grub_device_prefix(boot_path: &str) -> &str {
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

/// Open a regular file without following symlinks (`O_NOFOLLOW` on Unix) and verify that the
/// opened file descriptor's metadata reports `file_type().is_file()` so a TOCTOU-swapped symlink
/// in a staging folder can never exfiltrate host files onto `GFLCACHE`.
pub(crate) fn open_regular_file_nofollow(
    path: &Path,
) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    {
        if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("refusing to open symlink `{}`", path.display()),
            ));
        }
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("staged path `{}` is not a regular file", path.display()),
        ));
    }
    Ok((file, meta))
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
struct GrubTargetPlan {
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
    }

    Ok((best_parseable, per_target))
}

fn render_grub_outputs(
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
        let mib = 1024 * 1024u64;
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
                let p1_need_bytes = (image_size_for_layout(&analysis, overlay_bytes, layout)
                    + 64 * mib)
                    .div_ceil(mib)
                    * mib;
                let effective_cap = options
                    .max_single_fat32_bytes
                    .map_or(p1_need_bytes, |cap| cap.min(p1_need_bytes));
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
                    gpt::BASIC_DATA,
                    DUAL_ESP_LABEL,
                    gpt::LINUX_FILESYSTEM_DATA,
                    VOLUME_LABEL,
                )?;
                let mut p2_last = base_parts[1].last_lba;
                let p2_target_bytes = (image_size_for_layout(&analysis, overlay_bytes, layout)
                    .saturating_sub(DUAL_ESP_BYTES)
                    + 32 * mib)
                    .div_ceil(mib)
                    * mib;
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
        let mut r = iso::IsoFileReader::open(iso_path, e)?;
        target.write_file(&e.path, &mut r, e.size)?;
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

/// Populate Partition 1 (`GFLBOOT`, `96 MiB` FAT32) in [`UsbLayout::DualEspIso9660`]:
/// copies Tier 0 (`efi/**` — mandatory UEFI loaders, failing closed if oversized),
/// Tier 1 (`boot/grub/**` and `boot/grub2/**`), and Tier 2 (`boot/**` opportunistic small files,
/// skipping VFAT-prohibited names since Partition 2's Rock Ridge ISO 9660 volume holds the
/// authoritative `/boot` tree), plus `gfl/README.txt` + `gfl/intent.redacted.json` and all
/// regenerated GRUB configs (which start with `search --no-floppy --set=root --label GOFORLINUX`).
#[allow(clippy::too_many_arguments)]
fn populate_dual_esp<W: Write + Seek>(
    dev: &mut W,
    part_offset: u64,
    part_len: u64,
    iso_path: &Path,
    analysis: &IsoAnalysis,
    entries: &[IsoEntry],
    payload: &GeneratedPayload,
    best_grub_source: Option<&str>,
    grub_plan: &[GrubTargetPlan],
) -> Result<(), UsbError> {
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

/// Walk `root` deterministically and return `(forward_slash_rel_path, full_path, size_bytes)`.
pub(crate) fn collect_offline_cache_entries(
    root: &Path,
) -> Result<Vec<(String, PathBuf, u64)>, UsbError> {
    fn walk(
        base: &Path,
        dir: &Path,
        out: &mut Vec<(String, PathBuf, u64)>,
    ) -> Result<(), UsbError> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            let ft = entry.file_type()?;
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                walk(base, &p, out)?;
            } else if ft.is_file() {
                let rel_os = p.strip_prefix(base).map_err(|_| {
                    UsbError::UnsafePath(format!("cache file `{}` escaped root", p.display()))
                })?;
                let rel = rel_os
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                check_rel_path(&rel)?;
                let (_f, meta) = open_regular_file_nofollow(&p)?;
                let sz = meta.len();
                if sz > u64::from(u32::MAX) {
                    return Err(UsbError::Layout(format!(
                        "offline cache file `{rel}` ({sz} bytes) exceeds 4 GiB FAT32 single-file limit"
                    )));
                }
                out.push((rel, p, sz));
            }
        }
        Ok(())
    }

    if !root.is_dir() {
        return Err(UsbError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "offline cache directory `{}` does not exist",
                root.display()
            ),
        )));
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

/// Compute a 1 MiB-aligned FAT32 partition byte size (>= `96 MiB` for valid FAT32 cluster count)
/// sufficient to store `entries`.
pub fn offline_cache_partition_bytes(entries: &[(String, PathBuf, u64)]) -> Result<u64, UsbError> {
    let mib = 1024 * 1024u64;
    let cluster = 32 * 1024u64;
    let mut data_bytes = 0u64;
    let mut dirs = std::collections::BTreeSet::new();
    for (rel, _, sz) in entries {
        data_bytes = data_bytes.saturating_add(sz.div_ceil(cluster) * cluster);
        let mut cur = rel.as_str();
        while let Some((parent, _)) = cur.rsplit_once('/') {
            dirs.insert(parent.to_string());
            cur = parent;
        }
    }
    let meta_slack = (entries.len() as u64 + dirs.len() as u64 * 2 + 128) * cluster;
    let raw = data_bytes + data_bytes / 32 + meta_slack + 32 * mib;
    let aligned = raw.div_ceil(mib).max(96) * mib;
    if aligned > MAX_RESTORE_FAT32_BYTES {
        return Err(UsbError::Layout(format!(
            "offline package cache ({aligned} bytes) exceeds 32,000 MiB FAT32 partition cap"
        )));
    }
    Ok(aligned)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn populate_offline_cache_partition<W: Read + Write + Seek>(
    dev: &mut W,
    part_offset: u64,
    part_len: u64,
    distro_id: &str,
    entries: &[(String, PathBuf, u64)],
    progress: &mut dyn FnMut(WriteProgress),
    base_done: u64,
    grand_total: u64,
) -> Result<(usize, u64), UsbError> {
    let mut builder = Fat32Builder::new(
        dev,
        part_offset,
        part_len,
        OFFLINE_CACHE_LABEL,
        &format!("{distro_id}:gflcache"),
    )?;
    let mut created_dirs = std::collections::BTreeSet::new();
    let mut written_files = 0usize;
    let mut written_bytes = 0u64;
    for (rel, full_path, sz) in entries {
        if let Some(parent) = parent_of(rel)
            && created_dirs.insert(parent.to_string())
        {
            builder.create_dir_all(parent)?;
        }
        progress(WriteProgress {
            bytes_done: base_done.saturating_add(written_bytes),
            bytes_total: grand_total.max(base_done.saturating_add(written_bytes)),
            current: format!("GFLCACHE/{rel}"),
        });
        let (mut f, meta) = open_regular_file_nofollow(full_path)?;
        if meta.len() != *sz {
            return Err(UsbError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "staged offline cache file `{}` changed size ({} != {sz})",
                    full_path.display(),
                    meta.len()
                ),
            )));
        }
        builder.write_file(rel, &mut f, *sz)?;
        written_files += 1;
        written_bytes = written_bytes.saturating_add(*sz);
    }
    builder.finish()?;
    progress(WriteProgress {
        bytes_done: grand_total.max(base_done.saturating_add(written_bytes)),
        bytes_total: grand_total.max(base_done.saturating_add(written_bytes)),
        current: String::new(),
    });
    Ok((written_files, written_bytes))
}

fn sha256_hex_reader(r: &mut dyn Read) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Stream-compute the lowercase hex SHA-256 of `r`, emitting [`WriteProgress`] callbacks.
pub fn sha256_reader_with_progress(
    r: &mut dyn Read,
    total_hint: u64,
    label: &str,
    progress: &mut dyn FnMut(WriteProgress),
) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(WriteProgress {
            bytes_done: done,
            bytes_total: total_hint.max(done).max(1),
            current: label.to_string(),
        });
    }
    Ok(hex::encode(hasher.finalize()))
}

#[allow(clippy::too_many_arguments)]
fn compute_flash_digest_manifest(
    iso_path: &Path,
    analysis: &IsoAnalysis,
    entries: &[IsoEntry],
    payload: &GeneratedPayload,
    layout: UsbLayout,
    best_grub_source: Option<&str>,
    grub_plan: &[GrubTargetPlan],
    cache_entries: Option<&[(String, PathBuf, u64)]>,
) -> Result<FlashDigestManifest, UsbError> {
    let grub_outputs = render_grub_outputs(analysis, payload, best_grub_source, grub_plan);
    let grub_targets_lower: BTreeSet<String> = payload
        .boot_menu
        .grub_cfg_paths
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .chain(grub_outputs.iter().map(|(p, _)| p.to_ascii_lowercase()))
        .collect();
    let overlay_lower: BTreeSet<String> = payload
        .overlay_files
        .iter()
        .map(|f| f.path.to_ascii_lowercase())
        .collect();

    let mut verified_files = BTreeMap::new();

    // 1. `EFI/BOOT/*` bootloaders copied from the official ISO.
    for e in entries.iter().filter(|e| !e.is_dir) {
        let lower = e.path.to_ascii_lowercase();
        if lower.starts_with("efi/boot/")
            && !grub_targets_lower.contains(&lower)
            && !overlay_lower.contains(&lower)
        {
            let mut r = iso::IsoFileReader::open(iso_path, e)?;
            let digest = sha256_hex_reader(&mut r)?;
            verified_files.insert(e.path.clone(), digest);
        }
    }

    // 2. All GoForLinux overlay files.
    for f in &payload.overlay_files {
        if f.path.eq_ignore_ascii_case(FLASH_MANIFEST_PATH) {
            continue;
        }
        let digest = hex::encode(Sha256::digest(&f.contents));
        verified_files.insert(f.path.clone(), digest);
    }

    // 3. All rendered `grub.cfg` files.
    for (path, rendered) in &grub_outputs {
        let digest = hex::encode(Sha256::digest(rendered.as_bytes()));
        verified_files.insert(path.clone(), digest);
    }

    // 4. `GFLCACHE` `direct/*` installers + `gfl-cache-manifest.json`.
    if let Some(c_entries) = cache_entries {
        for (rel, full_path, _) in c_entries {
            let lower = rel.to_ascii_lowercase();
            if lower == "gfl-cache-manifest.json" || lower.starts_with("direct/") {
                let (mut f, _) = open_regular_file_nofollow(full_path)?;
                let digest = sha256_hex_reader(&mut f)?;
                verified_files.insert(format!("GFLCACHE/{rel}"), digest);
            }
        }
    }

    Ok(FlashDigestManifest {
        schema_version: 1,
        distro_id: payload.distro_id.clone(),
        adapter_id: payload.adapter_id.clone(),
        layout,
        has_offline_cache: cache_entries.is_some(),
        verified_files,
    })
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
            Some((c_entries, part_bytes, raw_bytes))
        }
    } else {
        None
    };

    let flash_manifest = compute_flash_digest_manifest(
        iso_path,
        &analysis,
        &entries,
        payload,
        layout,
        best_grub_source.as_deref(),
        &grub_plan,
        cache_plan.as_ref().map(|(ce, _, _)| ce.as_slice()),
    )?;
    let flash_manifest_bytes = serde_json::to_vec_pretty(&flash_manifest)
        .map_err(|e| UsbError::Layout(format!("failed to serialize flash manifest: {e}")))?;

    let overlay_bytes: u64 = payload
        .overlay_files
        .iter()
        .map(|f| f.contents.len() as u64)
        .sum::<u64>()
        .saturating_add(flash_manifest_bytes.len() as u64);

    let mut aligned = AlignedSectorDevice::new(dev, usable_bytes, align)?;
    let total_lbas = usable_bytes / gpt::LBA;
    let (_, last_usable_lba) = gpt::usable_range(total_lbas);
    let max_aligned_last_lba = ((last_usable_lba + 1) / 2048)
        .saturating_mul(2048)
        .saturating_sub(1);
    let mib = 1024 * 1024u64;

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
            if let Some((_, cache_part_bytes, _)) = &cache_plan {
                let p1_needed = (image_size_for_layout(&analysis, overlay_bytes, layout)
                    + 32 * mib)
                    .div_ceil(mib)
                    * mib;
                let p1_last = parts_vec[0]
                    .first_lba
                    .saturating_add(p1_needed / gpt::LBA)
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

            gpt::write_gpt(&mut aligned, total_lbas, &parts_vec, &payload.distro_id)?;

            let start = parts_vec[0].first_lba * gpt::LBA;
            let len = (parts_vec[0].last_lba - parts_vec[0].first_lba + 1) * gpt::LBA;
            let mut builder =
                Fat32Builder::new(&mut aligned, start, len, VOLUME_LABEL, &payload.distro_id)?;
            let mut r = populate(
                &mut builder,
                iso_path,
                &analysis,
                &entries,
                payload,
                progress,
            )?;
            builder.create_dir_all("gfl")?;
            builder.write_file(
                FLASH_MANIFEST_PATH,
                &mut flash_manifest_bytes.as_slice(),
                flash_manifest_bytes.len() as u64,
            )?;
            r.files_written += 1;
            r.bytes_written += flash_manifest_bytes.len() as u64;
            r.layout = UsbLayout::SingleFat32;
            builder.finish()?;

            if let (Some((c_entries, _, c_raw)), Some((c_first_lba, c_len))) =
                (&cache_plan, cache_part_range)
            {
                let base_done = r.bytes_written;
                let grand_total = base_done.saturating_add(*c_raw);
                let (cf, cb) = populate_offline_cache_partition(
                    &mut aligned,
                    c_first_lba * gpt::LBA,
                    c_len,
                    &payload.distro_id,
                    c_entries,
                    progress,
                    base_done,
                    grand_total,
                )?;
                r.files_written += cf;
                r.bytes_written += cb;
                r.offline_cache_partition = Some((c_first_lba, c_len));
            }
            r
        }
        UsbLayout::DualEspIso9660 => {
            let base_parts = gpt::dual_partitions(
                total_lbas,
                DUAL_ESP_BYTES,
                gpt::BASIC_DATA,
                DUAL_ESP_LABEL,
                gpt::LINUX_FILESYSTEM_DATA,
                VOLUME_LABEL,
            )?;
            let mut parts_vec = base_parts.to_vec();
            let p2_target_bytes = (image_size_for_layout(&analysis, overlay_bytes, layout)
                .saturating_sub(DUAL_ESP_BYTES)
                + 32 * mib)
                .div_ceil(mib)
                * mib;
            let p2_cap_last = parts_vec[1]
                .first_lba
                .saturating_add(p2_target_bytes / gpt::LBA)
                .saturating_sub(1);
            if parts_vec[1].last_lba > p2_cap_last && p2_cap_last >= parts_vec[1].first_lba {
                parts_vec[1].last_lba = p2_cap_last;
            }

            let mut cache_part_range = None;
            if let Some((_, cache_part_bytes, _)) = &cache_plan {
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

            gpt::write_gpt(&mut aligned, total_lbas, &parts_vec, &payload.distro_id)?;

            let p1_start = parts_vec[0].first_lba * gpt::LBA;
            let p1_len = (parts_vec[0].last_lba - parts_vec[0].first_lba + 1) * gpt::LBA;
            populate_dual_esp(
                &mut aligned,
                p1_start,
                p1_len,
                iso_path,
                &analysis,
                &entries,
                payload,
                best_grub_source.as_deref(),
                &grub_plan,
            )?;

            let p2_start = parts_vec[1].first_lba * gpt::LBA;
            let p2_len = (parts_vec[1].last_lba - parts_vec[1].first_lba + 1) * gpt::LBA;
            let mut iso_builder =
                Iso9660Builder::new(&mut aligned, p2_start, p2_len, VOLUME_LABEL)?;
            if let Some(max_ext) = options.iso9660_max_extent_bytes {
                iso_builder = iso_builder.with_max_extent_bytes(max_ext)?;
            }
            let mut r = populate(
                &mut iso_builder,
                iso_path,
                &analysis,
                &entries,
                payload,
                progress,
            )?;
            iso_builder.create_dir_all("gfl")?;
            iso_builder.write_file(
                FLASH_MANIFEST_PATH,
                &mut flash_manifest_bytes.as_slice(),
                flash_manifest_bytes.len() as u64,
            )?;
            r.files_written += 1;
            r.bytes_written += flash_manifest_bytes.len() as u64;
            r.layout = UsbLayout::DualEspIso9660;
            iso_builder.finish()?;

            if let (Some((c_entries, _, c_raw)), Some((c_first_lba, c_len))) =
                (&cache_plan, cache_part_range)
            {
                let base_done = r.bytes_written;
                let grand_total = base_done.saturating_add(*c_raw);
                let (cf, cb) = populate_offline_cache_partition(
                    &mut aligned,
                    c_first_lba * gpt::LBA,
                    c_len,
                    &payload.distro_id,
                    c_entries,
                    progress,
                    base_done,
                    grand_total,
                )?;
                r.files_written += cf;
                r.bytes_written += cb;
                r.offline_cache_partition = Some((c_first_lba, c_len));
            }
            r
        }
    };

    aligned.flush()?;
    Ok(report)
}

/// Read-only `PartitionSlice` adapter satisfying `fatfs::ReadWriteSeek` (`Read + Write + Seek`)
/// while rejecting any write attempt (`PermissionDenied`) and treating `flush()` on clean unmounts
/// as a no-op so `verify_usb_image` only requires `T: Read + Seek`.
pub(crate) struct ReadOnlyFatSlice<T> {
    slice: PartitionSlice<T>,
}

impl<T> ReadOnlyFatSlice<T> {
    pub fn new(inner: T, start: u64, len: u64) -> Self {
        Self {
            slice: PartitionSlice::new(inner, start, len),
        }
    }
}

impl<T: Read + Seek> Read for ReadOnlyFatSlice<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.slice.read(buf)
    }
}

impl<T> Seek for ReadOnlyFatSlice<T> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.slice.seek(pos)
    }
}

impl<T> Write for ReadOnlyFatSlice<T> {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "read-only FAT verification slice",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Sector-aligned read-only wrapper so [`verify_usb_image`] and [`verify_linux_togo_device`] work
/// transparently on both regular image files and raw physical disk handles requiring aligned
/// `SeekFrom::Start` and 512B-aligned end-of-disk tail transfers.
pub(crate) struct AlignedReadDevice<'a, T: Read + Seek> {
    inner: &'a mut T,
    device_len: u64,
    align: usize,
    pos: u64,
    win_start: u64,
    win_len: usize,
    buf: Vec<u8>,
}

impl<'a, T: Read + Seek> AlignedReadDevice<'a, T> {
    pub(crate) fn with_align(
        inner: &'a mut T,
        device_len: u64,
        sector_align: usize,
    ) -> Result<Self, UsbError> {
        let align = sector_align.max(512);
        if !align.is_power_of_two() {
            return Err(UsbError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("sector_align ({sector_align}) must be a power of two"),
            )));
        }
        let usable_len = (device_len / gpt::LBA) * gpt::LBA;
        let win_cap = (64 * 1024).max(align);
        Ok(Self {
            inner,
            device_len: usable_len,
            align,
            pos: 0,
            win_start: 0,
            win_len: 0,
            buf: vec![0u8; win_cap],
        })
    }
}

impl<T: Read + Seek> Read for AlignedReadDevice<'_, T> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.pos >= self.device_len {
            return Ok(0);
        }
        let max_want = (out.len() as u64).min(self.device_len - self.pos) as usize;
        let mut rem = &mut out[..max_want];
        let align_u64 = self.align as u64;

        while !rem.is_empty() {
            if self.win_len > 0
                && self.pos >= self.win_start
                && self.pos < self.win_start + self.win_len as u64
            {
                let off = (self.pos - self.win_start) as usize;
                let n = rem.len().min(self.win_len - off);
                rem[..n].copy_from_slice(&self.buf[off..off + n]);
                self.pos += n as u64;
                rem = &mut rem[n..];
                continue;
            }

            let block_off = (self.pos / align_u64) * align_u64;
            let avail_from_block = self.device_len.saturating_sub(block_off);
            let want_window = (self.buf.len() as u64).min(avail_from_block) as usize;
            let aligned_window = if want_window >= self.align {
                (want_window / self.align) * self.align
            } else {
                (want_window / (gpt::LBA as usize)) * (gpt::LBA as usize)
            };
            if aligned_window == 0 {
                break;
            }
            self.inner.seek(SeekFrom::Start(block_off))?;
            let mut filled = 0usize;
            while filled < aligned_window {
                match self.inner.read(&mut self.buf[filled..aligned_window]) {
                    Ok(0) => break,
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            if filled == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected EOF reading USB block device",
                ));
            }
            self.win_start = block_off;
            self.win_len = filled;

            let in_block = (self.pos - block_off) as usize;
            if in_block >= self.win_len {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "short read on USB block device",
                ));
            }
            let n = rem.len().min(self.win_len - in_block);
            rem[..n].copy_from_slice(&self.buf[in_block..in_block + n]);
            self.pos += n as u64;
            rem = &mut rem[n..];
        }
        Ok(max_want - rem.len())
    }
}

impl<T: Read + Seek> Seek for AlignedReadDevice<'_, T> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::End(o) => self.device_len as i128 + o as i128,
            SeekFrom::Current(o) => self.pos as i128 + o as i128,
        };
        if next < 0 || next > self.device_len as i128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek outside USB device bounds",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

fn is_os_automount_noise(name: &str) -> bool {
    name.eq_ignore_ascii_case("System Volume Information")
        || name.eq_ignore_ascii_case(".Spotlight-V100")
        || name.eq_ignore_ascii_case(".fseventsd")
        || name.eq_ignore_ascii_case(".Trashes")
        || name.starts_with("._")
}

/// Walk root entries of a mounted FAT32 filesystem (ignoring Windows/macOS auto-mount metadata
/// folders) to confirm directory cluster chains are readable and free of structural corruption.
pub(crate) fn sanity_walk_fat_root<T: fatfs::ReadWriteSeek>(
    fs: &fatfs::FileSystem<T>,
) -> Result<(), UsbError> {
    for item in fs.root_dir().iter() {
        let entry = item?;
        let name = entry.file_name();
        if name == "." || name == ".." || is_os_automount_noise(&name) {
            continue;
        }
        if entry.is_dir() {
            for sub in entry.to_dir().iter() {
                let _ = sub?;
            }
        }
    }
    Ok(())
}

fn verify_fat_file_digest<T: fatfs::ReadWriteSeek>(
    fs: &fatfs::FileSystem<T>,
    rel_path: &str,
    expected_sha256: &str,
    part_label: &str,
) -> Result<(), UsbError> {
    let clean = rel_path.trim_start_matches('/');
    let mut f = fs.root_dir().open_file(clean).map_err(|e| {
        UsbError::Layout(format!(
            "missing or unreadable file `{clean}` on `{part_label}` partition: {e}"
        ))
    })?;
    let actual = sha256_hex_reader(&mut f).map_err(|e| {
        UsbError::Layout(format!(
            "I/O error hashing `{clean}` on `{part_label}` partition: {e}"
        ))
    })?;
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(UsbError::Layout(format!(
            "SHA-256 mismatch for `{clean}` on `{part_label}`: expected {}, got {actual}",
            expected_sha256.to_ascii_lowercase()
        )));
    }
    Ok(())
}

fn verify_iso_file_digest<R: hadris_io::Read + hadris_io::Seek>(
    iso: &hadris_iso::read::IsoImage<R>,
    rel_path: &str,
    expected_sha256: &str,
) -> Result<(), UsbError> {
    let clean = rel_path.trim_start_matches('/');
    let entry = iso
        .find_path(clean)
        .map_err(|e| {
            UsbError::NotAnIso(format!(
                "corrupt ISO 9660 directory reading `{clean}`: {e:?}"
            ))
        })?
        .ok_or_else(|| {
            UsbError::Layout(format!(
                "missing file `{clean}` on `GOFORLINUX` ISO 9660 partition"
            ))
        })?;
    let bytes = iso.read_file(&entry).map_err(|e| {
        UsbError::NotAnIso(format!("truncated or unreadable ISO file `{clean}`: {e:?}"))
    })?;
    if bytes.len() as u64 != entry.total_size() {
        return Err(UsbError::Layout(format!(
            "truncated ISO file `{clean}` ({} of {} bytes)",
            bytes.len(),
            entry.total_size()
        )));
    }
    let actual = hex::encode(Sha256::digest(&bytes));
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(UsbError::Layout(format!(
            "SHA-256 mismatch for `{clean}` on `GOFORLINUX` ISO 9660 partition: expected {}, got {actual}",
            expected_sha256.to_ascii_lowercase()
        )));
    }
    Ok(())
}

/// Post-flash cryptographic USB / disk-image verifier:
/// 1. Validates Protective MBR + Primary & Backup GPT headers and partition entry array CRC-32s.
/// 2. Reads `/gfl/flash-manifest.json` from `SingleFat32` Partition 1 (`fatfs`) or
///    `DualEspIso9660` Partition 2 (`hadris_iso`).
/// 3. Re-hashes every listed file across Partition 1 (`FAT32`), Partition 2 (`ISO 9660` if dual),
///    and `GFLCACHE` (`FAT32` if `has_offline_cache`), ignoring OS auto-mount noise
///    (`System Volume Information`, `.Spotlight-V100`, `.fseventsd`, `.Trashes`).
pub fn verify_usb_image<T: Read + Seek>(
    device: &mut T,
    device_len: u64,
) -> Result<UsbVerifyReport, UsbError> {
    verify_usb_image_aligned(device, device_len, 4096)
}

/// Same as [`verify_usb_image`], with an explicit physical I/O `sector_align` (e.g. from
/// `RawUsbDevice.sector_align`) so 512e drives with non-4K-multiple sector counts and USB bridges
/// with `> 4 KiB` transfer granularity verify cleanly without seek/length misalignment.
pub fn verify_usb_image_aligned<T: Read + Seek>(
    device: &mut T,
    device_len: u64,
    sector_align: usize,
) -> Result<UsbVerifyReport, UsbError> {
    let usable_len = (device_len / gpt::LBA) * gpt::LBA;
    let mut reader = AlignedReadDevice::with_align(device, usable_len, sector_align)?;
    let parts = gpt::verify_gpt(&mut reader, usable_len)
        .map_err(|e| UsbError::Layout(format!("GPT verification failed: {e}")))?;
    if parts.is_empty() {
        return Err(UsbError::Layout(
            "GPT partition table contains zero partitions".into(),
        ));
    }

    let is_dual = parts.len() >= 2
        && (parts[0].name.eq_ignore_ascii_case(DUAL_ESP_LABEL)
            || parts[1].type_guid == gpt::guid_bytes(gpt::LINUX_FILESYSTEM_DATA));

    let manifest: FlashDigestManifest = if is_dual {
        let iso = hadris_iso::read::IsoImage::open(PartitionSlice::new(
            &mut reader,
            parts[1].byte_offset(),
            parts[1].byte_len(),
        ))
        .map_err(|e| UsbError::NotAnIso(format!("Partition 2 ISO 9660 mount failed: {e:?}")))?;
        let entry = iso
            .find_path(FLASH_MANIFEST_PATH)
            .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?
            .ok_or_else(|| {
                UsbError::Layout(format!(
                    "missing `/{FLASH_MANIFEST_PATH}` on Partition 2 (`GOFORLINUX`)"
                ))
            })?;
        let raw = iso
            .read_file(&entry)
            .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;
        serde_json::from_slice(&raw)
            .map_err(|e| UsbError::Layout(format!("invalid `{FLASH_MANIFEST_PATH}` JSON: {e}")))?
    } else {
        let fs = fatfs::FileSystem::new(
            ReadOnlyFatSlice::new(&mut reader, parts[0].byte_offset(), parts[0].byte_len()),
            fatfs::FsOptions::new(),
        )
        .map_err(|e| UsbError::Layout(format!("Partition 1 FAT32 mount failed: {e}")))?;
        let mut raw = Vec::new();
        fs.root_dir()
            .open_file(FLASH_MANIFEST_PATH)
            .map_err(|e| {
                UsbError::Layout(format!(
                    "missing `/{FLASH_MANIFEST_PATH}` on Partition 1 (`GOFORLINUX`): {e}"
                ))
            })?
            .read_to_end(&mut raw)?;
        serde_json::from_slice(&raw)
            .map_err(|e| UsbError::Layout(format!("invalid `{FLASH_MANIFEST_PATH}` JSON: {e}")))?
    };

    if manifest.schema_version != 1 {
        return Err(UsbError::Layout(format!(
            "unsupported flash manifest schema_version {}",
            manifest.schema_version
        )));
    }
    if manifest.verified_files.is_empty() {
        return Err(UsbError::Layout(
            "flash manifest `verified_files` is empty".into(),
        ));
    }
    let expected_layout = if is_dual {
        UsbLayout::DualEspIso9660
    } else {
        UsbLayout::SingleFat32
    };
    if manifest.layout != expected_layout {
        return Err(UsbError::Layout(format!(
            "flash manifest layout {:?} does not match GPT partition layout {:?}",
            manifest.layout, expected_layout
        )));
    }

    let mut main_entries: Vec<(&str, &str)> = Vec::new();
    let mut cache_entries: Vec<(&str, &str)> = Vec::new();
    for (k, v) in &manifest.verified_files {
        if let Some(rel) = k.strip_prefix("GFLCACHE/") {
            cache_entries.push((rel, v.as_str()));
        } else {
            main_entries.push((k.as_str(), v.as_str()));
        }
    }

    match manifest.layout {
        UsbLayout::SingleFat32 => {
            let fs = fatfs::FileSystem::new(
                ReadOnlyFatSlice::new(&mut reader, parts[0].byte_offset(), parts[0].byte_len()),
                fatfs::FsOptions::new(),
            )?;
            sanity_walk_fat_root(&fs)?;
            for (rel, exp_sha) in &main_entries {
                verify_fat_file_digest(&fs, rel, exp_sha, VOLUME_LABEL)?;
            }
        }
        UsbLayout::DualEspIso9660 => {
            // 1. Verify Partition 2 (`GOFORLINUX` ISO 9660 Level 3 + Rock Ridge) for ALL main entries.
            {
                let iso = hadris_iso::read::IsoImage::open(PartitionSlice::new(
                    &mut reader,
                    parts[1].byte_offset(),
                    parts[1].byte_len(),
                ))
                .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;
                for (rel, exp_sha) in &main_entries {
                    verify_iso_file_digest(&iso, rel, exp_sha)?;
                }
            }

            // 2. Verify Partition 1 (`GFLBOOT` FAT32 ESP) for all UEFI bootloaders, rendered GRUB
            //    configs, `gfl/README.txt`, and `gfl/intent.redacted.json` mirrored onto the ESP.
            {
                let esp_fs = fatfs::FileSystem::new(
                    ReadOnlyFatSlice::new(&mut reader, parts[0].byte_offset(), parts[0].byte_len()),
                    fatfs::FsOptions::new(),
                )?;
                sanity_walk_fat_root(&esp_fs)?;
                let mut first_grub_digest: Option<&str> = None;
                let mut saw_efi_boot_grub = false;
                for (rel, exp_sha) in &main_entries {
                    let lower = rel.to_ascii_lowercase();
                    let is_grub = lower.ends_with("/grub.cfg") || lower == "grub.cfg";
                    if is_grub && first_grub_digest.is_none() {
                        first_grub_digest = Some(*exp_sha);
                    }
                    if lower == "efi/boot/grub.cfg" {
                        saw_efi_boot_grub = true;
                    }
                    let mirrored_on_esp = lower.starts_with("efi/")
                        || is_grub
                        || lower == "gfl/readme.txt"
                        || lower == "gfl/intent.redacted.json";
                    if mirrored_on_esp {
                        verify_fat_file_digest(&esp_fs, rel, exp_sha, DUAL_ESP_LABEL)?;
                    }
                }
                if !saw_efi_boot_grub && let Some(exp_grub_sha) = first_grub_digest {
                    verify_fat_file_digest(
                        &esp_fs,
                        "EFI/BOOT/grub.cfg",
                        exp_grub_sha,
                        DUAL_ESP_LABEL,
                    )?;
                }
            }
        }
    }

    if manifest.has_offline_cache || !cache_entries.is_empty() {
        let cache_idx = match manifest.layout {
            UsbLayout::SingleFat32 => 1,
            UsbLayout::DualEspIso9660 => 2,
        };
        let cache_part = parts.get(cache_idx).ok_or_else(|| {
            UsbError::Layout(format!(
                "expected `{OFFLINE_CACHE_LABEL}` partition at GPT slot {} is missing",
                cache_idx + 1
            ))
        })?;
        if !cache_part.name.eq_ignore_ascii_case(OFFLINE_CACHE_LABEL) {
            return Err(UsbError::Layout(format!(
                "GPT partition {} has name `{}` (expected `{OFFLINE_CACHE_LABEL}`)",
                cache_idx + 1,
                cache_part.name
            )));
        }
        let cache_fs = fatfs::FileSystem::new(
            ReadOnlyFatSlice::new(&mut reader, cache_part.byte_offset(), cache_part.byte_len()),
            fatfs::FsOptions::new(),
        )?;
        sanity_walk_fat_root(&cache_fs)?;
        for (rel, exp_sha) in &cache_entries {
            verify_fat_file_digest(&cache_fs, rel, exp_sha, OFFLINE_CACHE_LABEL)?;
        }
    }

    Ok(UsbVerifyReport {
        layout: manifest.layout,
        distro_id: manifest.distro_id,
        adapter_id: manifest.adapter_id,
        has_offline_cache: manifest.has_offline_cache,
        verified_files_count: manifest.verified_files.len(),
        gpt_valid: true,
    })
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
    let (analysis, entries) = analyze(iso_path)?;
    let layout = select_usb_layout(&analysis)?;
    let _ = preflight_analyzed(&analysis, &entries, iso_path, payload, None, Some(layout))?;
    let overlay: u64 = payload
        .overlay_files
        .iter()
        .map(|f| f.contents.len() as u64)
        .sum();
    let mib = 1024 * 1024u64;
    let extra_cache_bytes = if let Some(dir) = offline_cache_dir {
        let c_entries = collect_offline_cache_entries(dir)?;
        if c_entries.is_empty() {
            0
        } else {
            offline_cache_partition_bytes(&c_entries)? + 36 * mib
        }
    } else {
        0
    };
    let size = image_size_for_layout(&analysis, overlay, layout) + extra_cache_bytes;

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
    use std::io::Cursor;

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
        let res = populate_offline_cache_partition(
            &mut disk,
            0,
            96 * 1024 * 1024,
            "ubuntu",
            &collected,
            &mut |_| {},
            0,
            100,
        );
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
            0,
            DUAL_ESP_BYTES,
            Path::new("unused.iso"),
            &analysis,
            &single_oversized,
            &payload,
            None,
            &[],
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
            0,
            DUAL_ESP_BYTES,
            Path::new("unused.iso"),
            &analysis,
            &cumulative_oversized,
            &payload,
            None,
            &[],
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
            0,
            DUAL_ESP_BYTES,
            &backing,
            &analysis,
            &entries,
            &payload,
            None,
            &[],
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
}
