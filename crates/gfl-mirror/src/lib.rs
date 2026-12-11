//! # gfl-mirror
//!
//! Probes equivalent mirrors concurrently from the user's *real* network (the Windows PC
//! sits on the same LAN as the target machine) and produces an ordered fallback chain:
//! fastest reachable mirrors first, the official endpoint always included.
//!
//! Probes are cheap: a `Range` GET of at most [`ProbeConfig::sample_bytes`] with a hard
//! per-mirror deadline, so a full pool finishes in ~`timeout` regardless of size.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
pub use gfl_schema::region_tags;
use gfl_schema::{MirrorEntry, MirrorPool, MirrorProbeResult, MirrorSpeedReport};

/// Tunables for a probe run.
#[derive(Debug, Clone)]
pub struct ProbeConfig {
    /// Hard deadline per mirror (headers + sample body).
    pub timeout: Duration,
    /// Maximum bytes downloaded per probe.
    pub sample_bytes: u64,
    /// Maximum number of mirrors in the fallback chain (official is added on top if missing).
    pub top_n: usize,
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_millis(2500),
            sample_bytes: 256 * 1024,
            top_n: 4,
        }
    }
}

/// Samples smaller than this are too short to measure bandwidth; latency decides.
const MIN_BANDWIDTH_SAMPLE: u64 = 64 * 1024;

/// Shared HTTP client (rustls, redirects followed, explicit UA).
pub fn build_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!(
            "GoForLinux/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/goforlinux/goforlinux)"
        ))
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .expect("reqwest client")
}

/// Mirrors worth probing for these tags: region matches + the official endpoint.
pub fn select_candidates<'a>(pool: &'a MirrorPool, tags: &[String]) -> Vec<&'a MirrorEntry> {
    let picked: Vec<&MirrorEntry> = pool
        .mirrors
        .iter()
        .filter(|m| m.official || m.regions.iter().any(|r| tags.contains(r)))
        .collect();
    if picked.is_empty() {
        pool.mirrors.iter().collect()
    } else {
        picked
    }
}

/// Combined score in `[0, 100]`: bandwidth-dominant when the sample was large enough,
/// latency-only otherwise. Half-score points: 2 MB/s and 200 ms TTFB.
pub fn score(ttfb_ms: u64, throughput_kbps: Option<u64>, bytes: u64) -> f64 {
    let latency = 100.0 * 200.0 / (200.0 + ttfb_ms as f64);
    match throughput_kbps {
        Some(tp) if bytes >= MIN_BANDWIDTH_SAMPLE => {
            let bw = 100.0 * tp as f64 / (tp as f64 + 2000.0);
            0.7 * bw + 0.3 * latency
        }
        _ => latency,
    }
}

fn join_url(base: &str, rel: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        rel.trim_start_matches('/')
    )
}

/// Probe one mirror. Never fails: errors are reported inside the result.
pub async fn probe_mirror(
    client: &reqwest::Client,
    entry: &MirrorEntry,
    probe_path: &str,
    cfg: &ProbeConfig,
) -> MirrorProbeResult {
    let url = join_url(&entry.base_url, probe_path);
    let mut res = MirrorProbeResult {
        mirror_id: entry.id.clone(),
        name: entry.name.clone(),
        base_url: entry.base_url.clone(),
        official: entry.official,
        reachable: false,
        http_status: None,
        ttfb_ms: None,
        throughput_kbps: None,
        score: 0.0,
        error: None,
    };

    let fut = async {
        let start = Instant::now();
        let resp = client
            .get(&url)
            .header(
                reqwest::header::RANGE,
                format!("bytes=0-{}", cfg.sample_bytes.saturating_sub(1)),
            )
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let ttfb = start.elapsed();
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        let mut bytes: u64 = 0;
        let body_start = Instant::now();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| e.to_string())?;
            bytes += chunk.len() as u64;
            if bytes >= cfg.sample_bytes {
                break;
            }
        }
        Ok::<_, String>((status.as_u16(), ttfb, bytes, body_start.elapsed()))
    };

    match tokio::time::timeout(cfg.timeout, fut).await {
        Err(_) => res.error = Some(format!("timed out after {} ms", cfg.timeout.as_millis())),
        Ok(Err(e)) => {
            if let Some(code) = e.strip_prefix("HTTP ").and_then(|c| c.parse().ok()) {
                res.http_status = Some(code);
            }
            res.error = Some(e);
        }
        Ok(Ok((status, ttfb, bytes, body_time))) => {
            let ttfb_ms = ttfb.as_millis() as u64;
            let secs = body_time.as_secs_f64().max(0.001);
            let kbps = ((bytes as f64 / 1000.0) / secs) as u64;
            res.reachable = true;
            res.http_status = Some(status);
            res.ttfb_ms = Some(ttfb_ms);
            res.throughput_kbps = (bytes >= MIN_BANDWIDTH_SAMPLE).then_some(kbps);
            res.score = score(ttfb_ms, res.throughput_kbps, bytes);
        }
    }
    res
}

/// Probe candidates of `pool` concurrently and build the fallback chain.
///
/// `probe_path` overrides the pool's default probe file; pass the ISO's relative path to
/// measure real bandwidth for ISO pools.
pub async fn rank_pool(
    client: &reqwest::Client,
    pool_id: &str,
    pool: &MirrorPool,
    probe_path: Option<&str>,
    tags: &[String],
    cfg: &ProbeConfig,
) -> MirrorSpeedReport {
    let path = probe_path.unwrap_or(&pool.probe_path);
    let candidates = select_candidates(pool, tags);
    let mut results: Vec<MirrorProbeResult> = futures::future::join_all(
        candidates
            .iter()
            .map(|m| probe_mirror(client, m, path, cfg)),
    )
    .await;

    results.sort_by(|a, b| {
        b.reachable.cmp(&a.reachable).then(
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });

    let mut ordered: Vec<String> = results
        .iter()
        .filter(|r| r.reachable)
        .take(cfg.top_n)
        .map(|r| r.base_url.clone())
        .collect();
    if ordered.is_empty() {
        // Offline / captive portal: keep a sane static order so installs can still try.
        tracing::warn!(
            pool_id,
            "no mirror reachable; falling back to catalog order"
        );
        ordered = pool.default_order(tags);
    } else if let Some(official) = pool.official()
        && !ordered.contains(&official.base_url)
    {
        ordered.push(official.base_url.clone());
    }

    MirrorSpeedReport {
        pool_id: pool_id.to_string(),
        region_tags: tags.to_vec(),
        tested_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        results,
        ordered_fallback_urls: ordered,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_schema::RegionProfile;

    #[test]
    fn tags_for_regions() {
        assert_eq!(
            region_tags(RegionProfile::Global, "America/New_York"),
            ["na", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Global, "Europe/Berlin"),
            ["eu", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Cn, "Asia/Shanghai"),
            ["cn", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Global, "Asia/Tokyo"),
            ["jp", "apac", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Global, "America/Sao_Paulo"),
            ["sa", "na", "global"]
        );
        assert_eq!(region_tags(RegionProfile::Global, "UTC"), ["global"]);
    }

    #[test]
    fn scoring_prefers_bandwidth_then_latency() {
        let fast = score(80, Some(20_000), 256 * 1024);
        let slow = score(30, Some(300), 256 * 1024);
        assert!(fast > slow, "bandwidth dominates for large samples");
        let near = score(20, None, 600);
        let far = score(400, None, 600);
        assert!(near > far, "latency decides for tiny samples");
        assert!((0.0..=100.0).contains(&fast));
    }
}
