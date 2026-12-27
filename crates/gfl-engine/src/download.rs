//! ISO mirror-ranking, resumable downloading, SHA-256 verification, and local ISO cache manager.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gfl_download::{
    DownloadEvent, DownloadOptions, MirrorDownloadRequest, download_iso_with_fallback_cancellable,
    fetch_paired_ubuntu_efi_binaries_with_spec, resolve_expected_sha256, sha256_file,
};
use gfl_mirror::{ProbeConfig, rank_pool};
use gfl_schema::{
    DistroSpec, IsoSource, IsoSourceKind, MirrorPool, RegionProfile, RemoteCatalog, region_tags,
};
use gfl_usb::{EfiBootBinaries, UsbLayout, analyze, sha256_reader_with_progress_cancellable};
use serde::{Deserialize, Serialize};

use crate::EngineError;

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
        if let Some(official) = req.pool.official() {
            let norm_official = official.base_url.trim_end_matches('/');
            if !urls
                .iter()
                .any(|u| u.trim_end_matches('/').eq_ignore_ascii_case(norm_official))
            {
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
    pub cancel: Option<Arc<AtomicBool>>,
}

pub struct CatalogDownloadRequest<'a> {
    pub cat: &'a RemoteCatalog,
    pub distro_id: &'a str,
    pub out: &'a Path,
    pub region: RegionProfile,
    pub timezone: &'a str,
    pub preferred_mirrors: &'a [String],
    pub use_mirrors: bool,
    pub cancel: Option<Arc<AtomicBool>>,
}

pub struct EfiAcquireRequest<'a> {
    pub cat: &'a RemoteCatalog,
    pub spec: &'a DistroSpec,
    pub cache_dir: Option<&'a Path>,
    pub region: RegionProfile,
    pub timezone: &'a str,
    pub preferred_pkg_mirrors: &'a [String],
    pub use_mirrors: bool,
}

/// Acquire GPG-verified paired same-repo Canonical UEFI Secure Boot binaries (`shim-signed` +
/// `grub-efi-amd64-signed`) for `spec.codename` from Ubuntu APT, caching locally under `cache_dir`.
pub async fn acquire_paired_ubuntu_efi_binaries(
    client: &reqwest::Client,
    req: &EfiAcquireRequest<'_>,
) -> Result<EfiBootBinaries, EngineError> {
    let pkg_pool = req.cat.pool(req.spec, &req.spec.pools.pkg)?;
    let mirrors = resolve_pool_fallback_urls(
        client,
        PoolFallbackRequest {
            pool_id: &req.spec.pools.pkg,
            pool: pkg_pool,
            relative_path: None,
            region: req.region,
            timezone: req.timezone,
            preferred_mirrors: req.preferred_pkg_mirrors,
            use_mirrors: req.use_mirrors,
        },
    )
    .await;
    let paired = fetch_paired_ubuntu_efi_binaries_with_spec(
        client,
        &mirrors,
        &req.spec.codename,
        req.spec.efi_apt.as_ref(),
        req.cache_dir,
    )
    .await?;
    Ok(EfiBootBinaries {
        shim_x64: paired.shim_x64,
        mm_x64: paired.mm_x64,
        grub_x64: paired.grub_x64,
    })
}

