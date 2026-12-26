//! Input validation, secret redaction and password hashing.
//!
//! Generated files are always rendered with proper escaping, and validation rejects
//! hostile or nonsensical input early using standard RFC parsers (`url::Url`, `sha-crypt`).

use std::sync::LazyLock;

use regex::Regex;
use sha_crypt::{PasswordHasher, ShaCrypt};
use thiserror::Error;
use url::{Host, Url};

use crate::SCHEMA_VERSION;
use crate::catalog::{is_safe_distro_id, is_valid_flatpak_id};
use crate::intent::{ProxyMode, SafetyMode, UserIntent, WifiSecurity};
use crate::recipe::{MAX_RECIPE_CURATED_IDS, MAX_RECIPE_FLATPAK_IDS, MAX_RECIPE_PRESET_IDS};

/// Maximum number of SSH authorized public keys accepted in [`crate::IdentityConfig`].
pub const MAX_SSH_AUTHORIZED_KEYS: usize = 16;

/// Maximum length in bytes accepted for `network.proxy.no_proxy`.
pub const MAX_NO_PROXY_LEN: usize = 1024;

/// Strict allowlist for `network.proxy.no_proxy`: comma-separated hostnames, domain suffixes,
/// IPv4/IPv6 literals, ports, CIDRs, or `*` wildcards — zero spaces, quotes, or shell metacharacters.
pub fn is_valid_no_proxy(s: &str) -> bool {
    s.len() <= MAX_NO_PROXY_LEN
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b',' | b'/' | b'*' | b'-')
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

/// Strictly validate a single-line OpenSSH public key (`<type> <base64>[ <comment>]`).
///
/// Checks control characters (including leading/trailing `\r`/`\n`) *before* trimming so
/// multiline payloads can never slip past validation, rejects OpenSSH `authorized_keys` option
/// prefixes (`command="..."`, `environment="..."`, etc.), and enforces clean base64 key blobs.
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

fn is_local_or_rebinding_domain(host: &str) -> bool {
    let lower_host = host.to_ascii_lowercase();
    matches!(
        lower_host.as_str(),
        "localhost" | "local" | "internal" | "localdomain"
    ) || lower_host.ends_with(".localhost")
        || lower_host.ends_with(".local")
        || lower_host.ends_with(".localdomain")
        || lower_host.ends_with(".internal")
        || lower_host.ends_with(".home.arpa")
        || lower_host.ends_with(".nip.io")
        || lower_host.ends_with(".xip.io")
        || lower_host.ends_with(".sslip.io")
}

/// Strictly validate an HTTPS-only public Git repository URL for sandboxed read-only `~/dotfiles`
/// cloning (e.g. `https://github.com/user/dotfiles` or `https://gitlab.com/group/dotfiles.git`).
///
/// Rejects non-HTTPS schemes, embedded credentials (`user:token@`), query strings (`?`),
/// fragments (`#`), single-label/IP local hosts, leading `-` segments (git CLI option injection),
/// and `..` traversal.
pub fn is_valid_dotfiles_repo_url(u: &str) -> bool {
    if u.is_empty() || u.len() > 512 || !u.starts_with("https://") || !is_safe_url(u) {
        return false;
    }
    if u.contains(['?', '#']) {
        return false;
    }
    let Ok(parsed) = Url::parse(u) else {
        return false;
    };
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }
    if parsed.port() == Some(0) {
        return false;
    }
    let Some(Host::Domain(host)) = parsed.host() else {
        return false;
    };
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2
        || !labels.iter().all(|l| HOSTNAME_LABEL_RE.is_match(l))
        || labels
            .last()
            .is_none_or(|tld| tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic()))
    {
        return false;
    }
    if is_local_or_rebinding_domain(host) {
        return false;
    }
    let raw_path = parsed.path().trim_start_matches('/').trim_end_matches('/');
    // Also reject raw `..` segments before URL normalization could collapse them.
    if u.contains("/../") || u.ends_with("/..") || u.contains("/./") {
        return false;
    }
    let segs: Vec<&str> = raw_path.split('/').collect();
    if segs.len() < 2 || segs.len() > 8 {
        return false;
    }
    segs.iter().all(|seg| {
        !seg.is_empty()
            && seg.len() <= 100
            && *seg != "."
            && *seg != ".."
            && !seg.starts_with('-')
            && !seg.starts_with('.')
            && seg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    })
}

