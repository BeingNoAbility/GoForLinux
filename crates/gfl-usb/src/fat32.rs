//! A "build-once" FAT32 writer.
//!
//! The whole volume is produced in a single pass: file data is streamed into contiguous
//! cluster runs as it arrives, and directories, FATs, the boot sector and FSInfo are written
//! by [`Fat32Builder::finish`] once every entry is known. No read-modify-write, no cluster
//! scanning: fast sequential I/O, reproducible output, and the same code can target a disk
//! image or (through an aligned writer) a raw USB device.
//!
//! Long file names (VFAT LFN) are emitted for every name that is not plain upper-case 8.3,
//! so case is preserved exactly (Linux `casper/`, `EFI/BOOT/BOOTX64.EFI`, ...), while
//! directory lookups fold ASCII case so colliding names cannot corrupt the FAT directory.

use std::collections::{BTreeMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom, Write};

use sha2::{Digest, Sha256};

use crate::UsbError;
use crate::target::TargetFs;

const SECTOR: u64 = 512;
const RESERVED_SECTORS: u64 = 32;
const NUM_FATS: u64 = 2;
const EOC: u32 = 0x0FFF_FFFF;
const ATTR_DIR: u8 = 0x10;
const ATTR_ARCHIVE: u8 = 0x20;
const ATTR_VOLUME: u8 = 0x08;
const ATTR_LFN: u8 = 0x0F;
const MAX_LFN_UTF16_UNITS: usize = 255;
/// Fixed timestamp (2026-01-01 00:00) for reproducible images.
const FAT_DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;
const FAT_TIME: u16 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fat32Geometry {
    pub total_sectors: u64,
    pub sectors_per_cluster: u64,
    pub fat_sectors: u64,
    pub cluster_count: u64,
}

impl Fat32Geometry {
    pub fn cluster_bytes(&self) -> u64 {
        self.sectors_per_cluster * SECTOR
    }

    pub fn data_start(&self) -> u64 {
        (RESERVED_SECTORS + NUM_FATS * self.fat_sectors) * SECTOR
    }

    /// Microsoft's FAT32 sizing (fatgen103), shrinking clusters for small volumes so the
    /// cluster count stays inside the FAT32 range.
    pub fn for_size(bytes: u64) -> Result<Self, UsbError> {
        let total = bytes / SECTOR;
        if total <= RESERVED_SECTORS || total > u64::from(u32::MAX) {
            return Err(UsbError::Layout(format!(
                "a {bytes}-byte volume is outside the 512B-sector FAT32 range"
            )));
        }
        let preferred: u64 = match bytes {
            b if b <= 260 * 1024 * 1024 => 1,
            b if b <= 8 * 1024 * 1024 * 1024 => 8,
            b if b <= 16 * 1024 * 1024 * 1024 => 16,
            b if b <= 32 * 1024 * 1024 * 1024 => 32,
            _ => 64,
        };
        let mut spc = preferred;
        loop {
            let tmp2 = (256 * spc + NUM_FATS) / 2;
            // Round `fat_sectors` up to a multiple of 4 (2 * 4 * 512 = 4096 B) so `data_start()`
            // and every FAT32 cluster are always 4 KiB physical-sector aligned on 512e/4Kn drives.
            let fat = (total - RESERVED_SECTORS)
                .div_ceil(tmp2)
                .next_multiple_of(4);
            let data_sectors = total.saturating_sub(RESERVED_SECTORS + NUM_FATS * fat);
            let clusters = data_sectors / spc;
            if (65_525..0x0FFF_FFF5).contains(&clusters) {
                return Ok(Self {
                    total_sectors: total,
                    sectors_per_cluster: spc,
                    fat_sectors: fat,
                    cluster_count: clusters,
                });
            }
            if clusters < 65_525 && spc > 1 {
                spc /= 2;
                continue;
            }
            return Err(UsbError::Layout(format!(
                "a {bytes}-byte volume cannot be formatted as FAT32 ({clusters} clusters)"
            )));
        }
    }
}

#[derive(Debug, Default)]
struct DirNode {
    /// Upper-cased folded key → `(original_name, child)` (sorted deterministically;
    /// case-insensitive replacement matches VFAT semantics).
    children: BTreeMap<String, (String, Node)>,
}

