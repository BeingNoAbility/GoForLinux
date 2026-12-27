//! Pre-partitioned GPT-4 Zero-Golden-Image Linux To Go layout planner, edge wiper, and preflight.
//!
//! Layout (`ZERO` post-flash GPT mutations ever needed):
//! - **`P1` (`512 MiB`, `EF00` EFI System, FAT32 `CIDATA`)**: Permanent `/boot/efi` + Stage-0 boot
//!   seed & offline rescue payload; hidden from Windows Explorer.
//! - **`P2` (`LINUX_FILESYSTEM_DATA`, `iso_size.div_ceil(1 MiB) * 1 MiB`)**: 100% untouched raw
//!   official Ubuntu 26.04 LTS ISO (permanent Offline Rescue); hidden from Windows Explorer.
//! - **`P3` (`BASIC_DATA`, exFAT `GFL_VAULT`)**: Sole Windows-visible partition; holds Stage-1
//!   `.sqfs` offline vaults initially, then becomes a clean Cross-OS Shared Drive after Stage-1.
//! - **`P4` (`LINUX_FILESYSTEM_DATA`, remaining capacity `>= 40 GiB` on real `>= 64 GiB` drives)**:
//!   Unformatted portable Linux root target (`GFL_ROOT`); host zeroes ONLY the first and last
//!   `4 MiB` so stale superblocks are cleared without writing 100+ GiB of zeroes.

use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use gfl_schema::{L2G_ESP_BYTES, L2G_MIN_DISK_BYTES, L2G_MIN_ROOT_BYTES, L2G_ROOT_VOLUME_LABEL};

use crate::offline_stage::{
    collect_offline_cache_entries, is_flat_sqfs_vault, offline_cache_partition_bytes,
    open_regular_file_nofollow,
};
use crate::{
    DUAL_ESP_BYTES, MIN_VAULT_BYTES, OFFLINE_CACHE_LABEL, SEED_ESP_LABEL, UsbError,
    UsbWriteOptions, gpt, resolve_efi_binaries,
};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
const P4_EDGE_WIPE_BYTES: u64 = 4 * MIB;
/// Production minimum `P3 (GFL_VAULT)` size (`256 MiB`) so exFAT always has clean headroom.
pub const L2G_MIN_P3_BYTES: u64 = 256 * MIB;

/// Input parameters for [`plan_gpt4_l2g_partitions`].
#[derive(Debug, Clone, Copy)]
pub struct L2gPlanParams {
    pub total_lbas: u64,
    pub iso_size_bytes: u64,
    pub min_p3_bytes: u64,
    pub requested_p3_gib: u16,
    /// Optional test/virtual-image disk floor override (`None` enforces `64 GiB` hard floor).
    pub min_disk_bytes_override: Option<u64>,
}

