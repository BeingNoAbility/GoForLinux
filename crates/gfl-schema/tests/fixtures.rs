//! Round-trip and validation tests against the shared fixtures and the bundled catalog.

use std::path::PathBuf;

use gfl_schema::*;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_intent(name: &str) -> UserIntent {
    let p = repo_root().join("tests/fixtures").join(name);
    let s = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    serde_json::from_str(&s).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn load_catalog() -> RemoteCatalog {
    let s = std::fs::read_to_string(repo_root().join("catalog/catalog.v1.json")).unwrap();
    serde_json::from_str(&s).expect("catalog parses")
}

const FIXTURES: &[&str] = &[
    "ubuntu-global.json",
    "ubuntu-cn-wipe.json",
    "fedora-global.json",
    "fedora-cn-wipe.json",
];

#[test]
fn fixtures_parse_validate_and_roundtrip() {
    for f in FIXTURES {
        let intent = load_intent(f);
        intent.validate().unwrap_or_else(|e| panic!("{f}: {e:?}"));
        let json = serde_json::to_string(&intent).unwrap();
        let back: UserIntent = serde_json::from_str(&json).unwrap();
        assert_eq!(intent, back, "{f} must round-trip");
    }
}

#[test]
fn catalog_is_consistent() {
    let cat = load_catalog();
    assert_eq!(cat.schema_version, SCHEMA_VERSION);
    cat.validate().expect("catalog references are consistent");
    for d in &cat.distros {
        if let Some(sha) = d.iso.sha256.as_deref() {
            assert_eq!(sha.len(), 64);
            assert!(sha.chars().all(|c| c.is_ascii_hexdigit()));
        } else {
            // Rolling Fedora Atomic images (Bazzite) resolve live SHA-256 from official HTTPS CHECKSUM.
            assert_eq!(
                d.adapter, "fedora-atomic-v1",
                "{}: non-atomic distro must pin sha256",
                d.id
            );
        }
        assert!(d.iso.checksum_url.starts_with("https://"));
        for pid in [&d.pools.iso, &d.pools.pkg, &d.pools.flathub] {
            let pool = cat.pool(d, pid).unwrap();
            assert_eq!(
                pool.mirrors.iter().filter(|m| m.official).count(),
                1,
                "{pid} needs exactly one official mirror"
            );
            for m in &pool.mirrors {
                assert!(
                    !m.base_url.ends_with('/'),
                    "{} must not end with /",
                    m.base_url
                );
            }
        }
    }
}

#[test]
fn unknown_fields_are_rejected() {
    let mut v: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("tests/fixtures/ubuntu-global.json")).unwrap(),
    )
    .unwrap();
    v["identity"]["password"] = serde_json::Value::String("plaintext".into());
    assert!(
        serde_json::from_value::<UserIntent>(v).is_err(),
        "plain `password` field must be rejected"
    );
}

#[test]
fn software_resolution_moves_flatpak_installers_and_dedups() {
    let cat = load_catalog();

    let ubuntu = load_intent("ubuntu-global.json");
    let r = cat.resolve_software(&ubuntu, DistroFamily::Ubuntu).unwrap();
    assert!(r.gaming_ready);
    let native: Vec<_> = r.native.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(native, ["steam", "chrome", "vscode"]);
    assert!(
        r.flatpak_ids
            .contains(&"com.discordapp.Discord".to_string())
    );
    assert!(r.flatpak_ids.contains(&"org.videolan.VLC".to_string()));

    let fedora = load_intent("fedora-global.json");
    let r = cat.resolve_software(&fedora, DistroFamily::Fedora).unwrap();
    assert!(r.needs_rpmfusion, "steam on Fedora needs RPM Fusion");
    let mut sorted = r.flatpak_ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        r.flatpak_ids.len(),
        "flatpaks are de-duplicated"
    );
}

#[test]
fn region_filters() {
    let cat = load_catalog();
    let global: Vec<_> = cat
        .presets_for_region(RegionProfile::Global)
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert!(
        !global.contains(&"cn_daily".to_string()),
        "global users never see the China pack by default"
    );
    let cn: Vec<_> = cat
        .presets_for_region(RegionProfile::Cn)
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert!(cn.contains(&"cn_daily".to_string()));
    assert!(
        cat.apps_for_region(RegionProfile::Global)
            .iter()
            .all(|a| a.id != "wechat")
    );
}

#[test]
fn validation_reports_all_errors() {
    let mut intent = load_intent("ubuntu-global.json");
    intent.identity.username = "root".into();
    intent.identity.password_sha512 = "hunter2".into();
    intent.localization.locale = "english".into();
    intent.software.flatpak_ids.push("bad id".into());
    let errs = intent.validate().unwrap_err();
    assert!(errs.len() >= 4, "{errs:?}");
}

#[test]
fn wipe_with_autologin_is_rejected() {
    let mut intent = load_intent("ubuntu-cn-wipe.json");
    intent.identity.auto_login = true;
    assert!(intent.validate().is_err());
}

#[test]
fn redaction_masks_secrets() {
    let intent = load_intent("ubuntu-cn-wipe.json");
    let red = intent.redacted();
    let json = serde_json::to_string(&red).unwrap();
    assert!(!json.contains("12345678abc"));
    assert!(!json.contains("rOSFkZBTX7k4"));
    assert!(json.contains("<redacted>"));
}

#[test]
fn default_order_puts_official_last() {
    let cat = load_catalog();
    let pool = &cat.mirror_pools["ubuntu-archive"];
    let order = pool.default_order(&["cn".to_string()]);
    assert_eq!(order.last().unwrap(), "https://archive.ubuntu.com/ubuntu");
    assert!(order[0].contains("tsinghua") || order[0].contains("ustc"));
}
