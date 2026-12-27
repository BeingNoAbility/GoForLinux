//! Staging & writing of `GFLCACHE` offline package and Flatpak OSTree sideload partitions.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::fat32::Fat32Builder;
use crate::restore::MAX_RESTORE_FAT32_BYTES;
use crate::target::TargetFs;
use crate::{
    OFFLINE_CACHE_LABEL, UsbError, WriteProgress, check_rel_path, is_vfat_safe_rel_path, parent_of,
};

const MAX_OFFLINE_CACHE_DEPTH: usize = 32;

/// Returns `true` strictly for Linux `/proc/self/fd/<digits>` or macOS `/dev/fd/<digits>`
/// descriptors pinned by the caller to an already-verified open file descriptor (`O_NOFOLLOW`),
/// where passing `O_NOFOLLOW` on re-open can fail with `ELOOP`.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn is_pinned_self_fd(path: &Path) -> bool {
    let Some(s) = path.to_str() else {
        return false;
    };
    #[cfg(target_os = "linux")]
    let rest = s.strip_prefix("/proc/self/fd/");
    #[cfg(target_os = "macos")]
    let rest = s.strip_prefix("/dev/fd/");
    let Some(rest) = rest else {
        return false;
    };
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
}

/// Open a regular file for reading without following symlinks (`O_NOFOLLOW` on Unix).
///
/// On Windows, avoids unconditionally passing `FILE_FLAG_OPEN_REPARSE_POINT` on `CreateFileW`
/// because Windows 11 OneDrive Known Folder Move (`Downloads`/`Desktop`) stores cloud files as
/// non-symlink reparse points (`IO_REPARSE_TAG_CLOUD*`) whose `CldFlt.sys` hydration is suppressed
/// by `FILE_FLAG_OPEN_REPARSE_POINT`. Instead, we inspect `symlink_metadata()` (which distinguishes
/// symlink/junction reparse tags from cloud/dedup tags), refuse symlinks/junctions, and verify the
/// opened handle is a regular file.
pub(crate) fn open_regular_file_nofollow(
    path: &Path,
) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let skip_nofollow = is_pinned_self_fd(path);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let skip_nofollow = false;
        if !skip_nofollow {
            opts.custom_flags(libc::O_NOFOLLOW);
        }
    }
    #[cfg(windows)]
    let pre_was_reparse = {
        use std::os::windows::fs::MetadataExt;
        let sm = std::fs::symlink_metadata(path)?;
        if sm.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("refusing to open symlink `{}`", path.display()),
            ));
        }
        if !sm.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("staged path `{}` is not a regular file", path.display()),
            ));
        }
        // `FILE_ATTRIBUTE_REPARSE_POINT` (0x0400): non-symlink reparse points such as OneDrive
        // `IO_REPARSE_TAG_CLOUD*` or NTFS dedup must open WITHOUT `FILE_FLAG_OPEN_REPARSE_POINT`
        // so `CldFlt.sys` hydrates the file transparently.
        (sm.file_attributes() & 0x0400) != 0
    };
    #[cfg(not(any(unix, windows)))]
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
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Post-open verification closes narrow TOCTOU swaps to symlinks on Windows:
        // - If the file was not a reparse point pre-open, reject if the opened handle became one
        //   or if `symlink_metadata(path)` now reports a symlink.
        // - If it was a non-symlink reparse point (e.g. OneDrive cloud placeholder), re-verify
        //   that `symlink_metadata(path)` is still not a symlink.
        let post_sm = std::fs::symlink_metadata(path)?;
        if post_sm.file_type().is_symlink()
            || (!pre_was_reparse && (meta.file_attributes() & 0x0400) != 0)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("refusing symlink/reparse swap on `{}`", path.display()),
            ));
        }
    }
    Ok((file, meta))
}

/// Atomically create a brand-new regular file without following symlinks (`CREATE_NEW` on Windows,
/// `O_CREAT | O_EXCL | O_NOFOLLOW` on Unix). Legal with `FILE_FLAG_OPEN_REPARSE_POINT` on Windows.
pub(crate) fn open_create_new_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // `CREATE_NEW` + `FILE_FLAG_OPEN_REPARSE_POINT` is explicitly legal per Win32 CreateFileW
        // docs and fails atomically if a pre-planted symlink or file already exists.
        opts.custom_flags(0x0020_0000);
    }
    let f = opts.open(path)?;
    if !f.metadata()?.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("refusing non-regular target `{}`", path.display()),
        ));
    }
    Ok(f)
}

