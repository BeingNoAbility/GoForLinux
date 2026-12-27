//! Ubuntu 26.04 APT deb822 mirror selection, split `apt.conf.d`/`auth.conf.d` proxy config,
//! and Mainland China developer mirror tuning.

use std::fs;
#[cfg(unix)]
use std::path::Path;

use gfl_schema::{ContainerRuntime, RegionProfile, TargetPlanMeta};

use super::pkg::{apt_fix_broken, apt_install, apt_update_ok, apt_write_sources};
use crate::sys::{AgentPaths, ProxyPolicy, command_exists, write_file_mode, write_user_file};

pub fn apply_dev_cn_mirrors(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if !meta.use_mirrors || meta.region != RegionProfile::Cn {
        return true;
    }
    // Always preserve full TLS certificate verification (never emit `trusted-host`).
    let pip_body = "[global]\nindex-url = https://pypi.tuna.tsinghua.edu.cn/simple";
    let uv_body = "[[index]]\nurl = \"https://pypi.tuna.tsinghua.edu.cn/simple\"\ndefault = true";
    let cargo_body = "[source.crates-io]\nreplace-with = 'tuna'\n\n[source.tuna]\nregistry = \"sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/\"";

    let _ = write_file_mode(
        &paths.root_path("/etc/environment.d/60-goforlinux-cn-dev.conf"),
        b"# Managed by GoForLinux: Go module proxy for Mainland China developer workflows.\nGOPROXY=https://goproxy.cn,direct\n",
        0o644,
    );
    if meta.container_runtime != ContainerRuntime::None {
        let reg = "# Managed by GoForLinux: Mainland China container registry mirror configuration.\n\
[[registry]]\n\
prefix = \"docker.io\"\n\
location = \"docker.io\"\n\n\
[[registry.mirror]]\n\
location = \"docker.m.daocloud.io\"\n";
        let _ = write_file_mode(
            &paths.root_path("/etc/containers/registries.conf.d/60-goforlinux-cn.conf"),
            reg.as_bytes(),
            0o644,
        );
        if meta.container_runtime == ContainerRuntime::Docker {
            let daemon_json_path = paths.root_path("/etc/docker/daemon.json");
            let mut root_obj = fs::read_to_string(&daemon_json_path)
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            if !root_obj.contains_key("registry-mirrors") {
                root_obj.insert(
                    "registry-mirrors".to_string(),
                    serde_json::json!(["https://docker.m.daocloud.io"]),
                );
            }
            if let Ok(rendered) = serde_json::to_string_pretty(&serde_json::Value::Object(root_obj))
            {
                let _ =
                    write_file_mode(&daemon_json_path, format!("{rendered}\n").as_bytes(), 0o644);
            }
        }
    }
    let _ = write_user_file(paths, &meta.username, ".config/pip/pip.conf", pip_body);
    let _ = write_user_file(paths, &meta.username, ".config/uv/uv.toml", uv_body);
    let _ = write_user_file(paths, &meta.username, ".cargo/config.toml", cargo_body);
    true
}

fn percent_decode_url_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex_str, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn apt_quote_escape(val: &str) -> String {
    val.replace('\\', "\\\\").replace('"', "\\\"")
}

/// `(machine_host_port, login, password)` entry for `/etc/apt/auth.conf.d/95goforlinux-proxy.conf`.
pub(crate) type AptProxyAuth = (String, String, String);

fn contains_netrc_unsafe_char(s: &str) -> bool {
    s.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Split a proxy URL into a credential-free `scheme://host[:port]` URL (for `0644 apt.conf.d`)
/// and an optional `(machine_host_port, login, password)` tuple (for `0600 _apt:root auth.conf.d`,
/// per `apt_auth.conf(5)`), normalizing `socks5://` -> `socks5h://` to prevent DNS leaks and
/// rejecting percent-decoded control/whitespace characters to prevent netrc directive injection.
pub(crate) fn split_proxy_url_for_apt(raw: &str) -> Option<(String, Option<AptProxyAuth>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if let Some(rest) = trimmed.strip_prefix("socks5://") {
        format!("socks5h://{rest}")
    } else {
        trimmed.to_string()
    };
    let (scheme, rest) = normalized.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return None;
    }
    if let Some((userinfo, hostport)) = authority.rsplit_once('@') {
        if hostport.is_empty() || contains_netrc_unsafe_char(hostport) {
            return None;
        }
        let (raw_user, raw_pass) = userinfo.split_once(':').unwrap_or((userinfo, ""));
        let login = percent_decode_url_component(raw_user);
        let password = percent_decode_url_component(raw_pass);
        if contains_netrc_unsafe_char(&login) || contains_netrc_unsafe_char(&password) {
            return None;
        }
        let clean_url = format!("{scheme}://{hostport}");
        let machine = hostport.to_string();
        let creds = if !login.is_empty() || !password.is_empty() {
            Some((machine, login, password))
        } else {
            None
        };
        Some((clean_url, creds))
    } else {
        if contains_netrc_unsafe_char(authority) {
            return None;
        }
        Some((format!("{scheme}://{authority}"), None))
    }
}

