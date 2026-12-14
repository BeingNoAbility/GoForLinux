//! # gfl-download
//!
//! Downloads an official ISO from the fastest mirror, resuming partial files and switching
//! to the next mirror when one fails, stalls or crawls. The SHA-256 is computed while
//! streaming and must match a hash from the signed catalog or the **official** checksum
//! file; mirrors are never trusted for integrity.

pub mod gvariant;
pub mod offline_cache;

pub use gvariant::is_safe_ostree_ref;
pub use offline_cache::{
    MAX_OSTREE_META_BYTES, OfflineCacheDirectEntry, OfflineCacheEvent, OfflineCacheManifest,
    OfflineCacheStatus, StagedDirectPackage, clear_offline_cache_dir, inspect_offline_cache_dir,
    intent_has_offline_bundle_targets, prefetch_offline_bundle,
};

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt;
use gfl_http::{
    is_captive_html, is_sha256_hex, join_url, read_bounded_bytes, response_content_type,
};
use gfl_schema::IsoSpec;
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Maximum size (4 MiB) of an official `SHA256SUMS` / `CHECKSUM` document.
const MAX_CHECKSUM_DOC_BYTES: usize = 4 * 1024 * 1024;
/// Poll interval used so cancellation aborts even a stalled mirror within <= 150 ms.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(150);

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("no mirror could deliver the file: {0}")]
    AllMirrorsFailed(String),
    #[error("checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("could not obtain the official checksum: {0}")]
    Checksum(String),
    #[error("operation cancelled by user")]
    Cancelled,
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct DownloadOptions {
    /// Abort a mirror if no bytes arrive for this long, and use it as the speed window.
    pub stall_timeout: Duration,
    /// Abort a mirror whose average speed over one window is below this (bytes/s).
    pub min_speed_bps: u64,
    /// Attempts per mirror before moving on (resumes between attempts).
    pub attempts_per_mirror: usize,
    /// Pre-verified multi-part chunk list `(relative_part_path, sha256)` parsed from the
    /// Minisign-verified `SHA256SUMS` document. When `Some`, multipart fallback uses these
    /// verified entries directly without re-fetching an unverified `SHA256SUMS`.
    pub pre_resolved_multipart: Option<Vec<(String, String)>>,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            stall_timeout: Duration::from_secs(20),
            min_speed_bps: 30 * 1024,
            attempts_per_mirror: 2,
            pre_resolved_multipart: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DownloadEvent {
    MirrorStarted {
        url: String,
        resume_from: u64,
    },
    Progress {
        downloaded: u64,
        total: u64,
        speed_bps: Option<u64>,
        eta_secs: Option<u64>,
    },
    MirrorFailed {
        url: String,
        reason: String,
    },
    Verified {
        sha256: String,
    },
}

pub(crate) fn is_cancelled(flag: Option<&AtomicBool>) -> bool {
    flag.is_some_and(|f| f.load(Ordering::Relaxed))
}

pub(crate) fn is_fatal_io_error(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::StorageFull
            | std::io::ErrorKind::PermissionDenied
            | std::io::ErrorKind::ReadOnlyFilesystem
    ) || matches!(err.raw_os_error(), Some(28 | 112))
}

/// Extract the SHA-256 for `filename` from a GNU (`<hash> *name`) or BSD
/// (`SHA256 (name) = <hash>`, used by Fedora `CHECKSUM`) checksum file.
/// PGP clear-sign armour around the content is ignored.
pub fn parse_checksum_file(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("SHA256 (") {
            if let Some((name, hash)) = rest.split_once(") = ")
                && name == filename
                && is_sha256_hex(hash.trim())
            {
                return Some(hash.trim().to_ascii_lowercase());
            }
            continue;
        }
        let mut parts = line.split_whitespace();
        if let (Some(hash), Some(name)) = (parts.next(), parts.next()) {
            let name = name.trim_start_matches('*');
            if name == filename && is_sha256_hex(hash) {
                return Some(hash.to_ascii_lowercase());
            }
        }
    }
    None
}

/// Extract ordered multi-part chunk checksums (`<filename>.part00`, `<filename>.part01`, ...)
/// from a `SHA256SUMS` / `CHECKSUM` document when an artifact larger than GitHub Releases'
/// 2 GiB single-asset limit is published as `<1.9 GiB` byte chunks alongside its full SHA-256.
///
/// Returns `(relative_part_path, expected_sha256)` in contiguous `0..N` order, or an empty
/// vector when no contiguous `0..N` split sequence exists.
pub fn parse_multipart_checksums(
    text: &str,
    filename: &str,
    relative_path: &str,
) -> Vec<(String, String)> {
    let prefix = format!("{filename}.part");
    let rel_dir = relative_path
        .rsplit_once('/')
        .map(|(dir, _)| dir)
        .unwrap_or("");
    let mut by_index: BTreeMap<usize, (String, String)> = BTreeMap::new();

    for line in text.lines() {
        let line = line.trim();
        let (name_raw, hash_raw) = if let Some(rest) = line.strip_prefix("SHA256 (") {
            let Some((n, h)) = rest.split_once(") = ") else {
                continue;
            };
            (n.trim(), h.trim())
        } else {
            let mut parts = line.split_whitespace();
            let (Some(h), Some(n)) = (parts.next(), parts.next()) else {
                continue;
            };
            (n.trim_start_matches('*'), h)
        };
        if !is_sha256_hex(hash_raw) {
            continue;
        }
        let base_name = name_raw.rsplit('/').next().unwrap_or(name_raw);
        let Some(idx_str) = base_name.strip_prefix(&prefix) else {
            continue;
        };
        if idx_str.is_empty() || !idx_str.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Ok(idx) = idx_str.parse::<usize>() else {
            continue;
        };
        let part_rel = if rel_dir.is_empty() {
            base_name.to_string()
        } else {
            format!("{rel_dir}/{base_name}")
        };
        by_index.insert(idx, (part_rel, hash_raw.to_ascii_lowercase()));
    }

    if by_index.is_empty() {
        return Vec::new();
    }
    let mut ordered = Vec::with_capacity(by_index.len());
    for expected_idx in 0..by_index.len() {
        let Some(entry) = by_index.remove(&expected_idx) else {
            return Vec::new();
        };
        ordered.push(entry);
    }
    ordered
}

