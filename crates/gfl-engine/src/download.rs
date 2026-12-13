//! ISO & Linux To Go golden image mirror-ranking, resumable downloading, and local ISO verification.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gfl_catalog::TRUSTED_CATALOG_PUBKEYS;
use gfl_download::{
    DownloadEvent, DownloadOptions, download_iso_with_fallback_cancellable,
    resolve_expected_sha256_verified, sha256_file,
};
use gfl_mirror::{ProbeConfig, rank_pool};
use gfl_schema::{IsoSpec, RegionProfile, RemoteCatalog, ToGoImageSpec, region_tags};
use gfl_usb::{UsbLayout, analyze, check_layout, select_usb_layout};
use serde::{Deserialize, Serialize};

use crate::EngineError;

/// Adapt a [`ToGoImageSpec`] into an [`IsoSpec`] so To-Go golden images reuse the exact same
/// mirror-fallback, resumable HTTP Range, and SHA-256 verification pipeline.
pub fn togo_as_iso_spec(tg: &ToGoImageSpec) -> IsoSpec {
    IsoSpec {
        filename: tg.filename.clone(),
        size_bytes: 0,
        sha256: tg.sha256.clone(),
        checksum_url: tg.checksum_url.clone(),
        relative_path: tg.relative_path.clone(),
    }
}

/// Download an official distribution ISO using fastest-mirror ranking, resumable fallback,
/// optional detached `.minisig` checksum verification, and single-pass SHA-256 verification.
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

    let expected =
        resolve_expected_sha256_verified(client, &spec.iso, TRUSTED_CATALOG_PUBKEYS, false).await?;
    let path = download_iso_with_fallback_cancellable(
        client,
        &spec.iso,
        &fallback_urls,
        out,
        &expected,
        &DownloadOptions::default(),
        cancel,
        on_event,
    )
    .await?;
    Ok((path, expected))
}

/// Download an official `.raw.zst` Linux To Go golden portable SSD image with mirror fallback,
/// optional `.minisig` checksum verification, and SHA-256 verification.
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
    let expected =
        resolve_expected_sha256_verified(client, &dl_spec, TRUSTED_CATALOG_PUBKEYS, false).await?;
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
            Some(
                resolve_expected_sha256_verified(client, &spec.iso, TRUSTED_CATALOG_PUBKEYS, false)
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
