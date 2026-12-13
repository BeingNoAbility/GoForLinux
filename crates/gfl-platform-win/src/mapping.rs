//! Pure-Rust mapping, hardware classification, and parsing helpers for host data across Windows,
//! Linux, and macOS.
//!
//! Kept platform-independent so every mapping table, XML parser, hardware risk classifier, and
//! DiskPart script generator is covered by unit tests on all platforms.

use gfl_schema::{RegionProfile, WifiConfig, WifiSecurity};

use crate::{
    AdvisoryCode, AdvisorySeverity, DetectedGpu, DetectedWifiAdapter, FirmwareMode, GpuVendor,
    PlatformError, PreflightAdvisory, WifiSupportLevel,
};

/// Maximum FAT32 partition size that Windows `diskpart format fs=fat32 quick` accepts.
/// Leaving 128 MiB of margin below 32 GiB avoids off-by-one sector rounding rejections on
/// 64 GiB / 128 GiB / 256 GiB USB sticks.
pub const WINDOWS_FAT32_CAP_MIB: u64 = 32_000;
const MIB: u64 = 1024 * 1024;

/// Minimum recommended host RAM (`4 GiB`) below which `AdvisoryCode::LowSystemRam` is emitted.
pub const MIN_RECOMMENDED_RAM_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Maximum trusted physical sector alignment (1 MiB) accepted from USB storage bridge descriptors.
pub const MAX_SECTOR_ALIGN_BYTES: usize = 1024 * 1024;

/// Clamp a raw physical/logical sector alignment value reported by a USB bridge descriptor into
/// a safe power of two in `4096..=1_048_576` (`4 KiB..=1 MiB`).
/// Required logical LBA size (`512` bytes) for GoForLinux's pure-Rust GPT, FAT32, and exFAT writers.
pub const REQUIRED_LOGICAL_SECTOR_BYTES: usize = 512;

/// Fail-closed guard rejecting native 4Kn (`logical_sector_bytes != 512`) external enclosures
/// before any raw sector write, restore, or 4K benchmark can corrupt LBA geometry.
pub fn ensure_512b_logical_sector(
    disk_id: &str,
    logical_sector_bytes: usize,
) -> Result<(), PlatformError> {
    let logical = if logical_sector_bytes == 0 {
        REQUIRED_LOGICAL_SECTOR_BYTES
    } else {
        logical_sector_bytes
    };
    if logical != REQUIRED_LOGICAL_SECTOR_BYTES {
        return Err(PlatformError::UnsafeDisk {
            disk_id: disk_id.to_string(),
            reason: format!(
                "drive reports {logical}-byte native logical sectors (4Kn); GoForLinux UEFI GPT/FAT32 images require 512-byte logical sector (512n/512e) USB drives"
            ),
        });
    }
    Ok(())
}

pub fn clamp_sector_alignment(raw_align: usize) -> usize {
    if raw_align == 0 || raw_align > MAX_SECTOR_ALIGN_BYTES {
        4096
    } else {
        raw_align
            .max(4096)
            .next_power_of_two()
            .min(MAX_SECTOR_ALIGN_BYTES)
    }
}

/// Map a Windows BCP-47 locale tag (e.g. `en-US`, `de-DE`, `zh-Hans-CN`, `pt-BR`) to a
/// POSIX UTF-8 locale and inferred [`RegionProfile`].
pub fn windows_locale_to_posix(bcp47: &str) -> (String, RegionProfile) {
    let parts: Vec<&str> = bcp47
        .trim()
        .split(['-', '_'])
        .filter(|p| !p.is_empty())
        .collect();
    let lang = parts.first().copied().unwrap_or("en").to_ascii_lowercase();
    // Script subtags have 4 letters (e.g. `Hans`, `Latn`); region subtags have 2 letters.
    let region = parts
        .iter()
        .skip(1)
        .find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()))
        .map(|p| p.to_ascii_uppercase());

    let (posix, profile) = match (lang.as_str(), region.as_deref()) {
        ("zh", Some("CN")) => ("zh_CN.UTF-8".to_string(), RegionProfile::Cn),
        ("zh", Some("SG")) => ("zh_SG.UTF-8".to_string(), RegionProfile::Global),
        ("zh", Some("TW" | "HK" | "MO")) => ("zh_TW.UTF-8".to_string(), RegionProfile::Global),
        ("zh", _) => {
            let is_hant = parts.iter().any(|p| p.eq_ignore_ascii_case("Hant"));
            if is_hant {
                ("zh_TW.UTF-8".to_string(), RegionProfile::Global)
            } else {
                ("zh_CN.UTF-8".to_string(), RegionProfile::Cn)
            }
        }
        ("ja", _) => ("ja_JP.UTF-8".to_string(), RegionProfile::Jp),
        ("ko", _) => ("ko_KR.UTF-8".to_string(), RegionProfile::Kr),
        (l, Some(r)) if (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_lowercase()) => {
            (format!("{l}_{r}.UTF-8"), RegionProfile::Global)
        }
        ("de", None) => ("de_DE.UTF-8".to_string(), RegionProfile::Global),
        ("fr", None) => ("fr_FR.UTF-8".to_string(), RegionProfile::Global),
        ("es", None) => ("es_ES.UTF-8".to_string(), RegionProfile::Global),
        ("pt", None) => ("pt_BR.UTF-8".to_string(), RegionProfile::Global),
        ("it", None) => ("it_IT.UTF-8".to_string(), RegionProfile::Global),
        ("nl", None) => ("nl_NL.UTF-8".to_string(), RegionProfile::Global),
        ("pl", None) => ("pl_PL.UTF-8".to_string(), RegionProfile::Global),
        ("ru", None) => ("ru_RU.UTF-8".to_string(), RegionProfile::Global),
        _ => ("en_US.UTF-8".to_string(), RegionProfile::Global),
    };
    (posix, profile)
}

/// Map a Windows `TimeZoneKeyName` (CLDR `windowsZones.xml`) to an IANA timezone.
pub fn windows_tz_to_iana(win_tz: &str) -> &'static str {
    match win_tz.trim() {
        // Americas
        "Pacific Standard Time" => "America/Los_Angeles",
        "Mountain Standard Time" => "America/Denver",
        "US Mountain Standard Time" => "America/Phoenix",
        "Central Standard Time" => "America/Chicago",
        "Central Standard Time (Mexico)" => "America/Mexico_City",
        "Eastern Standard Time" => "America/New_York",
        "US Eastern Standard Time" => "America/Indiana/Indianapolis",
        "Atlantic Standard Time" => "America/Halifax",
        "Newfoundland Standard Time" => "America/St_Johns",
        "Alaskan Standard Time" => "America/Anchorage",
        "Hawaiian Standard Time" => "Pacific/Honolulu",
        "SA Pacific Standard Time" => "America/Bogota",
        "E. South America Standard Time" => "America/Sao_Paulo",
        "Argentina Standard Time" => "America/Buenos_Aires",
        "Pacific SA Standard Time" => "America/Santiago",
        // Europe & UK
        "GMT Standard Time" => "Europe/London",
        "Greenwich Standard Time" => "Atlantic/Reykjavik",
        "W. Europe Standard Time" => "Europe/Berlin",
        "Romance Standard Time" => "Europe/Paris",
        "Central Europe Standard Time" => "Europe/Budapest",
        "Central European Standard Time" => "Europe/Warsaw",
        "FLE Standard Time" => "Europe/Kyiv",
        "GTB Standard Time" => "Europe/Bucharest",
        "E. Europe Standard Time" => "Europe/Chisinau",
        "Turkey Standard Time" => "Europe/Istanbul",
        "Russian Standard Time" => "Europe/Moscow",
        // Africa & Middle East
        "South Africa Standard Time" => "Africa/Johannesburg",
        "Egypt Standard Time" => "Africa/Cairo",
        "Israel Standard Time" => "Asia/Jerusalem",
        "Arab Standard Time" => "Asia/Riyadh",
        "Arabian Standard Time" => "Asia/Dubai",
        // Asia & Oceania
        "India Standard Time" => "Asia/Kolkata",
        "SE Asia Standard Time" => "Asia/Bangkok",
        "Singapore Standard Time" => "Asia/Singapore",
        "China Standard Time" => "Asia/Shanghai",
        "Taipei Standard Time" => "Asia/Taipei",
        "Tokyo Standard Time" => "Asia/Tokyo",
        "Korea Standard Time" => "Asia/Seoul",
        "W. Australia Standard Time" => "Australia/Perth",
        "Cen. Australia Standard Time" => "Australia/Adelaide",
        "AUS Eastern Standard Time" => "Australia/Sydney",
        "E. Australia Standard Time" => "Australia/Brisbane",
        "New Zealand Standard Time" => "Pacific/Auckland",
        // UTC
        "UTC" | "Coordinated Universal Time" => "UTC",
        _ => "UTC",
    }
}

