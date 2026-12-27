//! Pure-Rust Linux-kernel-mountable SquashFS v4.0 vault packer (`backhand`, zero C deps).
//!
//! Produces uncompressed-data SquashFS v4.0 images (`apt-local.sqfs`, `flatpak-repo.sqfs`) for
//! `P3 (GFL_VAULT)` so thousands of tiny OSTree/APT files collapse into 1–2 contiguous files
//! mounted read-only via `mount -t squashfs -o ro,loop` on the target Linux system.
//!
//! **Safety & Compatibility Notes**:
//! - Linux `fs/squashfs/super.c` requires a recognized compressor ID (`1 = GZIP` .. `6 = ZSTD`)
//!   in the SuperBlock. We configure `Compressor::Gzip` with `compression_level: 0` (zlib stored
//!   blocks, always 11 bytes longer than input) and `set_emit_compression_options(false)`:
//!   `backhand`'s `DataWriter` sees `cb.len() > chunk.len()` on every data block and fragment,
//!   storing every payload block raw uncompressed (`1 << 24` flag) inside a 100% standard GZIP
//!   SquashFS 4.0 image mountable by every mainline Linux kernel.
//! - `set_no_duplicate_files(false)` is REQUIRED on `backhand 0.25.1` because its `dup_cache`
//!   hashes only the first 128 KiB block, which would silently corrupt distinct `>= 128 KiB`
//!   files sharing a 128 KiB prefix.
//! - [`LazyFileReader`] opens each source file only while `backhand` streams it and closes it
//!   immediately at EOF / `Drop`, capping open file descriptors to 1 even for 5,000+ OSTree files.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use backhand::compression::{CompressionOptions, Compressor, Gzip};
use backhand::kind::{self, Kind};
use backhand::{DEFAULT_BLOCK_SIZE, FilesystemCompressor, FilesystemWriter, NodeHeader};

use crate::DownloadError;

const MAX_WALK_DEPTH: usize = 32;
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// On-demand file reader that keeps at most one OS file descriptor open while `backhand`
/// serializes thousands of OSTree/APT objects into SquashFS.
struct LazyFileReader {
    path: PathBuf,
    file: Option<File>,
    eof: bool,
}

impl LazyFileReader {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            file: None,
            eof: false,
        }
    }
}

impl Read for LazyFileReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.eof {
            return Ok(0);
        }
        let file = match self.file.as_mut() {
            Some(f) => f,
            None => {
                let opened = File::open(&self.path)?;
                self.file.insert(opened)
            }
        };
        let n = file.read(buf)?;
        if n == 0 {
            self.eof = true;
            self.file = None;
        }
        Ok(n)
    }
}

fn walk_sorted(
    base: &Path,
    dir: &Path,
    depth: usize,
    dirs: &mut Vec<String>,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<(), DownloadError> {
    if depth > MAX_WALK_DEPTH {
        return Err(DownloadError::Checksum(format!(
            "SquashFS source directory nesting exceeds {MAX_WALK_DEPTH} levels"
        )));
    }
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(base)
            .map_err(|_| DownloadError::Checksum("SquashFS walk escaped source root".into()))?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if ft.is_dir() {
            dirs.push(rel);
            walk_sorted(base, &path, depth + 1, dirs, files)?;
        } else if ft.is_file() {
            files.push((rel, path));
        }
    }
    Ok(())
}

