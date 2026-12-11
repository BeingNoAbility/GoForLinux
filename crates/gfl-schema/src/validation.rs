//! Input validation, secret redaction and password hashing.
//!
//! Generated files are always rendered with proper escaping, but validation rejects
//! hostile or nonsensical input early so the UI can show precise, friendly errors.

use std::sync::LazyLock;

use regex::Regex;
use sha_crypt::{PasswordHasher, ShaCrypt};
use thiserror::Error;

use crate::intent::{ProxyMode, SafetyMode, UserIntent};
use crate::{SCHEMA_VERSION, catalog::is_valid_flatpak_id};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ValidationError {
    #[error("unsupported schema_version {found} (expected {expected})")]
    SchemaVersion { found: u32, expected: u32 },
    #[error("field `{field}`: {reason}")]
    Field { field: &'static str, reason: String },
    #[error("password hashing failed: {0}")]
    Hashing(String),
}

fn field(field: &'static str, reason: impl Into<String>) -> ValidationError {
    ValidationError::Field {
        field,
        reason: reason.into(),
    }
}

static USERNAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z_][a-z0-9_-]{0,31}$").expect("valid regex"));
static HOSTNAME_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$").expect("valid regex")
});
static LOCALE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z]{2,3}_[A-Z]{2}\.UTF-8$").expect("valid regex"));
static TIMEZONE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(UTC|[A-Z][A-Za-z_-]+(/[A-Z0-9][A-Za-z0-9_+-]+){1,2})$").expect("valid regex")
});
static XKB_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z]{2,8}$").expect("valid regex"));
static XKB_VARIANT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9_-]{1,32}$").expect("valid regex"));
static SHA512_CRYPT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\$6\$(rounds=[0-9]{4,9}\$)?[./A-Za-z0-9]{1,16}\$[./A-Za-z0-9]{86}$")
        .expect("valid regex")
});
static PROXY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(http|https|socks5h?)://[A-Za-z0-9._~%:@\[\]-]+(:[0-9]{1,5})?/?$")
        .expect("valid regex")
});

/// System accounts that must never be used as the primary user.
const RESERVED_USERNAMES: &[&str] = &[
    "root",
    "daemon",
    "bin",
    "sys",
    "sync",
    "games",
    "man",
    "lp",
    "mail",
    "news",
    "uucp",
    "proxy",
    "www-data",
    "backup",
    "list",
    "irc",
    "nobody",
    "systemd-network",
    "admin",
    "ubuntu",
    "fedora",
    "liveuser",
    "lightdm",
    "gdm",
    "sddm",
    "adm",
    "wheel",
    "sudo",
    "messagebus",
    "polkitd",
    "avahi",
    "colord",
    "pulse",
    "rtkit",
    "flatpak",
];

fn has_control_chars(s: &str) -> bool {
    s.chars().any(|c| c.is_control())
}

pub fn validate_username(username: &str) -> Result<(), ValidationError> {
    if !USERNAME_RE.is_match(username) {
        return Err(field(
            "identity.username",
            "must start with a lowercase letter or `_` and contain only a-z, 0-9, `_`, `-` (max 32)",
        ));
    }
    if RESERVED_USERNAMES.contains(&username) {
        return Err(field(
            "identity.username",
            format!("`{username}` is a reserved system account name"),
        ));
    }
    Ok(())
}

/// RFC 1123 hostname (single label preferred; dotted FQDN allowed, max 63 per label).
pub fn validate_hostname(hostname: &str) -> Result<(), ValidationError> {
    if hostname.is_empty() || hostname.len() > 253 {
        return Err(field("identity.hostname", "must be 1-253 characters"));
    }
    if !hostname.split('.').all(|l| HOSTNAME_LABEL_RE.is_match(l)) {
        return Err(field(
            "identity.hostname",
            "only letters, digits and `-` are allowed; labels cannot start or end with `-`",
        ));
    }
    Ok(())
}

/// `true` if `s` looks like a SHA-512 crypt hash (`$6$[rounds=N$]salt$hash`).
pub fn is_sha512_crypt(s: &str) -> bool {
    SHA512_CRYPT_RE.is_match(s)
}

/// Hash a plain-text password with salted SHA-512 crypt (`$6$...`), compatible with
/// `/etc/shadow`, Subiquity `identity.password` and Kickstart `--iscrypted`.
///
/// The plain-text value is only borrowed; callers should drop it right after.
pub fn hash_password_sha512(plain: &str) -> Result<String, ValidationError> {
    if plain.chars().count() < 4 {
        return Err(field("password", "must be at least 4 characters"));
    }
    if plain.len() > 1024 {
        return Err(field("password", "is unreasonably long"));
    }
    let mut salt = [0u8; 12];
    getrandom::fill(&mut salt).map_err(|e| ValidationError::Hashing(e.to_string()))?;
    let hash = ShaCrypt::SHA512
        .hash_password_with_salt(plain.as_bytes(), &salt)
        .map_err(|e| ValidationError::Hashing(e.to_string()))?;
    Ok(hash.as_str().to_string())
}

