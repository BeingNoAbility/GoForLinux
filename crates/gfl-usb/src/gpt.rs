//! Minimal GPT writer (protective MBR + primary/backup headers + entry arrays).

use std::io::{self, Seek, SeekFrom, Write};

use sha2::{Digest, Sha256};

pub const LBA: u64 = 512;
const ENTRIES: u32 = 128;
const ENTRY_SIZE: u32 = 128;
/// LBAs occupied by the entry array (128 * 128 / 512).
const ENTRY_LBAS: u64 = (ENTRIES as u64 * ENTRY_SIZE as u64) / LBA;
const MIN_GPT_LBAS: u64 = 2 * (2 + ENTRY_LBAS) + 64;
const MIB_ALIGN_LBAS: u64 = 2048;

/// Microsoft Basic Data: FAT32 partition Windows mounts *and* UEFI firmware boots from
/// (the same choice Rufus makes for GPT/UEFI sticks).
pub const BASIC_DATA: &str = "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7";
/// EFI System Partition (hidden from Windows Explorer).
pub const EFI_SYSTEM: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
/// Linux filesystem data: mounted natively by GRUB2 and Linux `udevd` without triggering
/// Windows Explorer "You need to format the disk" dialogs on ISO 9660 data partitions.
pub const LINUX_FILESYSTEM_DATA: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";

#[derive(Debug, Clone)]
pub struct GptPartition {
    pub type_guid: &'static str,
    pub name: String,
    pub first_lba: u64,
    pub last_lba: u64,
}

/// GUID string → on-disk mixed-endian bytes.
pub fn guid_bytes(s: &str) -> [u8; 16] {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    let mut b = [0u8; 16];
    if hex.len() == 32 {
        for (i, byte) in b.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap_or(0);
        }
    }
    b[0..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    b
}

/// Deterministic v4-shaped GUID from a seed (reproducible images).
fn derived_guid(seed: &str) -> [u8; 16] {
    let h = Sha256::digest(seed.as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h[..16]);
    b[7] = (b[7] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    b
}

/// First/last usable LBAs for a disk of `total_lbas`.
pub fn usable_range(total_lbas: u64) -> (u64, u64) {
    (2 + ENTRY_LBAS, total_lbas.saturating_sub(2 + ENTRY_LBAS))
}

/// One partition starting at 1 MiB and spanning the rest of the disk (MiB-aligned end).
pub fn single_partition(total_lbas: u64, type_guid: &'static str, name: &str) -> GptPartition {
    let (_, last_usable) = usable_range(total_lbas);
    let last = ((last_usable + 1) / MIB_ALIGN_LBAS)
        .saturating_mul(MIB_ALIGN_LBAS)
        .saturating_sub(1);
    GptPartition {
        type_guid,
        name: name.into(),
        first_lba: MIB_ALIGN_LBAS,
        last_lba: last,
    }
}

/// Two contiguous 1 MiB-aligned GPT partitions:
/// - Partition 1 starts at LBA 2048 (`1 MiB`) and spans `first_part_bytes / 512` LBAs.
/// - Partition 2 starts immediately after Partition 1 and spans to the MiB-aligned `last_usable` LBA.
pub fn dual_partitions(
    total_lbas: u64,
    first_part_bytes: u64,
    first_type: &'static str,
    first_name: &str,
    second_type: &'static str,
    second_name: &str,
) -> io::Result<[GptPartition; 2]> {
    if !first_part_bytes.is_multiple_of(MIB_ALIGN_LBAS * LBA) || first_part_bytes == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("first_part_bytes ({first_part_bytes}) must be a non-zero multiple of 1 MiB"),
        ));
    }
    let first_lbas = first_part_bytes / LBA;
    let (first_usable, last_usable) = usable_range(total_lbas);
    let p1_first = MIB_ALIGN_LBAS;
    let p1_last = p1_first + first_lbas - 1;
    let p2_first = p1_last + 1;
    let p2_last = ((last_usable + 1) / MIB_ALIGN_LBAS)
        .saturating_mul(MIB_ALIGN_LBAS)
        .saturating_sub(1);

    if p1_first < first_usable || p2_first > p2_last || p2_last > last_usable {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "disk ({total_lbas} LBAs) is too small for dual GPT partitions ({first_part_bytes}B + data)"
            ),
        ));
    }

    Ok([
        GptPartition {
            type_guid: first_type,
            name: first_name.into(),
            first_lba: p1_first,
            last_lba: p1_last,
        },
        GptPartition {
            type_guid: second_type,
            name: second_name.into(),
            first_lba: p2_first,
            last_lba: p2_last,
        },
    ])
}

fn header(
    current: u64,
    backup: u64,
    first_usable: u64,
    last_usable: u64,
    disk_guid: &[u8; 16],
    entries_lba: u64,
    entries_crc: u32,
) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&92u32.to_le_bytes());
    h[24..32].copy_from_slice(&current.to_le_bytes());
    h[32..40].copy_from_slice(&backup.to_le_bytes());
    h[40..48].copy_from_slice(&first_usable.to_le_bytes());
    h[48..56].copy_from_slice(&last_usable.to_le_bytes());
    h[56..72].copy_from_slice(disk_guid);
    h[72..80].copy_from_slice(&entries_lba.to_le_bytes());
    h[80..84].copy_from_slice(&ENTRIES.to_le_bytes());
    h[84..88].copy_from_slice(&ENTRY_SIZE.to_le_bytes());
    h[88..92].copy_from_slice(&entries_crc.to_le_bytes());
    let crc = crc32fast::hash(&h[0..92]);
    h[16..20].copy_from_slice(&crc.to_le_bytes());
    h
}

