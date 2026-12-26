//! Lightweight exports that work with the *untouched* official ISO.

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gfl_schema::{GeneratedPayload, SafetyMode, UserIntent};
use hadris_iso::read::PathSeparator;
use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};
use serde::{Deserialize, Serialize};

use crate::UsbError;

/// Zero-secret sidecar (`gfl/ventoy/<distro_id>--<slug>.meta.json`) written alongside each
/// GoForLinux Ventoy auto-install template so recipes on a stick can be inspected or removed
/// without parsing embedded Kickstart / cloud-init scripts or storing secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VentoyRecipeMeta {
    pub template_path: String,
    pub distro_id: String,
    pub image_path: String,
    pub safety_mode: String,
    pub username: String,
    pub hostname: String,
    pub region: String,
    pub has_offline_cache: bool,
}

/// Summary of an auto-install template currently configured in `ventoy/ventoy.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VentoyInstalledRecipe {
    pub image: String,
    pub template_path: String,
    pub distro_id: Option<String>,
    pub safety_mode: Option<String>,
    pub profile_label: String,
    pub iso_exists_on_drive: bool,
}

const MAX_VENTOY_JSON_BYTES: u64 = 4 * 1024 * 1024;

fn read_to_string_bounded(path: &Path, max_bytes: u64) -> std::io::Result<String> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT (0x0020_0000)
        opts.custom_flags(0x0020_0000);
    }
    let f = opts.open(path)?;
    let meta = f.metadata()?;
    if !meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("refusing non-regular file `{}`", path.display()),
        ));
    }
    if meta.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("file `{}` exceeds {max_bytes}-byte limit", path.display()),
        ));
    }
    let mut out = String::new();
    f.take(max_bytes + 1).read_to_string(&mut out)?;
    if out.len() as u64 > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("file `{}` exceeds {max_bytes}-byte limit", path.display()),
        ));
    }
    Ok(out)
}

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Atomically write bytes to `path` via a unique sibling temp file (`CREATE_NEW`) + `sync_all()` +
/// `rename()` so a mid-write crash, unplug, or `ENOSPC` never truncates an existing `ventoy.json`.
fn write_and_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("refusing to overwrite symlink `{}`", path.display()),
        ));
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("gfl-out");
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.gfl-tmp-{}-{seq}", std::process::id()));
    let mut f = crate::offline_stage::open_create_new_nofollow(&tmp_path)?;
    let res = (|| -> std::io::Result<()> {
        f.write_all(bytes)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    drop(f);
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    #[cfg(windows)]
    let rename_res = {
        let mut last_err = None;
        let mut ok = false;
        for attempt in 0..5 {
            match std::fs::rename(&tmp_path, path) {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && attempt < 4 => {
                    last_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(e) => {
                    last_err = Some(e);
                    break;
                }
            }
        }
        if ok {
            Ok(())
        } else {
            Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
        }
    };
    #[cfg(not(windows))]
    let rename_res = std::fs::rename(&tmp_path, path);

    if let Err(e) = rename_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

/// Stream a `Read` source into `path` and `sync_all()` without buffering large packages in RAM.
fn stream_write_and_sync(path: &Path, src: &mut dyn Read) -> std::io::Result<u64> {
    let mut f = crate::offline_stage::open_write_nofollow(path)?;
    let n = std::io::copy(src, &mut f)?;
    f.flush()?;
    f.sync_all()?;
    Ok(n)
}

#[derive(Default)]
struct SeedDirNode {
    subdirs: std::collections::BTreeMap<String, SeedDirNode>,
    files: Vec<(String, Vec<u8>)>,
}

impl SeedDirNode {
    fn insert(&mut self, rel_path: &str, contents: Vec<u8>) {
        let parts: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
        let Some((leaf, dirs)) = parts.split_last() else {
            return;
        };
        let mut cur = self;
        for &d in dirs {
            cur = cur.subdirs.entry(d.to_string()).or_default();
        }
        cur.files.push(((*leaf).to_string(), contents));
    }

    fn into_iso_files(self) -> Vec<IsoFile> {
        let mut out = Vec::with_capacity(self.subdirs.len() + self.files.len());
        for (dir_name, child) in self.subdirs {
            out.push(IsoFile::Directory {
                name: Arc::new(dir_name),
                children: child.into_iso_files(),
            });
        }
        for (file_name, contents) in self.files {
            out.push(IsoFile::File {
                name: Arc::new(file_name),
                contents,
            });
        }
        out
    }
}

/// Build a tiny ISO (labelled `CIDATA` for cloud-init/Subiquity or `OEMDRV` for Anaconda)
/// holding the unattended config, plus a `<out>.README.txt` with boot instructions.
pub fn export_vm_seed_iso(payload: &GeneratedPayload, out_iso: &Path) -> Result<(), UsbError> {
    let mut tree = SeedDirNode::default();
    for f in &payload.vm_seed_files {
        crate::check_rel_path(&f.path)?;
        tree.insert(&f.path, f.contents.clone());
    }
    let files: Vec<IsoFile> = tree.into_iso_files();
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

/// Strictly validate that `template_path` begins with `/gfl/ventoy/` and resolves to a direct
/// child filename under `gfl/ventoy/` with zero `..`, `.`, `\`, `:`, or nested traversal.
/// Returns the relative path (`"gfl/ventoy/<filename>"`).
fn validate_gfl_ventoy_path(template_path: &str) -> Result<String, UsbError> {
    let Some(file_name) = template_path.strip_prefix("/gfl/ventoy/") else {
        return Err(UsbError::UnsafePath(format!(
            "Ventoy recipe path `{template_path}` must start with `/gfl/ventoy/`"
        )));
    };
    if file_name.is_empty() || file_name.contains('/') {
        return Err(UsbError::UnsafePath(format!(
            "Ventoy recipe path `{template_path}` must name a direct file inside `/gfl/ventoy/`"
        )));
    }
    let rel = format!("gfl/ventoy/{file_name}");
    crate::check_rel_path(&rel)?;
    Ok(rel)
}

/// Compute the sidecar relative path (`"gfl/ventoy/<stem>.meta.json"`) for a validated
/// GoForLinux Ventoy template (`"/gfl/ventoy/<stem>.<ext>"`).
fn sidecar_rel_path_for_template(template_path: &str) -> Option<String> {
    let rel = validate_gfl_ventoy_path(template_path).ok()?;
    if rel.ends_with(".meta.json") || rel.ends_with(".tar.gz") {
        return None;
    }
    let (stem, _) = rel.rsplit_once('.')?;
    Some(format!("{stem}.meta.json"))
}

fn remove_file_nofollow(path: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("refusing to delete directory `{}` as file", path.display()),
                ));
            }
            std::fs::remove_file(path)?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn infer_distro_and_slug_from_template(template_path: &str) -> Option<(String, String, String)> {
    let file_name = template_path.strip_prefix("/gfl/ventoy/")?;
    if file_name.ends_with(".meta.json") || file_name.ends_with(".tar.gz") {
        return None;
    }
    let (stem, _) = file_name.rsplit_once('.')?;
    let (distro_id, raw_slug) = stem.split_once("--")?;
    let (profile_slug, safety) = if let Some(s) = raw_slug.strip_suffix("-full-wipe") {
        (s.to_string(), "full_wipe_unattended".to_string())
    } else if let Some(s) = raw_slug.strip_suffix("-safe") {
        (s.to_string(), "interactive_storage".to_string())
    } else {
        (raw_slug.to_string(), "interactive_storage".to_string())
    };
    Some((distro_id.to_string(), profile_slug, safety))
}

fn is_ventoy_profile_payload_referenced<'a>(
    templates: impl IntoIterator<Item = &'a str>,
    distro: &str,
    slug: &str,
) -> bool {
    templates.into_iter().any(|tpl| {
        let lower = tpl.to_ascii_lowercase();
        infer_distro_and_slug_from_template(&lower)
            .is_some_and(|(d, s, _)| d.eq_ignore_ascii_case(distro) && s.eq_ignore_ascii_case(slug))
    })
}

fn remove_ventoy_profile_payload_dir_nofollow(root: &Path, distro: &str, slug: &str) {
    if let Ok(valid_rel) =
        validate_gfl_ventoy_path(&format!("/gfl/ventoy/{distro}--{slug}-payload"))
    {
        let payload_dir = valid_rel
            .split('/')
            .fold(root.to_path_buf(), |acc, c| acc.join(c));
        if let Ok(meta) = std::fs::symlink_metadata(&payload_dir)
            && !meta.file_type().is_symlink()
            && meta.file_type().is_dir()
        {
            let _ = std::fs::remove_dir_all(&payload_dir);
        }
    }
}

fn build_recipe_meta_for_template(
    payload: &GeneratedPayload,
    template_path: &str,
    image_path: &str,
    out_dir: &Path,
) -> VentoyRecipeMeta {
    let redacted_intent: Option<UserIntent> = payload
        .overlay("gfl/intent.redacted.json")
        .and_then(|f| serde_json::from_slice(&f.contents).ok());

    let inferred = infer_distro_and_slug_from_template(template_path);
    let safety_mode = if let Some((_, _, ref s)) = inferred {
        s.clone()
    } else if let Some(ref i) = redacted_intent {
        match i.target.safety_mode {
            SafetyMode::InteractiveStorage => "interactive_storage".to_string(),
            SafetyMode::FullWipeUnattended => "full_wipe_unattended".to_string(),
        }
    } else {
        "interactive_storage".to_string()
    };

    let (username, hostname, region, intent_cache) = match &redacted_intent {
        Some(i) => (
            i.identity.username.clone(),
            i.identity.hostname.clone(),
            i.localization.region_profile.as_str().to_string(),
            i.output.bundle_offline_packages,
        ),
        None => {
            let fallback_user = inferred
                .as_ref()
                .map(|(_, slug, _)| slug.clone())
                .unwrap_or_else(|| "linux".to_string());
            (fallback_user, String::new(), "global".to_string(), false)
        }
    };

    let has_offline_cache = intent_cache || out_dir.join("gfl/cache").is_dir();

    VentoyRecipeMeta {
        template_path: template_path.to_string(),
        distro_id: payload.distro_id.clone(),
        image_path: image_path.to_string(),
        safety_mode,
        username,
        hostname,
        region,
        has_offline_cache,
    }
}

/// Resolve a relative path under `root` case-insensitively so Windows/FAT32 ISO paths inside
/// `ventoy.json` (e.g. `"/FEDORA-KDE-DESKTOP-LIVE-45-1.4.X86_64.ISO"`) accurately detect files on
/// case-sensitive Linux/macOS filesystems too.
fn iso_path_exists_on_drive(ventoy_root: &Path, ventoy_image: &str) -> bool {
    let rel = ventoy_image.trim_start_matches('/');
    if crate::check_rel_path(rel).is_err() {
        return false;
    }
    let direct = rel
        .split('/')
        .fold(ventoy_root.to_path_buf(), |acc, c| acc.join(c));
    if direct.is_file() {
        return true;
    }
    let mut cur = ventoy_root.to_path_buf();
    let comps: Vec<&str> = rel.split('/').collect();
    for (idx, comp) in comps.iter().enumerate() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            return false;
        };
        let found = rd.flatten().find(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(comp))
        });
        let Some(matched) = found else {
            return false;
        };
        let Ok(ft) = matched.file_type() else {
            return false;
        };
        if idx + 1 == comps.len() {
            return ft.is_file();
        }
        if !ft.is_dir() {
            return false;
        }
        cur = matched.path();
    }
    false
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

