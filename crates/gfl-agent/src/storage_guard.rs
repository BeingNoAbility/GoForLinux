//! Fail-closed Single-Internal-Disk Storage Guard (`gfl-agent storage-guard`).
//!
//! Replaces 400+ lines of duplicated inline shell + Python3/PyYAML scripts across
//! `ubuntu.rs` and `fedora.rs`. Refuses unattended wipe unless **exactly 1** qualifying
//! writable, non-USB, non-removable, >= 8 GiB internal disk exists that does NOT back
//! the live/installer/seed/Ventoy medium or active swap/mounted system volumes.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::sys::{unescape_proc_mount_path, write_file_mode};

const MIN_TARGET_SECTORS: u64 = 16_777_216; // 8 GiB in 512B sectors

const PROTECTED_LABELS: &[&str] = &["GOFORLINUX", "GFL_VAULT", "GFLBOOT", "GFLCACHE", "CIDATA"];

const PROTECTED_MOUNT_PREFIXES: &[&str] = &[
    "/cdrom",
    "/isodevice",
    "/run/initramfs/live",
    "/run/initramfs/isoscan",
    "/run/rootfsbase",
    "/run/install/repo",
    "/run/install/source",
    "/run/gfl-seed",
    "/run/gfl-agent-src",
    "/run/gfl-cidata",
    "/run/gfl-togo-seed",
    "/run/gfl-offline-cache",
    "/run/media",
    "/media",
    "/mnt",
];

#[derive(Debug, Clone)]
pub struct StorageGuardConfig {
    pub sys_block_dir: PathBuf,
    pub sys_class_block_dir: PathBuf,
    pub proc_mounts: PathBuf,
    pub proc_swaps: PathBuf,
    pub by_label_dir: PathBuf,
    pub by_id_dir: PathBuf,
    pub log_file: PathBuf,
    pub expected_serial: Option<String>,
}

impl Default for StorageGuardConfig {
    fn default() -> Self {
        Self {
            sys_block_dir: PathBuf::from("/sys/block"),
            sys_class_block_dir: PathBuf::from("/sys/class/block"),
            proc_mounts: PathBuf::from("/proc/mounts"),
            proc_swaps: PathBuf::from("/proc/swaps"),
            by_label_dir: PathBuf::from("/dev/disk/by-label"),
            by_id_dir: PathBuf::from("/dev/disk/by-id"),
            log_file: PathBuf::from("/var/log/goforlinux-storage-guard.log"),
            expected_serial: None,
        }
    }
}

fn log_line(cfg: &StorageGuardConfig, msg: &str) {
    if let Some(p) = cfg.log_file.parent() {
        let _ = fs::create_dir_all(p);
    }
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&cfg.log_file)
    {
        let _ = writeln!(f, "[goforlinux-storage-guard] {msg}");
    }
    eprintln!("[goforlinux-storage-guard] {msg}");
}

fn add_dev_name(excluded: &mut BTreeSet<String>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let resolved = if trimmed.starts_with('/') {
        fs::canonicalize(trimmed).ok()
    } else {
        None
    };
    let base = resolved
        .as_deref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| trimmed.rsplit('/').next().unwrap_or(trimmed).to_string());
    if !base.is_empty() {
        excluded.insert(base);
    }
}

