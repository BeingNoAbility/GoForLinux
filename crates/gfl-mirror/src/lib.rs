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

/// Redirect policy enforcing at most `max_hops` redirects while refusing any `https://` ->
/// non-HTTPS (`http://`, etc.) protocol downgrade.
pub fn safe_redirect_policy(max_hops: usize) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        let had_https = attempt
            .previous()
            .iter()
            .any(|u| u.scheme().eq_ignore_ascii_case("https"));
        if had_https && !attempt.url().scheme().eq_ignore_ascii_case("https") {
            let msg = format!(
                "refusing insecure redirect downgrade from HTTPS to `{}`",
                attempt.url().scheme()
            );
            return attempt.error(msg);
        }
        if attempt.previous().len() > max_hops {
            return attempt.error(format!("too many redirects (exceeded {max_hops} hops)"));
        }
        attempt.follow()
    })
}

/// Shared HTTP client (rustls, safe redirects followed, explicit UA).
pub fn build_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!(
            "GoForLinux/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/BeingNoAbility/GoForLinux)"
        ))
        .connect_timeout(Duration::from_secs(5))
        .redirect(safe_redirect_policy(5))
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

/// Detect HTML soft-404s or captive-portal login bodies (`[BOM] + ASCII whitespace + <!doctype html | <html`).
fn is_html_probe_prefix(prefix: &[u8]) -> bool {
    let without_bom = prefix.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(prefix);
    let trimmed = without_bom.trim_ascii_start();
    if trimmed.len() >= 14 && trimmed[..14].eq_ignore_ascii_case(b"<!doctype html") {
        return true;
    }
    if trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case(b"<html") {
        let next = trimmed.get(5).copied();
        if next.is_none_or(|b| b.is_ascii_whitespace() || b == b'>') {
            return true;
        }
    }
    if trimmed.len() >= 9 && trimmed[..9].eq_ignore_ascii_case(b"<!doctype") {
        let after = trimmed[9..].trim_ascii_start();
        if after.len() != trimmed.len() - 9
            && after.len() >= 4
            && after[..4].eq_ignore_ascii_case(b"html")
        {
            return true;
        }
    }
    false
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
        if is_html_probe_prefix(&sample_prefix) {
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
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const TEST_CA_DER_HEX: &str = "3082018030820125a003020102021402971136f5692490bd0d720225ca9cad2f85123f300a06082a8648ce3d04030230143112301006035504030c0947464c5465737443413020170d3236313231323233313335325a180f32313236313131383233313335325a30143112301006035504030c0947464c5465737443413059301306072a8648ce3d020106082a8648ce3d030107034200045eedcefc20744030c764f7214f7a03c547370b79636995c507557e59543f27e48ab82916ce83ef4b16f81f5a9ad24fcc278b5cc5fffba845e488323301a200c1a3533051301d0603551d0e041604147cdfadf77977b02d4d4c09786194453aa67b8c2b301f0603551d230418301680147cdfadf77977b02d4d4c09786194453aa67b8c2b300f0603551d130101ff040530030101ff300a06082a8648ce3d04030203490030460221009a9ae8fb9bd39588ac4a42d848774520ab592b95df30d39db11af87a6bc41565022100eddd2607b44d7b0ca05ff422bcdb12ab9c57c0aa914d7c191752d1519dd8e2ba";
    const TEST_LEAF_DER_HEX: &str = "308201bc30820162a0030201020214476e24d4b5d6f8b93dff4e62f4ac5074db785d9d300a06082a8648ce3d04030230143112301006035504030c0947464c5465737443413020170d3236313231323233313335325a180f32313236313131383233313335325a30143112301006035504030c096c6f63616c686f73743059301306072a8648ce3d020106082a8648ce3d03010703420004899d5be418dcb3e3c01b99b1e20c3924f8bf70d25761116350e4d5205c8b1ea27247b991ad2703669968ca428418bf261ae6ad3326abd6fef0f87a29b16158a0a3818f30818c300c0603551d130101ff04023000301a0603551d110413301187047f00000182096c6f63616c686f7374300b0603551d0f04040302078030130603551d25040c300a06082b06010505070301301d0603551d0e04160414bae610ee07e08a6f38c0c7291a8cbc08c4bc0b4c301f0603551d230418301680147cdfadf77977b02d4d4c09786194453aa67b8c2b300a06082a8648ce3d0403020348003045022100de0530f510c4229b330de9abba3ccad383b4cbba1852b661c966eba5ce201b0602204286963416d3831384cb95c2b2f54fa44db8dbe423a2ae2763acf3fbd836ccdf";
    const TEST_KEY_DER_HEX: &str = "308187020100301306072a8648ce3d020106082a8648ce3d030107046d306b02010104204b54b5ac8a5d60767b9fcc36bc50804b043efd3ab44a71e46e34b371f9ec9f9fa14403420004899d5be418dcb3e3c01b99b1e20c3924f8bf70d25761116350e4d5205c8b1ea27247b991ad2703669968ca428418bf261ae6ad3326abd6fef0f87a29b16158a0";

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

    #[tokio::test]
    async fn probe_mirror_rejects_html_soft_404_and_captive_portals() {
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
                "/valid/InRelease",
                Route::ok("-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA512\n"),
            ),
        ])
        .await;
        let client = build_client();
        let cfg = ProbeConfig::default();

        for bad_path in ["/portal1", "/portal2"] {
            let entry = MirrorEntry {
                id: "bad".into(),
                name: "Bad".into(),
                regions: vec!["global".into()],
                base_url: server.url(bad_path),
                official: false,
            };
            let res = probe_mirror(&client, &entry, "InRelease", &cfg).await;
            assert!(!res.reachable, "HTML must be rejected: {res:?}");
            assert!(
                res.error.as_deref().unwrap_or_default().contains("HTML"),
                "{res:?}"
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

    #[tokio::test]
    async fn safe_redirect_policy_allows_https_to_https_up_to_max_hops_and_blocks_http_downgrade() {
        use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        use tokio_rustls::TlsAcceptor;

        let http_target = MockServer::start([("/insecure", Route::ok("HTTP_BODY"))]).await;
        let http_downgrade_url = http_target.url("/insecure");

        let ca_der = hex::decode(TEST_CA_DER_HEX).unwrap();
        let leaf_der = hex::decode(TEST_LEAF_DER_HEX).unwrap();
        let key_der = hex::decode(TEST_KEY_DER_HEX).unwrap();

        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls_cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(leaf_der)],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der)),
            )
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(tls_cfg));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let https_addr = listener.local_addr().unwrap();
        let https_base = format!("https://{https_addr}");
        let downgrade_loc = http_downgrade_url.clone();
        let base_clone = https_base.clone();

        let srv_task = tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    break;
                };
                let acceptor = acceptor.clone();
                let base = base_clone.clone();
                let downgrade_to = downgrade_loc.clone();
                tokio::spawn(async move {
                    let Ok(mut tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let mut buf = [0u8; 2048];
                    let Ok(n) = tls.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or_default();
                    let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                    let resp = match path {
                        "/ok-chain-0" => format!(
                            "HTTP/1.1 302 Found\r\nLocation: {base}/ok-chain-1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        ),
                        "/ok-chain-1" => format!(
                            "HTTP/1.1 302 Found\r\nLocation: {base}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        ),
                        "/final" => {
                            "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nHTTPS_OK"
                                .to_string()
                        }
                        "/overflow-0" => format!(
                            "HTTP/1.1 302 Found\r\nLocation: {base}/overflow-1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        ),
                        "/overflow-1" => format!(
                            "HTTP/1.1 302 Found\r\nLocation: {base}/overflow-2\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        ),
                        "/overflow-2" => format!(
                            "HTTP/1.1 302 Found\r\nLocation: {base}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        ),
                        "/downgrade" => format!(
                            "HTTP/1.1 302 Found\r\nLocation: {downgrade_to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        ),
                        _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_string(),
                    };
                    let _ = tls.write_all(resp.as_bytes()).await;
                    let _ = tls.shutdown().await;
                });
            }
        });

        let root_cert = reqwest::Certificate::from_der(&ca_der).unwrap();
        let client = reqwest::Client::builder()
            .add_root_certificate(root_cert)
            .redirect(safe_redirect_policy(2))
            .build()
            .unwrap();

        // 1. HTTPS -> HTTPS -> HTTPS (2 hops == max_hops) succeeds!
        let ok_resp = client
            .get(format!("{https_base}/ok-chain-0"))
            .send()
            .await
            .expect("2-hop HTTPS->HTTPS redirect must succeed");
        assert!(ok_resp.status().is_success());
        assert_eq!(ok_resp.text().await.unwrap(), "HTTPS_OK");

        // 2. HTTPS -> HTTPS -> HTTPS -> HTTPS (3 hops > max_hops=2) fails!
        let overflow_err = client
            .get(format!("{https_base}/overflow-0"))
            .send()
            .await
            .expect_err("3-hop redirect must fail when max_hops = 2");
        assert!(overflow_err.is_redirect(), "{overflow_err:?}");

        // 3. HTTPS -> HTTP downgrade fails immediately and never contacts the HTTP endpoint!
        let downgrade_err = client
            .get(format!("{https_base}/downgrade"))
            .send()
            .await
            .expect_err("HTTPS -> HTTP downgrade must be blocked");
        assert!(downgrade_err.is_redirect(), "{downgrade_err:?}");
        assert_eq!(
            http_target.hits("/insecure"),
            0,
            "client must abort before issuing plaintext HTTP request"
        );

        srv_task.abort();
    }
}
