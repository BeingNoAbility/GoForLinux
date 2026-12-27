//! Live Flathub OSTree ref & static-delta verification against signed Flathub summaries.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use flate2::read::DeflateDecoder;
use futures::stream::{self, StreamExt};
use gfl_http::{is_captive_html, response_content_type};
use sha2::{Digest, Sha256};

use super::flatpak_ostree::{
    gunzip_bounded, is_loopback_test_mirror, ostree_arch_for_distro, resolve_transitive_ostree_refs,
};
use super::{MAX_ARCH_SUMMARY_BYTES, MAX_FILEZ_HEADER_BYTES, MAX_OSTREE_META_BYTES};
use crate::DownloadError;
use crate::gvariant::{
    FieldSpec, SummaryRefEntry, encode_tuple, extract_ostree_gpgsigs, is_safe_ostree_ref,
    ostree_delta_key, parse_arch_summary, parse_delta_index_from_scratch, parse_summary_idx,
    split_tuple,
};
use crate::openpgp::flathub_ostree_keyring;

/// Verify an OSTree `archive-z2` `.filez` object against its canonical OSTree SHA-256 object ID.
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

/// Request payload for [`verify_flatpak_ostree_refs_live`].
#[derive(Debug, Clone)]
pub struct FlatpakLiveVerifyRequest<'a> {
    pub repo_base_url: &'a str,
    pub arch: &'a str,
    pub app_ids: &'a [String],
    pub include_mangohud: bool,
    /// Maximum concurrent per-ref metadata probes (clamped to `1..=8`; `0` defaults to `8`).
    pub max_concurrency: usize,
}

/// Verified upstream Flathub OSTree ref & from-scratch static-delta metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatpakRefVerification {
    pub ref_name: String,
    pub commit_sha256: String,
    pub has_extra_data: bool,
    pub superblock_sha256: String,
}

/// Summary report returned by [`verify_flatpak_ostree_refs_live`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatpakLiveVerificationReport {
    pub arch: String,
    pub summary_sha256: String,
    pub total_summary_refs: usize,
    pub resolved_refs: Vec<FlatpakRefVerification>,
    pub online_only_apps: Vec<String>,
}

const LIVE_VERIFY_TIMEOUT: Duration = Duration::from_secs(15);
const LIVE_VERIFY_MAX_RETRIES: usize = 2;

fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

/// Shared pure-memory gunzip + SHA-256 verification + GVariant parse for `summaries/<sub_sha>.gz`,
/// consumed identically by both [`prefetch_flatpak_ostree_repo`] and [`fetch_and_verify_arch_summary`].
pub(super) async fn decode_and_parse_arch_summary_gz(
    sub_gz_bytes: Vec<u8>,
    expected_raw_sha: &str,
    arch: &str,
) -> Result<BTreeMap<String, SummaryRefEntry>, DownloadError> {
    let expected = expected_raw_sha.to_string();
    let sub_raw = tokio::task::spawn_blocking(move || {
        let raw = gunzip_bounded(&sub_gz_bytes, MAX_ARCH_SUMMARY_BYTES)?;
        let actual = hex::encode(Sha256::digest(&raw));
        if !actual.eq_ignore_ascii_case(&expected) {
            return Err(format!(
                "decompressed summary checksum mismatch (expected {expected}, got {actual})"
            ));
        }
        Ok::<Vec<u8>, String>(raw)
    })
    .await
    .map_err(|e| std::io::Error::other(e.to_string()))?
    .map_err(|e| {
        DownloadError::Checksum(format!(
            "corrupt Flathub `{expected_raw_sha}.gz` sub-summary: {e}"
        ))
    })?;

    parse_arch_summary(&sub_raw).map_err(|e| {
        DownloadError::Checksum(format!("failed to parse Flathub `{arch}` summary: {e}"))
    })
}

