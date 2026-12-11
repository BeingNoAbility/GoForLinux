//! Pure-Rust single-pass streaming ISO 9660 Level 3 + Rock Ridge (`RRIP_1991A`) builder.
//!
//! Designed specifically for the GoForLinux dual-partition UEFI layout (`>= 4 GiB` ISOs):
//! - File contents stream directly into sequential `2048`-byte logical sectors starting at
//!   sector `18` (zero temporary buffering of multi-gigabyte `squashfs` images in RAM or `/tmp`).
//! - Files larger than [`ISO9660_MAX_EXTENT_BYTES`] (`4 GiB - 2048` bytes) are split across
//!   consecutive ISO 9660 Level 3 multi-extent directory records (`File Flags = 0x80` on all
//!   non-final extents, `0x00` on the final extent).
//! - Full POSIX filenames (mixed case, dots, hyphens, up to 255 UTF-8 bytes) and permissions
//!   are preserved via Rock Ridge (`SP`, `PX`, `NM`, `ER`, and `CE` Continuation Area sectors).
//! - Directories, `CE` sectors, and L/M Path Tables are written sequentially after the last
//!   file sector, so directory trees of arbitrary size never overflow a fixed metadata reservation;
//!   [`Iso9660Builder::finish`] then writes the System Area + Primary Volume Descriptor +
//!   Volume Descriptor Set Terminator (`sectors 0..18`, an exact `9 * 4096`-byte aligned block).

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{self, Read, Seek, SeekFrom, Write};

use crate::UsbError;
use crate::target::TargetFs;

pub const ISO_SECTOR: u64 = 2048;
/// Largest multiple of `2048` that fits in an unsigned 32-bit ISO 9660 extent length (`4 GiB - 2 KiB`).
pub const ISO9660_MAX_EXTENT_BYTES: u64 = 0xFFFF_F800;

const FIRST_DATA_SECTOR: u64 = 18;
const STREAM_BUF_BYTES: usize = 256 * 1024;
const MAX_DIR_RECORD_LEN: usize = 254;
const CE_ENTRY_LEN: usize = 28;
const MAX_NM_CHUNK_BYTES: usize = 200;

const FLAG_DIR: u8 = 0x02;
const FLAG_NOT_FINAL: u8 = 0x80;

const MODE_DIR: u32 = 0o040755;
const MODE_FILE: u32 = 0o100644;

/// Fixed recording timestamp (2026-01-01 00:00:00 UTC) for reproducible images.
const DIR_DATETIME_2026: [u8; 7] = [126, 1, 1, 0, 0, 0, 0];
const DEC_DATETIME_2026: &[u8; 17] = b"2026010100000000\x00";
const DEC_DATETIME_ZERO: &[u8; 17] = b"0000000000000000\x00";

const RRIP_ID: &str = "RRIP_1991A";
const RRIP_DESC: &str =
    "THE ROCK RIDGE INTERCHANGE PROTOCOL PROVIDES SUPPORT FOR POSIX FILE SYSTEM SEMANTICS";
const RRIP_SRC: &str = "PLEASE CONTACT DISC PUBLISHER FOR SPECIFICATION SOURCE. SEE PUBLISHER IDENTIFIER IN PRIMARY VOLUME DESCRIPTOR FOR CONTACT INFORMATION.";

#[derive(Debug, Default)]
struct DirNode {
    children: BTreeMap<String, Node>,
}

#[derive(Debug)]
enum Node {
    Dir(DirNode),
    File { extents: Vec<(u32, u32)> },
}

fn validate_posix_component(name: &str) -> Result<(), UsbError> {
    if name.is_empty() || name == "." || name == ".." {
        return Err(UsbError::Layout(
            "invalid ISO 9660 filename component".into(),
        ));
    }
    if name.contains('/') || name.contains('\0') {
        return Err(UsbError::Layout(format!(
            "filename `{name}` contains prohibited `/` or NUL character"
        )));
    }
    if name.len() > 255 {
        return Err(UsbError::Layout(format!(
            "filename `{name}` exceeds 255-byte POSIX filename limit ({})",
            name.len()
        )));
    }
    Ok(())
}

fn both_u16(v: u16) -> [u8; 4] {
    let mut out = [0u8; 4];
    out[0..2].copy_from_slice(&v.to_le_bytes());
    out[2..4].copy_from_slice(&v.to_be_bytes());
    out
}

fn both_u32(v: u32) -> [u8; 8] {
    let mut out = [0u8; 8];
    out[0..4].copy_from_slice(&v.to_le_bytes());
    out[4..8].copy_from_slice(&v.to_be_bytes());
    out
}

/// Streams an ISO 9660 Level 3 + Rock Ridge volume into `dev` starting at byte `offset`.
pub struct Iso9660Builder<W: Write + Seek> {
    dev: W,
    offset: u64,
    max_sectors: u64,
    max_extent_bytes: u64,
    label: [u8; 32],
    root: DirNode,
    next_sector: u64,
    stream_buf: Vec<u8>,
}

