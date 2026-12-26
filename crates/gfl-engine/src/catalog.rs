//! Signed catalog offline verification and live mirror/URL health checks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use gfl_catalog::{TOGO_RELEASE_PUBKEY, TRUSTED_CATALOG_PUBKEYS, verify_and_parse_any};
use gfl_download::{
    FlatpakLiveVerifyRequest, ostree_arch_for_distro, resolve_expected_checksum_verified,
    verify_flatpak_ostree_refs_live,
};
use gfl_http::{is_captive_html, response_content_type};
use gfl_mirror::{ProbeConfig, build_client, rank_pool};
use gfl_schema::{
    AppInstaller, ExperienceConfig, IdentityConfig, ImePreset, IsoSpec, LocalizationConfig,
    MirrorPool, RegionProfile, RemoteCatalog, SafetyMode, SoftwareSelection, TargetConfig,
    UserIntent,
};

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
        let parsed: RemoteCatalog = serde_json::from_slice(&json_bytes)?;
        parsed.validate()?;
        Ok((parsed, None))
    } else {
        Err(EngineError::Msg(format!(
            "missing Minisign signature `{}` (pass `--sig <path>` or `--allow-unsigned`)",
            default_minisig_path(catalog_path).display()
        )))
    }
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

/// Per-(Flathub pool, normalized OSTree arch) deduplicated Flatpak verification matrix derived
/// dynamically from `(cat.distros × Regions × ImePresets × gaming_ready)`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct FlatpakArchMatrix {
    flatpak_ids: BTreeSet<String>,
    include_mangohud: bool,
}

fn collect_catalog_flatpak_matrix(
    cat: &RemoteCatalog,
) -> Result<BTreeMap<(String, String), FlatpakArchMatrix>, EngineError> {
    const ALL_REGIONS: [RegionProfile; 4] = [
        RegionProfile::Global,
        RegionProfile::Cn,
        RegionProfile::Jp,
        RegionProfile::Kr,
    ];
    const ALL_IMES: [ImePreset; 4] = [
        ImePreset::None,
        ImePreset::Pinyin,
        ImePreset::Mozc,
        ImePreset::Hangul,
    ];
    let all_preset_ids: Vec<String> = cat.curated_presets.iter().map(|p| p.id.clone()).collect();
    let mut matrix: BTreeMap<(String, String), FlatpakArchMatrix> = BTreeMap::new();

    for distro in &cat.distros {
        let compat_curated_ids: Vec<String> = cat
            .curated_apps
            .iter()
            .filter(|app| {
                app.installers.contains_key(&distro.family)
                    || (distro.adapter == "fedora-atomic-v1" && app.immutable_installer.is_some())
            })
            .map(|app| app.id.clone())
            .collect();
        let arch = ostree_arch_for_distro(&distro.arch).to_string();
        let key = (distro.pools.flathub.clone(), arch);

        for region in ALL_REGIONS {
            for ime in ALL_IMES {
                for gaming_ready in [false, true] {
                    let intent = UserIntent {
                        schema_version: gfl_schema::SCHEMA_VERSION,
                        target: TargetConfig {
                            distro_id: distro.id.clone(),
                            safety_mode: SafetyMode::InteractiveStorage,
                            include_live_entry: true,
                        },
                        identity: IdentityConfig {
                            display_name: "Catalog Probe".into(),
                            username: "probe".into(),
                            password_sha512: "$6$salt$hash".into(),
                            hostname: "probe-pc".into(),
                            auto_login: false,
                            ssh_authorized_keys: Vec::new(),
                            enable_ssh_server: false,
                        },
                        localization: LocalizationConfig {
                            locale: "en_US.UTF-8".into(),
                            timezone: "UTC".into(),
                            keyboard_layout: "us".into(),
                            keyboard_variant: None,
                            region_profile: region,
                        },
                        network: Default::default(),
                        mirrors: Default::default(),
                        experience: ExperienceConfig {
                            ime_preset: ime,
                            gaming_ready,
                            ..Default::default()
                        },
                        software: SoftwareSelection {
                            preset_ids: all_preset_ids.clone(),
                            curated_ids: compat_curated_ids.clone(),
                            flatpak_ids: Vec::new(),
                        },
                        output: Default::default(),
                    };
                    let resolved = cat.resolve_software_for_distro(&intent, distro)?;
                    let entry = matrix.entry(key.clone()).or_default();
                    entry.include_mangohud |= resolved.gaming_ready;
                    for fid in resolved.flatpak_ids {
                        entry.flatpak_ids.insert(fid);
                    }
                }
            }
        }
    }

    Ok(matrix)
}