async fn fetch_live_bytes_with_retry(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, DownloadError> {
    let mut last_err = String::new();
    for attempt in 0..=LIVE_VERIFY_MAX_RETRIES {
        if attempt > 0 {
            let backoff = Duration::from_millis(500 * (1u64 << (attempt - 1)));
            tokio::time::sleep(backoff).await;
        }
        let resp = match client.get(url).timeout(LIVE_VERIFY_TIMEOUT).send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("{url}: {e}");
                continue;
            }
        };
        let status = resp.status();
        if is_retryable_status(status) {
            last_err = format!("{url}: HTTP {}", status.as_u16());
            continue;
        }
        if !status.is_success() {
            return Err(DownloadError::OstreeResolution(format!(
                "{url}: HTTP {}",
                status.as_u16()
            )));
        }
        let content_type = response_content_type(&resp).map(str::to_string);
        if is_captive_html(content_type.as_deref(), &[]) {
            return Err(DownloadError::AllMirrorsFailed(format!(
                "{url}: intercepted by HTML response"
            )));
        }
        if let Some(cl) = resp.content_length()
            && cl > max_bytes as u64
        {
            return Err(DownloadError::Checksum(format!(
                "{url}: content-length {cl} exceeds {max_bytes}-byte safety cap"
            )));
        }
        let mut buf = Vec::new();
        let mut stream = resp.bytes_stream();
        let mut stream_failed = None;
        loop {
            match tokio::time::timeout(LIVE_VERIFY_TIMEOUT, stream.next()).await {
                Ok(Some(Ok(chunk))) => {
                    if buf.len() + chunk.len() > max_bytes {
                        return Err(DownloadError::Checksum(format!(
                            "{url}: response exceeded {max_bytes}-byte safety cap"
                        )));
                    }
                    buf.extend_from_slice(&chunk);
                }
                Ok(Some(Err(e))) => {
                    stream_failed = Some(format!("{url}: {e}"));
                    break;
                }
                Ok(None) => break,
                Err(_) => {
                    stream_failed = Some(format!("{url}: stream timed out"));
                    break;
                }
            }
        }
        if let Some(err) = stream_failed {
            last_err = err;
            continue;
        }
        if is_captive_html(content_type.as_deref(), &buf[..buf.len().min(64)]) {
            return Err(DownloadError::AllMirrorsFailed(format!(
                "{url}: intercepted by HTML response"
            )));
        }
        return Ok(buf);
    }
    Err(DownloadError::AllMirrorsFailed(last_err))
}

async fn head_ok_with_retry(client: &reqwest::Client, url: &str) -> Result<(), DownloadError> {
    let mut last_err = String::new();
    for attempt in 0..=LIVE_VERIFY_MAX_RETRIES {
        if attempt > 0 {
            let backoff = Duration::from_millis(500 * (1u64 << (attempt - 1)));
            tokio::time::sleep(backoff).await;
        }
        match client.head(url).timeout(LIVE_VERIFY_TIMEOUT).send().await {
            Ok(resp) if resp.status() == reqwest::StatusCode::OK => return Ok(()),
            Ok(resp) if is_retryable_status(resp.status()) => {
                last_err = format!("{url}: HEAD HTTP {}", resp.status().as_u16());
            }
            Ok(resp) => {
                return Err(DownloadError::OstreeResolution(format!(
                    "{url}: HEAD HTTP {}",
                    resp.status().as_u16()
                )));
            }
            Err(e) => {
                last_err = format!("{url}: HEAD {e}");
            }
        }
    }
    Err(DownloadError::AllMirrorsFailed(last_err))
}

/// Fetch and verify `summary.idx` + `summary.idx.sig` + `summaries/<sub_sha>.gz` in memory
/// against `repo_base_url` for `arch`, returning `(sub_sha, parsed_arch_refs)`.
pub async fn fetch_and_verify_arch_summary(
    client: &reqwest::Client,
    repo_base_url: &str,
    arch: &str,
) -> Result<(String, BTreeMap<String, SummaryRefEntry>), DownloadError> {
    let base = repo_base_url.trim_end_matches('/');
    let idx_url = format!("{base}/summary.idx");
    let sig_url = format!("{base}/summary.idx.sig");

    let idx_bytes = fetch_live_bytes_with_retry(client, &idx_url, MAX_OSTREE_META_BYTES).await?;
    let sig_bytes = fetch_live_bytes_with_retry(client, &sig_url, MAX_OSTREE_META_BYTES).await?;
    if !is_loopback_test_mirror(base) {
        let sig_blobs = extract_ostree_gpgsigs(&sig_bytes).map_err(DownloadError::Checksum)?;
        flathub_ostree_keyring().verify_any_detached_blob(&idx_bytes, &sig_blobs)?;
    }
    let arch_map = parse_summary_idx(&idx_bytes)
        .map_err(|e| DownloadError::Checksum(format!("invalid summary.idx from {base}: {e}")))?;
    let sub_sha = arch_map.get(arch).cloned().ok_or_else(|| {
        DownloadError::OstreeResolution(format!("arch `{arch}` missing from {base}/summary.idx"))
    })?;

    let sub_url = format!("{base}/summaries/{sub_sha}.gz");
    let sub_gz = fetch_live_bytes_with_retry(client, &sub_url, MAX_ARCH_SUMMARY_BYTES).await?;
    let arch_refs = decode_and_parse_arch_summary_gz(sub_gz, &sub_sha, arch).await?;
    Ok((sub_sha, arch_refs))
}

