//! Target-side OS provisioning engine (`gfl-agent apply` + `gfl-agent setup-nvidia-mok`).
//!
//! Replaces `provision.sh`, `lib.sh`, `distro-ubuntu.sh`, `distro-fedora.sh`, and
//! `distro-fedora-atomic.sh` (~3,000 LOC of Bash) with strongly-typed, zero-SIGPIPE,
//! GPG-enforced pure Rust.

mod apps;
mod desktop;
mod dev;
mod dotfiles;
mod firstboot;
mod flatpak;
mod hardware;
mod ime;
mod mirrors;
mod ostree_http;
mod pkg;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gfl_schema::{
    ContainerRuntime, DistroFamily, ImePreset, RegionProfile, TargetPlanMeta, TargetPlanSecrets,
};

use crate::sys::{
    AgentPaths, OfflineCacheGuard, ProxyPolicy, command_exists, resolve_online_proxy_policy,
    restorecon_paths, run_logged, wait_and_resolve_network, write_file_mode,
};

pub(crate) use desktop::apply_windows_like_offline;
pub use desktop::{apply_autologin, apply_dualboot_tuning};
pub use dev::sync_container_access;
pub use firstboot::{install_welcome_autostart, register_firstboot_unit, setup_ssh_keys};
pub use hardware::{
    apply_gaming_offline_tuning, install_ntfs_steam_shortcut, run_setup_nvidia_mok,
};
pub use ime::apply_atomic_ime_offline;
pub use mirrors::apply_dev_cn_mirrors;

use apps::{setup_flatpak_base, setup_native_apps, try_offline_direct_only};
use desktop::{
    apply_wifi_regdom, apply_windows_like, dconf_write, setup_cjk_fonts, setup_codecs,
    setup_language_support,
};
use dev::{setup_container_runtime, setup_dev_toolchain};
use dotfiles::clone_dotfiles;
use firstboot::{
    install_retry_shortcut, mark_deferred_items, remove_retry_shortcut, remove_welcome_autostart,
    setup_ssh_server, sshd_is_installed, unregister_firstboot_unit,
};
use flatpak::{all_flatpaks_installed, flatpak_offline_sideload, flatpak_online_stage};
use hardware::{setup_gaming, setup_gpu_drivers, sync_gamemode_group};
use ime::{effective_flatpak_ids, setup_ime};
use mirrors::setup_mirrors;

/// Closed 3-state model of every supported target OS class, replacing scattered
/// `(meta.family, meta.is_atomic)` boolean checks across provisioning modules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TargetOsKind {
    Ubuntu,
    FedoraMutable,
    FedoraAtomic,
}

impl TargetOsKind {
    pub(crate) fn from_meta(meta: &TargetPlanMeta) -> Self {
        match (meta.family, meta.is_atomic) {
            (DistroFamily::Ubuntu, _) => Self::Ubuntu,
            (DistroFamily::Fedora, false) => Self::FedoraMutable,
            (DistroFamily::Fedora, true) => Self::FedoraAtomic,
        }
    }

    pub(crate) const fn is_atomic(self) -> bool {
        matches!(self, Self::FedoraAtomic)
    }
}

const FIRSTBOOT_BUDGET_SECS: u64 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyStage {
    Install,
    RegisterFirstboot,
    Firstboot,
    FinalizeFirstboot,
    Retry,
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
    let raw_secrets = paths.load_secrets_optional().unwrap_or_default();

    match stage {
        ApplyStage::Install => cmd_install(paths, &meta, &raw_secrets),
        ApplyStage::RegisterFirstboot => cmd_register_firstboot(paths, &meta),
        ApplyStage::Firstboot => cmd_firstboot(paths, &meta, &raw_secrets),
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

pub(super) fn app_launcher_dir(paths: &AgentPaths, meta: &TargetPlanMeta) -> PathBuf {
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => paths.root_path("/usr/local/share/applications"),
        TargetOsKind::Ubuntu | TargetOsKind::FedoraMutable => {
            paths.root_path("/usr/share/applications")
        }
    }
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
            || apply_dualboot_tuning(paths),
        );
    }
    if meta.gaming_ready {
        run_step(
            paths,
            "gaming-offline",
            "Applying gaming kernel & VRR tuning",
            || apply_gaming_offline_tuning(paths, meta),
        );
        if TargetOsKind::from_meta(meta) == TargetOsKind::Ubuntu && !paths.is_sandboxed() {
            run_step(
                paths,
                "distro-gaming-offline",
                "Applying desktop VRR configuration",
                || {
                    dconf_write(
                        paths,
                        true,
                        "25-goforlinux-gaming",
                        "[org/gnome/mutter]\nexperimental-features=['variable-refresh-rate', 'scale-monitor-framebuffer', 'xwayland-native-scaling']",
                        policy,
                    )
                },
            );
        }
        sync_gamemode_group(paths, meta);
        install_ntfs_steam_shortcut(paths, meta);
    }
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
            setup_ssh_server(paths, meta, policy)
        });
    }
    if meta.windows_like_desktop {
        run_step(
            paths,
            "windows-like",
            "Applying a familiar Windows-like layout",
            || apply_windows_like(paths, meta, policy),
        );
    }
    if meta.auto_login {
        run_step(paths, "autologin", "Enabling automatic login", || {
            apply_autologin(paths, meta)
        });
    }
}