#[derive(Debug)]
enum Node {
    Dir(DirNode),
    File {
        first_cluster: u32,
        cluster_count: u32,
        size: u64,
    },
}

fn validate_component_name(name: &str) -> Result<(), UsbError> {
    if name.is_empty() || name == "." || name == ".." {
        return Err(UsbError::Layout("invalid FAT32 filename component".into()));
    }
    if name.ends_with([' ', '.']) {
        return Err(UsbError::Layout(format!(
            "filename `{name}` has trailing space or dot prohibited by VFAT"
        )));
    }
    if name
        .chars()
        .any(|c| (c as u32) <= 0x1F || ":*?\"<>|\\/".contains(c))
    {
        return Err(UsbError::Layout(format!(
            "filename `{name}` contains characters prohibited on FAT32"
        )));
    }
    let utf16_len = name.encode_utf16().count();
    if utf16_len > MAX_LFN_UTF16_UNITS {
        return Err(UsbError::Layout(format!(
            "filename `{name}` exceeds the 255-UTF-16-unit VFAT LFN limit ({utf16_len})"
        )));
    }
    Ok(())
}

/// Streams a FAT32 volume into `dev` starting at byte `offset`.
pub struct Fat32Builder<W: Write + Seek> {
    dev: W,
    offset: u64,
    geo: Fat32Geometry,
    label: [u8; 11],
    seed: String,
    root: DirNode,
    next_cluster: u32,
    /// Contiguous runs `(first, count)` that need FAT chains.
    runs: Vec<(u32, u32)>,
    /// Released contiguous runs `(first, count)` available for reuse on overwrites.
    free_runs: Vec<(u32, u32)>,
}

impl<W: Write + Seek> Fat32Builder<W> {
    pub fn new(
        dev: W,
        offset: u64,
        volume_bytes: u64,
        label: &str,
        seed: &str,
    ) -> Result<Self, UsbError> {
        let geo = Fat32Geometry::for_size(volume_bytes)?;
        let raw_clean: Vec<u8> = label
            .trim()
            .bytes()
            .map(|b| b.to_ascii_uppercase())
            .filter(|&b| is_short_char(b) || b == b' ')
            .collect();
        let trimmed_start = raw_clean
            .iter()
            .position(|&b| b != b' ')
            .map(|i| &raw_clean[i..])
            .unwrap_or(&[]);
        let src = if trimmed_start.is_empty() {
            &b"GOFORLINUX"[..]
        } else {
            trimmed_start
        };
        let mut l = [b' '; 11];
        for (i, &b) in src.iter().take(11).enumerate() {
            l[i] = b;
        }
        Ok(Self {
            dev,
            offset,
            geo,
            label: l,
            seed: seed.to_string(),
            root: DirNode::default(),
            next_cluster: 2,
            runs: Vec::new(),
            free_runs: Vec::new(),
        })
    }

    pub fn geometry(&self) -> Fat32Geometry {
        self.geo
    }

    fn alloc(&mut self, bytes: u64) -> Result<(u32, u32), UsbError> {
        let n = bytes.div_ceil(self.geo.cluster_bytes()).max(1);
        let n_u32 = u32::try_from(n)
            .map_err(|_| UsbError::Layout("FAT32 allocation exceeds u32 clusters".into()))?;
        if let Some(pos) = self.free_runs.iter().position(|&(_, c)| c >= n_u32) {
            let (first, avail) = self.free_runs.swap_remove(pos);
            if avail > n_u32 {
                self.free_runs.push((first + n_u32, avail - n_u32));
            }
            self.runs.push((first, n_u32));
            return Ok((first, n_u32));
        }
        let first = u64::from(self.next_cluster);
        if first + n > self.geo.cluster_count + 2 {
            return Err(UsbError::Layout(
                "FAT32 volume is full (image too small)".into(),
            ));
        }
        self.next_cluster = (first + n) as u32;
        self.runs.push((first as u32, n_u32));
        Ok((first as u32, n_u32))
    }

