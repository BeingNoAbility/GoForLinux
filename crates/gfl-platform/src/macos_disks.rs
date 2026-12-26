//! Native macOS physical USB / Thunderbolt disk discovery, APFS `APFSPhysicalStores` Fail-Closed
//! boot-disk protection, `diskutil unmountDisk` + `/dev/rdiskN` raw block streaming, and safe
//! mounted-temp-file `Linux To Go` qualification — backed by the standard `plist` crate.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::collections::{BTreeMap, BTreeSet};

use plist::{Dictionary, Value as PlistValue};

use crate::{DiskVolumeInfo, PhysicalDisk, PlatformError, StorageBus, filter_safe_usb_disks};

#[cfg(target_os = "macos")]
use crate::{
    DEFAULT_TOGO_BENCHMARK_BUDGET, DiskService, MountedVentoyVolume, RawUsbDevice,
    UsbSpeedBenchmarkReport, benchmark_4k_in_mounted_dir, check_disk_safety, disk_ids_match,
    hardware_bus_togo_report, verify_disk_identity,
};
#[cfg(target_os = "macos")]
use std::path::{Path, PathBuf};

/// Parse an Apple XML/binary Property List (`diskutil -plist` / `system_profiler -xml`).
pub fn parse_plist_xml(xml: &str) -> Result<PlistValue, String> {
    plist::from_bytes(xml.as_bytes()).map_err(|e| e.to_string())
}

fn dict_str<'a>(dict: &'a Dictionary, key: &str) -> Option<&'a str> {
    dict.get(key).and_then(PlistValue::as_string)
}

fn dict_bool(dict: &Dictionary, key: &str) -> Option<bool> {
    dict.get(key).and_then(PlistValue::as_boolean)
}

fn dict_u64(dict: &Dictionary, key: &str) -> Option<u64> {
    dict.get(key).and_then(PlistValue::as_unsigned_integer)
}

fn dict_array<'a>(dict: &'a Dictionary, key: &str) -> Option<&'a [PlistValue]> {
    dict.get(key)
        .and_then(PlistValue::as_array)
        .map(Vec::as_slice)
}

/// Map a macOS BSD disk or slice identifier (`disk0`, `disk0s2`, `disk3s1s1`, `/dev/rdisk4s1`)
/// to its whole-disk BSD name (`disk0`, `disk3`, `disk4`).
pub fn macos_whole_disk_name(bsd_or_path: &str) -> Option<String> {
    let trimmed = bsd_or_path.trim();
    let stripped = trimmed.strip_prefix("/dev/").unwrap_or(trimmed);
    let after_disk = stripped
        .strip_prefix("rdisk")
        .or_else(|| stripped.strip_prefix("disk"))?;
    let digits_len = after_disk
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digits_len == 0 {
        return None;
    }
    let disk_num_str = &after_disk[..digits_len];
    let rest = &after_disk[digits_len..];
    if !rest.is_empty() && !rest.starts_with('s') {
        return None;
    }
    Some(format!("disk{disk_num_str}"))
}

pub fn parse_macos_whole_disk_number(bsd_or_path: &str) -> Option<u32> {
    let trimmed = bsd_or_path.trim();
    let stripped = trimmed.strip_prefix("/dev/").unwrap_or(trimmed);
    let after_disk = stripped
        .strip_prefix("rdisk")
        .or_else(|| stripped.strip_prefix("disk"))?;
    if after_disk.is_empty() || !after_disk.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    after_disk.parse::<u32>().ok()
}

fn collect_spusb_serials_rec(
    node: &PlistValue,
    inherited_serial: Option<&str>,
    out: &mut BTreeMap<String, String>,
) {
    match node {
        PlistValue::Array(items) => {
            for item in items {
                collect_spusb_serials_rec(item, inherited_serial, out);
            }
        }
        PlistValue::Dictionary(dict) => {
            let cur_serial = dict_str(dict, "serial_num")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(inherited_serial);

            if let Some(ser) = cur_serial
                && let Some(bsd) = dict_str(dict, "bsd_name")
                && let Some(whole) = macos_whole_disk_name(bsd)
            {
                out.entry(whole).or_insert_with(|| ser.to_string());
            }

            for val in dict.values() {
                collect_spusb_serials_rec(val, cur_serial, out);
            }
        }
        _ => {}
    }
}

/// Extract a map of whole-disk BSD names (`"disk4"`) to USB hardware serial numbers from
/// `system_profiler SPUSBDataType -xml`.
pub fn parse_spusb_serial_map(xml: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(plist) = parse_plist_xml(xml) {
        collect_spusb_serials_rec(&plist, None, &mut map);
    }
    map
}

