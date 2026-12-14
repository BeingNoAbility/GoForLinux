//! ISO & Linux To Go golden image mirror-ranking, resumable downloading, local verification,
//! first-party Minisign checksum enforcement, and local image cache management.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gfl_catalog::TRUSTED_CHECKSUM_PUBKEYS;
use gfl_download::{
    DownloadEvent, DownloadOptions, download_iso_with_fallback_cancellable,
    resolve_expected_checksum_verified, resolve_expected_sha256_verified, sha256_file,
    sha256_file_cancellable,
};
use gfl_mirror::{ProbeConfig, rank_pool};
use gfl_schema::{
    DistroSpec, IsoSource, IsoSourceKind, IsoSpec, RegionProfile, RemoteCatalog, ToGoImageSpec,
    region_tags,
};
use gfl_usb::{UsbLayout, analyze, check_layout, select_usb_layout};
use serde::{Deserialize, Serialize};

use crate::EngineError;

/// Environment opt-out strictly for local/pre-secret testing when first-party `SHA256SUMS.minisig`
/// has not yet been published by CI. Never enabled by default.
pub const ALLOW_UNSIGNED_FIRST_PARTY_ENV: &str = "GFL_ALLOW_UNSIGNED_FIRST_PARTY_CHECKSUM";

/// Returns `true` when `url` points to a first-party GoForLinux-controlled release/pages endpoint
/// whose `SHA256SUMS` must be verified with GoForLinux's Minisign public key ring.
///
/// Uses strict URL parsing (`https` scheme + exact host + path prefix) so lookalike domains or
/// third-party paths containing `BeingNoAbility/GoForLinux` are never confused.
pub fn is_first_party_checksum_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_lc = host.to_ascii_lowercase();
    let path = parsed.path();
    (host_lc == "github.com"
        && path
            .to_ascii_lowercase()
            .starts_with("/beingnoability/goforlinux/"))
        || (host_lc == "beingnoability.github.io"
            && path.to_ascii_lowercase().starts_with("/goforlinux/"))
}

/// Determines whether `resolve_expected_sha256_verified` MUST fail-closed if `<checksum_url>.minisig`
/// is missing or invalid.
///
/// Policy:
/// - If `iso.sha256` is already pinned inside the Minisign-signed catalog, no remote checksum fetch
///   occurs (`false`).
/// - For first-party GoForLinux assets (e.g. Linux To Go `SHA256SUMS` on GitHub Releases / Pages),
///   enforces `require_signature = true` by default — preventing silent downgrade to unsigned HTTP
///   checksums. Upstream distro hosts (`releases.ubuntu.com`, `dl.fedoraproject.org`,
///   `download.bazzite.gg`) do not carry GoForLinux `.minisig` files and verify via HTTPS + pinned
///   catalog metadata.
/// - For local pre-secret development/KVM smoke tests only, setting
///   `GFL_ALLOW_UNSIGNED_FIRST_PARTY_CHECKSUM=1` explicitly opts out (logged as a warning).
pub fn should_require_checksum_signature(iso: &IsoSpec) -> bool {
    if iso.sha256.is_some() {
        return false;
    }
    if !is_first_party_checksum_url(&iso.checksum_url) {
        return false;
    }
    #[cfg(debug_assertions)]
    if std::env::var(ALLOW_UNSIGNED_FIRST_PARTY_ENV)
        .ok()
        .is_some_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
    {
        tracing::warn!(
            checksum_url = %iso.checksum_url,
            env = ALLOW_UNSIGNED_FIRST_PARTY_ENV,
            "explicitly allowing unsigned first-party checksum for local debug/dev testing"
        );
        return false;
    }
    true
}

/// Adapt a [`ToGoImageSpec`] into an [`IsoSpec`] so To-Go golden images reuse the exact same
/// mirror-fallback, resumable HTTP Range, and SHA-256 verification pipeline.
///
/// Leaves `size_bytes = 0` because `tg.compressed_bytes` is a catalog estimate whereas each monthly
/// rebuild's zstd output length varies; setting `0` lets cache reuse & HTTP Content-Length use the
/// actual artifact size verified against `SHA256SUMS`.
pub fn togo_as_iso_spec(tg: &ToGoImageSpec) -> IsoSpec {
    IsoSpec {
        filename: tg.filename.clone(),
        size_bytes: 0,
        sha256: tg.sha256.clone(),
        checksum_url: tg.checksum_url.clone(),
        relative_path: tg.relative_path.clone(),
    }
}

