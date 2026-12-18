//! Target-side OS provisioning engine (`gfl-agent apply` + `gfl-agent setup-nvidia-mok`).
//!
//! Replaces `provision.sh`, `lib.sh`, `distro-ubuntu.sh`, `distro-fedora.sh`, and
//! `distro-fedora-atomic.sh` (~3,000 LOC of Bash) with strongly-typed, zero-SIGPIPE,
//! GPG-enforced pure Rust.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gfl_schema::{
    ContainerRuntime, DistroFamily, ImePreset, RegionProfile, TargetPlanMeta, TargetPlanSecrets,
};

use crate::sys::{
    AgentPaths, OfflineCacheGuard, SecureBootState, chown_recursive_if_root, command_exists,
    current_euid, detect_secure_boot, download_verified_file, ensure_etc_group_entry, group_exists,
    has_pci_vendor, is_in_chroot, lookup_passwd_user, probe_url, proxy_env_pairs,
    resolve_user_desktop_dir, restorecon_paths, run_logged, run_logged_capture,
    verify_no_symlinks_under, verify_package_file, wait_network, write_file_mode, write_user_file,
};

/// Official RPM Fusion (Fedora 2020 -> F42..F46) RSA-4096 signing keys bundled in binary so
/// GPG verification is NEVER silently skipped on fresh Fedora Live systems lacking `distribution-gpg-keys`.
const RPMFUSION_FREE_GPG_KEY: &str =
    include_str!("../../gfl-adapter/assets/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-free-fedora-2020");
const RPMFUSION_NONFREE_GPG_KEY: &str = include_str!(
    "../../gfl-adapter/assets/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-nonfree-fedora-2020"
);

const FLATHUB_FLATPAKREPO: &str = include_str!("../../gfl-adapter/assets/flathub.flatpakrepo");
const FIRSTBOOT_SERVICE_UNIT: &str = include_str!("../../gfl-adapter/assets/gfl-firstboot.service");

const FIRSTBOOT_BUDGET_SECS: u64 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyStage {
    Install,
    RegisterFirstboot,
    Firstboot,
    FinalizeFirstboot,
    Retry,
}

pub fn run_apply(paths: &AgentPaths, stage: ApplyStage) -> Result<(), String> {
    let meta = paths
        .load_meta()
        .map_err(|e| format!("failed to load plan-meta.json: {e}"))?;
    let secrets = paths.load_secrets_optional().unwrap_or_default();

    match stage {
        ApplyStage::Install => cmd_install(paths, &meta, &secrets),
        ApplyStage::RegisterFirstboot => cmd_register_firstboot(paths, &meta),
        ApplyStage::Firstboot => cmd_firstboot(paths, &meta, &secrets),
        ApplyStage::FinalizeFirstboot => {
            cmd_finalize_firstboot(paths, &meta);
            Ok(())
        }
        ApplyStage::Retry => cmd_retry(paths, &meta, &secrets),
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

fn app_launcher_dir(paths: &AgentPaths, meta: &TargetPlanMeta) -> PathBuf {
    if meta.is_atomic {
        paths.root_path("/usr/local/share/applications")
    } else {
        paths.root_path("/usr/share/applications")
    }
}

pub fn systemd_env_escape(val: &str) -> String {
    val.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
}

/// Dual-boot RTC & GRUB tuning.
///
/// **P0 Fix**: Writes `/etc/adjtime` and `/etc/default/grub` immediately, but does NOT latch
/// `step-dualboot-rtc.done` when inside an installer chroot — so `timedatectl set-local-rtc 1`
/// and `update-grub` / `grub2-mkconfig` ALWAYS run on the first real boot!
pub fn apply_dualboot_tuning(paths: &AgentPaths) -> bool {
    let adjtime = paths.root_path("/etc/adjtime");
    let grub_def = paths.root_path("/etc/default/grub");
    let in_live_boot = !paths.is_sandboxed() && !is_in_chroot();

    if in_live_boot && command_exists("timedatectl") {
        let _ = run_logged(
            paths,
            "timedatectl",
            &["set-local-rtc", "1", "--adjust-system-clock"],
            &[],
        );
    }

    if !adjtime.exists() {
        let _ = write_file_mode(&adjtime, b"0.0 0 0.0\n0\nLOCAL\n", 0o644);
    } else if let Ok(raw) = fs::read_to_string(&adjtime) {
        let replaced: String = raw
            .lines()
            .map(|l| if l.trim() == "UTC" { "LOCAL" } else { l })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let _ = write_file_mode(&adjtime, replaced.as_bytes(), 0o644);
    }

    let mut grub_changed = false;
    if grub_def.is_file()
        && let Ok(raw) = fs::read_to_string(&grub_def)
    {
        let mut saw_prober = false;
        let mut out_lines = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            let uncommented = trimmed.trim_start_matches('#').trim_start();
            if uncommented.starts_with("GRUB_DISABLE_OS_PROBER=") {
                out_lines.push("GRUB_DISABLE_OS_PROBER=false".to_string());
                saw_prober = true;
                grub_changed = true;
            } else if matches!(
                trimmed,
                "GRUB_TIMEOUT=0" | "GRUB_TIMEOUT=\"0\"" | "GRUB_TIMEOUT='0'"
            ) {
                out_lines.push("GRUB_TIMEOUT=10".to_string());
                grub_changed = true;
            } else if matches!(
                trimmed,
                "GRUB_TIMEOUT_STYLE=hidden"
                    | "GRUB_TIMEOUT_STYLE=\"hidden\""
                    | "GRUB_TIMEOUT_STYLE='hidden'"
            ) {
                out_lines.push("GRUB_TIMEOUT_STYLE=menu".to_string());
                grub_changed = true;
            } else {
                out_lines.push(line.to_string());
            }
        }
        if !saw_prober {
            out_lines.push("GRUB_DISABLE_OS_PROBER=false".to_string());
            grub_changed = true;
        }
        if grub_changed {
            let body = out_lines.join("\n") + "\n";
            let _ = write_file_mode(&grub_def, body.as_bytes(), 0o644);
        }
    }

    if in_live_boot && grub_changed {
        if command_exists("update-grub") {
            let _ = run_logged(paths, "update-grub", &[], &[]);
        } else if command_exists("grub2-mkconfig") && Path::new("/boot/grub2").is_dir() {
            let _ = run_logged(
                paths,
                "grub2-mkconfig",
                &["-o", "/boot/grub2/grub.cfg"],
                &[],
            );
        }
    }

    // Only latch `step-dualboot-rtc.done` when executed on the real booted OS (not in chroot)!
    in_live_boot
}

pub fn sync_gamemode_group(paths: &AgentPaths, meta: &TargetPlanMeta) {
    if !meta.gaming_ready || paths.is_sandboxed() || !command_exists("usermod") {
        return;
    }
    if group_exists(&paths.root_prefix, "gamemode") {
        let _ = ensure_etc_group_entry(&paths.root_prefix, "gamemode");
        let _ = run_logged(paths, "usermod", &["-aG", "gamemode", &meta.username], &[]);
    }
}

pub fn install_ntfs_steam_shortcut(paths: &AgentPaths, meta: &TargetPlanMeta) {
    if !meta.gaming_ready {
        return;
    }
    let app_dir = app_launcher_dir(paths, meta);
    let body = "[Desktop Entry]\n\
Type=Application\n\
Name=Windows NTFS Steam Library Helper (GoForLinux)\n\
Name[zh_CN]=挂载共享 Windows NTFS Steam 游戏库\n\
Comment=Safely link Proton compatdata & shadercache so Steam runs games from Windows NTFS drives\n\
Comment[zh_CN]=安全重定向 Proton 兼容层与着色器缓存目录，免重下畅玩 Windows NTFS 分区里的 Steam 游戏\n\
Exec=/usr/local/bin/gfl-ntfs-steam-helper --interactive\n\
Icon=utilities-terminal\n\
Terminal=true\n\
Categories=Game;Utility;\n";
    let _ = write_file_mode(
        &app_dir.join("goforlinux-ntfs-steam.desktop"),
        body.as_bytes(),
        0o644,
    );
}

pub fn apply_gaming_offline_tuning(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    let sysctl_path = paths.root_path("/etc/sysctl.d/99-goforlinux-gaming.conf");
    let body = "# Managed by GoForLinux: required by Steam Proton / Wine for modern AAA titles.\nvm.max_map_count = 2147483642\n";
    if write_file_mode(&sysctl_path, body.as_bytes(), 0o644).is_err() {
        return false;
    }
    if !paths.is_sandboxed() && !is_in_chroot() && command_exists("sysctl") {
        let _ = run_logged(paths, "sysctl", &["--system"], &[]);
    }
    sync_gamemode_group(paths, meta);
    if !paths.is_sandboxed() {
        let mangohud = "# Managed by GoForLinux (press Right Shift + F12 in-game to toggle FPS overlay)\n\
toggle_hud=Shift_R+F12\n\
no_display\n\
gpu_stats\n\
gpu_temp\n\
cpu_stats\n\
cpu_temp\n\
vram\n\
ram\n\
fps\n\
frametime";
        let _ = write_user_file(
            paths,
            &meta.username,
            ".config/MangoHud/MangoHud.conf",
            mangohud,
        );
    }
    true
}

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

pub fn configure_docker_proxy(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
) {
    if meta.container_runtime != ContainerRuntime::Docker {
        return;
    }
    if secrets.proxy_http.is_none() && secrets.proxy_https.is_none() {
        return;
    }
    let mut body = String::from(
        "# Managed by GoForLinux (mode 0600 to protect any proxy credentials).\n[Service]\n",
    );
    if let Some(ref h) = secrets.proxy_http
        && !h.is_empty()
    {
        let e = systemd_env_escape(h);
        body.push_str(&format!(
            "Environment=\"HTTP_PROXY={e}\"\nEnvironment=\"http_proxy={e}\"\n"
        ));
    }
    if let Some(ref hs) = secrets.proxy_https
        && !hs.is_empty()
    {
        let e = systemd_env_escape(hs);
        body.push_str(&format!(
            "Environment=\"HTTPS_PROXY={e}\"\nEnvironment=\"https_proxy={e}\"\n"
        ));
    }
    if !secrets.no_proxy.is_empty() {
        let e = systemd_env_escape(&secrets.no_proxy);
        body.push_str(&format!(
            "Environment=\"NO_PROXY={e}\"\nEnvironment=\"no_proxy={e}\"\n"
        ));
    }
    let dropin = paths.root_path("/etc/systemd/system/docker.service.d/95-goforlinux-proxy.conf");
    let _ = write_file_mode(&dropin, body.as_bytes(), 0o600);
    if meta.is_atomic {
        let podman_dropin =
            paths.root_path("/etc/systemd/system/podman.service.d/95-goforlinux-proxy.conf");
        let _ = write_file_mode(&podman_dropin, body.as_bytes(), 0o600);
    }
    if !paths.is_sandboxed() && !is_in_chroot() && command_exists("systemctl") {
        let _ = run_logged(paths, "systemctl", &["daemon-reload"], &[]);
    }
}

fn next_free_subid_start(existing: &str) -> u32 {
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

pub fn setup_ssh_keys(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    let mut keys_written = false;
    if !meta.ssh_authorized_keys.is_empty() {
        let target_home = if let Some((uid, gid, home)) =
            lookup_passwd_user(&paths.root_prefix, &meta.username)
        {
            Some((Some((uid, gid)), home))
        } else if paths.is_sandboxed() {
            Some((None, paths.root_path(&format!("/home/{}", meta.username))))
        } else {
            None
        };
        if let Some((ug, home)) = target_home {
            let ssh_dir = home.join(".ssh");
            let auth_keys = ssh_dir.join("authorized_keys");
            if let Err(e) = verify_no_symlinks_under(&home, &auth_keys) {
                paths.log(&format!("blocked unsafe SSH authorized_keys write: {e}"));
                return false;
            }
            let _ = fs::create_dir_all(&ssh_dir);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&ssh_dir, fs::Permissions::from_mode(0o700));
            }
            let body = meta
                .ssh_authorized_keys
                .iter()
                .filter(|k| !k.trim().is_empty())
                .map(|k| k.trim())
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
            if !body.trim().is_empty()
                && write_file_mode(&auth_keys, body.as_bytes(), 0o600).is_ok()
            {
                keys_written = true;
            }
            if let Some((uid, gid)) = ug {
                chown_recursive_if_root(&ssh_dir, uid, gid);
            }
        } else {
            paths.log(&format!(
                "deferring SSH authorized_keys & key-only lock: user `{}` not found in /etc/passwd yet",
                meta.username
            ));
            return false;
        }
    }

    if meta.enable_ssh_server && keys_written {
        // Use `10-*` lexical priority so GoForLinux beats `50-cloud-init.conf` and `50-redhat.conf`
        // under OpenSSH's first-match-wins semantics.
        let dropin = paths.root_path("/etc/ssh/sshd_config.d/10-goforlinux-keyonly.conf");
        let _ =
            fs::remove_file(paths.root_path("/etc/ssh/sshd_config.d/60-goforlinux-keyonly.conf"));
        let body = "# Managed by GoForLinux: SSH public keys pre-seeded; password login disabled.\n\
PubkeyAuthentication yes\n\
PasswordAuthentication no\n\
KbdInteractiveAuthentication no\n\
PermitRootLogin no\n";
        let _ = write_file_mode(&dropin, body.as_bytes(), 0o644);
        restorecon_paths(paths, &["/etc/ssh", "/home"]);
        if !paths.is_sandboxed() && !is_in_chroot() && command_exists("systemctl") {
            let _ = run_logged(
                paths,
                "systemctl",
                &["try-reload-or-restart", "ssh.service"],
                &[],
            ) || run_logged(
                paths,
                "systemctl",
                &["try-reload-or-restart", "sshd.service"],
                &[],
            );
        }
    } else if keys_written {
        restorecon_paths(paths, &["/home"]);
    }
    true
}

