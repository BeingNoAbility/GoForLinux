//! Native macOS physical USB disk discovery, APFS `APFSPhysicalStores` Fail-Closed boot-disk
//! protection, `diskutil unmountDisk` + `/dev/rdiskN` raw block streaming, and pure-Rust
//! full-capacity USB restoration.
//!
//! Safety invariants enforced on macOS:
//! 1. The root volume (`/`) and `/System/Volumes/Data` are traced through both `ParentWholeDisk`
//!    and `APFSPhysicalStores` (`disk3s1s1` -> synthesized APFS container `disk3` -> physical
//!    store `disk0s2` -> physical internal NVMe `disk0`), covering Apple Silicon, Intel APFS,
//!    and multi-drive Fusion containers.
//! 2. **Fail Closed**: if `diskutil info -plist /` cannot be parsed or fails to yield at least
//!    one non-virtual physical backing whole disk, USB enumeration, raw opening, and restoration
//!    immediately abort with [`PlatformError::UnsafeDisk`].
//! 3. Only whole disks with `WholeDisk == true`, `Internal == false`, `BusProtocol == "USB"`,
//!    `VirtualOrPhysical != "Virtual"`, and `TotalSize >= 4 GiB` are ever eligible (rejecting
//!    Apple internal SSDs, `.dmg` disk images, synthesized APFS containers, and Thunderbolt/PCIe
//!    enclosures).
//! 4. Hardware USB serial numbers are cross-referenced from `system_profiler SPUSBDataType -xml`
//!    (`bsd_name -> serial_num`) and re-verified after `diskutil unmountDisk` before opening
//!    `/dev/rdiskN` with `O_RDWR | O_EXCL | O_CLOEXEC`.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::collections::{BTreeMap, BTreeSet};

use crate::{PhysicalDisk, PlatformError, StorageBus, filter_safe_usb_disks};

#[cfg(target_os = "macos")]
use crate::{
    DEFAULT_TOGO_BENCHMARK_BUDGET, DiskService, FormattedUsb, MountedVentoyVolume, RawUsbDevice,
    RestoredUsb, UsbSpeedBenchmarkReport, benchmark_4k_random_writes_on_device, check_disk_safety,
    disk_ids_match, verify_disk_identity,
};
#[cfg(target_os = "macos")]
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum PlistValue {
    Dict(BTreeMap<String, PlistValue>),
    Array(Vec<PlistValue>),
    String(String),
    Integer(i64),
    Bool(bool),
    Real(f64),
    Data(String),
}

impl PlistValue {
    pub fn as_dict(&self) -> Option<&BTreeMap<String, PlistValue>> {
        match self {
            Self::Dict(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[PlistValue]> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Integer(n) => u64::try_from(*n).ok(),
            _ => None,
        }
    }
}

fn unescape_xml_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx + 1..];
        if let Some(semi_idx) = after_amp.find(';') {
            let entity = &after_amp[..semi_idx];
            match entity {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    if let Ok(code) = u32::from_str_radix(&entity[2..], 16)
                        && let Some(ch) = char::from_u32(code)
                    {
                        out.push(ch);
                    }
                }
                _ if entity.starts_with('#') => {
                    if let Ok(code) = entity[1..].parse::<u32>()
                        && let Some(ch) = char::from_u32(code)
                    {
                        out.push(ch);
                    }
                }
                _ => {
                    out.push('&');
                    out.push_str(entity);
                    out.push(';');
                }
            }
            rest = &after_amp[semi_idx + 1..];
        } else {
            out.push('&');
            rest = after_amp;
        }
    }
    out.push_str(rest);
    out
}

