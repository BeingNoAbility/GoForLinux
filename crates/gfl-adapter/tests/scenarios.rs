//! End-to-end adapter contract tests for Ubuntu 26.04 LTS Clean Flatpak Edition.

use gfl_adapter::context::GFL_AGENT_BIN;
use gfl_adapter::generate_payload;
use gfl_adapter::grub::render_gpt3_grub_cfg;
use gfl_catalog::bundled_catalog;
use gfl_schema::{BootEntryKind, TargetPlanMeta, TargetPlanSecrets, UserIntent};

fn load_fixture(name: &str) -> UserIntent {
    let raw = match name {
        "ubuntu-global" => include_str!("../../../tests/fixtures/ubuntu-global.json"),
        "ubuntu-cn-wipe" => include_str!("../../../tests/fixtures/ubuntu-cn-wipe.json"),
        other => panic!("unknown fixture {other}"),
    };
    serde_json::from_str(raw).expect("valid fixture")
}

#[test]
fn ubuntu_global_safe_mode_generates_cidata_payload_without_secrets_in_user_data() {
    let cat = bundled_catalog();
    let intent = load_fixture("ubuntu-global");
    let p = generate_payload(&intent, &cat).unwrap();

    assert_eq!(p.adapter_id, "ubuntu-subiquity-v1");
    assert_eq!(p.volume_label, "CIDATA");
    assert_eq!(p.boot_menu.entries.len(), 2);
    assert_eq!(p.boot_menu.entries[0].kind, BootEntryKind::SafeInstall);
    assert_eq!(p.boot_menu.entries[1].kind, BootEntryKind::TryLive);

    let ud = p.overlay("user-data").unwrap().as_str().unwrap();
    assert!(ud.starts_with("#cloud-config\n"));
    assert!(ud.contains("interactive-sections:"));
    assert!(ud.contains("- storage"));
    assert!(
        !ud.contains("pa$$"),
        "Wi-Fi PSK must NEVER appear inside Subiquity user-data:\n{ud}"
    );
    assert!(!ud.contains("early-commands"));

    // Verify staged manifest includes static musl gfl-agent ELF64 + 0644 plan-meta + 0600 plan-secrets.
    let manifest_raw = p
        .overlay("gfl/payload/manifest.json")
        .unwrap()
        .as_str()
        .unwrap();
    let entries: Vec<serde_json::Value> = serde_json::from_str(manifest_raw).unwrap();
    let meta_entry = entries
        .iter()
        .find(|e| e["dest"] == "/usr/local/lib/goforlinux/plan-meta.json")
        .unwrap();
    assert_eq!(meta_entry["mode"], 0o644);
    let meta_bytes = &p
        .overlay(&format!(
            "gfl/payload/{}",
            meta_entry["staged"].as_str().unwrap()
        ))
        .unwrap()
        .contents;
    let meta: TargetPlanMeta = serde_json::from_slice(meta_bytes).unwrap();
    assert!(meta.zero_snap_experience);
    assert!(meta.dualboot_safe);
    assert_eq!(meta.default_browser_desktop, "google-chrome.desktop");
    assert!(meta.flatpak_ids.contains(&"org.mozilla.firefox".into()));
    assert!(meta.vendor_apt_repos.iter().any(|r| r.id == "chrome"));
    assert!(meta.vendor_apt_repos.iter().any(|r| r.id == "vscode"));

    let sec_entry = entries
        .iter()
        .find(|e| e["dest"] == "/usr/local/lib/goforlinux/plan-secrets.json")
        .unwrap();
    assert_eq!(sec_entry["mode"], 0o600);
    let sec_bytes = &p
        .overlay(&format!(
            "gfl/payload/{}",
            sec_entry["staged"].as_str().unwrap()
        ))
        .unwrap()
        .contents;
    let sec: TargetPlanSecrets = serde_json::from_slice(sec_bytes).unwrap();
    assert!(sec.wifi.is_some());

    let agent_entry = entries
        .iter()
        .find(|e| e["dest"] == "/usr/local/bin/gfl-agent")
        .unwrap();
    let agent_bytes = &p
        .overlay(&format!(
            "gfl/payload/{}",
            agent_entry["staged"].as_str().unwrap()
        ))
        .unwrap()
        .contents;
    assert_eq!(agent_bytes.as_slice(), GFL_AGENT_BIN);
    assert!(agent_bytes.starts_with(b"\x7fELF"));

    // Verify GRUB config renders valid GPT 3-partition isoroot search.
    let grub = render_gpt3_grub_cfg(&p.boot_menu);
    assert!(grub.contains("search --no-floppy --set=isoroot --file /.disk/info"));
    assert!(grub.contains("gfl.mode=safe"));
    assert!(!grub.contains("gfl.mode=wipe"));
}

