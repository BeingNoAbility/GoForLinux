//! Native Linux physical USB disk discovery, Fail-Closed root/live-boot disk protection,
//! `UDisks2` Polkit `OwnedFd` / root `O_EXCL` raw block device opening, and pure-Rust
//! full-capacity USB restoration.
//!
//! Safety invariants enforced on Linux:
//! 1. Critical mounts (`/`, `/boot`, `/boot/efi`, `/efi`, `/home`, `/usr`, `/var`, `/nix`,
//!    `/ostree`, `/sysroot`, `/var/home`, active `/proc/swaps`, and Live-USB media mounts such as
//!    `/cdrom`, `/isodevice`, `/run/initramfs/live`, `/run/live/medium`) are traced recursively
//!    through `/sys/class/block/<node>/slaves` (LVM `dm-*`, LUKS `dm-*`, `md*` RAID, `bcache*`,
//!    and partition parents) back to every underlying physical whole disk.
//! 2. **Fail Closed**: if `/proc/self/mountinfo` cannot be parsed or no root/live-boot backing
//!    physical disk can be verified in `/sys/block`, USB enumeration, raw opening, and formatting
//!    immediately abort with [`PlatformError::UnsafeDisk`].
//! 3. Only whole disks whose resolved `/sys/block/<disk>/device` sysfs topology traverses a real
//!    `usb*` controller node (`StorageBus::Usb`), with `ro == 0` and `size >= 4 GiB`, are eligible.
//! 4. After acquiring an exclusive `O_EXCL` descriptor (via `UDisks2` `OpenDevice` `SCM_RIGHTS`
//!    or direct root `open`), `fstat` `S_IFBLK` + `major:minor` and sysfs `size` + USB `serial`
//!    are re-verified to eliminate TOCTOU device-node races.

#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use crate::{DiskVolumeInfo, PhysicalDisk, PlatformError, StorageBus, filter_safe_usb_disks};

#[cfg(target_os = "linux")]
use crate::{
    DEFAULT_TOGO_BENCHMARK_BUDGET, DiskService, MountedVentoyVolume, RawUsbDevice,
    UsbSpeedBenchmarkReport, benchmark_4k_in_mounted_dir, check_disk_safety, disk_ids_match,
    hardware_bus_togo_report, verify_disk_identity,
};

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