fn build_apfs_container_physical_store_map(
    list_dict: &Dictionary,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if let Some(all_entries) = dict_array(list_dict, "AllDisksAndPartitions") {
        for entry in all_entries {
            let Some(d) = entry.as_dictionary() else {
                continue;
            };
            let Some(dev_id) = dict_str(d, "DeviceIdentifier") else {
                continue;
            };
            let Some(container_whole) = macos_whole_disk_name(dev_id) else {
                continue;
            };
            if let Some(stores) = dict_array(d, "APFSPhysicalStores") {
                for store in stores {
                    if let Some(sd) = store.as_dictionary()
                        && let Some(store_dev) = dict_str(sd, "DeviceIdentifier")
                            .or_else(|| dict_str(sd, "APFSPhysicalStore"))
                        && let Some(phys_whole) = macos_whole_disk_name(store_dev)
                    {
                        map.entry(container_whole.clone())
                            .or_default()
                            .insert(phys_whole);
                    }
                }
            }
        }
    }

    if let Some(containers) = dict_array(list_dict, "Containers") {
        for c in containers {
            let Some(d) = c.as_dictionary() else {
                continue;
            };
            let Some(cref) = dict_str(d, "ContainerReference") else {
                continue;
            };
            let Some(container_whole) = macos_whole_disk_name(cref) else {
                continue;
            };
            if let Some(stores) = dict_array(d, "PhysicalStores") {
                for store in stores {
                    if let Some(sd) = store.as_dictionary()
                        && let Some(store_dev) = dict_str(sd, "DeviceIdentifier")
                        && let Some(phys_whole) = macos_whole_disk_name(store_dev)
                    {
                        map.entry(container_whole.clone())
                            .or_default()
                            .insert(phys_whole);
                    }
                }
            }
        }
    }
    map
}

fn collect_backing_whole_disks_for_volume_info(
    vol_info: &Dictionary,
    apfs_map: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for key in ["DeviceIdentifier", "ParentWholeDisk"] {
        if let Some(id) = dict_str(vol_info, key)
            && let Some(whole) = macos_whole_disk_name(id)
        {
            if let Some(phys_stores) = apfs_map.get(&whole) {
                out.extend(phys_stores.iter().cloned());
            }
            out.insert(whole);
        }
    }
    if let Some(stores) = dict_array(vol_info, "APFSPhysicalStores") {
        for s in stores {
            if let Some(sd) = s.as_dictionary()
                && let Some(store_dev) =
                    dict_str(sd, "APFSPhysicalStore").or_else(|| dict_str(sd, "DeviceIdentifier"))
                && let Some(phys_whole) = macos_whole_disk_name(store_dev)
            {
                out.insert(phys_whole);
            }
        }
    }
    out
}