impl UserIntent {
    /// Validate every field and return *all* problems (for friendly UI messages).
    pub fn validate(&self) -> Result<(), Vec<ValidationError>> {
        let mut errs = Vec::new();
        let mut push = |r: Result<(), ValidationError>| {
            if let Err(e) = r {
                errs.push(e);
            }
        };

        if self.schema_version != SCHEMA_VERSION {
            push(Err(ValidationError::SchemaVersion {
                found: self.schema_version,
                expected: SCHEMA_VERSION,
            }));
        }
        if self.target.distro_id.trim().is_empty() {
            push(Err(field("target.distro_id", "must not be empty")));
        }

        // Identity
        let id = &self.identity;
        push(validate_username(&id.username));
        push(validate_hostname(&id.hostname));
        if id.display_name.trim().is_empty() || id.display_name.chars().count() > 64 {
            push(Err(field(
                "identity.display_name",
                "must be 1-64 characters",
            )));
        }
        if has_control_chars(&id.display_name) || id.display_name.contains([':', '"', '\\']) {
            push(Err(field(
                "identity.display_name",
                "must not contain control characters, `:`, `\"` or `\\`",
            )));
        }
        if !is_sha512_crypt(&id.password_sha512) {
            push(Err(field(
                "identity.password_sha512",
                "must be a SHA-512 crypt hash ($6$...); never store plain-text passwords",
            )));
        }

        // Localization
        let loc = &self.localization;
        if !LOCALE_RE.is_match(&loc.locale) {
            push(Err(field(
                "localization.locale",
                "expected e.g. `en_US.UTF-8`",
            )));
        }
        if !TIMEZONE_RE.is_match(&loc.timezone) {
            push(Err(field(
                "localization.timezone",
                "expected an IANA zone, e.g. `Europe/Berlin`",
            )));
        }
        if !XKB_RE.is_match(&loc.keyboard_layout) {
            push(Err(field(
                "localization.keyboard_layout",
                "expected an XKB layout, e.g. `us`, `de`",
            )));
        }
        if let Some(v) = &loc.keyboard_variant
            && !XKB_VARIANT_RE.is_match(v)
        {
            push(Err(field(
                "localization.keyboard_variant",
                "invalid XKB variant",
            )));
        }

        // Network
        if let Some(wifi) = &self.network.wifi {
            let n = wifi.ssid.len();
            if n == 0 || n > 32 {
                push(Err(field("network.wifi.ssid", "must be 1-32 bytes")));
            }
            if has_control_chars(&wifi.ssid) {
                push(Err(field(
                    "network.wifi.ssid",
                    "must not contain control characters",
                )));
            }
            if let Some(psk) = &wifi.psk {
                let hex64 = psk.len() == 64 && psk.chars().all(|c| c.is_ascii_hexdigit());
                let ascii =
                    (8..=63).contains(&psk.len()) && psk.chars().all(|c| (' '..='~').contains(&c));
                if !(hex64 || ascii) {
                    push(Err(field(
                        "network.wifi.psk",
                        "must be 8-63 printable ASCII characters or 64 hex digits",
                    )));
                }
            }
        }
        let proxy = &self.network.proxy;
        if proxy.mode == ProxyMode::Manual {
            if proxy.http_url.is_none() && proxy.https_url.is_none() {
                push(Err(field(
                    "network.proxy",
                    "manual mode needs http_url and/or https_url",
                )));
            }
            for u in [&proxy.http_url, &proxy.https_url].into_iter().flatten() {
                if !PROXY_RE.is_match(u) {
                    push(Err(field(
                        "network.proxy",
                        format!("invalid proxy URL `{u}`"),
                    )));
                }
            }
        }
        if has_control_chars(&proxy.no_proxy) || proxy.no_proxy.contains([' ', '"', '\'', '$', '`'])
        {
            push(Err(field(
                "network.proxy.no_proxy",
                "comma-separated hosts only",
            )));
        }

        // Mirrors: must be plain https/http URLs without shell metacharacters.
        let m = &self.mirrors;
        for u in m
            .iso
            .iter()
            .chain(&m.pkg)
            .chain(&m.rpmfusion)
            .chain(&m.flathub)
        {
            if !is_safe_url(u) {
                push(Err(field("mirrors", format!("invalid mirror URL `{u}`"))));
            }
        }

        // Software
        for id in &self.software.flatpak_ids {
            if !is_valid_flatpak_id(id) {
                push(Err(field(
                    "software.flatpak_ids",
                    format!("invalid Flatpak id `{id}`"),
                )));
            }
        }
        for id in self
            .software
            .curated_ids
            .iter()
            .chain(&self.software.preset_ids)
        {
            if id.is_empty()
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                push(Err(field("software", format!("invalid curated id `{id}`"))));
            }
        }

