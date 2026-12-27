//! Cross-Stack Rust <-> TypeScript Golden Equivalence Contract (`tests/fixtures/cross-stack-vectors.json`).

use std::path::PathBuf;

use gfl_catalog::bundled_catalog;
use gfl_schema::{
    GflRecipe, IdentityConfig, LocalizationConfig, RegionProfile, SafetyMode, SoftwareSelection,
    TargetConfig, UserIntent, is_host_only_proxy_url, is_valid_git_email, is_valid_git_name,
    is_valid_no_proxy, is_valid_proxy_url, is_valid_ssh_public_key, is_valid_timezone,
    validate_hostname, validate_username,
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
    no_proxy_values: Vec<BoolVector>,
    #[serde(default)]
    git_names: Vec<BoolVector>,
    #[serde(default)]
    git_emails: Vec<BoolVector>,
}

#[derive(Debug, Deserialize)]
struct SoftwareResolutionVector {
    distro_id: String,
    preset_ids: Vec<String>,
    curated_ids: Vec<String>,
    flatpak_ids: Vec<String>,
    expected_apt_pkgs: Vec<String>,
    #[serde(default)]
    expected_online_apt_pkgs: Vec<String>,
    expected_vendor_apt_ids: Vec<String>,
    expected_online_guided_ids: Vec<String>,
    expected_gaming_ready: bool,
    expected_needs_ffmpeg_full: bool,
    expected_flatpaks: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CrossStackVectors {
    schema_version: u32,
    expected_distro_ids: Vec<String>,
    expected_mirror_pools: Vec<String>,
    expected_curated_app_ids: Vec<String>,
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

    // 1. Single-source-of-truth catalog parity
    let cat = bundled_catalog();
    let distro_ids: Vec<String> = cat.distros.iter().map(|d| d.id.clone()).collect();
    assert_eq!(distro_ids, vecs.expected_distro_ids);

    let mut pool_ids: Vec<String> = cat.mirror_pools.keys().cloned().collect();
    pool_ids.sort();
    assert_eq!(pool_ids, vecs.expected_mirror_pools);

    let app_ids: Vec<String> = cat.curated_apps.iter().map(|a| a.id.clone()).collect();
    assert_eq!(app_ids, vecs.expected_curated_app_ids);

    for distro in &cat.distros {
        for locale in ["en", "zh-CN"] {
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
            "username mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.hostnames {
        assert_eq!(
            validate_hostname(&v.input).is_ok(),
            v.valid,
            "hostname mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.timezones {
        assert_eq!(
            is_valid_timezone(&v.input),
            v.valid,
            "timezone mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.ssh_keys {
        assert_eq!(
            is_valid_ssh_public_key(&v.input),
            v.valid,
            "ssh_key mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.proxy_urls {
        assert_eq!(
            is_valid_proxy_url(&v.input),
            v.valid,
            "proxy_url mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.host_only_proxy_urls {
        assert_eq!(
            is_host_only_proxy_url(&v.input),
            v.host_only,
            "host_only_proxy_url mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.no_proxy_values {
        assert_eq!(
            is_valid_no_proxy(&v.input),
            v.valid,
            "no_proxy mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.git_names {
        assert_eq!(
            is_valid_git_name(&v.input),
            v.valid,
            "git_name mismatch: {}",
            v.input
        );
    }
    for v in &vecs.validation_vectors.git_emails {
        assert_eq!(
            is_valid_git_email(&v.input),
            v.valid,
            "git_email mismatch: {}",
            v.input
        );
    }

    // 3. Three-tier software resolution parity on Ubuntu 26.04 LTS
    for sw_vec in &vecs.software_resolution_vectors {
        let distro = cat.distro(&sw_vec.distro_id).unwrap();
        let intent = UserIntent {
            schema_version: gfl_schema::SCHEMA_VERSION,
            target: TargetConfig {
                distro_id: distro.id.clone(),
                safety_mode: SafetyMode::InteractiveStorage,
                include_live_entry: true,
                target_disk_serial: None,
            },
            identity: IdentityConfig {
                display_name: "Test".into(),
                username: "alex".into(),
                password_sha512: "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1".into(),
                hostname: "alex-pc".into(),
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

        let apt_pkgs = resolved.apt_packages.clone();
        let online_apt_pkgs = resolved.online_apt_packages.clone();
        let vendor_apt_ids: Vec<String> = resolved
            .vendor_apt_repos
            .iter()
            .map(|a| a.id.clone())
            .collect();
        let online_guided_ids: Vec<String> = resolved
            .online_guided
            .iter()
            .map(|a| a.id.clone())
            .collect();

        assert_eq!(apt_pkgs, sw_vec.expected_apt_pkgs);
        assert_eq!(online_apt_pkgs, sw_vec.expected_online_apt_pkgs);
        assert_eq!(vendor_apt_ids, sw_vec.expected_vendor_apt_ids);
        assert_eq!(online_guided_ids, sw_vec.expected_online_guided_ids);
        assert_eq!(resolved.gaming_ready, sw_vec.expected_gaming_ready);
        assert_eq!(
            resolved.needs_ffmpeg_full,
            sw_vec.expected_needs_ffmpeg_full
        );
        assert_eq!(resolved.flatpak_ids, sw_vec.expected_flatpaks);
    }

    // 4. GflRecipe `#r=` share code & `goforlinux://` deep-link parity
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

    // 5. Cross-region recipe preserves recipient's local `region_profile` & `locale`
    let cross_json_str = serde_json::to_string(&vecs.cross_region_recipe_roundtrip).unwrap();
    let cross_recipe =
        GflRecipe::parse_json_or_redacted_intent(&cross_json_str, Some(&cat)).unwrap();
    let mut recipient_intent = UserIntent {
        schema_version: gfl_schema::SCHEMA_VERSION,
        target: TargetConfig {
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            safety_mode: SafetyMode::FullWipeUnattended,
            include_live_entry: false,
            target_disk_serial: None,
        },
        identity: IdentityConfig {
            display_name: "Test".into(),
            username: "alex".into(),
            password_sha512: "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1".into(),
            hostname: "alex-pc".into(),
            auto_login: false,
            ssh_authorized_keys: Vec::new(),
            enable_ssh_server: false,
            git_name: None,
            git_email: None,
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
        recipient_intent.localization.region_profile,
        RegionProfile::Cn
    );
    assert_eq!(recipient_intent.localization.locale, "zh_CN.UTF-8");
    assert_eq!(recipient_intent.software.preset_ids, vec!["cn_daily"]);
    assert_eq!(recipient_intent.software.curated_ids, vec!["wechat"]);
}
