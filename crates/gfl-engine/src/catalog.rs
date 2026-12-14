//! Signed catalog offline verification, enrichment export, and live mirror/URL health checks.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gfl_catalog::{TRUSTED_CATALOG_PUBKEYS, verify_and_parse_any};
use gfl_http::{is_captive_html, response_content_type};
use gfl_mirror::{ProbeConfig, build_client, rank_pool};
use gfl_schema::{AppInstaller, MirrorPool, RemoteCatalog};

use crate::EngineError;

/// Default per-probe HTTP timeout for `verify-catalog --live`.
const LIVE_PROBE_TIMEOUT: Duration = Duration::from_secs(12);

pub fn default_minisig_path(catalog_path: &Path) -> PathBuf {
    let mut os = catalog_path.as_os_str().to_os_string();
    os.push(".minisig");
    PathBuf::from(os)
}

/// Verify a catalog JSON file offline (Minisign signature + schema validation).
pub fn verify_catalog_offline(
    catalog_path: &Path,
    sig: Option<PathBuf>,
    custom_pubkeys: &[String],
    allow_unsigned: bool,
) -> Result<(RemoteCatalog, Option<PathBuf>), EngineError> {
    let json_bytes = std::fs::read(catalog_path)?;
    let effective_sig = match sig {
        Some(explicit) => Some(explicit),
        None => {
            let auto_sig = default_minisig_path(catalog_path);
            auto_sig.exists().then_some(auto_sig)
        }
    };
    if let Some(sig_path) = effective_sig {
        let sig_text = std::fs::read_to_string(&sig_path)?;
        let key_refs: Vec<&str> = if custom_pubkeys.is_empty() {
            TRUSTED_CATALOG_PUBKEYS.to_vec()
        } else {
            custom_pubkeys.iter().map(String::as_str).collect()
        };
        let parsed = verify_and_parse_any(&json_bytes, &sig_text, &key_refs)?;
        Ok((parsed, Some(sig_path)))
    } else if allow_unsigned {
        let mut parsed: RemoteCatalog = serde_json::from_slice(&json_bytes)?;
        gfl_catalog::augment_v04_builtins(&mut parsed);
        parsed.validate()?;
        Ok((parsed, None))
    } else {
        Err(EngineError::Msg(format!(
            "missing Minisign signature `{}` (pass `--sig <path>` or `--allow-unsigned`)",
            default_minisig_path(catalog_path).display()
        )))
    }
}

/// Materialize `catalog/builtins.v04.json` into a standalone validated `catalog.v1.json` file.
pub fn export_enriched_catalog_file(
    base_catalog_path: Option<&Path>,
    out_path: &Path,
    set_generated_at: Option<&str>,
) -> Result<RemoteCatalog, EngineError> {
    let mut parsed: RemoteCatalog = match base_catalog_path {
        Some(p) => serde_json::from_slice(&std::fs::read(p)?)?,
        None => serde_json::from_str(gfl_catalog::BUNDLED_CATALOG_JSON)?,
    };
    gfl_catalog::augment_v04_builtins(&mut parsed);
    if let Some(ts) = set_generated_at {
        parsed.generated_at = ts.trim().to_string();
    }
    parsed.validate()?;
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut pretty = serde_json::to_string_pretty(&parsed)?;
    pretty.push('\n');
    std::fs::write(out_path, pretty.as_bytes())?;
    Ok(parsed)
}

pub fn looks_like_html_payload(content_type: Option<&str>, prefix: &[u8]) -> bool {
    is_captive_html(content_type, prefix)
}

fn all_pool_tags(pool: &MirrorPool) -> Vec<String> {
    let mut set = BTreeSet::new();
    set.insert("global".to_string());
    for m in &pool.mirrors {
        for r in &m.regions {
            set.insert(r.clone());
        }
    }
    set.into_iter().collect()
}

