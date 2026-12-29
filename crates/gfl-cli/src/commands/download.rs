use std::path::{Path, PathBuf};
use std::time::Duration;

use gfl_catalog::flathub::FlathubClient;
use gfl_download::{
    DownloadEvent, OfflineBundleRequest, OfflineCacheEvent, prefetch_offline_bundle_with_request,
};
use gfl_engine::default_cache_root;
use gfl_engine::download::{
    CatalogDownloadRequest, download_distro_iso, verify_local_iso_detailed,
};
use gfl_engine::offline::{OfflineCacheRequest, ResolvedOfflineCache, resolve_offline_cache};
use gfl_engine::speedtest::run_distro_speedtest_with_options;
use gfl_mirror::{ProbeConfig, build_client};
use gfl_schema::{RegionProfile, RemoteCatalog, UserIntent};

use crate::commands::CliError;
use crate::commands::recipe::load_intent;

pub fn make_cli_download_logger() -> impl FnMut(DownloadEvent) {
    let mut last_pct = 101u64;
    move |ev| match ev {
        DownloadEvent::MirrorStarted { url, resume_from } => {
            eprintln!("-> {url} (resume from {resume_from} bytes)");
        }
        DownloadEvent::Progress {
            downloaded,
            total,
            speed_bps,
            eta_secs,
        } if total > 0 => {
            let pct = (downloaded * 100) / total;
            if pct != last_pct && pct.is_multiple_of(5) {
                let speed_note = speed_bps
                    .map(|b| format!(" · {:.1} MB/s", b as f64 / (1024.0 * 1024.0)))
                    .unwrap_or_default();
                let eta_note = eta_secs
                    .filter(|&s| s > 0)
                    .map(|s| format!(" · ETA {s}s"))
                    .unwrap_or_default();
                eprintln!(
                    "   {pct}% ({} / {} MiB{speed_note}{eta_note})",
                    downloaded >> 20,
                    total >> 20
                );
                last_pct = pct;
            }
        }
        DownloadEvent::MirrorFailed { url, reason } => {
            eprintln!("!! {url}: {reason}");
        }
        DownloadEvent::Verified { sha256 } => {
            eprintln!("OK verified SHA-256: {sha256}");
        }
        _ => {}
    }
}

pub async fn resolve_cli_offline_cache(
    intent: &UserIntent,
    cat: &RemoteCatalog,
    iso_path: Option<&Path>,
    bundle_flag: bool,
    explicit_dir: Option<PathBuf>,
) -> Result<ResolvedOfflineCache, CliError> {
    let client = gfl_engine::build_http_client_for_proxy(&intent.network.proxy)?;
    let cache_root = default_cache_root().join("offline-packages");
    let mut last_printed: Option<(usize, String)> = None;
    let resolved = resolve_offline_cache(
        &client,
        OfflineCacheRequest {
            intent,
            cat,
            iso_path,
            cache_root: &cache_root,
            bundle_flag,
            explicit_dir,
            cancel: None,
        },
        |ev| match ev {
            OfflineCacheEvent::ResolvingFlathubIndex { mirror_url } => {
                eprintln!("-> resolving Flathub OSTree index from {mirror_url}");
            }
            OfflineCacheEvent::DownloadingAsset {
                label,
                item_index,
                item_total,
                bytes_done,
                bytes_total,
            } if bytes_done == bytes_total && bytes_total > 0 => {
                let key = (item_index, label.clone());
                if last_printed.as_ref() == Some(&key) {
                    return;
                }
                last_printed = Some(key);
                let mib = bytes_done as f64 / (1024.0 * 1024.0);
                if item_index > 0 {
                    eprintln!("   [{item_index}/{item_total}] cached {label} ({mib:.1} MiB)");
                } else {
                    eprintln!("   cached {label} ({mib:.1} MiB)");
                }
            }
            _ => {}
        },
    )
    .await?;
    if let Some(ref mf) = resolved.manifest {
        eprintln!(
            "OK prefetched GFL_VAULT offline bundle ({} OSTree ref(s), {:.1} MiB)",
            mf.ostree_refs.len(),
            mf.total_bytes as f64 / (1024.0 * 1024.0)
        );
    }
    Ok(resolved)
}

