//! Pure-Rust generators for Linux To Go S4 system configs, 6-layer host isolation files,
//! upgrade-proof `grub-multi-install` `dpkg-divert` wrapper, `40_custom` Safe USB / Rescue menu,
//! ISO EFI `.deb` discovery, and `cdrom.sources` cleanup.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::L2gCmdline;

/// Required offline UEFI `.deb` filename prefixes from Ubuntu 26.04 `/cdrom/pool/main/` in
/// dependency-friendly install order.
const REQUIRED_EFI_DEB_PREFIXES: &[&str] = &[
    "efibootmgr_",
    "grub-efi-amd64-bin_",
    "grub-efi-amd64-unsigned_",
    "grub-efi-amd64_",
    "grub-efi-amd64-signed_",
    "shim-signed_",
];

pub fn render_l2g_fstab(root_uuid: &str, p1_vfat_uuid: &str) -> String {
    format!(
        "# GoForLinux Linux To Go — strict UUID mounts (zero host disk references)\n\
         UUID={root_uuid} / ext4 noatime,commit=15,errors=remount-ro 0 1\n\
         UUID={p1_vfat_uuid} /boot/efi vfat umask=0077 0 2\n"
    )
}

pub fn render_dracut_l2g_conf() -> &'static str {
    "# Managed by GoForLinux Linux To Go: universal portable hardware boot drivers\n\
     hostonly=\"no\"\n\
     add_drivers+=\" uas usb_storage xhci_pci ehci_pci ohci_pci uhci_hcd nvme vmd thunderbolt ahci sd_mod hv_storvsc hv_vmbus ext4 vfat \"\n\
     omit_dracutmodules+=\" resume lvm mdraid btrfs \"\n"
}

pub fn render_sleep_conf() -> &'static str {
    "[Sleep]\n\
     AllowHibernation=no\n\
     AllowHybridSleep=no\n\
     AllowSuspendThenHibernate=no\n"
}

pub fn render_lvm_conf() -> &'static str {
    "# Managed by GoForLinux Linux To Go: never auto-scan internal host LVM volume groups\n\
     devices {\n\
         global_filter = [ \"r|.*|\" ]\n\
     }\n"
}

pub fn render_mdadm_conf() -> &'static str {
    "# Managed by GoForLinux Linux To Go: never auto-assemble internal host RAID arrays\n\
     AUTO -all\n"
}

pub fn render_fwupd_conf() -> &'static str {
    "# Managed by GoForLinux Linux To Go: never flash host motherboard UEFI firmware/NVRAM/Secure Boot DBX\n\
     [fwupd]\n\
     DisabledPlugins=uefi_capsule;uefi_dbx;uefi_db;uefi_kek;uefi_pk;uefi_recovery;bios\n"
}

pub fn render_no_foreign_btrfs_udev() -> &'static str {
    "# Managed by GoForLinux Linux To Go: run before 64-btrfs.rules so foreign internal Btrfs is never probed\n\
     SUBSYSTEM==\"block\", ACTION!=\"remove\", ENV{ID_FS_TYPE}==\"btrfs\", ENV{ID_BUS}!=\"usb\", ENV{SYSTEMD_READY}=\"0\", ENV{UDISKS_IGNORE}=\"1\", ENV{UDISKS_AUTO}=\"0\"\n"
}

pub fn render_zram_generator_conf() -> &'static str {
    "# Managed by GoForLinux Linux To Go: compressed RAM swap (zero flash wear)\n\
     [zram0]\n\
     zram-size = min(ram / 2, 8192)\n\
     compression-algorithm = zstd\n\
     swap-priority = 100\n"
}

pub fn render_grub_l2g_defaults() -> &'static str {
    "# Managed by GoForLinux Linux To Go: zero host disk probing & zero hibernation\n\
     GRUB_DISABLE_OS_PROBER=true\n\
     GRUB_TIMEOUT=2\n\
     GRUB_TIMEOUT_STYLE=menu\n\
     GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash systemd.gpt_auto=0 rd.systemd.gpt_auto=0 rd.lvm=0 rd.md=0 rd.dm=0 nohibernate\"\n"
}