/// Unified streaming progress event emitted during local verification or remote download of an
/// ISO or Linux To Go golden image.
#[derive(Debug, Clone)]
pub enum MediaAcquireEvent {
    ResolvingChecksum { distro_id: String },
    VerifyingLocal { path: PathBuf },
    Download(DownloadEvent),
}

fn check_cancelled(cancel: Option<&Arc<AtomicBool>>) -> Result<(), EngineError> {
    if cancel.is_some_and(|f| f.load(Ordering::Relaxed)) {
        Err(EngineError::Cancelled)
    } else {
        Ok(())
    }
}

/// Acquire and SHA-256-verify either a local or downloaded distribution ISO with live streaming
/// events, mirror ranking/fallback, first-party signature policy, and cooperative cancellation.
#[allow(clippy::too_many_arguments)]
pub async fn acquire_verified_iso_stream<F>(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    spec: &DistroSpec,
    iso_source: &IsoSource,
    skip_local_checksum: bool,
    iso_cache_dir: &Path,
    region: RegionProfile,
    timezone: &str,
    preferred_mirrors: &[String],
    cancel: Option<Arc<AtomicBool>>,
    mut on_event: F,
) -> Result<(PathBuf, Option<String>), EngineError>
where
    F: FnMut(MediaAcquireEvent),
{
    check_cancelled(cancel.as_ref())?;
    let require_sig = should_require_checksum_signature(&spec.iso);
    match iso_source.kind {
        IsoSourceKind::Local => {
            let raw = iso_source
                .local_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    EngineError::Msg("Please select a local official ISO file.".into())
                })?;
            let p = PathBuf::from(raw);
            if !p.exists() {
                return Err(EngineError::Msg(format!(
                    "Local ISO file not found: {}",
                    p.display()
                )));
            }
            if skip_local_checksum {
                return Ok((p, None));
            }
            on_event(MediaAcquireEvent::ResolvingChecksum {
                distro_id: spec.id.clone(),
            });
            let expected = resolve_expected_sha256_verified(
                client,
                &spec.iso,
                TRUSTED_CHECKSUM_PUBKEYS,
                require_sig,
            )
            .await?;
            check_cancelled(cancel.as_ref())?;
            on_event(MediaAcquireEvent::VerifyingLocal { path: p.clone() });
            let p_hash = p.clone();
            let cancel_clone = cancel.clone();
            let actual = tokio::task::spawn_blocking(move || {
                sha256_file_cancellable(&p_hash, cancel_clone.as_deref())
            })
            .await
            .map_err(|e| EngineError::Msg(e.to_string()))??;
            if !actual.eq_ignore_ascii_case(&expected) {
                return Err(EngineError::Msg(format!(
                    "ISO SHA-256 mismatch (expected {expected}, got {actual}). Re-download the official ISO or explicitly bypass verification."
                )));
            }
            on_event(MediaAcquireEvent::Download(DownloadEvent::Verified {
                sha256: actual.clone(),
            }));
            Ok((p, Some(actual)))
        }
        IsoSourceKind::Download => {
            on_event(MediaAcquireEvent::ResolvingChecksum {
                distro_id: spec.id.clone(),
            });
            let resolved = resolve_expected_checksum_verified(
                client,
                &spec.iso,
                TRUSTED_CHECKSUM_PUBKEYS,
                require_sig,
            )
            .await?;
            let expected = resolved.sha256;
            check_cancelled(cancel.as_ref())?;
            let dest = iso_cache_dir.join(&spec.iso.filename);
            let mirrors = if !preferred_mirrors.is_empty() {
                preferred_mirrors.to_vec()
            } else {
                let tags = region_tags(region, timezone);
                let iso_pool = cat.pool(spec, &spec.pools.iso)?;
                rank_pool(
                    client,
                    &spec.pools.iso,
                    iso_pool,
                    Some(&spec.iso.relative_path),
                    &tags,
                    &ProbeConfig::default(),
                )
                .await
                .ordered_fallback_urls
            };
            check_cancelled(cancel.as_ref())?;
            let mut verified_digest = expected.clone();
            let dl_opts = DownloadOptions {
                pre_resolved_multipart: Some(resolved.multipart_parts),
                ..DownloadOptions::default()
            };
            let path = download_iso_with_fallback_cancellable(
                client,
                &spec.iso,
                &mirrors,
                &dest,
                &expected,
                &dl_opts,
                cancel,
                |ev| {
                    if let DownloadEvent::Verified { ref sha256 } = ev {
                        verified_digest = sha256.clone();
                    }
                    on_event(MediaAcquireEvent::Download(ev));
                },
            )
            .await?;
            Ok((path, Some(verified_digest)))
        }
    }
}