// ---------------------------------------------------------------------------
// Distro Package Managers (Ubuntu APT / Fedora DNF5 / Fedora Atomic)
// ---------------------------------------------------------------------------

fn native_stage(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
    policy: &ProxyPolicy,
    cache_dir: Option<&Path>,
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
    // Enable OpenSSH server FIRST when requested so remote access & live diagnostics work
    // immediately while heavier language/codec/gaming/dev packages finish installing.
    if meta.enable_ssh_server {
        ok &= run_step(paths, "ssh-server", "Enabling OpenSSH server", || {
            setup_ssh_server(paths, meta, policy)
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
            setup_cjk_fonts(paths, meta, policy)
        });
    }
    if meta.multimedia_codecs {
        ok &= run_step(paths, "codecs", "Installing multimedia codecs", || {
            setup_codecs(paths, meta, policy)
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
            || setup_dev_toolchain(paths, meta, policy),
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
        setup_native_apps(paths, meta, policy, cache_dir)
    });
    if !effective_flatpak_ids(paths, meta).is_empty() {
        ok &= run_step(paths, "flatpak-base", "Preparing Flatpak", || {
            setup_flatpak_base(paths, meta, policy)
        });
    }
    if ok {
        paths.mark_done("native");
    }
    ok
}

// ---------------------------------------------------------------------------
// Flatpak Offline Sideload & Online Mirror Stage
// ---------------------------------------------------------------------------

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

    let is_atomic = TargetOsKind::from_meta(meta).is_atomic();
    let mut online_policy: Option<ProxyPolicy> = None;
    if is_atomic {
        let _ = native_stage(paths, meta, &sanitized_secrets, &base_policy, cache_dir);
    } else if let Some(policy) = wait_and_resolve_network(paths, meta, raw_secrets, 8) {
        let _ = native_stage(paths, meta, &sanitized_secrets, &policy, cache_dir);
        online_policy = Some(policy);
    } else {
        paths
            .log("offline or captive portal during OS install; checking GFLCACHE offline packages");
        if let Some(cdir) = cache_dir {
            try_offline_direct_only(paths, meta, cdir);
        }
    }

    if let Some(cdir) = cache_dir {
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }
    if meta.dotfiles_repo.as_deref().is_some_and(|s| !s.is_empty())
        && let Some(policy) = online_policy
            .clone()
            .or_else(|| wait_and_resolve_network(paths, meta, raw_secrets, 4))
    {
        let _ = clone_dotfiles(paths, meta, &policy);
        online_policy = Some(policy);
    }
    let effective_policy = online_policy.as_ref().unwrap_or(&base_policy);
    offline_stage(paths, meta, &sanitized_secrets, effective_policy);
    // Unattended Fedora Live TUI installs (`anaconda --text`) leave target OS at `multi-user.target`;
    // restore `graphical.target` and mark KDE's onboarding `plasma-setup` wizard done since
    // GoForLinux has already provisioned user, locale, keyboard, timezone, and desktop settings.
    if TargetOsKind::from_meta(meta) == TargetOsKind::FedoraMutable {
        let set_ok = !paths.is_sandboxed()
            && command_exists("systemctl")
            && run_logged(
                paths,
                "systemctl",
                &["set-default", "graphical.target"],
                &[],
            );
        if !set_ok {
            let default_target = paths.root_path("/etc/systemd/system/default.target");
            if let Some(p) = default_target.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = fs::remove_file(&default_target);
            #[cfg(unix)]
            {
                let _ = std::os::unix::fs::symlink(
                    "/usr/lib/systemd/system/graphical.target",
                    &default_target,
                );
            }
        }
        if paths.root_path("/usr/bin/plasma-setup").is_file()
            || paths.root_path("/etc/plasmalogin.conf").is_file()
        {
            let _ = write_file_mode(&paths.root_path("/etc/plasma-setup-done"), b"", 0o644);
        }
    }
    restorecon_paths(
        paths,
        &["/etc", "/home", "/var/lib/goforlinux", "/usr/local"],
    );
    // `cache` (OfflineCacheGuard) drops here and cleanly unmounts `/run/gfl-offline-cache`!
    Ok(())
}

