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
    FlatpakLiveVerificationReport, FlatpakLiveVerifyRequest, FlatpakRefVerification,
    MAX_OSTREE_META_BYTES, OfflineCacheDirectEntry, OfflineCacheEvent, OfflineCacheManifest,
    OfflineCacheStatus, StagedDirectPackage, clear_offline_cache_dir, inspect_offline_cache_dir,
    intent_has_offline_bundle_targets, ostree_arch_for_distro, prefetch_offline_bundle,
    verify_flatpak_ostree_refs_live,
};

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt;
use gfl_http::{
    is_captive_html, is_sha256_hex, join_url, read_bounded_bytes, response_content_type,
};
use gfl_schema::{IsoSpec, build_github_candidate_urls};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

/// Maximum size (4 MiB) of an official `SHA256SUMS` / `CHECKSUM` document.
const MAX_CHECKSUM_DOC_BYTES: usize = 4 * 1024 * 1024;
/// Poll interval used so cancellation aborts even a stalled mirror within <= 150 ms.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(150);

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("no mirror could deliver the file: {0}")]
    AllMirrorsFailed(String),
    #[error("Flatpak OSTree metadata resolution failed: {0}")]
    OstreeResolution(String),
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
    /// Optional HTTPS GitHub mirror accelerator prefix or `{url}` template applied to GitHub
    /// release/checksum URLs (always falling back to the original URL; Ed25519 + SHA-256 remain
    /// strictly enforced).
    pub github_mirror: Option<String>,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            stall_timeout: Duration::from_secs(20),
            min_speed_bps: 30 * 1024,
            attempts_per_mirror: 2,
            pre_resolved_multipart: None,
            github_mirror: None,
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

/// Maximum number of contiguous `.partNN` chunks accepted from a `SHA256SUMS` manifest.
/// Real Linux To Go images are 2–8 parts (~1.8 GiB each); 64 covers >115 GiB while blocking
/// unbounded chunk-fanout DoS from untrusted or malformed checksum documents.
const MAX_MULTIPART_PARTS: usize = 64;

/// Extract ordered multi-part chunk checksums (`<filename>.part00`, `<filename>.part01`, ...)
/// from a `SHA256SUMS` / `CHECKSUM` document when an artifact larger than GitHub Releases'
/// 2 GiB single-asset limit is published as `<1.9 GiB` byte chunks alongside its full SHA-256.
///
/// Returns `(relative_part_path, expected_sha256)` in contiguous `0..N` order, or an empty
/// vector when no contiguous `0..N` split sequence exists or chunk count exceeds [`MAX_MULTIPART_PARTS`].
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

    if by_index.is_empty() || by_index.len() > MAX_MULTIPART_PARTS {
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
    resolve_expected_checksum_verified_with_mirror(
        client,
        iso,
        trusted_pubkeys,
        require_signature,
        None,
    )
    .await
}

