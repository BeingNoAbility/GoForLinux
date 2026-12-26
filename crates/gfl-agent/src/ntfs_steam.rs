//! Windows NTFS Steam Library Proton Compatibility & Persistent Auto-Mount Helper.
//!
//! Supports BOTH native Steam (`~/.local/share/Steam`) AND Flatpak Steam (`com.valvesoftware.Steam`)
//! with automatic sandbox overrides, zero production privilege backdoors, and safe `nofail` `ntfs3`
//! `/etc/fstab` registration.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::sys::{command_exists, current_euid, current_uid_gid};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FstabPlan {
    pub uuid: String,
    pub mount_point: String,
    pub fstab_line: String,
}

pub fn validate_ntfs_uuid(uuid: &str) -> Result<(), String> {
    if uuid.is_empty() || !uuid.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err(format!("refusing invalid NTFS filesystem UUID `{uuid}`"));
    }
    Ok(())
}

pub fn validate_mount_point(mp: &str) -> Result<(), String> {
    let valid = mp.starts_with("/mnt/windows-games-")
        && mp.len() > "/mnt/windows-games-".len()
        && mp["/mnt/windows-games-".len()..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !valid {
        return Err(format!("refusing unexpected mount point `{mp}`"));
    }
    Ok(())
}

pub fn format_fstab_plan(
    fstype: &str,
    uuid: &str,
    uid: u32,
    gid: u32,
) -> Result<FstabPlan, String> {
    let lower = fstype.to_ascii_lowercase();
    if !matches!(lower.as_str(), "ntfs" | "ntfs3" | "ntfs-3g") {
        return Err(format!(
            "target volume uses `{fstype}`, not a verified Windows NTFS filesystem"
        ));
    }
    validate_ntfs_uuid(uuid)?;
    let short_id: String = uuid
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .take(8)
        .collect();
    let short_id = if short_id.is_empty() {
        "games".to_string()
    } else {
        short_id
    };
    let mount_point = format!("/mnt/windows-games-{short_id}");
    let fstab_line = format!(
        "UUID={uuid} {mount_point} ntfs3 uid={uid},gid={gid},umask=022,iocharset=utf8,windows_names,nocase,nofail,x-gvfs-show 0 0"
    );
    Ok(FstabPlan {
        uuid: uuid.to_string(),
        mount_point,
        fstab_line,
    })
}

pub fn apply_fstab_entry(
    fstab_path: &Path,
    mnt_root_prefix: &Path,
    uuid: &str,
    mount_point: &str,
    uid: u32,
    gid: u32,
    reload_systemd: bool,
) -> Result<(), String> {
    validate_ntfs_uuid(uuid)?;
    validate_mount_point(mount_point)?;

    let full_mp = if mnt_root_prefix.as_os_str().is_empty() {
        PathBuf::from(mount_point)
    } else {
        mnt_root_prefix.join(mount_point.trim_start_matches('/'))
    };
    fs::create_dir_all(&full_mp).map_err(|e| format!("mkdir {}: {e}", full_mp.display()))?;
    if let Some(p) = fstab_path.parent()
        && !p.as_os_str().is_empty()
    {
        fs::create_dir_all(p).map_err(|e| format!("mkdir {}: {e}", p.display()))?;
    }
    let existing = fs::read_to_string(fstab_path).unwrap_or_default();
    let needle = format!("UUID={uuid}");
    let already_present = existing.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with(&needle)
            && t[needle.len()..]
                .chars()
                .next()
                .is_none_or(char::is_whitespace)
    });
    if already_present {
        println!(
            "[OK] UUID={uuid} is already present in {} (no duplicate added).",
            fstab_path.display()
        );
    } else {
        if fstab_path.exists() {
            let bak = fstab_path.with_extension("gfl.bak");
            let _ = fs::copy(fstab_path, bak);
        }
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(fstab_path)
            .map_err(|e| format!("open {}: {e}", fstab_path.display()))?;
        writeln!(
            f,
            "\n# Managed by GoForLinux (gfl-ntfs-steam-helper): shared Windows NTFS game drive (nofail prevents boot hang)"
        )
        .map_err(|e| e.to_string())?;
        writeln!(
            f,
            "UUID={uuid} {mount_point} ntfs3 uid={uid},gid={gid},umask=022,iocharset=utf8,windows_names,nocase,nofail,x-gvfs-show 0 0"
        )
        .map_err(|e| e.to_string())?;
        println!(
            "[OK] Added persistent ntfs3 auto-mount for UUID={uuid} at {mount_point} in {}.",
            fstab_path.display()
        );
    }
    if reload_systemd && command_exists("systemctl") {
        let _ = Command::new("systemctl")
            .arg("daemon-reload")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    Ok(())
}

