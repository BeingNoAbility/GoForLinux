//! Lightweight exports that work with the *untouched* official ISO.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use gfl_schema::GeneratedPayload;
use hadris_iso::read::PathSeparator;
use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

use crate::UsbError;

/// Write bytes to `path` and flush to underlying storage (`sync_all`) so removable USB sticks on
/// Windows never lose buffered metadata or config contents if unplugged promptly.
fn write_and_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    f.write_all(bytes)?;
    f.flush()?;
    f.sync_all()
}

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
    out.flush()?;
    let _ = out.sync_all();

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
    write_and_sync(Path::new(&readme_path), readme.as_bytes())?;
    Ok(())
}

/// Normalize and validate a relative Ventoy ISO path (e.g. `"/ISO/ubuntu-26.04.1-desktop-amd64.iso"`).
pub fn normalize_ventoy_image_path(raw: &str) -> Result<String, UsbError> {
    let trimmed = raw.trim().replace('\\', "/");
    let rel = trimmed.trim_start_matches('/');
    crate::check_rel_path(rel)?;
    if !rel.to_ascii_lowercase().ends_with(".iso") {
        return Err(UsbError::UnsafePath(format!(
            "Ventoy image path `{raw}` must end with .iso"
        )));
    }
    Ok(format!("/{rel}"))
}

/// Rewrite all `"image"` entries inside a generated `ventoy.json` (`auto_install` and `injection`)
/// to point to `custom_image_path` (for example `"/ISO/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso"`).
pub fn rewrite_ventoy_json_image(
    ventoy_json: &str,
    custom_image_path: &str,
) -> Result<String, UsbError> {
    let clean_img = normalize_ventoy_image_path(custom_image_path)?;
    let mut doc: serde_json::Value = serde_json::from_str(ventoy_json)
        .map_err(|e| UsbError::Layout(format!("invalid generated ventoy.json ({e})")))?;
    let Some(obj) = doc.as_object_mut() else {
        return Err(UsbError::Layout(
            "generated ventoy.json root is not an object".into(),
        ));
    };
    for key in ["auto_install", "injection"] {
        if let Some(arr) = obj.get_mut(key).and_then(|v| v.as_array_mut()) {
            for entry in arr {
                if let Some(map) = entry.as_object_mut()
                    && map.contains_key("image")
                {
                    map.insert("image".into(), serde_json::Value::String(clean_img.clone()));
                }
            }
        }
    }
    serde_json::to_string_pretty(&doc)
        .map_err(|e| UsbError::Layout(format!("failed to serialize ventoy.json: {e}")))
}

/// Scan `ventoy_root` (root + common Ventoy ISO folders `/ISO`, `/ISOs`, `/Linux` up to depth 2)
/// for existing `.iso` files matching `expected_filename` or the target distro family.
///
/// Exact filename matches come first, followed by fuzzy distro-family `.iso` matches.
pub fn scan_ventoy_dir_isos(
    ventoy_root: &Path,
    distro_id: &str,
    expected_filename: &str,
) -> Vec<String> {
    let mut exact_matches = Vec::new();
    let mut family_matches = Vec::new();
    let exp_lower = expected_filename
        .trim_start_matches('/')
        .to_ascii_lowercase();
    let family_prefix = if distro_id.starts_with("ubuntu") {
        "ubuntu-"
    } else if distro_id.starts_with("fedora") {
        "fedora-"
    } else if distro_id.starts_with("bazzite") {
        "bazzite"
    } else {
        ""
    };

    let mut visit_file = |rel_path: String, file_name: &str| {
        let lower = file_name.to_ascii_lowercase();
        if !lower.ends_with(".iso") {
            return;
        }
        let ventoy_rel = format!("/{}", rel_path.trim_start_matches('/'));
        if !exp_lower.is_empty() && lower == exp_lower {
            if !exact_matches.contains(&ventoy_rel) {
                exact_matches.push(ventoy_rel);
            }
        } else if !family_prefix.is_empty()
            && lower.starts_with(family_prefix)
            && !family_matches.contains(&ventoy_rel)
        {
            family_matches.push(ventoy_rel);
        }
    };

    let Ok(entries) = std::fs::read_dir(ventoy_root) else {
        return Vec::new();
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.eq_ignore_ascii_case("System Volume Information") {
            continue;
        }
        if ft.is_file() {
            visit_file(name.clone(), &name);
        } else if ft.is_dir()
            && !name.eq_ignore_ascii_case("ventoy")
            && !name.eq_ignore_ascii_case("gfl")
        {
            subdirs.push((name, entry.path()));
        }
    }
    subdirs.sort_by(|a, b| a.0.cmp(&b.0));

    for (dir_name, dir_path) in subdirs.into_iter().take(24) {
        let Ok(sub_entries) = std::fs::read_dir(&dir_path) else {
            continue;
        };
        for sub in sub_entries.flatten().take(128) {
            let Ok(ft) = sub.file_type() else {
                continue;
            };
            let sub_name = sub.file_name().to_string_lossy().into_owned();
            if sub_name.starts_with('.') {
                continue;
            }
            if ft.is_file() {
                visit_file(format!("{dir_name}/{sub_name}"), &sub_name);
            }
        }
    }

    exact_matches.sort();
    family_matches.sort();
    exact_matches.extend(family_matches);
    exact_matches
}

