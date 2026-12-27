//! Ubuntu 26.04 LTS GNOME 50 desktop tuning, dual-boot clock/GRUB safety, and Zero-Snap 6 guardrails.

use std::fs;
use std::path::Path;
use std::process::Command;

use gfl_schema::{DualBootDefaultOs, RegionProfile, TargetPlanMeta};

use super::pkg::{apt_install, apt_install_each};
use crate::sys::{
    AgentPaths, ProxyPolicy, command_exists, is_in_chroot, run_logged, write_file_mode,
};

/// Parse `/boot/grub/grub.cfg` and return the real Windows Boot Manager menuentry ID for
/// `grub-set-default`, returning `None` if no Windows entry exists.
///
/// Security & multi-boot invariants:
/// - Always requires `"windows"` in the menuentry line so non-Windows `osprober-efi-*` entries
///   (e.g. Fedora, Arch, Debian) are NEVER misclassified as Windows.
/// - Rejects any extracted ID/title starting with `'-'` because `/usr/sbin/grub-set-default`
///   parses `-*` arguments as CLI options and does not support `--`.
pub(crate) fn find_windows_grub_entry_id(grub_cfg: &str) -> Option<String> {
    let is_safe_grub_arg = |s: &str| {
        !s.is_empty() && s.len() <= 128 && !s.starts_with('-') && !s.chars().any(char::is_control)
    };
    for line in grub_cfg.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("menuentry ") {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if !lower.contains("windows") {
            continue;
        }
        // Extract `$menuentry_id_option '<id>'` when present (standard Ubuntu 26.04 grub-mkconfig).
        if let Some(pos) = trimmed.find("$menuentry_id_option") {
            let after = trimmed[pos + "$menuentry_id_option".len()..].trim_start();
            if let Some(rest) = after.strip_prefix('\'')
                && let Some(end) = rest.find('\'')
            {
                let id = &rest[..end];
                if is_safe_grub_arg(id) {
                    return Some(id.to_string());
                }
                continue;
            }
        }
        // Fallback: first single-quoted title (e.g. `'Windows Boot Manager (on /dev/nvme0n1p1)'`).
        if let Some(start) = trimmed.find('\'')
            && let Some(end_rel) = trimmed[start + 1..].find('\'')
        {
            let title = &trimmed[start + 1..start + 1 + end_rel];
            if is_safe_grub_arg(title) {
                return Some(title.to_string());
            }
        }
    }
    None
}

