//! Target-side network probing, proxy policy enforcement, and verified package downloads.

use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use gfl_schema::{TargetPlanMeta, TargetPlanSecrets};
use sha2::{Digest, Sha256};

use super::{
    AgentPaths, append_output_to_log, command_exists, is_in_chroot, lookup_passwd_user,
    redact_url_credentials, verify_no_symlinks_under,
};

/// Recover persisted proxy settings materialized by `pam-unlock` (`0600 ~/.config/environment.d/`
/// or `0644 /etc/environment.d/95-goforlinux-proxy.conf`) after `secrets.age` has been shredded,
/// so `gfl-online-finish.service` and `pkexec gfl-agent apply --stage retry` retain proxy access.
pub fn load_persisted_proxy_secrets(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
) -> TargetPlanSecrets {
    let mut candidates = Vec::new();
    if let Some((_, _, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username) {
        let user_conf = home.join(".config/environment.d/95-goforlinux-proxy.conf");
        if verify_no_symlinks_under(&home, &user_conf).is_ok() && user_conf.is_file() {
            candidates.push(user_conf);
        }
    }
    let sys_conf = paths.root_path("/etc/environment.d/95-goforlinux-proxy.conf");
    if sys_conf.is_file() {
        candidates.push(sys_conf);
    }

    let mut out = TargetPlanSecrets::default();
    for cand in candidates {
        let Ok(raw) = fs::read_to_string(&cand) else {
            continue;
        };
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=') {
                let val = v.trim();
                if val.is_empty() {
                    continue;
                }
                match k.trim() {
                    "http_proxy" | "HTTP_PROXY" if out.proxy_http.is_none() => {
                        out.proxy_http = Some(val.to_string());
                    }
                    "https_proxy" | "HTTPS_PROXY" if out.proxy_https.is_none() => {
                        out.proxy_https = Some(val.to_string());
                    }
                    "no_proxy" | "NO_PROXY" if out.no_proxy.is_empty() => {
                        out.no_proxy = val.to_string();
                    }
                    _ => {}
                }
            }
        }
        if out.proxy_http.is_some() || out.proxy_https.is_some() {
            break;
        }
    }
    let _ = out.strip_host_only_proxies();
    out
}

pub const PROXY_ENV_KEYS: &[&str] = &[
    "http_proxy",
    "HTTP_PROXY",
    "https_proxy",
    "HTTPS_PROXY",
    "all_proxy",
    "ALL_PROXY",
    "no_proxy",
    "NO_PROXY",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyPolicy {
    /// Inherit the current process environment (preserves manual `sudo -E https_proxy=...`).
    Inherit,
    /// Clear conflicting inherited proxy variables and inject sanitized target proxy credentials.
    Explicit(TargetPlanSecrets),
    /// Strip all proxy environment variables and force direct connections (used for loopback
    /// OSTree sideloading, stripped host-only proxies, and automatic roaming direct fallback).
    DirectOnly,
}

impl ProxyPolicy {
    pub fn from_sanitized_secrets(secrets: &TargetPlanSecrets) -> Self {
        let mut clean = secrets.clone();
        clean.strip_host_only_proxies();
        if clean.proxy_http.is_some() || clean.proxy_https.is_some() {
            Self::Explicit(clean)
        } else {
            Self::Inherit
        }
    }
}

pub fn apply_proxy_policy(cmd: &mut Command, policy: &ProxyPolicy, allow_credentials: bool) {
    match policy {
        ProxyPolicy::Inherit => {
            if !allow_credentials {
                for &k in PROXY_ENV_KEYS {
                    if std::env::var(k).is_ok_and(|v| v.contains('@')) {
                        cmd.env_remove(k);
                    }
                }
            }
        }
        ProxyPolicy::DirectOnly => {
            for &k in PROXY_ENV_KEYS {
                cmd.env_remove(k);
            }
        }
        ProxyPolicy::Explicit(secrets) => {
            for &k in PROXY_ENV_KEYS {
                cmd.env_remove(k);
            }
            let mut any_set = false;
            if let Some(ref http) = secrets.proxy_http
                && !http.is_empty()
                && (allow_credentials || !http.contains('@'))
            {
                cmd.env("http_proxy", http);
                cmd.env("HTTP_PROXY", http);
                any_set = true;
            }
            if let Some(ref https) = secrets.proxy_https
                && !https.is_empty()
                && (allow_credentials || !https.contains('@'))
            {
                cmd.env("https_proxy", https);
                cmd.env("HTTPS_PROXY", https);
                any_set = true;
            }
            if any_set && !secrets.no_proxy.is_empty() {
                cmd.env("no_proxy", &secrets.no_proxy);
                cmd.env("NO_PROXY", &secrets.no_proxy);
            }
        }
    }
}

pub fn has_inherited_proxy_env() -> bool {
    [
        "http_proxy",
        "HTTP_PROXY",
        "https_proxy",
        "HTTPS_PROXY",
        "all_proxy",
        "ALL_PROXY",
    ]
    .iter()
    .any(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()))
}

