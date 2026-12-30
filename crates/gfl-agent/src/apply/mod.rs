//! Target-side Ubuntu 26.04 LTS OS provisioning engine (`gfl-agent apply` + `gfl-agent setup-nvidia-mok`).

mod apps;
mod desktop;
mod dev;
mod firstboot;
mod flatpak;
mod hardware;
mod ime;
mod mirrors;
mod ostree_http;
mod personalize;
mod pkg;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gfl_schema::{
    ContainerRuntime, ImePreset, RegionProfile, TargetPlanMeta, TargetPlanSecrets, TerminalFont,
    UserShell,
};

use crate::sys::{
    AgentPaths, OfflineCacheGuard, ProxyPolicy, load_persisted_proxy_secrets,
    resolve_online_proxy_policy, wait_and_resolve_network,
};

pub use desktop::{apply_autologin, apply_dualboot_tuning};
pub use dev::{configure_docker_proxy, sync_container_access};
pub use firstboot::{install_welcome_autostart, register_firstboot_unit, setup_ssh_keys};
pub use hardware::{
    apply_gaming_offline_tuning, install_ntfs_steam_shortcut, run_setup_nvidia_mok,
};
pub use mirrors::apply_dev_cn_mirrors;
pub(crate) use mirrors::write_apt_proxy_config;

use apps::{preconfigure_offline_apt_guardrails, setup_flatpak_base, setup_native_apps};
use desktop::{
    apply_default_browser_mimeapps, apply_mutter_scaling_dconf, apply_wifi_regdom,
    apply_zero_snap_experience, setup_cjk_fonts, setup_codecs, setup_language_support,
};
use dev::{setup_container_runtime, setup_dev_toolchain};
use firstboot::{
    install_retry_shortcut, mark_deferred_items, register_online_finish_unit,
    remove_retry_shortcut, remove_welcome_autostart, setup_ssh_server, sshd_is_installed,
    unregister_firstboot_unit, unregister_online_finish_unit,
};
use flatpak::{all_flatpaks_installed, flatpak_offline_sideload, flatpak_online_stage};
use hardware::{setup_gaming, setup_gpu_drivers, sync_gamemode_group};
use ime::{
    configure_ime_dconf_offline, ime_packages_and_engine, seed_gsd_input_sources_converted,
    setup_ime,
};
use mirrors::{ensure_ubuntu_security_sources_offline, setup_mirrors};
use personalize::{
    apply_desktop_personalization, fish_is_installed, font_is_installed, setup_git_identity,
    setup_terminal_font, setup_user_shell, zsh_is_valid_login_shell,
};

const ONLINE_FINISH_BUDGET_SECS: u64 = 1600;
const STAGING_DIR: &str = "/var/lib/gfl/staging";

struct SquashfsLoopMount {
    mountpoint: PathBuf,
    mounted: bool,
}

impl SquashfsLoopMount {
    fn mount_ro(sqfs_path: &Path, mountpoint: PathBuf) -> Option<Self> {
        if !sqfs_path.is_file() {
            return None;
        }
        let _ = std::fs::create_dir_all(&mountpoint);
        let ok = std::process::Command::new("mount")
            .args([
                "-t",
                "squashfs",
                "-o",
                "ro,loop,nosuid,nodev,noexec",
                &sqfs_path.to_string_lossy(),
                &mountpoint.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        ok.then_some(Self {
            mountpoint,
            mounted: true,
        })
    }
}

impl Drop for SquashfsLoopMount {
    fn drop(&mut self) {
        if self.mounted {
            self.mounted = false;
            let _ = std::process::Command::new("umount")
                .arg(&self.mountpoint)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            let _ = std::fs::remove_dir(&self.mountpoint);
        }
    }
}

fn is_valid_deb_pkg_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() >= 2
        && bytes.len() <= 128
        && bytes[0].is_ascii_alphanumeric()
        && bytes.iter().all(|&b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')
        })
}

pub(super) fn dpkg_package_installed(pkg: &str) -> bool {
    std::process::Command::new("dpkg-query")
        .args(["-W", "-f=${Status}", pkg])
        .output()
        .ok()
        .is_some_and(|o| {
            o.status.success()
                && String::from_utf8_lossy(&o.stdout).contains("install ok installed")
        })
}

fn has_remaining_online_native_work(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    let loc_short = meta
        .locale
        .split('.')
        .next()
        .unwrap_or("en_US")
        .split('_')
        .next()
        .unwrap_or("en");
    let needs_lang = loc_short != "en" && !paths.is_done("step-language");
    let needs_ime = meta.ime_preset != ImePreset::None && !paths.is_done("step-ime");
    let needs_cjk = meta.cjk_font_tuning && !paths.is_done("step-cjk-fonts");
    let needs_codecs = meta.multimedia_codecs && !paths.is_done("step-codecs");
    let needs_gpu = meta.auto_gpu_driver && !paths.is_done("step-gpu");
    let needs_gaming = meta.gaming_ready && !paths.is_done("step-gaming");
    let needs_dev = meta.dev_toolchain && !paths.is_done("step-dev-toolchain");
    let needs_container = meta.container_runtime != ContainerRuntime::None
        && !paths.is_done("step-container-runtime");
    let needs_ssh = meta.enable_ssh_server && !paths.is_done("step-ssh-server");
    let needs_online_apt = !meta.online_apt_packages.is_empty()
        && !meta
            .online_apt_packages
            .iter()
            .all(|p| dpkg_package_installed(p));
    let needs_vendor = meta
        .vendor_apt_repos
        .iter()
        .any(|r| !paths.is_done(&format!("vendor-apt-{}", r.id)));
    let needs_offline_apt = meta.apt_packages.iter().any(|p| !dpkg_package_installed(p));
    let needs_flatpak_base = (!meta.flatpak_ids.is_empty() || meta.zero_snap_experience)
        && !paths.is_done("step-flatpak-base");
    let needs_shell = meta.user_shell != UserShell::Bash && !paths.is_done("step-user-shell");
    let needs_font =
        meta.terminal_font != TerminalFont::System && !paths.is_done("step-terminal-font");

    needs_lang
        || needs_ime
        || needs_cjk
        || needs_codecs
        || needs_gpu
        || needs_gaming
        || needs_dev
        || needs_container
        || needs_ssh
        || needs_online_apt
        || needs_vendor
        || needs_offline_apt
        || needs_flatpak_base
        || needs_shell
        || needs_font
}