fn extract_template_strings(val: Option<&serde_json::Value>) -> Vec<String> {
    match val {
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => vec![s.clone()],
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    }
}

/// Read `ventoy/ventoy.json` under `ventoy_root` and list existing `"auto_install"` template paths
/// associated with any of `candidate_images` (or matching `distro_id` filename prefix).
pub fn list_ventoy_templates_for_images(
    ventoy_root: &Path,
    distro_id: &str,
    candidate_images: &[String],
) -> Vec<String> {
    let path = ventoy_root.join("ventoy/ventoy.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return Vec::new();
    };
    let Some(arr) = doc.get("auto_install").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let prefix = format!("/gfl/ventoy/{distro_id}");
    let mut out = Vec::new();
    for entry in arr {
        let img = entry.get("image").and_then(|v| v.as_str()).unwrap_or("");
        let img_matches = candidate_images
            .iter()
            .any(|cand| cand.eq_ignore_ascii_case(img));
        for tpl in extract_template_strings(entry.get("template")) {
            if (img_matches || tpl.starts_with(&prefix))
                && !out
                    .iter()
                    .any(|existing: &String| existing.eq_ignore_ascii_case(&tpl))
            {
                out.push(tpl);
            }
        }
    }
    out
}

fn merge_plugin_array_by_image(
    ex_obj: &mut serde_json::Map<String, serde_json::Value>,
    incoming: &serde_json::Value,
    plugin_key: &str,
    replace_templates: bool,
) -> Result<(), UsbError> {
    let Some(in_items) = incoming.get(plugin_key).and_then(|v| v.as_array()) else {
        return Ok(());
    };
    if in_items.is_empty() {
        return Ok(());
    }
    let arr = ex_obj
        .entry(plugin_key.to_string())
        .or_insert_with(|| serde_json::Value::Array(Vec::new()));
    let Some(list) = arr.as_array_mut() else {
        return Err(UsbError::Layout(format!(
            "existing ventoy/ventoy.json `{plugin_key}` field is not an array; refusing to overwrite"
        )));
    };

    if plugin_key == "auto_install" && !replace_templates {
        for in_item in in_items {
            let Some(in_img) = in_item.get("image").and_then(|v| v.as_str()) else {
                continue;
            };
            let in_templates = extract_template_strings(in_item.get("template"));
            if let Some(ex_entry) = list.iter_mut().find(|item| {
                item.get("image")
                    .and_then(|v| v.as_str())
                    .is_some_and(|img| img.eq_ignore_ascii_case(in_img))
            }) {
                let mut merged_tpls = extract_template_strings(ex_entry.get("template"));
                for tpl in in_templates {
                    if let Some(pos) = merged_tpls
                        .iter()
                        .position(|e| e.eq_ignore_ascii_case(&tpl))
                    {
                        merged_tpls[pos] = tpl;
                    } else {
                        merged_tpls.push(tpl);
                    }
                }
                if let Some(map) = ex_entry.as_object_mut() {
                    map.insert(
                        "image".into(),
                        serde_json::Value::String(in_img.to_string()),
                    );
                    map.insert(
                        "template".into(),
                        serde_json::Value::Array(
                            merged_tpls
                                .into_iter()
                                .map(serde_json::Value::String)
                                .collect(),
                        ),
                    );
                }
            } else {
                list.push(in_item.clone());
            }
        }
        return Ok(());
    }

    let incoming_images: Vec<&str> = in_items
        .iter()
        .filter_map(|item| item.get("image").and_then(|v| v.as_str()))
        .collect();
    list.retain(|item| {
        item.get("image")
            .and_then(|v| v.as_str())
            .is_none_or(|img| {
                !incoming_images
                    .iter()
                    .any(|in_img| img.eq_ignore_ascii_case(in_img))
            })
    });
    list.extend(in_items.iter().cloned());
    Ok(())
}

/// Merge a newly generated `ventoy.json` document into an existing one (preserving unrelated
/// Ventoy plugins, rules for other ISOs, and—unless `replace_templates` is `true`—coexisting
/// GoForLinux or user auto-install templates on the same ISO).
///
/// Strips an optional UTF-8 BOM (`\u{FEFF}`, common when edited in Windows Notepad) and fails
/// safely instead of clobbering malformed user configs.
fn merge_ventoy_json(
    existing_raw: &str,
    incoming_raw: &str,
    replace_templates: bool,
) -> Result<String, UsbError> {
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

    merge_plugin_array_by_image(ex_obj, &incoming, "auto_install", replace_templates)?;
    merge_plugin_array_by_image(ex_obj, &incoming, "injection", true)?;

    serde_json::to_string_pretty(&existing)
        .map_err(|e| UsbError::Layout(format!("failed to serialize merged ventoy.json: {e}")))
}