/// Run a network-capable external command under `policy`, appending redacted stdout+stderr to
/// `paths.log_path`.
pub fn run_logged_net(
    paths: &AgentPaths,
    program: &str,
    args: &[&str],
    env: &[(&str, &str)],
    policy: &ProxyPolicy,
) -> bool {
    let mut cmd = Command::new(program);
    cmd.args(args);
    apply_proxy_policy(&mut cmd, policy, true);
    for &(k, v) in env {
        cmd.env(k, v);
    }
    match cmd.output() {
        Ok(out) => {
            append_output_to_log(paths, program, args, &out);
            out.status.success()
        }
        Err(e) => {
            paths.log(&format!("spawn failed: {program} {args:?}: {e}"));
            false
        }
    }
}

pub fn run_logged_capture_net(
    paths: &AgentPaths,
    program: &str,
    args: &[&str],
    env: &[(&str, &str)],
    policy: &ProxyPolicy,
) -> Option<Output> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    apply_proxy_policy(&mut cmd, policy, true);
    for &(k, v) in env {
        cmd.env(k, v);
    }
    match cmd.output() {
        Ok(out) => {
            append_output_to_log(paths, program, args, &out);
            Some(out)
        }
        Err(e) => {
            paths.log(&format!("spawn failed: {program} {args:?}: {e}"));
            None
        }
    }
}

/// Detect HTML captive-portal login/interception bodies cleanly in pure Rust.
pub fn is_html_snippet(bytes: &[u8]) -> bool {
    let trimmed_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let text = String::from_utf8_lossy(trimmed_bom);
    let lower = text.trim_start().to_ascii_lowercase();
    lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || lower.starts_with("<!doctype\thtml")
}

pub(super) fn first_stderr_line(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    redact_url_credentials(line).chars().take(240).collect()
}