/// Acquire and SHA-256-verify either a local or downloaded Linux To Go `.raw.zst` golden image
/// with live streaming events, mirror ranking/fallback, first-party Minisign enforcement, and
/// cooperative cancellation.
#[allow(clippy::too_many_arguments)]
pub async fn acquire_verified_togo_image_stream<F>(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    spec: &DistroSpec,
    iso_source: &IsoSource,
    skip_local_checksum: bool,
    iso_cache_dir: &Path,
    region: RegionProfile,
    timezone: &str,
    cancel: Option<Arc<AtomicBool>>,
    mut on_event: F,
) -> Result<(PathBuf, Option<String>), EngineError>
where
    F: FnMut(MediaAcquireEvent),
{
    check_cancelled(cancel.as_ref())?;
    match iso_source.kind {
        IsoSourceKind::Local => {
            let raw = iso_source
                .local_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    EngineError::Msg(
                        "Please select a local `.raw.zst` or `.raw` Linux To Go image.".into(),
                    )
                })?;
            let p = PathBuf::from(raw);
            if !p.exists() {
                return Err(EngineError::Msg(format!(
                    "Local Linux To Go image not found: {}",
                    p.display()
                )));
            }
            if let Some(tg) = spec.togo.as_ref().filter(|_| !skip_local_checksum) {
                let dl_spec = togo_as_iso_spec(tg);
                let require_sig = should_require_checksum_signature(&dl_spec);
                on_event(MediaAcquireEvent::ResolvingChecksum {
                    distro_id: spec.id.clone(),
                });
                let expected = resolve_expected_sha256_verified(
                    client,
                    &dl_spec,
                    TRUSTED_CHECKSUM_PUBKEYS,
                    require_sig,
                )
                .await?;
                check_cancelled(cancel.as_ref())?;
                on_event(MediaAcquireEvent::VerifyingLocal { path: p.clone() });
                let p_hash = p.clone();
                let cancel_clone = cancel.clone();
                let actual = tokio::task::spawn_blocking(move || {
                    sha256_file_cancellable(&p_hash, cancel_clone.as_deref())
                })
                .await
                .map_err(|e| EngineError::Msg(e.to_string()))??;
                if !actual.eq_ignore_ascii_case(&expected) {
                    return Err(EngineError::Msg(format!(
                        "Linux To Go image SHA-256 mismatch (expected {expected}, got {actual})."
                    )));
                }
                on_event(MediaAcquireEvent::Download(DownloadEvent::Verified {
                    sha256: actual.clone(),
                }));
                Ok((p, Some(actual)))
            } else {
                Ok((p, None))
            }
        }
        IsoSourceKind::Download => {
            let tg = spec.togo.as_ref().ok_or_else(|| {
                EngineError::Msg(format!(
                    "Distribution `{}` does not publish an official Linux To Go golden image; choose a local `.raw.zst` file.",
                    spec.id
                ))
            })?;
            let dl_spec = togo_as_iso_spec(tg);
            let require_sig = should_require_checksum_signature(&dl_spec);
            on_event(MediaAcquireEvent::ResolvingChecksum {
                distro_id: spec.id.clone(),
            });
            let resolved = resolve_expected_checksum_verified(
                client,
                &dl_spec,
                TRUSTED_CHECKSUM_PUBKEYS,
                require_sig,
            )
            .await?;
            let expected = resolved.sha256;
            check_cancelled(cancel.as_ref())?;
            let dest = iso_cache_dir.join(&tg.filename);
            let tags = region_tags(region, timezone);
            let togo_pool = cat.pool(spec, &tg.pool)?;
            let mirrors = rank_pool(
                client,
                &tg.pool,
                togo_pool,
                None,
                &tags,
                &ProbeConfig::default(),
            )
            .await
            .ordered_fallback_urls;
            check_cancelled(cancel.as_ref())?;

            let mut verified_digest = expected.clone();
            let dl_opts = DownloadOptions {
                pre_resolved_multipart: Some(resolved.multipart_parts),
                ..DownloadOptions::default()
            };
            let path = download_iso_with_fallback_cancellable(
                client,
                &dl_spec,
                &mirrors,
                &dest,
                &expected,
                &dl_opts,
                cancel,
                |ev| {
                    if let DownloadEvent::Verified { ref sha256 } = ev {
                        verified_digest = sha256.clone();
                    }
                    on_event(MediaAcquireEvent::Download(ev));
                },
            )
            .await?;
            Ok((path, Some(verified_digest)))
        }
    }
}