fn merge_auto_install_array(
    ex_obj: &mut serde_json::Map<String, serde_json::Value>,
    incoming: &serde_json::Value,
    replace_templates: bool,
) -> Result<(), UsbError> {
    let Some(in_items) = incoming.get("auto_install").and_then(|v| v.as_array()) else {
        return Ok(());
    };
    if in_items.is_empty() {
        return Ok(());
    }
    let arr = ex_obj
        .entry("auto_install".to_string())
        .or_insert_with(|| serde_json::Value::Array(Vec::new()));
    let Some(list) = arr.as_array_mut() else {
        return Err(UsbError::Layout(
            "existing ventoy/ventoy.json `auto_install` field is not an array; refusing to overwrite"
                .into(),
        ));
    };

    if !replace_templates {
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

/// Merge `"injection"` entries:
/// - When `replace_templates == false`, deduplicate strictly by `(image, archive)` pair so
///   unrelated `injection` entries (for other ISOs OR user/coexisting archives on the same ISO)
///   are never clobbered.
/// - When `replace_templates == true`, remove prior GoForLinux `/gfl/ventoy/*` injection entries
///   for replaced `auto_install` images while still preserving non-GoForLinux user `injection`
///   archives and deduplicating incoming `(image, archive)` pairs.
fn merge_injection_array(
    ex_obj: &mut serde_json::Map<String, serde_json::Value>,
    incoming: &serde_json::Value,
    replace_templates: bool,
) -> Result<(), UsbError> {
    let incoming_auto_images: Vec<&str> = incoming
        .get("auto_install")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.get("image").and_then(|v| v.as_str()))
                .collect()
        })
        .unwrap_or_default();

    let in_items = incoming
        .get("injection")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    if in_items.is_empty() && !(replace_templates && ex_obj.contains_key("injection")) {
        return Ok(());
    }

    let arr = ex_obj
        .entry("injection".to_string())
        .or_insert_with(|| serde_json::Value::Array(Vec::new()));
    let Some(list) = arr.as_array_mut() else {
        return Err(UsbError::Layout(
            "existing ventoy/ventoy.json `injection` field is not an array; refusing to overwrite"
                .into(),
        ));
    };

    if replace_templates && !incoming_auto_images.is_empty() {
        list.retain(|item| {
            let img = item.get("image").and_then(|v| v.as_str()).unwrap_or("");
            let arch = item.get("archive").and_then(|v| v.as_str()).unwrap_or("");
            let matches_replaced_img = incoming_auto_images
                .iter()
                .any(|in_img| img.eq_ignore_ascii_case(in_img));
            !(matches_replaced_img && arch.starts_with("/gfl/ventoy/"))
        });
    }

    for in_item in in_items {
        let in_img = in_item.get("image").and_then(|v| v.as_str()).unwrap_or("");
        let in_arch = in_item
            .get("archive")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if let Some(existing_slot) = list.iter_mut().find(|item| {
            let ex_img = item.get("image").and_then(|v| v.as_str()).unwrap_or("");
            let ex_arch = item.get("archive").and_then(|v| v.as_str()).unwrap_or("");
            ex_img.eq_ignore_ascii_case(in_img) && ex_arch.eq_ignore_ascii_case(in_arch)
        }) {
            *existing_slot = in_item;
        } else {
            list.push(in_item);
        }
    }

    if list.is_empty() {
        ex_obj.remove("injection");
    }
    Ok(())
}

