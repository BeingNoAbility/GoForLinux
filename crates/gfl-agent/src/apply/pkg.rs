use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;

use crate::sys::{
    AgentPaths, ProxyPolicy, run_logged, run_logged_capture_net, run_logged_net, write_file_mode,
};

fn apt_proxy_prefix(policy: &ProxyPolicy) -> &'static [&'static str] {
    match policy {
        ProxyPolicy::DirectOnly => &[
            "-o",
            "Acquire::http::Proxy=DIRECT",
            "-o",
            "Acquire::https::Proxy=DIRECT",
        ],
        ProxyPolicy::Inherit | ProxyPolicy::Explicit(_) => &[],
    }
}

fn dnf_proxy_prefix(policy: &ProxyPolicy) -> &'static [&'static str] {
    match policy {
        ProxyPolicy::DirectOnly => &["--setopt=proxy=", "--setopt=*.proxy="],
        ProxyPolicy::Inherit | ProxyPolicy::Explicit(_) => &[],
    }
}

pub(super) fn apt_install(paths: &AgentPaths, pkgs: &[&str], policy: &ProxyPolicy) -> bool {
    if pkgs.is_empty() {
        return true;
    }
    let mut args = apt_proxy_prefix(policy).to_vec();
    args.extend_from_slice(&[
        "install",
        "-y",
        "-o",
        "Dpkg::Options::=--force-confdef",
        "-o",
        "Dpkg::Options::=--force-confold",
    ]);
    args.extend_from_slice(pkgs);
    run_logged_net(
        paths,
        "apt-get",
        &args,
        &[("DEBIAN_FRONTEND", "noninteractive")],
        policy,
    )
}

pub(super) fn apt_fix_broken(paths: &AgentPaths, policy: &ProxyPolicy) -> bool {
    let mut args = apt_proxy_prefix(policy).to_vec();
    args.extend_from_slice(&[
        "-f",
        "install",
        "-y",
        "-o",
        "Dpkg::Options::=--force-confdef",
        "-o",
        "Dpkg::Options::=--force-confold",
    ]);
    run_logged_net(
        paths,
        "apt-get",
        &args,
        &[("DEBIAN_FRONTEND", "noninteractive")],
        policy,
    )
}

pub(super) fn apt_install_each(paths: &AgentPaths, pkgs: &[&str], policy: &ProxyPolicy) -> bool {
    let mut ok = true;
    for &p in pkgs {
        if !apt_install(paths, &[p], policy) {
            paths.log(&format!("APT package unavailable or failed: {p}"));
            ok = false;
        }
    }
    ok
}

pub(super) fn apt_update_ok(paths: &AgentPaths, policy: &ProxyPolicy) -> bool {
    let mut args = apt_proxy_prefix(policy).to_vec();
    args.push("update");
    let Some(out) = run_logged_capture_net(
        paths,
        "apt-get",
        &args,
        &[
            ("DEBIAN_FRONTEND", "noninteractive"),
            ("LC_ALL", "C"),
            ("LANG", "C"),
        ],
        policy,
    ) else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    !combined.lines().any(|l| {
        l.starts_with("Err:")
            || l.starts_with("E:")
            || l.starts_with("W: Failed to fetch")
            || l.starts_with("W: Some index files failed")
    })
}

pub(super) fn apt_write_sources(paths: &AgentPaths, mirror: &str, suite: &str) {
    let m = mirror.trim_end_matches('/');
    let body = format!(
        "# Managed by GoForLinux: fastest mirror chosen from your speed test.\n\
Types: deb\n\
URIs: {m}/\n\
Suites: {suite} {suite}-updates {suite}-backports\n\
Components: main restricted universe multiverse\n\
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n\n\
Types: deb\n\
URIs: {m}/\n\
Suites: {suite}-security\n\
Components: main restricted universe multiverse\n\
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n"
    );
    let _ = write_file_mode(
        &paths.root_path("/etc/apt/sources.list.d/ubuntu.sources"),
        body.as_bytes(),
        0o644,
    );
}

pub(super) fn dnf_run(paths: &AgentPaths, args: &[&str], policy: &ProxyPolicy) -> bool {
    let mut full = vec!["-y"];
    full.extend_from_slice(dnf_proxy_prefix(policy));
    full.extend_from_slice(args);
    run_logged_net(paths, "dnf", &full, &[], policy)
}

pub(super) fn dnf_install_each(paths: &AgentPaths, pkgs: &[&str], policy: &ProxyPolicy) -> bool {
    let mut ok = true;
    for &p in pkgs {
        if !dnf_run(paths, &["install", p], policy) {
            paths.log(&format!("DNF package unavailable or failed: {p}"));
            ok = false;
        }
    }
    ok
}

