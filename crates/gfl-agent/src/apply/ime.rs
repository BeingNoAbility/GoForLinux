//! Native GNOME Wayland IBus input method setup for Ubuntu 26.04 LTS (incl. native Shuangpin & Rime).

use gfl_schema::{ImePreset, TargetPlanMeta};

use super::desktop::dconf_write;
use super::pkg::apt_install;
use crate::sys::{AgentPaths, ProxyPolicy};

pub(super) fn ime_packages_and_engine(
    preset: ImePreset,
) -> Option<(&'static [&'static str], &'static str)> {
    match preset {
        ImePreset::Pinyin => Some((&["ibus-libpinyin"], "libpinyin")),
        ImePreset::Rime => Some((&["ibus-rime", "rime-data-luna-pinyin"], "rime")),
        ImePreset::Mozc => Some((&["ibus-mozc"], "mozc-jp")),
        ImePreset::Hangul => Some((&["ibus-hangul"], "hangul")),
        ImePreset::None => None,
    }
}

/// Write GNOME IBus dconf input sources (and native `ibus-libpinyin` Shuangpin schema when
/// `ImePreset::Pinyin` is selected) offline without invoking online `apt-get`.
pub(super) fn configure_ime_dconf_offline(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
) -> bool {
    let Some((_, engine)) = ime_packages_and_engine(meta.ime_preset) else {
        return true;
    };
    let mut xkb = meta.keyboard_layout.clone();
    if let Some(ref v) = meta.keyboard_variant
        && !v.is_empty()
    {
        xkb = format!("{xkb}+{v}");
    }
    let mut body = format!(
        "[org/gnome/desktop/input-sources]\nsources=[('xkb', '{xkb}'), ('ibus', '{engine}')]"
    );
    if meta.ime_preset == ImePreset::Pinyin {
        body.push_str("\n\n[com/github/libpinyin/ibus-libpinyin/libpinyin]\n");
        if let Some(schema_id) = meta.shuangpin_schema.ibus_schema_id() {
            body.push_str(&format!(
                "double-pinyin=true\ndouble-pinyin-schema={schema_id}"
            ));
        } else {
            body.push_str("double-pinyin=false");
        }
    }
    dconf_write(paths, false, "10-goforlinux-input", &body, policy)
}

pub(super) fn setup_ime(paths: &AgentPaths, meta: &TargetPlanMeta, policy: &ProxyPolicy) -> bool {
    let Some((pkgs, _)) = ime_packages_and_engine(meta.ime_preset) else {
        return true;
    };
    if !paths.is_sandboxed() {
        let mut all = Vec::with_capacity(pkgs.len() + 1);
        all.push("ibus");
        all.extend_from_slice(pkgs);
        if !apt_install(paths, &all, policy) {
            return false;
        }
    }
    configure_ime_dconf_offline(paths, meta, policy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_schema::ShuangpinSchema;

    #[test]
    fn ime_dconf_writes_shuangpin_schema_and_rime_engine() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(dir.path().to_path_buf()), None, None);
        let mut meta = super::super::tests::sample_meta();
        meta.ime_preset = ImePreset::Pinyin;
        meta.shuangpin_schema = ShuangpinSchema::Xiaohe;
        assert!(configure_ime_dconf_offline(
            &paths,
            &meta,
            &ProxyPolicy::DirectOnly
        ));
        let txt =
            std::fs::read_to_string(paths.root_path("/etc/dconf/db/local.d/10-goforlinux-input"))
                .unwrap();
        assert!(txt.contains("('ibus', 'libpinyin')"));
        assert!(txt.contains("[com/github/libpinyin/ibus-libpinyin/libpinyin]"));
        assert!(txt.contains("double-pinyin=true"));
        assert!(txt.contains("double-pinyin-schema=5"));

        meta.ime_preset = ImePreset::Rime;
        assert!(configure_ime_dconf_offline(
            &paths,
            &meta,
            &ProxyPolicy::DirectOnly
        ));
        let txt2 =
            std::fs::read_to_string(paths.root_path("/etc/dconf/db/local.d/10-goforlinux-input"))
                .unwrap();
        assert!(txt2.contains("('ibus', 'rime')"));
        assert!(!txt2.contains("double-pinyin="));
    }
}