impl<W: Write + Seek> Iso9660Builder<W> {
    pub fn new(dev: W, offset: u64, max_volume_bytes: u64, label: &str) -> Result<Self, UsbError> {
        let max_sectors = (max_volume_bytes / ISO_SECTOR).min(u64::from(u32::MAX));
        if max_sectors < 32 {
            return Err(UsbError::Layout(format!(
                "a {max_volume_bytes}-byte partition is too small for ISO 9660"
            )));
        }
        let cleaned: Vec<u8> = label
            .trim()
            .bytes()
            .map(|b| {
                let u = b.to_ascii_uppercase();
                if u.is_ascii_uppercase() || u.is_ascii_digit() || u == b'_' || u == b' ' {
                    u
                } else {
                    b'_'
                }
            })
            .collect();
        let src = if cleaned.iter().all(|&b| b == b' ') {
            &b"GOFORLINUX"[..]
        } else {
            &cleaned[..]
        };
        let mut vol_id = [b' '; 32];
        for (i, &b) in src.iter().take(32).enumerate() {
            vol_id[i] = b;
        }

        Ok(Self {
            dev,
            offset,
            max_sectors,
            max_extent_bytes: ISO9660_MAX_EXTENT_BYTES,
            label: vol_id,
            root: DirNode::default(),
            next_sector: FIRST_DATA_SECTOR,
            stream_buf: vec![0u8; STREAM_BUF_BYTES],
        })
    }

    /// Override the maximum single-extent byte size (must be a multiple of `2048` in
    /// `2048..=ISO9660_MAX_EXTENT_BYTES`). Useful for fast unit testing of Level 3 multi-extents.
    pub fn with_max_extent_bytes(mut self, max_extent_bytes: u64) -> Result<Self, UsbError> {
        if !(ISO_SECTOR..=ISO9660_MAX_EXTENT_BYTES).contains(&max_extent_bytes)
            || !max_extent_bytes.is_multiple_of(ISO_SECTOR)
        {
            return Err(UsbError::Layout(format!(
                "max_extent_bytes ({max_extent_bytes}) must be a multiple of 2048 in 2048..={ISO9660_MAX_EXTENT_BYTES}"
            )));
        }
        self.max_extent_bytes = max_extent_bytes;
        Ok(self)
    }

    fn alloc_sectors(&mut self, count: u64) -> Result<u32, UsbError> {
        if self.next_sector + count > self.max_sectors
            || self.next_sector + count > u64::from(u32::MAX)
        {
            return Err(UsbError::Layout(
                "ISO 9660 volume is full (partition too small)".into(),
            ));
        }
        let start = self.next_sector as u32;
        self.next_sector += count;
        Ok(start)
    }

    fn dir_mut(&mut self, path: &str) -> Result<&mut DirNode, UsbError> {
        let mut cur = &mut self.root;
        for comp in path.split('/').filter(|c| !c.is_empty()) {
            validate_posix_component(comp)?;
            let entry = cur
                .children
                .entry(comp.to_string())
                .or_insert_with(|| Node::Dir(DirNode::default()));
            cur = match entry {
                Node::Dir(d) => d,
                Node::File { .. } => {
                    return Err(UsbError::Layout(format!(
                        "`{comp}` is a file, not a directory"
                    )));
                }
            };
        }
        Ok(cur)
    }

