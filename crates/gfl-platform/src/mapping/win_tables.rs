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
        "Dateline Standard Time" => "Etc/GMT+12",
        "UTC-11" => "Etc/GMT+11",
        "Aleutian Standard Time" => "America/Adak",
        "Hawaiian Standard Time" => "Pacific/Honolulu",
        "Marquesas Standard Time" => "Pacific/Marquesas",
        "Alaskan Standard Time" => "America/Anchorage",
        "UTC-09" => "Etc/GMT+9",
        "Pacific Standard Time (Mexico)" => "America/Tijuana",
        "UTC-08" => "Etc/GMT+8",
        "Pacific Standard Time" => "America/Los_Angeles",
        "US Mountain Standard Time" => "America/Phoenix",
        "Mountain Standard Time (Mexico)" => "America/Mazatlan",
        "Mountain Standard Time" => "America/Denver",
        "Yukon Standard Time" => "America/Whitehorse",
        "Central America Standard Time" => "America/Guatemala",
        "Central Standard Time" => "America/Chicago",
        "Easter Island Standard Time" => "Pacific/Easter",
        "Central Standard Time (Mexico)" => "America/Mexico_City",
        "Canada Central Standard Time" => "America/Regina",
        "SA Pacific Standard Time" => "America/Bogota",
        "Eastern Standard Time (Mexico)" => "America/Cancun",
        "Eastern Standard Time" => "America/New_York",
        "Haiti Standard Time" => "America/Port-au-Prince",
        "Cuba Standard Time" => "America/Havana",
        "US Eastern Standard Time" => "America/Indiana/Indianapolis",
        "Turks And Caicos Standard Time" => "America/Grand_Turk",
        "Paraguay Standard Time" => "America/Asuncion",
        "Atlantic Standard Time" => "America/Halifax",
        "Venezuela Standard Time" => "America/Caracas",
        "Central Brazilian Standard Time" => "America/Cuiaba",
        "SA Western Standard Time" => "America/La_Paz",
        "Pacific SA Standard Time" => "America/Santiago",
        "Newfoundland Standard Time" => "America/St_Johns",
        "Tocantins Standard Time" => "America/Araguaina",
        "E. South America Standard Time" => "America/Sao_Paulo",
        "SA Eastern Standard Time" => "America/Cayenne",
        "Argentina Standard Time" => "America/Buenos_Aires",
        "Greenland Standard Time" => "America/Godthab",
        "Montevideo Standard Time" => "America/Montevideo",
        "Magallanes Standard Time" => "America/Punta_Arenas",
        "Saint Pierre Standard Time" => "America/Miquelon",
        "Bahia Standard Time" => "America/Bahia",
        "UTC-02" => "Etc/GMT+2",
        "Azores Standard Time" => "Atlantic/Azores",
        "Cape Verde Standard Time" => "Atlantic/Cape_Verde",
        // Europe & UK
        "GMT Standard Time" => "Europe/London",
        "Greenwich Standard Time" => "Atlantic/Reykjavik",
        "Sao Tome Standard Time" => "Africa/Sao_Tome",
        "Morocco Standard Time" => "Africa/Casablanca",
        "W. Europe Standard Time" => "Europe/Berlin",
        "Central Europe Standard Time" => "Europe/Budapest",
        "Romance Standard Time" => "Europe/Paris",
        "Central European Standard Time" => "Europe/Warsaw",
        "W. Central Africa Standard Time" => "Africa/Lagos",
        "Jordan Standard Time" => "Asia/Amman",
        "GTB Standard Time" => "Europe/Bucharest",
        "Middle East Standard Time" => "Asia/Beirut",
        "Egypt Standard Time" => "Africa/Cairo",
        "E. Europe Standard Time" => "Europe/Chisinau",
        "Syria Standard Time" => "Asia/Damascus",
        "West Bank Standard Time" => "Asia/Hebron",
        "South Africa Standard Time" => "Africa/Johannesburg",
        "FLE Standard Time" => "Europe/Kyiv",
        "Israel Standard Time" => "Asia/Jerusalem",
        "South Sudan Standard Time" => "Africa/Juba",
        "Kaliningrad Standard Time" => "Europe/Kaliningrad",
        "Sudan Standard Time" => "Africa/Khartoum",
        "Libya Standard Time" => "Africa/Tripoli",
        "Namibia Standard Time" => "Africa/Windhoek",
        "Arabic Standard Time" => "Asia/Baghdad",
        "Turkey Standard Time" => "Europe/Istanbul",
        "Arab Standard Time" => "Asia/Riyadh",
        "Belarus Standard Time" => "Europe/Minsk",
        "Russian Standard Time" => "Europe/Moscow",
        "E. Africa Standard Time" => "Africa/Nairobi",
        "Volgograd Standard Time" => "Europe/Volgograd",
        // Middle East, Central & South Asia
        "Iran Standard Time" => "Asia/Tehran",
        "Arabian Standard Time" => "Asia/Dubai",
        "Astrakhan Standard Time" => "Europe/Astrakhan",
        "Azerbaijan Standard Time" => "Asia/Baku",
        "Russia Time Zone 3" => "Europe/Samara",
        "Mauritius Standard Time" => "Indian/Mauritius",
        "Saratov Standard Time" => "Europe/Saratov",
        "Georgian Standard Time" => "Asia/Tbilisi",
        "Caucasus Standard Time" => "Asia/Yerevan",
        "Afghanistan Standard Time" => "Asia/Kabul",
        "West Asia Standard Time" => "Asia/Tashkent",
        "Ekaterinburg Standard Time" => "Asia/Yekaterinburg",
        "Pakistan Standard Time" => "Asia/Karachi",
        "Qyzylorda Standard Time" => "Asia/Qyzylorda",
        "India Standard Time" => "Asia/Kolkata",
        "Sri Lanka Standard Time" => "Asia/Colombo",
        "Nepal Standard Time" => "Asia/Kathmandu",
        "Central Asia Standard Time" => "Asia/Almaty",
        "Bangladesh Standard Time" => "Asia/Dhaka",
        "Omsk Standard Time" => "Asia/Omsk",
        "Myanmar Standard Time" => "Asia/Yangon",
        // East, Southeast & North Asia
        "SE Asia Standard Time" => "Asia/Bangkok",
        "Altai Standard Time" => "Asia/Barnaul",
        "W. Mongolia Standard Time" => "Asia/Hovd",
        "North Asia Standard Time" => "Asia/Krasnoyarsk",
        "N. Central Asia Standard Time" => "Asia/Novosibirsk",
        "Tomsk Standard Time" => "Asia/Tomsk",
        "China Standard Time" => "Asia/Shanghai",
        "North Asia East Standard Time" => "Asia/Irkutsk",
        "Singapore Standard Time" => "Asia/Singapore",
        "W. Australia Standard Time" => "Australia/Perth",
        "Taipei Standard Time" => "Asia/Taipei",
        "Ulaanbaatar Standard Time" => "Asia/Ulaanbaatar",
        "Aus Central W. Standard Time" => "Australia/Eucla",
        "Transbaikal Standard Time" => "Asia/Chita",
        "Tokyo Standard Time" => "Asia/Tokyo",
        "North Korea Standard Time" => "Asia/Pyongyang",
        "Korea Standard Time" => "Asia/Seoul",
        "Yakutsk Standard Time" => "Asia/Yakutsk",
        // Oceania & Pacific
        "Cen. Australia Standard Time" => "Australia/Adelaide",
        "AUS Central Standard Time" => "Australia/Darwin",
        "E. Australia Standard Time" => "Australia/Brisbane",
        "AUS Eastern Standard Time" => "Australia/Sydney",
        "West Pacific Standard Time" => "Pacific/Port_Moresby",
        "Tasmania Standard Time" => "Australia/Hobart",
        "Vladivostok Standard Time" => "Asia/Vladivostok",
        "Lord Howe Standard Time" => "Australia/Lord_Howe",
        "Bougainville Standard Time" => "Pacific/Bougainville",
        "Russia Time Zone 10" => "Asia/Srednekolymsk",
        "Magadan Standard Time" => "Asia/Magadan",
        "Norfolk Standard Time" => "Pacific/Norfolk",
        "Sakhalin Standard Time" => "Asia/Sakhalin",
        "Central Pacific Standard Time" => "Pacific/Guadalcanal",
        "Russia Time Zone 11" => "Asia/Kamchatka",
        "New Zealand Standard Time" => "Pacific/Auckland",
        "UTC+12" => "Etc/GMT-12",
        "Fiji Standard Time" => "Pacific/Fiji",
        "Chatham Islands Standard Time" => "Pacific/Chatham",
        "UTC+13" => "Etc/GMT-13",
        "Tonga Standard Time" => "Pacific/Tongatapu",
        "Samoa Standard Time" => "Pacific/Apia",
        "Line Islands Standard Time" => "Pacific/Kiritimati",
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
    let encryption = xml_tag(xml, "encryption").unwrap_or("none").trim();
    let use_onex = xml_tag(xml, "useOneX")
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
        || xml.contains("<OneX");

    match auth {
        // Reject legacy WEP profiles (`<authentication>open</authentication>` + `<encryption>WEP</encryption>`)
        // instead of misclassifying them as unencrypted Open Wi-Fi.
        "open" if !use_onex && !encryption.eq_ignore_ascii_case("none") => {
            WlanXmlClassification::Unsupported
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_auth_with_wep_encryption_is_rejected_as_unsupported() {
        let wep_xml = r#"<WLANProfile>
          <SSIDConfig><SSID><name>LegacyWep</name></SSID></SSIDConfig>
          <MSM><security><authEncryption>
            <authentication>open</authentication>
            <encryption>WEP</encryption>
            <useOneX>false</useOneX>
          </authEncryption></security></MSM>
        </WLANProfile>"#;
        assert_eq!(
            classify_wlan_profile_xml(wep_xml),
            WlanXmlClassification::Unsupported
        );
    }

    #[test]
    fn maps_extended_cldr_windows_timezones() {
        assert_eq!(
            windows_tz_to_iana("Pacific Standard Time (Mexico)"),
            "America/Tijuana"
        );
        assert_eq!(windows_tz_to_iana("Nepal Standard Time"), "Asia/Kathmandu");
        assert_eq!(windows_tz_to_iana("Iran Standard Time"), "Asia/Tehran");
        assert_eq!(windows_tz_to_iana("Fiji Standard Time"), "Pacific/Fiji");
    }
}
