//! ISO & Linux To Go golden image mirror-ranking, resumable downloading, local verification,
//! first-party Minisign checksum enforcement, and local image cache management.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gfl_catalog::TRUSTED_CHECKSUM_PUBKEYS;
use gfl_download::{
    DownloadEvent, DownloadOptions, MirrorDownloadRequest, download_iso_with_fallback_cancellable,
    resolve_expected_checksum_verified_with_mirror, resolve_expected_sha256_verified_with_mirror,
    sha256_file,
};
use gfl_mirror::{ProbeConfig, rank_pool};
use gfl_schema::{
    DistroSpec, IsoSource, IsoSourceKind, IsoSpec, MirrorPool, RegionProfile, RemoteCatalog,
    ToGoImageSpec, region_tags,
};
use gfl_usb::{
    ToGoWriteOptions, UsbLayout, analyze, check_layout, preflight_linux_togo_image,
    resolve_local_togo_parts, select_usb_layout, sha256_local_togo_source,
    sha256_reader_with_progress_cancellable,
};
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
    ResolvingChecksum {
        distro_id: String,
    },
    VerifyingLocal {
        path: PathBuf,
    },
    VerifyingLocalProgress {
        path: PathBuf,
        bytes_done: u64,
        bytes_total: u64,
    },
    Download(DownloadEvent),
}

async fn hash_local_with_progress<F, W>(
    path: PathBuf,
    worker: W,
    on_event: &mut F,
) -> Result<String, EngineError>
where
    F: FnMut(MediaAcquireEvent),
    W: FnOnce(tokio::sync::mpsc::UnboundedSender<(u64, u64)>) -> Result<String, EngineError>
        + Send
        + 'static,
{
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(u64, u64)>();
    let handle = tokio::task::spawn_blocking(move || worker(tx));
    while let Some((done, total)) = rx.recv().await {
        on_event(MediaAcquireEvent::VerifyingLocalProgress {
            path: path.clone(),
            bytes_done: done,
            bytes_total: total,
        });
    }
    handle.await.map_err(|e| EngineError::Msg(e.to_string()))?
}

fn check_cancelled(cancel: Option<&Arc<AtomicBool>>) -> Result<(), EngineError> {
    if cancel.is_some_and(|f| f.load(Ordering::Relaxed)) {
        Err(EngineError::Cancelled)
    } else {
        Ok(())
    }
}

struct PoolFallbackRequest<'a> {
    pool_id: &'a str,
    pool: &'a MirrorPool,
    relative_path: Option<&'a str>,
    region: RegionProfile,
    timezone: &'a str,
    preferred_mirrors: &'a [String],
    use_mirrors: bool,
}

/// Resolve ordered fallback URLs for `pool`:
/// - When `use_mirrors == false`, strictly return ONLY the official upstream URL (zero third-party mirrors).
/// - When the pool has `<= 1` mirror (e.g. direct GitHub To-Go releases), skip redundant speedtest probes.
/// - Otherwise use `preferred_mirrors` if non-empty, or run `rank_pool`.
async fn resolve_pool_fallback_urls(
    client: &reqwest::Client,
    req: PoolFallbackRequest<'_>,
) -> Vec<String> {
    if !req.use_mirrors {
        if let Some(official) = req.pool.official() {
            return vec![official.base_url.clone()];
        }
        return req
            .pool
            .mirrors
            .first()
            .map(|m| vec![m.base_url.clone()])
            .unwrap_or_default();
    }
    if !req.preferred_mirrors.is_empty() {
        let mut urls = req.preferred_mirrors.to_vec();
        // Always append the official upstream mirror as final fallback if not already listed.
        if let Some(official) = req.pool.official() {
            let norm_official = official.base_url.trim_end_matches('/');
            let has_official = urls
                .iter()
                .any(|u| u.trim_end_matches('/').eq_ignore_ascii_case(norm_official));
            if !has_official {
                urls.push(official.base_url.clone());
            }
        }
        return urls;
    }
    if req.pool.mirrors.len() <= 1 {
        return req
            .pool
            .mirrors
            .iter()
            .map(|m| m.base_url.clone())
            .collect();
    }
    let tags = region_tags(req.region, req.timezone);
    rank_pool(
        client,
        req.pool_id,
        req.pool,
        req.relative_path,
        &tags,
        &ProbeConfig::default(),
    )
    .await
    .ordered_fallback_urls
}