    /// Finalize directories, Continuation Area sectors, Path Tables, and Volume Descriptors.
    pub fn finish(mut self) -> Result<W, UsbError> {
        let root_tree = prepare_tree(std::mem::take(&mut self.root));

        // 1. Flatten directories in BFS order (required by ECMA-119 §9.4.4 Path Table ordering).
        let mut dirs: Vec<PlannedDir> = Vec::new();
        let mut next_ino = 1u32;
        let root_ino = next_ino;
        next_ino += 1;

        let mut queue: VecDeque<(usize, PreparedDir)> = VecDeque::new();
        dirs.push(PlannedDir {
            parent_idx: 0,
            iso_name: vec![0x00],
            ino: root_ino,
            nlink: 2,
            children: Vec::new(),
            records: Vec::new(),
            sector_count: 1,
            extent_sector: 0,
        });
        queue.push_back((0, root_tree));

        while let Some((dir_idx, prep)) = queue.pop_front() {
            let subdir_count = prep
                .children
                .iter()
                .filter(|c| matches!(c.kind, PreparedKind::Dir(_)))
                .count();
            dirs[dir_idx].nlink = 2 + subdir_count as u32;

            let mut planned_children = Vec::with_capacity(prep.children.len());
            for child in prep.children {
                match child.kind {
                    PreparedKind::Dir(sub) => {
                        let child_idx = dirs.len();
                        let child_ino = next_ino;
                        next_ino += 1;
                        dirs.push(PlannedDir {
                            parent_idx: dir_idx,
                            iso_name: child.iso_id.as_bytes().to_vec(),
                            ino: child_ino,
                            nlink: 2,
                            children: Vec::new(),
                            records: Vec::new(),
                            sector_count: 1,
                            extent_sector: 0,
                        });
                        queue.push_back((child_idx, sub));
                        planned_children.push(PlannedChild {
                            orig_name: child.orig_name,
                            iso_id: child.iso_id,
                            kind: PlannedChildKind::Dir { dir_idx: child_idx },
                        });
                    }
                    PreparedKind::File { extents } => {
                        let file_ino = next_ino;
                        next_ino += 1;
                        planned_children.push(PlannedChild {
                            orig_name: child.orig_name,
                            iso_id: child.iso_id,
                            kind: PlannedChildKind::File {
                                ino: file_ino,
                                extents,
                            },
                        });
                    }
                }
            }
            dirs[dir_idx].children = planned_children;
        }

        // 2. Pre-plan every directory record, packing any SUSP overflow into Continuation Area sectors,
        //    and compute exact 2048-byte sector counts for every directory.
        let mut ce_packer = CePacker::default();
        for dir_idx in 0..dirs.len() {
            let is_root = dir_idx == 0;
            let self_ino = dirs[dir_idx].ino;
            let self_nlink = dirs[dir_idx].nlink;
            let parent_idx = dirs[dir_idx].parent_idx;
            let parent_ino = dirs[parent_idx].ino;
            let parent_nlink = dirs[parent_idx].nlink;

            let mut recs = Vec::new();

            // `.` record (`\x00`)
            let mut dot_su = Vec::new();
            if is_root {
                dot_su.push(su_sp());
            }
            dot_su.push(su_px(MODE_DIR, self_nlink, self_ino));
            if is_root {
                dot_su.push(su_rrip_er());
            }
            recs.push(plan_record(
                b"\x00",
                FLAG_DIR,
                RecordTarget::Dir(dir_idx),
                &dot_su,
                &mut ce_packer,
            ));

            // `..` record (`\x01`)
            let dotdot_su = vec![su_px(MODE_DIR, parent_nlink, parent_ino)];
            recs.push(plan_record(
                b"\x01",
                FLAG_DIR,
                RecordTarget::Dir(parent_idx),
                &dotdot_su,
                &mut ce_packer,
            ));

            // Children (already sorted alphabetically by ISO 9660 identifier)
            let children = std::mem::take(&mut dirs[dir_idx].children);
            for child in &children {
                match &child.kind {
                    PlannedChildKind::Dir { dir_idx: cidx } => {
                        let c_ino = dirs[*cidx].ino;
                        let c_nlink = dirs[*cidx].nlink;
                        let mut su = vec![su_px(MODE_DIR, c_nlink, c_ino)];
                        append_nm_entries(&child.orig_name, &mut su);
                        recs.push(plan_record(
                            child.iso_id.as_bytes(),
                            FLAG_DIR,
                            RecordTarget::Dir(*cidx),
                            &su,
                            &mut ce_packer,
                        ));
                    }
                    PlannedChildKind::File { ino, extents } => {
                        let mut su = vec![su_px(MODE_FILE, 1, *ino)];
                        append_nm_entries(&child.orig_name, &mut su);
                        let count = extents.len();
                        for (i, &(sec, len)) in extents.iter().enumerate() {
                            let flags = if i + 1 < count { FLAG_NOT_FINAL } else { 0 };
                            recs.push(plan_record(
                                child.iso_id.as_bytes(),
                                flags,
                                RecordTarget::Fixed {
                                    sector: sec,
                                    data_len: len,
                                },
                                &su,
                                &mut ce_packer,
                            ));
                        }
                    }
                }
            }
            dirs[dir_idx].children = children;

            // Count 2048-byte sectors without allowing any record to cross a sector boundary.
            let mut in_sec = 0usize;
            let mut sec_count = 1u32;
            for r in &recs {
                if in_sec + r.record_len > ISO_SECTOR as usize {
                    sec_count += 1;
                    in_sec = 0;
                }
                in_sec += r.record_len;
            }
            dirs[dir_idx].sector_count = sec_count;
            dirs[dir_idx].records = recs;
        }

        // 3. Allocate contiguous sectors for every directory, then for Continuation Area sectors.
        for d in &mut dirs {
            d.extent_sector = self.alloc_sectors(u64::from(d.sector_count))?;
        }
        let ce_base_sector = if ce_packer.sectors.is_empty() {
            0
        } else {
            self.alloc_sectors(ce_packer.sectors.len() as u64)?
        };

        // 4. Write all directory extents sequentially.
        let dir_meta_snapshot: Vec<(u32, u32)> = dirs
            .iter()
            .map(|d| (d.extent_sector, d.sector_count * ISO_SECTOR as u32))
            .collect();

        for d in &dirs {
            let total_bytes = d.sector_count as usize * ISO_SECTOR as usize;
            let mut buf = vec![0u8; total_bytes];
            let mut sec_idx = 0usize;
            let mut in_sec = 0usize;
            for r in &d.records {
                if in_sec + r.record_len > ISO_SECTOR as usize {
                    sec_idx += 1;
                    in_sec = 0;
                }
                let (extent, data_len) = match r.target {
                    RecordTarget::Dir(idx) => dir_meta_snapshot[idx],
                    RecordTarget::Fixed { sector, data_len } => (sector, data_len),
                };
                let dst_start = sec_idx * ISO_SECTOR as usize + in_sec;
                encode_record(
                    &mut buf[dst_start..dst_start + r.record_len],
                    r,
                    extent,
                    data_len,
                    ce_base_sector,
                );
                in_sec += r.record_len;
            }
            let disk_off = self.offset + u64::from(d.extent_sector) * ISO_SECTOR;
            self.dev.seek(SeekFrom::Start(disk_off))?;
            self.dev.write_all(&buf)?;
        }

        // 5. Write Continuation Area (`CE`) sectors sequentially.
        if !ce_packer.sectors.is_empty() {
            let mut ce_buf = vec![0u8; ce_packer.sectors.len() * ISO_SECTOR as usize];
            for (i, sec) in ce_packer.sectors.iter().enumerate() {
                let start = i * ISO_SECTOR as usize;
                ce_buf[start..start + sec.len()].copy_from_slice(sec);
            }
            let disk_off = self.offset + u64::from(ce_base_sector) * ISO_SECTOR;
            self.dev.seek(SeekFrom::Start(disk_off))?;
            self.dev.write_all(&ce_buf)?;
        }

        // 6. Build and write L-Path Table (little-endian) and M-Path Table (big-endian).
        let (l_pt, m_pt) = build_path_tables(&dirs);
        let pt_byte_len = l_pt.len() as u32;
        let pt_sectors = (l_pt.len() as u64).div_ceil(ISO_SECTOR).max(1);
        let lpt_sector = self.alloc_sectors(pt_sectors)?;
        let mpt_sector = self.alloc_sectors(pt_sectors)?;

        let padded_pt_bytes = (pt_sectors * ISO_SECTOR) as usize;
        let mut l_padded = l_pt;
        l_padded.resize(padded_pt_bytes, 0);
        let mut m_padded = m_pt;
        m_padded.resize(padded_pt_bytes, 0);

        self.dev.seek(SeekFrom::Start(
            self.offset + u64::from(lpt_sector) * ISO_SECTOR,
        ))?;
        self.dev.write_all(&l_padded)?;
        self.dev.seek(SeekFrom::Start(
            self.offset + u64::from(mpt_sector) * ISO_SECTOR,
        ))?;
        self.dev.write_all(&m_padded)?;

        // 7. Write System Area (`0..16`, 32 KiB zeros) + Primary Volume Descriptor (`16`)
        //    + Volume Descriptor Set Terminator (`17`) as one aligned `36,864`-byte block (`9 * 4096`).
        let total_volume_sectors = self.next_sector as u32;
        let (root_extent, root_size) = dir_meta_snapshot[0];
        let pvd = build_pvd(
            &self.label,
            total_volume_sectors,
            pt_byte_len,
            lpt_sector,
            mpt_sector,
            root_extent,
            root_size,
        );
        let vdst = build_terminator();

        let mut header_area = vec![0u8; (FIRST_DATA_SECTOR * ISO_SECTOR) as usize];
        header_area[16 * 2048..17 * 2048].copy_from_slice(&pvd);
        header_area[17 * 2048..18 * 2048].copy_from_slice(&vdst);

        self.dev.seek(SeekFrom::Start(self.offset))?;
        self.dev.write_all(&header_area)?;
        self.dev.flush()?;
        Ok(self.dev)
    }
}