/// Probe a URL via `curl` or `wget` under `policy`, rejecting HTML captive portals and returning
/// a credential-redacted diagnostic reason on failure.
///
/// Only retries `curl` without `-r 0-255` when the server may have rejected Range requests
/// (exit code `22`/`33` or empty 2xx stdout), avoiding double stalls against blackhole proxies.
pub fn probe_url_with_detail(url: &str, policy: &ProxyPolicy) -> Result<(), String> {
    let run_probe = |bin: &str, args: &[&str]| -> Result<(i32, bool, Vec<u8>, Vec<u8>), String> {
        let mut cmd = Command::new(bin);
        cmd.args(args);
        apply_proxy_policy(&mut cmd, policy, true);
        let out = cmd
            .output()
            .map_err(|e| format!("failed to spawn {bin}: {e}"))?;
        let code = out.status.code().unwrap_or(1);
        Ok((code, out.status.success(), out.stdout, out.stderr))
    };

    if command_exists("curl") {
        let first = run_probe(
            "curl",
            &[
                "-g",
                "-fsSL",
                "--max-redirs",
                "5",
                "--connect-timeout",
                "5",
                "--max-time",
                "12",
                "-r",
                "0-255",
                "--",
                url,
            ],
        )?;
        let (code, success, stdout, stderr) = first;
        let ok_status = success || ((code == 23 || code == 141) && !stdout.is_empty());
        if ok_status && !stdout.is_empty() {
            return if is_html_snippet(&stdout[..stdout.len().min(512)]) {
                Err("HTML captive portal detected".to_string())
            } else {
                Ok(())
            };
        }
        let maybe_range_rejected = matches!(code, 22 | 33) || (success && stdout.is_empty());
        if !maybe_range_rejected {
            let detail = first_stderr_line(&stderr);
            return Err(if detail.is_empty() {
                format!("curl exited {code}")
            } else {
                format!("curl exited {code}: {detail}")
            });
        }
        let retry = run_probe(
            "curl",
            &[
                "-g",
                "-fsSL",
                "--max-redirs",
                "5",
                "--connect-timeout",
                "5",
                "--max-time",
                "12",
                "--",
                url,
            ],
        )?;
        let (r_code, r_success, r_stdout, r_stderr) = retry;
        let r_ok = r_success || ((r_code == 23 || r_code == 141) && !r_stdout.is_empty());
        if r_ok && !r_stdout.is_empty() {
            return if is_html_snippet(&r_stdout[..r_stdout.len().min(512)]) {
                Err("HTML captive portal detected".to_string())
            } else {
                Ok(())
            };
        }
        let detail = first_stderr_line(&r_stderr);
        return Err(if detail.is_empty() {
            format!("curl exited {r_code}")
        } else {
            format!("curl exited {r_code}: {detail}")
        });
    }
    if command_exists("wget") {
        let (code, success, stdout, stderr) = run_probe(
            "wget",
            &[
                "-q",
                "--max-redirect=5",
                "--tries=1",
                "--timeout=10",
                "-O",
                "-",
                "--",
                url,
            ],
        )?;
        let ok_status = success || ((code == 23 || code == 141) && !stdout.is_empty());
        if ok_status && !stdout.is_empty() {
            return if is_html_snippet(&stdout[..stdout.len().min(512)]) {
                Err("HTML captive portal detected".to_string())
            } else {
                Ok(())
            };
        }
        let detail = first_stderr_line(&stderr);
        return Err(if detail.is_empty() {
            format!("wget exited {code}")
        } else {
            format!("wget exited {code}: {detail}")
        });
    }
    Err("neither curl nor wget available".to_string())
}

pub fn probe_url_logged(paths: &AgentPaths, url: &str, policy: &ProxyPolicy) -> bool {
    match probe_url_with_detail(url, policy) {
        Ok(()) => true,
        Err(reason) => {
            let safe_url = redact_url_credentials(url);
            let safe_reason = redact_url_credentials(&reason);
            paths.log(&format!("network probe failed ({safe_url}): {safe_reason}"));
            false
        }
    }
}

fn collect_network_probe_urls(meta: Option<&TargetPlanMeta>) -> Vec<String> {
    let mut urls = Vec::new();
    let mut push_unique = |u: String| {
        if !u.is_empty() && !urls.contains(&u) && urls.len() < 3 {
            urls.push(u);
        }
    };
    if let Some(m) = meta {
        if let Some(pkg) = m.pkg_mirrors.first() {
            let base = pkg.trim_end_matches('/');
            push_unique(format!("{base}/dists/{}/InRelease", m.ubuntu_codename));
        }
        if let Some(fh) = m.flathub_mirrors.first() {
            push_unique(format!("{}/summary.idx", fh.trim_end_matches('/')));
        }
    }
    push_unique("https://dl.flathub.org/repo/summary.idx".to_string());
    urls
}

