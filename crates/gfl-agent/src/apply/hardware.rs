use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use gfl_schema::TargetPlanMeta;

use super::mirrors::ensure_rpmfusion;
use super::pkg::{apt_install, apt_install_each, dnf_install_each, dnf_run, enable_i386_ubuntu};
use super::{TargetOsKind, app_launcher_dir};
use crate::sys::{
    AgentPaths, ProxyPolicy, SecureBootState, chown_recursive_if_root, command_exists,
    current_euid, detect_secure_boot, ensure_etc_group_entry, group_exists, has_pci_vendor,
    is_in_chroot, lookup_passwd_user, resolve_online_proxy_policy, resolve_user_desktop_dir,
    run_logged, run_logged_net, verify_no_symlinks_under, write_file_mode, write_user_file,
};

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

fn enable_nvidia_power_units(paths: &AgentPaths) {
    if !command_exists("systemctl") {
        return;
    }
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

fn read_running_kernel_release() -> Option<String> {
    if let Ok(s) = fs::read_to_string("/proc/sys/kernel/osrelease") {
        let trimmed = s.trim().to_string();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    Command::new("uname")
        .arg("-r")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Extract the Ubuntu kernel flavor suffix from `uname -r` (e.g. `"6.19.0-15-generic"` ->
/// `"generic"`, `"6.14.0-24-lowlatency"` -> `"lowlatency"`).
pub(super) fn ubuntu_kernel_flavor(kernel_release: &str) -> Option<&str> {
    let mut parts = kernel_release.splitn(3, '-');
    let _ver = parts.next()?;
    let _abi = parts.next()?;
    let flavor = parts.next()?.trim();
    (!flavor.is_empty()).then_some(flavor)
}

fn query_available_ubuntu_signed_nvidia_modules(kernel_release: &str) -> Vec<String> {
    if kernel_release.is_empty() || !command_exists("apt-cache") {
        return Vec::new();
    }
    let out = Command::new("apt-cache")
        .args(["pkgnames", "linux-modules-nvidia-"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let exact_suffix = format!("-{kernel_release}");
    let flavor_suffix = ubuntu_kernel_flavor(kernel_release).map(|f| format!("-{f}"));
    let flavor_hwe_prefix = ubuntu_kernel_flavor(kernel_release).map(|f| format!("-{f}-hwe-"));
    out.lines()
        .map(str::trim)
        .filter(|pkg| {
            pkg.ends_with(&exact_suffix)
                || flavor_suffix.as_deref().is_some_and(|s| pkg.ends_with(s))
                || flavor_hwe_prefix
                    .as_deref()
                    .is_some_and(|p| pkg.contains(p))
        })
        .map(String::from)
        .collect()
}

/// Under UEFI Secure Boot on Ubuntu, prefer Canonical's pre-signed `linux-modules-nvidia-*`
/// kernel module package matching the running kernel (plus its flavor tracking metapackage, e.g.
/// `linux-modules-nvidia-590-open-generic`, so future kernel security updates stay signed) over
/// unsigned `nvidia-dkms-*` builds that would fail signature verification on reboot.
pub(super) fn select_ubuntu_signed_nvidia_pkgs(
    drivers_list_output: &str,
    kernel_release: &str,
    available_signed_modules: &[String],
) -> Option<Vec<String>> {
    if kernel_release.is_empty() || available_signed_modules.is_empty() {
        return None;
    }
    let mut candidates: Vec<(String, Option<String>)> = drivers_list_output
        .lines()
        .filter_map(|line| {
            let pkg = line.split([',', ' ', '\t']).next()?.trim();
            pkg.strip_prefix("nvidia-driver-")?;
            // Real `ubuntu-drivers list` prints:
            // `nvidia-driver-570-open, (kernel modules provided by linux-modules-nvidia-570-open-generic)`
            let hinted_meta = line
                .split_once("provided by ")
                .and_then(|(_, rest)| rest.split([')', ',', ' ', '\t']).next())
                .map(str::trim)
                .filter(|s| s.starts_with("linux-modules-nvidia-"))
                .map(String::from);
            Some((pkg.to_string(), hinted_meta))
        })
        .collect();
    // Prefer higher driver branch versions and `-open` variants when tied.
    candidates.sort_by(|(a, _), (b, _)| {
        let parse = |s: &str| -> (u32, bool) {
            let rest = s.strip_prefix("nvidia-driver-").unwrap_or("");
            let ver = rest
                .split('-')
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(0);
            (ver, rest.contains("-open"))
        };
        parse(b).cmp(&parse(a))
    });

    let flavor = ubuntu_kernel_flavor(kernel_release);
    for (driver_pkg, hinted_meta) in candidates {
        let Some(branch) = driver_pkg.strip_prefix("nvidia-driver-") else {
            continue;
        };
        let exact_mod = format!("linux-modules-nvidia-{branch}-{kernel_release}");
        if available_signed_modules.iter().any(|m| m == &exact_mod) {
            let mut pkgs = vec![exact_mod];
            // Include the flavor tracking metapackage (preferring ubuntu-drivers' own hint, e.g.
            // `-generic-hwe-26.04`, then `linux-modules-nvidia-<branch>-<flavor>`) whenever
            // available in APT so kernel security upgrades automatically pull signed modules.
            let fallback_meta = flavor.map(|f| format!("linux-modules-nvidia-{branch}-{f}"));
            let tracking_meta = hinted_meta
                .filter(|m| available_signed_modules.iter().any(|a| a == m))
                .or_else(|| {
                    fallback_meta.filter(|m| available_signed_modules.iter().any(|a| a == m))
                });
            if let Some(meta_pkg) = tracking_meta
                && !pkgs.contains(&meta_pkg)
            {
                pkgs.push(meta_pkg);
            }
            pkgs.push(driver_pkg);
            return Some(pkgs);
        }
    }
    None
}

fn install_nvidia_mok_launcher(paths: &AgentPaths, meta: &TargetPlanMeta, is_ubuntu: bool) {
    let comment_en = if is_ubuntu {
        "Interactive MOK enrollment wizard for installing NVIDIA drivers on Ubuntu with Secure Boot"
    } else {
        "Interactive MOK enrollment wizard for installing NVIDIA drivers on Fedora with Secure Boot"
    };
    let desktop_entry = format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=Setup NVIDIA Driver (Secure Boot Guide)\n\
Name[zh_CN]=一键配置 NVIDIA 独显驱动 (Secure Boot MOK 向导)\n\
Comment={comment_en}\n\
Comment[zh_CN]=在不关闭主板 Secure Boot 的前提下引导注册 MOK 密钥并安装 NVIDIA 独显驱动\n\
Exec=/usr/local/bin/gfl-setup-nvidia-mok\n\
Icon=dialog-information\n\
Terminal=true\n\
Categories=System;Settings;\n"
    );
    let _ = write_file_mode(
        &paths.root_path("/usr/share/applications/goforlinux-nvidia-sb.desktop"),
        desktop_entry.as_bytes(),
        0o644,
    );
    if let Some((uid, gid, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username)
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
}

pub(super) fn setup_gpu_drivers(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    let kind = TargetOsKind::from_meta(meta);
    if kind.is_atomic() {
        return true;
    }
    // Pure sysfs PCI vendor check (0x10de = NVIDIA): zero `lspci | grep -q` SIGPIPE bug!
    if !has_pci_vendor(Path::new("/sys/bus/pci/devices"), "0x10de") {
        paths.log("no NVIDIA GPU detected; open-source drivers already active");
        return true;
    }
    match kind {
        TargetOsKind::FedoraAtomic => true,
        TargetOsKind::Ubuntu => match detect_secure_boot(Path::new("/sys/firmware/efi")) {
            SecureBootState::Unknown => {
                paths.log("Secure Boot state undetectable in chroot; deferring Ubuntu NVIDIA check to first boot");
                false
            }
            SecureBootState::Disabled | SecureBootState::LegacyBios => {
                if !command_exists("ubuntu-drivers")
                    && !apt_install(paths, &["ubuntu-drivers-common"], policy)
                {
                    return false;
                }
                let direct_apt_cfg = if matches!(policy, ProxyPolicy::DirectOnly) {
                    let p = paths.state_dir.join("tmp-direct-apt.conf");
                    let _ = write_file_mode(
                        &p,
                        b"Acquire::http::Proxy \"false\";\nAcquire::https::Proxy \"false\";\n",
                        0o600,
                    );
                    Some(p)
                } else {
                    None
                };
                let direct_cfg_str = direct_apt_cfg
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned());
                let mut extra_env: Vec<(&str, &str)> = vec![("DEBIAN_FRONTEND", "noninteractive")];
                if let Some(ref cfg) = direct_cfg_str {
                    extra_env.push(("APT_CONFIG", cfg.as_str()));
                }
                let ok = run_logged_net(paths, "ubuntu-drivers", &["install"], &extra_env, policy);
                if let Some(ref p) = direct_apt_cfg {
                    let _ = fs::remove_file(p);
                }
                if !ok {
                    return false;
                }
                let _ = fs::remove_file(paths.state_dir.join("nvidia-mok-pending"));
                enable_nvidia_power_units(paths);
                true
            }
            SecureBootState::Enabled => {
                if !command_exists("ubuntu-drivers")
                    && !apt_install(paths, &["ubuntu-drivers-common"], policy)
                {
                    return false;
                }
                let kernel_rel = read_running_kernel_release().unwrap_or_default();
                let drivers_out = Command::new("ubuntu-drivers")
                    .arg("list")
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .unwrap_or_default();
                let avail_signed = query_available_ubuntu_signed_nvidia_modules(&kernel_rel);
                if let Some(pkgs) =
                    select_ubuntu_signed_nvidia_pkgs(&drivers_out, &kernel_rel, &avail_signed)
                {
                    let pkg_refs: Vec<&str> = pkgs.iter().map(String::as_str).collect();
                    paths.log(&format!(
                        "NVIDIA + Secure Boot ON (Ubuntu): installing Canonical pre-signed packages: {}",
                        pkg_refs.join(" ")
                    ));
                    if !apt_install(paths, &pkg_refs, policy) {
                        return false;
                    }
                    let _ = fs::remove_file(paths.state_dir.join("nvidia-mok-pending"));
                    enable_nvidia_power_units(paths);
                    true
                } else {
                    if !command_exists("nvidia-smi") {
                        let _ = fs::create_dir_all(&paths.state_dir);
                        let _ = fs::write(paths.state_dir.join("nvidia-mok-pending"), b"");
                    }
                    let guide = paths.root_path("/usr/share/goforlinux/NVIDIA-SECURE-BOOT.txt");
                    let _ = write_file_mode(
                        &guide,
                        b"GoForLinux detected an NVIDIA GPU on Ubuntu with UEFI Secure Boot enabled,\nbut no pre-signed Canonical `linux-modules-nvidia-*` package matched the running kernel.\nTo avoid an unsigned DKMS black screen on reboot, run `gfl-setup-nvidia-mok` (or `sudo ubuntu-drivers install`) or click the Desktop shortcut to enroll a local MOK key interactively.\n",
                        0o644,
                    );
                    install_nvidia_mok_launcher(paths, meta, true);
                    paths.log("NVIDIA + Secure Boot ON (Ubuntu): no pre-signed linux-modules-nvidia-* matched running kernel; skipped unsigned DKMS fallback and wrote MOK wizard launcher & notice");
                    true
                }
            }
        },
        TargetOsKind::FedoraMutable => match detect_secure_boot(Path::new("/sys/firmware/efi")) {
            SecureBootState::Unknown => {
                paths.log("Secure Boot state undetectable in chroot; deferring NVIDIA check to first boot");
                false
            }
            SecureBootState::Disabled | SecureBootState::LegacyBios => {
                if !ensure_rpmfusion(paths, meta, policy) {
                    return false;
                }
                if !dnf_run(
                    paths,
                    &["install", "akmod-nvidia", "xorg-x11-drv-nvidia-cuda"],
                    policy,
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
                install_nvidia_mok_launcher(paths, meta, false);
                paths.log("NVIDIA + Secure Boot ON: wrote MOK wizard launcher & guide");
                true
            }
        },
    }
}

pub(super) fn setup_gaming(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_sandboxed() {
        sync_gamemode_group(paths, meta);
        return true;
    }
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => {
            sync_gamemode_group(paths, meta);
            true
        }
        TargetOsKind::Ubuntu => {
            if !enable_i386_ubuntu(paths, policy) {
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
                policy,
            ) {
                return false;
            }
            let _ = apt_install_each(paths, &["mangohud", "steam-devices"], policy);
            sync_gamemode_group(paths, meta);
            true
        }
        TargetOsKind::FedoraMutable => {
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
                policy,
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
                policy,
            ) {
                return false;
            }
            let _ = ensure_rpmfusion(paths, meta, policy);
            let _ = dnf_install_each(paths, &["steam-devices"], policy);
            sync_gamemode_group(paths, meta);
            true
        }
    }
}

/// Interactive NVIDIA + Secure Boot MOK enrollment wizard (`gfl-setup-nvidia-mok`),
/// dispatched by distro family (`Ubuntu` -> `ubuntu-drivers install`, `Fedora` -> RPM Fusion +
/// `kmodgenca`/`mokutil`/`akmods`).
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
    let policy = resolve_online_proxy_policy(paths, meta.as_ref(), &secrets);

    let is_ubuntu = match meta.as_ref() {
        Some(m) => TargetOsKind::from_meta(m) == TargetOsKind::Ubuntu,
        None => {
            paths.root_path("/etc/debian_version").is_file() || command_exists("ubuntu-drivers")
        }
    };
    if is_ubuntu {
        println!("============================================================");
        println!(" GoForLinux — Ubuntu NVIDIA + Secure Boot MOK Setup Wizard");
        println!("============================================================");
        println!(
            " [EN] Launching Ubuntu's interactive NVIDIA driver installer (`ubuntu-drivers install`)."
        );
        println!(
            " [EN] When prompted, set a one-time MOK password, then reboot and choose 'Enroll MOK'."
        );
        println!(
            " [中] 正在运行 Ubuntu 官方交互式 NVIDIA 驱动安装向导（ubuntu-drivers install）。"
        );
        println!(
            " [中] 若提示设置一次性 MOK 密码，请牢记并在重启后的蓝色界面选择 Enroll MOK 完成注册。\n"
        );
        let _ = io::stdout().flush();

        if !command_exists("ubuntu-drivers")
            && !apt_install(paths, &["ubuntu-drivers-common"], &policy)
        {
            return Err("failed to install ubuntu-drivers-common".into());
        }
        let mut cmd = Command::new("ubuntu-drivers");
        cmd.arg("install");
        crate::sys::apply_proxy_policy(&mut cmd, &policy, true);
        let st = cmd
            .status()
            .map_err(|e| format!("failed to run ubuntu-drivers install: {e}"))?;
        if !st.success() {
            return Err(format!("ubuntu-drivers install exited with status {st}"));
        }
        enable_nvidia_power_units(paths);
        let _ = fs::remove_file(paths.state_dir.join("nvidia-mok-pending"));
        println!("\n [OK] Ready! Reboot your PC now to enroll your MOK key and activate NVIDIA.");
        let _ = io::stdout().flush();
        return Ok(());
    }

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
        let _ = ensure_rpmfusion(paths, m, &policy);
    }
    if !dnf_run(
        paths,
        &["install", "kmodtool", "akmods", "mokutil", "openssl"],
        &policy,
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
        &policy,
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
