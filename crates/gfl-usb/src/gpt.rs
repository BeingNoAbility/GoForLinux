//! Minimal GPT writer & verifier (protective MBR + primary/backup headers + entry arrays).

use std::io::{self, Read, Seek, SeekFrom, Write};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedGptPartition {
    pub type_guid: [u8; 16],
    pub unique_guid: [u8; 16],
    pub name: String,
    pub first_lba: u64,
    pub last_lba: u64,
}

impl VerifiedGptPartition {
    pub fn byte_offset(&self) -> u64 {
        self.first_lba * LBA
    }

    pub fn byte_len(&self) -> u64 {
        (self.last_lba - self.first_lba + 1) * LBA
    }
}

/// Strictly parse a GUID string into on-disk mixed-endian bytes, failing closed on invalid input.
pub fn parse_guid_bytes(s: &str) -> io::Result<[u8; 16]> {
    let trimmed = s.trim();
    let hex: String = trimmed.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid GPT GUID `{s}`"),
        ));
    }
    let mut b = [0u8; 16];
    for (i, byte) in b.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid GPT GUID `{s}`"),
            )
        })?;
    }
    b[0..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    Ok(b)
}

/// GUID string → on-disk mixed-endian bytes.
///
/// Panics if `s` is not a valid 32-hex-digit GUID; use [`parse_guid_bytes`] for untrusted input.
pub fn guid_bytes(s: &str) -> [u8; 16] {
    parse_guid_bytes(s).expect("invalid static GPT GUID constant")
}

/// Deterministic v4-shaped GUID from a seed (single source of truth shared with `gfl-schema`).
fn derived_guid(seed: &str) -> [u8; 16] {
    gfl_schema::derived_gpt_guid_bytes(seed)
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

/// Parameters for constructing a CRC-32-signed 512-byte GPT header sector.
pub(crate) struct GptHeaderSpec<'a> {
    pub template: Option<&'a [u8; 512]>,
    pub hdr_size: usize,
    pub current_lba: u64,
    pub alternate_lba: u64,
    pub first_usable_lba: u64,
    pub last_usable_lba: u64,
    pub disk_guid: &'a [u8; 16],
    pub entries_lba: u64,
    pub entries_crc: u32,
}

pub(crate) fn encode_gpt_entry(
    slot: &mut [u8],
    type_guid: &[u8; 16],
    unique_guid: &[u8; 16],
    first_lba: u64,
    last_lba: u64,
    name: &str,
) {
    slot.fill(0);
    slot[0..16].copy_from_slice(type_guid);
    slot[16..32].copy_from_slice(unique_guid);
    slot[32..40].copy_from_slice(&first_lba.to_le_bytes());
    slot[40..48].copy_from_slice(&last_lba.to_le_bytes());
    for (j, u) in name.encode_utf16().take(36).enumerate() {
        slot[56 + j * 2..58 + j * 2].copy_from_slice(&u.to_le_bytes());
    }
}

