//! Reusable verified HTTP asset downloader, conditional cache revalidator, and direct `.deb`/`.rpm` stager.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use gfl_http::{is_captive_html, response_content_type};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::apt::verify_deb_magic;
use super::flatpak_ostree::verify_archive_z2_filez;
use super::rpm::verify_rpm_magic;
use super::{
    CACHE_STALL_TIMEOUT, FLOATING_DIRECT_TTL_SECS, MAX_ASSET_BYTES, OfflineCacheEvent,
    StagedDirectPackage,
};
use crate::gvariant::{parse_delta_index_from_scratch, validate_ostree_commitmeta};
use crate::{
    DownloadError, await_with_stall_and_cancel, is_cancelled, is_fatal_io_error,
    parse_content_range, sha256_file,
};

#[derive(Debug, Clone)]
pub(super) struct DirectPackageJob {
    pub(super) app_id: String,
    pub(super) url: String,
    pub(super) ext: &'static str,
    pub(super) sha256: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum VerifyMode<'a> {
    None,
    RawSha256(&'a str),
    GzipDecompressedSha256 {
        expected: &'a str,
        max_uncompressed: usize,
    },
    ArchiveZ2Filez(&'a str),
    OstreeCommitMeta,
    OstreeDeltaIndex {
        commit_hex: &'a str,
    },
}

fn verify_ostree_commitmeta_file(path: &Path, max_bytes: u64) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("stat commitmeta: {e}"))?;
    if meta.len() == 0 || meta.len() > max_bytes {
        return Err(format!(
            "commitmeta size {} out of bounds (1..={max_bytes})",
            meta.len()
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("read commitmeta: {e}"))?;
    validate_ostree_commitmeta(&bytes)?;
    Ok(hex::encode(Sha256::digest(&bytes)))
}

fn verify_ostree_delta_index_file(
    path: &Path,
    commit_hex: &str,
    max_bytes: u64,
) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("stat delta index: {e}"))?;
    if meta.len() == 0 || meta.len() > max_bytes {
        return Err(format!(
            "delta index size {} out of bounds (1..={max_bytes})",
            meta.len()
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("read delta index: {e}"))?;
    match parse_delta_index_from_scratch(&bytes, commit_hex)? {
        Some(_) => Ok(hex::encode(Sha256::digest(&bytes))),
        None => Err(format!(
            "delta index has no from-scratch static delta for commit `{commit_hex}`"
        )),
    }
}

/// Stream-decompress a gzip file on disk with a hard `max_uncompressed` byte ceiling and verify
/// its decompressed SHA-256 digest against `expected_sha256`.
///
/// Used for Flathub OSTree indexed sub-summaries (`summaries/<uncompressed-sha256>.gz`), where
/// `summary.idx` pins the SHA-256 of the *uncompressed* GVariant payload while the `.gz` file
/// itself must remain gzip-compressed on disk for Flatpak/OSTree consumption.
pub(super) fn verify_gzip_decompressed_sha256(
    path: &Path,
    expected_sha256: &str,
    max_uncompressed: usize,
) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("open gzip file: {e}"))?;
    let mut decoder = flate2::read::MultiGzDecoder::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0usize;
    loop {
        let n = decoder
            .read(&mut buf)
            .map_err(|e| format!("gzip decompression failed: {e}"))?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n);
        if total > max_uncompressed {
            return Err(format!(
                "decompressed gzip payload exceeds {max_uncompressed}-byte safety cap"
            ));
        }
        hasher.update(&buf[..n]);
    }
    if total == 0 {
        return Err("gzip stream decompressed to 0 bytes".into());
    }
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "decompressed gzip checksum mismatch (expected {expected_sha256}, got {actual})"
        ));
    }
    Ok(actual)
}

