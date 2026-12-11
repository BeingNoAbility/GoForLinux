//! NetworkManager keyfile (`.nmconnection`) generation for the pre-seeded Wi-Fi profile.

use gfl_schema::{WifiConfig, WifiSecurity};
use sha2::{Digest, Sha256};

/// Destination inside the target system (NetworkManager requires mode 0600, owner root).
pub const NM_CONNECTION_PATH: &str =
    "/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection";

/// Escape a GKeyFile string value (`\\`, `\n`, `\t`, `\r`, leading and trailing space).
fn keyfile_escape(s: &str) -> String {
    let total = s.chars().count();
    let mut out = String::with_capacity(s.len() + 4);
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ' ' if i == 0 || i + 1 == total => out.push_str("\\s"),
            c => out.push(c),
        }
    }
    out
}

/// Format an SSID for `[wifi] ssid=`.
///
/// Modern Ubuntu (24.04+/26.04) integrates NetworkManager with Netplan's keyfile parser,
/// which expects a UTF-8 string rather than NetworkManager's legacy `72;111;...;` byte-array
/// notation. However, `g_key_file_get_integer_list` treats any value consisting solely of
/// integers separated by `;` (including a single integer like `"204"` or whitespace-padded
/// `"12; 34"`) as a raw byte array! For those ambiguous numeric SSIDs (or control chars),
/// we emit the explicit byte-array notation so both GLib and NetworkManager decode the exact
/// ASCII digits.
fn format_ssid(ssid: &str) -> String {
    let trimmed = ssid.trim();
    let looks_like_int_list = !trimmed.is_empty()
        && trimmed
            .split(';')
            .filter(|tok| !tok.trim().is_empty())
            .all(|tok| tok.trim().parse::<i64>().is_ok());
    if ssid.chars().any(char::is_control) || looks_like_int_list {
        ssid.as_bytes().iter().map(|b| format!("{b};")).collect()
    } else {
        keyfile_escape(ssid)
    }
}

/// Deterministic RFC 4122-shaped UUID derived from the SSID (stable across re-generation).
fn connection_uuid(ssid: &str) -> String {
    let h = Sha256::digest(format!("goforlinux-wifi:{ssid}").as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h[..16]);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let x = hex::encode(b);
    format!(
        "{}-{}-{}-{}-{}",
        &x[0..8],
        &x[8..12],
        &x[12..16],
        &x[16..20],
        &x[20..32]
    )
}

/// Render a NetworkManager `.nmconnection` keyfile.
pub fn render_wifi_keyfile(wifi: &WifiConfig) -> String {
    let mut s = String::new();
    s.push_str("[connection]\n");
    s.push_str("id=GoForLinux Wi-Fi\n");
    s.push_str(&format!("uuid={}\n", connection_uuid(&wifi.ssid)));
    s.push_str("type=wifi\n");
    s.push_str("autoconnect=true\n");
    s.push_str("autoconnect-priority=10\n\n");
    s.push_str("[wifi]\n");
    s.push_str("mode=infrastructure\n");
    s.push_str(&format!("ssid={}\n", format_ssid(&wifi.ssid)));
    if wifi.hidden {
        s.push_str("hidden=true\n");
    }
    s.push('\n');
    let sec = wifi.effective_security();
    if let (WifiSecurity::WpaPsk | WifiSecurity::Wpa3Sae, Some(psk)) = (sec, &wifi.psk) {
        let mgmt = match sec {
            WifiSecurity::Wpa3Sae => "sae",
            _ => "wpa-psk",
        };
        s.push_str("[wifi-security]\n");
        s.push_str(&format!("key-mgmt={mgmt}\n"));
        s.push_str(&format!("psk={}\n\n", keyfile_escape(psk)));
    }
    s.push_str("[ipv4]\nmethod=auto\n\n[ipv6]\naddr-gen-mode=default\nmethod=auto\n\n[proxy]\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyfile_handles_hostile_ssid_trailing_spaces_and_wpa3_sae() {
        let w = WifiConfig {
            ssid: " Home Net \"5G\" ; ".into(),
            psk: Some(" pa\\ss;word ".into()),
            security: Some(WifiSecurity::Wpa3Sae),
            hidden: true,
            inherited_from_windows: false,
        };
        let k = render_wifi_keyfile(&w);
        assert!(k.contains("ssid=\\sHome Net \"5G\" ;\\s\n"), "{k}");
        assert!(k.contains("key-mgmt=sae\n"), "{k}");
        assert!(k.contains("psk=\\spa\\\\ss;word\\s\n"), "{k}");
        assert!(k.contains("hidden=true"));
        assert_eq!(connection_uuid("x"), connection_uuid("x"));
        assert_eq!(connection_uuid("x").len(), 36);
    }

    #[test]
    fn numeric_ssids_use_byte_list_encoding_to_avoid_glib_integer_list_ambiguity() {
        for numeric in ["204", "5", "12; 34"] {
            let w = WifiConfig {
                ssid: numeric.into(),
                psk: None,
                security: Some(WifiSecurity::Open),
                hidden: false,
                inherited_from_windows: false,
            };
            let k = render_wifi_keyfile(&w);
            let expected: String = numeric.as_bytes().iter().map(|b| format!("{b};")).collect();
            assert!(
                k.contains(&format!("ssid={expected}\n")),
                "numeric SSID `{numeric}` must encode as byte array:\n{k}"
            );
        }
    }

    #[test]
    fn open_network_has_no_security_section() {
        let w = WifiConfig {
            ssid: "Cafe".into(),
            psk: None,
            security: None,
            hidden: false,
            inherited_from_windows: false,
        };
        assert!(!render_wifi_keyfile(&w).contains("wifi-security"));
    }
}
