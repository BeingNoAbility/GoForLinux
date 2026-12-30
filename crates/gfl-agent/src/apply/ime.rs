//! Native GNOME Wayland IBus input method setup for Ubuntu 26.04 LTS (incl. native Shuangpin & Rime).

use std::fs;
use std::io;
use std::path::PathBuf;

use gfl_schema::{ImePreset, TargetPlanMeta};

use super::desktop::dconf_write;
use super::personalize::write_owned_file_atomic_nofollow;
use super::pkg::apt_install;
use crate::sys::{
    AgentPaths, ProxyPolicy, lookup_passwd_user, verify_no_symlinks_under, write_file_mode,
};

pub(super) const GSD_INPUT_SOURCES_CONVERTED_REL: &str =
    ".local/share/gnome-settings-daemon/input-sources-converted";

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

/// Seed the 0-byte `gnome-settings-daemon` first-run marker (`input-sources-converted`) so
/// Ubuntu's `keyboard-Use-ibus-sources-from-locale.patch` does not blindly append a duplicate
/// `('ibus', 'libpinyin')` (or inject stray `libpinyin` alongside `Rime`) on first GNOME login,
/// while preserving all future manual edits in GNOME Settings.
///
/// Security invariants:
/// - Writes `/etc/skel/.local/share/gnome-settings-daemon/input-sources-converted` (`0644`).
/// - Under `<home>`, enforces `verify_no_symlinks_under`, creates and `lchown`s ONLY newly
///   created ancestor directories (NEVER `chown -R` on pre-existing user dirs), and atomically
///   creates the marker via `write_owned_file_atomic_nofollow` (`O_CREAT|O_EXCL|O_NOFOLLOW`, `0644`).
pub(super) fn seed_gsd_input_sources_converted(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    if meta.ime_preset == ImePreset::None {
        return true;
    }
    let skel_dst = paths.root_path(&format!("/etc/skel/{GSD_INPUT_SOURCES_CONVERTED_REL}"));
    if let Err(e) = write_file_mode(&skel_dst, b"", 0o644) {
        paths.log(&format!("failed to seed /etc/skel gsd marker: {e}"));
        return false;
    }

    let Some((uid, gid, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username) else {
        paths.log(&format!(
            "deferring gsd input-sources-converted marker until user `{}` exists in /etc/passwd",
            meta.username
        ));
        return false;
    };
    if !fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir()) {
        paths.log(&format!(
            "deferring gsd input-sources-converted marker until home `{}` exists",
            home.display()
        ));
        return false;
    }

    let dst = home.join(GSD_INPUT_SOURCES_CONVERTED_REL);
    if let Err(e) = verify_no_symlinks_under(&home, &dst) {
        paths.log(&format!(
            "blocked unsafe gsd input-sources-converted write: {e}"
        ));
        return false;
    }

    let mut cur = home.clone();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    for seg in [".local", "share", "gnome-settings-daemon"] {
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_dir() && !m.file_type().is_symlink() => {}
            Ok(_) => {
                paths.log(&format!(
                    "blocked unsafe non-dir/symlink component `{}` under user home",
                    cur.display()
                ));
                return false;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if let Err(ce) = fs::create_dir(&cur) {
                    paths.log(&format!("failed to create `{}`: {ce}", cur.display()));
                    return false;
                }
                created_dirs.push(cur.clone());
            }
            Err(e) => {
                paths.log(&format!("failed to inspect `{}`: {e}", cur.display()));
                return false;
            }
        }
    }

    #[cfg(unix)]
    if crate::sys::current_euid() == 0 {
        for dir in &created_dirs {
            let _ = std::os::unix::fs::lchown(dir, Some(uid), Some(gid));
        }
    }
    #[cfg(not(unix))]
    let _ = &created_dirs;

    match fs::symlink_metadata(&dst) {
        Ok(m) if m.file_type().is_file() && !m.file_type().is_symlink() => return true,
        Ok(_) => {
            paths.log(&format!(
                "blocked unsafe symlink/non-regular file at `{}`",
                dst.display()
            ));
            return false;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => {
            paths.log(&format!("failed to inspect `{}`: {e}", dst.display()));
            return false;
        }
    }

    if let Err(e) = write_owned_file_atomic_nofollow(&home, &dst, b"", 0o644, uid, gid) {
        paths.log(&format!(
            "failed to write gsd marker `{}`: {e}",
            dst.display()
        ));
        return false;
    }
    true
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
    let dconf_ok = configure_ime_dconf_offline(paths, meta, policy);
    let _ = seed_gsd_input_sources_converted(paths, meta);
    dconf_ok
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

    #[test]
    fn seed_gsd_input_sources_converted_writes_skel_and_user_marker_and_blocks_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AgentPaths::resolve(Some(dir.path().to_path_buf()), None, None);
        fs::create_dir_all(paths.root_path("/home/alex")).unwrap();
        fs::create_dir_all(paths.root_path("/etc")).unwrap();
        fs::write(
            paths.root_path("/etc/passwd"),
            "alex:x:1000:1000:Alex:/home/alex:/bin/bash\n",
        )
        .unwrap();

        let mut meta = super::super::tests::sample_meta();
        meta.ime_preset = ImePreset::Rime;
        assert!(seed_gsd_input_sources_converted(&paths, &meta));
        assert!(
            paths
                .root_path(&format!("/etc/skel/{GSD_INPUT_SOURCES_CONVERTED_REL}"))
                .is_file()
        );
        assert!(
            paths
                .root_path(&format!("/home/alex/{GSD_INPUT_SOURCES_CONVERTED_REL}"))
                .is_file()
        );
        // Idempotent when called a second time:
        assert!(seed_gsd_input_sources_converted(&paths, &meta));

        #[cfg(unix)]
        {
            let dir2 = tempfile::tempdir().unwrap();
            let paths2 = AgentPaths::resolve(Some(dir2.path().to_path_buf()), None, None);
            let home2 = paths2.root_path("/home/alex");
            fs::create_dir_all(&home2).unwrap();
            fs::create_dir_all(paths2.root_path("/etc")).unwrap();
            fs::write(
                paths2.root_path("/etc/passwd"),
                "alex:x:1000:1000:Alex:/home/alex:/bin/bash\n",
            )
            .unwrap();
            std::os::unix::fs::symlink(paths2.root_path("/etc"), home2.join(".local")).unwrap();
            assert!(!seed_gsd_input_sources_converted(&paths2, &meta));
            assert!(
                !paths2
                    .root_path("/etc/share/gnome-settings-daemon/input-sources-converted")
                    .exists()
            );
        }
    }
}