    fn release_run(&mut self, first_cluster: u32, cluster_count: u32) {
        if first_cluster >= 2 && cluster_count > 0 {
            self.runs
                .retain(|&(f, c)| !(f == first_cluster && c == cluster_count));
            self.free_runs.push((first_cluster, cluster_count));
            // Coalesce adjacent free runs and rewind `next_cluster` when tail runs are freed.
            self.free_runs.sort_unstable_by_key(|&(f, _)| f);
            let mut merged: Vec<(u32, u32)> = Vec::with_capacity(self.free_runs.len());
            for (f, c) in self.free_runs.drain(..) {
                if let Some(last) = merged.last_mut()
                    && last.0.saturating_add(last.1) == f
                {
                    last.1 = last.1.saturating_add(c);
                } else {
                    merged.push((f, c));
                }
            }
            while let Some(&(f, c)) = merged.last() {
                if f.saturating_add(c) == self.next_cluster {
                    self.next_cluster = f;
                    merged.pop();
                } else {
                    break;
                }
            }
            self.free_runs = merged;
        }
    }

    fn cluster_offset(&self, cluster: u32) -> u64 {
        self.offset + self.geo.data_start() + u64::from(cluster - 2) * self.geo.cluster_bytes()
    }

    fn dir_mut(&mut self, path: &str) -> Result<&mut DirNode, UsbError> {
        let mut cur = &mut self.root;
        for comp in path.split('/').filter(|c| !c.is_empty()) {
            validate_component_name(comp)?;
            let key = comp.to_ascii_uppercase();
            let entry = cur
                .children
                .entry(key)
                .or_insert_with(|| (comp.to_string(), Node::Dir(DirNode::default())));
            cur = match &mut entry.1 {
                Node::Dir(d) => d,
                Node::File { .. } => {
                    return Err(UsbError::Layout(format!(
                        "{comp} is a file, not a directory"
                    )));
                }
            };
        }
        Ok(cur)
    }

    /// Write directories, FATs, boot sectors and FSInfo. Returns the device.
    pub fn finish(mut self) -> Result<W, UsbError> {
        // 1. Allocate a contiguous run for every directory (sizes are known now).
        let root = std::mem::take(&mut self.root);
        let mut plan: Vec<(u32, Vec<u8>)> = Vec::new();
        let root_cluster = self.layout_dir(&root, None, true, &mut plan)?;

        // 2. Write directory clusters.
        for (cluster, bytes) in &plan {
            let off = self.cluster_offset(*cluster);
            let padded = bytes
                .len()
                .div_ceil(self.geo.cluster_bytes() as usize)
                .max(1)
                * self.geo.cluster_bytes() as usize;
            let mut buf = bytes.clone();
            buf.resize(padded, 0);
            self.dev.seek(SeekFrom::Start(off))?;
            self.dev.write_all(&buf)?;
        }

        // 3. FAT (both copies).
        let fat_bytes = (self.geo.fat_sectors * SECTOR) as usize;
        let mut fat = vec![0u8; fat_bytes];
        let mut set = |idx: u32, val: u32| {
            let o = idx as usize * 4;
            fat[o..o + 4].copy_from_slice(&val.to_le_bytes());
        };
        set(0, 0x0FFF_FFF8);
        set(1, EOC);
        let mut allocated_clusters = 0u64;
        for &(first, count) in &self.runs {
            allocated_clusters += u64::from(count);
            for c in first..first + count - 1 {
                set(c, c + 1);
            }
            set(first + count - 1, EOC);
        }
        for i in 0..NUM_FATS {
            self.dev.seek(SeekFrom::Start(
                self.offset + (RESERVED_SECTORS + i * self.geo.fat_sectors) * SECTOR,
            ))?;
            self.dev.write_all(&fat)?;
        }

        // 4. Boot sector + FSInfo (+ backups at sectors 6/7).
        let free = self.geo.cluster_count.saturating_sub(allocated_clusters);
        let boot = self.boot_sector(root_cluster);
        let info = fsinfo(free as u32, self.next_cluster);
        let mut reserved = vec![0u8; (RESERVED_SECTORS * SECTOR) as usize];
        reserved[0..512].copy_from_slice(&boot);
        reserved[512..1024].copy_from_slice(&info);
        reserved[6 * 512..7 * 512].copy_from_slice(&boot);
        reserved[7 * 512..8 * 512].copy_from_slice(&info);
        // Sector 2 (and its backup 8) carry the boot signature too.
        reserved[2 * 512 + 510] = 0x55;
        reserved[2 * 512 + 511] = 0xAA;
        reserved[8 * 512 + 510] = 0x55;
        reserved[8 * 512 + 511] = 0xAA;
        self.dev.seek(SeekFrom::Start(self.offset))?;
        self.dev.write_all(&reserved)?;
        self.dev.flush()?;
        Ok(self.dev)
    }