/// Collect all GoForLinux `/gfl/ventoy/*` template paths and injection archive paths referenced
/// anywhere inside a `ventoy.json` document.
fn collect_referenced_gfl_ventoy_paths(
    doc: &serde_json::Value,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut templates = BTreeSet::new();
    let mut archives = BTreeSet::new();
    if let Some(arr) = doc.get("auto_install").and_then(|v| v.as_array()) {
        for entry in arr {
            for tpl in extract_template_strings(entry.get("template")) {
                if tpl.starts_with("/gfl/ventoy/") {
                    templates.insert(tpl.to_ascii_lowercase());
                }
            }
        }
    }
    if let Some(arr) = doc.get("injection").and_then(|v| v.as_array()) {
        for entry in arr {
            if let Some(arch) = entry.get("archive").and_then(|v| v.as_str())
                && arch.starts_with("/gfl/ventoy/")
            {
                archives.insert(arch.to_ascii_lowercase());
            }
        }
    }
    (templates, archives)
}

/// Merge a newly generated `ventoy.json` document into an existing one (preserving unrelated
/// Ventoy plugins, rules for other ISOs, and—unless `replace_templates` is `true`—coexisting
/// GoForLinux or user auto-install templates and injection entries).
///
/// Strips an optional UTF-8 BOM (`\u{FEFF}`, common when edited in Windows Notepad) and fails
/// safely instead of clobbering malformed user configs.
fn merge_ventoy_json(
    existing_raw: &str,
    incoming_raw: &str,
    replace_templates: bool,
) -> Result<(String, Vec<String>, Vec<String>), UsbError> {
    let trimmed = existing_raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok((incoming_raw.to_string(), Vec::new(), Vec::new()));
    }
    let mut existing: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
        UsbError::Layout(format!(
            "existing ventoy/ventoy.json is not valid JSON ({e}); refusing to overwrite"
        ))
    })?;
    let incoming: serde_json::Value = serde_json::from_str(incoming_raw)
        .map_err(|e| UsbError::Layout(format!("invalid generated ventoy.json ({e})")))?;
    if !existing.is_object() {
        return Err(UsbError::Layout(
            "existing ventoy/ventoy.json root is not a JSON object; refusing to overwrite".into(),
        ));
    }

    // Snapshot `/gfl/ventoy/*` templates & archives previously attached to incoming `image`(s)
    // so `replace_templates == true` can remove orphan files from disk cleanly.
    let mut old_gfl_templates_for_image = Vec::new();
    let mut old_gfl_archives_for_image = Vec::new();
    if replace_templates {
        let incoming_images: Vec<&str> = incoming
            .get("auto_install")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| i.get("image").and_then(|v| v.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(arr) = existing.get("auto_install").and_then(|v| v.as_array()) {
            for entry in arr {
                let img = entry.get("image").and_then(|v| v.as_str()).unwrap_or("");
                if incoming_images
                    .iter()
                    .any(|in_img| in_img.eq_ignore_ascii_case(img))
                {
                    for tpl in extract_template_strings(entry.get("template")) {
                        if tpl.starts_with("/gfl/ventoy/") {
                            old_gfl_templates_for_image.push(tpl);
                        }
                    }
                }
            }
        }
        if let Some(arr) = existing.get("injection").and_then(|v| v.as_array()) {
            for entry in arr {
                let img = entry.get("image").and_then(|v| v.as_str()).unwrap_or("");
                if incoming_images
                    .iter()
                    .any(|in_img| in_img.eq_ignore_ascii_case(img))
                    && let Some(arch) = entry.get("archive").and_then(|v| v.as_str())
                    && arch.starts_with("/gfl/ventoy/")
                {
                    old_gfl_archives_for_image.push(arch.to_string());
                }
            }
        }
    }

    {
        let ex_obj = existing.as_object_mut().expect("checked object");
        merge_auto_install_array(ex_obj, &incoming, replace_templates)?;
        merge_injection_array(ex_obj, &incoming, replace_templates)?;
    }

    let (still_tpls, still_archs) = collect_referenced_gfl_ventoy_paths(&existing);
    old_gfl_templates_for_image.retain(|t| !still_tpls.contains(&t.to_ascii_lowercase()));
    old_gfl_archives_for_image.retain(|a| !still_archs.contains(&a.to_ascii_lowercase()));

    let serialized = serde_json::to_string_pretty(&existing)
        .map_err(|e| UsbError::Layout(format!("failed to serialize merged ventoy.json: {e}")))?;
    Ok((
        serialized,
        old_gfl_templates_for_image,
        old_gfl_archives_for_image,
    ))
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

/// Write `ventoy/ventoy.json` + profile-slugged templates + zero-secret `.meta.json` sidecars
/// for an existing Ventoy stick.
/// When `replace_templates` is `false` (default), new templates are appended to any existing
/// `"template"` array for the same ISO so multiple recipes coexist in Ventoy's boot menu.
/// When `replace_templates` is `true`, superseded `/gfl/ventoy/*` template and `.meta.json`
/// files for that ISO are removed from disk so no orphan files remain.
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

    let incoming_doc: serde_json::Value = serde_json::from_str(&resolved_incoming_json)
        .map_err(|e| UsbError::Layout(format!("invalid generated ventoy.json ({e})")))?;

    let mut written = Vec::new();
    let ventoy_dir = out_dir.join("ventoy");
    std::fs::create_dir_all(&ventoy_dir)?;
    let ventoy_json_path = ventoy_dir.join("ventoy.json");
    let (final_json, obsolete_templates, obsolete_archives) =
        match read_to_string_bounded(&ventoy_json_path, MAX_VENTOY_JSON_BYTES) {
            Ok(existing) => {
                merge_ventoy_json(&existing, &resolved_incoming_json, replace_templates)?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (resolved_incoming_json.clone(), Vec::new(), Vec::new())
            }
            Err(e) => return Err(UsbError::Io(e)),
        };
    // Safe atomic order:
    // 1. Write all new payload files + `.meta.json` sidecars FIRST so pulling the stick mid-export
    //    never leaves `ventoy.json` referencing nonexistent templates or bridges.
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

    // Write zero-secret `.meta.json` sidecar for each GoForLinux `auto_install` template.
    if let Some(arr) = incoming_doc.get("auto_install").and_then(|v| v.as_array()) {
        for entry in arr {
            let image_path = entry
                .get("image")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            for tpl in extract_template_strings(entry.get("template")) {
                let Some(meta_rel) = sidecar_rel_path_for_template(&tpl) else {
                    continue;
                };
                let meta = build_recipe_meta_for_template(payload, &tpl, &image_path, out_dir);
                let meta_bytes = serde_json::to_vec_pretty(&meta).map_err(|e| {
                    UsbError::Layout(format!("failed to serialize Ventoy recipe metadata: {e}"))
                })?;
                let meta_disk = meta_rel
                    .split('/')
                    .fold(out_dir.to_path_buf(), |acc, c| acc.join(c));
                if let Some(parent) = meta_disk.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                write_and_sync(&meta_disk, &meta_bytes)?;
                if !written.contains(&meta_rel) {
                    written.push(meta_rel);
                }
            }
        }
    }

    // 2. Atomically swap `ventoy/ventoy.json` only AFTER every referenced file is synced on disk.
    write_and_sync(&ventoy_json_path, final_json.as_bytes())?;
    written.push("ventoy/ventoy.json".to_string());

    let still_referenced_templates: BTreeSet<String> = if obsolete_templates.is_empty() {
        BTreeSet::new()
    } else {
        serde_json::from_str::<serde_json::Value>(&final_json)
            .map(|doc| collect_referenced_gfl_ventoy_paths(&doc).0)
            .unwrap_or_default()
    };

    // 3. Delete obsolete replaced `/gfl/ventoy/*` templates, `.meta.json`, unused per-profile
    //    payload directories, and unused bridge archives LAST.
    for old_tpl in obsolete_templates {
        if let Ok(rel_tpl) = validate_gfl_ventoy_path(&old_tpl) {
            let disk_tpl = rel_tpl
                .split('/')
                .fold(out_dir.to_path_buf(), |acc, c| acc.join(c));
            let _ = remove_file_nofollow(&disk_tpl);
        }
        if let Some(rel_meta) = sidecar_rel_path_for_template(&old_tpl) {
            let disk_meta = rel_meta
                .split('/')
                .fold(out_dir.to_path_buf(), |acc, c| acc.join(c));
            let _ = remove_file_nofollow(&disk_meta);
        }
        if let Some((distro, slug, _)) = infer_distro_and_slug_from_template(&old_tpl)
            && !is_ventoy_profile_payload_referenced(
                still_referenced_templates.iter().map(String::as_str),
                &distro,
                &slug,
            )
        {
            remove_ventoy_profile_payload_dir_nofollow(out_dir, &distro, &slug);
        }
    }
    for old_arch in obsolete_archives {
        if let Ok(rel_arch) = validate_gfl_ventoy_path(&old_arch) {
            let disk_arch = rel_arch
                .split('/')
                .fold(out_dir.to_path_buf(), |acc, c| acc.join(c));
            let _ = remove_file_nofollow(&disk_arch);
        }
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

fn merge_offline_cache_manifest_bytes(
    existing_bytes: &[u8],
    incoming_bytes: &[u8],
) -> Option<Vec<u8>> {
    let mut ex: serde_json::Value = serde_json::from_slice(existing_bytes).ok()?;
    let inc: serde_json::Value = serde_json::from_slice(incoming_bytes).ok()?;
    let ex_obj = ex.as_object_mut()?;
    let inc_obj = inc.as_object()?;

    // Recompute deduplicated `total_bytes` so re-exporting overlapping packages/OSTree bundles
    // does not double-count shared bytes.
    let ex_direct_sum: u64 = ex_obj
        .get("direct_packages")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.get("size_bytes").and_then(|s| s.as_u64()))
                .sum()
        })
        .unwrap_or(0);
    let inc_direct_sum: u64 = inc_obj
        .get("direct_packages")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.get("size_bytes").and_then(|s| s.as_u64()))
                .sum()
        })
        .unwrap_or(0);
    let ex_ostree_est = ex_obj
        .get("total_bytes")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .saturating_sub(ex_direct_sum);
    let inc_ostree_est = inc_obj
        .get("total_bytes")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .saturating_sub(inc_direct_sum);
    // Merge `direct_packages` by `filename` so earlier coexisting direct `.deb`/`.rpm` installers stay listed.
    if let Some(inc_pkgs) = inc_obj.get("direct_packages").and_then(|v| v.as_array()) {
        let mut merged_pkgs = ex_obj
            .get("direct_packages")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for pkg in inc_pkgs {
            let fname = pkg.get("filename").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(slot) = merged_pkgs.iter_mut().find(|p| {
                p.get("filename")
                    .and_then(|v| v.as_str())
                    .is_some_and(|f| f.eq_ignore_ascii_case(fname))
            }) {
                *slot = pkg.clone();
            } else {
                merged_pkgs.push(pkg.clone());
            }
        }
        ex_obj.insert(
            "direct_packages".into(),
            serde_json::Value::Array(merged_pkgs),
        );
    }

    for str_arr_key in ["flatpak_apps", "ostree_refs"] {
        if let Some(inc_list) = inc_obj.get(str_arr_key).and_then(|v| v.as_array()) {
            let mut merged = ex_obj
                .get(str_arr_key)
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            for item in inc_list {
                if let Some(s) = item.as_str()
                    && !merged.iter().any(|m| m.as_str() == Some(s))
                {
                    merged.push(item.clone());
                }
            }
            ex_obj.insert(str_arr_key.into(), serde_json::Value::Array(merged));
        }
    }

    let merged_direct_sum: u64 = ex_obj
        .get("direct_packages")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.get("size_bytes").and_then(|s| s.as_u64()))
                .sum()
        })
        .unwrap_or(0);
    // Avoid double-counting overlapping OSTree runtimes when re-exporting to the same stick.
    let merged_total = merged_direct_sum.saturating_add(ex_ostree_est.max(inc_ostree_est));
    ex_obj.insert(
        "total_bytes".into(),
        serde_json::Value::Number(serde_json::Number::from(merged_total)),
    );

    serde_json::to_vec_pretty(&ex).ok()
}