pub(crate) fn build_gpt_header_sector(spec: &GptHeaderSpec<'_>) -> [u8; 512] {
    let hdr_size = spec.hdr_size.clamp(92, 512);
    let mut h = [0u8; 512];
    if let Some(tpl) = spec.template {
        h[..hdr_size].copy_from_slice(&tpl[..hdr_size]);
    }
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&(hdr_size as u32).to_le_bytes());
    h[16..20].fill(0);
    h[20..24].fill(0);
    h[24..32].copy_from_slice(&spec.current_lba.to_le_bytes());
    h[32..40].copy_from_slice(&spec.alternate_lba.to_le_bytes());
    h[40..48].copy_from_slice(&spec.first_usable_lba.to_le_bytes());
    h[48..56].copy_from_slice(&spec.last_usable_lba.to_le_bytes());
    h[56..72].copy_from_slice(spec.disk_guid);
    h[72..80].copy_from_slice(&spec.entries_lba.to_le_bytes());
    h[80..84].copy_from_slice(&ENTRIES.to_le_bytes());
    h[84..88].copy_from_slice(&ENTRY_SIZE.to_le_bytes());
    h[88..92].copy_from_slice(&spec.entries_crc.to_le_bytes());
    let crc = crc32fast::hash(&h[..hdr_size]);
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
    let mut parsed_guids = Vec::with_capacity(parts.len());
    let mut sorted_ranges = Vec::with_capacity(parts.len());
    for p in parts {
        let type_guid = parse_guid_bytes(p.type_guid)?;
        if type_guid == [0u8; 16] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "GPT partition type GUID must not be all zeros",
            ));
        }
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
        parsed_guids.push(type_guid);
        sorted_ranges.push((p.first_lba, p.last_lba));
    }
    sorted_ranges.sort_unstable_by_key(|&(first, _)| first);
    for pair in sorted_ranges.windows(2) {
        if pair[1].0 <= pair[0].1 {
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
        let unique = derived_guid(&format!("{seed}:part:{i}"));
        encode_gpt_entry(
            e,
            &parsed_guids[i],
            &unique,
            p.first_lba,
            p.last_lba,
            &p.name,
        );
    }
    let entries_crc = crc32fast::hash(&entries);
    let disk_guid = derived_guid(&format!("{seed}:disk"));
    let last = total_lbas - 1;
    let primary = build_gpt_header_sector(&GptHeaderSpec {
        template: None,
        hdr_size: 92,
        current_lba: 1,
        alternate_lba: last,
        first_usable_lba: first_usable,
        last_usable_lba: last_usable,
        disk_guid: &disk_guid,
        entries_lba: 2,
        entries_crc,
    });
    let backup = build_gpt_header_sector(&GptHeaderSpec {
        template: None,
        hdr_size: 92,
        current_lba: last,
        alternate_lba: 1,
        first_usable_lba: first_usable,
        last_usable_lba: last_usable,
        disk_guid: &disk_guid,
        entries_lba: last - ENTRY_LBAS,
        entries_crc,
    });

    dev.seek(SeekFrom::Start(0))?;
    dev.write_all(&mbr)?;
    dev.write_all(&primary)?;
    dev.write_all(&entries)?;
    dev.seek(SeekFrom::Start((last - ENTRY_LBAS) * LBA))?;
    dev.write_all(&entries)?;
    dev.write_all(&backup)?;
    dev.flush()
}

#[derive(Debug, Clone)]
struct ParsedGptHeader {
    my_lba: u64,
    alternate_lba: u64,
    first_usable_lba: u64,
    last_usable_lba: u64,
    disk_guid: [u8; 16],
    entries_lba: u64,
    num_entries: u32,
    entry_size: u32,
    entries_crc: u32,
}

fn parse_and_verify_gpt_header(raw: &[u8; 512], label: &str) -> io::Result<ParsedGptHeader> {
    if &raw[0..8] != b"EFI PART" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} GPT header missing `EFI PART` signature"),
        ));
    }
    let rev = u32::from_le_bytes(raw[8..12].try_into().unwrap());
    if rev != 0x0001_0000 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} GPT header has unsupported revision {rev:#x}"),
        ));
    }
    let hdr_size = u32::from_le_bytes(raw[12..16].try_into().unwrap()) as usize;
    if !(92..=512).contains(&hdr_size) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} GPT header size {hdr_size} out of bounds"),
        ));
    }
    let stored_crc = u32::from_le_bytes(raw[16..20].try_into().unwrap());
    let mut zeroed = *raw;
    zeroed[16..20].fill(0);
    let actual_crc = crc32fast::hash(&zeroed[..hdr_size]);
    if actual_crc != stored_crc {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{label} GPT header CRC32 mismatch (expected {stored_crc:#x}, got {actual_crc:#x})"
            ),
        ));
    }
    let mut disk_guid = [0u8; 16];
    disk_guid.copy_from_slice(&raw[56..72]);
    Ok(ParsedGptHeader {
        my_lba: u64::from_le_bytes(raw[24..32].try_into().unwrap()),
        alternate_lba: u64::from_le_bytes(raw[32..40].try_into().unwrap()),
        first_usable_lba: u64::from_le_bytes(raw[40..48].try_into().unwrap()),
        last_usable_lba: u64::from_le_bytes(raw[48..56].try_into().unwrap()),
        disk_guid,
        entries_lba: u64::from_le_bytes(raw[72..80].try_into().unwrap()),
        num_entries: u32::from_le_bytes(raw[80..84].try_into().unwrap()),
        entry_size: u32::from_le_bytes(raw[84..88].try_into().unwrap()),
        entries_crc: u32::from_le_bytes(raw[88..92].try_into().unwrap()),
    })
}

/// Validate Protective MBR, Primary GPT header & partition entry array, and Backup GPT header &
/// partition entry array (including all CRC32 checksums and Primary==Backup symmetry), returning
/// all non-empty GPT partitions ordered by `first_lba`.
pub fn verify_gpt<R: Read + Seek>(
    dev: &mut R,
    device_len: u64,
) -> io::Result<Vec<VerifiedGptPartition>> {
    verify_gpt_with_disk_guid(dev, device_len).map(|(_, parts)| parts)
}