#[derive(Debug, Clone, Copy)]
enum XmlToken<'a> {
    Open(&'a str),
    Close(&'a str),
    SelfClosing(&'a str),
    Text(&'a str),
}

fn tokenize_plist_xml(xml: &str) -> Result<Vec<XmlToken<'_>>, String> {
    let mut tokens = Vec::new();
    let bytes = xml.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if xml[i..].starts_with("<!--") {
                let end = xml[i + 4..]
                    .find("-->")
                    .ok_or_else(|| "unterminated XML comment in plist".to_string())?;
                i += 4 + end + 3;
                continue;
            }
            if xml[i..].starts_with("<![CDATA[") {
                let end = xml[i + 9..]
                    .find("]]>")
                    .ok_or_else(|| "unterminated CDATA in plist".to_string())?;
                tokens.push(XmlToken::Text(&xml[i + 9..i + 9 + end]));
                i += 9 + end + 3;
                continue;
            }
            if xml[i..].starts_with("<?") {
                let end = xml[i + 2..]
                    .find("?>")
                    .ok_or_else(|| "unterminated XML processing instruction".to_string())?;
                i += 2 + end + 2;
                continue;
            }
            if xml[i..].starts_with("<!") {
                let end = xml[i + 2..]
                    .find('>')
                    .ok_or_else(|| "unterminated XML declaration".to_string())?;
                i += 2 + end + 1;
                continue;
            }
            let close_angle = xml[i + 1..]
                .find('>')
                .ok_or_else(|| "unterminated XML tag in plist".to_string())?;
            let inside = xml[i + 1..i + 1 + close_angle].trim();
            i += 1 + close_angle + 1;
            if let Some(tag) = inside.strip_prefix('/') {
                tokens.push(XmlToken::Close(tag.trim()));
            } else if let Some(raw_tag) = inside.strip_suffix('/') {
                let tag_name = raw_tag.split_whitespace().next().unwrap_or("");
                tokens.push(XmlToken::SelfClosing(tag_name));
            } else {
                let tag_name = inside.split_whitespace().next().unwrap_or("");
                tokens.push(XmlToken::Open(tag_name));
            }
        } else {
            let next_lt = xml[i..].find('<').unwrap_or(xml.len() - i);
            let txt = &xml[i..i + next_lt];
            if !txt.is_empty() {
                tokens.push(XmlToken::Text(txt));
            }
            i += next_lt;
        }
    }
    Ok(tokens)
}

fn read_text_until_close<'a>(
    tokens: &[XmlToken<'a>],
    pos: &mut usize,
    expected_tag: &str,
) -> Result<String, String> {
    let mut raw = String::new();
    while *pos < tokens.len() {
        match tokens[*pos] {
            XmlToken::Text(t) => {
                raw.push_str(t);
                *pos += 1;
            }
            XmlToken::Close(tag) if tag == expected_tag => {
                *pos += 1;
                return Ok(unescape_xml_entities(&raw));
            }
            _ => {
                return Err(format!("unexpected XML token inside <{expected_tag}>"));
            }
        }
    }
    Err(format!("unclosed <{expected_tag}> element in plist"))
}

