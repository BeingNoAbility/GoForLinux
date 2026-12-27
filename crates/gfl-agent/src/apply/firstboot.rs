//! First-boot service registration, SSH key/server setup, and desktop retry/welcome shortcuts.

use std::fs;

use gfl_schema::TargetPlanMeta;

use super::app_launcher_dir;
use super::flatpak::flatpak_installed;
use super::pkg::apt_install;
use crate::sys::{
    AgentPaths, ProxyPolicy, chown_recursive_if_root, command_exists, is_in_chroot,
    lookup_passwd_user, resolve_user_desktop_dir, run_logged, verify_no_symlinks_under,
    write_file_mode,
};

const FIRSTBOOT_SERVICE_UNIT: &str =
    include_str!("../../../gfl-adapter/assets/gfl-firstboot.service");
const ONLINE_FINISH_SERVICE_UNIT: &str =
    include_str!("../../../gfl-adapter/assets/gfl-online-finish.service");

pub fn setup_ssh_keys(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    let mut keys_written = false;
    if !meta.ssh_authorized_keys.is_empty() {
        let target_home = if let Some((uid, gid, home)) =
            lookup_passwd_user(&paths.root_prefix, &meta.username)
        {
            Some((Some((uid, gid)), home))
        } else if paths.is_sandboxed() {
            Some((None, paths.root_path(&format!("/home/{}", meta.username))))
        } else {
            None
        };
        if let Some((ug, home)) = target_home {
            let ssh_dir = home.join(".ssh");
            let auth_keys = ssh_dir.join("authorized_keys");
            if let Err(e) = verify_no_symlinks_under(&home, &auth_keys) {
                paths.log(&format!("blocked unsafe SSH authorized_keys write: {e}"));
                return false;
            }
            let _ = fs::create_dir_all(&ssh_dir);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&ssh_dir, fs::Permissions::from_mode(0o700));
            }
            let body = meta
                .ssh_authorized_keys
                .iter()
                .filter(|k| !k.trim().is_empty())
                .map(|k| k.trim())
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
            if !body.trim().is_empty()
                && write_file_mode(&auth_keys, body.as_bytes(), 0o600).is_ok()
            {
                keys_written = true;
            }
            if let Some((uid, gid)) = ug {
                chown_recursive_if_root(&ssh_dir, uid, gid);
            }
        } else {
            paths.log(&format!(
                "deferring SSH authorized_keys & key-only lock: user `{}` not found in /etc/passwd yet",
                meta.username
            ));
            return false;
        }
    }

    if meta.enable_ssh_server && keys_written {
        let dropin = paths.root_path("/etc/ssh/sshd_config.d/10-goforlinux-keyonly.conf");
        let body = "# Managed by GoForLinux: SSH public keys pre-seeded; password login disabled.\n\
PubkeyAuthentication yes\n\
PasswordAuthentication no\n\
KbdInteractiveAuthentication no\n\
PermitRootLogin no\n";
        let _ = write_file_mode(&dropin, body.as_bytes(), 0o644);
        if !paths.is_sandboxed() && !is_in_chroot() && command_exists("systemctl") {
            let _ = run_logged(
                paths,
                "systemctl",
                &["try-reload-or-restart", "ssh.service"],
                &[],
            ) || run_logged(
                paths,
                "systemctl",
                &["try-reload-or-restart", "sshd.service"],
                &[],
            );
        }
    }
    true
}

pub(super) fn sshd_is_installed(paths: &AgentPaths) -> bool {
    paths.root_path("/usr/sbin/sshd").is_file() || paths.root_path("/usr/bin/sshd").is_file()
}

