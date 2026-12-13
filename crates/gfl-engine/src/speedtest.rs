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

/// Probe all configured mirror pools for `distro_id` concurrently (or sequentially per pool with
/// concurrent mirror probes inside each pool) and return labeled reports.
pub async fn run_distro_speedtest(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    distro_id: &str,
    region: RegionProfile,
    timezone: &str,
    cfg: &ProbeConfig,
) -> Result<Vec<DistroSpeedtestEntry>, EngineError> {
    let spec = cat.distro(distro_id)?;
    let tags = region_tags(region, timezone);

    let mut pool_specs: Vec<(&str, &str, Option<&str>)> = vec![
        (
            "iso",
            spec.pools.iso.as_str(),
            Some(spec.iso.relative_path.as_str()),
        ),
        ("pkg", spec.pools.pkg.as_str(), None),
        ("flathub", spec.pools.flathub.as_str(), None),
    ];
    if let Some(rf) = spec.pools.rpmfusion.as_deref() {
        pool_specs.push(("rpmfusion", rf, None));
    }

    let mut out = Vec::with_capacity(pool_specs.len());
    for (role, pool_id, override_probe) in pool_specs {
        let pool = cat.pool(spec, pool_id)?;
        let report = rank_pool(client, pool_id, pool, override_probe, &tags, cfg).await;
        out.push(DistroSpeedtestEntry {
            role: role.to_string(),
            report,
        });
    }
    Ok(out)
}