fn is_disallowed_whole_block_name(kname: &str) -> bool {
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

fn resolve_path_within_root(base_dir: &Path, link_target: &Path) -> PathBuf {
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

fn resolve_symlink_chain(path: &Path) -> Option<PathBuf> {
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

fn resolve_dev_source_to_kname(sys_root: &Path, dev_root: &Path, source: &str) -> Option<String> {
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

fn resolve_major_minor_to_kname(sys_root: &Path, major_minor: &str) -> Option<String> {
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

fn read_trimmed_sysfs(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn read_u64_sysfs(path: &Path) -> Option<u64> {
    read_trimmed_sysfs(path)?.parse::<u64>().ok()
}

fn device_path_is_usb_bus(resolved_device_path: &Path) -> bool {
    resolved_device_path.components().any(|c| {
        let s = c.as_os_str().to_string_lossy();
        s.starts_with("usb")
            && s.len() >= 4
            && s.as_bytes().get(3).is_some_and(|b| b.is_ascii_digit())
    })
}

fn device_path_is_thunderbolt_external(resolved_device_path: &Path) -> bool {
    if resolved_device_path.components().any(|c| {
        let s = c.as_os_str().to_string_lossy();
        s.contains("thunderbolt")
    }) {
        return true;
    }
    // Linux marks external PCIe/Thunderbolt/USB4 devices with `untrusted = 1` on the PCI ancestor.
    let mut cur = Some(resolved_device_path);
    for _ in 0..6 {
        let Some(dir) = cur else { break };
        if read_u64_sysfs(&dir.join("untrusted")) == Some(1) {
            return true;
        }
        cur = dir.parent();
    }
    false
}

fn detect_linux_usb_ssd_hint(
    disk_sys: &Path,
    _resolved_dev: Option<&Path>,
    bus: StorageBus,
    removable: bool,
    model: &str,
) -> Option<bool> {
    if bus == StorageBus::Thunderbolt || crate::model_hints_external_ssd(model) {
        return Some(true);
    }
    // Only trust `queue/rotational == 0` as positive SSD evidence (kernel confirmed non-rotating
    // medium via NVMe or SCSI VPD 0xB1). Do NOT treat the `uas` driver or `!removable` alone as
    // SSD proof: modern USB 3.x mechanical HDDs (WD My Passport, Seagate Expansion, Toshiba
    // Canvio) use `uas` with `removable=0`. Returning `None` when unknown aligns with Windows so
    // Linux To Go Iron Law #1 enforces a real 4K random-write benchmark.
    match read_u64_sysfs(&disk_sys.join("queue/rotational")) {
        Some(0) => Some(true),
        _ if removable => Some(false),
        _ => None,
    }
}

/// Returns `true` for a Linux PCI BDF address (`0000:00:14.0`), which Linux exposes as `serial`
/// on USB xHCI/EHCI Root Hubs. Climbing up to the root hub would otherwise poison cheap
/// serial-less USB drives with the motherboard controller's PCI address.
fn is_pci_bdf_serial(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 12
        && b[4] == b':'
        && b[7] == b':'
        && b[10] == b'.'
        && b[..4].iter().all(u8::is_ascii_hexdigit)
        && b[5..7].iter().all(u8::is_ascii_hexdigit)
        && b[8..10].iter().all(u8::is_ascii_hexdigit)
        && b[11].is_ascii_hexdigit()
}

fn is_usb_root_hub_dir(dir: &Path) -> bool {
    let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if let Some(rest) = name.strip_prefix("usb")
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    read_u64_sysfs(&dir.join("devnum")) == Some(1)
}

fn read_usb_ancestor_attr(resolved_device_path: &Path, attr: &str) -> Option<String> {
    let mut cur = Some(resolved_device_path);
    for _ in 0..8 {
        let dir = cur?;
        if attr == "serial" && is_usb_root_hub_dir(dir) {
            return None;
        }
        if let Some(val) = read_trimmed_sysfs(&dir.join(attr)) {
            if attr == "serial" && is_pci_bdf_serial(&val) {
                return None;
            }
            return Some(val);
        }
        if is_usb_root_hub_dir(dir) {
            return None;
        }
        cur = dir.parent();
    }
    None
}

fn collect_linux_volumes_for_disk(
    sys_root: &Path,
    dev_root: &Path,
    mounts: &[MountInfoEntry],
    kname: &str,
) -> Vec<DiskVolumeInfo> {
    let mut labels_by_part: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    let by_label_dir = dev_root.join("disk/by-label");
    if let Ok(entries) = std::fs::read_dir(&by_label_dir) {
        for entry in entries.flatten().take(64) {
            let label = entry.file_name().to_string_lossy().into_owned();
            if let Ok(target) = std::fs::canonicalize(entry.path())
                && let Some(part_name) = target.file_name().and_then(|s| s.to_str())
            {
                let decoded = unescape_mountinfo_field(&label);
                labels_by_part.insert(part_name.to_string(), decoded);
            }
        }
    }

    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for m in mounts {
        let part_kname = resolve_major_minor_to_kname(sys_root, &m.major_minor)
            .or_else(|| resolve_dev_source_to_kname(sys_root, dev_root, &m.mount_source));
        let Some(part_kname) = part_kname else {
            continue;
        };
        let owners = trace_block_node_to_whole_disks(sys_root, &part_kname);
        if owners.contains(kname) && seen.insert(m.mount_point.clone()) {
            let label = labels_by_part.get(&part_kname).cloned().or_else(|| {
                Path::new(&m.mount_point)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            });
            out.push(DiskVolumeInfo {
                mount_point: m.mount_point.clone(),
                label,
                fs_type: (!m.fstype.is_empty()).then(|| m.fstype.clone()),
            });
        }
    }
    out
}

/// Enumerate safe USB whole disks from a given `sys_root` (`/sys`), `dev_root` (`/dev`),
/// `mountinfo_text`, and optional `swaps_text`.
pub fn scan_linux_usb_disks_at(
    sys_root: &Path,
    dev_root: &Path,
    mountinfo_text: &str,
    swaps_text: Option<&str>,
    include_fixed_usb: bool,
) -> Result<Vec<PhysicalDisk>, PlatformError> {
    let protected_whole_disks =
        resolve_protected_whole_disks_at(sys_root, dev_root, mountinfo_text, swaps_text)?;
    let parsed_mounts = parse_mountinfo(mountinfo_text);

    let block_dir = sys_root.join("block");
    let entries = std::fs::read_dir(&block_dir)?;
    let mut kname_list: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| !is_disallowed_whole_block_name(name))
        .collect();
    kname_list.sort();

    let mut all_disks = Vec::new();
    for (idx, kname) in kname_list.iter().enumerate() {
        let disk_sys = block_dir.join(kname);
        if read_u64_sysfs(&disk_sys.join("ro")).unwrap_or(0) != 0 {
            continue;
        }
        let Some(sectors_512) = read_u64_sysfs(&disk_sys.join("size")) else {
            continue;
        };
        let size_bytes = sectors_512.saturating_mul(512);
        if size_bytes == 0 {
            continue;
        }

        let dev_link = disk_sys.join("device");
        let resolved_dev = resolve_symlink_chain(&dev_link).or_else(|| {
            let target = std::fs::read_link(&dev_link).ok()?;
            Some(resolve_path_within_root(&disk_sys, &target))
        });
        let bus = match resolved_dev.as_deref() {
            Some(p) if device_path_is_usb_bus(p) => StorageBus::Usb,
            Some(p) if device_path_is_thunderbolt_external(p) => StorageBus::Thunderbolt,
            _ if kname.starts_with("nvme") => StorageBus::Nvme,
            _ => StorageBus::Other(0),
        };

        let vendor = read_trimmed_sysfs(&dev_link.join("vendor")).or_else(|| {
            resolved_dev
                .as_deref()
                .and_then(|p| read_usb_ancestor_attr(p, "manufacturer"))
        });
        let product = read_trimmed_sysfs(&dev_link.join("model")).or_else(|| {
            resolved_dev
                .as_deref()
                .and_then(|p| read_usb_ancestor_attr(p, "product"))
        });
        let model = match (vendor.as_deref(), product.as_deref()) {
            (Some(v), Some(m)) => {
                if m.to_ascii_lowercase().starts_with(&v.to_ascii_lowercase()) {
                    m.to_string()
                } else {
                    format!("{v} {m}")
                }
            }
            (None, Some(m)) => m.to_string(),
            (Some(v), None) => v.to_string(),
            (None, None) => format!("USB Drive ({kname})"),
        };

        let serial = resolved_dev
            .as_deref()
            .and_then(|p| read_usb_ancestor_attr(p, "serial"));
        let removable = read_u64_sysfs(&disk_sys.join("removable")).unwrap_or(0) == 1;
        let is_system_disk = protected_whole_disks.contains(kname);
        let is_ssd_like =
            detect_linux_usb_ssd_hint(&disk_sys, resolved_dev.as_deref(), bus, removable, &model);
        let volumes = collect_linux_volumes_for_disk(sys_root, dev_root, &parsed_mounts, kname);

        all_disks.push(PhysicalDisk {
            disk_number: idx as u32,
            disk_id: format!("/dev/{kname}"),
            model,
            serial,
            size_bytes,
            bus,
            removable,
            is_system_disk,
            is_ssd_like,
            volumes,
        });
    }

    Ok(filter_safe_usb_disks(all_disks, include_fixed_usb))
}

#[cfg(target_os = "linux")]
fn parse_major_minor_pair(s: &str) -> Option<(u32, u32)> {
    let (maj_s, min_s) = s.trim().split_once(':')?;
    Some((maj_s.parse().ok()?, min_s.parse().ok()?))
}

#[cfg(target_os = "linux")]
fn query_statvfs_bytes(path: &Path) -> (u64, u64) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return (0, 0);
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut st) };
    if rc != 0 {
        return (0, 0);
    }
    let frsize = if st.f_frsize > 0 {
        st.f_frsize as u64
    } else {
        st.f_bsize as u64
    };
    let free = (st.f_bavail as u64).saturating_mul(frsize);
    let total = (st.f_blocks as u64).saturating_mul(frsize);
    (free, total)
}

#[cfg(target_os = "linux")]
fn is_ventoy_directory(dir: &Path) -> bool {
    let name_matches = dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("ventoy"));
    name_matches || dir.join("ventoy/ventoy.json").is_file()
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone)]
struct MountedChildPartition {
    part_kname: String,
    mount_point: String,
}

