use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use gfl_schema::TargetPlanMeta;

use super::TargetOsKind;
use super::mirrors::ensure_rpmfusion;
use super::pkg::{
    apt_install, apt_install_each, apt_update_ok, create_private_cache_dir, dnf_install_each,
    dnf_run, enable_i386_ubuntu, install_offline_rpm, valid_sha256_pin,
};
use crate::sys::{
    AgentPaths, ProxyPolicy, command_exists, download_verified_file, run_logged,
    verify_package_file, write_file_mode,
};

fn preseed_steam_eula() {
    if !command_exists("debconf-set-selections") {
        return;
    }
    for owner in ["steam", "steam-installer"] {
        if let Ok(mut child) = Command::new("debconf-set-selections")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = write!(
                    stdin,
                    "{owner} steam/question select I AGREE\n{owner} steam/license note \n"
                );
            }
            let _ = child.wait();
        }
    }
}

pub(super) fn try_offline_direct_only(paths: &AgentPaths, meta: &TargetPlanMeta, cache_dir: &Path) {
    if TargetOsKind::from_meta(meta).is_atomic()
        || meta.direct_packages.is_empty()
        || paths.is_sandboxed()
    {
        return;
    }
    let Ok(tmpdir) = create_private_cache_dir("goforlinux-off") else {
        return;
    };
    for (idx, pkg) in meta.direct_packages.iter().enumerate() {
        let marker = format!("direct-{}", pkg.id);
        if paths.is_done(&marker) {
            continue;
        }
        let cached = cache_dir
            .join("direct")
            .join(format!("{}.{}", pkg.id, pkg.ext));
        if !cached.is_file() {
            continue;
        }
        let Some(pinned_sha) = valid_sha256_pin(pkg.sha256.as_deref()) else {
            paths.log(&format!(
                "SECURITY: refusing unpinned GFLCACHE/direct package `{}` (missing 64-hex SHA-256 pin)",
                pkg.id
            ));
            continue;
        };
        let dst = tmpdir.join(format!("gfl-offline-{idx}.{}", pkg.ext));
        if fs::copy(&cached, &dst).is_err() {
            continue;
        }
        if !verify_package_file(paths, &dst, Some(pinned_sha)) {
            let _ = fs::remove_file(&dst);
            continue;
        }
        paths.mark_done("offline-cache-used");
        let dst_s = dst.to_string_lossy().into_owned();
        let ok = match pkg.ext.as_str() {
            "deb" => {
                if run_logged(paths, "dpkg", &["-i", &dst_s], &[]) {
                    true
                } else {
                    if let Ok(out) = Command::new("dpkg-deb")
                        .args(["-f", &dst_s, "Package"])
                        .output()
                        && out.status.success()
                    {
                        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        if !name.is_empty() {
                            let _ = run_logged(
                                paths,
                                "dpkg",
                                &["--remove", "--force-remove-reinstreq", &name],
                                &[],
                            );
                        }
                    }
                    false
                }
            }
            "rpm" => install_offline_rpm(paths, &dst_s),
            _ => false,
        };
        if ok {
            paths.mark_done(&marker);
            paths.clear_failure(&format!("app:{}", pkg.id));
        }
        let _ = fs::remove_file(&dst);
    }
    let _ = fs::remove_dir_all(&tmpdir);
}