fn resolve_ntfs_volume_info(
    target: &Path,
) -> Result<(String, String, String, Option<PathBuf>), String> {
    let target_s = target.to_string_lossy().into_owned();
    let src = Command::new("findmnt")
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .args(["-no", "SOURCE", "-T", &target_s])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    let mount_root = Command::new("findmnt")
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .args(["-no", "TARGET", "-T", &target_s])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let mut fstype = Command::new("findmnt")
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .args(["-no", "FSTYPE", "-T", &target_s])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    if fstype.is_empty() {
        return Err(format!(
            "could not detect filesystem type for `{}` (is findmnt installed?)",
            target.display()
        ));
    }
    // `fuseblk` is used by ntfs-3g, exFAT-FUSE, VeraCrypt, etc. Probe actual filesystem via `blkid`
    // so non-NTFS volumes are never written as `ntfs3` in `/etc/fstab`.
    if fstype.eq_ignore_ascii_case("fuseblk")
        && !src.is_empty()
        && command_exists("blkid")
        && let Ok(out) = Command::new("blkid")
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .args(["-s", "TYPE", "-o", "value", &src])
            .output()
        && out.status.success()
    {
        let real_type = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if !real_type.is_empty() {
            fstype = real_type;
        }
    }
    let mut uuid = String::new();
    if !src.is_empty()
        && command_exists("blkid")
        && let Ok(out) = Command::new("blkid")
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .args(["-s", "UUID", "-o", "value", &src])
            .output()
        && out.status.success()
    {
        uuid = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
    }
    if uuid.is_empty()
        && !src.is_empty()
        && command_exists("lsblk")
        && let Ok(out) = Command::new("lsblk")
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .args(["-no", "UUID", &src])
            .output()
        && out.status.success()
    {
        uuid = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
    }
    Ok((src, fstype, uuid, mount_root))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_p = dst.join(entry.file_name());
        #[cfg(unix)]
        if ty.is_symlink() {
            let link_target = fs::read_link(entry.path())?;
            let _ = fs::remove_file(&dst_p);
            std::os::unix::fs::symlink(link_target, &dst_p)?;
            continue;
        }
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_p)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), &dst_p)?;
        }
    }
    Ok(())
}

pub fn link_steam_subdir(
    steamapps: &Path,
    subdir: &str,
    linux_target: &Path,
) -> Result<(), String> {
    let path = steamapps.join(subdir);
    fs::create_dir_all(linux_target)
        .map_err(|e| format!("create {}: {e}", linux_target.display()))?;

    if let Ok(meta) = fs::symlink_metadata(&path) {
        if meta.file_type().is_symlink() {
            let dest = fs::read_link(&path).unwrap_or_default();
            println!(
                "[OK] '{}' is already symlinked -> {}",
                path.display(),
                dest.display()
            );
            return Ok(());
        }
        if meta.is_dir() {
            let has_items = fs::read_dir(&path)
                .ok()
                .is_some_and(|mut it| it.next().is_some());
            if has_items {
                println!(
                    "Migrating existing '{subdir}' data from '{}' -> '{}'...",
                    path.display(),
                    linux_target.display()
                );
                copy_dir_recursive(&path, linux_target)
                    .map_err(|e| format!("migrate {subdir}: {e}"))?;
            }
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let backup = steamapps.join(format!("{subdir}.gfl-ntfs-backup.{ts}"));
            fs::rename(&path, &backup).map_err(|e| format!("backup {}: {e}", path.display()))?;
        }
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(linux_target, &path).map_err(|e| {
            format!(
                "failed to create symlink at '{}' (ensure NTFS volume is mounted with ntfs3/ntfs-3g): {e}",
                path.display()
            )
        })?;
    }
    println!(
        "[OK] Linked '{}' -> '{}'.",
        path.display(),
        linux_target.display()
    );
    Ok(())
}