#[cfg(target_os = "linux")]
fn find_mounted_partitions_for_disk(
    sys_root: &Path,
    dev_root: &Path,
    mountinfo_text: &str,
    disk_kname: &str,
) -> Vec<MountedChildPartition> {
    let mut found = Vec::new();
    for m in parse_mountinfo(mountinfo_text) {
        let kname = resolve_major_minor_to_kname(sys_root, &m.major_minor)
            .or_else(|| resolve_dev_source_to_kname(sys_root, dev_root, &m.mount_source));
        let Some(part_kname) = kname else {
            continue;
        };
        let owners = trace_block_node_to_whole_disks(sys_root, &part_kname);
        if owners.contains(disk_kname) {
            found.push(MountedChildPartition {
                part_kname,
                mount_point: m.mount_point,
            });
        }
    }
    // Unmount deepest nested mountpoints first.
    found.sort_by_key(|a| std::cmp::Reverse(a.mount_point.len()));
    found
}

#[cfg(any(target_os = "linux", test))]
fn detect_disk_logical_sector_size(sys_root: &Path, disk_kname: &str) -> usize {
    let q = sys_root.join("block").join(disk_kname).join("queue");
    read_u64_sysfs(&q.join("logical_block_size")).unwrap_or(0) as usize
}

#[cfg(target_os = "linux")]
fn detect_disk_sector_align(sys_root: &Path, disk_kname: &str) -> usize {
    let q = sys_root.join("block").join(disk_kname).join("queue");
    let logical = detect_disk_logical_sector_size(sys_root, disk_kname);
    let physical = read_u64_sysfs(&q.join("physical_block_size")).unwrap_or(512) as usize;
    crate::mapping::clamp_sector_alignment(logical.max(physical))
}

#[cfg(target_os = "linux")]
pub struct LinuxDiskService;

#[cfg(target_os = "linux")]
impl LinuxDiskService {
    fn read_live_mount_state() -> Result<(String, Option<String>), PlatformError> {
        let mountinfo = std::fs::read_to_string("/proc/self/mountinfo")?;
        let swaps = std::fs::read_to_string("/proc/swaps").ok();
        Ok((mountinfo, swaps))
    }