async fn fetch_checksum_document_bytes(
    client: &reqwest::Client,
    checksum_url: &str,
) -> Result<Vec<u8>, DownloadError> {
    let resp = client
        .get(checksum_url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;
    read_bounded_bytes(resp, MAX_CHECKSUM_DOC_BYTES, true, None, None)
        .await
        .map_err(|e| DownloadError::Checksum(e.to_string()))
}

async fn fetch_checksum_document(
    client: &reqwest::Client,
    checksum_url: &str,
) -> Result<String, DownloadError> {
    let raw = fetch_checksum_document_bytes(client, checksum_url).await?;
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

fn verify_minisig_any(
    data: &[u8],
    sig_str: &str,
    trusted_pubkeys: &[&str],
) -> Result<(), DownloadError> {
    let sig = minisign_verify::Signature::decode(sig_str)
        .map_err(|e| DownloadError::Checksum(format!("bad checksum minisig: {e}")))?;
    let mut last_err = String::from("no trusted key matched checksum signature");
    for pk_b64 in trusted_pubkeys {
        let pk = match minisign_verify::PublicKey::from_base64(pk_b64) {
            Ok(pk) => pk,
            Err(e) => {
                last_err = format!("bad public key: {e}");
                continue;
            }
        };
        match pk.verify(data, &sig, false) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(DownloadError::Checksum(format!(
        "checksum signature verification failed: {last_err}"
    )))
}

/// The trusted SHA-256: pinned in the (signed) catalog, else fetched from the official host.
pub async fn resolve_expected_sha256(
    client: &reqwest::Client,
    iso: &IsoSpec,
) -> Result<String, DownloadError> {
    resolve_expected_sha256_verified(client, iso, &[], false).await
}

/// Verified SHA-256 digest and optional multi-part chunk hashes resolved from the same
/// (Minisign-verified when configured) checksum document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedChecksum {
    pub sha256: String,
    pub multipart_parts: Vec<(String, String)>,
}

/// Like [`resolve_expected_sha256_verified`], returning both the full artifact SHA-256 and any
/// contiguous `.partNN` multi-part chunk hashes extracted from the **same verified** checksum
/// document so callers never re-fetch an unverified `SHA256SUMS` on single-file HTTP 404.
pub async fn resolve_expected_checksum_verified(
    client: &reqwest::Client,
    iso: &IsoSpec,
    trusted_pubkeys: &[&str],
    require_signature: bool,
) -> Result<ResolvedChecksum, DownloadError> {
    if let Some(h) = &iso.sha256 {
        if !is_sha256_hex(h) {
            return Err(DownloadError::Checksum(format!(
                "catalog hash `{h}` is not SHA-256"
            )));
        }
        return Ok(ResolvedChecksum {
            sha256: h.to_ascii_lowercase(),
            multipart_parts: Vec::new(),
        });
    }
    let raw = fetch_checksum_document_bytes(client, &iso.checksum_url).await?;
    if !trusted_pubkeys.is_empty() {
        let sig_url = format!("{}.minisig", iso.checksum_url);
        let sig_resp = client
            .get(&sig_url)
            .timeout(Duration::from_secs(15))
            .send()
            .await;
        match sig_resp {
            Ok(r) if r.status().is_success() => {
                let sig_bytes = read_bounded_bytes(r, 64 * 1024, true, None, None)
                    .await
                    .map_err(|e| DownloadError::Checksum(e.to_string()))?;
                let sig_str = std::str::from_utf8(&sig_bytes).map_err(|_| {
                    DownloadError::Checksum("checksum minisig is not valid UTF-8".into())
                })?;
                verify_minisig_any(&raw, sig_str, trusted_pubkeys)?;
            }
            Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND && !require_signature => {
                tracing::debug!(
                    sig_url,
                    "detached checksum minisig not published; relying on HTTPS"
                );
            }
            Ok(r) => {
                if require_signature {
                    return Err(DownloadError::Checksum(format!(
                        "required checksum signature `{sig_url}` returned HTTP {} (set GFL_TOGO_MINISIGN_KEY in CI to publish `.minisig`)",
                        r.status().as_u16()
                    )));
                }
            }
            Err(e) => {
                if require_signature {
                    return Err(DownloadError::Checksum(format!(
                        "required checksum signature `{sig_url}` unavailable: {e}"
                    )));
                }
            }
        }
    }
    let text = String::from_utf8_lossy(&raw);
    let sha256 = parse_checksum_file(&text, &iso.filename).ok_or_else(|| {
        DownloadError::Checksum(format!(
            "{} not listed in {}",
            iso.filename, iso.checksum_url
        ))
    })?;
    let multipart_parts = parse_multipart_checksums(&text, &iso.filename, &iso.relative_path);
    Ok(ResolvedChecksum {
        sha256,
        multipart_parts,
    })
}

/// Like [`resolve_expected_sha256`], and when `trusted_pubkeys` is non-empty also fetches and
/// cryptographically verifies `<checksum_url>.minisig` if published (or fails closed when
/// `require_signature` is `true` and the `.minisig` is absent).
pub async fn resolve_expected_sha256_verified(
    client: &reqwest::Client,
    iso: &IsoSpec,
    trusted_pubkeys: &[&str],
    require_signature: bool,
) -> Result<String, DownloadError> {
    resolve_expected_checksum_verified(client, iso, trusted_pubkeys, require_signature)
        .await
        .map(|r| r.sha256)
}

/// Stream a local file through SHA-256 (for user-supplied ISOs).
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Stream a local file through SHA-256 while checking `cancel_flag` every 1 MiB chunk.
pub fn sha256_file_cancellable(
    path: &Path,
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, DownloadError> {
    if is_cancelled(cancel_flag) {
        return Err(DownloadError::Cancelled);
    }
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if is_cancelled(cancel_flag) {
            return Err(DownloadError::Cancelled);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn verify_local_iso(path: &Path, expected_sha256: &str) -> Result<(), DownloadError> {
    let actual = sha256_file(path)?;
    if actual.eq_ignore_ascii_case(expected_sha256) {
        Ok(())
    } else {
        Err(DownloadError::ChecksumMismatch {
            expected: expected_sha256.to_ascii_lowercase(),
            actual,
        })
    }
}

enum AttemptError {
    /// Keep the partial data and try again / next mirror.
    Retryable(String),
    /// Partial data is unusable (HTTP 416 / corrupted range); delete `.part` and restart.
    Restart(String),
    /// Non-retryable local I/O error (e.g. disk full / permission denied).
    FatalIo(std::io::Error),
    /// User requested cancellation; preserve `.part` for resume and abort immediately.
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParsedContentRange {
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) total: Option<u64>,
}

pub(crate) fn parse_content_range(resp: &reqwest::Response) -> Option<ParsedContentRange> {
    let val = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)?
        .to_str()
        .ok()?;
    let rest = val.trim().strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    let (start_str, end_str) = range_part.split_once('-')?;
    let start = start_str.trim().parse::<u64>().ok()?;
    let end = end_str.trim().parse::<u64>().ok()?;
    if start > end {
        return None;
    }
    let total = match total_part.trim() {
        "*" => None,
        t => Some(t.parse::<u64>().ok()?),
    };
    Some(ParsedContentRange { start, end, total })
}

/// Wait on `fut` with `timeout_dur`, waking every [`CANCEL_POLL_INTERVAL`] to check `cancel_flag`.
pub(crate) async fn await_with_stall_and_cancel<F, T>(
    fut: F,
    timeout_dur: Duration,
    cancel_flag: Option<&AtomicBool>,
) -> Result<Result<T, ()>, ()>
where
    F: std::future::Future<Output = T>,
{
    tokio::pin!(fut);
    let deadline = tokio::time::Instant::now() + timeout_dur;
    loop {
        if is_cancelled(cancel_flag) {
            return Err(());
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Ok(Err(()));
        }
        let step = (deadline - now).min(CANCEL_POLL_INTERVAL);
        if let Ok(val) = tokio::time::timeout(step, &mut fut).await {
            return Ok(Ok(val));
        }
    }
}

/// Download `iso` to `dest`, trying `mirror_bases` in order (fastest first).
///
/// If `dest` already exists on disk and matches `expected_sha256`, returns immediately
/// without re-downloading. Otherwise, a `<dest>.part` file is resumed across attempts
/// *and* across mirrors; the final file only appears at `dest` after the hash matches.
///
/// When a single-file asset returns `HTTP 404` because the release artifact was split into
/// `<1.9 GiB` chunks (`<filename>.part00`, `<filename>.part01`, ...) listed in `iso.checksum_url`,
/// each chunk is transparently downloaded, SHA-256 verified, and streamed into `<dest>.part`
/// before verifying the full reassembled `expected_sha256`.
pub async fn download_iso_with_fallback(
    client: &reqwest::Client,
    iso: &IsoSpec,
    mirror_bases: &[String],
    dest: &Path,
    expected_sha256: &str,
    opts: &DownloadOptions,
    on_event: impl FnMut(DownloadEvent),
) -> Result<PathBuf, DownloadError> {
    download_iso_with_fallback_cancellable(
        client,
        iso,
        mirror_bases,
        dest,
        expected_sha256,
        opts,
        None,
        on_event,
    )
    .await
}

/// Cancellable variant of [`download_iso_with_fallback`]. When `cancel_flag` becomes `true`,
/// the active HTTP stream or SHA-256 verification aborts cleanly while keeping `<dest>.part`
/// intact on disk so the next build resumes without losing downloaded bytes.
#[allow(clippy::too_many_arguments)]
pub async fn download_iso_with_fallback_cancellable(
    client: &reqwest::Client,
    iso: &IsoSpec,
    mirror_bases: &[String],
    dest: &Path,
    expected_sha256: &str,
    opts: &DownloadOptions,
    cancel_flag: Option<Arc<AtomicBool>>,
    mut on_event: impl FnMut(DownloadEvent),
) -> Result<PathBuf, DownloadError> {
    if !is_sha256_hex(expected_sha256) {
        return Err(DownloadError::Checksum(
            "expected hash is not SHA-256".into(),
        ));
    }
    if is_cancelled(cancel_flag.as_deref()) {
        return Err(DownloadError::Cancelled);
    }

    // Fast path: reuse an already-verified destination ISO/To-Go image in cache.
    // For rolling-checksum assets (`iso.sha256.is_none()`, e.g. Bazzite or monthly To-Go rebuilds),
    // catalog `size_bytes` is only an estimate, so always verify any non-empty cached file by SHA-256.
    if let Ok(meta) = tokio::fs::metadata(dest).await
        && meta.is_file()
        && meta.len() > 0
        && (iso.size_bytes == 0 || iso.sha256.is_none() || meta.len() == iso.size_bytes)
    {
        let dest_clone = dest.to_path_buf();
        let cancel_clone = cancel_flag.clone();
        match tokio::task::spawn_blocking(move || {
            sha256_file_cancellable(&dest_clone, cancel_clone.as_deref())
        })
        .await
        {
            Ok(Err(DownloadError::Cancelled)) => return Err(DownloadError::Cancelled),
            Ok(Ok(existing_sha)) if existing_sha.eq_ignore_ascii_case(expected_sha256) => {
                on_event(DownloadEvent::Progress {
                    downloaded: meta.len(),
                    total: meta.len(),
                    speed_bps: None,
                    eta_secs: Some(0),
                });
                on_event(DownloadEvent::Verified {
                    sha256: existing_sha,
                });
                return Ok(dest.to_path_buf());
            }
            _ => {}
        }
    }

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let dest_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.iso");
    let part = dest.with_file_name(format!("{dest_name}.part"));
    let mut failures: Vec<String> = Vec::new();
    let mut cached_multipart: Option<Vec<(String, String)>> = opts.pre_resolved_multipart.clone();

    for base in mirror_bases {
        let url = join_url(base, &iso.relative_path);
        for _ in 0..opts.attempts_per_mirror.max(1) {
            if is_cancelled(cancel_flag.as_deref()) {
                return Err(DownloadError::Cancelled);
            }
            match attempt(
                client,
                &url,
                &part,
                iso.size_bytes,
                opts,
                cancel_flag.as_deref(),
                &mut on_event,
            )
            .await
            {
                Ok(streamed_sha) => {
                    let actual = match streamed_sha {
                        Some(sha) => sha,
                        None => {
                            let cancel_for_hash = cancel_flag.clone();
                            tokio::task::spawn_blocking({
                                let part = part.clone();
                                move || sha256_file_cancellable(&part, cancel_for_hash.as_deref())
                            })
                            .await
                            .map_err(|e| std::io::Error::other(e.to_string()))??
                        }
                    };
                    if actual.eq_ignore_ascii_case(expected_sha256) {
                        tokio::fs::rename(&part, dest).await?;
                        on_event(DownloadEvent::Verified { sha256: actual });
                        return Ok(dest.to_path_buf());
                    }
                    let _ = tokio::fs::remove_file(&part).await;
                    let reason = format!("checksum mismatch (got {actual})");
                    on_event(DownloadEvent::MirrorFailed {
                        url: url.clone(),
                        reason: reason.clone(),
                    });
                    failures.push(format!("{url}: {reason}"));
                    break;
                }
                Err(AttemptError::Cancelled) => return Err(DownloadError::Cancelled),
                Err(AttemptError::FatalIo(io_err)) => return Err(DownloadError::Io(io_err)),
                Err(AttemptError::Retryable(reason)) => {
                    // Check if single-file HTTP 404 is actually a multi-part (<2 GiB/chunk) release artifact.
                    if reason == "HTTP 404" && !iso.checksum_url.is_empty() {
                        if cached_multipart.is_none() {
                            cached_multipart = Some(
                                fetch_checksum_document(client, &iso.checksum_url)
                                    .await
                                    .map(|doc| {
                                        parse_multipart_checksums(
                                            &doc,
                                            &iso.filename,
                                            &iso.relative_path,
                                        )
                                    })
                                    .unwrap_or_default(),
                            );
                        }
                        if let Some(parts) = cached_multipart.as_deref()
                            && !parts.is_empty()
                        {
                            match download_multipart_from_mirror(
                                client,
                                base,
                                parts,
                                dest,
                                &part,
                                iso.size_bytes,
                                expected_sha256,
                                opts,
                                cancel_flag.clone(),
                                &mut on_event,
                            )
                            .await
                            {
                                Ok(done_path) => return Ok(done_path),
                                Err(DownloadError::Cancelled) => {
                                    return Err(DownloadError::Cancelled);
                                }
                                Err(e) => {
                                    let mp_reason = format!("multipart download failed: {e}");
                                    on_event(DownloadEvent::MirrorFailed {
                                        url: url.clone(),
                                        reason: mp_reason.clone(),
                                    });
                                    failures.push(format!("{url}: {mp_reason}"));
                                    break;
                                }
                            }
                        }
                    }
                    on_event(DownloadEvent::MirrorFailed {
                        url: url.clone(),
                        reason: reason.clone(),
                    });
                    failures.push(format!("{url}: {reason}"));
                }
                Err(AttemptError::Restart(reason)) => {
                    let _ = tokio::fs::remove_file(&part).await;
                    on_event(DownloadEvent::MirrorFailed {
                        url: url.clone(),
                        reason: reason.clone(),
                    });
                    failures.push(format!("{url}: {reason}"));
                }
            }
        }
    }
    Err(DownloadError::AllMirrorsFailed(failures.join("; ")))
}

#[derive(Debug, Default)]
struct MultipartResumeState {
    completed_parts: usize,
    assembled_bytes: u64,
    part_hashes: Vec<String>,
}

fn parse_multipart_state(raw: &str) -> Option<MultipartResumeState> {
    let mut lines = raw.lines();
    let header = lines.next()?.trim();
    let (count_str, bytes_str) = header.split_once(':')?;
    let completed_parts = count_str.parse::<usize>().ok()?;
    let assembled_bytes = bytes_str.parse::<u64>().ok()?;
    let mut part_hashes = Vec::with_capacity(completed_parts);
    for l in lines {
        let h = l.trim();
        if !h.is_empty() {
            part_hashes.push(h.to_ascii_lowercase());
        }
    }
    if part_hashes.len() != completed_parts {
        return None;
    }
    Some(MultipartResumeState {
        completed_parts,
        assembled_bytes,
        part_hashes,
    })
}

fn serialize_multipart_state(st: &MultipartResumeState) -> String {
    let mut out = format!("{}:{}\n", st.completed_parts, st.assembled_bytes);
    for h in &st.part_hashes {
        out.push_str(h);
        out.push('\n');
    }
    out
}

#[allow(clippy::too_many_arguments)]
async fn download_multipart_from_mirror(
    client: &reqwest::Client,
    base: &str,
    parts: &[(String, String)],
    dest: &Path,
    assembled_part: &Path,
    expected_total_hint: u64,
    expected_full_sha256: &str,
    opts: &DownloadOptions,
    cancel_flag: Option<Arc<AtomicBool>>,
    on_event: &mut impl FnMut(DownloadEvent),
) -> Result<PathBuf, DownloadError> {
    let dest_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.iso");
    let state_path = dest.with_file_name(format!("{dest_name}.parts.state"));
    let chunk_tmp = dest.with_file_name(format!("{dest_name}.chunk.part"));

    // Validate existing assembled partial file against recorded verified chunks so resumes
    // never re-download already-verified 1.9 GiB parts. If an earlier append was interrupted
    // mid-chunk (`meta.len() > st.assembled_bytes`), truncate cleanly back to the last verified
    // chunk boundary instead of discarding gigabytes of valid prior parts.
    let mut state = match (
        tokio::fs::read_to_string(&state_path).await,
        tokio::fs::metadata(assembled_part).await,
    ) {
        (Ok(raw), Ok(meta)) => match parse_multipart_state(&raw) {
            Some(st)
                if st.completed_parts <= parts.len()
                    && meta.len() >= st.assembled_bytes
                    && st
                        .part_hashes
                        .iter()
                        .zip(parts.iter().map(|(_, sha)| sha))
                        .all(|(got, want)| got.eq_ignore_ascii_case(want)) =>
            {
                if meta.len() > st.assembled_bytes {
                    let f = tokio::fs::OpenOptions::new()
                        .write(true)
                        .open(assembled_part)
                        .await?;
                    f.set_len(st.assembled_bytes).await?;
                }
                st
            }
            _ => MultipartResumeState::default(),
        },
        _ => MultipartResumeState::default(),
    };

    if state.completed_parts == 0 {
        let _ = tokio::fs::remove_file(assembled_part).await;
        let _ = tokio::fs::remove_file(&state_path).await;
    }

    // When assembling from part 0, hash chunks as they are appended so we skip a redundant
    // multi-GB full-file disk pass at the end.
    let mut streaming_full_hasher: Option<Sha256> = (state.completed_parts == 0).then(Sha256::new);

    for (idx, (part_rel, part_expected_sha)) in parts.iter().enumerate().skip(state.completed_parts)
    {
        let part_url = join_url(base, part_rel);
        let base_bytes = state.assembled_bytes;
        let remaining_parts = (parts.len() - idx) as u64;
        let mut chunk_ok = false;
        let mut last_err = String::new();

        for _ in 0..opts.attempts_per_mirror.max(1) {
            if is_cancelled(cancel_flag.as_deref()) {
                return Err(DownloadError::Cancelled);
            }
            let mut map_event = |ev: DownloadEvent| match ev {
                DownloadEvent::MirrorStarted { url, resume_from } => {
                    on_event(DownloadEvent::MirrorStarted {
                        url,
                        resume_from: base_bytes + resume_from,
                    });
                }
                DownloadEvent::Progress {
                    downloaded,
                    total: chunk_total,
                    speed_bps,
                    eta_secs: _,
                } => {
                    let overall_downloaded = base_bytes + downloaded;
                    let est_total = if expected_total_hint > overall_downloaded {
                        expected_total_hint
                    } else if chunk_total > 0 {
                        base_bytes + chunk_total.saturating_mul(remaining_parts)
                    } else {
                        0
                    };
                    let eta_secs = match speed_bps {
                        Some(bps) if bps > 0 && est_total > overall_downloaded => {
                            Some((est_total - overall_downloaded).div_ceil(bps))
                        }
                        Some(_) if est_total > 0 => Some(0),
                        _ => None,
                    };
                    on_event(DownloadEvent::Progress {
                        downloaded: overall_downloaded,
                        total: est_total,
                        speed_bps,
                        eta_secs,
                    });
                }
                other => on_event(other),
            };

            match attempt(
                client,
                &part_url,
                &chunk_tmp,
                0,
                opts,
                cancel_flag.as_deref(),
                &mut map_event,
            )
            .await
            {
                Ok(streamed_chunk_sha) => {
                    let actual_chunk_sha = match streamed_chunk_sha {
                        Some(sha) => sha,
                        None => {
                            let cancel_for_hash = cancel_flag.clone();
                            let chunk_path = chunk_tmp.clone();
                            tokio::task::spawn_blocking(move || {
                                sha256_file_cancellable(&chunk_path, cancel_for_hash.as_deref())
                            })
                            .await
                            .map_err(|e| std::io::Error::other(e.to_string()))??
                        }
                    };

                    if actual_chunk_sha.eq_ignore_ascii_case(part_expected_sha) {
                        chunk_ok = true;
                        break;
                    }
                    let _ = tokio::fs::remove_file(&chunk_tmp).await;
                    last_err = format!(
                        "part {idx:02} checksum mismatch (expected {part_expected_sha}, got {actual_chunk_sha})"
                    );
                    on_event(DownloadEvent::MirrorFailed {
                        url: part_url.clone(),
                        reason: last_err.clone(),
                    });
                }
                Err(AttemptError::Cancelled) => return Err(DownloadError::Cancelled),
                Err(AttemptError::FatalIo(io_err)) => return Err(DownloadError::Io(io_err)),
                Err(AttemptError::Retryable(reason)) => {
                    last_err = reason.clone();
                    on_event(DownloadEvent::MirrorFailed {
                        url: part_url.clone(),
                        reason,
                    });
                }
                Err(AttemptError::Restart(reason)) => {
                    let _ = tokio::fs::remove_file(&chunk_tmp).await;
                    last_err = reason.clone();
                    on_event(DownloadEvent::MirrorFailed {
                        url: part_url.clone(),
                        reason,
                    });
                }
            }
        }

        if !chunk_ok {
            return Err(DownloadError::AllMirrorsFailed(format!(
                "{part_url}: {last_err}"
            )));
        }

        // Append verified chunk into `assembled_part` and delete `chunk_tmp` immediately so
        // peak extra disk space stays <= 1 chunk (~1.9 GiB).
        let mut src = tokio::fs::File::open(&chunk_tmp).await?;
        let mut dst = if idx == 0 && state.assembled_bytes == 0 {
            tokio::fs::File::create(assembled_part).await?
        } else {
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(assembled_part)
                .await?
        };
        let mut buf = vec![0u8; 1 << 20];
        let mut appended: u64 = 0;
        loop {
            if is_cancelled(cancel_flag.as_deref()) {
                let _ = dst.flush().await;
                let _ = dst.set_len(state.assembled_bytes).await;
                return Err(DownloadError::Cancelled);
            }
            let n = src.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n]).await?;
            if let Some(h) = streaming_full_hasher.as_mut() {
                h.update(&buf[..n]);
            }
            appended += n as u64;
        }
        dst.flush().await?;
        drop(dst);
        drop(src);
        let _ = tokio::fs::remove_file(&chunk_tmp).await;

        state.completed_parts = idx + 1;
        state.assembled_bytes += appended;
        state.part_hashes.push(part_expected_sha.clone());
        tokio::fs::write(&state_path, serialize_multipart_state(&state)).await?;
    }

    let full_actual = match streaming_full_hasher {
        Some(h) => hex::encode(h.finalize()),
        None => {
            let cancel_for_full = cancel_flag.clone();
            let assembled_clone = assembled_part.to_path_buf();
            tokio::task::spawn_blocking(move || {
                sha256_file_cancellable(&assembled_clone, cancel_for_full.as_deref())
            })
            .await
            .map_err(|e| std::io::Error::other(e.to_string()))??
        }
    };

    let _ = tokio::fs::remove_file(&state_path).await;
    if !full_actual.eq_ignore_ascii_case(expected_full_sha256) {
        let _ = tokio::fs::remove_file(assembled_part).await;
        return Err(DownloadError::ChecksumMismatch {
            expected: expected_full_sha256.to_ascii_lowercase(),
            actual: full_actual,
        });
    }

    tokio::fs::rename(assembled_part, dest).await?;
    on_event(DownloadEvent::Progress {
        downloaded: state.assembled_bytes,
        total: state.assembled_bytes,
        speed_bps: None,
        eta_secs: Some(0),
    });
    on_event(DownloadEvent::Verified {
        sha256: full_actual,
    });
    Ok(dest.to_path_buf())
}

async fn attempt(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    expected_size: u64,
    opts: &DownloadOptions,
    cancel_flag: Option<&AtomicBool>,
    on_event: &mut impl FnMut(DownloadEvent),
) -> Result<Option<String>, AttemptError> {
    if is_cancelled(cancel_flag) {
        return Err(AttemptError::Cancelled);
    }
    let have = tokio::fs::metadata(part)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if expected_size > 0 && have == expected_size {
        return Ok(None);
    }
    if expected_size > 0 && have > expected_size {
        return Err(AttemptError::Restart(
            "partial file larger than expected".into(),
        ));
    }
    on_event(DownloadEvent::MirrorStarted {
        url: url.to_string(),
        resume_from: have,
    });

    let mut req = client.get(url);
    if have > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let send_res = await_with_stall_and_cancel(req.send(), opts.stall_timeout, cancel_flag)
        .await
        .map_err(|()| AttemptError::Cancelled)?;
    let resp = send_res
        .map_err(|()| AttemptError::Retryable("no response (timeout)".into()))?
        .map_err(|e| AttemptError::Retryable(e.to_string()))?;

    let content_type = response_content_type(&resp).map(str::to_string);
    if is_captive_html(content_type.as_deref(), &[]) {
        return Err(AttemptError::Retryable(
            "unexpected HTML Content-Type (captive portal or error page)".into(),
        ));
    }

    let status = resp.status().as_u16();
    let mut offset = match (have, status) {
        (0, 200) => {
            if expected_size > 0
                && let Some(cl) = resp.content_length()
                && cl != expected_size
            {
                return Err(AttemptError::Retryable(format!(
                    "HTTP 200 Content-Length {cl} != expected {expected_size}"
                )));
            }
            0
        }
        (h, 206) if h > 0 => {
            let Some(cr) = parse_content_range(&resp) else {
                return Err(AttemptError::Retryable(
                    "HTTP 206 missing valid Content-Range header".into(),
                ));
            };
            if expected_size > 0
                && let Some(total) = cr.total
                && total != expected_size
            {
                return Err(AttemptError::Retryable(format!(
                    "HTTP 206 Content-Range total {total} != expected {expected_size}"
                )));
            }
            if cr.start == h {
                h
            } else if cr.start == 0
                && (expected_size == 0 || resp.content_length() == Some(expected_size))
            {
                0
            } else {
                return Err(AttemptError::Retryable(format!(
                    "unexpected Content-Range start {} (requested {h})",
                    cr.start
                )));
            }
        }
        (h, 200) if h > 0 => {
            // Never truncate multi-GB `.part` progress if a captive portal or error proxy
            // responds with a tiny 200 HTML page instead of the full artifact.
            if expected_size > 0 && resp.content_length() != Some(expected_size) {
                return Err(AttemptError::Retryable(format!(
                    "HTTP 200 ignored Range with Content-Length {:?} (expected {expected_size})",
                    resp.content_length()
                )));
            }
            if expected_size == 0 && resp.content_length().is_some_and(|cl| cl < h) {
                return Err(AttemptError::Retryable(format!(
                    "HTTP 200 ignored Range with Content-Length {:?} smaller than resumed bytes {h}",
                    resp.content_length()
                )));
            }
            0
        }
        (h, 416) if h > 0 => {
            return Err(AttemptError::Restart(
                "HTTP 416 (stale partial file; restarting)".into(),
            ));
        }
        (_, code) => return Err(AttemptError::Retryable(format!("HTTP {code}"))),
    };
    let map_io = |e: std::io::Error| {
        if is_fatal_io_error(&e) {
            AttemptError::FatalIo(e)
        } else {
            AttemptError::Retryable(e.to_string())
        }
    };
    let mut file = if offset == 0 {
        tokio::fs::File::create(part).await
    } else {
        tokio::fs::OpenOptions::new().append(true).open(part).await
    }
    .map_err(map_io)?;

    let total = if expected_size > 0 {
        expected_size
    } else {
        offset + resp.content_length().unwrap_or(0)
    };
    let mut stream = resp.bytes_stream();
    let mut window_start = Instant::now();
    let mut window_bytes: u64 = 0;
    let mut last_report = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);

    let attempt_start = Instant::now();
    let initial_offset = offset;
    let mut rate_sample_start = Instant::now();
    let mut rate_sample_bytes: u64 = 0;
    let mut smoothed_bps: Option<f64> = None;
    let mut stream_hasher = (initial_offset == 0).then(Sha256::new);
    let mut head_sample: Vec<u8> = Vec::with_capacity(64);
    let mut checked_head = initial_offset > 0;

    loop {
        let next_res =
            await_with_stall_and_cancel(stream.next(), opts.stall_timeout, cancel_flag).await;
        let next = match next_res {
            Err(()) => {
                let _ = file.flush().await;
                return Err(AttemptError::Cancelled);
            }
            Ok(Err(())) => {
                let _ = file.flush().await;
                return Err(AttemptError::Retryable(format!(
                    "stalled for {:?}",
                    opts.stall_timeout
                )));
            }
            Ok(Ok(item)) => item,
        };
        let Some(chunk) = next else { break };
        let chunk = chunk.map_err(|e| AttemptError::Retryable(e.to_string()))?;
        if !checked_head {
            let take = (64 - head_sample.len()).min(chunk.len());
            head_sample.extend_from_slice(&chunk[..take]);
            if head_sample.len() >= 16 || chunk.is_empty() {
                checked_head = true;
                if is_captive_html(content_type.as_deref(), &head_sample) {
                    drop(file);
                    let _ = tokio::fs::remove_file(part).await;
                    return Err(AttemptError::Retryable(
                        "unexpected HTML response (captive portal or soft 404)".into(),
                    ));
                }
            }
        }
        file.write_all(&chunk).await.map_err(map_io)?;
        if let Some(h) = stream_hasher.as_mut() {
            h.update(&chunk);
        }
        let chunk_len = chunk.len() as u64;
        offset += chunk_len;
        window_bytes += chunk_len;
        rate_sample_bytes += chunk_len;

        if expected_size > 0 && offset > expected_size {
            return Err(AttemptError::Restart(
                "received more bytes than expected".into(),
            ));
        }
        if is_cancelled(cancel_flag) {
            let _ = file.flush().await;
            return Err(AttemptError::Cancelled);
        }

        let elapsed = window_start.elapsed();
        if elapsed >= opts.stall_timeout {
            let bps = (window_bytes as f64 / elapsed.as_secs_f64()) as u64;
            if bps < opts.min_speed_bps {
                file.flush().await.ok();
                return Err(AttemptError::Retryable(format!("too slow ({bps} B/s)")));
            }
            window_start = Instant::now();
            window_bytes = 0;
        }
        if last_report.elapsed() >= Duration::from_millis(200) {
            let sample_dt = rate_sample_start.elapsed().as_secs_f64();
            if sample_dt >= 0.05 && rate_sample_bytes > 0 {
                let inst_bps = rate_sample_bytes as f64 / sample_dt;
                smoothed_bps = Some(match smoothed_bps {
                    Some(prev) => 0.35 * inst_bps + 0.65 * prev,
                    None => inst_bps,
                });
                rate_sample_start = Instant::now();
                rate_sample_bytes = 0;
            } else if smoothed_bps.is_none() {
                let total_dt = attempt_start.elapsed().as_secs_f64();
                let gained = offset.saturating_sub(initial_offset);
                if total_dt >= 0.01 && gained > 0 {
                    smoothed_bps = Some(gained as f64 / total_dt);
                }
            }
            let speed_bps = smoothed_bps.map(|v| v.round() as u64).filter(|&v| v > 0);
            let eta_secs = match speed_bps {
                Some(bps) if total > offset => Some((total - offset).div_ceil(bps)),
                Some(_) if total > 0 => Some(0),
                _ => None,
            };

            on_event(DownloadEvent::Progress {
                downloaded: offset,
                total,
                speed_bps,
                eta_secs,
            });
            last_report = Instant::now();
        }
    }
    if !checked_head && is_captive_html(content_type.as_deref(), &head_sample) {
        drop(file);
        let _ = tokio::fs::remove_file(part).await;
        return Err(AttemptError::Retryable(
            "unexpected HTML response (captive portal or soft 404)".into(),
        ));
    }
    file.flush().await.map_err(map_io)?;

    let final_dt = attempt_start.elapsed().as_secs_f64();
    let final_gained = offset.saturating_sub(initial_offset);
    let final_bps = smoothed_bps
        .map(|v| v.round() as u64)
        .or_else(|| {
            (final_dt >= 0.001 && final_gained > 0).then(|| (final_gained as f64 / final_dt) as u64)
        })
        .filter(|&v| v > 0);

    on_event(DownloadEvent::Progress {
        downloaded: offset,
        total,
        speed_bps: final_bps,
        eta_secs: (total > 0 && offset >= total).then_some(0),
    });
    if expected_size > 0 && offset != expected_size {
        return Err(AttemptError::Retryable(format!(
            "connection closed early ({offset}/{expected_size} bytes)"
        )));
    }
    Ok(stream_hasher.map(|h| hex::encode(h.finalize())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn parses_gnu_and_bsd_checksums() {
        let gnu = "601e30fbf5d97759367c632e2c33630665039b7e2158fd068403da3ccf1bda1f *ubuntu-26.04.1-desktop-amd64.iso\n\
                   cc8a95cde20f6ced61a322420de00f10cc3c90ced545daa46cb9c1a117f1d927 *ubuntu-26.04.1-live-server-amd64.iso\n";
        assert_eq!(
            parse_checksum_file(gnu, "ubuntu-26.04.1-desktop-amd64.iso").as_deref(),
            Some("601e30fbf5d97759367c632e2c33630665039b7e2158fd068403da3ccf1bda1f")
        );
        let bsd = "-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n\n\
                   # Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso: 3543603200 bytes\n\
                   SHA256 (Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso) = 79703d9f3b21a4f7873f2874ec129d6511cb00a08532d8f9b36daacaa96e97a5\n\
                   -----BEGIN PGP SIGNATURE-----\n";
        assert_eq!(
            parse_checksum_file(bsd, "Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso").as_deref(),
            Some("79703d9f3b21a4f7873f2874ec129d6511cb00a08532d8f9b36daacaa96e97a5")
        );
        assert_eq!(parse_checksum_file(gnu, "missing.iso"), None);
    }

    #[test]
    fn parses_contiguous_multipart_checksums_and_rejects_gaps() {
        let doc = "\
831e8027dd32f9629f1235e7aa62be329cb79e71ac1abb16847fe7a0e319d0a7  gfl-togo-bazzite-kde-45-x86_64.raw.zst\n\
1111111111111111111111111111111111111111111111111111111111111111  gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00\n\
2222222222222222222222222222222222222222222222222222222222222222  gfl-togo-bazzite-kde-45-x86_64.raw.zst.part01\n\
3333333333333333333333333333333333333333333333333333333333333333  gfl-togo-bazzite-kde-45-x86_64.raw.zst.part02\n";
        let parts = parse_multipart_checksums(
            doc,
            "gfl-togo-bazzite-kde-45-x86_64.raw.zst",
            "togo/gfl-togo-bazzite-kde-45-x86_64.raw.zst",
        );
        assert_eq!(
            parts,
            vec![
                (
                    "togo/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00".to_string(),
                    "1111111111111111111111111111111111111111111111111111111111111111".to_string()
                ),
                (
                    "togo/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part01".to_string(),
                    "2222222222222222222222222222222222222222222222222222222222222222".to_string()
                ),
                (
                    "togo/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part02".to_string(),
                    "3333333333333333333333333333333333333333333333333333333333333333".to_string()
                ),
            ]
        );

        let gapped = "\
1111111111111111111111111111111111111111111111111111111111111111  img.raw.zst.part00\n\
3333333333333333333333333333333333333333333333333333333333333333  img.raw.zst.part02\n";
        assert!(parse_multipart_checksums(gapped, "img.raw.zst", "img.raw.zst").is_empty());
    }

    #[tokio::test]
    async fn downloads_and_verifies_multipart_release_assets_on_404() {
        let p0 = b"PART0_ZSTD_FRAME_BYTES_0123456789".to_vec();
        let p1 = b"PART1_ZSTD_FRAME_BYTES_ABCDEFGHIJ".to_vec();
        let p2 = b"PART2_TAIL_BYTES".to_vec();
        let mut full = Vec::new();
        full.extend_from_slice(&p0);
        full.extend_from_slice(&p1);
        full.extend_from_slice(&p2);

        let h_full = hex::encode(Sha256::digest(&full));
        let h0 = hex::encode(Sha256::digest(&p0));
        let h1 = hex::encode(Sha256::digest(&p1));
        let h2 = hex::encode(Sha256::digest(&p2));
        let sums = format!(
            "{h_full}  gfl-togo-test.raw.zst\n\
             {h0}  gfl-togo-test.raw.zst.part00\n\
             {h1}  gfl-togo-test.raw.zst.part01\n\
             {h2}  gfl-togo-test.raw.zst.part02\n"
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let sums_clone = sums.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let sums = sums_clone.clone();
                let (p0, p1, p2) = (p0.clone(), p1.clone(), p2.clone());
                tokio::spawn(async move {
                    let mut req_buf = vec![0u8; 4096];
                    let n = sock.read(&mut req_buf).await.unwrap_or(0);
                    let req_str = String::from_utf8_lossy(&req_buf[..n]);
                    let path = req_str
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");
                    let (status, body): (&str, Vec<u8>) = match path {
                        "/SHA256SUMS" => ("200 OK", sums.into_bytes()),
                        "/gfl-togo-test.raw.zst.part00" => ("200 OK", p0),
                        "/gfl-togo-test.raw.zst.part01" => ("200 OK", p1),
                        "/gfl-togo-test.raw.zst.part02" => ("200 OK", p2),
                        _ => ("404 Not Found", b"not found".to_vec()),
                    };
                    let hdr = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });

        let base = format!("http://{addr}");
        let iso = IsoSpec {
            filename: "gfl-togo-test.raw.zst".into(),
            size_bytes: 0,
            sha256: None,
            checksum_url: format!("{base}/SHA256SUMS"),
            relative_path: "gfl-togo-test.raw.zst".into(),
        };
        let client = reqwest::Client::new();
        let resolved = resolve_expected_sha256(&client, &iso).await.unwrap();
        assert_eq!(resolved, h_full);

        let tmp_dir =
            std::env::temp_dir().join(format!("gfl-mp-dl-{}-{}", std::process::id(), addr.port()));
        let dest = tmp_dir.join("gfl-togo-test.raw.zst");
        let mut verified_event = None;
        let out_path = download_iso_with_fallback(
            &client,
            &iso,
            std::slice::from_ref(&base),
            &dest,
            &resolved,
            &DownloadOptions::default(),
            |ev| {
                if let DownloadEvent::Verified { sha256 } = ev {
                    verified_event = Some(sha256);
                }
            },
        )
        .await
        .unwrap();

        server.abort();
        assert_eq!(out_path, dest);
        assert_eq!(std::fs::read(&dest).unwrap(), full);
        assert_eq!(verified_event.as_deref(), Some(h_full.as_str()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn sha256_file_cancellable_aborts_when_flagged() {
        let tmp = std::env::temp_dir().join(format!("gfl-sha-cancel-{}.bin", std::process::id()));
        std::fs::write(&tmp, vec![0x42u8; 2 * 1024 * 1024]).unwrap();
        let flag = AtomicBool::new(true);
        let res = sha256_file_cancellable(&tmp, Some(&flag));
        let _ = std::fs::remove_file(&tmp);
        assert!(matches!(res, Err(DownloadError::Cancelled)));
    }

    #[tokio::test]
    async fn resolve_expected_sha256_verified_enforces_minisig_when_required() {
        use gfl_testkit::{MockServer, Route};
        use minisign::{KeyAlgorithm, KeyPair};
        use std::io::Cursor;

        let kp_trusted = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let kp_rogue = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let trusted_pk = kp_trusted.pk.to_base64();
        let hash = "a".repeat(64);
        let sums = format!("{hash}  gfl-togo-ubuntu-26.04-amd64.raw.zst\n");

        let valid_sig = minisign::sign(
            Some(&kp_trusted.pk),
            &kp_trusted.sk,
            Cursor::new(sums.as_bytes()),
            Some("test valid"),
            None,
        )
        .unwrap()
        .into_string();
        let rogue_sig = minisign::sign(
            Some(&kp_rogue.pk),
            &kp_rogue.sk,
            Cursor::new(sums.as_bytes()),
            Some("test rogue"),
            None,
        )
        .unwrap()
        .into_string();

        let client = reqwest::Client::new();

        // 1. Missing .minisig MUST fail closed when require_signature == true.
        let srv_unsigned = MockServer::start([("/SHA256SUMS", Route::ok(sums.clone()))]).await;
        let iso_unsigned = IsoSpec {
            filename: "gfl-togo-ubuntu-26.04-amd64.raw.zst".into(),
            size_bytes: 0,
            sha256: None,
            checksum_url: srv_unsigned.url("/SHA256SUMS"),
            relative_path: "gfl-togo-ubuntu-26.04-amd64.raw.zst".into(),
        };
        let err =
            resolve_expected_sha256_verified(&client, &iso_unsigned, &[trusted_pk.as_str()], true)
                .await
                .unwrap_err();
        assert!(
            err.to_string().contains("404"),
            "expected HTTP 404 fail-closed error, got: {err}"
        );
        // Upstream third-party mode (require_signature == false) still tolerates 404.
        assert_eq!(
            resolve_expected_sha256_verified(&client, &iso_unsigned, &[trusted_pk.as_str()], false)
                .await
                .unwrap(),
            hash
        );

        // 2. Rogue signature MUST fail closed regardless of require_signature flag.
        let srv_rogue = MockServer::start([
            ("/SHA256SUMS", Route::ok(sums.clone())),
            ("/SHA256SUMS.minisig", Route::ok(rogue_sig)),
        ])
        .await;
        let iso_rogue = IsoSpec {
            checksum_url: srv_rogue.url("/SHA256SUMS"),
            ..iso_unsigned.clone()
        };
        assert!(
            resolve_expected_sha256_verified(&client, &iso_rogue, &[trusted_pk.as_str()], true)
                .await
                .is_err()
        );
        assert!(
            resolve_expected_sha256_verified(&client, &iso_rogue, &[trusted_pk.as_str()], false)
                .await
                .is_err()
        );

        // 3. Valid trusted Minisign signature succeeds with require_signature == true.
        let srv_signed = MockServer::start([
            ("/SHA256SUMS", Route::ok(sums)),
            ("/SHA256SUMS.minisig", Route::ok(valid_sig)),
        ])
        .await;
        let iso_signed = IsoSpec {
            checksum_url: srv_signed.url("/SHA256SUMS"),
            ..iso_unsigned
        };
        let verified =
            resolve_expected_sha256_verified(&client, &iso_signed, &[trusted_pk.as_str()], true)
                .await
                .unwrap();
        assert_eq!(verified, hash);
    }
}
