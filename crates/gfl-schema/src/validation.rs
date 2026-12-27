//! Input validation, secret redaction and password hashing.

use std::sync::LazyLock;

use regex::Regex;
use sha_crypt::{PasswordHasher as _, ShaCrypt};
use thiserror::Error;
use url::{Host, Url};
use yescrypt::Yescrypt;

use crate::SCHEMA_VERSION;
use crate::catalog::{is_safe_distro_id, is_valid_flatpak_id};
use crate::intent::{OutputMode, ProxyMode, SafetyMode, UserIntent, WifiSecurity};
use crate::l2g::{L2G_MAX_SHARED_EXFAT_GIB, L2G_MIN_SHARED_EXFAT_GIB};
use crate::personalization::{is_valid_git_email, is_valid_git_name};
use crate::recipe::{MAX_RECIPE_CURATED_IDS, MAX_RECIPE_FLATPAK_IDS, MAX_RECIPE_PRESET_IDS};

pub const MAX_SSH_AUTHORIZED_KEYS: usize = 16;
pub const MAX_NO_PROXY_LEN: usize = 1024;

pub fn is_valid_no_proxy(s: &str) -> bool {
    s.len() <= MAX_NO_PROXY_LEN
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'.' | b'_' | b':' | b',' | b'/' | b'*' | b'-' | b'[' | b']'
                )
        })
}

const ALLOWED_SSH_KEY_TYPES: &[&str] = &[
    "ssh-ed25519",
    "ssh-rsa",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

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
static LOCALE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(C\.UTF-8|[a-z]{2,3}_[A-Z]{2}\.UTF-8(@[a-z0-9]+)?)$").expect("valid regex")
});
static TIMEZONE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(UTC|GMT|Etc/(UTC|GMT([+-][0-9]{1,2})?)|[A-Z][A-Za-z_-]+(/[A-Z0-9][A-Za-z0-9_+-]*){1,2})$")
        .expect("valid regex")
});
static XKB_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z]{2,8}$").expect("valid regex"));
static XKB_VARIANT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9_-]{1,32}$").expect("valid regex"));
static SHA512_CRYPT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\$6\$(rounds=[0-9]{4,9}\$)?[./A-Za-z0-9]{1,16}\$[./A-Za-z0-9]{86}$")
        .expect("valid regex")
});
static YESCRYPT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\$y\$[./A-Za-z0-9]{3,16}\$[./A-Za-z0-9]{16,86}\$[./A-Za-z0-9]{32,86}$")
        .expect("valid regex")
});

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
    "plasmalogin",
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
    s.chars().any(char::is_control)
}

pub fn is_valid_timezone(tz: &str) -> bool {
    TIMEZONE_RE.is_match(tz)
}

pub fn is_valid_ssh_public_key(line: &str) -> bool {
    if has_control_chars(line) {
        return false;
    }
    let trimmed = line.trim();
    if trimmed.len() < 32 || trimmed.len() > 4096 {
        return false;
    }
    let Some((algo, rest)) = trimmed.split_once(' ') else {
        return false;
    };
    if !ALLOWED_SSH_KEY_TYPES.contains(&algo) {
        return false;
    }
    let rest = rest.trim_start_matches(' ');
    let (blob, comment_opt) = match rest.split_once(' ') {
        Some((b, c)) => (b, Some(c.trim())),
        None => (rest, None),
    };
    if blob.len() < 16 || blob.len() > 3800 || !blob.len().is_multiple_of(4) {
        return false;
    }
    let without_pad = blob.trim_end_matches('=');
    let pad_len = blob.len() - without_pad.len();
    if pad_len > 2
        || without_pad.is_empty()
        || !without_pad
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/')
    {
        return false;
    }
    if let Some(comment) = comment_opt
        && (comment.chars().count() > 128 || comment.contains(['"', '\'', '`', '$', '\\', ';']))
    {
        return false;
    }
    true
}

