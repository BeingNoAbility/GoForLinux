//! Pure-Rust mapping and parsing helpers for Windows host data.
//!
//! Kept platform-independent so every mapping table, XML parser and DiskPart script
//! generator is covered by unit tests on Linux as well as Windows.

use gfl_schema::{RegionProfile, WifiConfig};

/// Maximum FAT32 partition size that Windows `diskpart format fs=fat32 quick` accepts.
/// Leaving 128 MiB of margin below 32 GiB avoids off-by-one sector rounding rejections on
/// 64 GiB / 128 GiB / 256 GiB USB sticks.
pub const WINDOWS_FAT32_CAP_MIB: u64 = 32_000;
const MIB: u64 = 1024 * 1024;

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
        ("zh", Some("CN" | "SG")) => ("zh_CN.UTF-8".to_string(), RegionProfile::Cn),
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
    // Exact 8-digit overrides (alternate layouts like US-International, Dvorak, Colemak).
    match norm.as_str() {
        "00020409" => return ("us", Some("intl")),
        "00010409" => return ("us", Some("dvorak")),
        "00030409" => return ("us", Some("dvorak-l")),
        "00040409" => return ("us", Some("dvorak-r")),
        "00050409" => return ("us", Some("colemak")),
        "00010407" => return ("de", Some("nodeadkeys")),
        "00010416" => return ("br", Some("abnt2")),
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

/// Parse a Windows `WlanGetProfile` XML document into a [`WifiConfig`].
///
/// Works identically on every Windows UI language (English, German, Chinese, Japanese, ...)
/// because WLAN profile XML tags are invariant. Enterprise (802.1X) profiles without a
/// pre-shared key return `None` so we never emit a broken WPA-PSK profile.
pub fn parse_wlan_profile_xml(xml: &str) -> Option<WifiConfig> {
    let ssid_block = xml_tag(xml, "SSID")?;
    let ssid = xml_unescape(xml_tag(ssid_block, "name")?);
    if ssid.is_empty() || ssid.len() > 32 {
        return None;
    }
    let hidden = xml_tag(xml, "nonBroadcast")
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let auth = xml_tag(xml, "authentication").unwrap_or("open").trim();
    let psk = match auth {
        "open" => None,
        "WPAPSK" | "WPA2PSK" | "WPA3SAE" | "WPA3SAETransition" => {
            let protected = xml_tag(xml, "protected")
                .map(|v| v.trim().eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            if protected {
                // Key is still DPAPI-encrypted (missing elevation / flag); refuse to pass ciphertext.
                return None;
            }
            let mat = xml_unescape(xml_tag(xml, "keyMaterial")?);
            if mat.is_empty() {
                return None;
            }
            Some(mat)
        }
        // Enterprise 802.1X / WEP / unknown auth cannot be represented as plain WPA-PSK.
        _ => return None,
    };
    Some(WifiConfig {
        ssid,
        psk,
        hidden,
        inherited_from_windows: true,
    })
}

/// Build the `diskpart` script that converts a USB stick to GPT + FAT32 labeled `label`.
///
/// Windows refuses `format fs=fat32 quick` on partitions > 32 GiB, so sticks larger than
/// [`WINDOWS_FAT32_CAP_MIB`] get a 32,000 MiB FAT32 boot partition (ample for any Linux ISO).
pub fn build_diskpart_script(disk_number: u32, disk_size_bytes: u64, label: &str) -> (String, u64) {
    let clean_label: String = label
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(11)
        .collect::<String>()
        .to_ascii_uppercase();
    let label = if clean_label.is_empty() {
        "GOFORLINUX"
    } else {
        &clean_label
    };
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
         clean\n\
         convert gpt\n\
         {create_cmd}\n\
         format fs=fat32 quick label=\"{label}\"\n\
         assign\n\
         exit\n"
    );
    (script, part_bytes)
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
        assert_eq!(klid_to_xkb("00000407"), ("de", None));
        assert_eq!(klid_to_xkb("0000040c"), ("fr", None));
        assert_eq!(klid_to_xkb("00000809"), ("gb", None));
        assert_eq!(klid_to_xkb("00000411"), ("jp", None));
        assert_eq!(klid_to_xkb("00000804"), ("us", None));
    }

    #[test]
    fn wlan_xml_parses_wpa2_open_and_rejects_enterprise_or_encrypted() {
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
        assert!(cfg.hidden);
        assert!(cfg.inherited_from_windows);

        let encrypted = wpa2.replace(
            "<protected>false</protected>",
            "<protected>true</protected>",
        );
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
        assert!(!cfg.hidden);
    }

    #[test]
    fn diskpart_caps_large_usb_to_32gb_fat32() {
        let (s_small, _) = build_diskpart_script(2, 16 * 1024 * MIB, "GOFORLINUX");
        assert!(s_small.contains("select disk 2\nclean\nconvert gpt\ncreate partition primary\n"));
        let (s_big, bytes) = build_diskpart_script(3, 128 * 1024 * MIB, "GOFORLINUX");
        assert!(
            s_big.contains("create partition primary size=32000\n"),
            "{s_big}"
        );
        assert_eq!(bytes, 32_000 * MIB);
    }
}