/// Request payload for [`acquire_verified_iso_stream`] and [`acquire_verified_togo_image_stream`].
pub struct MediaAcquireRequest<'a> {
    pub cat: &'a RemoteCatalog,
    pub spec: &'a DistroSpec,
    pub iso_source: &'a IsoSource,
    pub skip_local_checksum: bool,
    pub iso_cache_dir: &'a Path,
    pub region: RegionProfile,
    pub timezone: &'a str,
    pub preferred_mirrors: &'a [String],
    pub use_mirrors: bool,
    pub github_mirror: Option<&'a str>,
    pub cancel: Option<Arc<AtomicBool>>,
}

/// Request payload for [`download_distro_iso`] and [`download_togo_image`].
pub struct CatalogDownloadRequest<'a> {
    pub cat: &'a RemoteCatalog,
    pub distro_id: &'a str,
    pub out: &'a Path,
    pub region: RegionProfile,
    pub timezone: &'a str,
    pub preferred_mirrors: &'a [String],
    pub use_mirrors: bool,
    pub github_mirror: Option<&'a str>,
    pub cancel: Option<Arc<AtomicBool>>,
}

/// Acquire and SHA-256-verify either a local or downloaded distribution ISO with live streaming
/// events, mirror ranking/fallback, first-party signature policy, and cooperative cancellation.
pub async fn acquire_verified_iso_stream<F>(
    client: &reqwest::Client,
    req: &MediaAcquireRequest<'_>,
    mut on_event: F,
) -> Result<(PathBuf, Option<String>), EngineError>
where
    F: FnMut(MediaAcquireEvent),
{
    let cat = req.cat;
    let spec = req.spec;
    let iso_source = req.iso_source;
    let skip_local_checksum = req.skip_local_checksum;
    let iso_cache_dir = req.iso_cache_dir;
    let region = req.region;
    let timezone = req.timezone;
    let preferred_mirrors = req.preferred_mirrors;
    let use_mirrors = req.use_mirrors;
    let github_mirror = req.github_mirror;
    let cancel = req.cancel.clone();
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
            let expected = resolve_expected_sha256_verified_with_mirror(
                client,
                &spec.iso,
                TRUSTED_CHECKSUM_PUBKEYS,
                require_sig,
                github_mirror,
            )
            .await?;
            check_cancelled(cancel.as_ref())?;
            on_event(MediaAcquireEvent::VerifyingLocal { path: p.clone() });
            let p_hash = p.clone();
            let cancel_clone = cancel.clone();
            let actual = hash_local_with_progress(
                p.clone(),
                move |tx| {
                    let mut f = std::fs::File::open(&p_hash)?;
                    let total = f.metadata()?.len();
                    let label = p_hash
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let mut last = std::time::Instant::now()
                        .checked_sub(std::time::Duration::from_secs(1))
                        .unwrap_or_else(std::time::Instant::now);
                    let sha = sha256_reader_with_progress_cancellable(
                        &mut f,
                        total,
                        &label,
                        cancel_clone.as_deref(),
                        &mut |wp| {
                            if wp.bytes_done >= wp.bytes_total
                                || last.elapsed() >= std::time::Duration::from_millis(120)
                            {
                                let _ = tx.send((wp.bytes_done, wp.bytes_total));
                                last = std::time::Instant::now();
                            }
                        },
                    )?;
                    Ok(sha)
                },
                &mut on_event,
            )
            .await?;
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
            let resolved = resolve_expected_checksum_verified_with_mirror(
                client,
                &spec.iso,
                TRUSTED_CHECKSUM_PUBKEYS,
                require_sig,
                github_mirror,
            )
            .await?;
            let expected = resolved.sha256;
            check_cancelled(cancel.as_ref())?;
            let dest = iso_cache_dir.join(&spec.iso.filename);
            let iso_pool = cat.pool(spec, &spec.pools.iso)?;
            let mirrors = resolve_pool_fallback_urls(
                client,
                PoolFallbackRequest {
                    pool_id: &spec.pools.iso,
                    pool: iso_pool,
                    relative_path: Some(&spec.iso.relative_path),
                    region,
                    timezone,
                    preferred_mirrors,
                    use_mirrors,
                },
            )
            .await;
            check_cancelled(cancel.as_ref())?;
            let mut verified_digest = expected.clone();
            let dl_opts = DownloadOptions {
                pre_resolved_multipart: Some(resolved.multipart_parts),
                github_mirror: github_mirror.map(str::to_string),
                ..DownloadOptions::default()
            };
            let path = download_iso_with_fallback_cancellable(
                client,
                &MirrorDownloadRequest {
                    iso: &spec.iso,
                    mirror_bases: &mirrors,
                    dest: &dest,
                    expected_sha256: &expected,
                    opts: &dl_opts,
                    cancel_flag: cancel,
                },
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

/// Acquire and SHA-256-verify either a local (single-file or contiguous `.part00..partNN`) or
/// downloaded Linux To Go `.raw.zst` golden image with live streaming events, mirror fallback,
/// first-party Minisign enforcement, optional HTTPS GitHub mirror acceleration, and cancellation.
pub async fn acquire_verified_togo_image_stream<F>(
    client: &reqwest::Client,
    req: &MediaAcquireRequest<'_>,
    mut on_event: F,
) -> Result<(PathBuf, Option<String>), EngineError>
where
    F: FnMut(MediaAcquireEvent),
{
    let cat = req.cat;
    let spec = req.spec;
    let iso_source = req.iso_source;
    let skip_local_checksum = req.skip_local_checksum;
    let iso_cache_dir = req.iso_cache_dir;
    let region = req.region;
    let timezone = req.timezone;
    let use_mirrors = req.use_mirrors;
    let github_mirror = req.github_mirror;
    let cancel = req.cancel.clone();
    check_cancelled(cancel.as_ref())?;
    match iso_source.kind {
        IsoSourceKind::Local => {
            let raw = iso_source
                .local_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    EngineError::Msg(
                        "Please select a local `.raw.zst` (or `.raw.zst.part00`) Linux To Go image."
                            .into(),
                    )
                })?;
            let p = PathBuf::from(raw);
            if !p.exists() {
                return Err(EngineError::Msg(format!(
                    "Local Linux To Go image not found: {}",
                    p.display()
                )));
            }
            // Validate contiguous split parts immediately (fail-closed on missing `.partNN` gaps).
            let resolved_parts = resolve_local_togo_parts(&p)?;
            let canonical_path = resolved_parts.primary_path().to_path_buf();

            if let Some(tg) = spec.togo.as_ref().filter(|_| !skip_local_checksum) {
                let dl_spec = togo_as_iso_spec(tg);
                let require_sig = should_require_checksum_signature(&dl_spec);
                on_event(MediaAcquireEvent::ResolvingChecksum {
                    distro_id: spec.id.clone(),
                });
                let expected = resolve_expected_sha256_verified_with_mirror(
                    client,
                    &dl_spec,
                    TRUSTED_CHECKSUM_PUBKEYS,
                    require_sig,
                    github_mirror,
                )
                .await?;
                check_cancelled(cancel.as_ref())?;
                on_event(MediaAcquireEvent::VerifyingLocal {
                    path: canonical_path.clone(),
                });
                let p_hash = canonical_path.clone();
                let cancel_clone = cancel.clone();
                let actual = hash_local_with_progress(
                    canonical_path.clone(),
                    move |tx| {
                        let mut last = std::time::Instant::now()
                            .checked_sub(std::time::Duration::from_secs(1))
                            .unwrap_or_else(std::time::Instant::now);
                        let (_, sha) = sha256_local_togo_source(
                            &p_hash,
                            cancel_clone.as_deref(),
                            &mut |wp| {
                                if wp.bytes_done >= wp.bytes_total
                                    || last.elapsed() >= std::time::Duration::from_millis(120)
                                {
                                    let _ = tx.send((wp.bytes_done, wp.bytes_total));
                                    last = std::time::Instant::now();
                                }
                            },
                        )?;
                        Ok(sha)
                    },
                    &mut on_event,
                )
                .await?;
                if !actual.eq_ignore_ascii_case(&expected) {
                    return Err(EngineError::Msg(format!(
                        "Linux To Go image SHA-256 mismatch (expected {expected}, got {actual})."
                    )));
                }
                on_event(MediaAcquireEvent::Download(DownloadEvent::Verified {
                    sha256: actual.clone(),
                }));
                Ok((canonical_path, Some(actual)))
            } else {
                Ok((canonical_path, None))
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
            let resolved = resolve_expected_checksum_verified_with_mirror(
                client,
                &dl_spec,
                TRUSTED_CHECKSUM_PUBKEYS,
                require_sig,
                github_mirror,
            )
            .await?;
            let expected = resolved.sha256;
            check_cancelled(cancel.as_ref())?;
            let dest = iso_cache_dir.join(&tg.filename);
            let togo_pool = cat.pool(spec, &tg.pool)?;
            let mirrors = resolve_pool_fallback_urls(
                client,
                PoolFallbackRequest {
                    pool_id: &tg.pool,
                    pool: togo_pool,
                    relative_path: None,
                    region,
                    timezone,
                    preferred_mirrors: &[],
                    use_mirrors,
                },
            )
            .await;
            check_cancelled(cancel.as_ref())?;

            let mut verified_digest = expected.clone();
            let dl_opts = DownloadOptions {
                pre_resolved_multipart: Some(resolved.multipart_parts),
                github_mirror: github_mirror.map(str::to_string),
                ..DownloadOptions::default()
            };
            let path = download_iso_with_fallback_cancellable(
                client,
                &MirrorDownloadRequest {
                    iso: &dl_spec,
                    mirror_bases: &mirrors,
                    dest: &dest,
                    expected_sha256: &expected,
                    opts: &dl_opts,
                    cancel_flag: cancel,
                },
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
pub async fn download_distro_iso<F>(
    client: &reqwest::Client,
    req: &CatalogDownloadRequest<'_>,
    on_event: F,
) -> Result<(PathBuf, String), EngineError>
where
    F: FnMut(DownloadEvent),
{
    let cat = req.cat;
    let distro_id = req.distro_id;
    let out = req.out;
    let region = req.region;
    let timezone = req.timezone;
    let preferred_mirrors = req.preferred_mirrors;
    let use_mirrors = req.use_mirrors;
    let github_mirror = req.github_mirror;
    let cancel = req.cancel.clone();
    let spec = cat.distro(distro_id)?;
    let iso_pool = cat.pool(spec, &spec.pools.iso)?;
    let fallback_urls = resolve_pool_fallback_urls(
        client,
        PoolFallbackRequest {
            pool_id: &spec.pools.iso,
            pool: iso_pool,
            relative_path: Some(&spec.iso.relative_path),
            region,
            timezone,
            preferred_mirrors,
            use_mirrors,
        },
    )
    .await;

    let require_sig = should_require_checksum_signature(&spec.iso);
    let resolved = resolve_expected_checksum_verified_with_mirror(
        client,
        &spec.iso,
        TRUSTED_CHECKSUM_PUBKEYS,
        require_sig,
        github_mirror,
    )
    .await?;
    let expected = resolved.sha256;
    let dl_opts = DownloadOptions {
        pre_resolved_multipart: Some(resolved.multipart_parts),
        github_mirror: github_mirror.map(str::to_string),
        ..DownloadOptions::default()
    };
    let path = download_iso_with_fallback_cancellable(
        client,
        &MirrorDownloadRequest {
            iso: &spec.iso,
            mirror_bases: &fallback_urls,
            dest: out,
            expected_sha256: &expected,
            opts: &dl_opts,
            cancel_flag: cancel,
        },
        on_event,
    )
    .await?;
    Ok((path, expected))
}

/// Download an official `.raw.zst` Linux To Go golden portable SSD image with mirror fallback,
/// enforced first-party `.minisig` checksum verification, pre-resolved multipart chunk streaming,
/// optional HTTPS GitHub mirror acceleration, and SHA-256 verification.
pub async fn download_togo_image<F>(
    client: &reqwest::Client,
    req: &CatalogDownloadRequest<'_>,
    on_event: F,
) -> Result<(PathBuf, String), EngineError>
where
    F: FnMut(DownloadEvent),
{
    let cat = req.cat;
    let distro_id = req.distro_id;
    let out = req.out;
    let region = req.region;
    let timezone = req.timezone;
    let use_mirrors = req.use_mirrors;
    let github_mirror = req.github_mirror;
    let cancel = req.cancel.clone();
    let spec = cat.distro(distro_id)?;
    let tg = spec.togo.as_ref().ok_or_else(|| {
        EngineError::Msg(format!(
            "distro `{distro_id}` does not define a `.raw.zst` Linux To Go golden image in the catalog"
        ))
    })?;
    let dl_spec = togo_as_iso_spec(tg);
    let pool = cat.pool(spec, &tg.pool)?;
    let fallback_urls = resolve_pool_fallback_urls(
        client,
        PoolFallbackRequest {
            pool_id: &tg.pool,
            pool,
            relative_path: None,
            region,
            timezone,
            preferred_mirrors: &[],
            use_mirrors,
        },
    )
    .await;
    let require_sig = should_require_checksum_signature(&dl_spec);
    let resolved = resolve_expected_checksum_verified_with_mirror(
        client,
        &dl_spec,
        TRUSTED_CHECKSUM_PUBKEYS,
        require_sig,
        github_mirror,
    )
    .await?;
    let expected = resolved.sha256;
    let dl_opts = DownloadOptions {
        pre_resolved_multipart: Some(resolved.multipart_parts),
        github_mirror: github_mirror.map(str::to_string),
        ..DownloadOptions::default()
    };
    let path = download_iso_with_fallback_cancellable(
        client,
        &MirrorDownloadRequest {
            iso: &dl_spec,
            mirror_bases: &fallback_urls,
            dest: out,
            expected_sha256: &expected,
            opts: &dl_opts,
            cancel_flag: cancel,
        },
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
    github_mirror: Option<&str>,
) -> Result<IsoVerificationSummary, EngineError> {
    let iso_owned = iso.to_path_buf();
    let (analysis, layout) = tokio::task::spawn_blocking(move || -> Result<_, EngineError> {
        let (analysis, _) = analyze(&iso_owned)?;
        check_layout(&analysis)?;
        let layout = select_usb_layout(&analysis)?;
        Ok((analysis, layout))
    })
    .await
    .map_err(|e| EngineError::Msg(e.to_string()))??;

    let expected = match (explicit_sha256, distro) {
        (Some(explicit), _) => Some(explicit.trim().to_ascii_lowercase()),
        (None, Some(d_id)) => {
            let spec = cat.distro(d_id)?;
            let require_sig = should_require_checksum_signature(&spec.iso);
            Some(
                resolve_expected_sha256_verified_with_mirror(
                    client,
                    &spec.iso,
                    TRUSTED_CHECKSUM_PUBKEYS,
                    require_sig,
                    github_mirror,
                )
                .await?,
            )
        }
        (None, None) => None,
    };
    let actual = if expected.is_some() || always_compute_sha256 {
        let iso_for_hash = iso.to_path_buf();
        let digest = tokio::task::spawn_blocking(move || sha256_file(&iso_for_hash))
            .await
            .map_err(|e| EngineError::Msg(e.to_string()))??;
        Some(digest)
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
    github_mirror: Option<&str>,
) -> Result<LocalIsoInspection, EngineError> {
    let expected_sha256 = match cat.distro(distro_id).ok() {
        Some(d) if verify_checksum => {
            let require_sig = should_require_checksum_signature(&d.iso);
            resolve_expected_sha256_verified_with_mirror(
                client,
                &d.iso,
                TRUSTED_CHECKSUM_PUBKEYS,
                require_sig,
                github_mirror,
            )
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

/// Non-failing inspection of a local `.raw.zst` / `.raw` (or `.part00..partNN` split)
/// Linux To Go golden image for GUI pre-check and diagnostics.
#[derive(Debug, Clone, Serialize)]
pub struct LocalToGoInspection {
    pub path: String,
    pub display_name: String,
    pub is_multipart: bool,
    pub part_count: usize,
    pub total_bytes: u64,
    pub is_zstd: bool,
    pub base_partition_count: usize,
    pub layout_valid: bool,
    pub layout_error: Option<String>,
    pub sha256: Option<String>,
    pub expected_sha256: Option<String>,
    pub checksum_matched: Option<bool>,
    pub checksum_error: Option<String>,
}

/// Inspect a local `.raw.zst` / `.raw` (or `.part00..partNN` split) Linux To Go image without
/// modifying any files: checks contiguous part completeness, GPT + `/EFI/BOOT/BOOTX64.EFI` `MZ`
/// preflight, and optional Minisign-verified SHA-256 match (supporting `github_mirror`).
pub async fn inspect_local_togo_image(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    image_path: &Path,
    distro_id: &str,
    verify_checksum: bool,
    github_mirror: Option<&str>,
) -> Result<LocalToGoInspection, EngineError> {
    let mut expected_sha256 = None;
    let mut checksum_error = None;
    if verify_checksum
        && let Ok(d) = cat.distro(distro_id)
        && let Some(tg) = &d.togo
    {
        let dl_spec = togo_as_iso_spec(tg);
        let require_sig = should_require_checksum_signature(&dl_spec);
        match resolve_expected_sha256_verified_with_mirror(
            client,
            &dl_spec,
            TRUSTED_CHECKSUM_PUBKEYS,
            require_sig,
            github_mirror,
        )
        .await
        {
            Ok(exp) => expected_sha256 = Some(exp),
            Err(e) => checksum_error = Some(e.to_string()),
        }
    }

    let p_clone = image_path.to_path_buf();
    let check_res = tokio::task::spawn_blocking(move || {
        let source = match resolve_local_togo_parts(&p_clone) {
            Ok(s) => s,
            Err(e) => {
                return LocalToGoInspection {
                    path: p_clone.to_string_lossy().into_owned(),
                    display_name: p_clone
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    is_multipart: false,
                    part_count: 0,
                    total_bytes: 0,
                    is_zstd: false,
                    base_partition_count: 0,
                    layout_valid: false,
                    layout_error: Some(e.to_string()),
                    sha256: None,
                    expected_sha256: None,
                    checksum_matched: None,
                    checksum_error: None,
                };
            }
        };
        let primary = source.primary_path().to_path_buf();
        let display_name = source.display_name().to_string();
        let is_multipart = source.is_multipart();
        let part_count = source.part_count();
        let total_bytes = source.total_bytes();

        let preflight = preflight_linux_togo_image(
            &primary,
            &[],
            &ToGoWriteOptions {
                min_target_bytes: 0,
                ..ToGoWriteOptions::default()
            },
            None,
            None,
            &mut |_| {},
        );
        let (is_zstd, base_partition_count, layout_valid, layout_error) = match preflight {
            Ok(rep) => (rep.is_zstd, rep.base_partition_count, true, None),
            Err(e) => (false, 0, false, Some(e.to_string())),
        };
        let sha256 = if verify_checksum && layout_valid {
            sha256_local_togo_source(&primary, None, &mut |_| {})
                .ok()
                .map(|(_, sha)| sha)
        } else {
            None
        };
        LocalToGoInspection {
            path: primary.to_string_lossy().into_owned(),
            display_name,
            is_multipart,
            part_count,
            total_bytes,
            is_zstd,
            base_partition_count,
            layout_valid,
            layout_error,
            sha256,
            expected_sha256: None,
            checksum_matched: None,
            checksum_error: None,
        }
    })
    .await
    .map_err(|e| EngineError::Msg(e.to_string()))?;

    let mut out = check_res;
    out.expected_sha256 = expected_sha256;
    out.checksum_error = checksum_error;
    out.checksum_matched = match (&out.sha256, &out.expected_sha256) {
        (Some(a), Some(e)) => Some(a.eq_ignore_ascii_case(e)),
        _ => None,
    };
    Ok(out)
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
        || lower.ends_with(".iso.parts.state")
        || lower.ends_with(".raw.zst")
        || lower.ends_with(".raw.zst.part")
        || lower.ends_with(".raw.zst.parts.state")
        || lower.ends_with(".img.zst")
        || lower.ends_with(".img.zst.part")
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
                .strip_suffix(".parts.state")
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
