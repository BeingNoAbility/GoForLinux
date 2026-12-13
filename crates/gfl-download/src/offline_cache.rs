//! Cross-platform host-side offline package & Flathub OSTree sideload prefetcher (`GFLCACHE`).
//!
//! Eliminates post-install internet downloads on freshly installed Linux systems by downloading
//! selected direct `.deb` / `.rpm` packages and Flathub OSTree `indexed-deltas` (`summary.idx`,
//! `summaries/<sha256>.gz`, `.commit` / `.commitmeta`, `delta-indexes/*.index`, `superblock`,
//! delta parts `0..N`, and fallback `.filez` objects) on the host PC (Windows / macOS / Linux)
//! with mandatory cryptographic SHA-256 (including real OSTree `archive-z2` header+deflate
//! verification for `.filez`) & magic-header verification.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::read::{DeflateDecoder, MultiGzDecoder};
use futures::StreamExt;
use gfl_http::{is_captive_html, response_content_type};
use gfl_schema::{AppInstaller, RemoteCatalog, UserIntent, region_tags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

pub use crate::gvariant::is_safe_ostree_ref;
use crate::gvariant::{
    FieldSpec, SummaryRefEntry, encode_tuple, ostree_delta_key, parse_arch_summary,
    parse_delta_index_from_scratch, parse_delta_superblock, parse_summary_idx, split_tuple,
};
use crate::{
    DownloadError, await_with_stall_and_cancel, is_cancelled, is_fatal_io_error,
    parse_content_range, sha256_file,
};

/// Maximum uncompressed size (`64 MiB`) allowed for `summaries/<arch-sha256>.gz`.
const MAX_ARCH_SUMMARY_BYTES: usize = 64 * 1024 * 1024;
/// Maximum metadata object size (`16 MiB`) for `summary.idx`, `.index`, `superblock`, `.commitmeta`.
pub const MAX_OSTREE_META_BYTES: usize = 16 * 1024 * 1024;
/// Maximum single direct vendor package / delta part / `.filez` uncompressed size (`2 GiB`).
const MAX_ASSET_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Maximum OSTree `archive-z2` `.filez` GVariant header length (`1 MiB`).
const MAX_FILEZ_HEADER_BYTES: usize = 1024 * 1024;
/// Per-chunk stall timeout for offline cache downloads (replaces fixed total timeout so slow links
/// downloading 1.5 GiB runtimes do not time out prematurely).
const CACHE_STALL_TIMEOUT: Duration = Duration::from_secs(20);
/// Default freshness TTL (24 hours) for unpinned vendor direct `.deb`/`.rpm` URLs before
/// conditional HTTP revalidation (`If-None-Match` / `If-Modified-Since`).
const FLOATING_DIRECT_TTL_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedDirectPackage {
    pub app_id: String,
    pub filename: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineCacheManifest {
    pub schema_version: u32,
    pub distro_id: String,
    pub direct_packages: Vec<StagedDirectPackage>,
    pub flatpak_apps: Vec<String>,
    pub ostree_refs: Vec<String>,
    /// Selected Flatpak apps whose Flathub metadata declares `extra-data` (requiring online
    /// vendor payload download on first boot despite OSTree metadata being staged).
    #[serde(default)]
    pub online_only_apps: Vec<String>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineCacheDirectEntry {
    pub filename: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineCacheStatus {
    pub cache_dir: String,
    pub total_bytes: u64,
    pub direct_packages: Vec<OfflineCacheDirectEntry>,
    pub ostree_objects_count: usize,
    pub ostree_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfflineCacheEvent {
    ResolvingFlathubIndex {
        mirror_url: String,
    },
    DownloadingAsset {
        label: String,
        item_index: usize,
        item_total: usize,
        bytes_done: u64,
        bytes_total: u64,
    },
    Completed {
        manifest: OfflineCacheManifest,
    },
}

#[derive(Debug, Clone, Copy)]
enum VerifyMode<'a> {
    None,
    RawSha256(&'a str),
    ArchiveZ2Filez(&'a str),
}

#[derive(Debug, Clone, Copy)]
enum CacheFreshness {
    ContentAddressed,
    FloatingDirect { ttl_secs: u64 },
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct DirectCacheMeta {
    fetched_at: u64,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn meta_sidecar_path(cache_dest: &Path) -> PathBuf {
    let fname = cache_dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("asset");
    cache_dest.with_file_name(format!(".{fname}.meta.json"))
}

fn temp_part_path(cache_dest: &Path) -> PathBuf {
    let fname = cache_dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("asset");
    cache_dest.with_file_name(format!(".{fname}.part.{}", std::process::id()))
}

fn is_internal_cache_file(filename: &str) -> bool {
    filename.contains(".part.") || filename.ends_with(".part") || filename.ends_with(".meta.json")
}

/// Inspect the persistent offline package & Flatpak OSTree cache under `cache_root` without
/// following symlinks. Returns an empty zero-byte status if `cache_root` does not exist yet.
pub fn inspect_offline_cache_dir(cache_root: &Path) -> std::io::Result<OfflineCacheStatus> {
    let cache_dir = cache_root.to_string_lossy().into_owned();
    let root_meta = match std::fs::symlink_metadata(cache_root) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(OfflineCacheStatus {
                cache_dir,
                total_bytes: 0,
                direct_packages: Vec::new(),
                ostree_objects_count: 0,
                ostree_bytes: 0,
            });
        }
        Err(e) => return Err(e),
    };
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Ok(OfflineCacheStatus {
            cache_dir,
            total_bytes: 0,
            direct_packages: Vec::new(),
            ostree_objects_count: 0,
            ostree_bytes: 0,
        });
    }

    let mut direct_packages = Vec::new();
    let mut direct_bytes = 0u64;
    let direct_dir = cache_root.join("direct");
    if let Ok(dmeta) = std::fs::symlink_metadata(&direct_dir)
        && !dmeta.file_type().is_symlink()
        && dmeta.is_dir()
    {
        for entry in std::fs::read_dir(&direct_dir)? {
            let entry = entry?;
            let ft = entry.file_type()?;
            if ft.is_symlink() || !ft.is_file() {
                continue;
            }
            let filename = entry.file_name().to_string_lossy().into_owned();
            if is_internal_cache_file(&filename) {
                continue;
            }
            let sz = std::fs::symlink_metadata(entry.path())?.len();
            direct_bytes = direct_bytes.saturating_add(sz);
            direct_packages.push(OfflineCacheDirectEntry {
                filename,
                size_bytes: sz,
            });
        }
        direct_packages.sort_by(|a, b| a.filename.cmp(&b.filename));
    }

    fn walk_ostree(dir: &Path, count: &mut usize, bytes: &mut u64) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let ft = entry.file_type()?;
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                walk_ostree(&p, count, bytes)?;
            } else if ft.is_file() {
                let name = entry.file_name();
                let name_lossy = name.to_string_lossy();
                if is_internal_cache_file(&name_lossy) {
                    continue;
                }
                let sz = std::fs::symlink_metadata(&p)?.len();
                *count += 1;
                *bytes = bytes.saturating_add(sz);
            }
        }
        Ok(())
    }

    let mut ostree_objects_count = 0usize;
    let mut ostree_bytes = 0u64;
    let ostree_dir = cache_root.join("ostree");
    if let Ok(ometa) = std::fs::symlink_metadata(&ostree_dir)
        && !ometa.file_type().is_symlink()
        && ometa.is_dir()
    {
        walk_ostree(&ostree_dir, &mut ostree_objects_count, &mut ostree_bytes)?;
    }

    Ok(OfflineCacheStatus {
        cache_dir,
        total_bytes: direct_bytes.saturating_add(ostree_bytes),
        direct_packages,
        ostree_objects_count,
        ostree_bytes,
    })
}

fn remove_symlink_only(p: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) => {
            #[cfg(windows)]
            {
                if std::fs::remove_dir(p).is_ok() {
                    return Ok(());
                }
            }
            Err(e)
        }
    }
}

fn clear_dir_nofollow(dir: &Path) -> std::io::Result<u64> {
    let mut freed = 0u64;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        let p = entry.path();
        if ft.is_symlink() {
            remove_symlink_only(&p)?;
        } else if ft.is_dir() {
            freed = freed.saturating_add(clear_dir_nofollow(&p)?);
            std::fs::remove_dir(&p)?;
        } else {
            let sz = std::fs::symlink_metadata(&p).map(|m| m.len()).unwrap_or(0);
            let name = entry.file_name();
            let count_in_freed = !is_internal_cache_file(&name.to_string_lossy());
            std::fs::remove_file(&p)?;
            if count_in_freed {
                freed = freed.saturating_add(sz);
            }
        }
    }
    Ok(freed)
}

/// Safely remove cached `direct/` and `ostree/` contents inside `cache_root` without following
/// symlinks, returning the total bytes freed from regular cached artifacts.
pub fn clear_offline_cache_dir(cache_root: &Path) -> std::io::Result<u64> {
    let root_meta = match std::fs::symlink_metadata(cache_root) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    if root_meta.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "refusing to clear symlinked offline cache root `{}`",
                cache_root.display()
            ),
        ));
    }
    if !root_meta.is_dir() {
        return Ok(0);
    }

    let mut freed = 0u64;
    for sub_name in ["direct", "ostree"] {
        let sub = cache_root.join(sub_name);
        let meta = match std::fs::symlink_metadata(&sub) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if meta.file_type().is_symlink() {
            remove_symlink_only(&sub)?;
        } else if meta.is_dir() {
            freed = freed.saturating_add(clear_dir_nofollow(&sub)?);
            std::fs::remove_dir(&sub)?;
        }
    }
    Ok(freed)
}

/// Returns `true` when `intent` selects at least one direct `.deb`/`.rpm` package or Flatpak app
/// eligible for host-side `GFLCACHE` pre-bundling.
pub fn intent_has_offline_bundle_targets(
    intent: &UserIntent,
    catalog: &RemoteCatalog,
) -> Result<bool, DownloadError> {
    let distro = catalog
        .distro(&intent.target.distro_id)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;
    let resolved = catalog
        .resolve_software_for_distro(intent, distro)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;
    let has_direct = resolved.native.iter().any(|a| {
        matches!(
            a.installer,
            AppInstaller::DirectDeb { .. } | AppInstaller::DirectRpm { .. }
        )
    });
    Ok(has_direct || !resolved.flatpak_ids.is_empty())
}

fn link_or_copy(src: &Path, dst: &Path) -> std::io::Result<u64> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if dst.exists() {
        let _ = std::fs::remove_file(dst);
    }
    if std::fs::hard_link(src, dst).is_ok() {
        return Ok(std::fs::metadata(dst)?.len());
    }
    std::fs::copy(src, dst)
}