    /// Recursively allocate and serialize directories. Returns the directory's cluster.
    fn layout_dir(
        &mut self,
        dir: &DirNode,
        parent_cluster: Option<u32>,
        is_root: bool,
        plan: &mut Vec<(u32, Vec<u8>)>,
    ) -> Result<u32, UsbError> {
        // Short names must be decided before sizing (LFN entry count depends on them).
        let mut used_short: HashSet<[u8; 11]> = HashSet::new();
        let mut named: Vec<(&String, &Node, [u8; 11], bool)> = Vec::new();
        for (name, node) in dir.children.values() {
            let (short, needs_lfn) = short_name(name, &used_short);
            used_short.insert(short);
            named.push((name, node, short, needs_lfn));
        }
        let entry_count: usize = (if is_root { 1 } else { 2 })
            + named
                .iter()
                .map(|(n, _, _, lfn)| 1 + if *lfn { lfn_entries(n) } else { 0 })
                .sum::<usize>();
        let (my_cluster, _) = self.alloc(entry_count as u64 * 32)?;

        let mut bytes = Vec::with_capacity(entry_count * 32);
        if is_root {
            bytes.extend_from_slice(&dir_entry(&self.label, ATTR_VOLUME, 0, 0));
        } else {
            bytes.extend_from_slice(&dir_entry(b".          ", ATTR_DIR, my_cluster, 0));
            // `..` pointing at the root is encoded as cluster 0 (FAT spec).
            bytes.extend_from_slice(&dir_entry(
                b"..         ",
                ATTR_DIR,
                parent_cluster.unwrap_or(0),
                0,
            ));
        }
        for (name, node, short, needs_lfn) in named {
            let (cluster, size, attr) = match node {
                Node::File {
                    first_cluster,
                    size,
                    ..
                } => (*first_cluster, *size, ATTR_ARCHIVE),
                Node::Dir(sub) => {
                    let parent_for_child = if is_root { None } else { Some(my_cluster) };
                    let c = self.layout_dir(sub, parent_for_child, false, plan)?;
                    (c, 0, ATTR_DIR)
                }
            };
            if needs_lfn {
                bytes.extend_from_slice(&lfn_bytes(name, &short));
            }
            let size32 = u32::try_from(size)
                .map_err(|_| UsbError::Layout(format!("{name} exceeds 4 GiB")))?;
            bytes.extend_from_slice(&dir_entry(&short, attr, cluster, size32));
        }
        plan.push((my_cluster, bytes));
        Ok(my_cluster)
    }

    fn boot_sector(&self, root_cluster: u32) -> [u8; 512] {
        let g = &self.geo;
        let mut b = [0u8; 512];
        b[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
        b[3..11].copy_from_slice(b"GFLINUX ");
        b[11..13].copy_from_slice(&(SECTOR as u16).to_le_bytes());
        b[13] = g.sectors_per_cluster as u8;
        b[14..16].copy_from_slice(&(RESERVED_SECTORS as u16).to_le_bytes());
        b[16] = NUM_FATS as u8;
        b[21] = 0xF8;
        b[24..26].copy_from_slice(&63u16.to_le_bytes());
        b[26..28].copy_from_slice(&255u16.to_le_bytes());
        let hidd_sec = (self.offset / SECTOR).min(u64::from(u32::MAX)) as u32;
        b[28..32].copy_from_slice(&hidd_sec.to_le_bytes());
        b[32..36].copy_from_slice(&(g.total_sectors as u32).to_le_bytes());
        b[36..40].copy_from_slice(&(g.fat_sectors as u32).to_le_bytes());
        b[44..48].copy_from_slice(&root_cluster.to_le_bytes());
        b[48..50].copy_from_slice(&1u16.to_le_bytes());
        b[50..52].copy_from_slice(&6u16.to_le_bytes());
        b[64] = 0x80;
        b[66] = 0x29;
        let h = Sha256::digest(format!("{}:volid", self.seed).as_bytes());
        b[67..71].copy_from_slice(&h[..4]);
        b[71..82].copy_from_slice(&self.label);
        b[82..90].copy_from_slice(b"FAT32   ");
        // Tiny real-mode stub: this volume is UEFI-only.
        let msg = b"GoForLinux: boot this USB in UEFI mode.\r\n";
        let stub: [u8; 13] = [
            0x0E, 0x1F, 0xBE, 0x77, 0x7C, 0xAC, 0x22, 0xC0, 0x74, 0x0B, 0x56, 0xB4, 0x0E,
        ];
        b[90..90 + stub.len()].copy_from_slice(&stub);
        let tail: [u8; 11] = [
            0xBB, 0x07, 0x00, 0xCD, 0x10, 0x5E, 0xEB, 0xF0, 0xF4, 0xEB, 0xFD,
        ];
        b[103..103 + tail.len()].copy_from_slice(&tail);
        b[119..119 + msg.len()].copy_from_slice(msg);
        b[510] = 0x55;
        b[511] = 0xAA;
        b
    }
}

impl<W: Write + Seek> TargetFs for Fat32Builder<W> {
    fn create_dir_all(&mut self, path: &str) -> Result<(), UsbError> {
        self.dir_mut(path).map(|_| ())
    }

