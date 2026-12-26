//! Ubuntu 26.04 APT deb822 mirror selection & Mainland China developer mirror tuning.

use std::fs;

use gfl_schema::{ContainerRuntime, RegionProfile, TargetPlanMeta};

use super::pkg::{apt_fix_broken, apt_install, apt_update_ok, apt_write_sources};
use crate::sys::{AgentPaths, ProxyPolicy, command_exists, write_file_mode, write_user_file};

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