impl<W: Write + Seek> TargetFs for Iso9660Builder<W> {
    fn create_dir_all(&mut self, path: &str) -> Result<(), UsbError> {
        self.dir_mut(path).map(|_| ())
    }

    fn write_file(&mut self, path: &str, data: &mut dyn Read, len: u64) -> Result<(), UsbError> {
        let (dir_path, name) = path.rsplit_once('/').unwrap_or(("", path));
        validate_posix_component(name)?;
        if matches!(
            self.dir_mut(dir_path)?.children.get(name),
            Some(Node::Dir(_))
        ) {
            return Err(UsbError::Layout(format!(
                "`{path}` collides with an existing directory"
            )));
        }

        let extents = if len == 0 {
            vec![(0u32, 0u32)]
        } else {
            let sectors_needed = len.div_ceil(ISO_SECTOR);
            let first_sector = u64::from(self.alloc_sectors(sectors_needed)?);
            let disk_off = self.offset + first_sector * ISO_SECTOR;
            self.dev.seek(SeekFrom::Start(disk_off))?;

            let mut written = 0u64;
            while written < len {
                let want = ((len - written) as usize).min(self.stream_buf.len());
                let n = match data.read(&mut self.stream_buf[..want]) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(UsbError::Io(e)),
                };
                self.dev.write_all(&self.stream_buf[..n])?;
                written += n as u64;
            }
            if written != len {
                return Err(UsbError::Io(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!("{path}: wrote {written} of {len} bytes"),
                )));
            }
            let slack = (sectors_needed * ISO_SECTOR - len) as usize;
            if slack > 0 {
                let zeros = [0u8; ISO_SECTOR as usize];
                self.dev.write_all(&zeros[..slack])?;
            }

            let mut exts = Vec::new();
            let mut rem = len;
            let mut cur_sec = first_sector;
            while rem > 0 {
                let chunk = rem.min(self.max_extent_bytes);
                exts.push((cur_sec as u32, chunk as u32));
                cur_sec += chunk.div_ceil(ISO_SECTOR);
                rem -= chunk;
            }
            exts
        };

        self.dir_mut(dir_path)?
            .children
            .insert(name.to_string(), Node::File { extents });
        Ok(())
    }
}

struct PreparedDir {
    children: Vec<PreparedChild>,
}

struct PreparedChild {
    orig_name: String,
    iso_id: String,
    kind: PreparedKind,
}

enum PreparedKind {
    Dir(PreparedDir),
    File { extents: Vec<(u32, u32)> },
}

fn clean_dchars(s: &str) -> String {
    s.bytes()
        .map(|b| {
            let u = b.to_ascii_uppercase();
            if u.is_ascii_uppercase() || u.is_ascii_digit() {
                u as char
            } else {
                '_'
            }
        })
        .collect()
}