fn verify_pkg_magic(ext: &str, prefix: &[u8]) -> Result<(), String> {
    if ext.eq_ignore_ascii_case("deb") {
        if prefix.starts_with(b"!<arch>\n") {
            Ok(())
        } else {
            Err("downloaded `.deb` lacks Debian `!<arch>` archive magic header".into())
        }
    } else if ext.eq_ignore_ascii_case("rpm") {
        if prefix.starts_with(&[0xED, 0xAB, 0xEE, 0xDB]) {
            Ok(())
        } else {
            Err("downloaded `.rpm` lacks RPM `0xEDABEEDB` lead magic header".into())
        }
    } else {
        Ok(())
    }
}

/// Zero-allocation stack-buffer (`[0u8; 16]`) header check for cached artifacts.
/// Verifies `.deb` (`!<arch>\n`) / `.rpm` (`0xEDABEEDB`) magic bytes when expected by `magic_ext`
/// or by `cache_dest` filename extension, and rejects HTML captive-portal bodies.
fn verify_cached_file_magic_noalloc(cache_dest: &Path, magic_ext: Option<&str>) -> bool {
    let mut f = match std::fs::File::open(cache_dest) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut hdr = [0u8; 16];
    let mut filled = 0usize;
    while filled < hdr.len() {
        match f.read(&mut hdr[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
    }
    let slice = &hdr[..filled];
    if is_captive_html(None, slice) {
        return false;
    }
    let inferred_ext = magic_ext.or_else(|| {
        cache_dest
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| e.eq_ignore_ascii_case("deb") || e.eq_ignore_ascii_case("rpm"))
    });
    match inferred_ext {
        Some(ext) => verify_pkg_magic(ext, slice).is_ok(),
        None => true,
    }
}

/// Bounded multi-member gzip decompression using `flate2`.
fn gunzip_bounded(input: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    let decoder = MultiGzDecoder::new(input);
    let mut out = Vec::new();
    decoder
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| format!("gzip decompression failed: {e}"))?;
    if out.len() > max_bytes {
        return Err(format!(
            "decompressed gzip payload exceeds {max_bytes}-byte safety cap"
        ));
    }
    Ok(out)
}

/// Verify an OSTree `archive-z2` `.filez` object against its canonical OSTree SHA-256 object ID.
///
/// Format:
/// - `[0..4]`: big-endian `u32` `zlib_hdr_len`
/// - `[4..8]`: 4 zero padding bytes
/// - `[8..8+zlib_hdr_len]`: GVariant `(tuuuusa(ayay))` (`size_be, uid_be, gid_be, mode_be, rdev_be, symlink, xattrs`)
/// - `[8+zlib_hdr_len..]`: raw-deflate (`wbits = -15`) file payload (empty for symlinks/0-byte files)
///
/// Canonical OSTree SHA-256 preimage:
/// `SHA256(be_u32(len(file_hdr)) || 0u32 || file_hdr || uncompressed_content)`
/// where `file_hdr` is GVariant `(uuuusa(ayay))` (the zlib header without the leading `u64` size).
pub(crate) fn verify_archive_z2_filez(
    path: &Path,
    expected_sha256: &str,
    max_uncompressed: u64,
) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("open .filez: {e}"))?;
    let mut prefix = [0u8; 8];
    file.read_exact(&mut prefix)
        .map_err(|e| format!("truncated .filez header prefix: {e}"))?;
    if prefix[4..8] != [0, 0, 0, 0] {
        return Err("invalid non-zero padding in .filez header prefix".into());
    }
    let hdr_len = u32::from_be_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]) as usize;
    if hdr_len == 0 || hdr_len > MAX_FILEZ_HEADER_BYTES {
        return Err(format!("invalid .filez header length {hdr_len}"));
    }
    let mut hdr_buf = vec![0u8; hdr_len];
    file.read_exact(&mut hdr_buf)
        .map_err(|e| format!("truncated .filez GVariant header: {e}"))?;

    let fields = split_tuple(
        &hdr_buf,
        &[
            FieldSpec::U64,   // 0: uncompressed size (BE)
            FieldSpec::U32,   // 1: uid (BE)
            FieldSpec::U32,   // 2: gid (BE)
            FieldSpec::U32,   // 3: mode (BE)
            FieldSpec::U32,   // 4: rdev (BE)
            FieldSpec::VAR_1, // 5: symlink_target (s)
            FieldSpec::VAR_1, // 6: xattrs (a(ayay))
        ],
    )
    .map_err(|e| format!("invalid .filez GVariant header: {e}"))?;

    let declared_size = u64::from_be_bytes(fields[0].try_into().unwrap());
    if declared_size > max_uncompressed {
        return Err(format!(
            ".filez declared uncompressed size {declared_size} exceeds cap {max_uncompressed}"
        ));
    }

    let file_header = encode_tuple(&[
        (fields[1], FieldSpec::U32),
        (fields[2], FieldSpec::U32),
        (fields[3], FieldSpec::U32),
        (fields[4], FieldSpec::U32),
        (fields[5], FieldSpec::VAR_1),
        (fields[6], FieldSpec::VAR_1),
    ]);
    let file_hdr_len = u32::try_from(file_header.len())
        .map_err(|_| ".filez reconstructed header exceeds u32".to_string())?;

    let mut hasher = Sha256::new();
    hasher.update(file_hdr_len.to_be_bytes());
    hasher.update([0u8; 4]);
    hasher.update(&file_header);

    // Symlinks and empty regular files may have zero trailing deflate bytes.
    let file_len = file
        .metadata()
        .map_err(|e| format!("stat .filez: {e}"))?
        .len();
    let payload_offset = 8u64.saturating_add(hdr_len as u64);
    let mut decompressed = 0u64;
    if file_len > payload_offset {
        let mut decoder = DeflateDecoder::new(file);
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = decoder
                .read(&mut buf)
                .map_err(|e| format!(".filez raw-deflate decompression failed: {e}"))?;
            if n == 0 {
                break;
            }
            decompressed = decompressed.saturating_add(n as u64);
            if decompressed > max_uncompressed {
                return Err(format!(
                    ".filez decompressed size exceeds cap {max_uncompressed}"
                ));
            }
            hasher.update(&buf[..n]);
        }
    }

    if decompressed != declared_size {
        return Err(format!(
            ".filez decompressed length {decompressed} != declared size {declared_size}"
        ));
    }
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            ".filez OSTree checksum mismatch (expected {expected_sha256}, got {actual})"
        ));
    }
    Ok(actual)
}

/// Read an OSTree metadata file into memory only after enforcing `metadata().len() <= max_bytes`.
fn read_bounded_meta_file(path: &Path, max_bytes: usize) -> Result<Vec<u8>, DownloadError> {
    let f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    if len > max_bytes as u64 {
        return Err(DownloadError::Checksum(format!(
            "OSTree metadata file `{}` ({len} bytes) exceeds {max_bytes}-byte safety cap",
            path.display()
        )));
    }
    let mut buf = Vec::with_capacity(len as usize);
    f.take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(DownloadError::Checksum(format!(
            "OSTree metadata file `{}` grew past {max_bytes}-byte safety cap while reading",
            path.display()
        )));
    }
    Ok(buf)
}

fn ensure_bounded_meta_len(path: &Path, max_bytes: usize) -> Result<(), DownloadError> {
    let len = std::fs::metadata(path)?.len();
    if len > max_bytes as u64 {
        return Err(DownloadError::Checksum(format!(
            "OSTree metadata file `{}` ({len} bytes) exceeds {max_bytes}-byte safety cap",
            path.display()
        )));
    }
    Ok(())
}

/// Write `commit_hex\n` to `<stage_repo>/<prefix>/<ref_name>` after enforcing `is_safe_ostree_ref`
/// and verifying every path component stays strictly inside `stage_repo`.
fn write_staged_ostree_ref(
    stage_repo: &Path,
    prefix: &Path,
    ref_name: &str,
    commit_hex: &str,
) -> Result<(), DownloadError> {
    if !is_safe_ostree_ref(ref_name) {
        return Err(DownloadError::Checksum(format!(
            "refused to write unsafe OSTree ref `{ref_name}` outside staging repo"
        )));
    }
    let mut rel_target = PathBuf::new();
    for comp in prefix.components().chain(Path::new(ref_name).components()) {
        match comp {
            Component::Normal(seg) => rel_target.push(seg),
            _ => {
                return Err(DownloadError::Checksum(format!(
                    "refused non-normal path component in OSTree ref `{ref_name}`"
                )));
            }
        }
    }
    let ref_file = stage_repo.join(&rel_target);
    if !ref_file.starts_with(stage_repo) {
        return Err(DownloadError::Checksum(format!(
            "OSTree ref `{ref_name}` escaped staging repository"
        )));
    }
    if let Some(p) = ref_file.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(&ref_file, format!("{commit_hex}\n").as_bytes())?;
    Ok(())
}

