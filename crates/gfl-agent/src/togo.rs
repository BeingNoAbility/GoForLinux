//! Linux To Go Portable SSD First-Boot Initializer (`gfl-agent togo-init`).
//!
//! Replaces `gfl-togo-init.sh` (621 LOC) and fixes ALL 6 P0 Linux To Go bugs:
//! 1. Resizes `/sysroot` on composefs/OSTree (Bazzite) or `/` on Ubuntu/Fedora.
//! 2. Waits via `udevadm settle` + bounded retry for `GFLSEED` and NEVER writes
//!    `togo-seeded.done` prematurely when `GFLSEED` is missing on first boot.
//! 3. Verifies `GFLSEED` is `vfat`, `<= 128 MiB`, and on the **same parent whole disk**
//!    as `/` (or `/sysroot`) before mounting or wiping — preventing arbitrary host disk wipes!
//! 4. Checks `umount` exit status before wiping the `GFLSEED` block device.
//! 5. Triggers `systemctl daemon-reload && systemctl start --no-block gfl-firstboot.service`
//!    so apps/IME/codecs provision on **Boot #1** (not Boot #2).
//! 6. Runs `restorecon -RF` when SELinux is active, and deletes the wiped P3 GPT entry via
//!    `sfdisk --delete` so Windows never pops "You need to format the disk".

use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use gfl_schema::{ContainerRuntime, RegionProfile};

use crate::apply::{
    apply_atomic_ime_offline, apply_autologin, apply_dev_cn_mirrors, apply_gaming_offline_tuning,
    apply_windows_like_offline, install_ntfs_steam_shortcut, install_welcome_autostart,
    register_firstboot_unit, setup_ssh_keys, sync_container_access,
};
use crate::sys::{
    AgentPaths, PLAN_META_FILENAME, PLAN_SECRETS_FILENAME, command_exists, ensure_etc_group_entry,
    find_block_by_label, group_exists, restorecon_paths, run_logged, write_file_mode,
};

const MAX_GFLSEED_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToGoAction {
    GrowAndSeed,
    WearProtect,
    RoamingHarden,
}

pub fn run_togo_init(
    paths: &AgentPaths,
    action: ToGoAction,
    seed_dir_override: Option<&Path>,
) -> Result<(), String> {
    match action {
        ToGoAction::WearProtect => {
            apply_wear_protection(paths);
            Ok(())
        }
        ToGoAction::RoamingHarden => {
            apply_roaming_and_host_isolation(paths);
            Ok(())
        }
        ToGoAction::GrowAndSeed => {
            let res = grow_and_seed(paths, seed_dir_override);
            if let Err(ref e) = res {
                emit_togo_fatal_diagnostic(paths, e);
            } else {
                let _ = fs::remove_file(paths.root_path("/etc/issue.d/99-gfl-error.issue"));
            }
            res
        }
    }
}

/// 1. Online rootfs expansion (supports Bazzite composefs writable `/var` AND traditional `/`).
fn expand_rootfs(paths: &AgentPaths) {
    if paths.is_sandboxed() {
        return;
    }
    // On OSTree/composefs (Bazzite), `/` is read-only composefs and `/sysroot` is mounted `ro`,
    // whereas `/var` is a writable (`rw`) mount of the exact same underlying Btrfs filesystem.
    // Always prefer a writable (`!ro`) mountpoint so `btrfs filesystem resize max` succeeds online!
    let mut target_mp = PathBuf::from("/");
    let mut root_src = String::new();
    let mut root_fstype = String::new();
    let mut found_rw = false;

    if command_exists("findmnt") {
        for cand in ["/var", "/", "/sysroot"] {
            if let Ok(out) = Command::new("findmnt")
                .env("LC_ALL", "C")
                .env("LANG", "C")
                .args(["-n", "-o", "SOURCE,FSTYPE,OPTIONS", cand])
                .output()
                && out.status.success()
            {
                let line = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let mut cols = line.split_whitespace();
                if let (Some(src), Some(fst), Some(opts)) = (cols.next(), cols.next(), cols.next())
                    && matches!(fst, "btrfs" | "ext4" | "ext3" | "ext2" | "xfs")
                {
                    let is_ro = opts.split(',').any(|o| o == "ro");
                    if !is_ro {
                        target_mp = PathBuf::from(cand);
                        root_src = src.split('[').next().unwrap_or(src).to_string();
                        root_fstype = fst.to_string();
                        found_rw = true;
                        break;
                    } else if root_fstype.is_empty() {
                        target_mp = PathBuf::from(cand);
                        root_src = src.split('[').next().unwrap_or(src).to_string();
                        root_fstype = fst.to_string();
                    }
                }
            }
        }
    }
    let _ = found_rw;

    let mp_s = target_mp.to_string_lossy().into_owned();
    match root_fstype.as_str() {
        "btrfs" if command_exists("btrfs") => {
            paths.log(&format!("expanding btrfs root filesystem online ({mp_s})"));
            let _ = run_logged(paths, "btrfs", &["filesystem", "resize", "max", &mp_s], &[]);
            return;
        }
        "ext4" | "ext3" | "ext2" if !root_src.is_empty() && command_exists("resize2fs") => {
            paths.log(&format!(
                "expanding {root_fstype} root filesystem online ({root_src})"
            ));
            let _ = run_logged(paths, "resize2fs", &[&root_src], &[]);
            return;
        }
        _ => {}
    }
    if Path::new("/usr/lib/systemd/systemd-growfs").is_file() {
        let _ = run_logged(paths, "/usr/lib/systemd/systemd-growfs", &[&mp_s], &[]);
    } else if command_exists("systemd-growfs") {
        let _ = run_logged(paths, "systemd-growfs", &[&mp_s], &[]);
    }
}

fn write_file_mode_if_changed(path: &Path, data: &[u8], mode: u32) -> std::io::Result<()> {
    if fs::read(path).ok().as_deref() == Some(data) {
        return Ok(());
    }
    write_file_mode(path, data, mode)
}

/// 2. Iron Law 1 — Flash Wear Protection (64M journald cap, zero disk swap, zram, btrfs zstd:1/noatime/ssd).
pub fn apply_wear_protection(paths: &AgentPaths) {
    let journal = "# Managed by GoForLinux (Linux To Go Iron Law 1: Flash Wear Protection)\n\
[Journal]\n\
SystemMaxUse=64M\n\
RuntimeMaxUse=32M\n\
SystemMaxFileSize=16M\n";
    let _ = write_file_mode_if_changed(
        &paths.root_path("/etc/systemd/journald.conf.d/90-gfl-togo.conf"),
        journal.as_bytes(),
        0o644,
    );

    // Disable disk-backed swap ONLY; never run `swapoff -a`, which would disable pure-RAM `/dev/zram*`.
    if !paths.is_sandboxed()
        && command_exists("swapoff")
        && let Ok(swaps) = fs::read_to_string("/proc/swaps")
    {
        for line in swaps.lines().skip(1) {
            if let Some(dev) = line.split_whitespace().next()
                && !dev.starts_with("/dev/zram")
            {
                let _ = run_logged(paths, "swapoff", &[dev], &[]);
            }
        }
    }

    let fstab = paths.root_path("/etc/fstab");
    let mut fstab_has_btrfs = false;
    if fstab.is_file()
        && let Ok(raw) = fs::read_to_string(&fstab)
    {
        let mut out_lines = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                out_lines.push(line.to_string());
                continue;
            }
            let mut cols: Vec<String> = trimmed.split_whitespace().map(ToOwned::to_owned).collect();
            if cols.len() < 4 {
                out_lines.push(line.to_string());
                continue;
            }
            if cols[2] == "swap" {
                continue; // Drop disk swap to protect flash wear!
            }
            if cols[2] == "btrfs" {
                fstab_has_btrfs = true;
                let mut opts: Vec<String> = cols[3]
                    .split(',')
                    .filter(|o| !o.is_empty() && *o != "defaults" && *o != "relatime")
                    .map(ToOwned::to_owned)
                    .collect();
                if !opts.iter().any(|o| o.starts_with("compress=")) {
                    opts.push("compress=zstd:1".into());
                }
                if !opts.iter().any(|o| o == "noatime") {
                    opts.push("noatime".into());
                }
                if !opts.iter().any(|o| o == "ssd") {
                    opts.push("ssd".into());
                }
                cols[3] = opts.join(",");
            }
            out_lines.push(cols.join(" "));
        }
        let rendered_fstab = out_lines.join("\n") + "\n";
        let _ = write_file_mode_if_changed(&fstab, rendered_fstab.as_bytes(), 0o644);
    }

    let mut remounted_btrfs = false;
    if !paths.is_sandboxed() && command_exists("findmnt") {
        for mp in ["/var", "/", "/sysroot"] {
            if let Ok(out) = Command::new("findmnt")
                .env("LC_ALL", "C")
                .env("LANG", "C")
                .args(["-n", "-o", "FSTYPE,OPTIONS", mp])
                .output()
                && out.status.success()
            {
                let line = String::from_utf8_lossy(&out.stdout);
                let mut cols = line.split_whitespace();
                let fstype = cols.next().unwrap_or("");
                let opts = cols.next().unwrap_or("");
                if fstype == "btrfs"
                    && !opts.split(',').any(|o| o == "ro")
                    && run_logged(
                        paths,
                        "mount",
                        &["-o", "remount,compress=zstd:1,noatime,ssd", mp],
                        &[],
                    )
                {
                    remounted_btrfs = true;
                    break;
                }
            }
        }
    }

    // On bootc/OSTree systems (Bazzite) where `/etc/fstab` has no Btrfs entry, install a tiny
    // persistent oneshot unit so `compress=zstd:1,noatime,ssd` is re-applied on EVERY reboot
    // after `ostree-remount.service`.
    if !fstab_has_btrfs && (remounted_btrfs || paths.is_sandboxed()) {
        let exec_bin = if paths.root_path("/usr/local/bin/gfl-agent").is_file() {
            "/usr/local/bin/gfl-agent"
        } else {
            "/usr/bin/gfl-agent"
        };
        let wear_unit = format!(
            "[Unit]\n\
Description=GoForLinux To-Go Persistent Btrfs Flash-Wear Tuning\n\
DefaultDependencies=no\n\
After=local-fs.target ostree-remount.service\n\
Wants=local-fs.target\n\
\n\
[Service]\n\
Type=oneshot\n\
RemainAfterExit=yes\n\
ExecStart={exec_bin} togo-init --action wear-protect\n\
\n\
[Install]\n\
WantedBy=local-fs.target multi-user.target\n"
        );
        let unit_path = paths.root_path("/etc/systemd/system/gfl-togo-wear.service");
        if write_file_mode_if_changed(&unit_path, wear_unit.as_bytes(), 0o644).is_ok() {
            #[cfg(unix)]
            for target_wants in ["local-fs.target.wants", "multi-user.target.wants"] {
                let wants_dir = paths.root_path(&format!("/etc/systemd/system/{target_wants}"));
                let _ = fs::create_dir_all(&wants_dir);
                let link = wants_dir.join("gfl-togo-wear.service");
                let target_str = Path::new("/etc/systemd/system/gfl-togo-wear.service");
                if fs::read_link(&link).ok().as_deref() != Some(target_str) {
                    let _ = fs::remove_file(&link);
                    let _ = std::os::unix::fs::symlink(target_str, &link);
                }
            }
        }
    }

    let zram = "# Managed by GoForLinux (Linux To Go Iron Law 1: Pure-RAM Compressed ZRAM Swap)\n\
[zram0]\n\
zram-size = min(ram / 2, 8192)\n\
compression-algorithm = zstd\n\
swap-priority = 100\n";
    let _ = write_file_mode(
        &paths.root_path("/etc/systemd/zram-generator.conf"),
        zram.as_bytes(),
        0o644,
    );
}

