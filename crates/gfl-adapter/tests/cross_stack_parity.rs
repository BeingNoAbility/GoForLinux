//! Cross-Stack Rust <-> TypeScript Golden Equivalence Contract (`tests/fixtures/cross-stack-vectors.json`).
//!
//! Verified in lockstep by `cargo test -p gfl-adapter --test cross_stack_parity` and
//! `apps/desktop/web/tests/workbench.test.ts` so catalog enrichment, validation rules,
//! Ventoy profile slugs, distro-aware software resolution, and `#r=` / `goforlinux://` recipe
//! share codes cannot drift between the Rust core and the Online Recipe Workshop.

use std::path::PathBuf;

use gfl_adapter::context::compute_ventoy_profile_slug;
use gfl_catalog::bundled_catalog;
use gfl_schema::{
    AppInstaller, GflRecipe, IdentityConfig, LocalizationConfig, RegionProfile, SafetyMode,
    SoftwareSelection, TargetConfig, UserIntent, is_host_only_proxy_url,
    is_valid_dotfiles_repo_url, is_valid_github_mirror_url, is_valid_proxy_url,
    is_valid_ssh_public_key, is_valid_timezone, validate_hostname, validate_username,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct BoolVector {
    input: String,
    valid: bool,
}

#[derive(Debug, Deserialize)]
struct HostOnlyProxyVector {
    input: String,
    host_only: bool,
}

#[derive(Debug, Deserialize)]
struct ValidationVectors {
    usernames: Vec<BoolVector>,
    hostnames: Vec<BoolVector>,
    timezones: Vec<BoolVector>,
    ssh_keys: Vec<BoolVector>,
    proxy_urls: Vec<BoolVector>,
    host_only_proxy_urls: Vec<HostOnlyProxyVector>,
    dotfiles_urls: Vec<BoolVector>,
    github_mirror_urls: Vec<BoolVector>,
}

#[derive(Debug, Deserialize)]
struct VentoySlugVector {
    username: String,
    hostname: String,
    expected: String,
}

#[derive(Debug, Deserialize)]
struct SoftwareResolutionVector {
    distro_id: String,
    preset_ids: Vec<String>,
    curated_ids: Vec<String>,
    flatpak_ids: Vec<String>,
    expected_apt_pkgs: Vec<String>,
    expected_dnf_pkgs: Vec<String>,
    expected_direct_deb_ids: Vec<String>,
    expected_direct_rpm_ids: Vec<String>,
    expected_needs_rpmfusion: bool,
    expected_gaming_ready: bool,
    expected_flatpaks: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CrossStackVectors {
    schema_version: u32,
    expected_distro_ids: Vec<String>,
    expected_mirror_pools: Vec<String>,
    expected_curated_app_ids: Vec<String>,
    ventoy_slug_vectors: Vec<VentoySlugVector>,
    validation_vectors: ValidationVectors,
    software_resolution_vectors: Vec<SoftwareResolutionVector>,
    recipe_roundtrip: serde_json::Value,
    cross_region_recipe_roundtrip: serde_json::Value,
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn cross_stack_golden_equivalence_contract() {
    let raw = std::fs::read_to_string(repo_root().join("tests/fixtures/cross-stack-vectors.json"))
        .expect("read cross-stack-vectors.json");
    let vecs: CrossStackVectors =
        serde_json::from_str(&raw).expect("parse cross-stack-vectors.json");
    assert_eq!(vecs.schema_version, gfl_schema::SCHEMA_VERSION);

    // 1. Single-source-of-truth enriched catalog parity
    let cat = bundled_catalog();
    let distro_ids: Vec<String> = cat.distros.iter().map(|d| d.id.clone()).collect();
    assert_eq!(distro_ids, vecs.expected_distro_ids);

    let mut pool_ids: Vec<String> = cat.mirror_pools.keys().cloned().collect();
    pool_ids.sort();
    assert_eq!(pool_ids, vecs.expected_mirror_pools);

    let app_ids: Vec<String> = cat.curated_apps.iter().map(|a| a.id.clone()).collect();
    assert_eq!(app_ids, vecs.expected_curated_app_ids);

    for distro in &cat.distros {
        assert!(
            distro.togo.is_some(),
            "every enriched distro must carry ToGoImageSpec: {}",
            distro.id
        );
        for locale in ["en", "zh-CN", "ja-JP", "ko-KR"] {
            assert!(
                distro
                    .scene_badge_i18n
                    .get(locale)
                    .is_some_and(|s| !s.is_empty()),
                "missing {locale} scene_badge_i18n on {}",
                distro.id
            );
            assert!(
                distro
                    .summary_i18n
                    .get(locale)
                    .is_some_and(|s| !s.is_empty()),
                "missing {locale} summary_i18n on {}",
                distro.id
            );
        }
    }

    // 2. Validation vectors parity
    for v in &vecs.validation_vectors.usernames {
        assert_eq!(
            validate_username(&v.input).is_ok(),
            v.valid,
            "username vector mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.hostnames {
        assert_eq!(
            validate_hostname(&v.input).is_ok(),
            v.valid,
            "hostname vector mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.timezones {
        assert_eq!(
            is_valid_timezone(&v.input),
            v.valid,
            "timezone vector mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.ssh_keys {
        assert_eq!(
            is_valid_ssh_public_key(&v.input),
            v.valid,
            "ssh_key vector mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.proxy_urls {
        assert_eq!(
            is_valid_proxy_url(&v.input),
            v.valid,
            "proxy_url vector mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.host_only_proxy_urls {
        assert_eq!(
            is_host_only_proxy_url(&v.input),
            v.host_only,
            "host_only_proxy_url vector mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.dotfiles_urls {
        assert_eq!(
            is_valid_dotfiles_repo_url(&v.input),
            v.valid,
            "dotfiles_url vector mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.github_mirror_urls {
        assert_eq!(
            is_valid_github_mirror_url(&v.input),
            v.valid,
            "github_mirror_url vector mismatch: {}",
            v.input
        );
    }

    // 3. Ventoy profile slug parity
    for sv in &vecs.ventoy_slug_vectors {
        assert_eq!(
            compute_ventoy_profile_slug(&sv.username, &sv.hostname),
            sv.expected,
            "ventoy slug mismatch for ({}, {})",
            sv.username,
            sv.hostname
        );
    }

    // 4. Distro-aware software resolution parity across Ubuntu, Fedora & Bazzite
    for sw_vec in &vecs.software_resolution_vectors {
        let distro = cat.distro(&sw_vec.distro_id).unwrap();
        let intent = UserIntent {
            schema_version: gfl_schema::SCHEMA_VERSION,
            target: TargetConfig {
                distro_id: distro.id.clone(),
                safety_mode: SafetyMode::InteractiveStorage,
                include_live_entry: true,
            },
            identity: IdentityConfig {
                display_name: "Test".into(),
                username: "alex".into(),
                password_sha512: "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1".into(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
            },
            localization: LocalizationConfig {
                locale: "en_US.UTF-8".into(),
                timezone: "UTC".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: RegionProfile::Global,
            },
            network: Default::default(),
            mirrors: Default::default(),
            experience: Default::default(),
            software: SoftwareSelection {
                preset_ids: sw_vec.preset_ids.clone(),
                curated_ids: sw_vec.curated_ids.clone(),
                flatpak_ids: sw_vec.flatpak_ids.clone(),
            },
            output: Default::default(),
        };
        let resolved = cat.resolve_software_for_distro(&intent, distro).unwrap();

        let mut apt_pkgs = Vec::new();
        let mut dnf_pkgs = Vec::new();
        let mut direct_deb_ids = Vec::new();
        let mut direct_rpm_ids = Vec::new();
        for app in &resolved.native {
            match &app.installer {
                AppInstaller::Apt { packages } => apt_pkgs.extend(packages.iter().cloned()),
                AppInstaller::Dnf { packages, .. } => dnf_pkgs.extend(packages.iter().cloned()),
                AppInstaller::DirectDeb { .. } => direct_deb_ids.push(app.id.clone()),
                AppInstaller::DirectRpm { .. } => direct_rpm_ids.push(app.id.clone()),
                AppInstaller::Flatpak { .. } => {}
            }
        }
        assert_eq!(
            apt_pkgs, sw_vec.expected_apt_pkgs,
            "apt mismatch on {}",
            distro.id
        );
        assert_eq!(
            dnf_pkgs, sw_vec.expected_dnf_pkgs,
            "dnf mismatch on {}",
            distro.id
        );
        assert_eq!(
            direct_deb_ids, sw_vec.expected_direct_deb_ids,
            "direct_deb mismatch on {}",
            distro.id
        );
        assert_eq!(
            direct_rpm_ids, sw_vec.expected_direct_rpm_ids,
            "direct_rpm mismatch on {}",
            distro.id
        );
        assert_eq!(
            resolved.needs_rpmfusion, sw_vec.expected_needs_rpmfusion,
            "needs_rpmfusion mismatch on {}",
            distro.id
        );
        assert_eq!(
            resolved.gaming_ready, sw_vec.expected_gaming_ready,
            "gaming_ready mismatch on {}",
            distro.id
        );
        assert_eq!(
            resolved.flatpak_ids, sw_vec.expected_flatpaks,
            "flatpak_ids ordering/set mismatch on {}",
            distro.id
        );
    }

    // 5. GflRecipe `#r=` share code & `goforlinux://` deep-link parity
    let recipe_json_str = serde_json::to_string(&vecs.recipe_roundtrip).unwrap();
    let parsed_recipe =
        GflRecipe::parse_json_or_redacted_intent(&recipe_json_str, Some(&cat)).unwrap();
    let share = format!("#r={}", parsed_recipe.to_share_code().unwrap());
    let deep = parsed_recipe.to_deep_link().unwrap();
    assert_eq!(
        GflRecipe::from_share_code(&share, Some(&cat)).unwrap(),
        parsed_recipe
    );
    assert_eq!(
        GflRecipe::from_share_code(&deep, Some(&cat)).unwrap(),
        parsed_recipe
    );

    // 6. Cross-region recipe (`region_profile: "jp"` + `cn_daily` + `wechat`) is valid in both
    //    Rust & TS, and `apply_to_intent` preserves recipient's local `region_profile` & `locale`.
    let cross_json_str = serde_json::to_string(&vecs.cross_region_recipe_roundtrip).unwrap();
    let cross_recipe =
        GflRecipe::parse_json_or_redacted_intent(&cross_json_str, Some(&cat)).unwrap();
    let cross_share = format!("#r={}", cross_recipe.to_share_code().unwrap());
    assert_eq!(
        GflRecipe::from_share_code(&cross_share, Some(&cat)).unwrap(),
        cross_recipe
    );
    let mut recipient_intent = UserIntent {
        schema_version: gfl_schema::SCHEMA_VERSION,
        target: TargetConfig {
            distro_id: "fedora-kde-45".into(),
            safety_mode: SafetyMode::FullWipeUnattended,
            include_live_entry: false,
        },
        identity: IdentityConfig {
            display_name: "Test".into(),
            username: "alex".into(),
            password_sha512: "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1".into(),
            hostname: "alex-pc".into(),
            auto_login: false,
            ssh_authorized_keys: Vec::new(),
            enable_ssh_server: false,
        },
        localization: LocalizationConfig {
            locale: "zh_CN.UTF-8".into(),
            timezone: "Asia/Shanghai".into(),
            keyboard_layout: "us".into(),
            keyboard_variant: None,
            region_profile: RegionProfile::Cn,
        },
        network: Default::default(),
        mirrors: Default::default(),
        experience: Default::default(),
        software: Default::default(),
        output: Default::default(),
    };
    cross_recipe.apply_to_intent(&mut recipient_intent);
    assert_eq!(
        recipient_intent.target.distro_id,
        "ubuntu-26.04-lts-desktop"
    );
    assert_eq!(
        recipient_intent.localization.region_profile,
        RegionProfile::Cn
    );
    assert_eq!(recipient_intent.localization.locale, "zh_CN.UTF-8");
    assert_eq!(recipient_intent.software.preset_ids, vec!["cn_daily"]);
    assert_eq!(recipient_intent.software.curated_ids, vec!["wechat"]);
}