/// Probe every mirror pool, distro ISO endpoint, To-Go pool, direct `.deb`/`.rpm` installer URL,
/// and full-matrix Flathub OSTree static-delta resolution against official upstream Flathub.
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

    println!("\nLive Distro Checksums & Signed To-Go Manifests:");
    println!("  {:<26} {:<10} DETAIL", "DISTRO / ARTIFACT", "STATUS");
    for distro in &cat.distros {
        // Always fetch `iso.checksum_url` even when `iso.sha256` is pinned so silent upstream
        // respins or 404 checksum URLs are caught immediately.
        let mut probe_iso = distro.iso.clone();
        probe_iso.sha256 = None;
        match resolve_expected_checksum_verified(&client, &probe_iso, &[], false).await {
            Ok(resolved) => {
                if let Some(pinned) = distro.iso.sha256.as_deref() {
                    if resolved.sha256.eq_ignore_ascii_case(pinned) {
                        println!(
                            "  {:<26} {:<10} pinned SHA-256 matches ({}..)",
                            format!("{}:iso", distro.id),
                            "OK",
                            &resolved.sha256[..12]
                        );
                    } else {
                        let msg = format!(
                            "pinned SHA-256 drift (catalog={pinned}, upstream={})",
                            resolved.sha256
                        );
                        println!(
                            "  {:<26} {:<10} {msg}",
                            format!("{}:iso", distro.id),
                            "FAIL"
                        );
                        failures.push(format!("distro `{}` ISO checksum: {msg}", distro.id));
                    }
                } else {
                    println!(
                        "  {:<26} {:<10} rolling SHA-256 resolved ({}..)",
                        format!("{}:iso", distro.id),
                        "OK",
                        &resolved.sha256[..12]
                    );
                }
            }
            Err(err) => {
                println!(
                    "  {:<26} {:<10} {err}",
                    format!("{}:iso", distro.id),
                    "FAIL"
                );
                failures.push(format!(
                    "distro `{}` ISO checksum_url `{}` failed: {err}",
                    distro.id, distro.iso.checksum_url
                ));
            }
        }

        if let Some(togo) = &distro.togo {
            let probe_togo = IsoSpec {
                filename: togo.filename.clone(),
                size_bytes: 0,
                sha256: None,
                checksum_url: togo.checksum_url.clone(),
                relative_path: togo.relative_path.clone(),
            };
            match resolve_expected_checksum_verified(
                &client,
                &probe_togo,
                &[TOGO_RELEASE_PUBKEY],
                true,
            )
            .await
            {
                Ok(resolved) => {
                    println!(
                        "  {:<26} {:<10} minisig verified ({}.., {} part(s))",
                        format!("{}:togo", distro.id),
                        "OK",
                        &resolved.sha256[..12],
                        resolved.multipart_parts.len()
                    );
                }
                Err(err) => {
                    println!(
                        "  {:<26} {:<10} {err}",
                        format!("{}:togo", distro.id),
                        "FAIL"
                    );
                    failures.push(format!(
                        "distro `{}` signed To-Go checksum `{}` failed: {err}",
                        distro.id, togo.checksum_url
                    ));
                }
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

    println!("\nLive Flathub OSTree Static-Delta Resolution:");
    println!(
        "  {:<18} {:<10} {:<10} {:<12} {:<10} DETAIL",
        "POOL / ARCH", "STATUS", "REQUESTED", "RESOLVED", "EXTRA-DATA"
    );
    let flatpak_matrix = collect_catalog_flatpak_matrix(cat)?;
    for ((pool_id, arch), entry) in flatpak_matrix {
        if entry.flatpak_ids.is_empty() {
            continue;
        }
        let label = format!("{pool_id}:{arch}");
        let Some(fh_pool) = cat.mirror_pools.get(&pool_id) else {
            println!(
                "  {:<18} {:<10} {:<10} {:<12} {:<10} missing Flathub mirror pool",
                label,
                "FAIL",
                entry.flatpak_ids.len(),
                0,
                0
            );
            failures.push(format!(
                "Flathub OSTree live check `{label}`: missing mirror pool `{pool_id}`"
            ));
            continue;
        };
        let Some(official) = fh_pool.official() else {
            println!(
                "  {:<18} {:<10} {:<10} {:<12} {:<10} missing official mirror",
                label,
                "FAIL",
                entry.flatpak_ids.len(),
                0,
                0
            );
            failures.push(format!(
                "Flathub OSTree live check `{label}`: mirror pool `{pool_id}` has no official endpoint"
            ));
            continue;
        };
        let app_ids: Vec<String> = entry.flatpak_ids.into_iter().collect();
        match verify_flatpak_ostree_refs_live(
            &client,
            &FlatpakLiveVerifyRequest {
                repo_base_url: &official.base_url,
                arch: &arch,
                app_ids: &app_ids,
                include_mangohud: entry.include_mangohud,
                max_concurrency: 8,
            },
        )
        .await
        {
            Ok(report) => {
                println!(
                    "  {:<18} {:<10} {:<10} {:<12} {:<10} {} ({} summary refs)",
                    label,
                    "OK",
                    app_ids.len(),
                    report.resolved_refs.len(),
                    report.online_only_apps.len(),
                    official.base_url,
                    report.total_summary_refs
                );
            }
            Err(err) => {
                println!(
                    "  {:<18} {:<10} {:<10} {:<12} {:<10} {err}",
                    label,
                    "FAIL",
                    app_ids.len(),
                    0,
                    0
                );
                failures.push(format!("Flathub OSTree resolution `{label}`: {err}"));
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

fn is_transient_probe_error(err: &str) -> bool {
    if err.contains("unexpected HTML") {
        return false;
    }
    let lower = err.to_ascii_lowercase();
    lower.contains("http 429")
        || lower.contains("http 500")
        || lower.contains("http 502")
        || lower.contains("http 503")
        || lower.contains("http 504")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("connection")
        || lower.contains("reset")
        || lower.contains("error sending request")
}

async fn probe_direct_installer_url(client: &reqwest::Client, url: &str) -> Result<u16, String> {
    let mut last_err = String::new();
    for attempt in 0..=2usize {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(attempt as u64)).await;
        }
        match probe_direct_installer_url_once(client, url).await {
            Ok(code) => return Ok(code),
            Err(err) => {
                let retryable = is_transient_probe_error(&err);
                last_err = err;
                if !retryable {
                    return Err(last_err);
                }
            }
        }
    }
    Err(last_err)
}

async fn probe_direct_installer_url_once(
    client: &reqwest::Client,
    url: &str,
) -> Result<u16, String> {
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
            Err(_) => return Err("plain GET body read timed out after 12s".into()),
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

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_catalog::bundled_catalog;

    #[test]
    fn collect_catalog_flatpak_matrix_deduplicates_arch_and_covers_all_atomic_ime_addons() {
        let cat = bundled_catalog();
        let matrix = collect_catalog_flatpak_matrix(&cat).unwrap();
        assert!(
            matrix.contains_key(&("flathub".to_string(), "x86_64".to_string())),
            "expected normalized x86_64 matrix entry"
        );
        assert!(
            !matrix.keys().any(|(_, arch)| arch == "amd64"),
            "Ubuntu amd64 must normalize to x86_64 so Flathub summary is fetched once"
        );
        assert_eq!(
            matrix.len(),
            1,
            "all current distros share one official flathub:x86_64 matrix"
        );
        let entry = &matrix[&("flathub".to_string(), "x86_64".to_string())];
        assert!(entry.include_mangohud);
        for required_ime in [
            "org.fcitx.Fcitx5",
            "org.fcitx.Fcitx5.Addon.ChineseAddons",
            "org.fcitx.Fcitx5.Addon.Mozc",
            "org.fcitx.Fcitx5.Addon.Hangul",
        ] {
            assert!(
                entry.flatpak_ids.contains(required_ime),
                "missing Atomic IME Flatpak `{required_ime}` from live check matrix"
            );
        }
        for curated in [
            "com.google.Chrome",
            "com.tencent.WeChat",
            "com.visualstudio.code",
            "org.videolan.VLC",
        ] {
            assert!(
                entry.flatpak_ids.contains(curated),
                "missing curated Flatpak `{curated}` from live check matrix"
            );
        }
    }

    #[test]
    fn transient_probe_error_classifier_retries_5xx_and_429_but_not_html_or_404() {
        assert!(is_transient_probe_error("Range GET HTTP 503"));
        assert!(is_transient_probe_error("HEAD HTTP 429"));
        assert!(is_transient_probe_error(
            "Range body read timed out after 12s"
        ));
        assert!(!is_transient_probe_error(
            "unexpected HTML response (Content-Type: \"text/html\")"
        ));
        assert!(!is_transient_probe_error(
            "Range GET HTTP 404; HEAD HTTP 404; GET HTTP 404"
        ));
    }
}
