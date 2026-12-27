//! Shared Zero-Golden-Image Linux To Go (`GPT-4` pre-partitioned portable Ubuntu 26.04 LTS)
//! geometry constants and single-source-of-truth deterministic GPT Disk GUID / PARTUUID derivation.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Hard capacity floor for physical Linux To Go portable drives (`64 GiB`).
pub const L2G_MIN_DISK_BYTES: u64 = 64 * 1024 * 1024 * 1024;
/// Recommended SSD capacity for comfortable Linux To Go daily use (`128 GiB`).
pub const L2G_RECOMMENDED_DISK_BYTES: u64 = 128 * 1024 * 1024 * 1024;
/// Size of `P1` (`EF00` FAT32 `CIDATA`, permanent `/boot/efi` with headroom for multiple kernels).
pub const L2G_ESP_BYTES: u64 = 512 * 1024 * 1024;
/// Minimum ext4 root (`P4`) space preserved on real `>= 64 GiB` portable drives (`40 GiB`).
pub const L2G_MIN_ROOT_BYTES: u64 = 40 * 1024 * 1024 * 1024;
/// Default size in GiB for `P3` (`GFL_VAULT` exFAT Cross-OS Share partition).
pub const L2G_DEFAULT_SHARED_EXFAT_GIB: u16 = 8;
/// Minimum user-selectable `P3` Cross-OS Share partition size (`1 GiB`).
pub const L2G_MIN_SHARED_EXFAT_GIB: u16 = 1;
/// Maximum user-selectable `P3` Cross-OS Share partition size (`512 GiB`).
pub const L2G_MAX_SHARED_EXFAT_GIB: u16 = 512;
/// Ext4 filesystem label for `P4` (`GFL_ROOT`).
pub const L2G_ROOT_VOLUME_LABEL: &str = "GFL_ROOT";

/// Ubuntu 26.04 LTS ZRAM swap generator package (installed via `apt-local.sqfs` or Stage 2).
pub const L2G_ZRAM_PACKAGE: &str = "systemd-zram-generator";

/// Canonical pre-signed open-kernel NVIDIA packages for opt-in `togo_nvidia_open` (RTX 20+ /
/// GTX 16+ Turing+; zero DKMS compilation and zero MOK enrollment required).
pub const L2G_NVIDIA_OPEN_PACKAGES: &[&str] = &[
    "linux-modules-nvidia-595-open-generic",
    "nvidia-driver-595-open",
];

/// Deterministic RFC4122 v4-shaped GUID bytes stored in GPT mixed-endian layout from `seed`.
///
/// Shared by both `gfl-usb` (`gpt::write_gpt`) and `gfl-adapter` (`L2gGptIds::from_seed`) so
/// on-disk GPT headers and Stage-0 kernel cmdline pins are guaranteed 100% identical (Article IV).
pub fn derived_gpt_guid_bytes(seed: &str) -> [u8; 16] {
    let h = Sha256::digest(seed.as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h[..16]);
    // Byte 7 is the high byte of mixed-endian time_hi_and_version (`4xxx`); byte 8 is RFC4122 variant.
    b[7] = (b[7] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    b
}

/// Format GPT mixed-endian 16-byte GUID into canonical lowercase UUID text matching Linux `blkid`
/// (`PTUUID`) and `/dev/disk/by-partuuid/<uuid>`.
pub fn format_gpt_guid_mixed_endian(b: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[3],
        b[2],
        b[1],
        b[0],
        b[5],
        b[4],
        b[7],
        b[6],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15],
    )
}

/// Generate a cryptographically random 128-bit lowercase hex token (32 hex chars).
pub fn generate_random_hex_128() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("CSPRNG failed: {e}"))?;
    Ok(hex::encode(bytes))
}

/// All deterministic GPT Disk GUID, `P1..P4` PARTUUIDs, and `P4` ext4 root filesystem UUID
/// derived from one per-drive `gpt_seed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct L2gGptIds {
    pub disk_guid: String,
    pub p1_partuuid: String,
    pub p2_partuuid: String,
    pub p3_partuuid: String,
    pub p4_partuuid: String,
    pub root_fs_uuid: String,
}

impl L2gGptIds {
    pub fn from_seed(seed: &str) -> Self {
        let fmt = |tag: &str| format_gpt_guid_mixed_endian(&derived_gpt_guid_bytes(tag));
        Self {
            disk_guid: fmt(&format!("{seed}:disk")),
            p1_partuuid: fmt(&format!("{seed}:part:0")),
            p2_partuuid: fmt(&format!("{seed}:part:1")),
            p3_partuuid: fmt(&format!("{seed}:part:2")),
            p4_partuuid: fmt(&format!("{seed}:part:3")),
            root_fs_uuid: fmt(&format!("{seed}:root-ext4")),
        }
    }
}

/// Metadata attached to [`crate::GeneratedPayload`] when targeting [`crate::OutputMode::LinuxToGo`],
/// telling `gfl-usb` to write our pre-partitioned 4-partition GPT layout with the exact seed used
/// to render Stage-0 GRUB cmdline pins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinuxToGoPayloadSpec {
    pub gpt_seed: String,
    #[serde(default = "default_shared_exfat_gib")]
    pub shared_exfat_gib: u16,
}

fn default_shared_exfat_gib() -> u16 {
    L2G_DEFAULT_SHARED_EXFAT_GIB
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_endian_formatter_matches_uefi_guid_spec() {
        // EFI_SYSTEM: C12A7328-F81F-11D2-BA4B-00A0C93EC93B
        let esp = [
            0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E,
            0xC9, 0x3B,
        ];
        assert_eq!(
            format_gpt_guid_mixed_endian(&esp),
            "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"
        );
    }

    #[test]
    fn derived_l2g_ids_are_distinct_rfc4122_v4_uuids() {
        let ids = L2gGptIds::from_seed("gfl-l2g-test-seed");
        let all = [
            &ids.disk_guid,
            &ids.p1_partuuid,
            &ids.p2_partuuid,
            &ids.p3_partuuid,
            &ids.p4_partuuid,
            &ids.root_fs_uuid,
        ];
        let unique: std::collections::HashSet<&String> = all.iter().copied().collect();
        assert_eq!(unique.len(), 6);
        for u in all {
            assert_eq!(u.len(), 36, "{u}");
            assert_eq!(&u[14..15], "4", "expected v4 nibble in {u}");
            assert!(
                matches!(&u[19..20], "8" | "9" | "a" | "b"),
                "expected RFC4122 variant in {u}"
            );
        }
    }
}