#[derive(Debug, Clone, Copy)]
pub(super) enum CacheFreshness {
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

pub(super) fn temp_part_path(cache_dest: &Path) -> PathBuf {
    let fname = cache_dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("asset");
    cache_dest.with_file_name(format!(".{fname}.part.{}", std::process::id()))
}

pub(super) fn is_internal_cache_file(filename: &str) -> bool {
    filename.contains(".part.") || filename.ends_with(".part") || filename.ends_with(".meta.json")
}

pub(super) fn link_or_copy(src: &Path, dst: &Path) -> std::io::Result<u64> {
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

pub(super) fn verify_pkg_magic(ext: &str, prefix: &[u8]) -> Result<(), String> {
    if ext.eq_ignore_ascii_case("deb") {
        verify_deb_magic(prefix)
    } else if ext.eq_ignore_ascii_case("rpm") {
        verify_rpm_magic(prefix)
    } else {
        Ok(())
    }
}

/// Zero-allocation stack-buffer (`[0u8; 16]`) header check for cached artifacts.
/// Verifies `.deb` (`!<arch>\n`) / `.rpm` (`0xEDABEEDB`) magic bytes when expected by `magic_ext`
/// or by `cache_dest` filename extension, and rejects HTML captive-portal bodies.
pub(super) fn verify_cached_file_magic_noalloc(cache_dest: &Path, magic_ext: Option<&str>) -> bool {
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

pub(super) async fn fetch_bounded_bytes(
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
        GzipDecompressedSha256 {
            expected: String,
            max_uncompressed: usize,
        },
        ArchiveZ2Filez(String),
        OstreeCommitMeta,
        OstreeDeltaIndex(String),
    }
    let mode = match verify {
        VerifyMode::None => OwnedVerify::None,
        VerifyMode::RawSha256(s) => OwnedVerify::RawSha256(s.to_string()),
        VerifyMode::GzipDecompressedSha256 {
            expected,
            max_uncompressed,
        } => OwnedVerify::GzipDecompressedSha256 {
            expected: expected.to_string(),
            max_uncompressed,
        },
        VerifyMode::ArchiveZ2Filez(s) => OwnedVerify::ArchiveZ2Filez(s.to_string()),
        VerifyMode::OstreeCommitMeta => OwnedVerify::OstreeCommitMeta,
        VerifyMode::OstreeDeltaIndex { commit_hex } => {
            OwnedVerify::OstreeDeltaIndex(commit_hex.to_string())
        }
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
            OwnedVerify::GzipDecompressedSha256 {
                expected,
                max_uncompressed,
            } => {
                let sha =
                    verify_gzip_decompressed_sha256(&path, &expected, max_uncompressed).ok()?;
                Some((sha, meta.len()))
            }
            OwnedVerify::ArchiveZ2Filez(exp) => {
                let sha = verify_archive_z2_filez(&path, &exp, max_bytes).ok()?;
                Some((sha, meta.len()))
            }
            OwnedVerify::OstreeCommitMeta => {
                let sha = verify_ostree_commitmeta_file(&path, max_bytes).ok()?;
                Some((sha, meta.len()))
            }
            OwnedVerify::OstreeDeltaIndex(commit_hex) => {
                let sha = verify_ostree_delta_index_file(&path, &commit_hex, max_bytes).ok()?;
                Some((sha, meta.len()))
            }
        }
    })
    .await
    .ok()
    .flatten()
}

pub(super) struct VerifiedFileRequest<'a> {
    pub urls: &'a [String],
    pub cache_dest: &'a Path,
    pub verify: VerifyMode<'a>,
    pub freshness: CacheFreshness,
    pub magic_ext: Option<&'a str>,
    pub max_bytes: u64,
    pub cancel_flag: Option<&'a AtomicBool>,
}