fn configure_flatpak_steam_sandbox(paths_to_expose: &[&Path]) {
    if !command_exists("flatpak") {
        return;
    }
    let has_flatpak_steam = Command::new("flatpak")
        .args(["info", "com.valvesoftware.Steam"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !has_flatpak_steam {
        return;
    }
    for p in paths_to_expose {
        let arg = format!("--filesystem={}", p.display());
        let ok = Command::new("flatpak")
            .args(["override", "--user", "com.valvesoftware.Steam", &arg])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            println!(
                "[OK] Granted Flatpak Steam (`com.valvesoftware.Steam`) access to '{}'.",
                p.display()
            );
        }
    }
}

fn elevate_apply_fstab(uuid: &str, mp: &str, uid: u32, gid: u32) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "/usr/local/bin/gfl-agent".to_string());
    let uid_s = uid.to_string();
    let gid_s = gid.to_string();
    let has_gui =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
    let status = if has_gui && command_exists("pkexec") {
        Command::new("pkexec")
            .args([
                &exe,
                "ntfs-steam",
                "--internal-apply-fstab",
                uuid,
                mp,
                &uid_s,
                &gid_s,
            ])
            .status()
    } else {
        Command::new("sudo")
            .args([
                &exe,
                "ntfs-steam",
                "--internal-apply-fstab",
                uuid,
                mp,
                &uid_s,
                &gid_s,
            ])
            .status()
    }
    .map_err(|e| format!("failed to elevate for fstab update: {e}"))?;
    if !status.success() {
        return Err("elevated /etc/fstab update failed or was cancelled".into());
    }
    Ok(())
}