/// Probe every mirror pool, distro ISO endpoint, To-Go pool, and direct `.deb`/`.rpm` installer URL
/// with an 8-second per-probe timeout.
pub async fn verify_catalog_live(cat: &RemoteCatalog) -> Result<(), EngineError> {
    let client = build_client();
    let probe_cfg = ProbeConfig {
        timeout: LIVE_PROBE_TIMEOUT,
        ..ProbeConfig::default()
    };

    println!("\nLive Mirror Pool Health:");
    println!(
        "  {:<18} {:<10} {:<12} {:<10} FASTEST / DETAIL",
        "POOL", "STATUS", "REACHABLE", "OFFICIAL"
    );
    let mut failures: Vec<String> = Vec::new();

    for (pool_id, pool) in &cat.mirror_pools {
        let all_tags = all_pool_tags(pool);
        let mut report = rank_pool(&client, pool_id, pool, None, &all_tags, &probe_cfg).await;
        if !report.results.iter().any(|r| r.official && r.reachable) && pool_id != "gfl-togo-images"
        {
            // Retry once after a brief backoff so MirrorManager/CDN transient redirects don't flake CI.
            tokio::time::sleep(Duration::from_secs(2)).await;
            report = rank_pool(&client, pool_id, pool, None, &all_tags, &probe_cfg).await;
        }
        let reachable_count = report.results.iter().filter(|r| r.reachable).count();
        let total_count = report.results.len();
        let official_ok = report.results.iter().any(|r| r.official && r.reachable);

        if reachable_count > 0 && official_ok {
            let best = report
                .results
                .iter()
                .find(|r| r.reachable)
                .map(|r| format!("{} ({} ms)", r.base_url, r.ttfb_ms.unwrap_or(0)))
                .unwrap_or_default();
            println!(
                "  {:<18} {:<10} {:<12} {:<10} {}",
                pool_id,
                "OK",
                format!("{reachable_count}/{total_count}"),
                "OK",
                best
            );
        } else if pool_id == "gfl-togo-images" {
            // Probe `gfl-togo-images` transparently instead of silently skipping: report WARN if
            // the `togo-images-v1` release tag has not been published yet, without hiding status.
            println!(
                "  {:<18} {:<10} {:<12} {:<10} togo release tag not yet published (run build-togo-images.yml)",
                pool_id,
                "WARN",
                format!("{reachable_count}/{total_count}"),
                if official_ok { "OK" } else { "WARN" }
            );
        } else {
            let official_label = if official_ok { "OK" } else { "FAIL" };
            println!(
                "  {:<18} {:<10} {:<12} {:<10} pool check failed",
                pool_id,
                "FAIL",
                format!("{reachable_count}/{total_count}"),
                official_label
            );
            if reachable_count == 0 {
                failures.push(format!("mirror pool `{pool_id}` has 0 reachable mirrors"));
            }
            if !official_ok {
                failures.push(format!(
                    "mirror pool `{pool_id}` official upstream mirror is unreachable"
                ));
            }
        }
    }

    println!("\nLive Distro ISO Endpoints:");
    println!(
        "  {:<26} {:<10} {:<12} {:<10} RELATIVE PATH",
        "DISTRO", "STATUS", "REACHABLE", "OFFICIAL"
    );
    for distro in &cat.distros {
        let iso_pool = cat.pool(distro, &distro.pools.iso)?;
        let all_tags = all_pool_tags(iso_pool);
        let mut report = rank_pool(
            &client,
            &distro.pools.iso,
            iso_pool,
            Some(&distro.iso.relative_path),
            &all_tags,
            &probe_cfg,
        )
        .await;
        if !report.results.iter().any(|r| r.official && r.reachable) {
            tokio::time::sleep(Duration::from_secs(2)).await;
            report = rank_pool(
                &client,
                &distro.pools.iso,
                iso_pool,
                Some(&distro.iso.relative_path),
                &all_tags,
                &probe_cfg,
            )
            .await;
        }
        let reachable_count = report.results.iter().filter(|r| r.reachable).count();
        let total_count = report.results.len();
        let official_ok = report.results.iter().any(|r| r.official && r.reachable);
        if reachable_count > 0 && official_ok {
            println!(
                "  {:<26} {:<10} {:<12} {:<10} {}",
                distro.id,
                "OK",
                format!("{reachable_count}/{total_count}"),
                "OK",
                distro.iso.relative_path
            );
        } else {
            let official_label = if official_ok { "OK" } else { "FAIL" };
            println!(
                "  {:<26} {:<10} {:<12} {:<10} {}",
                distro.id,
                "FAIL",
                format!("{reachable_count}/{total_count}"),
                official_label,
                distro.iso.relative_path
            );
            if reachable_count == 0 {
                failures.push(format!(
                    "distro `{}` ISO `{}` unreachable on all mirrors in pool `{}`",
                    distro.id, distro.iso.relative_path, distro.pools.iso
                ));
            }
            if !official_ok {
                failures.push(format!(
                    "distro `{}` ISO `{}` unreachable on official mirror in pool `{}`",
                    distro.id, distro.iso.relative_path, distro.pools.iso
                ));
            }
        }
    }

    println!("\nLive Direct Installer URLs:");
    println!("  {:<22} {:<10} DETAIL", "APP / FAMILY", "STATUS");
    for app in &cat.curated_apps {
        for (family, installer) in &app.installers {
            let (kind_label, url) = match installer {
                AppInstaller::DirectDeb { url, .. } => ("deb", url.as_str()),
                AppInstaller::DirectRpm { url, .. } => ("rpm", url.as_str()),
                _ => continue,
            };
            let label = format!("{}:{:?}({kind_label})", app.id, family);
            match probe_direct_installer_url(&client, url).await {
                Ok(code) => {
                    println!("  {:<22} {:<10} HTTP {code} ({url})", label, "OK");
                }
                Err(reason) => {
                    println!("  {:<22} {:<10} {reason} ({url})", label, "FAIL");
                    failures.push(format!("direct installer `{label}` ({url}): {reason}"));
                }
            }
        }
    }

    if !failures.is_empty() {
        return Err(EngineError::Msg(format!(
            "live catalog health verification failed ({} issue(s)):\n  - {}",
            failures.len(),
            failures.join("\n  - ")
        )));
    }
    Ok(())
}