#[cfg(unix)]
fn lookup_apt_uid(root_prefix: &Path) -> Option<u32> {
    // Ubuntu 26.04 has user `_apt` (UID 42, primary GID 65534 `nogroup`, with NO `_apt` group).
    // Owning `auth.conf.d` as `0600 _apt:root` grants `_apt` + `root` access while strictly
    // denying `nobody` / other `nogroup` daemons.
    if let Ok(raw) = fs::read_to_string(crate::sys::join_root(root_prefix, "/etc/passwd")) {
        for line in raw.lines() {
            let cols: Vec<&str> = line.split(':').collect();
            if cols.len() >= 4
                && cols[0] == "_apt"
                && let Ok(uid) = cols[2].parse::<u32>()
            {
                return Some(uid);
            }
        }
    }
    None
}

/// Write APT proxy configuration using Ubuntu 26.04 `apt_auth.conf(5)` separation:
/// - `0644 /etc/apt/apt.conf.d/95goforlinux-proxy`: credential-free proxy host/port (so non-root
///   `apt-cache` and `_apt` workers never hit `Permission denied`).
/// - `0600 _apt:root /etc/apt/auth.conf.d/95goforlinux-proxy.conf`: proxy credentials when present
///   (fallback `0600 root:root` if `_apt` user is absent).
pub(crate) fn write_apt_proxy_config(
    paths: &AgentPaths,
    proxy_http: Option<&str>,
    proxy_https: Option<&str>,
) -> std::io::Result<()> {
    let apt_proxy_dropin = paths.root_path("/etc/apt/apt.conf.d/95goforlinux-proxy");
    let apt_auth_dropin = paths.root_path("/etc/apt/auth.conf.d/95goforlinux-proxy.conf");
    let _ = fs::remove_file(paths.root_path("/etc/apt/apt.conf.d/90curtin-aptproxy"));

    let mut conf_body = String::new();
    let mut auth_entries: Vec<(String, String, String)> = Vec::new();

    if let Some(raw) = proxy_http
        && let Some((clean, creds)) = split_proxy_url_for_apt(raw)
    {
        conf_body.push_str(&format!(
            "Acquire::http::Proxy \"{}\";\n",
            apt_quote_escape(&clean)
        ));
        if let Some(c) = creds
            && !auth_entries.contains(&c)
        {
            auth_entries.push(c);
        }
    }
    if let Some(raw) = proxy_https
        && let Some((clean, creds)) = split_proxy_url_for_apt(raw)
    {
        conf_body.push_str(&format!(
            "Acquire::https::Proxy \"{}\";\n",
            apt_quote_escape(&clean)
        ));
        if let Some(c) = creds
            && !auth_entries.contains(&c)
        {
            auth_entries.push(c);
        }
    }

    if conf_body.is_empty() {
        let _ = fs::remove_file(&apt_proxy_dropin);
        let _ = fs::remove_file(&apt_auth_dropin);
        return Ok(());
    }

    write_file_mode(&apt_proxy_dropin, conf_body.as_bytes(), 0o644)?;
    if auth_entries.is_empty() {
        let _ = fs::remove_file(&apt_auth_dropin);
    } else {
        let mut auth_body = String::new();
        for (machine, login, password) in &auth_entries {
            auth_body.push_str(&format!("machine {machine}\n"));
            if !login.is_empty() {
                auth_body.push_str(&format!("login {login}\n"));
            }
            if !password.is_empty() {
                auth_body.push_str(&format!("password {password}\n"));
            }
            auth_body.push('\n');
        }
        write_file_mode(&apt_auth_dropin, auth_body.as_bytes(), 0o600)?;
        #[cfg(unix)]
        if crate::sys::current_euid() == 0
            && let Some(apt_uid) = lookup_apt_uid(&paths.root_prefix)
        {
            let _ = std::os::unix::fs::lchown(&apt_auth_dropin, Some(apt_uid), Some(0));
        }
    }
    Ok(())
}

/// Unconditionally ensure `/etc/apt/sources.list.d/ubuntu.sources` includes `{suite}-security`
/// (reversing Subiquity's offline-install `disable_suites: ["security"]` even if the user never
/// connects during Stage 1).
pub(crate) fn ensure_ubuntu_security_sources_offline(paths: &AgentPaths, meta: &TargetPlanMeta) {
    let suite = if meta.ubuntu_codename.is_empty() {
        "resolute"
    } else {
        meta.ubuntu_codename.as_str()
    };
    let mirror = meta
        .pkg_mirrors
        .first()
        .map(String::as_str)
        .unwrap_or("https://archive.ubuntu.com/ubuntu");
    let sources = paths.root_path("/etc/apt/sources.list.d/ubuntu.sources");
    let has_security = fs::read_to_string(&sources)
        .ok()
        .is_some_and(|raw| raw.contains(&format!("{suite}-security")));
    if !has_security {
        apt_write_sources(paths, mirror, suite);
    }
}