pub(super) async fn download_verified_file(
    client: &reqwest::Client,
    req: &VerifiedFileRequest<'_>,
    mut on_chunk: impl FnMut(u64, u64),
) -> Result<(String, u64), DownloadError> {
    let VerifiedFileRequest {
        urls,
        cache_dest,
        verify,
        freshness,
        magic_ext,
        max_bytes,
        cancel_flag,
    } = *req;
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
                cached_candidate = Some((sha, len));
            }
        }
    }

    if let Some(parent) = cache_dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let tmp_dest = temp_part_path(cache_dest);
    let allow_range_resume = !matches!(verify, VerifyMode::None);
    let mut errors = Vec::new();
    let mut last_mismatch: Option<(String, String)> = None;

    for url in urls {
        if is_cancelled(cancel_flag) {
            return Err(DownloadError::Cancelled);
        }

        // Never issue unguarded HTTP `Range` resumes on floating unverified direct packages
        // (`VerifyMode::None`, e.g. Chrome/VS Code/WeChat) without `If-Range`: splicing a newer
        // upstream release onto an older `.part` prefix can pass the 8-byte magic check while
        // silently corrupting the `.deb`/`.rpm` payload.
        let have = if allow_range_resume {
            tokio::fs::metadata(&tmp_dest)
                .await
                .map(|m| m.len())
                .unwrap_or(0)
        } else {
            let _ = tokio::fs::remove_file(&tmp_dest).await;
            0
        };
        let mut req = client.get(url);
        if allow_range_resume && have > 0 && have < max_bytes {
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

        let known_total = resp.content_length().map(|cl| offset.saturating_add(cl));
        if let Some(total) = known_total
            && total > max_bytes
        {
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
                    drop(file);
                    if !allow_range_resume {
                        let _ = tokio::fs::remove_file(&tmp_dest).await;
                    }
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
                    // For chunked responses with unknown Content-Length, pass `0` as `bytes_total`
                    // so progress subscribers do not falsely log completion on every chunk.
                    on_chunk(written, known_total.unwrap_or(0));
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
            VerifyMode::GzipDecompressedSha256 {
                expected,
                max_uncompressed,
            } => {
                let p = tmp_dest.clone();
                let exp_owned = expected.to_string();
                match tokio::task::spawn_blocking(move || {
                    verify_gzip_decompressed_sha256(&p, &exp_owned, max_uncompressed)
                })
                .await
                .map_err(|e| std::io::Error::other(e.to_string()))?
                {
                    Ok(sha) => sha,
                    Err(reason) => {
                        let _ = tokio::fs::remove_file(&tmp_dest).await;
                        errors.push(format!("{url}: {reason}"));
                        last_mismatch = Some((expected.to_ascii_lowercase(), reason));
                        continue;
                    }
                }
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
            VerifyMode::OstreeCommitMeta => {
                let p = tmp_dest.clone();
                match tokio::task::spawn_blocking(move || {
                    verify_ostree_commitmeta_file(&p, max_bytes)
                })
                .await
                .map_err(|e| std::io::Error::other(e.to_string()))?
                {
                    Ok(sha) => sha,
                    Err(reason) => {
                        let _ = tokio::fs::remove_file(&tmp_dest).await;
                        errors.push(format!("{url}: {reason}"));
                        continue;
                    }
                }
            }
            VerifyMode::OstreeDeltaIndex { commit_hex } => {
                let p = tmp_dest.clone();
                let commit_owned = commit_hex.to_string();
                match tokio::task::spawn_blocking(move || {
                    verify_ostree_delta_index_file(&p, &commit_owned, max_bytes)
                })
                .await
                .map_err(|e| std::io::Error::other(e.to_string()))?
                {
                    Ok(sha) => sha,
                    Err(reason) => {
                        let _ = tokio::fs::remove_file(&tmp_dest).await;
                        errors.push(format!("{url}: {reason}"));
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

fn sanitized_app_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect()
}

/// Download & verify all direct `.deb`/`.rpm` vendor installers into `cache_root/direct/`
/// and hard-link/copy them into `stage_dir/direct/`.
pub(super) async fn stage_direct_packages(
    client: &reqwest::Client,
    direct_jobs: &[DirectPackageJob],
    approx_total: usize,
    cache_root: &Path,
    stage_dir: &Path,
    cancel_flag: Option<&AtomicBool>,
    on_event: &mut impl FnMut(OfflineCacheEvent),
) -> Result<(Vec<StagedDirectPackage>, u64), DownloadError> {
    let mut staged = Vec::new();
    let mut total_bytes = 0u64;

    for (idx, job) in direct_jobs.iter().enumerate() {
        let safe_id = sanitized_app_id(&job.app_id);
        let url_tag = hex::encode(&Sha256::digest(job.url.as_bytes())[..6]);
        let cache_file = cache_root
            .join("direct")
            .join(format!("{safe_id}-{url_tag}.{}", job.ext));
        let filename = format!("{safe_id}.{}", job.ext);
        let stage_file = stage_dir.join("direct").join(&filename);

        let verify = match job.sha256.as_deref() {
            Some(sha) => VerifyMode::RawSha256(sha),
            None => VerifyMode::None,
        };
        let freshness = if job.sha256.is_some() {
            CacheFreshness::ContentAddressed
        } else {
            CacheFreshness::FloatingDirect {
                ttl_secs: FLOATING_DIRECT_TTL_SECS,
            }
        };

        let label = format!("direct:{filename}");
        let (verified_sha, _) = download_verified_file(
            client,
            &VerifiedFileRequest {
                urls: std::slice::from_ref(&job.url),
                cache_dest: &cache_file,
                verify,
                freshness,
                magic_ext: Some(job.ext),
                max_bytes: MAX_ASSET_BYTES,
                cancel_flag,
            },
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
        staged.push(StagedDirectPackage {
            app_id: job.app_id.clone(),
            filename,
            sha256: verified_sha,
            size_bytes: sz,
        });
    }

    Ok((staged, total_bytes))
}