async fn fetch_bounded_bytes(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    cancel_flag: Option<&AtomicBool>,
) -> Result<Vec<u8>, DownloadError> {
    if is_cancelled(cancel_flag) {
        return Err(DownloadError::Cancelled);
    }
    let send_res =
        await_with_stall_and_cancel(client.get(url).send(), CACHE_STALL_TIMEOUT, cancel_flag)
            .await
            .map_err(|()| DownloadError::Cancelled)?;
    let resp = send_res
        .map_err(|()| DownloadError::AllMirrorsFailed(format!("{url}: timed out")))?
        .and_then(|r| r.error_for_status())
        .map_err(|e| DownloadError::AllMirrorsFailed(format!("{url}: {e}")))?;

    let content_type = response_content_type(&resp).map(str::to_string);
    if is_captive_html(content_type.as_deref(), &[]) {
        return Err(DownloadError::AllMirrorsFailed(format!(
            "{url}: intercepted by an HTML captive portal"
        )));
    }
    if let Some(cl) = resp.content_length()
        && cl > max_bytes as u64
    {
        return Err(DownloadError::AllMirrorsFailed(format!(
            "{url}: content-length {cl} exceeds {max_bytes}-byte cap"
        )));
    }

    let mut buf = Vec::new();
    let mut stream = resp.bytes_stream();
    loop {
        let next = await_with_stall_and_cancel(stream.next(), CACHE_STALL_TIMEOUT, cancel_flag)
            .await
            .map_err(|()| DownloadError::Cancelled)?
            .map_err(|()| DownloadError::AllMirrorsFailed(format!("{url}: stream stalled")))?;
        let Some(chunk) = next else { break };
        let chunk = chunk.map_err(|e| DownloadError::AllMirrorsFailed(format!("{url}: {e}")))?;
        if buf.len() + chunk.len() > max_bytes {
            return Err(DownloadError::AllMirrorsFailed(format!(
                "{url}: response exceeded {max_bytes}-byte safety cap"
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    if is_captive_html(content_type.as_deref(), &buf[..buf.len().min(64)]) {
        return Err(DownloadError::AllMirrorsFailed(format!(
            "{url}: intercepted by an HTML captive portal"
        )));
    }
    Ok(buf)
}

fn read_direct_meta(cache_dest: &Path) -> Option<DirectCacheMeta> {
    let raw = std::fs::read_to_string(meta_sidecar_path(cache_dest)).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_direct_meta(cache_dest: &Path, meta: &DirectCacheMeta) {
    if let Ok(bytes) = serde_json::to_vec(meta) {
        let _ = std::fs::write(meta_sidecar_path(cache_dest), bytes);
    }
}

async fn verify_existing_cache(
    cache_dest: &Path,
    verify: VerifyMode<'_>,
    magic_ext: Option<&str>,
    max_bytes: u64,
) -> Option<(String, u64)> {
    let path = cache_dest.to_path_buf();
    let ext = magic_ext.map(str::to_string);
    enum OwnedVerify {
        None,
        RawSha256(String),
        ArchiveZ2Filez(String),
    }
    let mode = match verify {
        VerifyMode::None => OwnedVerify::None,
        VerifyMode::RawSha256(s) => OwnedVerify::RawSha256(s.to_string()),
        VerifyMode::ArchiveZ2Filez(s) => OwnedVerify::ArchiveZ2Filez(s.to_string()),
    };
    tokio::task::spawn_blocking(move || {
        let meta = std::fs::metadata(&path).ok()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > max_bytes {
            return None;
        }
        if !verify_cached_file_magic_noalloc(&path, ext.as_deref()) {
            return None;
        }
        match mode {
            OwnedVerify::None => {
                let sha = sha256_file(&path).ok()?;
                Some((sha, meta.len()))
            }
            OwnedVerify::RawSha256(exp) => {
                let sha = sha256_file(&path).ok()?;
                sha.eq_ignore_ascii_case(&exp).then_some((sha, meta.len()))
            }
            OwnedVerify::ArchiveZ2Filez(exp) => {
                let sha = verify_archive_z2_filez(&path, &exp, max_bytes).ok()?;
                Some((sha, meta.len()))
            }
        }
    })
    .await
    .ok()
    .flatten()
}

#[allow(clippy::too_many_arguments)]
async fn download_verified_file(
    client: &reqwest::Client,
    urls: &[String],
    cache_dest: &Path,
    verify: VerifyMode<'_>,
    freshness: CacheFreshness,
    magic_ext: Option<&str>,
    max_bytes: u64,
    cancel_flag: Option<&AtomicBool>,
    mut on_chunk: impl FnMut(u64, u64),
) -> Result<(String, u64), DownloadError> {
    if is_cancelled(cancel_flag) {
        return Err(DownloadError::Cancelled);
    }

    let existing_meta = match freshness {
        CacheFreshness::FloatingDirect { .. } => read_direct_meta(cache_dest),
        CacheFreshness::ContentAddressed => None,
    };
    let mut cached_candidate: Option<(String, u64)> = None;

    if let Some((sha, len)) = verify_existing_cache(cache_dest, verify, magic_ext, max_bytes).await
    {
        match freshness {
            CacheFreshness::ContentAddressed => {
                on_chunk(len, len);
                return Ok((sha, len));
            }
            CacheFreshness::FloatingDirect { ttl_secs } => {
                let now = unix_now_secs();
                let fresh = existing_meta
                    .as_ref()
                    .is_some_and(|m| now.saturating_sub(m.fetched_at) < ttl_secs);
                if fresh {
                    on_chunk(len, len);
                    return Ok((sha, len));
                }
                // Stale unpinned direct package: keep candidate for conditional 304 revalidation
                // (or offline fallback if revalidation fails? No, attempt network revalidation first).
                cached_candidate = Some((sha, len));
            }
        }
    }

    if let Some(parent) = cache_dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let tmp_dest = temp_part_path(cache_dest);
    let mut errors = Vec::new();
    let mut last_mismatch: Option<(String, String)> = None;

    for url in urls {
        if is_cancelled(cancel_flag) {
            return Err(DownloadError::Cancelled);
        }

        let have = tokio::fs::metadata(&tmp_dest)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        let mut req = client.get(url);
        if have > 0 && have < max_bytes {
            req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
        } else if cached_candidate.is_some()
            && let Some(meta) = &existing_meta
        {
            if let Some(etag) = &meta.etag {
                req = req.header(reqwest::header::IF_NONE_MATCH, etag);
            }
            if let Some(lm) = &meta.last_modified {
                req = req.header(reqwest::header::IF_MODIFIED_SINCE, lm);
            }
        }

        let send_res = await_with_stall_and_cancel(req.send(), CACHE_STALL_TIMEOUT, cancel_flag)
            .await
            .map_err(|()| DownloadError::Cancelled)?;
        let resp = match send_res {
            Err(()) => {
                errors.push(format!("{url}: timed out"));
                continue;
            }
            Ok(Err(e)) => {
                errors.push(format!("{url}: {e}"));
                continue;
            }
            Ok(Ok(r)) => r,
        };

        let status = resp.status();
        if status == reqwest::StatusCode::NOT_MODIFIED
            && let Some((sha, len)) = cached_candidate.take()
        {
            let mut updated = existing_meta.clone().unwrap_or_default();
            updated.fetched_at = unix_now_secs();
            write_direct_meta(cache_dest, &updated);
            let _ = tokio::fs::remove_file(&tmp_dest).await;
            on_chunk(len, len);
            return Ok((sha, len));
        }

        let content_type = response_content_type(&resp).map(str::to_string);
        if is_captive_html(content_type.as_deref(), &[]) {
            errors.push(format!("{url}: intercepted by HTML captive portal"));
            continue;
        }

        let offset = match (have, status.as_u16()) {
            (0, 200) => 0u64,
            (h, 206) if h > 0 => match parse_content_range(&resp) {
                Some(cr) if cr.start == h => h,
                Some(cr) if cr.start == 0 => 0,
                _ => {
                    let _ = tokio::fs::remove_file(&tmp_dest).await;
                    errors.push(format!("{url}: invalid HTTP 206 Content-Range"));
                    continue;
                }
            },
            (h, 200) if h > 0 => 0,
            (h, 416) if h > 0 => {
                let _ = tokio::fs::remove_file(&tmp_dest).await;
                errors.push(format!("{url}: HTTP 416"));
                continue;
            }
            (_, code) => {
                errors.push(format!("{url}: HTTP {code}"));
                continue;
            }
        };

        let resp_etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let resp_last_mod = resp
            .headers()
            .get(reqwest::header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        let total = offset.saturating_add(resp.content_length().unwrap_or(0));
        if total > max_bytes {
            errors.push(format!(
                "{url}: asset size {total} exceeds {max_bytes}-byte cap"
            ));
            continue;
        }

        let mut file = if offset == 0 {
            tokio::fs::File::create(&tmp_dest).await?
        } else {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&tmp_dest)
                .await?
        };

        let mut hasher = (offset == 0).then(Sha256::new);
        let mut head_sample = Vec::with_capacity(32);
        let mut written = offset;
        let mut stream = resp.bytes_stream();
        let mut stream_err = None;

        loop {
            let next_res =
                await_with_stall_and_cancel(stream.next(), CACHE_STALL_TIMEOUT, cancel_flag).await;
            let item = match next_res {
                Err(()) => {
                    let _ = file.flush().await;
                    return Err(DownloadError::Cancelled);
                }
                Ok(Err(())) => {
                    stream_err = Some(format!("{url}: stream stalled"));
                    break;
                }
                Ok(Ok(item)) => item,
            };
            let Some(item) = item else { break };
            match item {
                Ok(chunk) => {
                    written = written.saturating_add(chunk.len() as u64);
                    if written > max_bytes {
                        stream_err = Some(format!("{url}: exceeded {max_bytes}-byte cap"));
                        break;
                    }
                    if offset == 0 && head_sample.len() < 32 {
                        let take = (32 - head_sample.len()).min(chunk.len());
                        head_sample.extend_from_slice(&chunk[..take]);
                    }
                    if let Some(h) = hasher.as_mut() {
                        h.update(&chunk);
                    }
                    if let Err(e) = file.write_all(&chunk).await {
                        if is_fatal_io_error(&e) {
                            let _ = tokio::fs::remove_file(&tmp_dest).await;
                            return Err(DownloadError::Io(e));
                        }
                        stream_err = Some(format!("{url}: write error: {e}"));
                        break;
                    }
                    on_chunk(written, total.max(written));
                }
                Err(e) => {
                    stream_err = Some(format!("{url}: {e}"));
                    break;
                }
            }
        }
        let flush_res = file.flush().await;
        drop(file);

        if let Err(e) = flush_res {
            if is_fatal_io_error(&e) {
                let _ = tokio::fs::remove_file(&tmp_dest).await;
                return Err(DownloadError::Io(e));
            }
            errors.push(format!("{url}: flush error: {e}"));
            continue;
        }
        if let Some(err) = stream_err {
            // Preserve partial file on mid-stream disconnect/stall so the next mirror can resume,
            // except when size cap was exceeded.
            if err.contains("exceeded") {
                let _ = tokio::fs::remove_file(&tmp_dest).await;
            }
            errors.push(err);
            continue;
        }

        if offset == 0 && is_captive_html(content_type.as_deref(), &head_sample) {
            let _ = tokio::fs::remove_file(&tmp_dest).await;
            errors.push(format!("{url}: intercepted by HTML captive portal"));
            continue;
        }
        let effective_ext = magic_ext.or_else(|| {
            cache_dest
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| e.eq_ignore_ascii_case("deb") || e.eq_ignore_ascii_case("rpm"))
        });
        if offset == 0 {
            if let Some(ext) = effective_ext
                && let Err(reason) = verify_pkg_magic(ext, &head_sample)
            {
                let _ = tokio::fs::remove_file(&tmp_dest).await;
                errors.push(format!("{url}: {reason}"));
                continue;
            }
        } else if !verify_cached_file_magic_noalloc(&tmp_dest, effective_ext) {
            let _ = tokio::fs::remove_file(&tmp_dest).await;
            errors.push(format!("{url}: invalid header or HTML response"));
            continue;
        }

        let verified_sha = match verify {
            VerifyMode::None => match hasher {
                Some(h) => hex::encode(h.finalize()),
                None => {
                    let p = tmp_dest.clone();
                    tokio::task::spawn_blocking(move || sha256_file(&p))
                        .await
                        .map_err(|e| std::io::Error::other(e.to_string()))??
                }
            },
            VerifyMode::RawSha256(exp) => {
                let actual_sha = match hasher {
                    Some(h) => hex::encode(h.finalize()),
                    None => {
                        let p = tmp_dest.clone();
                        tokio::task::spawn_blocking(move || sha256_file(&p))
                            .await
                            .map_err(|e| std::io::Error::other(e.to_string()))??
                    }
                };
                if !actual_sha.eq_ignore_ascii_case(exp) {
                    let _ = tokio::fs::remove_file(&tmp_dest).await;
                    errors.push(format!(
                        "{url}: checksum mismatch (expected {exp}, got {actual_sha})"
                    ));
                    last_mismatch = Some((exp.to_ascii_lowercase(), actual_sha));
                    continue;
                }
                actual_sha
            }
            VerifyMode::ArchiveZ2Filez(exp) => {
                let p = tmp_dest.clone();
                let exp_owned = exp.to_string();
                match tokio::task::spawn_blocking(move || {
                    verify_archive_z2_filez(&p, &exp_owned, max_bytes)
                })
                .await
                .map_err(|e| std::io::Error::other(e.to_string()))?
                {
                    Ok(sha) => sha,
                    Err(reason) => {
                        let _ = tokio::fs::remove_file(&tmp_dest).await;
                        errors.push(format!("{url}: {reason}"));
                        last_mismatch = Some((exp.to_ascii_lowercase(), reason));
                        continue;
                    }
                }
            }
        };

        tokio::fs::rename(&tmp_dest, cache_dest).await?;
        if matches!(freshness, CacheFreshness::FloatingDirect { .. }) {
            write_direct_meta(
                cache_dest,
                &DirectCacheMeta {
                    fetched_at: unix_now_secs(),
                    etag: resp_etag,
                    last_modified: resp_last_mod,
                },
            );
        }
        return Ok((verified_sha, written));
    }

    let _ = tokio::fs::remove_file(&tmp_dest).await;
    if let Some((expected, actual)) = last_mismatch
        && errors.len() == 1
    {
        return Err(DownloadError::ChecksumMismatch { expected, actual });
    }
    Err(DownloadError::AllMirrorsFailed(errors.join("; ")))
}

fn ostree_arch_for_distro(distro_arch: &str) -> &str {
    match distro_arch {
        "amd64" | "x86_64" => "x86_64",
        "arm64" | "aarch64" => "aarch64",
        other => other,
    }
}

fn find_app_ref<'a>(
    refs: &'a BTreeMap<String, SummaryRefEntry>,
    app_id: &str,
    arch: &str,
) -> Option<&'a SummaryRefEntry> {
    let stable = format!("app/{app_id}/{arch}/stable");
    if let Some(e) = refs.get(&stable) {
        return Some(e);
    }
    let prefix = format!("app/{app_id}/{arch}/");
    refs.iter()
        .filter(|(k, _)| k.starts_with(&prefix))
        .map(|(_, v)| v)
        .next_back()
}

/// Extract matching GL & MangoHud runtime extension refs from the arch summary for all selected
/// runtimes so Wayland/Mesa hardware acceleration and Vulkan overlays work 100% offline.
/// Also returns any selected `extra-data` app IDs that require online vendor payload download.
fn resolve_transitive_ostree_refs(
    arch_refs: &BTreeMap<String, SummaryRefEntry>,
    app_ids: &[String],
    arch: &str,
    include_mangohud: bool,
) -> Result<(Vec<SummaryRefEntry>, Vec<String>), DownloadError> {
    let mut visited = BTreeSet::new();
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    let mut fdo_branches = BTreeSet::new();
    let mut online_only_apps = Vec::new();

    for app_id in app_ids {
        let entry = find_app_ref(arch_refs, app_id, arch).ok_or_else(|| {
            DownloadError::AllMirrorsFailed(format!(
                "Flatpak `{app_id}` ({arch}) not found in Flathub summary"
            ))
        })?;
        if !is_safe_ostree_ref(&entry.ref_name) {
            return Err(DownloadError::Checksum(format!(
                "unsafe OSTree ref `{}` in Flathub summary",
                entry.ref_name
            )));
        }
        if entry.has_extra_data && !online_only_apps.contains(app_id) {
            online_only_apps.push(app_id.clone());
        }
        if visited.insert(entry.ref_name.clone()) {
            queue.push_back(entry.clone());
        }
    }

    while let Some(cur) = queue.pop_front() {
        if !is_safe_ostree_ref(&cur.ref_name) {
            return Err(DownloadError::Checksum(format!(
                "unsafe OSTree ref `{}` in dependency graph",
                cur.ref_name
            )));
        }
        if let Some(rt_short) = &cur.required_runtime {
            let rt_ref = format!("runtime/{rt_short}");
            if !is_safe_ostree_ref(&rt_ref) {
                return Err(DownloadError::Checksum(format!(
                    "unsafe OSTree runtime ref `{rt_ref}` in xa.data"
                )));
            }
            if let Some(rt_entry) = arch_refs.get(&rt_ref)
                && visited.insert(rt_entry.ref_name.clone())
            {
                queue.push_back(rt_entry.clone());
            }
        }

        // Parse INI `[Extension org.freedesktop.Platform.GL]` (and `.GL.default`) blocks so Mesa
        // drivers needed by KDE/GNOME/Freedesktop runtimes are bundled offline!
        if let Some(ini) = &cur.flatpak_metadata_ini {
            for ext_ref in extract_gl_extension_refs(ini, arch)? {
                if let Some(ext_entry) = arch_refs.get(&ext_ref)
                    && visited.insert(ext_entry.ref_name.clone())
                {
                    queue.push_back(ext_entry.clone());
                }
            }
        }

        if let Some(rest) = cur
            .ref_name
            .strip_prefix(&format!("runtime/org.freedesktop.Platform/{arch}/"))
        {
            fdo_branches.insert(rest.to_string());
        }

        ordered.push(cur);
    }

    if include_mangohud {
        if fdo_branches.is_empty() {
            let mh_prefix =
                format!("runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/{arch}/");
            if let Some((_, mh_entry)) = arch_refs.iter().rfind(|(k, _)| k.starts_with(&mh_prefix))
            {
                if !is_safe_ostree_ref(&mh_entry.ref_name) {
                    return Err(DownloadError::Checksum(format!(
                        "unsafe MangoHud OSTree ref `{}`",
                        mh_entry.ref_name
                    )));
                }
                if visited.insert(mh_entry.ref_name.clone()) {
                    ordered.push(mh_entry.clone());
                }
            }
        } else {
            for br in fdo_branches {
                let mh_ref =
                    format!("runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/{arch}/{br}");
                if !is_safe_ostree_ref(&mh_ref) {
                    return Err(DownloadError::Checksum(format!(
                        "unsafe MangoHud OSTree ref `{mh_ref}`"
                    )));
                }
                if let Some(mh_entry) = arch_refs.get(&mh_ref)
                    && visited.insert(mh_entry.ref_name.clone())
                {
                    ordered.push(mh_entry.clone());
                }
            }
        }
    }

    Ok((ordered, online_only_apps))
}

fn extract_gl_extension_refs(ini: &str, arch: &str) -> Result<Vec<String>, DownloadError> {
    let mut out = Vec::new();
    let mut in_gl = false;
    let mut versions: Vec<String> = Vec::new();

    let flush = |versions: &mut Vec<String>, out: &mut Vec<String>| -> Result<(), DownloadError> {
        for v in versions.drain(..) {
            for tok in v.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                let candidates = if tok.ends_with("extra") && !tok.ends_with("-extra") {
                    let hyphenated = format!("{}-extra", tok.trim_end_matches("extra"));
                    vec![tok.to_string(), hyphenated]
                } else {
                    vec![tok.to_string()]
                };
                for cand in candidates {
                    let ext_ref =
                        format!("runtime/org.freedesktop.Platform.GL.default/{arch}/{cand}");
                    if !is_safe_ostree_ref(&ext_ref) {
                        return Err(DownloadError::Checksum(format!(
                            "unsafe OSTree GL extension ref `{ext_ref}` in xa.data"
                        )));
                    }
                    if !out.contains(&ext_ref) {
                        out.push(ext_ref);
                    }
                }
            }
        }
        Ok(())
    };

    for raw in ini.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if in_gl {
                flush(&mut versions, &mut out)?;
            }
            in_gl = matches!(
                line,
                "[Extension org.freedesktop.Platform.GL]"
                    | "[Extension org.freedesktop.Platform.GL.default]"
            );
            continue;
        }
        if in_gl
            && let Some((k, v)) = line.split_once('=')
            && matches!(k.trim(), "versions" | "version")
        {
            versions.push(v.trim().to_string());
        }
    }
    if in_gl {
        flush(&mut versions, &mut out)?;
    }
    Ok(out)
}

