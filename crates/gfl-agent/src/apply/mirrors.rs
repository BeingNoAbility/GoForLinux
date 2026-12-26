use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use gfl_schema::{ContainerRuntime, RegionProfile, TargetPlanMeta};

use super::TargetOsKind;
use super::pkg::{
    apt_fix_broken, apt_install, apt_update_ok, apt_write_sources, dnf_conf_set, dnf_run,
    format_baseurls,
};
use crate::sys::{
    AgentPaths, ProxyPolicy, command_exists, download_verified_file, run_logged,
    run_logged_capture, write_file_mode, write_user_file,
};

/// Official RPM Fusion (Fedora 2020 -> F42..F46) RSA-4096 signing keys bundled in binary so
/// GPG verification is NEVER silently skipped on fresh Fedora Live systems lacking `distribution-gpg-keys`.
pub(super) const RPMFUSION_FREE_GPG_KEY: &str = include_str!(
    "../../../gfl-adapter/assets/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-free-fedora-2020"
);
pub(super) const RPMFUSION_NONFREE_GPG_KEY: &str = include_str!(
    "../../../gfl-adapter/assets/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-nonfree-fedora-2020"
);

pub fn apply_dev_cn_mirrors(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if !meta.use_mirrors || meta.region != RegionProfile::Cn {
        return true;
    }
    let pip_body = "[global]\nindex-url = https://pypi.tuna.tsinghua.edu.cn/simple\ntrusted-host = pypi.tuna.tsinghua.edu.cn";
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

pub(super) fn setup_mirrors(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => {
            let env_dropin = paths.root_path("/etc/environment.d/95-goforlinux-proxy.conf");
            if let ProxyPolicy::Explicit(secrets) = policy {
                let proxy_url = secrets
                    .proxy_https
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .or(secrets.proxy_http.as_deref().filter(|s| !s.is_empty()));
                if let Some(pu) = proxy_url {
                    let http = secrets
                        .proxy_http
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(pu);
                    // Never leak proxy credentials into world-readable 0644 `/etc/environment.d/`.
                    if !pu.contains('@') && !http.contains('@') {
                        let no_proxy = if secrets.no_proxy.is_empty() {
                            "localhost,127.0.0.1,::1"
                        } else {
                            &secrets.no_proxy
                        };
                        let body = format!(
                            "# Managed by GoForLinux\nHTTPS_PROXY={pu}\nhttps_proxy={pu}\nHTTP_PROXY={http}\nhttp_proxy={http}\nNO_PROXY={no_proxy}\nno_proxy={no_proxy}\n"
                        );
                        let _ = write_file_mode(&env_dropin, body.as_bytes(), 0o644);
                    }
                } else {
                    let _ = fs::remove_file(&env_dropin);
                }
            } else {
                // Clear stale GoForLinux proxy drop-ins when falling back to DirectOnly / retry.
                let _ = fs::remove_file(&env_dropin);
            }
            true
        }
        TargetOsKind::Ubuntu => {
            let _ = write_file_mode(
                &paths.root_path("/etc/apt/apt.conf.d/80goforlinux"),
                b"// GoForLinux: never hang on a slow or dead mirror.\nAcquire::Retries \"3\";\nAcquire::http::Timeout \"20\";\nAcquire::https::Timeout \"20\";\nAcquire::http::Pipeline-Depth \"0\";\n",
                0o644,
            );
            let apt_proxy_dropin = paths.root_path("/etc/apt/apt.conf.d/95goforlinux-proxy");
            if let ProxyPolicy::Explicit(secrets) = policy
                && (secrets.proxy_http.is_some() || secrets.proxy_https.is_some())
            {
                let _ = fs::remove_file(paths.root_path("/etc/apt/apt.conf.d/90curtin-aptproxy"));
                let mut pbody = String::new();
                if let Some(ref h) = secrets.proxy_http
                    && !h.is_empty()
                {
                    let fixed = h.replacen("socks5://", "socks5h://", 1);
                    pbody.push_str(&format!("Acquire::http::Proxy \"{fixed}\";\n"));
                }
                if let Some(ref hs) = secrets.proxy_https
                    && !hs.is_empty()
                {
                    let fixed = hs.replacen("socks5://", "socks5h://", 1);
                    pbody.push_str(&format!("Acquire::https::Proxy \"{fixed}\";\n"));
                }
                let _ = write_file_mode(&apt_proxy_dropin, pbody.as_bytes(), 0o600);
            } else if matches!(policy, ProxyPolicy::DirectOnly) {
                let _ = fs::remove_file(&apt_proxy_dropin);
                let _ = fs::remove_file(paths.root_path("/etc/apt/apt.conf.d/90curtin-aptproxy"));
            }
            let sources = paths.root_path("/etc/apt/sources.list.d/ubuntu.sources");
            // Store backup outside `/etc/apt/sources.list.d/` so APT never emits
            // invalid filename extension warnings.
            let orig = paths.state_dir.join("ubuntu.sources.gfl-orig");
            if sources.is_file() && !orig.exists() {
                let _ = fs::create_dir_all(&paths.state_dir);
                let _ = fs::copy(&sources, &orig);
            }
            let suite = meta.ubuntu_codename.as_deref().unwrap_or("resolute");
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
        TargetOsKind::FedoraMutable => {
            dnf_conf_set(paths, "max_parallel_downloads", "10");
            dnf_conf_set(paths, "timeout", "20");
            dnf_conf_set(paths, "minrate", "30k");
            let dnf_proxy_dropin =
                paths.root_path("/etc/dnf/libdnf5.conf.d/95-goforlinux-proxy.conf");
            if let ProxyPolicy::Explicit(secrets) = policy {
                let proxy_url = secrets
                    .proxy_https
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .or(secrets.proxy_http.as_deref().filter(|s| !s.is_empty()));
                if let Some(pu) = proxy_url {
                    if pu.contains('@') {
                        let _ = write_file_mode(
                            &dnf_proxy_dropin,
                            format!("[main]\nproxy={pu}\n").as_bytes(),
                            0o600,
                        );
                    } else {
                        dnf_conf_set(paths, "proxy", pu);
                    }
                } else {
                    let _ = fs::remove_file(&dnf_proxy_dropin);
                }
            } else if matches!(policy, ProxyPolicy::DirectOnly) {
                let _ = fs::remove_file(&dnf_proxy_dropin);
            }
            let override_path = paths.root_path("/etc/dnf/repos.override.d/80-goforlinux.repo");
            if meta.dnf_override && !meta.pkg_mirrors.is_empty() {
                let body = format!(
                    "# Managed by GoForLinux (speed-tested mirror chain). Delete to restore Fedora defaults.\n\
[fedora]\n\
metalink=\n\
baseurl={}\n\n\
[updates]\n\
metalink=\n\
baseurl={}\n",
                    format_baseurls(
                        "releases/$releasever/Everything/$basearch/os/",
                        &meta.pkg_mirrors
                    ),
                    format_baseurls(
                        "updates/$releasever/Everything/$basearch/",
                        &meta.pkg_mirrors
                    ),
                );
                let _ = write_file_mode(&override_path, body.as_bytes(), 0o644);
            }
            if paths.is_sandboxed() {
                return true;
            }
            for attempt in 1..=2 {
                if dnf_run(paths, &["makecache"], policy) {
                    return true;
                }
                paths.log(&format!("dnf makecache attempt {attempt}/2 failed"));
            }
            if override_path.exists() {
                paths.log("pinned Fedora mirrors failed; falling back to MirrorManager");
                let _ = fs::remove_file(&override_path);
                return dnf_run(paths, &["makecache"], policy);
            }
            false
        }
    }
}

/// Validate `rpmkeys --define '_pkgverify_level signature' --checksig` stdout strictly:
/// every checked RPM must report valid GPG signatures (`signatures OK` or `pgp` + `OK`) and
/// NEVER merely `digests OK` (which passes on unsigned RPMs when `_pkgverify_level` is not enforced!).
pub(super) fn rpmkeys_output_has_valid_signatures(stdout: &str, expected_count: usize) -> bool {
    let lines: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < expected_count {
        return false;
    }
    lines.iter().all(|line| {
        let upper = line.to_ascii_uppercase();
        if upper.contains("NOT OK") || upper.contains("NOKEY") || upper.contains("MISSING KEYS") {
            return false;
        }
        line.contains("signatures OK") || (line.contains("pgp") && line.ends_with("OK"))
    })
}

fn verify_rpm_gpg_signatures(paths: &AgentPaths, rpm_paths: &[&Path]) -> bool {
    let mut args = vec!["--define", "_pkgverify_level signature", "--checksig"];
    let path_strings: Vec<String> = rpm_paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    for s in &path_strings {
        args.push(s.as_str());
    }
    let Some(out) = run_logged_capture(paths, "rpmkeys", &args, &[("LC_ALL", "C"), ("LANG", "C")])
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    rpmkeys_output_has_valid_signatures(&stdout, rpm_paths.len())
}

/// Enable RPM Fusion Free + Nonfree with **mandatory** cryptographic GPG verification!
///
/// **P0 Fix**: Never silently skips `rpmkeys --checksig` when `distribution-gpg-keys` is absent.
/// Falls back to our bundled official RSA-4096 RPM Fusion keys, imports them via `rpmkeys --import`,
/// and strictly rejects any mirror whose RPM fails `rpmkeys --define '_pkgverify_level signature' --checksig`!
pub fn ensure_rpmfusion(paths: &AgentPaths, meta: &TargetPlanMeta, policy: &ProxyPolicy) -> bool {
    if Command::new("rpm")
        .args(["-q", "rpmfusion-free-release", "rpmfusion-nonfree-release"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        return true;
    }

    let v = &meta.fedora_version;
    let bundled_dir = paths.lib_dir.join("rpmfusion-gpg");
    let bundled_free = bundled_dir.join("RPM-GPG-KEY-rpmfusion-free-fedora-2020");
    let bundled_nonfree = bundled_dir.join("RPM-GPG-KEY-rpmfusion-nonfree-fedora-2020");
    let _ = write_file_mode(&bundled_free, RPMFUSION_FREE_GPG_KEY.as_bytes(), 0o644);
    let _ = write_file_mode(
        &bundled_nonfree,
        RPMFUSION_NONFREE_GPG_KEY.as_bytes(),
        0o644,
    );

    let sys_free = PathBuf::from(format!(
        "/usr/share/distribution-gpg-keys/rpmfusion/RPM-GPG-KEY-rpmfusion-free-fedora-{v}"
    ));
    let sys_nonfree = PathBuf::from(format!(
        "/usr/share/distribution-gpg-keys/rpmfusion/RPM-GPG-KEY-rpmfusion-nonfree-fedora-{v}"
    ));
    let free_key = if sys_free.is_file() {
        sys_free
    } else {
        bundled_free
    };
    let nonfree_key = if sys_nonfree.is_file() {
        sys_nonfree
    } else {
        bundled_nonfree
    };

    if !command_exists("rpmkeys") {
        paths.log("rpmkeys missing: refusing to install unverified RPM Fusion release packages");
        return false;
    }
    if !run_logged(
        paths,
        "rpmkeys",
        &[
            "--import",
            &free_key.to_string_lossy(),
            &nonfree_key.to_string_lossy(),
        ],
        &[],
    ) {
        paths.log("failed to import RPM Fusion GPG keys via rpmkeys");
        return false;
    }

    let tmpdir = PathBuf::from(format!("/var/cache/goforlinux-rpmf-{}", std::process::id()));
    let _ = fs::create_dir_all(&tmpdir);
    let free_rpm = tmpdir.join(format!("rpmfusion-free-release-{v}.noarch.rpm"));
    let nonfree_rpm = tmpdir.join(format!("rpmfusion-nonfree-release-{v}.noarch.rpm"));

    let mut installed = false;
    for base in &meta.rpmfusion_mirrors {
        let b = base.trim_end_matches('/');
        let _ = fs::remove_file(&free_rpm);
        let _ = fs::remove_file(&nonfree_rpm);
        let free_url = format!("{b}/free/fedora/rpmfusion-free-release-{v}.noarch.rpm");
        let nonfree_url = format!("{b}/nonfree/fedora/rpmfusion-nonfree-release-{v}.noarch.rpm");
        if !download_verified_file(paths, &free_url, &free_rpm, None, policy)
            || !download_verified_file(paths, &nonfree_url, &nonfree_rpm, None, policy)
        {
            continue;
        }
        // Mandatory cryptographic GPG signature verification (`_pkgverify_level signature` +
        // strict stdout `signatures OK` check) before DNF install — blocks unsigned RPMs!
        if !verify_rpm_gpg_signatures(paths, &[free_rpm.as_path(), nonfree_rpm.as_path()]) {
            paths.log(&format!(
                "RPM Fusion GPG signature verification FAILED for mirror {b}"
            ));
            continue;
        }
        if dnf_run(
            paths,
            &[
                "install",
                &free_rpm.to_string_lossy(),
                &nonfree_rpm.to_string_lossy(),
            ],
            policy,
        ) {
            paths.log(&format!("RPM Fusion enabled & GPG-verified via {b}"));
            if meta.dnf_override {
                let override_path =
                    paths.root_path("/etc/dnf/repos.override.d/81-goforlinux-rpmfusion.repo");
                let mut body = String::from("# Managed by GoForLinux\n");
                for kind in ["free", "nonfree"] {
                    body.push_str(&format!(
                        "[rpmfusion-{kind}]\nmetalink=\nbaseurl={}\n\
[rpmfusion-{kind}-updates]\nmetalink=\nbaseurl={}\n",
                        format_baseurls(
                            &format!("{kind}/fedora/releases/$releasever/Everything/$basearch/os/"),
                            &meta.rpmfusion_mirrors
                        ),
                        format_baseurls(
                            &format!("{kind}/fedora/updates/$releasever/$basearch/"),
                            &meta.rpmfusion_mirrors
                        ),
                    ));
                }
                let _ = write_file_mode(&override_path, body.as_bytes(), 0o644);
            }
            let _ = dnf_run(paths, &["makecache"], policy);
            installed = true;
            break;
        }
    }
    let _ = fs::remove_dir_all(&tmpdir);
    installed
}