pub fn render_grub_40_custom(root_uuid: &str, cmdline: &L2gCmdline) -> String {
    format!(
        r#"#!/bin/sh
set -e
# GoForLinux Linux To Go permanent Safe USB + Offline Rescue entries
kfile=""
for f in $(ls -1v /boot/vmlinuz-* 2>/dev/null); do
    [ -f "$f" ] && kfile="$f"
done
if [ -n "$kfile" ]; then
    kver="${{kfile#/boot/vmlinuz-}}"
    kbase="/boot/vmlinuz-$kver"
    ibase="/boot/initrd.img-$kver"
else
    kbase="/boot/vmlinuz"
    ibase="/boot/initrd.img"
fi

cat <<EOF
menuentry "GoForLinux Safe USB Storage Mode (Disable UAS)" --id gfl-l2g-safe-usb {{
    search --no-floppy --fs-uuid --set=root {root_uuid}
    linux ${{kbase}} root=UUID={root_uuid} ro systemd.gpt_auto=0 rd.systemd.gpt_auto=0 rd.lvm=0 rd.md=0 rd.dm=0 nohibernate rd.driver.blacklist=uas modprobe.blacklist=uas
    initrd ${{ibase}}
}}
EOF

cat <<'EOF'
menuentry "GoForLinux Offline Rescue / Factory Reset (Confirm)" --id gfl-l2g-offline-rescue {{
    insmod regexp
    set isoroot=""
    if regexp --set=1:gfl_disk '^([^,]+),' "$root"; then
        set gfl_p2="${{gfl_disk}},gpt2"
        if [ -f "($gfl_p2)/.disk/info" ]; then
            set isoroot="$gfl_p2"
        fi
    fi
    if [ -z "$isoroot" ]; then
        echo "GoForLinux ERROR: Partition 2 offline rescue ISO not found on this portable drive."
        sleep 10
    else
        linux ($isoroot)/casper/vmlinuz live-media=/dev/disk/by-partuuid/{p2} fsck.mode=skip systemd.unit=multi-user.target systemd.mask=snapd.service systemd.mask=snapd.socket systemd.mask=snapd.seeded.service systemd.mask=casper-md5check.service ds=nocloud systemd.gpt_auto=0 rd.systemd.gpt_auto=0 rd.lvm=0 rd.md=0 rd.dm=0 nohibernate gfl.l2g.stage=rescue gfl.l2g.disk_guid={disk_guid} gfl.l2g.p1={p1} gfl.l2g.p2={p2} gfl.l2g.p3={p3} gfl.l2g.p4={p4} ---
        initrd ($isoroot)/casper/initrd
    fi
}}
EOF
"#,
        root_uuid = root_uuid,
        disk_guid = cmdline.disk_guid,
        p1 = cmdline.p1,
        p2 = cmdline.p2,
        p3 = cmdline.p3,
        p4 = cmdline.p4,
    )
}

/// Upgrade-proof `dpkg-divert` wrapper for `/usr/lib/grub/grub-multi-install`:
/// 1. Deduplicates & enforces `--no-nvram` (closes NVRAM leaks in both `shim-signed.postinst`
///    and `grub-efi-amd64-signed.postinst`).
/// 2. Atomically lockstep-copies all 3 Canonical-signed EFI binaries (`shimx64.efi -> BOOTX64.EFI`,
///    `mmx64.efi -> mmx64.efi`, `grubx64.efi -> grubx64.efi`) so future Ubuntu SBAT revocations
///    never leave a stale removable-path bootloader behind.
/// 3. Strips `fbx64.efi` and C-synthesized `BOOTX64.CSV` so firmware never auto-mutates NVRAM.
pub fn render_grub_multi_install_wrapper() -> &'static str {
    r#"#!/bin/sh
set -e
has_no_nvram=0
for arg in "$@"; do
  [ "$arg" = "--no-nvram" ] && has_no_nvram=1
done
if [ "$has_no_nvram" -eq 1 ]; then
  /usr/lib/grub/grub-multi-install.distrib "$@"
else
  /usr/lib/grub/grub-multi-install.distrib "$@" --no-nvram