/// Configure official GPG-signed APT / DNF vendor repositories for Google Chrome & VS Code so
/// online installs verify every package via APT `Signed-By` / DNF `gpgcheck=1` instead of
/// executing unpinned floating download URLs.
fn install_official_gpg_repo_app(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    app_id: &str,
    policy: &ProxyPolicy,
) -> Option<bool> {
    struct VendorRepoSpec {
        key_url: &'static str,
        apt_keyring: &'static str,
        apt_sources_file: &'static str,
        apt_uri: &'static str,
        apt_suite: &'static str,
        apt_component: &'static str,
        apt_pkg: &'static str,
        dnf_repo_file: &'static str,
        dnf_repo_id: &'static str,
        dnf_repo_name: &'static str,
        dnf_baseurl: &'static str,
        dnf_pkg: &'static str,
    }

    let spec = match app_id {
        "chrome" => VendorRepoSpec {
            key_url: "https://dl.google.com/linux/linux_signing_key.pub",
            apt_keyring: "/etc/apt/keyrings/google-chrome.gpg",
            apt_sources_file: "/etc/apt/sources.list.d/google-chrome.sources",
            apt_uri: "https://dl.google.com/linux/chrome/deb/",
            apt_suite: "stable",
            apt_component: "main",
            apt_pkg: "google-chrome-stable",
            dnf_repo_file: "/etc/yum.repos.d/google-chrome.repo",
            dnf_repo_id: "google-chrome",
            dnf_repo_name: "Google Chrome",
            dnf_baseurl: "https://dl.google.com/linux/chrome/rpm/stable/x86_64",
            dnf_pkg: "google-chrome-stable",
        },
        "vscode" => VendorRepoSpec {
            key_url: "https://packages.microsoft.com/keys/microsoft.asc",
            apt_keyring: "/etc/apt/keyrings/packages.microsoft.gpg",
            apt_sources_file: "/etc/apt/sources.list.d/vscode.sources",
            apt_uri: "https://packages.microsoft.com/repos/code",
            apt_suite: "stable",
            apt_component: "main",
            apt_pkg: "code",
            dnf_repo_file: "/etc/yum.repos.d/vscode.repo",
            dnf_repo_id: "vscode",
            dnf_repo_name: "Visual Studio Code",
            dnf_baseurl: "https://packages.microsoft.com/yumrepos/vscode",
            dnf_pkg: "code",
        },
        _ => return None,
    };

    let Ok(key_dir) = create_private_cache_dir("goforlinux-keys") else {
        paths.log(&format!(
            "failed to create private key staging dir for {app_id}"
        ));
        return Some(false);
    };
    let tmp_key = key_dir.join(format!("{app_id}.asc"));
    if !download_verified_file(paths, spec.key_url, &tmp_key, None, policy) {
        let _ = fs::remove_dir_all(&key_dir);
        paths.log(&format!(
            "failed to fetch official GPG signing key for {app_id} from {}",
            spec.key_url
        ));
        return Some(false);
    }

    let ok = match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => false,
        TargetOsKind::Ubuntu => {
            if !command_exists("gpg") {
                let _ = apt_install(paths, &["gpg"], policy);
            }
            let keyring_path = paths.root_path(spec.apt_keyring);
            if let Some(parent) = keyring_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let dearmor_ok = command_exists("gpg")
                && run_logged(
                    paths,
                    "gpg",
                    &[
                        "--dearmor",
                        "--yes",
                        "-o",
                        &keyring_path.to_string_lossy(),
                        &tmp_key.to_string_lossy(),
                    ],
                    &[],
                );
            if dearmor_ok {
                // Prevent Chrome / VS Code postinst scripts from writing duplicate `.list`
                // repositories that conflict with our `Signed-By` deb822 `.sources` entry.
                if app_id == "chrome" {
                    let _ = write_file_mode(
                        &paths.root_path("/etc/default/google-chrome"),
                        b"repo_add_once=\"false\"\nrepo_reenable_on_distupgrade=\"false\"\n",
                        0o644,
                    );
                } else if app_id == "vscode" && command_exists("debconf-set-selections") {
                    let _ = std::process::Command::new("sh")
                        .args([
                            "-c",
                            "printf 'code code/add-microsoft-repo boolean false\\n' | debconf-set-selections",
                        ])
                        .status();
                }
                let sources_path = paths.root_path(spec.apt_sources_file);
                let sources = format!(
                    "Types: deb\nURIs: {}\nSuites: {}\nComponents: {}\nArchitectures: amd64\nSigned-By: {}\n",
                    spec.apt_uri, spec.apt_suite, spec.apt_component, spec.apt_keyring
                );
                let _ = write_file_mode(&sources_path, sources.as_bytes(), 0o644);
                let installed =
                    apt_update_ok(paths, policy) && apt_install(paths, &[spec.apt_pkg], policy);
                if !installed {
                    // Roll back failed vendor repo so a broken/unreachable vendor endpoint never
                    // poisons subsequent `apt update` runs on the target OS.
                    let _ = fs::remove_file(&sources_path);
                }
                installed
            } else {
                false
            }
        }
        TargetOsKind::FedoraMutable => {
            let import_ok = command_exists("rpmkeys")
                && run_logged(
                    paths,
                    "rpmkeys",
                    &["--import", &tmp_key.to_string_lossy()],
                    &[],
                );
            if import_ok {
                let repo_path = paths.root_path(spec.dnf_repo_file);
                let repo = format!(
                    "[{}]\nname={}\nbaseurl={}\nenabled=1\ngpgcheck=1\ngpgkey={}\n",
                    spec.dnf_repo_id, spec.dnf_repo_name, spec.dnf_baseurl, spec.key_url
                );
                let _ = write_file_mode(&repo_path, repo.as_bytes(), 0o644);
                let installed = dnf_run(paths, &["install", spec.dnf_pkg], policy);
                if !installed {
                    let _ = fs::remove_file(&repo_path);
                }
                installed
            } else {
                false
            }
        }
    };
    let _ = fs::remove_dir_all(&key_dir);
    if ok {
        paths.log(&format!(
            "installed `{app_id}` via official GPG-verified repository"
        ));
    }
    Some(ok)
}

