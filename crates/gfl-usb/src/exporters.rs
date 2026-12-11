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
    for f in &payload.vm_seed_files {
        crate::check_rel_path(&f.path)?;
    }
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
    if let Some(parent) = out_iso.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut out: File = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(out_iso)?;
    IsoImageWriter::create(&mut out, input, options)
        .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;

    let placement_hint = if payload.boot_menu.uses_triple_dash {
        "insert BEFORE `---` on the `linux` line"
    } else {
        "append to the `linux` line"
    };
    let readme = format!(
        "GoForLinux VM seed ({label})\n\n\
         1. Attach the official ISO ({distro}) as the first CD/DVD drive.\n\
         2. Attach this seed ISO as a second CD/DVD drive.\n\
         3. At the GRUB menu press `e` and {placement_hint}:\n     {args}\n\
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

/// Merge a newly generated `ventoy.json` document into an existing one (preserving unrelated
/// Ventoy plugins and `auto_install` rules for other ISOs on the stick).
///
/// Strips an optional UTF-8 BOM (`\u{FEFF}`, common when edited in Windows Notepad) and fails
/// safely instead of clobbering malformed user configs.
fn merge_ventoy_json(existing_raw: &str, incoming_raw: &str) -> Result<String, UsbError> {
    let trimmed = existing_raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok(incoming_raw.to_string());
    }
    let mut existing: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
        UsbError::Layout(format!(
            "existing ventoy/ventoy.json is not valid JSON ({e}); refusing to overwrite"
        ))
    })?;
    let incoming: serde_json::Value = serde_json::from_str(incoming_raw)
        .map_err(|e| UsbError::Layout(format!("invalid generated ventoy.json ({e})")))?;
    let Some(ex_obj) = existing.as_object_mut() else {
        return Err(UsbError::Layout(
            "existing ventoy/ventoy.json root is not a JSON object; refusing to overwrite".into(),
        ));
    };
    let Some(in_apps) = incoming.get("auto_install").and_then(|v| v.as_array()) else {
        return Ok(incoming_raw.to_string());
    };

    let incoming_images: Vec<&str> = in_apps
        .iter()
        .filter_map(|item| item.get("image").and_then(|v| v.as_str()))
        .collect();
    let arr = ex_obj
        .entry("auto_install")
        .or_insert_with(|| serde_json::Value::Array(Vec::new()));
    if let Some(list) = arr.as_array_mut() {
        list.retain(|item| {
            item.get("image")
                .and_then(|v| v.as_str())
                .is_none_or(|img| {
                    !incoming_images
                        .iter()
                        .any(|in_img| img.eq_ignore_ascii_case(in_img))
                })
        });
        list.extend(in_apps.iter().cloned());
    } else {
        return Err(UsbError::Layout(
            "existing ventoy/ventoy.json `auto_install` field is not an array; refusing to overwrite"
                .into(),
        ));
    }
    serde_json::to_string_pretty(&existing)
        .map_err(|e| UsbError::Layout(format!("failed to serialize merged ventoy.json: {e}")))
}

/// Write `ventoy/ventoy.json` + templates for an existing Ventoy stick (legacy BIOS fallback).
pub fn export_ventoy_bundle(
    payload: &GeneratedPayload,
    out_dir: &Path,
) -> Result<Vec<String>, UsbError> {
    for f in &payload.ventoy_files {
        crate::check_rel_path(&f.path)?;
    }
    let mut written = Vec::new();
    let ventoy_dir = out_dir.join("ventoy");
    std::fs::create_dir_all(&ventoy_dir)?;
    let ventoy_json_path = ventoy_dir.join("ventoy.json");
    let final_json = match std::fs::read_to_string(&ventoy_json_path) {
        Ok(existing) => merge_ventoy_json(&existing, &payload.ventoy_json)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => payload.ventoy_json.clone(),
        Err(e) => return Err(UsbError::Io(e)),
    };
    std::fs::write(&ventoy_json_path, final_json)?;
    written.push("ventoy/ventoy.json".to_string());
    for f in &payload.ventoy_files {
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