/// Compute contiguous, 1 MiB-aligned GPT-4 partition boundaries for Linux To Go.
pub fn plan_gpt4_l2g_partitions(
    params: &L2gPlanParams,
) -> Result<[gpt::GptPartition; 4], UsbError> {
    let device_bytes = params.total_lbas.saturating_mul(gpt::LBA);
    let min_disk_bytes = params.min_disk_bytes_override.unwrap_or(L2G_MIN_DISK_BYTES);
    if device_bytes < min_disk_bytes {
        return Err(UsbError::Layout(format!(
            "target drive ({:.1} GiB) is below the {:.0} GiB minimum required for Linux To Go",
            device_bytes as f64 / GIB as f64,
            min_disk_bytes as f64 / GIB as f64,
        )));
    }

    let is_compact_test = params
        .min_disk_bytes_override
        .is_some_and(|floor| floor < 2 * GIB);
    let p1_bytes = if is_compact_test {
        DUAL_ESP_BYTES
    } else {
        L2G_ESP_BYTES
    };

    let p1_first = 2048u64; // 1 MiB
    let p1_lbas = p1_bytes / gpt::LBA;
    let p1_last = p1_first + p1_lbas - 1;

    let p2_bytes = params.iso_size_bytes.div_ceil(MIB).max(1) * MIB;
    let p2_lbas = p2_bytes / gpt::LBA;
    let p2_first = p1_last + 1;
    let p2_last = p2_first + p2_lbas - 1;

    let (first_usable, last_usable) = gpt::usable_range(params.total_lbas);
    let aligned_last_usable = ((last_usable + 1) / 2048)
        .saturating_mul(2048)
        .saturating_sub(1);
    let p3_first = p2_last + 1;

    if p1_first < first_usable || p3_first >= aligned_last_usable {
        return Err(UsbError::Layout(format!(
            "target drive ({} MiB) is too small for Linux To Go GPT-4 partitions",
            device_bytes / MIB
        )));
    }

    let remaining_bytes = (aligned_last_usable - p3_first + 1) * gpt::LBA;
    let min_p4_bytes = if is_compact_test {
        16 * MIB
    } else if params.min_disk_bytes_override.is_some() {
        (remaining_bytes / 2).clamp(16 * MIB, L2G_MIN_ROOT_BYTES)
    } else {
        L2G_MIN_ROOT_BYTES
    };
    let vault_floor = if is_compact_test {
        params.min_p3_bytes.max(MIN_VAULT_BYTES).div_ceil(MIB) * MIB
    } else {
        params.min_p3_bytes.max(L2G_MIN_P3_BYTES).div_ceil(MIB) * MIB
    };

    if remaining_bytes < vault_floor.saturating_add(min_p4_bytes) {
        let need_gib =
            (MIB + p1_bytes + p2_bytes + vault_floor + min_p4_bytes + 2 * MIB) as f64 / GIB as f64;
        return Err(UsbError::Layout(format!(
            "target drive ({:.1} GiB) cannot fit Linux To Go + offline vault while keeping {:.1} GiB root space (need at least {:.1} GiB)",
            device_bytes as f64 / GIB as f64,
            min_p4_bytes as f64 / GIB as f64,
            need_gib,
        )));
    }

    let max_p3_bytes = ((remaining_bytes - min_p4_bytes) / MIB) * MIB;
    let desired_p3_bytes = if is_compact_test {
        vault_floor
    } else {
        let user_req = u64::from(params.requested_p3_gib).saturating_mul(GIB);
        user_req.max(vault_floor.saturating_add(512 * MIB))
    };
    let p3_bytes = (desired_p3_bytes.clamp(vault_floor, max_p3_bytes) / MIB).max(64) * MIB;
    let p3_lbas = p3_bytes / gpt::LBA;
    let p3_last = p3_first + p3_lbas - 1;

    let p4_first = p3_last + 1;
    let p4_last = aligned_last_usable;
    if p4_first > p4_last || (p4_last - p4_first + 1) * gpt::LBA < min_p4_bytes {
        return Err(UsbError::Layout(
            "insufficient remaining capacity for Linux To Go P4 root partition".into(),
        ));
    }

    Ok([
        gpt::GptPartition {
            type_guid: gpt::EFI_SYSTEM,
            name: SEED_ESP_LABEL.into(),
            first_lba: p1_first,
            last_lba: p1_last,
        },
        gpt::GptPartition {
            type_guid: gpt::LINUX_FILESYSTEM_DATA,
            name: "GFL_ISO".into(),
            first_lba: p2_first,
            last_lba: p2_last,
        },
        gpt::GptPartition {
            type_guid: gpt::BASIC_DATA,
            name: OFFLINE_CACHE_LABEL.into(),
            first_lba: p3_first,
            last_lba: p3_last,
        },
        gpt::GptPartition {
            type_guid: gpt::LINUX_FILESYSTEM_DATA,
            name: L2G_ROOT_VOLUME_LABEL.into(),
            first_lba: p4_first,
            last_lba: p4_last,
        },
    ])
}