/// Loop-mount `/var/lib/gfl/staging/apt-local.sqfs` read-only after verifying its pinned SHA-256
/// against `plan-meta.json`, pre-apply Chrome/VS Code/Zero-Snap guardrails, install local packages
/// offline with zero network access, mark satisfied markers + configure IBus dconf offline, then
/// unmount and remove the staged vault only after installation succeeds.
fn consume_staged_apt_squashfs(paths: &AgentPaths, meta: &TargetPlanMeta, policy: &ProxyPolicy) {
    if paths.is_sandboxed() {
        return;
    }
    let sqfs = paths.root_path(&format!("{STAGING_DIR}/apt-local.sqfs"));
    if !sqfs.is_file() {
        return;
    }
    if let Err(err) =
        crate::installer::verify_vault_file_pinned(&sqfs, "apt-local.sqfs", &meta.vault_sha256)
    {
        paths.log(&err);
        let _ = std::fs::remove_file(&sqfs);
        return;
    }
    preconfigure_offline_apt_guardrails(paths, meta);

    let Some(guard) = SquashfsLoopMount::mount_ro(&sqfs, PathBuf::from("/run/gfl-sqfs-apt")) else {
        return;
    };
    let mut installed_ok = false;
    let packages_idx = guard.mountpoint.join("Packages");
    if packages_idx.is_file() {
        let mut pkgs: Vec<String> = Vec::new();
        if let Ok(raw) = std::fs::read_to_string(&packages_idx) {
            for line in raw.lines() {
                if let Some(name) = line.strip_prefix("Package:") {
                    let trimmed = name.trim();
                    if is_valid_deb_pkg_name(trimmed)
                        && trimmed != "gnome-software-plugin-snap"
                        && !pkgs.iter().any(|p| p == trimmed)
                    {
                        pkgs.push(trimmed.to_string());
                    }
                }
            }
        }
        if !pkgs.is_empty() {
            let list_path = PathBuf::from("/run/gfl-sqfs-apt.list");
            let list_body = format!("deb [trusted=yes] file:{} ./\n", guard.mountpoint.display());
            if std::fs::write(&list_path, list_body.as_bytes()).is_ok() {
                paths.progress(&format!(
                    "Installing {} pre-verified offline APT package(s) from apt-local.sqfs",
                    pkgs.len()
                ));
                let sl_opt = format!("Dir::Etc::sourcelist={}", list_path.display());
                let _ = crate::sys::run_logged(
                    paths,
                    "apt-get",
                    &[
                        "update",
                        "-o",
                        &sl_opt,
                        "-o",
                        "Dir::Etc::sourceparts=-",
                        "-o",
                        "APT::Get::List-Cleanup=0",
                    ],
                    &[("DEBIAN_FRONTEND", "noninteractive")],
                );
                let mut install_args: Vec<&str> = vec![
                    "install",
                    "-y",
                    "--no-install-recommends",
                    "-o",
                    &sl_opt,
                    "-o",
                    "Dir::Etc::sourceparts=-",
                    "-o",
                    "Dpkg::Options::=--force-confdef",
                    "-o",
                    "Dpkg::Options::=--force-confold",
                    "--",
                ];
                let pkg_refs: Vec<&str> = pkgs.iter().map(String::as_str).collect();
                install_args.extend(pkg_refs);
                if crate::sys::run_logged(
                    paths,
                    "apt-get",
                    &install_args,
                    &[("DEBIAN_FRONTEND", "noninteractive")],
                ) {
                    installed_ok = true;
                    paths.mark_done("offline-apt-sqfs-used");
                    if (!meta.flatpak_ids.is_empty() || meta.zero_snap_experience)
                        && crate::sys::command_exists("flatpak")
                    {
                        paths.mark_done("step-flatpak-base");
                    }
                    for repo in &meta.vendor_apt_repos {
                        if !repo.packages.is_empty()
                            && repo.packages.iter().all(|p| dpkg_package_installed(p))
                        {
                            // Mark only the offline package-install milestone; leave
                            // `vendor-apt-{id}` pending so Stage 2 enrolls the GPG-verified
                            // `.sources` file for ongoing security updates.
                            paths.mark_done(&format!("vendor-apt-pkg-{}", repo.id));
                        }
                    }
                    if let Some((ime_pkgs, _)) = ime_packages_and_engine(meta.ime_preset)
                        && ime_pkgs.iter().all(|p| dpkg_package_installed(p))
                        && configure_ime_dconf_offline(paths, meta, policy)
                    {
                        let _ = seed_gsd_input_sources_converted(paths, meta);
                        paths.mark_done("step-ime");
                        paths.clear_failure("step:ime");
                    }
                    // Strictly keep Stage 1 offline: only activate shell/font if already installed
                    // from `apt-local.sqfs` (never invoke online `apt_install` pre-login!).
                    let shell_ready = match meta.user_shell {
                        UserShell::Bash => false,
                        UserShell::Zsh => zsh_is_valid_login_shell(paths),
                        UserShell::Fish => fish_is_installed(paths),
                    };
                    if shell_ready && setup_user_shell(paths, meta, policy) {
                        paths.mark_done("step-user-shell");
                        paths.clear_failure("step:user-shell");
                    }
                    if meta.terminal_font != TerminalFont::System
                        && font_is_installed(paths, meta.terminal_font)
                        && setup_terminal_font(paths, meta, policy)
                    {
                        paths.mark_done("step-terminal-font");
                        paths.clear_failure("step:terminal-font");
                    }
                }
                let _ = std::fs::remove_file(&list_path);
            }
        }
    }
    drop(guard);
    if installed_ok {
        let _ = std::fs::remove_file(&sqfs);
    }
}