fn parse_proxy_url(u: &str) -> Option<Url> {
    let trimmed = u.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();
    if !matches!(
        scheme_lower.as_str(),
        "http" | "https" | "socks5" | "socks5h"
    ) {
        return None;
    }
    let normalized = if matches!(scheme_lower.as_str(), "socks5" | "socks5h") {
        format!("http://{rest}")
    } else {
        format!("{scheme_lower}://{rest}")
    };
    Url::parse(&normalized).ok()
}

fn is_host_only_ipv4(ip: std::net::Ipv4Addr) -> bool {
    ip.is_loopback() || ip.octets()[0] == 0 || ip.is_link_local()
}

fn is_host_only_host(host: Option<Host<&str>>) -> bool {
    match host {
        Some(Host::Ipv4(ip)) => is_host_only_ipv4(ip),
        Some(Host::Ipv6(ip)) => {
            if ip.is_loopback() || ip.is_unspecified() {
                return true;
            }
            let segs = ip.segments();
            if (segs[0] & 0xffc0) == 0xfe80 {
                return true;
            }
            if let Some(v4) = ip.to_ipv4_mapped()
                && is_host_only_ipv4(v4)
            {
                return true;
            }
            if segs[0..6] == [0; 6] {
                let v4 = std::net::Ipv4Addr::new(
                    (segs[6] >> 8) as u8,
                    (segs[6] & 0xff) as u8,
                    (segs[7] >> 8) as u8,
                    (segs[7] & 0xff) as u8,
                );
                if is_host_only_ipv4(v4) {
                    return true;
                }
            }
            false
        }
        Some(Host::Domain(d)) => {
            let lower = d.trim_end_matches('.').to_ascii_lowercase();
            matches!(
                lower.as_str(),
                "localhost"
                    | "localhost.localdomain"
                    | "localhost4"
                    | "localhost4.localdomain4"
                    | "localhost6"
                    | "localhost6.localdomain6"
                    | "ip6-localhost"
                    | "ip6-loopback"
                    | "host.docker.internal"
                    | "host.containers.internal"
            ) || lower.ends_with(".localhost")
                || lower.ends_with(".localhost.localdomain")
        }
        None => false,
    }
}

pub fn is_host_only_proxy_url(u: &str) -> bool {
    parse_proxy_url(u).is_some_and(|p| is_host_only_host(p.host()))
}

pub fn is_host_only_url(u: &str) -> bool {
    Url::parse(u.trim()).is_ok_and(|p| is_host_only_host(p.host()))
}

pub fn is_routable_target_proxy_url(u: &str) -> bool {
    is_valid_proxy_url(u) && !is_host_only_proxy_url(u)
}

pub fn redact_proxy_url_credentials(u: &str) -> String {
    if let Some((scheme, rest)) = u.split_once("://") {
        if let Some((_, host)) = rest.rsplit_once('@') {
            return format!("{scheme}://***:***@{host}");
        }
        return u.to_string();
    }
    if let Some((_, host)) = u.rsplit_once('@') {
        format!("***:***@{host}")
    } else {
        u.to_string()
    }
}

