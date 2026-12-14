//! Concurrent mirror pool ranking across a distribution's ISO, package, RPM Fusion, and Flathub pools.

use gfl_mirror::{ProbeConfig, rank_pool};
use gfl_schema::{MirrorSpeedReport, RegionProfile, RemoteCatalog, region_tags};
use serde::{Deserialize, Serialize};

use crate::EngineError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistroSpeedtestEntry {
    pub role: String,
    pub report: MirrorSpeedReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistroSpeedtestBundle {
    pub distro_id: String,
    pub iso: MirrorSpeedReport,
    pub pkg: MirrorSpeedReport,
    pub flathub: MirrorSpeedReport,
    pub rpmfusion: Option<MirrorSpeedReport>,
}

/// Concurrently probe ISO, package, Flathub, and optional RPM Fusion mirror pools for `distro_id`.
pub async fn run_distro_speedtest_bundle(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    distro_id: &str,
    region: RegionProfile,
    timezone: &str,
    cfg: &ProbeConfig,
) -> Result<DistroSpeedtestBundle, EngineError> {
    let spec = cat.distro(distro_id)?;
    let tags = region_tags(region, timezone);

    let iso_pool = cat.pool(spec, &spec.pools.iso)?;
    let pkg_pool = cat.pool(spec, &spec.pools.pkg)?;
    let fh_pool = cat.pool(spec, &spec.pools.flathub)?;
    let rf_pool = match spec.pools.rpmfusion.as_deref() {
        Some(rf_id) => Some((rf_id, cat.pool(spec, rf_id)?)),
        None => None,
    };

    let iso_fut = rank_pool(
        client,
        &spec.pools.iso,
        iso_pool,
        Some(spec.iso.relative_path.as_str()),
        &tags,
        cfg,
    );
    let pkg_fut = rank_pool(client, &spec.pools.pkg, pkg_pool, None, &tags, cfg);
    let fh_fut = rank_pool(client, &spec.pools.flathub, fh_pool, None, &tags, cfg);
    let rf_fut = async {
        match rf_pool {
            Some((rf_id, pool)) => Some(rank_pool(client, rf_id, pool, None, &tags, cfg).await),
            None => None,
        }
    };

    let (iso, pkg, flathub, rpmfusion) = tokio::join!(iso_fut, pkg_fut, fh_fut, rf_fut);
    Ok(DistroSpeedtestBundle {
        distro_id: distro_id.to_string(),
        iso,
        pkg,
        flathub,
        rpmfusion,
    })
}

/// Probe all configured mirror pools for `distro_id` concurrently and return labeled reports.
pub async fn run_distro_speedtest(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    distro_id: &str,
    region: RegionProfile,
    timezone: &str,
    cfg: &ProbeConfig,
) -> Result<Vec<DistroSpeedtestEntry>, EngineError> {
    let bundle = run_distro_speedtest_bundle(client, cat, distro_id, region, timezone, cfg).await?;
    let mut out = vec![
        DistroSpeedtestEntry {
            role: "iso".to_string(),
            report: bundle.iso,
        },
        DistroSpeedtestEntry {
            role: "pkg".to_string(),
            report: bundle.pkg,
        },
        DistroSpeedtestEntry {
            role: "flathub".to_string(),
            report: bundle.flathub,
        },
    ];
    if let Some(rf) = bundle.rpmfusion {
        out.push(DistroSpeedtestEntry {
            role: "rpmfusion".to_string(),
            report: rf,
        });
    }
    Ok(out)
}
