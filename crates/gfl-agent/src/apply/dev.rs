use std::fs;
use std::path::Path;

use gfl_schema::{ContainerRuntime, TargetPlanMeta, TargetPlanSecrets};

use super::pkg::{apt_install, apt_install_each, dnf_install_each, dnf_run};
use super::{TargetOsKind, systemd_env_escape};
use crate::sys::{
    AgentPaths, ProxyPolicy, command_exists, ensure_etc_group_entry, group_exists, is_in_chroot,
    run_logged, write_file_mode,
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
    if TargetOsKind::from_meta(meta).is_atomic() {
        let podman_dropin =
            paths.root_path("/etc/systemd/system/podman.service.d/95-goforlinux-proxy.conf");
        let _ = write_file_mode(&podman_dropin, body.as_bytes(), 0o600);
    }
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
        // Align to a clean 65536 block above any pre-existing range.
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
                let _ = ensure_etc_group_entry(&paths.root_prefix, "docker");
                let _ = run_logged(paths, "usermod", &["-aG", "docker", &meta.username], &[]);
            }
        }
    }
}

pub(super) fn setup_dev_toolchain(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => true,
        TargetOsKind::Ubuntu => {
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
        TargetOsKind::FedoraMutable => {
            if !dnf_run(
                paths,
                &[
                    "install",
                    "gcc",
                    "gcc-c++",
                    "make",
                    "git",
                    "curl",
                    "wget",
                    "cmake",
                    "pkgconf-pkg-config",
                    "python3-pip",
                ],
                policy,
            ) {
                return false;
            }
            let _ = dnf_install_each(paths, &["ripgrep", "tmux", "jetbrains-mono-fonts"], policy);
            true
        }
    }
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
    match (TargetOsKind::from_meta(meta), meta.container_runtime) {
        (_, ContainerRuntime::None) => true,
        (TargetOsKind::FedoraAtomic, runtime) => {
            if runtime == ContainerRuntime::Docker {
                let has_native_docker = Path::new("/usr/lib/systemd/system/docker.socket").exists()
                    || Path::new("/usr/lib/systemd/system/docker.service").exists();
                if has_native_docker && command_exists("systemctl") {
                    if Path::new("/usr/lib/systemd/system/docker.socket").exists() {
                        let _ = enable_unit("docker.socket");
                    } else {
                        let _ = enable_unit("docker.service");
                    }
                } else if Path::new("/usr/lib/systemd/system/podman.socket").exists() {
                    // Bazzite standard images ship Podman without `dockerd`; expose full Docker CLI &
                    // `/run/docker.sock` compatibility via `podman.socket` (mirroring `podman-docker`).
                    if command_exists("systemctl") {
                        let _ = enable_unit("podman.socket");
                    }
                    if !paths.root_path("/usr/bin/docker").exists()
                        && paths.root_path("/usr/bin/podman").is_file()
                    {
                        let _ = write_file_mode(
                            &paths.root_path("/usr/local/bin/docker"),
                            b"#!/bin/sh\nexec /usr/bin/podman \"$@\"\n",
                            0o755,
                        );
                    }
                    let tmpf = paths.root_path("/etc/tmpfiles.d/95-goforlinux-podman-docker.conf");
                    let _ = write_file_mode(
                        &tmpf,
                        b"# Managed by GoForLinux: Docker API socket compatibility via podman.socket\nL+ /run/docker.sock - - - - /run/podman/podman.sock\n",
                        0o644,
                    );
                    if !is_in_chroot() && command_exists("systemd-tmpfiles") {
                        let _ = run_logged(
                            paths,
                            "systemd-tmpfiles",
                            &[
                                "--create",
                                "/etc/tmpfiles.d/95-goforlinux-podman-docker.conf",
                            ],
                            &[],
                        );
                    }
                }
            }
            sync_container_access(paths, meta, secrets);
            true
        }
        (TargetOsKind::Ubuntu, ContainerRuntime::PodmanRootless) => {
            if !apt_install(paths, &["podman", "uidmap"], policy) {
                return false;
            }
            let _ = apt_install_each(paths, &["slirp4netns", "passt", "podman-compose"], policy);
            true
        }
        (TargetOsKind::Ubuntu, ContainerRuntime::Docker) => {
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
        (TargetOsKind::FedoraMutable, ContainerRuntime::PodmanRootless) => {
            if !dnf_run(paths, &["install", "podman", "shadow-utils"], policy) {
                return false;
            }
            let _ = dnf_install_each(paths, &["passt", "slirp4netns", "podman-compose"], policy);
            true
        }
        (TargetOsKind::FedoraMutable, ContainerRuntime::Docker) => {
            // Require `moby-engine` (which provides `dockerd` + `docker.service`); never fall back
            // to daemon-less `docker-cli` and falsely claim Docker setup succeeded.
            if !dnf_run(paths, &["install", "moby-engine"], policy) {
                return false;
            }
            let _ = dnf_install_each(paths, &["docker-compose"], policy);
            if command_exists("systemctl") {
                let _ = enable_unit("docker.service");
            }
            true
        }
    }
}