pub(super) fn setup_ssh_server(paths: &AgentPaths, policy: &ProxyPolicy) -> bool {
    if paths.is_sandboxed() {
        return true;
    }
    let enable_unit = |unit: &str| {
        if is_in_chroot() {
            run_logged(paths, "systemctl", &["enable", unit], &[])
        } else {
            run_logged(paths, "systemctl", &["enable", "--now", unit], &[])
        }
    };
    if !sshd_is_installed(paths) && !apt_install(paths, &["openssh-server"], policy) {
        return false;
    }
    if command_exists("systemctl") {
        let _ = enable_unit("ssh.service") || enable_unit("sshd.service");
    }
    true
}

fn resolved_agent_bin(paths: &AgentPaths) -> &'static str {
    if paths.root_path("/usr/local/bin/gfl-agent").is_file() {
        "/usr/local/bin/gfl-agent"
    } else if paths.root_path("/usr/bin/gfl-agent").is_file() {
        "/usr/bin/gfl-agent"
    } else {
        "/usr/local/bin/gfl-agent"
    }
}

pub fn install_welcome_autostart(paths: &AgentPaths) {
    let bin = resolved_agent_bin(paths);
    let body = format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=GoForLinux Post-Install Status\n\
Name[zh_CN]=GoForLinux 首次开机装机状态通知\n\
Exec={bin} desktop-check\n\
Icon=system-software-install\n\
Terminal=false\n\
NoDisplay=true\n\
X-GNOME-Autostart-enabled=true\n"
    );
    let _ = write_file_mode(
        &paths.root_path("/etc/xdg/autostart/goforlinux-welcome.desktop"),
        body.as_bytes(),
        0o644,
    );
}

pub(super) fn remove_welcome_autostart(paths: &AgentPaths) {
    let _ = fs::remove_file(paths.root_path("/etc/xdg/autostart/goforlinux-welcome.desktop"));
}

pub(super) fn install_retry_shortcut(paths: &AgentPaths, meta: &TargetPlanMeta) {
    let bin = resolved_agent_bin(paths);
    let entry = format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=Finish GoForLinux Setup\n\
Name[zh_CN]=继续完成 GoForLinux 软件安装\n\
Comment=Install remaining drivers and apps after connecting to the internet\n\
Comment[zh_CN]=连接网络或完成校园网网页认证后，点击一键补齐剩余驱动与软件\n\
Exec=pkexec {bin} apply --stage retry\n\
Icon=system-software-install\n\
Terminal=true\n\
Categories=System;\n"
    );
    let app_dir = app_launcher_dir(paths);
    let _ = write_file_mode(
        &app_dir.join("goforlinux-retry.desktop"),
        entry.as_bytes(),
        0o644,
    );
    if let Some((uid, gid, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username)
        && fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir())
    {
        let dd = resolve_user_desktop_dir(&home);
        let dst = dd.join("goforlinux-retry.desktop");
        if verify_no_symlinks_under(&home, &dst).is_ok() {
            let created_dd = !dd.exists();
            let _ = fs::create_dir_all(&dd);
            if created_dd {
                chown_recursive_if_root(&dd, uid, gid);
            }
            let _ = write_file_mode(&dst, entry.as_bytes(), 0o755);
            chown_recursive_if_root(&dst, uid, gid);
        }
    }
}

pub(super) fn remove_retry_shortcut(paths: &AgentPaths, meta: &TargetPlanMeta) {
    let _ = fs::remove_file(paths.root_path("/usr/share/applications/goforlinux-retry.desktop"));
    let _ =
        fs::remove_file(paths.root_path("/usr/local/share/applications/goforlinux-retry.desktop"));
    if let Some((_, _, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username) {
        let dd = resolve_user_desktop_dir(&home);
        for candidate in [
            dd.join("goforlinux-retry.desktop"),
            home.join("Desktop/goforlinux-retry.desktop"),
        ] {
            if verify_no_symlinks_under(&home, &candidate).is_ok() {
                let _ = fs::remove_file(&candidate);
            }
        }
    }
}

pub fn register_firstboot_unit(paths: &AgentPaths) {
    let unit = paths.root_path("/etc/systemd/system/gfl-firstboot.service");
    let bin = resolved_agent_bin(paths);
    let rendered = FIRSTBOOT_SERVICE_UNIT.replace("/usr/local/bin/gfl-agent", bin);
    let _ = write_file_mode(&unit, rendered.as_bytes(), 0o644);
    if !paths.is_sandboxed()
        && command_exists("systemctl")
        && run_logged(
            paths,
            "systemctl",
            &["enable", "gfl-firstboot.service"],
            &[],
        )
    {
        return;
    }
    let wants = paths.root_path("/etc/systemd/system/multi-user.target.wants");
    let _ = fs::create_dir_all(&wants);
    let link = wants.join("gfl-firstboot.service");
    let _ = fs::remove_file(&link);
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink("/etc/systemd/system/gfl-firstboot.service", &link);
    }
}