/// Production-identical dry-run live verifier for Flathub OSTree refs & from-scratch static deltas.
///
/// Reuses the exact `summary.idx` -> `summaries/<sub_sha>.gz` verification and
/// `resolve_transitive_ostree_refs()` graph solver used by [`prefetch_flatpak_ostree_repo`], then
/// probes every resolved ref concurrently (up to `max_concurrency`, capped at 8) to confirm:
/// 1. `objects/<c0>/<c1>.commitmeta` returns HTTP 200;
/// 2. `delta-indexes/<d0>/<d1>.index` declares a valid from-scratch static delta for the commit;
/// 3. `deltas/<d0>/<d1>/superblock` returns HTTP 200.
pub async fn verify_flatpak_ostree_refs_live(
    client: &reqwest::Client,
    req: &FlatpakLiveVerifyRequest<'_>,
) -> Result<FlatpakLiveVerificationReport, DownloadError> {
    let base = req.repo_base_url.trim_end_matches('/').to_string();
    let arch = ostree_arch_for_distro(req.arch);
    let (sub_sha, arch_refs) = fetch_and_verify_arch_summary(client, &base, arch).await?;
    let total_summary_refs = arch_refs.len();

    let (resolved_refs, online_only_apps) =
        resolve_transitive_ostree_refs(&arch_refs, req.app_ids, arch, req.include_mangohud, true)?;

    let concurrency = if req.max_concurrency == 0 {
        8
    } else {
        req.max_concurrency.clamp(1, 8)
    };

    let probe_results = stream::iter(resolved_refs)
        .map(|ref_entry| {
            let base = base.clone();
            async move {
                if !is_safe_ostree_ref(&ref_entry.ref_name) {
                    return Err(format!("refused unsafe OSTree ref `{}`", ref_entry.ref_name));
                }
                let commit_hex = &ref_entry.commit_sha256;
                let (c0, c1) = (&commit_hex[..2], &commit_hex[2..]);
                let cmeta_url = format!("{base}/objects/{c0}/{c1}.commitmeta");
                head_ok_with_retry(client, &cmeta_url)
                    .await
                    .map_err(|e| format!("`{}` commitmeta: {e}", ref_entry.ref_name))?;

                let (d0, d1) = ostree_delta_key(&ref_entry.commit_bytes);
                let didx_url = format!("{base}/delta-indexes/{d0}/{d1}.index");
                let didx_bytes =
                    fetch_live_bytes_with_retry(client, &didx_url, MAX_OSTREE_META_BYTES)
                        .await
                        .map_err(|e| format!("`{}` delta-index: {e}", ref_entry.ref_name))?;
                let sb_sha = parse_delta_index_from_scratch(&didx_bytes, commit_hex)
                    .map_err(|e| format!("`{}` bad delta-index: {e}", ref_entry.ref_name))?
                    .ok_or_else(|| {
                        format!(
                            "`{}` delta-index has no from-scratch static delta for commit {commit_hex}",
                            ref_entry.ref_name
                        )
                    })?;

                let sb_url = format!("{base}/deltas/{d0}/{d1}/superblock");
                head_ok_with_retry(client, &sb_url)
                    .await
                    .map_err(|e| format!("`{}` superblock: {e}", ref_entry.ref_name))?;

                Ok(FlatpakRefVerification {
                    ref_name: ref_entry.ref_name,
                    commit_sha256: ref_entry.commit_sha256,
                    has_extra_data: ref_entry.has_extra_data,
                    superblock_sha256: sb_sha,
                })
            }
        })
        .buffered(concurrency)
        .collect::<Vec<_>>()
        .await;

    let mut verified = Vec::with_capacity(probe_results.len());
    let mut errors = Vec::new();
    for res in probe_results {
        match res {
            Ok(item) => verified.push(item),
            Err(err) => errors.push(err),
        }
    }
    if !errors.is_empty() {
        return Err(DownloadError::OstreeResolution(errors.join("; ")));
    }

    Ok(FlatpakLiveVerificationReport {
        arch: arch.to_string(),
        summary_sha256: sub_sha,
        total_summary_refs,
        resolved_refs: verified,
        online_only_apps,
    })
}
