//! Unprivileged desktop session utilities: `desktop-check` (XDG autostart welcome notifier +
//! localized Desktop shortcut migration) and `doctor` (read-only system health & diagnostics).
//!
//! **Security invariant**: Both subcommands read ONLY `0644 plan-meta.json` and NEVER open
//! `0600 plan-secrets.json`, so they work 100% cleanly for normal unprivileged desktop users!

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use gfl_schema::{ContainerRuntime, TargetPlanMeta};
use serde::Serialize;

use crate::sys::{
    AgentPaths, PciGpuInfo, command_exists, detect_pci_gpus, detect_secure_boot,
    resolve_user_desktop_dir, verify_no_symlinks_under, write_file_mode,
};

const MAX_STAGE2_WATCH_SECS: u64 = 35 * 60;
const STAGE2_WATCH_POLL_SECS: u64 = 5;

const GUIDED_APPS_DESKTOP_ENTRY: &str = "\
[Desktop Entry]
Type=Application
Name=GoForLinux Official App Downloads
Name[zh_CN]=GoForLinux 官方软件下载引导
Comment=Open official download links for QQ, WeChat, WPS Office, and other guided apps
Comment[zh_CN]=打开 QQ、微信、WPS Office 等软件的官方下载引导页面
Exec=xdg-open /usr/share/goforlinux/setup-receipt.html
Icon=system-software-install
Terminal=false
Categories=System;Utility;
";