/// Evaluate safe external USB / Thunderbolt disks from parsed `diskutil list -plist`,
/// `diskutil info -plist /`, optional `/System/Volumes/Data`, and per-whole-disk plists —
/// failing closed if the physical disk backing `/` cannot be verified.
pub fn evaluate_macos_disks_from_plists(
    list_plist_xml: &str,
    root_info_plist_xml: &str,
    data_vol_info_plist_xml: Option<&str>,
    whole_disk_infos: &BTreeMap<String, String>,
    serial_map: &BTreeMap<String, String>,
    include_fixed_usb: bool,
) -> Result<Vec<PhysicalDisk>, PlatformError> {
    let list_val = parse_plist_xml(list_plist_xml).map_err(|detail| PlatformError::Command {
        cmd: "diskutil list -plist",
        detail,
    })?;
    let list_dict = list_val
        .as_dictionary()
        .ok_or_else(|| PlatformError::Command {
            cmd: "diskutil list -plist",
            detail: "top-level plist value is not a <dict>".into(),
        })?;

    let root_val =
        parse_plist_xml(root_info_plist_xml).map_err(|detail| PlatformError::UnsafeDisk {
            disk_id: "/".into(),
            reason: format!("cannot parse `diskutil info -plist /`: {detail}; failing closed"),
        })?;
    let root_dict = root_val
        .as_dictionary()
        .ok_or_else(|| PlatformError::UnsafeDisk {
            disk_id: "/".into(),
            reason: "`diskutil info -plist /` did not return a <dict>; failing closed".into(),
        })?;

    let apfs_map = build_apfs_container_physical_store_map(list_dict);
    let mut protected_whole_disks =
        collect_backing_whole_disks_for_volume_info(root_dict, &apfs_map);

    if let Some(data_xml) = data_vol_info_plist_xml
        && let Ok(PlistValue::Dictionary(data_dict)) = parse_plist_xml(data_xml)
    {
        protected_whole_disks.extend(collect_backing_whole_disks_for_volume_info(
            &data_dict, &apfs_map,
        ));
    }

    let mut parsed_disk_dicts: BTreeMap<String, Dictionary> = BTreeMap::new();
    for (bsd, xml) in whole_disk_infos {
        if let Ok(PlistValue::Dictionary(d)) = parse_plist_xml(xml) {
            if let Some(stores) = dict_array(&d, "APFSPhysicalStores")
                && protected_whole_disks.contains(bsd)
            {
                for s in stores {
                    if let Some(sd) = s.as_dictionary()
                        && let Some(store_dev) = dict_str(sd, "APFSPhysicalStore")
                            .or_else(|| dict_str(sd, "DeviceIdentifier"))
                        && let Some(phys_whole) = macos_whole_disk_name(store_dev)
                    {
                        protected_whole_disks.insert(phys_whole);
                    }
                }
            }
            parsed_disk_dicts.insert(bsd.clone(), d);
        }
    }

    let has_physical_boot_backing = protected_whole_disks.iter().any(|bsd| {
        parsed_disk_dicts.get(bsd).is_some_and(|d| {
            let vop = dict_str(d, "VirtualOrPhysical").unwrap_or("Physical");
            !vop.eq_ignore_ascii_case("Virtual")
        })
    });
    if !has_physical_boot_backing {
        return Err(PlatformError::UnsafeDisk {
            disk_id: "/".into(),
            reason: "cannot verify physical whole disk backing macOS boot volume `/`; failing closed to protect internal storage".into(),
        });
    }

    let whole_names: Vec<String> = dict_array(list_dict, "WholeDisks")
        .map(|arr| {
            arr.iter()
                .filter_map(PlistValue::as_string)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_else(|| parsed_disk_dicts.keys().cloned().collect());

    let mut volumes_by_whole: BTreeMap<String, Vec<DiskVolumeInfo>> = BTreeMap::new();
    if let Some(entries) = dict_array(list_dict, "AllDisksAndPartitions") {
        for entry in entries {
            let Some(ed) = entry.as_dictionary() else {
                continue;
            };
            let Some(dev_id) = dict_str(ed, "DeviceIdentifier") else {
                continue;
            };
            let Some(whole) = macos_whole_disk_name(dev_id) else {
                continue;
            };
            let mut push_part = |pd: &Dictionary| {
                if let Some(mp) = dict_str(pd, "MountPoint").filter(|s| !s.is_empty()) {
                    let label = dict_str(pd, "VolumeName")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let fs_type = dict_str(pd, "Content")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    volumes_by_whole
                        .entry(whole.clone())
                        .or_default()
                        .push(DiskVolumeInfo {
                            mount_point: mp.to_string(),
                            label,
                            fs_type,
                        });
                }
            };
            push_part(ed);
            if let Some(parts) = dict_array(ed, "Partitions") {
                for p in parts {
                    if let Some(pd) = p.as_dictionary() {
                        push_part(pd);
                    }
                }
            }
            if let Some(vols) = dict_array(ed, "APFSVolumes") {
                for v in vols {
                    if let Some(vd) = v.as_dictionary() {
                        push_part(vd);
                    }
                }
            }
        }
    }

    let mut candidates = Vec::new();
    for bsd in whole_names {
        let Some(disk_num) = parse_macos_whole_disk_number(&bsd) else {
            continue;
        };
        let Some(info) = parsed_disk_dicts.get(&bsd) else {
            continue;
        };

        if dict_bool(info, "WholeDisk") != Some(true) {
            continue;
        }
        let vop = dict_str(info, "VirtualOrPhysical").unwrap_or("");
        if !vop.eq_ignore_ascii_case("Physical") {
            continue;
        }
        let is_internal = dict_bool(info, "Internal").unwrap_or(true);
        let is_system_disk = is_internal || protected_whole_disks.contains(&bsd);

        let bus_proto = dict_str(info, "BusProtocol").unwrap_or("");
        let bus = if bus_proto.eq_ignore_ascii_case("USB") {
            StorageBus::Usb
        } else if !is_internal
            && (bus_proto.eq_ignore_ascii_case("Thunderbolt")
                || bus_proto.eq_ignore_ascii_case("PCI-Express")
                || bus_proto.eq_ignore_ascii_case("NVMe"))
        {
            StorageBus::Thunderbolt
        } else if bus_proto.eq_ignore_ascii_case("APPLE FABRIC")
            || bus_proto.eq_ignore_ascii_case("PCI-Express")
            || bus_proto.eq_ignore_ascii_case("NVMe")
        {
            StorageBus::Nvme
        } else if bus_proto.eq_ignore_ascii_case("SATA") {
            StorageBus::Sata
        } else if bus_proto.eq_ignore_ascii_case("Disk Image") {
            StorageBus::Virtual
        } else {
            StorageBus::Other(0)
        };

        let size_bytes = dict_u64(info, "TotalSize")
            .or_else(|| dict_u64(info, "Size"))
            .unwrap_or(0);
        if size_bytes == 0 {
            continue;
        }

        if dict_bool(info, "WritableMedia").or_else(|| dict_bool(info, "Writable")) == Some(false) {
            continue;
        }

        let removable = dict_bool(info, "RemovableMedia")
            .or_else(|| dict_bool(info, "Removable"))
            .unwrap_or(false);

        let model = dict_str(info, "MediaName")
            .or_else(|| dict_str(info, "IORegistryEntryName"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("USB Drive")
            .to_string();

        let serial = serial_map.get(&bsd).cloned();
        let is_ssd_like = dict_bool(info, "SolidState").or_else(|| {
            if bus == StorageBus::Thunderbolt || crate::model_hints_external_ssd(&model) {
                Some(true)
            } else {
                None
            }
        });

        candidates.push(PhysicalDisk {
            disk_number: disk_num,
            disk_id: format!("/dev/{bsd}"),
            model,
            serial,
            size_bytes,
            bus,
            removable,
            is_system_disk,
            is_ssd_like,
            volumes: volumes_by_whole.remove(&bsd).unwrap_or_default(),
        });
    }

    Ok(filter_safe_usb_disks(candidates, include_fixed_usb))
}

#[cfg(target_os = "macos")]
fn run_macos_cmd(bin: &'static str, args: &[&str]) -> Result<String, PlatformError> {
    let out = std::process::Command::new(bin).args(args).output()?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(PlatformError::Command { cmd: bin, detail });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(target_os = "macos")]
fn query_statvfs_bytes_macos(path: &Path) -> (u64, u64) {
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

#[cfg(target_os = "macos")]
pub struct MacOsDiskService;

#[cfg(target_os = "macos")]
impl MacOsDiskService {
    fn probe_live_usb_disks(
        include_fixed_usb: bool,
    ) -> Result<(Vec<PhysicalDisk>, BTreeMap<String, String>), PlatformError> {
        let list_xml = run_macos_cmd("/usr/sbin/diskutil", &["list", "-plist"])?;
        let root_xml = run_macos_cmd("/usr/sbin/diskutil", &["info", "-plist", "/"])?;
        let data_xml = run_macos_cmd(
            "/usr/sbin/diskutil",
            &["info", "-plist", "/System/Volumes/Data"],
        )
        .ok();

        let list_val = parse_plist_xml(&list_xml).map_err(|detail| PlatformError::Command {
            cmd: "diskutil list -plist",
            detail,
        })?;
        let whole_names: Vec<String> = list_val
            .as_dictionary()
            .and_then(|d| dict_array(d, "WholeDisks"))
            .map(|arr| {
                arr.iter()
                    .filter_map(PlistValue::as_string)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let mut per_disk = BTreeMap::new();
        for bsd in whole_names {
            if let Ok(info_xml) = run_macos_cmd("/usr/sbin/diskutil", &["info", "-plist", &bsd]) {
                per_disk.insert(bsd, info_xml);
            }
        }

        let serial_map = run_macos_cmd(
            "/usr/sbin/system_profiler",
            &["SPUSBDataType", "-xml", "-detailLevel", "mini"],
        )
        .map(|xml| parse_spusb_serial_map(&xml))
        .unwrap_or_default();

        let disks = evaluate_macos_disks_from_plists(
            &list_xml,
            &root_xml,
            data_xml.as_deref(),
            &per_disk,
            &serial_map,
            include_fixed_usb,
        )?;
        Ok((disks, per_disk))
    }

    fn find_mounted_volumes_for_whole(whole_bsd: &str) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir("/Volumes") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten().take(32) {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(path_str) = path.to_str() else {
                continue;
            };
            let Ok(vol_xml) = run_macos_cmd("/usr/sbin/diskutil", &["info", "-plist", path_str])
            else {
                continue;
            };
            let Ok(PlistValue::Dictionary(vol_dict)) = parse_plist_xml(&vol_xml) else {
                continue;
            };
            let parent_whole = dict_str(&vol_dict, "ParentWholeDisk")
                .or_else(|| dict_str(&vol_dict, "DeviceIdentifier"))
                .and_then(macos_whole_disk_name);
            if parent_whole.as_deref() == Some(whole_bsd) {
                out.push(path);
            }
        }
        out
    }
}

#[cfg(target_os = "macos")]
impl DiskService for MacOsDiskService {
    fn list_usb_disks(&self, include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError> {
        let (disks, _) = Self::probe_live_usb_disks(include_fixed_usb)?;
        Ok(disks)
    }

    fn list_ventoy_volumes(&self) -> Vec<MountedVentoyVolume> {
        let Ok((safe_disks, _)) = Self::probe_live_usb_disks(true) else {
            return Vec::new();
        };
        let safe_wholes: BTreeSet<String> = safe_disks
            .iter()
            .filter_map(|d| macos_whole_disk_name(&d.disk_id))
            .collect();

        let Ok(entries) = std::fs::read_dir("/Volumes") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten().take(32) {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let looks_like_ventoy =
                name.eq_ignore_ascii_case("ventoy") || path.join("ventoy/ventoy.json").is_file();
            if !looks_like_ventoy {
                continue;
            }
            let Some(path_str) = path.to_str() else {
                continue;
            };
            let Ok(vol_xml) = run_macos_cmd("/usr/sbin/diskutil", &["info", "-plist", path_str])
            else {
                continue;
            };
            let Ok(PlistValue::Dictionary(vol_dict)) = parse_plist_xml(&vol_xml) else {
                continue;
            };
            let parent_whole = dict_str(&vol_dict, "ParentWholeDisk")
                .or_else(|| dict_str(&vol_dict, "DeviceIdentifier"))
                .and_then(macos_whole_disk_name);
            if !parent_whole.is_some_and(|w| safe_wholes.contains(&w)) {
                continue;
            }
            let (free_bytes, total_bytes) = query_statvfs_bytes_macos(&path);
            out.push(MountedVentoyVolume {
                root_path: path,
                volume_label: name,
                free_bytes,
                total_bytes,
            });
        }
        out
    }

    fn post_restore_mount(&self, disk_id: &str, _expected_label: &str) -> PathBuf {
        let _ = run_macos_cmd("/usr/sbin/diskutil", &["mountDisk", disk_id]);
        let part_id = format!("{disk_id}s1");
        run_macos_cmd("/usr/sbin/diskutil", &["info", "-plist", &part_id])
            .ok()
            .and_then(|xml| parse_plist_xml(&xml).ok())
            .and_then(|v| {
                v.as_dictionary()
                    .and_then(|d| dict_str(d, "MountPoint"))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(|| PathBuf::from(&part_id))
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

        let (safe_disks, pre_infos) = Self::probe_live_usb_disks(allow_fixed_usb)?;
        let found = safe_disks
            .iter()
            .find(|d| disk_ids_match(&d.disk_id, disk_id))
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;

        check_disk_safety(found, allow_fixed_usb)?;
        let pinned_size = expected_size.unwrap_or(found.size_bytes);
        let pinned_serial = expected_serial.or(found.serial.as_deref());
        verify_disk_identity(found, Some(pinned_size), pinned_serial)?;

        let bsd = macos_whole_disk_name(&found.disk_id)
            .ok_or_else(|| PlatformError::DiskNotFound(found.disk_id.clone()))?;
        let pre_block_size = pre_infos
            .get(&bsd)
            .and_then(|xml| parse_plist_xml(xml).ok())
            .and_then(|v| {
                v.as_dictionary()
                    .and_then(|d| dict_u64(d, "DeviceBlockSize"))
            })
            .unwrap_or(0) as usize;
        crate::mapping::ensure_512b_logical_sector(&found.disk_id, pre_block_size)?;
        let block_dev_path = format!("/dev/{bsd}");
        let raw_char_path = format!("/dev/r{bsd}");

        // Spotlight / Finder / mds frequently hold a transient reference on newly inserted
        // removable volumes; retry unmount cleanly before escalating to `unmountDisk force`.
        let mut unmount_err = None;
        for attempt in 0..3 {
            let args: &[&str] = if attempt < 2 {
                &["unmountDisk", &block_dev_path]
            } else {
                &["unmountDisk", "force", &block_dev_path]
            };
            match run_macos_cmd("/usr/sbin/diskutil", args) {
                Ok(_) => {
                    unmount_err = None;
                    break;
                }
                Err(e) => {
                    unmount_err = Some(e);
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(300));
                    }
                }
            }
        }
        if let Some(e) = unmount_err {
            return Err(e);
        }

        let open_excl = |p: &str| -> std::io::Result<std::fs::File> {
            let c_p = CString::new(p.as_bytes()).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid device path")
            })?;
            let fd = unsafe {
                libc::open(
                    c_p.as_ptr(),
                    libc::O_RDWR | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                )
            };
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let file = unsafe { std::fs::File::from_raw_fd(fd) };
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            if unsafe { libc::fstat(fd, &mut st) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let fmt = st.st_mode & libc::S_IFMT;
            if fmt != libc::S_IFCHR && fmt != libc::S_IFBLK {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "opened macOS raw disk descriptor is neither a character nor block device",
                ));
            }
            Ok(file)
        };

        let file = match open_excl(&raw_char_path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => open_excl(&block_dev_path)?,
            Err(e) => return Err(PlatformError::Io(e)),
        };

        // Post-O_EXCL TOCTOU re-verification: query real block size & total size directly from
        // the opened fd via Darwin `DKIOCGETBLOCKSIZE` / `DKIOCGETBLOCKCOUNT`, and confirm live
        // plist invariants still match.
        {
            use std::os::fd::AsRawFd;
            const DKIOCGETBLOCKSIZE: libc::c_ulong = 0x4004_6418;
            const DKIOCGETBLOCKCOUNT: libc::c_ulong = 0x4008_6419;
            let mut fd_blk_size: u32 = 0;
            let mut fd_blk_count: u64 = 0;
            if unsafe { libc::ioctl(file.as_raw_fd(), DKIOCGETBLOCKSIZE, &raw mut fd_blk_size) }
                == 0
                && unsafe {
                    libc::ioctl(file.as_raw_fd(), DKIOCGETBLOCKCOUNT, &raw mut fd_blk_count)
                } == 0
                && fd_blk_size > 0
                && fd_blk_count > 0
            {
                crate::mapping::ensure_512b_logical_sector(&block_dev_path, fd_blk_size as usize)?;
                let fd_total = u64::from(fd_blk_size).saturating_mul(fd_blk_count);
                if pinned_size > 0 && fd_total != pinned_size {
                    return Err(PlatformError::UnsafeDisk {
                        disk_id: block_dev_path.clone(),
                        reason: format!(
                            "opened macOS raw fd size changed ({pinned_size} -> {fd_total} bytes)"
                        ),
                    });
                }
            }
        }

        let (post_disks, post_infos) = Self::probe_live_usb_disks(allow_fixed_usb)?;
        let post_found = post_disks
            .iter()
            .find(|d| d.disk_id == block_dev_path)
            .ok_or_else(|| PlatformError::UnsafeDisk {
                disk_id: block_dev_path.clone(),
                reason: "USB drive disappeared or changed identity during O_EXCL open".into(),
            })?;
        check_disk_safety(post_found, allow_fixed_usb)?;
        verify_disk_identity(post_found, Some(pinned_size), pinned_serial)?;

        let dev_block_size = post_infos
            .get(&bsd)
            .and_then(|xml| parse_plist_xml(xml).ok())
            .and_then(|v| {
                v.as_dictionary()
                    .and_then(|d| dict_u64(d, "DeviceBlockSize"))
            })
            .unwrap_or(0) as usize;
        crate::mapping::ensure_512b_logical_sector(&post_found.disk_id, dev_block_size)?;
        let sector_align = crate::mapping::clamp_sector_alignment(dev_block_size);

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

        let (safe_disks, infos) = Self::probe_live_usb_disks(allow_fixed_usb)?;
        let found = safe_disks
            .iter()
            .find(|d| disk_ids_match(&d.disk_id, disk_id))
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;

        check_disk_safety(found, allow_fixed_usb)?;
        verify_disk_identity(found, expected_size, expected_serial)?;

        let bsd = macos_whole_disk_name(&found.disk_id)
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;
        let dev_block_size = infos
            .get(&bsd)
            .and_then(|xml| parse_plist_xml(xml).ok())
            .and_then(|v| {
                v.as_dictionary()
                    .and_then(|d| dict_u64(d, "DeviceBlockSize"))
            })
            .unwrap_or(0) as usize;
        crate::mapping::ensure_512b_logical_sector(&found.disk_id, dev_block_size)?;

        let block_dev_path = format!("/dev/{bsd}");
        let raw_char_path = format!("/dev/r{bsd}");
        let open_ro = |p: &str| -> std::io::Result<std::fs::File> {
            let c_p = CString::new(p.as_bytes()).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid device path")
            })?;
            let fd = unsafe {
                libc::open(
                    c_p.as_ptr(),
                    libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                )
            };
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let file = unsafe { std::fs::File::from_raw_fd(fd) };
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            if unsafe { libc::fstat(fd, &mut st) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let fmt = st.st_mode & libc::S_IFMT;
            if fmt != libc::S_IFCHR && fmt != libc::S_IFBLK {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "opened macOS raw disk descriptor is neither a character nor block device",
                ));
            }
            Ok(file)
        };
        let file = match open_ro(&raw_char_path) {
            Ok(f) => f,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ResourceBusy
                ) || e.raw_os_error() == Some(libc::EBUSY) =>
            {
                open_ro(&block_dev_path)?
            }
            Err(e) => return Err(PlatformError::Io(e)),
        };

        let sector_align = crate::mapping::clamp_sector_alignment(dev_block_size);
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
        let (safe_disks, _) = Self::probe_live_usb_disks(allow_fixed_usb)?;
        let found = safe_disks
            .iter()
            .find(|d| disk_ids_match(&d.disk_id, disk_id))
            .ok_or_else(|| PlatformError::DiskNotFound(disk_id.to_string()))?;

        check_disk_safety(found, allow_fixed_usb)?;
        verify_disk_identity(found, expected_size, expected_serial)?;

        if let Some(bsd) = macos_whole_disk_name(&found.disk_id) {
            let mut mounts: Vec<(PathBuf, u64)> = Self::find_mounted_volumes_for_whole(&bsd)
                .into_iter()
                .filter_map(|mp| {
                    use std::ffi::CString;
                    use std::os::unix::ffi::OsStrExt;
                    let c_path = CString::new(mp.as_os_str().as_bytes()).ok()?;
                    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
                    if unsafe { libc::statvfs(c_path.as_ptr(), &mut st) } != 0 {
                        return None;
                    }
                    let frsize = if st.f_frsize > 0 {
                        st.f_frsize as u64
                    } else {
                        st.f_bsize as u64
                    };
                    let free = (st.f_bavail as u64).saturating_mul(frsize);
                    (free >= 8 * 1024 * 1024).then_some((mp, free))
                })
                .collect();
            mounts.sort_by_key(|(_, free)| std::cmp::Reverse(*free));
            for (mp, _) in mounts {
                if let Ok(rep) =
                    benchmark_4k_in_mounted_dir(&mp, found, DEFAULT_TOGO_BENCHMARK_BUDGET)
                {
                    return Ok(rep);
                }
            }
        }
        Ok(hardware_bus_togo_report(found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_DISKUTIL_LIST_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>AllDisksAndPartitions</key>
    <array>
        <dict>
            <key>DeviceIdentifier</key>
            <string>disk0</string>
            <key>Partitions</key>
            <array>
                <dict><key>DeviceIdentifier</key><string>disk0s1</string></dict>
                <dict><key>DeviceIdentifier</key><string>disk0s2</string></dict>
            </array>
        </dict>
        <dict>
            <key>APFSPhysicalStores</key>
            <array>
                <dict><key>DeviceIdentifier</key><string>disk0s2</string></dict>
            </array>
            <key>DeviceIdentifier</key>
            <string>disk3</string>
        </dict>
        <dict><key>DeviceIdentifier</key><string>disk4</string></dict>
        <dict><key>DeviceIdentifier</key><string>disk5</string></dict>
        <dict><key>DeviceIdentifier</key><string>disk6</string></dict>
        <dict><key>DeviceIdentifier</key><string>disk7</string></dict>
    </array>
    <key>WholeDisks</key>
    <array>
        <string>disk0</string>
        <string>disk3</string>
        <string>disk4</string>
        <string>disk5</string>
        <string>disk6</string>
        <string>disk7</string>
    </array>
</dict>
</plist>"#;

    const SAMPLE_ROOT_INFO_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>DeviceIdentifier</key>
    <string>disk3s1s1</string>
    <key>ParentWholeDisk</key>
    <string>disk3</string>
    <key>MountPoint</key>
    <string>/</string>
</dict>
</plist>"#;

    #[test]
    fn apple_silicon_apfs_boot_protection_and_usb_thunderbolt_filtering() {
        let mut per_disk = BTreeMap::new();
        per_disk.insert(
            "disk0".into(),
            r#"<plist version="1.0"><dict>
                <key>DeviceIdentifier</key><string>disk0</string>
                <key>WholeDisk</key><true/>
                <key>Internal</key><true/>
                <key>VirtualOrPhysical</key><string>Physical</string>
                <key>BusProtocol</key><string>Apple Fabric</string>
                <key>RemovableMedia</key><false/>
                <key>TotalSize</key><integer>1000204886016</integer>
            </dict></plist>"#
                .into(),
        );
        per_disk.insert(
            "disk3".into(),
            r#"<plist version="1.0"><dict>
                <key>DeviceIdentifier</key><string>disk3</string>
                <key>WholeDisk</key><true/>
                <key>Internal</key><true/>
                <key>VirtualOrPhysical</key><string>Virtual</string>
                <key>BusProtocol</key><string>Apple Fabric</string>
                <key>TotalSize</key><integer>994662584320</integer>
            </dict></plist>"#
                .into(),
        );
        per_disk.insert(
            "disk4".into(),
            r#"<plist version="1.0"><dict>
                <key>DeviceIdentifier</key><string>disk4</string>
                <key>WholeDisk</key><true/>
                <key>Internal</key><false/>
                <key>VirtualOrPhysical</key><string>Virtual</string>
                <key>BusProtocol</key><string>Disk Image</string>
                <key>RemovableMedia</key><true/>
                <key>TotalSize</key><integer>17179869184</integer>
            </dict></plist>"#
                .into(),
        );
        per_disk.insert(
            "disk5".into(),
            r#"<plist version="1.0"><dict>
                <key>DeviceIdentifier</key><string>disk5</string>
                <key>WholeDisk</key><true/>
                <key>Internal</key><false/>
                <key>VirtualOrPhysical</key><string>Physical</string>
                <key>BusProtocol</key><string>USB</string>
                <key>RemovableMedia</key><true/>
                <key>WritableMedia</key><true/>
                <key>MediaName</key><string>Kingston &amp; Co DataTraveler</string>
                <key>TotalSize</key><integer>64000000000</integer>
            </dict></plist>"#
                .into(),
        );
        per_disk.insert(
            "disk6".into(),
            r#"<plist version="1.0"><dict>
                <key>DeviceIdentifier</key><string>disk6</string>
                <key>WholeDisk</key><true/>
                <key>Internal</key><false/>
                <key>VirtualOrPhysical</key><string>Physical</string>
                <key>BusProtocol</key><string>USB</string>
                <key>RemovableMedia</key><false/>
                <key>WritableMedia</key><true/>
                <key>MediaName</key><string>Crucial X9 Pro</string>
                <key>TotalSize</key><integer>1000204886016</integer>
            </dict></plist>"#
                .into(),
        );
        per_disk.insert(
            "disk7".into(),
            r#"<plist version="1.0"><dict>
                <key>DeviceIdentifier</key><string>disk7</string>
                <key>WholeDisk</key><true/>
                <key>Internal</key><false/>
                <key>VirtualOrPhysical</key><string>Physical</string>
                <key>BusProtocol</key><string>Thunderbolt</string>
                <key>RemovableMedia</key><false/>
                <key>WritableMedia</key><true/>
                <key>MediaName</key><string>Acasis USB4 NVMe SSD</string>
                <key>TotalSize</key><integer>2000000000000</integer>
            </dict></plist>"#
                .into(),
        );

        let spusb_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <plist version="1.0"><array><dict>
            <key>_items</key>
            <array>
                <dict>
                    <key>_name</key><string>DataTraveler 3.0</string>
                    <key>serial_num</key><string>KT-64G-001122</string>
                    <key>Media</key>
                    <array><dict><key>bsd_name</key><string>disk5</string></dict></array>
                </dict>
            </array>
        </dict></array></plist>"#;
        let serials = parse_spusb_serial_map(spusb_xml);
        assert_eq!(
            serials.get("disk5").map(String::as_str),
            Some("KT-64G-001122")
        );

        let removable = evaluate_macos_disks_from_plists(
            SAMPLE_DISKUTIL_LIST_PLIST,
            SAMPLE_ROOT_INFO_PLIST,
            None,
            &per_disk,
            &serials,
            false,
        )
        .unwrap();
        assert_eq!(removable.len(), 1);
        assert_eq!(removable[0].disk_id, "/dev/disk5");
        assert_eq!(removable[0].model, "Kingston & Co DataTraveler");

        let with_fixed = evaluate_macos_disks_from_plists(
            SAMPLE_DISKUTIL_LIST_PLIST,
            SAMPLE_ROOT_INFO_PLIST,
            None,
            &per_disk,
            &serials,
            true,
        )
        .unwrap();
        let ids: Vec<&str> = with_fixed.iter().map(|d| d.disk_id.as_str()).collect();
        assert_eq!(ids, ["/dev/disk5", "/dev/disk6", "/dev/disk7"]);
        assert_eq!(with_fixed[0].is_ssd_like, None);
        assert_eq!(with_fixed[1].is_ssd_like, Some(true));
        assert_eq!(with_fixed[2].bus, StorageBus::Thunderbolt);
        assert_eq!(with_fixed[2].is_ssd_like, Some(true));

        // External fixed USB HDD lacking `<key>SolidState</key>` must report `is_ssd_like == None`
        // (never `Some(true)` just because `RemovableMedia` is false).
        let mut with_hdd_map = per_disk.clone();
        with_hdd_map.insert(
            "disk6".into(),
            r#"<plist version="1.0"><dict>
                <key>DeviceIdentifier</key><string>disk6</string>
                <key>WholeDisk</key><true/>
                <key>Internal</key><false/>
                <key>VirtualOrPhysical</key><string>Physical</string>
                <key>BusProtocol</key><string>USB</string>
                <key>RemovableMedia</key><false/>
                <key>WritableMedia</key><true/>
                <key>MediaName</key><string>WD My Passport 2626</string>
                <key>TotalSize</key><integer>2000000000000</integer>
            </dict></plist>"#
                .into(),
        );
        let hdd_disks = evaluate_macos_disks_from_plists(
            SAMPLE_DISKUTIL_LIST_PLIST,
            SAMPLE_ROOT_INFO_PLIST,
            None,
            &with_hdd_map,
            &serials,
            true,
        )
        .unwrap();
        let disk6_hdd = hdd_disks
            .iter()
            .find(|d| d.disk_id == "/dev/disk6")
            .unwrap();
        assert_eq!(
            disk6_hdd.is_ssd_like, None,
            "fixed external USB HDD without SolidState plist flag must not bypass To-Go 4K benchmark"
        );

        let mut missing_phys = per_disk.clone();
        missing_phys.remove("disk0");
        let err = evaluate_macos_disks_from_plists(
            SAMPLE_DISKUTIL_LIST_PLIST,
            SAMPLE_ROOT_INFO_PLIST,
            None,
            &missing_phys,
            &serials,
            true,
        )
        .unwrap_err();
        assert!(matches!(err, PlatformError::UnsafeDisk { .. }), "{err:?}");
    }
}