/// 3a. Write roaming & host-disk isolation config files WITHOUT triggering udev storms.
fn write_roaming_and_host_isolation_files(paths: &AgentPaths) {
    let _ = fs::remove_file(paths.root_path("/etc/X11/xorg.conf"));
    if let Ok(entries) = fs::read_dir(paths.root_path("/etc/X11/xorg.conf.d")) {
        for e in entries.flatten() {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            if n.contains("nvidia") {
                let _ = fs::remove_file(e.path());
            }
        }
    }

    let _ = write_file_mode(
        &paths.root_path("/etc/dracut.conf.d/90-gfl-togo-universal.conf"),
        b"# Managed by GoForLinux (Linux To Go Iron Law 4: Cross-Machine Universal Initramfs)\nhostonly=\"no\"\nadd_drivers+=\" uas usb_storage xhci_pci ehci_pci nvme vmd thunderbolt btrfs \"\n",
        0o644,
    );
    let _ = write_file_mode(
        &paths.root_path("/etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules"),
        b"# Managed by GoForLinux (Linux To Go Iron Law 4: Host Internal Disk Isolation)\nSUBSYSTEM==\"block\", ENV{ID_BUS}!=\"usb\", KERNEL==\"nvme*|sd*|vd*|mmcblk*\", ENV{UDISKS_AUTO}=\"0\"\n",
        0o644,
    );
    let _ = write_file_mode(
        &paths.root_path("/etc/systemd/sleep.conf.d/90-gfl-togo.conf"),
        b"# Managed by GoForLinux (Linux To Go Iron Law 4: Safe Cross-PC Portable SSD Roaming)\n[Sleep]\nAllowHibernation=no\nAllowHybridSleep=no\nAllowSuspendThenHibernate=no\n",
        0o644,
    );
}

/// 3b. Reload udev rules and issue a lightweight `change` trigger AFTER `GFLSEED` wipe so
/// `UDISKS_AUTO=0` takes effect for desktop sessions without ever causing a boot-time udev storm.
fn reload_host_isolation_udev_rules(paths: &AgentPaths) {
    if !paths.is_sandboxed() && command_exists("udevadm") {
        let _ = run_logged(paths, "udevadm", &["control", "--reload-rules"], &[]);
        let _ = run_logged(
            paths,
            "udevadm",
            &["trigger", "--subsystem-match=block", "--action=change"],
            &[],
        );
    }
}

/// 3. Iron Law 4 — Cross-Machine Hardware Roaming & Host-Disk Isolation.
pub fn apply_roaming_and_host_isolation(paths: &AgentPaths) {
    write_roaming_and_host_isolation_files(paths);
    reload_host_isolation_udev_rules(paths);
}

fn emit_togo_fatal_diagnostic(paths: &AgentPaths, err: &str) {
    paths.log(&format!("FATAL To-Go grow-and-seed error: {err}"));
    let banner = format!(
        "\n====================================================================\n\
         GoForLinux Linux To Go First-Boot Seeding Failed!\n\
         Reason : {err}\n\
         Details: Inspect /var/log/goforlinux.log (or journalctl -u gfl-togo-early)\n\
         ====================================================================\n"
    );
    let _ = write_file_mode(
        &paths.root_path("/etc/issue.d/99-gfl-error.issue"),
        banner.as_bytes(),
        0o644,
    );
    if !paths.is_sandboxed()
        && let Ok(mut con) = OpenOptions::new().write(true).open("/dev/console")
    {
        let _ = con.write_all(banner.as_bytes());
    }
}

/// Recursively walk `/sys/class/block/<dev>` partitions and `slaves/*` (for `dm-crypt` / LVM /
/// `md` stacks) until reaching the underlying physical whole disk name (e.g. `dm-0 -> sda2 -> sda`).
fn parent_whole_disk_name_at(sys_class_block: &Path, start_name: &str) -> Option<String> {
    let mut cur = start_name.trim().to_string();
    if cur.is_empty() {
        return None;
    }
    for _ in 0..8 {
        let sys_entry = sys_class_block.join(&cur);
        // 1. If this node is a partition whose canonical parent directory is a block device (`dev`
        //    file present, e.g. `/sys/devices/.../block/sda/sda2` -> `sda`), step up to parent.
        if let Ok(resolved) = fs::canonicalize(&sys_entry)
            && let Some(parent) = resolved.parent()
            && parent.join("dev").exists()
            && let Some(pk) = parent.file_name()
        {
            let pk_str = pk.to_string_lossy().into_owned();
            if !pk_str.is_empty() && pk_str != cur {
                cur = pk_str;
                continue;
            }
        }
        // 2. If this node is a stacked virtual block device (`dm-*`, `md*`) with `slaves/*`,
        //    follow its slave(s) down to the underlying partition / physical disk.
        let mut slaves: Vec<String> = fs::read_dir(sys_entry.join("slaves"))
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .collect();
        slaves.sort();
        if let Some(first_slave) = slaves.into_iter().next()
            && first_slave != cur
        {
            cur = first_slave;
            continue;
        }
        if cur.starts_with("dm-") || cur.starts_with("md") {
            return None;
        }
        return Some(cur);
    }
    if cur.starts_with("dm-") || cur.starts_with("md") {
        None
    } else {
        Some(cur)
    }
}

/// Resolve the whole parent disk name (e.g. `sda` or `nvme0n1`) for a partition or dm-crypt/LVM
/// device path.
fn parent_whole_disk_name(dev: &Path) -> Option<String> {
    let canonical = fs::canonicalize(dev).unwrap_or_else(|_| dev.to_path_buf());
    let base = canonical.file_name()?.to_string_lossy().into_owned();
    let sys_class = Path::new("/sys/class/block");
    if sys_class.join(&base).exists()
        && let Some(whole) = parent_whole_disk_name_at(sys_class, &base)
    {
        return Some(whole);
    }
    if command_exists("lsblk")
        && let Ok(out) = Command::new("lsblk")
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .args(["-no", "PKNAME", &canonical.to_string_lossy()])
            .output()
        && out.status.success()
    {
        let pk = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if !pk.is_empty() {
            if sys_class.join(&pk).exists()
                && let Some(whole) = parent_whole_disk_name_at(sys_class, &pk)
            {
                return Some(whole);
            }
            return Some(pk);
        }
    }
    None
}

/// Parse a FAT16/FAT32 volume label directly from a 512-byte boot sector (returns `None` if
/// the sector is not a valid FAT16/FAT32 boot sector or carries an empty/`NO NAME` label).
fn parse_fat_boot_sector_label(sec: &[u8; 512]) -> Option<String> {
    if sec[510] != 0x55 || sec[511] != 0xAA {
        return None;
    }
    let raw_label = if &sec[82..87] == b"FAT32" {
        &sec[71..82]
    } else if &sec[54..57] == b"FAT" {
        &sec[43..54]
    } else {
        return None;
    };
    let s = String::from_utf8_lossy(raw_label).trim().to_string();
    if s.is_empty() || s.eq_ignore_ascii_case("NO NAME") {
        None
    } else {
        Some(s)
    }
}

/// Fail-closed FAT12/FAT16/FAT32 boot-sector magic verifier used whenever `blkid` is absent.
fn verify_fat_boot_sector(dev: &Path) -> Result<(), String> {
    let mut f = fs::File::open(dev).map_err(|e| {
        format!(
            "blkid unavailable and cannot inspect FAT boot sector of `{}`: {e}",
            dev.display()
        )
    })?;
    let mut sec = [0u8; 512];
    f.read_exact(&mut sec).map_err(|e| {
        format!(
            "cannot read 512-byte boot sector of `{}`: {e}",
            dev.display()
        )
    })?;
    let has_sig = sec[510] == 0x55 && sec[511] == 0xAA;
    let is_fat16 = &sec[54..57] == b"FAT";
    let is_fat32 = &sec[82..87] == b"FAT32";
    if !has_sig || (!is_fat16 && !is_fat32) {
        return Err(format!(
            "refusing GFLSEED `{}`: boot sector is not a valid FAT16/FAT32 volume",
            dev.display()
        ));
    }
    Ok(())
}

/// Resolve a `findmnt` / `/proc/mounts` source specification (including Btrfs `[subvol]` suffixes
/// and `UUID=` / `LABEL=` / `PARTUUID=` / `PARTLABEL=` tokens) into a concrete `/dev/...` path.
fn resolve_mount_source_device(raw_src: &str) -> Option<PathBuf> {
    let dev_only = raw_src.split('[').next().unwrap_or(raw_src).trim();
    if dev_only.starts_with("/dev/") {
        return Some(PathBuf::from(dev_only));
    }
    for (prefix, dir) in [
        ("UUID=", "/dev/disk/by-uuid"),
        ("LABEL=", "/dev/disk/by-label"),
        ("PARTUUID=", "/dev/disk/by-partuuid"),
        ("PARTLABEL=", "/dev/disk/by-partlabel"),
    ] {
        if let Some(val) = dev_only.strip_prefix(prefix) {
            let p = Path::new(dir).join(val.trim_matches('"'));
            if p.exists() {
                return Some(fs::canonicalize(&p).unwrap_or(p));
            }
            if command_exists("blkid")
                && let Ok(out) = Command::new("blkid")
                    .env("LC_ALL", "C")
                    .env("LANG", "C")
                    .args(["-t", dev_only, "-o", "device"])
                    .output()
                && out.status.success()
            {
                let resolved = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if resolved.starts_with("/dev/") {
                    return Some(PathBuf::from(resolved));
                }
            }
        }
    }
    None
}

/// Determine the booted whole parent disk name (e.g. `sda`, `nvme0n1`, `vda`) backing the live
/// Linux To Go OS, checking `/var`, `/sysroot`, and `/` (handles Bazzite composefs + OSTree).
fn detect_booted_root_whole_disk() -> Option<String> {
    if command_exists("findmnt") {
        for mp in ["/var", "/sysroot", "/"] {
            if let Ok(out) = Command::new("findmnt")
                .env("LC_ALL", "C")
                .env("LANG", "C")
                .args(["-n", "-o", "SOURCE", mp])
                .output()
                && out.status.success()
            {
                let raw_src = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if let Some(dev) = resolve_mount_source_device(&raw_src)
                    && let Some(pk) = parent_whole_disk_name(&dev)
                {
                    return Some(pk);
                }
            }
        }
    }
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for wanted_mp in ["/var", "/sysroot", "/"] {
            for line in mounts.lines() {
                let mut cols = line.split_whitespace();
                let (Some(src), Some(mp)) = (cols.next(), cols.next()) else {
                    continue;
                };
                if mp == wanted_mp
                    && let Some(dev) = resolve_mount_source_device(src)
                    && let Some(pk) = parent_whole_disk_name(&dev)
                {
                    return Some(pk);
                }
            }
        }
    }
    None
}

/// Check whether block device `dev` is a `vfat` partition labeled `GFLSEED`, using `blkid` first
/// and falling back to a pure-Rust FAT16/FAT32 boot-sector check (immune to udev symlink lag).
fn device_is_vfat_gflseed(dev: &Path) -> bool {
    if command_exists("blkid")
        && let Ok(out) = Command::new("blkid")
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .args([
                "-s",
                "TYPE",
                "-s",
                "LABEL",
                "-o",
                "export",
                &dev.to_string_lossy(),
            ])
            .output()
        && out.status.success()
    {
        let txt = String::from_utf8_lossy(&out.stdout);
        let mut is_vfat = false;
        let mut is_label = false;
        for line in txt.lines() {
            if let Some(t) = line.strip_prefix("TYPE=") {
                is_vfat = t.trim().eq_ignore_ascii_case("vfat");
            } else if let Some(l) = line.strip_prefix("LABEL=") {
                is_label = l.trim().eq_ignore_ascii_case("GFLSEED");
            }
        }
        if is_vfat && is_label {
            return true;
        }
    }
    if let Ok(mut f) = fs::File::open(dev) {
        let mut sec = [0u8; 512];
        if f.read_exact(&mut sec).is_ok()
            && let Some(lbl) = parse_fat_boot_sector_label(&sec)
            && lbl.eq_ignore_ascii_case("GFLSEED")
        {
            return true;
        }
    }
    false
}