/// Map a Windows 8-hex-digit keyboard layout ID (KLID, from `GetKeyboardLayoutNameW`)
/// to an XKB `(layout, optional_variant)`.
pub fn klid_to_xkb(klid: &str) -> (&'static str, Option<&'static str>) {
    let norm = klid.trim().to_ascii_uppercase();
    // Exact 8-digit overrides (alternate layouts like US-International, Dvorak, Colemak, Turkish F).
    match norm.as_str() {
        "00020409" => return ("us", Some("intl")),
        "00010409" => return ("us", Some("dvorak")),
        "00030409" => return ("us", Some("dvorak-l")),
        "00040409" => return ("us", Some("dvorak-r")),
        "00050409" => return ("us", Some("colemak")),
        "00010407" => return ("de", Some("nodeadkeys")),
        "00010416" => return ("br", Some("abnt2")),
        "0001041F" => return ("tr", Some("f")),
        "00001009" => return ("ca", Some("fr")),
        "00011009" => return ("ca", Some("multix")),
        _ => {}
    }
    // Fall back to the low 16-bit LANGID (last 4 hex digits).
    let lang_id = if norm.len() >= 4 {
        &norm[norm.len() - 4..]
    } else {
        norm.as_str()
    };
    match lang_id {
        "0409" => ("us", None),
        "0809" => ("gb", None),
        "0407" => ("de", None),
        "0807" => ("ch", Some("de")),
        "040C" => ("fr", None),
        "100C" => ("ch", Some("fr")),
        "080C" => ("be", None),
        "040A" => ("es", None),
        "080A" => ("latam", None),
        "0410" => ("it", None),
        "0413" => ("nl", None),
        "0816" => ("pt", None),
        "0416" => ("br", None),
        "0415" => ("pl", None),
        "041D" => ("se", None),
        "0414" => ("no", None),
        "0406" => ("dk", None),
        "040B" => ("fi", None),
        "0405" => ("cz", None),
        "040E" => ("hu", None),
        "041F" => ("tr", None),
        "0419" => ("ru", None),
        "0422" => ("ua", None),
        "0411" => ("jp", None),
        "0412" => ("kr", None),
        "0804" | "0404" => ("us", None),
        _ => ("us", None),
    }
}

/// Extract the text inside `<tag>...</tag>` from a Windows `WlanGetProfile` XML document.
fn xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let rest = &xml[start..];
    let end = rest.find(&close)?;
    Some(&rest[..end])
}