/// Dual-boot RTC & GRUB tuning (including typed `dualboot_default_os` selection).
///
/// Writes `/etc/adjtime` and `/etc/default/grub` immediately, and only latches
/// `step-dualboot-rtc.done` on a real booted system (never inside installer chroot).
pub fn apply_dualboot_tuning(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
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

    let wants_saved = matches!(
        meta.dualboot_default_os,
        DualBootDefaultOs::Saved | DualBootDefaultOs::Windows
    );
    let wants_savedefault_true = meta.dualboot_default_os == DualBootDefaultOs::Saved;

    let mut grub_changed = false;
    if grub_def.is_file()
        && let Ok(raw) = fs::read_to_string(&grub_def)
    {
        let mut saw_prober = false;
        let mut saw_default = false;
        let mut saw_savedefault = false;
        let mut out_lines = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            let uncommented = trimmed.trim_start_matches('#').trim_start();
            if uncommented.starts_with("GRUB_DISABLE_OS_PROBER=") {
                out_lines.push("GRUB_DISABLE_OS_PROBER=false".to_string());
                saw_prober = true;
                grub_changed = true;
            } else if wants_saved && uncommented.starts_with("GRUB_DEFAULT=") {
                out_lines.push("GRUB_DEFAULT=saved".to_string());
                saw_default = true;
                grub_changed = true;
            } else if wants_savedefault_true && uncommented.starts_with("GRUB_SAVEDEFAULT=") {
                out_lines.push("GRUB_SAVEDEFAULT=true".to_string());
                saw_savedefault = true;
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
        if wants_saved && !saw_default {
            out_lines.push("GRUB_DEFAULT=saved".to_string());
            grub_changed = true;
        }
        if wants_savedefault_true && !saw_savedefault {
            out_lines.push("GRUB_SAVEDEFAULT=true".to_string());
            grub_changed = true;
        }
        if grub_changed {
            let body = out_lines.join("\n") + "\n";
            let _ = write_file_mode(&grub_def, body.as_bytes(), 0o644);
        }
    }

    if in_live_boot && grub_changed && command_exists("update-grub") {
        let _ = run_logged(paths, "update-grub", &[], &[]);
    }

    if in_live_boot
        && meta.dualboot_default_os == DualBootDefaultOs::Windows
        && command_exists("grub-set-default")
        && let Ok(cfg) = fs::read_to_string(paths.root_path("/boot/grub/grub.cfg"))
    {
        if let Some(win_id) = find_windows_grub_entry_id(&cfg) {
            paths.log(&format!(
                "setting GRUB default to detected Windows entry `{win_id}`"
            ));
            let _ = run_logged(paths, "grub-set-default", &[&win_id], &[]);
        } else {
            paths.log("no Windows Boot Manager entry found in grub.cfg; keeping Ubuntu default");
        }
    }

    // Belt-and-suspenders: merge `uefi_capsule` into `/etc/fwupd/fwupd.conf`'s `[fwupd]`
    // `DisabledPlugins` key so firmware updates never clobber dual-boot Windows NVRAM / ESP
    // entries (fwupd ignores `/etc/fwupd/fwupd.conf.d/` drop-ins; it reads `/etc/fwupd/fwupd.conf`).
    merge_fwupd_disable_uefi_capsule(paths);

    in_live_boot
}

/// Safely merge `uefi_capsule` into `/etc/fwupd/fwupd.conf` under `[fwupd]` (`DisabledPlugins=...`)
/// while preserving any existing sections, keys, and disabled plugins.
pub(crate) fn merge_fwupd_disable_uefi_capsule(paths: &AgentPaths) {
    let conf_path = paths.root_path("/etc/fwupd/fwupd.conf");
    let raw = fs::read_to_string(&conf_path).unwrap_or_default();
    let updated = merge_fwupd_conf_text(&raw);
    let _ = write_file_mode(&conf_path, updated.as_bytes(), 0o640);
}

fn merge_fwupd_conf_text(raw: &str) -> String {
    if raw.trim().is_empty() {
        return "# Managed by GoForLinux: prevent fwupd UEFI capsule updates from clobbering dual-boot Windows NVRAM/ESP.\n[fwupd]\nDisabledPlugins=uefi_capsule\n".to_string();
    }
    let mut out: Vec<String> = Vec::new();
    let mut in_fwupd = false;
    let mut saw_fwupd = false;
    let mut updated_key = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_fwupd && !updated_key {
                out.push("DisabledPlugins=uefi_capsule".to_string());
                updated_key = true;
            }
            in_fwupd = trimmed.eq_ignore_ascii_case("[fwupd]");
            if in_fwupd {
                saw_fwupd = true;
            }
            out.push(line.to_string());
            continue;
        }
        if in_fwupd
            && !trimmed.starts_with('#')
            && !trimmed.starts_with(';')
            && let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("DisabledPlugins")
        {
            let mut plugins: Vec<String> = v
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            if !plugins.iter().any(|p| p == "uefi_capsule") {
                plugins.push("uefi_capsule".to_string());
            }
            out.push(format!("DisabledPlugins={}", plugins.join(";")));
            updated_key = true;
            continue;
        }
        out.push(line.to_string());
    }

    if in_fwupd && !updated_key {
        out.push("DisabledPlugins=uefi_capsule".to_string());
    } else if !saw_fwupd {
        if !out.is_empty() && !out.last().is_some_and(String::is_empty) {
            out.push(String::new());
        }
        out.push("[fwupd]".to_string());
        out.push("DisabledPlugins=uefi_capsule".to_string());
    }
    out.join("\n") + "\n"
}

pub(super) fn dconf_write(
    paths: &AgentPaths,
    allow_apt_install: bool,
    name: &str,
    content: &str,
    policy: &ProxyPolicy,
) -> bool {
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
    if paths.is_sandboxed() {
        return true;
    }
    if !command_exists("dconf") && allow_apt_install {
        let _ = apt_install(paths, &["dconf-cli"], policy);
    }
    if !command_exists("dconf") {
        return false;
    }
    run_logged(paths, "dconf", &["update"], &[])
}

