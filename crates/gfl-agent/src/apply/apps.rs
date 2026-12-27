//! Ubuntu native APT packages, official GPG-signed vendor APT repos, and Flatpak base setup.

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use gfl_schema::{TargetPlanMeta, VendorAptRepoPlan};

use super::pkg::{
    apt_install, apt_install_each, apt_update_ok, create_private_cache_dir, enable_i386_ubuntu,
};
use crate::sys::{
    AgentPaths, ProxyPolicy, command_exists, download_verified_file, run_logged, write_file_mode,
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

/// Pre-write offline APT guardrails BEFORE `apt-local.sqfs` installation:
/// - `90-gfl-no-snap-plugin` (`Pin-Priority: -1`) when Zero-Snap is enabled;
/// - `/etc/default/google-chrome` & `/etc/default/microsoft-edge` (`repo_add_once="false"`) so
///   Chromium vendor postinst scripts never inject duplicate `.list` entries alongside our
///   deb822 `.sources` files;
/// - debconf preseed `code code/add-microsoft-repo boolean false` for VS Code.
pub(crate) fn preconfigure_offline_apt_guardrails(paths: &AgentPaths, meta: &TargetPlanMeta) {
    if meta.zero_snap_experience {
        let pin_path = paths.root_path("/etc/apt/preferences.d/90-gfl-no-snap-plugin");
        let _ = write_file_mode(
            &pin_path,
            b"Package: gnome-software-plugin-snap\nPin: release *\nPin-Priority: -1\n",
            0o644,
        );
    }
    if meta.vendor_apt_repos.iter().any(|r| r.id == "chrome") {
        let _ = write_file_mode(
            &paths.root_path("/etc/default/google-chrome"),
            b"repo_add_once=\"false\"\nrepo_reenable_on_distupgrade=\"false\"\n",
            0o644,
        );
    }
    if meta.vendor_apt_repos.iter().any(|r| r.id == "edge") {
        let _ = write_file_mode(
            &paths.root_path("/etc/default/microsoft-edge"),
            b"repo_add_once=\"false\"\nrepo_reenable_on_distupgrade=\"false\"\n",
            0o644,
        );
    }
    if !paths.is_sandboxed()
        && meta.vendor_apt_repos.iter().any(|r| r.id == "vscode")
        && command_exists("debconf-set-selections")
        && let Ok(mut child) = Command::new("debconf-set-selections")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = writeln!(stdin, "code code/add-microsoft-repo boolean false");
        }
        let _ = child.wait();
    }
}

/// Verify that `gpg --show-keys --with-colons` output contains at least one active (non-revoked,
/// non-expired) primary `pub` key and that EVERY primary key in the keyring matches the exact
/// 40-hex `expected_fpr` (prevents multi-key keyring poisoning and revoked/expired keys).
fn keyring_colons_match_primary_fpr(colons_stdout: &str, expected_fpr: &str) -> bool {
    let expected = expected_fpr.trim().to_ascii_uppercase();
    if expected.len() != 40 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let mut primary_count = 0usize;
    let mut expect_primary_fpr = false;
    for line in colons_stdout.lines() {
        let mut cols = line.split(':');
        match cols.next() {
            Some("pub") => {
                // Field 2 (index 1) is calculated trust/validity: `r` = revoked, `e` = expired.
                let validity = cols.next().unwrap_or("");
                if matches!(validity, "r" | "e" | "d") {
                    return false;
                }
                expect_primary_fpr = true;
            }
            Some("sub") => {
                expect_primary_fpr = false;
            }
            Some("fpr") if expect_primary_fpr => {
                expect_primary_fpr = false;
                primary_count += 1;
                let matches = cols
                    .nth(8)
                    .is_some_and(|fpr| fpr.trim().eq_ignore_ascii_case(&expected));
                if !matches {
                    return false;
                }
            }
            _ => {}
        }
    }
    primary_count >= 1 && !expect_primary_fpr
}

/// Verify that a GPG keyring file contains ONLY the pinned 40-hex primary key fingerprint before
/// trusting it in `/etc/apt/sources.list.d/*.sources`.
fn verify_gpg_keyring_fingerprint(keyring_path: &std::path::Path, expected_fpr: &str) -> bool {
    let Ok(out) = Command::new("gpg")
        .args([
            "--show-keys",
            "--with-colons",
            &keyring_path.to_string_lossy(),
        ])
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    keyring_colons_match_primary_fpr(&String::from_utf8_lossy(&out.stdout), expected_fpr)
}