/// Same as [`verify_gpt`] while also returning the verified on-disk GPT Disk GUID bytes.
pub fn verify_gpt_with_disk_guid<R: Read + Seek>(
    dev: &mut R,
    device_len: u64,
) -> io::Result<([u8; 16], Vec<VerifiedGptPartition>)> {
    let total_lbas = device_len / LBA;
    if total_lbas < MIN_GPT_LBAS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("device too small for GPT ({total_lbas} LBAs)"),
        ));
    }

    // 1. Protective MBR at LBA 0.
    let mut mbr = [0u8; 512];
    dev.seek(SeekFrom::Start(0))?;
    dev.read_exact(&mut mbr)?;
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing Protective MBR 0x55AA signature",
        ));
    }
    let has_protective_record = (0..4).any(|i| mbr[446 + i * 16 + 4] == 0xEE);
    if !has_protective_record {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Protective MBR lacks type 0xEE GPT partition record",
        ));
    }

    // 2. Primary GPT Header at LBA 1.
    let mut pri_raw = [0u8; 512];
    dev.seek(SeekFrom::Start(LBA))?;
    dev.read_exact(&mut pri_raw)?;
    let pri = parse_and_verify_gpt_header(&pri_raw, "primary")?;
    if pri.my_lba != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("primary GPT header my_lba is {} (expected 1)", pri.my_lba),
        ));
    }
    if pri.alternate_lba != total_lbas - 1 || pri.alternate_lba <= pri.last_usable_lba {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "primary GPT alternate_lba ({}) must equal last disk LBA ({}) and exceed last_usable_lba ({})",
                pri.alternate_lba,
                total_lbas - 1,
                pri.last_usable_lba
            ),
        ));
    }
    if pri.first_usable_lba > pri.last_usable_lba {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "GPT first_usable_lba > last_usable_lba",
        ));
    }
    if !(1..=1024).contains(&pri.num_entries)
        || pri.entry_size < 128
        || !pri.entry_size.is_multiple_of(128)
        || pri.entry_size > 4096
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "invalid GPT partition entry layout ({} x {} bytes)",
                pri.num_entries, pri.entry_size
            ),
        ));
    }

    let array_bytes = (pri.num_entries as usize) * (pri.entry_size as usize);
    let array_lbas = (array_bytes as u64).div_ceil(LBA);
    let pri_entries_end = pri.entries_lba.checked_add(array_lbas).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "primary GPT entries_lba overflow",
        )
    })?;
    if pri.entries_lba < 2 || pri_entries_end > pri.first_usable_lba {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "primary GPT partition entry array overlaps header or usable LBA range",
        ));
    }

    let pri_entries_off = pri.entries_lba.checked_mul(LBA).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "primary GPT entries byte offset overflow",
        )
    })?;
    let mut pri_entries = vec![0u8; array_bytes];
    dev.seek(SeekFrom::Start(pri_entries_off))?;
    dev.read_exact(&mut pri_entries)?;
    let pri_entries_crc = crc32fast::hash(&pri_entries);
    if pri_entries_crc != pri.entries_crc {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "primary GPT partition array CRC32 mismatch (expected {:#x}, got {pri_entries_crc:#x})",
                pri.entries_crc
            ),
        ));
    }

    // 3. Backup GPT Header & Partition Array at `pri.alternate_lba`.
    let bak_hdr_off = pri.alternate_lba.checked_mul(LBA).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "backup GPT header byte offset overflow",
        )
    })?;
    let mut bak_raw = [0u8; 512];
    dev.seek(SeekFrom::Start(bak_hdr_off))?;
    dev.read_exact(&mut bak_raw)?;
    let bak = parse_and_verify_gpt_header(&bak_raw, "backup")?;
    if bak.my_lba != pri.alternate_lba
        || bak.alternate_lba != 1
        || bak.disk_guid != pri.disk_guid
        || bak.first_usable_lba != pri.first_usable_lba
        || bak.last_usable_lba != pri.last_usable_lba
        || bak.num_entries != pri.num_entries
        || bak.entry_size != pri.entry_size
        || bak.entries_crc != pri.entries_crc
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "backup GPT header fields do not match primary GPT header",
        ));
    }
    let bak_entries_end = bak.entries_lba.checked_add(array_lbas).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "backup GPT entries_lba overflow",
        )
    })?;
    if bak.entries_lba <= pri.last_usable_lba || bak_entries_end > bak.my_lba {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "backup GPT partition entry array out of bounds",
        ));
    }
    let bak_entries_off = bak.entries_lba.checked_mul(LBA).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "backup GPT entries byte offset overflow",
        )
    })?;
    let mut bak_entries = vec![0u8; array_bytes];
    dev.seek(SeekFrom::Start(bak_entries_off))?;
    dev.read_exact(&mut bak_entries)?;
    let bak_entries_crc = crc32fast::hash(&bak_entries);
    if bak_entries_crc != bak.entries_crc || bak_entries != pri_entries {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "backup GPT partition entry array does not match primary GPT entry array",
        ));
    }

    // 4. Decode non-empty partitions and verify bounds & non-overlap.
    let mut parts = Vec::new();
    let esz = pri.entry_size as usize;
    for i in 0..pri.num_entries as usize {
        let e = &pri_entries[i * esz..(i + 1) * esz];
        let mut type_guid = [0u8; 16];
        type_guid.copy_from_slice(&e[0..16]);
        if type_guid == [0u8; 16] {
            continue;
        }
        let mut unique_guid = [0u8; 16];
        unique_guid.copy_from_slice(&e[16..32]);
        let first_lba = u64::from_le_bytes(e[32..40].try_into().unwrap());
        let last_lba = u64::from_le_bytes(e[40..48].try_into().unwrap());
        if first_lba < pri.first_usable_lba
            || last_lba > pri.last_usable_lba
            || first_lba > last_lba
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("GPT partition {i} range {first_lba}..={last_lba} outside usable bounds"),
            ));
        }
        let mut u16_name = Vec::with_capacity(36);
        for &chunk in e[56..128].as_chunks::<2>().0 {
            let u = u16::from_le_bytes(chunk);
            if u == 0 {
                break;
            }
            u16_name.push(u);
        }
        let name = String::from_utf16_lossy(&u16_name);
        parts.push(VerifiedGptPartition {
            type_guid,
            unique_guid,
            name,
            first_lba,
            last_lba,
        });
    }
    parts.sort_by_key(|p| p.first_lba);
    for pair in parts.windows(2) {
        if pair[1].first_lba <= pair[0].last_lba {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "overlapping GPT partitions detected",
            ));
        }
    }
    Ok((pri.disk_guid, parts))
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

    #[test]
    fn parse_guid_rejects_malformed_and_write_gpt_rejects_unsorted_overlaps() {
        assert!(parse_guid_bytes("not-a-guid").is_err());
        assert!(parse_guid_bytes("EBD0A0A2-B9E5-4433-87C0-68B6B72699ZZ").is_err());

        let size = 8 * 1024 * 1024u64;
        let total_lbas = size / LBA;
        let mut buf = io::Cursor::new(vec![0u8; size as usize]);
        // Unsorted overlapping partitions: p1 is at 4096..=6143, p2 is at 2048..=4500.
        let p1 = GptPartition {
            type_guid: BASIC_DATA,
            name: "LATE".into(),
            first_lba: 4096,
            last_lba: 6143,
        };
        let p2 = GptPartition {
            type_guid: BASIC_DATA,
            name: "EARLY_OVERLAP".into(),
            first_lba: 2048,
            last_lba: 4500,
        };
        assert!(write_gpt(&mut buf, total_lbas, &[p1, p2], "seed").is_err());

        // Malformed type GUID must fail closed rather than silently writing zeros.
        let bad_guid = GptPartition {
            type_guid: "ZZZZZZZZ-0000-0000-0000-000000000000",
            name: "BAD".into(),
            first_lba: 2048,
            last_lba: 4095,
        };
        assert!(write_gpt(&mut buf, total_lbas, &[bad_guid], "seed").is_err());
    }

    #[test]
    fn verify_gpt_validates_primary_and_backup_crc_and_catches_corruption() {
        let size = 4 * 1024 * 1024u64;
        let total_lbas = size / LBA;
        let mut buf = io::Cursor::new(vec![0u8; size as usize]);
        let part = single_partition(total_lbas, BASIC_DATA, "GOFORLINUX");
        write_gpt(&mut buf, total_lbas, &[part], "test-seed").unwrap();

        let verified = verify_gpt(&mut buf, size).unwrap();
        assert_eq!(verified.len(), 1);
        assert_eq!(verified[0].name, "GOFORLINUX");
        assert_eq!(verified[0].first_lba, 2048);

        // Corrupt 1 bit in the backup GPT header at the very end of the disk.
        let last_off = ((total_lbas - 1) * LBA) as usize + 28;
        buf.get_mut()[last_off] ^= 0x01;
        assert!(verify_gpt(&mut buf, size).is_err());
    }
}
