//! Read-only access to official ISO images (ISO 9660 + Rock Ridge / Joliet).

use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use hadris_iso::read::{IsoImage, RootDir};

use crate::UsbError;

/// FAT32 cannot store files of 4 GiB or more.
pub const FAT32_MAX_FILE: u64 = 4 * 1024 * 1024 * 1024 - 1;
const SECTOR: u64 = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsoEntry {
    /// Path relative to the ISO root, forward slashes (e.g. `EFI/BOOT/BOOTX64.EFI`).
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// `(byte offset, length)` pairs inside the ISO file.
    pub extents: Vec<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsoAnalysis {
    pub volume_label: String,
    pub file_count: usize,
    pub dir_count: usize,
    pub total_file_bytes: u64,
    pub largest_file: Option<(String, u64)>,
    /// Files that do not fit on FAT32 (would require the dual-partition layout).
    pub oversized_files: Vec<String>,
    /// Removable-media UEFI loader present (`EFI/BOOT/BOOTX64.EFI`, any case).
    pub has_uefi_x64_loader: bool,
    /// Whether ECMA-167 / UDF descriptors (`NSR02` / `NSR03`) were detected.
    pub has_udf_descriptors: bool,
    pub symlinks_skipped: usize,
}

/// Scan the ISO 9660 Volume Descriptor Set (sectors 16..64) for the Primary Volume
/// Descriptor (`type == 1`, magic `CD001`) and return its volume identifier (bytes 40..72).
pub fn read_volume_label(iso: &Path) -> Result<String, UsbError> {
    let mut f = File::open(iso)?;
    let mut vd = [0u8; 2048];
    for s in 16..64u64 {
        if f.seek(SeekFrom::Start(s * SECTOR)).is_err() || f.read_exact(&mut vd).is_err() {
            break;
        }
        if &vd[1..6] != b"CD001" {
            continue;
        }
        if vd[0] == 1 {
            return Ok(String::from_utf8_lossy(&vd[40..72])
                .trim_end_matches([' ', '\0'])
                .to_string());
        }
        if vd[0] == 255 {
            break; // Volume Descriptor Set Terminator
        }
    }
    Err(UsbError::NotAnIso(
        "missing ISO 9660 primary volume descriptor".into(),
    ))
}

/// Detect ECMA-167 / UDF volume recognition descriptors (`NSR02` / `NSR03`) in sectors 16..64.
fn detect_udf_descriptors(iso: &Path) -> bool {
    let Ok(mut f) = File::open(iso) else {
        return false;
    };
    let mut sec = [0u8; 2048];
    for s in 16..64u64 {
        if f.seek(SeekFrom::Start(s * SECTOR)).is_err() || f.read_exact(&mut sec).is_err() {
            break;
        }
        if &sec[1..6] == b"NSR02" || &sec[1..6] == b"NSR03" {
            return true;
        }
        if &sec[1..6] == b"TEA01" {
            break;
        }
    }
    false
}

/// Prefer the Rock Ridge tree (full POSIX names; Joliet truncates names > 64 chars).
fn pick_root<R: hadris_io::Read + hadris_io::Seek>(image: &IsoImage<R>) -> RootDir {
    image
        .root_dirs()
        .iter()
        .copied()
        .find(|r| r.entry_type().supports_rrip())
        .unwrap_or_else(|| image.root_dir())
}

/// Normalize an ISO 9660 / Joliet / Rock Ridge entry name.
///
/// ISO 9660 `;1` version numbers and trailing `.` padding only exist on non-Rock-Ridge
/// identifiers; when `has_rr_name` is true, `raw` is already the exact POSIX filename.
fn clean_name(raw: &str, joliet_bytes: Option<&[u8]>, has_rr_name: bool) -> String {
    if has_rr_name {
        return raw.to_string();
    }
    let mut name = match joliet_bytes {
        Some(b) if b.len() % 2 == 0 => {
            let units: Vec<u16> = b
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => raw.to_string(),
    };
    if let Some((base, ver)) = name.rsplit_once(';')
        && !ver.is_empty()
        && ver.chars().all(|c| c.is_ascii_digit())
    {
        name = base.to_string();
    }
    if name.ends_with('.') && !name.starts_with('.') {
        name.pop();
    }
    name
}

/// Walk the whole tree (directories first, then their children). Symlinks are skipped
/// (FAT32 has none; Ubuntu ISOs contain a `ubuntu -> .` loop).
pub fn walk_iso(iso: &Path) -> Result<(Vec<IsoEntry>, usize), UsbError> {
    let image = IsoImage::open(BufReader::new(File::open(iso)?))
        .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;
    let root = pick_root(&image);
    let joliet = !root.entry_type().supports_rrip()
        && matches!(
            root.entry_type(),
            hadris_iso::file::EntryType::Joliet { .. }
        );

    const MAX_ISO_DEPTH: usize = 64;
    let mut out = Vec::new();
    let mut symlinks = 0usize;
    let mut visited: HashSet<usize> = HashSet::new();
    let mut stack: Vec<(String, usize, hadris_iso::directory::DirectoryRef)> =
        vec![(String::new(), 0, root.dir_ref())];

    while let Some((prefix, depth, dref)) = stack.pop() {
        if depth > MAX_ISO_DEPTH {
            return Err(UsbError::UnsafePath(format!(
                "ISO directory nesting exceeds {MAX_ISO_DEPTH} levels"
            )));
        }
        if !visited.insert(dref.extent.0) {
            continue;
        }
        let dir = image.open_dir(dref);
        for entry in dir.entries() {
            let entry = entry.map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;
            if entry.is_special() {
                continue;
            }
            if let Some(rr) = &entry.rrip {
                if rr.symlink_target.is_some() {
                    symlinks += 1;
                    continue;
                }
                if rr.is_relocated {
                    continue; // RE placeholder; the real directory is reached via CL.
                }
            }
            let has_rr_name = entry
                .rrip
                .as_ref()
                .and_then(|r| r.alternate_name.as_ref())
                .is_some();
            let name = clean_name(
                &entry.display_name(),
                (joliet && !has_rr_name).then(|| entry.name()),
                has_rr_name,
            );
            if name.is_empty() || name == "." || name == ".." || name.contains('/') {
                continue;
            }
            let path = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if entry.is_directory() {
                let child = entry
                    .as_dir_ref(&image)
                    .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;
                out.push(IsoEntry {
                    path: path.clone(),
                    is_dir: true,
                    size: 0,
                    extents: vec![],
                });
                stack.push((path, depth + 1, child));
            } else {
                let extents: Vec<(u64, u64)> = entry
                    .extents()
                    .map(|e| (e.sector.0 as u64 * SECTOR, u64::from(e.length)))
                    .collect();
                out.push(IsoEntry {
                    path,
                    is_dir: false,
                    size: entry.total_size(),
                    extents,
                });
            }
        }
    }
    Ok((out, symlinks))
}

pub fn analyze(iso: &Path) -> Result<(IsoAnalysis, Vec<IsoEntry>), UsbError> {
    let label = read_volume_label(iso)?;
    let has_udf_descriptors = detect_udf_descriptors(iso);
    let (entries, symlinks) = walk_iso(iso)?;
    let mut a = IsoAnalysis {
        volume_label: label,
        file_count: 0,
        dir_count: 0,
        total_file_bytes: 0,
        largest_file: None,
        oversized_files: vec![],
        has_uefi_x64_loader: false,
        has_udf_descriptors,
        symlinks_skipped: symlinks,
    };
    for e in &entries {
        if e.is_dir {
            a.dir_count += 1;
            continue;
        }
        a.file_count += 1;
        a.total_file_bytes = a.total_file_bytes.checked_add(e.size).ok_or_else(|| {
            UsbError::Layout("ISO total file byte size overflow (crafted multi-extent ISO)".into())
        })?;
        if a.largest_file.as_ref().is_none_or(|(_, s)| e.size > *s) {
            a.largest_file = Some((e.path.clone(), e.size));
        }
        if e.size > FAT32_MAX_FILE {
            a.oversized_files.push(e.path.clone());
        }
        if e.path.eq_ignore_ascii_case("EFI/BOOT/BOOTX64.EFI") {
            a.has_uefi_x64_loader = true;
        }
    }
    Ok((a, entries))
}

/// Streaming reader over one file's extents inside the ISO.
pub struct IsoFileReader {
    file: File,
    extents: Vec<(u64, u64)>,
    idx: usize,
    pos_in_extent: u64,
    need_seek: bool,
}

impl IsoFileReader {
    pub fn open(iso: &Path, entry: &IsoEntry) -> Result<Self, UsbError> {
        Ok(Self {
            file: File::open(iso)?,
            extents: entry.extents.clone(),
            idx: 0,
            pos_in_extent: 0,
            need_seek: true,
        })
    }
}

impl Read for IsoFileReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.idx < self.extents.len() {
            let (off, len) = self.extents[self.idx];
            if self.pos_in_extent >= len {
                self.idx += 1;
                self.pos_in_extent = 0;
                self.need_seek = true;
                continue;
            }
            if self.need_seek {
                self.file.seek(SeekFrom::Start(off + self.pos_in_extent))?;
                self.need_seek = false;
            }
            let want = buf.len().min((len - self.pos_in_extent) as usize);
            let n = self.file.read(&mut buf[..want])?;
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "ISO truncated",
                ));
            }
            self.pos_in_extent += n as u64;
            return Ok(n);
        }
        Ok(0)
    }
}

/// Read a whole (small) file from the ISO by path, case-insensitively.
pub fn read_iso_file(
    iso: &Path,
    entries: &[IsoEntry],
    path: &str,
) -> Result<Option<Vec<u8>>, UsbError> {
    let Some(e) = entries
        .iter()
        .find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(path))
    else {
        return Ok(None);
    };
    if e.size > 16 * 1024 * 1024 {
        return Err(UsbError::Layout(format!("{path} is unexpectedly large")));
    }
    let mut buf = Vec::with_capacity(e.size as usize);
    IsoFileReader::open(iso, e)?.read_to_end(&mut buf)?;
    Ok(Some(buf))
}
