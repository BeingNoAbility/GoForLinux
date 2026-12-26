//! Ubuntu APT package operations for `gfl-agent`.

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