pub(super) fn setup_native_apps(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
    cache_dir: Option<&Path>,
) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    let mut ok = true;
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => return true,
        TargetOsKind::Ubuntu => {
            if !meta.apt_packages.is_empty() {
                if meta.apt_packages.iter().any(|p| p.starts_with("steam")) {
                    let _ = enable_i386_ubuntu(paths, policy);
                    preseed_steam_eula();
                }
                let refs: Vec<&str> = meta.apt_packages.iter().map(String::as_str).collect();
                if !apt_install_each(paths, &refs, policy) {
                    ok = false;
                }
            }
        }
        TargetOsKind::FedoraMutable => {
            if meta.needs_rpmfusion && !ensure_rpmfusion(paths, meta, policy) {
                ok = false;
            }
            if !meta.dnf_packages.is_empty() {
                let refs: Vec<&str> = meta.dnf_packages.iter().map(String::as_str).collect();
                if !dnf_install_each(paths, &refs, policy) {
                    ok = false;
                }
            }
        }
    }

    if !meta.direct_packages.is_empty() {
        let Ok(tmpdir) = create_private_cache_dir("goforlinux-dl") else {
            return false;
        };
        for (idx, pkg) in meta.direct_packages.iter().enumerate() {
            let marker = format!("direct-{}", pkg.id);
            if paths.is_done(&marker) {
                paths.clear_failure(&format!("app:{}", pkg.id));
                continue;
            }
            let dst = tmpdir.join(format!("gfl-pkg-{idx}.{}", pkg.ext));
            let dst_s = dst.to_string_lossy().into_owned();
            let mut installed = false;

            // 1. Try SHA-256-pinned offline cache first (fail-closed: never accept unpinned GFLCACHE/direct).
            if let Some(cdir) = cache_dir {
                let cached = cdir.join("direct").join(format!("{}.{}", pkg.id, pkg.ext));
                if cached.is_file() {
                    if let Some(pinned_sha) = valid_sha256_pin(pkg.sha256.as_deref()) {
                        if fs::copy(&cached, &dst).is_ok()
                            && verify_package_file(paths, &dst, Some(pinned_sha))
                        {
                            paths.mark_done("offline-cache-used");
                            installed = match pkg.ext.as_str() {
                                "deb" => {
                                    apt_install(paths, &[&dst_s], policy)
                                        || run_logged(paths, "dpkg", &["-i", &dst_s], &[])
                                }
                                "rpm" => {
                                    install_offline_rpm(paths, &dst_s)
                                        || dnf_run(paths, &["install", &dst_s], policy)
                                }
                                _ => false,
                            };
                        } else {
                            let _ = fs::remove_file(&dst);
                        }
                    } else {
                        paths.log(&format!(
                            "SECURITY: refusing unpinned GFLCACHE/direct package `{}` (missing 64-hex SHA-256 pin)",
                            pkg.id
                        ));
                    }
                }
            }

            // 2. For Chrome & VS Code, prefer official GPG-signed APT / DNF vendor repos over
            //    unpinned floating `.deb`/`.rpm` URLs.
            if !installed
                && let Some(repo_ok) = install_official_gpg_repo_app(paths, meta, &pkg.id, policy)
            {
                installed = repo_ok;
            }

            // 3. Fall back to HTTPS-only verified download (enforcing pinned SHA-256 when present).
            if !installed {
                if pkg.sha256.as_deref().is_none_or(str::is_empty) {
                    paths.log(&format!(
                        "SECURITY NOTICE: downloading unpinned vendor package `{}` over strict HTTPS-only ({})",
                        pkg.id, pkg.url
                    ));
                }
                if download_verified_file(paths, &pkg.url, &dst, pkg.sha256.as_deref(), policy) {
                    installed = match pkg.ext.as_str() {
                        "deb" => apt_install(paths, &[&dst_s], policy),
                        "rpm" => dnf_run(paths, &["install", &dst_s], policy),
                        _ => false,
                    };
                }
            }

            if installed {
                paths.mark_done(&marker);
                paths.clear_failure(&format!("app:{}", pkg.id));
            } else {
                paths.record_failure(&format!("app:{}", pkg.id));
                ok = false;
            }
            let _ = fs::remove_file(&dst);
        }
        let _ = fs::remove_dir_all(&tmpdir);
    }

    ok
}

pub(super) fn setup_flatpak_base(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => command_exists("flatpak"),
        TargetOsKind::Ubuntu => {
            if !apt_install(paths, &["flatpak"], policy) {
                return false;
            }
            let _ = apt_install_each(
                paths,
                &["gnome-software-plugin-flatpak", "libnotify-bin"],
                policy,
            );
            true
        }
        TargetOsKind::FedoraMutable => {
            if !command_exists("flatpak") && !dnf_run(paths, &["install", "flatpak"], policy) {
                return false;
            }
            let _ = dnf_install_each(paths, &["libnotify"], policy);
            true
        }
    }
}
