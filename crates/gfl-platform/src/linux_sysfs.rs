//! Linux `/sys` and `/proc` hardware, GPU, Wi-Fi, VMD, DMI OEM hotkey, and internal disk
//! scanners used by `UnixHostInfoService` (extracted from `non_windows.rs` to stay modular).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::mapping::{
    classify_gpu_device, classify_wifi_device, compute_largest_unallocated_extent,
    infer_oem_boot_hotkey,
};
use crate::{
    DetectedGpu, DetectedWifiAdapter, InternalDiskAnchor, is_valid_linux_whole_disk_kname,
};

pub(crate) fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub(crate) fn parse_pci_hex4(raw: &str) -> Option<String> {
    let stripped = raw
        .trim()
        .strip_prefix("0x")
        .or_else(|| raw.trim().strip_prefix("0X"))
        .unwrap_or(raw.trim());
    if stripped.is_empty() || stripped.len() > 4 || !stripped.chars().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    Some(format!("{:0>4}", stripped.to_ascii_uppercase()))
}

fn read_bound_driver_name(dev_dir: &Path) -> Option<String> {
    let target = std::fs::read_link(dev_dir.join("driver")).ok()?;
    let name = target.file_name()?.to_str()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Virtual / BMC PCI display vendor IDs skipped on Linux (`QEMU stdvga`, `VirtIO`, `QEMU QXL`,
/// `VMware SVGA`, `ASPEED BMC`, `Microsoft Hyper-V`).
const VIRTUAL_GPU_PCI_VENDORS: &[&str] = &["1234", "1AF4", "1B36", "15AD", "1A03", "1414"];

/// Scan a Linux `/sys/bus/pci/devices` tree for physical GPUs (`0x03*`), skipping virtual QEMU/BMC
/// display adapters, classifying via [`classify_gpu_device`], and appending `[driver: <name>]`.
pub(crate) fn scan_linux_pci_gpus_at(pci_devices_dir: &Path) -> Vec<DetectedGpu> {
    let Ok(entries) = std::fs::read_dir(pci_devices_dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();

    let mut out = Vec::new();
    for dir in dirs {
        let Some(class_hex) = read_trimmed(&dir.join("class")) else {
            continue;
        };
        if !class_hex.to_ascii_lowercase().starts_with("0x03") {
            continue;
        }
        let Some(ven) = read_trimmed(&dir.join("vendor")).and_then(|s| parse_pci_hex4(&s)) else {
            continue;
        };
        let Some(dev) = read_trimmed(&dir.join("device")).and_then(|s| parse_pci_hex4(&s)) else {
            continue;
        };
        if VIRTUAL_GPU_PCI_VENDORS.contains(&ven.as_str()) {
            continue;
        }

        let pnp_id = format!("PCI\\VEN_{ven}&DEV_{dev}");
        let ven_low = ven.to_ascii_lowercase();
        let dev_low = dev.to_ascii_lowercase();
        let base_desc = read_trimmed(&dir.join("label")).unwrap_or_else(|| match ven.as_str() {
            "10DE" => format!("NVIDIA PCI Graphics Adapter ({ven_low}:{dev_low})"),
            "1002" => format!("AMD Radeon PCI Graphics Adapter ({ven_low}:{dev_low})"),
            "8086" => format!("Intel Graphics Adapter ({ven_low}:{dev_low})"),
            _ => format!("PCI Display Controller ({ven_low}:{dev_low})"),
        });

        if let Some(mut gpu) = classify_gpu_device(&base_desc, &pnp_id) {
            if let Some(drv) = read_bound_driver_name(&dir) {
                gpu.name = format!("{} [driver: {drv}]", gpu.name);
            }
            out.push(gpu);
        }
    }
    out
}

fn describe_linux_pci_wifi(ven: &str, dev: &str) -> String {
    let ven_low = ven.to_ascii_lowercase();
    let dev_low = dev.to_ascii_lowercase();
    match (ven, dev) {
        ("14C3", "7902") => {
            format!("MediaTek MT7902 Wireless Network Adapter ({ven_low}:{dev_low})")
        }
        ("10EC", "B851") => {
            format!("Realtek RTL8851BE Wireless Network Adapter ({ven_low}:{dev_low})")
        }
        ("14E4", "43A0" | "4360") => {
            format!("Broadcom BCM4360 Wireless Network Adapter ({ven_low}:{dev_low})")
        }
        ("10EC", "C821") => {
            format!("Realtek RTL8821CE Wireless Network Adapter ({ven_low}:{dev_low})")
        }
        ("14E4", "4365") => {
            format!("Broadcom BCM43142 Wireless Network Adapter ({ven_low}:{dev_low})")
        }
        ("8086", _) => format!("Intel Wireless Network Adapter ({ven_low}:{dev_low})"),
        ("14C3", _) => format!("MediaTek Wireless Network Adapter ({ven_low}:{dev_low})"),
        ("10EC", _) => format!("Realtek Wireless Network Adapter ({ven_low}:{dev_low})"),
        ("14E4", _) => format!("Broadcom Wireless Network Adapter ({ven_low}:{dev_low})"),
        ("168C" | "17CB", _) => format!("Qualcomm Wireless Network Adapter ({ven_low}:{dev_low})"),
        _ => format!("PCI Wireless Network Adapter ({ven_low}:{dev_low})"),
    }
}

/// Scan Linux `/sys/bus/pci/devices/*` (`0x0280*`) and `/sys/class/net/*/device` (where `wireless`
/// or `phy80211` exists) into [`DetectedWifiAdapter`] entries via [`classify_wifi_device`].
pub(crate) fn scan_linux_wifi_adapters_at(sys_root: &Path) -> Vec<DetectedWifiAdapter> {
    let mut adapters = Vec::new();
    let mut seen_pnp = BTreeSet::new();
    let mut seen_canon_dirs = BTreeSet::new();

    if let Ok(entries) = std::fs::read_dir(sys_root.join("bus/pci/devices")) {
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            let Some(class_hex) = read_trimmed(&dir.join("class")) else {
                continue;
            };
            if !class_hex.to_ascii_lowercase().starts_with("0x0280") {
                continue;
            }
            let Some(ven) = read_trimmed(&dir.join("vendor")).and_then(|s| parse_pci_hex4(&s))
            else {
                continue;
            };
            let Some(dev) = read_trimmed(&dir.join("device")).and_then(|s| parse_pci_hex4(&s))
            else {
                continue;
            };
            let pnp_id = format!("PCI\\VEN_{ven}&DEV_{dev}");
            let mut desc = describe_linux_pci_wifi(&ven, &dev);
            if let Some(drv) = read_bound_driver_name(&dir) {
                desc = format!("{desc} [driver: {drv}]");
            }
            if let Some(wifi) = classify_wifi_device(&desc, &pnp_id) {
                seen_pnp.insert(pnp_id);
                if let Ok(canon) = std::fs::canonicalize(&dir) {
                    seen_canon_dirs.insert(canon);
                }
                adapters.push(wifi);
            }
        }
    }

    if let Ok(entries) = std::fs::read_dir(sys_root.join("class/net")) {
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for iface_dir in dirs {
            if !iface_dir.join("wireless").exists() && !iface_dir.join("phy80211").exists() {
                continue;
            }
            let dev_dir = iface_dir.join("device");
            if !dev_dir.exists() {
                continue;
            }
            if let Ok(canon) = std::fs::canonicalize(&dev_dir)
                && !seen_canon_dirs.insert(canon)
            {
                continue;
            }
            let iface_name = iface_dir
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "wlan".to_string());

            let pci_ids = read_trimmed(&dev_dir.join("vendor"))
                .and_then(|s| parse_pci_hex4(&s))
                .zip(read_trimmed(&dev_dir.join("device")).and_then(|s| parse_pci_hex4(&s)));

            let (mut desc, pnp_id) = if let Some((ven, dev)) = pci_ids {
                let pnp = format!("PCI\\VEN_{ven}&DEV_{dev}");
                if !seen_pnp.insert(pnp.clone()) {
                    continue;
                }
                (describe_linux_pci_wifi(&ven, &dev), pnp)
            } else {
                let usb_ids = read_trimmed(&dev_dir.join("idVendor"))
                    .or_else(|| {
                        std::fs::canonicalize(&dev_dir).ok().and_then(|p| {
                            p.parent().and_then(|up| read_trimmed(&up.join("idVendor")))
                        })
                    })
                    .and_then(|s| parse_pci_hex4(&s))
                    .zip(
                        read_trimmed(&dev_dir.join("idProduct"))
                            .or_else(|| {
                                std::fs::canonicalize(&dev_dir).ok().and_then(|p| {
                                    p.parent()
                                        .and_then(|up| read_trimmed(&up.join("idProduct")))
                                })
                            })
                            .and_then(|s| parse_pci_hex4(&s)),
                    );
                let pnp = usb_ids
                    .map(|(vid, pid)| format!("USB\\VID_{vid}&PID_{pid}"))
                    .unwrap_or_default();
                (format!("Wireless Network Adapter ({iface_name})"), pnp)
            };

            if let Some(drv) = read_bound_driver_name(&dev_dir) {
                desc = format!("{desc} [driver: {drv}]");
            }
            if let Some(wifi) = classify_wifi_device(&desc, &pnp_id) {
                adapters.push(wifi);
            }
        }
    }

    adapters
}

/// Detect Intel VMD / FakeRAID (`vendor == 0x8086` and `class == 0x010400`) under `/sys/bus/pci/devices`.
pub(crate) fn detect_linux_intel_vmd_at(pci_devices_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(pci_devices_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Some(class_hex) = read_trimmed(&dir.join("class")) else {
            continue;
        };
        let Some(vendor_hex) = read_trimmed(&dir.join("vendor")) else {
            continue;
        };
        if class_hex.eq_ignore_ascii_case("0x010400") && vendor_hex.eq_ignore_ascii_case("0x8086") {
            return true;
        }
    }
    false
}

/// Parse `MemTotal:` (kB * 1024) from Linux `/proc/meminfo`.
pub(crate) fn parse_proc_meminfo_total_bytes(meminfo: &str) -> Option<u64> {
    for line in meminfo.lines() {
        if let Some(rest) = line.trim().strip_prefix("MemTotal:") {
            let kib_str = rest.split_whitespace().next()?;
            let kib = kib_str.parse::<u64>().ok()?;
            let bytes = kib.checked_mul(1024)?;
            return (bytes > 0).then_some(bytes);
        }
    }
    None
}

fn is_placeholder_dmi(val: &str) -> bool {
    let up = val.trim().to_ascii_uppercase();
    up.is_empty()
        || up == "NONE"
        || up == "N/A"
        || up == "DEFAULT STRING"
        || up == "TO BE FILLED BY O.E.M."
        || up == "SYSTEM PRODUCT NAME"
        || up == "SYSTEM VERSION"
}

/// Read Linux `/sys/class/dmi/id` (`sys_vendor` / `board_vendor` + `product_name` / `product_version` /
/// `product_family`) so ThinkPad models whose `"ThinkPad ..."` branding lives in `product_version`
/// are accurately distinguished from consumer Lenovo laptops.
pub(crate) fn detect_linux_dmi_oem_hotkey_at(dmi_dir: &Path) -> (Option<String>, Option<String>) {
    let read_dmi = |name: &str| -> Option<String> {
        read_trimmed(&dmi_dir.join(name)).filter(|s| !is_placeholder_dmi(s))
    };
    let vendor = read_dmi("sys_vendor").or_else(|| read_dmi("board_vendor"));
    let mut prod_parts = Vec::new();
    for field in ["product_name", "product_version", "product_family"] {
        if let Some(v) = read_dmi(field)
            && !prod_parts.contains(&v)
        {
            prod_parts.push(v);
        }
    }
    let combined_product = (!prod_parts.is_empty()).then(|| prod_parts.join(" "));

    match (vendor, combined_product) {
        (Some(raw_vendor), prod) => {
            if let Some((brand, key)) = infer_oem_boot_hotkey(&raw_vendor, prod.as_deref()) {
                (Some(brand.to_string()), Some(key.to_string()))
            } else {
                (Some(raw_vendor), None)
            }
        }
        (None, Some(prod)) => {
            if let Some((brand, key)) = infer_oem_boot_hotkey("", Some(&prod)) {
                (Some(brand.to_string()), Some(key.to_string()))
            } else {
                (None, None)
            }
        }
        (None, None) => (None, None),
    }
}

fn sysfs_device_is_external_bus(disk_dir: &Path) -> bool {
    let dev_link = disk_dir.join("device");
    let resolved = std::fs::canonicalize(&dev_link).or_else(|_| {
        let target = std::fs::read_link(&dev_link)?;
        Ok::<PathBuf, std::io::Error>(if target.is_absolute() {
            target
        } else {
            disk_dir.join(target)
        })
    });
    let Ok(path) = resolved else {
        return false;
    };
    if path.components().any(|c| {
        let s = c.as_os_str().to_string_lossy();
        (s.starts_with("usb")
            && s.len() >= 4
            && s.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
            || s.contains("thunderbolt")
    }) {
        return true;
    }
    let mut cur = path.as_path();
    for _ in 0..8 {
        if read_trimmed(&cur.join("untrusted")).as_deref() == Some("1") {
            return true;
        }
        let Some(p) = cur.parent() else { break };
        cur = p;
    }
    false
}

fn read_linux_disk_serial(disk_dir: &Path) -> Option<String> {
    if let Some(s) = read_trimmed(&disk_dir.join("device/serial")) {
        return Some(s);
    }
    if let Ok(raw) = std::fs::read(disk_dir.join("device/vpd_pg80"))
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
    None
}

/// Parse `/proc/self/mountinfo` to locate an actually mounted FAT EFI System Partition at
/// `/boot/efi` (preferred) or `/efi` (requiring filesystem type `vfat`, `msdos`, or `fat`).
/// Returns `None` if neither mount point is backed by an active FAT mount (preventing false
/// reporting of `/` rootfs free space when `/boot/efi` is an unmounted directory).
pub(crate) fn parse_linux_esp_mount_point(mountinfo: &str) -> Option<PathBuf> {
    let mut efi_fallback: Option<PathBuf> = None;
    for line in mountinfo.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let left_cols: Vec<&str> = left.split_whitespace().collect();
        let right_cols: Vec<&str> = right.split_whitespace().collect();
        if left_cols.len() < 5 || right_cols.is_empty() {
            continue;
        }
        let mount_point = left_cols[4];
        let fs_type = right_cols[0];
        if !matches!(fs_type, "vfat" | "msdos" | "fat") {
            continue;
        }
        if mount_point == "/boot/efi" {
            return Some(PathBuf::from("/boot/efi"));
        }
        if mount_point == "/efi" && efi_fallback.is_none() {
            efi_fallback = Some(PathBuf::from("/efi"));
        }
    }
    efi_fallback
}

fn detect_linux_esp_backing_dev_prefix() -> Option<String> {
    let raw = std::fs::read_to_string("/proc/mounts").ok()?;
    for line in raw.lines() {
        let mut cols = line.split_whitespace();
        let (Some(dev), Some(mp)) = (cols.next(), cols.next()) else {
            continue;
        };
        if (mp == "/boot/efi" || mp == "/efi") && dev.starts_with("/dev/") {
            let resolved = std::fs::canonicalize(dev).unwrap_or_else(|_| PathBuf::from(dev));
            if let Some(name) = resolved.file_name().and_then(|n| n.to_str()) {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// Scan non-USB/non-Thunderbolt internal whole disks under `sys_root.join("block")` (`/sys/block/*`),
/// returning `(max_unallocated_bytes, internal_disk_anchors)`.
pub(crate) fn scan_linux_internal_disks_at(
    sys_root: &Path,
) -> (Option<u64>, Vec<InternalDiskAnchor>) {
    const ONE_MIB: u64 = 1024 * 1024;

    let Ok(entries) = std::fs::read_dir(sys_root.join("block")) else {
        return (None, Vec::new());
    };
    let mut dirs: Vec<_> = entries.flatten().collect();
    dirs.sort_by_key(|e| e.file_name());

    let esp_part_name = detect_linux_esp_backing_dev_prefix();
    let mut saw_internal = false;
    let mut max_unalloc = 0u64;
    let mut anchors = Vec::new();

    for entry in dirs {
        let kname = entry.file_name().to_string_lossy().into_owned();
        if !is_valid_linux_whole_disk_kname(&kname) {
            continue;
        }
        let disk_dir = entry.path();
        if read_trimmed(&disk_dir.join("ro"))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
            != 0
        {
            continue;
        }
        if read_trimmed(&disk_dir.join("removable"))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
            != 0
        {
            continue;
        }
        if sysfs_device_is_external_bus(&disk_dir) {
            continue;
        }

        let Some(total_sectors) =
            read_trimmed(&disk_dir.join("size")).and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        let Some(total_bytes) = total_sectors.checked_mul(512) else {
            continue;
        };
        if total_bytes <= 2 * ONE_MIB {
            continue;
        }
        saw_internal = true;

        let mut occupied = Vec::new();
        let mut has_esp = false;
        if let Ok(children) = std::fs::read_dir(&disk_dir) {
            for child in children.flatten() {
                let child_name = child.file_name().to_string_lossy().into_owned();
                let child_path = child.path();
                if !child_path.is_dir() {
                    continue;
                }
                if !child_path.join("partition").is_file() && !child_name.starts_with(&kname) {
                    continue;
                }
                if esp_part_name.as_deref() == Some(child_name.as_str()) {
                    has_esp = true;
                }
                let Some(start_sec) =
                    read_trimmed(&child_path.join("start")).and_then(|s| s.parse::<u64>().ok())
                else {
                    continue;
                };
                let Some(len_sec) =
                    read_trimmed(&child_path.join("size")).and_then(|s| s.parse::<u64>().ok())
                else {
                    continue;
                };
                if len_sec == 0 {
                    continue;
                }
                occupied.push((start_sec.saturating_mul(512), len_sec.saturating_mul(512)));
            }
        }

        let usable_start = ONE_MIB;
        let usable_end = total_bytes.saturating_sub(ONE_MIB);
        let gap = compute_largest_unallocated_extent(usable_start, usable_end, &occupied);
        max_unalloc = max_unalloc.max(gap);

        let model =
            read_trimmed(&disk_dir.join("device/model")).unwrap_or_else(|| format!("/dev/{kname}"));
        let serial = read_linux_disk_serial(&disk_dir);
        anchors.push(InternalDiskAnchor {
            disk_number: anchors.len() as u32,
            model,
            serial,
            size_bytes: total_bytes,
            unallocated_bytes: gap,
            has_esp,
        });
    }

    (saw_internal.then_some(max_unalloc), anchors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_esp_mount_point_only_when_mounted_as_vfat() {
        let mounted = "\
22 0 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
35 22 259:1 / /boot/efi rw,relatime shared:18 - vfat /dev/nvme0n1p1 rw,fmask=0077
";
        assert_eq!(
            parse_linux_esp_mount_point(mounted),
            Some(PathBuf::from("/boot/efi"))
        );

        let efi_only = "\
22 0 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
35 22 259:1 / /efi rw,relatime - vfat /dev/nvme0n1p1 rw
";
        assert_eq!(
            parse_linux_esp_mount_point(efi_only),
            Some(PathBuf::from("/efi"))
        );

        // Unmounted /boot/efi (only `/` ext4 mounted) or non-FAT mount must return None!
        let unmounted = "\
22 0 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
40 22 0:24 / /boot/efi rw,relatime - autofs systemd-1 rw
";
        assert_eq!(parse_linux_esp_mount_point(unmounted), None);
    }
}