fi
if [ -d /boot/efi/EFI/BOOT ]; then
  if [ -f /boot/efi/EFI/ubuntu/shimx64.efi ]; then
    cp -f /boot/efi/EFI/ubuntu/shimx64.efi /boot/efi/EFI/BOOT/BOOTX64.EFI.tmp
    mv -f /boot/efi/EFI/BOOT/BOOTX64.EFI.tmp /boot/efi/EFI/BOOT/BOOTX64.EFI
  fi
  if [ -f /boot/efi/EFI/ubuntu/mmx64.efi ]; then
    cp -f /boot/efi/EFI/ubuntu/mmx64.efi /boot/efi/EFI/BOOT/mmx64.efi.tmp
    mv -f /boot/efi/EFI/BOOT/mmx64.efi.tmp /boot/efi/EFI/BOOT/mmx64.efi
  fi
  if [ -f /boot/efi/EFI/ubuntu/grubx64.efi ]; then
    cp -f /boot/efi/EFI/ubuntu/grubx64.efi /boot/efi/EFI/BOOT/grubx64.efi.tmp
    mv -f /boot/efi/EFI/BOOT/grubx64.efi.tmp /boot/efi/EFI/BOOT/grubx64.efi
  fi
fi
rm -f /boot/efi/EFI/BOOT/fbx64.efi /boot/efi/EFI/ubuntu/fbx64.efi /boot/efi/EFI/ubuntu/BOOTX64.CSV
"#
}

/// Dynamic boot-time udev rules hiding ALL non-USB internal disks whose GPT Disk GUID != our
/// portable drive, hiding own `P1`/`P2`, and keeping USB autosuspend off on the enclosing
/// physical `usb_device` node (`idVendor`/`idProduct`).
pub fn render_isolate_host_udev_rules(
    our_guid: &str,
    usb_vid_pid: Option<(&str, &str)>,
    p1_pu: Option<&str>,
    p2_pu: Option<&str>,
) -> String {
    let mut s = String::new();
    s.push_str("# Managed by GoForLinux Linux To Go (`gfl-agent isolate-host`)\n");
    s.push_str(&format!(
        "SUBSYSTEM==\"block\", KERNEL==\"sd*|nvme*|hd*|vd*|mmcblk*\", ENV{{ID_BUS}}!=\"usb\", ENV{{ID_PART_TABLE_UUID}}!=\"{}\", ENV{{UDISKS_IGNORE}}=\"1\", ENV{{UDISKS_AUTO}}=\"0\"\n",
        our_guid.to_ascii_lowercase()
    ));
    if let Some(p1) = p1_pu.filter(|v| !v.is_empty()) {
        s.push_str(&format!(
            "SUBSYSTEM==\"block\", ENV{{ID_PART_ENTRY_UUID}}==\"{}\", ENV{{UDISKS_IGNORE}}=\"1\", ENV{{UDISKS_AUTO}}=\"0\"\n",
            p1.to_ascii_lowercase()
        ));
    }
    if let Some(p2) = p2_pu.filter(|v| !v.is_empty()) {
        s.push_str(&format!(
            "SUBSYSTEM==\"block\", ENV{{ID_PART_ENTRY_UUID}}==\"{}\", ENV{{UDISKS_IGNORE}}=\"1\", ENV{{UDISKS_AUTO}}=\"0\"\n",
            p2.to_ascii_lowercase()
        ));
    }
    if let Some((vid, pid)) = usb_vid_pid {
        s.push_str(&format!(
            "SUBSYSTEM==\"usb\", ENV{{DEVTYPE}}==\"usb_device\", ATTR{{idVendor}}==\"{}\", ATTR{{idProduct}}==\"{}\", TEST==\"power/control\", ATTR{{power/control}}=\"on\"\n",
            vid.to_ascii_lowercase(),
            pid.to_ascii_lowercase()
        ));
    }
    s
}

/// Remove `cdrom.sources` / `file:///cdrom` APT source entries shipped inside `minimal.squashfs`
/// so `apt-get update` succeeds cleanly out of the box on Boot #2.
pub fn remove_cdrom_apt_sources(target_root: &Path) -> io::Result<usize> {
    let dir = target_root.join("etc/apt/sources.list.d");
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut removed = 0usize;
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let should_remove = name.contains("cdrom")
            || fs::read_to_string(&path)
                .map(|body| body.contains("file:///cdrom") || body.contains("cdrom:"))
                .unwrap_or(false);
        if should_remove {
            fs::remove_file(&path)?;
            removed += 1;
        }
    }
    Ok(removed)
}