pub fn run_ntfs_steam(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        println!(
            "Usage:\n  gfl-ntfs-steam-helper <path-to-mounted-SteamLibrary>\n  gfl-ntfs-steam-helper --interactive\n  gfl-ntfs-steam-helper --print-fstab <path>\n  gfl-ntfs-steam-helper --setup-fstab <path>"
        );
        return Ok(());
    }

    if args[0] == "--internal-apply-fstab" {
        if current_euid() != 0 {
            return Err(
                "--internal-apply-fstab must be executed as root via pkexec or sudo".into(),
            );
        }
        if args.len() < 5 {
            return Err("missing arguments to --internal-apply-fstab".into());
        }
        let uid: u32 = args[3].parse().map_err(|_| "invalid UID".to_string())?;
        let gid: u32 = args[4].parse().map_err(|_| "invalid GID".to_string())?;
        return apply_fstab_entry(
            Path::new("/etc/fstab"),
            Path::new(""),
            &args[1],
            &args[2],
            uid,
            gid,
            true,
        );
    }

    if current_euid() == 0 || std::env::var_os("SUDO_USER").is_some() {
        return Err(
            "Do NOT run gfl-ntfs-steam-helper as root or with sudo! Proton prefixes belong in your user home directory.".into(),
        );
    }

    let (mode, mut raw_input, interactive) = match args[0].as_str() {
        "--interactive" => ("link", String::new(), true),
        "--print-fstab" => (
            "print-fstab",
            args.get(1).cloned().unwrap_or_default(),
            false,
        ),
        "--setup-fstab" => (
            "setup-fstab",
            args.get(1).cloned().unwrap_or_default(),
            false,
        ),
        p => ("link", p.to_string(), false),
    };

    if interactive {
        println!("============================================================");
        println!(" GoForLinux — Windows NTFS Steam Library Helper");
        println!(" 共享 Windows NTFS 分区 Steam 游戏库一键兼容与自动挂载向导");
        println!("============================================================");
        let user = std::env::var("USER").unwrap_or_default();
        let mut cands = Vec::new();
        for root in [
            format!("/run/media/{user}"),
            format!("/media/{user}"),
            "/mnt".to_string(),
        ] {
            let rp = PathBuf::from(&root);
            if !rp.is_dir() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&rp) {
                for entry in entries.flatten() {
                    let sub = entry.path();
                    if sub.join("SteamLibrary/steamapps").is_dir() {
                        cands.push(sub.join("SteamLibrary"));
                    } else if sub.join("steamapps").is_dir() {
                        cands.push(sub);
                    }
                }
            }
        }
        if !cands.is_empty() {
            println!("Detected mounted SteamLibrary folder(s):");
            for (i, c) in cands.iter().enumerate() {
                println!("  [{}] {}", i + 1, c.display());
            }
            print!("Enter number [1] or paste full SteamLibrary path: ");
            let _ = io::stdout().flush();
            let mut choice = String::new();
            let _ = io::stdin().read_line(&mut choice);
            let choice = choice.trim();
            if choice.is_empty() {
                raw_input = cands[0].to_string_lossy().into_owned();
            } else if let Ok(n) = choice.parse::<usize>()
                && n >= 1
                && n <= cands.len()
            {
                raw_input = cands[n - 1].to_string_lossy().into_owned();
            } else {
                raw_input = choice.to_string();
            }
        } else {
            println!("Tip: Open your file manager first and mount your Windows game drive.");
            print!("Paste mounted SteamLibrary path: ");
            let _ = io::stdout().flush();
            let _ = io::stdin().read_line(&mut raw_input);
            raw_input = raw_input.trim().to_string();
        }
    }

    let mut lib_path = PathBuf::from(raw_input.trim_end_matches('/'));
    if lib_path.as_os_str().is_empty() {
        return Err("no SteamLibrary path provided".into());
    }
    if lib_path.join("SteamLibrary/steamapps").is_dir() && !lib_path.join("steamapps").is_dir() {
        lib_path = lib_path.join("SteamLibrary");
    }
    let steamapps = lib_path.join("steamapps");
    if !steamapps.is_dir() {
        return Err(format!(
            "'{}' not found. Pass the mounted SteamLibrary folder containing 'steamapps/'.",
            steamapps.display()
        ));
    }

    let (uid, gid) = current_uid_gid();
    if mode == "print-fstab" {
        let (_src, fstype, uuid, _mount_root) = resolve_ntfs_volume_info(&steamapps)?;
        let plan = format_fstab_plan(&fstype, &uuid, uid, gid)?;
        println!("{}", plan.fstab_line);
        return Ok(());
    }

    // Writeability check (detects Windows Fast Startup / hibernation lock early).
    let probe = steamapps.join(format!(".gfl-write-test.{}", std::process::id()));
    if fs::write(&probe, b"").is_err() {
        return Err(format!(
            "'{}' is read-only or locked by Windows Fast Startup (hibernation). Disable Fast Startup in Windows and retry.",
            steamapps.display()
        ));
    }
    let _ = fs::remove_file(&probe);

    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME environment variable is not set".to_string())?;
    let slug: String = steamapps
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    let compat_dir = home.join(".local/share/Steam/ntfs-compatdata").join(&slug);
    let shader_dir = home.join(".local/share/Steam/ntfs-shadercache").join(&slug);
    link_steam_subdir(&steamapps, "compatdata", &compat_dir)?;
    link_steam_subdir(&steamapps, "shadercache", &shader_dir)?;

    // Support both native Steam AND Flatpak Steam (`com.valvesoftware.Steam`)!
    configure_flatpak_steam_sandbox(&[&lib_path, &compat_dir, &shader_dir]);

    let mut display_lib_path = lib_path.clone();
    let compute_permanent_lib_path = |plan_mp: &str, mount_root: Option<&Path>| -> PathBuf {
        let canon_lib = fs::canonicalize(&lib_path).unwrap_or_else(|_| lib_path.clone());
        if let Some(mr) = mount_root {
            let canon_mr = fs::canonicalize(mr).unwrap_or_else(|_| mr.to_path_buf());
            if let Ok(rel) = canon_lib.strip_prefix(&canon_mr)
                && !rel.as_os_str().is_empty()
            {
                return Path::new(plan_mp).join(rel);
            }
        }
        PathBuf::from(plan_mp)
    };

    let mut fstab_mount_point: Option<String> = None;
    if mode == "setup-fstab" {
        let (_src, fstype, uuid, mount_root) = resolve_ntfs_volume_info(&steamapps)?;
        let plan = format_fstab_plan(&fstype, &uuid, uid, gid)?;
        println!("Configuring boot-time auto-mount ({})...", plan.fstab_line);
        elevate_apply_fstab(&plan.uuid, &plan.mount_point, uid, gid)?;
        configure_flatpak_steam_sandbox(&[Path::new(&plan.mount_point)]);
        display_lib_path = compute_permanent_lib_path(&plan.mount_point, mount_root.as_deref());
        fstab_mount_point = Some(plan.mount_point);
    } else if interactive
        && let Ok((_src, fstype, uuid, mount_root)) = resolve_ntfs_volume_info(&steamapps)
        && let Ok(plan) = format_fstab_plan(&fstype, &uuid, uid, gid)
    {
        println!(
            "\nOptional: Auto-mount this Windows NTFS drive at '{}' on every boot (with 'nofail')?",
            plan.mount_point
        );
        print!("Enable boot-time auto-mount? [y/N]: ");
        let _ = io::stdout().flush();
        let mut ans = String::new();
        let _ = io::stdin().read_line(&mut ans);
        if matches!(ans.trim().to_ascii_lowercase().as_str(), "y" | "yes")
            && elevate_apply_fstab(&plan.uuid, &plan.mount_point, uid, gid).is_ok()
        {
            configure_flatpak_steam_sandbox(&[Path::new(&plan.mount_point)]);
            display_lib_path = compute_permanent_lib_path(&plan.mount_point, mount_root.as_deref());
            fstab_mount_point = Some(plan.mount_point);
        }
    }

    let permanent_mounted = fstab_mount_point.as_deref().is_some_and(|mp| {
        Command::new("mountpoint")
            .args(["-q", mp])
            .status()
            .is_ok_and(|s| s.success())
    });
    if fstab_mount_point.is_some() && !permanent_mounted && display_lib_path != lib_path {
        println!(
            "Boot-time auto-mount is configured for '{}' (active after reboot).",
            display_lib_path.display()
        );
        println!(
            "Right now, you can add '{}' in Steam -> Settings -> Storage, or reboot first and add '{}'.",
            lib_path.display(),
            display_lib_path.display()
        );
    } else {
        println!(
            "You can now add '{}' in Steam -> Settings -> Storage and launch Proton games safely!",
            display_lib_path.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fstab_plan_validates_ntfs_uuid_and_applies_idempotently() {
        let plan = format_fstab_plan("ntfs3", "A1B2-C3D4-9988", 1000, 1000).unwrap();
        assert_eq!(plan.mount_point, "/mnt/windows-games-a1b2c3d4");
        assert!(plan.fstab_line.contains("nocase,nofail,x-gvfs-show"));
        assert!(format_fstab_plan("fuseblk", "A1B2C3D4", 1000, 1000).is_err());

        assert!(format_fstab_plan("ext4", "A1B2C3D4", 1000, 1000).is_err());
        assert!(format_fstab_plan("ntfs3", "BAD UUID;rm", 1000, 1000).is_err());
        assert!(validate_mount_point("/etc/shadow").is_err());

        let tmp = tempfile::tempdir().unwrap();
        let fstab = tmp.path().join("etc/fstab");
        apply_fstab_entry(
            &fstab,
            tmp.path(),
            &plan.uuid,
            &plan.mount_point,
            1000,
            1000,
            false,
        )
        .unwrap();
        apply_fstab_entry(
            &fstab,
            tmp.path(),
            &plan.uuid,
            &plan.mount_point,
            1000,
            1000,
            false,
        )
        .unwrap();
        let raw = fs::read_to_string(&fstab).unwrap();
        assert_eq!(raw.matches("UUID=A1B2-C3D4-9988").count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn link_steam_subdir_migrates_existing_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let steamapps = tmp.path().join("SteamLibrary/steamapps");
        fs::create_dir_all(steamapps.join("compatdata/730")).unwrap();
        fs::write(steamapps.join("compatdata/730/pfx"), b"save").unwrap();
        let linux_dst = tmp
            .path()
            .join("home/.local/share/Steam/ntfs-compatdata/lib");
        link_steam_subdir(&steamapps, "compatdata", &linux_dst).unwrap();
        assert!(
            fs::symlink_metadata(steamapps.join("compatdata"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(linux_dst.join("730/pfx")).unwrap(), b"save");
    }
}