/// Configure an official GPG-signed APT vendor repository (`deb822 .sources` + `Signed-By`)
/// after verifying its key fingerprint against the catalog pin.
fn install_vendor_apt_repo(
    paths: &AgentPaths,
    repo: &VendorAptRepoPlan,
    policy: &ProxyPolicy,
) -> bool {
    let marker = format!("vendor-apt-{}", repo.id);
    if paths.is_done(&marker) {
        paths.clear_failure(&format!("app:{}", repo.id));
        return true;
    }
    let Ok(key_dir) = create_private_cache_dir("goforlinux-keys") else {
        paths.log(&format!(
            "failed to create private key staging dir for {}",
            repo.id
        ));
        return false;
    };
    let tmp_key = key_dir.join(format!("{}.asc", repo.id));
    if !download_verified_file(paths, &repo.gpg_key_url, &tmp_key, None, policy) {
        let _ = fs::remove_dir_all(&key_dir);
        paths.log(&format!(
            "failed to fetch official GPG key for {} from {}",
            repo.id, repo.gpg_key_url
        ));
        return false;
    }
    if !command_exists("gpg") {
        let _ = apt_install(paths, &["gpg"], policy);
    }
    // Dearmor into the private 0700 temp dir FIRST and verify primary fingerprint + non-revoked
    // validity BEFORE atomically installing into `/etc/apt/keyrings/` (zero unverified window).
    let tmp_gpg = key_dir.join(format!("{}.gpg", repo.id));
    let dearmor_ok = command_exists("gpg")
        && run_logged(
            paths,
            "gpg",
            &[
                "--dearmor",
                "--yes",
                "-o",
                &tmp_gpg.to_string_lossy(),
                &tmp_key.to_string_lossy(),
            ],
            &[],
        );
    if !dearmor_ok || !verify_gpg_keyring_fingerprint(&tmp_gpg, &repo.gpg_fingerprint) {
        let _ = fs::remove_dir_all(&key_dir);
        paths.log(&format!(
            "SECURITY: GPG key verification failed for vendor repo `{}` (expected active primary `{}`)",
            repo.id, repo.gpg_fingerprint
        ));
        return false;
    }
    let keyring_rel = format!("/etc/apt/keyrings/gfl-{}.gpg", repo.id);
    let keyring_path = paths.root_path(&keyring_rel);
    let installed_key = fs::read(&tmp_gpg)
        .ok()
        .and_then(|bytes| write_file_mode(&keyring_path, &bytes, 0o644).ok())
        .is_some();
    let _ = fs::remove_dir_all(&key_dir);
    if !installed_key {
        return false;
    }

    if repo.id == "chrome" {
        let _ = write_file_mode(
            &paths.root_path("/etc/default/google-chrome"),
            b"repo_add_once=\"false\"\nrepo_reenable_on_distupgrade=\"false\"\n",
            0o644,
        );
    } else if repo.id == "edge" {
        let _ = write_file_mode(
            &paths.root_path("/etc/default/microsoft-edge"),
            b"repo_add_once=\"false\"\nrepo_reenable_on_distupgrade=\"false\"\n",
            0o644,
        );
    } else if repo.id == "vscode" && command_exists("debconf-set-selections") {
        let _ = Command::new("sh")
            .args([
                "-c",
                "printf 'code code/add-microsoft-repo boolean false\\n' | debconf-set-selections",
            ])
            .status();
    }

    let sources_path = paths.root_path(&format!("/etc/apt/sources.list.d/gfl-{}.sources", repo.id));
    let sources = format!(
        "Types: deb\nURIs: {}\nSuites: {}\nComponents: {}\nArchitectures: amd64\nSigned-By: {}\n",
        repo.repo_url, repo.suite, repo.component, keyring_rel
    );
    let _ = write_file_mode(&sources_path, sources.as_bytes(), 0o644);
    let pkgs: Vec<&str> = repo.packages.iter().map(String::as_str).collect();
    // If the package was already installed offline from `apt-local.sqfs`, installing the
    // GPG-verified keyring + `.sources` file above is sufficient to enable ongoing security
    // updates without redundantly re-installing over the network.
    let already_installed =
        !pkgs.is_empty() && pkgs.iter().all(|p| super::dpkg_package_installed(p));
    let installed = if already_installed {
        true
    } else {
        apt_update_ok(paths, policy) && apt_install(paths, &pkgs, policy)
    };
    if installed {
        paths.mark_done(&marker);
        paths.clear_failure(&format!("app:{}", repo.id));
        paths.log(&format!(
            "configured `{}` official GPG-verified APT repository{}",
            repo.id,
            if already_installed {
                " (packages already installed offline)"
            } else {
                " and installed packages"
            }
        ));
    } else {
        let _ = fs::remove_file(&sources_path);
        paths.record_failure(&format!("app:{}", repo.id));
    }
    installed
}

