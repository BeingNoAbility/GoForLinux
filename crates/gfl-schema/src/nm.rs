//! NetworkManager keyfile (`.nmconnection`) generation shared between `gfl-adapter` and `gfl-agent`.

use sha2::{Digest, Sha256};

use crate::{WifiConfig, WifiSecurity};

/// Destination inside the target system (NetworkManager requires mode 0600, owner root).
pub const NM_CONNECTION_PATH: &str =
    "/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection";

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
