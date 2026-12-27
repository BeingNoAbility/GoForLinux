//! Signed catalog offline verification and live mirror/ISO/Flathub health checks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use gfl_catalog::{
    TRUSTED_CATALOG_PUBKEYS, check_not_expired, current_rfc3339_utc, verify_and_parse_any,
};
use gfl_download::{
    FlatpakLiveVerifyRequest, ostree_arch_for_distro, resolve_expected_sha256,
    verify_flatpak_ostree_refs_live,
};
use gfl_http::is_captive_html;
use gfl_mirror::{ProbeConfig, build_client, rank_pool};
use gfl_schema::{
    ExperienceConfig, IdentityConfig, ImePreset, LocalizationConfig, MirrorPool, RegionProfile,
    RemoteCatalog, SafetyMode, SoftwareSelection, TargetConfig, UserIntent,
};

use crate::EngineError;

const LIVE_PROBE_TIMEOUT: Duration = Duration::from_secs(12);

pub fn default_minisig_path(catalog_path: &Path) -> PathBuf {
    let mut os = catalog_path.as_os_str().to_os_string();
    os.push(".minisig");
    PathBuf::from(os)
}

/// Verify a catalog JSON file offline (Minisign signature + schema + anti-freeze expiry).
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
    let now_utc = current_rfc3339_utc();
    if let Some(sig_path) = effective_sig {
        let sig_text = std::fs::read_to_string(&sig_path)?;
        let key_refs: Vec<&str> = if custom_pubkeys.is_empty() {
            TRUSTED_CATALOG_PUBKEYS.to_vec()
        } else {
            custom_pubkeys.iter().map(String::as_str).collect()
        };
        let parsed = verify_and_parse_any(&json_bytes, &sig_text, &key_refs)?;
        check_not_expired(&parsed, &now_utc)?;
        Ok((parsed, Some(sig_path)))
    } else if allow_unsigned {
        let parsed: RemoteCatalog = serde_json::from_slice(&json_bytes)?;
        parsed.validate()?;
        check_not_expired(&parsed, &now_utc)?;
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

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct FlatpakArchMatrix {
    flatpak_ids: BTreeSet<String>,
    include_mangohud: bool,
}

fn collect_catalog_flatpak_matrix(
    cat: &RemoteCatalog,
) -> Result<BTreeMap<(String, String), FlatpakArchMatrix>, EngineError> {
    const REGIONS: [RegionProfile; 2] = [RegionProfile::Global, RegionProfile::Cn];
    let all_preset_ids: Vec<String> = cat.curated_presets.iter().map(|p| p.id.clone()).collect();
    let mut matrix: BTreeMap<(String, String), FlatpakArchMatrix> = BTreeMap::new();

    for distro in &cat.distros {
        let compat_curated_ids: Vec<String> = cat
            .curated_apps
            .iter()
            .filter(|app| app.installers.contains_key(&distro.family))
            .map(|app| app.id.clone())
            .collect();
        let arch = ostree_arch_for_distro(&distro.arch).to_string();
        let key = (distro.pools.flathub.clone(), arch);

        for region in REGIONS {
            for gaming_ready in [false, true] {
                let intent = UserIntent {
                    schema_version: gfl_schema::SCHEMA_VERSION,
                    target: TargetConfig {
                        distro_id: distro.id.clone(),
                        safety_mode: SafetyMode::InteractiveStorage,
                        include_live_entry: true,
                        target_disk_serial: None,
                    },
                    identity: IdentityConfig {
                        display_name: "Catalog Probe".into(),
                        username: "probe".into(),
                        password_sha512: "$6$salt$hash".into(),
                        hostname: "probe-pc".into(),
                        auto_login: false,
                        ssh_authorized_keys: Vec::new(),
                        enable_ssh_server: false,
                        git_name: None,
                        git_email: None,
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
                        ime_preset: ImePreset::None,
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
    Ok(matrix)
}

/// Probe every mirror pool, distro ISO endpoint, upstream SHA256SUMS, and Flathub OSTree matrix.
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
        if !report.results.iter().any(|r| r.official && r.reachable) {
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
            println!(
                "  {:<18} {:<10} {:<12} {:<10} pool check failed",
                pool_id,
                "FAIL",
                format!("{reachable_count}/{total_count}"),
                if official_ok { "OK" } else { "FAIL" }
            );
            failures.push(format!(
                "mirror pool `{pool_id}` official/mirror check failed"
            ));
        }
    }

    println!("\nLive Distro ISO & Checksum Endpoints:");
    for distro in &cat.distros {
        let iso_pool = cat.pool(distro, &distro.pools.iso)?;
        let all_tags = all_pool_tags(iso_pool);
        let report = rank_pool(
            &client,
            &distro.pools.iso,
            iso_pool,
            Some(&distro.iso.relative_path),
            &all_tags,
            &probe_cfg,
        )
        .await;
        if !report.results.iter().any(|r| r.official && r.reachable) {
            failures.push(format!(
                "distro `{}` ISO `{}` unreachable on official mirror",
                distro.id, distro.iso.relative_path
            ));
        }

        let mut probe_iso = distro.iso.clone();
        probe_iso.sha256 = None;
        match resolve_expected_sha256(&client, &probe_iso).await {
            Ok(resolved) => {
                if let Some(pinned) = distro.iso.sha256.as_deref()
                    && !resolved.eq_ignore_ascii_case(pinned)
                {
                    failures.push(format!(
                        "distro `{}` ISO checksum drift: catalog={pinned}, upstream={resolved}",
                        distro.id
                    ));
                } else {
                    println!(
                        "  {} ISO checksum OK ({}..)",
                        distro.id,
                        resolved.get(..12).unwrap_or(&resolved)
                    );
                }
            }
            Err(err) => failures.push(format!("distro `{}` ISO checksum failed: {err}", distro.id)),
        }
    }

    println!("\nLive Flathub OSTree Static-Delta Resolution:");
    let flatpak_matrix = collect_catalog_flatpak_matrix(cat)?;
    for ((pool_id, arch), entry) in flatpak_matrix {
        if entry.flatpak_ids.is_empty() {
            continue;
        }
        let Some(official) = cat.mirror_pools.get(&pool_id).and_then(|p| p.official()) else {
            failures.push(format!(
                "missing official endpoint in Flathub pool `{pool_id}`"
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
            Ok(report) => println!(
                "  {pool_id}:{arch} OK ({} requested -> {} resolved)",
                app_ids.len(),
                report.resolved_refs.len()
            ),
            Err(err) => failures.push(format!("Flathub OSTree `{pool_id}:{arch}`: {err}")),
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

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_catalog::bundled_catalog;

    #[test]
    fn collect_catalog_flatpak_matrix_includes_firefox_and_curated_flatpaks() {
        let cat = bundled_catalog();
        let matrix = collect_catalog_flatpak_matrix(&cat).unwrap();
        assert_eq!(matrix.len(), 1);
        let entry = &matrix[&("flathub".to_string(), "x86_64".to_string())];
        assert!(entry.include_mangohud);
        assert!(entry.flatpak_ids.contains("org.mozilla.firefox"));
        assert!(entry.flatpak_ids.contains("org.videolan.VLC"));
        assert!(entry.flatpak_ids.contains("net.lutris.Lutris"));
    }
}