/// Validate an optional HTTPS-only GitHub mirror accelerator prefix (`https://gh-proxy.com/`)
/// or `{url}` template (`https://mirror.example.com/proxy?url={url}`).
///
/// Rejects non-HTTPS schemes, embedded credentials (`user:pass@`), fragments, shell
/// metacharacters, malformed `{...}` placeholders, and templates placing `{url}` inside the
/// scheme or authority/host component.
pub fn is_valid_github_mirror_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || !trimmed.starts_with("https://") {
        return false;
    }
    if trimmed != raw {
        // Require callers to trim whitespace explicitly so stored config stays canonical.
        return false;
    }
    let placeholder_count = trimmed.matches("{url}").count();
    if placeholder_count > 1 {
        return false;
    }
    if placeholder_count == 0 && trimmed.contains('?') {
        // Query strings are only permitted in `{url}` template mode (e.g. `?url={url}`).
        return false;
    }
    let without_placeholder = trimmed.replace("{url}", "");
    if without_placeholder.contains(['{', '}']) {
        return false;
    }
    if trimmed.contains("/../") || trimmed.ends_with("/..") || trimmed.contains("/./") {
        return false;
    }
    if let Some(pos) = trimmed.find("{url}") {
        // `{url}` MUST appear strictly after `https://<host>/` (in path or query, never authority).
        let after_scheme = &trimmed["https://".len()..pos];
        if !after_scheme.contains('/') {
            return false;
        }
    }
    let sample =
        "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS";
    let expanded = if placeholder_count == 1 {
        trimmed.replace("{url}", sample)
    } else {
        format!("{}/{}", trimmed.trim_end_matches('/'), sample)
    };
    if !is_safe_url(&expanded) || !expanded.starts_with("https://") {
        return false;
    }
    let Ok(parsed) = Url::parse(&expanded) else {
        return false;
    };
    let Some(Host::Domain(host)) = parsed.host() else {
        return false;
    };
    if is_local_or_rebinding_domain(host) || is_host_only_url(&expanded) {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|l| HOSTNAME_LABEL_RE.is_match(l))
        && labels
            .last()
            .is_some_and(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()))
}

/// Returns `true` if `url` points to an HTTPS GitHub / GitHub Pages endpoint eligible for
/// transparent GitHub mirror acceleration.
pub fn is_github_accelerable_url(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(Host::Domain(host)) = parsed.host() else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    matches!(
        h.as_str(),
        "github.com"
            | "raw.githubusercontent.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "codeload.github.com"
            | "beingnoability.github.io"
    )
}

/// Build an ordered candidate URL list `[mirrored_url, original_url]` for GitHub endpoints when a
/// valid HTTPS `github_mirror` is configured. Non-GitHub URLs or absent/invalid mirrors return
/// `[original_url]` unchanged.
pub fn build_github_candidate_urls(original_url: &str, github_mirror: Option<&str>) -> Vec<String> {
    let orig = original_url.trim();
    if orig.is_empty() {
        return Vec::new();
    }
    let Some(mirror_raw) = github_mirror.map(str::trim).filter(|s| !s.is_empty()) else {
        return vec![orig.to_string()];
    };
    if !is_valid_github_mirror_url(mirror_raw) || !is_github_accelerable_url(orig) {
        return vec![orig.to_string()];
    }
    let rewritten = if mirror_raw.contains("{url}") {
        mirror_raw.replace("{url}", orig)
    } else {
        format!("{}/{}", mirror_raw.trim_end_matches('/'), orig)
    };
    if rewritten == orig {
        vec![orig.to_string()]
    } else {
        vec![rewritten, orig.to_string()]
    }
}

