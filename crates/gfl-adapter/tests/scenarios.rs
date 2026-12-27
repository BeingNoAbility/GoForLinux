//! End-to-end adapter contract tests for Ubuntu 26.04 LTS Clean Flatpak Edition.

use gfl_adapter::context::GFL_AGENT_BIN;
use gfl_adapter::grub::render_gpt3_grub_cfg;
use gfl_adapter::{
    PayloadGenOptions, generate_payload, generate_payload_with_options,
    generate_payload_with_passphrase,
};
use gfl_catalog::bundled_catalog;
use gfl_schema::{BootEntryKind, TargetPlanMeta, UserIntent};

fn load_fixture(name: &str) -> UserIntent {
    let raw = match name {
        "ubuntu-global" => include_str!("../../../tests/fixtures/ubuntu-global.json"),
        "ubuntu-cn-wipe" => include_str!("../../../tests/fixtures/ubuntu-cn-wipe.json"),
        other => panic!("unknown fixture {other}"),
    };
    serde_json::from_str(raw).expect("valid fixture")
}

#[test]
fn ubuntu_global_safe_mode_fails_closed_without_passphrase_and_seals_with_passphrase() {
    let cat = bundled_catalog();
    let intent = load_fixture("ubuntu-global");

    // 1. Fail-closed: fixtures with Wi-Fi PSK MUST NOT silently fall back to plaintext on USB.
    let err = generate_payload(&intent, &cat).unwrap_err();
    assert!(err.to_string().contains("passphrase"), "{err}");

    // 2. With passphrase, payload seals Wi-Fi into `secrets.age` and emits `0644 plan-meta.json`.
    let p = generate_payload_with_passphrase(&intent, &cat, Some("UserLoginPass!42")).unwrap();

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
    assert!(!ud.contains("/tmp/gfl-agent"));
    assert!(ud.contains("/run/gfl-agent-bin"));

    // Verify staged manifest includes static musl gfl-agent ELF64 + 0644 plan-meta + 0600 secrets.age.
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

    assert!(
        !entries
            .iter()
            .any(|e| e["dest"] == "/usr/local/lib/goforlinux/plan-secrets.json"),
        "plaintext plan-secrets.json must never be staged"
    );
    let age_entry = entries
        .iter()
        .find(|e| e["dest"] == gfl_adapter::SECRETS_AGE_PATH)
        .unwrap();
    assert_eq!(age_entry["mode"], 0o600);
    let age_bytes = &p
        .overlay(&format!(
            "gfl/payload/{}",
            age_entry["staged"].as_str().unwrap()
        ))
        .unwrap()
        .contents;
    let unsealed = gfl_schema::unseal_secrets(age_bytes, "UserLoginPass!42").unwrap();
    assert!(unsealed.wifi.is_some());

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
    let p = generate_payload_with_passphrase(&intent, &cat, Some("CnWipePass!2026")).unwrap();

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
fn authenticated_and_loopback_proxies_never_leak_into_user_data_or_secrets() {
    let cat = bundled_catalog();
    let mut intent = load_fixture("ubuntu-cn-wipe");
    intent.network.proxy.apply_to_target = true;
    intent.network.proxy.http_url = Some("http://alice:TopSecret99@192.168.1.2:7890".into());
    intent.network.proxy.https_url = Some("http://alice:TopSecret99@192.168.1.2:7890".into());

    let p = generate_payload_with_passphrase(&intent, &cat, Some("ProxySealPass!42")).unwrap();
    let ud = p.overlay("user-data").unwrap().as_str().unwrap();
    assert!(!ud.contains("TopSecret99"));
    assert!(!ud.contains("proxy:"));

    // Loopback host proxy with apply_to_target=true must be rejected fail-closed by intent validation!
    intent.network.proxy.http_url = Some("http://127.0.0.1:7890".into());
    intent.network.proxy.https_url = Some("http://127.0.0.1:7890".into());
    let err =
        generate_payload_with_passphrase(&intent, &cat, Some("ProxySealPass!42")).unwrap_err();
    assert!(err.to_string().contains("loopback"), "{err}");

    // Even with apply_to_target=false, loopback proxy must never leak into user-data or secrets.age.
    intent.network.proxy.apply_to_target = false;
    intent.network.wifi = None;
    let p2 = generate_payload(&intent, &cat).unwrap();
    let ud2 = p2.overlay("user-data").unwrap().as_str().unwrap();
    assert!(!ud2.contains("127.0.0.1:7890"));
    let manifest_raw = p2
        .overlay("gfl/payload/manifest.json")
        .unwrap()
        .as_str()
        .unwrap();
    let entries: Vec<serde_json::Value> = serde_json::from_str(manifest_raw).unwrap();
    assert!(
        !entries
            .iter()
            .any(|e| e["dest"] == "/usr/local/lib/goforlinux/plan-secrets.json")
    );
    assert!(
        !entries
            .iter()
            .any(|e| e["dest"] == gfl_adapter::SECRETS_AGE_PATH)
    );
}

#[test]
fn sealed_secrets_omits_plaintext_credentials_and_pins_vault_sha256() {
    let cat = bundled_catalog();
    let mut intent = load_fixture("ubuntu-global");
    intent.network.wifi = Some(gfl_schema::WifiConfig {
        ssid: "Office5G".into(),
        psk: Some("UltraSecretPsk!987".into()),
        security: Some(gfl_schema::WifiSecurity::Wpa3Sae),
        hidden: false,
        inherited_from_windows: true,
    });
    intent.network.proxy.mode = gfl_schema::ProxyMode::Manual;
    intent.network.proxy.apply_to_target = true;
    intent.network.proxy.http_url = Some("http://proxyuser:ProxyPass456@10.0.0.5:8080".into());

    let mut vault_pins = std::collections::BTreeMap::new();
    vault_pins.insert("apt-local.sqfs".to_string(), "a".repeat(64));
    let p = generate_payload_with_options(
        &intent,
        &cat,
        &PayloadGenOptions {
            secrets_passphrase: Some("UserLoginPass!42"),
            vault_sha256: vault_pins.clone(),
            l2g_seed_override: None,
        },
    )
    .unwrap();

    // 1. Zero plaintext credentials anywhere in overlay files!
    for f in &p.overlay_files {
        assert!(
            !f.contents
                .windows(b"UltraSecretPsk!987".len())
                .any(|w| w == b"UltraSecretPsk!987"),
            "plaintext Wi-Fi PSK leaked into {}",
            f.path
        );
        assert!(
            !f.contents
                .windows(b"ProxyPass456".len())
                .any(|w| w == b"ProxyPass456"),
            "plaintext proxy password leaked into {}",
            f.path
        );
    }

    // 2. Verify manifest contains secrets.age + PAM unlock + vault_sha256 pins,
    //    NOT plan-secrets.json, wifi keyfile, or nonexistent /etc/fwupd/fwupd.conf.d drop-in.
    let manifest_raw = p
        .overlay("gfl/payload/manifest.json")
        .unwrap()
        .as_str()
        .unwrap();
    let entries: Vec<serde_json::Value> = serde_json::from_str(manifest_raw).unwrap();
    assert!(
        !entries
            .iter()
            .any(|e| e["dest"] == "/usr/local/lib/goforlinux/plan-secrets.json")
    );
    assert!(
        !entries
            .iter()
            .any(|e| e["dest"] == gfl_schema::NM_CONNECTION_PATH)
    );
    assert!(!entries.iter().any(|e| {
        e["dest"]
            .as_str()
            .is_some_and(|d| d.contains("fwupd.conf.d"))
    }));
    assert!(
        entries
            .iter()
            .any(|e| e["dest"] == gfl_adapter::PAM_UNLOCK_CONFIG_PATH)
    );
    let meta_entry = entries
        .iter()
        .find(|e| e["dest"] == gfl_adapter::context::PLAN_META_PATH)
        .unwrap();
    let meta: TargetPlanMeta = serde_json::from_slice(
        &p.overlay(&format!(
            "gfl/payload/{}",
            meta_entry["staged"].as_str().unwrap()
        ))
        .unwrap()
        .contents,
    )
    .unwrap();
    assert_eq!(meta.vault_sha256, vault_pins);

    let age_entry = entries
        .iter()
        .find(|e| e["dest"] == gfl_adapter::SECRETS_AGE_PATH)
        .unwrap();
    assert_eq!(age_entry["mode"].as_u64(), Some(0o600));
    let sealed_bytes = &p
        .overlay(&format!(
            "gfl/payload/{}",
            age_entry["staged"].as_str().unwrap()
        ))
        .unwrap()
        .contents;
    let unsealed = gfl_schema::unseal_secrets(sealed_bytes, "UserLoginPass!42").unwrap();
    assert_eq!(
        unsealed.wifi.as_ref().unwrap().psk.as_deref(),
        Some("UltraSecretPsk!987")
    );

    // 3. Verify late-commands stage GFL_VAULT vaults and enable PAM unlock without `--force`.
    let ud = p.overlay("user-data").unwrap().as_str().unwrap();
    assert!(ud.contains("stage-vault --target /target/var/lib/gfl/staging"));
    assert!(ud.contains(
        "env DEBIAN_FRONTEND=noninteractive pam-auth-update --package --enable goforlinux-unlock"
    ));
    assert!(!ud.contains("pam-auth-update --enable goforlinux-unlock --force"));
}