fn probe_any_url(paths: &AgentPaths, urls: &[String], policy: &ProxyPolicy) -> bool {
    urls.iter().any(|u| probe_url_logged(paths, u, policy))
}

/// Wait for network readiness (`nm-online` first on real live boots, skipped in chroot/sandbox),
/// strip any host-only proxies fail-closed, probe up to 3 deduplicated endpoints, and
/// automatically fall back to [`ProxyPolicy::DirectOnly`] when a configured/inherited proxy is
/// unreachable on a roaming network.
pub fn wait_and_resolve_network(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    raw_secrets: &TargetPlanSecrets,
    nm_timeout_secs: u32,
) -> Option<ProxyPolicy> {
    if !paths.is_sandboxed() && !is_in_chroot() && command_exists("nm-online") {
        let ok = Command::new("nm-online")
            .args(["-q", "-t", &nm_timeout_secs.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            // Do not short-circuit on `nm-online`: Ubuntu Netplan / CN networks without NM
            // connectivity-check can return non-zero even when HTTPS endpoints are reachable.
            paths.log(
                "nm-online reported not ready; proceeding to direct endpoint reachability probe",
            );
        }
    }
    let mut sanitized = raw_secrets.clone();
    let stripped = sanitized.strip_host_only_proxies();
    if stripped > 0 {
        paths.log(&format!(
            "WARNING: stripped {stripped} host-only/invalid proxy entry(s) from plan-secrets.json; using direct connection"
        ));
    }
    if !command_exists("curl") && !command_exists("wget") {
        return Some(if stripped > 0 {
            ProxyPolicy::DirectOnly
        } else {
            ProxyPolicy::from_sanitized_secrets(&sanitized)
        });
    }
    let urls = collect_network_probe_urls(Some(meta));
    if stripped > 0 {
        return probe_any_url(paths, &urls, &ProxyPolicy::DirectOnly)
            .then_some(ProxyPolicy::DirectOnly);
    }
    let candidate = ProxyPolicy::from_sanitized_secrets(&sanitized);
    if probe_any_url(paths, &urls, &candidate) {
        return Some(candidate);
    }
    if matches!(candidate, ProxyPolicy::Explicit(_)) || has_inherited_proxy_env() {
        paths.log("configured or inherited proxy unreachable; probing direct connection fallback");
        if probe_any_url(paths, &urls, &ProxyPolicy::DirectOnly) {
            paths.log("direct connection fallback succeeded; bypassing unreachable proxy");
            return Some(ProxyPolicy::DirectOnly);
        }
    }
    None
}

pub(super) fn resolve_proxy_policy_with_urls(
    paths: &AgentPaths,
    raw_secrets: &TargetPlanSecrets,
    urls: &[String],
) -> ProxyPolicy {
    let mut sanitized = raw_secrets.clone();
    let stripped = sanitized.strip_host_only_proxies();
    if stripped > 0 {
        paths.log(&format!(
            "WARNING: stripped {stripped} host-only/invalid proxy entry(s) from plan-secrets.json; forcing direct connection"
        ));
        return ProxyPolicy::DirectOnly;
    }
    let candidate = ProxyPolicy::from_sanitized_secrets(&sanitized);
    let needs_fallback_check =
        matches!(candidate, ProxyPolicy::Explicit(_)) || has_inherited_proxy_env();
    if !needs_fallback_check {
        return candidate;
    }
    if probe_any_url(paths, urls, &candidate) {
        return candidate;
    }
    paths.log("configured or inherited proxy unreachable; probing direct connection fallback");
    if probe_any_url(paths, urls, &ProxyPolicy::DirectOnly) {
        paths.log("direct connection fallback succeeded; bypassing unreachable proxy");
        return ProxyPolicy::DirectOnly;
    }
    candidate
}

/// Lightweight online proxy resolver for interactive `retry` and `setup-nvidia-mok` (never blocks
/// 15s on `nm-online`). Immediately forces [`ProxyPolicy::DirectOnly`] if host-only proxies were
/// stripped, or falls back to [`ProxyPolicy::DirectOnly`] when a configured/inherited proxy is
/// unreachable while direct internet succeeds.
pub fn resolve_online_proxy_policy(
    paths: &AgentPaths,
    meta: Option<&TargetPlanMeta>,
    raw_secrets: &TargetPlanSecrets,
) -> ProxyPolicy {
    let mut sanitized = raw_secrets.clone();
    let stripped = sanitized.strip_host_only_proxies();
    if stripped > 0 {
        paths.log(&format!(
            "WARNING: stripped {stripped} host-only/invalid proxy entry(s) from plan-secrets.json; forcing direct connection"
        ));
        return ProxyPolicy::DirectOnly;
    }
    let candidate = ProxyPolicy::from_sanitized_secrets(&sanitized);
    if paths.is_sandboxed() || (!command_exists("curl") && !command_exists("wget")) {
        return candidate;
    }
    let urls = collect_network_probe_urls(meta);
    resolve_proxy_policy_with_urls(paths, raw_secrets, &urls)
}

/// Download `url` to `dest`, enforcing HTTPS-only transport (blocking HTTP downgrade redirects),
/// low-speed abort, optional SHA-256, and `.deb`/`.rpm` magic.
pub fn download_verified_file(
    paths: &AgentPaths,
    url: &str,
    dest: &Path,
    expected_sha256: Option<&str>,
    policy: &ProxyPolicy,
) -> bool {
    if !url.starts_with("https://") {
        paths.log(&format!(
            "SECURITY: refusing non-HTTPS download URL `{url}`"
        ));
        return false;
    }
    let dest_s = dest.to_string_lossy().into_owned();
    let ok = if command_exists("curl") {
        run_logged_net(
            paths,
            "curl",
            &[
                "-g",
                "-fL",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-redirs",
                "5",
                "--retry",
                "2",
                "--connect-timeout",
                "10",
                "--speed-limit",
                "30720",
                "--speed-time",
                "20",
                "-o",
                &dest_s,
                "--",
                url,
            ],
            &[],
            policy,
        )
    } else if command_exists("wget") {
        run_logged_net(
            paths,
            "wget",
            &[
                "-q",
                "--https-only",
                "--max-redirect=5",
                "--tries=2",
                "--timeout=20",
                "-O",
                &dest_s,
                "--",
                url,
            ],
            &[],
            policy,
        )
    } else {
        paths.log("neither curl nor wget available for download");
        false
    };
    if !ok {
        let _ = fs::remove_file(dest);
        return false;
    }
    if !verify_package_file(paths, dest, expected_sha256) {
        let _ = fs::remove_file(dest);
        return false;
    }
    true
}

/// Verify `.deb` magic bytes (`!<arch>\n`) + optional SHA-256.
pub fn verify_package_file(paths: &AgentPaths, path: &Path, expected_sha256: Option<&str>) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 8];
    let n = f.read(&mut head).unwrap_or(0);
    if let Some(ext) = path.extension().and_then(|e| e.to_str())
        && ext.eq_ignore_ascii_case("deb")
        && (n < 7 || &head[..7] != b"!<arch>")
    {
        paths.log(&format!("invalid .deb magic bytes in {}", path.display()));
        return false;
    }
    if let Some(exp) = expected_sha256.filter(|s| !s.is_empty()) {
        let Ok(actual) = sha256_file_hex(path) else {
            return false;
        };
        if !actual.eq_ignore_ascii_case(exp) {
            paths.log(&format!(
                "SHA-256 mismatch for {}: expected {}, got {actual}",
                path.display(),
                exp.to_ascii_lowercase()
            ));
            return false;
        }
    }
    true
}

pub fn sha256_file_hex(path: &Path) -> io::Result<String> {
    let mut f = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}
