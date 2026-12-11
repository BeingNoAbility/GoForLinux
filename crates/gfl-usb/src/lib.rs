//! # gfl-usb
//!
//! Turns an **untouched official ISO** + a [`GeneratedPayload`] into a bootable UEFI medium:
//!
//! - [`write_to_directory`]: populate an already formatted FAT32 volume (a USB stick
//!   mounted by Windows as `E:\`, or any directory) — the production path on Windows.
//! - [`build_virtual_usb`]: build a complete GPT + FAT32 disk image in user space
//!   (no root, no `mount`, no `mcopy`) — for QEMU/OVMF testing, CI and `dd`.
//! - [`export_vm_seed_iso`] / [`export_ventoy_bundle`]: tiny alternatives that pair with
//!   the official ISO in a hypervisor or on an existing Ventoy stick.
//!
//! The official, Microsoft-signed `shim`/`grub` binaries are copied byte-for-byte, so
//! Secure Boot keeps working; only the plain-text `grub.cfg` is regenerated.

pub mod exporters;
pub mod fat32;
pub mod gpt;
pub mod iso;
pub mod target;

use std::fs::OpenOptions;
use std::io::Read;
use std::path::Path;

use gfl_adapter::grub::render_grub_cfg;
use gfl_schema::{GeneratedPayload, VOLUME_LABEL};
use thiserror::Error;

pub use exporters::{export_ventoy_bundle, export_vm_seed_iso};
pub use fat32::{Fat32Builder, Fat32Geometry};
pub use iso::{IsoAnalysis, IsoEntry, analyze};
pub use target::{DirTarget, PartitionSlice, TargetFs};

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
    pub files_written: usize,
    pub bytes_written: u64,
    pub grub_cfgs_written: Vec<String>,
}

/// Overlay paths must be relative, forward-slash, without `..`.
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

fn parent_of(p: &str) -> Option<&str> {
    p.rsplit_once('/').map(|(d, _)| d)
}

/// Reject ISOs we cannot put on a single FAT32 partition (with a clear reason).
pub fn check_layout(a: &IsoAnalysis) -> Result<(), UsbError> {
    if !a.has_uefi_x64_loader {
        return Err(UsbError::Layout(
            "the ISO has no EFI/BOOT/BOOTX64.EFI (not UEFI-bootable on x86-64)".into(),
        ));
    }
    if !a.oversized_files.is_empty() {
        return Err(UsbError::Layout(format!(
            "files of 4 GiB or more cannot live on FAT32 ({}); this ISO needs the dual-partition layout",
            a.oversized_files.join(", ")
        )));
    }
    Ok(())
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
    check_layout(analysis)?;
    for e in entries {
        check_rel_path(&e.path)?;
    }
    for f in &payload.overlay_files {
        check_rel_path(&f.path)?;
    }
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
            bytes_total: total,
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

    let mut grub_written = Vec::new();
    for (idx, cfg_path) in payload.boot_menu.grub_cfg_paths.iter().enumerate() {
        let actual = entries
            .iter()
            .find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(cfg_path))
            .map(|e| e.path.clone());
        let original = iso::read_iso_file(iso_path, entries, cfg_path)?
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        if original.is_none() && idx > 0 {
            continue; // secondary config (e.g. BIOS grub2) not present on this ISO
        }
        let rendered = render_grub_cfg(
            &payload.boot_menu,
            original.as_deref(),
            Some(&analysis.volume_label),
        );
        let path = actual.unwrap_or_else(|| cfg_path.clone());
        if let Some(d) = parent_of(&path) {
            target.create_dir_all(d)?;
        }
        target.write_file(&path, &mut rendered.as_bytes(), rendered.len() as u64)?;
        grub_written.push(path);
        files += 1;
    }
    progress(WriteProgress {
        bytes_done: total,
        bytes_total: total,
        current: String::new(),
    });

    Ok(WriteReport {
        analysis: analysis.clone(),
        files_written: files,
        bytes_written: done,
        grub_cfgs_written: grub_written,
    })
}

/// Production path: populate a mounted, freshly formatted FAT32 volume (e.g. `E:\`).
pub fn write_to_directory(
    iso_path: &Path,
    payload: &GeneratedPayload,
    mount_root: &Path,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    let (analysis, entries) = analyze(iso_path)?;
    let mut t = DirTarget::new(mount_root);
    populate(&mut t, iso_path, &analysis, &entries, payload, progress)
}

/// Size a disk image for the ISO contents (+ overlay + FAT overhead + headroom).
pub fn image_size_for(a: &IsoAnalysis, overlay_bytes: u64) -> u64 {
    let mib = 1024 * 1024;
    let cluster = 32 * 1024u64;
    let data = a.total_file_bytes + overlay_bytes;
    let slack = (a.file_count as u64 + a.dir_count as u64 + 64) * cluster;
    let raw = data + data / 50 + slack + 64 * mib;
    raw.div_ceil(mib).max(96) * mib
}

/// Build a complete GPT + FAT32 UEFI disk image without root privileges.
pub fn build_virtual_usb(
    iso_path: &Path,
    payload: &GeneratedPayload,
    out_img: &Path,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<WriteReport, UsbError> {
    let (analysis, entries) = analyze(iso_path)?;
    check_layout(&analysis)?;
    let overlay: u64 = payload
        .overlay_files
        .iter()
        .map(|f| f.contents.len() as u64)
        .sum();
    let size = image_size_for(&analysis, overlay);
    let total_lbas = size / gpt::LBA;

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(out_img)?;
    file.set_len(size)?;
    let part = gpt::single_partition(total_lbas, gpt::BASIC_DATA, VOLUME_LABEL);
    {
        let mut f = &file;
        gpt::write_gpt(
            &mut f,
            total_lbas,
            std::slice::from_ref(&part),
            &payload.distro_id,
        )?;
    }

    let start = part.first_lba * gpt::LBA;
    let len = (part.last_lba - part.first_lba + 1) * gpt::LBA;
    let mut builder = Fat32Builder::new(&file, start, len, VOLUME_LABEL, &payload.distro_id)?;
    let report = populate(
        &mut builder,
        iso_path,
        &analysis,
        &entries,
        payload,
        progress,
    )?;
    builder.finish()?;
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
    let file = OpenOptions::new().read(true).write(true).open(img)?;
    let fs = fatfs::FileSystem::new(
        PartitionSlice::new(&file, part_offset, part_len),
        fatfs::FsOptions::new(),
    )?;
    let mut buf = Vec::new();
    fs.root_dir().open_file(path)?.read_to_end(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
