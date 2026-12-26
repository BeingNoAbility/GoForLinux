//! Linux `/proc/self/mountinfo`, `/proc/swaps`, and `/sys/class/block` Fail-Closed disk protection tracing.

#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use crate::PlatformError;

const ROOT_AND_LIVE_BACKING_MOUNTS: &[&str] = &[
    "/",
    "/sysroot",
    "/ostree",
    "/cdrom",
    "/isodevice",
    "/run/initramfs/live",
    "/run/live/medium",
    "/lib/live/mount/medium",
    "/run/archiso/bootmnt",
    "/run/archiso/airootfs",
    "/run/miso/bootmnt",
];

const CRITICAL_PROTECTED_MOUNTS: &[&str] = &[
    "/",
    "/boot",
    "/boot/efi",
    "/efi",
    "/home",
    "/usr",
    "/var",
    "/opt",
    "/nix",
    "/nix/store",
    "/ostree",
    "/sysroot",
    "/var/home",
    "/cdrom",
    "/isodevice",
    "/ventoy",
    "/run/initramfs/live",
    "/run/initramfs/isoscan",
    "/run/live/medium",
    "/run/rootfsbase",
    "/lib/live/mount/medium",
    "/usr/lib/live/mount/medium",
    "/run/archiso/bootmnt",
    "/run/archiso/airootfs",
    "/run/miso/bootmnt",
    "/run/miso/sfs",
];

fn is_critical_protected_mount(mp: &str) -> bool {
    if CRITICAL_PROTECTED_MOUNTS.contains(&mp) {
        return true;
    }
    const PROTECTED_SUBTREE_PREFIXES: &[&str] = &[
        "/boot/",
        "/efi/",
        "/home/",
        "/var/home/",
        "/var/lib/",
        "/usr/local/",
        "/opt/",
        "/run/live/",
        "/lib/live/",
        "/usr/lib/live/",
        "/run/archiso/",
        "/run/miso/",
        "/ventoy/",
    ];
    PROTECTED_SUBTREE_PREFIXES
        .iter()
        .any(|prefix| mp.starts_with(prefix))
}