    fn write_file(&mut self, path: &str, data: &mut dyn Read, len: u64) -> Result<(), UsbError> {
        if len > 0xFFFF_FFFF {
            return Err(UsbError::Layout(format!(
                "{path} exceeds the FAT32 4 GiB limit"
            )));
        }
        let (dir_path, name) = path.rsplit_once('/').unwrap_or(("", path));
        validate_component_name(name)?;
        let key = name.to_ascii_uppercase();
        if let Some((_, Node::Dir(_))) = self.dir_mut(dir_path)?.children.get(&key) {
            return Err(UsbError::Layout(format!(
                "{path} collides with an existing directory"
            )));
        }

        let (first_cluster, cluster_count) = if len == 0 {
            (0, 0)
        } else {
            let (first, count) = self.alloc(len)?;
            let off = self.cluster_offset(first);
            self.dev.seek(SeekFrom::Start(off))?;
            // Stream in 256 KiB chunks instead of `io::copy`'s tiny 8 KiB buffer to cut OS
            // ReadFile/pread syscall overhead by 32x on multi-GiB squashfs images.
            let mut buf = vec![0u8; len.clamp(1, 256 * 1024) as usize];
            let mut rem = len;
            while rem > 0 {
                let want = (buf.len() as u64).min(rem) as usize;
                let got = match data.read(&mut buf[..want]) {
                    Ok(0) => {
                        self.release_run(first, count);
                        return Err(UsbError::Io(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            format!("{path}: wrote {} of {len} bytes", len - rem),
                        )));
                    }
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        self.release_run(first, count);
                        return Err(UsbError::Io(e));
                    }
                };
                self.dev.write_all(&buf[..got])?;
                rem -= got as u64;
            }
            let slack = (u64::from(count) * self.geo.cluster_bytes()).saturating_sub(len) as usize;
            if slack > 0 {
                self.dev.write_all(&vec![0u8; slack])?;
            }
            (first, count)
        };
        let old = self.dir_mut(dir_path)?.children.insert(
            key,
            (
                name.to_string(),
                Node::File {
                    first_cluster,
                    cluster_count,
                    size: len,
                },
            ),
        );
        if let Some((
            _,
            Node::File {
                first_cluster: old_first,
                cluster_count: old_count,
                ..
            },
        )) = old
        {
            self.release_run(old_first, old_count);
        }
        Ok(())
    }
}

fn fsinfo(free: u32, next: u32) -> [u8; 512] {
    let mut s = [0u8; 512];
    s[0..4].copy_from_slice(&0x4161_5252u32.to_le_bytes());
    s[484..488].copy_from_slice(&0x6141_7272u32.to_le_bytes());
    s[488..492].copy_from_slice(&free.to_le_bytes());
    s[492..496].copy_from_slice(&next.to_le_bytes());
    s[508..512].copy_from_slice(&0xAA55_0000u32.to_le_bytes());
    s
}