    fn verify_opened_block_fd(
        file: &std::fs::File,
        disk_id: &str,
        expected_maj_min: (u32, u32),
    ) -> Result<(), PlatformError> {
        use std::os::fd::AsRawFd;

        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::fstat(file.as_raw_fd(), &mut st) };
        if rc != 0 {
            return Err(PlatformError::Io(std::io::Error::last_os_error()));
        }
        if (st.st_mode & libc::S_IFMT) != libc::S_IFBLK {
            return Err(PlatformError::UnsafeDisk {
                disk_id: disk_id.to_string(),
                reason: "opened file descriptor is not a block special device".into(),
            });
        }
        let actual_maj = libc::major(st.st_rdev);
        let actual_min = libc::minor(st.st_rdev);
        if (actual_maj, actual_min) != expected_maj_min {
            return Err(PlatformError::UnsafeDisk {
                disk_id: disk_id.to_string(),
                reason: format!(
                    "block device major:minor changed during open ({}:{} -> {}:{})",
                    expected_maj_min.0, expected_maj_min.1, actual_maj, actual_min
                ),
            });
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl DiskService for LinuxDiskService {
    fn list_usb_disks(&self, include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError> {
        let (mountinfo, swaps) = Self::read_live_mount_state()?;
        scan_linux_usb_disks_at(
            Path::new("/sys"),
            Path::new("/dev"),
            &mountinfo,
            swaps.as_deref(),
            include_fixed_usb,
        )
    }

    fn list_ventoy_volumes(&self) -> Vec<MountedVentoyVolume> {
        let Ok((mountinfo, swaps)) = Self::read_live_mount_state() else {
            return Vec::new();
        };
        let sys = Path::new("/sys");
        let dev = Path::new("/dev");
        let Ok(safe_disks) = scan_linux_usb_disks_at(sys, dev, &mountinfo, swaps.as_deref(), true)
        else {
            return Vec::new();
        };
        let safe_knames: BTreeSet<String> = safe_disks
            .iter()
            .filter_map(|d| d.disk_id.strip_prefix("/dev/").map(str::to_string))
            .collect();

        let mut seen_paths = BTreeSet::new();
        let mut out = Vec::new();
        for m in parse_mountinfo(&mountinfo) {
            let mp = PathBuf::from(&m.mount_point);
            if !mp.is_dir() || !is_ventoy_directory(&mp) {
                continue;
            }
            let Some(part_kname) = resolve_major_minor_to_kname(sys, &m.major_minor)
                .or_else(|| resolve_dev_source_to_kname(sys, dev, &m.mount_source))
            else {
                continue;
            };
            let owners = trace_block_node_to_whole_disks(sys, &part_kname);
            if owners.is_empty() || !owners.iter().all(|d| safe_knames.contains(d)) {
                continue;
            }
            if seen_paths.insert(mp.clone()) {
                let (free_bytes, total_bytes) = query_statvfs_bytes(&mp);
                let label = mp
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Ventoy")
                    .to_string();
                out.push(MountedVentoyVolume {
                    root_path: mp,
                    volume_label: label,
                    free_bytes,
                    total_bytes,
                });
            }
        }
        out
    }

    fn post_restore_mount(&self, disk_id: &str, _expected_label: &str) -> PathBuf {
        let part_dev = if disk_id.as_bytes().last().is_some_and(u8::is_ascii_digit) {
            format!("{disk_id}p1")
        } else {
            format!("{disk_id}1")
        };
        PathBuf::from(part_dev)
    }

    fn open_raw_usb_verified(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<RawUsbDevice, PlatformError> {
        use std::ffi::CString;
        use std::os::fd::FromRawFd;

        let sys = Path::new("/sys");
        let dev = Path::new("/dev");
        let (mountinfo, swaps) = Self::read_live_mount_state()?;
        let safe_disks =
            scan_linux_usb_disks_at(sys, dev, &mountinfo, swaps.as_deref(), allow_fixed_usb)?;
        let found = safe_disks
            .iter()
            .find(|d| disk_ids_match(&d.disk_id, disk_id))
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;

        check_disk_safety(found, allow_fixed_usb)?;
        let pinned_size = expected_size.unwrap_or(found.size_bytes);
        let pinned_serial = expected_serial.or(found.serial.as_deref());
        verify_disk_identity(found, Some(pinned_size), pinned_serial)?;

        let kname = found
            .disk_id
            .strip_prefix("/dev/")
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
        crate::mapping::ensure_512b_logical_sector(
            &found.disk_id,
            detect_disk_logical_sector_size(sys, kname),
        )?;
        let dev_pair_str = read_trimmed_sysfs(&sys.join("block").join(kname).join("dev"))
            .ok_or_else(|| PlatformError::DiskNotFound(found.disk_id.clone()))?;
        let expected_maj_min = parse_major_minor_pair(&dev_pair_str)
            .ok_or_else(|| PlatformError::DiskNotFound(found.disk_id.clone()))?;

        let mounted_children = find_mounted_partitions_for_disk(sys, dev, &mountinfo, kname);
        let euid = unsafe { libc::geteuid() };

        let file = if euid == 0 {
            for child in &mounted_children {
                let c_mp = CString::new(child.mount_point.as_bytes()).map_err(|_| {
                    PlatformError::Command {
                        cmd: "umount2",
                        detail: format!("invalid mount path `{}`", child.mount_point),
                    }
                })?;
                let rc = unsafe { libc::umount2(c_mp.as_ptr(), 0) };
                if rc != 0 {
                    let err = std::io::Error::last_os_error();
                    if err.raw_os_error() != Some(libc::EINVAL)
                        && err.raw_os_error() != Some(libc::ENOENT)
                    {
                        return Err(PlatformError::Command {
                            cmd: "umount2",
                            detail: format!(
                                "cannot unmount `{}` on {}: {err}",
                                child.mount_point, found.disk_id
                            ),
                        });
                    }
                }
            }

            let c_dev = CString::new(found.disk_id.as_bytes())
                .map_err(|_| PlatformError::DiskNotFound(found.disk_id.clone()))?;
            let fd = unsafe {
                libc::open(
                    c_dev.as_ptr(),
                    libc::O_RDWR | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                )
            };
            if fd < 0 {
                return Err(PlatformError::Io(std::io::Error::last_os_error()));
            }
            unsafe { std::fs::File::from_raw_fd(fd) }
        } else {
            let dbus = crate::udisks2_dbus::SystemDbusClient::connect()?;
            let mut unmounted_parts = BTreeSet::new();
            for child in &mounted_children {
                if unmounted_parts.insert(child.part_kname.clone()) {
                    dbus.unmount_block_partition(&child.part_kname)?;
                }
            }
            let owned_fd = dbus.open_block_device_rw_excl(kname)?;
            std::fs::File::from(owned_fd)
        };

        // Post-open TOCTOU verification while holding `O_EXCL`:
        // 1. `fstat` must confirm the opened FD is `S_IFBLK` with matching `major:minor`.
        Self::verify_opened_block_fd(&file, &found.disk_id, expected_maj_min)?;

        // 2. Re-probe sysfs + mountinfo to ensure the device was neither swapped nor mounted as
        //    a critical system disk during Polkit authorization.
        let (post_mountinfo, post_swaps) = Self::read_live_mount_state()?;
        let post_disks = scan_linux_usb_disks_at(
            sys,
            dev,
            &post_mountinfo,
            post_swaps.as_deref(),
            allow_fixed_usb,
        )?;
        let post_found = post_disks
            .iter()
            .find(|d| d.disk_id == found.disk_id)
            .ok_or_else(|| PlatformError::UnsafeDisk {
                disk_id: found.disk_id.clone(),
                reason: "USB device disappeared or changed state during authorization".into(),
            })?;
        check_disk_safety(post_found, allow_fixed_usb)?;
        verify_disk_identity(post_found, Some(pinned_size), pinned_serial)?;

        crate::mapping::ensure_512b_logical_sector(
            &post_found.disk_id,
            detect_disk_logical_sector_size(sys, kname),
        )?;
        let sector_align = detect_disk_sector_align(sys, kname);
        Ok(RawUsbDevice::new_unix(
            post_found.disk_id.clone(),
            post_found.disk_number,
            post_found.size_bytes,
            sector_align,
            file,
            true,
            true,
        ))
    }

    fn open_raw_usb_readonly(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<RawUsbDevice, PlatformError> {
        use std::ffi::CString;
        use std::os::fd::FromRawFd;

        let sys = Path::new("/sys");
        let dev = Path::new("/dev");
        let (mountinfo, swaps) = Self::read_live_mount_state()?;
        let safe_disks =
            scan_linux_usb_disks_at(sys, dev, &mountinfo, swaps.as_deref(), allow_fixed_usb)?;
        let found = safe_disks
            .iter()
            .find(|d| disk_ids_match(&d.disk_id, disk_id))
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;

        check_disk_safety(found, allow_fixed_usb)?;
        verify_disk_identity(found, expected_size, expected_serial)?;

        let kname = found
            .disk_id
            .strip_prefix("/dev/")
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
        crate::mapping::ensure_512b_logical_sector(
            &found.disk_id,
            detect_disk_logical_sector_size(sys, kname),
        )?;
        let dev_pair_str = read_trimmed_sysfs(&sys.join("block").join(kname).join("dev"))
            .ok_or_else(|| PlatformError::DiskNotFound(found.disk_id.clone()))?;
        let expected_maj_min = parse_major_minor_pair(&dev_pair_str)
            .ok_or_else(|| PlatformError::DiskNotFound(found.disk_id.clone()))?;

        let c_dev = CString::new(found.disk_id.as_bytes())
            .map_err(|_| PlatformError::DiskNotFound(found.disk_id.clone()))?;
        // Prefer `O_DIRECT` so post-flash read-back verification reads real USB flash rather than
        // Linux kernel page cache; fall back cleanly if the backing device rejects `O_DIRECT`.
        let mut fd = unsafe {
            libc::open(
                c_dev.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECT | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINVAL) {
            fd = unsafe {
                libc::open(
                    c_dev.as_ptr(),
                    libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                )
            };
        }
        let file = if fd >= 0 {
            unsafe { std::fs::File::from_raw_fd(fd) }
        } else {
            let err = std::io::Error::last_os_error();
            let is_perm_denied =
                matches!(err.raw_os_error(), Some(libc::EACCES) | Some(libc::EPERM));
            if is_perm_denied && unsafe { libc::geteuid() } != 0 {
                let dbus = crate::udisks2_dbus::SystemDbusClient::connect()?;
                let owned_fd = dbus.open_block_device_ro(kname)?;
                std::fs::File::from(owned_fd)
            } else {
                return Err(PlatformError::Io(err));
            }
        };
        Self::verify_opened_block_fd(&file, &found.disk_id, expected_maj_min)?;

        let sector_align = detect_disk_sector_align(sys, kname);
        Ok(RawUsbDevice::new_unix(
            found.disk_id.clone(),
            found.disk_number,
            found.size_bytes,
            sector_align,
            file,
            true,
            false,
        ))
    }

    fn benchmark_usb_for_togo(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<UsbSpeedBenchmarkReport, PlatformError> {
        let sys = Path::new("/sys");
        let dev = Path::new("/dev");
        let (mountinfo, swaps) = Self::read_live_mount_state()?;
        let safe_disks =
            scan_linux_usb_disks_at(sys, dev, &mountinfo, swaps.as_deref(), allow_fixed_usb)?;
        let found = safe_disks
            .iter()
            .find(|d| disk_ids_match(&d.disk_id, disk_id))
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;

        check_disk_safety(found, allow_fixed_usb)?;
        verify_disk_identity(found, expected_size, expected_serial)?;

        let kname = found
            .disk_id
            .strip_prefix("/dev/")
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;

        // Safe non-destructive path: prefer the mounted writable partition with the largest free
        // space (skipping tiny EFI/recovery partitions) and benchmark inside a temporary file.
        let mut mounted: Vec<(PathBuf, u64)> =
            find_mounted_partitions_for_disk(sys, dev, &mountinfo, kname)
                .into_iter()
                .filter_map(|child| {
                    let mp = PathBuf::from(&child.mount_point);
                    if !mp.is_dir() {
                        return None;
                    }
                    let (free, _) = query_statvfs_bytes(&mp);
                    (free >= 8 * 1024 * 1024).then_some((mp, free))
                })
                .collect();
        mounted.sort_by_key(|(_, free)| std::cmp::Reverse(*free));
        for (mp, _) in mounted {
            if let Ok(rep) = benchmark_4k_in_mounted_dir(&mp, found, DEFAULT_TOGO_BENCHMARK_BUDGET)
            {
                return Ok(rep);
            }
        }

        // No mounted writable partition: fall back to read-only hardware bus/SSD qualification
        // (NEVER overwrite live raw disk sectors prior to wipe confirmation!).
        Ok(hardware_bus_togo_report(found))
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn flush_linux_block_cache(file: &std::fs::File) {
    use std::os::fd::AsRawFd;
    // Linux `BLKFLSBUF` (`_IO(0x12, 97)` = `0x1261`): drop kernel page cache for the block device
    // so post-flash verification reads actual NAND flash sectors.
    const BLKFLSBUF: libc::c_ulong = 0x1261;
    let _ = file.sync_all();
    unsafe {
        let _ = libc::ioctl(file.as_raw_fd(), BLKFLSBUF as _);
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn refresh_linux_partition_table(file: &std::fs::File) {
    use std::os::fd::AsRawFd;
    // `BLKRRPART` = `_IO(0x12, 95)` = `0x125f` across Linux architectures.
    const BLKRRPART_IOCTL: libc::Ioctl = 0x125f as libc::Ioctl;
    unsafe {
        let _ = libc::ioctl(file.as_raw_fd(), BLKRRPART_IOCTL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescapes_mountinfo_octal_paths_and_parses_records() {
        let sample = "92 29 8:17 / /run/media/alex/My\\040Ventoy\\040USB rw,nosuid,nodev - exfat /dev/sdb1 rw\n\
                      29 1 259:2 / / rw,relatime - ext4 /dev/nvme0n1p2 rw\n";
        let entries = parse_mountinfo(sample);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].major_minor, "8:17");
        assert_eq!(entries[0].mount_point, "/run/media/alex/My Ventoy USB");
        assert_eq!(entries[0].mount_source, "/dev/sdb1");
        assert_eq!(entries[1].mount_point, "/");
        assert_eq!(entries[1].mount_source, "/dev/nvme0n1p2");
    }

    #[test]
    fn strips_linux_partition_suffixes_for_scsi_nvme_and_mmcblk() {
        assert_eq!(strip_linux_partition_suffix("sda1"), Some("sda"));
        assert_eq!(strip_linux_partition_suffix("sdb12"), Some("sdb"));
        assert_eq!(strip_linux_partition_suffix("sdb"), None);
        assert_eq!(strip_linux_partition_suffix("nvme0n1p3"), Some("nvme0n1"));
        assert_eq!(strip_linux_partition_suffix("nvme0n1"), None);
        assert_eq!(strip_linux_partition_suffix("mmcblk0p2"), Some("mmcblk0"));
        assert_eq!(strip_linux_partition_suffix("mmcblk0"), None);
    }

    #[cfg(unix)]
    #[test]
    fn synthetic_sysfs_blocks_lvm_luks_root_and_live_usb_while_allowing_real_usb_stick() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let sys = tmp.path().join("sys");
        let dev = tmp.path().join("dev");
        std::fs::create_dir_all(sys.join("block")).unwrap();
        std::fs::create_dir_all(sys.join("class/block")).unwrap();
        std::fs::create_dir_all(sys.join("dev/block")).unwrap();
        std::fs::create_dir_all(dev.join("mapper")).unwrap();

        // 1. Internal NVMe `nvme0n1` -> partition `nvme0n1p3` -> LUKS `dm-0` -> LVM `dm-1` (`/`)
        let nvme_dev = sys.join("devices/pci0000:00/0000:00:1d.0/nvme/nvme0/nvme0n1");
        std::fs::create_dir_all(nvme_dev.join("nvme0n1p3")).unwrap();
        std::fs::write(
            nvme_dev.join("size"),
            (1000 * 1024 * 1024 * 2u64).to_string(),
        )
        .unwrap();
        std::fs::write(nvme_dev.join("ro"), "0").unwrap();
        std::fs::write(nvme_dev.join("removable"), "0").unwrap();
        symlink(&nvme_dev, sys.join("block/nvme0n1")).unwrap();
        symlink(&nvme_dev, sys.join("class/block/nvme0n1")).unwrap();
        symlink(
            nvme_dev.join("nvme0n1p3"),
            sys.join("class/block/nvme0n1p3"),
        )
        .unwrap();

        let dm0 = sys.join("devices/virtual/block/dm-0");
        std::fs::create_dir_all(dm0.join("slaves")).unwrap();
        symlink(nvme_dev.join("nvme0n1p3"), dm0.join("slaves/nvme0n1p3")).unwrap();
        symlink(&dm0, sys.join("block/dm-0")).unwrap();
        symlink(&dm0, sys.join("class/block/dm-0")).unwrap();

        let dm1 = sys.join("devices/virtual/block/dm-1");
        std::fs::create_dir_all(dm1.join("slaves")).unwrap();
        symlink(&dm0, dm1.join("slaves/dm-0")).unwrap();
        symlink(&dm1, sys.join("block/dm-1")).unwrap();
        symlink(&dm1, sys.join("class/block/dm-1")).unwrap();
        symlink(&dm1, sys.join("dev/block/253:1")).unwrap();
        std::fs::write(dev.join("dm-1"), b"").unwrap();
        symlink("../dm-1", dev.join("mapper/root_vg-root_lv")).unwrap();

        // 2. Booted Live-USB stick `sda` (`/run/initramfs/live` on `sda1`) — MUST be blocked even
        //    though it is a removable USB flash drive!
        let usb_live_hw =
            sys.join("devices/pci0000:00/0000:00:14.0/usb1/1-1/1-1:1.0/host0/target0:0:0/0:0:0:0");
        std::fs::create_dir_all(usb_live_hw.join("block/sda/sda1")).unwrap();
        std::fs::write(
            sys.join("devices/pci0000:00/0000:00:14.0/usb1/1-1/serial"),
            "LIVE-SN-01",
        )
        .unwrap();
        let sda_dir = usb_live_hw.join("block/sda");
        std::fs::write(sda_dir.join("size"), (32 * 1024 * 1024 * 2u64).to_string()).unwrap();
        std::fs::write(sda_dir.join("ro"), "0").unwrap();
        std::fs::write(sda_dir.join("removable"), "1").unwrap();
        symlink(&usb_live_hw, sda_dir.join("device")).unwrap();
        symlink(&sda_dir, sys.join("block/sda")).unwrap();
        symlink(&sda_dir, sys.join("class/block/sda")).unwrap();
        symlink(sda_dir.join("sda1"), sys.join("class/block/sda1")).unwrap();
        symlink(sda_dir.join("sda1"), sys.join("dev/block/8:1")).unwrap();

        // 3. Target removable 32 GiB USB stick `sdb` — MUST be listed!
        let usb_stick_hw =
            sys.join("devices/pci0000:00/0000:00:14.0/usb2/2-3/2-3:1.0/host1/target1:0:0/1:0:0:0");
        std::fs::create_dir_all(usb_stick_hw.join("block/sdb")).unwrap();
        std::fs::write(
            sys.join("devices/pci0000:00/0000:00:14.0/usb2/2-3/serial"),
            "SANDISK-998877\n",
        )
        .unwrap();
        std::fs::write(usb_stick_hw.join("vendor"), "SanDisk\n").unwrap();
        std::fs::write(usb_stick_hw.join("model"), "Ultra Fit\n").unwrap();
        let sdb_dir = usb_stick_hw.join("block/sdb");
        std::fs::write(sdb_dir.join("size"), (32 * 1024 * 1024 * 2u64).to_string()).unwrap();
        std::fs::write(sdb_dir.join("ro"), "0").unwrap();
        std::fs::write(sdb_dir.join("removable"), "1").unwrap();
        symlink(&usb_stick_hw, sdb_dir.join("device")).unwrap();
        symlink(&sdb_dir, sys.join("block/sdb")).unwrap();
        symlink(&sdb_dir, sys.join("class/block/sdb")).unwrap();

        // 4. External fixed 512 GiB USB SSD `sdc` (`removable = 0`, no iSerial) under an xHCI
        //    root hub whose `usb2/serial` is a PCI BDF (`0000:00:14.0`) — MUST NOT be poisoned!
        let usb_ssd_hw =
            sys.join("devices/pci0000:00/0000:00:14.0/usb2/2-4/2-4:1.0/host2/target2:0:0/2:0:0:0");
        std::fs::create_dir_all(usb_ssd_hw.join("block/sdc")).unwrap();
        std::fs::write(
            sys.join("devices/pci0000:00/0000:00:14.0/usb2/serial"),
            "0000:00:14.0\n",
        )
        .unwrap();
        std::fs::write(
            sys.join("devices/pci0000:00/0000:00:14.0/usb2/devnum"),
            "1\n",
        )
        .unwrap();
        std::fs::write(usb_ssd_hw.join("vendor"), "Samsung").unwrap();
        std::fs::write(usb_ssd_hw.join("model"), "Portable SSD T7").unwrap();
        let sdc_dir = usb_ssd_hw.join("block/sdc");
        std::fs::write(sdc_dir.join("size"), (512 * 1024 * 1024 * 2u64).to_string()).unwrap();
        std::fs::write(sdc_dir.join("ro"), "0").unwrap();
        std::fs::write(sdc_dir.join("removable"), "0").unwrap();
        symlink(&usb_ssd_hw, sdc_dir.join("device")).unwrap();
        symlink(&sdc_dir, sys.join("block/sdc")).unwrap();
        symlink(&sdc_dir, sys.join("class/block/sdc")).unwrap();

        let mountinfo = "21 1 253:1 / / rw,relatime - ext4 /dev/mapper/root_vg-root_lv rw\n\
                         38 21 8:1 / /run/initramfs/live ro,relatime - iso9660 /dev/sda1 ro\n";

        let removable_only = scan_linux_usb_disks_at(&sys, &dev, mountinfo, None, false).unwrap();
        assert_eq!(removable_only.len(), 1);
        assert_eq!(removable_only[0].disk_id, "/dev/sdb");
        assert_eq!(removable_only[0].model, "SanDisk Ultra Fit");
        assert_eq!(removable_only[0].serial.as_deref(), Some("SANDISK-998877"));
        assert!(removable_only[0].removable);
        assert!(!removable_only[0].is_system_disk);

        let with_fixed = scan_linux_usb_disks_at(&sys, &dev, mountinfo, None, true).unwrap();
        let ids: Vec<&str> = with_fixed.iter().map(|d| d.disk_id.as_str()).collect();
        assert_eq!(ids, ["/dev/sdb", "/dev/sdc"]);
        assert_eq!(
            with_fixed[1].serial, None,
            "serial-less USB drive must never inherit xHCI root hub PCI BDF"
        );

        // Fail-Closed verification: if `/` is an opaque container overlay with zero provable
        // physical root backing disk, enumeration MUST fail closed with `PlatformError::UnsafeDisk`!
        let opaque_overlay_mountinfo =
            "21 1 0:42 / / rw,relatime - overlay overlay rw,lowerdir=/lower,upperdir=/upper\n";
        let err =
            scan_linux_usb_disks_at(&sys, &dev, opaque_overlay_mountinfo, None, true).unwrap_err();
        assert!(matches!(err, PlatformError::UnsafeDisk { .. }), "{err:?}");

        // Loopback Live-USB / Ventoy root protection: `dm-9 -> loop0 -> /ventoy/ubuntu.iso` on
        // `/dev/sda1` MUST trace to and protect `sda`, whereas an unbacked `loop1` root MUST fail
        // closed (never treat `loop1` as a physical whole disk).
        let loop0 = sys.join("devices/virtual/block/loop0");
        std::fs::create_dir_all(loop0.join("loop")).unwrap();
        std::fs::write(loop0.join("loop/backing_file"), "/ventoy/ubuntu.iso\n").unwrap();
        symlink(&loop0, sys.join("block/loop0")).unwrap();
        symlink(&loop0, sys.join("class/block/loop0")).unwrap();

        let dm9 = sys.join("devices/virtual/block/dm-9");
        std::fs::create_dir_all(dm9.join("slaves")).unwrap();
        symlink(&loop0, dm9.join("slaves/loop0")).unwrap();
        symlink(&dm9, sys.join("block/dm-9")).unwrap();
        symlink(&dm9, sys.join("class/block/dm-9")).unwrap();
        symlink(&dm9, sys.join("dev/block/253:9")).unwrap();

        let ventoy_mountinfo = "21 1 253:9 / / rw,relatime - ext4 /dev/dm-9 rw\n\
                                39 21 8:1 / /ventoy ro,relatime - exfat /dev/sda1 ro\n";
        let protected =
            resolve_protected_whole_disks_at(&sys, &dev, ventoy_mountinfo, None).unwrap();
        assert!(
            protected.contains("sda") && !protected.contains("loop0"),
            "Ventoy dm->loop root must protect backing physical USB `sda` (got {protected:?})"
        );

        let loop1 = sys.join("devices/virtual/block/loop1");
        std::fs::create_dir_all(&loop1).unwrap();
        symlink(&loop1, sys.join("block/loop1")).unwrap();
        symlink(&loop1, sys.join("class/block/loop1")).unwrap();
        symlink(&loop1, sys.join("dev/block/7:1")).unwrap();
        let unbacked_loop_mountinfo = "21 1 7:1 / / rw,relatime - ext4 /dev/loop1 rw\n";
        let loop_err = resolve_protected_whole_disks_at(&sys, &dev, unbacked_loop_mountinfo, None)
            .unwrap_err();
        assert!(
            matches!(loop_err, PlatformError::UnsafeDisk { .. }),
            "unbacked loop root must fail closed instead of marking root_proven=true: {loop_err:?}"
        );

        // 5. External USB 3.x mechanical HDD on `uas` driver (`removable=0`, `rotational=1`) must
        //    report `is_ssd_like == None` (never `Some(true)`) so To-Go Iron Law #1 enforces a real
        //    4K random-write benchmark instead of trusting `uas` or `!removable`.
        let usb_hdd_hw =
            sys.join("devices/pci0000:00/0000:00:14.0/usb2/2-5/2-5:1.0/host3/target3:0:0/3:0:0:0");
        std::fs::create_dir_all(usb_hdd_hw.join("block/sdd/queue")).unwrap();
        let uas_drv = sys.join("bus/usb/drivers/uas");
        std::fs::create_dir_all(&uas_drv).unwrap();
        symlink(
            &uas_drv,
            sys.join("devices/pci0000:00/0000:00:14.0/usb2/2-5/2-5:1.0/driver"),
        )
        .unwrap();
        std::fs::write(usb_hdd_hw.join("vendor"), "WD").unwrap();
        std::fs::write(usb_hdd_hw.join("model"), "My Passport 2626").unwrap();
        let sdd_dir = usb_hdd_hw.join("block/sdd");
        std::fs::write(sdd_dir.join("size"), (2_000_000_000u64 * 2).to_string()).unwrap();
        std::fs::write(sdd_dir.join("ro"), "0").unwrap();
        std::fs::write(sdd_dir.join("removable"), "0").unwrap();
        std::fs::write(sdd_dir.join("queue/rotational"), "1").unwrap();
        symlink(&usb_hdd_hw, sdd_dir.join("device")).unwrap();
        symlink(&sdd_dir, sys.join("block/sdd")).unwrap();
        symlink(&sdd_dir, sys.join("class/block/sdd")).unwrap();

        let with_hdd = scan_linux_usb_disks_at(&sys, &dev, mountinfo, None, true).unwrap();
        let sdd = with_hdd.iter().find(|d| d.disk_id == "/dev/sdd").unwrap();
        assert_eq!(
            sdd.is_ssd_like, None,
            "UAS external HDD must never be classified as is_ssd_like=Some(true)"
        );
        let sdc = with_hdd.iter().find(|d| d.disk_id == "/dev/sdc").unwrap();
        assert_eq!(
            sdc.is_ssd_like,
            Some(true),
            "explicit Samsung Portable SSD T7 model hint must still be classified as SSD"
        );
    }
}