/// Download an official distribution ISO using fastest-mirror ranking, resumable fallback,
/// detached `.minisig` checksum verification (enforced on first-party assets), and SHA-256 check.
#[allow(clippy::too_many_arguments)]
pub async fn download_distro_iso<F>(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    distro_id: &str,
    out: &Path,
    region: RegionProfile,
    timezone: &str,
    preferred_mirrors: &[String],
    cancel: Option<Arc<AtomicBool>>,
    on_event: F,
) -> Result<(PathBuf, String), EngineError>
where
    F: FnMut(DownloadEvent),
{
    let spec = cat.distro(distro_id)?;
    let fallback_urls = if !preferred_mirrors.is_empty() {
        preferred_mirrors.to_vec()
    } else {
        let tags = region_tags(region, timezone);
        let iso_pool = cat.pool(spec, &spec.pools.iso)?;
        let report = rank_pool(
            client,
            &spec.pools.iso,
            iso_pool,
            Some(&spec.iso.relative_path),
            &tags,
            &ProbeConfig::default(),
        )
        .await;
        report.ordered_fallback_urls
    };

    let require_sig = should_require_checksum_signature(&spec.iso);
    let resolved = resolve_expected_checksum_verified(
        client,
        &spec.iso,
        TRUSTED_CHECKSUM_PUBKEYS,
        require_sig,
    )
    .await?;
    let expected = resolved.sha256;
    let dl_opts = DownloadOptions {
        pre_resolved_multipart: Some(resolved.multipart_parts),
        ..DownloadOptions::default()
    };
    let path = download_iso_with_fallback_cancellable(
        client,
        &spec.iso,
        &fallback_urls,
        out,
        &expected,
        &dl_opts,
        cancel,
        on_event,
    )
    .await?;
    Ok((path, expected))
}

