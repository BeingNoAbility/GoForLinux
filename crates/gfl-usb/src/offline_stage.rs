//! Staging & writing of `GFLCACHE` offline package and Flatpak OSTree sideload partitions.

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

use crate::fat32::Fat32Builder;
use crate::restore::MAX_RESTORE_FAT32_BYTES;
use crate::target::TargetFs;
use crate::{OFFLINE_CACHE_LABEL, UsbError, WriteProgress, check_rel_path, parent_of};

/// Open a regular file without following symlinks (`O_NOFOLLOW` on Unix) and verify that the
/// opened file descriptor's metadata reports `file_type().is_file()` so a TOCTOU-swapped symlink
/// in a staging folder can never exfiltrate host files onto `GFLCACHE`.
pub(crate) fn open_regular_file_nofollow(
    path: &Path,
) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    {
        if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("refusing to open symlink `{}`", path.display()),
            ));
        }
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("staged path `{}` is not a regular file", path.display()),
        ));
    }
    Ok((file, meta))
}

/// Walk `root` deterministically and return `(forward_slash_rel_path, full_path, size_bytes)`.
pub(crate) fn collect_offline_cache_entries(
    root: &Path,
) -> Result<Vec<(String, PathBuf, u64)>, UsbError> {
    fn walk(
        base: &Path,
        dir: &Path,
        out: &mut Vec<(String, PathBuf, u64)>,
    ) -> Result<(), UsbError> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            let ft = entry.file_type()?;
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                walk(base, &p, out)?;
            } else if ft.is_file() {
                let rel_os = p.strip_prefix(base).map_err(|_| {
                    UsbError::UnsafePath(format!("cache file `{}` escaped root", p.display()))
                })?;
                let rel = rel_os
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                check_rel_path(&rel)?;
                let (_f, meta) = open_regular_file_nofollow(&p)?;
                let sz = meta.len();
                if sz > u64::from(u32::MAX) {
                    return Err(UsbError::Layout(format!(
                        "offline cache file `{rel}` ({sz} bytes) exceeds 4 GiB FAT32 single-file limit"
                    )));
                }
                out.push((rel, p, sz));
            }
        }
        Ok(())
    }

    if !root.is_dir() {
        return Err(UsbError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "offline cache directory `{}` does not exist",
                root.display()
            ),
        )));
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

/// Compute a 1 MiB-aligned FAT32 partition byte size (>= `96 MiB` for valid FAT32 cluster count)
/// sufficient to store `entries`.
pub fn offline_cache_partition_bytes(entries: &[(String, PathBuf, u64)]) -> Result<u64, UsbError> {
    let mib = 1024 * 1024u64;
    let cluster = 32 * 1024u64;
    let mut data_bytes = 0u64;
    let mut dirs = BTreeSet::new();
    for (rel, _, sz) in entries {
        data_bytes = data_bytes.saturating_add(sz.div_ceil(cluster) * cluster);
        let mut cur = rel.as_str();
        while let Some((parent, _)) = cur.rsplit_once('/') {
            dirs.insert(parent.to_string());
            cur = parent;
        }
    }
    let meta_slack = (entries.len() as u64 + dirs.len() as u64 * 2 + 128) * cluster;
    let raw = data_bytes + data_bytes / 32 + meta_slack + 32 * mib;
    let aligned = raw.div_ceil(mib).max(96) * mib;
    if aligned > MAX_RESTORE_FAT32_BYTES {
        return Err(UsbError::Layout(format!(
            "offline package cache ({aligned} bytes) exceeds 32,000 MiB FAT32 partition cap"
        )));
    }
    Ok(aligned)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn populate_offline_cache_partition<W: Read + Write + Seek>(
    dev: &mut W,
    part_offset: u64,
    part_len: u64,
    distro_id: &str,
    entries: &[(String, PathBuf, u64)],
    progress: &mut dyn FnMut(WriteProgress),
    base_done: u64,
    grand_total: u64,
) -> Result<(usize, u64), UsbError> {
    let mut builder = Fat32Builder::new(
        dev,
        part_offset,
        part_len,
        OFFLINE_CACHE_LABEL,
        &format!("{distro_id}:gflcache"),
    )?;
    let mut created_dirs = BTreeSet::new();
    let mut written_files = 0usize;
    let mut written_bytes = 0u64;
    for (rel, full_path, sz) in entries {
        if let Some(parent) = parent_of(rel)
            && created_dirs.insert(parent.to_string())
        {
            builder.create_dir_all(parent)?;
        }
        progress(WriteProgress {
            bytes_done: base_done.saturating_add(written_bytes),
            bytes_total: grand_total.max(base_done.saturating_add(written_bytes)),
            current: format!("GFLCACHE/{rel}"),
        });
        let (mut f, meta) = open_regular_file_nofollow(full_path)?;
        if meta.len() != *sz {
            return Err(UsbError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "staged offline cache file `{}` changed size ({} != {sz})",
                    full_path.display(),
                    meta.len()
                ),
            )));
        }
        builder.write_file(rel, &mut f, *sz)?;
        written_files += 1;
        written_bytes = written_bytes.saturating_add(*sz);
    }
    builder.finish()?;
    progress(WriteProgress {
        bytes_done: grand_total.max(base_done.saturating_add(written_bytes)),
        bytes_total: grand_total.max(base_done.saturating_add(written_bytes)),
        current: String::new(),
    });
    Ok((written_files, written_bytes))
}