/// Like [`resolve_expected_checksum_verified`], accelerating GitHub checksum + `.minisig` fetches
/// via an optional HTTPS `github_mirror` with automatic fallback to `iso.checksum_url`.
///
/// Cryptographic continuity: `trusted_pubkeys` and `require_signature` apply identically to
/// mirrored and direct responses; a tampered or unsigned mirror is rejected and never trusted.
pub async fn resolve_expected_checksum_verified_with_mirror(
    client: &reqwest::Client,
    iso: &IsoSpec,
    trusted_pubkeys: &[&str],
    require_signature: bool,
    github_mirror: Option<&str>,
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
    // Only route `checksum_url` and `.minisig` through an untrusted third-party GitHub mirror when
    // cryptographic signature verification is mandatory and at least one trusted public key is
    // configured. When `require_signature == false` or `trusted_pubkeys` is empty, always fetch
    // directly from official HTTPS so a rogue mirror cannot forge `SHA256SUMS` or strip `.minisig`.
    let effective_mirror = if require_signature && !trusted_pubkeys.is_empty() {
        github_mirror
    } else {
        None
    };
    let checksum_candidates = build_github_candidate_urls(&iso.checksum_url, effective_mirror);
    let sig_candidates =
        build_github_candidate_urls(&format!("{}.minisig", iso.checksum_url), effective_mirror);
    if checksum_candidates.is_empty() {
        return Err(DownloadError::Checksum("empty checksum_url".into()));
    }

    let mut errors: Vec<String> = Vec::new();
    for (idx, checksum_url) in checksum_candidates.iter().enumerate() {
        let raw = match fetch_checksum_document_bytes(client, checksum_url).await {
            Ok(b) => b,
            Err(e) => {
                errors.push(format!("{checksum_url}: {e}"));
                continue;
            }
        };
        if !trusted_pubkeys.is_empty() {
            let sig_url = sig_candidates
                .get(idx)
                .cloned()
                .unwrap_or_else(|| format!("{checksum_url}.minisig"));
            let sig_resp = client
                .get(&sig_url)
                .timeout(Duration::from_secs(15))
                .send()
                .await;
            let sig_check: Result<(), DownloadError> = match sig_resp {
                Ok(r) if r.status().is_success() => {
                    match read_bounded_bytes(r, 64 * 1024, true, None, None).await {
                        Ok(sig_bytes) => match std::str::from_utf8(&sig_bytes) {
                            Ok(sig_str) => verify_minisig_any(&raw, sig_str, trusted_pubkeys),
                            Err(_) => Err(DownloadError::Checksum(
                                "checksum minisig is not valid UTF-8".into(),
                            )),
                        },
                        Err(e) => Err(DownloadError::Checksum(e.to_string())),
                    }
                }
                Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND && !require_signature => {
                    tracing::debug!(
                        sig_url,
                        "detached checksum minisig not published; relying on HTTPS"
                    );
                    Ok(())
                }
                Ok(r) => Err(DownloadError::Checksum(format!(
                    "checksum signature `{sig_url}` returned HTTP {}{}",
                    r.status().as_u16(),
                    if require_signature {
                        " (set GFL_TOGO_MINISIGN_KEY in CI to publish `.minisig`)"
                    } else {
                        ""
                    }
                ))),
                Err(e) => Err(DownloadError::Checksum(format!(
                    "checksum signature `{sig_url}` unavailable: {e}"
                ))),
            };
            if let Err(e) = sig_check {
                errors.push(format!("{checksum_url}: {e}"));
                continue;
            }
        }
        let text = String::from_utf8_lossy(&raw);
        let Some(sha256) = parse_checksum_file(&text, &iso.filename) else {
            errors.push(format!("{} not listed in {checksum_url}", iso.filename));
            continue;
        };
        let multipart_parts = parse_multipart_checksums(&text, &iso.filename, &iso.relative_path);
        return Ok(ResolvedChecksum {
            sha256,
            multipart_parts,
        });
    }
    Err(DownloadError::Checksum(errors.join("; ")))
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

/// Mirror-accelerated variant of [`resolve_expected_sha256_verified`].
pub async fn resolve_expected_sha256_verified_with_mirror(
    client: &reqwest::Client,
    iso: &IsoSpec,
    trusted_pubkeys: &[&str],
    require_signature: bool,
    github_mirror: Option<&str>,
) -> Result<String, DownloadError> {
    resolve_expected_checksum_verified_with_mirror(
        client,
        iso,
        trusted_pubkeys,
        require_signature,
        github_mirror,
    )
    .await
    .map(|r| r.sha256)
}

fn sha256_file_span_cancellable(
    path: &Path,
    start_offset: u64,
    max_len: Option<u64>,
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, DownloadError> {
    if is_cancelled(cancel_flag) {
        return Err(DownloadError::Cancelled);
    }
    let mut f = std::fs::File::open(path)?;
    if start_offset > 0 {
        f.seek(SeekFrom::Start(start_offset))?;
    }
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut remaining = max_len;
    loop {
        if is_cancelled(cancel_flag) {
            return Err(DownloadError::Cancelled);
        }
        let want = match remaining {
            Some(0) => break,
            Some(r) => (r as usize).min(buf.len()),
            None => buf.len(),
        };
        let n = f.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        if let Some(ref mut r) = remaining {
            *r -= n as u64;
        }
    }
    Ok(hex::encode(h.finalize()))
}

/// Stream a local file through SHA-256 (for user-supplied ISOs).
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    match sha256_file_span_cancellable(path, 0, None, None) {
        Ok(hex) => Ok(hex),
        Err(DownloadError::Io(e)) => Err(e),
        Err(other) => Err(std::io::Error::other(other.to_string())),
    }
}

/// Stream a local file through SHA-256 while checking `cancel_flag` every 1 MiB chunk.
pub fn sha256_file_cancellable(
    path: &Path,
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, DownloadError> {
    sha256_file_span_cancellable(path, 0, None, cancel_flag)
}

/// Stream a byte range `[start_offset .. start_offset + len)` of a local file through SHA-256
/// while checking `cancel_flag` every 1 MiB chunk.
fn sha256_file_range_cancellable(
    path: &Path,
    start_offset: u64,
    len: u64,
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, DownloadError> {
    sha256_file_span_cancellable(path, start_offset, Some(len), cancel_flag)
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

/// Parse RFC 9110 `Content-Range: bytes */<complete-length>` from an HTTP 416 response.
pub(crate) fn parse_unsatisfied_content_range_total(resp: &reqwest::Response) -> Option<u64> {
    let val = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)?
        .to_str()
        .ok()?;
    let rest = val.trim().strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    if range_part.trim() != "*" {
        return None;
    }
    total_part.trim().parse::<u64>().ok()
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

/// Request payload for [`download_iso_with_fallback_cancellable`].
pub struct MirrorDownloadRequest<'a> {
    pub iso: &'a IsoSpec,
    pub mirror_bases: &'a [String],
    pub dest: &'a Path,
    pub expected_sha256: &'a str,
    pub opts: &'a DownloadOptions,
    pub cancel_flag: Option<Arc<AtomicBool>>,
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
        &MirrorDownloadRequest {
            iso,
            mirror_bases,
            dest,
            expected_sha256,
            opts,
            cancel_flag: None,
        },
        on_event,
    )
    .await
}

/// Cancellable variant of [`download_iso_with_fallback`]. When `req.cancel_flag` becomes `true`,
/// the active HTTP stream or SHA-256 verification aborts cleanly while keeping `<dest>.part`
/// intact on disk so the next build resumes without losing downloaded bytes.
pub async fn download_iso_with_fallback_cancellable(
    client: &reqwest::Client,
    req: &MirrorDownloadRequest<'_>,
    mut on_event: impl FnMut(DownloadEvent),
) -> Result<PathBuf, DownloadError> {
    let iso = req.iso;
    let mirror_bases = req.mirror_bases;
    let dest = req.dest;
    let expected_sha256 = req.expected_sha256;
    let opts = req.opts;
    let cancel_flag = req.cancel_flag.clone();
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
        let raw_url = join_url(base, &iso.relative_path);
        // If `pre_resolved_multipart` already identified contiguous `.partNN` chunks from the
        // Minisign-verified `SHA256SUMS`, download those chunks directly without wasting a doomed
        // HTTP 404 round-trip on the unsplit filename.
        if let Some(parts) = cached_multipart.as_deref()
            && !parts.is_empty()
        {
            match download_multipart_from_mirror(
                client,
                &MultipartMirrorSpec {
                    base,
                    parts,
                    dest,
                    assembled_part: &part,
                    expected_total_hint: iso.size_bytes,
                    expected_full_sha256: expected_sha256,
                    opts,
                    cancel_flag: cancel_flag.clone(),
                },
                &mut on_event,
            )
            .await
            {
                Ok(done_path) => return Ok(done_path),
                Err(DownloadError::Cancelled) => return Err(DownloadError::Cancelled),
                Err(e) => {
                    let mp_reason = format!("multipart download failed: {e}");
                    on_event(DownloadEvent::MirrorFailed {
                        url: raw_url.clone(),
                        reason: mp_reason.clone(),
                    });
                    failures.push(format!("{raw_url}: {mp_reason}"));
                    continue;
                }
            }
        }

        // For rolling-checksum assets (`iso.sha256.is_none()`, e.g. Bazzite or monthly To-Go
        // rebuilds), `iso.size_bytes` in the catalog is only an estimate; enforcing it as a strict
        // byte-count contract would reject every upstream rebuild whose size changes by 1 byte.
        let strict_expected_size = if iso.sha256.is_some() {
            iso.size_bytes
        } else {
            0
        };
        let candidate_urls = build_github_candidate_urls(&raw_url, opts.github_mirror.as_deref());
        'cand: for url in candidate_urls {
            let max_attempts = opts.attempts_per_mirror.max(1);
            let mut attempt = 0usize;
            let mut restarted_after_resumed_mismatch = false;
            while attempt < max_attempts {
                attempt += 1;
                if is_cancelled(cancel_flag.as_deref()) {
                    return Err(DownloadError::Cancelled);
                }
                match attempt_at_offset(
                    client,
                    &OffsetAttemptSpec {
                        url: &url,
                        part: &part,
                        base_offset: 0,
                        expected_size: strict_expected_size,
                        opts,
                        cancel_flag: cancel_flag.as_deref(),
                    },
                    None,
                    &mut on_event,
                )
                .await
                {
                    Ok((_, streamed_sha)) => {
                        let resumed_from_existing_part = streamed_sha.is_none();
                        let actual = match streamed_sha {
                            Some(sha) => sha,
                            None => {
                                let cancel_for_hash = cancel_flag.clone();
                                tokio::task::spawn_blocking({
                                    let part = part.clone();
                                    move || {
                                        sha256_file_cancellable(&part, cancel_for_hash.as_deref())
                                    }
                                })
                                .await
                                .map_err(|e| std::io::Error::other(e.to_string()))??
                            }
                        };
                        if actual.eq_ignore_ascii_case(expected_sha256) {
                            let stale_state =
                                dest.with_file_name(format!("{dest_name}.parts.state"));
                            let _ = tokio::fs::remove_file(&stale_state).await;
                            tokio::fs::rename(&part, dest).await?;
                            on_event(DownloadEvent::Verified { sha256: actual });
                            return Ok(dest.to_path_buf());
                        }
                        let _ = tokio::fs::remove_file(&part).await;
                        if resumed_from_existing_part && !restarted_after_resumed_mismatch {
                            // A pre-existing `.part` file on disk was corrupted or belonged to an
                            // older upstream rolling build. Delete it and retry once from byte 0
                            // against this same mirror so single-mirror pools recover cleanly.
                            restarted_after_resumed_mismatch = true;
                            if attempt == max_attempts {
                                attempt -= 1;
                            }
                            continue;
                        }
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
                        // Always fetch `iso.checksum_url` directly (without untrusted `github_mirror`)
                        // because this fallback path does not verify a detached signature.
                        if reason == "HTTP 404" && !iso.checksum_url.is_empty() {
                            if cached_multipart.is_none() {
                                let mut parsed_parts = Vec::new();
                                if let Ok(doc) =
                                    fetch_checksum_document(client, &iso.checksum_url).await
                                {
                                    parsed_parts = parse_multipart_checksums(
                                        &doc,
                                        &iso.filename,
                                        &iso.relative_path,
                                    );
                                }
                                cached_multipart = Some(parsed_parts);
                            }
                            if let Some(parts) = cached_multipart.as_deref()
                                && !parts.is_empty()
                            {
                                match download_multipart_from_mirror(
                                    client,
                                    &MultipartMirrorSpec {
                                        base,
                                        parts,
                                        dest,
                                        assembled_part: &part,
                                        expected_total_hint: iso.size_bytes,
                                        expected_full_sha256: expected_sha256,
                                        opts,
                                        cancel_flag: cancel_flag.clone(),
                                    },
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
                                        break 'cand;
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
    }
    Err(DownloadError::AllMirrorsFailed(failures.join("; ")))
}

#[derive(Debug, Default)]
struct MultipartResumeState {
    completed_parts: usize,
    assembled_bytes: u64,
    expected_full_sha256: String,
    part_hashes: Vec<String>,
}

fn parse_multipart_state(raw: &str) -> Option<MultipartResumeState> {
    let mut lines = raw.lines();
    let header = lines.next()?.trim();
    let mut parts = header.split(':');
    if parts.next()? != "v2" {
        return None;
    }
    let completed_parts = parts.next()?.parse::<usize>().ok()?;
    let assembled_bytes = parts.next()?.parse::<u64>().ok()?;
    let expected_full_sha256 = parts.next()?.trim().to_ascii_lowercase();
    if parts.next().is_some()
        || expected_full_sha256.len() != 64
        || !expected_full_sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    if (completed_parts == 0) != (assembled_bytes == 0) {
        return None;
    }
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
        expected_full_sha256,
        part_hashes,
    })
}

fn serialize_multipart_state(st: &MultipartResumeState) -> String {
    let mut out = format!(
        "v2:{}:{}:{}\n",
        st.completed_parts,
        st.assembled_bytes,
        st.expected_full_sha256.to_ascii_lowercase()
    );
    for h in &st.part_hashes {
        out.push_str(h);
        out.push('\n');
    }
    out
}

fn is_non_binary_probe_response(resp: &reqwest::Response) -> bool {
    let ct = response_content_type(resp);
    if is_captive_html(ct, &[]) {
        return true;
    }
    ct.is_some_and(|t| t.to_ascii_lowercase().starts_with("text/"))
}

fn parse_header_content_length(resp: &reqwest::Response) -> Option<u64> {
    resp.headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .or_else(|| resp.content_length().filter(|&n| n > 0))
}

async fn probe_single_part_length(
    client: &reqwest::Client,
    raw_part_url: &str,
    github_mirror: Option<&str>,
    cancel_flag: Option<&AtomicBool>,
) -> Option<u64> {
    let candidates = build_github_candidate_urls(raw_part_url, github_mirror);
    let probe_timeout = Duration::from_secs(6);
    for url in candidates {
        if is_cancelled(cancel_flag) {
            return None;
        }
        // 1. Cheap HEAD request for Content-Length (rejecting HTML/text error or captive pages).
        // NOTE: `reqwest::Response::content_length()` inspects Hyper's body size hint (0 for
        // bodyless HEAD responses), so we parse the `Content-Length` HTTP header directly first.
        let mut try_range_fallback = false;
        if let Ok(Ok(Ok(resp))) = await_with_stall_and_cancel(
            client.head(&url).timeout(probe_timeout).send(),
            probe_timeout,
            cancel_flag,
        )
        .await
        {
            let status = resp.status();
            if status.is_success() && !is_non_binary_probe_response(&resp) {
                if let Some(cl) = parse_header_content_length(&resp) {
                    return Some(cl);
                }
                try_range_fallback = true;
            } else if matches!(
                status,
                reqwest::StatusCode::METHOD_NOT_ALLOWED | reqwest::StatusCode::NOT_IMPLEMENTED
            ) {
                try_range_fallback = true;
            }
        }
        if !try_range_fallback {
            // Do not waste another 6s timeout probing an unreachable, 403/404, or captive-HTML host.
            continue;
        }
        // 2. Fallback: 1-byte Range GET (`Content-Range: bytes 0-0/<total>`)
        if let Ok(Ok(Ok(resp))) = await_with_stall_and_cancel(
            client
                .get(&url)
                .header(reqwest::header::RANGE, "bytes=0-0")
                .timeout(probe_timeout)
                .send(),
            probe_timeout,
            cancel_flag,
        )
        .await
            && !is_non_binary_probe_response(&resp)
        {
            if let Some(cr) = parse_content_range(&resp)
                && let Some(total) = cr.total.filter(|&n| n > 0)
            {
                return Some(total);
            }
            if resp.status() == reqwest::StatusCode::OK
                && let Some(cl) = resp.content_length().filter(|&n| n > 0)
            {
                return Some(cl);
            }
        }
    }
    None
}

async fn probe_multipart_sizes(
    client: &reqwest::Client,
    base: &str,
    parts: &[(String, String)],
    start_idx: usize,
    github_mirror: Option<&str>,
    cancel_flag: Option<&AtomicBool>,
) -> Vec<Option<u64>> {
    let mut known: Vec<Option<u64>> = vec![None; parts.len()];
    let futs = (start_idx..parts.len()).map(|idx| {
        let raw_url = join_url(base, &parts[idx].0);
        let gm = github_mirror.map(str::to_string);
        async move {
            let sz = probe_single_part_length(client, &raw_url, gm.as_deref(), cancel_flag).await;
            (idx, sz)
        }
    });
    let probed: Vec<(usize, Option<u64>)> = futures::stream::iter(futs)
        .buffer_unordered(4)
        .collect()
        .await;
    for (idx, sz) in probed {
        known[idx] = sz;
    }
    known
}

async fn truncate_assembled_to(path: &Path, len: u64) {
    if len == 0 {
        let _ = tokio::fs::remove_file(path).await;
    } else if let Ok(f) = tokio::fs::OpenOptions::new().write(true).open(path).await {
        let _ = f.set_len(len).await;
    }
}

struct MultipartMirrorSpec<'a> {
    base: &'a str,
    parts: &'a [(String, String)],
    dest: &'a Path,
    assembled_part: &'a Path,
    expected_total_hint: u64,
    expected_full_sha256: &'a str,
    opts: &'a DownloadOptions,
    cancel_flag: Option<Arc<AtomicBool>>,
}

async fn download_multipart_from_mirror(
    client: &reqwest::Client,
    spec: &MultipartMirrorSpec<'_>,
    on_event: &mut impl FnMut(DownloadEvent),
) -> Result<PathBuf, DownloadError> {
    let base = spec.base;
    let parts = spec.parts;
    let dest = spec.dest;
    let assembled_part = spec.assembled_part;
    let expected_total_hint = spec.expected_total_hint;
    let expected_full_sha256 = spec.expected_full_sha256;
    let opts = spec.opts;
    let cancel_flag = spec.cancel_flag.clone();
    let dest_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.iso");
    let state_path = dest.with_file_name(format!("{dest_name}.parts.state"));

    // Validate existing assembled partial file against recorded verified chunks so resumes
    // never re-download already-verified 1.9 GiB parts, while preserving any partial bytes of the
    // currently in-flight chunk (`meta.len() > st.assembled_bytes`) for seamless mid-chunk resume!
    // If `state_path` is missing or stale (e.g. from an older release with different part hashes),
    // wipe BOTH `assembled_part` and `state_path` so we never splice new release chunks onto old bytes.
    let (mut state, state_valid) = match (
        tokio::fs::read_to_string(&state_path).await,
        tokio::fs::metadata(assembled_part).await,
    ) {
        (Ok(raw), Ok(meta)) => match parse_multipart_state(&raw) {
            Some(st)
                if st
                    .expected_full_sha256
                    .eq_ignore_ascii_case(expected_full_sha256)
                    && st.completed_parts <= parts.len()
                    && (if st.completed_parts == parts.len() {
                        meta.len() == st.assembled_bytes
                    } else {
                        meta.len() >= st.assembled_bytes
                    })
                    && st
                        .part_hashes
                        .iter()
                        .zip(parts.iter().map(|(_, sha)| sha))
                        .all(|(got, want)| got.eq_ignore_ascii_case(want)) =>
            {
                (st, true)
            }
            _ => (MultipartResumeState::default(), false),
        },
        _ => (MultipartResumeState::default(), false),
    };

    if !state_valid {
        let _ = tokio::fs::remove_file(assembled_part).await;
        let _ = tokio::fs::remove_file(&state_path).await;
        state = MultipartResumeState {
            completed_parts: 0,
            assembled_bytes: 0,
            expected_full_sha256: expected_full_sha256.to_ascii_lowercase(),
            part_hashes: Vec::new(),
        };
    }

    // Concurrently probe exact Content-Length for all remaining chunks so the progress bar shows
    // the true total byte size from byte 0 (no 1.9 GiB * N overestimation or end-of-download jump).
    let mut known_part_sizes = probe_multipart_sizes(
        client,
        base,
        parts,
        state.completed_parts,
        opts.github_mirror.as_deref(),
        cancel_flag.as_deref(),
    )
    .await;
    if is_cancelled(cancel_flag.as_deref()) {
        return Err(DownloadError::Cancelled);
    }

    // Persist initial v2 state header bound to `expected_full_sha256` BEFORE starting chunk 0 so
    // an interrupted multi-GB `part00` download resumes cleanly via HTTP Range on retry instead of
    // being treated as an untrusted legacy/stale `.part` file.
    if !state_valid {
        tokio::fs::write(&state_path, serialize_multipart_state(&state)).await?;
    }

    // When assembling cleanly from byte 0, clone-commit the streaming full-file SHA-256 hasher
    // per chunk so we avoid a redundant multi-GB disk read at the end AND eliminate the 1.9 GiB
    // post-chunk copy stall completely.
    let initial_file_len = tokio::fs::metadata(assembled_part)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    let mut streaming_full_hasher: Option<Sha256> =
        (state.completed_parts == 0 && initial_file_len == 0).then(Sha256::new);

    for (idx, (part_rel, part_expected_sha)) in parts.iter().enumerate().skip(state.completed_parts)
    {
        let raw_part_url = join_url(base, part_rel);
        let part_candidates =
            build_github_candidate_urls(&raw_part_url, opts.github_mirror.as_deref());
        let base_bytes = state.assembled_bytes;
        let remaining_parts = (parts.len() - idx) as u64;
        let tail_known: u64 = known_part_sizes[idx + 1..].iter().flatten().copied().sum();
        let tail_unknown = known_part_sizes[idx + 1..]
            .iter()
            .filter(|s| s.is_none())
            .count() as u64;
        let exact_total_opt = (tail_unknown == 0)
            .then(|| known_part_sizes[idx])
            .flatten()
            .map(|cur| base_bytes.saturating_add(cur).saturating_add(tail_known));

        let mut chunk_done_len: Option<u64> = None;
        let mut last_err = String::new();

        'part_cand: for part_url in &part_candidates {
            for _ in 0..opts.attempts_per_mirror.max(1) {
                if is_cancelled(cancel_flag.as_deref()) {
                    return Err(DownloadError::Cancelled);
                }
                let mut cand_full_hasher = streaming_full_hasher.clone();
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
                        let est_total = if tail_unknown == 0 && chunk_total > 0 {
                            base_bytes
                                .saturating_add(chunk_total)
                                .saturating_add(tail_known)
                                .max(overall_downloaded)
                        } else if let Some(exact) = exact_total_opt {
                            exact.max(overall_downloaded)
                        } else if expected_total_hint > overall_downloaded {
                            expected_total_hint
                        } else if chunk_total > 0 {
                            base_bytes.saturating_add(chunk_total.saturating_mul(remaining_parts))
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

                // Do NOT pass unauthenticated `HEAD` Content-Length as a hard rejection gate:
                // each chunk is cryptographically authenticated via Minisign-verified `part_expected_sha`.
                match attempt_at_offset(
                    client,
                    &OffsetAttemptSpec {
                        url: part_url,
                        part: assembled_part,
                        base_offset: base_bytes,
                        expected_size: 0,
                        opts,
                        cancel_flag: cancel_flag.as_deref(),
                    },
                    cand_full_hasher.as_mut(),
                    &mut map_event,
                )
                .await
                {
                    Ok((written_chunk_len, streamed_chunk_sha)) => {
                        let (actual_chunk_sha, streamed_from_zero) = match streamed_chunk_sha {
                            Some(sha) => (sha, true),
                            None => {
                                let cancel_for_hash = cancel_flag.clone();
                                let assembled_clone = assembled_part.to_path_buf();
                                let sha = tokio::task::spawn_blocking(move || {
                                    sha256_file_range_cancellable(
                                        &assembled_clone,
                                        base_bytes,
                                        written_chunk_len,
                                        cancel_for_hash.as_deref(),
                                    )
                                })
                                .await
                                .map_err(|e| std::io::Error::other(e.to_string()))??;
                                (sha, false)
                            }
                        };

                        if actual_chunk_sha.eq_ignore_ascii_case(part_expected_sha) {
                            known_part_sizes[idx] = Some(written_chunk_len);
                            if streamed_from_zero {
                                streaming_full_hasher = cand_full_hasher;
                            } else {
                                // Resumed mid-chunk: fall back to final full-file SHA-256 verification.
                                streaming_full_hasher = None;
                            }
                            chunk_done_len = Some(written_chunk_len);
                            break 'part_cand;
                        }
                        truncate_assembled_to(assembled_part, base_bytes).await;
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
                        truncate_assembled_to(assembled_part, base_bytes).await;
                        last_err = reason.clone();
                        on_event(DownloadEvent::MirrorFailed {
                            url: part_url.clone(),
                            reason,
                        });
                    }
                }
            }
        }

        let Some(appended) = chunk_done_len else {
            return Err(DownloadError::AllMirrorsFailed(format!(
                "{raw_part_url}: {last_err}"
            )));
        };

        state.completed_parts = idx + 1;
        state.assembled_bytes = base_bytes + appended;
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

struct OffsetAttemptSpec<'a> {
    url: &'a str,
    part: &'a Path,
    base_offset: u64,
    expected_size: u64,
    opts: &'a DownloadOptions,
    cancel_flag: Option<&'a AtomicBool>,
}

async fn attempt_at_offset(
    client: &reqwest::Client,
    spec: &OffsetAttemptSpec<'_>,
    mut extra_hasher: Option<&mut Sha256>,
    on_event: &mut impl FnMut(DownloadEvent),
) -> Result<(u64, Option<String>), AttemptError> {
    let OffsetAttemptSpec {
        url,
        part,
        base_offset,
        expected_size,
        opts,
        cancel_flag,
    } = *spec;
    if is_cancelled(cancel_flag) {
        return Err(AttemptError::Cancelled);
    }
    let file_len = tokio::fs::metadata(part)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if file_len < base_offset {
        return Err(AttemptError::Restart(
            "partial file truncated below chunk boundary".into(),
        ));
    }
    let have = file_len.saturating_sub(base_offset);
    if expected_size > 0 && have == expected_size {
        return Ok((have, None));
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
    let mut observed_total: Option<u64> = None;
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
            observed_total = cr.total;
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
            let total = parse_unsatisfied_content_range_total(&resp)
                .or_else(|| parse_content_range(&resp).and_then(|cr| cr.total));
            if total == Some(h) {
                return Ok((h, None));
            }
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
    let write_start = base_offset + offset;
    let mut file = if write_start == 0 {
        tokio::fs::File::create(part).await.map_err(map_io)?
    } else {
        let mut f = tokio::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(part)
            .await
            .map_err(map_io)?;
        f.set_len(write_start).await.map_err(map_io)?;
        f.seek(SeekFrom::Start(write_start)).await.map_err(map_io)?;
        f
    };

    let total = if expected_size > 0 {
        expected_size
    } else if let Some(obs) = observed_total {
        obs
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
    if initial_offset > 0 {
        extra_hasher = None;
    }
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
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                let _ = file.flush().await;
                return Err(AttemptError::Retryable(e.to_string()));
            }
        };
        if !checked_head {
            let take = (64 - head_sample.len()).min(chunk.len());
            head_sample.extend_from_slice(&chunk[..take]);
            if head_sample.len() >= 16 || chunk.is_empty() {
                checked_head = true;
                if is_captive_html(content_type.as_deref(), &head_sample) {
                    drop(file);
                    truncate_assembled_to(part, base_offset).await;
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
        if let Some(eh) = extra_hasher.as_deref_mut() {
            eh.update(&chunk);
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
        truncate_assembled_to(part, base_offset).await;
        return Err(AttemptError::Retryable(
            "unexpected HTML response (captive portal or soft 404)".into(),
        ));
    }
    file.flush().await.map_err(map_io)?;

    let final_dt = attempt_start.elapsed().as_secs_f64();
    let final_gained = offset.saturating_sub(initial_offset);
    let final_bps = smoothed_bps
        .map(|v| v.round() as u64)
        .or(if final_dt >= 0.001 && final_gained > 0 {
            Some((final_gained as f64 / final_dt) as u64)
        } else {
            None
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
    if expected_size == 0
        && let Some(obs_total) = observed_total
        && offset < obs_total
    {
        return Err(AttemptError::Retryable(format!(
            "partial HTTP 206 response ended early ({offset}/{obs_total} bytes)"
        )));
    }
    Ok((offset, stream_hasher.map(|h| hex::encode(h.finalize()))))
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

    #[tokio::test]
    async fn multipart_head_reports_exact_total_and_zero_copy_resume_works() {
        use gfl_testkit::{MockServer, Route};

        // Deliberately uneven part sizes matching Bazzite To-Go (~1.9G + ~1.9G + ~0.27G)
        let p0 = vec![0xA1u8; 4096];
        let p1 = vec![0xB2u8; 4096];
        let p2 = vec![0xC3u8; 512];
        let mut full = Vec::new();
        full.extend_from_slice(&p0);
        full.extend_from_slice(&p1);
        full.extend_from_slice(&p2);

        let exact_total = full.len() as u64;
        let h_full = hex::encode(Sha256::digest(&full));
        let h0 = hex::encode(Sha256::digest(&p0));
        let h1 = hex::encode(Sha256::digest(&p1));
        let h2 = hex::encode(Sha256::digest(&p2));

        let srv = MockServer::start([
            ("/img.raw.zst.part00", Route::ok(p0.clone())),
            ("/img.raw.zst.part01", Route::ok(p1.clone())),
            ("/img.raw.zst.part02", Route::ok(p2.clone())),
        ])
        .await;

        let iso = IsoSpec {
            filename: "img.raw.zst".into(),
            size_bytes: 0,
            sha256: None,
            checksum_url: String::new(),
            relative_path: "img.raw.zst".into(),
        };
        let opts = DownloadOptions {
            pre_resolved_multipart: Some(vec![
                ("img.raw.zst.part00".into(), h0.clone()),
                ("img.raw.zst.part01".into(), h1.clone()),
                ("img.raw.zst.part02".into(), h2.clone()),
            ]),
            ..DownloadOptions::default()
        };

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("img.raw.zst");

        // Pre-seed completed part00 + half of part01 to verify zero-copy mid-chunk resume
        let part_path = tmp.path().join("img.raw.zst.part");
        let state_path = tmp.path().join("img.raw.zst.parts.state");
        let mut partial = p0.clone();
        partial.extend_from_slice(&p1[..2048]);
        std::fs::write(&part_path, &partial).unwrap();
        std::fs::write(&state_path, format!("v2:1:{}:{h_full}\n{h0}\n", p0.len())).unwrap();

        let mut progress_totals = Vec::new();
        let out = download_iso_with_fallback(
            &reqwest::Client::new(),
            &iso,
            &[srv.url("")],
            &dest,
            &h_full,
            &opts,
            |ev| {
                if let DownloadEvent::Progress { total, .. } = ev {
                    progress_totals.push(total);
                }
            },
        )
        .await
        .unwrap();

        assert_eq!(out, dest);
        assert_eq!(std::fs::read(&dest).unwrap(), full);
        // Zero `chunk.part` temp file should exist!
        assert!(!tmp.path().join("img.raw.zst.chunk.part").exists());
        // Part 0 was already verified on disk and must NOT have been re-downloaded!
        assert_eq!(srv.hits("/img.raw.zst.part00"), 0);
        // Every progress event must report the exact total (8704), NEVER an inflated `4096 * 3 = 12288`!
        assert!(!progress_totals.is_empty());
        for &tot in &progress_totals {
            assert_eq!(
                tot, exact_total,
                "inflated total detected: {progress_totals:?}"
            );
        }
    }

    #[tokio::test]
    async fn multipart_wipes_stale_state_and_survives_poisoned_head_probe() {
        use gfl_testkit::{MockServer, Route};

        let p0 = vec![0x11u8; 4096];
        let p1 = vec![0x22u8; 1024];
        let mut full = Vec::new();
        full.extend_from_slice(&p0);
        full.extend_from_slice(&p1);
        let h_full = hex::encode(Sha256::digest(&full));
        let h0 = hex::encode(Sha256::digest(&p0));
        let h1 = hex::encode(Sha256::digest(&p1));

        // Server #1: returns `200 OK` with `Content-Type: text/html` on HEAD & GET (captive/WAF proxy).
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bad_addr = listener.local_addr().unwrap();
        let bad_task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    let is_head = buf.starts_with(b"HEAD ");
                    let body = b"<html><body>Rate limited by proxy</body></html>";
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    if !is_head {
                        let _ = sock.write_all(body).await;
                    }
                });
            }
        });

        // Server #2: returns WRONG Content-Length (128) on HEAD (even with octet-stream),
        // while GET serves the genuine binary chunks — proves unauthenticated HEAD never breaks GET!
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let lie_addr = listener2.local_addr().unwrap();
        let p0_srv = p0.clone();
        let p1_srv = p1.clone();
        let lie_task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener2.accept().await else {
                    break;
                };
                let p0_c = p0_srv.clone();
                let p1_c = p1_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let is_head = first_line.starts_with("HEAD ");
                    let body = if first_line.contains("part00") {
                        &p0_c
                    } else {
                        &p1_c
                    };
                    if is_head {
                        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 128\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(hdr.as_bytes()).await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(body).await;
                    }
                });
            }
        });

        let iso = IsoSpec {
            filename: "img.raw.zst".into(),
            size_bytes: 0,
            sha256: None,
            checksum_url: String::new(),
            relative_path: "img.raw.zst".into(),
        };
        let opts = DownloadOptions {
            attempts_per_mirror: 1,
            pre_resolved_multipart: Some(vec![
                ("img.raw.zst.part00".into(), h0),
                ("img.raw.zst.part01".into(), h1),
            ]),
            ..DownloadOptions::default()
        };

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("img.raw.zst");

        // Pre-seed a STALE `.parts.state` + `.part` from an older release (different hash, smaller than p0).
        // With `attempts_per_mirror: 1`, failing to wipe stale `.part` would splice old bytes onto new p0 and fail!
        std::fs::write(tmp.path().join("img.raw.zst.part"), vec![0xEEu8; 1024]).unwrap();
        std::fs::write(
            tmp.path().join("img.raw.zst.parts.state"),
            format!("1:1024\n{}\n", "a".repeat(64)),
        )
        .unwrap();

        let out = download_iso_with_fallback(
            &reqwest::Client::new(),
            &iso,
            &[format!("http://{bad_addr}"), format!("http://{lie_addr}")],
            &dest,
            &h_full,
            &opts,
            |_| {},
        )
        .await
        .expect(
            "fallback must succeed despite HTML HEAD, lying binary HEAD, and stale release state",
        );
        assert_eq!(out, dest);
        assert_eq!(std::fs::read(&dest).unwrap(), full);

        bad_task.abort();
        lie_task.abort();

        // Also verify `probe_single_part_length` strictly rejects HTML HEAD responses.
        let html_srv = MockServer::start([("/x.part00", Route::ok(p0))]).await;
        let probed = probe_single_part_length(
            &reqwest::Client::new(),
            &html_srv.url("/x.part00"),
            None,
            None,
        )
        .await;
        assert_eq!(probed, Some(4096));
    }

    #[tokio::test]
    async fn multipart_preserves_mid_part00_resume_and_wipes_mismatched_release_state() {
        use std::sync::Mutex;

        let mut p0 = Vec::with_capacity(64 * 1024);
        for i in 0..(64 * 1024) {
            p0.push(((i * 31 + 7) & 0xFF) as u8);
        }
        let p1 = vec![0xB7u8; 8 * 1024];
        let mut full = Vec::new();
        full.extend_from_slice(&p0);
        full.extend_from_slice(&p1);

        let h_full = hex::encode(Sha256::digest(&full));
        let h0 = hex::encode(Sha256::digest(&p0));
        let h1 = hex::encode(Sha256::digest(&p1));
        let split_at = 24 * 1024usize;

        let part00_ranges: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let drop_first_part00 = Arc::new(AtomicBool::new(true));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let p0_srv = p0.clone();
        let p1_srv = p1.clone();
        let ranges_srv = part00_ranges.clone();
        let drop_flag_srv = drop_first_part00.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let p0_c = p0_srv.clone();
                let p1_c = p1_srv.clone();
                let ranges_c = ranges_srv.clone();
                let drop_c = drop_flag_srv.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let mut tokens = first_line.split_whitespace();
                    let method = tokens.next().unwrap_or("");
                    let path = tokens.next().unwrap_or("/");
                    let range_hdr = req.lines().find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("range")
                            .then(|| v.trim().to_string())
                    });

                    let body = match path {
                        "/img.raw.zst.part00" => &p0_c,
                        "/img.raw.zst.part01" => &p1_c,
                        _ => {
                            let _ = sock
                                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                .await;
                            return;
                        }
                    };

                    if method == "HEAD" {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        return;
                    }

                    if range_hdr.as_deref() == Some("bytes=0-0") {
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes 0-0/{}\r\nContent-Length: 1\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&body[..1]).await;
                        return;
                    }

                    if path == "/img.raw.zst.part00" {
                        ranges_c.lock().unwrap().push(range_hdr.clone());
                        if range_hdr.is_none() && drop_c.swap(false, Ordering::SeqCst) {
                            // Truncate mid-stream after `split_at` bytes to simulate a dropped connection.
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&body[..split_at]).await;
                            let _ = sock.shutdown().await;
                            return;
                        }
                    }

                    if let Some(ref rh) = range_hdr
                        && let Some(start_str) =
                            rh.strip_prefix("bytes=").and_then(|s| s.strip_suffix('-'))
                        && let Ok(start) = start_str.parse::<usize>()
                        && start < body.len()
                    {
                        let slice = &body[start..];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            start,
                            body.len() - 1,
                            body.len(),
                            slice.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(slice).await;
                        return;
                    }

                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                });
            }
        });

        let iso = IsoSpec {
            filename: "img.raw.zst".into(),
            size_bytes: 0,
            sha256: None,
            checksum_url: String::new(),
            relative_path: "img.raw.zst".into(),
        };
        let opts = DownloadOptions {
            attempts_per_mirror: 1,
            pre_resolved_multipart: Some(vec![
                ("img.raw.zst.part00".into(), h0.clone()),
                ("img.raw.zst.part01".into(), h1.clone()),
            ]),
            ..DownloadOptions::default()
        };
        let client = reqwest::Client::new();
        let base = format!("http://{addr}");

        // (a) Stale v2 `.parts.state` bound to a DIFFERENT release (`expected_full_sha256` mismatch)
        // MUST wipe the stale `.part` file cleanly rather than sending a Range header on old bytes.
        let tmp_stale = tempfile::tempdir().unwrap();
        let dest_stale = tmp_stale.path().join("img.raw.zst");
        let stale_part = tmp_stale.path().join("img.raw.zst.part");
        let stale_state = tmp_stale.path().join("img.raw.zst.parts.state");
        let other_release_sha = "f".repeat(64);
        assert_ne!(other_release_sha, h_full);
        std::fs::write(&stale_part, vec![0xDEu8; 8192]).unwrap();
        std::fs::write(&stale_state, format!("v2:0:0:{other_release_sha}\n")).unwrap();

        // First call wipes stale release state, writes `v2:0:0:{h_full}`, downloads `split_at` bytes
        // of `part00`, and fails mid-chunk when the server drops the connection.
        let err = download_iso_with_fallback_cancellable(
            &client,
            &MirrorDownloadRequest {
                iso: &iso,
                mirror_bases: std::slice::from_ref(&base),
                dest: &dest_stale,
                expected_sha256: &h_full,
                opts: &opts,
                cancel_flag: None,
            },
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DownloadError::AllMirrorsFailed(_)), "{err:?}");

        // (b) Verify the partial `part00` bytes and `v2:0:0:<h_full>` state survived the failure!
        // Note: Hyper may report unexpected-EOF while reading the final loopback TCP segment
        // (coalesced with HTTP headers), so the flushed prefix on disk is in `(0, split_at]`.
        let partial_len = std::fs::metadata(&stale_part).unwrap().len();
        assert!(
            partial_len >= 16 * 1024 && partial_len <= split_at as u64,
            "expected substantial mid-part00 partial bytes on disk, got {partial_len}"
        );
        let persisted_state = std::fs::read_to_string(&stale_state).unwrap();
        assert_eq!(persisted_state, format!("v2:0:0:{h_full}\n"));

        // Re-invoking MUST preserve the partial `part00` bytes and send `Range: bytes=<partial_len>-`!
        let out = download_iso_with_fallback_cancellable(
            &client,
            &MirrorDownloadRequest {
                iso: &iso,
                mirror_bases: std::slice::from_ref(&base),
                dest: &dest_stale,
                expected_sha256: &h_full,
                opts: &opts,
                cancel_flag: None,
            },
            |_| {},
        )
        .await
        .expect("mid-part00 retry must resume via Range and complete cleanly");
        assert_eq!(out, dest_stale);
        assert_eq!(std::fs::read(&dest_stale).unwrap(), full);
        assert!(!stale_state.exists());

        let recorded_ranges = part00_ranges.lock().unwrap().clone();
        assert_eq!(
            recorded_ranges,
            vec![None, Some(format!("bytes={partial_len}-"))],
            "expected fresh GET after stale wipe, then Range resume from mid-part00"
        );

        // (c) Also verify legacy v1 `.parts.state` (even with matching `h0`) is rejected & wiped.
        let tmp_legacy = tempfile::tempdir().unwrap();
        let dest_legacy = tmp_legacy.path().join("img.raw.zst");
        std::fs::write(tmp_legacy.path().join("img.raw.zst.part"), &p0).unwrap();
        std::fs::write(
            tmp_legacy.path().join("img.raw.zst.parts.state"),
            format!("1:{}\n{h0}\n", p0.len()),
        )
        .unwrap();
        part00_ranges.lock().unwrap().clear();
        let out_legacy = download_iso_with_fallback_cancellable(
            &client,
            &MirrorDownloadRequest {
                iso: &iso,
                mirror_bases: std::slice::from_ref(&base),
                dest: &dest_legacy,
                expected_sha256: &h_full,
                opts: &opts,
                cancel_flag: None,
            },
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(out_legacy, dest_legacy);
        assert_eq!(std::fs::read(&dest_legacy).unwrap(), full);
        assert_eq!(
            *part00_ranges.lock().unwrap(),
            vec![None],
            "legacy v1 state must fail validation and restart part00 cleanly"
        );

        server.abort();
    }

    #[test]
    fn parse_multipart_state_rejects_legacy_and_inconsistent_headers() {
        let sha = "a".repeat(64);
        let h0 = "b".repeat(64);
        // Valid v2 initial state before chunk 0 completes
        let init = parse_multipart_state(&format!("v2:0:0:{sha}\n")).unwrap();
        assert_eq!(init.completed_parts, 0);
        assert_eq!(init.assembled_bytes, 0);
        assert_eq!(init.expected_full_sha256, sha);
        assert!(init.part_hashes.is_empty());

        // Rejects legacy v1
        assert!(parse_multipart_state(&format!("1:4096\n{h0}\n")).is_none());
        // Rejects completed_parts == 0 with non-zero assembled_bytes
        assert!(parse_multipart_state(&format!("v2:0:128:{sha}\n")).is_none());
        // Rejects completed_parts > 0 with zero assembled_bytes
        assert!(parse_multipart_state(&format!("v2:1:0:{sha}\n{h0}\n")).is_none());
        // Rejects missing part hash lines
        assert!(parse_multipart_state(&format!("v2:1:4096:{sha}\n")).is_none());
        // Rejects non-hex expected_full_sha256
        assert!(parse_multipart_state("v2:0:0:not-a-sha\n").is_none());
    }

    #[tokio::test]
    async fn probe_single_part_length_uses_head_content_length_without_fallback_get() {
        use std::sync::atomic::AtomicUsize;

        let head_hits = Arc::new(AtomicUsize::new(0));
        let get_hits = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let h_srv = head_hits.clone();
        let g_srv = get_hits.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let h_c = h_srv.clone();
                let g_c = g_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    if first.starts_with("HEAD ") {
                        h_c.fetch_add(1, Ordering::SeqCst);
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 1987654321\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    } else {
                        g_c.fetch_add(1, Ordering::SeqCst);
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    }
                });
            }
        });

        let probed = probe_single_part_length(
            &reqwest::Client::new(),
            &format!("http://{addr}/img.raw.zst.part00"),
            None,
            None,
        )
        .await;
        server.abort();
        assert_eq!(probed, Some(1_987_654_321));
        assert_eq!(head_hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            get_hits.load(Ordering::SeqCst),
            0,
            "HEAD with Content-Length must not trigger an extra Range GET round-trip"
        );
    }

    #[tokio::test]
    async fn multipart_404_fallback_preserves_mid_part00_on_cancel_and_resumes_via_range() {
        use std::sync::Mutex;

        let mut p0 = Vec::with_capacity(128 * 1024);
        for i in 0..(128 * 1024) {
            p0.push(((i * 17 + 3) & 0xFF) as u8);
        }
        let p1 = vec![0xD4u8; 16 * 1024];
        let mut full = Vec::new();
        full.extend_from_slice(&p0);
        full.extend_from_slice(&p1);
        let h_full = hex::encode(Sha256::digest(&full));
        let h0 = hex::encode(Sha256::digest(&p0));
        let h1 = hex::encode(Sha256::digest(&p1));
        let sums = format!(
            "{h_full}  togo.raw.zst\n\
             {h0}  togo.raw.zst.part00\n\
             {h1}  togo.raw.zst.part01\n"
        );

        let part00_ranges: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let p0_srv = p0.clone();
        let p1_srv = p1.clone();
        let sums_srv = sums.clone();
        let ranges_srv = part00_ranges.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let p0_c = p0_srv.clone();
                let p1_c = p1_srv.clone();
                let sums_c = sums_srv.clone();
                let ranges_c = ranges_srv.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    let mut toks = first.split_whitespace();
                    let method = toks.next().unwrap_or("");
                    let path = toks.next().unwrap_or("/");
                    let range_hdr = req.lines().find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("range")
                            .then(|| v.trim().to_string())
                    });

                    if path == "/SHA256SUMS" {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            sums_c.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(sums_c.as_bytes()).await;
                        return;
                    }
                    let body = match path {
                        "/togo.raw.zst.part00" => &p0_c,
                        "/togo.raw.zst.part01" => &p1_c,
                        _ => {
                            let _ = sock
                                .write_all(
                                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                )
                                .await;
                            return;
                        }
                    };
                    if method == "HEAD" {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        return;
                    }
                    if path == "/togo.raw.zst.part00" {
                        ranges_c.lock().unwrap().push(range_hdr.clone());
                    }
                    if let Some(ref rh) = range_hdr
                        && let Some(start_str) =
                            rh.strip_prefix("bytes=").and_then(|s| s.strip_suffix('-'))
                        && let Ok(start) = start_str.parse::<usize>()
                        && start < body.len()
                    {
                        let slice = &body[start..];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            start,
                            body.len() - 1,
                            body.len(),
                            slice.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(slice).await;
                        return;
                    }
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    // Send the first 32 KiB of part00 and pause so `cancel_flag` deterministically
                    // aborts mid-chunk without any timer race.
                    let split = 32 * 1024usize;
                    if path == "/togo.raw.zst.part00" && range_hdr.is_none() && body.len() > split {
                        let _ = sock.write_all(&body[..split]).await;
                        let _ = sock.flush().await;
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        return;
                    }
                    let _ = sock.write_all(body).await;
                });
            }
        });

        let base = format!("http://{addr}");
        let iso = IsoSpec {
            filename: "togo.raw.zst".into(),
            size_bytes: full.len() as u64,
            sha256: None,
            checksum_url: format!("{base}/SHA256SUMS"),
            relative_path: "togo.raw.zst".into(),
        };
        let opts = DownloadOptions::default(); // Note: `pre_resolved_multipart: None` (404 fallback path!)
        let client = reqwest::Client::new();
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("togo.raw.zst");
        let part_path = tmp.path().join("togo.raw.zst.part");
        let state_path = tmp.path().join("togo.raw.zst.parts.state");

        // Trigger cancellation as soon as part00 writes its first progress chunk.
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_trigger = cancel.clone();
        let err = download_iso_with_fallback_cancellable(
            &client,
            &MirrorDownloadRequest {
                iso: &iso,
                mirror_bases: std::slice::from_ref(&base),
                dest: &dest,
                expected_sha256: &h_full,
                opts: &opts,
                cancel_flag: Some(cancel),
            },
            move |ev| {
                if let DownloadEvent::Progress { downloaded, .. } = ev
                    && downloaded > 0
                {
                    cancel_trigger.store(true, Ordering::SeqCst);
                }
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DownloadError::Cancelled), "{err:?}");

        let partial_len = std::fs::metadata(&part_path).unwrap().len();
        assert!(
            partial_len > 0 && partial_len < p0.len() as u64,
            "expected partial mid-part00 bytes on disk, got {partial_len}"
        );
        assert_eq!(
            std::fs::read_to_string(&state_path).unwrap(),
            format!("v2:0:0:{h_full}\n")
        );

        // Retry without cancellation -> MUST resume from `partial_len` via Range header!
        let out = download_iso_with_fallback_cancellable(
            &client,
            &MirrorDownloadRequest {
                iso: &iso,
                mirror_bases: std::slice::from_ref(&base),
                dest: &dest,
                expected_sha256: &h_full,
                opts: &opts,
                cancel_flag: None,
            },
            |_| {},
        )
        .await
        .unwrap();
        server.abort();
        assert_eq!(out, dest);
        assert_eq!(std::fs::read(&dest).unwrap(), full);
        assert!(!state_path.exists());
        assert_eq!(
            *part00_ranges.lock().unwrap(),
            vec![None, Some(format!("bytes={partial_len}-"))]
        );
    }

    #[tokio::test]
    async fn resolve_checksum_rejects_non_404_minisig_errors_even_when_optional() {
        use gfl_testkit::{MockServer, Route};
        use minisign::{KeyAlgorithm, KeyPair};

        let kp = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let pk = kp.pk.to_base64();
        let hash = "c".repeat(64);
        let sums = format!("{hash}  rolling.iso\n");

        let srv = MockServer::start([
            ("/SHA256SUMS", Route::ok(sums)),
            ("/SHA256SUMS.minisig", Route::status(503)),
        ])
        .await;
        let iso = IsoSpec {
            filename: "rolling.iso".into(),
            size_bytes: 0,
            sha256: None,
            checksum_url: srv.url("/SHA256SUMS"),
            relative_path: "rolling.iso".into(),
        };
        let err = resolve_expected_checksum_verified_with_mirror(
            &reqwest::Client::new(),
            &iso,
            &[pk.as_str()],
            false,
            Some("https://gh-proxy.com/"),
        )
        .await
        .unwrap_err();
        assert!(
            err.to_string().contains("503"),
            "non-404 .minisig HTTP error must not be silently treated as Ok: {err}"
        );
    }

    #[tokio::test]
    async fn rolling_checksum_iso_succeeds_when_upstream_size_drifts_from_catalog_estimate() {
        use gfl_testkit::{MockServer, Route};

        // Upstream rebuilt the rolling ISO and its size grew from the catalog estimate (4096 -> 5120).
        let payload = vec![0x5Au8; 5120];
        let expected_sha = hex::encode(Sha256::digest(&payload));
        let srv = MockServer::start([("/bazzite-stable.iso", Route::ok(payload.clone()))]).await;

        let iso = IsoSpec {
            filename: "bazzite-stable.iso".into(),
            size_bytes: 4096, // stale catalog estimate
            sha256: None,     // rolling checksum
            checksum_url: String::new(),
            relative_path: "bazzite-stable.iso".into(),
        };
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("bazzite-stable.iso");
        let out = download_iso_with_fallback(
            &reqwest::Client::new(),
            &iso,
            &[srv.url("")],
            &dest,
            &expected_sha,
            &DownloadOptions::default(),
            |_| {},
        )
        .await
        .expect("rolling ISO whose size drifted from catalog estimate must succeed");
        assert_eq!(out, dest);
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
    }

    #[tokio::test]
    async fn http_416_unsatisfied_range_reuses_completed_part_and_corrupt_part_retries_single_mirror()
     {
        use std::sync::atomic::AtomicUsize;

        let payload = vec![0x7Cu8; 8192];
        let expected_sha = hex::encode(Sha256::digest(&payload));
        let full_get_hits = Arc::new(AtomicUsize::new(0));
        let range_416_hits = Arc::new(AtomicUsize::new(0));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload_srv = payload.clone();
        let full_hits_srv = full_get_hits.clone();
        let r416_hits_srv = range_416_hits.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let body = payload_srv.clone();
                let full_hits = full_hits_srv.clone();
                let r416_hits = r416_hits_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let range_hdr = req.lines().find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("range")
                            .then(|| v.trim().to_string())
                    });
                    if let Some(rh) = range_hdr
                        && let Some(start) = rh
                            .strip_prefix("bytes=")
                            .and_then(|s| s.strip_suffix('-'))
                            .and_then(|s| s.parse::<usize>().ok())
                    {
                        if start >= body.len() {
                            r416_hits.fetch_add(1, Ordering::SeqCst);
                            let hdr = format!(
                                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            return;
                        }
                        let slice = &body[start..];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            start,
                            body.len() - 1,
                            body.len(),
                            slice.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(slice).await;
                        return;
                    }
                    full_hits.fetch_add(1, Ordering::SeqCst);
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });

        let iso = IsoSpec {
            filename: "bazzite.iso".into(),
            size_bytes: 0,
            sha256: None,
            checksum_url: String::new(),
            relative_path: "bazzite.iso".into(),
        };
        let opts = DownloadOptions {
            attempts_per_mirror: 1,
            ..DownloadOptions::default()
        };
        let client = reqwest::Client::new();
        let base = format!("http://{addr}");

        // Case A: `.part` is already 100% complete on disk -> server responds HTTP 416 with
        // RFC 9110 `Content-Range: bytes */8192` -> verified and promoted with ZERO full GET!
        let tmp_ok = tempfile::tempdir().unwrap();
        let dest_ok = tmp_ok.path().join("bazzite.iso");
        std::fs::write(tmp_ok.path().join("bazzite.iso.part"), &payload).unwrap();
        let out_ok = download_iso_with_fallback(
            &client,
            &iso,
            std::slice::from_ref(&base),
            &dest_ok,
            &expected_sha,
            &opts,
            |_| {},
        )
        .await
        .expect("RFC 9110 HTTP 416 bytes */<total> must preserve completed .part");
        assert_eq!(out_ok, dest_ok);
        assert_eq!(std::fs::read(&dest_ok).unwrap(), payload);
        assert_eq!(range_416_hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            full_get_hits.load(Ordering::SeqCst),
            0,
            "completed .part should not be wiped and re-downloaded on HTTP 416"
        );

        // Case B: `.part` on disk has corrupt prefix on a single-mirror pool (`attempts_per_mirror: 1`)
        // -> resumed download fails SHA-256 -> deletes `.part` and retries ONCE from byte 0 -> succeeds!
        let tmp_bad = tempfile::tempdir().unwrap();
        let dest_bad = tmp_bad.path().join("bazzite.iso");
        std::fs::write(tmp_bad.path().join("bazzite.iso.part"), vec![0xEEu8; 4096]).unwrap();
        let out_bad = download_iso_with_fallback(
            &client,
            &iso,
            std::slice::from_ref(&base),
            &dest_bad,
            &expected_sha,
            &opts,
            |_| {},
        )
        .await
        .expect("corrupt resumed .part on single-mirror pool must retry from byte 0 and succeed");
        server.abort();
        assert_eq!(out_bad, dest_bad);
        assert_eq!(std::fs::read(&dest_bad).unwrap(), payload);
        assert_eq!(full_get_hits.load(Ordering::SeqCst), 1);
    }
}