pub(super) fn setup_native_apps(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    let mut ok = true;
    let mut all_apt: Vec<&str> = meta.apt_packages.iter().map(String::as_str).collect();
    for p in &meta.online_apt_packages {
        if !all_apt.contains(&p.as_str()) {
            all_apt.push(p.as_str());
        }
    }
    if !all_apt.is_empty() {
        if !meta.online_apt_packages.is_empty() || all_apt.iter().any(|p| p.starts_with("steam")) {
            let _ = enable_i386_ubuntu(paths, policy);
            preseed_steam_eula();
        }
        if !apt_install_each(paths, &all_apt, policy) {
            ok = false;
        }
    }
    for repo in &meta.vendor_apt_repos {
        if !install_vendor_apt_repo(paths, repo, policy) {
            ok = false;
        }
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
    if !apt_install(paths, &["flatpak"], policy) {
        return false;
    }
    // Zero-Snap Guardrail #3: pin `gnome-software-plugin-snap` to -1 and install
    // `gnome-software` + `gnome-software-plugin-flatpak` with `--no-install-recommends`
    // and explicit `gnome-software-plugin-snap-` exclusion.
    if meta.zero_snap_experience {
        let pin_path = paths.root_path("/etc/apt/preferences.d/90-gfl-no-snap-plugin");
        let _ = write_file_mode(
            &pin_path,
            b"Package: gnome-software-plugin-snap\nPin: release *\nPin-Priority: -1\n",
            0o644,
        );
        let _ = apt_install(
            paths,
            &[
                "--no-install-recommends",
                "libnotify-bin",
                "gnome-software",
                "gnome-software-plugin-flatpak",
                "gnome-software-plugin-snap-",
            ],
            policy,
        );
    } else {
        let _ = apt_install_each(
            paths,
            &["libnotify-bin", "gnome-software-plugin-flatpak"],
            policy,
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyring_primary_fingerprint_verification_rejects_multi_key_poisoning_and_empty_pin() {
        let good_fpr = "EB4C1BFD4F042F6DDDCCEC917721F63BD38B4796";
        let rogue_fpr = "0123456789ABCDEF0123456789ABCDEF01234567";
        let sub_fpr = "AABBCCDDEEFF00112233445566778899AABBCCDD";

        let clean_single = format!(
            "pub:-:4096:1:7721F63BD38B4796::::::scESC:\nfpr:::::::::{good_fpr}:\nsub:-:4096:1:1111::::::s:\nfpr:::::::::{sub_fpr}:\n"
        );
        assert!(keyring_colons_match_primary_fpr(&clean_single, good_fpr));
        assert!(!keyring_colons_match_primary_fpr(&clean_single, ""));
        assert!(!keyring_colons_match_primary_fpr(&clean_single, sub_fpr));

        // Attacker appends a second primary key alongside the pinned Google key: MUST FAIL!
        let poisoned = format!(
            "{clean_single}pub:-:4096:1:0123456789ABCDEF::::::scESC:\nfpr:::::::::{rogue_fpr}:\n"
        );
        assert!(!keyring_colons_match_primary_fpr(&poisoned, good_fpr));

        // Revoked (`r`) or expired (`e`) primary key MUST FAIL even if fingerprint matches!
        let revoked =
            format!("pub:r:4096:1:7721F63BD38B4796::::::scESC:\nfpr:::::::::{good_fpr}:\n");
        assert!(!keyring_colons_match_primary_fpr(&revoked, good_fpr));
        let expired =
            format!("pub:e:4096:1:7721F63BD38B4796::::::scESC:\nfpr:::::::::{good_fpr}:\n");
        assert!(!keyring_colons_match_primary_fpr(&expired, good_fpr));
    }
}
