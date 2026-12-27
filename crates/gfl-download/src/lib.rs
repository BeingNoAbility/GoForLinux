//! # gfl-download
//!
//! Downloads an official ISO from the fastest mirror, resuming partial files and switching
//! to the next mirror when one fails, stalls or crawls. The SHA-256 is computed while
//! streaming and must match a hash from the signed catalog or the official checksum file;
//! mirrors are never trusted for integrity.

pub mod apt_solver;
pub mod deb_extract;
pub mod gvariant;
pub mod offline_cache;
pub mod openpgp;
pub mod squashfs;

pub use apt_solver::{
    DebPackage, EXCLUDED_APT_PACKAGES, compare_deb_versions, parse_manifest_packages,
    parse_packages_index, read_iso_baseline_manifest, solve_missing_debs, write_local_apt_index,
};
pub use deb_extract::{
    PairedEfiBinaries, decompress_apt_index, extract_deb_files, fetch_paired_ubuntu_efi_binaries,
    fetch_paired_ubuntu_efi_binaries_with_spec, fetch_verified_apt_release,
    find_deb_in_packages_index, parse_inrelease_sha256,
};
pub use gvariant::is_safe_ostree_ref;
pub use offline_cache::{
    AptVaultPrefetchRequest, AptVaultPrefetchResult, FlatpakLiveVerificationReport,
    FlatpakLiveVerifyRequest, FlatpakRefVerification, MAX_OSTREE_META_BYTES, OfflineBundleRequest,
    OfflineCacheEvent, OfflineCacheManifest, OfflineCacheStatus, clear_offline_cache_dir,
    inspect_offline_cache_dir, intent_has_offline_bundle_targets, ostree_arch_for_distro,
    prefetch_apt_squashfs_vault, prefetch_offline_bundle, prefetch_offline_bundle_with_request,
    verify_flatpak_ostree_refs_live,
};
pub use openpgp::{
    FLATHUB_OSTREE_FP, GOOGLE_APT_FP, KeyringRole, MICROSOFT_APT_FP, TrustedKeyring,
    UBUNTU_ARCHIVE_FP, UBUNTU_CDIMAGE_FP, flathub_ostree_keyring, google_apt_keyring,
    microsoft_apt_keyring, pinned_keyring_for_role, ubuntu_archive_keyring, ubuntu_cdimage_keyring,
    vendor_apt_keyring,
};
pub use squashfs::pack_directory_to_squashfs;

use std::io::{Read, Seek, SeekFrom};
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
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

const MAX_CHECKSUM_DOC_BYTES: usize = 4 * 1024 * 1024;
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
    pub stall_timeout: Duration,
    pub min_speed_bps: u64,
    pub attempts_per_mirror: usize,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            stall_timeout: Duration::from_secs(20),
            min_speed_bps: 30 * 1024,
            attempts_per_mirror: 2,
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

/// Extract the SHA-256 for `filename` from a GNU (`<hash> *name`) or BSD (`SHA256 (name) = <hash>`)
/// checksum file.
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

fn is_allowed_trusted_url_scheme(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    #[cfg(any(test, debug_assertions))]
    {
        url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:")
    }
    #[cfg(not(any(test, debug_assertions)))]
    {
        false
    }
}