pub fn is_valid_proxy_url(u: &str) -> bool {
    if u.is_empty()
        || u.len() > 1024
        || !u
            .chars()
            .all(|c| c.is_ascii_graphic() && !"\"'`$\\;|&<>(){}*!#?".contains(c))
    {
        return false;
    }
    let Some((scheme, rest)) = u.split_once("://") else {
        return false;
    };
    if !matches!(scheme, "http" | "https" | "socks5" | "socks5h") {
        return false;
    }
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    if authority.is_empty() || authority.contains('/') {
        return false;
    }
    if let Some(at_idx) = authority.find('@')
        && (at_idx == 0 || authority[at_idx + 1..].contains('@'))
    {
        return false;
    }
    let Some(parsed) = parse_proxy_url(u) else {
        return false;
    };
    if parsed.query().is_some() || parsed.fragment().is_some() || !matches!(parsed.path(), "" | "/")
    {
        return false;
    }
    if parsed.port() == Some(0) {
        return false;
    }
    if let Some((_, tail)) = authority.rsplit_once(':')
        && !tail.contains(']')
        && !tail.contains('@')
        && (tail.is_empty() || tail == "0")
    {
        return false;
    }
    match parsed.host() {
        Some(Host::Domain(d)) => {
            !d.is_empty()
                && d.split('.')
                    .all(|l| !l.is_empty() && HOSTNAME_LABEL_RE.is_match(l))
        }
        Some(Host::Ipv4(_) | Host::Ipv6(_)) => true,
        None => false,
    }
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

pub fn is_sha512_crypt(s: &str) -> bool {
    SHA512_CRYPT_RE.is_match(s)
}

/// Accept either `$6$` SHA-512 crypt or `$y$` yescrypt shadow hashes.
pub fn is_password_crypt_hash(s: &str) -> bool {
    SHA512_CRYPT_RE.is_match(s) || YESCRYPT_RE.is_match(s)
}

/// Production SHA-512 crypt rounds (`$6$rounds=100000$...`), retained for legacy/Web Recipe
/// Studio compatibility; native Desktop & CLI default to memory-hard `$y$` yescrypt via
/// [`hash_password_yescrypt`].
pub const PASSWORD_SHA512_ROUNDS: u32 = 100_000;

/// Hash a user login password using pure-Rust memory-hard `$y$` yescrypt (`Params::default()`,
/// `N=4096, r=32, p=1` -> `$y$j9T$...`, matching Ubuntu 26.04 `libxcrypt` / `pam_unix` defaults)
/// so offline cracking of `P1/user-data` cannot bypass `secrets.age` Argon2id memory hardness.
pub fn hash_password_yescrypt(plain: &str) -> Result<String, ValidationError> {
    if plain.chars().count() < 4 {
        return Err(field("password", "must be at least 4 characters"));
    }
    if plain.len() > 1024 {
        return Err(field("password", "is unreasonably long"));
    }
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| ValidationError::Hashing(e.to_string()))?;
    let hash = Yescrypt::default()
        .hash_password_with_salt(plain.as_bytes(), &salt)
        .map_err(|e| ValidationError::Hashing(e.to_string()))?;
    let encoded = hash.as_str().to_string();
    if !is_password_crypt_hash(&encoded) {
        return Err(ValidationError::Hashing(
            "generated yescrypt hash did not match expected $y$ format".into(),
        ));
    }
    Ok(encoded)
}

/// Default GoForLinux password hasher (memory-hard `$y$` yescrypt).
pub fn hash_password(plain: &str) -> Result<String, ValidationError> {
    hash_password_yescrypt(plain)
}

pub fn hash_password_sha512(plain: &str) -> Result<String, ValidationError> {
    if plain.chars().count() < 4 {
        return Err(field("password", "must be at least 4 characters"));
    }
    if plain.len() > 1024 {
        return Err(field("password", "is unreasonably long"));
    }
    let mut salt = [0u8; 12];
    getrandom::fill(&mut salt).map_err(|e| ValidationError::Hashing(e.to_string()))?;
    let params = sha_crypt::Params::new(PASSWORD_SHA512_ROUNDS)
        .map_err(|e| ValidationError::Hashing(e.to_string()))?;
    let hasher = ShaCrypt::new(sha_crypt::Algorithm::Sha512Crypt, params);
    let hash = hasher
        .hash_password_with_salt(plain.as_bytes(), &salt)
        .map_err(|e| ValidationError::Hashing(e.to_string()))?;
    Ok(hash.as_str().to_string())
}

impl UserIntent {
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
        if !is_safe_distro_id(&self.target.distro_id) {
            push(Err(field(
                "target.distro_id",
                format!("invalid distro id `{}`", self.target.distro_id),
            )));
        }