/// Pack `src_dir` into a deterministic, uncompressed-data, Linux-kernel-mountable SquashFS v4.0
/// image at `out_sqfs` (written atomically via a sibling temp file), returning the final image
/// size in bytes.
pub fn pack_directory_to_squashfs(src_dir: &Path, out_sqfs: &Path) -> Result<u64, DownloadError> {
    let meta = fs::symlink_metadata(src_dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(DownloadError::Checksum(format!(
            "SquashFS source `{}` is not a real directory",
            src_dir.display()
        )));
    }

    let mut dirs = Vec::new();
    let mut files = Vec::new();
    walk_sorted(src_dir, src_dir, 0, &mut dirs, &mut files)?;

    let mut writer = FilesystemWriter::default();
    writer.set_time(0);
    writer.set_block_size(DEFAULT_BLOCK_SIZE);
    writer.set_only_root_id();
    writer.set_root_mode(0o755);
    // CRITICAL: disable backhand 0.25.1 first-128KiB-only deduplication to prevent silent corruption.
    writer.set_no_duplicate_files(false);
    writer.set_kind(
        Kind::from_const(kind::LE_V4_0)
            .map_err(|e| DownloadError::Checksum(format!("SquashFS kind init: {e}")))?,
    );
    let comp = FilesystemCompressor::new(
        Compressor::Gzip,
        Some(CompressionOptions::Gzip(Gzip {
            compression_level: 0,
            window_size: 15,
            strategies: 0,
        })),
    )
    .map_err(|e| DownloadError::Checksum(format!("SquashFS compressor init: {e}")))?;
    writer.set_compressor(comp);
    writer.set_emit_compression_options(false);

    let dir_hdr = NodeHeader {
        permissions: 0o755,
        uid: 0,
        gid: 0,
        mtime: 0,
    };
    let file_hdr = NodeHeader {
        permissions: 0o644,
        uid: 0,
        gid: 0,
        mtime: 0,
    };

    for d in &dirs {
        writer
            .push_dir(d, dir_hdr)
            .map_err(|e| DownloadError::Checksum(format!("SquashFS push_dir `{d}`: {e}")))?;
    }
    for (rel, full) in files {
        writer
            .push_file(LazyFileReader::new(full), rel.as_str(), file_hdr)
            .map_err(|e| DownloadError::Checksum(format!("SquashFS push_file `{rel}`: {e}")))?;
    }

    let parent = out_sqfs
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = out_sqfs
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("vault.sqfs");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    let write_res = (|| -> Result<u64, DownloadError> {
        let out_file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        let mut buffered = BufWriter::new(out_file);
        let (_sb, written) = writer
            .write(&mut buffered)
            .map_err(|e| DownloadError::Checksum(format!("write SquashFS image: {e}")))?;
        buffered.flush()?;
        let inner = buffered
            .into_inner()
            .map_err(|e| DownloadError::Checksum(format!("flush SquashFS writer: {e}")))?;
        inner.sync_all()?;
        Ok(written)
    })();

    let written = match write_res {
        Ok(w) => w,
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }
    };

    if out_sqfs.exists() {
        let _ = fs::remove_file(out_sqfs);
    }
    if let Err(e) = fs::rename(&tmp_path, out_sqfs) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e.into());
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Read};

    use backhand::{FilesystemReader, InnerNode};

    use super::*;

    #[test]
    fn packs_directory_into_standard_v4_squashfs_and_roundtrips_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("vault");
        fs::create_dir_all(src.join("pool/main")).unwrap();
        let payload_a = b"Package: flatpak\nVersion: 1.16.0-1\n".to_vec();
        // Regression test for backhand 0.25.1 dup_cache bug: two >128 KiB files with identical
        // first 128 KiB block MUST retain distinct trailing bytes!
        let mut payload_b = vec![0xA5u8; 200_000];
        let mut payload_c = vec![0xA5u8; 200_000];
        payload_b[150_000] = 0x11;
        payload_c[150_000] = 0x22;
        fs::write(src.join("Packages"), &payload_a).unwrap();
        fs::write(src.join("pool/main/first.deb"), &payload_b).unwrap();
        fs::write(src.join("pool/main/second.deb"), &payload_c).unwrap();

        let sqfs = tmp.path().join("apt-local.sqfs");
        let written = pack_directory_to_squashfs(&src, &sqfs).unwrap();
        assert!(written >= 4096);

        let raw = fs::read(&sqfs).unwrap();
        assert_eq!(&raw[0..4], b"hsqs", "little-endian SquashFS v4.0 magic");
        let comp_id = u16::from_le_bytes([raw[20], raw[21]]);
        assert_eq!(comp_id, 1, "SuperBlock compressor must be GZIP (1)");

        let reader =
            FilesystemReader::from_reader(BufReader::new(File::open(&sqfs).unwrap())).unwrap();
        let mut saw_a = false;
        let mut saw_b = false;
        let mut saw_c = false;
        for node in reader.files() {
            if let InnerNode::File(f) = &node.inner {
                let mut out = Vec::new();
                reader.file(f).reader().read_to_end(&mut out).unwrap();
                let p = node.fullpath.to_string_lossy().replace('\\', "/");
                if p == "/Packages" {
                    assert_eq!(out, payload_a);
                    saw_a = true;
                } else if p == "/pool/main/first.deb" {
                    assert_eq!(out, payload_b);
                    saw_b = true;
                } else if p == "/pool/main/second.deb" {
                    assert_eq!(out, payload_c);
                    saw_c = true;
                }
            }
        }
        assert!(saw_a && saw_b && saw_c);
    }
}