fn dconf_write(paths: &AgentPaths, allow_apt_install: bool, name: &str, content: &str) -> bool {
    if !paths.is_sandboxed() && !command_exists("dconf") {
        if allow_apt_install {
            let _ = apt_install(paths, &["dconf-cli"]);
        }
        if !command_exists("dconf") {
            return false;
        }
    }
    let profile = paths.root_path("/etc/dconf/profile/user");
    let existing = fs::read_to_string(&profile).unwrap_or_default();
    if existing.is_empty() {
        let _ = write_file_mode(&profile, b"user-db:user\nsystem-db:local\n", 0o644);
    } else if !existing.lines().any(|l| l.trim() == "system-db:local") {
        let next = format!("{}\nsystem-db:local\n", existing.trim_end());
        let _ = write_file_mode(&profile, next.as_bytes(), 0o644);
    }
    let db_file = paths.root_path(&format!("/etc/dconf/db/local.d/{name}"));
    if write_file_mode(&db_file, format!("{content}\n").as_bytes(), 0o644).is_err() {
        return false;
    }
    if !paths.is_sandboxed() && command_exists("dconf") {
        return run_logged(paths, "dconf", &["update"], &[]);
    }
    true
}

fn apply_windows_like_inner(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    allow_apt_install: bool,
) -> bool {
    if meta.is_atomic {
        if paths.root_path("/etc/dconf").is_dir()
            && !paths.root_path("/usr/bin/startplasma-wayland").is_file()
        {
            let _ = dconf_write(
                paths,
                false,
                "20-goforlinux-layout",
                "[org/gnome/desktop/wm/preferences]\nbutton-layout='appmenu:minimize,maximize,close'",
            );
        }
        return true;
    }
    match meta.family {
        DistroFamily::Ubuntu => dconf_write(
            paths,
            allow_apt_install,
            "20-goforlinux-layout",
            "[org/gnome/shell/extensions/dash-to-dock]\n\
dock-position='BOTTOM'\n\
extend-height=true\n\
dock-fixed=true\n\
click-action='minimize'\n\n\
[org/gnome/desktop/wm/preferences]\n\
button-layout='appmenu:minimize,maximize,close'",
        ),
        DistroFamily::Fedora => true, // KDE Plasma already uses bottom taskbar
    }
}

fn apply_windows_like(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    apply_windows_like_inner(paths, meta, true)
}

/// Offline-safe variant for `gfl-togo-early.service` (before `NetworkManager`): never runs
/// `apt-get install dconf-cli`; if `dconf` is missing, `gfl-firstboot` will complete it online.
pub(crate) fn apply_windows_like_offline(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    apply_windows_like_inner(paths, meta, false)
}

pub fn apply_autologin(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if meta.is_atomic || meta.family == DistroFamily::Fedora {
        let content = format!("[Autologin]\nUser={}\nSession=plasma\n", meta.username);
        let _ = write_file_mode(
            &paths.root_path("/etc/sddm.conf.d/50-goforlinux-autologin.conf"),
            content.as_bytes(),
            0o644,
        );
        if command_exists("plasmalogin")
            || paths
                .root_path("/usr/lib/systemd/system/plasmalogin.service")
                .exists()
            || paths.root_path("/etc/plasmalogin.conf.d").is_dir()
        {
            let _ = write_file_mode(
                &paths.root_path("/etc/plasmalogin.conf.d/50-goforlinux-autologin.conf"),
                content.as_bytes(),
                0o644,
            );
        }
        if meta.is_atomic
            && paths.root_path("/etc/gdm").is_dir()
            && !paths.root_path("/usr/bin/startplasma-wayland").is_file()
        {
            write_gdm_autologin(&paths.root_path("/etc/gdm/custom.conf"), &meta.username);
        }
        return true;
    }
    write_gdm_autologin(&paths.root_path("/etc/gdm3/custom.conf"), &meta.username);
    true
}

fn write_gdm_autologin(conf: &Path, username: &str) {
    let raw = fs::read_to_string(conf).unwrap_or_else(|_| "[daemon]\n".to_string());
    let mut out = Vec::new();
    let mut inserted = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("AutomaticLoginEnable=") || t.starts_with("AutomaticLogin=") {
            continue;
        }
        out.push(line.to_string());
        if t == "[daemon]" && !inserted {
            out.push("AutomaticLoginEnable=true".to_string());
            out.push(format!("AutomaticLogin={username}"));
            inserted = true;
        }
    }
    if !inserted {
        out.push("[daemon]".to_string());
        out.push("AutomaticLoginEnable=true".to_string());
        out.push(format!("AutomaticLogin={username}"));
    }
    let _ = write_file_mode(conf, (out.join("\n") + "\n").as_bytes(), 0o644);
}

fn apply_wifi_regdom(paths: &AgentPaths, meta: &TargetPlanMeta) {
    if paths.is_sandboxed() || !command_exists("iw") {
        return;
    }
    let cc = match meta.region {
        RegionProfile::Cn => Some("CN".to_string()),
        RegionProfile::Jp => Some("JP".to_string()),
        RegionProfile::Kr => Some("KR".to_string()),
        RegionProfile::Global => {
            let base = meta.locale.split(['.', '@']).next().unwrap_or("");
            base.split_once('_')
                .map(|(_, terr)| terr.to_ascii_uppercase())
                .filter(|t| t.len() == 2 && t.bytes().all(|b| b.is_ascii_uppercase()) && t != "00")
        }
    };
    if let Some(code) = cc {
        paths.log(&format!("setting Wi-Fi regulatory domain hint: {code}"));
        let _ = run_logged(paths, "iw", &["reg", "set", &code], &[]);
    }
}