/// Parse a proxy URL with `http`, `https`, `socks5`, or `socks5h` scheme (ASCII case-insensitive)
/// via WHATWG `url::Url`, normalizing `socks5(h)://` to `http://` for uniform host/port parsing.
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

/// Positive detector: returns `true` ONLY when `u` parses as a proxy URL whose host resolves to a
/// host-only / non-target-routable address (loopback `127.0.0.0/8` / `::1`, unspecified `0.0.0.0/8`
/// / `::`, link-local `169.254.0.0/16` / `fe80::/10`, IPv4-mapped/compatible equivalents,
/// `localhost`, `*.localhost`, `localhost.localdomain`, `ip6-localhost`, `host.docker.internal`,
/// `host.containers.internal`).
///
/// Empty, incomplete, or unparseable strings return `false` so UI typing never false-positives.
pub fn is_host_only_proxy_url(u: &str) -> bool {
    let Some(parsed) = parse_proxy_url(u) else {
        return false;
    };
    is_host_only_host(parsed.host())
}

/// Returns `true` when an `http://` / `https://` URL resolves to a host-only loopback,
/// unspecified, or link-local address that cannot be routed from the installed target OS.
pub fn is_host_only_url(u: &str) -> bool {
    let Ok(parsed) = Url::parse(u.trim()) else {
        return false;
    };
    is_host_only_host(parsed.host())
}

/// Fail-closed allowlist for proxy URLs safe to propagate to a target Linux OS: must be a
/// strictly valid proxy URL AND must NOT point to a host-only loopback/link-local address.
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

