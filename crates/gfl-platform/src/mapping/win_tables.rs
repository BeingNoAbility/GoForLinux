//! Pure-Rust Windows locale, timezone, KLID keyboard, and WLAN profile XML mapping tables.

use gfl_schema::{RegionProfile, WifiConfig, WifiSecurity};

/// Map a Windows BCP-47 locale tag (e.g. `en-US`, `de-DE`, `zh-Hans-CN`, `pt-BR`) to a
/// POSIX UTF-8 locale and inferred [`RegionProfile`].
pub fn windows_locale_to_posix(bcp47: &str) -> (String, RegionProfile) {
    let parts: Vec<&str> = bcp47
        .trim()
        .split(['-', '_'])
        .filter(|p| !p.is_empty())
        .collect();
    let lang = parts.first().copied().unwrap_or("en").to_ascii_lowercase();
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

/// Returns `true` when a `WlanGetProfile` XML document holds a DPAPI-encrypted passphrase.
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
pub fn parse_wlan_profile_xml(xml: &str) -> Option<WifiConfig> {
    match classify_wlan_profile_xml(xml) {
        WlanXmlClassification::Imported(cfg) => Some(cfg),
        _ => None,
    }
}
