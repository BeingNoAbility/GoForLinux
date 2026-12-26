//! Ubuntu developer toolchain & rootless Podman / Docker Engine provisioning.

use std::fs;

use gfl_schema::{ContainerRuntime, TargetPlanMeta, TargetPlanSecrets};

use super::pkg::{apt_install, apt_install_each};
use super::systemd_env_escape;
use crate::sys::{
    AgentPaths, ProxyPolicy, command_exists, group_exists, is_in_chroot, run_logged,
    write_file_mode,
};

pub fn configure_docker_proxy(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
) {
    if meta.container_runtime != ContainerRuntime::Docker {
        return;
    }
    let mut clean = secrets.clone();
    clean.strip_host_only_proxies();
    if clean.proxy_http.is_none() && clean.proxy_https.is_none() {
        return;
    }
    let mut body = String::from(
        "# Managed by GoForLinux (mode 0600 to protect any proxy credentials).\n[Service]\n",
    );
    if let Some(ref h) = clean.proxy_http
        && !h.is_empty()
    {
        let e = systemd_env_escape(h);
        body.push_str(&format!(
            "Environment=\"HTTP_PROXY={e}\"\nEnvironment=\"http_proxy={e}\"\n"
        ));
    }
    if let Some(ref hs) = clean.proxy_https
        && !hs.is_empty()
    {
        let e = systemd_env_escape(hs);
        body.push_str(&format!(
            "Environment=\"HTTPS_PROXY={e}\"\nEnvironment=\"https_proxy={e}\"\n"
        ));
    }
    if !clean.no_proxy.is_empty() {
        let e = systemd_env_escape(&clean.no_proxy);
        body.push_str(&format!(
            "Environment=\"NO_PROXY={e}\"\nEnvironment=\"no_proxy={e}\"\n"
        ));
    }
    let dropin = paths.root_path("/etc/systemd/system/docker.service.d/95-goforlinux-proxy.conf");
    let _ = write_file_mode(&dropin, body.as_bytes(), 0o600);
    if !paths.is_sandboxed() && !is_in_chroot() && command_exists("systemctl") {
        let _ = run_logged(paths, "systemctl", &["daemon-reload"], &[]);
        let _ = run_logged(paths, "systemctl", &["try-restart", "docker.service"], &[]);
    }
}

pub(super) fn next_free_subid_start(existing: &str) -> u32 {
    let mut max_end = 100_000u32;
    for line in existing.lines() {
        let mut parts = line.trim().split(':');
        let (_user, Some(start_s), Some(count_s)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if let (Ok(start), Ok(count)) = (start_s.parse::<u32>(), count_s.parse::<u32>()) {
            max_end = max_end.max(start.saturating_add(count));
        }
    }
    if max_end <= 100_000 {
        100_000
    } else {
        let blocks = max_end.saturating_sub(100_000).div_ceil(65_536);
        100_000u32.saturating_add(blocks.saturating_mul(65_536))
    }
}

pub fn sync_container_access(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
) {
    match meta.container_runtime {
        ContainerRuntime::None => {}
        ContainerRuntime::PodmanRootless => {
            if meta.username.is_empty() {
                return;
            }
            for (file, flag) in [
                ("/etc/subuid", "--add-subuids"),
                ("/etc/subgid", "--add-subgids"),
            ] {
                let p = paths.root_path(file);
                let existing = fs::read_to_string(&p).unwrap_or_default();
                let prefix = format!("{}:", meta.username);
                if existing.lines().any(|l| l.starts_with(&prefix)) {
                    continue;
                }
                let start = next_free_subid_start(&existing);
                let end = start.saturating_add(65_535);
                let range_arg = format!("{start}-{end}");
                if !paths.is_sandboxed()
                    && command_exists("usermod")
                    && run_logged(paths, "usermod", &[flag, &range_arg, &meta.username], &[])
                {
                    continue;
                }
                let mut next = existing;
                if !next.is_empty() && !next.ends_with('\n') {
                    next.push('\n');
                }
                next.push_str(&format!("{}:{start}:65536\n", meta.username));
                let _ = write_file_mode(&p, next.as_bytes(), 0o644);
            }
        }
        ContainerRuntime::Docker => {
            configure_docker_proxy(paths, meta, secrets);
            if !paths.is_sandboxed()
                && command_exists("usermod")
                && group_exists(&paths.root_prefix, "docker")
            {
                let _ = run_logged(paths, "usermod", &["-aG", "docker", &meta.username], &[]);
            }
        }
    }
}

pub(super) fn setup_dev_toolchain(paths: &AgentPaths, policy: &ProxyPolicy) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    if !apt_install(
        paths,
        &[
            "build-essential",
            "git",
            "curl",
            "wget",
            "cmake",
            "pkg-config",
            "python3-venv",
            "python3-pip",
        ],
        policy,
    ) {
        return false;
    }
    let _ = apt_install_each(paths, &["ripgrep", "tmux", "fonts-jetbrains-mono"], policy);
    true
}

pub(super) fn setup_container_runtime(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_sandboxed() {
        sync_container_access(paths, meta, secrets);
        return true;
    }
    let enable_unit = |unit: &str| {
        if is_in_chroot() {
            run_logged(paths, "systemctl", &["enable", unit], &[])
        } else {
            run_logged(paths, "systemctl", &["enable", "--now", unit], &[])
        }
    };
    match meta.container_runtime {
        ContainerRuntime::None => true,
        ContainerRuntime::PodmanRootless => {
            if !apt_install(paths, &["podman", "uidmap"], policy) {
                return false;
            }
            let _ = apt_install_each(paths, &["slirp4netns", "passt", "podman-compose"], policy);
            true
        }
        ContainerRuntime::Docker => {
            if !apt_install(paths, &["docker.io"], policy) {
                return false;
            }
            let _ = apt_install_each(
                paths,
                &["docker-compose-v2", "docker-compose", "docker-buildx"],
                policy,
            );
            if command_exists("systemctl") {
                let _ = enable_unit("docker.service");
            }
            true
        }
    }
}