/// Apply GNOME 50 Mutter Wayland fractional scaling & crisp XWayland native scaling for ALL
/// Ubuntu 26.04 desktop installs (not gated on `gaming_ready`).
///
/// NOTE (empirically verified on Ubuntu 26.04 LTS `mutter-common 50.1-0ubuntu2.6`):
/// `variable-refresh-rate` is NOT a valid `org.gnome.mutter.MetaExperimentalFeature` enum value
/// in GNOME 50 / Mutter 50.1 — including it causes GSettings/dconf to reject the ENTIRE array
/// (`@as []`) and silently break both `scale-monitor-framebuffer` and `xwayland-native-scaling`.
pub(super) fn apply_mutter_scaling_dconf(
    paths: &AgentPaths,
    _meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    dconf_write(
        paths,
        false,
        "25-goforlinux-mutter",
        "[org/gnome/mutter]\nexperimental-features=['scale-monitor-framebuffer', 'xwayland-native-scaling']",
        policy,
    )
}

/// Bind default HTTP/HTTPS/HTML MIME handlers in `/etc/xdg/mimeapps.list` whenever a default
/// browser desktop entry is configured (independent of `zero_snap_experience`).
pub(super) fn apply_default_browser_mimeapps(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    let browser_desktop = meta.default_browser_desktop.trim();
    if browser_desktop.is_empty() {
        return true;
    }
    let mime_body = format!(
        "[Default Applications]\n\
x-scheme-handler/http={browser_desktop}\n\
x-scheme-handler/https={browser_desktop}\n\
text/html={browser_desktop}\n\
application/xhtml+xml={browser_desktop}\n"
    );
    write_file_mode(
        &paths.root_path("/etc/xdg/mimeapps.list"),
        mime_body.as_bytes(),
        0o644,
    )
    .is_ok()
}

/// Apply the 6-guardrail Zero-Snap Experience (zero `snap remove` in Stage 1):
/// 1. Pin Flatpak Firefox (`org.mozilla.firefox.desktop`) and `org.gnome.Software.desktop` on Dock.
/// 2. Bind default HTTP/HTTPS/HTML MIME handlers in `/etc/xdg/mimeapps.list`.
/// 3. Dynamically mask every Snap desktop entry found in `/var/lib/snapd/desktop/applications/`
///    via higher-priority `/usr/local/share/applications/<name>` (`NoDisplay=true`).
pub(super) fn apply_zero_snap_experience(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    if !meta.zero_snap_experience {
        return true;
    }
    let browser_desktop = if meta.default_browser_desktop.trim().is_empty() {
        "org.mozilla.firefox.desktop"
    } else {
        meta.default_browser_desktop.trim()
    };

    let dock_ok = dconf_write(
        paths,
        false,
        "22-goforlinux-zerosnap",
        &format!(
            "[org/gnome/shell]\n\
favorite-apps=['{browser_desktop}', 'org.gnome.Nautilus.desktop', 'org.gnome.Software.desktop', 'org.gnome.Ptyxis.desktop', 'org.gnome.Settings.desktop']"
        ),
        policy,
    );

    let _ = apply_default_browser_mimeapps(paths, meta);

    // Dynamically mask any Snap `.desktop` entries (e.g. `firefox_firefox.desktop`,
    // `snap-store_snap-store.desktop`, `snap-store_show-updates.desktop`) without deleting snaps.
    let snap_apps_dir = paths.root_path("/var/lib/snapd/desktop/applications");
    let mask_dir = paths.root_path("/usr/local/share/applications");
    let mut to_mask: Vec<String> = vec![
        "firefox_firefox.desktop".into(),
        "snap-store_snap-store.desktop".into(),
        "snap-store_show-updates.desktop".into(),
        "snap-store_packagekit-session-installer.desktop".into(),
    ];
    if let Ok(entries) = fs::read_dir(&snap_apps_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".desktop")
                && (name.starts_with("firefox_") || name.starts_with("snap-store_"))
                && !to_mask.contains(&name)
            {
                to_mask.push(name);
            }
        }
    }
    for name in to_mask {
        let body = "[Desktop Entry]\nType=Application\nName=Hidden Snap Entry\nNoDisplay=true\nHidden=true\n";
        let _ = write_file_mode(&mask_dir.join(&name), body.as_bytes(), 0o644);
    }

    dock_ok
}