pub(super) fn dnf_conf_set(paths: &AgentPaths, key: &str, value: &str) {
    let conf = paths.root_path("/etc/dnf/dnf.conf");
    let raw = fs::read_to_string(&conf).unwrap_or_else(|_| "[main]\n".to_string());
    let mut out = Vec::new();
    let mut found = false;
    let mut saw_main = false;
    let prefix = format!("{key}=");
    for line in raw.lines() {
        if line.trim() == "[main]" {
            saw_main = true;
            out.push(line.to_string());
        } else if line.trim_start().starts_with(&prefix) {
            out.push(format!("{key}={value}"));
            found = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !found {
        if !saw_main {
            out.push("[main]".to_string());
        }
        out.push(format!("{key}={value}"));
    }
    let _ = write_file_mode(&conf, (out.join("\n") + "\n").as_bytes(), 0o644);
}

pub(super) fn format_baseurls(suffix: &str, mirrors: &[String]) -> String {
    mirrors
        .iter()
        .map(|m| format!("{}/{suffix}", m.trim_end_matches('/')))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn enable_i386_ubuntu(paths: &AgentPaths, policy: &ProxyPolicy) -> bool {
    let has_i386 = Command::new("dpkg")
        .arg("--print-foreign-architectures")
        .output()
        .ok()
        .is_some_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|l| l.trim() == "i386")
        });
    if !has_i386 && !run_logged(paths, "dpkg", &["--add-architecture", "i386"], &[]) {
        return false;
    }
    if paths.is_done("i386-apt-lists") {
        return true;
    }
    if apt_update_ok(paths, policy) {
        paths.mark_done("i386-apt-lists");
        true
    } else {
        false
    }
}

/// Strict 64-hex SHA-256 pin validator required before sideloading any direct package from an
/// untrusted removable `GFLCACHE/direct/` partition (prevents evil-maid `.deb`/`.rpm` injection).
pub(super) fn valid_sha256_pin(sha: Option<&str>) -> Option<&str> {
    let s = sha?.trim();
    if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(s)
    } else {
        None
    }
}

pub(super) fn create_private_cache_dir(prefix: &str) -> io::Result<PathBuf> {
    let mut rand = [0u8; 8];
    if getrandom::fill(&mut rand).is_err() {
        rand = (std::process::id() as u64).to_le_bytes();
    }
    let dir = PathBuf::from(format!("/var/cache/{prefix}-{}", hex::encode(rand)));
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

/// Returns `true` iff `rpm -U --test` reported missing dependencies AND every single missing
/// requirement is a harmless font metapackage (such as `liberation-fonts`, a 0-byte virtual
/// metapackage omitted from Fedora KDE Live even though system fonts are already installed).
pub(super) fn rpm_missing_deps_are_benign_font_meta(stderr: &str) -> bool {
    let mut missing = Vec::new();
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some((dep, _rest)) = trimmed.split_once(" is needed by ") {
            missing.push(dep.trim());
        }
    }
    !missing.is_empty() && missing.iter().all(|&d| d == "liberation-fonts")
}

/// Install a SHA-256-pinned offline `.rpm` from `GFLCACHE/direct/`.
///
/// NOTE: Only called AFTER `verify_package_file(..., Some(pinned_sha))` has cryptographically
/// verified the package digest against our 64-hex SHA-256 pin! Passing `--nosignature` avoids
/// RPM 6.0 (`%_pkgverify_level signature` on Fedora 45+) rejecting vendor packages before their
/// online GPG key can be fetched in air-gapped environments.
pub(super) fn install_offline_rpm(paths: &AgentPaths, dst_s: &str) -> bool {
    if run_logged(
        paths,
        "rpm",
        &["-Uvh", "--replacepkgs", "--nosignature", dst_s],
        &[],
    ) {
        return true;
    }
    // Check whether the only unmet dependency offline is a 0-byte font metapackage
    // (never bypass real missing shared library / binary dependencies). Force `LC_ALL=C` so
    // localized RPM output (e.g. `zh_CN` "被 ... 需要") parses deterministically.
    if let Ok(out) = Command::new("rpm")
        .env("LC_ALL", "C")
        .args(["-U", "--test", "--nosignature", dst_s])
        .output()
    {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if rpm_missing_deps_are_benign_font_meta(&stderr) {
            paths.log(
                "offline RPM only lacks 0-byte `liberation-fonts` metapackage (system fonts already present); installing offline with --nodeps",
            );
            return run_logged(
                paths,
                "rpm",
                &["-Uvh", "--replacepkgs", "--nosignature", "--nodeps", dst_s],
                &[],
            );
        }
    }
    false
}
