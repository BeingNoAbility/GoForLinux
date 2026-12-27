//! Round-trip and validation tests against shared Ubuntu 26.04 LTS fixtures and bundled catalog.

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

const FIXTURES: &[&str] = &["ubuntu-global.json", "ubuntu-cn-wipe.json"];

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
fn catalog_is_consistent_and_phase1_focused() {
    let cat = load_catalog();
    assert_eq!(cat.schema_version, SCHEMA_VERSION);
    assert!(
        cat.expires_at.is_some(),
        "catalog must carry anti-freeze expires_at"
    );
    cat.validate().expect("catalog references are consistent");
    assert_eq!(cat.distros.len(), 1);
    let d = &cat.distros[0];
    assert_eq!(d.id, "ubuntu-26.04-lts-desktop");
    assert!(d.iso.sha256.is_some());
    assert!(d.iso.checksum_sig_url.is_some());
    assert!(d.iso.gpg_fingerprint.is_some());
    assert!(d.efi_apt.is_some());
}

#[test]
fn unknown_fields_are_rejected() {
    let mut v: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("tests/fixtures/ubuntu-global.json")).unwrap(),
    )
    .unwrap();
    v["identity"]["password"] = serde_json::Value::String("plaintext".into());
    assert!(serde_json::from_value::<UserIntent>(v).is_err());
}

#[test]
fn software_resolution_splits_three_honest_tiers() {
    let cat = load_catalog();
    let ubuntu = load_intent("ubuntu-global.json");
    let r = cat.resolve_software(&ubuntu, DistroFamily::Ubuntu).unwrap();
    assert!(r.gaming_ready);
    assert!(!r.apt_packages.contains(&"steam-installer".to_string()));
    assert!(
        r.online_apt_packages
            .contains(&"steam-installer".to_string())
    );
    assert!(r.vendor_apt_repos.iter().any(|v| v.id == "chrome"));
    assert!(r.vendor_apt_repos.iter().any(|v| v.id == "vscode"));
    assert!(r.flatpak_ids.contains(&"org.mozilla.firefox".to_string()));
    assert!(r.flatpak_ids.contains(&"org.videolan.VLC".to_string()));
    assert!(r.needs_ffmpeg_full);
    assert!(r.online_guided.iter().any(|o| o.id == "discord"));

    let cn = load_intent("ubuntu-cn-wipe.json");
    let rc = cat.resolve_software(&cn, DistroFamily::Ubuntu).unwrap();
    assert!(rc.online_guided.iter().any(|o| o.id == "wechat"));
}

#[test]
fn region_filters_and_redaction() {
    let cat = load_catalog();
    assert!(
        !cat.presets_for_region(RegionProfile::Global)
            .iter()
            .any(|p| p.id == "cn_daily")
    );
    assert!(
        cat.presets_for_region(RegionProfile::Cn)
            .iter()
            .any(|p| p.id == "cn_daily")
    );

    let mut intent = load_intent("ubuntu-cn-wipe.json");
    let red = intent.redacted();
    let json = serde_json::to_string(&red).unwrap();
    assert!(!json.contains("12345678abc"));
    assert!(!json.contains("rOSFkZBTX7k4"));
    assert!(json.contains("<redacted>"));

    intent.identity.auto_login = true;
    assert!(intent.validate().is_err());
}
