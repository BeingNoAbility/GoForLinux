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

use serde_yaml::Value as YamlValue;

use crate::sys::write_file_mode;

const MIN_TARGET_SECTORS: u64 = 16_777_216; // 8 GiB in 512B sectors

const PROTECTED_LABELS: &[&str] = &[
    "GOFORLINUX",
    "GFLBOOT",
    "GFLCACHE",
    "GFLSEED",
    "GFLROOT",
    "GFLTOGOEFI",
    "CIDATA",
    "OEMDRV",
    "VENTOY",
    "VTOYEFI",
];

const PROTECTED_MOUNT_PREFIXES: &[&str] = &[
    "/cdrom",
    "/isodevice",
    "/run/initramfs/live",
    "/run/install/repo",
    "/run/install/source",
    "/media",
];

#[derive(Debug, Clone)]
pub struct StorageGuardConfig {
    pub sys_block_dir: PathBuf,
    pub sys_class_block_dir: PathBuf,
    pub proc_mounts: PathBuf,
    pub proc_swaps: PathBuf,
    pub by_label_dir: PathBuf,
    pub log_file: PathBuf,
}

impl Default for StorageGuardConfig {
    fn default() -> Self {
        Self {
            sys_block_dir: PathBuf::from("/sys/block"),
            sys_class_block_dir: PathBuf::from("/sys/class/block"),
            proc_mounts: PathBuf::from("/proc/mounts"),
            proc_swaps: PathBuf::from("/proc/swaps"),
            by_label_dir: PathBuf::from("/dev/disk/by-label"),
            log_file: PathBuf::from("/var/log/goforlinux-storage-guard.log"),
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
        let (Some(dev), Some(mp)) = (cols.next(), cols.next()) else {
            continue;
        };
        mount_entries.push((dev.to_string(), mp.to_string()));
        let is_protected_mp = mp == "/"
            || PROTECTED_MOUNT_PREFIXES
                .iter()
                .any(|p| mp == *p || mp.starts_with(&format!("{p}/")));
        if is_protected_mp && dev.starts_with('/') {
            add_dev_name(&mut excluded, dev);
        }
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

    // 4. Loop backing files: trace loop devices backing live media back to their hosting partition.
    for dir in [&cfg.sys_block_dir, &cfg.sys_class_block_dir] {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("loop") || !excluded.contains(&name) {
                continue;
            }
            let Ok(bf) = fs::read_to_string(entry.path().join("loop/backing_file")) else {
                continue;
            };
            let bf = bf.trim();
            if bf.is_empty() {
                continue;
            }
            let mut best_mp = "";
            let mut best_dev = "";
            for (mdev, mmp) in &mount_entries {
                if mmp == "/" || !mdev.starts_with('/') {
                    continue;
                }
                if (bf == mmp || bf.starts_with(&format!("{mmp}/"))) && mmp.len() > best_mp.len() {
                    best_mp = mmp;
                    best_dev = mdev;
                }
            }
            if !best_dev.is_empty() {
                add_dev_name(&mut excluded, best_dev);
            }
        }
    }

    // 5. Expand dm/md/partition slaves up to 4 hops.
    for _ in 0..4 {
        let current: Vec<String> = excluded.iter().cloned().collect();
        for ex in current {
            for base in [&cfg.sys_class_block_dir, &cfg.sys_block_dir] {
                let sdir = base.join(&ex).join("slaves");
                if let Ok(slaves) = fs::read_dir(sdir) {
                    for s in slaves.flatten() {
                        add_dev_name(&mut excluded, &s.file_name().to_string_lossy());
                    }
                }
            }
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
        let dev_link = fs::canonicalize(entry.join("device"))
            .or_else(|_| fs::canonicalize(&entry))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        if dev_link.contains("/usb") || dev_link.contains("/thunderbolt") {
            log_line(
                cfg,
                &format!("skip {d}: external USB/Thunderbolt bus ({dev_link})"),
            );
            continue;
        }
        let rem = fs::read_to_string(entry.join("removable"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if rem == "1" && (d.starts_with("mmcblk") || d.starts_with("sr") || d.starts_with("fd")) {
            log_line(cfg, &format!("skip {d}: removable external media"));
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

/// Apply the single-disk storage guard to Ubuntu Subiquity's `/autoinstall.yaml`.
pub fn apply_ubuntu_autoinstall(
    cfg: &StorageGuardConfig,
    autoinstall_path: &Path,
) -> io::Result<Option<String>> {
    let disks = discover_qualifying_internal_disks(cfg);
    let raw = fs::read_to_string(autoinstall_path)?;
    let mut doc: YamlValue = serde_yaml::from_str(&raw).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid autoinstall YAML: {e}"),
        )
    })?;

    let target = if doc
        .as_mapping()
        .and_then(|m| m.get(YamlValue::String("autoinstall".into())))
        .is_some_and(YamlValue::is_mapping)
    {
        doc.as_mapping_mut()
            .unwrap()
            .get_mut(YamlValue::String("autoinstall".into()))
            .unwrap()
            .as_mapping_mut()
            .unwrap()
    } else if let Some(m) = doc.as_mapping_mut() {
        m
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "autoinstall root document is not a YAML mapping",
        ));
    };

    let selected = if disks.len() == 1 {
        let disk_path = format!("/dev/{}", disks[0]);
        let mut match_map = serde_yaml::Mapping::new();
        match_map.insert(
            YamlValue::String("path".into()),
            YamlValue::String(disk_path.clone()),
        );
        let mut layout_map = serde_yaml::Mapping::new();
        layout_map.insert(
            YamlValue::String("name".into()),
            YamlValue::String("direct".into()),
        );
        layout_map.insert(
            YamlValue::String("match".into()),
            YamlValue::Mapping(match_map),
        );
        let mut storage_map = serde_yaml::Mapping::new();
        storage_map.insert(
            YamlValue::String("layout".into()),
            YamlValue::Mapping(layout_map),
        );
        target.insert(
            YamlValue::String("storage".into()),
            YamlValue::Mapping(storage_map),
        );
        // Strip "storage" from interactive-sections if present.
        let key = YamlValue::String("interactive-sections".into());
        if let Some(YamlValue::Sequence(seq)) = target.get_mut(&key) {
            seq.retain(|v| v.as_str() != Some("storage"));
            if seq.is_empty() {
                target.remove(&key);
            }
        }
        log_line(
            cfg,
            &format!("selected single internal disk {disk_path} for unattended wipe"),
        );
        Some(disk_path)
    } else {
        target.remove(YamlValue::String("storage".into()));
        let key = YamlValue::String("interactive-sections".into());
        let entry = target
            .entry(key)
            .or_insert_with(|| YamlValue::Sequence(Vec::new()));
        if !entry.is_sequence() {
            *entry = YamlValue::Sequence(Vec::new());
        }
        let seq = entry.as_sequence_mut().unwrap();
        if !seq.iter().any(|v| v.as_str() == Some("storage")) {
            seq.push(YamlValue::String("storage".into()));
        }
        log_line(
            cfg,
            &format!(
                "falling back to interactive storage selection: found {} qualifying internal disk(s)",
                disks.len()
            ),
        );
        None
    };

    let rendered = serde_yaml::to_string(&doc)
        .map_err(|e| io::Error::other(format!("serialize autoinstall YAML failed: {e}")))?;
    let out = if raw.starts_with("#cloud-config") {
        format!("#cloud-config\n{rendered}")
    } else {
        rendered
    };
    write_file_mode(autoinstall_path, out.as_bytes(), 0o600)?;
    Ok(selected)
}

/// Apply the single-disk storage guard to Fedora / Bazzite Anaconda Kickstart (`/tmp/gfl-storage.ks`).
pub fn apply_fedora_kickstart(
    cfg: &StorageGuardConfig,
    out_ks: &Path,
) -> io::Result<Option<String>> {
    let disks = discover_qualifying_internal_disks(cfg);
    let (content, selected) = if disks.len() == 1 {
        let d = &disks[0];
        log_line(
            cfg,
            &format!("selected single internal disk /dev/{d} for unattended wipe"),
        );
        (
            format!(
                "zerombr\nignoredisk --only-use={d}\nclearpart --drives={d} --all --initlabel --disklabel=gpt\nautopart --type=btrfs\n"
            ),
            Some(format!("/dev/{d}")),
        )
    } else {
        let list = if disks.is_empty() {
            "none".to_string()
        } else {
            disks.join(", ")
        };
        log_line(
            cfg,
            &format!(
                "falling back to interactive Installation Destination spoke: found {} qualifying internal disk(s) ({list})",
                disks.len()
            ),
        );
        (
            format!(
                "# Fallback to interactive storage selection: found {} internal disk(s) ({list})\n",
                disks.len()
            ),
            None,
        )
    };
    write_file_mode(out_ks, content.as_bytes(), 0o644)?;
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
            log_file: tmp.path().join("guard.log"),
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
        let ks_out = tmp.path().join("gfl-storage.ks");
        let res3 = apply_fedora_kickstart(&cfg, &ks_out).unwrap();
        assert_eq!(res3, None);
        let ks_txt = fs::read_to_string(&ks_out).unwrap();
        assert!(!ks_txt.contains("clearpart"));
    }
}
