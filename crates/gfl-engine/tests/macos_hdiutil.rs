#![cfg(target_os = "macos")]
//! Real Apple Silicon / macOS virtual block-device integration test backed by
//! `hdiutil attach -imagekey diskimage-class=CRawDiskImage -nomount`.
//!
//! Exercises genuine macOS `/dev/rdiskN` raw block writes, `gfl-usb` pure-Rust GPT + FAT32
//! formatting/restore, macOS `diskutil` partition re-read + mount, and `MacOsDiskService`
//! boot-disk/virtual-disk safety filters without requiring physical USB hardware.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;

use gfl_platform::native_disk_service;
use gfl_usb::restore_usb_device;

struct HdiutilDiskGuard {
    disk_dev: String,
    _img_path: PathBuf,
}

impl Drop for HdiutilDiskGuard {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-force", &self.disk_dev])
            .status();
    }
}

fn attach_raw_image(img_path: &Path) -> HdiutilDiskGuard {
    let out = Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-imagekey",
            "diskimage-class=CRawDiskImage",
            "-nomount",
        ])
        .arg(img_path)
        .output()
        .expect("spawn hdiutil attach");
    assert!(
        out.status.success(),
        "hdiutil attach failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let dev = stdout
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .find(|tok| tok.starts_with("/dev/disk"))
        .expect("hdiutil output did not report /dev/diskN")
        .to_string();
    HdiutilDiskGuard {
        disk_dev: dev,
        _img_path: img_path.to_path_buf(),
    }
}

#[test]
#[ignore = "macOS Apple Silicon virtual block device test via hdiutil"]
fn macos_hdiutil_raw_block_device_write_restore_and_mount_roundtrip() {
    const IMG_BYTES: u64 = 128 * 1024 * 1024; // 128 MiB -> FAT32 restore path

    let tmp = tempfile::tempdir().expect("tempdir");
    let img_path = tmp.path().join("gfl-macos-virtual-usb.raw");
    let f = File::create(&img_path).expect("create raw img");
    f.set_len(IMG_BYTES).expect("truncate raw img");
    drop(f);

    let guard = attach_raw_image(&img_path);
    let rdisk_path = guard.disk_dev.replacen("/dev/disk", "/dev/rdisk", 1);

    // 1. Safety invariant: MacOsDiskService must NEVER expose boot APFS containers or virtual images.
    let safe_disks = native_disk_service()
        .list_usb_disks(true)
        .expect("list_usb_disks on macOS");
    assert!(
        !safe_disks.iter().any(|d| d.disk_id == guard.disk_dev),
        "virtual hdiutil disk {} must be excluded by physical USB safety filter",
        guard.disk_dev
    );
    assert!(
        !safe_disks.iter().any(|d| d.is_system_disk),
        "boot/system disk must never appear in list_usb_disks"
    );

    // 2. Unmount any auto-probed slices and write pure-Rust GPT + FAT32 directly to `/dev/rdiskN`.
    let unmount = Command::new("/usr/sbin/diskutil")
        .args(["unmountDisk", "force", &guard.disk_dev])
        .output()
        .expect("diskutil unmountDisk");
    assert!(
        unmount.status.success(),
        "diskutil unmountDisk failed: {}",
        String::from_utf8_lossy(&unmount.stderr)
    );

    let raw_dev = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&rdisk_path)
        .unwrap_or_else(|e| panic!("open {rdisk_path} failed: {e}"));
    let report = restore_usb_device(raw_dev, IMG_BYTES, 4096, "GFLMACOS")
        .expect("restore_usb_device on live macOS /dev/rdiskN");
    assert_eq!(report.filesystem, "fat32");
    assert_eq!(report.volume_label, "GFLMACOS");

    // 3. Ask macOS kernel to re-read GPT and verify partition 1 with `fsck_msdos` + `diskutil mount`.
    let part1 = format!("{}s1", guard.disk_dev);
    let rpart1 = format!("{}s1", rdisk_path);
    let mut part_ready = false;
    for _ in 0..20 {
        if Path::new(&part1).exists() {
            part_ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert!(part_ready, "macOS did not surface partition node {part1}");

    let fsck = Command::new("/sbin/fsck_msdos")
        .args(["-n", &rpart1])
        .output()
        .expect("fsck_msdos");
    assert!(
        fsck.status.success(),
        "fsck_msdos rejected pure-Rust FAT32 on {rpart1}: stdout={} stderr={}",
        String::from_utf8_lossy(&fsck.stdout),
        String::from_utf8_lossy(&fsck.stderr)
    );

    let mount_dir = tmp.path().join("mnt");
    std::fs::create_dir_all(&mount_dir).expect("mkdir mnt");
    let mount = Command::new("/usr/sbin/diskutil")
        .args(["mount", "-mountPoint"])
        .arg(&mount_dir)
        .arg(&part1)
        .output()
        .expect("diskutil mount");
    assert!(
        mount.status.success(),
        "diskutil mount failed on {part1}: {}",
        String::from_utf8_lossy(&mount.stderr)
    );
    // Verify writable filesystem mount round-trip on live macOS volume.
    let probe_file = mount_dir.join("gfl-macos-probe.txt");
    std::fs::write(&probe_file, b"ok-macos-hdiutil\n").expect("write probe file");
    assert_eq!(
        std::fs::read_to_string(&probe_file).expect("read probe file"),
        "ok-macos-hdiutil\n"
    );
    let _ = Command::new("/usr/sbin/diskutil")
        .args(["unmount", &part1])
        .status();
}