/// Copy & merge a staged offline package & Flatpak OSTree cache tree into `<ventoy_root>/gfl/cache/`
/// without deleting existing `gfl/cache/direct/` installers from earlier coexisting recipes.
pub fn export_offline_cache_to_ventoy(
    offline_cache_dir: &Path,
    ventoy_root: &Path,
) -> Result<(usize, u64), UsbError> {
    let entries = crate::collect_offline_cache_entries(offline_cache_dir)?;
    let dest_base = ventoy_root.join("gfl").join("cache");
    std::fs::create_dir_all(&dest_base)?;
    let mut files = 0usize;
    let mut bytes = 0u64;
    for (rel, src_path, expected_sz) in entries {
        let dst = rel
            .split('/')
            .fold(dest_base.clone(), |acc: PathBuf, c| acc.join(c));
        if let Some(p) = dst.parent() {
            std::fs::create_dir_all(p)?;
        }
        let (mut src_file, meta) = crate::open_regular_file_nofollow(&src_path)?;
        if meta.len() != expected_sz {
            return Err(UsbError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "staged offline cache file `{}` changed size during export ({} != {expected_sz})",
                    src_path.display(),
                    meta.len()
                ),
            )));
        }
        if rel == "gfl-cache-manifest.json" {
            let mut incoming_bytes = Vec::with_capacity(expected_sz as usize);
            src_file.read_to_end(&mut incoming_bytes)?;
            let out_bytes = if dst.is_file()
                && let Ok(existing_bytes) = std::fs::read(&dst)
                && let Some(merged) =
                    merge_offline_cache_manifest_bytes(&existing_bytes, &incoming_bytes)
            {
                merged
            } else {
                incoming_bytes
            };
            write_and_sync(&dst, &out_bytes)?;
            files += 1;
            bytes = bytes.saturating_add(out_bytes.len() as u64);
        } else {
            let copied = stream_write_and_sync(&dst, &mut src_file)?;
            files += 1;
            bytes = bytes.saturating_add(copied);
        }
    }

    // Mark `.meta.json` sidecars on the stick as having an offline cache present.
    let ventoy_gfl_dir = ventoy_root.join("gfl").join("ventoy");
    if let Ok(rd) = std::fs::read_dir(&ventoy_gfl_dir) {
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_file() {
                continue;
            }
            let p = entry.path();
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".meta.json"))
                && let Ok(raw) = std::fs::read(&p)
                && let Ok(mut meta) = serde_json::from_slice::<VentoyRecipeMeta>(&raw)
                && !meta.has_offline_cache
            {
                meta.has_offline_cache = true;
                if let Ok(updated) = serde_json::to_vec_pretty(&meta) {
                    let _ = write_and_sync(&p, &updated);
                }
            }
        }
    }

    Ok((files, bytes))
}