fn pango_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_zh_locale(meta: Option<&TargetPlanMeta>) -> bool {
    let loc = meta
        .map(|m| m.locale.as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_default();
    loc.starts_with("zh_")
}

fn resolve_live_desktop_dir(home: &Path, is_sandboxed: bool) -> PathBuf {
    // Close the first-login race between `goforlinux-welcome.desktop` and
    // `xdg-user-dirs-update.desktop`: ensure `user-dirs.dirs` exists before querying DESKTOP.
    if !is_sandboxed
        && !home.join(".config/user-dirs.dirs").is_file()
        && command_exists("xdg-user-dirs-update")
    {
        let _ = Command::new("xdg-user-dirs-update")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    if !is_sandboxed
        && command_exists("xdg-user-dir")
        && let Some(p) = Command::new("xdg-user-dir")
            .arg("DESKTOP")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
            .filter(|p| p.is_absolute() && *p != home)
    {
        return p;
    }
    resolve_user_desktop_dir(home)
}

fn mark_desktop_shortcut_trusted(path: &Path) {
    if command_exists("gio") {
        let _ = Command::new("gio")
            .args(["set", &path.to_string_lossy(), "metadata::trusted", "true"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn sync_localized_desktop_shortcuts_for(home: &Path, is_sandboxed: bool) {
    if !home.is_dir() {
        return;
    }
    let actual = resolve_live_desktop_dir(home, is_sandboxed);
    let english_desktop = home.join("Desktop");

    if actual != english_desktop && english_desktop.is_dir() {
        if verify_no_symlinks_under(home, &actual).is_err() || fs::create_dir_all(&actual).is_err()
        {
            return;
        }
        if let Ok(entries) = fs::read_dir(&english_desktop) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !(name.starts_with("goforlinux-") && name.ends_with(".desktop")) {
                    continue;
                }
                let src = entry.path();
                if !fs::symlink_metadata(&src).is_ok_and(|m| m.file_type().is_file()) {
                    continue;
                }
                let dst = actual.join(&name);
                if verify_no_symlinks_under(home, &dst).is_err() {
                    continue;
                }
                if let Ok(bytes) = fs::read(&src)
                    && write_file_mode(&dst, &bytes, 0o755).is_ok()
                {
                    let _ = fs::remove_file(&src);
                }
            }
        }
        let _ = fs::remove_dir(&english_desktop);
    }

    // Unconditionally trust every `goforlinux-*.desktop` entry on `actual` (even when both
    // `~/Desktop` and localized `~/桌面` existed simultaneously).
    if !is_sandboxed
        && actual.is_dir()
        && let Ok(entries) = fs::read_dir(&actual)
    {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("goforlinux-")
                && name.ends_with(".desktop")
                && fs::symlink_metadata(entry.path()).is_ok_and(|m| m.file_type().is_file())
            {
                mark_desktop_shortcut_trusted(&entry.path());
            }
        }
    }
}

/// Place a one-time unprivileged Desktop shortcut opening `/usr/share/goforlinux/setup-receipt.html`
/// whenever `meta.online_guided` (QQ / WeChat / WPS / Discord) is non-empty, gated by a sentinel in
/// `cache_dir` so user deletion is permanently respected.
fn ensure_guided_apps_desktop_shortcut(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    home: &Path,
    cache_dir: &Path,
) {
    if meta.online_guided.is_empty() || !home.is_dir() {
        return;
    }
    let sentinel = cache_dir.join("goforlinux-guided-shortcut.created");
    if sentinel.is_file() {
        return;
    }
    let actual = resolve_live_desktop_dir(home, paths.is_sandboxed());
    let dst = actual.join("goforlinux-guided-apps.desktop");
    if verify_no_symlinks_under(home, &dst).is_err() {
        return;
    }
    if fs::create_dir_all(&actual).is_err() {
        return;
    }
    // Never overwrite an existing regular file or symlink at `dst`.
    let created_or_present = match fs::symlink_metadata(&dst) {
        Ok(m) => m.file_type().is_file() && !m.file_type().is_symlink(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            write_file_mode(&dst, GUIDED_APPS_DESKTOP_ENTRY.as_bytes(), 0o755).is_ok()
        }
        Err(_) => false,
    };
    if created_or_present {
        if !paths.is_sandboxed() {
            mark_desktop_shortcut_trusted(&dst);
        }
        let _ = write_file_mode(&sentinel, b"", 0o600);
    }
}

fn send_desktop_notify(urgency: Option<&str>, icon: &str, title: &str, body: &str) {
    if !command_exists("notify-send") {
        return;
    }
    let mut cmd = Command::new("notify-send");
    if let Some(u) = urgency {
        cmd.args(["-u", u]);
    }
    let _ = cmd
        .args(["-a", "GoForLinux", "-i", icon, "--", title, body])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// True only when running inside an active interactive graphical session (prevents headless
/// containers/SSH runs such as L1 Docker CI from entering the Stage-2 watch loop).
fn has_live_graphical_session() -> bool {
    let has_display = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    if !has_display {
        return false;
    }
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(rt).join("bus").exists();
    }
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty())
}

/// Acquire a non-blocking single-instance `flock` on `$XDG_CACHE_HOME/goforlinux-desktop-check.lock`
/// (`0600`, `O_NOFOLLOW`) so duplicate `desktop-check` watchers can never stack.
#[cfg(unix)]
fn try_acquire_desktop_check_lock(cache_dir: &Path) -> Option<fs::File> {
    use std::fs::OpenOptions;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;

    let _ = fs::create_dir_all(cache_dir);
    let lock_path = cache_dir.join("goforlinux-desktop-check.lock");
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&lock_path)
        .ok()?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 { Some(file) } else { None }
}

#[cfg(not(unix))]
fn try_acquire_desktop_check_lock(_cache_dir: &Path) -> Option<fs::File> {
    None
}

fn format_completion_desktop_notice(
    is_zh: bool,
    guided_names: &[String],
) -> (&'static str, String) {
    if guided_names.is_empty() {
        if is_zh {
            (
                "GoForLinux 预配置已全部就绪！",
                "显卡驱动、输入法与所选软件均已安装完毕。终端输入 gfl-doctor 可查看完整体检报告。"
                    .to_string(),
            )
        } else {
            (
                "GoForLinux setup is complete!",
                "All drivers, input methods, and selected apps are ready. Run 'gfl-doctor' anytime for a health check."
                    .to_string(),
            )
        }
    } else {
        let escaped: Vec<String> = guided_names.iter().map(|n| pango_escape(n)).collect();
        if is_zh {
            let list = escaped.join("、");
            (
                "系统与预装软件已就绪 · 尚有官网引导软件待下载",
                format!(
                    "驱动、输入法与离线/商店软件已安装完成。{list} 请双击桌面上的「GoForLinux 官方软件下载引导」前往官网下载 .deb 安装。"
                ),
            )
        } else {
            let list = escaped.join(", ");
            (
                "System Ready · Official App Downloads Waiting",
                format!(
                    "Drivers, input methods, and bundled apps are ready. Open 'GoForLinux Official App Downloads' on your Desktop to download official installers for: {list}."
                ),
            )
        }
    }
}

fn is_online_finish_unit_failed(paths: &AgentPaths) -> bool {
    if paths.is_sandboxed() || !command_exists("systemctl") {
        return false;
    }
    Command::new("systemctl")
        .args([
            "show",
            "-p",
            "ActiveState",
            "--value",
            "gfl-online-finish.service",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "failed")
}

/// True while Stage 1 (`firstboot`) has not finished OR Stage 2 (`gfl-online-finish.service`)
/// is armed (`multi-user.target.wants` symlink + unit file present, `online-finish.done` absent)
/// and has not failed.
fn is_background_setup_pending(paths: &AgentPaths, online_unit_failed: bool) -> bool {
    if !paths.is_done("firstboot") {
        return true;
    }
    !paths.is_done("online-finish")
        && !online_unit_failed
        && paths
            .root_path("/etc/systemd/system/gfl-online-finish.service")
            .is_file()
        && paths
            .root_path("/etc/systemd/system/multi-user.target.wants/gfl-online-finish.service")
            .symlink_metadata()
            .is_ok()
}

/// Unprivileged XDG autostart notification, Desktop shortcut sync, and bounded Stage-2 watcher.
pub fn run_desktop_check(paths: &AgentPaths) {
    let meta = paths.load_meta().ok();
    let is_zh = is_zh_locale(meta.as_ref());
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let cache_dir = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".cache")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));

    if let Some(ref h) = home {
        sync_localized_desktop_shortcuts_for(h, paths.is_sandboxed());
        if let Some(ref m) = meta {
            ensure_guided_apps_desktop_shortcut(paths, m, h, &cache_dir);
        }
    }

    let seen_file = cache_dir.join("goforlinux-welcome-complete.seen");
    let mok_seen_file = cache_dir.join("goforlinux-nvidia-mok-reminder.seen");
    if seen_file.is_file() {
        return;
    }

    let _lock = if !paths.is_sandboxed() {
        match try_acquire_desktop_check_lock(&cache_dir) {
            Some(f) => Some(f),
            None => return,
        }
    } else {
        None
    };

    let secrets_sealed = paths
        .root_path(crate::pam_unlock::SECRETS_AGE_PATH)
        .is_file();
    if secrets_sealed {
        if is_zh {
            send_desktop_notify(
                Some("critical"),
                "network-wireless",
                "待解锁已预置的 Wi-Fi / 代理配置",
                "因启用了自动登录跳过密码验证，预置的加密网络凭据尚未解锁。请在终端运行 sudo gfl-agent unlock-secrets 解锁，或在系统设置中直接连接 Wi-Fi。",
            );
        } else {
            send_desktop_notify(
                Some("critical"),
                "network-wireless",
                "Encrypted Wi-Fi / proxy credentials waiting for unlock",
                "Auto-login skipped password authentication. Run 'sudo gfl-agent unlock-secrets' in a terminal to unlock pre-seeded Wi-Fi/proxy, or connect normally in Settings.",
            );
        }
    }

    let still_pending = || {
        is_background_setup_pending(paths, is_online_finish_unit_failed(paths))
            || paths
                .root_path(crate::pam_unlock::SECRETS_AGE_PATH)
                .is_file()
    };

    if still_pending() {
        if !secrets_sealed {
            if is_zh {
                send_desktop_notify(
                    None,
                    "system-software-install",
                    "GoForLinux 正在后台配置驱动与应用",
                    "您可以正常使用桌面或打开浏览器认证校园网；终端运行 gfl-doctor 可随时查看装机进度。",
                );
            } else {
                send_desktop_notify(
                    None,
                    "system-software-install",
                    "GoForLinux is finishing setup in the background",
                    "You can use your desktop normally. Run 'gfl-doctor' in a terminal anytime to inspect status.",
                );
            }
        }
        if paths.is_sandboxed() || !has_live_graphical_session() {
            return;
        }
        // Bounded zero-privilege watcher: poll local stat files until Stage 2 finishes (or user
        // logs out / 35-min cap elapses), then re-sync Desktop shortcuts and emit final notice.
        let deadline = Instant::now() + Duration::from_secs(MAX_STAGE2_WATCH_SECS);
        while still_pending() {
            if Instant::now() >= deadline || !has_live_graphical_session() {
                return;
            }
            thread::sleep(Duration::from_secs(STAGE2_WATCH_POLL_SECS));
        }
        if !has_live_graphical_session() {
            return;
        }
        if let Some(ref h) = home {
            sync_localized_desktop_shortcuts_for(h, false);
        }
    }

    if paths.has_failures() || !paths.is_done("native") {
        if is_zh {
            send_desktop_notify(
                Some("critical"),
                "dialog-information",
                "部分软件待联网补齐",
                "请先连上 Wi-Fi（或完成校园网网页登录），然后双击桌面上的「继续完成 GoForLinux 软件安装」图标一键补装。",
            );
        } else {
            send_desktop_notify(
                Some("critical"),
                "dialog-information",
                "Some GoForLinux apps are waiting for internet",
                "Connect to Wi-Fi (or sign in to your captive portal), then launch 'Finish GoForLinux Setup' on your Desktop.",
            );
        }
        return;
    }

    if paths.state_dir.join("nvidia-mok-pending").exists() && !command_exists("nvidia-smi") {
        if !mok_seen_file.is_file() {
            let _ = fs::create_dir_all(&cache_dir);
            let _ = fs::write(&mok_seen_file, b"");
            let (title, body) = format_nvidia_mok_desktop_notice(is_zh);
            send_desktop_notify(Some("critical"), "dialog-information", title, body);
        }
        return;
    }

    let _ = fs::create_dir_all(&cache_dir);
    let _ = fs::write(&seen_file, b"");
    let guided_names: Vec<String> = meta
        .as_ref()
        .map(|m| m.online_guided.iter().map(|g| g.name.clone()).collect())
        .unwrap_or_default();
    let (title, body) = format_completion_desktop_notice(is_zh, &guided_names);
    send_desktop_notify(None, "emblem-default", title, &body);
}

