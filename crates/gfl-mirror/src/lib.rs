//! # gfl-mirror
//!
//! Probes equivalent mirrors concurrently (with bounded parallelism) from the user's *real*
//! network and produces an ordered fallback chain: fastest reachable mirrors first, with the
//! official endpoint always preserved as a fallback.
//!
//! Probes are cheap: a `Range` GET of at most [`ProbeConfig::sample_bytes`] with a hard
//! per-mirror deadline.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
pub use gfl_http::{build_client, safe_redirect_policy};
pub use gfl_schema::region_tags;
use gfl_schema::{MirrorEntry, MirrorPool, MirrorProbeResult, MirrorSpeedReport};

/// Maximum number of mirror probes executed simultaneously so bandwidth samples do not
/// contend with one another on residential uplinks.
const MAX_CONCURRENT_PROBES: usize = 4;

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

/// Samples smaller than this are too short to measure bandwidth; latency decides (capped below
/// real full-bandwidth samples).
const MIN_BANDWIDTH_SAMPLE: u64 = 64 * 1024;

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

/// Combined score in `[0, 100]`:
/// - `bytes == 0`: always `0.0`.
/// - `bytes >= MIN_BANDWIDTH_SAMPLE` with `throughput_kbps`: bandwidth-dominant (`0.7 * bw + 0.3 * latency`).
/// - Smaller positive samples (e.g. metadata probes like `SHA256SUMS` / `InRelease`): latency-only
///   capped at `45.0` so a truncated/tiny error response can never outrank a healthy 2 MB/s mirror.
pub fn score(ttfb_ms: u64, throughput_kbps: Option<u64>, bytes: u64) -> f64 {
    if bytes == 0 {
        return 0.0;
    }
    let latency = 100.0 * 200.0 / (200.0 + ttfb_ms as f64);
    match throughput_kbps {
        Some(tp) if bytes >= MIN_BANDWIDTH_SAMPLE => {
            let bw = 100.0 * tp as f64 / (tp as f64 + 2000.0);
            0.7 * bw + 0.3 * latency
        }
        _ => 0.45 * latency,
    }
}

/// Probe one mirror. Never fails: errors are reported inside the result.
pub async fn probe_mirror(
    client: &reqwest::Client,
    entry: &MirrorEntry,
    probe_path: &str,
    cfg: &ProbeConfig,
) -> MirrorProbeResult {
    let url = gfl_http::join_url(&entry.base_url, probe_path);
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
        if status != reqwest::StatusCode::OK && status != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        let content_type = gfl_http::response_content_type(&resp).map(str::to_string);
        if gfl_http::is_captive_html(content_type.as_deref(), &[]) {
            return Err("unexpected HTML Content-Type (captive portal or soft 404)".into());
        }

        let mut bytes: u64 = 0;
        let mut sample_prefix: Vec<u8> = Vec::with_capacity(256);
        let body_start = Instant::now();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| e.to_string())?;
            if sample_prefix.len() < 256 {
                let take = (256 - sample_prefix.len()).min(chunk.len());
                sample_prefix.extend_from_slice(&chunk[..take]);
            }
            bytes += chunk.len() as u64;
            if bytes >= cfg.sample_bytes {
                break;
            }
        }
        if bytes == 0 {
            return Err("empty probe response (0 bytes)".into());
        }
        if gfl_http::is_captive_html(content_type.as_deref(), &sample_prefix) {
            return Err("unexpected HTML response (captive portal or soft 404)".into());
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

/// Probe candidates of `pool` with bounded concurrency and build the fallback chain.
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
    let futs: Vec<_> = candidates
        .into_iter()
        .map(|m| probe_mirror(client, m, path, cfg))
        .collect();
    let mut results: Vec<MirrorProbeResult> = futures::stream::iter(futs)
        .buffer_unordered(MAX_CONCURRENT_PROBES)
        .collect()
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
    use gfl_testkit::{MockServer, Route};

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
    fn scoring_prefers_bandwidth_then_latency_and_prevents_tiny_sample_inversion() {
        let fast = score(80, Some(20_000), 256 * 1024);
        let slow = score(30, Some(300), 256 * 1024);
        assert!(fast > slow, "bandwidth dominates for large samples");
        let near = score(20, None, 600);
        let far = score(400, None, 600);
        assert!(near > far, "latency decides for tiny samples");
        assert!((0.0..=100.0).contains(&fast));

        // A healthy 2 MB/s mirror must never lose to a tiny 16-byte response with 0ms TTFB.
        let healthy_2mbps = score(200, Some(2_000), 256 * 1024);
        let tiny_fast = score(0, None, 16);
        assert!(
            healthy_2mbps > tiny_fast,
            "healthy_2mbps ({healthy_2mbps}) must outrank tiny_fast ({tiny_fast})"
        );
        assert_eq!(score(5, None, 0), 0.0);
    }

    #[tokio::test]
    async fn probe_mirror_rejects_html_empty_and_204_responses() {
        let server = MockServer::start([
            (
                "/portal1/InRelease",
                Route::ok("  \r\n<!DOCTYPE html><html><body>Login</body></html>"),
            ),
            (
                "/portal2/InRelease",
                Route::ok("\u{feff}\t<HTML lang=\"en\"><body>Not Found</body></HTML>"),
            ),
            (
                "/empty/InRelease",
                Route {
                    support_range: false,
                    ..Route::ok("")
                },
            ),
            ("/nocontent/InRelease", Route::status(204)),
            (
                "/valid/InRelease",
                Route::ok("-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA512\n"),
            ),
        ])
        .await;
        let client = build_client();
        let cfg = ProbeConfig::default();

        for (bad_path, needle) in [
            ("/portal1", "HTML"),
            ("/portal2", "HTML"),
            ("/empty", "empty"),
            ("/nocontent", "204"),
        ] {
            let entry = MirrorEntry {
                id: "bad".into(),
                name: "Bad".into(),
                regions: vec!["global".into()],
                base_url: server.url(bad_path),
                official: false,
            };
            let res = probe_mirror(&client, &entry, "InRelease", &cfg).await;
            assert!(!res.reachable, "{bad_path} must be rejected: {res:?}");
            assert!(
                res.error.as_deref().unwrap_or_default().contains(needle),
                "expected `{needle}` in error: {res:?}"
            );
        }

        let good_entry = MirrorEntry {
            id: "good".into(),
            name: "Good".into(),
            regions: vec!["global".into()],
            base_url: server.url("/valid"),
            official: true,
        };
        let good = probe_mirror(&client, &good_entry, "InRelease", &cfg).await;
        assert!(good.reachable, "{good:?}");
    }
}