pub async fn cmd_speedtest(
    cat: &RemoteCatalog,
    distro: String,
    region: RegionProfile,
    timezone: String,
    timeout_ms: u64,
    use_mirrors: bool,
    json: bool,
) -> Result<(), CliError> {
    let client = build_client();
    let cfg = ProbeConfig {
        timeout: Duration::from_millis(timeout_ms),
        ..Default::default()
    };
    let entries = run_distro_speedtest_with_options(
        &client,
        cat,
        &distro,
        region,
        &timezone,
        use_mirrors,
        &cfg,
    )
    .await?;
    if json {
        let reports: Vec<_> = entries.into_iter().map(|e| e.report).collect();
        println!("{}", serde_json::to_string_pretty(&reports)?);
        return Ok(());
    }
    for entry in &entries {
        println!("\n[{}] pool={}", entry.role, entry.report.pool_id);
        for r in &entry.report.results {
            if r.reachable {
                println!(
                    "  OK   score={:5.1}  ttfb={:4}ms  bw={:>8}  {} ({})",
                    r.score,
                    r.ttfb_ms.unwrap_or(0),
                    r.throughput_kbps
                        .map(|k| format!("{k} KB/s"))
                        .unwrap_or_else(|| "-".into()),
                    r.name,
                    r.base_url
                );
            } else {
                println!(
                    "  FAIL {} ({}) — {}",
                    r.name,
                    r.base_url,
                    r.error.as_deref().unwrap_or("unreachable")
                );
            }
        }
        println!("  Fallback chain: {:?}", entry.report.ordered_fallback_urls);
    }
    Ok(())
}

pub async fn cmd_flathub_search(query: String, limit: usize) -> Result<(), CliError> {
    let fh = FlathubClient::new(build_client());
    let cards = fh.search(&query, limit).await?;
    for c in cards {
        let verified = if c.verified { " [verified]" } else { "" };
        println!("{:<36} {}{} — {}", c.app_id, c.name, verified, c.summary);
    }
    Ok(())
}

pub async fn cmd_prefetch_packages(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    iso: Option<PathBuf>,
    out: PathBuf,
    use_mirrors: bool,
) -> Result<(), CliError> {
    let mut intent = load_intent(&intent_path)?;
    if !use_mirrors {
        intent.mirrors.use_mirrors = false;
    }
    intent.validate().map_err(|errs| {
        CliError::Msg(
            errs.into_iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("; "),
        )
    })?;
    let _ = cat.distro(&intent.target.distro_id)?;
    let client = gfl_engine::build_http_client_for_proxy(&intent.network.proxy)?;
    let cache_root = default_cache_root().join("offline-packages");
    let mut last_printed: Option<(usize, String)> = None;
    let manifest = prefetch_offline_bundle_with_request(
        &client,
        &OfflineBundleRequest {
            intent: &intent,
            catalog: cat,
            iso_path: iso.as_deref(),
            cache_root: &cache_root,
            stage_dir: &out,
            cancel_flag: None,
        },
        |ev| {
            if let OfflineCacheEvent::DownloadingAsset {
                label,
                item_index,
                item_total,
                bytes_done,
                bytes_total,
            } = ev
                && bytes_done == bytes_total
                && bytes_total > 0
            {
                let key = (item_index, label.clone());
                if last_printed.as_ref() == Some(&key) {
                    return;
                }
                last_printed = Some(key);
                if item_index > 0 {
                    eprintln!("   [{item_index}/{item_total}] {label}");
                } else {
                    eprintln!("   {label}");
                }
            }
        },
    )
    .await?;
    if iso.is_none()
        && manifest.apt_packages.is_empty()
        && (intent.experience.zero_snap_experience
            || intent.experience.ime_preset != gfl_schema::ImePreset::None)
    {
        eprintln!(
            "note: pass --iso <ubuntu.iso> to also solve & bundle `apt-local.sqfs` against the ISO baseline manifest"
        );
    }
    println!(
        "Prefetched offline GFL_VAULT ({} APT pkgs, {} OSTree refs, {:.1} MiB) -> {}",
        manifest.apt_packages.len(),
        manifest.ostree_refs.len(),
        manifest.total_bytes as f64 / (1024.0 * 1024.0),
        out.display()
    );
    Ok(())
}

pub async fn cmd_download_iso(
    cat: &RemoteCatalog,
    distro: String,
    out: PathBuf,
    region: RegionProfile,
    timezone: String,
    use_mirrors: bool,
) -> Result<(), CliError> {
    let client = build_client();
    let (path, _sha) = download_distro_iso(
        &client,
        &CatalogDownloadRequest {
            cat,
            distro_id: &distro,
            out: &out,
            region,
            timezone: &timezone,
            preferred_mirrors: &[],
            use_mirrors,
            cancel: None,
        },
        make_cli_download_logger(),
    )
    .await?;
    println!("Saved verified ISO -> {}", path.display());
    Ok(())
}

pub async fn cmd_verify_iso(
    cat: &RemoteCatalog,
    iso: PathBuf,
    distro: Option<String>,
    sha256: Option<String>,
    json: bool,
) -> Result<(), CliError> {
    let client = build_client();
    let summary = verify_local_iso_detailed(
        &client,
        cat,
        &iso,
        distro.as_deref(),
        sha256.as_deref(),
        json,
    )
    .await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        println!(
            "OK verified ISO `{}` (label={}, layout={:?}, files={}, sha256={})",
            summary.iso.display(),
            summary.volume_label,
            summary.usb_layout,
            summary.file_count,
            summary.sha256.as_deref().unwrap_or("skipped")
        );
    }
    Ok(())
}