fn format_nvidia_mok_desktop_notice(is_zh: bool) -> (&'static str, &'static str) {
    if is_zh {
        (
            "软件与输入法已就绪 · NVIDIA 独显待签名启用",
            "主板已开启 Secure Boot：请双击桌面上的「一键配置 NVIDIA 独显驱动 (Secure Boot MOK 向导)」或在终端运行 gfl-setup-nvidia-mok（底层调用 ubuntu-drivers install）完成一次蓝屏密钥注册。",
        )
    } else {
        (
            "Apps Ready · NVIDIA Driver Needs Secure Boot MOK",
            "UEFI Secure Boot is enabled: launch 'Setup NVIDIA Driver (Secure Boot Guide)' on your Desktop or run 'gfl-setup-nvidia-mok' (runs ubuntu-drivers install) to enroll your local MOK key.",
        )
    }
}

fn format_nvidia_mok_doctor_tip() -> &'static str {
    "Secure Boot is ON. Run 'gfl-setup-nvidia-mok' (or 'sudo ubuntu-drivers install') to enroll MOK & enable NVIDIA driver."
}

#[derive(Debug, Serialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub distro_id: String,
    pub os_pretty: String,
    pub kernel: String,
    pub region: String,
    pub locale: String,
    pub ime: String,
    pub secure_boot: String,
    pub rtc_clock: String,
    pub windows_boot_manager: String,
    pub gpu: String,
    pub gpus: Vec<PciGpuInfo>,
    pub nvidia_mok_pending: bool,
    pub vm_max_map_count: u64,
    pub gamemode_group_member: bool,
    pub dev_toolchain: bool,
    pub container_runtime: String,
    pub container_ready: bool,
    pub ssh_server_enabled: bool,
    pub ssh_keys_count: usize,
    pub native_done: bool,
    pub firstboot_done: bool,
    pub flatpak_apps_installed: usize,
    pub failed_count: usize,
    pub failed_items: String,
    pub offline_cache_used: bool,
    pub receipt_present: bool,
    pub receipt_path: String,
    pub online_guided_apps: Vec<String>,
    pub recipe_share_url: String,
}