fn make_iso_dir_id(orig: &str, used: &HashSet<String>) -> String {
    let mut base = clean_dchars(orig.trim_matches('.'));
    if base.is_empty() {
        base.push('_');
    }
    let first: String = base.chars().take(8).collect();
    if !used.contains(&first) {
        return first;
    }
    for n in 1..1_000_000u32 {
        let suffix = n.to_string();
        let keep = 8usize.saturating_sub(suffix.len());
        let prefix: String = base.chars().take(keep).collect();
        let cand = format!("{prefix}{suffix}");
        if !used.contains(&cand) {
            return cand;
        }
    }
    unreachable!("directory cannot contain a million colliding names")
}

fn make_iso_file_id(orig: &str, used: &HashSet<String>) -> String {
    let trimmed = orig.trim_start_matches('.');
    let (raw_base, raw_ext) = match trimmed.rfind('.') {
        Some(i) if i > 0 => (&trimmed[..i], &trimmed[i + 1..]),
        _ => (trimmed, ""),
    };
    let mut base = clean_dchars(raw_base);
    if base.is_empty() {
        base.push('_');
    }
    let ext: String = clean_dchars(raw_ext).chars().take(3).collect();
    let first_base: String = base.chars().take(8).collect();
    let first = format!("{first_base}.{ext};1");
    if !used.contains(&first) {
        return first;
    }
    for n in 1..1_000_000u32 {
        let suffix = n.to_string();
        let keep = 8usize.saturating_sub(suffix.len());
        let prefix: String = base.chars().take(keep).collect();
        let cand = format!("{prefix}{suffix}.{ext};1");
        if !used.contains(&cand) {
            return cand;
        }
    }
    unreachable!("directory cannot contain a million colliding names")
}

fn prepare_tree(dir: DirNode) -> PreparedDir {
    let mut used = HashSet::with_capacity(dir.children.len());
    let mut children = Vec::with_capacity(dir.children.len());
    for (orig_name, node) in dir.children {
        match node {
            Node::Dir(sub) => {
                let iso_id = make_iso_dir_id(&orig_name, &used);
                used.insert(iso_id.clone());
                children.push(PreparedChild {
                    orig_name,
                    iso_id,
                    kind: PreparedKind::Dir(prepare_tree(sub)),
                });
            }
            Node::File { extents } => {
                let iso_id = make_iso_file_id(&orig_name, &used);
                used.insert(iso_id.clone());
                children.push(PreparedChild {
                    orig_name,
                    iso_id,
                    kind: PreparedKind::File { extents },
                });
            }
        }
    }
    // ECMA-119 §9.3 alphabetical sort by ISO 9660 identifier.
    children.sort_by(|a, b| a.iso_id.as_bytes().cmp(b.iso_id.as_bytes()));
    PreparedDir { children }
}

struct PlannedDir {
    parent_idx: usize,
    iso_name: Vec<u8>,
    ino: u32,
    nlink: u32,
    children: Vec<PlannedChild>,
    records: Vec<PlannedRecord>,
    sector_count: u32,
    extent_sector: u32,
}

struct PlannedChild {
    orig_name: String,
    iso_id: String,
    kind: PlannedChildKind,
}

enum PlannedChildKind {
    Dir { dir_idx: usize },
    File { ino: u32, extents: Vec<(u32, u32)> },
}

#[derive(Clone, Copy)]
enum RecordTarget {
    Dir(usize),
    Fixed { sector: u32, data_len: u32 },
}

struct PlannedRecord {
    name: Vec<u8>,
    flags: u8,
    target: RecordTarget,
    inline_su: Vec<u8>,
    ce_ref: Option<(u32, u32, u32)>,
    record_len: usize,
}

#[derive(Default)]
struct CePacker {
    sectors: Vec<Vec<u8>>,
}

impl CePacker {
    fn alloc(&mut self, data: &[u8]) -> (u32, u32, u32) {
        assert!(data.len() <= ISO_SECTOR as usize);
        let current_len = self.sectors.len();
        if let Some(last) = self.sectors.last_mut()
            && last.len() + data.len() <= ISO_SECTOR as usize
        {
            let rel_sec = (current_len - 1) as u32;
            let off = last.len() as u32;
            last.extend_from_slice(data);
            return (rel_sec, off, data.len() as u32);
        }
        let rel_sec = current_len as u32;
        let mut sec = Vec::with_capacity(ISO_SECTOR as usize);
        sec.extend_from_slice(data);
        self.sectors.push(sec);
        (rel_sec, 0, data.len() as u32)
    }
}

fn su_sp() -> Vec<u8> {
    vec![b'S', b'P', 7, 1, 0xBE, 0xEF, 0x00]
}

fn su_px(mode: u32, nlink: u32, ino: u32) -> Vec<u8> {
    let mut b = Vec::with_capacity(44);
    b.extend_from_slice(b"PX");
    b.push(44);
    b.push(1);
    b.extend_from_slice(&both_u32(mode));
    b.extend_from_slice(&both_u32(nlink));
    b.extend_from_slice(&both_u32(0)); // uid
    b.extend_from_slice(&both_u32(0)); // gid
    b.extend_from_slice(&both_u32(ino));
    b
}