const DISALLOWED_BLOCK_PREFIXES: &[&str] = &[
    "loop", "ram", "zram", "sr", "fd", "dm-", "md", "nbd", "mtdblock", "pmem", "zd", "drbd", "rbd",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountInfoEntry {
    pub major_minor: String,
    pub mount_point: String,
    pub fstype: String,
    pub mount_source: String,
}

/// Unescape `/proc/self/mountinfo` octal sequences (`\040` -> `' '`, `\011` -> `'\t'`, etc.).
pub fn unescape_mountinfo_field(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && (b'0'..=b'3').contains(&bytes[i + 1])
            && (b'0'..=b'7').contains(&bytes[i + 2])
            && (b'0'..=b'7').contains(&bytes[i + 3])
        {
            let val =
                ((bytes[i + 1] - b'0') << 6) | ((bytes[i + 2] - b'0') << 3) | (bytes[i + 3] - b'0');
            out.push(val);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse `/proc/self/mountinfo` lines into structured mount records.
pub fn parse_mountinfo(content: &str) -> Vec<MountInfoEntry> {
    let mut entries = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once(" - ") else {
            continue;
        };
        let mut lhs_parts = lhs.split_whitespace();
        let _mount_id = lhs_parts.next();
        let _parent_id = lhs_parts.next();
        let Some(major_minor) = lhs_parts.next() else {
            continue;
        };
        let _root = lhs_parts.next();
        let Some(raw_mount_point) = lhs_parts.next() else {
            continue;
        };

        let mut rhs_parts = rhs.split_whitespace();
        let Some(fstype) = rhs_parts.next() else {
            continue;
        };
        let raw_source = rhs_parts.next().unwrap_or("");

        entries.push(MountInfoEntry {
            major_minor: major_minor.to_string(),
            mount_point: unescape_mountinfo_field(raw_mount_point),
            fstype: fstype.to_string(),
            mount_source: unescape_mountinfo_field(raw_source),
        });
    }
    entries
}

/// Extract active `/dev/...` swap device paths from `/proc/swaps`.
pub fn parse_proc_swaps(content: &str) -> Vec<String> {
    content
        .lines()
        .skip(1)
        .filter_map(|line| {
            let first = line.split_whitespace().next()?;
            let unescaped = unescape_mountinfo_field(first);
            unescaped.starts_with("/dev/").then_some(unescaped)
        })
        .collect()
}

pub(super) fn is_disallowed_whole_block_name(kname: &str) -> bool {
    if kname.is_empty()
        || DISALLOWED_BLOCK_PREFIXES
            .iter()
            .any(|p| kname.starts_with(p))
    {
        return true;
    }
    if kname.starts_with("mmcblk") && (kname.contains("boot") || kname.contains("rpmb")) {
        return true;
    }
    false
}

/// Syntactic fallback mapping a Linux partition block name (`sda2`, `nvme0n1p3`, `mmcblk0p1`)
/// to its candidate whole-disk kernel name (`sda`, `nvme0n1`, `mmcblk0`).
pub fn strip_linux_partition_suffix(kname: &str) -> Option<&str> {
    if kname.starts_with("nvme") || kname.starts_with("mmcblk") || kname.starts_with("loop") {
        if let Some((base, part_digits)) = kname.rsplit_once('p')
            && !base.is_empty()
            && !part_digits.is_empty()
            && part_digits.chars().all(|c| c.is_ascii_digit())
            && base.as_bytes().last().is_some_and(u8::is_ascii_digit)
        {
            return Some(base);
        }
        None
    } else if kname.starts_with("sd")
        || kname.starts_with("hd")
        || kname.starts_with("vd")
        || kname.starts_with("xvd")
    {
        let trimmed = kname.trim_end_matches(|c: char| c.is_ascii_digit());
        (trimmed.len() < kname.len() && trimmed.len() >= 3).then_some(trimmed)
    } else {
        None
    }
}

pub(super) fn resolve_path_within_root(base_dir: &Path, link_target: &Path) -> PathBuf {
    if link_target.is_absolute() {
        link_target.to_path_buf()
    } else {
        let mut acc = base_dir.to_path_buf();
        for comp in link_target.components() {
            match comp {
                std::path::Component::ParentDir => {
                    acc.pop();
                }
                std::path::Component::CurDir => {}
                std::path::Component::Normal(seg) => acc.push(seg),
                _ => {}
            }
        }
        acc
    }
}

pub(super) fn resolve_symlink_chain(path: &Path) -> Option<PathBuf> {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return Some(canon);
    }
    let mut current = path.to_path_buf();
    for _ in 0..8 {
        match std::fs::read_link(&current) {
            Ok(target) => {
                let parent = current.parent().unwrap_or_else(|| Path::new("/"));
                current = resolve_path_within_root(parent, &target);
            }
            Err(_) => break,
        }
    }
    current.exists().then_some(current)
}

pub(super) fn resolve_dev_source_to_kname(
    sys_root: &Path,
    dev_root: &Path,
    source: &str,
) -> Option<String> {
    let rel = source.strip_prefix("/dev/")?;
    if rel.is_empty() {
        return None;
    }
    let candidate_dev = dev_root.join(rel);
    if let Some(resolved) = resolve_symlink_chain(&candidate_dev)
        && let Some(name) = resolved.file_name().and_then(|s| s.to_str())
        && (sys_root.join("class/block").join(name).exists()
            || sys_root.join("block").join(name).exists())
    {
        return Some(name.to_string());
    }
    // Direct `/dev/nvme0n1p2` or `/dev/sda1` where `dev_root` is synthetic and only sysfs exists.
    if !rel.contains('/')
        && (sys_root.join("class/block").join(rel).exists()
            || sys_root.join("block").join(rel).exists())
    {
        return Some(rel.to_string());
    }
    None
}

pub(super) fn resolve_major_minor_to_kname(sys_root: &Path, major_minor: &str) -> Option<String> {
    let link = sys_root.join("dev/block").join(major_minor);
    let resolved = resolve_symlink_chain(&link).or_else(|| {
        let target = std::fs::read_link(&link).ok()?;
        Some(resolve_path_within_root(
            link.parent().unwrap_or(sys_root),
            &target,
        ))
    })?;
    resolved
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_string)
}