        // Zero-touch wipe + auto-login would hand an unlocked, freshly wiped machine to
        // whoever boots it; require a password prompt in that mode.
        if self.target.safety_mode == SafetyMode::FullWipeUnattended && id.auto_login {
            push(Err(field(
                "identity.auto_login",
                "auto-login cannot be combined with full_wipe_unattended",
            )));
        }

        if errs.is_empty() { Ok(()) } else { Err(errs) }
    }

    /// A copy safe for logs: Wi-Fi passphrase, password hash and proxy credentials masked.
    pub fn redacted(&self) -> UserIntent {
        let mut c = self.clone();
        c.identity.password_sha512 = "<redacted>".into();
        if let Some(w) = c.network.wifi.as_mut()
            && w.psk.is_some()
        {
            w.psk = Some("<redacted>".into());
        }
        for u in [
            &mut c.network.proxy.http_url,
            &mut c.network.proxy.https_url,
        ]
        .into_iter()
        .flatten()
        {
            if let Some((scheme, rest)) = u.split_once("://")
                && let Some((_, host)) = rest.rsplit_once('@')
            {
                *u = format!("{scheme}://<redacted>@{host}");
            }
        }
        c
    }
}

/// http(s) URL without whitespace, quotes or shell metacharacters.
pub fn is_safe_url(u: &str) -> bool {
    (u.starts_with("https://") || u.starts_with("http://"))
        && u.len() <= 2048
        && u.chars()
            .all(|c| c.is_ascii_graphic() && !"\"'`$\\;|&<>(){}*!".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha_crypt::PasswordVerifier;

    #[test]
    fn usernames() {
        assert!(validate_username("alex").is_ok());
        assert!(validate_username("_svc-1").is_ok());
        assert!(validate_username("Alex").is_err());
        assert!(validate_username("1alex").is_err());
        assert!(validate_username("root").is_err());
        assert!(validate_username("ubuntu").is_err());
        assert!(validate_username("a;rm").is_err());
        assert!(validate_username(&"a".repeat(33)).is_err());
    }

    #[test]
    fn hostnames() {
        assert!(validate_hostname("alex-linux").is_ok());
        assert!(validate_hostname("pc1.home.lan").is_ok());
        assert!(validate_hostname("-bad").is_err());
        assert!(validate_hostname("bad_name").is_err());
        assert!(validate_hostname("").is_err());
    }

    #[test]
    fn password_hash_roundtrip() {
        let h = hash_password_sha512("correct horse").unwrap();
        assert!(h.starts_with("$6$"), "{h}");
        assert!(is_sha512_crypt(&h), "{h}");
        assert!(!h.contains("correct horse"));
        ShaCrypt::SHA512
            .verify_password(b"correct horse", h.as_str())
            .expect("hash must verify");
        assert!(
            ShaCrypt::SHA512
                .verify_password(b"wrong", h.as_str())
                .is_err()
        );
        // Salted: two hashes of the same password differ.
        assert_ne!(h, hash_password_sha512("correct horse").unwrap());
        assert!(hash_password_sha512("abc").is_err());
    }

    #[test]
    fn interoperates_with_openssl_passwd() {
        // Generated with: openssl passwd -6 -salt GoForLinuxSalt1 goforlinux
        let openssl = "$6$GoForLinuxSalt1$rOSFkZBTX7k4.ssVoQE3FW2fg58Pfc.QY7fbcwIoUOQ35p3vDkb1PnByix4kGGmax3oj7EtbCZ1QKHnlo/oeC0";
        assert!(is_sha512_crypt(openssl));
        ShaCrypt::SHA512
            .verify_password(b"goforlinux", openssl)
            .expect("glibc/openssl-compatible SHA-512 crypt");
    }

    #[test]
    fn safe_urls() {
        assert!(is_safe_url("https://mirrors.mit.edu/ubuntu"));
        assert!(!is_safe_url("https://evil.example/$(reboot)"));
        assert!(!is_safe_url("ftp://x"));
        assert!(!is_safe_url("https://a b"));
    }
}