fn collect_excluded_devices(cfg: &StorageGuardConfig) -> BTreeSet<String> {
    let mut excluded = BTreeSet::new();

    // 1. Live / installer mount sources in `/proc/mounts` (and root `/` if backed by real block dev).
    let mounts_raw = fs::read_to_string(&cfg.proc_mounts).unwrap_or_default();
    let mut mount_entries: Vec<(String, String)> = Vec::new();
    for line in mounts_raw.lines() {
        let mut cols = line.split_whitespace();
        let (Some(dev_raw), Some(mp_raw)) = (cols.next(), cols.next()) else {
            continue;
        };
        let dev = unescape_proc_mount_path(dev_raw);
        let mp = unescape_proc_mount_path(mp_raw);
        let is_protected_mp = mp == "/"
            || PROTECTED_MOUNT_PREFIXES
                .iter()
                .any(|p| mp == *p || mp.starts_with(&format!("{p}/")));
        if is_protected_mp && dev.starts_with('/') {
            add_dev_name(&mut excluded, &dev);
        }
        mount_entries.push((dev, mp));
    }

    // 2. Active swap devices in `/proc/swaps`.
    if let Ok(swaps_raw) = fs::read_to_string(&cfg.proc_swaps) {
        for line in swaps_raw.lines().skip(1) {
            if let Some(dev) = line.split_whitespace().next()
                && dev.starts_with('/')
            {
                add_dev_name(&mut excluded, dev);
            }
        }
    }

    // 3. Known installer/seed/Ventoy/To-Go volume labels in `/dev/disk/by-label`.
    if let Ok(entries) = fs::read_dir(&cfg.by_label_dir) {
        for entry in entries.flatten() {
            let name_up = entry.file_name().to_string_lossy().to_ascii_uppercase();
            if PROTECTED_LABELS.contains(&name_up.as_str()) {
                add_dev_name(&mut excluded, &entry.path().to_string_lossy());
            }
        }
    }

    // 4. Unified fixpoint expansion (up to 6 hops): trace BOTH dm/md/partition slaves AND
    //    `loop/backing_file` on every hop so Ventoy/squashfs chains like `dm-0 -> loop0 -> sdb1 -> sdb`
    //    are traced completely regardless of nesting order.
    for _ in 0..6 {
        let before = excluded.len();
        let current: Vec<String> = excluded.iter().cloned().collect();
        for ex in current {
            for base in [&cfg.sys_class_block_dir, &cfg.sys_block_dir] {
                let node_dir = base.join(&ex);
                if let Ok(slaves) = fs::read_dir(node_dir.join("slaves")) {
                    for s in slaves.flatten() {
                        add_dev_name(&mut excluded, &s.file_name().to_string_lossy());
                    }
                }
                if ex.starts_with("loop")
                    && let Ok(bf) = fs::read_to_string(node_dir.join("loop/backing_file"))
                {
                    let bf = bf.trim();
                    if !bf.is_empty() {
                        let mut best_mp = "";
                        let mut best_dev = "";
                        for (mdev, mmp) in &mount_entries {
                            if mmp == "/" || !mdev.starts_with('/') {
                                continue;
                            }
                            if (bf == mmp || bf.starts_with(&format!("{mmp}/")))
                                && mmp.len() > best_mp.len()
                            {
                                best_mp = mmp;
                                best_dev = mdev;
                            }
                        }
                        if !best_dev.is_empty() {
                            add_dev_name(&mut excluded, best_dev);
                        }
                    }
                }
            }
        }
        if excluded.len() == before {
            break;
        }
    }

    excluded
}

fn is_virtual_or_boot_device(name: &str) -> bool {
    name.starts_with("loop")
        || name.starts_with("ram")
        || name.starts_with("zram")
        || name.starts_with("sr")
        || name.starts_with("fd")
        || name.starts_with("dm-")
        || name.starts_with("md")
        || name.starts_with("mtdblock")
        || name.starts_with("nbd")
        || name.starts_with("zd")
        || (name.starts_with("mmcblk") && (name.contains("boot") || name.contains("rpmb")))
}

fn has_active_holders(disk_dir: &Path) -> bool {
    let dir_non_empty = |p: &Path| {
        fs::read_dir(p)
            .ok()
            .is_some_and(|mut it| it.next().is_some())
    };
    if dir_non_empty(&disk_dir.join("holders")) {
        return true;
    }
    if let Ok(entries) = fs::read_dir(disk_dir) {
        for child in entries.flatten() {
            let p = child.path();
            if p.join("partition").is_file() && dir_non_empty(&p.join("holders")) {
                return true;
            }
        }
    }
    false
}