fn find_parent_whole_disk_in_sysfs(sys_root: &Path, node: &str) -> Option<String> {
    let class_link = sys_root.join("class/block").join(node);
    if let Some(resolved) = resolve_symlink_chain(&class_link)
        && let Some(parent_name) = resolved
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
        && parent_name != "block"
        && sys_root.join("block").join(parent_name).exists()
    {
        return Some(parent_name.to_string());
    }

    if let Some(stripped) = strip_linux_partition_suffix(node)
        && sys_root.join("block").join(stripped).exists()
    {
        return Some(stripped.to_string());
    }

    if let Ok(entries) = std::fs::read_dir(sys_root.join("block")) {
        for entry in entries.flatten() {
            if entry.path().join(node).exists() {
                return Some(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// Trace a block device or partition kernel name (`nvme0n1p3`, `dm-1`, `md0`, `sda2`) recursively
/// through `/sys/class/block/<node>/slaves` and partition parent directories down to all backing
/// physical whole disks in `/sys/block/*`.
///
/// Virtual/pseudo block devices (`loop*`, `zram*`, `ram*`, `nbd*`, `dm-*`, `md*`, etc.) are NEVER
/// returned as physical whole disks. When `mounts_ctx` is provided, `loop*` devices are resolved via
/// `/sys/block/<loop>/loop/backing_file` against `mountinfo` to protect the underlying physical USB
/// or storage disk (essential on Live-USB / Ventoy / loopback roots).
pub fn trace_block_node_to_whole_disks(sys_root: &Path, start_kname: &str) -> BTreeSet<String> {
    trace_block_node_to_whole_disks_with_mounts(sys_root, None, start_kname)
}

fn find_mount_for_path<'a>(
    mounts: &'a [MountInfoEntry],
    file_path: &str,
) -> Option<&'a MountInfoEntry> {
    mounts
        .iter()
        .filter(|m| {
            if m.mount_point == "/" {
                file_path.starts_with('/')
            } else {
                file_path == m.mount_point
                    || file_path
                        .strip_prefix(&m.mount_point)
                        .is_some_and(|rest| rest.starts_with('/'))
            }
        })
        .max_by_key(|m| m.mount_point.len())
}

fn trace_block_node_to_whole_disks_with_mounts(
    sys_root: &Path,
    mounts_ctx: Option<(&Path, &[MountInfoEntry])>,
    start_kname: &str,
) -> BTreeSet<String> {
    let mut whole_disks = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    queue.push_back((start_kname.to_string(), 0usize));

    while let Some((node, depth)) = queue.pop_front() {
        if depth > 12 || !visited.insert(node.clone()) {
            continue;
        }

        // 1. Check `slaves/*` on `/sys/class/block/<node>/slaves` or `/sys/block/<node>/slaves`
        //    (covers LVM `dm-*`, LUKS `dm-*`, `md*` RAID, and `bcache*`).
        let slaves_dirs = [
            sys_root.join("class/block").join(&node).join("slaves"),
            sys_root.join("block").join(&node).join("slaves"),
        ];
        let mut found_slaves = false;
        for sdir in &slaves_dirs {
            if let Ok(entries) = std::fs::read_dir(sdir) {
                for entry in entries.flatten() {
                    let slave_name = entry.file_name().to_string_lossy().into_owned();
                    if !slave_name.is_empty() {
                        found_slaves = true;
                        queue.push_back((slave_name, depth + 1));
                    }
                }
            }
            if found_slaves {
                break;
            }
        }
        if found_slaves {
            continue;
        }

        // 2. If `node` is a `loop*` device, trace `/sys/block/<loop>/loop/backing_file` through
        //    `mountinfo` back to the backing physical disk so Live-USB / Ventoy roots protect
        //    their host USB stick (and fail closed if the backing disk cannot be proven).
        if node.starts_with("loop") {
            let loop_base = strip_linux_partition_suffix(&node).unwrap_or(node.as_str());
            if let Some((dev_root, mounts)) = mounts_ctx
                && let Some(backing_file) = std::fs::read_to_string(
                    sys_root
                        .join("block")
                        .join(loop_base)
                        .join("loop/backing_file"),
                )
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                && let Some(backing_mount) = find_mount_for_path(mounts, &backing_file)
            {
                if let Some(k) = resolve_major_minor_to_kname(sys_root, &backing_mount.major_minor)
                {
                    queue.push_back((k, depth + 1));
                }
                if let Some(k) =
                    resolve_dev_source_to_kname(sys_root, dev_root, &backing_mount.mount_source)
                {
                    queue.push_back((k, depth + 1));
                }
            }
            continue;
        }

        // 3. If `node` is a partition of a whole disk, step up to the parent whole disk.
        if let Some(parent_disk) = find_parent_whole_disk_in_sysfs(sys_root, &node)
            && parent_disk != node
        {
            queue.push_back((parent_disk, depth + 1));
            continue;
        }

        // 4. Leaf physical whole block device in `/sys/block/<node>` (strictly rejecting virtual
        //    `loop*`, `zram*`, `ram*`, `nbd*`, `dm-*`, `md*`, etc.).
        if sys_root.join("block").join(&node).exists() && !is_disallowed_whole_block_name(&node) {
            whole_disks.insert(node);
        }
    }

    whole_disks
}

/// Resolve all physical whole disks backing critical Linux system/live mounts and active swap,
/// **failing closed** if `/` is missing or no physical root/live backing disk can be proven.
pub fn resolve_protected_whole_disks_at(
    sys_root: &Path,
    dev_root: &Path,
    mountinfo_text: &str,
    swaps_text: Option<&str>,
) -> Result<BTreeSet<String>, PlatformError> {
    let mounts = parse_mountinfo(mountinfo_text);
    if !mounts.iter().any(|m| m.mount_point == "/") {
        return Err(PlatformError::UnsafeDisk {
            disk_id: "/".into(),
            reason: "cannot find root `/` mount in /proc/self/mountinfo; failing closed".into(),
        });
    }

    let mut protected = BTreeSet::new();
    let mut root_proven = false;

    for m in &mounts {
        let is_critical = is_critical_protected_mount(&m.mount_point);
        if !is_critical {
            continue;
        }
        let is_root_anchor = ROOT_AND_LIVE_BACKING_MOUNTS.contains(&m.mount_point.as_str());

        let mut candidate_knames = BTreeSet::new();
        if let Some(k) = resolve_major_minor_to_kname(sys_root, &m.major_minor) {
            candidate_knames.insert(k);
        }
        if let Some(k) = resolve_dev_source_to_kname(sys_root, dev_root, &m.mount_source) {
            candidate_knames.insert(k);
        }

        // For multi-device Btrfs RAID volumes, `/proc/self/mountinfo` only lists the first member
        // device; expand via `/sys/fs/btrfs/<uuid>/devices/*` so EVERY member disk is protected.
        if m.fstype == "btrfs" && !candidate_knames.is_empty() {
            let btrfs_root = sys_root.join("fs/btrfs");
            if let Ok(uuids) = std::fs::read_dir(&btrfs_root) {
                for uuid_entry in uuids.flatten() {
                    let devs_dir = uuid_entry.path().join("devices");
                    let Ok(devs) = std::fs::read_dir(&devs_dir) else {
                        continue;
                    };
                    let members: Vec<String> = devs
                        .flatten()
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .filter(|n| !n.is_empty())
                        .collect();
                    if members.iter().any(|mem| candidate_knames.contains(mem)) {
                        candidate_knames.extend(members);
                    }
                }
            }
        }

        for kname in candidate_knames {
            let disks = trace_block_node_to_whole_disks_with_mounts(
                sys_root,
                Some((dev_root, &mounts)),
                &kname,
            );
            if is_root_anchor && !disks.is_empty() {
                root_proven = true;
            }
            protected.extend(disks);
        }
    }

    if let Some(swaps) = swaps_text {
        for swap_src in parse_proc_swaps(swaps) {
            if let Some(kname) = resolve_dev_source_to_kname(sys_root, dev_root, &swap_src) {
                protected.extend(trace_block_node_to_whole_disks_with_mounts(
                    sys_root,
                    Some((dev_root, &mounts)),
                    &kname,
                ));
            }
        }
    }

    if !root_proven {
        return Err(PlatformError::UnsafeDisk {
            disk_id: "/".into(),
            reason: "cannot verify physical whole disk backing Linux root filesystem `/`; failing closed to protect host storage".into(),
        });
    }

    Ok(protected)
}