/// Open a regular file for writing/truncation without following symlinks and without using the
/// illegal Win32 `CREATE_ALWAYS | FILE_FLAG_OPEN_REPARSE_POINT` combination.
pub(crate) fn open_write_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut opts = OpenOptions::new();
        opts.write(true)
            .create(true)
            .truncate(true)
            .custom_flags(libc::O_NOFOLLOW);
        let f = opts.open(path)?;
        if !f.metadata()?.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("refusing non-regular target `{}`", path.display()),
            ));
        }
        Ok(f)
    }
    #[cfg(windows)]
    {
        // Fast path: create new atomically (`CREATE_NEW | FILE_FLAG_OPEN_REPARSE_POINT`).
        match open_create_new_nofollow(path) {
            Ok(f) => return Ok(f),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        // Existing path: verify it is a regular non-symlink file before truncating, and NEVER
        // combine `CREATE_ALWAYS` with `FILE_FLAG_OPEN_REPARSE_POINT`.
        let sm = std::fs::symlink_metadata(path)?;
        if sm.file_type().is_symlink() || !sm.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "refusing to overwrite symlink or non-regular target `{}`",
                    path.display()
                ),
            ));
        }
        let mut opts = OpenOptions::new();
        opts.write(true).truncate(true);
        let f = opts.open(path)?;
        if !f.metadata()?.file_type().is_file()
            || std::fs::symlink_metadata(path)?.file_type().is_symlink()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("refusing non-regular target `{}`", path.display()),
            ));
        }
        Ok(f)
    }
    #[cfg(not(any(unix, windows)))]
    {
        if let Ok(sm) = std::fs::symlink_metadata(path)
            && (sm.file_type().is_symlink() || !sm.file_type().is_file())
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "refusing symlink or non-regular target `{}`",
                    path.display()
                ),
            ));
        }
        let f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        if !f.metadata()?.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("refusing non-regular target `{}`", path.display()),
            ));
        }
        Ok(f)
    }
}

/// Open a regular file under `expected_root` while defending against intermediate directory
/// symlink swaps (verifies canonicalized parent path stays inside canonical `expected_root`
/// and opens the leaf with `O_NOFOLLOW` / `FILE_FLAG_OPEN_REPARSE_POINT`).
pub(crate) fn open_staged_file_under_root(
    expected_root: &Path,
    path: &Path,
) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let canon_root = std::fs::canonicalize(expected_root)?;
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "staged file lacks parent")
    })?;
    let canon_parent = std::fs::canonicalize(parent)?;
    if !canon_parent.starts_with(&canon_root) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "staged cache path `{}` escaped canonical root `{}` via symlink",
                path.display(),
                canon_root.display()
            ),
        ));
    }
    open_regular_file_nofollow(path)
}

/// Walk `root` deterministically and return `(forward_slash_rel_path, full_path, size_bytes)`.
pub(crate) fn collect_offline_cache_entries(
    root: &Path,
) -> Result<Vec<(String, PathBuf, u64)>, UsbError> {
    fn walk(
        base: &Path,
        canon_base: &Path,
        dir: &Path,
        depth: usize,
        out: &mut Vec<(String, PathBuf, u64)>,
    ) -> Result<(), UsbError> {
        if depth > MAX_OFFLINE_CACHE_DEPTH {
            return Err(UsbError::UnsafePath(format!(
                "offline cache directory nesting exceeds {MAX_OFFLINE_CACHE_DEPTH} levels"
            )));
        }
        let canon_dir = std::fs::canonicalize(dir)?;
        if !canon_dir.starts_with(canon_base) {
            return Err(UsbError::UnsafePath(format!(
                "offline cache directory `{}` escaped root via symlink",
                dir.display()
            )));
        }
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            let ft = entry.file_type()?;
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                walk(base, canon_base, &p, depth + 1, out)?;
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
                if !is_vfat_safe_rel_path(&rel) {
                    return Err(UsbError::UnsafePath(format!(
                        "offline cache filename `{rel}` is not valid for FAT32"
                    )));
                }
                let (_f, meta) = open_staged_file_under_root(base, &p)?;
                let sz = meta.len();
                if sz > u64::from(u32::MAX) && !rel.ends_with(".sqfs") {
                    return Err(UsbError::Layout(format!(
                        "offline cache file `{rel}` ({sz} bytes) exceeds 4 GiB FAT32 single-file limit"
                    )));
                }
                out.push((rel, p, sz));
            }
        }
        Ok(())
    }

    let root_meta = std::fs::symlink_metadata(root).map_err(|_| {
        UsbError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "offline cache directory `{}` does not exist",
                root.display()
            ),
        ))
    })?;
    if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
        return Err(UsbError::UnsafePath(format!(
            "offline cache root `{}` is not a real directory",
            root.display()
        )));
    }
    let canon_root = std::fs::canonicalize(root)?;
    let mut out = Vec::new();
    walk(root, &canon_root, root, 0, &mut out)?;
    Ok(out)
}