/// Decode standard XML character entities.
pub fn xml_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(semi) = after.find(';') {
            let ent = &after[..semi];
            let decoded: Option<char> = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn decode_hex_utf8(hex_str: &str) -> Option<String> {
    let h = hex_str.trim();
    if h.is_empty() || !h.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(h.len() / 2);
    for pair in h.as_bytes().as_chunks::<2>().0 {
        let s = std::str::from_utf8(pair).ok()?;
        bytes.push(u8::from_str_radix(s, 16).ok()?);
    }
    String::from_utf8(bytes).ok()
}

/// Returns `true` when a `WlanGetProfile` XML document holds a DPAPI-encrypted passphrase
/// (`<protected>true</protected>`), indicating elevation is required for plaintext access.
pub fn is_wlan_profile_key_protected(xml: &str) -> bool {
    xml_tag(xml, "protected")
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// Classification of a Windows `WlanGetProfile` XML document.
#[derive(Debug, Clone, PartialEq)]
pub enum WlanXmlClassification {
    Imported(WifiConfig),
    ProtectedKey,
    EnterpriseUnsupported { ssid: String, auth: String },
    Unsupported,
}

/// Classify a Windows `WlanGetProfile` XML document into a personal/open [`WifiConfig`], a
/// DPAPI-protected profile requiring elevation, or an 802.1X Enterprise/campus network (`eduroam`).
pub fn classify_wlan_profile_xml(xml: &str) -> WlanXmlClassification {
    let Some(ssid_block) = xml_tag(xml, "SSID") else {
        return WlanXmlClassification::Unsupported;
    };
    // Prefer `<hex>` when present (Windows encodes exact raw UTF-8 SSID bytes there),
    // falling back to `<name>`.
    let Some(ssid) = xml_tag(ssid_block, "hex")
        .and_then(decode_hex_utf8)
        .or_else(|| xml_tag(ssid_block, "name").map(xml_unescape))
    else {
        return WlanXmlClassification::Unsupported;
    };
    if ssid.is_empty() || ssid.len() > 32 {
        return WlanXmlClassification::Unsupported;
    }
    let hidden = xml_tag(xml, "nonBroadcast")
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let auth = xml_tag(xml, "authentication").unwrap_or("open").trim();
    let use_onex = xml_tag(xml, "useOneX")
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
        || xml.contains("<OneX");

    match auth {
        "open" | "OWE" if !use_onex => WlanXmlClassification::Imported(WifiConfig {
            ssid,
            psk: None,
            security: Some(WifiSecurity::Open),
            hidden,
            inherited_from_windows: true,
        }),
        "WPAPSK" | "WPA2PSK" | "WPA3SAE" | "WPA3SAETransition" => {
            if is_wlan_profile_key_protected(xml) {
                return WlanXmlClassification::ProtectedKey;
            }
            let Some(raw_mat) = xml_tag(xml, "keyMaterial") else {
                return WlanXmlClassification::ProtectedKey;
            };
            let mat = xml_unescape(raw_mat);
            if mat.is_empty() {
                return WlanXmlClassification::Unsupported;
            }
            let sec = if auth == "WPA3SAE" {
                WifiSecurity::Wpa3Sae
            } else {
                WifiSecurity::WpaPsk
            };
            WlanXmlClassification::Imported(WifiConfig {
                ssid,
                psk: Some(mat),
                security: Some(sec),
                hidden,
                inherited_from_windows: true,
            })
        }
        "WPA" | "WPA2" | "WPA3" | "WPA3Enterprise" | "WPA3Enterprise192Bits" => {
            WlanXmlClassification::EnterpriseUnsupported {
                ssid,
                auth: format!("{auth}-Enterprise (802.1X)"),
            }
        }
        _ if use_onex => WlanXmlClassification::EnterpriseUnsupported {
            ssid,
            auth: "802.1X Enterprise".to_string(),
        },
        _ => WlanXmlClassification::Unsupported,
    }
}

/// Parse a Windows `WlanGetProfile` XML document into a [`WifiConfig`].
///
/// Works identically on every Windows UI language (English, German, Chinese, Japanese, ...)
/// because WLAN profile XML tags are invariant. Enterprise (802.1X) profiles without a
/// pre-shared key return `None` so we never emit a broken WPA-PSK profile.
pub fn parse_wlan_profile_xml(xml: &str) -> Option<WifiConfig> {
    match classify_wlan_profile_xml(xml) {
        WlanXmlClassification::Imported(cfg) => Some(cfg),
        _ => None,
    }
}

/// Map a BIOS/DMI manufacturer and optional product/version string to a canonical PC brand and its
/// standard one-time UEFI Boot Menu + BIOS Setup hotkey hint.
///
/// Distinguishes business **ThinkPad** laptops (`F12`, BIOS Setup `F1 / Enter`) from consumer
/// **Lenovo** models (`Legion`, `IdeaPad`, `Yoga`, `ThinkBook` -> `F12 / Novo`, BIOS Setup
/// `F2 / Fn+F2`).
pub fn infer_oem_boot_hotkey(
    manufacturer: &str,
    product: Option<&str>,
) -> Option<(&'static str, &'static str)> {
    let combined =
        format!("{} {}", manufacturer.trim(), product.unwrap_or("").trim()).to_ascii_uppercase();
    if combined.trim().is_empty() {
        return None;
    }
    if combined.contains("THINKPAD") {
        Some(("ThinkPad", "F12 (BIOS Setup: F1 / Enter)"))
    } else if combined.contains("LENOVO")
        || combined.contains("THINKBOOK")
        || combined.contains("LEGION")
        || combined.contains("IDEAPAD")
        || combined.contains("YOGA")
        || combined.contains("LOQ")
    {
        Some(("Lenovo", "F12 / Novo (BIOS Setup: F2 / Fn+F2)"))
    } else if combined.contains("DELL") || combined.contains("ALIENWARE") {
        Some(("Dell", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("HEWLETT-PACKARD")
        || combined.starts_with("HP ")
        || combined == "HP"
        || combined.contains("HP INC")
        || combined.contains("OMEN")
        || combined.contains("VICTUS")
    {
        Some(("HP", "F9 (or Esc -> F9, BIOS Setup: F10)"))
    } else if combined.contains("ASUS")
        || combined.contains("ROG ")
        || combined.contains("TUF GAMING")
    {
        Some(("ASUS", "F8 or Esc (BIOS Setup: F2 / Del)"))
    } else if combined.contains("MICRO-STAR") || combined.contains("MSI") {
        Some(("MSI", "F11 (BIOS Setup: Del)"))
    } else if combined.contains("ASROCK") {
        Some(("ASRock", "F11 (BIOS Setup: F2 / Del)"))
    } else if combined.contains("GIGABYTE") || combined.contains("AORUS") {
        Some(("Gigabyte", "F12 (BIOS Setup: Del)"))
    } else if combined.contains("ACER")
        || combined.contains("PREDATOR")
        || combined.contains("NITRO")
    {
        Some(("Acer", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("SURFACE")
        || (combined.contains("MICROSOFT") && !combined.contains("VIRTUAL"))
    {
        Some((
            "Microsoft Surface",
            "Volume Down + Power (UEFI Setup: Volume Up + Power)",
        ))
    } else if combined.contains("FRAMEWORK") {
        Some(("Framework", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("RAZER") {
        Some(("Razer", "F12 (BIOS Setup: F1 / Del)"))
    } else if combined.contains("HUAWEI") || combined.contains("HONOR") {
        Some(("Huawei / Honor", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("XIAOMI") || combined.contains("TIMI") || combined.contains("REDMI")
    {
        Some(("Xiaomi", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("SAMSUNG") {
        Some(("Samsung", "F10 or Esc (BIOS Setup: F2)"))
    } else if combined.contains("VALVE")
        || combined.contains("JUPITER")
        || combined.contains("GALILEO")
    {
        Some(("Steam Deck", "Volume Down + Power"))
    } else if combined.contains("APPLE")
        || combined.contains("MACBOOK")
        || combined.contains("IMAC")
    {
        Some(("Apple", "Option (Alt)"))
    } else {
        None
    }
}

/// Minimum free unallocated internal disk extent (`25 GiB`) below which dual-boot users get a
/// gentle pre-flight reminder to shrink a partition (`>= 40 GiB` recommended).
pub const MIN_DUALBOOT_UNALLOCATED_BYTES: u64 = 25 * 1024 * 1024 * 1024;

/// Compute the largest contiguous unallocated byte gap inside `[usable_start, usable_end]` given
/// a list of `(start_offset, length)` occupied partition extents.
pub fn compute_largest_unallocated_extent(
    usable_start: u64,
    usable_end: u64,
    occupied_extents: &[(u64, u64)],
) -> u64 {
    if usable_end <= usable_start {
        return 0;
    }
    let mut spans: Vec<(u64, u64)> = occupied_extents
        .iter()
        .filter_map(|&(start, len)| {
            if len == 0 {
                return None;
            }
            let end = start.saturating_add(len);
            let clamped_start = start.max(usable_start);
            let clamped_end = end.min(usable_end);
            (clamped_end > clamped_start).then_some((clamped_start, clamped_end))
        })
        .collect();
    if spans.is_empty() {
        return usable_end - usable_start;
    }
    spans.sort_unstable_by_key(|s| (s.0, s.1));

    let mut max_gap = spans[0].0.saturating_sub(usable_start);
    let mut cursor = spans[0].1;
    for &(s, e) in &spans[1..] {
        if s > cursor {
            max_gap = max_gap.max(s - cursor);
            cursor = e;
        } else if e > cursor {
            cursor = e;
        }
    }
    if usable_end > cursor {
        max_gap = max_gap.max(usable_end - cursor);
    }
    max_gap
}

/// Classify a display device entry (`DriverDesc` + `MatchingDeviceId` / PCI ID) into a physical
/// GPU, ignoring virtual RDP / Hyper-V / Microsoft Basic Display software adapters.
pub fn classify_gpu_device(desc: &str, pnp_id: &str) -> Option<DetectedGpu> {
    let clean_desc = desc.trim();
    let clean_pnp = pnp_id.trim();
    if clean_desc.is_empty() && clean_pnp.is_empty() {
        return None;
    }

    let desc_up = clean_desc.to_ascii_uppercase();
    let pnp_up = clean_pnp.to_ascii_uppercase();

    // Skip Microsoft Basic Display / Basic Render / Hyper-V / RDP virtual display devices.
    if pnp_up.contains("VEN_1414")
        || pnp_up.starts_with("ROOT\\BASICDISPLAY")
        || pnp_up.starts_with("ROOT\\BASICRENDER")
        || pnp_up.starts_with("ROOT\\RDP")
        || desc_up.contains("MICROSOFT BASIC DISPLAY")
        || desc_up.contains("MICROSOFT BASIC RENDER")
        || desc_up.contains("MICROSOFT REMOTE DISPLAY")
        || desc_up.contains("HYPER-V VIDEO")
    {
        return None;
    }

    let vendor = if pnp_up.contains("VEN_10DE")
        || desc_up.contains("NVIDIA")
        || desc_up.contains("GEFORCE")
        || desc_up.contains("QUADRO")
    {
        GpuVendor::Nvidia
    } else if pnp_up.contains("VEN_1002") || desc_up.contains("AMD") || desc_up.contains("RADEON") {
        GpuVendor::Amd
    } else if pnp_up.contains("VEN_8086") || desc_up.contains("INTEL") {
        GpuVendor::Intel
    } else if !clean_desc.is_empty() {
        GpuVendor::Other
    } else {
        return None;
    };

    let name = if clean_desc.is_empty() {
        match vendor {
            GpuVendor::Nvidia => "NVIDIA Graphics Adapter".to_string(),
            GpuVendor::Amd => "AMD Graphics Adapter".to_string(),
            GpuVendor::Intel => "Intel Graphics Adapter".to_string(),
            GpuVendor::Other => "Graphics Adapter".to_string(),
        }
    } else {
        clean_desc.to_string()
    };

    Some(DetectedGpu {
        name,
        vendor,
        pnp_id: (!clean_pnp.is_empty()).then(|| clean_pnp.to_string()),
    })
}

/// Classify a network device entry (`DriverDesc` + `MatchingDeviceId` / PCI ID) into a physical
/// Wi-Fi adapter and its out-of-the-box Linux driver support level.
///
/// Ignores wired Ethernet, Bluetooth PAN, Virtual Wi-Fi Direct, and WAN miniports.
pub fn classify_wifi_device(desc: &str, pnp_id: &str) -> Option<DetectedWifiAdapter> {
    let clean_desc = desc.trim();
    let clean_pnp = pnp_id.trim();
    if clean_desc.is_empty() && clean_pnp.is_empty() {
        return None;
    }

    let desc_up = clean_desc.to_ascii_uppercase();
    let pnp_up = clean_pnp.to_ascii_uppercase();

    // Exclude wired Ethernet, Bluetooth, VPN/WAN miniports, and Windows virtual Wi-Fi clones.
    if desc_up.contains("WAN MINIPORT")
        || desc_up.contains("BLUETOOTH")
        || desc_up.contains("ETHERNET")
        || desc_up.contains("GIGABIT")
        || desc_up.contains("GBE FAMILY")
        || desc_up.contains("WI-FI DIRECT VIRTUAL")
        || desc_up.contains("HOSTED NETWORK VIRTUAL")
        || desc_up.contains("HYPER-V")
        || desc_up.contains("LOOPBACK")
        || desc_up.contains("KERNEL DEBUG")
        || desc_up.contains("TAP-WINDOWS")
        || desc_up.contains("WIREGUARD")
        || pnp_up.contains("VWIFIMP")
        || pnp_up.starts_with("BTH\\")
        || pnp_up.starts_with("MS_")
        || pnp_up.starts_with("SWD\\MSRRAS")
    {
        return None;
    }

    let is_unsupported_no_driver = pnp_up.contains("VEN_14C3&DEV_7902")
        || desc_up.contains("MT7902")
        || pnp_up.contains("VEN_10EC&DEV_B851")
        || desc_up.contains("RTL8851BE")
        || pnp_up.contains("VEN_14E4&DEV_43A0")
        || pnp_up.contains("VEN_14E4&DEV_4360")
        || desc_up.contains("BCM4360");

    let is_caveat_chipset = pnp_up.contains("VEN_10EC&DEV_C821")
        || desc_up.contains("RTL8821CE")
        || pnp_up.contains("VEN_14E4&DEV_4365")
        || desc_up.contains("BCM43142");

    let is_wireless_keyword = desc_up.contains("WI-FI")
        || desc_up.contains("WIFI")
        || desc_up.contains("WIRELESS")
        || desc_up.contains("802.11")
        || desc_up.contains("WLAN")
        || desc_up.contains("CENTRINO")
        || desc_up.contains("FASTCONNECT");

    if !is_wireless_keyword && !is_unsupported_no_driver && !is_caveat_chipset {
        return None;
    }

    let support = if is_unsupported_no_driver {
        WifiSupportLevel::UnsupportedNoDriver
    } else if is_caveat_chipset {
        WifiSupportLevel::NeedsTetheringOrDongle
    } else {
        WifiSupportLevel::Supported
    };

    let name = if clean_desc.is_empty() {
        "Wireless Network Adapter".to_string()
    } else {
        clean_desc.to_string()
    };

    Some(DetectedWifiAdapter {
        name,
        pnp_id: (!clean_pnp.is_empty()).then(|| clean_pnp.to_string()),
        support,
    })
}

/// Evaluate detected firmware, storage, GPU, power/encryption state, and Wi-Fi chipsets into
/// prioritized, beginner-friendly pre-flight advisories.
pub fn evaluate_preflight_advisories(
    firmware: FirmwareMode,
    secure_boot: Option<bool>,
    gpus: &[DetectedGpu],
    intel_rst_vmd_active: bool,
    fast_startup_enabled: Option<bool>,
    bitlocker_active: Option<bool>,
    wifi_adapters: &[DetectedWifiAdapter],
) -> Vec<PreflightAdvisory> {
    evaluate_preflight_advisories_with_storage(
        firmware,
        secure_boot,
        gpus,
        intel_rst_vmd_active,
        fast_startup_enabled,
        bitlocker_active,
        wifi_adapters,
        None,
    )
}

/// Evaluate pre-flight advisories including optional read-only internal disk unallocated space.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_preflight_advisories_with_storage(
    firmware: FirmwareMode,
    secure_boot: Option<bool>,
    gpus: &[DetectedGpu],
    intel_rst_vmd_active: bool,
    fast_startup_enabled: Option<bool>,
    bitlocker_active: Option<bool>,
    wifi_adapters: &[DetectedWifiAdapter],
    max_internal_unallocated_bytes: Option<u64>,
) -> Vec<PreflightAdvisory> {
    evaluate_preflight_advisories_full(
        firmware,
        secure_boot,
        gpus,
        intel_rst_vmd_active,
        fast_startup_enabled,
        bitlocker_active,
        wifi_adapters,
        max_internal_unallocated_bytes,
        None,
        false,
    )
}

/// Evaluate all pre-flight advisories including host RAM (`< 4 GiB`) and Apple Silicon host notes.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_preflight_advisories_full(
    firmware: FirmwareMode,
    secure_boot: Option<bool>,
    gpus: &[DetectedGpu],
    intel_rst_vmd_active: bool,
    fast_startup_enabled: Option<bool>,
    bitlocker_active: Option<bool>,
    wifi_adapters: &[DetectedWifiAdapter],
    max_internal_unallocated_bytes: Option<u64>,
    total_ram_bytes: Option<u64>,
    is_apple_silicon_mac: bool,
) -> Vec<PreflightAdvisory> {
    let mut advisories = Vec::new();

    if firmware == FirmwareMode::LegacyBios {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::LegacyBiosDetected,
            severity: AdvisorySeverity::Blocker,
            title: "Legacy BIOS (CSM) boot mode detected".to_string(),
            detail: "This PC booted in Legacy BIOS / CSM mode instead of 64-bit UEFI. Use Ventoy Bundle mode (which includes Legacy BIOS boot loaders) or switch your motherboard firmware from CSM/Legacy to UEFI 64-bit before booting the installer.".to_string(),
            recommended_distro_id: None,
        });
    }

    if intel_rst_vmd_active {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::IntelRstVmdActive,
            severity: AdvisorySeverity::Blocker,
            title: "Intel RST / VMD storage controller active".to_string(),
            detail: "Intel Rapid Storage Technology (RST / VMD RAID) is active and hides internal NVMe SSDs from Linux installers. Switch the storage controller mode to AHCI (or disable Intel VMD) in UEFI settings — if dual-booting Windows, enable Windows Safe Boot once before switching to AHCI so Windows loads its standard NVMe driver.".to_string(),
            recommended_distro_id: None,
        });
    }

    if gpus.iter().any(|g| g.vendor == GpuVendor::Nvidia) && secure_boot == Some(true) {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::NvidiaSecureBoot,
            severity: AdvisorySeverity::Info,
            title: "NVIDIA GPU with UEFI Secure Boot enabled".to_string(),
            detail: "Ubuntu LTS installs Microsoft/Canonical pre-signed NVIDIA drivers out of the box with Secure Boot ON, whereas Fedora KDE requires a one-time MOK key enrollment on first reboot after enabling NVIDIA drivers.".to_string(),
            recommended_distro_id: Some("ubuntu-26.04-lts-desktop".to_string()),
        });
    }

    if bitlocker_active == Some(true) {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::BitLockerEnabled,
            severity: AdvisorySeverity::Warning,
            title: "BitLocker drive encryption is active".to_string(),
            detail: "Save your 48-digit BitLocker recovery key (for example at aka.ms/myrecoverykey) before changing UEFI boot order, Secure Boot settings, or disk partitions.".to_string(),
            recommended_distro_id: None,
        });
    }

    if fast_startup_enabled == Some(true) {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::FastStartupEnabled,
            severity: AdvisorySeverity::Warning,
            title: "Windows Fast Startup is enabled".to_string(),
            detail: "Windows Fast Startup hibernates NTFS volumes and can leave shared Wi-Fi/Bluetooth firmware locked. Hold Shift while clicking Restart to boot the USB cleanly, or run `powercfg /h off` in an elevated Windows terminal if dual-booting.".to_string(),
            recommended_distro_id: None,
        });
    }

    let problematic_wifi: Vec<&DetectedWifiAdapter> = wifi_adapters
        .iter()
        .filter(|w| {
            matches!(
                w.support,
                WifiSupportLevel::UnsupportedNoDriver | WifiSupportLevel::NeedsTetheringOrDongle
            )
        })
        .collect();

    if !problematic_wifi.is_empty() {
        let names: Vec<&str> = problematic_wifi.iter().map(|w| w.name.as_str()).collect();
        let joined_names = names.join(", ");
        let has_no_driver = problematic_wifi
            .iter()
            .any(|w| w.support == WifiSupportLevel::UnsupportedNoDriver);
        let detail = if has_no_driver {
            format!(
                "Detected Wi-Fi adapter `{joined_names}` does not have an in-tree Linux kernel driver yet. Keep USB phone tethering, an Ethernet cable, or a Linux-compatible USB Wi-Fi dongle handy during and after installation."
            )
        } else {
            format!(
                "Detected Wi-Fi adapter `{joined_names}` may require an additional driver download during setup. Keep USB phone tethering or an Ethernet connection handy during installation."
            )
        };
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::UnsupportedWifiChipset,
            severity: AdvisorySeverity::Warning,
            title: format!("Wi-Fi chipset caveat: {joined_names}"),
            detail,
            recommended_distro_id: None,
        });
    }

    if let Some(unalloc) = max_internal_unallocated_bytes
        && unalloc < MIN_DUALBOOT_UNALLOCATED_BYTES
    {
        let unalloc_gib = unalloc as f64 / (1024.0 * 1024.0 * 1024.0);
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::LowUnallocatedDiskSpace,
            severity: AdvisorySeverity::Warning,
            title: format!(
                "Less than 25 GiB of unallocated space on internal drives ({unalloc_gib:.1} GiB free)"
            ),
            detail: "If dual-booting on this PC, shrink an internal partition by at least 40–60 GiB to leave unallocated space for Linux (never third-party-resize encrypted BitLocker partitions from outside Windows). Ignore this if you are installing onto a different PC or wiping the whole drive.".to_string(),
            recommended_distro_id: None,
        });
    }

    if let Some(ram) = total_ram_bytes
        && ram > 0
        && ram < MIN_RECOMMENDED_RAM_BYTES
    {
        let ram_gib = ram as f64 / (1024.0 * 1024.0 * 1024.0);
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::LowSystemRam,
            severity: AdvisorySeverity::Warning,
            title: format!("Less than 4 GiB of system memory detected ({ram_gib:.1} GiB RAM)"),
            detail: "Modern desktop Linux live environments (GNOME / KDE Plasma) recommend at least 4 GiB of RAM (8 GiB+ ideal). Close memory-heavy applications while flashing, or target a PC with >= 4 GiB RAM.".to_string(),
            recommended_distro_id: None,
        });
    }

    if is_apple_silicon_mac {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::AppleSiliconTargetPcNote,
            severity: AdvisorySeverity::Info,
            title: "Apple Silicon Mac host — flashed USB boots Intel/AMD (x86_64) PCs".to_string(),
            detail: "USB drives flashed on Apple Silicon (M-series) Macs boot Intel and AMD x86_64 UEFI PCs natively (including Secure Boot). Apple Silicon Macs themselves use ARM64 boot firmware and cannot boot x86_64 USB media directly.".to_string(),
            recommended_distro_id: None,
        });
    }

    advisories
}