/// Acquire and SHA-256-verify either a local or downloaded official ISO with live streaming events.
pub async fn acquire_verified_iso_stream<F>(
    client: &reqwest::Client,
    req: &MediaAcquireRequest<'_>,
    mut on_event: F,
) -> Result<(PathBuf, Option<String>), EngineError>
where
    F: FnMut(MediaAcquireEvent),
{
    check_cancelled(req.cancel.as_ref())?;
    match req.iso_source.kind {
        IsoSourceKind::Local => {
            let raw = req
                .iso_source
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
            if req.skip_local_checksum {
                return Ok((p, None));
            }
            on_event(MediaAcquireEvent::ResolvingChecksum {
                distro_id: req.spec.id.clone(),
            });
            let expected = resolve_expected_sha256(client, &req.spec.iso).await?;
            check_cancelled(req.cancel.as_ref())?;
            on_event(MediaAcquireEvent::VerifyingLocal { path: p.clone() });
            let p_hash = p.clone();
            let cancel_clone = req.cancel.clone();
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
                    "ISO SHA-256 mismatch (expected {expected}, got {actual}). Re-download the official ISO."
                )));
            }
            on_event(MediaAcquireEvent::Download(DownloadEvent::Verified {
                sha256: actual.clone(),
            }));
            Ok((p, Some(actual)))
        }
        IsoSourceKind::Download => {
            on_event(MediaAcquireEvent::ResolvingChecksum {
                distro_id: req.spec.id.clone(),
            });
            let expected = resolve_expected_sha256(client, &req.spec.iso).await?;
            check_cancelled(req.cancel.as_ref())?;
            let dest = req.iso_cache_dir.join(&req.spec.iso.filename);
            let iso_pool = req.cat.pool(req.spec, &req.spec.pools.iso)?;
            let mirrors = resolve_pool_fallback_urls(
                client,
                PoolFallbackRequest {
                    pool_id: &req.spec.pools.iso,
                    pool: iso_pool,
                    relative_path: Some(&req.spec.iso.relative_path),
                    region: req.region,
                    timezone: req.timezone,
                    preferred_mirrors: req.preferred_mirrors,
                    use_mirrors: req.use_mirrors,
                },
            )
            .await;
            check_cancelled(req.cancel.as_ref())?;
            let mut verified_digest = expected.clone();
            let dl_opts = DownloadOptions::default();
            let path = download_iso_with_fallback_cancellable(
                client,
                &MirrorDownloadRequest {
                    iso: &req.spec.iso,
                    mirror_bases: &mirrors,
                    dest: &dest,
                    expected_sha256: &expected,
                    opts: &dl_opts,
                    cancel_flag: req.cancel.clone(),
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

pub async fn download_distro_iso<F>(
    client: &reqwest::Client,
    req: &CatalogDownloadRequest<'_>,
    on_event: F,
) -> Result<(PathBuf, String), EngineError>
where
    F: FnMut(DownloadEvent),
{
    let spec = req.cat.distro(req.distro_id)?;
    let iso_pool = req.cat.pool(spec, &spec.pools.iso)?;
    let fallback_urls = resolve_pool_fallback_urls(
        client,
        PoolFallbackRequest {
            pool_id: &spec.pools.iso,
            pool: iso_pool,
            relative_path: Some(&spec.iso.relative_path),
            region: req.region,
            timezone: req.timezone,
            preferred_mirrors: req.preferred_mirrors,
            use_mirrors: req.use_mirrors,
        },
    )
    .await;
    let expected = resolve_expected_sha256(client, &spec.iso).await?;
    let dl_opts = DownloadOptions::default();
    let path = download_iso_with_fallback_cancellable(
        client,
        &MirrorDownloadRequest {
            iso: &spec.iso,
            mirror_bases: &fallback_urls,
            dest: req.out,
            expected_sha256: &expected,
            opts: &dl_opts,
            cancel_flag: req.cancel.clone(),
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

pub async fn verify_local_iso_detailed(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    iso: &Path,
    distro: Option<&str>,
    explicit_sha256: Option<&str>,
    always_compute_sha256: bool,
) -> Result<IsoVerificationSummary, EngineError> {
    let iso_owned = iso.to_path_buf();
    let analysis = tokio::task::spawn_blocking(move || -> Result<_, EngineError> {
        let (a, _) = analyze(&iso_owned)?;
        Ok(a)
    })
    .await
    .map_err(|e| EngineError::Msg(e.to_string()))??;

    let expected = match (explicit_sha256, distro) {
        (Some(explicit), _) => Some(explicit.trim().to_ascii_lowercase()),
        (None, Some(d_id)) => {
            let spec = cat.distro(d_id)?;
            Some(resolve_expected_sha256(client, &spec.iso).await?)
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
        usb_layout: UsbLayout::Gpt3Partition,
        sha256: actual,
        expected_sha256: expected,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalIsoInspection {
    pub path: String,
    pub volume_label: String,
    pub file_count: usize,
    pub total_file_bytes: u64,
    pub has_uefi_x64_loader: bool,
    pub usb_layout: UsbLayout,
    pub layout_valid: bool,
    pub layout_error: Option<String>,
    pub sha256: Option<String>,
    pub expected_sha256: Option<String>,
    pub checksum_matched: Option<bool>,
}

pub async fn inspect_local_iso(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    iso_path: &Path,
    distro_id: &str,
    verify_checksum: bool,
) -> Result<LocalIsoInspection, EngineError> {
    let expected_sha256 = match cat.distro(distro_id).ok() {
        Some(d) if verify_checksum => resolve_expected_sha256(client, &d.iso)
            .await
            .ok()
            .or_else(|| d.iso.sha256.clone()),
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

    let layout_error = (!analysis.has_uefi_x64_loader)
        .then(|| "ISO is missing EFI/BOOT/BOOTX64.EFI UEFI loader".to_string());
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
        usb_layout: UsbLayout::Gpt3Partition,
        layout_valid: layout_error.is_none(),
        layout_error,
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
    lower.ends_with(".iso") || lower.ends_with(".iso.part")
}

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
            let is_partial = filename.to_ascii_lowercase().ends_with(".part");
            let base_name = filename.strip_suffix(".part").unwrap_or(&filename);
            let mut distro_id = None;
            let mut expected_bytes = None;
            for d in &catalog.distros {
                if d.iso.filename.eq_ignore_ascii_case(base_name) {
                    distro_id = Some(d.id.clone());
                    expected_bytes = (d.iso.size_bytes > 0).then_some(d.iso.size_bytes);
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

pub fn delete_cached_iso_file(
    cache_dir: &Path,
    filename: &str,
    catalog: &RemoteCatalog,
) -> Result<IsoCacheStatus, EngineError> {
    let clean = filename.trim();
    if !is_safe_cached_iso_filename(clean) {
        return Err(EngineError::Msg(format!(
            "Refusing unsafe cached ISO filename `{clean}`."
        )));
    }
    let target = cache_dir.join(clean);
    match std::fs::remove_file(&target) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(EngineError::Msg(format!("Failed to delete `{clean}`: {e}"))),
    }
    Ok(inspect_iso_cache_dir(cache_dir, catalog))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_catalog::bundled_catalog;

    #[test]
    fn cached_iso_filename_guard_and_inspect_dir_work() {
        assert!(is_safe_cached_iso_filename(
            "ubuntu-26.04.1-desktop-amd64.iso"
        ));
        assert!(is_safe_cached_iso_filename(
            "ubuntu-26.04.1-desktop-amd64.iso.part"
        ));
        assert!(!is_safe_cached_iso_filename("../ubuntu.iso"));
        assert!(!is_safe_cached_iso_filename("catalog.json"));

        let cat = bundled_catalog();
        let ub_file = &cat.distros[0].iso.filename;
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(ub_file), vec![0xAA; 1024]).unwrap();
        std::fs::write(tmp.path().join("unrelated.txt"), b"ignore").unwrap();

        let status = inspect_iso_cache_dir(tmp.path(), &cat);
        assert_eq!(status.total_bytes, 1024);
        assert_eq!(status.entries.len(), 1);

        let after = delete_cached_iso_file(tmp.path(), ub_file, &cat).unwrap();
        assert_eq!(after.total_bytes, 0);
        assert!(after.entries.is_empty());
    }
}
