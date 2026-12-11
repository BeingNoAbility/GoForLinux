//! NetworkManager keyfile (`.nmconnection`) generation for the pre-seeded Wi-Fi profile.

use gfl_schema::WifiConfig;
use sha2::{Digest, Sha256};

/// Destination inside the target system (NetworkManager requires mode 0600, owner root).
pub const NM_CONNECTION_PATH: &str =
    "/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection";

/// Escape a GKeyFile string value (`\\`, `\n`, `\t`, `\r`, leading space).
fn keyfile_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ' ' if i == 0 => out.push_str("\\s"),
            c => out.push(c),
        }
    }
    out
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

/// Render a keyfile. The SSID is written as a byte list (`ssid=72;111;...;`) so any
/// character — spaces, quotes, `;`, non-ASCII — round-trips exactly.
pub fn render_wifi_keyfile(wifi: &WifiConfig) -> String {
    let ssid_bytes: String = wifi
        .ssid
        .as_bytes()
        .iter()
        .map(|b| format!("{b};"))
        .collect();
    let mut s = String::new();
    s.push_str("[connection]\n");
    s.push_str("id=GoForLinux Wi-Fi\n");
    s.push_str(&format!("uuid={}\n", connection_uuid(&wifi.ssid)));
    s.push_str("type=wifi\n");
    s.push_str("autoconnect=true\n");
    s.push_str("autoconnect-priority=10\n\n");
    s.push_str("[wifi]\n");
    s.push_str("mode=infrastructure\n");
    s.push_str(&format!("ssid={ssid_bytes}\n"));
    if wifi.hidden {
        s.push_str("hidden=true\n");
    }
    s.push('\n');
    if let Some(psk) = &wifi.psk {
        s.push_str("[wifi-security]\n");
        s.push_str("key-mgmt=wpa-psk\n");
        s.push_str(&format!("psk={}\n\n", keyfile_escape(psk)));
    }
    s.push_str("[ipv4]\nmethod=auto\n\n[ipv6]\naddr-gen-mode=default\nmethod=auto\n\n[proxy]\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyfile_handles_hostile_ssid_and_psk() {
        let w = WifiConfig {
            ssid: "Home Net \"5G\" $HOME;".into(),
            psk: Some(" pa\\ss;word".into()),
            hidden: true,
            inherited_from_windows: false,
        };
        let k = render_wifi_keyfile(&w);
        assert!(k.contains("ssid=72;111;109;101;32;"), "{k}");
        assert!(k.contains("psk=\\spa\\\\ss;word"), "{k}");
        assert!(k.contains("hidden=true"));
        assert!(!k.contains("$HOME"), "SSID must not appear as raw text");
        assert_eq!(connection_uuid("x"), connection_uuid("x"));
        assert_eq!(connection_uuid("x").len(), 36);
    }

    #[test]
    fn open_network_has_no_security_section() {
        let w = WifiConfig {
            ssid: "Cafe".into(),
            psk: None,
            hidden: false,
            inherited_from_windows: false,
        };
        assert!(!render_wifi_keyfile(&w).contains("wifi-security"));
    }
}
