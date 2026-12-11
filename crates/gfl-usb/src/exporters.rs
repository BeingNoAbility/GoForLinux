//! Lightweight exports that work with the *untouched* official ISO.

use std::fs::{File, OpenOptions};
use std::path::Path;
use std::sync::Arc;

use gfl_schema::GeneratedPayload;
use hadris_iso::read::PathSeparator;
use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

use crate::UsbError;

/// Build a tiny ISO (labelled `CIDATA` for cloud-init/Subiquity or `OEMDRV` for Anaconda)
/// holding the unattended config, plus a `<out>.README.txt` with boot instructions.
pub fn export_vm_seed_iso(payload: &GeneratedPayload, out_iso: &Path) -> Result<(), UsbError> {
    let files: Vec<IsoFile> = payload
        .vm_seed_files
        .iter()
        .map(|f| IsoFile::File {
            name: Arc::new(f.path.clone()),
            contents: f.contents.clone(),
        })
        .collect();
    let input = InputFiles {
        path_separator: PathSeparator::ForwardSlash,
        files,
    };
    let options = IsoFormatOptions {
        volume_name: payload.vm_seed_label.clone(),
        system_id: None,
        volume_set_id: None,
        publisher_id: Some("GOFORLINUX".into()),
        preparer_id: None,
        application_id: None,
        sector_size: 2048,
        path_separator: PathSeparator::ForwardSlash,
        // Rock Ridge + Joliet: lowercase, hyphenated names (`user-data`) survive on Linux.
        features: CreationFeatures::extensions(),
        strict_charset: false,
    };
    let mut out: File = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(out_iso)?;
    IsoImageWriter::create(&mut out, input, options)
        .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;

    let readme = format!(
        "GoForLinux VM seed ({label})\n\n\
         1. Attach the official ISO ({distro}) as the first CD/DVD drive.\n\
         2. Attach this seed ISO as a second CD/DVD drive.\n\
         3. At the GRUB menu press `e` and append to the `linux` line:\n     {args}\n\
         4. Press Ctrl+X (or F10) to boot.\n\n\
         QEMU example (UEFI):\n  qemu-system-x86_64 -enable-kvm -m 4096 -machine q35 \\\n\
         \x20   -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \\\n\
         \x20   -drive if=pflash,format=raw,file=OVMF_VARS_4M.fd \\\n\
         \x20   -cdrom <official.iso> -drive file={seed},media=cdrom,readonly=on \\\n\
         \x20   -drive file=disk.qcow2,if=virtio\n",
        label = payload.vm_seed_label,
        distro = payload.distro_id,
        args = payload.vm_seed_kernel_args.join(" "),
        seed = out_iso
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("seed.iso"),
    );
    let mut readme_path = out_iso.as_os_str().to_owned();
    readme_path.push(".README.txt");
    std::fs::write(readme_path, readme)?;
    Ok(())
}

/// Write `ventoy/ventoy.json` + templates for an existing Ventoy stick (legacy BIOS fallback).
pub fn export_ventoy_bundle(
    payload: &GeneratedPayload,
    out_dir: &Path,
) -> Result<Vec<String>, UsbError> {
    let mut written = Vec::new();
    std::fs::create_dir_all(out_dir.join("ventoy"))?;
    std::fs::write(out_dir.join("ventoy/ventoy.json"), &payload.ventoy_json)?;
    written.push("ventoy/ventoy.json".to_string());
    for f in &payload.ventoy_files {
        crate::check_rel_path(&f.path)?;
        let p = f
            .path
            .split('/')
            .fold(out_dir.to_path_buf(), |acc, c| acc.join(c));
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, &f.contents)?;
        written.push(f.path.clone());
    }
    Ok(written)
}