#[test]
fn ubuntu_cn_wipe_is_safe_by_default_and_gates_storage_guard_on_gfl_mode_wipe() {
    let cat = bundled_catalog();
    let mut intent = load_fixture("ubuntu-cn-wipe");
    intent.target.target_disk_serial = Some("S6B1NX0T123456".into());
    intent.network.proxy.apply_to_target = true;
    let p = generate_payload(&intent, &cat).unwrap();

    assert_eq!(p.boot_menu.entries.len(), 3);
    assert_eq!(p.boot_menu.entries[2].kind, BootEntryKind::FullWipe);

    let ud = p.overlay("user-data").unwrap().as_str().unwrap();
    // Safe-by-default invariant: user-data ALWAYS declares interactive-sections: [storage],
    // and early-commands ONLY invokes storage-guard when `gfl.mode=wipe` is selected in GRUB!
    assert!(ud.contains("interactive-sections:"));
    assert!(ud.contains("gfl.mode=wipe"));
    assert!(ud.contains("--expected-serial 'S6B1NX0T123456'"));
    assert!(ud.contains("proxy: http://192.168.1.2:7890"));
    assert!(
        !ud.contains("12345678abc"),
        "Wi-Fi PSK leaked into user-data!"
    );

    let grub = render_gpt3_grub_cfg(&p.boot_menu);
    assert!(grub.contains("gfl.mode=safe"));
    assert!(grub.contains("gfl.mode=wipe"));
}

#[test]
fn authenticated_and_loopback_proxies_never_leak_into_user_data_or_plan_secrets() {
    let cat = bundled_catalog();
    let mut intent = load_fixture("ubuntu-cn-wipe");
    intent.network.proxy.apply_to_target = true;
    intent.network.proxy.http_url = Some("http://alice:TopSecret99@192.168.1.2:7890".into());
    intent.network.proxy.https_url = Some("http://alice:TopSecret99@192.168.1.2:7890".into());

    let p = generate_payload(&intent, &cat).unwrap();
    let ud = p.overlay("user-data").unwrap().as_str().unwrap();
    assert!(!ud.contains("TopSecret99"));
    assert!(!ud.contains("proxy:"));

    // Loopback host proxy with apply_to_target=true must be rejected fail-closed by intent validation!
    intent.network.proxy.http_url = Some("http://127.0.0.1:7890".into());
    intent.network.proxy.https_url = Some("http://127.0.0.1:7890".into());
    let err = generate_payload(&intent, &cat).unwrap_err();
    assert!(err.to_string().contains("loopback"), "{err}");

    // Even with apply_to_target=false, loopback proxy must never leak into user-data or plan-secrets.
    intent.network.proxy.apply_to_target = false;
    let p2 = generate_payload(&intent, &cat).unwrap();
    let ud2 = p2.overlay("user-data").unwrap().as_str().unwrap();
    assert!(!ud2.contains("127.0.0.1:7890"));
    let manifest_raw = p2
        .overlay("gfl/payload/manifest.json")
        .unwrap()
        .as_str()
        .unwrap();
    let entries: Vec<serde_json::Value> = serde_json::from_str(manifest_raw).unwrap();
    let sec_entry = entries
        .iter()
        .find(|e| e["dest"] == "/usr/local/lib/goforlinux/plan-secrets.json")
        .unwrap();
    let sec: TargetPlanSecrets = serde_json::from_slice(
        &p2.overlay(&format!(
            "gfl/payload/{}",
            sec_entry["staged"].as_str().unwrap()
        ))
        .unwrap()
        .contents,
    )
    .unwrap();
    assert!(sec.proxy_http.is_none());
    assert!(sec.proxy_https.is_none());
}