pub(super) fn unregister_firstboot_unit(paths: &AgentPaths) {
    if !paths.is_sandboxed() && command_exists("systemctl") {
        let _ = run_logged(
            paths,
            "systemctl",
            &["disable", "gfl-firstboot.service"],
            &[],
        );
    }
    let _ = fs::remove_file(
        paths.root_path("/etc/systemd/system/multi-user.target.wants/gfl-firstboot.service"),
    );
    let _ = fs::remove_file(paths.root_path("/etc/systemd/system/gfl-firstboot.service"));
    if !paths.is_sandboxed() && command_exists("systemctl") {
        let _ = run_logged(paths, "systemctl", &["daemon-reload"], &[]);
    }
}

pub(super) fn register_online_finish_unit(paths: &AgentPaths) {
    let unit = paths.root_path("/etc/systemd/system/gfl-online-finish.service");
    let bin = resolved_agent_bin(paths);
    let rendered = ONLINE_FINISH_SERVICE_UNIT.replace("/usr/local/bin/gfl-agent", bin);
    let _ = write_file_mode(&unit, rendered.as_bytes(), 0o644);
    if !paths.is_sandboxed() && command_exists("systemctl") {
        if !is_in_chroot() {
            let _ = run_logged(paths, "systemctl", &["daemon-reload"], &[]);
        }
        let enabled = run_logged(
            paths,
            "systemctl",
            &["enable", "gfl-online-finish.service"],
            &[],
        );
        if !is_in_chroot() {
            let _ = run_logged(
                paths,
                "systemctl",
                &["start", "--no-block", "gfl-online-finish.service"],
                &[],
            );
        }
        if enabled {
            return;
        }
    }
    let wants = paths.root_path("/etc/systemd/system/multi-user.target.wants");
    let _ = fs::create_dir_all(&wants);
    let link = wants.join("gfl-online-finish.service");
    let _ = fs::remove_file(&link);
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink("/etc/systemd/system/gfl-online-finish.service", &link);
    }
}

pub(super) fn unregister_online_finish_unit(paths: &AgentPaths) {
    if !paths.is_sandboxed() && command_exists("systemctl") {
        let _ = run_logged(
            paths,
            "systemctl",
            &["disable", "gfl-online-finish.service"],
            &[],
        );
    }
    let _ = fs::remove_file(
        paths.root_path("/etc/systemd/system/multi-user.target.wants/gfl-online-finish.service"),
    );
    let _ = fs::remove_file(paths.root_path("/etc/systemd/system/gfl-online-finish.service"));
    if !paths.is_sandboxed() && command_exists("systemctl") {
        let _ = run_logged(paths, "systemctl", &["daemon-reload"], &[]);
    }
}

pub(super) fn mark_deferred_items(paths: &AgentPaths, meta: &TargetPlanMeta) {
    if !paths.is_done("native") {
        paths.record_failure("step:native-incomplete");
    }
    for id in &meta.flatpak_ids {
        if command_exists("flatpak") && flatpak_installed(id) {
            paths.clear_failure(&format!("flatpak:{id}"));
        } else {
            paths.record_failure(&format!("flatpak:{id}"));
        }
    }
}