fn detect_os_pretty(paths: &AgentPaths, fallback: &str) -> String {
    if let Ok(raw) = fs::read_to_string(paths.root_path("/etc/os-release")) {
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
                return rest.trim_matches('"').to_string();
            }
        }
    }
    fallback.to_string()
}

fn detect_kernel() -> String {
    if let Ok(raw) = fs::read_to_string("/proc/sys/kernel/osrelease") {
        let s = raw.trim();
        if !s.is_empty() {
            return s.to_string();
        }
    }
    "unknown".to_string()
}

fn detect_rtc_mode(paths: &AgentPaths) -> &'static str {
    if let Ok(raw) = fs::read_to_string(paths.root_path("/etc/adjtime")) {
        for line in raw.lines() {
            match line.trim() {
                "LOCAL" => return "LOCAL",
                "UTC" => return "UTC",
                _ => {}
            }
        }
    }
    "unknown"
}

fn detect_windows_efi(paths: &AgentPaths) -> &'static str {
    for rel in [
        "/boot/efi/EFI/Microsoft/Boot/bootmgfw.efi",
        "/efi/EFI/Microsoft/Boot/bootmgfw.efi",
    ] {
        if paths.root_path(rel).is_file() {
            return "present";
        }
    }
    "not_detected"
}

fn detect_max_map_count(paths: &AgentPaths) -> u64 {
    if !paths.is_sandboxed()
        && let Ok(raw) = fs::read_to_string("/proc/sys/vm/max_map_count")
        && let Ok(v) = raw.trim().parse::<u64>()
    {
        return v;
    }
    if let Ok(raw) = fs::read_to_string(paths.root_path("/etc/sysctl.d/99-goforlinux-gaming.conf"))
    {
        for line in raw.lines() {
            if let Some(rest) = line.trim().strip_prefix("vm.max_map_count")
                && let Some((_, val)) = rest.split_once('=')
                && let Ok(v) = val.trim().parse::<u64>()
            {
                return v;
            }
        }
    }
    65530
}

fn user_in_group(username: &str, group: &str) -> bool {
    if username.is_empty() || !command_exists("id") {
        return false;
    }
    Command::new("id")
        .args(["-nG", username])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .any(|g| g == group)
        })
}

fn detect_container_ready(paths: &AgentPaths, meta: Option<&TargetPlanMeta>) -> bool {
    let Some(m) = meta else {
        return true;
    };
    match m.container_runtime {
        ContainerRuntime::None => true,
        ContainerRuntime::PodmanRootless => {
            let subuid = fs::read_to_string(paths.root_path("/etc/subuid")).unwrap_or_default();
            let has_subuid = subuid
                .lines()
                .any(|l| l.starts_with(&format!("{}:", m.username)));
            has_subuid && (paths.is_sandboxed() || command_exists("podman"))
        }
        ContainerRuntime::Docker => {
            if paths.is_sandboxed() {
                paths.is_done("step-container-runtime")
            } else {
                let is_active = |unit: &str| {
                    command_exists("systemctl")
                        && Command::new("systemctl")
                            .args(["is-active", "--quiet", unit])
                            .status()
                            .is_ok_and(|s| s.success())
                };
                command_exists("docker")
                    && user_in_group(&m.username, "docker")
                    && (is_active("docker.service") || is_active("docker.socket"))
            }
        }
    }
}