pub(super) fn setup_mirrors(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    let _ = write_file_mode(
        &paths.root_path("/etc/apt/apt.conf.d/80goforlinux"),
        b"// GoForLinux: never hang on a slow or dead mirror.\nAcquire::Retries \"3\";\nAcquire::http::Timeout \"20\";\nAcquire::https::Timeout \"20\";\nAcquire::http::Pipeline-Depth \"0\";\n",
        0o644,
    );
    let apt_proxy_dropin = paths.root_path("/etc/apt/apt.conf.d/95goforlinux-proxy");
    let apt_auth_dropin = paths.root_path("/etc/apt/auth.conf.d/95goforlinux-proxy.conf");
    if let ProxyPolicy::Explicit(secrets) = policy
        && (secrets.proxy_http.is_some() || secrets.proxy_https.is_some())
    {
        let _ = write_apt_proxy_config(
            paths,
            secrets.proxy_http.as_deref(),
            secrets.proxy_https.as_deref(),
        );
    } else if matches!(policy, ProxyPolicy::DirectOnly) {
        let _ = fs::remove_file(&apt_proxy_dropin);
        let _ = fs::remove_file(&apt_auth_dropin);
        let _ = fs::remove_file(paths.root_path("/etc/apt/apt.conf.d/90curtin-aptproxy"));
    }
    let sources = paths.root_path("/etc/apt/sources.list.d/ubuntu.sources");
    let orig = paths.state_dir.join("ubuntu.sources.gfl-orig");
    if sources.is_file() && !orig.exists() {
        let _ = fs::create_dir_all(&paths.state_dir);
        let _ = fs::copy(&sources, &orig);
    }
    let suite = if meta.ubuntu_codename.is_empty() {
        "resolute"
    } else {
        meta.ubuntu_codename.as_str()
    };
    if paths.is_sandboxed() {
        if let Some(first) = meta.pkg_mirrors.first() {
            apt_write_sources(paths, first, suite);
        }
        return true;
    }
    for m in &meta.pkg_mirrors {
        apt_write_sources(paths, m, suite);
        if apt_update_ok(paths, policy) {
            paths.log(&format!("APT mirror selected: {m}"));
            let _ = apt_fix_broken(paths, policy);
            if !command_exists("curl") {
                let _ = apt_install(paths, &["curl"], policy);
            }
            return true;
        }
        paths.log(&format!("APT mirror failed: {m}"));
    }
    if let Some(first) = meta.pkg_mirrors.first() {
        apt_write_sources(paths, first, suite);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_apt_proxy_credentials_into_0644_conf_and_0600_auth_conf_and_blocks_netrc_injection() {
        let (clean, creds) =
            split_proxy_url_for_apt("socks5://alice:p%40ss@192.168.1.5:1080").unwrap();
        assert_eq!(clean, "socks5h://192.168.1.5:1080");
        assert_eq!(
            creds,
            Some(("192.168.1.5:1080".into(), "alice".into(), "p@ss".into()))
        );

        // Percent-encoded newline / CR / whitespace in credentials MUST be rejected (netrc injection).
        assert!(split_proxy_url_for_apt("http://alice:p%0Amachine%20evil@10.0.0.2:7890").is_none());
        assert!(split_proxy_url_for_apt("http://alice%0D:secret@10.0.0.2:7890").is_none());
        assert!(split_proxy_url_for_apt("http://alice:has%20space@10.0.0.2:7890").is_none());

        let dir = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(dir.path().to_path_buf()), None, None);
        write_apt_proxy_config(
            &paths,
            Some("http://bob:S3cret!@10.0.0.2:7890"),
            Some("http://bob:S3cret!@10.0.0.2:7890"),
        )
        .unwrap();

        let conf =
            fs::read_to_string(paths.root_path("/etc/apt/apt.conf.d/95goforlinux-proxy")).unwrap();
        assert!(conf.contains("Acquire::http::Proxy \"http://10.0.0.2:7890\";"));
        assert!(!conf.contains("S3cret!"));
        assert!(!conf.contains("bob@"));

        let auth =
            fs::read_to_string(paths.root_path("/etc/apt/auth.conf.d/95goforlinux-proxy.conf"))
                .unwrap();
        assert!(auth.contains("machine 10.0.0.2:7890\nlogin bob\npassword S3cret!\n"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(paths.root_path("/etc/apt/apt.conf.d/95goforlinux-proxy"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o644
            );
            assert_eq!(
                fs::metadata(paths.root_path("/etc/apt/auth.conf.d/95goforlinux-proxy.conf"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }
}