fn collect_debs_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            collect_debs_recursive(&p, out);
        } else if entry.file_type().is_ok_and(|t| t.is_file())
            && p.extension().and_then(|e| e.to_str()) == Some("deb")
        {
            out.push(p);
        }
    }
}

/// Discover all 6 required offline UEFI GRUB/shim `.deb` packages under `<iso>/pool/main/`.
pub fn discover_iso_efi_debs(pool_main_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut all_debs = Vec::new();
    collect_debs_recursive(pool_main_dir, &mut all_debs);
    all_debs.sort();

    let mut selected = Vec::with_capacity(REQUIRED_EFI_DEB_PREFIXES.len());
    for &prefix in REQUIRED_EFI_DEB_PREFIXES {
        let found = all_debs.iter().find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(prefix) && n.ends_with(".deb"))
        });
        let Some(deb) = found else {
            return Err(format!(
                "FAIL_CLOSED: missing required offline EFI package `{prefix}*.deb` under {}",
                pool_main_dir.display()
            ));
        };
        selected.push(deb.clone());
    }
    Ok(selected)
}

/// Discover optional offline `openssh-sftp-server` + `openssh-server` `.deb`s from ISO pool.
pub fn discover_iso_openssh_debs(pool_main_dir: &Path) -> Vec<PathBuf> {
    let mut all_debs = Vec::new();
    collect_debs_recursive(&pool_main_dir.join("o/openssh"), &mut all_debs);
    all_debs.sort();
    let mut out = Vec::new();
    for prefix in ["openssh-sftp-server_", "openssh-server_"] {
        if let Some(p) = all_debs.iter().find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(prefix) && n.ends_with(".deb"))
        }) {
            out.push(p.clone());
        }
    }
    out
}