fn offline_stage(paths: &AgentPaths, meta: &TargetPlanMeta, secrets: &TargetPlanSecrets) {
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
        if meta.family == DistroFamily::Ubuntu && !meta.is_atomic && !paths.is_sandboxed() {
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
            setup_ssh_server(paths, meta)
        });
    }
    if meta.windows_like_desktop {
        run_step(
            paths,
            "windows-like",
            "Applying a familiar Windows-like layout",
            || apply_windows_like(paths, meta),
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

fn apt_install(paths: &AgentPaths, pkgs: &[&str]) -> bool {
    if pkgs.is_empty() {
        return true;
    }
    let mut args = vec![
        "install",
        "-y",
        "-o",
        "Dpkg::Options::=--force-confdef",
        "-o",
        "Dpkg::Options::=--force-confold",
    ];
    args.extend_from_slice(pkgs);
    run_logged(
        paths,
        "apt-get",
        &args,
        &[("DEBIAN_FRONTEND", "noninteractive")],
    )
}

fn apt_install_each(paths: &AgentPaths, pkgs: &[&str]) -> bool {
    let mut ok = true;
    for &p in pkgs {
        if !apt_install(paths, &[p]) {
            paths.log(&format!("APT package unavailable or failed: {p}"));
            ok = false;
        }
    }
    ok
}

fn apt_update_ok(paths: &AgentPaths) -> bool {
    let Some(out) = run_logged_capture(
        paths,
        "apt-get",
        &["update"],
        &[
            ("DEBIAN_FRONTEND", "noninteractive"),
            ("LC_ALL", "C"),
            ("LANG", "C"),
        ],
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

fn apt_write_sources(paths: &AgentPaths, mirror: &str, suite: &str) {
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

fn dnf_run(paths: &AgentPaths, args: &[&str]) -> bool {
    let mut full = vec!["-y"];
    full.extend_from_slice(args);
    run_logged(paths, "dnf", &full, &[])
}

fn dnf_install_each(paths: &AgentPaths, pkgs: &[&str]) -> bool {
    let mut ok = true;
    for &p in pkgs {
        if !dnf_run(paths, &["install", p]) {
            paths.log(&format!("DNF package unavailable or failed: {p}"));
            ok = false;
        }
    }
    ok
}

fn dnf_conf_set(paths: &AgentPaths, key: &str, value: &str) {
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

fn format_baseurls(suffix: &str, mirrors: &[String]) -> String {
    mirrors
        .iter()
        .map(|m| format!("{}/{suffix}", m.trim_end_matches('/')))
        .collect::<Vec<_>>()
        .join(" ")
}

fn setup_mirrors(paths: &AgentPaths, meta: &TargetPlanMeta, secrets: &TargetPlanSecrets) -> bool {
    if meta.is_atomic {
        let proxy_url = secrets
            .proxy_https
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(secrets.proxy_http.as_deref().filter(|s| !s.is_empty()));
        if let Some(pu) = proxy_url
            && !pu.contains('@')
        {
            let http = secrets.proxy_http.as_deref().unwrap_or(pu);
            let no_proxy = if secrets.no_proxy.is_empty() {
                "localhost,127.0.0.1,::1"
            } else {
                &secrets.no_proxy
            };
            let body = format!(
                "# Managed by GoForLinux\nHTTPS_PROXY={pu}\nhttps_proxy={pu}\nHTTP_PROXY={http}\nhttp_proxy={http}\nNO_PROXY={no_proxy}\nno_proxy={no_proxy}\n"
            );
            let _ = write_file_mode(
                &paths.root_path("/etc/environment.d/95-goforlinux-proxy.conf"),
                body.as_bytes(),
                0o644,
            );
        }
        return true;
    }

    match meta.family {
        DistroFamily::Ubuntu => {
            let _ = write_file_mode(
                &paths.root_path("/etc/apt/apt.conf.d/80goforlinux"),
                b"// GoForLinux: never hang on a slow or dead mirror.\nAcquire::Retries \"3\";\nAcquire::http::Timeout \"20\";\nAcquire::https::Timeout \"20\";\nAcquire::http::Pipeline-Depth \"0\";\n",
                0o644,
            );
            if secrets.proxy_http.is_some() || secrets.proxy_https.is_some() {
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
                let _ = write_file_mode(
                    &paths.root_path("/etc/apt/apt.conf.d/95goforlinux-proxy"),
                    pbody.as_bytes(),
                    0o600,
                );
            }
            let sources = paths.root_path("/etc/apt/sources.list.d/ubuntu.sources");
            // Store backup outside `/etc/apt/sources.list.d/` so APT never emits
            // "Ignoring file 'ubuntu.sources.gfl-orig' ... invalid filename extension" warnings.
            let legacy_orig = paths.root_path("/etc/apt/sources.list.d/ubuntu.sources.gfl-orig");
            let orig = paths.state_dir.join("ubuntu.sources.gfl-orig");
            if sources.is_file() && !orig.exists() {
                let _ = fs::create_dir_all(&paths.state_dir);
                let _ = fs::copy(&sources, &orig);
            }
            if legacy_orig.is_file() {
                if !orig.exists() {
                    let _ = fs::create_dir_all(&paths.state_dir);
                    let _ = fs::copy(&legacy_orig, &orig);
                }
                let _ = fs::remove_file(&legacy_orig);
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
                if apt_update_ok(paths) {
                    paths.log(&format!("APT mirror selected: {m}"));
                    let _ = run_logged(
                        paths,
                        "apt-get",
                        &[
                            "-f",
                            "install",
                            "-y",
                            "-o",
                            "Dpkg::Options::=--force-confdef",
                            "-o",
                            "Dpkg::Options::=--force-confold",
                        ],
                        &[("DEBIAN_FRONTEND", "noninteractive")],
                    );
                    if !command_exists("curl") {
                        let _ = apt_install(paths, &["curl"]);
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
        DistroFamily::Fedora => {
            dnf_conf_set(paths, "max_parallel_downloads", "10");
            dnf_conf_set(paths, "timeout", "20");
            dnf_conf_set(paths, "minrate", "30k");
            let proxy_url = secrets
                .proxy_https
                .as_deref()
                .filter(|s| !s.is_empty())
                .or(secrets.proxy_http.as_deref().filter(|s| !s.is_empty()));
            if let Some(pu) = proxy_url {
                if pu.contains('@') {
                    let dropin =
                        paths.root_path("/etc/dnf/libdnf5.conf.d/95-goforlinux-proxy.conf");
                    let _ =
                        write_file_mode(&dropin, format!("[main]\nproxy={pu}\n").as_bytes(), 0o600);
                } else {
                    dnf_conf_set(paths, "proxy", pu);
                }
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
                if dnf_run(paths, &["makecache"]) {
                    return true;
                }
                paths.log(&format!("dnf makecache attempt {attempt}/2 failed"));
            }
            if override_path.exists() {
                paths.log("pinned Fedora mirrors failed; falling back to MirrorManager");
                let _ = fs::remove_file(&override_path);
                return dnf_run(paths, &["makecache"]);
            }
            false
        }
    }
}

/// Validate `rpmkeys --define '_pkgverify_level signature' --checksig` stdout strictly:
/// every checked RPM must report valid GPG signatures (`signatures OK` or `pgp` + `OK`) and
/// NEVER merely `digests OK` (which passes on unsigned RPMs when `_pkgverify_level` is not enforced!).
fn rpmkeys_output_has_valid_signatures(stdout: &str, expected_count: usize) -> bool {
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
pub fn ensure_rpmfusion(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
) -> bool {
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
        if !download_verified_file(paths, &free_url, &free_rpm, None, secrets)
            || !download_verified_file(paths, &nonfree_url, &nonfree_rpm, None, secrets)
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
            let _ = dnf_run(paths, &["makecache"]);
            installed = true;
            break;
        }
    }
    let _ = fs::remove_dir_all(&tmpdir);
    installed
}

fn setup_language_support(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if meta.is_atomic || paths.is_sandboxed() {
        return true;
    }
    let loc = meta.locale.split('.').next().unwrap_or("en_US");
    let short_raw = loc.split('_').next().unwrap_or("en");
    if short_raw == "en" {
        return true;
    }
    match meta.family {
        DistroFamily::Ubuntu => {
            let short = match loc {
                "zh_CN" | "zh_SG" => "zh-hans",
                "zh_TW" | "zh_HK" => "zh-hant",
                _ => short_raw,
            };
            if !apt_install(paths, &[&format!("language-pack-{short}")]) {
                return false;
            }
            let _ = apt_install_each(paths, &[&format!("language-pack-gnome-{short}")]);
            if command_exists("check-language-support")
                && let Ok(out) = Command::new("check-language-support")
                    .args(["-l", loc])
                    .output()
                && out.status.success()
            {
                let txt = String::from_utf8_lossy(&out.stdout);
                let extra: Vec<&str> = txt.split_whitespace().collect();
                let _ = apt_install_each(paths, &extra);
            }
            true
        }
        DistroFamily::Fedora => {
            dnf_run(paths, &["install", &format!("langpacks-{loc}")])
                || dnf_run(paths, &["install", &format!("langpacks-{short_raw}")])
        }
    }
}

/// Returns `true` when an Atomic KDE system (such as Bazzite KDE 45+, which removed native
/// `fcitx5` RPMs in favor of the official Flathub `org.fcitx.Fcitx5` Flatpak + addons) needs
/// Flatpak-backed Fcitx5 configured for `meta.ime_preset`.
fn atomic_needs_flatpak_fcitx5(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if !meta.is_atomic || meta.ime_preset == ImePreset::None {
        return false;
    }
    let has_native_fcitx5 = (!paths.is_sandboxed() && command_exists("fcitx5"))
        || paths
            .root_path("/usr/share/applications/org.fcitx.Fcitx5.desktop")
            .is_file();
    if has_native_fcitx5 {
        return false;
    }
    meta.distro_id.contains("kde")
        || meta.distro_id.contains("bazzite")
        || paths
            .root_path("/usr/share/wayland-sessions/plasma.desktop")
            .is_file()
}

fn atomic_ime_flatpak_ids(paths: &AgentPaths, meta: &TargetPlanMeta) -> Vec<String> {
    if !atomic_needs_flatpak_fcitx5(paths, meta) {
        return Vec::new();
    }
    gfl_schema::atomic_ime_flatpak_ids(meta.ime_preset)
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

fn effective_flatpak_ids(paths: &AgentPaths, meta: &TargetPlanMeta) -> Vec<String> {
    let mut ids = meta.flatpak_ids.clone();
    for extra in atomic_ime_flatpak_ids(paths, meta) {
        if !ids.iter().any(|x| x == &extra) {
            ids.push(extra);
        }
    }
    ids
}

fn setup_ime(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if meta.ime_preset == ImePreset::None {
        return true;
    }
    if meta.is_atomic {
        let (im, ibus_engine) = match meta.ime_preset {
            ImePreset::Pinyin => ("pinyin", "libpinyin"),
            ImePreset::Mozc => ("mozc", "mozc-jp"),
            ImePreset::Hangul => ("hangul", "hangul"),
            ImePreset::None => return true,
        };
        if (!paths.is_sandboxed() && command_exists("fcitx5"))
            || paths
                .root_path("/usr/share/applications/org.fcitx.Fcitx5.desktop")
                .is_file()
        {
            write_fcitx5_kwin_profile(
                paths,
                meta,
                im,
                "/usr/share/applications/org.fcitx.Fcitx5.desktop",
                false,
            );
            return true;
        }
        if atomic_needs_flatpak_fcitx5(paths, meta) {
            // Bazzite KDE 45+ ships without native fcitx5 and officially prescribes the
            // Flathub `org.fcitx.Fcitx5` Flatpak + addon (installed in `flatpak_online_stage`).
            write_fcitx5_kwin_profile(
                paths,
                meta,
                im,
                "/var/lib/flatpak/exports/share/applications/org.fcitx.Fcitx5.desktop",
                true,
            );
            return true;
        }
        let mut xkb = meta.keyboard_layout.clone();
        if let Some(ref v) = meta.keyboard_variant
            && !v.is_empty()
        {
            xkb = format!("{xkb}+{v}");
        }
        let _ = dconf_write(
            paths,
            false,
            "30-goforlinux-ime",
            &format!(
                "[org/gnome/desktop/input-sources]\nsources=[('xkb', '{xkb}'), ('ibus', '{ibus_engine}')]"
            ),
        );
        return true;
    }

    match meta.family {
        DistroFamily::Ubuntu => {
            let (pkg, engine) = match meta.ime_preset {
                ImePreset::Pinyin => ("ibus-libpinyin", "libpinyin"),
                ImePreset::Mozc => ("ibus-mozc", "mozc-jp"),
                ImePreset::Hangul => ("ibus-hangul", "hangul"),
                ImePreset::None => return true,
            };
            if !paths.is_sandboxed() && !apt_install(paths, &["ibus", pkg]) {
                return false;
            }
            let mut xkb = meta.keyboard_layout.clone();
            if let Some(ref v) = meta.keyboard_variant
                && !v.is_empty()
            {
                xkb = format!("{xkb}+{v}");
            }
            dconf_write(
                paths,
                true,
                "10-goforlinux-input",
                &format!(
                    "[org/gnome/desktop/input-sources]\nsources=[('xkb', '{xkb}'), ('ibus', '{engine}')]"
                ),
            )
        }
        DistroFamily::Fedora => {
            let (engine_pkg, im) = match meta.ime_preset {
                ImePreset::Pinyin => ("fcitx5-chinese-addons", "pinyin"),
                ImePreset::Mozc => ("fcitx5-mozc", "mozc"),
                ImePreset::Hangul => ("fcitx5-hangul", "hangul"),
                ImePreset::None => return true,
            };
            if !paths.is_sandboxed() {
                if !dnf_run(
                    paths,
                    &[
                        "install",
                        "fcitx5",
                        "fcitx5-autostart",
                        "fcitx5-configtool",
                        "kcm-fcitx5",
                        "fcitx5-qt",
                        "fcitx5-gtk",
                        engine_pkg,
                    ],
                ) {
                    return false;
                }
                // Keep all installed KDE Frameworks 6 libraries (`kf6-kcoreaddons`, `kf6-kio-*`,
                // etc.) on a matching minor release whenever `kcm-fcitx5` / `fcitx5-qt` pulls
                // newer Qt6/Plasma/KF6 packages from Fedora `updates`, preventing
                // `libKF6KIOWidgets.so.6: undefined symbol` crashes in `plasma-login-greeter`
                // and `plasmashell`.
                let _ = dnf_run(paths, &["upgrade", "kf6-*"]);
            }
            write_fcitx5_kwin_profile(
                paths,
                meta,
                im,
                "/usr/share/applications/org.fcitx.Fcitx5.desktop",
                false,
            );
            true
        }
    }
}

fn write_fcitx5_kwin_profile(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    im: &str,
    desktop_path: &str,
    also_flatpak_config: bool,
) {
    let kwinrc = paths.root_path("/etc/xdg/kwinrc");
    let existing = fs::read_to_string(&kwinrc).unwrap_or_default();
    let im_line = format!("InputMethod[$e]={desktop_path}");
    let next = if existing.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with("InputMethod[$e]=") || t.starts_with("InputMethod=")
    }) {
        let mut out = Vec::new();
        for l in existing.lines() {
            let t = l.trim_start();
            if t.starts_with("InputMethod[$e]=") || t.starts_with("InputMethod=") {
                out.push(im_line.as_str());
            } else {
                out.push(l);
            }
        }
        format!("{}\n", out.join("\n"))
    } else if existing.trim().is_empty() {
        format!("[Wayland]\n{im_line}\n")
    } else {
        format!("{}\n[Wayland]\n{im_line}\n", existing.trim_end())
    };
    let _ = write_file_mode(&kwinrc, next.as_bytes(), 0o644);
    let mut layout = meta.keyboard_layout.clone();
    if let Some(ref v) = meta.keyboard_variant
        && !v.is_empty()
    {
        layout = format!("{layout}-{v}");
    }
    let profile = format!(
        "[Groups/0]\nName=Default\nDefault Layout={layout}\nDefaultIM={im}\n\n\
[Groups/0/Items/0]\nName=keyboard-{layout}\nLayout=\n\n\
[Groups/0/Items/1]\nName={im}\nLayout=\n\n\
[GroupOrder]\n0=Default"
    );
    let _ = write_user_file(paths, &meta.username, ".config/fcitx5/profile", &profile);
    if also_flatpak_config {
        let _ = write_user_file(
            paths,
            &meta.username,
            ".var/app/org.fcitx.Fcitx5/config/fcitx5/profile",
            &profile,
        );
    }
}

fn setup_cjk_fonts(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if meta.is_atomic || paths.is_sandboxed() {
        return true;
    }
    match meta.family {
        DistroFamily::Ubuntu => apt_install(paths, &["fonts-noto-cjk"]),
        DistroFamily::Fedora => dnf_run(
            paths,
            &[
                "install",
                "google-noto-sans-cjk-fonts",
                "google-noto-serif-cjk-fonts",
            ],
        ),
    }
}

fn setup_codecs(paths: &AgentPaths, meta: &TargetPlanMeta, secrets: &TargetPlanSecrets) -> bool {
    if meta.is_atomic || paths.is_sandboxed() {
        return true;
    }
    let pci = Path::new("/sys/bus/pci/devices");
    match meta.family {
        DistroFamily::Ubuntu => {
            if !apt_install(paths, &["ubuntu-restricted-addons"]) {
                return false;
            }
            let _ = apt_install_each(paths, &["libavcodec-extra", "gstreamer1.0-vaapi"]);
            true
        }
        DistroFamily::Fedora => {
            if !ensure_rpmfusion(paths, meta, secrets) {
                return false;
            }
            if !dnf_run(paths, &["swap", "ffmpeg-free", "ffmpeg", "--allowerasing"]) {
                return false;
            }
            let _ = dnf_run(
                paths,
                &[
                    "group",
                    "install",
                    "--with-optional",
                    "multimedia",
                    "--setopt=install_weak_deps=False",
                    "--exclude=PackageKit-gstreamer-plugin",
                ],
            );
            if has_pci_vendor(pci, "0x1002") {
                let _ = dnf_run(
                    paths,
                    &[
                        "swap",
                        "mesa-va-drivers",
                        "mesa-va-drivers-freeworld",
                        "--allowerasing",
                    ],
                );
                let _ = dnf_run(
                    paths,
                    &[
                        "swap",
                        "mesa-vdpau-drivers",
                        "mesa-vdpau-drivers-freeworld",
                        "--allowerasing",
                    ],
                );
            }
            if has_pci_vendor(pci, "0x8086") {
                let _ = dnf_run(paths, &["install", "intel-media-driver"]);
            }
            true
        }
    }
}

fn setup_gpu_drivers(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
) -> bool {
    if meta.is_atomic || paths.is_sandboxed() {
        return true;
    }
    // Pure sysfs PCI vendor check (0x10de = NVIDIA): zero `lspci | grep -q` SIGPIPE bug!
    if !has_pci_vendor(Path::new("/sys/bus/pci/devices"), "0x10de") {
        paths.log("no NVIDIA GPU detected; open-source drivers already active");
        return true;
    }
    match meta.family {
        DistroFamily::Ubuntu => {
            if !command_exists("ubuntu-drivers") && !apt_install(paths, &["ubuntu-drivers-common"])
            {
                return false;
            }
            if !run_logged(
                paths,
                "ubuntu-drivers",
                &["install"],
                &[("DEBIAN_FRONTEND", "noninteractive")],
            ) {
                return false;
            }
            if command_exists("systemctl") {
                for unit in [
                    "nvidia-suspend.service",
                    "nvidia-hibernate.service",
                    "nvidia-resume.service",
                ] {
                    if Path::new(&format!("/lib/systemd/system/{unit}")).exists()
                        || Path::new(&format!("/usr/lib/systemd/system/{unit}")).exists()
                    {
                        let _ = run_logged(paths, "systemctl", &["enable", unit], &[]);
                    }
                }
            }
            true
        }
        DistroFamily::Fedora => match detect_secure_boot(Path::new("/sys/firmware/efi")) {
            SecureBootState::Unknown => {
                paths.log("Secure Boot state undetectable in chroot; deferring NVIDIA check to first boot");
                false
            }
            SecureBootState::Disabled | SecureBootState::LegacyBios => {
                if !ensure_rpmfusion(paths, meta, secrets) {
                    return false;
                }
                if !dnf_run(
                    paths,
                    &["install", "akmod-nvidia", "xorg-x11-drv-nvidia-cuda"],
                ) {
                    return false;
                }
                let _ = fs::remove_file(paths.state_dir.join("nvidia-mok-pending"));
                if !is_in_chroot() && command_exists("akmods") {
                    let _ = run_logged(paths, "akmods", &["--force"], &[]);
                }
                true
            }
            SecureBootState::Enabled => {
                if !command_exists("nvidia-smi") {
                    let _ = fs::create_dir_all(&paths.state_dir);
                    let _ = fs::write(paths.state_dir.join("nvidia-mok-pending"), b"");
                }
                let guide = paths.root_path("/usr/share/goforlinux/NVIDIA-SECURE-BOOT.txt");
                let _ = write_file_mode(
                    &guide,
                    b"GoForLinux detected an NVIDIA GPU with UEFI Secure Boot enabled.\nRun `gfl-setup-nvidia-mok` (or click the Desktop shortcut) to enroll your local MOK key and activate akmod-nvidia.\n",
                    0o644,
                );
                let desktop_entry = "[Desktop Entry]\n\
Type=Application\n\
Name=Setup NVIDIA Driver (Secure Boot Guide)\n\
Name[zh_CN]=一键配置 NVIDIA 独显驱动 (Secure Boot MOK 向导)\n\
Comment=Interactive MOK enrollment wizard for installing NVIDIA drivers on Fedora with Secure Boot\n\
Comment[zh_CN]=在不关闭主板 Secure Boot 的前提下引导注册 MOK 密钥并安装 NVIDIA 独显驱动\n\
Exec=/usr/local/bin/gfl-setup-nvidia-mok\n\
Icon=dialog-information\n\
Terminal=true\n\
Categories=System;Settings;\n";
                let _ = write_file_mode(
                    &paths.root_path("/usr/share/applications/goforlinux-nvidia-sb.desktop"),
                    desktop_entry.as_bytes(),
                    0o644,
                );
                if let Some((uid, gid, home)) =
                    lookup_passwd_user(&paths.root_prefix, &meta.username)
                    && fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir())
                {
                    let dd = resolve_user_desktop_dir(&home);
                    let dst = dd.join("goforlinux-nvidia-sb.desktop");
                    if verify_no_symlinks_under(&home, &dst).is_ok() {
                        let created_dd = !dd.exists();
                        let _ = fs::create_dir_all(&dd);
                        if created_dd {
                            chown_recursive_if_root(&dd, uid, gid);
                        }
                        let _ = write_file_mode(&dst, desktop_entry.as_bytes(), 0o755);
                        chown_recursive_if_root(&dst, uid, gid);
                    }
                }
                paths.log("NVIDIA + Secure Boot ON: wrote MOK wizard launcher & guide");
                true
            }
        },
    }
}

fn enable_i386_ubuntu(paths: &AgentPaths) -> bool {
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
    if apt_update_ok(paths) {
        paths.mark_done("i386-apt-lists");
        true
    } else {
        false
    }
}

fn setup_gaming(paths: &AgentPaths, meta: &TargetPlanMeta, secrets: &TargetPlanSecrets) -> bool {
    if meta.is_atomic || paths.is_sandboxed() {
        sync_gamemode_group(paths, meta);
        return true;
    }
    match meta.family {
        DistroFamily::Ubuntu => {
            if !enable_i386_ubuntu(paths) {
                return false;
            }
            if !apt_install(
                paths,
                &[
                    "gamemode",
                    "mesa-vulkan-drivers",
                    "mesa-vulkan-drivers:i386",
                    "libvulkan1:i386",
                ],
            ) {
                return false;
            }
            let _ = apt_install_each(paths, &["mangohud", "steam-devices"]);
            sync_gamemode_group(paths, meta);
            true
        }
        DistroFamily::Fedora => {
            // Sync 64-bit Vulkan packages before installing their `.i686` multilib siblings so
            // DNF5 never triggers RPM multilib file conflicts (e.g. `vulkan-loader.i686` from
            // `updates` colliding with an older `vulkan-loader.x86_64` baked into the Live ISO).
            let _ = dnf_run(
                paths,
                &[
                    "upgrade",
                    "vulkan-loader.x86_64",
                    "mesa-vulkan-drivers.x86_64",
                ],
            );
            if !dnf_run(
                paths,
                &[
                    "install",
                    "gamemode",
                    "mangohud",
                    "vulkan-loader.x86_64",
                    "vulkan-loader.i686",
                    "mesa-vulkan-drivers.x86_64",
                    "mesa-vulkan-drivers.i686",
                ],
            ) {
                return false;
            }
            let _ = ensure_rpmfusion(paths, meta, secrets);
            let _ = dnf_install_each(paths, &["steam-devices"]);
            sync_gamemode_group(paths, meta);
            true
        }
    }
}

fn setup_dev_toolchain(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if meta.is_atomic || paths.is_sandboxed() {
        return true;
    }
    match meta.family {
        DistroFamily::Ubuntu => {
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
            ) {
                return false;
            }
            let _ = apt_install_each(paths, &["ripgrep", "tmux", "fonts-jetbrains-mono"]);
            true
        }
        DistroFamily::Fedora => {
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
            ) {
                return false;
            }
            let _ = dnf_install_each(paths, &["ripgrep", "tmux", "jetbrains-mono-fonts"]);
            true
        }
    }
}

fn setup_container_runtime(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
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
    if meta.is_atomic {
        if meta.container_runtime == ContainerRuntime::Docker {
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
        return true;
    }

    match (meta.family, meta.container_runtime) {
        (_, ContainerRuntime::None) => true,
        (DistroFamily::Ubuntu, ContainerRuntime::PodmanRootless) => {
            if !apt_install(paths, &["podman", "uidmap"]) {
                return false;
            }
            let _ = apt_install_each(paths, &["slirp4netns", "passt", "podman-compose"]);
            true
        }
        (DistroFamily::Ubuntu, ContainerRuntime::Docker) => {
            if !apt_install(paths, &["docker.io"]) {
                return false;
            }
            let _ = apt_install_each(
                paths,
                &["docker-compose-v2", "docker-compose", "docker-buildx"],
            );
            if command_exists("systemctl") {
                let _ = enable_unit("docker.service");
            }
            true
        }
        (DistroFamily::Fedora, ContainerRuntime::PodmanRootless) => {
            if !dnf_run(paths, &["install", "podman", "shadow-utils"]) {
                return false;
            }
            let _ = dnf_install_each(paths, &["passt", "slirp4netns", "podman-compose"]);
            true
        }
        (DistroFamily::Fedora, ContainerRuntime::Docker) => {
            // Require `moby-engine` (which provides `dockerd` + `docker.service`); never fall back
            // to daemon-less `docker-cli` and falsely claim Docker setup succeeded.
            if !dnf_run(paths, &["install", "moby-engine"]) {
                return false;
            }
            let _ = dnf_install_each(paths, &["docker-compose"]);
            if command_exists("systemctl") {
                let _ = enable_unit("docker.service");
            }
            true
        }
    }
}

fn sshd_is_installed(paths: &AgentPaths) -> bool {
    paths.root_path("/usr/sbin/sshd").is_file() || paths.root_path("/usr/bin/sshd").is_file()
}

fn setup_ssh_server(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    let enable_unit = |unit: &str| {
        if is_in_chroot() {
            run_logged(paths, "systemctl", &["enable", unit], &[])
        } else {
            run_logged(paths, "systemctl", &["enable", "--now", unit], &[])
        }
    };
    if meta.is_atomic {
        if command_exists("systemctl") {
            let _ = enable_unit("sshd.service");
        }
        return true;
    }
    match meta.family {
        DistroFamily::Ubuntu => {
            if !sshd_is_installed(paths) && !apt_install(paths, &["openssh-server"]) {
                return false;
            }
            if command_exists("systemctl") {
                let _ = enable_unit("ssh.service") || enable_unit("sshd.service");
            }
            true
        }
        DistroFamily::Fedora => {
            if !sshd_is_installed(paths) && !dnf_run(paths, &["install", "openssh-server"]) {
                return false;
            }
            if command_exists("systemctl") {
                let _ = enable_unit("sshd.service");
            }
            true
        }
    }
}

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

/// Strict 64-hex SHA-256 pin validator required before sideloading any direct package from an
/// untrusted removable `GFLCACHE/direct/` partition (prevents evil-maid `.deb`/`.rpm` injection).
fn valid_sha256_pin(sha: Option<&str>) -> Option<&str> {
    let s = sha?.trim();
    if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(s)
    } else {
        None
    }
}

fn create_private_cache_dir(prefix: &str) -> io::Result<PathBuf> {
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
fn rpm_missing_deps_are_benign_font_meta(stderr: &str) -> bool {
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
fn install_offline_rpm(paths: &AgentPaths, dst_s: &str) -> bool {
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

fn try_offline_direct_only(paths: &AgentPaths, meta: &TargetPlanMeta, cache_dir: &Path) {
    if meta.is_atomic || meta.direct_packages.is_empty() || paths.is_sandboxed() {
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
    secrets: &TargetPlanSecrets,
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
    if !download_verified_file(paths, spec.key_url, &tmp_key, None, secrets) {
        let _ = fs::remove_dir_all(&key_dir);
        paths.log(&format!(
            "failed to fetch official GPG signing key for {app_id} from {}",
            spec.key_url
        ));
        return Some(false);
    }

    let ok = match meta.family {
        DistroFamily::Ubuntu => {
            if !command_exists("gpg") {
                let _ = apt_install(paths, &["gpg"]);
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
                let sources = format!(
                    "Types: deb\nURIs: {}\nSuites: {}\nComponents: {}\nArchitectures: amd64\nSigned-By: {}\n",
                    spec.apt_uri, spec.apt_suite, spec.apt_component, spec.apt_keyring
                );
                let _ = write_file_mode(
                    &paths.root_path(spec.apt_sources_file),
                    sources.as_bytes(),
                    0o644,
                );
                apt_update_ok(paths) && apt_install(paths, &[spec.apt_pkg])
            } else {
                false
            }
        }
        DistroFamily::Fedora => {
            let import_ok = command_exists("rpmkeys")
                && run_logged(
                    paths,
                    "rpmkeys",
                    &["--import", &tmp_key.to_string_lossy()],
                    &[],
                );
            if import_ok {
                let repo = format!(
                    "[{}]\nname={}\nbaseurl={}\nenabled=1\ngpgcheck=1\ngpgkey={}\n",
                    spec.dnf_repo_id, spec.dnf_repo_name, spec.dnf_baseurl, spec.key_url
                );
                let _ =
                    write_file_mode(&paths.root_path(spec.dnf_repo_file), repo.as_bytes(), 0o644);
                dnf_run(paths, &["install", spec.dnf_pkg])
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

fn setup_native_apps(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
    cache_dir: Option<&Path>,
) -> bool {
    if meta.is_atomic || paths.is_sandboxed() {
        return true;
    }
    let mut ok = true;
    match meta.family {
        DistroFamily::Ubuntu => {
            if !meta.apt_packages.is_empty() {
                if meta.apt_packages.iter().any(|p| p.starts_with("steam")) {
                    let _ = enable_i386_ubuntu(paths);
                    preseed_steam_eula();
                }
                let refs: Vec<&str> = meta.apt_packages.iter().map(String::as_str).collect();
                if !apt_install_each(paths, &refs) {
                    ok = false;
                }
            }
        }
        DistroFamily::Fedora => {
            if meta.needs_rpmfusion && !ensure_rpmfusion(paths, meta, secrets) {
                ok = false;
            }
            if !meta.dnf_packages.is_empty() {
                let refs: Vec<&str> = meta.dnf_packages.iter().map(String::as_str).collect();
                if !dnf_install_each(paths, &refs) {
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
                                    apt_install(paths, &[&dst_s])
                                        || run_logged(paths, "dpkg", &["-i", &dst_s], &[])
                                }
                                "rpm" => {
                                    install_offline_rpm(paths, &dst_s)
                                        || dnf_run(paths, &["install", &dst_s])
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
                && let Some(repo_ok) = install_official_gpg_repo_app(paths, meta, &pkg.id, secrets)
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
                if download_verified_file(paths, &pkg.url, &dst, pkg.sha256.as_deref(), secrets) {
                    installed = match pkg.ext.as_str() {
                        "deb" => apt_install(paths, &[&dst_s]),
                        "rpm" => dnf_run(paths, &["install", &dst_s]),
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

fn setup_flatpak_base(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    if meta.is_atomic {
        return command_exists("flatpak");
    }
    match meta.family {
        DistroFamily::Ubuntu => {
            if !apt_install(paths, &["flatpak"]) {
                return false;
            }
            let _ = apt_install_each(paths, &["gnome-software-plugin-flatpak", "libnotify-bin"]);
            true
        }
        DistroFamily::Fedora => {
            if !command_exists("flatpak") && !dnf_run(paths, &["install", "flatpak"]) {
                return false;
            }
            let _ = dnf_install_each(paths, &["libnotify"]);
            true
        }
    }
}

fn native_stage(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
    cache_dir: Option<&Path>,
) -> bool {
    if paths.is_done("native") {
        paths.log("native stage already complete");
        return true;
    }
    paths.progress("Selecting the fastest package mirror");
    if !setup_mirrors(paths, meta, secrets) {
        paths.record_failure("step:mirrors");
        paths.log("no package mirror reachable; deferring online steps");
        return false;
    }
    paths.clear_failure("step:mirrors");

    let mut ok = true;
    // Self-heal Fedora To-Go golden images built with `--setopt=install_weak_deps=False` that
    // omitted `systemd-pam` (`/usr/lib64/security/pam_systemd.so`, required for Wayland logind sessions).
    if meta.family == DistroFamily::Fedora
        && !meta.is_atomic
        && !paths.is_sandboxed()
        && !Path::new("/usr/lib64/security/pam_systemd.so").is_file()
    {
        ok &= run_step(
            paths,
            "fedora-systemd-pam",
            "Restoring systemd-pam Wayland session support",
            || dnf_run(paths, &["install", "systemd-pam"]),
        );
    }
    // Enable OpenSSH server FIRST when requested so remote access & live diagnostics work
    // immediately while heavier language/codec/gaming/dev packages finish installing.
    if meta.enable_ssh_server {
        ok &= run_step(paths, "ssh-server", "Enabling OpenSSH server", || {
            setup_ssh_server(paths, meta)
        });
    }
    ok &= run_step(paths, "language", "Installing language support", || {
        setup_language_support(paths, meta)
    });
    if meta.ime_preset != ImePreset::None {
        ok &= run_step(paths, "ime", "Installing your input method", || {
            setup_ime(paths, meta)
        });
    }
    if meta.cjk_font_tuning {
        ok &= run_step(paths, "cjk-fonts", "Installing CJK fonts", || {
            setup_cjk_fonts(paths, meta)
        });
    }
    if meta.multimedia_codecs {
        ok &= run_step(paths, "codecs", "Installing multimedia codecs", || {
            setup_codecs(paths, meta, secrets)
        });
    }
    if meta.auto_gpu_driver {
        ok &= run_step(paths, "gpu", "Checking graphics drivers", || {
            setup_gpu_drivers(paths, meta, secrets)
        });
    }
    if meta.gaming_ready {
        ok &= run_step(paths, "gaming", "Setting up gaming tools", || {
            setup_gaming(paths, meta, secrets)
        });
    }
    if meta.dev_toolchain {
        ok &= run_step(
            paths,
            "dev-toolchain",
            "Installing developer toolchain",
            || setup_dev_toolchain(paths, meta),
        );
    }
    if meta.container_runtime != ContainerRuntime::None {
        ok &= run_step(
            paths,
            "container-runtime",
            "Installing container runtime",
            || setup_container_runtime(paths, meta, secrets),
        );
    }
    ok &= run_step(paths, "native-apps", "Installing your apps", || {
        setup_native_apps(paths, meta, secrets, cache_dir)
    });
    if !effective_flatpak_ids(paths, meta).is_empty() {
        ok &= run_step(paths, "flatpak-base", "Preparing Flatpak", || {
            setup_flatpak_base(paths, meta)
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

fn flatpak_installed(app_id: &str) -> bool {
    Command::new("flatpak")
        .args(["info", "--system", app_id])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn all_flatpaks_installed(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    let ids = effective_flatpak_ids(paths, meta);
    if ids.is_empty() {
        return true;
    }
    if !command_exists("flatpak") {
        return false;
    }
    ids.iter().all(|id| flatpak_installed(id))
}

fn ensure_flathub_flatpakrepo(paths: &AgentPaths) -> PathBuf {
    let p = paths.lib_dir.join("flathub.flatpakrepo");
    if !p.is_file() {
        let _ = write_file_mode(&p, FLATHUB_FLATPAKREPO.as_bytes(), 0o644);
    }
    p
}

fn installed_freedesktop_branches() -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    if let Ok(out) = Command::new("flatpak")
        .args([
            "list",
            "--system",
            "--runtime",
            "--columns=application,branch",
        ])
        .output()
        && out.status.success()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut cols = line.split_whitespace();
            if cols.next() == Some("org.freedesktop.Platform")
                && let Some(br) = cols.next()
                && !br.is_empty()
            {
                set.insert(br.to_string());
            }
        }
    }
    set
}

fn apply_flatpak_gaming_overrides(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    allow_online_install: bool,
) {
    if !command_exists("flatpak") {
        return;
    }
    let mut has_launcher = false;
    for launcher in [
        "com.valvesoftware.Steam",
        "com.heroicgameslauncher.hgl",
        "net.lutris.Lutris",
        "com.usebottles.bottles",
        "org.prismlauncher.PrismLauncher",
    ] {
        if flatpak_installed(launcher) {
            has_launcher = true;
            let _ = run_logged(
                paths,
                "flatpak",
                &[
                    "override",
                    "--system",
                    launcher,
                    "--filesystem=/mnt",
                    "--filesystem=/media",
                    "--filesystem=/run/media",
                    "--filesystem=xdg-config/MangoHud:ro",
                ],
                &[],
            );
        }
    }
    if flatpak_installed("net.davidotek.pupgui2") {
        let _ = run_logged(
            paths,
            "flatpak",
            &[
                "override",
                "--system",
                "net.davidotek.pupgui2",
                "--filesystem=xdg-data/Steam",
                "--filesystem=~/.steam",
                "--filesystem=~/.var/app/com.valvesoftware.Steam/data/Steam",
                "--filesystem=~/.var/app/com.heroicgameslauncher.hgl/config/heroic/tools",
                "--filesystem=xdg-data/lutris",
            ],
            &[],
        );
    }
    if allow_online_install && meta.gaming_ready && has_launcher {
        for br in installed_freedesktop_branches() {
            let _ = run_logged(
                paths,
                "flatpak",
                &[
                    "install",
                    "--system",
                    "-y",
                    "--noninteractive",
                    "flathub",
                    &format!("org.freedesktop.Platform.VulkanLayer.MangoHud//{br}"),
                ],
                &[],
            );
        }
    }
}

/// RAII guard that unconditionally restores the system `flathub` remote back to its online
/// HTTPS mirror and clears `--collection-id=` even on early return or error.
struct FlathubRemoteRestoreGuard<'a> {
    paths: &'a AgentPaths,
    restore_url: &'a str,
}

impl Drop for FlathubRemoteRestoreGuard<'_> {
    fn drop(&mut self) {
        let _ = run_logged(
            self.paths,
            "flatpak",
            &[
                "remote-modify",
                "--system",
                "--collection-id=",
                &format!("--url={}", self.restore_url),
                "flathub",
            ],
            &[],
        );
    }
}

/// Decode RFC 3986 percent-encoded bytes (`%XX`) in a URL path segment (preserving literal `+`
/// characters, which OSTree base64url delta directory names use!).
fn percent_decode_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Resolve a URL request path safely under `canonical_root`, rejecting traversal (`..`, null bytes,
/// absolute escapes, or symlinks escaping `canonical_root`).
fn resolve_ostree_http_path(canonical_root: &Path, raw_target: &str) -> Option<PathBuf> {
    let path_only = raw_target.split('?').next().unwrap_or(raw_target);
    let decoded = percent_decode_path(path_only)?;
    if decoded.contains('\0') {
        return None;
    }
    let rel = decoded.trim_start_matches('/');
    if rel.is_empty() {
        return None;
    }
    let mut candidate = canonical_root.to_path_buf();
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
        candidate.push(seg);
    }
    let canon = fs::canonicalize(&candidate).ok()?;
    if canon.starts_with(canonical_root) && canon.is_file() {
        Some(canon)
    } else {
        None
    }
}

fn serve_ostree_http_conn(mut stream: std::net::TcpStream, canonical_root: &Path) {
    use std::io::{BufRead, BufReader, Write};
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_stream);
    let mut line = String::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let req_line = line.trim_end_matches(['\r', '\n']);
        if req_line.is_empty() {
            continue;
        }
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let target = parts.next().unwrap_or("").to_string();
        let version = parts.next().unwrap_or("HTTP/1.1");
        let mut close_conn = version.eq_ignore_ascii_case("HTTP/1.0");

        // Drain request headers until blank line.
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    let h = line.trim_end_matches(['\r', '\n']);
                    if h.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = h.split_once(':')
                        && k.trim().eq_ignore_ascii_case("connection")
                    {
                        if v.to_ascii_lowercase().contains("close") {
                            close_conn = true;
                        } else if v.to_ascii_lowercase().contains("keep-alive") {
                            close_conn = false;
                        }
                    }
                }
            }
        }

        let conn_hdr = if close_conn { "close" } else { "keep-alive" };
        if method != "GET" && method != "HEAD" {
            let resp = format!(
                "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            if stream.write_all(resp.as_bytes()).is_err() || close_conn {
                break;
            }
            continue;
        }

        let Some(file_path) = resolve_ostree_http_path(canonical_root, &target) else {
            let resp = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            if stream.write_all(resp.as_bytes()).is_err() || close_conn {
                break;
            }
            continue;
        };

        let Ok(mut f) = fs::File::open(&file_path) else {
            let resp = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            if stream.write_all(resp.as_bytes()).is_err() || close_conn {
                break;
            }
            continue;
        };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nConnection: {conn_hdr}\r\n\r\n"
        );
        if stream.write_all(hdr.as_bytes()).is_err() {
            break;
        }
        if method == "GET" && std::io::copy(&mut f, &mut stream).is_err() {
            break;
        }
        if stream.flush().is_err() || close_conn {
            break;
        }
    }
}

/// Ephemeral in-process read-only loopback HTTP/1.1 server for `GFLCACHE/.ostree/repo`.
///
/// Why HTTP loopback instead of `file://`:
/// Upstream `libostree` ONLY consumes `indexed-deltas` (`delta-indexes/` + `deltas/`) over HTTP(S)
/// remotes; over `file://` URLs, `ostree_repo_pull_with_options()` bypasses static deltas entirely
/// and demands unpacked `objects/xx/yyyy.dirtree` files (plus a `tmp/` directory). Serving our
/// prefetched Flathub static-delta mirror on `127.0.0.1:<ephemeral>` makes `flatpak install` pull
/// verified static deltas with full Flathub GPG verification and ZERO external internet access!
struct LoopbackOstreeHttpServer {
    addr: std::net::SocketAddr,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LoopbackOstreeHttpServer {
    fn start(repo_dir: &Path) -> io::Result<Self> {
        let canonical_root = std::sync::Arc::new(fs::canonicalize(repo_dir)?);
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_bg = std::sync::Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            for conn in listener.incoming() {
                if stop_bg.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = conn {
                    let root = std::sync::Arc::clone(&canonical_root);
                    std::thread::spawn(move || serve_ostree_http_conn(stream, &root));
                }
            }
        });
        Ok(Self {
            addr,
            stop,
            handle: Some(handle),
        })
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for LoopbackOstreeHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Offline Flatpak sideload from `<GFLCACHE>/.ostree/repo` over an ephemeral loopback HTTP/1.1
/// server so `libostree` uses our Flathub `indexed-deltas` with full GPG signature verification
/// and zero external internet access.
///
/// **P0 Fix**: Always restores `--url=<online_mirror>` and clears `--collection-id=` via RAII guard
/// so future `flatpak update` calls against CN/global mirrors work cleanly.
fn flatpak_offline_sideload(paths: &AgentPaths, meta: &TargetPlanMeta, cache_dir: &Path) -> bool {
    let ids = effective_flatpak_ids(paths, meta);
    if ids.is_empty() || paths.is_sandboxed() {
        return true;
    }
    if all_flatpaks_installed(paths, meta) {
        return true;
    }
    let repo_dir = cache_dir.join(".ostree/repo");
    if !repo_dir.join("summary.idx").is_file() || !command_exists("flatpak") {
        return false;
    }
    let Ok(http_server) = LoopbackOstreeHttpServer::start(&repo_dir) else {
        paths.log("failed to bind loopback HTTP server for offline Flatpak static-delta repo");
        return false;
    };
    let loopback_url = http_server.base_url();

    // Bypass any configured system proxy when talking to 127.0.0.1!
    let no_proxy_env: &[(&str, &str)] = &[
        ("HTTP_PROXY", ""),
        ("HTTPS_PROXY", ""),
        ("http_proxy", ""),
        ("https_proxy", ""),
        ("NO_PROXY", "127.0.0.1,localhost"),
        ("no_proxy", "127.0.0.1,localhost"),
    ];

    let repo_file = ensure_flathub_flatpakrepo(paths);
    if !run_logged(
        paths,
        "flatpak",
        &[
            "remote-add",
            "--system",
            "--if-not-exists",
            "flathub",
            &repo_file.to_string_lossy(),
        ],
        no_proxy_env,
    ) {
        return false;
    }
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--enable", "flathub"],
        no_proxy_env,
    );
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--no-filter", "flathub"],
        no_proxy_env,
    );

    let url_arg = format!("--url={loopback_url}");
    if !run_logged(
        paths,
        "flatpak",
        &[
            "remote-modify",
            "--system",
            "--collection-id=",
            &url_arg,
            "flathub",
        ],
        no_proxy_env,
    ) {
        return false;
    }

    let restore_url = meta
        .flathub_mirrors
        .first()
        .map(String::as_str)
        .unwrap_or("https://dl.flathub.org/repo");
    let _restore_guard = FlathubRemoteRestoreGuard { paths, restore_url };

    paths.log(&format!(
        "sideloading {} Flatpak app(s) offline via loopback static-delta mirror {} ({})",
        ids.len(),
        loopback_url,
        repo_dir.display()
    ));
    for id in &ids {
        if flatpak_installed(id) {
            paths.clear_failure(&format!("flatpak:{id}"));
            continue;
        }
        paths.progress(&format!("Installing pre-downloaded Flatpak offline: {id}"));
        if run_logged(
            paths,
            "flatpak",
            &[
                "install",
                "--system",
                "-y",
                "--noninteractive",
                "flathub",
                id,
            ],
            no_proxy_env,
        ) {
            paths.clear_failure(&format!("flatpak:{id}"));
            paths.mark_done("offline-cache-used");
        }
    }
    if meta.gaming_ready {
        for br in installed_freedesktop_branches() {
            let _ = run_logged(
                paths,
                "flatpak",
                &[
                    "install",
                    "--system",
                    "-y",
                    "--noninteractive",
                    "flathub",
                    &format!("org.freedesktop.Platform.VulkanLayer.MangoHud//{br}"),
                ],
                no_proxy_env,
            );
        }
    }

    drop(_restore_guard);
    drop(http_server);
    // Do NOT trigger online MangoHud downloads during the offline sideload stage.
    apply_flatpak_gaming_overrides(paths, meta, false);
    all_flatpaks_installed(paths, meta)
}

fn flatpak_online_stage(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
    deadline: Instant,
) {
    let ids = effective_flatpak_ids(paths, meta);
    if ids.is_empty() || paths.is_sandboxed() {
        return;
    }
    if !command_exists("flatpak") {
        let _ = setup_flatpak_base(paths, meta);
    }
    if !command_exists("flatpak") {
        for id in &ids {
            paths.record_failure(&format!("flatpak:{id}"));
        }
        return;
    }

    let repo_file = ensure_flathub_flatpakrepo(paths);
    let envs = proxy_env_pairs(secrets);
    let env_refs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (*k, v.as_str())).collect();

    if !run_logged(
        paths,
        "flatpak",
        &[
            "remote-add",
            "--system",
            "--if-not-exists",
            "flathub",
            &repo_file.to_string_lossy(),
        ],
        &env_refs,
    ) {
        for id in &ids {
            paths.record_failure(&format!("flatpak:{id}"));
        }
        return;
    }
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--enable", "flathub"],
        &env_refs,
    );
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--no-filter", "flathub"],
        &env_refs,
    );
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--collection-id=", "flathub"],
        &env_refs,
    );

    let mirrors: Vec<String> = if meta.flathub_mirrors.is_empty() {
        vec!["https://dl.flathub.org/repo".into()]
    } else {
        meta.flathub_mirrors.clone()
    };

    let mut active_idx = None;
    for (idx, m) in mirrors.iter().enumerate() {
        if probe_url(&format!("{}/summary.idx", m.trim_end_matches('/')), secrets)
            && run_logged(
                paths,
                "flatpak",
                &[
                    "remote-modify",
                    "--system",
                    &format!("--url={m}"),
                    "flathub",
                ],
                &env_refs,
            )
        {
            paths.log(&format!("Flathub mirror selected: {m}"));
            active_idx = Some(idx);
            break;
        }
    }
    let Some(mut cur_idx) = active_idx else {
        for id in &ids {
            paths.record_failure(&format!("flatpak:{id}"));
        }
        return;
    };

    let total = ids.len();
    for (i, id) in ids.iter().enumerate() {
        if flatpak_installed(id) {
            paths.clear_failure(&format!("flatpak:{id}"));
            continue;
        }
        if Instant::now() >= deadline {
            paths.log(&format!("time budget exhausted; deferring {id}"));
            paths.record_failure(&format!("flatpak:{id}"));
            continue;
        }
        paths.progress(&format!("Preparing your apps ({}/{total}): {id}", i + 1));
        let mut ok = false;
        for step in 0..mirrors.len() {
            if step > 0 {
                cur_idx = (cur_idx + 1) % mirrors.len();
                let m = &mirrors[cur_idx];
                if !probe_url(&format!("{}/summary.idx", m.trim_end_matches('/')), secrets) {
                    continue;
                }
                let _ = run_logged(
                    paths,
                    "flatpak",
                    &[
                        "remote-modify",
                        "--system",
                        &format!("--url={m}"),
                        "flathub",
                    ],
                    &env_refs,
                );
            }
            if run_logged(
                paths,
                "flatpak",
                &[
                    "install",
                    "--system",
                    "-y",
                    "--noninteractive",
                    "flathub",
                    id,
                ],
                &env_refs,
            ) {
                ok = true;
                break;
            }
        }
        if ok {
            paths.clear_failure(&format!("flatpak:{id}"));
        } else {
            paths.record_failure(&format!("flatpak:{id}"));
        }
    }
    apply_flatpak_gaming_overrides(paths, meta, true);
}

// ---------------------------------------------------------------------------
// Sandboxed Zero-RCE Dotfiles Clone
// ---------------------------------------------------------------------------

fn clone_dotfiles(paths: &AgentPaths, meta: &TargetPlanMeta, secrets: &TargetPlanSecrets) -> bool {
    let Some(ref repo) = meta.dotfiles_repo else {
        return true;
    };
    if repo.is_empty() || paths.is_done("dotfiles") {
        return true;
    }
    if !repo.starts_with("https://")
        || repo.contains('@')
        || repo.contains('?')
        || repo.contains('#')
        || repo.contains("..")
        || repo.chars().any(char::is_whitespace)
    {
        paths.log(&format!("refusing unsafe dotfiles URL: {repo}"));
        return false;
    }
    if !command_exists("git") {
        return false;
    }
    let Some((uid, gid, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username) else {
        return false;
    };
    if !fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir()) {
        return false;
    }
    let dest = home.join("dotfiles");
    if let Err(e) = verify_no_symlinks_under(&home, &dest) {
        paths.log(&format!("blocked unsafe dotfiles target: {e}"));
        return false;
    }
    if fs::symlink_metadata(&dest).is_ok() {
        paths.mark_done("dotfiles");
        paths.clear_failure("step:dotfiles");
        return true;
    }
    paths.progress("Cloning read-only ~/dotfiles (hooks & submodules disabled)");
    // Never leak authenticated proxy credentials (`user:pass@host`) into unprivileged `git` env!
    let mut envs: Vec<(&str, String)> = proxy_env_pairs(secrets)
        .into_iter()
        .filter(|(_, v)| !v.contains('@'))
        .collect();
    envs.push(("GIT_TERMINAL_PROMPT", "0".into()));
    envs.push(("GIT_LFS_SKIP_SMUDGE", "1".into()));
    envs.push(("GIT_CONFIG_NOSYSTEM", "1".into()));
    envs.push(("GIT_CONFIG_GLOBAL", "/dev/null".into()));
    envs.push(("HOME", home.to_string_lossy().into_owned()));
    envs.push(("USER", meta.username.clone()));

    let dest_s = dest.to_string_lossy().into_owned();
    let git_args = [
        "clone",
        "--depth",
        "1",
        "--no-recurse-submodules",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.sshCommand=false",
        "-c",
        "protocol.allow=never",
        "-c",
        "protocol.https.allow=always",
        "--",
        repo.as_str(),
        &dest_s,
    ];

    let ok = {
        let mut cmd = Command::new("git");
        cmd.args(git_args);
        for (k, v) in &envs {
            cmd.env(k, v);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            if current_euid() == 0 {
                if uid == 0 {
                    paths.log("SECURITY: refusing to run dotfiles git clone as root (uid=0)");
                    return false;
                }
                cmd.uid(uid).gid(gid);
            }
        }
        #[cfg(not(unix))]
        let _ = (uid, gid);
        match cmd.output() {
            Ok(out) => {
                if !out.status.success() {
                    paths.log(&format!(
                        "dotfiles git clone exited {}: {}",
                        out.status,
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
                out.status.success()
            }
            Err(e) => {
                paths.log(&format!("failed to spawn git for dotfiles clone: {e}"));
                false
            }
        }
    };
    if ok {
        paths.mark_done("dotfiles");
        paths.clear_failure("step:dotfiles");
        true
    } else {
        if verify_no_symlinks_under(&home, &dest).is_ok()
            && fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_dir())
        {
            let _ = fs::remove_dir_all(&dest);
        }
        paths.record_failure("step:dotfiles");
        false
    }
}

// ---------------------------------------------------------------------------
// Firstboot Unit & Desktop Shortcuts
// ---------------------------------------------------------------------------

fn resolved_agent_bin(paths: &AgentPaths) -> &'static str {
    if paths.root_path("/usr/local/bin/gfl-agent").is_file() {
        "/usr/local/bin/gfl-agent"
    } else if paths.root_path("/usr/bin/gfl-agent").is_file() {
        "/usr/bin/gfl-agent"
    } else {
        "/usr/local/bin/gfl-agent"
    }
}

pub fn install_welcome_autostart(paths: &AgentPaths) {
    let bin = resolved_agent_bin(paths);
    let body = format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=GoForLinux Post-Install Status\n\
Name[zh_CN]=GoForLinux 首次开机装机状态通知\n\
Exec={bin} desktop-check\n\
Icon=system-software-install\n\
Terminal=false\n\
NoDisplay=true\n\
X-GNOME-Autostart-enabled=true\n"
    );
    let _ = write_file_mode(
        &paths.root_path("/etc/xdg/autostart/goforlinux-welcome.desktop"),
        body.as_bytes(),
        0o644,
    );
}

fn remove_welcome_autostart(paths: &AgentPaths) {
    let _ = fs::remove_file(paths.root_path("/etc/xdg/autostart/goforlinux-welcome.desktop"));
}

fn install_retry_shortcut(paths: &AgentPaths, meta: &TargetPlanMeta) {
    let bin = resolved_agent_bin(paths);
    let entry = format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=Finish GoForLinux Setup\n\
Name[zh_CN]=继续完成 GoForLinux 软件安装\n\
Comment=Install remaining drivers and apps after connecting to the internet\n\
Comment[zh_CN]=连接网络或完成校园网网页认证后，点击一键补齐剩余驱动与软件\n\
Exec=pkexec {bin} apply --stage retry\n\
Icon=system-software-install\n\
Terminal=true\n\
Categories=System;\n"
    );
    let app_dir = app_launcher_dir(paths, meta);
    let _ = write_file_mode(
        &app_dir.join("goforlinux-retry.desktop"),
        entry.as_bytes(),
        0o644,
    );
    if let Some((uid, gid, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username)
        && fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir())
    {
        let dd = resolve_user_desktop_dir(&home);
        let dst = dd.join("goforlinux-retry.desktop");
        if verify_no_symlinks_under(&home, &dst).is_ok() {
            let created_dd = !dd.exists();
            let _ = fs::create_dir_all(&dd);
            if created_dd {
                chown_recursive_if_root(&dd, uid, gid);
            }
            let _ = write_file_mode(&dst, entry.as_bytes(), 0o755);
            chown_recursive_if_root(&dst, uid, gid);
        }
    }
}

fn remove_retry_shortcut(paths: &AgentPaths, meta: &TargetPlanMeta) {
    let _ = fs::remove_file(paths.root_path("/usr/share/applications/goforlinux-retry.desktop"));
    let _ =
        fs::remove_file(paths.root_path("/usr/local/share/applications/goforlinux-retry.desktop"));
    if let Some((_, _, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username) {
        let dd = resolve_user_desktop_dir(&home);
        for candidate in [
            dd.join("goforlinux-retry.desktop"),
            home.join("Desktop/goforlinux-retry.desktop"),
        ] {
            if verify_no_symlinks_under(&home, &candidate).is_ok() {
                let _ = fs::remove_file(&candidate);
            }
        }
    }
}

pub fn register_firstboot_unit(paths: &AgentPaths) {
    let unit = paths.root_path("/etc/systemd/system/gfl-firstboot.service");
    let bin = resolved_agent_bin(paths);
    let rendered = FIRSTBOOT_SERVICE_UNIT.replace("/usr/local/bin/gfl-agent", bin);
    let _ = write_file_mode(&unit, rendered.as_bytes(), 0o644);
    if !paths.is_sandboxed()
        && command_exists("systemctl")
        && run_logged(
            paths,
            "systemctl",
            &["enable", "gfl-firstboot.service"],
            &[],
        )
    {
        return;
    }
    let wants = paths.root_path("/etc/systemd/system/multi-user.target.wants");
    let _ = fs::create_dir_all(&wants);
    let link = wants.join("gfl-firstboot.service");
    let _ = fs::remove_file(&link);
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink("/etc/systemd/system/gfl-firstboot.service", &link);
    }
}

fn unregister_firstboot_unit(paths: &AgentPaths) {
    if !paths.is_sandboxed() && command_exists("systemctl") {
        let _ = run_logged(
            paths,
            "systemctl",
            &["disable", "gfl-firstboot.service"],
            &[],
        );
    }
    let _ = fs::remove_file(
        paths.root_path("/etc/systemd/system/multi-user.target.wants/gfl-firstboot.service"),
    );
    let _ = fs::remove_file(paths.root_path("/etc/systemd/system/gfl-firstboot.service"));
    if !paths.is_sandboxed() && command_exists("systemctl") {
        let _ = run_logged(paths, "systemctl", &["daemon-reload"], &[]);
    }
}

fn mark_deferred_items(paths: &AgentPaths, meta: &TargetPlanMeta) {
    if !paths.is_done("native") {
        paths.record_failure("step:native-incomplete");
    }
    if meta.dotfiles_repo.as_deref().is_some_and(|s| !s.is_empty()) && !paths.is_done("dotfiles") {
        paths.record_failure("step:dotfiles");
    }
    for id in effective_flatpak_ids(paths, meta) {
        if !command_exists("flatpak") || !flatpak_installed(&id) {
            paths.record_failure(&format!("flatpak:{id}"));
        }
    }
}

// ---------------------------------------------------------------------------
// Stage Entry Points
// ---------------------------------------------------------------------------

fn cmd_install(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
) -> Result<(), String> {
    paths.log(&format!(
        "=== GoForLinux install stage ({}) ===",
        meta.distro_id
    ));
    let cache = OfflineCacheGuard::locate_or_mount(paths);
    let cache_dir = cache.as_ref().map(|c| c.dir.as_path());

    if meta.is_atomic || wait_network(paths, meta, secrets, 8) {
        let _ = native_stage(paths, meta, secrets, cache_dir);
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
        && wait_network(paths, meta, secrets, 4)
    {
        let _ = clone_dotfiles(paths, meta, secrets);
    }
    offline_stage(paths, meta, secrets);
    // Unattended Fedora Live TUI installs (`anaconda --text`) leave target OS at `multi-user.target`;
    // restore `graphical.target` and mark KDE's onboarding `plasma-setup` wizard done since
    // GoForLinux has already provisioned user, locale, keyboard, timezone, and desktop settings.
    if meta.family == DistroFamily::Fedora && !meta.is_atomic {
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
    secrets: &TargetPlanSecrets,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(FIRSTBOOT_BUDGET_SECS);
    paths.log("=== GoForLinux first boot (background non-blocking) ===");
    if meta.is_togo {
        crate::togo::sync_live_keymap(paths, meta);
    }
    apply_wifi_regdom(paths, meta);
    offline_stage(paths, meta, secrets);

    let cache = OfflineCacheGuard::locate_or_mount(paths);
    let cache_dir = cache.as_ref().map(|c| c.dir.as_path());
    if let Some(cdir) = cache_dir {
        try_offline_direct_only(paths, meta, cdir);
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }
    if meta.is_atomic {
        let _ = native_stage(paths, meta, secrets, cache_dir);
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

    if !wait_network(paths, meta, secrets, 15) {
        paths.log(
            "offline or captive portal on first boot; deferring online setup to desktop shortcut",
        );
        mark_deferred_items(paths, meta);
        install_retry_shortcut(paths, meta);
        paths.mark_done("firstboot");
        unregister_firstboot_unit(paths);
        return Ok(());
    }

    if native_stage(paths, meta, secrets, cache_dir) {
        paths.clear_failure("step:native-incomplete");
    }
    // P0 Fix (Ubuntu): `flatpak` is installed during `native_stage`, so re-run offline Flatpak
    // sideloading from `GFLCACHE` AFTER `native_stage` and BEFORE `flatpak_online_stage`!
    if let Some(cdir) = cache_dir {
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }
    offline_stage(paths, meta, secrets);
    flatpak_online_stage(paths, meta, secrets, deadline);
    if meta.dotfiles_repo.as_deref().is_some_and(|s| !s.is_empty()) {
        let _ = clone_dotfiles(paths, meta, secrets);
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
    secrets: &TargetPlanSecrets,
) -> Result<(), String> {
    let is_zh = meta.locale.starts_with("zh_");
    let deadline = Instant::now() + Duration::from_secs(3600);
    apply_wifi_regdom(paths, meta);
    let cache = OfflineCacheGuard::locate_or_mount(paths);
    let cache_dir = cache.as_ref().map(|c| c.dir.as_path());
    if let Some(cdir) = cache_dir {
        try_offline_direct_only(paths, meta, cdir);
    }
    if native_stage(paths, meta, secrets, cache_dir) {
        paths.clear_failure("step:native-incomplete");
    }
    // P0 Fix (Ubuntu): `flatpak` is installed during `native_stage`, so re-run offline Flatpak
    // sideloading from `GFLCACHE` AFTER `native_stage` and BEFORE `flatpak_online_stage`!
    if let Some(cdir) = cache_dir {
        let _ = flatpak_offline_sideload(paths, meta, cdir);
    }
    offline_stage(paths, meta, secrets);
    flatpak_online_stage(paths, meta, secrets, deadline);
    if meta.dotfiles_repo.as_deref().is_some_and(|s| !s.is_empty()) {
        let _ = clone_dotfiles(paths, meta, secrets);
    }

    if paths.has_failures() || !paths.is_done("native") {
        paths.log("Still incomplete. Check your internet connection and try again.");
        if is_zh {
            println!("仍有部分项目未完成安装（请确认网络已连通，运行 gfl-doctor 查看详情）。");
        } else {
            println!("Some items still failed (check your internet and run gfl-doctor).");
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

/// Interactive Fedora NVIDIA + Secure Boot MOK enrollment wizard (`gfl-setup-nvidia-mok`).
pub fn run_setup_nvidia_mok(paths: &AgentPaths) -> Result<(), String> {
    if current_euid() != 0 {
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "/usr/local/bin/gfl-agent".to_string());
        let st = Command::new("pkexec")
            .args([&exe, "setup-nvidia-mok"])
            .status()
            .map_err(|e| format!("failed to launch pkexec: {e}"))?;
        return if st.success() {
            Ok(())
        } else {
            Err("elevation cancelled or failed".into())
        };
    }

    let meta = paths.load_meta().ok();
    let secrets = paths.load_secrets_optional().unwrap_or_default();

    println!("============================================================");
    println!(" GoForLinux — Fedora NVIDIA + Secure Boot MOK Setup Wizard");
    println!("============================================================");
    println!(
        " [EN] Step 1: Generating local akmods signing key & enabling GPG-verified RPM Fusion."
    );
    println!(
        " [中] 第 1 步：自动安装签名工具、启用 GPG 校验的 RPM Fusion 源并生成本机签名密钥。\n"
    );

    if let Some(ref m) = meta {
        let _ = ensure_rpmfusion(paths, m, &secrets);
    }
    if !dnf_run(
        paths,
        &["install", "kmodtool", "akmods", "mokutil", "openssl"],
    ) {
        return Err("failed to install kmodtool/akmods/mokutil/openssl".into());
    }

    let cert = Path::new("/etc/pki/akmods/certs/public_key.der");
    if !cert.is_file() && !run_logged(paths, "kmodgenca", &["-a"], &[]) {
        return Err("kmodgenca -a failed".into());
    }

    let already_enrolled = Command::new("mokutil")
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .args(["--test-key", &cert.to_string_lossy()])
        .output()
        .ok()
        .is_some_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .to_ascii_lowercase()
                .contains("already enrolled")
        });

    if !already_enrolled {
        println!(
            "\n [EN] Set a one-time 8-digit password. After reboot, choose 'Enroll MOK' -> 'Continue' -> 'Yes'."
        );
        println!(
            " [中] 请设置一个一次性 8 位密码（输入不显示星号），重启进入蓝色界面选 Enroll MOK -> Continue -> Yes。\n"
        );
        let st = Command::new("mokutil")
            .args(["--import", &cert.to_string_lossy()])
            .status()
            .map_err(|e| format!("mokutil --import failed: {e}"))?;
        if !st.success() {
            return Err("mokutil --import exited with non-zero status".into());
        }
    } else {
        println!(" [OK] MOK signing key is already enrolled in UEFI firmware!");
    }

    println!("\n [EN] Installing akmod-nvidia & compiling signed kernel module...");
    if !dnf_run(
        paths,
        &["install", "akmod-nvidia", "xorg-x11-drv-nvidia-cuda"],
    ) {
        return Err("failed to install akmod-nvidia".into());
    }
    if command_exists("akmods") {
        let _ = run_logged(paths, "akmods", &["--force"], &[]);
    }
    let _ = fs::remove_file(paths.state_dir.join("nvidia-mok-pending"));
    println!("\n [OK] Ready! Reboot your PC now to activate your signed NVIDIA driver.");
    let _ = io::stdout().flush();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(setup_ime(&paths, &meta));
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
        assert!(setup_ime(&paths, &meta));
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
}