/// Wipe ONLY the first `4 MiB` and last `4 MiB` of unformatted `P4` so stale filesystems,
/// LVM PVs, mdadm superblocks, or backup headers cannot confuse `blkid` or `mkfs.ext4`.
pub fn zero_p4_edges<W: Write + Seek>(
    dev: &mut W,
    p4_offset: u64,
    p4_len: u64,
) -> Result<(), UsbError> {
    if p4_len == 0 {
        return Ok(());
    }
    let zeros = vec![0u8; MIB as usize];
    let write_zeros = |d: &mut W, start: u64, mut len: u64| -> Result<(), UsbError> {
        d.seek(SeekFrom::Start(start))?;
        while len > 0 {
            let chunk = (len as usize).min(zeros.len());
            d.write_all(&zeros[..chunk])?;
            len -= chunk as u64;
        }
        Ok(())
    };

    let head_len = p4_len.min(P4_EDGE_WIPE_BYTES);
    write_zeros(dev, p4_offset, head_len)?;
    if p4_len > P4_EDGE_WIPE_BYTES {
        let tail_len = (p4_len - head_len).min(P4_EDGE_WIPE_BYTES);
        let tail_start = p4_offset + p4_len - tail_len;
        write_zeros(dev, tail_start, tail_len)?;
    }
    Ok(())
}