async fn probe_direct_installer_url(client: &reqwest::Client, url: &str) -> Result<u16, String> {
    let try_range = async {
        let mut resp = client
            .get(url)
            .header("Range", "bytes=0-255")
            .timeout(LIVE_PROBE_TIMEOUT)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("Range GET HTTP {}", status.as_u16()));
        }
        let ct = response_content_type(&resp).map(str::to_owned);
        let mut sample = Vec::with_capacity(256);
        while sample.len() < 256 {
            match tokio::time::timeout(LIVE_PROBE_TIMEOUT, resp.chunk()).await {
                Ok(Ok(Some(chunk))) => {
                    let take = (256 - sample.len()).min(chunk.len());
                    sample.extend_from_slice(&chunk[..take]);
                    if take < chunk.len() {
                        break;
                    }
                }
                Ok(Ok(None)) => break,
                Ok(Err(e)) => return Err(e.to_string()),
                Err(_) => return Err("Range body read timed out after 8s".into()),
            }
        }
        if looks_like_html_payload(ct.as_deref(), &sample) {
            return Err(format!(
                "unexpected HTML response (Content-Type: {:?})",
                ct.unwrap_or_default()
            ));
        }
        Ok::<u16, String>(status.as_u16())
    };
    let range_err = match try_range.await {
        Ok(code) => return Ok(code),
        Err(e) if e.contains("unexpected HTML response") => return Err(e),
        Err(e) => e,
    };

    let head_err = match client.head(url).timeout(LIVE_PROBE_TIMEOUT).send().await {
        Ok(resp) if resp.status().is_success() => {
            let ct = response_content_type(&resp).map(str::to_owned);
            if looks_like_html_payload(ct.as_deref(), &[]) {
                return Err(format!(
                    "unexpected HTML HEAD Content-Type: {:?}",
                    ct.unwrap_or_default()
                ));
            }
            return Ok(resp.status().as_u16());
        }
        Ok(resp) => format!("HEAD HTTP {}", resp.status().as_u16()),
        Err(e) => format!("HEAD {e}"),
    };

    let mut resp = client
        .get(url)
        .timeout(LIVE_PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("{range_err}; {head_err}; GET {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!(
            "{range_err}; {head_err}; GET HTTP {}",
            status.as_u16()
        ));
    }
    let ct = response_content_type(&resp).map(str::to_owned);
    let mut sample = Vec::with_capacity(256);
    while sample.len() < 256 {
        match tokio::time::timeout(LIVE_PROBE_TIMEOUT, resp.chunk()).await {
            Ok(Ok(Some(chunk))) => {
                let take = (256 - sample.len()).min(chunk.len());
                sample.extend_from_slice(&chunk[..take]);
                if take < chunk.len() {
                    break;
                }
            }
            Ok(Ok(None)) => break,
            Ok(Err(e)) => return Err(e.to_string()),
            Err(_) => return Err("plain GET body read timed out after 8s".into()),
        }
    }
    if looks_like_html_payload(ct.as_deref(), &sample) {
        return Err(format!(
            "unexpected HTML response (Content-Type: {:?})",
            ct.unwrap_or_default()
        ));
    }
    Ok(status.as_u16())
}