/// Deterministically discover `GFLSEED` ONLY among partitions belonging to `root_disk`
/// (`/sys/block/<root_disk>/<part>`), completely bypassing global `/dev/disk/by-label/GFLSEED`
/// races and decoy `GFLSEED` partitions on unrelated host internal disks!
fn find_gflseed_on_disk(root_disk: &str) -> Option<PathBuf> {
    let sys_disk = Path::new("/sys/block").join(root_disk);
    let mut part_names: Vec<String> = fs::read_dir(&sys_disk)
        .ok()?
        .flatten()
        .filter(|e| e.path().join("partition").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    part_names.sort();
    for part in part_names {
        let size_sectors: u64 = fs::read_to_string(sys_disk.join(&part).join("size"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(u64::MAX);
        let bytes = size_sectors.saturating_mul(512);
        if bytes == 0 || bytes > MAX_GFLSEED_BYTES {
            continue;
        }
        let dev = PathBuf::from("/dev").join(&part);
        if dev.exists() && device_is_vfat_gflseed(&dev) {
            return Some(dev);
        }
    }
    None
}

/// Sample-read the beginning and midpoint of a block device after `blkdiscard` to ensure the USB
/// storage bridge actually zeroed sectors rather than silently ignoring `UNMAP`/`TRIM`.
fn verify_device_sectors_zeroed(dev: &Path) -> bool {
    let Ok(mut f) = fs::File::open(dev) else {
        return false;
    };
    let mut buf = [0u8; 4096];
    if f.read_exact(&mut buf).is_err() || buf.iter().any(|&b| b != 0) {
        return false;
    }
    // Check a second sample at 1 MiB offset (inside FAT data region).
    if f.seek(SeekFrom::Start(1024 * 1024)).is_ok()
        && f.read_exact(&mut buf).is_ok()
        && buf.iter().any(|&b| b != 0)
    {
        return false;
    }
    true
}

/// RAII guard guaranteeing `/run/gfl-togo-seed` is unmounted and cleaned up on any early error.
struct SeedMountGuard {
    path: PathBuf,
    active: bool,
}

impl SeedMountGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    #[cfg(unix)]
    fn disarm(&mut self) {
        self.active = false;
    }

    fn unmount_explicit(&mut self) -> bool {
        if !self.active {
            return true;
        }
        self.active = false;
        let ok = Command::new("umount")
            .arg(&self.path)
            .status()
            .is_ok_and(|s| s.success());
        let _ = fs::remove_dir(&self.path);
        ok
    }
}

impl Drop for SeedMountGuard {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            let _ = Command::new("umount").arg(&self.path).status();
            let _ = fs::remove_dir(&self.path);
        }
    }
}