fn su_rrip_er() -> Vec<u8> {
    let id = RRIP_ID.as_bytes();
    let desc = RRIP_DESC.as_bytes();
    let src = RRIP_SRC.as_bytes();
    let len = 8 + id.len() + desc.len() + src.len();
    let mut b = Vec::with_capacity(len);
    b.extend_from_slice(b"ER");
    b.push(len as u8);
    b.push(1);
    b.push(id.len() as u8);
    b.push(desc.len() as u8);
    b.push(src.len() as u8);
    b.push(1);
    b.extend_from_slice(id);
    b.extend_from_slice(desc);
    b.extend_from_slice(src);
    b
}

fn append_nm_entries(name: &str, out: &mut Vec<Vec<u8>>) {
    let bytes = name.as_bytes();
    let chunks: Vec<&[u8]> = bytes.chunks(MAX_NM_CHUNK_BYTES).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        let flags = if i + 1 < chunks.len() { 0x01u8 } else { 0x00u8 };
        let len = (5 + chunk.len()) as u8;
        let mut entry = Vec::with_capacity(len as usize);
        entry.extend_from_slice(b"NM");
        entry.push(len);
        entry.push(1);
        entry.push(flags);
        entry.extend_from_slice(chunk);
        out.push(entry);
    }
}

fn plan_record(
    name: &[u8],
    flags: u8,
    target: RecordTarget,
    su_entries: &[Vec<u8>],
    ce_packer: &mut CePacker,
) -> PlannedRecord {
    let su_start = (33 + name.len() + 1) & !1;
    let max_inline = MAX_DIR_RECORD_LEN - su_start;
    let total_su: usize = su_entries.iter().map(Vec::len).sum();

    let (inline_su, ce_ref) = if total_su <= max_inline {
        let mut inline = Vec::with_capacity(total_su);
        for e in su_entries {
            inline.extend_from_slice(e);
        }
        (inline, None)
    } else {
        let budget = max_inline - CE_ENTRY_LEN;
        let mut acc = 0usize;
        let mut split_at = 0usize;
        for (i, e) in su_entries.iter().enumerate() {
            if acc + e.len() > budget {
                break;
            }
            acc += e.len();
            split_at = i + 1;
        }
        let mut inline = Vec::with_capacity(acc);
        for e in &su_entries[..split_at] {
            inline.extend_from_slice(e);
        }
        let mut overflow = Vec::with_capacity(total_su - acc);
        for e in &su_entries[split_at..] {
            overflow.extend_from_slice(e);
        }
        let ce = ce_packer.alloc(&overflow);
        (inline, Some(ce))
    };

    let su_total_inline = inline_su.len() + if ce_ref.is_some() { CE_ENTRY_LEN } else { 0 };
    let record_len = (su_start + su_total_inline + 1) & !1;
    debug_assert!(record_len <= MAX_DIR_RECORD_LEN);

    PlannedRecord {
        name: name.to_vec(),
        flags,
        target,
        inline_su,
        ce_ref,
        record_len,
    }
}

fn encode_record(
    dst: &mut [u8],
    rec: &PlannedRecord,
    extent: u32,
    data_len: u32,
    ce_base_sector: u32,
) {
    dst.fill(0);
    dst[0] = rec.record_len as u8;
    dst[1] = 0; // extended attribute record length
    dst[2..10].copy_from_slice(&both_u32(extent));
    dst[10..18].copy_from_slice(&both_u32(data_len));
    dst[18..25].copy_from_slice(&DIR_DATETIME_2026);
    dst[25] = rec.flags;
    dst[26] = 0; // file unit size
    dst[27] = 0; // interleave gap size
    dst[28..32].copy_from_slice(&both_u16(1)); // volume sequence number
    dst[32] = rec.name.len() as u8;
    dst[33..33 + rec.name.len()].copy_from_slice(&rec.name);

    let su_start = (33 + rec.name.len() + 1) & !1;
    let su_mid = su_start + rec.inline_su.len();
    dst[su_start..su_mid].copy_from_slice(&rec.inline_su);
    if let Some((rel_sec, ce_off, ce_len)) = rec.ce_ref {
        let ce_dst = &mut dst[su_mid..su_mid + CE_ENTRY_LEN];
        ce_dst[0..2].copy_from_slice(b"CE");
        ce_dst[2] = CE_ENTRY_LEN as u8;
        ce_dst[3] = 1;
        ce_dst[4..12].copy_from_slice(&both_u32(ce_base_sector + rel_sec));
        ce_dst[12..20].copy_from_slice(&both_u32(ce_off));
        ce_dst[20..28].copy_from_slice(&both_u32(ce_len));
    }
}

fn build_path_tables(dirs: &[PlannedDir]) -> (Vec<u8>, Vec<u8>) {
    let mut l_pt = Vec::with_capacity(dirs.len() * 16);
    let mut m_pt = Vec::with_capacity(dirs.len() * 16);

    for (idx, d) in dirs.iter().enumerate() {
        // ECMA-119 path table parent numbers are 1-based u16.
        let parent_num_usize = if idx == 0 { 1 } else { d.parent_idx + 1 };
        if parent_num_usize > usize::from(u16::MAX) {
            continue;
        }
        let parent_num = parent_num_usize as u16;
        let len_di = d.iso_name.len() as u8;

        // L-Path Table (little-endian)
        l_pt.push(len_di);
        l_pt.push(0);
        l_pt.extend_from_slice(&d.extent_sector.to_le_bytes());
        l_pt.extend_from_slice(&parent_num.to_le_bytes());
        l_pt.extend_from_slice(&d.iso_name);
        if len_di % 2 == 1 {
            l_pt.push(0);
        }

        // M-Path Table (big-endian)
        m_pt.push(len_di);
        m_pt.push(0);
        m_pt.extend_from_slice(&d.extent_sector.to_be_bytes());
        m_pt.extend_from_slice(&parent_num.to_be_bytes());
        m_pt.extend_from_slice(&d.iso_name);
        if len_di % 2 == 1 {
            m_pt.push(0);
        }
    }

    (l_pt, m_pt)
}