fn cmd_register_firstboot(paths: &AgentPaths, meta: &TargetPlanMeta) -> Result<(), String> {
    install_welcome_autostart(paths);
    let dotfiles_done =
        meta.dotfiles_repo.as_deref().is_none_or(str::is_empty) || paths.is_done("dotfiles");
    let dualboot_pending = meta.dualboot_safe && !paths.is_done("step-dualboot-rtc");
    if paths.is_done("native")
        && all_flatpaks_installed(paths, meta)
        && dotfiles_done
        && !dualboot_pending
        && !paths.has_failures()
    {
        paths.mark_done("firstboot");
        restorecon_paths(
            paths,
            &["/etc", "/home", "/var/lib/goforlinux", "/usr/local"],
        );
        paths.log("all packages, Flatpaks, and settings completed during install");
        return Ok(());
    }
    register_firstboot_unit(paths);
    restorecon_paths(
        paths,
        &["/etc", "/home", "/var/lib/goforlinux", "/usr/local"],
    );
    paths.log("first-boot service armed");
    Ok(())
}

fn cmd_firstboot(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    raw_secrets: &TargetPlanSecrets,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(FIRSTBOOT_BUDGET_SECS);
    paths.log("=== GoForLinux first boot (background non-blocking) ===");
    let (sanitized_secrets, base_policy) = initial_offline_policy(raw_secrets);
    if meta.is_togo {
        crate::togo::sync_live_keymap(paths, meta);
    }
    apply_wifi_regdom(paths, meta);
    offline_stage(paths, meta, &sanitized_secrets, &base_policy);

    let cache = OfflineCacheGuard::locate_or_mount(paths);
    let cache_dir = cache.as_ref().map(|c| c.dir.as_path());
    if let Some(cdir) = cache_dir {
        try_offline_direct_only(paths, meta, cdir);
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }
    if TargetOsKind::from_meta(meta).is_atomic() {
        let _ = native_stage(paths, meta, &sanitized_secrets, &base_policy, cache_dir);
    }

    let dotfiles_done =
        meta.dotfiles_repo.as_deref().is_none_or(str::is_empty) || paths.is_done("dotfiles");
    if paths.is_done("native")
        && all_flatpaks_installed(paths, meta)
        && dotfiles_done
        && !paths.has_failures()
    {
        remove_retry_shortcut(paths, meta);
        paths.mark_done("firstboot");
        unregister_firstboot_unit(paths);
        return Ok(());
    }

    let Some(policy) = wait_and_resolve_network(paths, meta, raw_secrets, 15) else {
        paths.log(
            "offline or captive portal on first boot; deferring online setup to desktop shortcut",
        );
        mark_deferred_items(paths, meta);
        install_retry_shortcut(paths, meta);
        paths.mark_done("firstboot");
        unregister_firstboot_unit(paths);
        return Ok(());
    };

    if native_stage(paths, meta, &sanitized_secrets, &policy, cache_dir) {
        paths.clear_failure("step:native-incomplete");
    }
    // P0 Fix (Ubuntu): `flatpak` is installed during `native_stage`, so re-run offline Flatpak
    // sideloading from `GFLCACHE` AFTER `native_stage` and BEFORE `flatpak_online_stage`!
    if let Some(cdir) = cache_dir {
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }
    offline_stage(paths, meta, &sanitized_secrets, &policy);
    flatpak_online_stage(paths, meta, &policy, deadline);
    if meta.dotfiles_repo.as_deref().is_some_and(|s| !s.is_empty()) {
        let _ = clone_dotfiles(paths, meta, &policy);
    }

    paths.mark_done("firstboot");
    if paths.has_failures() || !paths.is_done("native") {
        mark_deferred_items(paths, meta);
        install_retry_shortcut(paths, meta);
        paths.progress(
            "Some apps need an internet login and can be finished from the desktop shortcut.",
        );
    } else {
        remove_retry_shortcut(paths, meta);
    }
    restorecon_paths(
        paths,
        &["/etc", "/home", "/var/lib/goforlinux", "/usr/local"],
    );
    unregister_firstboot_unit(paths);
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
    if let Some(cdir) = cache_dir {
        try_offline_direct_only(paths, meta, cdir);
    }
    if native_stage(paths, meta, &sanitized_secrets, &policy, cache_dir) {
        paths.clear_failure("step:native-incomplete");
    }
    // P0 Fix (Ubuntu): `flatpak` is installed during `native_stage`, so re-run offline Flatpak
    // sideloading from `GFLCACHE` AFTER `native_stage` and BEFORE `flatpak_online_stage`!
    if let Some(cdir) = cache_dir {
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }
    offline_stage(paths, meta, &sanitized_secrets, &policy);
    flatpak_online_stage(paths, meta, &policy, deadline);
    if meta.dotfiles_repo.as_deref().is_some_and(|s| !s.is_empty()) {
        let _ = clone_dotfiles(paths, meta, &policy);
    }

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
mod tests {
    #[cfg(unix)]
    use std::io;

    use super::*;
    use crate::apply::dev::next_free_subid_start;
    use crate::apply::flatpak::{
        FLATHUB_FLATPAKREPO, load_staged_flatpak_manifest, parse_freedesktop_branches_from_list,
        partition_pending_flatpaks, plan_offline_sideload_targets,
    };
    use crate::apply::hardware::select_ubuntu_signed_nvidia_pkgs;
    use crate::apply::ime::{atomic_ime_flatpak_ids, bazzite_announcement_sha256};
    use crate::apply::mirrors::{
        RPMFUSION_FREE_GPG_KEY, RPMFUSION_NONFREE_GPG_KEY, rpmkeys_output_has_valid_signatures,
    };
    use crate::apply::ostree_http::LoopbackOstreeHttpServer;
    use crate::apply::pkg::{rpm_missing_deps_are_benign_font_meta, valid_sha256_pin};
    #[cfg(unix)]
    use crate::sys::{group_exists, write_user_file};

    #[test]
    fn systemd_env_escape_quotes_backslashes_and_percent() {
        assert_eq!(
            systemd_env_escape(r#"http://u:p%20\"x"@127.0.0.1:7890"#),
            r#"http://u:p%%20\\\"x\"@127.0.0.1:7890"#
        );
    }

    #[test]
    fn bundled_rpmfusion_gpg_keys_are_valid_pgp_blocks() {
        assert!(RPMFUSION_FREE_GPG_KEY.contains("-----BEGIN PGP PUBLIC KEY BLOCK-----"));
        assert!(RPMFUSION_NONFREE_GPG_KEY.contains("-----BEGIN PGP PUBLIC KEY BLOCK-----"));
        assert!(FLATHUB_FLATPAKREPO.contains("[Flatpak Repo]"));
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

        // In sandbox/chroot mode, must write config files AND return `false` so firstboot retries!
        let latched = apply_dualboot_tuning(&paths);
        assert!(
            !latched,
            "dualboot tuning must NOT latch done marker when outside live boot (chroot/sandbox)"
        );
        let adj = fs::read_to_string(paths.root_path("/etc/adjtime")).unwrap();
        assert!(adj.contains("\nLOCAL\n"));
        let grub = fs::read_to_string(paths.root_path("/etc/default/grub")).unwrap();
        assert!(grub.contains("GRUB_DISABLE_OS_PROBER=false"));
        assert!(grub.contains("GRUB_TIMEOUT_STYLE=menu"));
        assert!(grub.contains("GRUB_TIMEOUT=10"));
    }

    #[test]
    fn rpmkeys_signature_parser_rejects_unsigned_digests_only_output() {
        assert!(rpmkeys_output_has_valid_signatures(
            "/tmp/a.rpm: digests signatures OK\n/tmp/b.rpm: digests signatures OK\n",
            2
        ));
        assert!(rpmkeys_output_has_valid_signatures(
            "/tmp/a.rpm: rsa sha1 (md5) pgp md5 OK\n",
            1
        ));
        // Unsigned RPMs print `digests OK` without `signatures OK` — MUST be rejected!
        assert!(!rpmkeys_output_has_valid_signatures(
            "/tmp/evil.rpm: digests OK\n",
            1
        ));
        assert!(!rpmkeys_output_has_valid_signatures(
            "/tmp/evil.rpm: digests SIGNATURES NOT OK\n",
            1
        ));
        assert!(!rpmkeys_output_has_valid_signatures(
            "/tmp/evil.rpm: digests (SHA256) (NOKEY) OK\n",
            1
        ));
        assert!(!rpmkeys_output_has_valid_signatures("", 1));
    }

    #[cfg(unix)]
    #[test]
    fn write_user_file_and_group_exists_defend_against_symlinks_and_support_bazzite_altfiles() {
        let d = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(d.path().to_path_buf()), None, None);

        // 1. Bazzite `nss-altfiles`: `wheel` ONLY exists in `/usr/lib/group`, NOT `/etc/group`!
        fs::create_dir_all(paths.root_path("/etc")).unwrap();
        fs::create_dir_all(paths.root_path("/usr/lib")).unwrap();
        fs::write(paths.root_path("/etc/group"), "users:x:100:\n").unwrap();
        fs::write(paths.root_path("/usr/lib/group"), "wheel:x:10:\n").unwrap();
        assert!(group_exists(&paths.root_prefix, "wheel"));
        assert!(!group_exists(&paths.root_prefix, "nonexistent_grp"));

        // 2. Root-to-user-home symlink escalation attack MUST be blocked!
        let home = paths.root_path("/home/victim");
        fs::create_dir_all(&home).unwrap();
        let sensitive = paths.root_path("/etc/shadow_target");
        fs::write(&sensitive, "ROOT_SECRET\n").unwrap();
        fs::write(
            paths.root_path("/etc/passwd"),
            "victim:x:1000:1000:Victim:/home/victim:/bin/bash\n",
        )
        .unwrap();
        // Attacker replaces `~/.config` with a symlink to `/etc`!
        std::os::unix::fs::symlink(paths.root_path("/etc"), home.join(".config")).unwrap();
        let err = write_user_file(&paths, "victim", ".config/shadow_target", "PWNED").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read_to_string(&sensitive).unwrap(), "ROOT_SECRET\n");
    }

    #[test]
    fn valid_sha256_pin_and_subid_allocation_and_ssh_dropin_priority() {
        assert!(valid_sha256_pin(None).is_none());
        assert!(valid_sha256_pin(Some("")).is_none());
        assert!(valid_sha256_pin(Some("abc123")).is_none());
        assert!(valid_sha256_pin(Some(&"g".repeat(64))).is_none());
        assert_eq!(
            valid_sha256_pin(Some(&"a".repeat(64))),
            Some("a".repeat(64).as_str())
        );

        assert_eq!(next_free_subid_start(""), 100_000);
        assert_eq!(next_free_subid_start("alice:100000:65536\n"), 165_536);
        assert_eq!(
            next_free_subid_start("alice:100000:65536\nbob:165536:65536\n"),
            231_072
        );

        assert!(rpm_missing_deps_are_benign_font_meta(
            "error: Failed dependencies:\n\tliberation-fonts is needed by google-chrome-stable-159.0-1.x86_64\n"
        ));
        assert!(!rpm_missing_deps_are_benign_font_meta(
            "error: Failed dependencies:\n\tliberation-fonts is needed by google-chrome-stable\n\tlibgtk-3.so.0()(64bit) is needed by google-chrome-stable\n"
        ));
        assert!(!rpm_missing_deps_are_benign_font_meta(""));

        // Verify LoopbackOstreeHttpServer serves literal `+` and `%2B` paths over keep-alive HTTP/1.1
        // and blocks path traversal (`..`).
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
    fn atomic_kde_fcitx5_flatpak_ime_and_kwinrc() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(tmp.path().to_path_buf()), None, None);
        fs::create_dir_all(paths.root_path("/etc")).unwrap();
        let home = paths.root_path("/home/gamer");
        fs::create_dir_all(&home).unwrap();
        fs::write(
            paths.root_path("/etc/passwd"),
            "gamer:x:1000:1000:Gamer:/home/gamer:/bin/bash\n",
        )
        .unwrap();

        let mut meta = TargetPlanMeta {
            schema_version: 1,
            gfl_version: "0.5.0".into(),
            distro_id: "bazzite-kde".into(),
            family: DistroFamily::Fedora,
            is_atomic: true,
            is_togo: false,
            dualboot_safe: false,
            ubuntu_codename: None,
            fedora_version: "45".into(),
            region: RegionProfile::Cn,
            username: "gamer".into(),
            display_name: "Gamer".into(),
            hostname: "bazzite".into(),
            locale: "zh_CN.UTF-8".into(),
            timezone: "Asia/Shanghai".into(),
            keyboard_layout: "us".into(),
            keyboard_variant: None,
            ime_preset: ImePreset::Pinyin,
            cjk_font_tuning: true,
            multimedia_codecs: true,
            auto_gpu_driver: true,
            gaming_ready: true,
            windows_like_desktop: true,
            dev_toolchain: false,
            container_runtime: ContainerRuntime::PodmanRootless,
            dotfiles_repo: None,
            recipe_share_url: "https://beingnoability.github.io/GoForLinux/".into(),
            auto_login: false,
            enable_ssh_server: true,
            ssh_authorized_keys: vec![],
            use_mirrors: true,
            dnf_override: false,
            pkg_mirrors: vec![],
            rpmfusion_mirrors: vec![],
            flathub_mirrors: vec!["https://dl.flathub.org/repo".into()],
            apt_packages: vec![],
            dnf_packages: vec![],
            needs_rpmfusion: false,
            direct_packages: vec![],
            flatpak_ids: vec!["com.bitwarden.desktop".into()],
        };

        let eff = effective_flatpak_ids(&paths, &meta);
        assert_eq!(
            eff,
            vec![
                "com.bitwarden.desktop",
                "org.fcitx.Fcitx5",
                "org.fcitx.Fcitx5.Addon.ChineseAddons"
            ]
        );
        assert!(setup_ime(&paths, &meta, &ProxyPolicy::DirectOnly));
        let kwin = fs::read_to_string(paths.root_path("/etc/xdg/kwinrc")).unwrap();
        assert!(kwin.contains(
            "InputMethod[$e]=/var/lib/flatpak/exports/share/applications/org.fcitx.Fcitx5.desktop"
        ));
        let fp_prof =
            fs::read_to_string(home.join(".var/app/org.fcitx.Fcitx5/config/fcitx5/profile"))
                .unwrap();
        assert!(fp_prof.contains("DefaultIM=pinyin"));

        // Re-running with Mozc updates kwinrc cleanly without duplicating InputMethod lines.
        meta.ime_preset = ImePreset::Mozc;
        assert_eq!(
            atomic_ime_flatpak_ids(&paths, &meta),
            vec!["org.fcitx.Fcitx5", "org.fcitx.Fcitx5.Addon.Mozc"]
        );
        assert!(setup_ime(&paths, &meta, &ProxyPolicy::DirectOnly));
        let kwin2 = fs::read_to_string(paths.root_path("/etc/xdg/kwinrc")).unwrap();
        assert_eq!(kwin2.matches("InputMethod").count(), 1);
        let fp_prof2 =
            fs::read_to_string(home.join(".var/app/org.fcitx.Fcitx5/config/fcitx5/profile"))
                .unwrap();
        assert!(fp_prof2.contains("DefaultIM=mozc"));

        // When `use_mirrors` is false, CN developer mirrors MUST NOT be written even in RegionProfile::Cn.
        meta.use_mirrors = false;
        assert!(apply_dev_cn_mirrors(&paths, &meta));
        assert!(
            !paths
                .root_path("/etc/environment.d/60-goforlinux-cn-dev.conf")
                .exists()
        );
        assert!(!home.join(".config/pip/pip.conf").exists());
        assert!(!home.join(".cargo/config.toml").exists());
    }

    #[test]
    fn ubuntu_secure_boot_nvidia_selects_signed_module_or_skips_unsigned_dkms() {
        let list_out = "\
nvidia-driver-550, (kernel modules provided by linux-modules-nvidia-550-generic)\n\
nvidia-driver-570-open, (kernel modules provided by linux-modules-nvidia-570-open-generic)\n\
nvidia-driver-570, (kernel modules provided by linux-modules-nvidia-570-generic)\n";
        let avail = vec![
            "linux-modules-nvidia-550-6.14.0-15-generic".to_string(),
            "linux-modules-nvidia-570-open-6.14.0-15-generic".to_string(),
        ];
        assert_eq!(
            select_ubuntu_signed_nvidia_pkgs(list_out, "6.14.0-15-generic", &avail),
            Some(vec![
                "linux-modules-nvidia-570-open-6.14.0-15-generic".to_string(),
                "nvidia-driver-570-open".to_string(),
            ])
        );
        // When the flavor tracking metapackage is available in APT (standard Ubuntu / HWE),
        // it MUST be included alongside the exact kernel module so future kernel upgrades stay signed.
        let mut avail_with_meta = avail.clone();
        avail_with_meta.push("linux-modules-nvidia-570-open-generic".to_string());
        assert_eq!(
            select_ubuntu_signed_nvidia_pkgs(list_out, "6.14.0-15-generic", &avail_with_meta),
            Some(vec![
                "linux-modules-nvidia-570-open-6.14.0-15-generic".to_string(),
                "linux-modules-nvidia-570-open-generic".to_string(),
                "nvidia-driver-570-open".to_string(),
            ])
        );
        // No matching signed module for a custom/HWE kernel -> None (do NOT fall back to unsigned DKMS)
        assert_eq!(
            select_ubuntu_signed_nvidia_pkgs(list_out, "6.17.0-1-custom", &avail),
            None
        );
        assert_eq!(
            select_ubuntu_signed_nvidia_pkgs(list_out, "6.14.0-15-generic", &[]),
            None
        );
    }

    #[test]
    fn offline_flatpak_sideload_plan_orders_runtimes_apps_addons_skips_extra_data_and_extracts_gl_branches()
     {
        use std::collections::BTreeSet;

        // 1. `installed_freedesktop_branches` parses both org.freedesktop.Platform and GL.default (-extra stripped).
        let branches = parse_freedesktop_branches_from_list(
            "org.kde.Platform\t6.11\n\
             org.freedesktop.Platform.GL.default\t25.08\n\
             org.freedesktop.Platform.GL.default\t25.08-extra\n\
             org.freedesktop.Platform.GL.default\t24.08extra\n\
             org.freedesktop.Platform\t26.08\n",
        );
        assert_eq!(
            branches.into_iter().collect::<Vec<_>>(),
            vec!["24.08", "25.08", "26.08"]
        );

        // 2. Manifest loading + fallback scanning refs/heads/.
        let tmp = tempfile::tempdir().unwrap();
        let repo_dir = tmp.path().join(".ostree/repo");
        let head = repo_dir.join("refs/heads/runtime/org.kde.Platform/x86_64/6.11");
        fs::create_dir_all(head.parent().unwrap()).unwrap();
        fs::write(&head, "abc\n").unwrap();
        let (fallback_refs, fallback_online) = load_staged_flatpak_manifest(tmp.path(), &repo_dir);
        assert_eq!(
            fallback_refs,
            vec!["runtime/org.kde.Platform/x86_64/6.11".to_string()]
        );
        assert!(fallback_online.is_empty());

        fs::write(
            tmp.path().join("gfl-cache-manifest.json"),
            r#"{
                "ostree_refs": [
                    "runtime/org.freedesktop.Platform.GL.default/x86_64/25.08",
                    "runtime/org.fcitx.Fcitx5.Addon.ChineseAddons/x86_64/stable",
                    "runtime/org.kde.Platform/x86_64/6.11",
                    "app/org.fcitx.Fcitx5/x86_64/stable",
                    "app/com.google.Chrome/x86_64/stable"
                ],
                "online_only_apps": ["com.google.Chrome"]
            }"#,
        )
        .unwrap();
        let (refs, online_only) = load_staged_flatpak_manifest(tmp.path(), &repo_dir);
        assert_eq!(
            online_only,
            BTreeSet::from(["com.google.Chrome".to_string()])
        );

        // Even if the addon is listed before the host app in `ids`, plan installs:
        // base platform -> runtime extensions -> host app -> addon, and skips Extra Data Chrome.
        let ids = vec![
            "com.google.Chrome".to_string(),
            "org.fcitx.Fcitx5.Addon.ChineseAddons".to_string(),
            "org.fcitx.Fcitx5".to_string(),
        ];
        let (pre_rt, targets) = plan_offline_sideload_targets(&ids, &refs, &online_only);
        assert_eq!(
            pre_rt,
            vec![
                "runtime/org.kde.Platform/x86_64/6.11".to_string(),
                "runtime/org.freedesktop.Platform.GL.default/x86_64/25.08".to_string(),
            ]
        );
        assert_eq!(
            targets,
            vec![
                (
                    "org.fcitx.Fcitx5".to_string(),
                    "app/org.fcitx.Fcitx5/x86_64/stable".to_string()
                ),
                (
                    "org.fcitx.Fcitx5.Addon.ChineseAddons".to_string(),
                    "runtime/org.fcitx.Fcitx5.Addon.ChineseAddons/x86_64/stable".to_string()
                ),
            ]
        );

        // Standalone runtime addon request (without host app explicitly in `ids`) still installs
        // the staged host `app/` dependency before the addon while skipping Extra Data Chrome.
        let addon_only_ids = vec!["org.fcitx.Fcitx5.Addon.ChineseAddons".to_string()];
        let (pre_rt2, targets2) =
            plan_offline_sideload_targets(&addon_only_ids, &refs, &online_only);
        assert_eq!(pre_rt2, pre_rt);
        assert_eq!(targets2, targets);
    }

    #[test]
    fn bazzite_announcement_sha256_matches_real_upstream_hash_and_strips_posix_space() {
        // Exact upstream `ublue-os/bazzite` `/usr/share/ublue-os/announcements/fcitx5-flatpak.msg.json`
        let upstream_json = concat!(
            "{\n",
            "  \"title\": \"Changes to Fcitx5 on Bazzite\",\n",
            "  \"seeMoreUrl\": \"appstream://org.fcitx.Fcitx5\",\n",
            "  \"seeMoreLabel\": \"Download fcitx5 flatpak\",\n",
            "  \"body\": \"Fcitx5 has been removed from the Bazzite image due to packaging issues upstream.\\n\\nIf you use Fcitx5 for text input, install the Fcitx5 Flatpak instead.\",\n",
            "  \"translations\": {\n",
            "    \"zh\": {\n",
            "      \"title\": \"Bazzite 上的 Fcitx5 变更\",\n",
            "      \"body\": \"由于上游打包问题，Fcitx5 已从 Bazzite 系统镜像中移除。\\n\\n如果您使用 Fcitx5 输入文字，请改为安装 Fcitx5 Flatpak。请记得同时安装用于中文输入的 <b>Chinese addons</b> 附加组件。\",\n",
            "      \"seeMoreLabel\": \"下载 Fcitx5 Flatpak\",\n",
            "      \"dontShowAgainLabel\": \"不再显示此消息\"\n",
            "    },\n",
            "    \"ja\": {\n",
            "      \"title\": \"Bazzite の Fcitx5 に関する変更\",\n",
            "      \"body\": \"上流のパッケージングの問題により、Fcitx5 は Bazzite のシステムイメージから削除されました。\\n\\nFcitx5 で文字を入力している場合は、代わりに Fcitx5 の Flatpak をインストールしてください。日本語入力用の <b>Mozc</b> アドオンも忘れずにインストールしてください。\",\n",
            "      \"seeMoreLabel\": \"Fcitx5 Flatpak をダウンロード\",\n",
            "      \"dontShowAgainLabel\": \"今後このメッセージを表示しない\"\n",
            "    },\n",
            "    \"ko\": {\n",
            "      \"title\": \"Bazzite의 Fcitx5 변경 사항\",\n",
            "      \"body\": \"업스트림 패키징 문제로 인해 Bazzite 시스템 이미지에서 Fcitx5가 제거되었습니다.\\n\\nFcitx5로 텍스트를 입력하고 있다면 대신 Fcitx5 Flatpak을 설치해 주세요. 한국어 입력을 위한 <b>Hangul</b> 추가 기능도 함께 설치하는 것을 잊지 마세요.\",\n",
            "      \"seeMoreLabel\": \"Fcitx5 Flatpak 다운로드\",\n",
            "      \"dontShowAgainLabel\": \"이 메시지를 다시 표시하지 않기\"\n",
            "    }\n",
            "  }\n",
            "}\n"
        );
        assert_eq!(
            bazzite_announcement_sha256(upstream_json.as_bytes()),
            "32e48a89050b53c442a96f61e21f921a7ea033a6dcf79cfd1c605e4e6a46bb9e"
        );
        // Must also strip vertical tab (`0x0b`) & form feed (`0x0c`), matching POSIX `tr -d '[:space:]'`.
        assert_eq!(
            bazzite_announcement_sha256(b"a \t\n\r\x0b\x0cb"),
            bazzite_announcement_sha256(b"ab")
        );
    }

    #[test]
    fn partition_pending_flatpaks_preserves_installed_and_atomic_mirrors_never_leak_http_creds() {
        let ids: Vec<String> = vec![
            "org.fcitx.Fcitx5".into(),
            "com.tencent.WeChat".into(),
            "org.videolan.VLC".into(),
            "com.visualstudio.code".into(),
        ];
        let (installed, pending) = partition_pending_flatpaks(&ids, |id| {
            matches!(id, "org.fcitx.Fcitx5" | "org.videolan.VLC")
        });
        assert_eq!(installed, vec!["org.fcitx.Fcitx5", "org.videolan.VLC"]);
        assert_eq!(pending, vec!["com.tencent.WeChat", "com.visualstudio.code"]);

        // FedoraAtomic `setup_mirrors` MUST NOT write 0644 `/etc/environment.d/95-goforlinux-proxy.conf`
        // when `proxy_http` has `@` credentials even if `proxy_https` has none!
        let tmp = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(tmp.path().to_path_buf()), None, None);
        let meta = TargetPlanMeta {
            schema_version: 1,
            gfl_version: "1.0.0-rc.5".into(),
            distro_id: "bazzite-kde".into(),
            family: DistroFamily::Fedora,
            is_atomic: true,
            is_togo: true,
            dualboot_safe: false,
            ubuntu_codename: None,
            fedora_version: "45".into(),
            region: RegionProfile::Cn,
            username: "gamer".into(),
            display_name: "Gamer".into(),
            hostname: "bazzite".into(),
            locale: "zh_CN.UTF-8".into(),
            timezone: "Asia/Shanghai".into(),
            keyboard_layout: "us".into(),
            keyboard_variant: None,
            ime_preset: ImePreset::Pinyin,
            cjk_font_tuning: true,
            multimedia_codecs: true,
            auto_gpu_driver: true,
            gaming_ready: true,
            windows_like_desktop: true,
            dev_toolchain: false,
            container_runtime: ContainerRuntime::None,
            dotfiles_repo: None,
            recipe_share_url: "https://beingnoability.github.io/GoForLinux/".into(),
            auto_login: false,
            enable_ssh_server: false,
            ssh_authorized_keys: vec![],
            use_mirrors: true,
            dnf_override: false,
            pkg_mirrors: vec![],
            rpmfusion_mirrors: vec![],
            flathub_mirrors: vec![],
            apt_packages: vec![],
            dnf_packages: vec![],
            needs_rpmfusion: false,
            direct_packages: vec![],
            flatpak_ids: vec![],
        };
        let mixed_auth = TargetPlanSecrets {
            proxy_http: Some("http://alice:SecretHttp@192.168.1.2:7890".into()),
            proxy_https: Some("http://192.168.1.2:7890".into()),
            no_proxy: "localhost".into(),
            password_sha512: None,
        };
        assert!(setup_mirrors(
            &paths,
            &meta,
            &ProxyPolicy::Explicit(mixed_auth)
        ));
        assert!(
            !paths
                .root_path("/etc/environment.d/95-goforlinux-proxy.conf")
                .exists(),
            "0644 environment.d proxy file must NEVER be written when proxy_http has credentials"
        );

        // DirectOnly must also never write 95-goforlinux-proxy.conf.
        assert!(setup_mirrors(&paths, &meta, &ProxyPolicy::DirectOnly));
        assert!(
            !paths
                .root_path("/etc/environment.d/95-goforlinux-proxy.conf")
                .exists()
        );

        // Unauthenticated routable LAN proxy DOES write 95-goforlinux-proxy.conf.
        let clean_lan = TargetPlanSecrets {
            proxy_http: Some("http://192.168.1.2:7890".into()),
            proxy_https: Some("http://192.168.1.2:7890".into()),
            no_proxy: "localhost,127.0.0.1".into(),
            password_sha512: None,
        };
        assert!(setup_mirrors(
            &paths,
            &meta,
            &ProxyPolicy::Explicit(clean_lan)
        ));
        let conf =
            fs::read_to_string(paths.root_path("/etc/environment.d/95-goforlinux-proxy.conf"))
                .unwrap();
        assert!(conf.contains("HTTPS_PROXY=http://192.168.1.2:7890"));
        assert!(conf.contains("HTTP_PROXY=http://192.168.1.2:7890"));
    }
}