/// Write protective MBR + GPT to a device/image of `total_lbas` 512-byte sectors.
pub fn write_gpt<W: Write + Seek>(
    dev: &mut W,
    total_lbas: u64,
    parts: &[GptPartition],
    seed: &str,
) -> io::Result<()> {
    if total_lbas < MIN_GPT_LBAS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("disk too small for GPT ({total_lbas} LBAs)"),
        ));
    }
    if parts.len() > ENTRIES as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("too many GPT partitions ({})", parts.len()),
        ));
    }
    let (first_usable, last_usable) = usable_range(total_lbas);
    for (idx, p) in parts.iter().enumerate() {
        if !(p.first_lba >= first_usable && p.last_lba <= last_usable && p.first_lba <= p.last_lba)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "GPT partition range {}..={} outside usable {}..={}",
                    p.first_lba, p.last_lba, first_usable, last_usable
                ),
            ));
        }
        if idx > 0 && p.first_lba <= parts[idx - 1].last_lba {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "overlapping GPT partitions",
            ));
        }
    }

    // Protective MBR.
    let mut mbr = [0u8; 512];
    let pe = &mut mbr[446..462];
    pe[1..4].copy_from_slice(&[0x00, 0x02, 0x00]);
    pe[4] = 0xEE;
    pe[5..8].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
    pe[8..12].copy_from_slice(&1u32.to_le_bytes());
    let size = (total_lbas - 1).min(u64::from(u32::MAX)) as u32;
    pe[12..16].copy_from_slice(&size.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;

    // Entry array.
    let mut entries = vec![0u8; (ENTRIES * ENTRY_SIZE) as usize];
    for (i, p) in parts.iter().enumerate() {
        let e = &mut entries[i * ENTRY_SIZE as usize..(i + 1) * ENTRY_SIZE as usize];
        e[0..16].copy_from_slice(&guid_bytes(p.type_guid));
        e[16..32].copy_from_slice(&derived_guid(&format!("{seed}:part:{i}")));
        e[32..40].copy_from_slice(&p.first_lba.to_le_bytes());
        e[40..48].copy_from_slice(&p.last_lba.to_le_bytes());
        for (j, u) in p.name.encode_utf16().take(36).enumerate() {
            e[56 + j * 2..58 + j * 2].copy_from_slice(&u.to_le_bytes());
        }
    }
    let entries_crc = crc32fast::hash(&entries);
    let disk_guid = derived_guid(&format!("{seed}:disk"));
    let last = total_lbas - 1;
    let primary = header(
        1,
        last,
        first_usable,
        last_usable,
        &disk_guid,
        2,
        entries_crc,
    );
    let backup = header(
        last,
        1,
        first_usable,
        last_usable,
        &disk_guid,
        last - ENTRY_LBAS,
        entries_crc,
    );

    dev.seek(SeekFrom::Start(0))?;
    dev.write_all(&mbr)?;
    dev.write_all(&primary)?;
    dev.write_all(&entries)?;
    dev.seek(SeekFrom::Start((last - ENTRY_LBAS) * LBA))?;
    dev.write_all(&entries)?;
    dev.write_all(&backup)?;
    dev.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_encoding_matches_spec() {
        // ESP type GUID on disk: 28 73 2A C1 1F F8 D2 11 BA 4B 00 A0 C9 3E C9 3B
        assert_eq!(
            guid_bytes(EFI_SYSTEM),
            [
                0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E,
                0xC9, 0x3B
            ]
        );
        // Linux filesystem data GUID: AF 3D C6 0F 83 84 72 47 8E 79 3D 69 D8 47 7D E4
        assert_eq!(
            guid_bytes(LINUX_FILESYSTEM_DATA),
            [
                0xAF, 0x3D, 0xC6, 0x0F, 0x83, 0x84, 0x72, 0x47, 0x8E, 0x79, 0x3D, 0x69, 0xD8, 0x47,
                0x7D, 0xE4
            ]
        );
    }

    #[test]
    fn dual_partitions_are_mib_aligned_and_reject_undersized_disks() {
        let mib = 1024 * 1024u64;
        let total_lbas = (128 * mib) / LBA;
        let [p1, p2] = dual_partitions(
            total_lbas,
            96 * mib,
            BASIC_DATA,
            "GFLBOOT",
            LINUX_FILESYSTEM_DATA,
            "GOFORLINUX",
        )
        .unwrap();
        assert_eq!(p1.first_lba, 2048);
        assert_eq!((p1.last_lba - p1.first_lba + 1) * LBA, 96 * mib);
        assert_eq!(p2.first_lba, p1.last_lba + 1);
        assert_eq!(p2.first_lba % 2048, 0);
        assert_eq!((p2.last_lba + 1) % 2048, 0);

        // Undersized disk that cannot hold 96 MiB + Partition 2 + GPT headers fails cleanly.
        assert!(
            dual_partitions(
                (97 * mib) / LBA,
                96 * mib,
                BASIC_DATA,
                "GFLBOOT",
                LINUX_FILESYSTEM_DATA,
                "GOFORLINUX"
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_undersized_gpt_without_panicking() {
        let mut cur = io::Cursor::new(vec![0u8; 4096]);
        assert!(write_gpt(&mut cur, 8, &[], "seed").is_err());
    }
}