/// Loop-mount `/var/lib/gfl/staging/flatpak-repo.sqfs` read-only after verifying its pinned SHA-256
/// against `plan-meta.json`, sideload all `--system` Flatpaks offline, then unmount and remove the
/// staged vault only after sideload succeeds.
fn consume_staged_flatpak_squashfs(paths: &AgentPaths, meta: &TargetPlanMeta) {
    if paths.is_sandboxed() {
        return;
    }
    let sqfs = paths.root_path(&format!("{STAGING_DIR}/flatpak-repo.sqfs"));
    if !sqfs.is_file() {
        return;
    }
    if let Err(err) =
        crate::installer::verify_vault_file_pinned(&sqfs, "flatpak-repo.sqfs", &meta.vault_sha256)
    {
        paths.log(&err);
        let _ = std::fs::remove_file(&sqfs);
        return;
    }
    let Some(guard) = SquashfsLoopMount::mount_ro(&sqfs, PathBuf::from("/run/gfl-sqfs-flatpak"))
    else {
        return;
    };
    let sideload_ok = flatpak_offline_sideload(paths, meta, &guard.mountpoint);
    drop(guard);
    if sideload_ok {
        let _ = std::fs::remove_file(&sqfs);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyStage {
    Install,
    RegisterFirstboot,
    Firstboot,
    OnlineFinish,
    FinalizeFirstboot,
    Retry,
}

fn load_effective_secrets(paths: &AgentPaths, meta: &TargetPlanMeta) -> TargetPlanSecrets {
    let mut raw = paths.load_secrets_optional().unwrap_or_default();
    if raw.proxy_http.is_none() && raw.proxy_https.is_none() {
        let mut persisted = load_persisted_proxy_secrets(paths, meta);
        if persisted.proxy_http.is_some() || persisted.proxy_https.is_some() {
            raw.proxy_http = persisted.proxy_http.take();
            raw.proxy_https = persisted.proxy_https.take();
            raw.no_proxy = std::mem::take(&mut persisted.no_proxy);
        }
    }
    raw
}

fn initial_offline_policy(raw_secrets: &TargetPlanSecrets) -> (TargetPlanSecrets, ProxyPolicy) {
    let mut sanitized = raw_secrets.clone();
    let stripped = sanitized.strip_host_only_proxies();
    let policy = if stripped > 0 {
        ProxyPolicy::DirectOnly
    } else {
        ProxyPolicy::from_sanitized_secrets(&sanitized)
    };
    (sanitized, policy)
}

pub fn run_apply(paths: &AgentPaths, stage: ApplyStage) -> Result<(), String> {
    let meta = paths
        .load_meta()
        .map_err(|e| format!("failed to load plan-meta.json: {e}"))?;
    let raw_secrets = load_effective_secrets(paths, &meta);

    match stage {
        ApplyStage::Install => cmd_install(paths, &meta, &raw_secrets),
        ApplyStage::RegisterFirstboot => cmd_register_firstboot(paths, &meta),
        ApplyStage::Firstboot => cmd_firstboot(paths, &meta, &raw_secrets),
        ApplyStage::OnlineFinish => cmd_online_finish(paths, &meta, &raw_secrets),
        ApplyStage::FinalizeFirstboot => {
            cmd_finalize_firstboot(paths, &meta);
            Ok(())
        }
        ApplyStage::Retry => cmd_retry(paths, &meta, &raw_secrets),
    }
}

fn run_step<F>(paths: &AgentPaths, marker: &str, desc: &str, f: F) -> bool
where
    F: FnOnce() -> bool,
{
    let done_key = format!("step-{marker}");
    if paths.is_done(&done_key) {
        paths.log(&format!("skip (already done): {desc}"));
        return true;
    }
    paths.progress(desc);
    if f() {
        paths.mark_done(&done_key);
        paths.clear_failure(&format!("step:{marker}"));
        true
    } else {
        paths.record_failure(&format!("step:{marker}"));
        false
    }
}

pub(super) fn app_launcher_dir(paths: &AgentPaths) -> PathBuf {
    paths.root_path("/usr/share/applications")
}

pub fn systemd_env_escape(val: &str) -> String {
    val.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
}

fn offline_stage(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
    policy: &ProxyPolicy,
) {
    if meta.dualboot_safe {
        run_step(
            paths,
            "dualboot-rtc",
            "Aligning dual-boot hardware clock and GRUB menu",
            || apply_dualboot_tuning(paths, meta),
        );
    }
    if meta.gaming_ready {
        run_step(
            paths,
            "gaming-offline",
            "Applying gaming kernel & VRR tuning",
            || apply_gaming_offline_tuning(paths, meta),
        );
        sync_gamemode_group(paths, meta);
        install_ntfs_steam_shortcut(paths, meta);
    }
    run_step(
        paths,
        "mutter-scaling",
        "Enabling crisp GNOME Wayland/XWayland fractional scaling",
        || apply_mutter_scaling_dconf(paths, meta, policy),
    );
    if meta.region == RegionProfile::Cn
        && (meta.dev_toolchain || meta.container_runtime != ContainerRuntime::None)
    {
        run_step(
            paths,
            "dev-cn-mirrors",
            "Configuring CN PyPI, uv, Go, Cargo & container mirrors",
            || apply_dev_cn_mirrors(paths, meta),
        );
    }
    if meta.container_runtime != ContainerRuntime::None {
        sync_container_access(paths, meta, secrets);
    }
    if !meta.ssh_authorized_keys.is_empty() || meta.enable_ssh_server {
        run_step(paths, "ssh-keys", "Installing SSH authorized keys", || {
            setup_ssh_keys(paths, meta)
        });
    }
    if meta.enable_ssh_server && !paths.is_sandboxed() && sshd_is_installed(paths) {
        run_step(paths, "ssh-server", "Enabling OpenSSH server", || {
            setup_ssh_server(paths, policy)
        });
    }
    if meta.git_name.is_some() || meta.git_email.is_some() {
        run_step(
            paths,
            "git-identity",
            "Configuring local Git user identity",
            || setup_git_identity(paths, meta),
        );
    }
    run_step(
        paths,
        "desktop-personalization",
        "Applying GNOME 50 theme, layout, wallpaper & terminal personalization",
        || apply_desktop_personalization(paths, meta, policy),
    );
    if meta.ime_preset != ImePreset::None {
        // Pre-write `10-goforlinux-input` and seed `gnome-settings-daemon/input-sources-converted`
        // BEFORE GDM starts so Ubuntu's `gsd-keyboard` first-run migration never duplicates
        // `libpinyin` or shadows `Rime`/Shuangpin in `~/.config/dconf/user` (leaving `step-ime`
        // pending so Stage 2 still installs missing IME packages when no offline vault exists).
        run_step(
            paths,
            "ime-dconf-offline",
            "Configuring native GNOME IBus input sources",
            || {
                configure_ime_dconf_offline(paths, meta, policy)
                    && seed_gsd_input_sources_converted(paths, meta)
            },
        );
    }
    if !meta.default_browser_desktop.trim().is_empty() {
        run_step(
            paths,
            "default-browser",
            "Configuring default web browser handlers",
            || apply_default_browser_mimeapps(paths, meta),
        );
    }
    if meta.zero_snap_experience {
        run_step(
            paths,
            "zero-snap",
            "Configuring Clean Flatpak desktop defaults",
            || apply_zero_snap_experience(paths, meta, policy),
        );
    }
    if meta.auto_login {
        run_step(paths, "autologin", "Enabling automatic login", || {
            apply_autologin(paths, meta)
        });
    }
}

fn native_stage(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_done("native") {
        paths.log("native stage already complete");
        return true;
    }
    paths.progress("Selecting the fastest package mirror");
    if !setup_mirrors(paths, meta, policy) {
        paths.record_failure("step:mirrors");
        paths.log("no package mirror reachable; deferring online steps");
        return false;
    }
    paths.clear_failure("step:mirrors");

    let mut ok = true;
    if meta.enable_ssh_server {
        ok &= run_step(paths, "ssh-server", "Enabling OpenSSH server", || {
            setup_ssh_server(paths, policy)
        });
    }
    ok &= run_step(paths, "language", "Installing language support", || {
        setup_language_support(paths, meta, policy)
    });
    if meta.ime_preset != ImePreset::None {
        ok &= run_step(paths, "ime", "Installing your input method", || {
            setup_ime(paths, meta, policy)
        });
    }
    if meta.cjk_font_tuning {
        ok &= run_step(paths, "cjk-fonts", "Installing CJK fonts", || {
            setup_cjk_fonts(paths, policy)
        });
    }
    if meta.multimedia_codecs {
        ok &= run_step(paths, "codecs", "Installing multimedia codecs", || {
            setup_codecs(paths, policy)
        });
    }
    if meta.auto_gpu_driver {
        ok &= run_step(paths, "gpu", "Checking graphics drivers", || {
            setup_gpu_drivers(paths, meta, policy)
        });
    }
    if meta.gaming_ready {
        ok &= run_step(paths, "gaming", "Setting up gaming tools", || {
            setup_gaming(paths, meta, policy)
        });
    }
    if meta.dev_toolchain {
        ok &= run_step(
            paths,
            "dev-toolchain",
            "Installing developer toolchain",
            || setup_dev_toolchain(paths, policy),
        );
    }
    if meta.user_shell != UserShell::Bash {
        ok &= run_step(paths, "user-shell", "Configuring terminal shell", || {
            setup_user_shell(paths, meta, policy)
        });
    }
    if meta.terminal_font != TerminalFont::System {
        ok &= run_step(
            paths,
            "terminal-font",
            "Installing monospace terminal font",
            || setup_terminal_font(paths, meta, policy),
        );
    }
    if meta.container_runtime != ContainerRuntime::None {
        ok &= run_step(
            paths,
            "container-runtime",
            "Installing container runtime",
            || setup_container_runtime(paths, meta, secrets, policy),
        );
    }
    ok &= run_step(paths, "native-apps", "Installing your apps", || {
        setup_native_apps(paths, meta, policy)
    });
    if !meta.flatpak_ids.is_empty() || meta.zero_snap_experience {
        ok &= run_step(paths, "flatpak-base", "Preparing Flatpak", || {
            setup_flatpak_base(paths, meta, policy)
        });
    }
    if ok {
        paths.mark_done("native");
    }
    ok
}

fn cmd_install(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    raw_secrets: &TargetPlanSecrets,
) -> Result<(), String> {
    paths.log(&format!(
        "=== GoForLinux install stage ({}) ===",
        meta.distro_id
    ));
    let (sanitized_secrets, base_policy) = initial_offline_policy(raw_secrets);
    let cache = OfflineCacheGuard::locate_or_mount(paths);
    let cache_dir = cache.as_ref().map(|c| c.dir.as_path());

    let mut online_policy: Option<ProxyPolicy> = None;
    if let Some(policy) = wait_and_resolve_network(paths, meta, raw_secrets, 8) {
        let _ = native_stage(paths, meta, &sanitized_secrets, &policy);
        online_policy = Some(policy);
    } else {
        paths.log("offline or captive portal during OS install; deferring online APT to Stage 1");
    }

    if let Some(cdir) = cache_dir {
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }
    let effective_policy = online_policy.as_ref().unwrap_or(&base_policy);
    offline_stage(paths, meta, &sanitized_secrets, effective_policy);
    Ok(())
}

fn cmd_register_firstboot(paths: &AgentPaths, meta: &TargetPlanMeta) -> Result<(), String> {
    install_welcome_autostart(paths);
    let dualboot_pending = meta.dualboot_safe && !paths.is_done("step-dualboot-rtc");
    if paths.is_done("native")
        && all_flatpaks_installed(meta)
        && !dualboot_pending
        && !paths.has_failures()
    {
        paths.mark_done("firstboot");
        paths.mark_done("online-finish");
        paths.log("all packages, Flatpaks, and settings completed during install");
        return Ok(());
    }
    register_firstboot_unit(paths);
    // Pre-enroll Stage 2 (`gfl-online-finish.service`) before first boot so systemd includes it in
    // the initial `multi-user.target` transaction; if Stage 1 completes 100% offline, Stage 1 writes
    // `online-finish.done` and disarms it so `ConditionPathExists` skips it cleanly.
    register_online_finish_unit(paths);
    paths.log("Stage 1 firstboot and Stage 2 online-finish services armed");
    Ok(())
}

fn cmd_firstboot(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    raw_secrets: &TargetPlanSecrets,
) -> Result<(), String> {
    // Stage 1 (`Before=display-manager.service`) is strictly 100% OFFLINE-ONLY: zero network
    // waiting, zero GDM login blocking, and zero race against NetworkManager or `pam-unlock`!
    paths.log("=== GoForLinux Stage 1 first boot (100% offline pre-login) ===");
    let (sanitized_secrets, base_policy) = initial_offline_policy(raw_secrets);
    apply_wifi_regdom(paths, meta);

    // Unconditionally restore `{codename}-security` in `ubuntu.sources` so pure-offline installs
    // receive security updates the moment the user connects online later.
    ensure_ubuntu_security_sources_offline(paths, meta);

    // Consume Stage 1 offline vaults copied onto NVMe during install (USB-unplug safe!).
    consume_staged_apt_squashfs(paths, meta, &base_policy);
    consume_staged_flatpak_squashfs(paths, meta);
    if meta.linux_to_go {
        crate::l2g::cleanup_p3_vault_after_firstboot(paths, meta);
    }

    offline_stage(paths, meta, &sanitized_secrets, &base_policy);

    let cache = OfflineCacheGuard::locate_or_mount(paths);
    let cache_dir = cache.as_ref().map(|c| c.dir.as_path());
    if let Some(cdir) = cache_dir {
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }

    if !has_remaining_online_native_work(paths, meta) {
        paths.mark_done("native");
        paths.clear_failure("step:native-incomplete");
    }

    let online_pending = !paths.is_done("native")
        || !all_flatpaks_installed(meta)
        || !meta.online_apt_packages.is_empty()
        || paths.has_failures();

    if !online_pending {
        remove_retry_shortcut(paths, meta);
        paths.mark_done("firstboot");
        paths.mark_done("online-finish");
        unregister_firstboot_unit(paths);
        unregister_online_finish_unit(paths);
        return Ok(());
    }

    // Arm non-blocking Stage 2 (`After=network-online.target display-manager.service`) so GDM
    // opens immediately and `pam-unlock` can unlock Wi-Fi/proxy before online catch-up runs.
    register_online_finish_unit(paths);
    paths.mark_done("firstboot");
    unregister_firstboot_unit(paths);
    paths.log(
        "Stage 1 offline setup complete; armed non-blocking Stage 2 gfl-online-finish.service",
    );
    Ok(())
}

fn cmd_online_finish(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    raw_secrets: &TargetPlanSecrets,
) -> Result<(), String> {
    if paths.is_done("online-finish") {
        unregister_online_finish_unit(paths);
        return Ok(());
    }
    let deadline = Instant::now() + Duration::from_secs(ONLINE_FINISH_BUDGET_SECS);
    paths.log("=== GoForLinux Stage 2 online catch-up (post-login) ===");
    let (sanitized_secrets, _) = initial_offline_policy(raw_secrets);

    if paths.is_done("native") && all_flatpaks_installed(meta) && !paths.has_failures() {
        remove_retry_shortcut(paths, meta);
        paths.mark_done("online-finish");
        unregister_online_finish_unit(paths);
        return Ok(());
    }

    let Some(policy) = wait_and_resolve_network(paths, meta, raw_secrets, 25) else {
        let sealed_secrets = paths.root_path(&format!("{STAGING_DIR}/secrets.age"));
        if sealed_secrets.is_file() {
            // Wi-Fi/proxy credentials are still sealed waiting for GDM `pam-unlock`; keep
            // `online-finish.done` unset and the unit armed so `pam-unlock` triggers Stage 2
            // immediately after unlocking Wi-Fi.
            paths.log(
                "offline during Stage 2 while secrets.age is still sealed; deferring until GDM pam-unlock",
            );
            return Ok(());
        }
        paths.log(
            "offline or captive portal during Stage 2; creating desktop shortcut for one-click finish once online",
        );
        mark_deferred_items(paths, meta);
        install_retry_shortcut(paths, meta);
        paths.mark_done("online-finish");
        unregister_online_finish_unit(paths);
        return Ok(());
    };

    if native_stage(paths, meta, &sanitized_secrets, &policy) {
        paths.clear_failure("step:native-incomplete");
    }
    let cache = OfflineCacheGuard::locate_or_mount(paths);
    if let Some(ref c) = cache {
        let _ = flatpak_offline_sideload(paths, meta, &c.dir);
    }
    offline_stage(paths, meta, &sanitized_secrets, &policy);
    flatpak_online_stage(paths, meta, &policy, deadline);

    paths.mark_done("online-finish");
    if paths.has_failures() || !paths.is_done("native") || !all_flatpaks_installed(meta) {
        mark_deferred_items(paths, meta);
        install_retry_shortcut(paths, meta);
        paths.progress(
            "Some apps need an internet login and can be finished from the desktop shortcut.",
        );
    } else {
        remove_retry_shortcut(paths, meta);
    }
    unregister_online_finish_unit(paths);
    Ok(())
}

fn cmd_finalize_firstboot(paths: &AgentPaths, meta: &TargetPlanMeta) {
    if paths.is_done("firstboot") {
        return;
    }
    paths.log("WARNING: firstboot terminated before completion; disarming boot unit and creating Retry shortcut");
    mark_deferred_items(paths, meta);
    install_retry_shortcut(paths, meta);
    paths.mark_done("firstboot");
    unregister_firstboot_unit(paths);
    unregister_online_finish_unit(paths);
}

fn cmd_retry(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    raw_secrets: &TargetPlanSecrets,
) -> Result<(), String> {
    let is_zh = meta.locale.starts_with("zh_");
    let deadline = Instant::now() + Duration::from_secs(3600);
    let (sanitized_secrets, _) = initial_offline_policy(raw_secrets);
    let policy = resolve_online_proxy_policy(paths, Some(meta), raw_secrets);
    apply_wifi_regdom(paths, meta);
    let cache = OfflineCacheGuard::locate_or_mount(paths);
    let cache_dir = cache.as_ref().map(|c| c.dir.as_path());
    if native_stage(paths, meta, &sanitized_secrets, &policy) {
        paths.clear_failure("step:native-incomplete");
    }
    if let Some(cdir) = cache_dir {
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }
    offline_stage(paths, meta, &sanitized_secrets, &policy);
    flatpak_online_stage(paths, meta, &policy, deadline);

    if paths.has_failures() || !paths.is_done("native") {
        paths.log("Still incomplete. Check your internet connection and /var/log/goforlinux.log.");
        if is_zh {
            println!(
                "仍有部分项目未完成安装（请确认网络已连通，运行 gfl-doctor 或查看 /var/log/goforlinux.log 排障）。"
            );
        } else {
            println!(
                "Some items still failed (check your internet, run gfl-doctor, or inspect /var/log/goforlinux.log)."
            );
        }
        return Err("retry incomplete".into());
    }
    remove_retry_shortcut(paths, meta);
    if !paths.state_dir.join("nvidia-mok-pending").exists() {
        remove_welcome_autostart(paths);
    }
    if is_zh {
        println!("GoForLinux 驱动与软件已全部安装完成！");
    } else {
        println!("GoForLinux setup is complete!");
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs;
    #[cfg(unix)]
    use std::io;

    use gfl_schema::DistroFamily;

    use super::*;
    use crate::apply::dev::next_free_subid_start;
    use crate::apply::flatpak::{
        FLATHUB_FLATPAKREPO, load_staged_flatpak_manifest, parse_freedesktop_branches_from_list,
        partition_pending_flatpaks, plan_offline_sideload_targets,
    };
    use crate::apply::hardware::select_ubuntu_signed_nvidia_pkgs;
    use crate::apply::ostree_http::LoopbackOstreeHttpServer;
    #[cfg(unix)]
    use crate::sys::write_user_file;

    pub(crate) fn sample_meta() -> TargetPlanMeta {
        TargetPlanMeta {
            schema_version: 2,
            gfl_version: "2.0.0".into(),
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            family: DistroFamily::Ubuntu,
            dualboot_safe: true,
            ubuntu_codename: "resolute".into(),
            region: RegionProfile::Cn,
            username: "alex".into(),
            display_name: "Alex".into(),
            hostname: "alex-pc".into(),
            locale: "zh_CN.UTF-8".into(),
            timezone: "Asia/Shanghai".into(),
            keyboard_layout: "us".into(),
            keyboard_variant: None,
            ime_preset: ImePreset::Pinyin,
            shuangpin_schema: Default::default(),
            cjk_font_tuning: true,
            multimedia_codecs: true,
            auto_gpu_driver: true,
            gaming_ready: true,
            desktop_layout: gfl_schema::DesktopLayout::Windows,
            color_scheme: Default::default(),
            accent_color: Default::default(),
            wallpaper_preset: Default::default(),
            night_light: false,
            show_battery_percentage: true,
            clock_format: Default::default(),
            touchpad_tap_to_click: true,
            touchpad_natural_scroll: true,
            caps_lock_remap: Default::default(),
            text_scale: Default::default(),
            user_shell: Default::default(),
            terminal_font: Default::default(),
            terminal_palette: Default::default(),
            dualboot_default_os: Default::default(),
            git_name: None,
            git_email: None,
            zero_snap_experience: true,
            default_browser_desktop: "org.mozilla.firefox.desktop".into(),
            dev_toolchain: false,
            container_runtime: ContainerRuntime::PodmanRootless,
            recipe_share_url: "https://beingnoability.github.io/GoForLinux/".into(),
            auto_login: false,
            enable_ssh_server: true,
            ssh_authorized_keys: vec![],
            use_mirrors: true,
            pkg_mirrors: vec!["https://mirrors.ustc.edu.cn/ubuntu".into()],
            flathub_mirrors: vec!["https://dl.flathub.org/repo".into()],
            apt_packages: vec![],
            online_apt_packages: vec![],
            vendor_apt_repos: vec![],
            flatpak_ids: vec!["org.mozilla.firefox".into()],
            needs_ffmpeg_full: true,
            online_guided: vec![],
            target_disk_serial: None,
            vault_sha256: std::collections::BTreeMap::new(),
            linux_to_go: false,
            togo_disk_guid: None,
            togo_p1_partuuid: None,
            togo_p2_partuuid: None,
            togo_p3_partuuid: None,
            togo_p4_partuuid: None,
            togo_root_fs_uuid: None,
            togo_nonce: None,
            togo_nvidia_open: false,
        }
    }

    #[test]
    fn systemd_env_escape_and_flathub_repo_and_subid_allocation() {
        assert_eq!(
            systemd_env_escape(r#"http://u:p%20\"x"@127.0.0.1:7890"#),
            r#"http://u:p%%20\\\"x\"@127.0.0.1:7890"#
        );
        assert!(FLATHUB_FLATPAKREPO.contains("[Flatpak Repo]"));
        assert_eq!(next_free_subid_start(""), 100_000);
        assert_eq!(next_free_subid_start("alice:100000:65536\n"), 165_536);
        assert_eq!(
            next_free_subid_start("alice:100000:65536\nbob:165536:65536\n"),
            231_072
        );
    }

    #[test]
    fn dualboot_tuning_writes_adjtime_and_grub_without_latching_in_sandbox() {
        let d = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(d.path().to_path_buf()), None, None);
        fs::create_dir_all(paths.root_path("/etc/default")).unwrap();
        fs::write(
            paths.root_path("/etc/default/grub"),
            "GRUB_TIMEOUT=0\nGRUB_TIMEOUT_STYLE=hidden\n#GRUB_DISABLE_OS_PROBER=false\n",
        )
        .unwrap();

        let mut meta = sample_meta();
        meta.dualboot_default_os = gfl_schema::DualBootDefaultOs::Saved;
        let latched = apply_dualboot_tuning(&paths, &meta);
        assert!(!latched);
        let adj = fs::read_to_string(paths.root_path("/etc/adjtime")).unwrap();
        assert!(adj.contains("\nLOCAL\n"));
        let grub = fs::read_to_string(paths.root_path("/etc/default/grub")).unwrap();
        assert!(grub.contains("GRUB_DISABLE_OS_PROBER=false"));
        assert!(grub.contains("GRUB_TIMEOUT_STYLE=menu"));
        assert!(grub.contains("GRUB_TIMEOUT=10"));
        assert!(grub.contains("GRUB_DEFAULT=saved"));
        assert!(grub.contains("GRUB_SAVEDEFAULT=true"));
    }

    #[test]
    fn zero_snap_experience_sets_dock_mime_and_masks_snap_desktop_entries() {
        let d = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(d.path().to_path_buf()), None, None);
        let snap_dir = paths.root_path("/var/lib/snapd/desktop/applications");
        fs::create_dir_all(&snap_dir).unwrap();
        fs::write(
            snap_dir.join("firefox_firefox.desktop"),
            "[Desktop Entry]\n",
        )
        .unwrap();
        fs::write(
            snap_dir.join("snap-store_custom.desktop"),
            "[Desktop Entry]\n",
        )
        .unwrap();

        let meta = sample_meta();
        assert!(apply_zero_snap_experience(
            &paths,
            &meta,
            &ProxyPolicy::DirectOnly
        ));

        let dock =
            fs::read_to_string(paths.root_path("/etc/dconf/db/local.d/22-goforlinux-zerosnap"))
                .unwrap();
        assert!(dock.contains("'org.mozilla.firefox.desktop'"));
        assert!(dock.contains("'org.gnome.Software.desktop'"));
        let mime = fs::read_to_string(paths.root_path("/etc/xdg/mimeapps.list")).unwrap();
        assert!(mime.contains("x-scheme-handler/https=org.mozilla.firefox.desktop"));
        let mask1 = fs::read_to_string(
            paths.root_path("/usr/local/share/applications/firefox_firefox.desktop"),
        )
        .unwrap();
        assert!(mask1.contains("NoDisplay=true"));
        let mask2 = fs::read_to_string(
            paths.root_path("/usr/local/share/applications/snap-store_custom.desktop"),
        )
        .unwrap();
        assert!(mask2.contains("NoDisplay=true"));
    }

    #[cfg(unix)]
    #[test]
    fn write_user_file_defends_against_symlink_escalation() {
        let d = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(d.path().to_path_buf()), None, None);
        let home = paths.root_path("/home/victim");
        fs::create_dir_all(&home).unwrap();
        let sensitive = paths.root_path("/etc/shadow_target");
        fs::create_dir_all(sensitive.parent().unwrap()).unwrap();
        fs::write(&sensitive, "ROOT_SECRET\n").unwrap();
        fs::write(
            paths.root_path("/etc/passwd"),
            "victim:x:1000:1000:Victim:/home/victim:/bin/bash\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(paths.root_path("/etc"), home.join(".config")).unwrap();
        let err = write_user_file(&paths, "victim", ".config/shadow_target", "PWNED").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read_to_string(&sensitive).unwrap(), "ROOT_SECRET\n");
    }

    #[test]
    fn loopback_ostree_server_handles_encoded_paths_and_blocks_traversal() {
        let td = tempfile::tempdir().unwrap();
        let fake_repo = td.path().join("repo");
        fs::create_dir_all(fake_repo.join("deltas/bh")).unwrap();
        fs::write(fake_repo.join("summary.idx"), b"GFL_IDX").unwrap();
        fs::write(fake_repo.join("deltas/bh/a+b"), b"DELTA_OK").unwrap();
        let srv = LoopbackOstreeHttpServer::start(&fake_repo).unwrap();
        {
            use std::io::{Read, Write};
            let mut s = std::net::TcpStream::connect(srv.addr).unwrap();
            s.write_all(
                b"GET /summary.idx HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n\
                  GET /deltas/bh/a%2Bb HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n\
                  GET /../etc/passwd HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            assert!(resp.contains("200 OK") && resp.contains("GFL_IDX"));
            assert!(resp.contains("DELTA_OK"));
            assert!(resp.contains("404 Not Found"));
        }
        drop(srv);
    }

    #[test]
    fn ubuntu_secure_boot_nvidia_selects_signed_module_or_skips_unsigned_dkms() {
        let list_out = "\
nvidia-driver-550, (kernel modules provided by linux-modules-nvidia-550-generic)\n\
nvidia-driver-570-open, (kernel modules provided by linux-modules-nvidia-570-open-generic)\n";
        let avail = vec![
            "linux-modules-nvidia-550-7.0.0-30-generic".to_string(),
            "linux-modules-nvidia-570-open-7.0.0-30-generic".to_string(),
            "linux-modules-nvidia-570-open-generic".to_string(),
        ];
        assert_eq!(
            select_ubuntu_signed_nvidia_pkgs(list_out, "7.0.0-30-generic", &avail),
            Some(vec![
                "linux-modules-nvidia-570-open-7.0.0-30-generic".to_string(),
                "linux-modules-nvidia-570-open-generic".to_string(),
                "nvidia-driver-570-open".to_string(),
            ])
        );
        assert_eq!(
            select_ubuntu_signed_nvidia_pkgs(list_out, "7.0.0-99-custom", &avail),
            None
        );
    }

    #[test]
    fn offline_flatpak_sideload_plan_orders_runtimes_apps_and_skips_extra_data() {
        use std::collections::BTreeSet;

        let branches = parse_freedesktop_branches_from_list(
            "org.freedesktop.Platform.GL.default\t25.08\n\
             org.freedesktop.Platform.GL.default\t25.08-extra\n\
             org.freedesktop.Platform\t25.08\n",
        );
        assert_eq!(branches.into_iter().collect::<Vec<_>>(), vec!["25.08"]);

        let tmp = tempfile::tempdir().unwrap();
        let repo_dir = tmp.path().join(".ostree/repo");
        fs::create_dir_all(&repo_dir).unwrap();
        fs::write(
            tmp.path().join("gfl-cache-manifest.json"),
            r#"{
                "ostree_refs": [
                    "runtime/org.freedesktop.Platform.GL.default/x86_64/25.08",
                    "runtime/org.freedesktop.Platform/x86_64/25.08",
                    "app/org.mozilla.firefox/x86_64/stable",
                    "app/com.spotify.Client/x86_64/stable"
                ],
                "online_only_apps": ["com.spotify.Client"]
            }"#,
        )
        .unwrap();
        let (refs, online_only) = load_staged_flatpak_manifest(tmp.path(), &repo_dir);
        assert_eq!(
            online_only,
            BTreeSet::from(["com.spotify.Client".to_string()])
        );
        let ids = vec![
            "com.spotify.Client".to_string(),
            "org.mozilla.firefox".to_string(),
        ];
        let (pre_rt, targets) = plan_offline_sideload_targets(&ids, &refs, &online_only);
        assert_eq!(
            pre_rt,
            vec![
                "runtime/org.freedesktop.Platform/x86_64/25.08".to_string(),
                "runtime/org.freedesktop.Platform.GL.default/x86_64/25.08".to_string(),
            ]
        );
        assert_eq!(
            targets,
            vec![(
                "org.mozilla.firefox".to_string(),
                "app/org.mozilla.firefox/x86_64/stable".to_string()
            )]
        );
        let (installed, pending) =
            partition_pending_flatpaks(&ids, |id| id == "org.mozilla.firefox");
        assert_eq!(installed, vec!["org.mozilla.firefox"]);
        assert_eq!(pending, vec!["com.spotify.Client"]);
    }
}