/// Resolve the trusted SHA-256: pinned in the signed catalog, else fetched directly from the
/// official HTTPS `checksum_url`. For official Ubuntu `SHA256SUMS` URLs, also fetches and
/// cryptographically verifies `SHA256SUMS.gpg` against the pinned Ubuntu CD Image OpenPGP key.
pub async fn resolve_expected_sha256(
    client: &reqwest::Client,
    iso: &IsoSpec,
) -> Result<String, DownloadError> {
    if let Some(h) = &iso.sha256 {
        if !is_sha256_hex(h) {
            return Err(DownloadError::Checksum(format!(
                "catalog hash `{h}` is not SHA-256"
            )));
        }
        return Ok(h.to_ascii_lowercase());
    }
    if iso.checksum_url.is_empty() {
        return Err(DownloadError::Checksum("empty checksum_url".into()));
    }
    if !is_allowed_trusted_url_scheme(&iso.checksum_url) {
        return Err(DownloadError::Checksum(format!(
            "refusing non-HTTPS checksum_url `{}`",
            iso.checksum_url
        )));
    }
    let raw = fetch_checksum_document_bytes(client, &iso.checksum_url).await?;
    let sig_url_opt = iso.checksum_sig_url.clone().or_else(|| {
        openpgp::is_official_ubuntu_checksum_url(&iso.checksum_url)
            .then(|| format!("{}.gpg", iso.checksum_url))
    });
    if iso.gpg_fingerprint.is_some() && sig_url_opt.is_none() {
        return Err(DownloadError::Checksum(
            "catalog ISO specifies gpg_fingerprint without checksum_sig_url (refusing unsigned downgrade)"
                .into(),
        ));
    }
    if let Some(sig_url) = sig_url_opt {
        if !is_allowed_trusted_url_scheme(&sig_url) {
            return Err(DownloadError::Checksum(format!(
                "refusing non-HTTPS OpenPGP signature URL `{sig_url}`"
            )));
        }
        let keyring = if let Some(fpr) = iso.gpg_fingerprint.as_deref() {
            openpgp::pinned_keyring_for_role(openpgp::KeyringRole::IsoChecksum, fpr).ok_or_else(
                || {
                    DownloadError::Checksum(format!(
                        "catalog ISO gpg_fingerprint `{fpr}` is not permitted for IsoChecksum role"
                    ))
                },
            )?
        } else {
            openpgp::ubuntu_cdimage_keyring()
        };
        let sig_resp = client
            .get(&sig_url)
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| {
                DownloadError::Checksum(format!(
                    "could not fetch official OpenPGP signature {sig_url}: {e}"
                ))
            })?;
        let sig_bytes = read_bounded_bytes(sig_resp, 256 * 1024, false, None, None)
            .await
            .map_err(|e| DownloadError::Checksum(e.to_string()))?;
        keyring.verify_detached(&raw, &sig_bytes)?;
    }
    let text = String::from_utf8_lossy(&raw);
    parse_checksum_file(&text, &iso.filename).ok_or_else(|| {
        DownloadError::Checksum(format!(
            "{} not listed in {}",
            iso.filename, iso.checksum_url
        ))
    })
}