/// Validate ISO readability, paired UEFI loaders, offline vault, and `>= 64 GiB` capacity floor
/// BEFORE prompting elevation or touching a physical block device for Linux To Go.
pub fn preflight_gpt4_l2g_iso(
    iso_path: &Path,
    target_device_bytes: Option<u64>,
    shared_exfat_gib: u16,
    options: &UsbWriteOptions,
) -> Result<u64, UsbError> {
    let (_, iso_meta) = open_regular_file_nofollow(iso_path)?;
    let iso_size_bytes = iso_meta.len();
    if iso_size_bytes == 0 {
        return Err(UsbError::NotAnIso("ISO file is empty".into()));
    }
    let _ = resolve_efi_binaries(iso_path, options)?;
    let min_p3_bytes = match &options.offline_cache_dir {
        Some(dir) => {
            let entries = collect_offline_cache_entries(dir)?;
            if entries.is_empty() {
                L2G_MIN_P3_BYTES
            } else {
                if !is_flat_sqfs_vault(&entries) {
                    return Err(UsbError::Layout(
                        "Linux To Go P3 (GFL_VAULT) requires flat SquashFS vault files (`*.sqfs` + `gfl-cache-manifest.json`); nested directories are not supported".into(),
                    ));
                }
                offline_cache_partition_bytes(&entries)?
            }
        }
        None => L2G_MIN_P3_BYTES,
    };
    if let Some(dev_bytes) = target_device_bytes {
        let total_lbas = dev_bytes / gpt::LBA;
        let _ = plan_gpt4_l2g_partitions(&L2gPlanParams {
            total_lbas,
            iso_size_bytes,
            min_p3_bytes,
            requested_p3_gib: shared_exfat_gib,
            min_disk_bytes_override: options.l2g_min_disk_bytes_override,
        })?;
    }
    Ok(iso_size_bytes)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use gfl_schema::{
        BootEntry, BootEntryKind, BootMenu, GeneratedPayload, L2gGptIds, LinuxToGoPayloadSpec,
        OverlayFile, SEED_VOLUME_LABEL,
    };

    use super::*;
    use crate::{EfiBootBinaries, UsbLayout, verify_usb_image, write_usb_device};

    #[test]
    fn gpt4_enforces_64gib_floor_and_preserves_40gib_root() {
        let iso_6gib = 6 * GIB + 128 * MIB;
        // 32 GiB drive MUST fail closed.
        assert!(
            plan_gpt4_l2g_partitions(&L2gPlanParams {
                total_lbas: (32 * GIB) / gpt::LBA,
                iso_size_bytes: iso_6gib,
                min_p3_bytes: L2G_MIN_P3_BYTES,
                requested_p3_gib: 8,
                min_disk_bytes_override: None,
            })
            .is_err()
        );

        // 64 GiB drive succeeds with P1=512MiB, P2=ISO, P3=8GiB, P4>=40GiB.
        let parts64 = plan_gpt4_l2g_partitions(&L2gPlanParams {
            total_lbas: (64 * GIB) / gpt::LBA,
            iso_size_bytes: iso_6gib,
            min_p3_bytes: L2G_MIN_P3_BYTES,
            requested_p3_gib: 8,
            min_disk_bytes_override: None,
        })
        .expect("64 GiB drive fits GPT-4 L2G");
        let len_bytes = |p: &gpt::GptPartition| (p.last_lba - p.first_lba + 1) * gpt::LBA;
        assert_eq!(len_bytes(&parts64[0]), L2G_ESP_BYTES);
        assert_eq!(parts64[0].type_guid, gpt::EFI_SYSTEM);
        assert_eq!(parts64[1].type_guid, gpt::LINUX_FILESYSTEM_DATA);
        assert_eq!(parts64[2].type_guid, gpt::BASIC_DATA);
        assert_eq!(parts64[3].type_guid, gpt::LINUX_FILESYSTEM_DATA);
        assert_eq!(len_bytes(&parts64[2]), 8 * GIB);
        assert!(len_bytes(&parts64[3]) >= L2G_MIN_ROOT_BYTES);

        // 128 GiB drive with 16 GiB shared exFAT gives exact 16 GiB P3 and >100 GiB P4.
        let parts128 = plan_gpt4_l2g_partitions(&L2gPlanParams {
            total_lbas: (128 * GIB) / gpt::LBA,
            iso_size_bytes: iso_6gib,
            min_p3_bytes: L2G_MIN_P3_BYTES,
            requested_p3_gib: 16,
            min_disk_bytes_override: None,
        })
        .expect("128 GiB drive fits GPT-4 L2G");
        assert_eq!(len_bytes(&parts128[2]), 16 * GIB);
        assert!(len_bytes(&parts128[3]) > 100 * GIB);
    }

    #[test]
    fn gpt4_write_and_verify_roundtrip_matches_l2g_guids_and_zeroes_p4_edges() {
        let tmp = tempfile::tempdir().unwrap();
        let iso_path = tmp.path().join("ubuntu.iso");
        let iso_bytes = vec![0x5Au8; (2 * MIB) as usize];
        std::fs::write(&iso_path, &iso_bytes).unwrap();

        let seed = "l2g-unit-test-seed-01";
        let ids = L2gGptIds::from_seed(seed);
        let payload = GeneratedPayload {
            adapter_id: "ubuntu-subiquity-v1".into(),
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            volume_label: SEED_VOLUME_LABEL.into(),
            overlay_files: vec![
                OverlayFile::text("user-data", "#cloud-config\nruncmd: []\n"),
                OverlayFile::text("meta-data", "instance-id: test\n"),
                OverlayFile::text("EFI/ubuntu/grub.cfg", "set timeout=3\n"),
            ],
            boot_menu: BootMenu {
                grub_cfg_paths: vec!["EFI/ubuntu/grub.cfg".into()],
                timeout_secs: 3,
                default_kernel: "/casper/vmlinuz".into(),
                default_initrd: "/casper/initrd".into(),
                default_base_args: vec![],
                default_post_args: vec![],
                uses_triple_dash: true,
                entries: vec![BootEntry::standard(
                    BootEntryKind::LinuxToGoBootstrap,
                    "GoForLinux L2G",
                    vec!["gfl.l2g.stage=bootstrap".into()],
                )],
            },
            vm_seed_label: SEED_VOLUME_LABEL.into(),
            vm_seed_files: vec![],
            vm_seed_kernel_args: vec![],
            l2g: Some(LinuxToGoPayloadSpec {
                gpt_seed: seed.into(),
                shared_exfat_gib: 1,
            }),
        };

        let disk_bytes = 220 * MIB;
        // Pre-fill virtual disk with 0xCC to prove P4 first & last 4 MiB are zeroed!
        let mut img = Cursor::new(vec![0xCCu8; disk_bytes as usize]);
        let opts = UsbWriteOptions {
            efi_binaries: Some(EfiBootBinaries {
                shim_x64: b"MZ-shim".to_vec(),
                mm_x64: b"MZ-mm".to_vec(),
                grub_x64: b"MZ-grub".to_vec(),
            }),
            offline_cache_dir: None,
            cancel: None,
            l2g_min_disk_bytes_override: Some(200 * MIB),
            l2g_virtual_disk_bytes: None,
        };
        let rep = write_usb_device(
            &iso_path,
            &payload,
            &mut img,
            disk_bytes,
            512,
            &opts,
            &mut |_| {},
        )
        .expect("write GPT-4 L2G");
        assert_eq!(rep.layout, UsbLayout::Gpt4LinuxToGo);

        let vrep = verify_usb_image(&mut img, disk_bytes, &mut |_| {}).expect("verify GPT-4 L2G");
        assert_eq!(vrep.layout, UsbLayout::Gpt4LinuxToGo);
        assert!(vrep.gpt_valid);

        let (disk_guid, parts) = gpt::verify_gpt_with_disk_guid(&mut img, disk_bytes).unwrap();
        assert_eq!(parts.len(), 4);
        assert_eq!(
            gfl_schema::format_gpt_guid_mixed_endian(&disk_guid),
            ids.disk_guid
        );
        assert_eq!(
            gfl_schema::format_gpt_guid_mixed_endian(&parts[0].unique_guid),
            ids.p1_partuuid
        );
        assert_eq!(
            gfl_schema::format_gpt_guid_mixed_endian(&parts[1].unique_guid),
            ids.p2_partuuid
        );
        assert_eq!(
            gfl_schema::format_gpt_guid_mixed_endian(&parts[2].unique_guid),
            ids.p3_partuuid
        );
        assert_eq!(
            gfl_schema::format_gpt_guid_mixed_endian(&parts[3].unique_guid),
            ids.p4_partuuid
        );

        // Verify P4 first 4 MiB and last 4 MiB were zeroed cleanly.
        let p4_start = parts[3].byte_offset() as usize;
        let p4_end = p4_start + parts[3].byte_len() as usize;
        let raw = img.get_ref();
        assert!(
            raw[p4_start..p4_start + (4 * MIB) as usize]
                .iter()
                .all(|&b| b == 0)
        );
        assert!(
            raw[p4_end - (4 * MIB) as usize..p4_end]
                .iter()
                .all(|&b| b == 0)
        );
    }

    #[test]
    fn l2g_preflight_rejects_nested_non_flat_offline_cache_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let iso_path = tmp.path().join("ubuntu.iso");
        std::fs::write(&iso_path, vec![0x5Au8; (2 * MIB) as usize]).unwrap();
        let bad_cache = tmp.path().join("bad-cache");
        std::fs::create_dir_all(bad_cache.join("nested")).unwrap();
        std::fs::write(bad_cache.join("nested/foo.deb"), b"deb").unwrap();

        let opts = UsbWriteOptions {
            efi_binaries: Some(EfiBootBinaries {
                shim_x64: b"MZ-shim".to_vec(),
                mm_x64: b"MZ-mm".to_vec(),
                grub_x64: b"MZ-grub".to_vec(),
            }),
            offline_cache_dir: Some(bad_cache),
            cancel: None,
            l2g_min_disk_bytes_override: Some(200 * MIB),
            l2g_virtual_disk_bytes: None,
        };
        let err = preflight_gpt4_l2g_iso(&iso_path, Some(220 * MIB), 1, &opts).unwrap_err();
        assert!(
            err.to_string().contains("flat SquashFS vault"),
            "unexpected error: {err}"
        );
    }
}