/// Inspect all auto-install recipes configured in `ventoy/ventoy.json` under `ventoy_root`,
/// enriching GoForLinux templates from their zero-secret `.meta.json` sidecars and checking
/// whether each referenced `.iso` file exists on the drive.
pub fn inspect_ventoy_recipes(ventoy_root: &Path) -> Result<Vec<VentoyInstalledRecipe>, UsbError> {
    let json_path = ventoy_root.join("ventoy").join("ventoy.json");
    let raw = match std::fs::read_to_string(&json_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(UsbError::Io(e)),
    };
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let doc: serde_json::Value = serde_json::from_str(trimmed)
        .map_err(|e| UsbError::Layout(format!("ventoy/ventoy.json is not valid JSON ({e})")))?;
    let Some(obj) = doc.as_object() else {
        return Err(UsbError::Layout(
            "ventoy/ventoy.json root is not a JSON object".into(),
        ));
    };
    let Some(arr) = obj.get("auto_install").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    for entry in arr {
        let Some(image) = entry.get("image").and_then(|v| v.as_str()) else {
            continue;
        };
        let iso_exists_on_drive = iso_path_exists_on_drive(ventoy_root, image);
        for tpl in extract_template_strings(entry.get("template")) {
            let sidecar_meta: Option<VentoyRecipeMeta> = sidecar_rel_path_for_template(&tpl)
                .and_then(|rel| {
                    let p = rel
                        .split('/')
                        .fold(ventoy_root.to_path_buf(), |acc, c| acc.join(c));
                    let meta = std::fs::symlink_metadata(&p).ok()?;
                    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                        return None;
                    }
                    let bytes = std::fs::read(&p).ok()?;
                    serde_json::from_slice(&bytes).ok()
                });

            let (distro_id, safety_mode, profile_label) = if let Some(m) = sidecar_meta {
                let label = if !m.username.is_empty() && !m.hostname.is_empty() {
                    format!("{}@{} ({})", m.username, m.hostname, m.region)
                } else if !m.username.is_empty() {
                    format!("{} ({})", m.username, m.region)
                } else {
                    m.distro_id.clone()
                };
                (Some(m.distro_id), Some(m.safety_mode), label)
            } else if let Some((d_id, slug, safety)) = infer_distro_and_slug_from_template(&tpl) {
                (Some(d_id), Some(safety), slug)
            } else {
                let basename = tpl.rsplit('/').next().unwrap_or(&tpl).to_string();
                (None, None, basename)
            };

            out.push(VentoyInstalledRecipe {
                image: image.to_string(),
                template_path: tpl,
                distro_id,
                safety_mode,
                profile_label,
                iso_exists_on_drive,
            });
        }
    }
    Ok(out)
}