        let id = &self.identity;
        push(validate_username(&id.username));
        push(validate_hostname(&id.hostname));
        if id.display_name.trim().is_empty() || id.display_name.chars().count() > 64 {
            push(Err(field(
                "identity.display_name",
                "must be 1-64 characters",
            )));
        }
        if has_control_chars(&id.display_name)
            || id.display_name.contains([':', '"', '\\', '$', '`'])
        {
            push(Err(field(
                "identity.display_name",
                "must not contain control characters, `:`, `\"`, `\\`, `$` or `` ` ``",
            )));
        }
        if !is_password_crypt_hash(&id.password_sha512) {
            push(Err(field(
                "identity.password_sha512",
                "must be a crypt hash ($y$... or $6$...); never store plain-text passwords",
            )));
        }
        if id.ssh_authorized_keys.len() > MAX_SSH_AUTHORIZED_KEYS {
            push(Err(field(
                "identity.ssh_authorized_keys",
                format!("at most {MAX_SSH_AUTHORIZED_KEYS} SSH public keys are allowed"),
            )));
        }
        for key in &id.ssh_authorized_keys {
            if !is_valid_ssh_public_key(key) {
                push(Err(field(
                    "identity.ssh_authorized_keys",
                    "must be single-line OpenSSH public keys without authorized_keys options",
                )));
                break;
            }
        }
        if let Some(name) = id
            .git_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && !is_valid_git_name(name)
        {
            push(Err(field(
                "identity.git_name",
                "must be 1-128 chars without control or INI syntax characters (`[`, `]`, `=`)",
            )));
        }
        if let Some(email) = id
            .git_email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && !is_valid_git_email(email)
        {
            push(Err(field(
                "identity.git_email",
                "must be a valid single-line email address without whitespace or INI characters",
            )));
        }

