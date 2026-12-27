//! Native GNOME Wayland IBus input method setup for Ubuntu 26.04 LTS.

use gfl_schema::{ImePreset, TargetPlanMeta};

use super::desktop::dconf_write;
use super::pkg::apt_install;
use crate::sys::{AgentPaths, ProxyPolicy};

pub(super) fn ime_package_and_engine(preset: ImePreset) -> Option<(&'static str, &'static str)> {
    match preset {
        ImePreset::Pinyin => Some(("ibus-libpinyin", "libpinyin")),
        ImePreset::Mozc => Some(("ibus-mozc", "mozc-jp")),
        ImePreset::Hangul => Some(("ibus-hangul", "hangul")),
        ImePreset::None => None,
    }
}

/// Write GNOME IBus dconf input sources offline (used after `apt-local.sqfs` installs the IME
/// package or during sandbox tests, without invoking online `apt-get`).
pub(super) fn configure_ime_dconf_offline(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    let Some((_, engine)) = ime_package_and_engine(meta.ime_preset) else {
        return true;
    };
    let mut xkb = meta.keyboard_layout.clone();
    if let Some(ref v) = meta.keyboard_variant
        && !v.is_empty()
    {
        xkb = format!("{xkb}+{v}");
    }
    dconf_write(
        paths,
        false,
        "10-goforlinux-input",
        &format!(
            "[org/gnome/desktop/input-sources]\nsources=[('xkb', '{xkb}'), ('ibus', '{engine}')]"
        ),
        policy,
    )
}

pub(super) fn setup_ime(paths: &AgentPaths, meta: &TargetPlanMeta, policy: &ProxyPolicy) -> bool {
    let Some((pkg, _)) = ime_package_and_engine(meta.ime_preset) else {
        return true;
    };
    if !paths.is_sandboxed() && !apt_install(paths, &["ibus", pkg], policy) {
        return false;
    }
    configure_ime_dconf_offline(paths, meta, policy)
}
