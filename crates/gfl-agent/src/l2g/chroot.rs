//! `S4` offline chroot configuration & bootloader/initramfs finalization for Linux To Go.

use std::path::Path;
use std::process::{Command, Stdio};

use super::L2gCmdline;
use super::config::{
    discover_iso_efi_debs, discover_iso_openssh_debs, remove_cdrom_apt_sources,
    render_dracut_l2g_conf, render_fwupd_conf, render_grub_40_custom, render_grub_debconf_preseed,
    render_grub_l2g_defaults, render_grub_multi_install_wrapper, render_l2g_fstab, render_lvm_conf,
    render_mdadm_conf, render_no_foreign_btrfs_udev, render_sleep_conf, render_zram_generator_conf,
};
use super::materialize::{VerifiedS1, mlog, run_checked, run_with_stdin};
use crate::sys::{group_exists, write_file_mode};

/// Parse `VERSION_ID` from `target_root/etc/os-release` (e.g. `"26.04"`), strictly constrained to
/// ASCII digits and single dots so malformed data can never cause path traversal when seeding
/// `gnome-initial-setup/upgrade-<VER>-done`.
fn detect_os_version_id(target_root: &Path) -> String {
    if let Ok(raw) = std::fs::read_to_string(target_root.join("etc/os-release")) {
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("VERSION_ID=") {
                let v = rest.trim().trim_matches('"').trim_matches('\'');
                if !v.is_empty()
                    && v.len() <= 16
                    && v.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                    && !v.contains("..")
                {
                    return v.to_string();
                }
            }
        }
    }
    "26.04".to_string()
}

pub(super) fn write_s4_static_files(
    target_root: &Path,
    s1: &VerifiedS1,
    cmdline: &L2gCmdline,
) -> Result<(), String> {
    let removed =
        remove_cdrom_apt_sources(target_root).map_err(|e| format!("clean cdrom.sources: {e}"))?;
    mlog(&format!("S4_CLEANED_CDROM_SOURCES count={removed}"));

    let put = |rel: &str, body: &str, mode: u32| -> Result<(), String> {
        let p = target_root.join(rel.trim_start_matches('/'));
        write_file_mode(&p, body.as_bytes(), mode)
            .map_err(|e| format!("write {}: {e}", p.display()))
    };

    put(
        "/etc/fstab",
        &render_l2g_fstab(&s1.root_fs_uuid, &s1.p1_vfat_uuid),
        0o644,
    )?;
    put("/etc/hostname", &format!("{}\n", s1.meta.hostname), 0o644)?;
    put(
        "/etc/hosts",
        &format!(
            "127.0.0.1 localhost\n127.0.1.1 {}\n::1 localhost ip6-localhost ip6-loopback\n",
            s1.meta.hostname
        ),
        0o644,
    )?;
    put("/etc/cloud/cloud-init.disabled", "", 0o644)?;
    put(
        "/etc/dracut.conf.d/90-gfl-l2g.conf",
        render_dracut_l2g_conf(),
        0o644,
    )?;
    put(
        "/etc/systemd/sleep.conf.d/90-gfl-l2g.conf",
        render_sleep_conf(),
        0o644,
    )?;
    put("/etc/lvm/lvm.conf", render_lvm_conf(), 0o644)?;
    put("/etc/mdadm/mdadm.conf", render_mdadm_conf(), 0o644)?;
    put("/etc/fwupd/fwupd.conf", render_fwupd_conf(), 0o644)?;
    put(
        "/etc/udev/rules.d/59-gfl-no-foreign-btrfs.rules",
        render_no_foreign_btrfs_udev(),
        0o644,
    )?;
    put(
        "/etc/systemd/zram-generator.conf",
        render_zram_generator_conf(),
        0o644,
    )?;
    put(
        "/etc/default/grub.d/90-gfl-l2g.cfg",
        render_grub_l2g_defaults(),
        0o644,
    )?;
    put(
        "/etc/grub.d/40_custom",
        &render_grub_40_custom(&s1.root_fs_uuid, cmdline),
        0o755,
    )?;
    put("/etc/timezone", &format!("{}\n", s1.meta.timezone), 0o644)?;
    // Ubuntu 26.04 LTS makes `/etc/default/locale` a symlink to `../locale.conf` (read by
    // systemd 259 / GDM / GNOME Shell). Write `/etc/locale.conf` directly and preserve the
    // symlink instead of replacing `/etc/default/locale` with a detached file.
    put(
        "/etc/locale.conf",
        &format!("LANG={}\n", s1.meta.locale),
        0o644,
    )?;
    #[cfg(unix)]
    {
        let default_locale = target_root.join("etc/default/locale");
        if let Some(parent) = default_locale.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::remove_file(&default_locale);
        std::os::unix::fs::symlink("../locale.conf", &default_locale)
            .map_err(|e| format!("symlink /etc/default/locale -> ../locale.conf: {e}"))?;
    }
    #[cfg(not(unix))]
    {
        put(
            "/etc/default/locale",
            &format!("LANG={}\n", s1.meta.locale),
            0o644,
        )?;
    }
    // Seed AccountsService user language (`0600 root:root`; omit hardcoded `Session=` so GDM
    // selects Ubuntu 26.04's default Wayland session cleanly) so Boot #2 GNOME starts localized.
    put(
        &format!("/var/lib/AccountsService/users/{}", s1.meta.username),
        &format!(
            "[User]\nLanguage={loc}\nLanguages={loc};\nFormatsLocale={loc}\nSystemAccount=false\n",
            loc = s1.meta.locale
        ),
        0o600,
    )?;
    // Suppress redundant `gnome-initial-setup` first-login AND Ubuntu release-upgrade tour
    // (`gnome-initial-setup-upgrade-login.service` checks `!%E/gnome-initial-setup/upgrade-<VER>-done`).
    let os_ver = detect_os_version_id(target_root);
    put("/etc/skel/.config/gnome-initial-setup-done", "yes\n", 0o644)?;
    put(
        &format!("/etc/skel/.config/gnome-initial-setup/upgrade-{os_ver}-done"),
        "yes\n",
        0o644,
    )?;
    if s1.meta.ime_preset != gfl_schema::ImePreset::None {
        // Prevent Ubuntu's `gsd-keyboard` first-run locale patch from duplicating `libpinyin` or
        // injecting stray `libpinyin` alongside `Rime` in `~/.config/dconf/user`.
        put(
            "/etc/skel/.local/share/gnome-settings-daemon/input-sources-converted",
            "",
            0o644,
        )?;
    }
    let variant = s1.meta.keyboard_variant.as_deref().unwrap_or("");
    put(
        "/etc/default/keyboard",
        &format!(
            "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"{}\"\nXKBVARIANT=\"{variant}\"\nXKBOPTIONS=\"\"\nBACKSPACE=\"guess\"\n",
            s1.meta.keyboard_layout
        ),
        0o644,
    )?;

    #[cfg(unix)]
    {
        let tz_target = format!("/usr/share/zoneinfo/{}", s1.meta.timezone);
        let localtime = target_root.join("etc/localtime");
        let _ = std::fs::remove_file(&localtime);
        let _ = std::os::unix::fs::symlink(&tz_target, &localtime);
    }
    Ok(())
}