/// Sanitize a FAT32/exFAT volume label to at most 11 uppercase ASCII characters (`A-Z0-9_-`),
/// returning `fallback` when `label` contains non-ASCII characters or yields no valid characters.
pub fn sanitize_volume_label_or(label: &str, fallback: &str) -> String {
    let clean_ascii = |s: &str| -> String {
        if !s.is_ascii() {
            return String::new();
        }
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(11)
            .collect::<String>()
            .to_ascii_uppercase()
    };
    let clean = clean_ascii(label);
    if !clean.is_empty() {
        return clean;
    }
    let clean_fb = clean_ascii(fallback);
    if clean_fb.is_empty() {
        "GOFORLINUX".to_string()
    } else {
        clean_fb
    }
}

/// Sanitize a FAT32/exFAT volume label to at most 11 uppercase ASCII characters (`A-Z0-9_-`).
pub fn sanitize_volume_label(label: &str) -> String {
    sanitize_volume_label_or(label, "GOFORLINUX")
}

/// Build the `diskpart` script that converts a USB stick to GPT + FAT32 labeled `label`.
///
/// Windows refuses `format fs=fat32 quick` on partitions > 32 GiB, so sticks larger than
/// [`WINDOWS_FAT32_CAP_MIB`] get a 32,000 MiB FAT32 boot partition (ample for any Linux ISO).
pub fn build_diskpart_script(disk_number: u32, disk_size_bytes: u64, label: &str) -> (String, u64) {
    let clean_label = sanitize_volume_label(label);
    let disk_mib = disk_size_bytes / MIB;
    let (create_cmd, part_bytes) = if disk_mib > WINDOWS_FAT32_CAP_MIB {
        (
            format!("create partition primary size={WINDOWS_FAT32_CAP_MIB}"),
            WINDOWS_FAT32_CAP_MIB * MIB,
        )
    } else {
        (
            "create partition primary".to_string(),
            disk_size_bytes.saturating_sub(2 * MIB),
        )
    };
    let script = format!(
        "select disk {disk_number}\n\
         online disk noerr\n\
         attributes disk clear readonly noerr\n\
         clean\n\
         convert gpt\n\
         {create_cmd}\n\
         format fs=fat32 quick label=\"{clean_label}\"\n\
         assign\n\
         exit\n"
    );
    (script, part_bytes)
}

