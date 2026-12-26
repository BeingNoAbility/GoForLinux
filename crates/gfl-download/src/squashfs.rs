//! Pure-Rust Linux-kernel-mountable SquashFS v4.0 vault packer (`backhand`, zero C deps).
//!
//! Produces uncompressed-data SquashFS v4.0 images (`apt-local.sqfs`, `flatpak-repo.sqfs`) for
//! `P3 (GFL_VAULT)` so thousands of tiny OSTree/APT files collapse into 1–2 contiguous files
//! mounted read-only via `mount -t squashfs -o ro,loop` on the target Linux system.
//!
//! **Linux Kernel Compatibility Note**: Linux `fs/squashfs/super.c` requires a recognized
//! compressor ID (`1 = GZIP` .. `6 = ZSTD`) in the SuperBlock. We configure `Compressor::Gzip`
//! with `compression_level: 0` (zlib stored blocks, always 11 bytes longer than input) and
//! `set_emit_compression_options(false)`: `backhand`'s `DataWriter` sees `cb.len() > chunk.len()`
//! on every data block and fragment, storing every payload block raw uncompressed (`1 << 24` flag)
//! inside a 100% standard GZIP SquashFS 4.0 image mountable by every mainline Linux kernel!

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use backhand::compression::{CompressionOptions, Compressor, Gzip};
use backhand::kind::{self, Kind};
use backhand::{DEFAULT_BLOCK_SIZE, FilesystemCompressor, FilesystemWriter, NodeHeader};

use crate::DownloadError;

const MAX_WALK_DEPTH: usize = 32;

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
/// image at `out_sqfs`, returning the final image size in bytes.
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
    writer.set_no_duplicate_files(true);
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
    for (rel, full) in &files {
        let f = File::open(full)?;
        writer
            .push_file(f, rel, file_hdr)
            .map_err(|e| DownloadError::Checksum(format!("SquashFS push_file `{rel}`: {e}")))?;
    }

    if let Some(parent) = out_sqfs.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let out_file = File::create(out_sqfs)?;
    let mut buffered = BufWriter::new(out_file);
    let (_sb, written) = writer
        .write(&mut buffered)
        .map_err(|e| DownloadError::Checksum(format!("write SquashFS image: {e}")))?;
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
        let payload_b = vec![0xA5u8; 300_000]; // spans multiple 128 KiB blocks
        fs::write(src.join("Packages"), &payload_a).unwrap();
        fs::write(src.join("pool/main/flatpak.deb"), &payload_b).unwrap();

        let sqfs = tmp.path().join("apt-local.sqfs");
        let written = pack_directory_to_squashfs(&src, &sqfs).unwrap();
        assert!(written >= 4096);

        let raw = fs::read(&sqfs).unwrap();
        assert_eq!(&raw[0..4], b"hsqs", "little-endian SquashFS v4.0 magic");
        // SuperBlock compressor field (offset 20..22) must be 1 (GZIP) for Linux kernel support!
        let comp_id = u16::from_le_bytes([raw[20], raw[21]]);
        assert_eq!(comp_id, 1, "SuperBlock compressor must be GZIP (1)");

        let reader =
            FilesystemReader::from_reader(BufReader::new(File::open(&sqfs).unwrap())).unwrap();
        let mut saw_a = false;
        let mut saw_b = false;
        for node in reader.files() {
            if let InnerNode::File(f) = &node.inner {
                let mut out = Vec::new();
                reader.file(f).reader().read_to_end(&mut out).unwrap();
                let p = node.fullpath.to_string_lossy().replace('\\', "/");
                if p == "/Packages" {
                    assert_eq!(out, payload_a);
                    saw_a = true;
                } else if p == "/pool/main/flatpak.deb" {
                    assert_eq!(out, payload_b);
                    saw_b = true;
                }
            }
        }
        assert!(saw_a && saw_b);
    }
}