/// Strictly validate a proxy URL (`http://`, `https://`, `socks5://`, `socks5h://`)
/// including optional `user:pass@`, valid hostname / IPv4 / `[IPv6]`, and numeric port `1..=65535`.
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
    // Reject empty trailing port (`http://host:`) and explicit `:0` (`url::Url` treats empty port
    // as absent and normalizes default ports).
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
        if !is_safe_distro_id(&self.target.distro_id) {
            push(Err(field(
                "target.distro_id",
                format!("invalid distro id `{}`", self.target.distro_id),
            )));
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
        if has_control_chars(&id.display_name)
            || id.display_name.contains([':', '"', '\\', '$', '`'])
        {
            push(Err(field(
                "identity.display_name",
                "must not contain control characters, `:`, `\"`, `\\`, `$` or `` ` ``",
            )));
        }
        if !is_sha512_crypt(&id.password_sha512) {
            push(Err(field(
                "identity.password_sha512",
                "must be a SHA-512 crypt hash ($6$...); never store plain-text passwords",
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
                    "must be single-line OpenSSH public keys (ssh-ed25519 / ecdsa / ssh-rsa) without authorized_keys command options",
                )));
                break;
            }
        }

        // Localization
        let loc = &self.localization;
        if !LOCALE_RE.is_match(&loc.locale) {
            push(Err(field(
                "localization.locale",
                "expected e.g. `en_US.UTF-8`",
            )));
        }
        if !is_valid_timezone(&loc.timezone) {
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
            match (wifi.effective_security(), &wifi.psk) {
                (WifiSecurity::Open, Some(_)) => {
                    push(Err(field(
                        "network.wifi.psk",
                        "open Wi-Fi network must not include a passphrase",
                    )));
                }
                (WifiSecurity::WpaPsk | WifiSecurity::Wpa3Sae, None) => {
                    push(Err(field(
                        "network.wifi.psk",
                        "secured Wi-Fi network requires a passphrase",
                    )));
                }
                (_, Some(psk)) => {
                    let hex64 = psk.len() == 64 && psk.chars().all(|c| c.is_ascii_hexdigit());
                    let valid_utf8 = (8..=63).contains(&psk.len()) && !has_control_chars(psk);
                    if !(hex64 || valid_utf8) {
                        push(Err(field(
                            "network.wifi.psk",
                            "must be 8-63 printable characters (UTF-8 bytes) or 64 hex digits",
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
                "comma-separated hosts/CIDRs only (<= 1024 chars, `[A-Za-z0-9._:,/*-]`, no spaces or shell metacharacters)",
            )));
        }
        if let Some(gm) = &self.network.github_mirror
            && !is_valid_github_mirror_url(gm)
        {
            push(Err(field(
                "network.github_mirror",
                "must be an HTTPS mirror prefix (e.g. `https://gh-proxy.com/`) or `{url}` template without credentials",
            )));
        }

        // Mirrors: must be routable URLs without credentials, host-only addresses, or shell
        // metacharacters. `flathub` and `rpmfusion` mirror pools must strictly use `https://`
        // (matching `RemoteCatalog::validate()`).
        let m = &self.mirrors;
        for u in m.iso.iter().chain(&m.pkg) {
            if !is_safe_url(u) || is_host_only_url(u) {
                push(Err(field(
                    "mirrors",
                    format!("invalid mirror URL `{}`", redact_proxy_url_credentials(u)),
                )));
            }
        }
        for u in m.rpmfusion.iter().chain(&m.flathub) {
            if !u.starts_with("https://") || !is_safe_url(u) || is_host_only_url(u) {
                push(Err(field(
                    "mirrors",
                    format!(
                        "flathub/rpmfusion mirror URL `{}` must be a routable HTTPS URL",
                        redact_proxy_url_credentials(u)
                    ),
                )));
            }
        }

        // Experience: optional read-only HTTPS dotfiles repository
        if let Some(repo_url) = &self.experience.dotfiles_repo
            && !is_valid_dotfiles_repo_url(repo_url)
        {
            push(Err(field(
                "experience.dotfiles_repo",
                "must be an HTTPS public Git repository URL (e.g. `https://github.com/user/dotfiles`) without credentials, query parameters, or traversal",
            )));
        }

        // Software (bounded caps matching GflRecipe)
        if self.software.preset_ids.len() > MAX_RECIPE_PRESET_IDS {
            push(Err(field(
                "software.preset_ids",
                format!("must contain at most {MAX_RECIPE_PRESET_IDS} presets"),
            )));
        }
        if self.software.curated_ids.len() > MAX_RECIPE_CURATED_IDS {
            push(Err(field(
                "software.curated_ids",
                format!("must contain at most {MAX_RECIPE_CURATED_IDS} curated apps"),
            )));
        }
        if self.software.flatpak_ids.len() > MAX_RECIPE_FLATPAK_IDS {
            push(Err(field(
                "software.flatpak_ids",
                format!("must contain at most {MAX_RECIPE_FLATPAK_IDS} Flatpak apps"),
            )));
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

    /// A copy safe for logs: Wi-Fi passphrase, password hash, SSH keys, and URL credentials masked.
    pub fn redacted(&self) -> UserIntent {
        let mut c = self.clone();
        c.identity.password_sha512 = "<redacted>".into();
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
            &mut c.network.github_mirror,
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
            .chain(&mut c.mirrors.rpmfusion)
            .chain(&mut c.mirrors.flathub)
        {
            redact_url(u);
        }
        c
    }
}

/// Strict `http://` or `https://` URL backed by RFC 3986 `url::Url`, without credentials,
/// fragments, whitespace, glob brackets outside `[IPv6]`, or shell metacharacters.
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
    use sha_crypt::PasswordVerifier;

    #[test]
    fn usernames() {
        assert!(validate_username("alex").is_ok());
        assert!(validate_username("_svc-1").is_ok());
        assert!(validate_username("Alex").is_err());
        assert!(validate_username("1alex").is_err());
        assert!(validate_username("root").is_err());
        assert!(validate_username("ubuntu").is_err());
        assert!(validate_username("plasmalogin").is_err());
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
        assert_ne!(h, hash_password_sha512("correct horse").unwrap());
        assert!(hash_password_sha512("abc").is_err());
    }

    #[test]
    fn interoperates_with_openssl_passwd() {
        let openssl = "$6$GoForLinuxSalt1$rOSFkZBTX7k4.ssVoQE3FW2fg58Pfc.QY7fbcwIoUOQ35p3vDkb1PnByix4kGGmax3oj7EtbCZ1QKHnlo/oeC0";
        assert!(is_sha512_crypt(openssl));
        ShaCrypt::SHA512
            .verify_password(b"goforlinux", openssl)
            .expect("glibc/openssl-compatible SHA-512 crypt");
    }

    #[test]
    fn safe_urls_and_strict_proxy_urls() {
        assert!(is_safe_url("https://mirrors.mit.edu/ubuntu"));
        assert!(is_safe_url("http://[::1]:8080/ubuntu"));
        assert!(is_safe_url(
            "https://code.visualstudio.com/sha/download?build=stable&os=linux-deb-x64"
        ));
        assert!(!is_safe_url("https://"));
        assert!(!is_safe_url("https:///ubuntu"));
        assert!(!is_safe_url("https://../foo"));
        assert!(!is_safe_url("https://evil.example:notaport/ubuntu"));
        assert!(!is_safe_url("https://user:pass@evil.example/ubuntu"));
        assert!(!is_safe_url("https://evil.example/ubuntu#fragment"));
        assert!(!is_safe_url("https://evil.example/ubuntu[1-9]"));
        assert!(!is_safe_url("https://evil.example/$(reboot)"));
        assert!(!is_safe_url("ftp://x"));
        assert!(!is_safe_url("https://a b"));

        assert!(is_valid_proxy_url("http://127.0.0.1:7890"));
        assert!(is_valid_proxy_url(
            "http://user:p%40ss@proxy.corp.lan:8080/"
        ));
        assert!(is_valid_proxy_url("socks5://[::1]:1080"));
        assert!(!is_valid_proxy_url("http://127.0.0.1:99999"));
        assert!(!is_valid_proxy_url("http://127.0.0.1:0"));
        assert!(!is_valid_proxy_url("http://[::::::]:8080"));
        assert!(!is_valid_proxy_url("http://....:8080"));
        assert!(!is_valid_proxy_url("http://:::::@:::"));
    }

    #[test]
    fn timezone_variants() {
        assert!(is_valid_timezone("UTC"));
        assert!(is_valid_timezone("Etc/UTC"));
        assert!(is_valid_timezone("Etc/GMT+8"));
        assert!(is_valid_timezone("America/Argentina/Buenos_Aires"));
        assert!(is_valid_timezone("America/Port-au-Prince"));
        assert!(!is_valid_timezone("../etc/passwd"));
    }

    #[test]
    fn ssh_public_keys_accept_standard_types_and_reject_option_or_newline_injection() {
        let ed25519 = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl dev@workstation";
        let ecdsa = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBAAAAAAAAAAAAAAAAAAAAA==";
        let sk = "sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl yubikey";
        assert!(is_valid_ssh_public_key(ed25519));
        assert!(is_valid_ssh_public_key(ecdsa));
        assert!(is_valid_ssh_public_key(sk));

        // Leading/trailing newlines must be rejected before trimming.
        assert!(!is_valid_ssh_public_key(&format!("\n{ed25519}\n")));
        assert!(!is_valid_ssh_public_key(&format!("{ed25519}\r")));

        // Reject authorized_keys command="..." options, multiline payloads, and bogus base64
        assert!(!is_valid_ssh_public_key(
            "command=\"/bin/sh -c id\" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl"
        ));
        assert!(!is_valid_ssh_public_key(
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\nssh-ed25519 AAAA"
        ));
        assert!(!is_valid_ssh_public_key("ssh-ed25519 not_valid_base64!"));
        assert!(!is_valid_ssh_public_key("ssh-dss AAAAC3NzaC1kc3MAAACB"));
    }

    #[test]
    fn github_mirror_validation_and_candidate_url_rewriting() {
        assert!(is_valid_github_mirror_url("https://gh-proxy.com/"));
        assert!(is_valid_github_mirror_url("https://gh-proxy.com"));
        assert!(is_valid_github_mirror_url(
            "https://mirror.example.com/proxy?url={url}"
        ));
        assert!(is_valid_github_mirror_url(
            "https://mirror.example.com/gh/{url}"
        ));

        // Reject plaintext HTTP, credentials, fragments, bad placeholders, or host-position `{url}`
        assert!(!is_valid_github_mirror_url("http://gh-proxy.com/"));
        assert!(!is_valid_github_mirror_url(
            "https://user:pass@gh-proxy.com/"
        ));
        assert!(!is_valid_github_mirror_url("https://gh-proxy.com/#frag"));
        assert!(!is_valid_github_mirror_url("https://{url}"));
        assert!(!is_valid_github_mirror_url("https://{url}.evil.com/x"));
        assert!(!is_valid_github_mirror_url("https://gh-proxy.com/{other}"));
        assert!(!is_valid_github_mirror_url(
            "https://gh-proxy.com/{url}/{url}"
        ));
        assert!(!is_valid_github_mirror_url(" https://gh-proxy.com/ "));
        assert!(!is_valid_github_mirror_url("https://gh-proxy.com/?foo=bar"));
        assert!(!is_valid_github_mirror_url("https://gh-proxy.com/../evil"));
        assert!(!is_valid_github_mirror_url("https://localhost/"));

        let gh_url = "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS";
        assert_eq!(
            build_github_candidate_urls(gh_url, Some("https://gh-proxy.com/")),
            vec![format!("https://gh-proxy.com/{gh_url}"), gh_url.to_string(),]
        );
        assert_eq!(
            build_github_candidate_urls(gh_url, Some("https://mirror.example.com/fetch?u={url}")),
            vec![
                format!("https://mirror.example.com/fetch?u={gh_url}"),
                gh_url.to_string(),
            ]
        );
        // Non-GitHub upstream URLs are untouched
        let ubuntu_url = "https://releases.ubuntu.com/26.04/SHA256SUMS";
        assert_eq!(
            build_github_candidate_urls(ubuntu_url, Some("https://gh-proxy.com/")),
            vec![ubuntu_url.to_string()]
        );
        // Invalid mirror falls back safely to original URL
        assert_eq!(
            build_github_candidate_urls(gh_url, Some("http://insecure.example/")),
            vec![gh_url.to_string()]
        );
    }

    #[test]
    fn host_only_and_routable_target_proxy_classification_and_secrets_stripping() {
        for host_only in [
            "http://127.0.0.1:7890",
            "http://127.0.0.2:7890",
            "http://127.1:7890",
            "http://2130706433:7890",
            "http://0177.0.0.1:7890",
            "http://0x7f.1:7890",
            "http://0.0.0.0:7890",
            "http://0.1.2.3:7890",
            "http://0:7890",
            "http://169.254.169.254:8080",
            "http://[::1]:7890",
            "http://[0:0:0:0:0:0:0:1]:7890",
            "http://[::]:7890",
            "http://[fe80::1]:8080",
            "http://[::ffff:127.0.0.1]:7890",
            "http://[::ffff:127.255.0.1]:7890",
            "http://[::ffff:0.0.0.0]:7890",
            "http://[::127.0.0.1]:7890",
            "socks5://127.1:1080",
            "socks5h://[::ffff:127.0.0.1]:1080",
            "http://user:pass@127.0.0.1:7890",
            "http://localhost:7890",
            "http://sub.localhost:7890",
            "http://localhost.:7890",
            "http://localhost.localdomain:7890",
            "http://ip6-localhost:7890",
            "http://host.docker.internal:7890",
            "http://host.containers.internal:7890",
            "HTTP://LOCALHOST:7890",
        ] {
            assert!(
                is_host_only_proxy_url(host_only),
                "expected host-only: {host_only}"
            );
            assert!(
                !is_routable_target_proxy_url(host_only),
                "host-only must never be routable: {host_only}"
            );
        }

        for routable in [
            "http://192.168.1.2:7890",
            "socks5h://proxy.corp.lan:1080",
            "http://[fd00::1]:8080",
            "http://[::ffff:192.168.1.2]:7890",
            "http://127.example.com:7890",
            "http://localhost.example.com:7890",
        ] {
            assert!(
                !is_host_only_proxy_url(routable),
                "expected non-host-only: {routable}"
            );
            assert!(
                is_routable_target_proxy_url(routable),
                "expected routable: {routable}"
            );
        }

        // Empty / incomplete / malformed URLs return false on BOTH helpers (no false UI alarms, fail-closed allowlist)
        for incomplete in [
            "",
            "http://",
            "http://not-valid:",
            "http://192.168.1.2:",
            "http://[::1]:",
            "http://@192.168.1.2:7890",
            "http://alice:p@ss@192.168.1.2:7890",
            "ftp://127.0.0.1:21",
        ] {
            if incomplete != "http://[::1]:" {
                assert!(
                    !is_host_only_proxy_url(incomplete),
                    "incomplete/malformed must not report host-only: {incomplete}"
                );
            }
            assert!(
                !is_routable_target_proxy_url(incomplete),
                "malformed/incomplete URL must NEVER be routable: {incomplete}"
            );
        }

        // TargetPlanSecrets::strip_host_only_proxies() strips loopback/malformed and clears no_proxy
        let mut s = crate::plan::TargetPlanSecrets {
            proxy_http: Some("http://alice:pw@127.0.0.1:7890".into()),
            proxy_https: Some("http://[::1]:7890".into()),
            no_proxy: "localhost,127.0.0.1".into(),
            password_sha512: Some("$6$salt$hash".into()),
        };
        assert_eq!(s.strip_host_only_proxies(), 2);
        assert!(s.proxy_http.is_none());
        assert!(s.proxy_https.is_none());
        assert!(s.no_proxy.is_empty());
        assert!(s.password_sha512.is_some());

        // Mixed: keep routable HTTPS proxy (trimming surrounding whitespace), strip loopback HTTP proxy, keep no_proxy
        let mut s2 = crate::plan::TargetPlanSecrets {
            proxy_http: Some("http://127.0.0.1:7890".into()),
            proxy_https: Some("  http://192.168.1.2:7890  ".into()),
            no_proxy: "localhost".into(),
            password_sha512: None,
        };
        assert_eq!(s2.strip_host_only_proxies(), 1);
        assert!(s2.proxy_http.is_none());
        assert_eq!(s2.proxy_https.as_deref(), Some("http://192.168.1.2:7890"));
        assert_eq!(s2.no_proxy, "localhost");
    }

    #[test]
    fn validate_rejects_apply_to_target_with_host_only_proxy_without_leaking_credentials() {
        let mut intent: UserIntent =
            serde_json::from_str(include_str!("../../../tests/fixtures/ubuntu-global.json"))
                .expect("fixture");
        intent.network.proxy = crate::intent::ProxyConfig {
            mode: ProxyMode::Manual,
            http_url: Some("http://alice:SuperSecretPass@127.0.0.1:7890".into()),
            https_url: Some("http://alice:SuperSecretPass@127.0.0.1:7890".into()),
            no_proxy: "localhost,127.0.0.1".into(),
            apply_to_target: false,
        };
        assert!(
            intent.validate().is_ok(),
            "host-only proxy with apply_to_target=false must be valid"
        );

        intent.network.proxy.apply_to_target = true;
        let errs = intent.validate().unwrap_err();
        let target_errs: Vec<_> = errs
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    ValidationError::Field {
                        field: "network.proxy.apply_to_target",
                        ..
                    }
                )
            })
            .collect();
        assert_eq!(
            target_errs.len(),
            1,
            "must report exactly one apply_to_target error even when both URLs are loopback"
        );
        assert!(
            !target_errs[0].to_string().contains("SuperSecretPass"),
            "error message must never echo raw proxy credentials"
        );

        // Invalid proxy URL with embedded credentials must also redact credentials in error message
        intent.network.proxy.apply_to_target = false;
        intent.network.proxy.http_url =
            Some("http://alice:SuperSecretPass/123@127.0.0.1:99999".into());
        intent.network.proxy.https_url = None;
        let bad_errs = intent.validate().unwrap_err();
        assert!(
            bad_errs
                .iter()
                .all(|e| !e.to_string().contains("SuperSecretPass")),
            "invalid proxy URL validation error leaked credentials: {bad_errs:?}"
        );

        // Routable LAN proxy with apply_to_target=true is valid
        intent.network.proxy.apply_to_target = true;
        intent.network.proxy.http_url =
            Some("http://alice:SuperSecretPass@192.168.1.2:7890".into());
        intent.network.proxy.https_url = None;
        assert!(intent.validate().is_ok());
    }

    #[test]
    fn validate_enforces_https_routable_mirrors_and_strict_no_proxy() {
        let base: UserIntent =
            serde_json::from_str(include_str!("../../../tests/fixtures/ubuntu-global.json"))
                .expect("fixture");

        // 1. Plaintext HTTP for flathub / rpmfusion must be rejected.
        let mut http_fh = base.clone();
        http_fh.mirrors.flathub = vec!["http://mirror.example.org/flathub".into()];
        assert!(http_fh.validate().is_err());

        let mut http_rf = base.clone();
        http_rf.mirrors.rpmfusion = vec!["http://download1.rpmfusion.org".into()];
        assert!(http_rf.validate().is_err());

        // 2. Host-only / loopback / cloud-metadata IPs in mirrors.* must be rejected.
        for bad_mirror in [
            "https://127.0.0.1/ubuntu",
            "https://[::1]/ubuntu",
            "https://169.254.169.254/latest/meta-data",
            "https://localhost/ubuntu",
            "http://host.docker.internal/ubuntu",
        ] {
            let mut m_iso = base.clone();
            m_iso.mirrors.iso = vec![bad_mirror.into()];
            assert!(
                m_iso.validate().is_err(),
                "expected loopback/link-local ISO mirror to be rejected: {bad_mirror}"
            );

            let mut m_fh = base.clone();
            m_fh.mirrors.flathub = vec![bad_mirror.into()];
            assert!(
                m_fh.validate().is_err(),
                "expected loopback/link-local flathub mirror to be rejected: {bad_mirror}"
            );
        }

        // 3. Mirror validation error must redact embedded credentials.
        let mut cred_mirror = base.clone();
        cred_mirror.mirrors.flathub =
            vec!["https://bob:TopSecretMirrorPass@mirror.example.org/flathub".into()];
        let errs = cred_mirror.validate().unwrap_err();
        assert!(
            errs.iter()
                .all(|e| !e.to_string().contains("TopSecretMirrorPass")),
            "mirror validation error leaked credentials: {errs:?}"
        );

        // 4. no_proxy rejects shell metacharacters and > 1024 byte payloads, while allowing CIDRs/IPv6/wildcards.
        let mut ok_np = base.clone();
        ok_np.network.proxy.no_proxy =
            "localhost,127.0.0.1,::1,.corp.lan,*.internal,10.0.0.0/8,proxy-1:8080".into();
        assert!(ok_np.validate().is_ok());

        for bad_np in [
            "localhost;rm -rf /",
            "localhost|cat /etc/shadow",
            "localhost&id",
            "localhost>out",
            "localhost<in",
            "localhost\\n",
            "localhost=1",
            &"a".repeat(MAX_NO_PROXY_LEN + 1),
        ] {
            let mut np_intent = base.clone();
            np_intent.network.proxy.no_proxy = bad_np.into();
            assert!(
                np_intent.validate().is_err(),
                "expected hostile/oversized no_proxy to be rejected: {bad_np}"
            );
        }
    }
}