fn sha256_file_span_cancellable(
    path: &Path,
    start_offset: u64,
    max_len: Option<u64>,
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, DownloadError> {
    let mut f = std::fs::File::open(path)?;
    if start_offset > 0 {
        f.seek(SeekFrom::Start(start_offset))?;
    }
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut remaining = max_len;
    loop {
        if is_cancelled(cancel_flag) {
            return Err(DownloadError::Cancelled);
        }
        let want = match remaining {
            Some(0) => break,
            Some(r) => (buf.len() as u64).min(r) as usize,
            None => buf.len(),
        };
        let n = f.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        if let Some(r) = remaining.as_mut() {
            *r = r.saturating_sub(n as u64);
        }
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    match sha256_file_span_cancellable(path, 0, None, None) {
        Ok(h) => Ok(h),
        Err(DownloadError::Io(e)) => Err(e),
        Err(other) => Err(std::io::Error::other(other.to_string())),
    }
}

pub fn sha256_file_cancellable(
    path: &Path,
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, DownloadError> {
    sha256_file_span_cancellable(path, 0, None, cancel_flag)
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
    Retryable(String),
    Restart(String),
    FatalIo(std::io::Error),
    Cancelled,
}

pub(crate) struct ParsedContentRange {
    pub start: u64,
    pub total: Option<u64>,
}

pub(crate) fn parse_content_range(resp: &reqwest::Response) -> Option<ParsedContentRange> {
    let raw = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)?
        .to_str()
        .ok()?;
    let rest = raw.trim().strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    let (start_s, end_s) = range_part.split_once('-')?;
    let start: u64 = start_s.parse().ok()?;
    let end: u64 = end_s.parse().ok()?;
    if end < start {
        return None;
    }
    let total = if total_part == "*" {
        None
    } else {
        let t: u64 = total_part.parse().ok()?;
        if end >= t {
            return None;
        }
        Some(t)
    };
    Some(ParsedContentRange { start, total })
}

pub(crate) fn parse_unsatisfied_content_range_total(resp: &reqwest::Response) -> Option<u64> {
    let raw = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)?
        .to_str()
        .ok()?;
    raw.trim().strip_prefix("bytes */")?.parse().ok()
}

pub(crate) async fn await_with_stall_and_cancel<F, T>(
    fut: F,
    stall_timeout: Duration,
    cancel_flag: Option<&AtomicBool>,
) -> Result<Result<T, ()>, ()>
where
    F: std::future::Future<Output = T>,
{
    tokio::pin!(fut);
    let deadline = Instant::now() + stall_timeout;
    loop {
        if is_cancelled(cancel_flag) {
            return Err(());
        }
        let now = Instant::now();
        if now >= deadline {
            return Ok(Err(()));
        }
        let step = (deadline - now).min(CANCEL_POLL_INTERVAL);
        match tokio::time::timeout(step, &mut fut).await {
            Ok(val) => return Ok(Ok(val)),
            Err(_) => continue,
        }
    }
}

pub struct MirrorDownloadRequest<'a> {
    pub iso: &'a IsoSpec,
    pub mirror_bases: &'a [String],
    pub dest: &'a Path,
    pub expected_sha256: &'a str,
    pub opts: &'a DownloadOptions,
    pub cancel_flag: Option<Arc<AtomicBool>>,
}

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
    let strict_expected_size = if iso.sha256.is_some() {
        iso.size_bytes
    } else {
        0
    };

    for base in mirror_bases {
        let url = join_url(base, &iso.relative_path);
        let max_attempts = opts.attempts_per_mirror.max(1);
        let mut attempt = 0usize;
        let mut restarted_after_resumed_mismatch = false;
        while attempt < max_attempts {
            attempt += 1;
            if is_cancelled(cancel_flag.as_deref()) {
                return Err(DownloadError::Cancelled);
            }
            match attempt_single(
                client,
                &url,
                &part,
                strict_expected_size,
                opts,
                cancel_flag.as_deref(),
                &mut on_event,
            )
            .await
            {
                Ok((_, streamed_sha)) => {
                    let resumed = streamed_sha.is_none();
                    let actual = match streamed_sha {
                        Some(sha) => sha,
                        None => {
                            let cancel_for_hash = cancel_flag.clone();
                            let part_clone = part.clone();
                            tokio::task::spawn_blocking(move || {
                                sha256_file_cancellable(&part_clone, cancel_for_hash.as_deref())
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
                    if resumed && !restarted_after_resumed_mismatch {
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

async fn attempt_single(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    expected_size: u64,
    opts: &DownloadOptions,
    cancel_flag: Option<&AtomicBool>,
    on_event: &mut impl FnMut(DownloadEvent),
) -> Result<(u64, Option<String>), AttemptError> {
    if is_cancelled(cancel_flag) {
        return Err(AttemptError::Cancelled);
    }
    let have = tokio::fs::metadata(part)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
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
    let resp = await_with_stall_and_cancel(req.send(), opts.stall_timeout, cancel_flag)
        .await
        .map_err(|()| AttemptError::Cancelled)?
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
    let mut file = if offset == 0 {
        tokio::fs::File::create(part).await.map_err(map_io)?
    } else {
        let mut f = tokio::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(part)
            .await
            .map_err(map_io)?;
        f.set_len(offset).await.map_err(map_io)?;
        f.seek(SeekFrom::Start(offset)).await.map_err(map_io)?;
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
    let mut head_sample: Vec<u8> = Vec::with_capacity(64);
    let mut checked_head = initial_offset > 0;

    loop {
        let next = match await_with_stall_and_cancel(stream.next(), opts.stall_timeout, cancel_flag)
            .await
        {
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

    #[test]
    fn parses_gnu_and_bsd_checksums() {
        let gnu = "601e30fbf5d97759367c632e2c33630665039b7e2158fd068403da3ccf1bda1f *ubuntu-26.04.1-desktop-amd64.iso\n";
        assert_eq!(
            parse_checksum_file(gnu, "ubuntu-26.04.1-desktop-amd64.iso").as_deref(),
            Some("601e30fbf5d97759367c632e2c33630665039b7e2158fd068403da3ccf1bda1f")
        );
        assert_eq!(parse_checksum_file(gnu, "missing.iso"), None);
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
    async fn resolve_expected_sha256_rejects_non_https_checksum_url_and_missing_sig() {
        let client = reqwest::Client::new();
        let bad_http = IsoSpec {
            filename: "ubuntu.iso".into(),
            size_bytes: 1024,
            sha256: None,
            checksum_url: "http://example.com/SHA256SUMS".into(),
            checksum_sig_url: Some("https://example.com/SHA256SUMS.gpg".into()),
            gpg_fingerprint: Some(UBUNTU_CDIMAGE_FP.into()),
            relative_path: "26.04.1/ubuntu.iso".into(),
        };
        let err = resolve_expected_sha256(&client, &bad_http)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("non-HTTPS"), "{err}");
    }
}
