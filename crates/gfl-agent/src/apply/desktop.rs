use std::fs;
use std::path::Path;
use std::process::Command;

use gfl_schema::{RegionProfile, TargetPlanMeta};

use super::TargetOsKind;
use super::mirrors::ensure_rpmfusion;
use super::pkg::{apt_install, apt_install_each, dnf_run};
use crate::sys::{
    AgentPaths, ProxyPolicy, command_exists, has_pci_vendor, is_in_chroot, run_logged,
    write_file_mode,
};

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

pub(super) fn dconf_write(
    paths: &AgentPaths,
    allow_apt_install: bool,
    name: &str,
    content: &str,
    policy: &ProxyPolicy,
) -> bool {
    if !paths.is_sandboxed() && !command_exists("dconf") {
        if allow_apt_install {
            let _ = apt_install(paths, &["dconf-cli"], policy);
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
    policy: &ProxyPolicy,
) -> bool {
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => {
            if paths.root_path("/etc/dconf").is_dir()
                && !paths.root_path("/usr/bin/startplasma-wayland").is_file()
            {
                let _ = dconf_write(
                    paths,
                    false,
                    "20-goforlinux-layout",
                    "[org/gnome/desktop/wm/preferences]\nbutton-layout='appmenu:minimize,maximize,close'",
                    policy,
                );
            }
            true
        }
        TargetOsKind::Ubuntu => dconf_write(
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
            policy,
        ),
        TargetOsKind::FedoraMutable => true, // KDE Plasma already uses bottom taskbar
    }
}

pub(super) fn apply_windows_like(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    apply_windows_like_inner(paths, meta, true, policy)
}

/// Offline-safe variant for `gfl-togo-early.service` (before `NetworkManager`): never runs
/// `apt-get install dconf-cli`; if `dconf` is missing, `gfl-firstboot` will complete it online.
pub(crate) fn apply_windows_like_offline(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    apply_windows_like_inner(paths, meta, false, &ProxyPolicy::DirectOnly)
}

pub fn apply_autologin(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraMutable | TargetOsKind::FedoraAtomic => {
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
            if TargetOsKind::from_meta(meta).is_atomic()
                && paths.root_path("/etc/gdm").is_dir()
                && !paths.root_path("/usr/bin/startplasma-wayland").is_file()
            {
                write_gdm_autologin(&paths.root_path("/etc/gdm/custom.conf"), &meta.username);
            }
            true
        }
        TargetOsKind::Ubuntu => {
            write_gdm_autologin(&paths.root_path("/etc/gdm3/custom.conf"), &meta.username);
            true
        }
    }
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

pub(super) fn apply_wifi_regdom(paths: &AgentPaths, meta: &TargetPlanMeta) {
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

pub(super) fn setup_language_support(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    let loc = meta.locale.split('.').next().unwrap_or("en_US");
    let short_raw = loc.split('_').next().unwrap_or("en");
    if short_raw == "en" {
        return true;
    }
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => true,
        TargetOsKind::Ubuntu => {
            let short = match loc {
                "zh_CN" | "zh_SG" => "zh-hans",
                "zh_TW" | "zh_HK" => "zh-hant",
                _ => short_raw,
            };
            if !apt_install(paths, &[&format!("language-pack-{short}")], policy) {
                return false;
            }
            let _ = apt_install_each(paths, &[&format!("language-pack-gnome-{short}")], policy);
            if command_exists("check-language-support")
                && let Ok(out) = Command::new("check-language-support")
                    .args(["-l", loc])
                    .output()
                && out.status.success()
            {
                let txt = String::from_utf8_lossy(&out.stdout);
                let extra: Vec<&str> = txt.split_whitespace().collect();
                let _ = apt_install_each(paths, &extra, policy);
            }
            true
        }
        TargetOsKind::FedoraMutable => {
            dnf_run(paths, &["install", &format!("langpacks-{loc}")], policy)
                || dnf_run(
                    paths,
                    &["install", &format!("langpacks-{short_raw}")],
                    policy,
                )
        }
    }
}

pub(super) fn setup_cjk_fonts(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => true,
        TargetOsKind::Ubuntu => apt_install(paths, &["fonts-noto-cjk"], policy),
        TargetOsKind::FedoraMutable => dnf_run(
            paths,
            &[
                "install",
                "google-noto-sans-cjk-fonts",
                "google-noto-serif-cjk-fonts",
            ],
            policy,
        ),
    }
}

pub(super) fn setup_codecs(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    let pci = Path::new("/sys/bus/pci/devices");
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => true,
        TargetOsKind::Ubuntu => {
            if !apt_install(paths, &["ubuntu-restricted-addons"], policy) {
                return false;
            }
            let _ = apt_install_each(paths, &["libavcodec-extra", "gstreamer1.0-vaapi"], policy);
            true
        }
        TargetOsKind::FedoraMutable => {
            if !ensure_rpmfusion(paths, meta, policy) {
                return false;
            }
            if !dnf_run(
                paths,
                &["swap", "ffmpeg-free", "ffmpeg", "--allowerasing"],
                policy,
            ) {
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
                policy,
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
                    policy,
                );
                let _ = dnf_run(
                    paths,
                    &[
                        "swap",
                        "mesa-vdpau-drivers",
                        "mesa-vdpau-drivers-freeworld",
                        "--allowerasing",
                    ],
                    policy,
                );
            }
            if has_pci_vendor(pci, "0x8086") {
                let _ = dnf_run(paths, &["install", "intel-media-driver"], policy);
            }
            true
        }
    }
}