fn dir_entry(name: &[u8; 11], attr: u8, cluster: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0..11].copy_from_slice(name);
    e[11] = attr;
    e[14..16].copy_from_slice(&FAT_TIME.to_le_bytes());
    e[16..18].copy_from_slice(&FAT_DATE.to_le_bytes());
    e[18..20].copy_from_slice(&FAT_DATE.to_le_bytes());
    e[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
    e[22..24].copy_from_slice(&FAT_TIME.to_le_bytes());
    e[24..26].copy_from_slice(&FAT_DATE.to_le_bytes());
    e[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
    e[28..32].copy_from_slice(&size.to_le_bytes());
    e
}

fn is_short_char(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit() || b"$%'-_@~`!(){}^#&".contains(&c)
}

/// Returns the 8.3 name and whether LFN entries are required.
fn short_name(name: &str, used: &HashSet<[u8; 11]>) -> ([u8; 11], bool) {
    let bytes = name.as_bytes();
    let (base, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    };
    let exact = !base.is_empty()
        && base.len() <= 8
        && ext.len() <= 3
        && bytes.iter().filter(|&&b| b == b'.').count() <= 1
        && base.bytes().all(is_short_char)
        && ext.bytes().all(is_short_char);
    let mut out = [b' '; 11];
    if exact {
        out[..base.len()].copy_from_slice(base.as_bytes());
        out[8..8 + ext.len()].copy_from_slice(ext.as_bytes());
        if !used.contains(&out) {
            return (out, false);
        }
    }
    let clean = |s: &str| -> Vec<u8> {
        s.bytes()
            .filter(|&b| b != b' ' && b != b'.')
            .map(|b| {
                let u = b.to_ascii_uppercase();
                if is_short_char(u) { u } else { b'_' }
            })
            .collect()
    };
    let base_c = clean(base.trim_start_matches('.'));
    let ext_c = clean(ext);
    for n in 1..1_000_000u32 {
        let tail = format!("~{n}");
        let keep = (8 - tail.len()).min(base_c.len());
        let mut cand = [b' '; 11];
        cand[..keep].copy_from_slice(&base_c[..keep]);
        cand[keep..keep + tail.len()].copy_from_slice(tail.as_bytes());
        let e = ext_c.len().min(3);
        cand[8..8 + e].copy_from_slice(&ext_c[..e]);
        if !used.contains(&cand) {
            return (cand, true);
        }
    }
    unreachable!("a directory cannot hold a million colliding names")
}

fn lfn_entries(name: &str) -> usize {
    name.encode_utf16().count().div_ceil(13)
}

fn lfn_checksum(short: &[u8; 11]) -> u8 {
    short.iter().fold(0u8, |sum, &b| {
        ((sum & 1) << 7).wrapping_add(sum >> 1).wrapping_add(b)
    })
}

/// LFN entries in on-disk order (highest sequence number first).
fn lfn_bytes(name: &str, short: &[u8; 11]) -> Vec<u8> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let n = units.len().div_ceil(13);
    let sum = lfn_checksum(short);
    let mut out = Vec::with_capacity(n * 32);
    for seq in (1..=n).rev() {
        let mut chunk = [0xFFFFu16; 13];
        let start = (seq - 1) * 13;
        for (i, slot) in chunk.iter_mut().enumerate() {
            match units.get(start + i) {
                Some(&u) => *slot = u,
                None => {
                    *slot = 0x0000;
                    break;
                }
            }
        }
        let mut e = [0u8; 32];
        e[0] = seq as u8 | if seq == n { 0x40 } else { 0 };
        let put = |e: &mut [u8; 32], off: usize, us: &[u16]| {
            for (i, u) in us.iter().enumerate() {
                e[off + i * 2..off + i * 2 + 2].copy_from_slice(&u.to_le_bytes());
            }
        };
        put(&mut e, 1, &chunk[0..5]);
        e[11] = ATTR_LFN;
        e[13] = sum;
        put(&mut e, 14, &chunk[5..11]);
        put(&mut e, 28, &chunk[11..13]);
        out.extend_from_slice(&e);
    }
    out
}

fn format_label_11(label: &str) -> [u8; 11] {
    let raw_clean: Vec<u8> = label
        .trim()
        .bytes()
        .map(|b| b.to_ascii_uppercase())
        .filter(|&b| is_short_char(b) || b == b' ')
        .collect();
    let trimmed_start = raw_clean
        .iter()
        .position(|&b| b != b' ')
        .map(|i| &raw_clean[i..])
        .unwrap_or(&[]);
    let src = if trimmed_start.is_empty() {
        &b"GOFORLINUX"[..]
    } else {
        trimmed_start
    };
    let mut l = [b' '; 11];
    for (i, &b) in src.iter().take(11).enumerate() {
        l[i] = b;
    }
    l
}

