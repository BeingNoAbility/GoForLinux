//! Concurrent mirror pool ranking across Ubuntu ISO, APT, and Flathub pools.

use gfl_mirror::{ProbeConfig, rank_pool};
use gfl_schema::{MirrorPool, MirrorSpeedReport, RegionProfile, RemoteCatalog, region_tags};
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
}

fn official_only_pool(pool: &MirrorPool) -> MirrorPool {
    let mirrors = pool
        .official()
        .cloned()
        .or_else(|| pool.mirrors.first().cloned())
        .into_iter()
        .collect();
    MirrorPool {
        kind: pool.kind,
        probe_path: pool.probe_path.clone(),
        mirrors,
    }
}

pub async fn run_distro_speedtest_bundle(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    distro_id: &str,
    region: RegionProfile,
    timezone: &str,
    cfg: &ProbeConfig,
) -> Result<DistroSpeedtestBundle, EngineError> {
    run_distro_speedtest_bundle_with_options(client, cat, distro_id, region, timezone, true, cfg)
        .await
}

pub async fn run_distro_speedtest_bundle_with_options(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    distro_id: &str,
    region: RegionProfile,
    timezone: &str,
    use_mirrors: bool,
    cfg: &ProbeConfig,
) -> Result<DistroSpeedtestBundle, EngineError> {
    let spec = cat.distro(distro_id)?;
    let tags = region_tags(region, timezone);

    let iso_pool_raw = cat.pool(spec, &spec.pools.iso)?;
    let pkg_pool_raw = cat.pool(spec, &spec.pools.pkg)?;
    let fh_pool_raw = cat.pool(spec, &spec.pools.flathub)?;

    let iso_owned;
    let pkg_owned;
    let fh_owned;
    let (iso_pool, pkg_pool, fh_pool) = if use_mirrors {
        (iso_pool_raw, pkg_pool_raw, fh_pool_raw)
    } else {
        iso_owned = official_only_pool(iso_pool_raw);
        pkg_owned = official_only_pool(pkg_pool_raw);
        fh_owned = official_only_pool(fh_pool_raw);
        (&iso_owned, &pkg_owned, &fh_owned)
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

    let (iso, pkg, flathub) = tokio::join!(iso_fut, pkg_fut, fh_fut);
    Ok(DistroSpeedtestBundle {
        distro_id: distro_id.to_string(),
        iso,
        pkg,
        flathub,
    })
}

pub async fn run_distro_speedtest(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    distro_id: &str,
    region: RegionProfile,
    timezone: &str,
    cfg: &ProbeConfig,
) -> Result<Vec<DistroSpeedtestEntry>, EngineError> {
    run_distro_speedtest_with_options(client, cat, distro_id, region, timezone, true, cfg).await
}

pub async fn run_distro_speedtest_with_options(
    client: &reqwest::Client,
    cat: &RemoteCatalog,
    distro_id: &str,
    region: RegionProfile,
    timezone: &str,
    use_mirrors: bool,
    cfg: &ProbeConfig,
) -> Result<Vec<DistroSpeedtestEntry>, EngineError> {
    let bundle = run_distro_speedtest_bundle_with_options(
        client,
        cat,
        distro_id,
        region,
        timezone,
        use_mirrors,
        cfg,
    )
    .await?;
    Ok(vec![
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
    ])
}