/// Build the `diskpart` script that restores a USB stick back to 100% full capacity as a single
/// primary GPT partition (`fat32` when `<= 32,000 MiB`, `exfat` when larger).
pub fn build_restore_diskpart_script(
    disk_number: u32,
    disk_size_bytes: u64,
    label: &str,
) -> (String, &'static str) {
    let clean_label = sanitize_volume_label_or(label, "USB_DRIVE");
    let fs = if disk_size_bytes > WINDOWS_FAT32_CAP_MIB * MIB {
        "exfat"
    } else {
        "fat32"
    };
    let script = format!(
        "select disk {disk_number}\n\
         online disk noerr\n\
         attributes disk clear readonly noerr\n\
         clean\n\
         convert gpt\n\
         create partition primary\n\
         format fs={fs} quick label=\"{clean_label}\"\n\
         assign\n\
         exit\n"
    );
    (script, fs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_mapping_global_and_cjk() {
        assert_eq!(
            windows_locale_to_posix("en-US"),
            ("en_US.UTF-8".into(), RegionProfile::Global)
        );
        assert_eq!(
            windows_locale_to_posix("de-DE"),
            ("de_DE.UTF-8".into(), RegionProfile::Global)
        );
        assert_eq!(
            windows_locale_to_posix("pt-BR"),
            ("pt_BR.UTF-8".into(), RegionProfile::Global)
        );
        assert_eq!(
            windows_locale_to_posix("zh-CN"),
            ("zh_CN.UTF-8".into(), RegionProfile::Cn)
        );
        assert_eq!(
            windows_locale_to_posix("zh-Hans-CN"),
            ("zh_CN.UTF-8".into(), RegionProfile::Cn)
        );
        assert_eq!(
            windows_locale_to_posix("zh-SG"),
            ("zh_SG.UTF-8".into(), RegionProfile::Global)
        );
        assert_eq!(
            windows_locale_to_posix("zh-TW"),
            ("zh_TW.UTF-8".into(), RegionProfile::Global)
        );
        assert_eq!(
            windows_locale_to_posix("ja-JP"),
            ("ja_JP.UTF-8".into(), RegionProfile::Jp)
        );
        assert_eq!(
            windows_locale_to_posix("ko-KR"),
            ("ko_KR.UTF-8".into(), RegionProfile::Kr)
        );
        assert_eq!(
            windows_locale_to_posix(""),
            ("en_US.UTF-8".into(), RegionProfile::Global)
        );
    }

    #[test]
    fn timezone_mapping() {
        assert_eq!(
            windows_tz_to_iana("Pacific Standard Time"),
            "America/Los_Angeles"
        );
        assert_eq!(
            windows_tz_to_iana("W. Europe Standard Time"),
            "Europe/Berlin"
        );
        assert_eq!(windows_tz_to_iana("GMT Standard Time"), "Europe/London");
        assert_eq!(windows_tz_to_iana("China Standard Time"), "Asia/Shanghai");
        assert_eq!(windows_tz_to_iana("Tokyo Standard Time"), "Asia/Tokyo");
        assert_eq!(windows_tz_to_iana("Unknown Mars Time"), "UTC");
    }

    #[test]
    fn klid_mapping() {
        assert_eq!(klid_to_xkb("00000409"), ("us", None));
        assert_eq!(klid_to_xkb("00020409"), ("us", Some("intl")));
        assert_eq!(klid_to_xkb("00010409"), ("us", Some("dvorak")));
        assert_eq!(klid_to_xkb("0001041F"), ("tr", Some("f")));
        assert_eq!(klid_to_xkb("00000407"), ("de", None));
        assert_eq!(klid_to_xkb("0000040c"), ("fr", None));
        assert_eq!(klid_to_xkb("00000809"), ("gb", None));
        assert_eq!(klid_to_xkb("00000411"), ("jp", None));
        assert_eq!(klid_to_xkb("00000804"), ("us", None));
    }

    #[test]
    fn wlan_xml_parses_wpa2_wpa3_hex_ssid_open_and_rejects_enterprise_or_encrypted() {
        let wpa2 = r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>Home &amp; Office</name>
  <SSIDConfig>
    <SSID><name>Home &amp; &quot;5G&quot;</name></SSID>
    <nonBroadcast>true</nonBroadcast>
  </SSIDConfig>
  <MSM><security>
    <authEncryption><authentication>WPA2PSK</authentication></authEncryption>
    <sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>p&lt;ss&amp;word&#33;</keyMaterial></sharedKey>
  </security></MSM>
</WLANProfile>"#;
        let cfg = parse_wlan_profile_xml(wpa2).expect("valid WPA2 profile");
        assert_eq!(cfg.ssid, "Home & \"5G\"");
        assert_eq!(cfg.psk.as_deref(), Some("p<ss&word!"));
        assert_eq!(cfg.security, Some(WifiSecurity::WpaPsk));
        assert!(cfg.hidden);
        assert!(cfg.inherited_from_windows);

        let wpa3_hex = r#"<WLANProfile><SSIDConfig><SSID><hex>4D795F3647487A</hex></SSID></SSIDConfig>
<MSM><security><authEncryption><authentication>WPA3SAE</authentication></authEncryption>
<sharedKey><protected>false</protected><keyMaterial>sae-passphrase</keyMaterial></sharedKey></security></MSM></WLANProfile>"#;
        let cfg3 = parse_wlan_profile_xml(wpa3_hex).expect("valid WPA3-SAE hex profile");
        assert_eq!(cfg3.ssid, "My_6GHz");
        assert_eq!(cfg3.security, Some(WifiSecurity::Wpa3Sae));

        let encrypted = wpa2.replace(
            "<protected>false</protected>",
            "<protected>true</protected>",
        );
        assert!(is_wlan_profile_key_protected(&encrypted));
        assert!(
            parse_wlan_profile_xml(&encrypted).is_none(),
            "DPAPI blob must never be used as PSK"
        );

        let enterprise = wpa2.replace("WPA2PSK", "WPA2");
        assert!(
            parse_wlan_profile_xml(&enterprise).is_none(),
            "802.1X cannot map to WPA-PSK"
        );

        let open = r#"<WLANProfile><SSIDConfig><SSID><name>Cafe</name></SSID></SSIDConfig>
<MSM><security><authEncryption><authentication>open</authentication></authEncryption></security></MSM></WLANProfile>"#;
        let cfg = parse_wlan_profile_xml(open).unwrap();
        assert_eq!(cfg.ssid, "Cafe");
        assert_eq!(cfg.psk, None);
        assert_eq!(cfg.security, Some(WifiSecurity::Open));
        assert!(!cfg.hidden);
    }

    #[test]
    fn diskpart_caps_large_usb_to_32gb_fat32() {
        let (s_small, _) = build_diskpart_script(2, 16 * 1024 * MIB, "GOFORLINUX");
        assert!(
            s_small.contains(
                "select disk 2\nonline disk noerr\nattributes disk clear readonly noerr\nclean\nconvert gpt\ncreate partition primary\n"
            ),
            "{s_small}"
        );
        let (s_big, bytes) = build_diskpart_script(3, 128 * 1024 * MIB, "GOFORLINUX");
        assert!(
            s_big.contains("create partition primary size=32000\n"),
            "{s_big}"
        );
        assert_eq!(bytes, 32_000 * MIB);
    }

    #[test]
    fn restore_diskpart_reclaims_full_capacity_with_fat32_or_exfat() {
        let (s_small, fs_small) = build_restore_diskpart_script(2, 16 * 1024 * MIB, "my usb!");
        assert_eq!(fs_small, "fat32");
        assert!(s_small.contains("create partition primary\n"), "{s_small}");
        assert!(!s_small.contains("size="), "{s_small}");
        assert!(
            s_small.contains("format fs=fat32 quick label=\"MYUSB\"\n"),
            "{s_small}"
        );

        let (s_boundary, fs_boundary) =
            build_restore_diskpart_script(2, WINDOWS_FAT32_CAP_MIB * MIB, "USB32");
        assert_eq!(fs_boundary, "fat32");
        assert!(
            s_boundary.contains("format fs=fat32 quick label=\"USB32\"\n"),
            "{s_boundary}"
        );

        let (s_large, fs_large) = build_restore_diskpart_script(4, 128 * 1024 * MIB, "usb_128g");
        assert_eq!(fs_large, "exfat");
        assert!(s_large.contains("create partition primary\n"), "{s_large}");
        assert!(!s_large.contains("size="), "{s_large}");
        assert!(
            s_large.contains("format fs=exfat quick label=\"USB_128G\"\n"),
            "{s_large}"
        );
    }

    #[test]
    fn restore_diskpart_non_ascii_label_falls_back_to_usb_drive() {
        let (script, fs) = build_restore_diskpart_script(2, 16 * 1024 * MIB, "我的U盘");
        assert_eq!(fs, "fat32");
        assert!(
            script.contains("label=\"USB_DRIVE\""),
            "expected non-ASCII restore label to fall back to USB_DRIVE, got:\n{script}"
        );
        assert_eq!(sanitize_volume_label("我的U盘"), "GOFORLINUX");
        assert_eq!(
            sanitize_volume_label_or("我的U盘", "USB_DRIVE"),
            "USB_DRIVE"
        );
    }

    #[test]
    fn sector_alignment_clamps_bogus_usb_bridge_descriptors() {
        assert_eq!(clamp_sector_alignment(0), 4096);
        assert_eq!(clamp_sector_alignment(512), 4096);
        assert_eq!(clamp_sector_alignment(4096), 4096);
        assert_eq!(clamp_sector_alignment(6000), 8192);
        assert_eq!(clamp_sector_alignment(1024 * 1024), 1024 * 1024);
        assert_eq!(clamp_sector_alignment(1024 * 1024 + 1), 4096);
        assert_eq!(clamp_sector_alignment(u32::MAX as usize), 4096);
    }

    #[test]
    fn classifies_nvidia_amd_intel_gpus_and_skips_virtual_displays() {
        let nv = classify_gpu_device(
            "NVIDIA GeForce RTX 4070 Laptop GPU",
            r"PCI\VEN_10DE&DEV_2860&SUBSYS_123410DE",
        )
        .expect("NVIDIA GPU");
        assert_eq!(nv.vendor, GpuVendor::Nvidia);
        assert_eq!(nv.name, "NVIDIA GeForce RTX 4070 Laptop GPU");
        assert_eq!(
            nv.pnp_id.as_deref(),
            Some(r"PCI\VEN_10DE&DEV_2860&SUBSYS_123410DE")
        );

        let amd = classify_gpu_device("AMD Radeon RX 7800 XT", r"pci\ven_1002&dev_747e")
            .expect("AMD GPU");
        assert_eq!(amd.vendor, GpuVendor::Amd);

        let intel = classify_gpu_device("Intel(R) Arc(TM) Graphics", r"PCI\VEN_8086&DEV_7D55")
            .expect("Intel GPU");
        assert_eq!(intel.vendor, GpuVendor::Intel);

        let other = classify_gpu_device("Qualcomm(R) Adreno(TM) X1-85 GPU", r"ACPI\QCOM0D0A")
            .expect("Qualcomm GPU");
        assert_eq!(other.vendor, GpuVendor::Other);

        assert!(
            classify_gpu_device("Microsoft Basic Display Adapter", r"PCI\VEN_1414&DEV_008C")
                .is_none()
        );
        assert!(
            classify_gpu_device("Microsoft Remote Display Adapter", r"ROOT\RDPBUS\0000").is_none()
        );
        assert!(classify_gpu_device("Microsoft Hyper-V Video", r"PCI\VEN_1414&DEV_5353").is_none());
        assert!(classify_gpu_device("", "").is_none());
    }

    #[test]
    fn classifies_wifi_chipsets_and_ignores_non_wifi_adapters() {
        // UnsupportedNoDriver blocklist
        let mt7902 = classify_wifi_device(
            "MediaTek Wi-Fi 6E MT7902 Wireless LAN Card",
            r"PCI\VEN_14C3&DEV_7902",
        )
        .expect("MT7902");
        assert_eq!(mt7902.support, WifiSupportLevel::UnsupportedNoDriver);

        let rtl8851 = classify_wifi_device(
            "Realtek RTL8851BE WiFi 6 802.11ax PCIe Adapter",
            r"PCI\VEN_10EC&DEV_B851",
        )
        .expect("RTL8851BE");
        assert_eq!(rtl8851.support, WifiSupportLevel::UnsupportedNoDriver);

        let bcm4360 = classify_wifi_device(
            "Broadcom 802.11ac Network Adapter",
            r"PCI\VEN_14E4&DEV_43A0",
        )
        .expect("BCM4360 43A0");
        assert_eq!(bcm4360.support, WifiSupportLevel::UnsupportedNoDriver);

        let bcm4360_alt = classify_wifi_device(
            "Broadcom BCM4360 Wireless Adapter",
            r"PCI\VEN_14E4&DEV_4360",
        )
        .expect("BCM4360 4360");
        assert_eq!(bcm4360_alt.support, WifiSupportLevel::UnsupportedNoDriver);

        // NeedsTetheringOrDongle caveats
        let rtl8821ce = classify_wifi_device(
            "Realtek RTL8821CE 802.11ac PCIe Adapter",
            r"PCI\VEN_10EC&DEV_C821",
        )
        .expect("RTL8821CE");
        assert_eq!(rtl8821ce.support, WifiSupportLevel::NeedsTetheringOrDongle);

        let bcm43142 =
            classify_wifi_device("Broadcom 802.11n Network Adapter", r"PCI\VEN_14E4&DEV_4365")
                .expect("BCM43142");
        assert_eq!(bcm43142.support, WifiSupportLevel::NeedsTetheringOrDongle);

        // Out-of-the-box Supported Wi-Fi chipsets
        for (desc, pnp) in [
            ("Intel(R) Wi-Fi 6E AX210 160MHz", r"PCI\VEN_8086&DEV_2725"),
            ("Intel(R) Wi-Fi 7 BE200 320MHz", r"PCI\VEN_8086&DEV_272B"),
            (
                "MediaTek Wi-Fi 6 MT7921 Wireless LAN Card",
                r"PCI\VEN_14C3&DEV_7961",
            ),
            (
                "Qualcomm Atheros QCA61x4A Wireless Network Adapter",
                r"PCI\VEN_168C&DEV_003E",
            ),
        ] {
            let w = classify_wifi_device(desc, pnp).expect(desc);
            assert_eq!(w.support, WifiSupportLevel::Supported);
        }

        // Non-Wi-Fi network adapters MUST be ignored
        for (desc, pnp) in [
            (
                "Intel(R) Ethernet Connection (17) I219-LM",
                r"PCI\VEN_8086&DEV_1A1E",
            ),
            (
                "Realtek PCIe GbE Family Controller",
                r"PCI\VEN_10EC&DEV_8168",
            ),
            ("Bluetooth Device (Personal Area Network)", r"BTH\MS_BTHPAN"),
            ("WAN Miniport (IKEv2)", "ms_agilevpnminiport"),
            (
                "Microsoft Wi-Fi Direct Virtual Adapter",
                r"{5d624f94-8850-40c3-a3fa-a4fd2080baf3}\vwifimp_wfd",
            ),
            ("Hyper-V Virtual Ethernet Adapter", r"vms_mp"),
        ] {
            assert!(
                classify_wifi_device(desc, pnp).is_none(),
                "expected `{desc}` to be ignored"
            );
        }
    }

    #[test]
    fn evaluates_all_preflight_advisories_and_clean_baseline() {
        // Clean UEFI + Secure Boot + AMD GPU + AHCI + Supported Intel Wi-Fi => zero advisories
        let clean = evaluate_preflight_advisories(
            FirmwareMode::Uefi,
            Some(true),
            &[DetectedGpu {
                name: "AMD Radeon 780M".into(),
                vendor: GpuVendor::Amd,
                pnp_id: Some(r"PCI\VEN_1002&DEV_15BF".into()),
            }],
            false,
            Some(false),
            Some(false),
            &[DetectedWifiAdapter {
                name: "Intel(R) Wi-Fi 6E AX210 160MHz".into(),
                pnp_id: Some(r"PCI\VEN_8086&DEV_2725".into()),
                support: WifiSupportLevel::Supported,
            }],
        );
        assert!(clean.is_empty(), "{clean:?}");

        // Trigger all 6 advisories and verify severity, code, details, and distro recommendation
        let all = evaluate_preflight_advisories(
            FirmwareMode::LegacyBios,
            Some(true),
            &[DetectedGpu {
                name: "NVIDIA GeForce RTX 4060".into(),
                vendor: GpuVendor::Nvidia,
                pnp_id: Some(r"PCI\VEN_10DE&DEV_2882".into()),
            }],
            true,
            Some(true),
            Some(true),
            &[DetectedWifiAdapter {
                name: "MediaTek Wi-Fi 6E MT7902 Wireless LAN Card".into(),
                pnp_id: Some(r"PCI\VEN_14C3&DEV_7902".into()),
                support: WifiSupportLevel::UnsupportedNoDriver,
            }],
        );
        assert_eq!(all.len(), 6);

        let by_code = |code: AdvisoryCode| {
            all.iter()
                .find(|a| a.code == code)
                .unwrap_or_else(|| panic!("missing advisory {code:?}"))
        };

        let legacy = by_code(AdvisoryCode::LegacyBiosDetected);
        assert_eq!(legacy.severity, AdvisorySeverity::Blocker);
        assert!(legacy.detail.contains("Ventoy Bundle"));

        let rst = by_code(AdvisoryCode::IntelRstVmdActive);
        assert_eq!(rst.severity, AdvisorySeverity::Blocker);
        assert!(rst.detail.contains("AHCI"));

        let nv = by_code(AdvisoryCode::NvidiaSecureBoot);
        assert_eq!(nv.severity, AdvisorySeverity::Info);
        assert_eq!(
            nv.recommended_distro_id.as_deref(),
            Some("ubuntu-26.04-lts-desktop")
        );

        let bl = by_code(AdvisoryCode::BitLockerEnabled);
        assert_eq!(bl.severity, AdvisorySeverity::Warning);
        assert!(bl.detail.contains("aka.ms/myrecoverykey"));

        let fs = by_code(AdvisoryCode::FastStartupEnabled);
        assert_eq!(fs.severity, AdvisorySeverity::Warning);
        assert!(fs.detail.contains("powercfg /h off"));

        let wifi = by_code(AdvisoryCode::UnsupportedWifiChipset);
        assert_eq!(wifi.severity, AdvisorySeverity::Warning);
        assert!(
            wifi.detail
                .contains("MediaTek Wi-Fi 6E MT7902 Wireless LAN Card")
        );
    }

    #[test]
    fn classifies_8021x_enterprise_wifi_and_thinkpad_vs_lenovo_oem_hotkeys_and_ram_advisories() {
        let eduroam = r#"<WLANProfile><SSIDConfig><SSID><name>eduroam</name></SSID></SSIDConfig>
<MSM><security><authEncryption><authentication>WPA2</authentication><useOneX>true</useOneX></authEncryption></security></MSM></WLANProfile>"#;
        assert_eq!(
            classify_wlan_profile_xml(eduroam),
            WlanXmlClassification::EnterpriseUnsupported {
                ssid: "eduroam".into(),
                auth: "WPA2-Enterprise (802.1X)".into(),
            }
        );

        // Business ThinkPad (often DMI sys_vendor="LENOVO", product_name="21HM002GUS",
        // product_version="ThinkPad X1 Carbon Gen 11") vs consumer Lenovo Legion/IdeaPad:
        assert_eq!(
            infer_oem_boot_hotkey("LENOVO", Some("21HM002GUS ThinkPad X1 Carbon Gen 11")),
            Some(("ThinkPad", "F12 (BIOS Setup: F1 / Enter)"))
        );
        assert_eq!(
            infer_oem_boot_hotkey("LENOVO", Some("82Y7 Legion Slim 5")),
            Some(("Lenovo", "F12 / Novo (BIOS Setup: F2 / Fn+F2)"))
        );
        assert_eq!(
            infer_oem_boot_hotkey("ASUSTeK COMPUTER INC.", Some("ROG Zephyrus G14")),
            Some(("ASUS", "F8 or Esc (BIOS Setup: F2 / Del)"))
        );
        assert_eq!(
            infer_oem_boot_hotkey("Micro-Star International Co., Ltd.", None),
            Some(("MSI", "F11 (BIOS Setup: Del)"))
        );
        assert_eq!(
            infer_oem_boot_hotkey("HP", Some("OMEN Transcend 14")),
            Some(("HP", "F9 (or Esc -> F9, BIOS Setup: F10)"))
        );
        assert_eq!(
            infer_oem_boot_hotkey("Framework", Some("Laptop 13 (AMD Ryzen 7040Series)")),
            Some(("Framework", "F12 (BIOS Setup: F2)"))
        );

        let gib = 1024 * 1024 * 1024u64;
        // 512 GiB disk with EFI [1 MiB, 261 MiB] + Windows C: [261 MiB, 430 GiB] => ~82 GiB unallocated tail
        let free = compute_largest_unallocated_extent(
            MIB,
            512 * gib,
            &[(MIB, 260 * MIB), (261 * MIB, 430 * gib - 261 * MIB)],
        );
        assert_eq!(free, 82 * gib);

        // Full disk (< 25 GiB) + Low RAM (2 GiB) + Apple Silicon note => emits all 3 advisories
        let advs = evaluate_preflight_advisories_full(
            FirmwareMode::Uefi,
            Some(true),
            &[],
            false,
            Some(false),
            Some(false),
            &[],
            Some(512 * MIB),
            Some(2 * gib),
            true,
        );
        assert_eq!(advs.len(), 3);
        assert_eq!(advs[0].code, AdvisoryCode::LowUnallocatedDiskSpace);
        assert_eq!(advs[1].code, AdvisoryCode::LowSystemRam);
        assert_eq!(advs[1].severity, AdvisorySeverity::Warning);
        assert_eq!(advs[2].code, AdvisoryCode::AppleSiliconTargetPcNote);
        assert_eq!(advs[2].severity, AdvisorySeverity::Info);
        assert!(advs[2].detail.contains("x86_64"));

        let advs_8g = evaluate_preflight_advisories_full(
            FirmwareMode::Uefi,
            None,
            &[],
            false,
            None,
            None,
            &[],
            None,
            Some(8 * gib),
            false,
        );
        assert!(advs_8g.is_empty());
    }

    #[test]
    fn rejects_native_4kn_logical_sectors_and_allows_512n_512e() {
        assert!(ensure_512b_logical_sector("/dev/sdb", 512).is_ok());
        assert!(ensure_512b_logical_sector("PhysicalDrive2", 0).is_ok());
        let err = ensure_512b_logical_sector("/dev/sdc", 4096).unwrap_err();
        assert!(
            err.to_string()
                .contains("4096-byte native logical sectors (4Kn)"),
            "{err}"
        );
    }
}