fn sanitized_app_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect()
}

/// Prefetch all direct `.deb`/`.rpm` vendor installers and Flathub OSTree static-delta sideload
/// artifacts selected by `intent` into `cache_root` (persistent reusable cache) and materialize a
/// clean per-build USB staging tree inside `stage_dir`:
///
/// - `<stage_dir>/direct/<app_id>.<deb|rpm>`
/// - `<stage_dir>/.ostree/repo/...` (`config`, `summary.idx`, `summary.idx.sig`, `summaries/`,
///   `delta-indexes/`, `deltas/`, `objects/`, `refs/`)
/// - `<stage_dir>/gfl-cache-manifest.json`
pub async fn prefetch_offline_bundle(
    client: &reqwest::Client,
    intent: &UserIntent,
    catalog: &RemoteCatalog,
    cache_root: &Path,
    stage_dir: &Path,
    cancel_flag: Option<&AtomicBool>,
    mut on_event: impl FnMut(OfflineCacheEvent),
) -> Result<OfflineCacheManifest, DownloadError> {
    if is_cancelled(cancel_flag) {
        return Err(DownloadError::Cancelled);
    }

    let distro = catalog
        .distro(&intent.target.distro_id)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;
    let resolved = catalog
        .resolve_software_for_distro(intent, distro)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;

    tokio::fs::create_dir_all(cache_root).await?;
    tokio::fs::create_dir_all(stage_dir).await?;

    let mut direct_jobs: Vec<(String, String, &'static str, Option<String>)> = Vec::new();
    for app in &resolved.native {
        match &app.installer {
            AppInstaller::DirectDeb { url, sha256 } => {
                direct_jobs.push((app.id.clone(), url.clone(), "deb", sha256.clone()));
            }
            AppInstaller::DirectRpm { url, sha256 } => {
                direct_jobs.push((app.id.clone(), url.clone(), "rpm", sha256.clone()));
            }
            _ => {}
        }
    }

    let mut total_bytes = 0u64;
    let mut staged_direct = Vec::new();

    let approx_total = (direct_jobs.len() + resolved.flatpak_ids.len()).max(1);

    for (idx, (app_id, url, ext, sha_opt)) in direct_jobs.iter().enumerate() {
        let safe_id = sanitized_app_id(app_id);
        let url_tag = hex::encode(&Sha256::digest(url.as_bytes())[..6]);
        let cache_file = cache_root
            .join("direct")
            .join(format!("{safe_id}-{url_tag}.{ext}"));
        let filename = format!("{safe_id}.{ext}");
        let stage_file = stage_dir.join("direct").join(&filename);

        let verify = match sha_opt.as_deref() {
            Some(sha) => VerifyMode::RawSha256(sha),
            None => VerifyMode::None,
        };
        let freshness = if sha_opt.is_some() {
            CacheFreshness::ContentAddressed
        } else {
            CacheFreshness::FloatingDirect {
                ttl_secs: FLOATING_DIRECT_TTL_SECS,
            }
        };

        let label = format!("direct:{filename}");
        let (verified_sha, _) = download_verified_file(
            client,
            std::slice::from_ref(url),
            &cache_file,
            verify,
            freshness,
            Some(ext),
            MAX_ASSET_BYTES,
            cancel_flag,
            |done, tot| {
                on_event(OfflineCacheEvent::DownloadingAsset {
                    label: label.clone(),
                    item_index: idx + 1,
                    item_total: approx_total,
                    bytes_done: done,
                    bytes_total: tot,
                });
            },
        )
        .await?;

        let sz = link_or_copy(&cache_file, &stage_file)?;
        total_bytes = total_bytes.saturating_add(sz);
        staged_direct.push(StagedDirectPackage {
            app_id: app_id.clone(),
            filename,
            sha256: verified_sha,
            size_bytes: sz,
        });
    }

    let mut staged_refs = Vec::new();
    let mut online_only_apps = Vec::new();

    if !resolved.flatpak_ids.is_empty() {
        let tags = region_tags(
            intent.localization.region_profile,
            &intent.localization.timezone,
        );
        let fh_pool = catalog
            .pool(distro, &distro.pools.flathub)
            .map_err(|e| DownloadError::Checksum(e.to_string()))?;

        let mut fh_mirrors: Vec<String> = if intent.mirrors.flathub.is_empty() {
            fh_pool.default_order(&tags)
        } else {
            intent
                .mirrors
                .flathub
                .iter()
                .map(|u| u.trim_end_matches('/').to_string())
                .collect()
        };
        if let Some(off) = fh_pool.official()
            && !fh_mirrors.contains(&off.base_url)
        {
            fh_mirrors.push(off.base_url.clone());
        }

        // Prefer official Flathub first for the tiny signed `summary.idx` + `.sig` metadata so
        // stale regional mirrors cannot serve outdated indices, then use speed-ranked mirrors
        // for heavy content-addressed delta parts and objects.
        let mut idx_mirrors: Vec<String> = Vec::with_capacity(fh_mirrors.len());
        if let Some(off) = fh_pool.official() {
            idx_mirrors.push(off.base_url.clone());
        }
        for m in &fh_mirrors {
            if !idx_mirrors.contains(m) {
                idx_mirrors.push(m.clone());
            }
        }

        let arch = ostree_arch_for_distro(&distro.arch);
        let mut active_idx_bytes = None;
        let mut active_idx_sig = None;
        let mut arch_digest = None;
        let mut mirror_errs = Vec::new();

        for m in &idx_mirrors {
            on_event(OfflineCacheEvent::ResolvingFlathubIndex {
                mirror_url: m.clone(),
            });
            let idx_url = format!("{}/summary.idx", m.trim_end_matches('/'));
            let sig_url = format!("{}/summary.idx.sig", m.trim_end_matches('/'));
            match (
                fetch_bounded_bytes(client, &idx_url, MAX_OSTREE_META_BYTES, cancel_flag).await,
                fetch_bounded_bytes(client, &sig_url, MAX_OSTREE_META_BYTES, cancel_flag).await,
            ) {
                (Ok(idx_b), Ok(sig_b)) => match parse_summary_idx(&idx_b) {
                    Ok(arch_map) => {
                        if let Some(d) = arch_map.get(arch) {
                            active_idx_bytes = Some(idx_b);
                            active_idx_sig = Some(sig_b);
                            arch_digest = Some(d.clone());
                            break;
                        }
                        mirror_errs.push(format!("{m}: `{arch}` missing from summary.idx"));
                    }
                    Err(e) => mirror_errs.push(format!("{m}: invalid summary.idx: {e}")),
                },
                (Err(DownloadError::Cancelled), _) | (_, Err(DownloadError::Cancelled)) => {
                    return Err(DownloadError::Cancelled);
                }
                (Err(e), _) | (_, Err(e)) => mirror_errs.push(format!("{m}: {e}")),
            }
        }

        let (idx_bytes, idx_sig, sub_sha) = match (active_idx_bytes, active_idx_sig, arch_digest) {
            (Some(a), Some(b), Some(c)) => (a, b, c),
            _ => {
                return Err(DownloadError::AllMirrorsFailed(format!(
                    "could not fetch Flathub summary.idx: {}",
                    mirror_errs.join("; ")
                )));
            }
        };

        let stage_repo = stage_dir.join(".ostree").join("repo");
        let cache_repo = cache_root.join("ostree");
        tokio::fs::create_dir_all(stage_repo.join("summaries")).await?;
        tokio::fs::create_dir_all(stage_repo.join("objects")).await?;
        tokio::fs::create_dir_all(stage_repo.join("deltas")).await?;
        tokio::fs::create_dir_all(stage_repo.join("delta-indexes")).await?;

        let repo_cfg = "[core]\nrepo_version=1\nmode=archive-z2\ncollection-id=org.flathub.Stable\nmin-free-space-percent=1\nindexed-deltas=true\n";
        tokio::fs::write(stage_repo.join("config"), repo_cfg.as_bytes()).await?;
        tokio::fs::write(stage_repo.join("summary.idx"), &idx_bytes).await?;
        tokio::fs::write(stage_repo.join("summary.idx.sig"), &idx_sig).await?;
        total_bytes =
            total_bytes.saturating_add((repo_cfg.len() + idx_bytes.len() + idx_sig.len()) as u64);

        // Fetch SHA-256-verified `summaries/<sub_sha>.gz`
        let sub_urls: Vec<String> = fh_mirrors
            .iter()
            .map(|m| format!("{}/summaries/{sub_sha}.gz", m.trim_end_matches('/')))
            .collect();
        let cache_sub_gz = cache_repo.join("summaries").join(format!("{sub_sha}.gz"));
        download_verified_file(
            client,
            &sub_urls,
            &cache_sub_gz,
            VerifyMode::RawSha256(&sub_sha),
            CacheFreshness::ContentAddressed,
            None,
            MAX_ARCH_SUMMARY_BYTES as u64,
            cancel_flag,
            |_, _| {},
        )
        .await?;
        let sub_gz_bytes = read_bounded_meta_file(&cache_sub_gz, MAX_ARCH_SUMMARY_BYTES)?;
        let stage_sub_gz = stage_repo.join("summaries").join(format!("{sub_sha}.gz"));
        total_bytes = total_bytes.saturating_add(link_or_copy(&cache_sub_gz, &stage_sub_gz)?);

        let sub_raw = tokio::task::spawn_blocking(move || {
            gunzip_bounded(&sub_gz_bytes, MAX_ARCH_SUMMARY_BYTES)
        })
        .await
        .map_err(|e| std::io::Error::other(e.to_string()))?
        .map_err(|e| {
            DownloadError::Checksum(format!("corrupt Flathub `{sub_sha}.gz` sub-summary: {e}"))
        })?;
        let arch_refs = parse_arch_summary(&sub_raw).map_err(|e| {
            DownloadError::Checksum(format!("failed to parse Flathub `{arch}` summary: {e}"))
        })?;

        let (resolved_refs, extra_data_apps) = resolve_transitive_ostree_refs(
            &arch_refs,
            &resolved.flatpak_ids,
            arch,
            resolved.gaming_ready,
        )?;
        online_only_apps = extra_data_apps;

        let total_items = direct_jobs.len() + resolved_refs.len();

        for (r_idx, ref_entry) in resolved_refs.iter().enumerate() {
            if !is_safe_ostree_ref(&ref_entry.ref_name) {
                return Err(DownloadError::Checksum(format!(
                    "refused unsafe OSTree ref `{}`",
                    ref_entry.ref_name
                )));
            }
            let item_no = direct_jobs.len() + r_idx + 1;
            let commit_hex = &ref_entry.commit_sha256;
            let (c0, c1) = (&commit_hex[..2], &commit_hex[2..]);

            // 1. `.commitmeta` (detached GPG signature & metadata for this commit, capped at 16 MiB)
            let cmeta_rel = format!("objects/{c0}/{c1}.commitmeta");
            let cmeta_urls: Vec<String> = fh_mirrors
                .iter()
                .map(|m| format!("{}/{cmeta_rel}", m.trim_end_matches('/')))
                .collect();
            let cache_cmeta = cache_repo.join(&cmeta_rel);
            download_verified_file(
                client,
                &cmeta_urls,
                &cache_cmeta,
                VerifyMode::None,
                CacheFreshness::ContentAddressed,
                None,
                MAX_OSTREE_META_BYTES as u64,
                cancel_flag,
                |_, _| {},
            )
            .await?;
            ensure_bounded_meta_len(&cache_cmeta, MAX_OSTREE_META_BYTES)?;
            total_bytes = total_bytes
                .saturating_add(link_or_copy(&cache_cmeta, &stage_repo.join(&cmeta_rel))?);

            // 2. `.index` + from-scratch `superblock` (each strictly capped at 16 MiB)
            let (d0, d1) = ostree_delta_key(&ref_entry.commit_bytes);
            let didx_rel = format!("delta-indexes/{d0}/{d1}.index");
            let didx_urls: Vec<String> = fh_mirrors
                .iter()
                .map(|m| format!("{}/{didx_rel}", m.trim_end_matches('/')))
                .collect();
            let cache_didx = cache_repo.join(&didx_rel);
            download_verified_file(
                client,
                &didx_urls,
                &cache_didx,
                VerifyMode::None,
                CacheFreshness::ContentAddressed,
                None,
                MAX_OSTREE_META_BYTES as u64,
                cancel_flag,
                |_, _| {},
            )
            .await?;
            let didx_bytes = read_bounded_meta_file(&cache_didx, MAX_OSTREE_META_BYTES)?;
            total_bytes =
                total_bytes.saturating_add(link_or_copy(&cache_didx, &stage_repo.join(&didx_rel))?);

            let sb_expected_sha = parse_delta_index_from_scratch(&didx_bytes, commit_hex)
                .map_err(|e| DownloadError::Checksum(format!("bad delta index `{didx_rel}`: {e}")))?
                .ok_or_else(|| {
                    DownloadError::AllMirrorsFailed(format!(
                        "Flathub delta index `{didx_rel}` has no from-scratch delta for `{}`",
                        ref_entry.ref_name
                    ))
                })?;

            let sb_rel = format!("deltas/{d0}/{d1}/superblock");
            let sb_urls: Vec<String> = fh_mirrors
                .iter()
                .map(|m| format!("{}/{sb_rel}", m.trim_end_matches('/')))
                .collect();
            let cache_sb = cache_repo.join(&sb_rel);
            download_verified_file(
                client,
                &sb_urls,
                &cache_sb,
                VerifyMode::RawSha256(&sb_expected_sha),
                CacheFreshness::ContentAddressed,
                None,
                MAX_OSTREE_META_BYTES as u64,
                cancel_flag,
                |_, _| {},
            )
            .await?;
            let sb_bytes = read_bounded_meta_file(&cache_sb, MAX_OSTREE_META_BYTES)?;
            total_bytes =
                total_bytes.saturating_add(link_or_copy(&cache_sb, &stage_repo.join(&sb_rel))?);

            let parsed_sb = parse_delta_superblock(&sb_bytes).map_err(|e| {
                DownloadError::Checksum(format!("invalid superblock `{sb_rel}`: {e}"))
            })?;
            if !parsed_sb.from_csum.is_empty() || parsed_sb.to_csum != ref_entry.commit_bytes {
                return Err(DownloadError::Checksum(format!(
                    "superblock `{sb_rel}` target commit does not match `{}`",
                    ref_entry.ref_name
                )));
            }

            // Verify & persist embedded `.commit` object (`objects/<c0>/<c1>.commit`)
            let commit_rel = format!("objects/{c0}/{c1}.commit");
            let cache_commit = cache_repo.join(&commit_rel);
            let embedded_commit_sha = hex::encode(Sha256::digest(&parsed_sb.commit_bytes));
            if embedded_commit_sha.eq_ignore_ascii_case(commit_hex) {
                if let Some(p) = cache_commit.parent() {
                    tokio::fs::create_dir_all(p).await?;
                }
                if !cache_commit.is_file() {
                    tokio::fs::write(&cache_commit, &parsed_sb.commit_bytes).await?;
                }
            } else {
                let commit_urls: Vec<String> = fh_mirrors
                    .iter()
                    .map(|m| format!("{}/{commit_rel}", m.trim_end_matches('/')))
                    .collect();
                download_verified_file(
                    client,
                    &commit_urls,
                    &cache_commit,
                    VerifyMode::RawSha256(commit_hex),
                    CacheFreshness::ContentAddressed,
                    None,
                    MAX_OSTREE_META_BYTES as u64,
                    cancel_flag,
                    |_, _| {},
                )
                .await?;
            }
            total_bytes = total_bytes
                .saturating_add(link_or_copy(&cache_commit, &stage_repo.join(&commit_rel))?);

            let ref_total_bytes: u64 = parsed_sb
                .parts
                .iter()
                .map(|p| p.compressed_bytes)
                .sum::<u64>()
                .saturating_add(
                    parsed_sb
                        .fallbacks
                        .iter()
                        .map(|f| f.compressed_bytes)
                        .sum::<u64>(),
                )
                .max(1);
            let mut ref_done_bytes = 0u64;

            // 3. Static delta parts `0..N`
            for part in &parsed_sb.parts {
                let part_rel = format!("deltas/{d0}/{d1}/{}", part.index);
                let part_urls: Vec<String> = fh_mirrors
                    .iter()
                    .map(|m| format!("{}/{part_rel}", m.trim_end_matches('/')))
                    .collect();
                let cache_part = cache_repo.join(&part_rel);
                let base_done = ref_done_bytes;
                let lbl = ref_entry.ref_name.clone();
                let (_, part_sz) = download_verified_file(
                    client,
                    &part_urls,
                    &cache_part,
                    VerifyMode::RawSha256(&part.sha256),
                    CacheFreshness::ContentAddressed,
                    None,
                    MAX_ASSET_BYTES,
                    cancel_flag,
                    |done, _| {
                        on_event(OfflineCacheEvent::DownloadingAsset {
                            label: lbl.clone(),
                            item_index: item_no,
                            item_total: total_items,
                            bytes_done: base_done.saturating_add(done),
                            bytes_total: ref_total_bytes.max(base_done.saturating_add(done)),
                        });
                    },
                )
                .await?;
                ref_done_bytes = ref_done_bytes.saturating_add(part_sz);
                total_bytes = total_bytes
                    .saturating_add(link_or_copy(&cache_part, &stage_repo.join(&part_rel))?);
            }

            // 4. Fallback large objects (`objects/<f0>/<f1>.<filez|dirtree|dirmeta|commit>`)
            for fb in &parsed_sb.fallbacks {
                let ext = fb.archive_extension().map_err(DownloadError::Checksum)?;
                let (f0, f1) = (&fb.sha256[..2], &fb.sha256[2..]);
                let fb_rel = format!("objects/{f0}/{f1}.{ext}");
                let fb_urls: Vec<String> = fh_mirrors
                    .iter()
                    .map(|m| format!("{}/{fb_rel}", m.trim_end_matches('/')))
                    .collect();
                let cache_fb = cache_repo.join(&fb_rel);
                let base_done = ref_done_bytes;
                let lbl = ref_entry.ref_name.clone();
                let verify = if ext == "filez" {
                    VerifyMode::ArchiveZ2Filez(&fb.sha256)
                } else {
                    VerifyMode::RawSha256(&fb.sha256)
                };
                let (_, fb_sz) = download_verified_file(
                    client,
                    &fb_urls,
                    &cache_fb,
                    verify,
                    CacheFreshness::ContentAddressed,
                    None,
                    MAX_ASSET_BYTES,
                    cancel_flag,
                    |done, _| {
                        on_event(OfflineCacheEvent::DownloadingAsset {
                            label: lbl.clone(),
                            item_index: item_no,
                            item_total: total_items,
                            bytes_done: base_done.saturating_add(done),
                            bytes_total: ref_total_bytes.max(base_done.saturating_add(done)),
                        });
                    },
                )
                .await?;
                ref_done_bytes = ref_done_bytes.saturating_add(fb_sz);
                total_bytes =
                    total_bytes.saturating_add(link_or_copy(&cache_fb, &stage_repo.join(&fb_rel))?);
            }

            // 5. Double-check `is_safe_ostree_ref` right before writing `refs/heads/<ref>`
            //    and `refs/mirrors/org.flathub.Stable/<ref>`.
            for prefix in [
                PathBuf::from("refs").join("heads"),
                PathBuf::from("refs")
                    .join("mirrors")
                    .join("org.flathub.Stable"),
            ] {
                write_staged_ostree_ref(&stage_repo, &prefix, &ref_entry.ref_name, commit_hex)?;
            }
            staged_refs.push(ref_entry.ref_name.clone());
        }
    }

    let manifest = OfflineCacheManifest {
        schema_version: 1,
        distro_id: distro.id.clone(),
        direct_packages: staged_direct,
        flatpak_apps: resolved.flatpak_ids,
        ostree_refs: staged_refs,
        online_only_apps,
        total_bytes,
    };

    let manifest_json =
        serde_json::to_vec_pretty(&manifest).map_err(|e| DownloadError::Checksum(e.to_string()))?;
    tokio::fs::write(stage_dir.join("gfl-cache-manifest.json"), &manifest_json).await?;

    on_event(OfflineCacheEvent::Completed {
        manifest: manifest.clone(),
    });
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::{DeflateEncoder, GzEncoder};
    use gfl_testkit::{MockServer, Route};

    use super::*;
    use crate::gvariant::test_helpers::{
        build_synthetic_arch_summary, gv_str, gv_tuple, gv_var_array, gv_variant,
    };

    fn gzip_bytes(raw: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw).unwrap();
        enc.finish().unwrap()
    }

    fn build_valid_archive_z2_filez(content: &[u8], mode: u32) -> (Vec<u8>, [u8; 32]) {
        let size_be = (content.len() as u64).to_be_bytes();
        let uid_be = 0u32.to_be_bytes();
        let gid_be = 0u32.to_be_bytes();
        let mode_be = mode.to_be_bytes();
        let rdev_be = 0u32.to_be_bytes();
        let sym = gv_str("");
        let xattrs: &[u8] = &[];

        let zlib_hdr = encode_tuple(&[
            (&size_be, FieldSpec::U64),
            (&uid_be, FieldSpec::U32),
            (&gid_be, FieldSpec::U32),
            (&mode_be, FieldSpec::U32),
            (&rdev_be, FieldSpec::U32),
            (&sym, FieldSpec::VAR_1),
            (xattrs, FieldSpec::VAR_1),
        ]);
        let file_hdr = encode_tuple(&[
            (&uid_be, FieldSpec::U32),
            (&gid_be, FieldSpec::U32),
            (&mode_be, FieldSpec::U32),
            (&rdev_be, FieldSpec::U32),
            (&sym, FieldSpec::VAR_1),
            (xattrs, FieldSpec::VAR_1),
        ]);

        let mut canonical = Sha256::new();
        canonical.update((file_hdr.len() as u32).to_be_bytes());
        canonical.update([0u8; 4]);
        canonical.update(&file_hdr);
        canonical.update(content);
        let csum: [u8; 32] = canonical.finalize().into();

        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(content).unwrap();
        let deflated = enc.finish().unwrap();

        let mut out = Vec::new();
        out.extend_from_slice(&(zlib_hdr.len() as u32).to_be_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&zlib_hdr);
        out.extend_from_slice(&deflated);
        (out, csum)
    }

    fn build_summary_idx_for_x86_64(arch_gz_sha256: &[u8; 32]) -> Vec<u8> {
        let arch_key = gv_str("x86_64");
        let inner = gv_tuple(&[
            (arch_gz_sha256.as_slice(), FieldSpec::VAR_1),
            (&[], FieldSpec::VAR_8),
        ]);
        let kv = gv_tuple(&[(&arch_key, FieldSpec::VAR_1), (&inner, FieldSpec::VAR_8)]);
        let dict = gv_var_array(&[kv], 8);
        gv_tuple(&[(&dict, FieldSpec::VAR_8), (&[], FieldSpec::VAR_8)])
    }

    fn build_delta_index(commit_hex: &str, superblock_sha: &[u8; 32]) -> Vec<u8> {
        let ck = gv_str(commit_hex);
        let sv = gv_variant(superblock_sha.as_slice(), "ay");
        let inner_kv = gv_tuple(&[(&ck, FieldSpec::VAR_1), (&sv, FieldSpec::VAR_8)]);
        let inner_map = gv_var_array(&[inner_kv], 8);
        let top_k = gv_str("ostree.static-deltas");
        let top_v = gv_variant(&inner_map, "a{sv}");
        let top_kv = gv_tuple(&[(&top_k, FieldSpec::VAR_1), (&top_v, FieldSpec::VAR_8)]);
        gv_var_array(&[top_kv], 8)
    }

    fn build_superblock(
        to_csum: &[u8; 32],
        commit_bytes: &[u8],
        part0_sha: &[u8; 32],
        part0_len: u64,
        fallback_filez: Option<(&[u8; 32], u64, u64)>,
    ) -> Vec<u8> {
        let p0 = gv_tuple(&[
            (&1u32.to_be_bytes(), FieldSpec::U32),
            (part0_sha.as_slice(), FieldSpec::VAR_1),
            (&part0_len.to_be_bytes(), FieldSpec::U64),
            (&part0_len.to_be_bytes(), FieldSpec::U64),
            (b"ops", FieldSpec::VAR_1),
        ]);
        let parts_arr = gv_var_array(&[p0], 8);
        let fallbacks_arr = if let Some((fb_sha, csz, usz)) = fallback_filez {
            let fb = gv_tuple(&[
                (&[1u8], FieldSpec::BYTE),
                (fb_sha.as_slice(), FieldSpec::VAR_1),
                (&csz.to_be_bytes(), FieldSpec::U64),
                (&usz.to_be_bytes(), FieldSpec::U64),
            ]);
            gv_var_array(&[fb], 8)
        } else {
            Vec::new()
        };
        gv_tuple(&[
            (&[], FieldSpec::VAR_8),
            (&0x6553_f100u64.to_be_bytes(), FieldSpec::U64),
            (&[], FieldSpec::VAR_1),
            (to_csum.as_slice(), FieldSpec::VAR_1),
            (commit_bytes, FieldSpec::VAR_1),
            (&[], FieldSpec::VAR_1),
            (&parts_arr, FieldSpec::VAR_8),
            (&fallbacks_arr, FieldSpec::VAR_8),
        ])
    }

    #[test]
    fn extract_gl_extension_refs_parses_real_flathub_ini_format() {
        let ini = "\
[Runtime]
name=org.freedesktop.Platform

[Extension org.freedesktop.Platform.GL]
versions = 24.08;24.08extra;1.4
version = 1.4
";
        let refs = extract_gl_extension_refs(ini, "x86_64").unwrap();
        assert!(refs.contains(&"runtime/org.freedesktop.Platform.GL.default/x86_64/24.08".into()));
        assert!(
            refs.contains(&"runtime/org.freedesktop.Platform.GL.default/x86_64/24.08extra".into())
        );
        assert!(
            refs.contains(&"runtime/org.freedesktop.Platform.GL.default/x86_64/24.08-extra".into())
        );
    }

    #[test]
    fn verify_archive_z2_filez_accepts_valid_and_rejects_tampered() {
        let content = b"ELF_REAL_BINARY_PAYLOAD_0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let (filez_bytes, csum) = build_valid_archive_z2_filez(content, 0o100755);
        let csum_hex = hex::encode(csum);

        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("obj.filez");
        std::fs::write(&p, &filez_bytes).unwrap();
        // Raw SHA-256 of compressed `.filez` differs from canonical OSTree SHA-256!
        assert_ne!(sha256_file(&p).unwrap(), csum_hex);
        assert_eq!(
            verify_archive_z2_filez(&p, &csum_hex, MAX_ASSET_BYTES).unwrap(),
            csum_hex
        );

        // Tampering with the compressed payload must fail verification.
        let mut tampered = filez_bytes;
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        std::fs::write(&p, &tampered).unwrap();
        assert!(verify_archive_z2_filez(&p, &csum_hex, MAX_ASSET_BYTES).is_err());
    }

    #[tokio::test]
    async fn prefetches_direct_deb_and_transitive_flathub_ostree_static_deltas() {
        let app_commit = b"OSTREE_COMMIT_APP_VLC_PAYLOAD_01";
        let rt_commit = b"OSTREE_COMMIT_FDO_RUNTIME_2408_1";
        let app_c_arr: [u8; 32] = Sha256::digest(app_commit).into();
        let rt_c_arr: [u8; 32] = Sha256::digest(rt_commit).into();
        let app_c_hex = hex::encode(app_c_arr);
        let rt_c_hex = hex::encode(rt_c_arr);
        let (da0, da1) = ostree_delta_key(&app_c_arr);
        let (dr0, dr1) = ostree_delta_key(&rt_c_arr);

        let raw_summary = build_synthetic_arch_summary(&[
            (
                "app/org.videolan.VLC/x86_64/stable",
                app_c_arr,
                Some("[Application]\nruntime = org.freedesktop.Platform/x86_64/24.08\n"),
            ),
            (
                "runtime/org.freedesktop.Platform/x86_64/24.08",
                rt_c_arr,
                Some(
                    "[Runtime]\n[Extension org.freedesktop.Platform.GL]\nversions = 24.08;24.08extra\n",
                ),
            ),
        ]);
        let arch_gz = gzip_bytes(&raw_summary);
        let arch_gz_arr: [u8; 32] = Sha256::digest(&arch_gz).into();
        let arch_gz_sha = hex::encode(arch_gz_arr);
        let summary_idx = build_summary_idx_for_x86_64(&arch_gz_arr);

        let part0 = b"DELTA_PART_0_COMPRESSED_DATA_STREAM".to_vec();
        let part0_sha: [u8; 32] = Sha256::digest(&part0).into();

        let fb_raw = b"FALLBACK_UNCOMPRESSED_LARGE_SHARED_LIBRARY_CONTENT_0123456789";
        let (fb0_filez, fb0_csum) = build_valid_archive_z2_filez(fb_raw, 0o100755);
        let fb0_hex = hex::encode(fb0_csum);

        let sb_app = build_superblock(
            &app_c_arr,
            app_commit,
            &part0_sha,
            part0.len() as u64,
            Some((&fb0_csum, fb0_filez.len() as u64, fb_raw.len() as u64)),
        );
        let sb_rt = build_superblock(&rt_c_arr, rt_commit, &part0_sha, part0.len() as u64, None);
        let sb_app_sha: [u8; 32] = Sha256::digest(&sb_app).into();
        let sb_rt_sha: [u8; 32] = Sha256::digest(&sb_rt).into();
        let didx_app = build_delta_index(&app_c_hex, &sb_app_sha);
        let didx_rt = build_delta_index(&rt_c_hex, &sb_rt_sha);

        let fake_deb =
            b"!<arch>\ndebian-binary   1700000000  0     0     100644  4         `\n2.0\n".to_vec();

        let routes: Vec<(String, Route)> = vec![
            ("/pkgs/chrome.deb".into(), Route::ok(fake_deb.clone())),
            ("/flathub/summary.idx".into(), Route::ok(summary_idx)),
            (
                "/flathub/summary.idx.sig".into(),
                Route::ok(b"FAKE_GPG_SIG".to_vec()),
            ),
            (
                format!("/flathub/summaries/{arch_gz_sha}.gz"),
                Route::ok(arch_gz),
            ),
            (
                format!(
                    "/flathub/objects/{}/{}.commitmeta",
                    &app_c_hex[..2],
                    &app_c_hex[2..]
                ),
                Route::ok(b"CMETA_APP".to_vec()),
            ),
            (
                format!(
                    "/flathub/objects/{}/{}.commitmeta",
                    &rt_c_hex[..2],
                    &rt_c_hex[2..]
                ),
                Route::ok(b"CMETA_RT".to_vec()),
            ),
            (
                format!("/flathub/delta-indexes/{da0}/{da1}.index"),
                Route::ok(didx_app),
            ),
            (
                format!("/flathub/delta-indexes/{dr0}/{dr1}.index"),
                Route::ok(didx_rt),
            ),
            (
                format!("/flathub/deltas/{da0}/{da1}/superblock"),
                Route::ok(sb_app),
            ),
            (
                format!("/flathub/deltas/{dr0}/{dr1}/superblock"),
                Route::ok(sb_rt),
            ),
            (
                format!("/flathub/deltas/{da0}/{da1}/0"),
                Route::ok(part0.clone()),
            ),
            (format!("/flathub/deltas/{dr0}/{dr1}/0"), Route::ok(part0)),
            (
                format!("/flathub/objects/{}/{}.filez", &fb0_hex[..2], &fb0_hex[2..]),
                Route::ok(fb0_filez),
            ),
        ];

        let leaked: Vec<(&'static str, Route)> = routes
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), v))
            .collect();
        let srv = MockServer::start(leaked).await;

        let mut cat: RemoteCatalog =
            serde_json::from_str(include_str!("../../../catalog/catalog.v1.json")).unwrap();
        for app in &mut cat.curated_apps {
            if app.id == "chrome" {
                app.installers.insert(
                    gfl_schema::DistroFamily::Ubuntu,
                    AppInstaller::DirectDeb {
                        url: srv.url("/pkgs/chrome.deb"),
                        sha256: None,
                    },
                );
            }
        }
        let fh_pool = cat.mirror_pools.get_mut("flathub").unwrap();
        fh_pool.mirrors = vec![gfl_schema::MirrorEntry {
            id: "official".into(),
            name: "Mock Flathub".into(),
            regions: vec!["global".into()],
            base_url: srv.url("/flathub"),
            official: true,
        }];

        let intent = UserIntent {
            schema_version: gfl_schema::SCHEMA_VERSION,
            target: gfl_schema::TargetConfig {
                distro_id: "ubuntu-26.04-lts-desktop".into(),
                safety_mode: gfl_schema::SafetyMode::InteractiveStorage,
                include_live_entry: true,
            },
            identity: gfl_schema::IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: gfl_schema::hash_password_sha512("correct-horse").unwrap(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
            },
            localization: gfl_schema::LocalizationConfig {
                locale: "en_US.UTF-8".into(),
                timezone: "UTC".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: gfl_schema::RegionProfile::Global,
            },
            network: Default::default(),
            mirrors: gfl_schema::MirrorSelection {
                flathub: vec![srv.url("/flathub")],
                ..Default::default()
            },
            experience: Default::default(),
            software: gfl_schema::SoftwareSelection {
                preset_ids: Vec::new(),
                curated_ids: vec!["chrome".into()],
                flatpak_ids: vec!["org.videolan.VLC".into()],
            },
            output: gfl_schema::OutputConfig {
                bundle_offline_packages: true,
                ..Default::default()
            },
        };

        let tmp = tempfile::tempdir().unwrap();
        let cache_dir = tmp.path().join("cache");
        let stage_dir = tmp.path().join("stage");
        let client = reqwest::Client::new();
        let mut events = Vec::new();

        let manifest =
            prefetch_offline_bundle(&client, &intent, &cat, &cache_dir, &stage_dir, None, |ev| {
                events.push(ev)
            })
            .await
            .unwrap();

        assert_eq!(manifest.direct_packages.len(), 1);
        assert_eq!(manifest.direct_packages[0].filename, "chrome.deb");
        assert!(stage_dir.join("direct/chrome.deb").is_file());
        assert_eq!(
            manifest.ostree_refs,
            vec![
                "app/org.videolan.VLC/x86_64/stable".to_string(),
                "runtime/org.freedesktop.Platform/x86_64/24.08".to_string(),
            ]
        );
        assert!(manifest.online_only_apps.is_empty());
        assert!(stage_dir.join(".ostree/repo/summary.idx").is_file());
        assert!(stage_dir.join(".ostree/repo/summary.idx.sig").is_file());
        assert!(
            stage_dir
                .join(".ostree/repo/refs/mirrors/org.flathub.Stable/app/org.videolan.VLC/x86_64/stable")
                .is_file()
        );
        assert!(
            stage_dir
                .join(".ostree/repo/refs/mirrors/org.flathub.Stable/runtime/org.freedesktop.Platform/x86_64/24.08")
                .is_file()
        );
        assert!(!events.is_empty());

        let status = inspect_offline_cache_dir(&cache_dir).unwrap();
        assert_eq!(status.direct_packages.len(), 1);
        assert!(status.direct_packages[0].filename.starts_with("chrome-"));
        assert!(status.ostree_objects_count >= 7);
        assert_eq!(
            status.total_bytes,
            status.direct_packages[0].size_bytes + status.ostree_bytes
        );

        let freed = clear_offline_cache_dir(&cache_dir).unwrap();
        assert_eq!(freed, status.total_bytes);
        let after = inspect_offline_cache_dir(&cache_dir).unwrap();
        assert_eq!(after.total_bytes, 0);
        assert!(after.direct_packages.is_empty());
        assert_eq!(after.ostree_objects_count, 0);
    }

    #[tokio::test]
    async fn download_verified_file_falls_back_to_next_mirror_on_checksum_mismatch() {
        let good_payload = b"HEALTHY_MIRROR_CONTENT_BYTES_123456";
        let good_sha = hex::encode(Sha256::digest(good_payload));
        let srv = MockServer::start([
            ("/bad/obj", Route::ok("CORRUPTED_BYTES_FROM_MIRROR_1")),
            ("/good/obj", Route::ok(good_payload.to_vec())),
        ])
        .await;
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("obj.bin");
        let (sha, len) = download_verified_file(
            &reqwest::Client::new(),
            &[srv.url("/bad/obj"), srv.url("/good/obj")],
            &dest,
            VerifyMode::RawSha256(&good_sha),
            CacheFreshness::ContentAddressed,
            None,
            MAX_ASSET_BYTES,
            None,
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(sha, good_sha);
        assert_eq!(len, good_payload.len() as u64);
        assert_eq!(srv.hits("/bad/obj"), 1);
        assert_eq!(srv.hits("/good/obj"), 1);
    }

    #[tokio::test]
    async fn adversarial_ostree_ref_traversal_is_rejected_cleanly_at_every_layer() {
        let evil_ref = "app/org.evil.App/x86_64/../../../../tmp/pwn";
        assert!(!is_safe_ostree_ref(evil_ref));

        let tmp = tempfile::tempdir().unwrap();
        let stage_repo = tmp.path().join("stage/.ostree/repo");
        std::fs::create_dir_all(&stage_repo).unwrap();

        let direct_err = write_staged_ostree_ref(
            &stage_repo,
            Path::new("refs/heads"),
            evil_ref,
            "19fc9274d48d55510bd0ffea6b48ada77553a73c8a4e7a4e3955971be503b388",
        )
        .unwrap_err();
        assert!(direct_err.to_string().contains("unsafe"), "{direct_err}");

        let raw_summary = build_synthetic_arch_summary(&[(evil_ref, [0xAA; 32], None)]);
        let gz_summary = gzip_bytes(&raw_summary);
        let gz_digest_bytes: [u8; 32] = Sha256::digest(&gz_summary).into();
        let gz_sha_hex = hex::encode(gz_digest_bytes);
        let summary_idx = build_summary_idx_for_x86_64(&gz_digest_bytes);

        let routes: Vec<(String, Route)> = vec![
            ("/flathub/summary.idx".into(), Route::ok(summary_idx)),
            (
                "/flathub/summary.idx.sig".into(),
                Route::ok(b"FAKE_SIG".to_vec()),
            ),
            (
                format!("/flathub/summaries/{gz_sha_hex}.gz"),
                Route::ok(gz_summary),
            ),
        ];
        let leaked: Vec<(&'static str, Route)> = routes
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), v))
            .collect();
        let srv = MockServer::start(leaked).await;

        let mut cat: RemoteCatalog =
            serde_json::from_str(include_str!("../../../catalog/catalog.v1.json")).unwrap();
        cat.mirror_pools.get_mut("flathub").unwrap().mirrors = vec![gfl_schema::MirrorEntry {
            id: "official".into(),
            name: "MITM Flathub".into(),
            regions: vec!["global".into()],
            base_url: srv.url("/flathub"),
            official: true,
        }];

        let intent = UserIntent {
            schema_version: gfl_schema::SCHEMA_VERSION,
            target: gfl_schema::TargetConfig {
                distro_id: "ubuntu-26.04-lts-desktop".into(),
                safety_mode: gfl_schema::SafetyMode::InteractiveStorage,
                include_live_entry: true,
            },
            identity: gfl_schema::IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: gfl_schema::hash_password_sha512("correct-horse").unwrap(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
            },
            localization: gfl_schema::LocalizationConfig {
                locale: "en_US.UTF-8".into(),
                timezone: "UTC".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: gfl_schema::RegionProfile::Global,
            },
            network: Default::default(),
            mirrors: gfl_schema::MirrorSelection {
                flathub: vec![srv.url("/flathub")],
                ..Default::default()
            },
            experience: Default::default(),
            software: gfl_schema::SoftwareSelection {
                preset_ids: Vec::new(),
                curated_ids: Vec::new(),
                flatpak_ids: vec!["org.videolan.VLC".into()],
            },
            output: gfl_schema::OutputConfig {
                bundle_offline_packages: true,
                ..Default::default()
            },
        };

        let err = prefetch_offline_bundle(
            &reqwest::Client::new(),
            &intent,
            &cat,
            &tmp.path().join("cache"),
            &tmp.path().join("stage2"),
            None,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("unsafe"), "{err}");
    }

    #[tokio::test]
    async fn sc03_enforces_16mib_metadata_cap_zero_alloc_magic_check_and_symlink_safe_clear() {
        let tmp = tempfile::tempdir().unwrap();

        let oversized_meta = tmp.path().join("giant.index");
        {
            let f = std::fs::File::create(&oversized_meta).unwrap();
            f.set_len((MAX_OSTREE_META_BYTES as u64) + 1).unwrap();
        }
        let meta_err = read_bounded_meta_file(&oversized_meta, MAX_OSTREE_META_BYTES).unwrap_err();
        assert!(meta_err.to_string().contains("exceeds"), "{meta_err}");

        let bad_cached_deb = tmp.path().join("cache/direct/pkg.deb");
        std::fs::create_dir_all(bad_cached_deb.parent().unwrap()).unwrap();
        std::fs::write(&bad_cached_deb, b"NOT_A_DEBIAN_ARCHIVE").unwrap();
        assert!(!verify_cached_file_magic_noalloc(&bad_cached_deb, None));

        let valid_rpm = vec![0xED, 0xAB, 0xEE, 0xDB, 0x03, 0x00, 0x00, 0x00];
        let bad_cached_rpm = tmp.path().join("cache/direct/pkg.rpm");
        std::fs::write(&bad_cached_rpm, b"WRONG_RPM_MAGIC!").unwrap();
        assert!(!verify_cached_file_magic_noalloc(&bad_cached_rpm, None));

        let srv = MockServer::start([("/pkg.rpm", Route::ok(valid_rpm.clone()))]).await;
        let (sha, sz) = download_verified_file(
            &reqwest::Client::new(),
            &[srv.url("/pkg.rpm")],
            &bad_cached_rpm,
            VerifyMode::None,
            CacheFreshness::FloatingDirect {
                ttl_secs: FLOATING_DIRECT_TTL_SECS,
            },
            None,
            MAX_ASSET_BYTES,
            None,
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(sz, valid_rpm.len() as u64);
        assert_eq!(srv.hits("/pkg.rpm"), 1);
        assert!(verify_cached_file_magic_noalloc(&bad_cached_rpm, None));

        let (sha2, _) = download_verified_file(
            &reqwest::Client::new(),
            &[srv.url("/pkg.rpm")],
            &bad_cached_rpm,
            VerifyMode::RawSha256(&sha),
            CacheFreshness::ContentAddressed,
            Some("rpm"),
            MAX_ASSET_BYTES,
            None,
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(sha2, sha);
        assert_eq!(srv.hits("/pkg.rpm"), 1);

        #[cfg(unix)]
        {
            let external_dir = tmp.path().join("external-precious");
            std::fs::create_dir_all(&external_dir).unwrap();
            let precious_file = external_dir.join("keep.txt");
            std::fs::write(&precious_file, b"DO_NOT_DELETE").unwrap();

            let cache_root = tmp.path().join("cache");
            std::fs::create_dir_all(cache_root.join("ostree")).unwrap();
            std::os::unix::fs::symlink(&external_dir, cache_root.join("ostree/escaped-dir"))
                .unwrap();

            let status = inspect_offline_cache_dir(&cache_root).unwrap();
            assert_eq!(
                status.ostree_objects_count, 0,
                "symlinked directory must not be traversed during inspect"
            );

            let _ = clear_offline_cache_dir(&cache_root).unwrap();
            assert!(
                precious_file.is_file(),
                "clear_offline_cache_dir must never traverse symlinks outside cache_root"
            );
        }
    }
}