/// Download an official `.raw.zst` Linux To Go golden portable SSD image with mirror fallback,
/// enforced first-party `.minisig` checksum verification, and SHA-256 verification.
#[allow(clippy::too_many_arguments)]
pub async fn download_togo_image<F>(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    distro_id: &str,
    out: &Path,
    region: RegionProfile,
    timezone: &str,
    cancel: Option<Arc<AtomicBool>>,
    on_event: F,
) -> Result<(PathBuf, String), EngineError>
where
    F: FnMut(DownloadEvent),
{
    let spec = cat.distro(distro_id)?;
    let tg = spec.togo.as_ref().ok_or_else(|| {
        EngineError::Msg(format!(
            "distro `{distro_id}` does not define a `.raw.zst` Linux To Go golden image in the catalog"
        ))
    })?;
    let dl_spec = togo_as_iso_spec(tg);
    let tags = region_tags(region, timezone);
    let pool = cat.pool(spec, &tg.pool)?;
    let report = rank_pool(client, &tg.pool, pool, None, &tags, &ProbeConfig::default()).await;
    let require_sig = should_require_checksum_signature(&dl_spec);
    let expected =
        resolve_expected_sha256_verified(client, &dl_spec, TRUSTED_CHECKSUM_PUBKEYS, require_sig)
            .await?;
    let path = download_iso_with_fallback_cancellable(
        client,
        &dl_spec,
        &report.ordered_fallback_urls,
        out,
        &expected,
        &DownloadOptions::default(),
        cancel,
        on_event,
    )
    .await?;
    Ok((path, expected))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IsoVerificationSummary {
    pub iso: PathBuf,
    pub volume_label: String,
    pub file_count: usize,
    pub total_file_bytes: u64,
    pub has_uefi_x64_loader: bool,
    pub usb_layout: UsbLayout,
    pub sha256: Option<String>,
    pub expected_sha256: Option<String>,
}

/// Verify a local Linux ISO's UEFI x86_64 layout and optional explicit or catalog SHA-256 checksum.
pub async fn verify_local_iso_detailed(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    iso: &Path,
    distro: Option<&str>,
    explicit_sha256: Option<&str>,
    always_compute_sha256: bool,
) -> Result<IsoVerificationSummary, EngineError> {
    let (analysis, _) = analyze(iso)?;
    check_layout(&analysis)?;
    let layout = select_usb_layout(&analysis)?;
    let expected = match (explicit_sha256, distro) {
        (Some(explicit), _) => Some(explicit.trim().to_ascii_lowercase()),
        (None, Some(d_id)) => {
            let spec = cat.distro(d_id)?;
            let require_sig = should_require_checksum_signature(&spec.iso);
            Some(
                resolve_expected_sha256_verified(
                    client,
                    &spec.iso,
                    TRUSTED_CHECKSUM_PUBKEYS,
                    require_sig,
                )
                .await?,
            )
        }
        (None, None) => None,
    };
    let actual = if expected.is_some() || always_compute_sha256 {
        Some(sha256_file(iso)?)
    } else {
        None
    };
    if let (Some(exp), Some(act)) = (&expected, &actual)
        && !act.eq_ignore_ascii_case(exp)
    {
        return Err(EngineError::Msg(format!(
            "ISO SHA-256 mismatch (expected {exp}, got {act})"
        )));
    }
    Ok(IsoVerificationSummary {
        iso: iso.to_path_buf(),
        volume_label: analysis.volume_label,
        file_count: analysis.file_count,
        total_file_bytes: analysis.total_file_bytes,
        has_uefi_x64_loader: analysis.has_uefi_x64_loader,
        usb_layout: layout,
        sha256: actual,
        expected_sha256: expected,
    })
}

/// Detailed non-failing inspection of a local ISO (layout validity, oversized files, optional SHA-256)
/// shared by Desktop UI pre-checks and diagnostic tooling.
#[derive(Debug, Clone, Serialize)]
pub struct LocalIsoInspection {
    pub path: String,
    pub volume_label: String,
    pub file_count: usize,
    pub total_file_bytes: u64,
    pub has_uefi_x64_loader: bool,
    pub oversized_files: Vec<String>,
    pub usb_layout: Option<UsbLayout>,
    pub layout_valid: bool,
    pub layout_error: Option<String>,
    pub sha256: Option<String>,
    pub expected_sha256: Option<String>,
    pub checksum_matched: Option<bool>,
}

/// Inspect a local ISO without rejecting layout errors (surfaces them cleanly in [`LocalIsoInspection`]).
pub async fn inspect_local_iso(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    iso_path: &Path,
    distro_id: &str,
    verify_checksum: bool,
) -> Result<LocalIsoInspection, EngineError> {
    let expected_sha256 = match cat.distro(distro_id).ok() {
        Some(d) if verify_checksum => {
            let require_sig = should_require_checksum_signature(&d.iso);
            resolve_expected_sha256_verified(client, &d.iso, TRUSTED_CHECKSUM_PUBKEYS, require_sig)
                .await
                .ok()
                .or_else(|| d.iso.sha256.clone())
        }
        Some(d) => d.iso.sha256.clone(),
        None => None,
    };

    let p_clone = iso_path.to_path_buf();
    let (analysis, sha256) = tokio::task::spawn_blocking(move || -> Result<_, EngineError> {
        let (a, _) = analyze(&p_clone)?;
        let digest = if verify_checksum {
            Some(sha256_file(&p_clone)?)
        } else {
            None
        };
        Ok((a, digest))
    })
    .await
    .map_err(|e| EngineError::Msg(e.to_string()))??;

    let usb_layout = select_usb_layout(&analysis).ok();
    let layout_err = check_layout(&analysis).err().map(|e| e.to_string());
    let checksum_matched = match (&sha256, &expected_sha256) {
        (Some(a), Some(e)) => Some(a.eq_ignore_ascii_case(e)),
        _ => None,
    };

    Ok(LocalIsoInspection {
        path: iso_path.to_string_lossy().into_owned(),
        volume_label: analysis.volume_label,
        file_count: analysis.file_count,
        total_file_bytes: analysis.total_file_bytes,
        has_uefi_x64_loader: analysis.has_uefi_x64_loader,
        oversized_files: analysis.oversized_files,
        usb_layout,
        layout_valid: layout_err.is_none(),
        layout_error: layout_err,
        sha256,
        expected_sha256,
        checksum_matched,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CachedIsoEntry {
    pub filename: String,
    pub distro_id: Option<String>,
    pub size_bytes: u64,
    pub expected_bytes: Option<u64>,
    pub is_partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IsoCacheStatus {
    pub cache_dir: String,
    pub total_bytes: u64,
    pub entries: Vec<CachedIsoEntry>,
}

/// Reject traversal/control characters and restrict cached image names to known ISO / To-Go artifacts.
pub fn is_safe_cached_iso_filename(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.len() > 160
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || trimmed
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':' | '\0') || c.is_control())
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.ends_with(".iso")
        || lower.ends_with(".iso.part")
        || lower.ends_with(".iso.chunk.part")
        || lower.ends_with(".iso.parts.state")
        || lower.ends_with(".raw.zst")
        || lower.ends_with(".raw.zst.part")
        || lower.ends_with(".raw.zst.chunk.part")
        || lower.ends_with(".raw.zst.parts.state")
        || lower.ends_with(".img.zst")
        || lower.ends_with(".img.zst.part")
        || lower.ends_with(".img.zst.chunk.part")
        || lower.ends_with(".img.zst.parts.state")
}

/// Inspect cached ISOs, `.raw.zst` To-Go golden images, and `.part` resumes in `cache_dir`.
pub fn inspect_iso_cache_dir(cache_dir: &Path, catalog: &RemoteCatalog) -> IsoCacheStatus {
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;

    if let Ok(rd) = std::fs::read_dir(cache_dir) {
        for item in rd.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(item.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            let filename = item.file_name().to_string_lossy().into_owned();
            if !is_safe_cached_iso_filename(&filename) {
                continue;
            }
            let lower_name = filename.to_ascii_lowercase();
            let is_partial = lower_name.ends_with(".part") || lower_name.ends_with(".parts.state");
            let base_name = filename
                .strip_suffix(".chunk.part")
                .or_else(|| filename.strip_suffix(".parts.state"))
                .or_else(|| filename.strip_suffix(".part"))
                .unwrap_or(&filename);
            let mut distro_id = None;
            let mut expected_bytes = None;
            for d in &catalog.distros {
                if d.iso.filename.eq_ignore_ascii_case(base_name) {
                    distro_id = Some(d.id.clone());
                    expected_bytes = (d.iso.size_bytes > 0).then_some(d.iso.size_bytes);
                    break;
                }
                if let Some(tg) = &d.togo
                    && tg.filename.eq_ignore_ascii_case(base_name)
                {
                    distro_id = Some(d.id.clone());
                    expected_bytes = (tg.compressed_bytes > 0).then_some(tg.compressed_bytes);
                    break;
                }
            }
            let size_bytes = meta.len();
            total_bytes = total_bytes.saturating_add(size_bytes);
            entries.push(CachedIsoEntry {
                filename,
                distro_id,
                size_bytes,
                expected_bytes,
                is_partial,
            });
        }
    }

    entries.sort_by(|a, b| a.filename.cmp(&b.filename));
    IsoCacheStatus {
        cache_dir: cache_dir.to_string_lossy().into_owned(),
        total_bytes,
        entries,
    }
}

/// Safely remove one cached ISO / To-Go image file and return the updated cache status.
pub fn delete_cached_iso_file(
    cache_dir: &Path,
    filename: &str,
    catalog: &RemoteCatalog,
) -> Result<IsoCacheStatus, EngineError> {
    let clean = filename.trim();
    if !is_safe_cached_iso_filename(clean) {
        return Err(EngineError::Msg(format!(
            "Refusing unsafe cached image filename `{clean}`."
        )));
    }
    let target = cache_dir.join(clean);
    match std::fs::remove_file(&target) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(EngineError::Msg(format!("Failed to delete `{clean}`: {e}")));
        }
    }
    Ok(inspect_iso_cache_dir(cache_dir, catalog))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_catalog::bundled_catalog;

    #[test]
    fn first_party_checksum_url_policy_is_strict_and_unspoofable() {
        assert!(is_first_party_checksum_url(
            "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS"
        ));
        assert!(is_first_party_checksum_url(
            "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-2026-12-14/SHA256SUMS"
        ));
        assert!(is_first_party_checksum_url(
            "https://beingnoability.github.io/GoForLinux/catalog/SHA256SUMS"
        ));

        // Upstream third-party distro checksums must NOT require GoForLinux's Minisign key.
        assert!(!is_first_party_checksum_url(
            "https://releases.ubuntu.com/26.04/SHA256SUMS"
        ));
        assert!(!is_first_party_checksum_url(
            "https://dl.fedoraproject.org/pub/fedora/linux/releases/45/KDE/x86_64/iso/Fedora-KDE-45-1.4-x86_64-CHECKSUM"
        ));
        assert!(!is_first_party_checksum_url(
            "https://download.bazzite.gg/bazzite-stable-amd64.iso-CHECKSUM"
        ));

        // Reject plaintext HTTP and lookalike host/path spoofs.
        assert!(!is_first_party_checksum_url(
            "http://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS"
        ));
        assert!(!is_first_party_checksum_url(
            "https://evil.example/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS"
        ));
        assert!(!is_first_party_checksum_url(
            "https://github.com.evil.example/BeingNoAbility/GoForLinux/SHA256SUMS"
        ));
    }

    #[test]
    fn should_require_signature_enforces_togo_first_party_but_allows_pinned_and_upstream() {
        let cat = bundled_catalog();
        let ub = cat.distro("ubuntu-26.04-lts-desktop").unwrap();
        assert!(
            !should_require_checksum_signature(&ub.iso),
            "Ubuntu ISO has pinned SHA-256 in signed catalog"
        );
        let bz = cat.distro("bazzite-kde").unwrap();
        assert!(
            !should_require_checksum_signature(&bz.iso),
            "Bazzite upstream ISO checksum is third-party hosted"
        );
        let togo_spec = togo_as_iso_spec(ub.togo.as_ref().unwrap());
        assert!(
            should_require_checksum_signature(&togo_spec),
            "First-party GoForLinux To-Go SHA256SUMS must enforce Minisign signature by default"
        );
    }

    #[test]
    fn cached_iso_filename_guard_and_inspect_dir_work() {
        assert!(is_safe_cached_iso_filename(
            "ubuntu-26.04.1-desktop-amd64.iso"
        ));
        assert!(is_safe_cached_iso_filename(
            "gfl-togo-ubuntu-26.04-amd64.raw.zst.part"
        ));
        assert!(!is_safe_cached_iso_filename("../ubuntu.iso"));
        assert!(!is_safe_cached_iso_filename("sub/ubuntu.iso"));
        assert!(!is_safe_cached_iso_filename("catalog.json"));

        let cat = bundled_catalog();
        let ub_file = &cat.distros[0].iso.filename;
        let togo_file = &cat.distros[0].togo.as_ref().unwrap().filename;
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(ub_file), vec![0xAA; 1024]).unwrap();
        std::fs::write(tmp.path().join(togo_file), vec![0xCC; 2048]).unwrap();
        std::fs::write(tmp.path().join("unrelated.txt"), b"ignore").unwrap();

        let status = inspect_iso_cache_dir(tmp.path(), &cat);
        assert_eq!(status.total_bytes, 3072);
        assert_eq!(status.entries.len(), 2);

        let after = delete_cached_iso_file(tmp.path(), ub_file, &cat).unwrap();
        assert_eq!(after.total_bytes, 2048);
        assert_eq!(after.entries.len(), 1);
    }
}