/// Verify that a candidate `GFLSEED` block device is:
/// 1. `vfat` filesystem (verified via `blkid`, or fail-closed FAT boot-sector magic),
/// 2. `<= 128 MiB` in size, AND
/// 3. On the **EXACT SAME parent whole disk** as the booted `/` (or `/sysroot`) volume!
fn verify_safe_gflseed_device(
    paths: &AgentPaths,
    seed_dev: &Path,
) -> Result<(String, u32), String> {
    let canonical = fs::canonicalize(seed_dev).unwrap_or_else(|_| seed_dev.to_path_buf());
    let base = canonical
        .file_name()
        .ok_or_else(|| "invalid GFLSEED device path".to_string())?
        .to_string_lossy()
        .into_owned();

    // Check filesystem type == vfat (fail-closed even when `blkid` is missing).
    if command_exists("blkid") {
        let out = Command::new("blkid")
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .args(["-s", "TYPE", "-o", "value", &canonical.to_string_lossy()])
            .output()
            .map_err(|e| format!("blkid failed: {e}"))?;
        let fstype = String::from_utf8_lossy(&out.stdout)
            .trim()
            .to_ascii_lowercase();
        if fstype != "vfat" {
            return Err(format!(
                "refusing GFLSEED `{}`: filesystem is `{fstype}`, expected `vfat`",
                canonical.display()
            ));
        }
    } else {
        verify_fat_boot_sector(&canonical)?;
    }

    // Check partition size <= 128 MiB via sysfs.
    let size_path = Path::new("/sys/class/block").join(&base).join("size");
    let sectors: u64 = fs::read_to_string(&size_path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(u64::MAX);
    let bytes = sectors.saturating_mul(512);
    if bytes == 0 || bytes > MAX_GFLSEED_BYTES {
        return Err(format!(
            "refusing GFLSEED `{}`: size {bytes} bytes exceeds 128 MiB safety bound",
            canonical.display()
        ));
    }

    // Check same parent disk as `/var`, `/sysroot`, or `/`!
    let seed_parent = parent_whole_disk_name(&canonical)
        .ok_or_else(|| format!("cannot determine parent disk of `{}`", canonical.display()))?;
    let root_parent = detect_booted_root_whole_disk()
        .ok_or_else(|| "cannot determine booted root parent disk".to_string())?;
    if seed_parent != root_parent {
        return Err(format!(
            "SECURITY BLOCK: GFLSEED `{}` is on disk `{seed_parent}`, NOT booted To-Go disk `{root_parent}`!",
            canonical.display()
        ));
    }

    let partnum: u32 =
        fs::read_to_string(Path::new("/sys/class/block").join(&base).join("partition"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
    paths.log(&format!(
        "verified GFLSEED `{}` (vfat, {} MiB, same disk `/dev/{seed_parent}` part #{partnum})",
        canonical.display(),
        bytes / (1024 * 1024)
    ));
    Ok((seed_parent, partnum))
}

fn seed_user_account(
    paths: &AgentPaths,
    username: &str,
    display_name: &str,
    pw_hash: &str,
) -> Result<(), String> {
    let clean_hash = pw_hash
        .split_once(':')
        .map(|(_, h)| h)
        .unwrap_or(pw_hash)
        .trim();

    if !paths.is_sandboxed() {
        let user_exists = Command::new("id")
            .args(["-u", username])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !user_exists && clean_hash.is_empty() {
            return Err(format!(
                "refusing to create To-Go user `{username}` without a password hash (would leave zero loginable accounts after locking root)"
            ));
        }
        if !user_exists
            && !run_logged(
                paths,
                "useradd",
                &["-m", "-s", "/bin/bash", "-c", display_name, username],
                &[],
            )
        {
            return Err(format!(
                "failed to create To-Go user `{username}` via useradd (aborting before wiping GFLSEED)"
            ));
        }
        // Apply password hash IMMEDIATELY after `useradd` (before `usermod -aG`) so a transient
        // failure in secondary groups can never leave the account with a locked `!` password.
        if !clean_hash.is_empty() {
            let mut child = Command::new("chpasswd")
                .arg("-e")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("failed to spawn `chpasswd -e`: {e}"))?;
            if let Some(mut stdin) = child.stdin.take() {
                writeln!(stdin, "{username}:{clean_hash}")
                    .map_err(|e| format!("failed writing password hash to chpasswd: {e}"))?;
            }
            let out = child
                .wait_with_output()
                .map_err(|e| format!("failed waiting on chpasswd: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "chpasswd -e failed for `{username}` (status {}): {}",
                    out.status,
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
        // Lock root account for parity with Mode 1/3/4/5 installers (`rootpw --lock`).
        if command_exists("passwd") {
            let _ = run_logged(paths, "passwd", &["-l", "root"], &[]);
        }
        // Materialize `/usr/lib/group` entries into `/etc/group` (essential for Bazzite `nss-altfiles`!)
        // before calling `usermod -aG`.
        let mut granted_admin = false;
        for grp in [
            "wheel", "sudo", "audio", "video", "render", "plugdev", "netdev",
        ] {
            if group_exists(&paths.root_prefix, grp) {
                let _ = ensure_etc_group_entry(&paths.root_prefix, grp);
                let ok = run_logged(paths, "usermod", &["-aG", grp, username], &[]);
                if matches!(grp, "wheel" | "sudo") {
                    if ok {
                        granted_admin = true;
                    } else {
                        return Err(format!(
                            "failed to add `{username}` to admin group `{grp}` (aborting before wiping GFLSEED)"
                        ));
                    }
                }
            }
        }
        if !granted_admin {
            return Err(format!(
                "neither `wheel` nor `sudo` group was found/applied for `{username}` (aborting before wiping GFLSEED)"
            ));
        }
    } else {
        let passwd_p = paths.root_path("/etc/passwd");
        let mut passwd = fs::read_to_string(&passwd_p).unwrap_or_default();
        let user_exists = passwd
            .lines()
            .any(|l| l.starts_with(&format!("{username}:")));
        if !user_exists && clean_hash.is_empty() {
            return Err(format!(
                "refusing to create To-Go user `{username}` without a password hash (would leave zero loginable accounts after locking root)"
            ));
        }
        fs::create_dir_all(paths.root_path(&format!("/home/{username}")))
            .map_err(|e| format!("create sandbox home dir: {e}"))?;
        if !user_exists {
            passwd.push_str(&format!(
                "{username}:x:1000:1000:{display_name}:/home/{username}:/bin/bash\n"
            ));
            write_file_mode(&passwd_p, passwd.as_bytes(), 0o644)
                .map_err(|e| format!("write sandbox /etc/passwd: {e}"))?;
        }
        // Mirror real-system admin-group materialization in sandbox mode so tests verify `/usr/lib/group`.
        for grp in ["wheel", "sudo"] {
            if group_exists(&paths.root_prefix, grp) {
                let _ = ensure_etc_group_entry(&paths.root_prefix, grp);
                let etc_group = paths.root_path("/etc/group");
                let mut lines: Vec<String> = fs::read_to_string(&etc_group)
                    .unwrap_or_default()
                    .lines()
                    .map(ToOwned::to_owned)
                    .collect();
                let prefix = format!("{grp}:");
                if let Some(existing) = lines.iter_mut().find(|l| l.starts_with(&prefix)) {
                    let members = existing.rsplit(':').next().unwrap_or("");
                    if !members.split(',').any(|m| m == username) {
                        if !members.is_empty() {
                            existing.push(',');
                        }
                        existing.push_str(username);
                    }
                } else {
                    lines.push(format!("{grp}:x:10:{username}"));
                }
                let _ = write_file_mode(&etc_group, (lines.join("\n") + "\n").as_bytes(), 0o644);
            }
        }
        if !clean_hash.is_empty() {
            let shadow_p = paths.root_path("/etc/shadow");
            let mut lines: Vec<String> = fs::read_to_string(&shadow_p)
                .unwrap_or_default()
                .lines()
                .filter(|l| !l.starts_with(&format!("{username}:")))
                .map(ToOwned::to_owned)
                .collect();
            lines.push(format!("{username}:{clean_hash}:19700:0:99999:7:::"));
            write_file_mode(&shadow_p, (lines.join("\n") + "\n").as_bytes(), 0o600)
                .map_err(|e| format!("write sandbox /etc/shadow: {e}"))?;
        }
        write_file_mode(
            &paths.root_path("/etc/sudoers.d/90-goforlinux-togo"),
            format!("{username} ALL=(ALL) ALL\n").as_bytes(),
            0o440,
        )
        .map_err(|e| format!("write sandbox sudoers drop-in: {e}"))?;
    }
    Ok(())
}

fn seed_system_identity(paths: &AgentPaths, meta: &gfl_schema::TargetPlanMeta) {
    let _ = write_file_mode(
        &paths.root_path("/etc/hostname"),
        format!("{}\n", meta.hostname).as_bytes(),
        0o644,
    );
    let hosts_path = paths.root_path("/etc/hosts");
    let hosts_raw = fs::read_to_string(&hosts_path).unwrap_or_default();
    let mut host_lines: Vec<String> = hosts_raw
        .lines()
        .filter(|l| !l.trim_start().starts_with("127.0.1.1"))
        .map(ToOwned::to_owned)
        .collect();
    if !host_lines
        .iter()
        .any(|l| l.trim_start().starts_with("127.0.0.1"))
    {
        host_lines.insert(0, "127.0.0.1\tlocalhost".to_string());
    }
    host_lines.push(format!("127.0.1.1\t{}", meta.hostname));
    let _ = write_file_mode(
        &hosts_path,
        (host_lines.join("\n") + "\n").as_bytes(),
        0o644,
    );
    if !paths.is_sandboxed() && command_exists("hostname") {
        let _ = run_logged(paths, "hostname", &[&meta.hostname], &[]);
    }
    let lang_body = format!("LANG={}\n", meta.locale);
    let _ = write_file_mode(
        &paths.root_path("/etc/locale.conf"),
        lang_body.as_bytes(),
        0o644,
    );
    let _ = write_file_mode(
        &paths.root_path("/etc/default/locale"),
        lang_body.as_bytes(),
        0o644,
    );
    if !paths.is_sandboxed()
        && !matches!(meta.locale.as_str(), "C" | "POSIX")
        && !meta.locale.starts_with("C.")
        && command_exists("locale-gen")
    {
        let _ = run_logged(paths, "locale-gen", &[&meta.locale], &[]);
    }
    // Propagate LANG into PID 1's environment block so the display manager (`plasmalogin`, `gdm`,
    // `sddm`) starting right after `gfl-togo-early.service` immediately renders the user's locale!
    if !paths.is_sandboxed() && !meta.locale.is_empty() && command_exists("systemctl") {
        let lang_env = format!("LANG={}", meta.locale);
        let _ = run_logged(paths, "systemctl", &["set-environment", &lang_env], &[]);
    }

    let tz_link = paths.root_path("/etc/localtime");
    let _ = fs::remove_file(&tz_link);
    #[cfg(unix)]
    {
        let _ =
            std::os::unix::fs::symlink(format!("/usr/share/zoneinfo/{}", meta.timezone), &tz_link);
    }
    let _ = write_file_mode(
        &paths.root_path("/etc/timezone"),
        format!("{}\n", meta.timezone).as_bytes(),
        0o644,
    );
    // Portable To-Go SSD keeps UTC hardware clock interpretation so borrowed host PCs are untouched.
    let _ = write_file_mode(
        &paths.root_path("/etc/adjtime"),
        b"0.0 0 0.0\n0\nUTC\n",
        0o644,
    );
    let _ = write_file_mode(
        &paths.root_path("/etc/vconsole.conf"),
        format!("KEYMAP={}\n", meta.keyboard_layout).as_bytes(),
        0o644,
    );
    let kb_var = meta.keyboard_variant.as_deref().unwrap_or("");
    let kb_body = format!(
        "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"{}\"\nXKBVARIANT=\"{kb_var}\"\nXKBOPTIONS=\"\"\nBACKSPACE=\"guess\"\n",
        meta.keyboard_layout
    );
    let _ = write_file_mode(
        &paths.root_path("/etc/default/keyboard"),
        kb_body.as_bytes(),
        0o644,
    );
    let mut xorg_kb = format!(
        "# Managed by GoForLinux (Linux To Go pre-greeter keyboard layout)\n\
         Section \"InputClass\"\n\
         \tIdentifier \"system-keyboard\"\n\
         \tMatchIsKeyboard \"on\"\n\
         \tOption \"XkbLayout\" \"{}\"\n\
         \tOption \"XkbModel\" \"pc105\"\n",
        meta.keyboard_layout
    );
    if !kb_var.is_empty() {
        xorg_kb.push_str(&format!("\tOption \"XkbVariant\" \"{kb_var}\"\n"));
    }
    xorg_kb.push_str("EndSection\n");
    let _ = write_file_mode(
        &paths.root_path("/etc/X11/xorg.conf.d/00-keyboard.conf"),
        xorg_kb.as_bytes(),
        0o644,
    );
}

fn overwrite_and_unlink(path: &Path) {
    if !path.is_file() {
        return;
    }
    if let Ok(meta) = fs::metadata(path) {
        let len = meta.len().max(4096) as usize;
        if let Ok(mut f) = OpenOptions::new().write(true).open(path) {
            let zeros = vec![0u8; len.min(1024 * 1024)];
            let mut rem = len;
            while rem > 0 {
                let n = rem.min(zeros.len());
                if f.write_all(&zeros[..n]).is_err() {
                    break;
                }
                rem -= n;
            }
            let _ = f.sync_all();
        }
    }
    let _ = fs::remove_file(path);
}

/// Standard IEEE 802.3 CRC-32 (used by UEFI GPT headers and partition arrays).
fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

fn verify_gpt_header_crc(hdr: &[u8]) -> Option<usize> {
    if hdr.len() < 92 || &hdr[0..8] != b"EFI PART" {
        return None;
    }
    let hdr_size = u32::from_le_bytes(hdr[12..16].try_into().ok()?) as usize;
    if !(92..=512).contains(&hdr_size) || hdr_size > hdr.len() {
        return None;
    }
    let stored = u32::from_le_bytes(hdr[16..20].try_into().ok()?);
    let mut tmp = hdr[..hdr_size].to_vec();
    tmp[16..20].fill(0);
    if crc32_ieee(&tmp) == stored {
        Some(hdr_size)
    } else {
        None
    }
}

fn detect_block_logical_sector_size(whole_dev: &Path, file: &fs::File) -> u64 {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::io::AsRawFd;
        // `BLKSSZGET` = `_IO(0x12, 104)` = `0x1268` returns logical block size in bytes (`c_int`).
        const BLKSSZGET: libc::c_ulong = 0x1268;
        let mut ssz: libc::c_int = 0;
        let rc = unsafe { libc::ioctl(file.as_raw_fd(), BLKSSZGET as _, &mut ssz) };
        if rc == 0 && (512..=4096).contains(&ssz) && (ssz as u64).is_power_of_two() {
            return ssz as u64;
        }
    }
    let _ = file;
    if let Some(name) = whole_dev.file_name().and_then(|n| n.to_str())
        && let Ok(raw) = fs::read_to_string(
            Path::new("/sys/block")
                .join(name)
                .join("queue/logical_block_size"),
        )
        && let Ok(v) = raw.trim().parse::<u64>()
        && (512..=4096).contains(&v)
        && v.is_power_of_two()
    {
        return v;
    }
    512
}

/// Pure-Rust UEFI GPT partition deleter + Linux `BLKPG_DEL_PARTITION` ioctl.
///
/// Works on minimal/immutable images (including Ubuntu 26.04 To-Go where `sfdisk`/`partx` are
/// absent) and both 512e and native 4Kn SSDs with strict safety bounds: refuses `partnum < 3`,
/// verifies Primary GPT header & partition-array CRC-32 before touching a single byte, verifies
/// partition size `<= 128 MiB`, updates BOTH Primary and Backup GPT tables + CRC-32s, `fsync`s,
/// and notifies the live kernel via `BLKPG_DEL_PARTITION` without disturbing mounted partitions 1 & 2.
pub(crate) fn delete_gpt_partition_pure_rust(whole_dev: &Path, partnum: u32) -> Result<(), String> {
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(whole_dev)
        .map_err(|e| format!("open {} rw: {e}", whole_dev.display()))?;
    let lba_size = detect_block_logical_sector_size(whole_dev, &f);
    drop(f);
    delete_gpt_partition_pure_rust_with_lba_size(whole_dev, partnum, lba_size)
}

pub(crate) fn delete_gpt_partition_pure_rust_with_lba_size(
    whole_dev: &Path,
    partnum: u32,
    lba_size: u64,
) -> Result<(), String> {
    if partnum < 3 {
        return Err(format!("refusing to delete protected partition #{partnum}"));
    }
    if !(512..=4096).contains(&lba_size) || !lba_size.is_power_of_two() {
        return Err(format!("unsupported logical sector size {lba_size}"));
    }
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(whole_dev)
        .map_err(|e| format!("open {} rw: {e}", whole_dev.display()))?;

    let mut pri_hdr = vec![0u8; lba_size as usize];
    f.seek(SeekFrom::Start(lba_size))
        .map_err(|e| format!("seek primary GPT header: {e}"))?;
    f.read_exact(&mut pri_hdr)
        .map_err(|e| format!("read primary GPT header: {e}"))?;
    let pri_hdr_size = verify_gpt_header_crc(&pri_hdr)
        .ok_or_else(|| "invalid primary GPT header CRC".to_string())?;

    let backup_lba = u64::from_le_bytes(pri_hdr[32..40].try_into().unwrap());
    let entries_lba = u64::from_le_bytes(pri_hdr[72..80].try_into().unwrap());
    let num_entries = u32::from_le_bytes(pri_hdr[80..84].try_into().unwrap()) as usize;
    let entry_size = u32::from_le_bytes(pri_hdr[84..88].try_into().unwrap()) as usize;
    let stored_entries_crc = u32::from_le_bytes(pri_hdr[88..92].try_into().unwrap());

    if !(128..=512).contains(&entry_size) || num_entries == 0 || num_entries > 1024 {
        return Err(format!(
            "unsupported GPT entry geometry (num={num_entries}, size={entry_size})"
        ));
    }
    let idx = (partnum - 1) as usize;
    if idx >= num_entries {
        return Err(format!(
            "partition #{partnum} exceeds GPT num_entries={num_entries}"
        ));
    }

    let array_len = num_entries * entry_size;
    let mut entries = vec![0u8; array_len];
    let entries_off = entries_lba
        .checked_mul(lba_size)
        .ok_or_else(|| "primary GPT entries offset overflow".to_string())?;
    f.seek(SeekFrom::Start(entries_off))
        .map_err(|e| format!("seek primary GPT entries: {e}"))?;
    f.read_exact(&mut entries)
        .map_err(|e| format!("read primary GPT entries: {e}"))?;
    if crc32_ieee(&entries) != stored_entries_crc {
        return Err("primary GPT partition entries CRC mismatch".into());
    }

    let slot = &mut entries[idx * entry_size..(idx + 1) * entry_size];
    if slot[0..16].iter().all(|&b| b == 0) {
        return Ok(()); // Already deleted!
    }
    let first_lba = u64::from_le_bytes(slot[32..40].try_into().unwrap());
    let last_lba = u64::from_le_bytes(slot[40..48].try_into().unwrap());
    let part_bytes = last_lba
        .saturating_sub(first_lba)
        .saturating_add(1)
        .saturating_mul(lba_size);
    if part_bytes == 0 || part_bytes > MAX_GFLSEED_BYTES {
        return Err(format!(
            "refusing to delete GPT partition #{partnum}: size {part_bytes} bytes exceeds 128 MiB safety bound"
        ));
    }

    // Zero the partition entry and recompute CRC-32s.
    slot.fill(0);
    let new_entries_crc = crc32_ieee(&entries);
    pri_hdr[88..92].copy_from_slice(&new_entries_crc.to_le_bytes());
    pri_hdr[16..20].fill(0);
    let new_pri_crc = crc32_ieee(&pri_hdr[..pri_hdr_size]);
    pri_hdr[16..20].copy_from_slice(&new_pri_crc.to_le_bytes());

    f.seek(SeekFrom::Start(entries_off))
        .map_err(|e| format!("seek write primary GPT entries: {e}"))?;
    f.write_all(&entries)
        .map_err(|e| format!("write primary GPT entries: {e}"))?;
    f.seek(SeekFrom::Start(lba_size))
        .map_err(|e| format!("seek write primary GPT header: {e}"))?;
    f.write_all(&pri_hdr)
        .map_err(|e| format!("write primary GPT header: {e}"))?;

    // Update Backup GPT header + partition array if valid.
    if backup_lba > 1
        && let Some(backup_off) = backup_lba.checked_mul(lba_size)
    {
        let mut bak_hdr = vec![0u8; lba_size as usize];
        if f.seek(SeekFrom::Start(backup_off)).is_ok()
            && f.read_exact(&mut bak_hdr).is_ok()
            && let Some(bak_hdr_size) = verify_gpt_header_crc(&bak_hdr)
        {
            let bak_entries_lba = u64::from_le_bytes(bak_hdr[72..80].try_into().unwrap());
            bak_hdr[88..92].copy_from_slice(&new_entries_crc.to_le_bytes());
            bak_hdr[16..20].fill(0);
            let new_bak_crc = crc32_ieee(&bak_hdr[..bak_hdr_size]);
            bak_hdr[16..20].copy_from_slice(&new_bak_crc.to_le_bytes());
            if let Some(bak_entries_off) = bak_entries_lba.checked_mul(lba_size)
                && f.seek(SeekFrom::Start(bak_entries_off)).is_ok()
            {
                let _ = f.write_all(&entries);
            }
            if f.seek(SeekFrom::Start(backup_off)).is_ok() {
                let _ = f.write_all(&bak_hdr);
            }
        }
    }
    let _ = f.sync_all();

    // Inform live Linux kernel to drop ONLY this partition node (`BLKPG_DEL_PARTITION`).
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::io::AsRawFd;
        #[repr(C)]
        struct BlkpgPartition {
            start: i64,
            length: i64,
            pno: i32,
            devname: [u8; 64],
            volname: [u8; 64],
        }
        #[repr(C)]
        struct BlkpgIoctlArg {
            op: i32,
            flags: i32,
            datalen: i32,
            data: *mut BlkpgPartition,
        }
        const BLKPG: libc::c_ulong = 0x1269;
        const BLKPG_DEL_PARTITION: i32 = 2;
        let mut part = BlkpgPartition {
            start: 0,
            length: 0,
            pno: partnum as i32,
            devname: [0; 64],
            volname: [0; 64],
        };
        let arg = BlkpgIoctlArg {
            op: BLKPG_DEL_PARTITION,
            flags: 0,
            datalen: std::mem::size_of::<BlkpgPartition>() as i32,
            data: &mut part,
        };
        // Safety: `arg` and `part` are valid C-layout structs living for the duration of `ioctl`.
        unsafe {
            let _ = libc::ioctl(f.as_raw_fd(), BLKPG as _, &arg);
        }
    }

    Ok(())
}

/// Remove a wiped/verified `GFLSEED` partition from the GPT table (pure Rust first, `sfdisk` fallback).
fn remove_wiped_gflseed_partition(paths: &AgentPaths, parent_disk: &str, partnum: u32) {
    let whole_dev = PathBuf::from(format!("/dev/{parent_disk}"));
    match delete_gpt_partition_pure_rust(&whole_dev, partnum) {
        Ok(()) => {
            paths.log(&format!(
                "removed wiped GFLSEED partition #{partnum} from `{}` (pure-Rust GPT + BLKPG)",
                whole_dev.display()
            ));
        }
        Err(e) => {
            paths.log(&format!(
                "pure-Rust GPT deletion fallback ({e}); trying sfdisk"
            ));
            if command_exists("sfdisk") {
                let whole_s = whole_dev.to_string_lossy().into_owned();
                let part_s = partnum.to_string();
                let _ = run_logged(
                    paths,
                    "sfdisk",
                    &["--no-reread", "--delete", &whole_s, &part_s],
                    &[],
                );
                if command_exists("partx") {
                    let _ = run_logged(paths, "partx", &["-d", "--nr", &part_s, &whole_s], &[]);
                }
            }
        }
    }
}

/// Locate the installed OpenSSH systemd unit name and canonical unit path (supports both
/// Fedora/Bazzite `sshd.service` and Debian/Ubuntu `ssh.service`).
fn detect_ssh_service_unit(paths: &AgentPaths) -> Option<(&'static str, &'static str)> {
    for (unit, unit_path) in [
        ("sshd.service", "/usr/lib/systemd/system/sshd.service"),
        ("sshd.service", "/lib/systemd/system/sshd.service"),
        ("ssh.service", "/usr/lib/systemd/system/ssh.service"),
        ("ssh.service", "/lib/systemd/system/ssh.service"),
    ] {
        if paths.root_path(unit_path).is_file() {
            return Some((unit, unit_path));
        }
    }
    None
}

/// Enable OpenSSH directly during `gfl-togo-early` (before `multi-user.target`) so Bazzite and
/// other images where `sshd.service` ships disabled bring SSH online immediately with
/// `network.target`, without waiting behind `NetworkManager-wait-online` or `gfl-firstboot`.
fn enable_togo_ssh_server(paths: &AgentPaths) -> Option<&'static str> {
    let (unit, unit_path) = detect_ssh_service_unit(paths)?;
    if !paths.is_sandboxed()
        && command_exists("systemctl")
        && run_logged(paths, "systemctl", &["enable", unit], &[])
    {
        return Some(unit);
    }
    let wants = paths.root_path("/etc/systemd/system/multi-user.target.wants");
    let _ = fs::create_dir_all(&wants);
    let link = wants.join(unit);
    let _ = fs::remove_file(&link);
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink(unit_path, &link);
    }
    #[cfg(not(unix))]
    {
        let _ = unit_path;
    }
    Some(unit)
}

/// On OSTree/bootc systems (Bazzite), `/usr/local -> ../var/usrlocal` and `/home -> var/home`
/// are symlinks whose `/var/*` targets are materialized by `systemd-tmpfiles-setup.service`.
/// Materialize any missing `/var/*` target before writing under `/usr/local` or `/home` so
/// `std::fs::create_dir_all` can never fail with `EEXIST (os error 17)` on a dangling symlink.
fn ensure_ostree_var_symlinks(paths: &AgentPaths) {
    for (link_rel, var_rel) in [("/usr/local", "/var/usrlocal"), ("/home", "/var/home")] {
        let link = paths.root_path(link_rel);
        if fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink()) && !link.is_dir() {
            let _ = fs::create_dir_all(paths.root_path(var_rel));
        }
    }
}