fn pad_ascii<const N: usize>(s: &str) -> [u8; N] {
    let mut out = [b' '; N];
    let bytes = s.as_bytes();
    let n = bytes.len().min(N);
    out[..n].copy_from_slice(&bytes[..n]);
    out
}

fn build_pvd(
    volume_label: &[u8; 32],
    volume_space_sectors: u32,
    path_table_bytes: u32,
    lpt_sector: u32,
    mpt_sector: u32,
    root_extent: u32,
    root_size: u32,
) -> [u8; 2048] {
    let mut vd = [0u8; 2048];
    vd[0] = 1; // Primary Volume Descriptor
    vd[1..6].copy_from_slice(b"CD001");
    vd[6] = 1; // Version 1
    vd[8..40].copy_from_slice(&pad_ascii::<32>("LINUX"));
    vd[40..72].copy_from_slice(volume_label);
    vd[80..88].copy_from_slice(&both_u32(volume_space_sectors));
    vd[120..124].copy_from_slice(&both_u16(1)); // Volume Set Size = 1
    vd[124..128].copy_from_slice(&both_u16(1)); // Volume Sequence Number = 1
    vd[128..132].copy_from_slice(&both_u16(2048)); // Logical Block Size = 2048
    vd[132..140].copy_from_slice(&both_u32(path_table_bytes));
    vd[140..144].copy_from_slice(&lpt_sector.to_le_bytes());
    vd[148..152].copy_from_slice(&mpt_sector.to_be_bytes());

    // 34-byte Root Directory Record at offset 156..190.
    let root = &mut vd[156..190];
    root[0] = 34;
    root[1] = 0;
    root[2..10].copy_from_slice(&both_u32(root_extent));
    root[10..18].copy_from_slice(&both_u32(root_size));
    root[18..25].copy_from_slice(&DIR_DATETIME_2026);
    root[25] = FLAG_DIR;
    root[26] = 0;
    root[27] = 0;
    root[28..32].copy_from_slice(&both_u16(1));
    root[32] = 1;
    root[33] = 0x00;

    vd[190..318].copy_from_slice(&[b' '; 128]); // Volume Set Identifier
    vd[318..446].copy_from_slice(&pad_ascii::<128>("GOFORLINUX")); // Publisher
    vd[446..574].copy_from_slice(&pad_ascii::<128>("GOFORLINUX")); // Data Preparer
    vd[574..702].copy_from_slice(&pad_ascii::<128>("GOFORLINUX")); // Application
    vd[702..739].copy_from_slice(&[b' '; 37]); // Copyright File
    vd[739..776].copy_from_slice(&[b' '; 37]); // Abstract File
    vd[776..813].copy_from_slice(&[b' '; 37]); // Bibliographic File
    vd[813..830].copy_from_slice(DEC_DATETIME_2026);
    vd[830..847].copy_from_slice(DEC_DATETIME_2026);
    vd[847..864].copy_from_slice(DEC_DATETIME_ZERO);
    vd[864..881].copy_from_slice(DEC_DATETIME_ZERO);
    vd[881] = 1; // File Structure Version 1
    vd
}