/// Remove a single GoForLinux recipe (`template_path`, which MUST start with `/gfl/ventoy/` with
/// zero `..` traversal) from `ventoy/ventoy.json`, prune any unused GoForLinux `injection` entry
/// if no templates remain for that distro/image, and delete `/gfl/ventoy/<file>` + `.meta.json`
/// from disk. Returns `Ok(true)` if the recipe existed in `ventoy.json` or on disk.
pub fn remove_ventoy_recipe(ventoy_root: &Path, template_path: &str) -> Result<bool, UsbError> {
    let rel_tpl = validate_gfl_ventoy_path(template_path)?;
    if rel_tpl.ends_with(".meta.json") || rel_tpl.ends_with(".tar.gz") {
        return Err(UsbError::UnsafePath(format!(
            "`{template_path}` is not a removable Ventoy auto-install template"
        )));
    }
    let meta_rel = sidecar_rel_path_for_template(template_path);

    // Read sidecar `.meta.json` before deleting so we know `distro_id` accurately even for custom names.
    let disk_meta_opt = meta_rel.as_ref().map(|r| {
        r.split('/')
            .fold(ventoy_root.to_path_buf(), |acc, c| acc.join(c))
    });
    let target_distro_id: Option<String> = disk_meta_opt
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<VentoyRecipeMeta>(&b).ok())
        .map(|m| m.distro_id)
        .or_else(|| infer_distro_and_slug_from_template(template_path).map(|(d, _, _)| d));

    let mut removed_any = false;
    let mut orphaned_archives: Vec<String> = Vec::new();
    let mut profile_payload_still_referenced = false;
    let target_profile =
        infer_distro_and_slug_from_template(template_path).map(|(d, slug, _)| (d, slug));
    let json_path = ventoy_root.join("ventoy").join("ventoy.json");

    match read_to_string_bounded(&json_path, MAX_VENTOY_JSON_BYTES) {
        Ok(raw) => {
            let trimmed = raw.trim_start_matches('\u{feff}').trim();
            if !trimmed.is_empty() {
                let mut doc: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
                    UsbError::Layout(format!(
                        "ventoy/ventoy.json is not valid JSON ({e}); refusing to modify"
                    ))
                })?;
                let Some(obj) = doc.as_object_mut() else {
                    return Err(UsbError::Layout(
                        "ventoy/ventoy.json root is not a JSON object".into(),
                    ));
                };

                let mut affected_images: Vec<String> = Vec::new();
                let mut remaining_templates_for_image: BTreeSet<String> = BTreeSet::new();
                let mut remaining_gfl_templates: Vec<String> = Vec::new();

                if let Some(auto_arr) = obj.get_mut("auto_install").and_then(|v| v.as_array_mut()) {
                    for entry in auto_arr.iter_mut() {
                        let img = entry
                            .get("image")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let tpls = extract_template_strings(entry.get("template"));
                        let mut kept = Vec::with_capacity(tpls.len());
                        for t in tpls {
                            if t.eq_ignore_ascii_case(template_path) {
                                removed_any = true;
                                if !img.is_empty() {
                                    affected_images.push(img.clone());
                                }
                            } else {
                                kept.push(t);
                            }
                        }
                        if !kept.is_empty() {
                            if !img.is_empty() {
                                remaining_templates_for_image.insert(img.to_ascii_lowercase());
                            }
                            for k in &kept {
                                if k.starts_with("/gfl/ventoy/") {
                                    remaining_gfl_templates.push(k.clone());
                                }
                            }
                        }
                        if let Some(map) = entry.as_object_mut() {
                            map.insert(
                                "template".into(),
                                serde_json::Value::Array(
                                    kept.into_iter().map(serde_json::Value::String).collect(),
                                ),
                            );
                        }
                    }
                    auto_arr.retain(|entry| {
                        !extract_template_strings(entry.get("template")).is_empty()
                    });
                }

                if let Some((ref distro, ref slug)) = target_profile {
                    profile_payload_still_referenced = is_ventoy_profile_payload_referenced(
                        remaining_gfl_templates.iter().map(String::as_str),
                        distro,
                        slug,
                    );
                }

                // Prune GoForLinux `injection` entries if no templates remain for that image
                // (or if no templates remain for `target_distro_id`).
                let distro_still_has_templates = target_distro_id.as_ref().is_some_and(|d_id| {
                    let prefix = format!("/gfl/ventoy/{d_id}--").to_ascii_lowercase();
                    remaining_gfl_templates
                        .iter()
                        .any(|t| t.to_ascii_lowercase().starts_with(&prefix))
                });

                if let Some(inj_arr) = obj.get_mut("injection").and_then(|v| v.as_array_mut()) {
                    let mut pruned_candidates = Vec::new();
                    inj_arr.retain(|item| {
                        let img = item.get("image").and_then(|v| v.as_str()).unwrap_or("");
                        let arch = item.get("archive").and_then(|v| v.as_str()).unwrap_or("");
                        if !arch.starts_with("/gfl/ventoy/") {
                            return true; // Never remove user custom injection entries!
                        }
                        let image_was_emptied = affected_images
                            .iter()
                            .any(|a| a.eq_ignore_ascii_case(img))
                            && !remaining_templates_for_image.contains(&img.to_ascii_lowercase());
                        let distro_arch_unused = target_distro_id.as_ref().is_some_and(|d_id| {
                            arch.to_ascii_lowercase()
                                .starts_with(&format!("/gfl/ventoy/{d_id}-").to_ascii_lowercase())
                                && !distro_still_has_templates
                        });
                        if image_was_emptied || distro_arch_unused {
                            pruned_candidates.push(arch.to_string());
                            removed_any = true;
                            false
                        } else {
                            true
                        }
                    });
                    let still_referenced: BTreeSet<String> = inj_arr
                        .iter()
                        .filter_map(|i| i.get("archive").and_then(|v| v.as_str()))
                        .map(|s| s.to_ascii_lowercase())
                        .collect();
                    if inj_arr.is_empty() {
                        obj.remove("injection");
                    }
                    for cand in pruned_candidates {
                        if !still_referenced.contains(&cand.to_ascii_lowercase()) {
                            orphaned_archives.push(cand);
                        }
                    }
                }

                if removed_any {
                    let out_json = serde_json::to_string_pretty(&doc).map_err(|e| {
                        UsbError::Layout(format!("failed to serialize ventoy.json: {e}"))
                    })?;
                    write_and_sync(&json_path, out_json.as_bytes())?;
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(UsbError::Io(e)),
    }

    let disk_tpl = rel_tpl
        .split('/')
        .fold(ventoy_root.to_path_buf(), |acc, c| acc.join(c));
    if remove_file_nofollow(&disk_tpl)? {
        removed_any = true;
    }
    if let Some(disk_meta) = disk_meta_opt
        && remove_file_nofollow(&disk_meta)?
    {
        removed_any = true;
    }
    for arch in orphaned_archives {
        if let Ok(rel_arch) = validate_gfl_ventoy_path(&arch) {
            let disk_arch = rel_arch
                .split('/')
                .fold(ventoy_root.to_path_buf(), |acc, c| acc.join(c));
            let _ = remove_file_nofollow(&disk_arch);
        }
    }
    if !profile_payload_still_referenced && let Some((ref distro, ref slug)) = target_profile {
        remove_ventoy_profile_payload_dir_nofollow(ventoy_root, distro, slug);
    }

    Ok(removed_any)
}