/// Returns `true` when `entries` represents a flat root-only SquashFS vault (`*.sqfs` +
/// `gfl-cache-manifest.json`), which is streamed onto exFAT with zero 4 GiB / 32 GiB FAT32 caps.
pub(crate) fn is_flat_sqfs_vault(entries: &[(String, PathBuf, u64)]) -> bool {
    !entries.is_empty()
        && entries.iter().all(|(rel, _, _)| !rel.contains('/'))
        && entries.iter().any(|(rel, _, _)| rel.ends_with(".sqfs"))
}

/// Compute a 1 MiB-aligned partition byte size (>= `96 MiB`) sufficient to store `entries`.
/// Flat `.sqfs` exFAT vaults have no 32 GiB cap; nested legacy FAT32 caches remain capped at 32,000 MiB.
pub fn offline_cache_partition_bytes(entries: &[(String, PathBuf, u64)]) -> Result<u64, UsbError> {
    let mib = 1024 * 1024u64;
    let is_exfat_vault = is_flat_sqfs_vault(entries);
    let cluster = if is_exfat_vault {
        128 * 1024u64
    } else {
        32 * 1024u64
    };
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
    if !is_exfat_vault && aligned > MAX_RESTORE_FAT32_BYTES {
        return Err(UsbError::Layout(format!(
            "offline package cache ({aligned} bytes) exceeds 32,000 MiB FAT32 partition cap"
        )));
    }
    Ok(aligned)
}

pub(crate) struct OfflineCachePartitionSpec<'a> {
    pub part_offset: u64,
    pub part_len: u64,
    pub distro_id: &'a str,
    pub cache_root: &'a Path,
    pub entries: &'a [(String, PathBuf, u64)],
    pub cancel_flag: Option<&'a AtomicBool>,
    pub base_done: u64,
    pub grand_total: u64,
}