fn skip_whitespace_text(tokens: &[XmlToken<'_>], pos: &mut usize) {
    while let Some(XmlToken::Text(t)) = tokens.get(*pos) {
        if t.trim().is_empty() {
            *pos += 1;
        } else {
            break;
        }
    }
}

fn parse_plist_node(
    tokens: &[XmlToken<'_>],
    pos: &mut usize,
    depth: usize,
) -> Result<PlistValue, String> {
    if depth > 64 {
        return Err("plist nesting depth exceeded 64".into());
    }
    skip_whitespace_text(tokens, pos);
    let tok = tokens
        .get(*pos)
        .ok_or_else(|| "unexpected EOF while parsing plist value".to_string())?;
    *pos += 1;

    match *tok {
        XmlToken::SelfClosing("true") => Ok(PlistValue::Bool(true)),
        XmlToken::SelfClosing("false") => Ok(PlistValue::Bool(false)),
        XmlToken::SelfClosing("string" | "date") => Ok(PlistValue::String(String::new())),
        XmlToken::SelfClosing("data") => Ok(PlistValue::Data(String::new())),
        XmlToken::SelfClosing("dict") => Ok(PlistValue::Dict(BTreeMap::new())),
        XmlToken::SelfClosing("array") => Ok(PlistValue::Array(Vec::new())),
        XmlToken::Open("true") => {
            let _ = read_text_until_close(tokens, pos, "true")?;
            Ok(PlistValue::Bool(true))
        }
        XmlToken::Open("false") => {
            let _ = read_text_until_close(tokens, pos, "false")?;
            Ok(PlistValue::Bool(false))
        }
        XmlToken::Open(tag @ ("string" | "date")) => {
            Ok(PlistValue::String(read_text_until_close(tokens, pos, tag)?))
        }
        XmlToken::Open("data") => Ok(PlistValue::Data(
            read_text_until_close(tokens, pos, "data")?
                .trim()
                .to_string(),
        )),
        XmlToken::Open("integer") => {
            let s = read_text_until_close(tokens, pos, "integer")?;
            let val = s
                .trim()
                .parse::<i64>()
                .map_err(|e| format!("invalid plist <integer> `{s}`: {e}"))?;
            Ok(PlistValue::Integer(val))
        }
        XmlToken::Open("real") => {
            let s = read_text_until_close(tokens, pos, "real")?;
            let val = s
                .trim()
                .parse::<f64>()
                .map_err(|e| format!("invalid plist <real> `{s}`: {e}"))?;
            Ok(PlistValue::Real(val))
        }
        XmlToken::Open("array") => {
            let mut items = Vec::new();
            loop {
                skip_whitespace_text(tokens, pos);
                if let Some(XmlToken::Close("array")) = tokens.get(*pos) {
                    *pos += 1;
                    return Ok(PlistValue::Array(items));
                }
                items.push(parse_plist_node(tokens, pos, depth + 1)?);
            }
        }
        XmlToken::Open("dict") => {
            let mut map = BTreeMap::new();
            loop {
                skip_whitespace_text(tokens, pos);
                match tokens.get(*pos) {
                    Some(XmlToken::Close("dict")) => {
                        *pos += 1;
                        return Ok(PlistValue::Dict(map));
                    }
                    Some(XmlToken::Open("key")) => {
                        *pos += 1;
                        let key = read_text_until_close(tokens, pos, "key")?;
                        let val = parse_plist_node(tokens, pos, depth + 1)?;
                        map.insert(key, val);
                    }
                    Some(XmlToken::SelfClosing("key")) => {
                        *pos += 1;
                        let val = parse_plist_node(tokens, pos, depth + 1)?;
                        map.insert(String::new(), val);
                    }
                    other => {
                        return Err(format!("expected <key> or </dict> in plist, got {other:?}"));
                    }
                }
            }
        }
        other => Err(format!("unexpected plist XML token {other:?}")),
    }
}

/// Parse an Apple XML Property List (`diskutil -plist` / `system_profiler -xml`) into a [`PlistValue`].
pub fn parse_plist_xml(xml: &str) -> Result<PlistValue, String> {
    let tokens = tokenize_plist_xml(xml)?;
    let mut pos = 0usize;
    skip_whitespace_text(&tokens, &mut pos);
    if let Some(XmlToken::Open("plist")) = tokens.get(pos) {
        pos += 1;
        let val = parse_plist_node(&tokens, &mut pos, 0)?;
        skip_whitespace_text(&tokens, &mut pos);
        if let Some(XmlToken::Close("plist")) = tokens.get(pos) {
            return Ok(val);
        }
        return Err("missing closing </plist> tag".into());
    }
    parse_plist_node(&tokens, &mut pos, 0)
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
        PlistValue::Dict(dict) => {
            let cur_serial = dict
                .get("serial_num")
                .and_then(PlistValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(inherited_serial);

            if let Some(ser) = cur_serial
                && let Some(bsd) = dict.get("bsd_name").and_then(PlistValue::as_str)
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
    list_dict: &BTreeMap<String, PlistValue>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if let Some(all_entries) = list_dict
        .get("AllDisksAndPartitions")
        .and_then(PlistValue::as_array)
    {
        for entry in all_entries {
            let Some(d) = entry.as_dict() else {
                continue;
            };
            let Some(dev_id) = d.get("DeviceIdentifier").and_then(PlistValue::as_str) else {
                continue;
            };
            let Some(container_whole) = macos_whole_disk_name(dev_id) else {
                continue;
            };
            if let Some(stores) = d.get("APFSPhysicalStores").and_then(PlistValue::as_array) {
                for store in stores {
                    if let Some(sd) = store.as_dict()
                        && let Some(store_dev) = sd
                            .get("DeviceIdentifier")
                            .or_else(|| sd.get("APFSPhysicalStore"))
                            .and_then(PlistValue::as_str)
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

    if let Some(containers) = list_dict.get("Containers").and_then(PlistValue::as_array) {
        for c in containers {
            let Some(d) = c.as_dict() else {
                continue;
            };
            let Some(cref) = d.get("ContainerReference").and_then(PlistValue::as_str) else {
                continue;
            };
            let Some(container_whole) = macos_whole_disk_name(cref) else {
                continue;
            };
            if let Some(stores) = d.get("PhysicalStores").and_then(PlistValue::as_array) {
                for store in stores {
                    if let Some(sd) = store.as_dict()
                        && let Some(store_dev) =
                            sd.get("DeviceIdentifier").and_then(PlistValue::as_str)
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
    vol_info: &BTreeMap<String, PlistValue>,
    apfs_map: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for key in ["DeviceIdentifier", "ParentWholeDisk"] {
        if let Some(id) = vol_info.get(key).and_then(PlistValue::as_str)
            && let Some(whole) = macos_whole_disk_name(id)
        {
            if let Some(phys_stores) = apfs_map.get(&whole) {
                out.extend(phys_stores.iter().cloned());
            }
            out.insert(whole);
        }
    }
    if let Some(stores) = vol_info
        .get("APFSPhysicalStores")
        .and_then(PlistValue::as_array)
    {
        for s in stores {
            if let Some(sd) = s.as_dict()
                && let Some(store_dev) = sd
                    .get("APFSPhysicalStore")
                    .or_else(|| sd.get("DeviceIdentifier"))
                    .and_then(PlistValue::as_str)
                && let Some(phys_whole) = macos_whole_disk_name(store_dev)
            {
                out.insert(phys_whole);
            }
        }
    }
    out
}

/// Evaluate safe external USB disks from parsed `diskutil list -plist`, `diskutil info -plist /`,
/// optional `diskutil info -plist /System/Volumes/Data`, and per-whole-disk `diskutil info -plist`
/// outputs — failing closed if the physical disk backing `/` cannot be verified.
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
    let list_dict = list_val.as_dict().ok_or_else(|| PlatformError::Command {
        cmd: "diskutil list -plist",
        detail: "top-level plist value is not a <dict>".into(),
    })?;

    let root_val =
        parse_plist_xml(root_info_plist_xml).map_err(|detail| PlatformError::UnsafeDisk {
            disk_id: "/".into(),
            reason: format!("cannot parse `diskutil info -plist /`: {detail}; failing closed"),
        })?;
    let root_dict = root_val
        .as_dict()
        .ok_or_else(|| PlatformError::UnsafeDisk {
            disk_id: "/".into(),
            reason: "`diskutil info -plist /` did not return a <dict>; failing closed".into(),
        })?;

    let apfs_map = build_apfs_container_physical_store_map(list_dict);
    let mut protected_whole_disks =
        collect_backing_whole_disks_for_volume_info(root_dict, &apfs_map);

    if let Some(data_xml) = data_vol_info_plist_xml
        && let Ok(PlistValue::Dict(data_dict)) = parse_plist_xml(data_xml)
    {
        protected_whole_disks.extend(collect_backing_whole_disks_for_volume_info(
            &data_dict, &apfs_map,
        ));
    }

    let mut parsed_disk_dicts: BTreeMap<String, BTreeMap<String, PlistValue>> = BTreeMap::new();
    for (bsd, xml) in whole_disk_infos {
        if let Ok(PlistValue::Dict(d)) = parse_plist_xml(xml) {
            if let Some(stores) = d.get("APFSPhysicalStores").and_then(PlistValue::as_array)
                && protected_whole_disks.contains(bsd)
            {
                for s in stores {
                    if let Some(sd) = s.as_dict()
                        && let Some(store_dev) = sd
                            .get("APFSPhysicalStore")
                            .or_else(|| sd.get("DeviceIdentifier"))
                            .and_then(PlistValue::as_str)
                        && let Some(phys_whole) = macos_whole_disk_name(store_dev)
                    {
                        protected_whole_disks.insert(phys_whole);
                    }
                }
            }
            parsed_disk_dicts.insert(bsd.clone(), d);
        }
    }

    // Fail-Closed verification: at least one protected boot disk MUST resolve to a non-virtual
    // physical whole disk in `parsed_disk_dicts`!
    let has_physical_boot_backing = protected_whole_disks.iter().any(|bsd| {
        parsed_disk_dicts.get(bsd).is_some_and(|d| {
            let vop = d
                .get("VirtualOrPhysical")
                .and_then(PlistValue::as_str)
                .unwrap_or("Physical");
            !vop.eq_ignore_ascii_case("Virtual")
        })
    });
    if !has_physical_boot_backing {
        return Err(PlatformError::UnsafeDisk {
            disk_id: "/".into(),
            reason: "cannot verify physical whole disk backing macOS boot volume `/`; failing closed to protect internal storage".into(),
        });
    }

    let whole_names: Vec<String> = list_dict
        .get("WholeDisks")
        .and_then(PlistValue::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(PlistValue::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_else(|| parsed_disk_dicts.keys().cloned().collect());

    let mut candidates = Vec::new();
    for bsd in whole_names {
        let Some(disk_num) = parse_macos_whole_disk_number(&bsd) else {
            continue;
        };
        let Some(info) = parsed_disk_dicts.get(&bsd) else {
            continue;
        };

        if info.get("WholeDisk").and_then(PlistValue::as_bool) != Some(true) {
            continue;
        }
        let vop = info
            .get("VirtualOrPhysical")
            .and_then(PlistValue::as_str)
            .unwrap_or("");
        if vop.eq_ignore_ascii_case("Virtual") {
            continue;
        }
        let is_internal = info
            .get("Internal")
            .and_then(PlistValue::as_bool)
            .unwrap_or(true); // Fail closed (treat unknown as internal)!
        let is_system_disk = is_internal || protected_whole_disks.contains(&bsd);

        let bus_proto = info
            .get("BusProtocol")
            .and_then(PlistValue::as_str)
            .unwrap_or("");
        let bus = if bus_proto.eq_ignore_ascii_case("USB") {
            StorageBus::Usb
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

        let size_bytes = info
            .get("TotalSize")
            .or_else(|| info.get("Size"))
            .and_then(PlistValue::as_u64)
            .unwrap_or(0);
        if size_bytes == 0 {
            continue;
        }

        if info
            .get("WritableMedia")
            .or_else(|| info.get("Writable"))
            .and_then(PlistValue::as_bool)
            == Some(false)
        {
            continue;
        }

        let removable = info
            .get("RemovableMedia")
            .or_else(|| info.get("Removable"))
            .and_then(PlistValue::as_bool)
            .unwrap_or(false);

        let model = info
            .get("MediaName")
            .or_else(|| info.get("IORegistryEntryName"))
            .and_then(PlistValue::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("USB Drive")
            .to_string();

        let serial = serial_map.get(&bsd).cloned();
        let model_up = model.to_ascii_uppercase();
        let is_ssd_like = info
            .get("SolidState")
            .and_then(PlistValue::as_bool)
            .or_else(|| Some(!removable || model_up.contains("SSD") || model_up.contains("NVME")));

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
            .as_dict()
            .and_then(|d| d.get("WholeDisks"))
            .and_then(PlistValue::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(PlistValue::as_str)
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
            let Ok(PlistValue::Dict(vol_dict)) = parse_plist_xml(&vol_xml) else {
                continue;
            };
            let parent_whole = vol_dict
                .get("ParentWholeDisk")
                .or_else(|| vol_dict.get("DeviceIdentifier"))
                .and_then(PlistValue::as_str)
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

    fn format_usb_verified(
        &self,
        disk_id: &str,
        label: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<FormattedUsb, PlatformError> {
        let mut raw =
            self.open_raw_usb_verified(disk_id, allow_fixed_usb, expected_size, expected_serial)?;
        let capped = raw.size_bytes.min(gfl_usb::MAX_RESTORE_FAT32_BYTES);
        let report = gfl_usb::restore_usb_device(&mut raw.file, capped, raw.sector_align, label)
            .map_err(|e| PlatformError::Command {
                cmd: "restore_usb_device(fat32)",
                detail: e.to_string(),
            })?;
        let canonical_id = raw.disk_id.clone();
        raw.finish()?;
        let _ = run_macos_cmd("/usr/sbin/diskutil", &["mountDisk", &canonical_id]);
        Ok(FormattedUsb {
            disk_id: canonical_id.clone(),
            mount_root: PathBuf::from(format!("{canonical_id}s1")),
            volume_label: report.volume_label,
            partition_size_bytes: report.partition_bytes,
        })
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
                v.as_dict()
                    .and_then(|d| d.get("DeviceBlockSize"))
                    .and_then(PlistValue::as_u64)
            })
            .unwrap_or(512) as usize;
        crate::mapping::ensure_512b_logical_sector(&found.disk_id, pre_block_size)?;
        let block_dev_path = format!("/dev/{bsd}");
        let raw_char_path = format!("/dev/r{bsd}");

        run_macos_cmd("/usr/sbin/diskutil", &["unmountDisk", &block_dev_path])?;

        // Re-probe immediately after `unmountDisk` to prevent TOCTOU device shifts!
        let (post_disks, post_infos) = Self::probe_live_usb_disks(allow_fixed_usb)?;
        let post_found = post_disks
            .iter()
            .find(|d| d.disk_id == block_dev_path)
            .ok_or_else(|| PlatformError::UnsafeDisk {
                disk_id: block_dev_path.clone(),
                reason: "USB drive disappeared or changed identity during unmountDisk".into(),
            })?;
        check_disk_safety(post_found, allow_fixed_usb)?;
        verify_disk_identity(post_found, Some(pinned_size), pinned_serial)?;

        let dev_block_size = post_infos
            .get(&bsd)
            .and_then(|xml| parse_plist_xml(xml).ok())
            .and_then(|v| {
                v.as_dict()
                    .and_then(|d| d.get("DeviceBlockSize"))
                    .and_then(PlistValue::as_u64)
            })
            .unwrap_or(512) as usize;
        crate::mapping::ensure_512b_logical_sector(&post_found.disk_id, dev_block_size)?;
        let sector_align = dev_block_size.max(4096).next_power_of_two();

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

        Ok(RawUsbDevice::new_unix(
            post_found.disk_id.clone(),
            post_found.disk_number,
            post_found.size_bytes,
            sector_align,
            file,
            true,
        ))
    }

    fn restore_usb_full_capacity(
        &self,
        disk_id: &str,
        label: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<RestoredUsb, PlatformError> {
        let mut raw =
            self.open_raw_usb_verified(disk_id, allow_fixed_usb, expected_size, expected_serial)?;
        let report =
            gfl_usb::restore_usb_device(&mut raw.file, raw.size_bytes, raw.sector_align, label)
                .map_err(|e| PlatformError::Command {
                    cmd: "restore_usb_device",
                    detail: e.to_string(),
                })?;
        let canonical_id = raw.disk_id.clone();
        raw.finish()?;
        let _ = run_macos_cmd("/usr/sbin/diskutil", &["mountDisk", &canonical_id]);

        let part_id = format!("{canonical_id}s1");
        let mount_root = run_macos_cmd("/usr/sbin/diskutil", &["info", "-plist", &part_id])
            .ok()
            .and_then(|xml| parse_plist_xml(&xml).ok())
            .and_then(|v| {
                v.as_dict()
                    .and_then(|d| d.get("MountPoint"))
                    .and_then(PlistValue::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(|| PathBuf::from(&part_id));

        Ok(RestoredUsb {
            disk_id: canonical_id,
            mount_root,
            filesystem: report.filesystem.to_string(),
            volume_label: report.volume_label,
            size_bytes: report.partition_bytes,
        })
    }

    fn benchmark_usb_for_togo(
        &self,
        disk_id: &str,
        allow_fixed_usb: bool,
        expected_size: Option<u64>,
        expected_serial: Option<&str>,
    ) -> Result<UsbSpeedBenchmarkReport, PlatformError> {
        use std::os::fd::AsRawFd;

        let is_ssd_candidate = self
            .list_usb_disks(allow_fixed_usb)
            .ok()
            .and_then(|list| {
                list.into_iter()
                    .find(|d| disk_ids_match(&d.disk_id, disk_id))
                    .map(|d| d.is_ssd_like.unwrap_or(!d.removable))
            })
            .unwrap_or(false);

        let mut raw =
            self.open_raw_usb_verified(disk_id, allow_fixed_usb, expected_size, expected_serial)?;
        unsafe {
            let _ = libc::fcntl(raw.file.as_raw_fd(), libc::F_NOCACHE, 1);
        }
        let canonical_id = raw.disk_id.clone();
        let size_bytes = raw.size_bytes;
        let res = benchmark_4k_random_writes_on_device(
            &mut raw.file,
            size_bytes,
            DEFAULT_TOGO_BENCHMARK_BUDGET,
            &canonical_id,
            is_ssd_candidate,
            |f| {
                let fd = f.as_raw_fd();
                if unsafe { libc::fcntl(fd, libc::F_FULLFSYNC) } < 0 {
                    f.sync_all()?;
                }
                Ok(())
            },
        );
        drop(raw);
        let _ = run_macos_cmd("/usr/sbin/diskutil", &["mountDisk", &canonical_id]);
        Ok(res?)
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
        <dict>
            <key>DeviceIdentifier</key>
            <string>disk4</string>
        </dict>
        <dict>
            <key>DeviceIdentifier</key>
            <string>disk5</string>
        </dict>
        <dict>
            <key>DeviceIdentifier</key>
            <string>disk6</string>
        </dict>
    </array>
    <key>WholeDisks</key>
    <array>
        <string>disk0</string>
        <string>disk3</string>
        <string>disk4</string>
        <string>disk5</string>
        <string>disk6</string>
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
    fn apple_silicon_apfs_boot_protection_and_usb_bus_filtering() {
        let mut per_disk = BTreeMap::new();
        // disk0: physical Apple Silicon internal NVMe backing APFS container disk3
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
        // disk3: synthesized APFS container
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
        // disk4: mounted `.dmg` virtual disk image — MUST be blocked!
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
        // disk5: 64 GiB Kingston USB flash drive — MUST be accepted!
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
        // disk6: 1 TB external USB SSD (`RemovableMedia = false`) — opt-in via `include_fixed_usb`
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
        assert_eq!(removable[0].disk_number, 5);
        assert_eq!(removable[0].model, "Kingston & Co DataTraveler");
        assert_eq!(removable[0].serial.as_deref(), Some("KT-64G-001122"));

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
        assert_eq!(ids, ["/dev/disk5", "/dev/disk6"]);

        // Fail-Closed check: if `disk0` physical store metadata is missing so APFS `disk3` cannot
        // be traced to any physical disk, `evaluate_macos_disks_from_plists` MUST fail closed!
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