/// Atomically write and `fsync` a durable sentinel file (temp file + `sync_all` + rename +
/// parent directory `fsync`) so power loss during `GFLSEED` wiping can never lose committed state.
fn write_durable_sentinel(path: &Path, body: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("sentinel path `{}` has no parent", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("create sentinel dir `{}`: {e}", parent.display()))?;
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("sentinel");
    let tmp = parent.join(format!(".{fname}.tmp.{}", std::process::id()));
    let mut f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("create temp sentinel `{}`: {e}", tmp.display()))?;
    f.write_all(body)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("sync temp sentinel `{}`: {e}", tmp.display()))?;
    drop(f);
    fs::rename(&tmp, path).map_err(|e| {
        format!(
            "rename sentinel `{}` -> `{}`: {e}",
            tmp.display(),
            path.display()
        )
    })?;
    #[cfg(unix)]
    if let Ok(dir_f) = fs::File::open(parent) {
        let _ = dir_f.sync_all();
    }
    Ok(())
}

fn grow_and_seed(paths: &AgentPaths, seed_dir_override: Option<&Path>) -> Result<(), String> {
    if paths.is_done("togo-seeded") {
        paths.log("Linux To Go first-boot seed already completed; skipping");
        return Ok(());
    }

    let committed_sentinel = paths.state_dir.join("togo-identity-committed");
    paths.log("starting Linux To Go pre-display-manager grow-and-seed");
    ensure_ostree_var_symlinks(paths);
    expand_rootfs(paths);
    apply_wear_protection(paths);
    // Write roaming/host-isolation config files ONLY; defer `udevadm trigger` until AFTER GFLSEED
    // discovery & wipe so we never cause a boot-time udev storm that breaks GFLSEED probing!
    write_roaming_and_host_isolation_files(paths);

    // Deterministically discover `GFLSEED` on the booted To-Go whole disk (zero `udevadm settle`,
    // zero vulnerability to decoy host `GFLSEED` partitions; bounded 10s retry for slow USB bridges).
    let mut seed_dev: Option<PathBuf> = None;
    let mut verified_disk: Option<(String, u32)> = None;
    let mut seed_mount_guard: Option<SeedMountGuard> = None;

    let seed_mp: PathBuf = if let Some(ov) = seed_dir_override {
        if !ov.join("gfl/togo").is_dir() && committed_sentinel.is_file() {
            paths.log(
                "recovering cleanly after power loss post-GFLSEED-wipe (togo-identity-committed present)",
            );
            paths.mark_done("togo-seeded");
            let _ = fs::remove_file(&committed_sentinel);
            reload_host_isolation_udev_rules(paths);
            return Ok(());
        }
        // When self-bootstrapped via `GFL_TOGO_REEXECED=1`, re-adopt the already-mounted GFLSEED
        // guard and verified block device so the upgraded agent still wipes & deletes P3 cleanly!
        if !paths.is_sandboxed()
            && std::env::var("GFL_TOGO_REEXECED").as_deref() == Ok("1")
            && let Ok(dev_str) = std::env::var("GFL_TOGO_SEED_DEV")
            && !dev_str.is_empty()
        {
            let dev = PathBuf::from(dev_str);
            let info = verify_safe_gflseed_device(paths, &dev)?;
            seed_dev = Some(dev);
            verified_disk = Some(info);
            seed_mount_guard = Some(SeedMountGuard::new(ov.to_path_buf()));
        }
        ov.to_path_buf()
    } else {
        for attempt in 0..20 {
            let found = if let Some(root_disk) = detect_booted_root_whole_disk() {
                find_gflseed_on_disk(&root_disk)
            } else {
                find_block_by_label("GFLSEED")
            };
            if let Some(dev) = found {
                seed_dev = Some(dev);
                break;
            }
            if attempt < 19 {
                thread::sleep(Duration::from_millis(500));
            }
        }
        let Some(ref dev) = seed_dev else {
            if committed_sentinel.is_file() {
                // Power loss occurred AFTER user identity was committed and AFTER `GFLSEED` was
                // wiped/deleted, but BEFORE `togo-seeded.done` hit disk. Finalize cleanly!
                paths.log(
                    "GFLSEED already wiped after durable togo-identity-committed sentinel; finalizing togo-seeded cleanly",
                );
                let enabled_ssh_unit = paths
                    .load_meta()
                    .ok()
                    .filter(|m| m.enable_ssh_server)
                    .and_then(|_| enable_togo_ssh_server(paths));
                paths.mark_done("togo-seeded");
                let _ = fs::remove_file(&committed_sentinel);
                reload_host_isolation_udev_rules(paths);
                if !paths.is_sandboxed() && command_exists("systemctl") {
                    let _ = run_logged(paths, "systemctl", &["daemon-reload"], &[]);
                    if let Some(ssh_unit) = enabled_ssh_unit {
                        let _ =
                            run_logged(paths, "systemctl", &["start", "--no-block", ssh_unit], &[]);
                    }
                    let _ = run_logged(
                        paths,
                        "systemctl",
                        &["start", "--no-block", "gfl-firstboot.service"],
                        &[],
                    );
                }
                return Ok(());
            }
            // P0 Fix: Do NOT latch `togo-seeded.done` when GFLSEED is missing!
            // Retry cleanly on next boot instead of bricking the To-Go SSD with zero user account.
            paths.log("WARNING: GFLSEED partition not found yet; NOT latching togo-seeded.done");
            return Err("GFLSEED partition not found".into());
        };
        let info = verify_safe_gflseed_device(paths, dev)?;
        verified_disk = Some(info);
        let mp = paths.root_path("/run/gfl-togo-seed");
        let _ = fs::create_dir_all(&mp);
        let ok = run_logged(
            paths,
            "mount",
            &[
                "-o",
                "rw,nosuid,nodev,noexec,umask=0077",
                &dev.to_string_lossy(),
                &mp.to_string_lossy(),
            ],
            &[],
        ) || run_logged(
            paths,
            "mount",
            &[
                "-o",
                "rw,nosuid,nodev,noexec",
                &dev.to_string_lossy(),
                &mp.to_string_lossy(),
            ],
            &[],
        );
        if !ok {
            let _ = fs::remove_dir(&mp);
            return Err(format!(
                "failed to mount verified GFLSEED `{}`",
                dev.display()
            ));
        }
        seed_mount_guard = Some(SeedMountGuard::new(mp.clone()));
        mp
    };

    let togo_dir = seed_mp.join("gfl/togo");
    if !togo_dir.is_dir() {
        return Err(format!(
            "mounted GFLSEED lacks `gfl/togo` directory at {}",
            togo_dir.display()
        ));
    }

    // Install & immediately self-bootstrap (`exec`) the `gfl-agent` bundled in `GFLSEED` when it
    // differs from the running binary, decoupling host app updates from golden image rebuilds.
    let already_reexeced = std::env::var("GFL_TOGO_REEXECED").as_deref() == Ok("1");
    if !already_reexeced
        && let Ok(agent_bin) = fs::read(togo_dir.join("gfl-agent"))
        && agent_bin.starts_with(b"\x7fELF")
    {
        let installed_agent = paths.root_path("/usr/local/bin/gfl-agent");
        let _ = write_file_mode(&installed_agent, &agent_bin, 0o755);
        let _ = write_file_mode(
            &paths.root_path("/usr/local/bin/gfl-doctor"),
            b"#!/bin/sh\nexec /usr/local/bin/gfl-agent doctor \"$@\"\n",
            0o755,
        );
        let _ = write_file_mode(
            &paths.root_path("/usr/local/bin/gfl-ntfs-steam-helper"),
            b"#!/bin/sh\nexec /usr/local/bin/gfl-agent ntfs-steam \"$@\"\n",
            0o755,
        );
        let _ = write_file_mode(
            &paths.root_path("/usr/local/bin/gfl-setup-nvidia-mok"),
            b"#!/bin/sh\nexec /usr/local/bin/gfl-agent setup-nvidia-mok \"$@\"\n",
            0o755,
        );
        // Relabel `/usr/local` (`/var/usrlocal` on Bazzite) BEFORE `exec` so SELinux Enforcing
        // never blocks self-bootstrap or emits an AVC denial.
        restorecon_paths(paths, &["/usr/local"]);
        #[cfg(unix)]
        if !paths.is_sandboxed() && installed_agent.is_file() {
            let self_bytes = std::env::current_exe().ok().and_then(|p| fs::read(p).ok());
            if self_bytes.as_deref() != Some(agent_bin.as_slice()) {
                use std::os::unix::process::CommandExt;
                paths.log("upgrading live To-Go seeder via exec(/usr/local/bin/gfl-agent)");
                if let Some(ref mut g) = seed_mount_guard {
                    g.disarm();
                }
                let mut cmd = Command::new(&installed_agent);
                cmd.args(["togo-init", "--action", "grow-and-seed", "--seed-dir"])
                    .arg(&seed_mp)
                    .env("GFL_TOGO_REEXECED", "1");
                if let Some(ref dev) = seed_dev {
                    cmd.env("GFL_TOGO_SEED_DEV", dev);
                }
                let err = cmd.exec();
                // Only reached if `exec` itself failed — re-arm mount guard and continue cleanly.
                paths.log(&format!(
                    "exec(/usr/local/bin/gfl-agent) failed ({err}); continuing with current binary"
                ));
                if let Some(ref mut g) = seed_mount_guard {
                    g.active = true;
                }
            }
        }
    }

    // Stage plan-meta.json (0644), plan-secrets.json (0600, password stripped after seeding), and receipt.
    let _ = fs::create_dir_all(&paths.lib_dir);
    let seed_meta_path = togo_dir.join(PLAN_META_FILENAME);
    let seed_secrets_path = togo_dir.join(PLAN_SECRETS_FILENAME);
    if !seed_meta_path.is_file() {
        return Err(format!("missing {}", seed_meta_path.display()));
    }
    let meta_bytes = fs::read(&seed_meta_path).map_err(|e| format!("read plan-meta.json: {e}"))?;
    write_file_mode(&paths.plan_meta_path(), &meta_bytes, 0o644)
        .map_err(|e| format!("install plan-meta.json: {e}"))?;

    let mut secrets: gfl_schema::TargetPlanSecrets = if seed_secrets_path.is_file() {
        let raw = fs::read_to_string(&seed_secrets_path)
            .map_err(|e| format!("read plan-secrets.json: {e}"))?;
        serde_json::from_str(&raw).map_err(|e| format!("parse plan-secrets.json: {e}"))?
    } else {
        Default::default()
    };
    let pw_hash = secrets.password_sha512.take().unwrap_or_default();
    let stripped_proxies = secrets.strip_host_only_proxies();
    if stripped_proxies > 0 {
        paths.log(&format!(
            "WARNING: stripped {stripped_proxies} host-only/invalid proxy entry(s) from GFLSEED plan-secrets.json"
        ));
    }
    // Write persistent 0600 plan-secrets.json WITHOUT the ephemeral password hash or host-only proxies!
    let clean_secrets_json = serde_json::to_vec_pretty(&secrets).unwrap_or_else(|_| b"{}".to_vec());
    write_file_mode(&paths.plan_secrets_path(), &clean_secrets_json, 0o600)
        .map_err(|e| format!("install plan-secrets.json: {e}"))?;

    let meta = paths
        .load_meta()
        .map_err(|e| format!("load installed plan-meta.json: {e}"))?;

    // Install offline HTML Setup Receipt & launcher.
    let (receipt_dir, app_dir) = if meta.is_atomic {
        (
            paths.root_path("/usr/local/share/goforlinux"),
            paths.root_path("/usr/local/share/applications"),
        )
    } else {
        (
            paths.root_path("/usr/share/goforlinux"),
            paths.root_path("/usr/share/applications"),
        )
    };
    if let Ok(html) = fs::read(togo_dir.join("setup-receipt.html")) {
        let _ = write_file_mode(&receipt_dir.join("setup-receipt.html"), &html, 0o644);
    }
    if let Ok(desk) = fs::read(togo_dir.join("goforlinux-receipt.desktop")) {
        let _ = write_file_mode(&app_dir.join("goforlinux-receipt.desktop"), &desk, 0o644);
    }

    // Seed user account + password hash (MUST succeed before wiping GFLSEED or marking done!).
    seed_user_account(paths, &meta.username, &meta.display_name, &pw_hash)?;
    seed_system_identity(paths, &meta);

    if let Ok(wifi_bytes) = fs::read(togo_dir.join("goforlinux-wifi.nmconnection")) {
        let dst =
            paths.root_path("/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection");
        let _ = write_file_mode(&dst, &wifi_bytes, 0o600);
        if !paths.is_sandboxed() && command_exists("nmcli") {
            let _ = run_logged(paths, "nmcli", &["connection", "reload"], &[]);
        }
    }

    // Regenerate unique OpenSSH host keys if golden image cleared build-time keys.
    if !paths.is_sandboxed() && Path::new("/etc/ssh").is_dir() && command_exists("ssh-keygen") {
        let has_host_key = fs::read_dir("/etc/ssh")
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.starts_with("ssh_host_") && n.ends_with("_key")
            });
        if !has_host_key {
            let _ = run_logged(paths, "ssh-keygen", &["-A"], &[]);
        }
    }

    if !meta.ssh_authorized_keys.is_empty() || meta.enable_ssh_server {
        let _ = setup_ssh_keys(paths, &meta);
    }
    let enabled_ssh_unit = if meta.enable_ssh_server {
        enable_togo_ssh_server(paths)
    } else {
        None
    };
    if meta.gaming_ready {
        let _ = apply_gaming_offline_tuning(paths, &meta);
        install_ntfs_steam_shortcut(paths, &meta);
    }
    if meta.use_mirrors
        && meta.region == RegionProfile::Cn
        && (meta.dev_toolchain || meta.container_runtime != ContainerRuntime::None)
    {
        let _ = apply_dev_cn_mirrors(paths, &meta);
    }
    if meta.windows_like_desktop {
        let _ = apply_windows_like_offline(paths, &meta);
    }
    // Configure Fedora Atomic / Bazzite IME (`kwinrc`, `fcitx5/profile`, Bazzite announcement
    // seen marker) synchronously Before=display-manager.service so first login has IME active
    // and never pops the obsolete upstream Fcitx5 removal notification.
    if meta.is_atomic && meta.ime_preset != gfl_schema::ImePreset::None {
        let _ = apply_atomic_ime_offline(paths, &meta);
    }
    if meta.is_atomic
        || paths.root_path("/usr/bin/plasma-setup").is_file()
        || paths
            .root_path("/usr/lib/systemd/system/plasma-setup.service")
            .exists()
    {
        let _ = write_file_mode(&paths.root_path("/etc/plasma-setup-done"), b"done\n", 0o644);
    }
    if meta.container_runtime != ContainerRuntime::None {
        sync_container_access(paths, &meta, &secrets);
    }
    if meta.auto_login {
        let _ = apply_autologin(paths, &meta);
    }

    // Arm welcome autostart + background `gfl-firstboot.service`.
    install_welcome_autostart(paths);
    register_firstboot_unit(paths);

    // Restore SELinux contexts on Fedora/Bazzite (resolving OSTree `/usr/local -> /var/usrlocal`)
    // before display-manager / sshd start.
    restorecon_paths(
        paths,
        &["/etc", "/home", "/var/lib/goforlinux", "/usr/local"],
    );

    // Crash-safety: durably persist + fsync `togo-identity-committed` BEFORE wiping `GFLSEED` so
    // an unexpected power loss mid-wipe or between GPT deletion and `togo-seeded.done` cleanly
    // finalizes on the next boot instead of failing with "GFLSEED partition not found".
    write_durable_sentinel(&committed_sentinel, b"committed\n")?;

    // Cryptographically wipe secret files on `GFLSEED` before unmounting.
    overwrite_and_unlink(&seed_secrets_path);
    overwrite_and_unlink(&togo_dir.join("goforlinux-wifi.nmconnection"));
    let _ = fs::write(
        seed_mp.join("gfl-seeded.done"),
        b"GoForLinux To-Go seeded\n",
    );

    if let Some(mut guard) = seed_mount_guard {
        // P0 Fix: Check `umount` return status BEFORE wiping the block device!
        let umount_ok = guard.unmount_explicit();
        if umount_ok {
            if let Some(ref dev) = seed_dev {
                paths.log(&format!(
                    "wiping verified GFLSEED partition `{}` (full deterministic zero-fill up to 128 MiB)",
                    dev.display()
                ));
                if let Ok(mut f) = OpenOptions::new().write(true).open(dev) {
                    let zeros = vec![0u8; 1024 * 1024];
                    for _ in 0..128 {
                        if f.write_all(&zeros).is_err() {
                            break;
                        }
                    }
                    let _ = f.sync_all();
                }
                if !verify_device_sectors_zeroed(dev) {
                    paths.log(
                        "WARNING: post-wipe sample check on GFLSEED detected non-zero sectors",
                    );
                }
                // Issue optional UNMAP/TRIM hint AFTER deterministic zero-overwrite so flash cells
                // are reclaimed even on USB bridges that ignore `blkdiscard`.
                if command_exists("blkdiscard") {
                    let _ = run_logged(paths, "blkdiscard", &["-f", &dev.to_string_lossy()], &[]);
                }
                // P0 Fix: Delete the wiped P3 GPT entry in pure Rust (+ BLKPG_DEL_PARTITION) so
                // Windows never pops "Format disk X:", even on Ubuntu 26.04 lacking `sfdisk`/`partx`.
                if let Some((ref parent_disk, partnum)) = verified_disk
                    && partnum >= 3
                {
                    remove_wiped_gflseed_partition(paths, parent_disk, partnum);
                }
            }
        } else {
            paths.log("WARNING: umount of GFLSEED failed; skipped raw block wipe (secret files already zeroed & unlinked)");
        }
    }

    paths.mark_done("togo-seeded");
    let _ = fs::remove_file(&committed_sentinel);

    // Apply udev host-disk isolation rules cleanly AFTER GFLSEED wipe/deletion.
    reload_host_isolation_udev_rules(paths);

    // P0 Fix: Start `gfl-firstboot.service` (and `sshd.service` when enabled, since PID 1 already
    // computed the Boot #1 transaction before `gfl-togo-early` enabled it) non-blockingly on Boot #1!
    if !paths.is_sandboxed() && command_exists("systemctl") {
        let _ = run_logged(paths, "systemctl", &["daemon-reload"], &[]);
        if let Some(ssh_unit) = enabled_ssh_unit {
            let _ = run_logged(paths, "systemctl", &["start", "--no-block", ssh_unit], &[]);
        }
        let _ = run_logged(
            paths,
            "systemctl",
            &["start", "--no-block", "gfl-firstboot.service"],
            &[],
        );
    }

    paths.log("Linux To Go grow-and-seed completed cleanly");
    Ok(())
}