/// Discover qualifying non-USB, non-excluded, writable `>= 8 GiB` internal block disks.
pub fn discover_qualifying_internal_disks(cfg: &StorageGuardConfig) -> Vec<String> {
    let excluded = collect_excluded_devices(cfg);
    let Ok(entries) = fs::read_dir(&cfg.sys_block_dir) else {
        return Vec::new();
    };
    let mut names: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    names.sort();

    let mut candidates = Vec::new();
    for entry in names {
        let Some(d) = entry.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if is_virtual_or_boot_device(&d) {
            continue;
        }
        let is_excl = excluded.contains(&d) || excluded.iter().any(|ex| entry.join(ex).exists());
        if is_excl {
            log_line(
                cfg,
                &format!("skip {d}: backs installer, seed, or mounted/swap volume"),
            );
            continue;
        }
        let ro = fs::read_to_string(entry.join("ro"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if ro == "1" {
            log_line(cfg, &format!("skip {d}: read-only"));
            continue;
        }
        let canonical_dev = fs::canonicalize(entry.join("device"))
            .or_else(|_| fs::canonicalize(&entry))
            .ok();
        let dev_link = canonical_dev
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        if dev_link.contains("/usb")
            || dev_link.contains("/thunderbolt")
            || canonical_dev
                .as_deref()
                .is_some_and(has_untrusted_pci_ancestor)
        {
            log_line(
                cfg,
                &format!("skip {d}: external USB/Thunderbolt/untrusted-PCI bus ({dev_link})"),
            );
            continue;
        }
        let rem = fs::read_to_string(entry.join("removable"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if rem == "1" {
            log_line(cfg, &format!("skip {d}: removable external media"));
            continue;
        }
        if d.starts_with("mmcblk") {
            let mmc_type = fs::read_to_string(entry.join("device/type"))
                .unwrap_or_default()
                .trim()
                .to_string();
            if mmc_type != "MMC" {
                log_line(
                    cfg,
                    &format!(
                        "skip {d}: mmcblk device/type is `{mmc_type}` (require soldered eMMC `MMC`, refuse SD/SDIO/unknown)"
                    ),
                );
                continue;
            }
        }
        if has_active_holders(&entry) {
            log_line(
                cfg,
                &format!("skip {d}: has active RAID/LVM/dm-crypt holders"),
            );
            continue;
        }
        let sectors: u64 = fs::read_to_string(entry.join("size"))
            .unwrap_or_default()
            .trim()
            .parse()
            .unwrap_or(0);
        if sectors < MIN_TARGET_SECTORS {
            log_line(
                cfg,
                &format!("skip {d}: smaller than 8 GiB ({sectors} sectors)"),
            );
            continue;
        }
        candidates.push(d);
    }

    log_line(
        cfg,
        &format!(
            "qualifying internal disks ({}): {}",
            candidates.len(),
            if candidates.is_empty() {
                "none".to_string()
            } else {
                candidates.join(", ")
            }
        ),
    );
    candidates
}

fn has_untrusted_pci_ancestor(start: &Path) -> bool {
    let mut cur = Some(start);
    for _ in 0..6 {
        let Some(dir) = cur else {
            break;
        };
        if let Ok(val) = fs::read_to_string(dir.join("untrusted"))
            && val.trim() == "1"
        {
            return true;
        }
        cur = dir.parent();
    }
    false
}

fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ').count()
}

fn strip_yaml_key_block(lines: &[String], target_indent: usize, key: &str) -> Vec<String> {
    let prefix = format!("{key}:");
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0usize;
    while i < lines.len() {
        let line = &lines[i];
        let trimmed = line.trim();
        let indent = leading_spaces(line);
        if !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && indent == target_indent
            && trimmed.starts_with(&prefix)
        {
            let rest = trimmed[prefix.len()..].trim();
            let has_inline_val = !rest.is_empty() && !rest.starts_with('#');
            i += 1;
            while i < lines.len() {
                let next_trimmed = lines[i].trim();
                let next_indent = leading_spaces(&lines[i]);
                if next_trimmed.is_empty() || next_trimmed.starts_with('#') {
                    // Stop skipping before top-level comments, otherwise absorb blank lines in block.
                    if next_trimmed.starts_with('#') && next_indent <= target_indent {
                        break;
                    }
                    i += 1;
                    continue;
                }
                // PyYAML and serde_yaml emit zero-extra-indent sequences (`indent == target_indent`,
                // starting with `- ` or `-`) directly under a block mapping key.
                let is_same_indent_seq_item = !has_inline_val
                    && next_indent == target_indent
                    && (next_trimmed == "-" || next_trimmed.starts_with("- "));
                if next_indent > target_indent || is_same_indent_seq_item {
                    i += 1;
                } else {
                    break;
                }
            }
            continue;
        }
        out.push(line.clone());
        i += 1;
    }
    out
}

fn extract_interactive_sections(lines: &[String], target_indent: usize) -> Vec<String> {
    let mut sections = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        let indent = leading_spaces(&lines[i]);
        if indent == target_indent
            && let Some(rest) = trimmed.strip_prefix("interactive-sections:")
        {
            let rest = rest.trim();
            if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                for item in inner.split(',') {
                    let clean = item.trim().trim_matches(['"', '\'']);
                    if !clean.is_empty() {
                        sections.push(clean.to_string());
                    }
                }
                break;
            }
            i += 1;
            while i < lines.len() {
                let nt = lines[i].trim();
                let ni = leading_spaces(&lines[i]);
                if nt.is_empty() || nt.starts_with('#') {
                    i += 1;
                    continue;
                }
                let is_same_indent_seq_item =
                    ni == target_indent && (nt == "-" || nt.starts_with("- "));
                if ni < target_indent || (ni == target_indent && !is_same_indent_seq_item) {
                    break;
                }
                if let Some(item) = nt.strip_prefix('-') {
                    let clean = item.trim().trim_matches(['"', '\'']);
                    if !clean.is_empty() {
                        sections.push(clean.to_string());
                    }
                }
                i += 1;
            }
            break;
        }
        i += 1;
    }
    sections
}

/// Pure-Rust structured YAML updater for Ubuntu Subiquity's `/autoinstall.yaml` (eliminates
/// archived `serde_yaml` / `unsafe-libyaml` C bindings from the static musl `gfl-agent`).
fn rewrite_ubuntu_autoinstall_yaml(raw: &str, selected_disk: Option<&str>) -> io::Result<String> {
    let mut lines: Vec<String> = raw.lines().map(ToOwned::to_owned).collect();

    // Locate `autoinstall:` mapping header if present; otherwise edit root-level keys.
    let mut autoinstall_idx: Option<usize> = None;
    let mut section_indent = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" {
            continue;
        }
        if leading_spaces(line) == 0 && trimmed == "autoinstall:" {
            autoinstall_idx = Some(idx);
            // Detect child indentation of the first non-comment line under `autoinstall:`.
            section_indent = 2;
            for next in &lines[idx + 1..] {
                let nt = next.trim();
                if nt.is_empty() || nt.starts_with('#') {
                    continue;
                }
                let ni = leading_spaces(next);
                if ni > 0 {
                    section_indent = ni;
                }
                break;
            }
            break;
        }
    }

    // Validate that the file looks like a YAML mapping (contains at least one `key:` line).
    let has_mapping_key = lines.iter().any(|l| {
        let t = l.trim();
        !t.is_empty() && !t.starts_with('#') && !t.starts_with('-') && t.contains(':')
    });
    if !has_mapping_key {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "autoinstall root document is not a YAML mapping",
        ));
    }

    let mut sections = extract_interactive_sections(&lines, section_indent);
    lines = strip_yaml_key_block(&lines, section_indent, "storage");
    lines = strip_yaml_key_block(&lines, section_indent, "interactive-sections");

    let ind = " ".repeat(section_indent);
    let mut injected = Vec::new();
    if let Some(disk_path) = selected_disk {
        sections.retain(|s| s != "storage");
        injected.push(format!("{ind}storage:"));
        injected.push(format!("{ind}  layout:"));
        injected.push(format!("{ind}    name: direct"));
        injected.push(format!("{ind}    match:"));
        injected.push(format!("{ind}      path: {disk_path}"));
    } else if !sections.iter().any(|s| s == "storage") {
        sections.push("storage".to_string());
    }
    if !sections.is_empty() {
        injected.push(format!("{ind}interactive-sections:"));
        for s in &sections {
            injected.push(format!("{ind}  - {s}"));
        }
    }

    // Insert right after the last line belonging to the `autoinstall:` block, and ALWAYS before
    // any YAML document-end marker (`...`).
    let insert_at = if let Some(ai_pos) = autoinstall_idx {
        let mut pos = ai_pos + 1;
        while pos < lines.len() {
            let t = lines[pos].trim();
            if t == "..." {
                break;
            }
            if t.is_empty() || t.starts_with('#') || leading_spaces(&lines[pos]) > 0 {
                pos += 1;
            } else {
                break;
            }
        }
        pos
    } else {
        lines
            .iter()
            .position(|l| l.trim() == "...")
            .unwrap_or(lines.len())
    };
    lines.splice(insert_at..insert_at, injected);

    let mut out = lines.join("\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

/// Read a disk's hardware serial across NVMe (`device/serial`), SATA/SCSI (`device/vpd_pg80`),
/// and `/dev/disk/by-id` symlinks (`ata-*_<SERIAL>`, `scsi-*_<SERIAL>`, `nvme-*_<SERIAL>`).
fn read_disk_serial(cfg: &StorageGuardConfig, disk_name: &str) -> Option<String> {
    let dev_dir = cfg.sys_block_dir.join(disk_name).join("device");
    if let Ok(s) = fs::read_to_string(dev_dir.join("serial")) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    // SCSI VPD Page 0x80 (Unit Serial Number): 4-byte binary header + ASCII serial bytes.
    if let Ok(raw) = fs::read(dev_dir.join("vpd_pg80"))
        && raw.len() > 4
    {
        let serial: String = raw[4..]
            .iter()
            .copied()
            .filter(|&b| b.is_ascii_graphic() || b == b' ')
            .map(char::from)
            .collect();
        let trimmed = serial.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    // Fallback: `/dev/disk/by-id/{ata,scsi,nvme}-<model>_<serial>` resolving to `/dev/<disk_name>`.
    if let Ok(entries) = fs::read_dir(&cfg.by_id_dir) {
        let mut names: Vec<_> = entries.flatten().collect();
        names.sort_by_key(|e| e.file_name());
        for ent in names {
            let fname = ent.file_name().to_string_lossy().into_owned();
            if fname.contains("-part")
                || fname.starts_with("wwn-")
                || fname.starts_with("nvme-eui.")
            {
                continue;
            }
            if !(fname.starts_with("ata-")
                || fname.starts_with("scsi-")
                || fname.starts_with("nvme-"))
            {
                continue;
            }
            let target_base = fs::canonicalize(ent.path())
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            if target_base.as_deref() == Some(disk_name)
                && let Some((_, ser)) = fname.rsplit_once('_')
                && !ser.trim().is_empty()
            {
                return Some(ser.trim().to_string());
            }
        }
    }
    None
}

/// Apply the single-disk storage guard to Ubuntu Subiquity's `/autoinstall.yaml`.
pub fn apply_ubuntu_autoinstall(
    cfg: &StorageGuardConfig,
    autoinstall_path: &Path,
) -> io::Result<Option<String>> {
    let disks = discover_qualifying_internal_disks(cfg);
    let raw = fs::read_to_string(autoinstall_path)?;

    let selected = if disks.len() == 1 {
        let disk_path = format!("/dev/{}", disks[0]);
        if let Some(ref exp_serial) = cfg.expected_serial
            && !exp_serial.trim().is_empty()
        {
            let actual = read_disk_serial(cfg, &disks[0]).unwrap_or_default();
            if !actual.eq_ignore_ascii_case(exp_serial.trim()) {
                log_line(
                    cfg,
                    &format!(
                        "falling back to interactive storage: {disk_path} serial `{actual}` != expected `{}`",
                        exp_serial.trim()
                    ),
                );
                None
            } else {
                log_line(
                    cfg,
                    &format!(
                        "selected single internal disk {disk_path} (serial matched) for unattended wipe"
                    ),
                );
                Some(disk_path)
            }
        } else {
            log_line(
                cfg,
                &format!("selected single internal disk {disk_path} for unattended wipe"),
            );
            Some(disk_path)
        }
    } else {
        log_line(
            cfg,
            &format!(
                "falling back to interactive storage selection: found {} qualifying internal disk(s)",
                disks.len()
            ),
        );
        None
    };

    let out = rewrite_ubuntu_autoinstall_yaml(&raw, selected.as_deref())?;
    write_file_mode(autoinstall_path, out.as_bytes(), 0o600)?;
    Ok(selected)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn mk_disk(sys_block: &Path, name: &str, sectors: u64, ro: u8, usb: bool) {
        let d = sys_block.join(name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("size"), format!("{sectors}\n")).unwrap();
        fs::write(d.join("ro"), format!("{ro}\n")).unwrap();
        fs::write(d.join("removable"), "0\n").unwrap();
        if usb {
            let fake_usb = sys_block.parent().unwrap().join("devices/pci0/usb1/target");
            fs::create_dir_all(&fake_usb).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(&fake_usb, d.join("device")).unwrap();
        }
    }

    #[test]
    fn ubuntu_storage_guard_selects_single_nvme_and_falls_back_on_multi_or_usb_only() {
        let tmp = tempfile::tempdir().unwrap();
        let sys_block = tmp.path().join("sys_block");
        let sys_class = tmp.path().join("sys_class");
        let by_label = tmp.path().join("by_label");
        fs::create_dir_all(&sys_block).unwrap();
        fs::create_dir_all(&sys_class).unwrap();
        fs::create_dir_all(&by_label).unwrap();

        let cfg = StorageGuardConfig {
            sys_block_dir: sys_block.clone(),
            sys_class_block_dir: sys_class,
            proc_mounts: tmp.path().join("mounts"),
            proc_swaps: tmp.path().join("swaps"),
            by_label_dir: by_label,
            by_id_dir: tmp.path().join("by_id"),
            log_file: tmp.path().join("guard.log"),
            expected_serial: None,
        };
        fs::write(&cfg.proc_mounts, "").unwrap();
        fs::write(&cfg.proc_swaps, "Filename\tType\n").unwrap();

        // Case 1: USB stick ONLY -> MUST refuse wipe and enable interactive storage!
        mk_disk(&sys_block, "sda", 64_000_000, 0, true);
        let ai_path = tmp.path().join("autoinstall.yaml");
        fs::write(
            &ai_path,
            "#cloud-config\nautoinstall:\n  version: 1\n  storage:\n    layout:\n      name: direct\n",
        )
        .unwrap();
        let res = apply_ubuntu_autoinstall(&cfg, &ai_path).unwrap();
        assert_eq!(res, None);
        let txt = fs::read_to_string(&ai_path).unwrap();
        assert!(txt.contains("interactive-sections:"));
        assert!(!txt.contains("name: direct"));

        // Case 2: 1 NVMe + 1 USB -> pins exactly `/dev/nvme0n1`!
        mk_disk(&sys_block, "nvme0n1", 500_000_000, 0, false);
        let res2 = apply_ubuntu_autoinstall(&cfg, &ai_path).unwrap();
        assert_eq!(res2.as_deref(), Some("/dev/nvme0n1"));
        let txt2 = fs::read_to_string(&ai_path).unwrap();
        assert!(txt2.contains("/dev/nvme0n1"));
        assert!(!txt2.contains("interactive-sections"));

        // Case 3: 2 internal disks -> MUST fall back to interactive storage!
        mk_disk(&sys_block, "sdb", 1_000_000_000, 0, false);
        let res3 = apply_ubuntu_autoinstall(&cfg, &ai_path).unwrap();
        assert_eq!(res3, None);
        let txt3 = fs::read_to_string(&ai_path).unwrap();
        assert!(txt3.contains("interactive-sections:"));
        assert!(!txt3.contains("name: direct"));

        // Case 4: External Thunderbolt/USB4 NVMe with PCI ancestor `untrusted == 1` MUST be excluded!
        let pci_untrusted = tmp.path().join("devices/pci0000:00/0000:00:07.0");
        let tb_nvme_dev = pci_untrusted.join("0000:3a:00.0/nvme/nvme1");
        fs::create_dir_all(&tb_nvme_dev).unwrap();
        fs::write(pci_untrusted.join("untrusted"), "1\n").unwrap();
        let tb_blk = sys_block.join("nvme1n1");
        fs::create_dir_all(&tb_blk).unwrap();
        fs::write(tb_blk.join("size"), "500000000\n").unwrap();
        fs::write(tb_blk.join("ro"), "0\n").unwrap();
        fs::write(tb_blk.join("removable"), "0\n").unwrap();
        std::os::unix::fs::symlink(&tb_nvme_dev, tb_blk.join("device")).unwrap();
        let discovered = discover_qualifying_internal_disks(&cfg);
        assert!(
            !discovered.contains(&"nvme1n1".to_string()),
            "Thunderbolt untrusted PCI NVMe must never qualify: {discovered:?}"
        );

        // Case 5: Removable `sd*` disk (`removable == 1`) MUST be excluded even without `/usb` sysfs path.
        let rem_sd = sys_block.join("sdc");
        fs::create_dir_all(&rem_sd).unwrap();
        fs::write(rem_sd.join("size"), "500000000\n").unwrap();
        fs::write(rem_sd.join("ro"), "0\n").unwrap();
        fs::write(rem_sd.join("removable"), "1\n").unwrap();
        assert!(!discover_qualifying_internal_disks(&cfg).contains(&"sdc".to_string()));

        // Case 6: `dm-0 -> loop0 -> backing_file (/run/initramfs/isoscan/iso) -> sdd1 -> sdd` MUST exclude `sdd`!
        let sdd = sys_block.join("sdd");
        fs::create_dir_all(sdd.join("sdd1")).unwrap();
        fs::write(sdd.join("size"), "500000000\n").unwrap();
        fs::write(sdd.join("ro"), "0\n").unwrap();
        fs::write(sdd.join("removable"), "0\n").unwrap();
        fs::create_dir_all(cfg.sys_class_block_dir.join("dm-0/slaves/loop0")).unwrap();
        fs::create_dir_all(cfg.sys_class_block_dir.join("loop0/loop")).unwrap();
        fs::write(
            cfg.sys_class_block_dir.join("loop0/loop/backing_file"),
            "/run/initramfs/isoscan/ubuntu.iso\n",
        )
        .unwrap();
        fs::write(
            &cfg.proc_mounts,
            "/dev/dm-0 /run/initramfs/live iso9660 ro 0 0\n/dev/sdd1 /run/initramfs/isoscan exfat ro 0 0\n",
        )
        .unwrap();
        assert!(!discover_qualifying_internal_disks(&cfg).contains(&"sdd".to_string()));

        // Case 7: YAML document-end marker `...` must remain AFTER injected keys.
        let with_end = rewrite_ubuntu_autoinstall_yaml(
            "#cloud-config\nautoinstall:\n  version: 1\n...\n",
            Some("/dev/nvme0n1"),
        )
        .unwrap();
        let storage_pos = with_end.find("storage:").unwrap();
        let end_pos = with_end.find("\n...\n").unwrap();
        assert!(
            storage_pos < end_pos,
            "storage injected after `...`:\n{with_end}"
        );

        // Case 8: PyYAML / serde_yaml zero-extra-indent sequences (`- network` at same indent as
        // `interactive-sections:`) must be parsed AND stripped cleanly without leaving orphan items!
        let pyyaml_input = "#cloud-config\nautoinstall:\n  version: 1\n  interactive-sections:\n  - network\n  - identity\n  storage:\n    layout:\n      name: direct\n";
        let fallback_yaml = rewrite_ubuntu_autoinstall_yaml(pyyaml_input, None).unwrap();
        assert!(fallback_yaml.contains("- network"));
        assert!(fallback_yaml.contains("- identity"));
        assert!(fallback_yaml.contains("- storage"));
        // Verify zero duplicate or orphan `- network` lines!
        assert_eq!(
            fallback_yaml.matches("- network").count(),
            1,
            "{fallback_yaml}"
        );

        let pinned_yaml =
            rewrite_ubuntu_autoinstall_yaml(pyyaml_input, Some("/dev/nvme0n1")).unwrap();
        assert!(pinned_yaml.contains("- network"));
        assert!(pinned_yaml.contains("- identity"));
        assert!(!pinned_yaml.contains("- storage"));
        assert_eq!(pinned_yaml.matches("- network").count(), 1, "{pinned_yaml}");

        // Case 9: PCIe SD card reader (`mmcblk0` with `removable=0`, `device/type=SD` or missing)
        // MUST be excluded, while soldered eMMC (`device/type=MMC`) qualifies; disks with active
        // `holders/` (RAID/LVM/dm-crypt) and space-escaped `/proc/mounts` (`\040`) are excluded!
        let tmp2 = tempfile::tempdir().unwrap();
        let sb2 = tmp2.path().join("sys_block");
        let sc2 = tmp2.path().join("sys_class");
        let bl2 = tmp2.path().join("by_label");
        fs::create_dir_all(&sb2).unwrap();
        fs::create_dir_all(&sc2).unwrap();
        fs::create_dir_all(&bl2).unwrap();
        let cfg2 = StorageGuardConfig {
            sys_block_dir: sb2.clone(),
            sys_class_block_dir: sc2.clone(),
            proc_mounts: tmp2.path().join("mounts"),
            proc_swaps: tmp2.path().join("swaps"),
            by_label_dir: bl2,
            by_id_dir: tmp2.path().join("by_id"),
            log_file: tmp2.path().join("guard2.log"),
            expected_serial: None,
        };
        fs::write(&cfg2.proc_swaps, "Filename\tType\n").unwrap();

        // mmcblk0: external PCIe SD card (`type=SD`, `removable=0`) -> MUST be skipped!
        let sd_card = sb2.join("mmcblk0");
        fs::create_dir_all(sd_card.join("device")).unwrap();
        fs::write(sd_card.join("size"), "500000000\n").unwrap();
        fs::write(sd_card.join("ro"), "0\n").unwrap();
        fs::write(sd_card.join("removable"), "0\n").unwrap();
        fs::write(sd_card.join("device/type"), "SD\n").unwrap();

        // mmcblk1: missing `device/type` -> fail-closed MUST be skipped!
        let mmc_unknown = sb2.join("mmcblk1");
        fs::create_dir_all(&mmc_unknown).unwrap();
        fs::write(mmc_unknown.join("size"), "500000000\n").unwrap();
        fs::write(mmc_unknown.join("ro"), "0\n").unwrap();
        fs::write(mmc_unknown.join("removable"), "0\n").unwrap();

        // mmcblk2: real soldered eMMC (`type=MMC`) -> MUST qualify!
        let emmc = sb2.join("mmcblk2");
        fs::create_dir_all(emmc.join("device")).unwrap();
        fs::write(emmc.join("size"), "500000000\n").unwrap();
        fs::write(emmc.join("ro"), "0\n").unwrap();
        fs::write(emmc.join("removable"), "0\n").unwrap();
        fs::write(emmc.join("device/type"), "MMC\n").unwrap();

        // nvme0n1: RAID/LVM member with active `holders/md0` -> MUST be skipped!
        let raid_member = sb2.join("nvme0n1");
        fs::create_dir_all(raid_member.join("holders")).unwrap();
        fs::write(raid_member.join("holders/md0"), "").unwrap();
        fs::write(raid_member.join("size"), "500000000\n").unwrap();
        fs::write(raid_member.join("ro"), "0\n").unwrap();
        fs::write(raid_member.join("removable"), "0\n").unwrap();

        // sde: hosts a loop ISO mounted at a space-containing path `/mnt/My\040USB` -> MUST be skipped!
        let sde = sb2.join("sde");
        fs::create_dir_all(sde.join("sde1")).unwrap();
        fs::write(sde.join("size"), "500000000\n").unwrap();
        fs::write(sde.join("ro"), "0\n").unwrap();
        fs::write(sde.join("removable"), "0\n").unwrap();
        fs::create_dir_all(sc2.join("loop0/loop")).unwrap();
        fs::write(
            sc2.join("loop0/loop/backing_file"),
            "/mnt/My USB/ubuntu.iso\n",
        )
        .unwrap();
        fs::write(
            &cfg2.proc_mounts,
            "/dev/loop0 /run/gfl-seed iso9660 ro 0 0\n/dev/sde1 /mnt/My\\040USB exfat ro 0 0\n",
        )
        .unwrap();

        assert_eq!(discover_qualifying_internal_disks(&cfg2), vec!["mmcblk2"]);
    }

    #[test]
    fn storage_guard_reads_sata_serial_from_vpd_pg80_and_by_id_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let sb = tmp.path().join("sys_block");
        let sc = tmp.path().join("sys_class");
        let bl = tmp.path().join("by_label");
        let bi = tmp.path().join("by_id");
        let dev_dir = tmp.path().join("dev");
        fs::create_dir_all(&sb).unwrap();
        fs::create_dir_all(&sc).unwrap();
        fs::create_dir_all(&bl).unwrap();
        fs::create_dir_all(&bi).unwrap();
        fs::create_dir_all(&dev_dir).unwrap();

        // Disk 1: SATA disk with no `device/serial`, only SCSI `vpd_pg80` (4-byte header + ASCII).
        let sda = sb.join("sda");
        fs::create_dir_all(sda.join("device")).unwrap();
        fs::write(sda.join("size"), "500000000\n").unwrap();
        fs::write(sda.join("ro"), "0\n").unwrap();
        fs::write(sda.join("removable"), "0\n").unwrap();
        let mut vpd = vec![0x00, 0x80, 0x00, 0x0c];
        vpd.extend_from_slice(b"  WD-SATA1234  ");
        fs::write(sda.join("device/vpd_pg80"), vpd).unwrap();

        let cfg = StorageGuardConfig {
            sys_block_dir: sb.clone(),
            sys_class_block_dir: sc,
            proc_mounts: tmp.path().join("mounts"),
            proc_swaps: tmp.path().join("swaps"),
            by_label_dir: bl,
            by_id_dir: bi.clone(),
            log_file: tmp.path().join("guard.log"),
            expected_serial: Some("WD-SATA1234".into()),
        };
        assert_eq!(
            read_disk_serial(&cfg, "sda").as_deref(),
            Some("WD-SATA1234")
        );

        // Disk 2: SATA disk with neither `serial` nor `vpd_pg80`, only `/dev/disk/by-id/ata-*_<SERIAL>`.
        let sdb = sb.join("sdb");
        fs::create_dir_all(sdb.join("device")).unwrap();
        let fake_sdb = dev_dir.join("sdb");
        fs::write(&fake_sdb, b"").unwrap();
        std::os::unix::fs::symlink(&fake_sdb, bi.join("ata-Samsung_SSD_870_EVO_S6PTNX0T99999"))
            .unwrap();
        assert_eq!(
            read_disk_serial(&cfg, "sdb").as_deref(),
            Some("S6PTNX0T99999")
        );
    }
}