pub(super) fn run_s4_chroot(target_root: &Path, s1: &VerifiedS1) -> Result<(), String> {
    let root_s = target_root.to_string_lossy().into_owned();
    let chroot_env = [
        ("DEBIAN_FRONTEND", "noninteractive"),
        ("PATH", "/usr/sbin:/usr/bin:/sbin:/bin"),
    ];

    // 1. Create configured user with existing sudo/desktop groups and crypt password via stdin.
    let existing_groups: Vec<&str> = [
        "sudo", "adm", "cdrom", "dip", "plugdev", "users", "lpadmin", "netdev",
    ]
    .into_iter()
    .filter(|g| group_exists(target_root, g))
    .collect();
    let user_exists = Command::new("chroot")
        .args([&root_s, "id", &s1.meta.username])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !user_exists {
        let groups_csv = existing_groups.join(",");
        let mut args = vec![
            root_s.as_str(),
            "useradd",
            "-m",
            "-s",
            "/bin/bash",
            "-c",
            &s1.meta.display_name,
        ];
        if !groups_csv.is_empty() {
            args.extend(["-G", &groups_csv]);
        }
        args.push(&s1.meta.username);
        run_checked("chroot", &args, &chroot_env)?;
    }
    run_with_stdin(
        "chroot",
        &[&root_s, "/usr/sbin/chpasswd", "-e"],
        &chroot_env,
        &format!("{}:{}\n", s1.meta.username, s1.password_hash),
    )?;

    // Ensure both `gnome-initial-setup-done` and `upgrade-<VER>-done` exist for the configured
    // user (even if useradd skipped `/etc/skel`) and strictly keep `~/.config` owned by the user.
    let os_ver = detect_os_version_id(target_root);
    let user_cfg_dir = format!("/home/{}/.config", s1.meta.username);
    let user_gis_done = target_root.join(format!(
        "home/{}/.config/gnome-initial-setup-done",
        s1.meta.username
    ));
    let user_gis_upgrade_done = target_root.join(format!(
        "home/{}/.config/gnome-initial-setup/upgrade-{os_ver}-done",
        s1.meta.username
    ));
    write_file_mode(&user_gis_done, b"yes\n", 0o644)
        .map_err(|e| format!("write {}: {e}", user_gis_done.display()))?;
    write_file_mode(&user_gis_upgrade_done, b"yes\n", 0o644)
        .map_err(|e| format!("write {}: {e}", user_gis_upgrade_done.display()))?;
    let user_owner = format!("{u}:{u}", u = s1.meta.username);
    let _ = run_checked(
        "chroot",
        &[&root_s, "chown", "-R", &user_owner, &user_cfg_dir],
        &chroot_env,
    );

    let _ = run_checked(
        "chroot",
        &[&root_s, "locale-gen", &s1.meta.locale],
        &chroot_env,
    );
    let lang_arg = format!("LANG={}", s1.meta.locale);
    let _ = run_checked(
        "chroot",
        &[&root_s, "update-locale", &lang_arg],
        &chroot_env,
    );

    // 2. Preseed 4 official portable GRUB debconf keys BEFORE installing EFI packages!
    run_with_stdin(
        "chroot",
        &[&root_s, "debconf-set-selections"],
        &chroot_env,
        render_grub_debconf_preseed(),
    )?;

    // 3. Install upgrade-proof dpkg-divert wrapper for /usr/lib/grub/grub-multi-install.
    if !target_root
        .join("usr/lib/grub/grub-multi-install.distrib")
        .exists()
    {
        run_checked(
            "chroot",
            &[
                &root_s,
                "dpkg-divert",
                "--local",
                "--rename",
                "--add",
                "/usr/lib/grub/grub-multi-install",
            ],
            &chroot_env,
        )?;
    }
    write_file_mode(
        &target_root.join("usr/lib/grub/grub-multi-install"),
        render_grub_multi_install_wrapper().as_bytes(),
        0o755,
    )
    .map_err(|e| format!("write grub-multi-install wrapper: {e}"))?;

    // 4. Purge BIOS grub-pc* and install offline UEFI GRUB + Canonical dual-signed shim from ISO pool.
    let _ = run_checked(
        "chroot",
        &[
            &root_s,
            "dpkg",
            "--purge",
            "grub-pc",
            "grub-pc-bin",
            "grub-gfxpayload-lists",
        ],
        &chroot_env,
    );
    let pool_main_host = target_root.join("run/cdrom-pool/main");
    let efi_debs = discover_iso_efi_debs(&pool_main_host)?;
    let efi_chroot_paths: Vec<String> = efi_debs
        .iter()
        .map(|p| {
            let rel = p.strip_prefix(target_root).unwrap_or(p);
            format!("/{}", rel.to_string_lossy().trim_start_matches('/'))
        })
        .collect();
    let mut dpkg_args: Vec<&str> = vec![root_s.as_str(), "dpkg", "-i"];
    dpkg_args.extend(efi_chroot_paths.iter().map(String::as_str));
    run_checked("chroot", &dpkg_args, &chroot_env)?;

    if s1.meta.enable_ssh_server {
        let ssh_debs = discover_iso_openssh_debs(&pool_main_host);
        if !ssh_debs.is_empty() {
            let ssh_paths: Vec<String> = ssh_debs
                .iter()
                .map(|p| {
                    let rel = p.strip_prefix(target_root).unwrap_or(p);
                    format!("/{}", rel.to_string_lossy().trim_start_matches('/'))
                })
                .collect();
            let mut ssh_args: Vec<&str> = vec![root_s.as_str(), "dpkg", "-i"];
            ssh_args.extend(ssh_paths.iter().map(String::as_str));
            let _ = run_checked("chroot", &ssh_args, &chroot_env);
        }
    }
    run_checked(
        "chroot",
        &[&root_s, "dpkg", "--configure", "-a"],
        &chroot_env,
    )?;

    // 5. Register GoForLinux firstboot/online-finish units, PAM unlock (if secrets.age present),
    //    host isolation, fstrim.timer, and mask hibernation targets.
    run_checked(
        "chroot",
        &[
            &root_s,
            "/usr/local/bin/gfl-agent",
            "apply",
            "--stage",
            "register-firstboot",
        ],
        &chroot_env,
    )?;
    if target_root
        .join("var/lib/gfl/staging/secrets.age")
        .is_file()
    {
        let _ = run_checked(
            "chroot",
            &[
                &root_s,
                "pam-auth-update",
                "--package",
                "--enable",
                "goforlinux-unlock",
            ],
            &chroot_env,
        );
    }
    run_checked(
        "chroot",
        &[
            &root_s,
            "systemctl",
            "enable",
            "gfl-l2g-isolate-host.service",
        ],
        &chroot_env,
    )?;
    if s1.meta.enable_ssh_server {
        let _ = run_checked(
            "chroot",
            &[&root_s, "systemctl", "enable", "ssh.service", "ssh.socket"],
            &chroot_env,
        );
    }
    run_checked(
        "chroot",
        &[
            &root_s,
            "systemctl",
            "mask",
            "fstrim.timer",
            "hibernate.target",
            "hybrid-sleep.target",
            "suspend-then-hibernate.target",
        ],
        &chroot_env,
    )?;

    // 6. Regenerate universal Dracut 110 initramfs + staged EFI binaries + /boot/grub/grub.cfg.
    mlog("S4_DRACUT_REGENERATE_START");
    run_checked(
        "chroot",
        &[
            &root_s,
            "dracut",
            "--force",
            "--no-hostonly",
            "--regenerate-all",
        ],
        &chroot_env,
    )?;
    run_checked(
        "chroot",
        &[
            &root_s,
            "/usr/lib/grub/grub-multi-install",
            "--target=x86_64-efi",
        ],
        &chroot_env,
    )?;
    run_checked("chroot", &[&root_s, "update-grub"], &chroot_env)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn write_s4_static_files_sets_locale_conf_accounts_service_and_suppresses_initial_setup() {
        let dir = tempfile::tempdir().unwrap();
        let mut meta = crate::apply::tests::sample_meta();
        meta.username = "qauser".into();
        meta.hostname = "gfl-l2g-qa".into();
        meta.locale = "zh_CN.UTF-8".into();
        meta.timezone = "Asia/Shanghai".into();
        let s1 = VerifiedS1 {
            meta,
            password_hash: "$y$j9T$salt$hash".into(),
            root_fs_uuid: "11111111-2222-4333-8444-555555555555".into(),
            p1_vfat_uuid: "1234-5678".into(),
            p1_dev: PathBuf::from("/dev/sda1"),
            p2_dev: PathBuf::from("/dev/sda2"),
            p3_dev: PathBuf::from("/dev/sda3"),
            p4_dev: PathBuf::from("/dev/sda4"),
            staged_payload_dir: dir.path().to_path_buf(),
        };
        let cmdline = L2gCmdline {
            stage: super::super::L2gStage::Bootstrap,
            disk_guid: "11111111-2222-4333-8444-000000000000".into(),
            p1: "11111111-2222-4333-8444-000000000001".into(),
            p2: "11111111-2222-4333-8444-000000000002".into(),
            p3: "11111111-2222-4333-8444-000000000003".into(),
            p4: "11111111-2222-4333-8444-000000000004".into(),
        };

        write_s4_static_files(dir.path(), &s1, &cmdline).expect("write_s4_static_files");

        assert_eq!(
            std::fs::read_to_string(dir.path().join("etc/locale.conf")).unwrap(),
            "LANG=zh_CN.UTF-8\n"
        );
        #[cfg(unix)]
        {
            let target = std::fs::read_link(dir.path().join("etc/default/locale")).unwrap();
            assert_eq!(target, Path::new("../locale.conf"));
            use std::os::unix::fs::PermissionsExt;
            let acct_mode =
                std::fs::metadata(dir.path().join("var/lib/AccountsService/users/qauser"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777;
            assert_eq!(acct_mode, 0o600);
        }
        let acct = std::fs::read_to_string(dir.path().join("var/lib/AccountsService/users/qauser"))
            .unwrap();
        assert!(acct.contains("Language=zh_CN.UTF-8\n"));
        assert!(acct.contains("Languages=zh_CN.UTF-8;\n"));
        assert!(acct.contains("FormatsLocale=zh_CN.UTF-8\n"));
        assert!(!acct.contains("Session="));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("etc/skel/.config/gnome-initial-setup-done"))
                .unwrap(),
            "yes\n"
        );
        assert_eq!(
            std::fs::read_to_string(
                dir.path()
                    .join("etc/skel/.config/gnome-initial-setup/upgrade-26.04-done")
            )
            .unwrap(),
            "yes\n"
        );
        assert!(
            dir.path()
                .join("etc/skel/.local/share/gnome-settings-daemon/input-sources-converted")
                .is_file()
        );

        // `detect_os_version_id` parses clean `VERSION_ID` and falls back safely on traversal/junk.
        std::fs::create_dir_all(dir.path().join("etc")).unwrap();
        std::fs::write(
            dir.path().join("etc/os-release"),
            "ID=ubuntu\nVERSION_ID=\"28.04\"\n",
        )
        .unwrap();
        assert_eq!(detect_os_version_id(dir.path()), "28.04");
        std::fs::write(
            dir.path().join("etc/os-release"),
            "VERSION_ID=\"../../evil\"\n",
        )
        .unwrap();
        assert_eq!(detect_os_version_id(dir.path()), "26.04");
    }
}