fn build_terminator() -> [u8; 2048] {
    let mut vd = [0u8; 2048];
    vd[0] = 255;
    vd[1..6].copy_from_slice(b"CD001");
    vd[6] = 1;
    vd
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iso::{IsoFileReader, analyze, read_iso_file, read_volume_label};

    #[test]
    fn roundtrips_rock_ridge_long_names_empty_files_and_level3_multi_extents() {
        let tmp = tempfile::tempdir().unwrap();
        let iso_path = tmp.path().join("level3-rrip.iso");
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&iso_path)
            .unwrap();

        let name_120 = format!(
            "linux-modules-{}-amd64.deb",
            "extra_segment_with_mixed_Case-".repeat(4)
        );
        assert!(name_120.len() >= 120);
        // Also exercise > 200-byte POSIX filename requiring NM CONTINUE + CE spill!
        let name_230 = format!("very-long-rock-ridge-{}.squashfs", "aB9_-".repeat(40));
        assert!(name_230.len() >= 225 && name_230.len() <= 255);

        let multi_extent_payload: Vec<u8> = (0..180_321usize)
            .map(|i| ((i.wrapping_mul(73)).wrapping_add(19) ^ (i >> 8)) as u8)
            .collect();

        let mut builder = Iso9660Builder::new(file, 0, 8 * 1024 * 1024, "GOFORLINUX")
            .unwrap()
            // Split files into 64 KiB extents so 180,321 bytes spans 3 Level 3 extents!
            .with_max_extent_bytes(64 * 1024)
            .unwrap();

        builder.create_dir_all("EFI/BOOT").unwrap();
        builder.create_dir_all("gfl/seed").unwrap();
        builder.create_dir_all("empty-dir").unwrap();

        builder
            .write_file("EFI/BOOT/BOOTX64.EFI", &mut &b"MZ-signed-shim"[..], 14)
            .unwrap();
        builder
            .write_file(
                "gfl/seed/user-data",
                &mut &b"#cloud-config\nautoinstall:\n  version: 1\n"[..],
                40,
            )
            .unwrap();
        builder
            .write_file("gfl/seed/meta-data", &mut &b""[..], 0)
            .unwrap();
        builder
            .write_file(".disk/info", &mut &b"Ubuntu 26.04.1 LTS"[..], 18)
            .unwrap();
        builder
            .write_file(
                &format!("pool/main/{name_120}"),
                &mut &b"deb-120-payload"[..],
                15,
            )
            .unwrap();
        builder
            .write_file(
                &format!("pool/main/{name_230}"),
                &mut &b"ce-overflow-230-payload"[..],
                23,
            )
            .unwrap();
        builder
            .write_file(
                "casper/filesystem.squashfs",
                &mut multi_extent_payload.as_slice(),
                multi_extent_payload.len() as u64,
            )
            .unwrap();

        // Large directory spanning multiple 2048-byte directory sectors with 8.3 collisions.
        for i in 0..80 {
            let p = format!("many/package-same-prefix-{i:03}.deb");
            let body = format!("pkg-{i}");
            builder
                .write_file(&p, &mut body.as_bytes(), body.len() as u64)
                .unwrap();
        }

        let f = builder.finish().unwrap();
        f.sync_all().unwrap();

        assert_eq!(read_volume_label(&iso_path).unwrap(), "GOFORLINUX");
        let (analysis, entries) = analyze(&iso_path).unwrap();
        assert!(analysis.has_uefi_x64_loader);
        assert_eq!(
            read_iso_file(&iso_path, &entries, "EFI/BOOT/BOOTX64.EFI")
                .unwrap()
                .unwrap(),
            b"MZ-signed-shim"
        );
        assert_eq!(
            read_iso_file(&iso_path, &entries, "gfl/seed/user-data")
                .unwrap()
                .unwrap(),
            b"#cloud-config\nautoinstall:\n  version: 1\n"
        );
        assert_eq!(
            read_iso_file(&iso_path, &entries, "gfl/seed/meta-data")
                .unwrap()
                .unwrap(),
            b""
        );
        assert_eq!(
            read_iso_file(&iso_path, &entries, ".disk/info")
                .unwrap()
                .unwrap(),
            b"Ubuntu 26.04.1 LTS"
        );
        assert_eq!(
            read_iso_file(&iso_path, &entries, &format!("pool/main/{name_120}"))
                .unwrap()
                .unwrap(),
            b"deb-120-payload"
        );
        assert_eq!(
            read_iso_file(&iso_path, &entries, &format!("pool/main/{name_230}"))
                .unwrap()
                .unwrap(),
            b"ce-overflow-230-payload"
        );
        assert!(entries.iter().any(|e| e.is_dir && e.path == "empty-dir"));

        for i in [0, 37, 79] {
            let p = format!("many/package-same-prefix-{i:03}.deb");
            assert_eq!(
                read_iso_file(&iso_path, &entries, &p).unwrap().unwrap(),
                format!("pkg-{i}").as_bytes()
            );
        }

        // Verify multi-extent Level 3 entry has 3 extents and streams back byte-for-byte!
        let squash_entry = entries
            .iter()
            .find(|e| e.path == "casper/filesystem.squashfs")
            .expect("multi-extent squashfs entry");
        assert_eq!(squash_entry.size, multi_extent_payload.len() as u64);
        assert_eq!(
            squash_entry.extents.len(),
            3,
            "180,321B at 64KiB max extent must split into 3 Level 3 extents"
        );
        assert_eq!(squash_entry.extents[0].1, 64 * 1024);
        assert_eq!(squash_entry.extents[1].1, 64 * 1024);
        assert_eq!(squash_entry.extents[2].1, 180_321 - 128 * 1024);

        let mut streamed_back = Vec::new();
        IsoFileReader::open(&iso_path, squash_entry)
            .unwrap()
            .read_to_end(&mut streamed_back)
            .unwrap();
        assert_eq!(streamed_back, multi_extent_payload);

        // Verify Path Table hierarchy parsed cleanly in hadris-iso.
        let parsed = hadris_iso::read::IsoImage::open(std::fs::File::open(&iso_path).unwrap())
            .expect("hadris_iso open");
        assert!(parsed.supports_rrip());
        assert!(parsed.path_table_entries().len() >= 8);
    }

    #[test]
    fn rejects_invalid_extent_thresholds_overlong_names_and_full_volumes() {
        let cur = io::Cursor::new(vec![0u8; 128 * 1024]);
        assert!(
            Iso9660Builder::new(cur.clone(), 0, 128 * 1024, "GFL")
                .unwrap()
                .with_max_extent_bytes(3000)
                .is_err(),
            "non-2048-multiple max_extent_bytes must fail"
        );
        let mut b = Iso9660Builder::new(cur, 0, 128 * 1024, "GFL").unwrap();
        assert!(
            b.write_file(&"x".repeat(256), &mut &b"a"[..], 1).is_err(),
            ">255-byte component must fail"
        );
        let too_big = vec![0u8; 200 * 1024];
        assert!(
            b.write_file("big.bin", &mut too_big.as_slice(), too_big.len() as u64)
                .is_err(),
            "overflowing partition capacity must fail cleanly"
        );
    }
}