pub fn apply_autologin(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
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

pub(super) fn setup_cjk_fonts(paths: &AgentPaths, policy: &ProxyPolicy) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    apt_install(paths, &["fonts-noto-cjk"], policy)
}

pub(super) fn setup_codecs(paths: &AgentPaths, policy: &ProxyPolicy) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    if !apt_install(paths, &["ubuntu-restricted-addons"], policy) {
        return false;
    }
    let _ = apt_install_each(paths, &["libavcodec-extra", "gstreamer1.0-vaapi"], policy);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_fwupd_conf_preserves_existing_plugins_and_sections() {
        let existing = "\
[fwupd]
DisabledPlugins=test;invalid
VerboseDomains=*

[uefi_capsule]
OverrideESPMountPoint=/boot/efi
";
        let merged = merge_fwupd_conf_text(existing);
        assert!(merged.contains("DisabledPlugins=test;invalid;uefi_capsule\n"));
        assert!(merged.contains("VerboseDomains=*\n"));
        assert!(merged.contains("OverrideESPMountPoint=/boot/efi\n"));
        // Idempotent on second merge:
        assert_eq!(merge_fwupd_conf_text(&merged), merged);

        // Fresh empty config:
        let fresh = merge_fwupd_conf_text("");
        assert!(fresh.contains("[fwupd]\nDisabledPlugins=uefi_capsule\n"));
    }

    #[test]
    fn mutter_scaling_dconf_omits_invalid_gnome50_vrr_flag_even_when_gaming_ready() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(dir.path().to_path_buf()), None, None);
        let mut meta = super::super::tests::sample_meta();
        meta.gaming_ready = true;
        assert!(apply_mutter_scaling_dconf(
            &paths,
            &meta,
            &ProxyPolicy::Inherit
        ));
        let txt = fs::read_to_string(paths.root_path("/etc/dconf/db/local.d/25-goforlinux-mutter"))
            .unwrap();
        assert!(txt.contains("scale-monitor-framebuffer"));
        assert!(txt.contains("xwayland-native-scaling"));
        assert!(!txt.contains("variable-refresh-rate"));

        meta.gaming_ready = false;
        assert!(apply_mutter_scaling_dconf(
            &paths,
            &meta,
            &ProxyPolicy::Inherit
        ));
    }

    #[test]
    fn find_windows_grub_entry_id_ignores_non_windows_osprober_and_leading_dash_options() {
        let cfg = "\
menuentry 'Ubuntu' --class ubuntu $menuentry_id_option 'gnulinux-simple-abc' {\n}\n\
menuentry 'Fedora Linux 42 (on /dev/nvme0n1p3)' --class fedora $menuentry_id_option 'osprober-efi-FEDORA-001' {\n}\n\
menuentry 'Windows Boot Manager (on /dev/nvme0n1p1)' --class windows --class os $menuentry_id_option 'osprober-efi-ABCD-1234' {\n}\n";
        assert_eq!(
            find_windows_grub_entry_id(cfg).as_deref(),
            Some("osprober-efi-ABCD-1234")
        );
        // Non-Windows osprober-efi-* alone must NEVER match Windows:
        assert_eq!(
            find_windows_grub_entry_id(
                "menuentry 'Fedora Linux' $menuentry_id_option 'osprober-efi-FEDORA-001' { }\n"
            ),
            None
        );
        // Leading '-' in extracted ID or title must be rejected (grub-set-default option injection):
        assert_eq!(
            find_windows_grub_entry_id(
                "menuentry 'Windows' $menuentry_id_option '--boot-directory=/tmp' { }\n"
            ),
            None
        );
        assert_eq!(
            find_windows_grub_entry_id("menuentry '--windows-opt' { }\n"),
            None
        );
    }

    #[test]
    fn default_browser_mimeapps_applies_even_when_zero_snap_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(dir.path().to_path_buf()), None, None);
        let mut meta = super::super::tests::sample_meta();
        meta.zero_snap_experience = false;
        meta.default_browser_desktop = "google-chrome.desktop".into();
        assert!(apply_default_browser_mimeapps(&paths, &meta));
        let mime = fs::read_to_string(paths.root_path("/etc/xdg/mimeapps.list")).unwrap();
        assert!(mime.contains("x-scheme-handler/https=google-chrome.desktop"));
    }
}
