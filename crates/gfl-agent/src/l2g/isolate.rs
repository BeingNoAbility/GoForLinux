//! Boot-time dynamic host disk isolation (`gfl-agent isolate-host`) and deferred Boot #2
//! `P3 (GFL_VAULT)` SquashFS cleanup after Stage-1 consumption.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use gfl_schema::TargetPlanMeta;

use super::config::render_isolate_host_udev_rules;
use crate::sys::{AgentPaths, write_file_mode};

const SHARE_README_BODY: &str = "\
GoForLinux Cross-OS Shared Drive (Windows / macOS / Linux)\r\n\
==========================================================\r\n\
\r\n\
This exFAT partition (GFL_VAULT) is safe to read and write from Windows,\r\n\
macOS, and your portable Ubuntu Linux To Go system.\r\n\
\r\n\
Your Linux system partitions (P1 EFI, P2 Offline Rescue ISO, P4 Root) are\r\n\
intentionally hidden on Windows so Explorer never prompts to format them.\r\n";

fn cmd_stdout_first_line(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(ToOwned::to_owned)
}

fn is_hex4(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Walk canonical `/sys/block/<pk>/device` ancestors to locate the enclosing physical USB device
/// (`usb_device` sysfs directory exposing `idVendor`, `idProduct`, and `power/control`).
pub(crate) fn find_usb_device_sysfs_dir(start_dir: &Path) -> Option<(PathBuf, String, String)> {
    for dir in start_dir.ancestors().take(12) {
        let vid_p = dir.join("idVendor");
        let pid_p = dir.join("idProduct");
        if vid_p.is_file() && pid_p.is_file() {
            let vid = fs::read_to_string(&vid_p).ok()?.trim().to_ascii_lowercase();
            let pid = fs::read_to_string(&pid_p).ok()?.trim().to_ascii_lowercase();
            if is_hex4(&vid) && is_hex4(&pid) {
                return Some((dir.to_path_buf(), vid, pid));
            }
        }
    }
    None
}

/// Execute `gfl-agent isolate-host` (`Before=udisks2.service gdm.service`).
///
/// Dynamically resolves the active portable root disk's kernel name and GPT Disk GUID, disables
/// USB autosuspend directly on the enclosing physical `usb_device` node, writes
/// `/run/udev/rules.d/99-gfl-l2g-isolate-host.rules` hiding all non-USB internal disks + own
/// `P1`/`P2`, and reloads + settles block udev rules synchronously before `udisks2.service`.
pub fn run_isolate_host(paths: &AgentPaths) -> Result<(), String> {
    let meta = paths.load_meta().ok();
    let p1_pu = meta.as_ref().and_then(|m| m.togo_p1_partuuid.as_deref());
    let p2_pu = meta.as_ref().and_then(|m| m.togo_p2_partuuid.as_deref());

    let (root_pk, our_guid, usb_info) = if paths.is_sandboxed() {
        (
            "sdb".to_string(),
            meta.as_ref()
                .and_then(|m| m.togo_disk_guid.clone())
                .unwrap_or_else(|| "00000000-0000-4000-8000-000000000000".into()),
            None,
        )
    } else {
        let root_src = cmd_stdout_first_line("findmnt", &["-no", "SOURCE", "/"])
            .ok_or_else(|| "isolate-host: failed to resolve root mount source".to_string())?;
        let pk = cmd_stdout_first_line("lsblk", &["-no", "PKNAME", &root_src])
            .ok_or_else(|| format!("isolate-host: failed to resolve PKNAME for {root_src}"))?;
        let parent_dev = format!("/dev/{pk}");
        let guid = cmd_stdout_first_line("blkid", &["-s", "PTUUID", "-o", "value", &parent_dev])
            .or_else(|| meta.as_ref().and_then(|m| m.togo_disk_guid.clone()))
            .ok_or_else(|| format!("isolate-host: failed to resolve PTUUID for {parent_dev}"))?;
        let sys_dev = PathBuf::from(format!("/sys/block/{pk}/device"));
        let usb = fs::canonicalize(&sys_dev)
            .ok()
            .and_then(|canon| find_usb_device_sysfs_dir(&canon));
        if let Some((ref usb_dir, _, _)) = usb {
            let pwr = usb_dir.join("power/control");
            if pwr.is_file() {
                let _ = fs::write(&pwr, b"on\n");
            }
        }
        (pk, guid, usb)
    };

    let vid_pid = usb_info
        .as_ref()
        .map(|(_, vid, pid)| (vid.as_str(), pid.as_str()));
    let rules = render_isolate_host_udev_rules(&our_guid, vid_pid, p1_pu, p2_pu);
    let rule_path = paths.root_path("/run/udev/rules.d/99-gfl-l2g-isolate-host.rules");
    write_file_mode(&rule_path, rules.as_bytes(), 0o644)
        .map_err(|e| format!("write {}: {e}", rule_path.display()))?;

    if !paths.is_sandboxed() {
        let _ = Command::new("udevadm")
            .args(["control", "--reload"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("udevadm")
            .args(["trigger", "--subsystem-match=block", "--settle"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("udevadm")
            .args(["settle", "--timeout=15"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    paths.log(&format!(
        "L2G host isolation active (root_pk={root_pk}, disk_guid={our_guid})"
    ));
    Ok(())
}

/// Remove GoForLinux staging vault files (`apt-local.sqfs`, `flatpak-repo.sqfs`,
/// `gfl-cache-manifest.json`, legacy `gfl-vault/`) from `P3 (GFL_VAULT)` inside Boot #2 Stage-1
/// ONLY after staged vaults on `P4` have been consumed, strictly verifying same-parent-disk +
/// GPT Disk GUID pinning and mounting `nosuid,nodev,noexec`.
pub fn cleanup_p3_vault_after_firstboot(paths: &AgentPaths, meta: &TargetPlanMeta) {
    if !meta.linux_to_go || paths.is_sandboxed() || paths.is_done("l2g-p3-cleaned") {
        return;
    }
    let staging = paths.root_path("/var/lib/gfl/staging");
    if staging.join("apt-local.sqfs").is_file() || staging.join("flatpak-repo.sqfs").is_file() {
        paths.log("L2G P3 cleanup deferred: staged .sqfs vault still pending consumption");
        return;
    }
    let Some(p3_pu) = meta.togo_p3_partuuid.as_deref().filter(|s| !s.is_empty()) else {
        return;
    };
    let Some(expected_guid) = meta.togo_disk_guid.as_deref().filter(|s| !s.is_empty()) else {
        return;
    };
    let dev = PathBuf::from(format!(
        "/dev/disk/by-partuuid/{}",
        p3_pu.to_ascii_lowercase()
    ));
    let Ok(p3_canon) = fs::canonicalize(&dev) else {
        paths.log(&format!(
            "L2G P3 cleanup skipped: {} not present",
            dev.display()
        ));
        return;
    };
    // Fail-closed topology verification: P3 MUST live on the exact same parent disk & Disk GUID as `/`.
    let Some(root_src) = cmd_stdout_first_line("findmnt", &["-no", "SOURCE", "/"]) else {
        paths.log("L2G P3 cleanup aborted: unable to resolve root mount source");
        return;
    };
    let Some(root_pk) = cmd_stdout_first_line("lsblk", &["-no", "PKNAME", &root_src]) else {
        paths.log("L2G P3 cleanup aborted: unable to resolve root PKNAME");
        return;
    };
    let Some(p3_pk) =
        cmd_stdout_first_line("lsblk", &["-no", "PKNAME", &p3_canon.to_string_lossy()])
    else {
        paths.log("L2G P3 cleanup aborted: unable to resolve P3 PKNAME");
        return;
    };
    if p3_pk != root_pk {
        paths.log(&format!(
            "SECURITY: L2G P3 cleanup refused (P3 parent `{p3_pk}` != root parent `{root_pk}`)"
        ));
        return;
    }
    let parent_dev = format!("/dev/{root_pk}");
    let Some(actual_guid) =
        cmd_stdout_first_line("blkid", &["-s", "PTUUID", "-o", "value", &parent_dev])
    else {
        paths.log("L2G P3 cleanup aborted: unable to read parent PTUUID");
        return;
    };
    if !actual_guid.eq_ignore_ascii_case(expected_guid) {
        paths.log(&format!(
            "SECURITY: L2G P3 cleanup refused (parent PTUUID `{actual_guid}` != `{expected_guid}`)"
        ));
        return;
    }

    let mp = PathBuf::from("/run/gfl-p3-clean");
    let _ = fs::create_dir_all(&mp);
    let mounted = Command::new("mount")
        .args([
            std::ffi::OsStr::new("-o"),
            std::ffi::OsStr::new("nosuid,nodev,noexec"),
            p3_canon.as_os_str(),
            mp.as_os_str(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !mounted {
        paths.log(&format!(
            "L2G P3 cleanup: failed to mount {}",
            p3_canon.display()
        ));
        return;
    }

    clean_vault_entries_in_dir(&mp);
    let _ = Command::new("sync")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("umount")
        .arg(&mp)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = fs::remove_dir(&mp);
    paths.mark_done("l2g-p3-cleaned");
    paths.log("L2G P3 GFL_VAULT staging files cleaned; Cross-OS Shared Drive ready");
}

pub(crate) fn clean_vault_entries_in_dir(dir: &Path) {
    for rel in [
        "apt-local.sqfs",
        "flatpak-repo.sqfs",
        "gfl-cache-manifest.json",
    ] {
        let p = dir.join(rel);
        if let Ok(meta) = fs::symlink_metadata(&p)
            && meta.file_type().is_file()
        {
            let _ = fs::remove_file(&p);
        }
    }
    let legacy = dir.join("gfl-vault");
    if let Ok(meta) = fs::symlink_metadata(&legacy)
        && meta.file_type().is_dir()
    {
        let _ = fs::remove_dir_all(&legacy);
    }
    let readme = dir.join("README-SHARE.txt");
    if fs::symlink_metadata(&readme).is_err() {
        let _ = fs::write(&readme, SHARE_README_BODY.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_vault_entries_removes_only_gfl_staging_and_preserves_user_files() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("apt-local.sqfs"), b"sqfs").unwrap();
        fs::write(tmp.path().join("flatpak-repo.sqfs"), b"sqfs").unwrap();
        fs::write(tmp.path().join("gfl-cache-manifest.json"), b"{}").unwrap();
        fs::write(tmp.path().join("MyPhotos.zip"), b"precious-user-data").unwrap();
        fs::create_dir_all(tmp.path().join("WorkDocs")).unwrap();
        fs::write(tmp.path().join("WorkDocs/notes.txt"), b"keep").unwrap();

        clean_vault_entries_in_dir(tmp.path());

        assert!(!tmp.path().join("apt-local.sqfs").exists());
        assert!(!tmp.path().join("flatpak-repo.sqfs").exists());
        assert!(!tmp.path().join("gfl-cache-manifest.json").exists());
        assert!(tmp.path().join("README-SHARE.txt").is_file());
        assert_eq!(
            fs::read(tmp.path().join("MyPhotos.zip")).unwrap(),
            b"precious-user-data"
        );
        assert_eq!(
            fs::read(tmp.path().join("WorkDocs/notes.txt")).unwrap(),
            b"keep"
        );
    }

    #[test]
    fn find_usb_device_sysfs_dir_walks_from_scsi_target_to_enclosing_usb_node() {
        let tmp = tempfile::tempdir().unwrap();
        let usb_node = tmp.path().join("usb2/2-1");
        let scsi_dev = usb_node.join("iface-1.0/host0/target0/lun0");
        fs::create_dir_all(&scsi_dev).unwrap();
        fs::write(usb_node.join("idVendor"), "0781\n").unwrap();
        fs::write(usb_node.join("idProduct"), "5588\n").unwrap();

        let (found_dir, vid, pid) =
            find_usb_device_sysfs_dir(&scsi_dev).expect("must locate usb_device ancestor");
        assert_eq!(found_dir, usb_node);
        assert_eq!(vid, "0781");
        assert_eq!(pid, "5588");
    }
}