        let loc = &self.localization;
        if !LOCALE_RE.is_match(&loc.locale) {
            push(Err(field(
                "localization.locale",
                "expected e.g. `en_US.UTF-8`",
            )));
        }
        if !is_valid_timezone(&loc.timezone) {
            push(Err(field("localization.timezone", "expected an IANA zone")));
        }
        if !XKB_RE.is_match(&loc.keyboard_layout) {
            push(Err(field(
                "localization.keyboard_layout",
                "expected an XKB layout",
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

        if let Some(wifi) = &self.network.wifi {
            let n = wifi.ssid.len();
            if n == 0 || n > 32 || has_control_chars(&wifi.ssid) {
                push(Err(field(
                    "network.wifi.ssid",
                    "must be 1-32 non-control bytes",
                )));
            }
            match (wifi.effective_security(), &wifi.psk) {
                (WifiSecurity::Open, Some(_)) => {
                    push(Err(field(
                        "network.wifi.psk",
                        "open Wi-Fi must not include a passphrase",
                    )));
                }
                (WifiSecurity::WpaPsk | WifiSecurity::Wpa3Sae, None) => {
                    push(Err(field(
                        "network.wifi.psk",
                        "secured Wi-Fi requires a passphrase",
                    )));
                }
                (_, Some(psk)) => {
                    let hex64 = psk.len() == 64 && psk.chars().all(|c| c.is_ascii_hexdigit());
                    let valid_utf8 = (8..=63).contains(&psk.len()) && !has_control_chars(psk);
                    if !(hex64 || valid_utf8) {
                        push(Err(field(
                            "network.wifi.psk",
                            "must be 8-63 printable characters or 64 hex digits",
                        )));
                    }
                }
                (WifiSecurity::Open, None) => {}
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
                if !is_valid_proxy_url(u) {
                    push(Err(field(
                        "network.proxy",
                        format!("invalid proxy URL `{}`", redact_proxy_url_credentials(u)),
                    )));
                }
            }
            if proxy.apply_to_target
                && [&proxy.http_url, &proxy.https_url]
                    .into_iter()
                    .flatten()
                    .any(|u| is_valid_proxy_url(u) && is_host_only_proxy_url(u))
            {
                push(Err(field(
                    "network.proxy.apply_to_target",
                    "host loopback or link-local proxy addresses cannot be applied to the target Linux OS",
                )));
            }
        }
        if !is_valid_no_proxy(&proxy.no_proxy) {
            push(Err(field(
                "network.proxy.no_proxy",
                "comma-separated hosts/CIDRs only (<= 1024 chars)",
            )));
        }

        let m = &self.mirrors;
        for u in m.iso.iter().chain(&m.pkg) {
            if !is_safe_url(u) || is_host_only_url(u) {
                push(Err(field(
                    "mirrors",
                    format!("invalid mirror URL `{}`", redact_proxy_url_credentials(u)),
                )));
            }
        }
        for u in &m.flathub {
            if !u.starts_with("https://") || !is_safe_url(u) || is_host_only_url(u) {
                push(Err(field(
                    "mirrors",
                    format!(
                        "flathub mirror URL `{}` must be a routable HTTPS URL",
                        redact_proxy_url_credentials(u)
                    ),
                )));
            }
        }

        if self.software.preset_ids.len() > MAX_RECIPE_PRESET_IDS {
            push(Err(field("software.preset_ids", "too many presets")));
        }
        if self.software.curated_ids.len() > MAX_RECIPE_CURATED_IDS {
            push(Err(field("software.curated_ids", "too many curated apps")));
        }
        if self.software.flatpak_ids.len() > MAX_RECIPE_FLATPAK_IDS {
            push(Err(field("software.flatpak_ids", "too many Flatpak apps")));
        }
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
                || id.len() > 64
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                push(Err(field("software", format!("invalid curated id `{id}`"))));
            }
        }

        if self.target.safety_mode == SafetyMode::FullWipeUnattended
            && self.output.mode != OutputMode::LinuxToGo
            && id.auto_login
        {
            push(Err(field(
                "identity.auto_login",
                "auto-login cannot be combined with full_wipe_unattended",
            )));
        }

        if self.output.mode == OutputMode::LinuxToGo
            && !(L2G_MIN_SHARED_EXFAT_GIB..=L2G_MAX_SHARED_EXFAT_GIB)
                .contains(&self.output.togo_shared_exfat_gib)
        {
            push(Err(field(
                "output.togo_shared_exfat_gib",
                format!(
                    "must be between {L2G_MIN_SHARED_EXFAT_GIB} and {L2G_MAX_SHARED_EXFAT_GIB} GiB"
                ),
            )));
        }

        if errs.is_empty() { Ok(()) } else { Err(errs) }
    }

    pub fn redacted(&self) -> UserIntent {
        let mut c = self.clone();
        c.identity.password_sha512 = "<redacted>".into();
        if c.identity.git_name.is_some() {
            c.identity.git_name = Some("<redacted>".into());
        }
        if c.identity.git_email.is_some() {
            c.identity.git_email = Some("<redacted>".into());
        }
        for key in &mut c.identity.ssh_authorized_keys {
            *key = "<redacted-ssh-key>".into();
        }
        if let Some(w) = c.network.wifi.as_mut()
            && w.psk.is_some()
        {
            w.psk = Some("<redacted>".into());
        }
        let redact_url = |u: &mut String| {
            if let Some((scheme, rest)) = u.split_once("://")
                && let Some((_, host)) = rest.rsplit_once('@')
            {
                *u = format!("{scheme}://<redacted>@{host}");
            }
        };
        for u in [
            &mut c.network.proxy.http_url,
            &mut c.network.proxy.https_url,
        ]
        .into_iter()
        .flatten()
        {
            redact_url(u);
        }
        for u in c
            .mirrors
            .iso
            .iter_mut()
            .chain(&mut c.mirrors.pkg)
            .chain(&mut c.mirrors.flathub)
        {
            redact_url(u);
        }
        c
    }
}

pub fn is_safe_url(u: &str) -> bool {
    if u.is_empty()
        || u.len() > 2048
        || !(u.starts_with("https://") || u.starts_with("http://"))
        || u.starts_with("https:///")
        || u.starts_with("http:///")
        || !u
            .chars()
            .all(|c| c.is_ascii_graphic() && !"\"'`$\\;|<>(){}*!#".contains(c))
    {
        return false;
    }
    let Ok(parsed) = Url::parse(u) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
        || parsed.port() == Some(0)
    {
        return false;
    }
    if parsed.path().contains(['[', ']']) || parsed.query().is_some_and(|q| q.contains(['[', ']']))
    {
        return false;
    }
    match parsed.host() {
        Some(Host::Domain(d)) => {
            !d.is_empty()
                && !d.contains("..")
                && d.split('.')
                    .all(|l| !l.is_empty() && HOSTNAME_LABEL_RE.is_match(l))
        }
        Some(Host::Ipv4(_) | Host::Ipv6(_)) => true,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha_crypt::PasswordVerifier as _;

    #[test]
    fn usernames_hostnames_and_passwords() {
        assert!(validate_username("alex").is_ok());
        assert!(validate_username("root").is_err());
        assert!(validate_username("ubuntu").is_err());
        assert!(validate_hostname("alex-linux").is_ok());
        assert!(validate_hostname("-bad").is_err());

        let yh = hash_password_yescrypt("correct horse").unwrap();
        assert!(yh.starts_with("$y$j9T$"), "{yh}");
        assert!(is_password_crypt_hash(&yh));
        Yescrypt::default()
            .verify_password(b"correct horse", yh.as_str())
            .unwrap();
        assert!(hash_password_yescrypt("abc").is_err());

        let h = hash_password_sha512("correct horse").unwrap();
        assert!(h.starts_with("$6$rounds=100000$"), "{h}");
        assert!(is_sha512_crypt(&h));
        assert!(is_password_crypt_hash(&h));
        ShaCrypt::SHA512
            .verify_password(b"correct horse", h.as_str())
            .unwrap();
        assert!(hash_password_sha512("abc").is_err());
    }

    #[test]
    fn host_only_proxy_and_secrets_stripping() {
        for host_only in [
            "http://127.0.0.1:7890",
            "http://[::1]:7890",
            "http://[::ffff:127.0.0.1]:7890",
            "http://169.254.169.254:8080",
            "http://localhost:7890",
            "http://host.docker.internal:7890",
        ] {
            assert!(is_host_only_proxy_url(host_only), "{host_only}");
            assert!(!is_routable_target_proxy_url(host_only), "{host_only}");
        }
        assert!(is_routable_target_proxy_url("http://192.168.1.2:7890"));

        let mut s = crate::plan::TargetPlanSecrets {
            wifi: None,
            proxy_http: Some("http://alice:pw@127.0.0.1:7890".into()),
            proxy_https: Some("  http://192.168.1.2:7890  ".into()),
            no_proxy: "localhost".into(),
        };
        assert_eq!(s.strip_host_only_proxies(), 1);
        assert!(s.proxy_http.is_none());
        assert_eq!(s.proxy_https.as_deref(), Some("http://192.168.1.2:7890"));
    }

    #[test]
    fn ssh_keys_and_no_proxy_reject_injection() {
        let ed = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl dev@pc";
        assert!(is_valid_ssh_public_key(ed));
        assert!(!is_valid_ssh_public_key(&format!("\n{ed}")));
        assert!(!is_valid_ssh_public_key(&format!("command=\"id\" {ed}")));
        assert!(is_valid_no_proxy(
            "localhost,127.0.0.1,::1,.corp.lan,10.0.0.0/8"
        ));
        assert!(!is_valid_no_proxy("localhost;rm -rf /"));
    }

    #[test]
    fn git_identity_validation_blocks_ini_injection() {
        assert!(is_valid_git_name("Alex Morgan"));
        assert!(is_valid_git_name("张三"));
        assert!(!is_valid_git_name(""));
        assert!(!is_valid_git_name("[core]\nsshCommand=id"));
        assert!(!is_valid_git_name("foo=bar"));
        assert!(is_valid_git_email("alex@example.com"));
        assert!(is_valid_git_email("dev+linux@sub.corp.org"));
        assert!(!is_valid_git_email("not-an-email"));
        assert!(!is_valid_git_email("a@b.com\n[core]"));
        assert!(!is_valid_git_email("a@b.com;evil"));
    }
}