fn default_image_from_ventoy_json(ventoy_json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(ventoy_json).ok()?;
    v.get("auto_install")?
        .as_array()?
        .first()?
        .get("image")?
        .as_str()
        .map(String::from)
}

/// Write `ventoy/ventoy.json` + templates for an existing Ventoy stick, optionally overriding
/// `"image"` with `custom_image_path` (or auto-discovering the ISO inside subfolders like `/ISO/`
/// when it isn't in the drive root), and flushing every file with `sync_all()`.
pub fn export_ventoy_bundle_with_options(
    payload: &GeneratedPayload,
    out_dir: &Path,
    custom_image_path: Option<&str>,
) -> Result<Vec<String>, UsbError> {
    export_ventoy_bundle_with_mode(payload, out_dir, custom_image_path, false)
}

/// Write `ventoy/ventoy.json` + profile-slugged templates for an existing Ventoy stick.
/// When `replace_templates` is `false` (default), new templates are appended to any existing
/// `"template"` array for the same ISO so multiple recipes coexist in Ventoy's boot menu.
pub fn export_ventoy_bundle_with_mode(
    payload: &GeneratedPayload,
    out_dir: &Path,
    custom_image_path: Option<&str>,
    replace_templates: bool,
) -> Result<Vec<String>, UsbError> {
    for f in &payload.ventoy_files {
        crate::check_rel_path(&f.path)?;
    }

    let resolved_incoming_json =
        if let Some(explicit_img) = custom_image_path.map(str::trim).filter(|s| !s.is_empty()) {
            rewrite_ventoy_json_image(&payload.ventoy_json, explicit_img)?
        } else if let Some(default_img) = default_image_from_ventoy_json(&payload.ventoy_json) {
            let bare_name = default_img.trim_start_matches('/');
            if !out_dir.join(bare_name).is_file() {
                let discovered = scan_ventoy_dir_isos(out_dir, &payload.distro_id, bare_name);
                if let Some(found_exact) = discovered.into_iter().find(|p| {
                    p.rsplit('/')
                        .next()
                        .is_some_and(|n| n.eq_ignore_ascii_case(bare_name))
                }) {
                    rewrite_ventoy_json_image(&payload.ventoy_json, &found_exact)?
                } else {
                    payload.ventoy_json.clone()
                }
            } else {
                payload.ventoy_json.clone()
            }
        } else {
            payload.ventoy_json.clone()
        };

    let mut written = Vec::new();
    let ventoy_dir = out_dir.join("ventoy");
    std::fs::create_dir_all(&ventoy_dir)?;
    let ventoy_json_path = ventoy_dir.join("ventoy.json");
    let final_json = match std::fs::read_to_string(&ventoy_json_path) {
        Ok(existing) => merge_ventoy_json(&existing, &resolved_incoming_json, replace_templates)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => resolved_incoming_json,
        Err(e) => return Err(UsbError::Io(e)),
    };
    write_and_sync(&ventoy_json_path, final_json.as_bytes())?;
    written.push("ventoy/ventoy.json".to_string());
    for f in &payload.ventoy_files {
        let p = f
            .path
            .split('/')
            .fold(out_dir.to_path_buf(), |acc, c| acc.join(c));
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_and_sync(&p, &f.contents)?;
        written.push(f.path.clone());
    }
    Ok(written)
}

/// Write `ventoy/ventoy.json` + templates for an existing Ventoy stick (legacy BIOS fallback).
pub fn export_ventoy_bundle(
    payload: &GeneratedPayload,
    out_dir: &Path,
) -> Result<Vec<String>, UsbError> {
    export_ventoy_bundle_with_options(payload, out_dir, None)
}

/// Copy a staged offline package & Flatpak OSTree cache tree into `<ventoy_root>/gfl/cache/`
/// so Ventoy installations install direct packages and Flatpaks 100% offline.
pub fn export_offline_cache_to_ventoy(
    offline_cache_dir: &Path,
    ventoy_root: &Path,
) -> Result<(usize, u64), UsbError> {
    let entries = crate::collect_offline_cache_entries(offline_cache_dir)?;
    let dest_base = ventoy_root.join("gfl").join("cache");
    std::fs::create_dir_all(&dest_base)?;
    let mut files = 0usize;
    let mut bytes = 0u64;
    for (rel, src_path, _) in entries {
        let dst = dest_base.join(&rel);
        if let Some(p) = dst.parent() {
            std::fs::create_dir_all(p)?;
        }
        let data = std::fs::read(&src_path)?;
        write_and_sync(&dst, &data)?;
        files += 1;
        bytes = bytes.saturating_add(data.len() as u64);
    }
    Ok((files, bytes))
}
