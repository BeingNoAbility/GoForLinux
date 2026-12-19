use std::fs;
use std::process::Command;

use gfl_schema::{TargetPlanMeta, TargetPlanSecrets};

#[cfg(unix)]
use crate::sys::current_euid;
use crate::sys::{
    AgentPaths, command_exists, lookup_passwd_user, proxy_env_pairs, verify_no_symlinks_under,
};

pub(super) fn clone_dotfiles(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
) -> bool {
    let Some(ref repo) = meta.dotfiles_repo else {
        return true;
    };
    if repo.is_empty() || paths.is_done("dotfiles") {
        return true;
    }
    if !repo.starts_with("https://")
        || repo.contains('@')
        || repo.contains('?')
        || repo.contains('#')
        || repo.contains("..")
        || repo.chars().any(char::is_whitespace)
    {
        paths.log(&format!("refusing unsafe dotfiles URL: {repo}"));
        return false;
    }
    if !command_exists("git") {
        return false;
    }
    let Some((uid, gid, home)) = lookup_passwd_user(&paths.root_prefix, &meta.username) else {
        return false;
    };
    if !fs::symlink_metadata(&home).is_ok_and(|m| m.file_type().is_dir()) {
        return false;
    }
    let dest = home.join("dotfiles");
    if let Err(e) = verify_no_symlinks_under(&home, &dest) {
        paths.log(&format!("blocked unsafe dotfiles target: {e}"));
        return false;
    }
    if fs::symlink_metadata(&dest).is_ok() {
        paths.mark_done("dotfiles");
        paths.clear_failure("step:dotfiles");
        return true;
    }
    paths.progress("Cloning read-only ~/dotfiles (hooks & submodules disabled)");
    // Never leak authenticated proxy credentials (`user:pass@host`) into unprivileged `git` env!
    let mut envs: Vec<(&str, String)> = proxy_env_pairs(secrets)
        .into_iter()
        .filter(|(_, v)| !v.contains('@'))
        .collect();
    envs.push(("GIT_TERMINAL_PROMPT", "0".into()));
    envs.push(("GIT_LFS_SKIP_SMUDGE", "1".into()));
    envs.push(("GIT_CONFIG_NOSYSTEM", "1".into()));
    envs.push(("GIT_CONFIG_GLOBAL", "/dev/null".into()));
    envs.push(("HOME", home.to_string_lossy().into_owned()));
    envs.push(("USER", meta.username.clone()));

    let dest_s = dest.to_string_lossy().into_owned();
    let git_args = [
        "clone",
        "--depth",
        "1",
        "--no-recurse-submodules",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.sshCommand=false",
        "-c",
        "protocol.allow=never",
        "-c",
        "protocol.https.allow=always",
        "--",
        repo.as_str(),
        &dest_s,
    ];

    let ok = {
        let mut cmd = Command::new("git");
        cmd.args(git_args);
        for (k, v) in &envs {
            cmd.env(k, v);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            if current_euid() == 0 {
                if uid == 0 {
                    paths.log("SECURITY: refusing to run dotfiles git clone as root (uid=0)");
                    return false;
                }
                // Drop privileges in strict POSIX order inside `pre_exec` (async-signal-safe):
                // 1) clear supplementary groups (`setgroups(0, NULL)`) while still holding CAP_SETGID
                // 2) `setgid(gid)`
                // 3) `setuid(uid)`
                // Note: Rust's `CommandExt::groups` is unstable and `CommandExt::uid` runs before
                // `pre_exec`, so performing all three in `pre_exec` guarantees `gid=0` is never retained.
                unsafe {
                    cmd.pre_exec(move || {
                        #[cfg(target_os = "linux")]
                        if libc::setgroups(0, std::ptr::null()) != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        if libc::setgid(gid) != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        if libc::setuid(uid) != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        Ok(())
                    });
                }
            }
        }
        #[cfg(not(unix))]
        let _ = (uid, gid);
        match cmd.output() {
            Ok(out) => {
                if !out.status.success() {
                    paths.log(&format!(
                        "dotfiles git clone exited {}: {}",
                        out.status,
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
                out.status.success()
            }
            Err(e) => {
                paths.log(&format!("failed to spawn git for dotfiles clone: {e}"));
                false
            }
        }
    };
    if ok {
        paths.mark_done("dotfiles");
        paths.clear_failure("step:dotfiles");
        true
    } else {
        if verify_no_symlinks_under(&home, &dest).is_ok()
            && fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_dir())
        {
            let _ = fs::remove_dir_all(&dest);
        }
        paths.record_failure("step:dotfiles");
        false
    }
}