/// Format a VFAT partition at `[offset .. offset + volume_bytes)` with `label` and populate it
/// with `files` (`OverlayFile` relative paths).
///
/// Uses single-pass [`Fat32Builder`] when `volume_bytes` accommodates `>= 65,525` FAT32 clusters
/// (`>= 33 MiB`), and falls back to pure-Rust `fatfs::format_volume` (VFAT LFN) for compact
/// `<= 32 MiB` seed partitions (such as `32 MiB` `GFLSEED`).
pub fn format_and_populate<W: Read + Write + Seek>(
    mut dev: W,
    offset: u64,
    volume_bytes: u64,
    label: &str,
    seed: &str,
    files: &[gfl_schema::OverlayFile],
) -> Result<W, UsbError> {
    for f in files {
        crate::check_rel_path(&f.path)?;
        for comp in f.path.split('/') {
            validate_component_name(comp)?;
        }
    }

    if Fat32Geometry::for_size(volume_bytes).is_ok() {
        let mut builder = Fat32Builder::new(dev, offset, volume_bytes, label, seed)?;
        for f in files {
            if let Some((parent, _)) = f.path.rsplit_once('/') {
                builder.create_dir_all(parent)?;
            }
            builder.write_file(&f.path, &mut f.contents.as_slice(), f.contents.len() as u64)?;
        }
        return builder.finish();
    }

    // Compact VFAT volume (e.g. 32 MiB `GFLSEED`, < 65,525 clusters): format & populate via pure-Rust `fatfs`.
    let label_11 = format_label_11(label);
    {
        let mut slice = crate::target::PartitionSlice::new(&mut dev, offset, volume_bytes);
        fatfs::format_volume(
            &mut slice,
            fatfs::FormatVolumeOptions::new().volume_label(label_11),
        )?;
        // Write ATTR_VOLUME (0x08) root directory entry so Linux `blkid` / `udevd`
        // (`/dev/disk/by-label/GFLSEED`) and Windows Mount Manager both see the volume label.
        let mut bpb = [0u8; 512];
        slice.seek(SeekFrom::Start(0))?;
        slice.read_exact(&mut bpb)?;
        let reserved = u64::from(u16::from_le_bytes([bpb[14], bpb[15]]));
        let num_fats = u64::from(bpb[16]);
        let spf16 = u64::from(u16::from_le_bytes([bpb[22], bpb[23]]));
        if spf16 > 0 {
            let root_off = (reserved + num_fats * spf16) * SECTOR;
            let vol_ent = dir_entry(&label_11, ATTR_VOLUME, 0, 0);
            slice.seek(SeekFrom::Start(root_off))?;
            slice.write_all(&vol_ent)?;
        }
    }
    {
        let slice = crate::target::PartitionSlice::new(&mut dev, offset, volume_bytes);
        let fs = fatfs::FileSystem::new(slice, fatfs::FsOptions::new())?;
        {
            let root = fs.root_dir();
            for f in files {
                let mut dir = root.clone();
                if let Some((parent, name)) = f.path.rsplit_once('/') {
                    for comp in parent.split('/').filter(|c| !c.is_empty()) {
                        dir = dir.create_dir(comp)?;
                    }
                    let mut out = dir.create_file(name)?;
                    out.truncate()?;
                    out.write_all(&f.contents)?;
                    out.flush()?;
                } else {
                    let mut out = dir.create_file(&f.path)?;
                    out.truncate()?;
                    out.write_all(&f.contents)?;
                    out.flush()?;
                }
            }
        }
        fs.unmount()?;
    }
    dev.flush()?;
    Ok(dev)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names() {
        let mut used = HashSet::new();
        let (s, lfn) = short_name("EFI", &used);
        assert_eq!(&s, b"EFI        ");
        assert!(!lfn);
        let (s, lfn) = short_name("BOOTX64.EFI", &used);
        assert_eq!(&s, b"BOOTX64 EFI");
        assert!(!lfn);
        let (s, lfn) = short_name("grub.cfg", &used);
        assert_eq!(&s, b"GRUB~1  CFG");
        assert!(lfn);
        used.insert(s);
        let (s2, _) = short_name("grub.cfg.bak", &used);
        assert_ne!(s, s2);
        let (s, lfn) = short_name(".disk", &used);
        assert_eq!(&s, b"DISK~1     ");
        assert!(lfn);
    }

    #[test]
    fn geometry_ranges_and_underflow_overflow_guards() {
        assert!(
            Fat32Geometry::for_size(0).is_err(),
            "zero-byte volume must not underflow"
        );
        assert!(
            Fat32Geometry::for_size(4096).is_err(),
            "<16 KiB volume must not underflow"
        );
        assert!(
            Fat32Geometry::for_size(3 * 1024 * 1024 * 1024 * 1024).is_err(),
            ">=2 TiB volume must not truncate BPB_TotSec32"
        );
        let g = Fat32Geometry::for_size(96 * 1024 * 1024).unwrap();
        assert_eq!(g.sectors_per_cluster, 1);
        assert!(g.cluster_count >= 65_525);
        let g = Fat32Geometry::for_size(7 * 1024 * 1024 * 1024).unwrap();
        assert_eq!(g.sectors_per_cluster, 8);
        assert!(Fat32Geometry::for_size(8 * 1024 * 1024).is_err());

        // Regression ratchet: data cluster region must stay 4 KiB-aligned across standard USB sizes
        // (including 16 GiB where unaligned `fat_sectors = 16382` previously misaligned every cluster by 2 KiB).
        for gib in [1u64, 4, 8, 15, 16, 29, 32] {
            let g = Fat32Geometry::for_size(gib * 1024 * 1024 * 1024 - 1024 * 1024).unwrap();
            assert_eq!(
                g.data_start() % 4096,
                0,
                "{gib} GiB FAT32 data_start ({:#x}) must be 4 KiB aligned",
                g.data_start()
            );
        }
    }

    #[test]
    fn case_insensitive_overwrite_illegal_vfat_chars_and_lfn_limit() {
        let mut mem = std::io::Cursor::new(vec![0xFFu8; 40 * 1024 * 1024]);
        let mut b =
            Fat32Builder::new(&mut mem, 0, 40 * 1024 * 1024, "  GOFORLINUX ", "seed").unwrap();
        b.create_dir_all("EFI/BOOT").unwrap();
        b.write_file("efi/boot/grub.cfg", &mut &b"old"[..], 3)
            .unwrap();
        b.write_file("EFI/BOOT/GRUB.CFG", &mut &b"updated"[..], 7)
            .unwrap();
        for illegal in ["bad:name.txt", "trailing.", "space ", "q?.cfg", "star*.sh"] {
            assert!(
                b.write_file(illegal, &mut &b"x"[..], 1).is_err(),
                "illegal VFAT filename `{illegal}` must be rejected"
            );
        }
        let overlong = "a".repeat(256);
        assert!(
            b.write_file(&overlong, &mut &b"x"[..], 1).is_err(),
            "256-char LFN must be rejected"
        );
        b.finish().unwrap();
        mem.set_position(0);

        let fs = fatfs::FileSystem::new(mem, fatfs::FsOptions::new()).unwrap();
        assert_eq!(fs.volume_label(), "GOFORLINUX");
        let mut out = String::new();
        use std::io::Read as _;
        fs.root_dir()
            .open_file("EFI/BOOT/grub.cfg")
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out, "updated");
    }

    #[test]
    fn repeated_file_overwrites_reuse_clusters_without_exhausting_volume() {
        let mut mem = std::io::Cursor::new(vec![0u8; 40 * 1024 * 1024]);
        let mut b = Fat32Builder::new(&mut mem, 0, 40 * 1024 * 1024, "REUSE", "seed").unwrap();
        let payload = vec![0xABu8; 1024 * 1024]; // 1 MiB
        // Overwriting a 1 MiB file 80 times on a 40 MiB volume would overflow without reuse.
        for _ in 0..80 {
            b.write_file("big.bin", &mut payload.as_slice(), payload.len() as u64)
                .unwrap();
        }
        b.finish().unwrap();
    }

    #[test]
    fn lfn_checksum_known_value() {
        // Checksum of "GRUB~1  CFG" computed per the FAT spec algorithm.
        let s = *b"GRUB~1  CFG";
        let expect = s
            .iter()
            .fold(0u8, |sum, &b| sum.rotate_right(1).wrapping_add(b));
        assert_eq!(lfn_checksum(&s), expect);
    }
}
