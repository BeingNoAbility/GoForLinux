use std::fs;

use gfl_schema::{ImePreset, TargetPlanMeta};
use sha2::{Digest, Sha256};

use super::TargetOsKind;
use super::desktop::dconf_write;
use super::pkg::{apt_install, dnf_run};
use crate::sys::{AgentPaths, ProxyPolicy, command_exists, write_file_mode, write_user_file};

/// Match upstream `/usr/libexec/bazzite-announcement`'s exact hash contract:
/// `tr -d '[:space:]' < "$1" | sha256sum | cut -d ' ' -f 1`
///
/// Explicitly strips all 6 POSIX `[:space:]` bytes (` `, `\t`, `\n`, `\r`, `0x0b` VT, `0x0c` FF)
/// — unlike Rust's `u8::is_ascii_whitespace`, which omits `0x0b`.
pub(super) fn bazzite_announcement_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    for &b in bytes {
        if !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            hasher.update([b]);
        }
    }
    hex::encode(hasher.finalize())
}

fn acknowledge_bazzite_fcitx5_announcement(paths: &AgentPaths, meta: &TargetPlanMeta) {
    const MAX_ANNOUNCEMENT_BYTES: u64 = 256 * 1024;
    let ann_path = paths.root_path("/usr/share/ublue-os/announcements/fcitx5-flatpak.msg.json");
    let Ok(md) = fs::metadata(&ann_path) else {
        return;
    };
    if !md.is_file() || md.len() > MAX_ANNOUNCEMENT_BYTES {
        return;
    }
    let Ok(bytes) = fs::read(&ann_path) else {
        return;
    };
    let sha = bazzite_announcement_sha256(&bytes);
    let rel = format!(".local/share/bazzite/announcements_seen/{sha}");
    if let Err(e) = write_user_file(paths, &meta.username, &rel, "") {
        paths.log(&format!(
            "failed to acknowledge Bazzite fcitx5 announcement: {e}"
        ));
    }
}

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

/// Offline-safe Fedora Atomic / Bazzite IME configuration (`kwinrc`, `fcitx5/profile`, Bazzite
/// Fcitx5 announcement acknowledgement, or GNOME Atomic `dconf`).
///
/// Called both in `togo.rs` (`gfl-togo-early.service`, strictly `Before=display-manager.service`)
/// so first-login KDE/Bazzite starts with Fcitx5 configured and zero stale announcement popup,
/// and idempotently in `setup_ime`.
pub fn apply_atomic_ime_offline(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if !TargetOsKind::from_meta(meta).is_atomic() || meta.ime_preset == ImePreset::None {
        return true;
    }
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
        // Flathub `org.fcitx.Fcitx5` Flatpak + addon (sideloaded offline or installed online).
        write_fcitx5_kwin_profile(
            paths,
            meta,
            im,
            "/var/lib/flatpak/exports/share/applications/org.fcitx.Fcitx5.desktop",
            true,
        );
        acknowledge_bazzite_fcitx5_announcement(paths, meta);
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
        &ProxyPolicy::DirectOnly,
    );
    true
}

pub(super) fn setup_ime(paths: &AgentPaths, meta: &TargetPlanMeta, policy: &ProxyPolicy) -> bool {
    if meta.ime_preset == ImePreset::None {
        return true;
    }
    match TargetOsKind::from_meta(meta) {
        TargetOsKind::FedoraAtomic => apply_atomic_ime_offline(paths, meta),
        TargetOsKind::Ubuntu => {
            let (pkg, engine) = match meta.ime_preset {
                ImePreset::Pinyin => ("ibus-libpinyin", "libpinyin"),
                ImePreset::Mozc => ("ibus-mozc", "mozc-jp"),
                ImePreset::Hangul => ("ibus-hangul", "hangul"),
                ImePreset::None => return true,
            };
            if !paths.is_sandboxed() && !apt_install(paths, &["ibus", pkg], policy) {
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
                policy,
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
                    policy,
                ) {
                    return false;
                }
                // Keep all installed KDE Frameworks 6 libraries (`kf6-kcoreaddons`, `kf6-kio-*`,
                // etc.) on a matching minor release whenever `kcm-fcitx5` / `fcitx5-qt` pulls
                // newer Qt6/Plasma/KF6 packages from Fedora `updates`, preventing
                // `libKF6KIOWidgets.so.6: undefined symbol` crashes in `plasma-login-greeter`
                // and `plasmashell`.
                let _ = dnf_run(paths, &["upgrade", "kf6-*"], policy);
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