/// Sync keyboard layout & variant with live `systemd-localed` on Linux To Go first boot
/// (`gfl-togo-early.service` runs before `dbus`/`systemd-localed` are started).
pub fn sync_live_keymap(paths: &AgentPaths, meta: &gfl_schema::TargetPlanMeta) {
    if paths.is_sandboxed() || meta.keyboard_layout.is_empty() || !command_exists("localectl") {
        return;
    }
    let kb_var = meta.keyboard_variant.as_deref().unwrap_or("");
    if !kb_var.is_empty() {
        let _ = run_logged(
            paths,
            "localectl",
            &["set-x11-keymap", &meta.keyboard_layout, "pc105", kb_var],
            &[],
        );
    } else {
        let _ = run_logged(
            paths,
            "localectl",
            &["set-x11-keymap", &meta.keyboard_layout, "pc105"],
            &[],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_schema::{DistroFamily, ImePreset, TargetPlanMeta, TargetPlanSecrets};

    fn sample_meta() -> TargetPlanMeta {
        TargetPlanMeta {
            schema_version: 1,
            gfl_version: "0.4.0".into(),
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            family: DistroFamily::Ubuntu,
            is_atomic: false,
            is_togo: true,
            dualboot_safe: false,
            ubuntu_codename: Some("resolute".into()),
            fedora_version: "45".into(),
            region: RegionProfile::Cn,
            username: "alex".into(),
            display_name: "Alex".into(),
            hostname: "alex-togo".into(),
            locale: "zh_CN.UTF-8".into(),
            timezone: "Asia/Shanghai".into(),
            keyboard_layout: "us".into(),
            keyboard_variant: None,
            ime_preset: ImePreset::Pinyin,
            cjk_font_tuning: true,
            multimedia_codecs: true,
            auto_gpu_driver: true,
            gaming_ready: true,
            windows_like_desktop: true,
            dev_toolchain: true,
            container_runtime: ContainerRuntime::PodmanRootless,
            dotfiles_repo: None,
            recipe_share_url: "https://beingnoability.github.io/GoForLinux/".into(),
            auto_login: true,
            enable_ssh_server: true,
            ssh_authorized_keys: vec!["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITest alex@pc".into()],
            use_mirrors: true,
            dnf_override: false,
            pkg_mirrors: vec!["https://mirrors.tuna.tsinghua.edu.cn/ubuntu".into()],
            rpmfusion_mirrors: vec![],
            flathub_mirrors: vec!["https://dl.flathub.org/repo".into()],
            apt_packages: vec![],
            dnf_packages: vec![],
            needs_rpmfusion: false,
            direct_packages: vec![],
            flatpak_ids: vec![],
        }
    }

    #[test]
    fn togo_grow_and_seed_applies_wear_roaming_identity_and_wipes_secrets() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let seed = tmp.path().join("seed");
        fs::create_dir_all(root.join("etc")).unwrap();
        fs::write(
            root.join("etc/fstab"),
            "LABEL=GFLROOT / btrfs defaults,relatime 0 0\n/swapfile none swap sw 0 0\n",
        )
        .unwrap();

        let togo_dir = seed.join("gfl/togo");
        fs::create_dir_all(&togo_dir).unwrap();
        fs::write(
            togo_dir.join(PLAN_META_FILENAME),
            serde_json::to_vec_pretty(&sample_meta()).unwrap(),
        )
        .unwrap();
        let secrets = TargetPlanSecrets {
            proxy_http: Some("http://192.168.1.2:7890".into()),
            proxy_https: Some("http://192.168.1.2:7890".into()),
            no_proxy: "localhost".into(),
            password_sha512: Some("$6$rounds=5000$saltsalt$hashhash".into()),
        };
        fs::write(
            togo_dir.join(PLAN_SECRETS_FILENAME),
            serde_json::to_vec_pretty(&secrets).unwrap(),
        )
        .unwrap();
        fs::write(
            togo_dir.join("goforlinux-wifi.nmconnection"),
            "[connection]\nid=Home\n",
        )
        .unwrap();

        let paths = AgentPaths::resolve(Some(root.clone()), None, None);
        run_togo_init(&paths, ToGoAction::GrowAndSeed, Some(&seed)).unwrap();

        // Wear protection applied: swap removed, btrfs opts hardened.
        let fstab = fs::read_to_string(root.join("etc/fstab")).unwrap();
        assert!(!fstab.contains("swap"));
        assert!(fstab.contains("compress=zstd:1"));
        assert!(fstab.contains("noatime"));

        // Identity + UTC RTC + SSH keys + Wi-Fi seeded!
        assert_eq!(
            fs::read_to_string(root.join("etc/hostname"))
                .unwrap()
                .trim(),
            "alex-togo"
        );
        assert!(
            fs::read_to_string(root.join("etc/shadow"))
                .unwrap()
                .contains("$6$rounds=5000")
        );
        assert!(
            root.join("etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection")
                .is_file()
        );
        assert!(root.join("home/alex/.ssh/authorized_keys").is_file());
        let xorg_kb =
            fs::read_to_string(root.join("etc/X11/xorg.conf.d/00-keyboard.conf")).unwrap();
        assert!(xorg_kb.contains("\"XkbLayout\" \"us\""));

        // Ephemeral password hash stripped from installed plan-secrets.json AND wiped from GFLSEED!
        assert!(!togo_dir.join(PLAN_SECRETS_FILENAME).exists());
        assert!(!togo_dir.join("goforlinux-wifi.nmconnection").exists());
        let installed_secrets = fs::read_to_string(paths.plan_secrets_path()).unwrap();
        assert!(!installed_secrets.contains("$6$"));
        assert!(installed_secrets.contains("192.168.1.2:7890"));
        assert!(paths.is_done("togo-seeded"));
    }

    #[test]
    fn togo_strips_host_only_loopback_proxy_and_applies_bazzite_ime_and_announcement_before_dm() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let seed = tmp.path().join("seed");
        fs::create_dir_all(root.join("etc")).unwrap();
        let ann_dir = root.join("usr/share/ublue-os/announcements");
        fs::create_dir_all(&ann_dir).unwrap();
        let sample_ann = "{\n  \"title\": \"Changes to Fcitx5 on Bazzite\"\n}\n";
        fs::write(ann_dir.join("fcitx5-flatpak.msg.json"), sample_ann).unwrap();

        let togo_dir = seed.join("gfl/togo");
        fs::create_dir_all(&togo_dir).unwrap();
        let mut meta = sample_meta();
        meta.is_atomic = true;
        meta.distro_id = "bazzite-kde".into();
        meta.family = DistroFamily::Fedora;
        meta.ime_preset = ImePreset::Pinyin;
        meta.container_runtime = ContainerRuntime::Docker;
        fs::write(
            togo_dir.join(PLAN_META_FILENAME),
            serde_json::to_vec_pretty(&meta).unwrap(),
        )
        .unwrap();
        let loopback_secrets = TargetPlanSecrets {
            proxy_http: Some("http://127.0.0.1:7890".into()),
            proxy_https: Some("http://127.0.0.1:7890".into()),
            no_proxy: "localhost,127.0.0.1".into(),
            password_sha512: Some("$6$rounds=5000$bazzsalt$bazzhash".into()),
        };
        fs::write(
            togo_dir.join(PLAN_SECRETS_FILENAME),
            serde_json::to_vec_pretty(&loopback_secrets).unwrap(),
        )
        .unwrap();

        let paths = AgentPaths::resolve(Some(root.clone()), None, None);
        run_togo_init(&paths, ToGoAction::GrowAndSeed, Some(&seed)).unwrap();

        // Loopback proxy stripped during grow-and-seed: not in plan-secrets.json, not in podman drop-in!
        let installed: TargetPlanSecrets =
            serde_json::from_str(&fs::read_to_string(paths.plan_secrets_path()).unwrap()).unwrap();
        assert!(installed.proxy_http.is_none());
        assert!(installed.proxy_https.is_none());
        assert!(installed.no_proxy.is_empty());
        assert!(
            !root
                .join("etc/systemd/system/podman.service.d/95-goforlinux-proxy.conf")
                .exists()
        );
        assert!(
            !root
                .join("etc/environment.d/95-goforlinux-proxy.conf")
                .exists()
        );

        // Bazzite IME & announcement seen marker written synchronously before display-manager!
        let kwinrc = fs::read_to_string(root.join("etc/xdg/kwinrc")).unwrap();
        assert!(
            kwinrc.contains("/var/lib/flatpak/exports/share/applications/org.fcitx.Fcitx5.desktop")
        );
        let fp_profile = fs::read_to_string(
            root.join("home/alex/.var/app/org.fcitx.Fcitx5/config/fcitx5/profile"),
        )
        .unwrap();
        assert!(fp_profile.contains("DefaultIM=pinyin"));

        let seen_dir = root.join("home/alex/.local/share/bazzite/announcements_seen");
        let seen_files: Vec<_> = fs::read_dir(&seen_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(seen_files.len(), 1);
        assert_eq!(seen_files[0].len(), 64);
    }

    #[test]
    fn delete_gpt_partition_pure_rust_updates_primary_and_backup_crc_and_blocks_protected_parts() {
        let tmp = tempfile::tempdir().unwrap();
        let img = tmp.path().join("disk.img");
        let total_lbas: u64 = 100_000; // ~50 MiB
        let backup_lba = total_lbas - 1;
        let bak_entries_lba = total_lbas - 33;
        let mut disk = vec![0u8; (total_lbas * 512) as usize];

        // Build 3 GPT entries: P1 (EFI), P2 (Root), P3 (32 MiB GFLSEED).
        let mut entries = vec![0u8; 128 * 128];
        let set_entry = |arr: &mut [u8], idx: usize, first: u64, last: u64| {
            let s = &mut arr[idx * 128..(idx + 1) * 128];
            s[0..16].fill(0x11 + idx as u8);
            s[16..32].fill(0x22 + idx as u8);
            s[32..40].copy_from_slice(&first.to_le_bytes());
            s[40..48].copy_from_slice(&last.to_le_bytes());
        };
        set_entry(&mut entries, 0, 2048, 4095);
        set_entry(&mut entries, 1, 4096, 30000);
        set_entry(&mut entries, 2, 30001, 95536); // ~32 MiB <= 128 MiB

        let ecrc = crc32_ieee(&entries);
        let write_hdr = |buf: &mut [u8], cur: u64, alt: u64, ent_lba: u64| {
            buf[0..8].copy_from_slice(b"EFI PART");
            buf[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
            buf[12..16].copy_from_slice(&92u32.to_le_bytes());
            buf[24..32].copy_from_slice(&cur.to_le_bytes());
            buf[32..40].copy_from_slice(&alt.to_le_bytes());
            buf[72..80].copy_from_slice(&ent_lba.to_le_bytes());
            buf[80..84].copy_from_slice(&128u32.to_le_bytes());
            buf[84..88].copy_from_slice(&128u32.to_le_bytes());
            buf[88..92].copy_from_slice(&ecrc.to_le_bytes());
            let hcrc = crc32_ieee(&buf[..92]);
            buf[16..20].copy_from_slice(&hcrc.to_le_bytes());
        };

        write_hdr(&mut disk[512..1024], 1, backup_lba, 2);
        disk[2 * 512..2 * 512 + entries.len()].copy_from_slice(&entries);
        disk[(bak_entries_lba * 512) as usize..(bak_entries_lba * 512) as usize + entries.len()]
            .copy_from_slice(&entries);
        write_hdr(
            &mut disk[(backup_lba * 512) as usize..(backup_lba * 512) as usize + 512],
            backup_lba,
            1,
            bak_entries_lba,
        );
        fs::write(&img, &disk).unwrap();

        // Protected partitions 1 & 2 MUST be refused.
        assert!(delete_gpt_partition_pure_rust(&img, 1).is_err());
        assert!(delete_gpt_partition_pure_rust(&img, 2).is_err());

        // Partition 3 MUST succeed, zero entry 2, and preserve valid Primary & Backup CRCs.
        delete_gpt_partition_pure_rust(&img, 3).unwrap();
        let after = fs::read(&img).unwrap();
        assert!(verify_gpt_header_crc(&after[512..1024]).is_some());
        assert!(
            verify_gpt_header_crc(
                &after[(backup_lba * 512) as usize..(backup_lba * 512) as usize + 512]
            )
            .is_some()
        );
        let pri_ent = &after[2 * 512..2 * 512 + 128 * 128];
        let bak_ent =
            &after[(bak_entries_lba * 512) as usize..(bak_entries_lba * 512) as usize + 128 * 128];
        assert_eq!(pri_ent, bak_ent);
        assert!(pri_ent[0..16].iter().any(|&b| b != 0)); // P1 intact
        assert!(pri_ent[128..144].iter().any(|&b| b != 0)); // P2 intact
        assert!(pri_ent[256..384].iter().all(|&b| b == 0)); // P3 deleted!
        let new_ecrc = u32::from_le_bytes(after[512 + 88..512 + 92].try_into().unwrap());
        assert_eq!(new_ecrc, crc32_ieee(pri_ent));
    }

    #[test]
    fn fat_boot_sector_label_and_mount_source_helpers_work() {
        let mut fat32 = [0u8; 512];
        fat32[510] = 0x55;
        fat32[511] = 0xAA;
        fat32[82..87].copy_from_slice(b"FAT32");
        fat32[71..82].copy_from_slice(b"GFLSEED    ");
        assert_eq!(
            parse_fat_boot_sector_label(&fat32).as_deref(),
            Some("GFLSEED")
        );

        fat32[71..82].copy_from_slice(b"NO NAME    ");
        assert_eq!(parse_fat_boot_sector_label(&fat32), None);

        let mut fat16 = [0u8; 512];
        fat16[510] = 0x55;
        fat16[511] = 0xAA;
        fat16[54..57].copy_from_slice(b"FAT");
        fat16[43..54].copy_from_slice(b"GFLSEED    ");
        assert_eq!(
            parse_fat_boot_sector_label(&fat16).as_deref(),
            Some("GFLSEED")
        );

        assert_eq!(
            resolve_mount_source_device("/dev/sda2[/root]"),
            Some(PathBuf::from("/dev/sda2"))
        );
        assert_eq!(
            resolve_mount_source_device("/dev/nvme0n1p3[/ostree/deploy/default/var]"),
            Some(PathBuf::from("/dev/nvme0n1p3"))
        );
    }

    #[test]
    fn togo_respects_use_mirrors_false_writes_plasma_setup_done_and_emits_error_issue() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let seed = tmp.path().join("seed");
        fs::create_dir_all(root.join("etc")).unwrap();
        let paths = AgentPaths::resolve(Some(root.clone()), None, None);

        // Missing gfl/togo triggers fatal diagnostic banner at `/etc/issue.d/99-gfl-error.issue`.
        assert!(run_togo_init(&paths, ToGoAction::GrowAndSeed, Some(&seed)).is_err());
        let issue = fs::read_to_string(root.join("etc/issue.d/99-gfl-error.issue")).unwrap();
        assert!(issue.contains("First-Boot Seeding Failed"));

        // Now populate valid atomic Bazzite seed with `use_mirrors: false` and stock `sshd.service`.
        fs::create_dir_all(root.join("usr/lib/systemd/system")).unwrap();
        fs::write(
            root.join("usr/lib/systemd/system/sshd.service"),
            "[Unit]\nDescription=OpenSSH\n",
        )
        .unwrap();
        let togo_dir = seed.join("gfl/togo");
        fs::create_dir_all(&togo_dir).unwrap();
        let mut meta = sample_meta();
        meta.is_atomic = true;
        meta.use_mirrors = false;
        meta.distro_id = "bazzite-kde".into();
        fs::write(
            togo_dir.join(PLAN_META_FILENAME),
            serde_json::to_vec_pretty(&meta).unwrap(),
        )
        .unwrap();
        fs::write(
            togo_dir.join(PLAN_SECRETS_FILENAME),
            br#"{"password_sha512":"$6$rounds=5000$salt$hash"}"#,
        )
        .unwrap();

        run_togo_init(&paths, ToGoAction::GrowAndSeed, Some(&seed)).unwrap();
        assert!(!root.join("etc/issue.d/99-gfl-error.issue").exists());
        assert!(root.join("etc/plasma-setup-done").is_file());
        #[cfg(unix)]
        assert!(
            fs::symlink_metadata(
                root.join("etc/systemd/system/multi-user.target.wants/sshd.service")
            )
            .is_ok_and(|m| m.file_type().is_symlink()),
            "enable_ssh_server must enable sshd.service directly during gfl-togo-early"
        );
        assert!(
            !root
                .join("etc/environment.d/60-goforlinux-cn-dev.conf")
                .exists()
        );
        assert!(!root.join("home/alex/.config/pip/pip.conf").exists());
    }

    #[cfg(unix)]
    #[test]
    fn togo_materializes_dangling_ostree_usr_local_and_home_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let seed = tmp.path().join("seed");
        fs::create_dir_all(root.join("etc")).unwrap();
        fs::create_dir_all(root.join("usr")).unwrap();
        fs::create_dir_all(root.join("var")).unwrap();
        // Exact fresh bootc/OSTree Bazzite layout before `systemd-tmpfiles-setup.service`:
        // `/usr/local -> ../var/usrlocal` and `/home -> var/home` exist as DANGLING symlinks!
        std::os::unix::fs::symlink("../var/usrlocal", root.join("usr/local")).unwrap();
        std::os::unix::fs::symlink("var/home", root.join("home")).unwrap();
        assert!(!root.join("usr/local").is_dir());
        assert!(!root.join("home").is_dir());

        let togo_dir = seed.join("gfl/togo");
        fs::create_dir_all(&togo_dir).unwrap();
        let mut meta = sample_meta();
        meta.is_atomic = true;
        meta.distro_id = "bazzite-kde".into();
        fs::write(
            togo_dir.join(PLAN_META_FILENAME),
            serde_json::to_vec_pretty(&meta).unwrap(),
        )
        .unwrap();
        fs::write(
            togo_dir.join(PLAN_SECRETS_FILENAME),
            br#"{"password_sha512":"$6$rounds=5000$salt$hash"}"#,
        )
        .unwrap();
        fs::write(togo_dir.join("gfl-agent"), b"\x7fELFdummy").unwrap();

        let paths = AgentPaths::resolve(Some(root.clone()), None, None);
        run_togo_init(&paths, ToGoAction::GrowAndSeed, Some(&seed)).unwrap();

        assert!(
            root.join("var/usrlocal/lib/goforlinux/plan-meta.json")
                .is_file()
        );
        assert!(root.join("var/usrlocal/bin/gfl-agent").is_file());
        assert!(root.join("var/home/alex/.ssh/authorized_keys").is_file());
    }

    #[test]
    fn togo_fails_closed_on_empty_password_hash_and_recovers_after_identity_committed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let seed = tmp.path().join("seed");
        fs::create_dir_all(root.join("etc")).unwrap();
        let togo_dir = seed.join("gfl/togo");
        fs::create_dir_all(&togo_dir).unwrap();
        let meta = sample_meta();
        fs::write(
            togo_dir.join(PLAN_META_FILENAME),
            serde_json::to_vec_pretty(&meta).unwrap(),
        )
        .unwrap();
        // Empty `plan-secrets.json` (no password_sha512) -> MUST fail closed!
        fs::write(togo_dir.join(PLAN_SECRETS_FILENAME), b"{}").unwrap();

        let paths = AgentPaths::resolve(Some(root.clone()), None, None);
        let err = run_togo_init(&paths, ToGoAction::GrowAndSeed, Some(&seed)).unwrap_err();
        assert!(
            err.contains("without a password hash"),
            "expected fail-closed empty password hash error, got: {err}"
        );
        assert!(!paths.is_done("togo-seeded"));
        assert!(!root.join("etc/passwd").exists());

        // Simulate power loss AFTER `togo-identity-committed` was fsynced and GFLSEED was wiped:
        // next boot with missing GFLSEED recovers cleanly and latches `togo-seeded`!
        let wiped_seed = tmp.path().join("wiped-seed");
        fs::create_dir_all(&wiped_seed).unwrap();
        write_durable_sentinel(
            &paths.state_dir.join("togo-identity-committed"),
            b"committed\n",
        )
        .unwrap();
        run_togo_init(&paths, ToGoAction::GrowAndSeed, Some(&wiped_seed))
            .expect("must recover cleanly when togo-identity-committed sentinel is present");
        assert!(paths.is_done("togo-seeded"));
        assert!(!paths.state_dir.join("togo-identity-committed").exists());
    }

    #[test]
    fn delete_gpt_partition_pure_rust_supports_4kn_logical_sectors() {
        let tmp = tempfile::tempdir().unwrap();
        let img = tmp.path().join("togo-4kn.img");
        let lba_size = 4096u64;
        let total_lbas = 256u64;
        let backup_lba = total_lbas - 1;
        let bak_entries_lba = backup_lba - 4; // 128 * 128 = 16384 bytes = 4 x 4Kn LBAs
        let mut disk = vec![0u8; (total_lbas * lba_size) as usize];

        let mut entries = vec![0u8; 128 * 128];
        // P1: ESP (LBA 8..20)
        entries[0..16].copy_from_slice(&[0x28; 16]);
        entries[16..32].copy_from_slice(&[0x01; 16]);
        entries[32..40].copy_from_slice(&8u64.to_le_bytes());
        entries[40..48].copy_from_slice(&20u64.to_le_bytes());
        // P2: Root (LBA 21..200)
        entries[128..144].copy_from_slice(&[0xAF; 16]);
        entries[144..160].copy_from_slice(&[0x02; 16]);
        entries[160..168].copy_from_slice(&21u64.to_le_bytes());
        entries[168..176].copy_from_slice(&200u64.to_le_bytes());
        // P3: GFLSEED (LBA 201..240 = 40 * 4096 = 160 KiB <= 128 MiB)
        entries[256..272].copy_from_slice(&[0xA2; 16]);
        entries[272..288].copy_from_slice(&[0x03; 16]);
        entries[288..296].copy_from_slice(&201u64.to_le_bytes());
        entries[296..304].copy_from_slice(&240u64.to_le_bytes());
        let ecrc = crc32_ieee(&entries);

        let write_hdr = |buf: &mut [u8], my_lba: u64, alt_lba: u64, ent_lba: u64| {
            buf[0..8].copy_from_slice(b"EFI PART");
            buf[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
            buf[12..16].copy_from_slice(&92u32.to_le_bytes());
            buf[24..32].copy_from_slice(&my_lba.to_le_bytes());
            buf[32..40].copy_from_slice(&alt_lba.to_le_bytes());
            buf[40..48].copy_from_slice(&6u64.to_le_bytes());
            buf[48..56].copy_from_slice(&(bak_entries_lba - 1).to_le_bytes());
            buf[56..72].copy_from_slice(&[0x55; 16]);
            buf[72..80].copy_from_slice(&ent_lba.to_le_bytes());
            buf[80..84].copy_from_slice(&128u32.to_le_bytes());
            buf[84..88].copy_from_slice(&128u32.to_le_bytes());
            buf[88..92].copy_from_slice(&ecrc.to_le_bytes());
            let hcrc = crc32_ieee(&buf[..92]);
            buf[16..20].copy_from_slice(&hcrc.to_le_bytes());
        };

        write_hdr(
            &mut disk[lba_size as usize..(2 * lba_size) as usize],
            1,
            backup_lba,
            2,
        );
        disk[(2 * lba_size) as usize..(2 * lba_size) as usize + entries.len()]
            .copy_from_slice(&entries);
        disk[(bak_entries_lba * lba_size) as usize
            ..(bak_entries_lba * lba_size) as usize + entries.len()]
            .copy_from_slice(&entries);
        write_hdr(
            &mut disk[(backup_lba * lba_size) as usize..((backup_lba + 1) * lba_size) as usize],
            backup_lba,
            1,
            bak_entries_lba,
        );
        fs::write(&img, &disk).unwrap();

        delete_gpt_partition_pure_rust_with_lba_size(&img, 3, lba_size)
            .expect("4Kn pure-Rust GPT partition deletion must succeed");
        let after = fs::read(&img).unwrap();
        assert!(
            verify_gpt_header_crc(&after[lba_size as usize..(2 * lba_size) as usize]).is_some()
        );
        assert!(
            verify_gpt_header_crc(
                &after[(backup_lba * lba_size) as usize..((backup_lba + 1) * lba_size) as usize]
            )
            .is_some()
        );
        let pri_ent = &after[(2 * lba_size) as usize..(2 * lba_size) as usize + 128 * 128];
        assert!(pri_ent[256..384].iter().all(|&b| b == 0));
    }

    #[cfg(unix)]
    #[test]
    fn parent_whole_disk_name_at_unwraps_dm_crypt_and_lvm_slaves_to_whole_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let sys_class = tmp.path().join("sys/class/block");
        let sda_dir = tmp.path().join("sys/devices/pci0/usb1/block/sda");
        let sda2_dir = sda_dir.join("sda2");
        let dm0_dir = tmp.path().join("sys/devices/virtual/block/dm-0");
        let dm1_dir = tmp.path().join("sys/devices/virtual/block/dm-1");
        fs::create_dir_all(&sys_class).unwrap();
        fs::create_dir_all(&sda2_dir).unwrap();
        fs::create_dir_all(dm0_dir.join("slaves")).unwrap();
        fs::create_dir_all(dm1_dir.join("slaves")).unwrap();
        fs::write(sda_dir.join("dev"), "8:0\n").unwrap();
        fs::write(sda2_dir.join("dev"), "8:2\n").unwrap();
        fs::write(dm0_dir.join("dev"), "253:0\n").unwrap();
        fs::write(dm1_dir.join("dev"), "253:1\n").unwrap();

        std::os::unix::fs::symlink(&sda_dir, sys_class.join("sda")).unwrap();
        std::os::unix::fs::symlink(&sda2_dir, sys_class.join("sda2")).unwrap();
        std::os::unix::fs::symlink(&dm0_dir, sys_class.join("dm-0")).unwrap();
        std::os::unix::fs::symlink(&dm1_dir, sys_class.join("dm-1")).unwrap();
        std::os::unix::fs::symlink(&sda2_dir, dm0_dir.join("slaves/sda2")).unwrap();
        std::os::unix::fs::symlink(&dm0_dir, dm1_dir.join("slaves/dm-0")).unwrap();

        assert_eq!(
            parent_whole_disk_name_at(&sys_class, "dm-1").as_deref(),
            Some("sda")
        );
        assert_eq!(
            parent_whole_disk_name_at(&sys_class, "dm-0").as_deref(),
            Some("sda")
        );
        assert_eq!(
            parent_whole_disk_name_at(&sys_class, "sda2").as_deref(),
            Some("sda")
        );
    }
}
