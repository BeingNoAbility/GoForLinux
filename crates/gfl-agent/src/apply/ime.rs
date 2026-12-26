//! Native GNOME Wayland IBus input method setup for Ubuntu 26.04 LTS.

use gfl_schema::{ImePreset, TargetPlanMeta};

use super::desktop::dconf_write;
use super::pkg::apt_install;
use crate::sys::{AgentPaths, ProxyPolicy};

pub(super) fn setup_ime(paths: &AgentPaths, meta: &TargetPlanMeta, policy: &ProxyPolicy) -> bool {
    if meta.ime_preset == ImePreset::None {
        return true;
    }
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