pub(crate) fn populate_offline_cache_partition<W: Read + Write + Seek>(
    dev: &mut W,
    spec: &OfflineCachePartitionSpec<'_>,
    mut digest_collector: Option<&mut BTreeMap<String, String>>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<(usize, u64), UsbError> {
    let mut builder = Fat32Builder::new(
        dev,
        spec.part_offset,
        spec.part_len,
        OFFLINE_CACHE_LABEL,
        &format!("{}:gflcache", spec.distro_id),
    )?;
    let mut created_dirs = BTreeSet::new();
    let mut written_files = 0usize;
    let mut written_bytes = 0u64;
    for (rel, full_path, sz) in spec.entries {
        if spec.cancel_flag.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(UsbError::Cancelled);
        }
        if let Some(parent) = parent_of(rel)
            && created_dirs.insert(parent.to_string())
        {
            builder.create_dir_all(parent)?;
        }
        progress(WriteProgress {
            bytes_done: spec.base_done.saturating_add(written_bytes),
            bytes_total: spec
                .grand_total
                .max(spec.base_done.saturating_add(written_bytes)),
            current: format!("{OFFLINE_CACHE_LABEL}/{rel}"),
        });
        let (mut f, meta) = open_staged_file_under_root(spec.cache_root, full_path)?;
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
        if let Some(ref mut digests) = digest_collector
            && crate::verify::is_manifest_verified_cache_file(rel)
        {
            let mut tee = crate::verify::Sha256TeeReader::new(f);
            builder.write_file(rel, &mut tee, *sz)?;
            digests.insert(format!("{OFFLINE_CACHE_LABEL}/{rel}"), tee.finalize_hex());
        } else {
            builder.write_file(rel, &mut f, *sz)?;
        }
        written_files += 1;
        written_bytes = written_bytes.saturating_add(*sz);
    }
    builder.finish()?;
    progress(WriteProgress {
        bytes_done: spec
            .grand_total
            .max(spec.base_done.saturating_add(written_bytes)),
        bytes_total: spec
            .grand_total
            .max(spec.base_done.saturating_add(written_bytes)),
        current: String::new(),
    });
    Ok((written_files, written_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_regular_file_nofollow_accepts_regular_and_rejects_dir() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("sample.bin");
        std::fs::write(&file_path, b"gfl-regular").unwrap();

        let (_f, meta) = open_regular_file_nofollow(&file_path).unwrap();
        assert_eq!(meta.len(), 11);
        assert!(open_regular_file_nofollow(dir.path()).is_err());
    }

    #[test]
    fn open_write_and_create_new_nofollow_handle_create_overwrite_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("payload.json");

        // `open_create_new_nofollow` creates once and refuses existing files atomically.
        {
            let mut f = open_create_new_nofollow(&target).unwrap();
            f.write_all(b"v1").unwrap();
        }
        assert!(open_create_new_nofollow(&target).is_err());

        // `open_write_nofollow` overwrites existing regular files cleanly without
        // `CREATE_ALWAYS | FILE_FLAG_OPEN_REPARSE_POINT`.
        {
            let mut f = open_write_nofollow(&target).unwrap();
            f.write_all(b"v2-updated").unwrap();
        }
        assert_eq!(std::fs::read(&target).unwrap(), b"v2-updated");

        // Symlinks must be rejected by both read and write helpers.
        #[cfg(windows)]
        {
            let link = dir.path().join("link.json");
            if std::os::windows::fs::symlink_file(&target, &link).is_ok() {
                assert!(open_regular_file_nofollow(&link).is_err());
                assert!(open_write_nofollow(&link).is_err());
                assert!(open_create_new_nofollow(&link).is_err());
            }
        }
        #[cfg(unix)]
        {
            let link = dir.path().join("link.json");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert!(open_regular_file_nofollow(&link).is_err());
            assert!(open_write_nofollow(&link).is_err());
            assert!(open_create_new_nofollow(&link).is_err());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_proc_self_fd_opens_regular_file_while_symlinks_stay_blocked() {
        use std::io::Read as _;
        use std::os::fd::AsRawFd;

        let dir = tempfile::tempdir().unwrap();
        let real_file = dir.path().join("togo.raw.zst");
        std::fs::write(&real_file, b"hello-togo-inode").unwrap();

        let symlink_path = dir.path().join("evil-link.raw.zst");
        std::os::unix::fs::symlink(&real_file, &symlink_path).unwrap();

        // Untrusted symlinks must still be rejected with ELOOP.
        assert!(open_regular_file_nofollow(&symlink_path).is_err());
        assert!(!is_pinned_self_fd(Path::new(
            "/proc/self/fd/1/../etc/passwd"
        )));
        assert!(!is_pinned_self_fd(Path::new("/proc/self/fd/")));

        // Caller-pinned `/proc/self/fd/<N>` for a regular file opens an independent FD at offset 0.
        let mut pinned = std::fs::File::open(&real_file).unwrap();
        let mut discard = [0u8; 5];
        pinned.read_exact(&mut discard).unwrap();

        let fd_path = PathBuf::from(format!("/proc/self/fd/{}", pinned.as_raw_fd()));
        assert!(is_pinned_self_fd(&fd_path));
        let (mut reopened, meta) = open_regular_file_nofollow(&fd_path).unwrap();
        assert_eq!(meta.len(), 16);
        let mut full = String::new();
        reopened.read_to_string(&mut full).unwrap();
        assert_eq!(full, "hello-togo-inode");

        // `/proc/self/fd/<N>` pointing to a directory must still be rejected (not a regular file).
        let dir_fd = std::fs::File::open(dir.path()).unwrap();
        let dir_fd_path = PathBuf::from(format!("/proc/self/fd/{}", dir_fd.as_raw_fd()));
        assert!(open_regular_file_nofollow(&dir_fd_path).is_err());
    }
}
