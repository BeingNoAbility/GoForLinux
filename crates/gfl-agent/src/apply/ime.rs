use std::fs;

use gfl_schema::{ImePreset, TargetPlanMeta};

use super::TargetOsKind;
use super::desktop::dconf_write;
use super::pkg::{apt_install, dnf_run};
use crate::sys::{AgentPaths, command_exists, write_file_mode, write_user_file};

/// Returns `true` when an Atomic KDE system (such as Bazzite KDE 45+, which removed native
/// `fcitx5` RPMs in favor of the official Flathub `org.fcitx.Fcitx5` Flatpak + addons) needs
/// Flatpak-backed Fcitx5 configured for `meta.ime_preset`.
fn atomic_needs_flatpak_fcitx5(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if !TargetOsKind::from_meta(meta).is_atomic() || meta.ime_preset == ImePreset::None {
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

pub(super) fn atomic_ime_flatpak_ids(paths: &AgentPaths, meta: &TargetPlanMeta) -> Vec<String> {
    if !atomic_needs_flatpak_fcitx5(paths, meta) {
        return Vec::new();
    }
    gfl_schema::atomic_ime_flatpak_ids(meta.ime_preset)
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

pub(super) fn effective_flatpak_ids(paths: &AgentPaths, meta: &TargetPlanMeta) -> Vec<String> {
    let mut ids = meta.flatpak_ids.clone();
    for extra in atomic_ime_flatpak_ids(paths, meta) {
        if !ids.iter().any(|x| x == &extra) {
            ids.push(extra);
        }
    }
    ids
}

pub(super) fn setup_ime(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if meta.ime_preset == ImePreset::None {
        return true;
    }
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => {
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
            true
        }
        TargetOsKind::Ubuntu => {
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
        TargetOsKind::FedoraMutable => {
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