pub fn render_grub_debconf_preseed() -> &'static str {
    "grub-efi-amd64 grub-efi/cloud_style_installation boolean true\n\
     grub-efi-amd64 grub2/update_nvram boolean false\n\
     grub-efi-amd64 grub2/no_efi_extra_removable boolean false\n\
     grub-efi-amd64 grub2/enable_os_prober boolean false\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::l2g::L2gStage;

    #[test]
    fn grub_40_custom_always_passes_stage_rescue_and_live_media_pin() {
        let cmd = L2gCmdline {
            stage: L2gStage::Bootstrap,
            disk_guid: "11111111-2222-4333-8444-555555555555".into(),
            p1: "11111111-2222-4333-8444-000000000001".into(),
            p2: "11111111-2222-4333-8444-000000000002".into(),
            p3: "11111111-2222-4333-8444-000000000003".into(),
            p4: "11111111-2222-4333-8444-000000000004".into(),
        };
        let cfg = render_grub_40_custom("99999999-2222-4333-8444-555555555555", &cmd);
        assert!(cfg.contains("gfl.l2g.stage=rescue"));
        assert!(!cfg.contains("gfl.l2g.stage=bootstrap"));
        assert!(cfg.contains("systemd.mask=snapd.service"));
        assert!(cfg.contains("systemd.mask=casper-md5check.service"));
        assert!(
            cfg.contains("live-media=/dev/disk/by-partuuid/11111111-2222-4333-8444-000000000002")
        );
        assert!(cfg.contains("rd.driver.blacklist=uas modprobe.blacklist=uas"));
        assert!(!cfg.contains("usb-storage.quirks=0000:0000:u"));
        assert!(cfg.contains("insmod regexp"));
        assert!(!cfg.contains("search --no-floppy --set=isoroot --file /.disk/info"));
        assert!(cfg.contains("ls -1v /boot/vmlinuz-*"));
    }

    #[test]
    fn grub_wrapper_enforces_no_nvram_sbat_lockstep_and_strips_fallback_files() {
        let wrap = render_grub_multi_install_wrapper();
        assert!(wrap.contains("--no-nvram"));
        assert!(wrap.contains("EFI/ubuntu/shimx64.efi"));
        assert!(wrap.contains("EFI/BOOT/BOOTX64.EFI"));
        assert!(wrap.contains("EFI/ubuntu/mmx64.efi"));
        assert!(wrap.contains("EFI/BOOT/mmx64.efi"));
        assert!(wrap.contains("EFI/ubuntu/grubx64.efi"));
        assert!(wrap.contains("EFI/BOOT/grubx64.efi"));
        assert!(wrap.contains("fbx64.efi"));
        assert!(wrap.contains("BOOTX64.CSV"));
    }

    #[test]
    fn fwupd_btrfs_and_dracut_block_all_host_firmware_and_btrfs_probing() {
        let fwupd = render_fwupd_conf();
        for plugin in [
            "uefi_capsule",
            "uefi_dbx",
            "uefi_db",
            "uefi_kek",
            "uefi_pk",
            "uefi_recovery",
            "bios",
        ] {
            assert!(fwupd.contains(plugin), "missing fwupd disable: {plugin}");
        }
        let btrfs = render_no_foreign_btrfs_udev();
        assert!(btrfs.contains("ENV{SYSTEMD_READY}=\"0\""));
        assert!(btrfs.contains("ENV{UDISKS_IGNORE}=\"1\""));
        assert!(!btrfs.contains("ignore_device"));
        assert!(
            render_dracut_l2g_conf().contains("omit_dracutmodules+=\" resume lvm mdraid btrfs \"")
        );
    }

    #[test]
    fn remove_cdrom_sources_and_discover_efi_debs() {
        let tmp = tempfile::tempdir().unwrap();
        let src_d = tmp.path().join("etc/apt/sources.list.d");
        fs::create_dir_all(&src_d).unwrap();
        fs::write(
            src_d.join("ubuntu.sources"),
            "URIs: https://archive.ubuntu.com/ubuntu\n",
        )
        .unwrap();
        fs::write(src_d.join("cdrom.sources"), "URIs: file:///cdrom\n").unwrap();
        fs::write(src_d.join("extra.sources"), "URIs: file:///cdrom/pool\n").unwrap();
        assert_eq!(remove_cdrom_apt_sources(tmp.path()).unwrap(), 2);
        assert!(src_d.join("ubuntu.sources").is_file());
        assert!(!src_d.join("cdrom.sources").exists());
        assert!(!src_d.join("extra.sources").exists());

        let pool = tmp.path().join("pool/main");
        fs::create_dir_all(pool.join("e/efibootmgr")).unwrap();
        fs::create_dir_all(pool.join("g/grub2-unsigned")).unwrap();
        fs::create_dir_all(pool.join("g/grub2-signed")).unwrap();
        fs::create_dir_all(pool.join("s/shim-signed")).unwrap();
        fs::write(pool.join("e/efibootmgr/efibootmgr_18_amd64.deb"), b"x").unwrap();
        fs::write(
            pool.join("g/grub2-unsigned/grub-efi-amd64-bin_2.14_amd64.deb"),
            b"x",
        )
        .unwrap();
        fs::write(
            pool.join("g/grub2-unsigned/grub-efi-amd64-unsigned_2.14_amd64.deb"),
            b"x",
        )
        .unwrap();
        fs::write(
            pool.join("g/grub2-unsigned/grub-efi-amd64_2.14_amd64.deb"),
            b"x",
        )
        .unwrap();
        fs::write(
            pool.join("g/grub2-signed/grub-efi-amd64-signed_1.215_amd64.deb"),
            b"x",
        )
        .unwrap();
        assert!(discover_iso_efi_debs(&pool).is_err());
        fs::write(pool.join("s/shim-signed/shim-signed_1.58_amd64.deb"), b"x").unwrap();
        assert_eq!(discover_iso_efi_debs(&pool).unwrap().len(), 6);
    }

    #[test]
    fn udev_isolation_rules_cover_foreign_disks_own_p1_p2_and_usb_power() {
        let rules = render_isolate_host_udev_rules(
            "AAAA-1111",
            Some(("0781", "5588")),
            Some("P1-UUID"),
            Some("P2-UUID"),
        );
        assert!(rules.contains("ENV{ID_PART_TABLE_UUID}!=\"aaaa-1111\""));
        assert!(rules.contains("ENV{ID_PART_ENTRY_UUID}==\"p1-uuid\""));
        assert!(rules.contains("ENV{ID_PART_ENTRY_UUID}==\"p2-uuid\""));
        assert!(rules.contains(
            "SUBSYSTEM==\"usb\", ENV{DEVTYPE}==\"usb_device\", ATTR{idVendor}==\"0781\", ATTR{idProduct}==\"5588\", TEST==\"power/control\", ATTR{power/control}=\"on\""
        ));
        assert!(!rules.contains("ATTR{../../power/control}"));
    }
}