fn detect_dev_toolchain_present(paths: &AgentPaths) -> bool {
    if paths.is_sandboxed() {
        paths.root_path("/usr/bin/gcc").is_file()
            || paths.root_path("/usr/bin/cc").is_file()
            || paths.root_path("/usr/bin/clang").is_file()
    } else {
        command_exists("gcc") || command_exists("cc") || command_exists("clang")
    }
}

pub fn build_doctor_report(
    paths: &AgentPaths,
    sys_efi_dir: &Path,
    sys_pci_dir: &Path,
) -> DoctorReport {
    let meta = paths.load_meta().ok();
    let distro_id = meta
        .as_ref()
        .map(|m| m.distro_id.clone())
        .unwrap_or_else(|| "unknown".into());
    let os_pretty = detect_os_pretty(paths, &distro_id);
    let kernel = detect_kernel();
    let sb_state = detect_secure_boot(sys_efi_dir);
    let rtc_clock = detect_rtc_mode(paths).to_string();
    let windows_boot_manager = detect_windows_efi(paths).to_string();
    let gpus = detect_pci_gpus(sys_pci_dir);
    let gpu = if gpus.is_empty() {
        "n/a".to_string()
    } else {
        gpus.iter()
            .map(|g| {
                format!(
                    "{} {} [{}:{}] (driver: {})",
                    g.bdf,
                    g.vendor_label,
                    g.vendor.trim_start_matches("0x"),
                    g.device.trim_start_matches("0x"),
                    g.driver
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    };

    let vm_max_map_count = detect_max_map_count(paths);
    let username = meta.as_ref().map(|m| m.username.as_str()).unwrap_or("");
    let gamemode_group_member = !paths.is_sandboxed() && user_in_group(username, "gamemode");
    let container_runtime = meta
        .as_ref()
        .map(|m| m.container_runtime.as_str().to_string())
        .unwrap_or_else(|| "none".into());
    let container_ready = detect_container_ready(paths, meta.as_ref());
    let receipt_usr = paths.root_path("/usr/share/goforlinux/setup-receipt.html");
    let (receipt_present, receipt_path) = if receipt_usr.is_file() {
        (true, "/usr/share/goforlinux/setup-receipt.html".into())
    } else {
        (false, String::new())
    };

    let native_done = paths.is_done("native");
    let firstboot_done = paths.is_done("firstboot");
    let offline_cache_used = paths.is_done("offline-cache-used");

    let nvidia_mok_pending = paths.state_dir.join("nvidia-mok-pending").exists()
        && (paths.is_sandboxed() || !command_exists("nvidia-smi"));

    let failures = paths.failures();
    let failed_count = failures.len();
    let failed_items = failures.join(" ");

    let flatpak_apps_installed = if !paths.is_sandboxed() && command_exists("flatpak") {
        Command::new("flatpak")
            .args(["list", "--app", "--columns=application"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .count()
            })
            .unwrap_or(0)
    } else {
        0
    };

    let ok = native_done && failed_count == 0;

    DoctorReport {
        ok,
        distro_id,
        os_pretty,
        kernel,
        region: meta
            .as_ref()
            .map(|m| m.region.as_str().to_string())
            .unwrap_or_else(|| "unknown".into()),
        locale: meta
            .as_ref()
            .map(|m| m.locale.clone())
            .or_else(|| std::env::var("LANG").ok())
            .unwrap_or_else(|| "unknown".into()),
        ime: meta
            .as_ref()
            .map(|m| m.ime_preset.as_str().to_string())
            .unwrap_or_else(|| "none".into()),
        secure_boot: sb_state.as_str().to_string(),
        rtc_clock,
        windows_boot_manager,
        gpu,
        gpus,
        nvidia_mok_pending,
        vm_max_map_count,
        gamemode_group_member,
        dev_toolchain: detect_dev_toolchain_present(paths),
        container_runtime,
        container_ready,
        ssh_server_enabled: meta.as_ref().is_some_and(|m| m.enable_ssh_server),
        ssh_keys_count: meta.as_ref().map_or(0, |m| m.ssh_authorized_keys.len()),
        native_done,
        firstboot_done,
        flatpak_apps_installed,
        failed_count,
        failed_items,
        offline_cache_used,
        receipt_present,
        receipt_path,
        online_guided_apps: meta
            .as_ref()
            .map(|m| m.online_guided.iter().map(|g| g.name.clone()).collect())
            .unwrap_or_default(),
        recipe_share_url: meta
            .as_ref()
            .map(|m| m.recipe_share_url.clone())
            .unwrap_or_else(|| "https://beingnoability.github.io/GoForLinux/".into()),
    }
}

fn value_is_host_only_proxy(raw: &str) -> bool {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.contains("://") {
        gfl_schema::is_host_only_proxy_url(trimmed)
    } else {
        gfl_schema::is_host_only_proxy_url(&format!("http://{trimmed}"))
    }
}

fn detect_host_only_proxy_tip_with_env<F>(
    paths: &AgentPaths,
    provisioning_incomplete: bool,
    mut get_env: F,
) -> Option<String>
where
    F: FnMut(&str) -> Option<String>,
{
    // 1. Check world-readable `0644 /etc/environment.d/95-goforlinux-proxy.conf` (never reads 0600 secrets).
    let env_conf = paths.root_path("/etc/environment.d/95-goforlinux-proxy.conf");
    if let Ok(raw) = fs::read_to_string(&env_conf) {
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=')
                && matches!(
                    k.trim().to_ascii_lowercase().as_str(),
                    "http_proxy" | "https_proxy" | "all_proxy"
                )
                && value_is_host_only_proxy(v)
            {
                return Some(
                    "Host-only loopback proxy detected in /etc/environment.d/95-goforlinux-proxy.conf; remove that file and re-login (or run `sudo gfl-agent apply --stage retry`).".to_string(),
                );
            }
        }
    }
    // 2. Check active session proxy env vars ONLY when setup has pending/failed items so healthy
    //    systems running a local proxy intentionally never receive a false warning.
    if provisioning_incomplete {
        for key in [
            "http_proxy",
            "HTTP_PROXY",
            "https_proxy",
            "HTTPS_PROXY",
            "all_proxy",
            "ALL_PROXY",
        ] {
            if let Some(val) = get_env(key)
                && value_is_host_only_proxy(&val)
            {
                return Some(format!(
                    "Session environment variable `{key}` points to a host-only loopback address while setup is incomplete; verify your local proxy or run `sudo gfl-agent apply --stage retry`."
                ));
            }
        }
    }
    None
}

pub fn run_doctor(paths: &AgentPaths, json_mode: bool, sys_efi_dir: &Path, sys_pci_dir: &Path) {
    let rep = build_doctor_report(paths, sys_efi_dir, sys_pci_dir);
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&rep).unwrap_or_else(|_| "{}".into())
        );
        return;
    }

    let meta = paths.load_meta().ok();
    println!("============================================================");
    println!(" GoForLinux System Health Report (gfl-doctor)");
    println!("============================================================");
    println!(" OS / Kernel       : {} ({})", rep.os_pretty, rep.kernel);
    println!(
        " Profile / Locale  : region={} | locale={} | ime={}",
        rep.region, rep.locale, rep.ime
    );
    println!(
        " Firmware / Boot   : SecureBoot={} | RTC={} | WindowsEFI={}",
        rep.secure_boot, rep.rtc_clock, rep.windows_boot_manager
    );
    println!(
        " GPU / Gaming      : {} | vm.max_map_count={} | gamemode_group={}",
        rep.gpu, rep.vm_max_map_count, rep.gamemode_group_member
    );
    println!(
        " Dev / Containers  : toolchain={} | container={} (ready={}) | sshd={} (keys={})",
        rep.dev_toolchain,
        rep.container_runtime,
        rep.container_ready,
        rep.ssh_server_enabled,
        rep.ssh_keys_count
    );
    println!(
        " Provisioning      : native={} | firstboot={} | flatpaks={}",
        rep.native_done, rep.firstboot_done, rep.flatpak_apps_installed
    );
    if rep.failed_count > 0 {
        println!(
            " Pending / Failed  : {} item(s) -> {}",
            rep.failed_count, rep.failed_items
        );
        println!(
            " Action            : Connect to Wi-Fi and run: sudo gfl-agent apply --stage retry"
        );
    } else if rep.native_done {
        println!(" Status            : [OK] All GoForLinux provisioning steps are healthy.");
    } else {
        println!(
            " Status            : [IN PROGRESS] Background provisioning has not completed yet."
        );
    }
    if rep.nvidia_mok_pending {
        println!(" NVIDIA Tip        : {}", format_nvidia_mok_doctor_tip());
    }
    if let Some(proxy_tip) =
        detect_host_only_proxy_tip_with_env(paths, rep.failed_count > 0 || !rep.native_done, |k| {
            std::env::var(k).ok()
        })
    {
        println!(" Proxy Tip         : {proxy_tip}");
    }
    if meta.as_ref().is_some_and(|m| m.gaming_ready) && rep.windows_boot_manager == "present" {
        println!(
            " Steam NTFS Tip    : Sharing a Windows NTFS Steam drive? Run 'gfl-ntfs-steam-helper --interactive' first."
        );
    }
    if rep.receipt_present {
        println!(" Setup Receipt QR  : xdg-open {}", rep.receipt_path);
    }
    if !rep.online_guided_apps.is_empty() {
        println!(
            " Guided Downloads  : {} (open Desktop 'GoForLinux Official App Downloads' or xdg-open /usr/share/goforlinux/setup-receipt.html)",
            rep.online_guided_apps.join(", ")
        );
    }
    println!(" Clone Recipe URL  : {}", rep.recipe_share_url);
    println!("============================================================");
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use gfl_schema::{DistroFamily, ImePreset, RegionProfile};

    #[test]
    fn doctor_and_desktop_check_work_with_only_0644_plan_meta_without_secrets() {
        let d = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(d.path().to_path_buf()), None, None);
        let meta = TargetPlanMeta {
            schema_version: 2,
            gfl_version: "2.0.0".into(),
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            family: DistroFamily::Ubuntu,
            dualboot_safe: true,
            ubuntu_codename: "resolute".into(),
            region: RegionProfile::Cn,
            username: "alex".into(),
            display_name: "Alex".into(),
            hostname: "alex-linux".into(),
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
            dev_toolchain: true,
            container_runtime: ContainerRuntime::PodmanRootless,
            recipe_share_url: "https://beingnoability.github.io/GoForLinux/#r=demo".into(),
            auto_login: false,
            enable_ssh_server: true,
            ssh_authorized_keys: vec!["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAItest alex@pc".into()],
            use_mirrors: true,
            pkg_mirrors: vec![],
            flathub_mirrors: vec![],
            apt_packages: vec![],
            online_apt_packages: vec![],
            vendor_apt_repos: vec![],
            flatpak_ids: vec![],
            needs_ffmpeg_full: false,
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
        };
        crate::sys::write_file_mode(
            &paths.plan_meta_path(),
            serde_json::to_string_pretty(&meta).unwrap().as_bytes(),
            0o644,
        )
        .unwrap();
        // Deliberately DO NOT create `plan-secrets.json` (simulating non-root user unable to read 0600 secrets).
        fs::create_dir_all(paths.root_path("/etc/sysctl.d")).unwrap();
        fs::write(
            paths.root_path("/etc/sysctl.d/99-goforlinux-gaming.conf"),
            "vm.max_map_count = 2147483642\n",
        )
        .unwrap();
        fs::write(paths.root_path("/etc/adjtime"), "0.0 0 0.0\n0\nLOCAL\n").unwrap();
        fs::write(paths.root_path("/etc/subuid"), "alex:100000:65536\n").unwrap();

        let efi_dir = d.path().join("efi");
        let pci_dir = d.path().join("pci");
        fs::create_dir_all(pci_dir.join("0000:01:00.0")).unwrap();
        fs::write(pci_dir.join("0000:01:00.0/class"), "0x030000\n").unwrap();
        fs::write(pci_dir.join("0000:01:00.0/vendor"), "0x10de\n").unwrap();
        fs::write(pci_dir.join("0000:01:00.0/device"), "0x2684\n").unwrap();

        let rep = build_doctor_report(&paths, &efi_dir, &pci_dir);
        assert_eq!(rep.distro_id, "ubuntu-26.04-lts-desktop");
        assert_eq!(rep.region, "cn");
        assert_eq!(rep.rtc_clock, "LOCAL");
        assert_eq!(rep.vm_max_map_count, 2147483642);
        assert!(rep.container_ready);
        assert_eq!(rep.ssh_keys_count, 1);
        assert_eq!(rep.gpus.len(), 1);
        assert_eq!(rep.gpus[0].vendor_label, "NVIDIA");
        assert!(
            !rep.dev_toolchain,
            "doctor must report actual toolchain presence, not echo meta"
        );

        // `desktop-check` also must not panic or require `plan-secrets.json`.
        run_desktop_check(&paths);
    }

    #[test]
    fn doctor_proxy_tip_detects_env_d_loopback_and_avoids_false_alarm_on_healthy_local_clash() {
        let d = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(d.path().to_path_buf()), None, None);

        // Healthy system (`incomplete = false`) with local Clash env -> NO warning!
        assert!(
            detect_host_only_proxy_tip_with_env(&paths, false, |k| {
                (k == "http_proxy").then(|| "127.0.0.1:7890".to_string())
            })
            .is_none()
        );

        // Incomplete/failed system with schemeless loopback env -> redacted warning (no value echoed)!
        let env_tip = detect_host_only_proxy_tip_with_env(&paths, true, |k| {
            (k == "HTTPS_PROXY").then(|| "http://u:SecretPass@127.0.0.1:7890".to_string())
        })
        .expect("expected proxy tip on failed setup with loopback env");
        assert!(env_tip.contains("HTTPS_PROXY"));
        assert!(!env_tip.contains("SecretPass"));

        // `/etc/environment.d/95-goforlinux-proxy.conf` with loopback -> always warns even when healthy!
        crate::sys::write_file_mode(
            &paths.root_path("/etc/environment.d/95-goforlinux-proxy.conf"),
            b"# Managed by GoForLinux\nHTTPS_PROXY=http://127.0.0.1:7890\n",
            0o644,
        )
        .unwrap();
        let conf_tip = detect_host_only_proxy_tip_with_env(&paths, false, |_| None)
            .expect("expected proxy tip for 95-goforlinux-proxy.conf loopback");
        assert!(conf_tip.contains("95-goforlinux-proxy.conf"));
    }

    #[test]
    fn nvidia_mok_guidance_uses_ubuntu_drivers_contract() {
        let (_, ubuntu_en) = format_nvidia_mok_desktop_notice(false);
        let (_, ubuntu_zh) = format_nvidia_mok_desktop_notice(true);
        assert!(ubuntu_en.contains("ubuntu-drivers install"));
        assert!(ubuntu_zh.contains("ubuntu-drivers install"));

        let ub_tip = format_nvidia_mok_doctor_tip();
        assert!(ub_tip.contains("ubuntu-drivers install"));
    }

    #[test]
    fn background_setup_pending_covers_stage1_stage2_armed_failed_and_crashed_states() {
        let d = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(d.path().to_path_buf()), None, None);

        // 1. Stage 1 still running -> pending
        assert!(is_background_setup_pending(&paths, false));

        // 2. Stage 1 finished & crashed with orphaned unit file (NO wants link) -> NOT pending
        paths.mark_done("firstboot");
        let unit = paths.root_path("/etc/systemd/system/gfl-online-finish.service");
        crate::sys::write_file_mode(&unit, b"[Unit]\n", 0o644).unwrap();
        assert!(!is_background_setup_pending(&paths, false));

        // 3. Stage 2 armed (unit file + multi-user.target.wants entry) -> pending
        let wants = paths.root_path("/etc/systemd/system/multi-user.target.wants");
        fs::create_dir_all(&wants).unwrap();
        let want_entry = wants.join("gfl-online-finish.service");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&unit, &want_entry).unwrap();
        #[cfg(not(unix))]
        fs::write(&want_entry, b"").unwrap();
        assert!(is_background_setup_pending(&paths, false));

        // 4. Stage 2 failed -> NOT pending (surface retry banner!)
        assert!(!is_background_setup_pending(&paths, true));

        // 5. Stage 2 completed (`online-finish.done` set) -> NOT pending
        paths.mark_done("online-finish");
        assert!(!is_background_setup_pending(&paths, false));
    }

    #[test]
    fn guided_apps_shortcut_is_created_once_respects_user_deletion_and_escapes_pango() {
        let d = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(d.path().to_path_buf()), None, None);
        let home = d.path().join("home/alex");
        let cache = home.join(".cache");
        fs::create_dir_all(home.join(".config")).unwrap();
        fs::write(
            home.join(".config/user-dirs.dirs"),
            "XDG_DESKTOP_DIR=\"$HOME/桌面\"\n",
        )
        .unwrap();

        let mut meta = crate::apply::tests::sample_meta();
        meta.online_guided = vec![
            gfl_schema::OnlineGuidedAppPlan {
                id: "qq".into(),
                name: "QQ".into(),
                official_url: "https://im.qq.com/linuxqq/".into(),
            },
            gfl_schema::OnlineGuidedAppPlan {
                id: "wechat".into(),
                name: "WeChat <Beta> & More".into(),
                official_url: "https://linux.weixin.qq.com/".into(),
            },
        ];

        ensure_guided_apps_desktop_shortcut(&paths, &meta, &home, &cache);
        let shortcut = home.join("桌面/goforlinux-guided-apps.desktop");
        assert!(shortcut.is_file());
        let body = fs::read_to_string(&shortcut).unwrap();
        assert!(body.contains("Exec=xdg-open /usr/share/goforlinux/setup-receipt.html\n"));
        assert!(body.contains("Name[zh_CN]=GoForLinux 官方软件下载引导\n"));
        assert!(cache.join("goforlinux-guided-shortcut.created").is_file());

        // User deletes the shortcut -> sentinel prevents recreating it on next login!
        fs::remove_file(&shortcut).unwrap();
        ensure_guided_apps_desktop_shortcut(&paths, &meta, &home, &cache);
        assert!(!shortcut.exists());

        // Completion toast must explicitly name Pango-escaped guided apps (never claim all installed).
        let guided_names: Vec<String> = meta.online_guided.iter().map(|g| g.name.clone()).collect();
        let (zh_title, zh_body) = format_completion_desktop_notice(true, &guided_names);
        assert!(zh_title.contains("尚有官网引导软件待下载"));
        assert!(zh_body.contains("QQ、WeChat &lt;Beta&gt; &amp; More"));
        assert!(zh_body.contains("GoForLinux 官方软件下载引导"));
        let (_, en_body) = format_completion_desktop_notice(false, &guided_names);
        assert!(en_body.contains("WeChat &lt;Beta&gt; &amp; More"));
        assert!(en_body.contains("GoForLinux Official App Downloads"));
    }
}
