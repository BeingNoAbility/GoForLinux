//! Pure-Rust mapping, hardware classification, and disk geometry helpers shared across Windows,
//! Linux, and macOS.

pub mod geometry;
pub mod preflight_rules;
pub mod win_tables;

pub use geometry::*;
pub use preflight_rules::*;
pub use win_tables::*;

#[cfg(test)]
mod tests {
    use gfl_schema::{RegionProfile, WifiSecurity};

    use super::*;
    use crate::{
        AdvisoryCode, AdvisorySeverity, DetectedGpu, DetectedWifiAdapter, FirmwareMode, GpuVendor,
        WifiSupportLevel,
    };

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn locale_mapping_global_and_cjk() {
        assert_eq!(
            windows_locale_to_posix("en-US"),
            ("en_US.UTF-8".into(), RegionProfile::Global)
        );
        assert_eq!(
            windows_locale_to_posix("de-DE"),
            ("de_DE.UTF-8".into(), RegionProfile::Global)
        );
        assert_eq!(
            windows_locale_to_posix("zh-CN"),
            ("zh_CN.UTF-8".into(), RegionProfile::Cn)
        );
        assert_eq!(
            windows_locale_to_posix("zh-Hans-CN"),
            ("zh_CN.UTF-8".into(), RegionProfile::Cn)
        );
        assert_eq!(
            windows_locale_to_posix("ja-JP"),
            ("ja_JP.UTF-8".into(), RegionProfile::Jp)
        );
        assert_eq!(
            windows_locale_to_posix("ko-KR"),
            ("ko_KR.UTF-8".into(), RegionProfile::Kr)
        );
    }

    #[test]
    fn timezone_and_klid_mapping() {
        assert_eq!(
            windows_tz_to_iana("Pacific Standard Time"),
            "America/Los_Angeles"
        );
        assert_eq!(windows_tz_to_iana("China Standard Time"), "Asia/Shanghai");
        assert_eq!(windows_tz_to_iana("Tokyo Standard Time"), "Asia/Tokyo");
        assert_eq!(windows_tz_to_iana("Unknown Mars Time"), "UTC");

        assert_eq!(klid_to_xkb("00000409"), ("us", None));
        assert_eq!(klid_to_xkb("00020409"), ("us", Some("intl")));
        assert_eq!(klid_to_xkb("0001041F"), ("tr", Some("f")));
        assert_eq!(klid_to_xkb("00000411"), ("jp", None));
    }

    #[test]
    fn wlan_xml_parses_wpa2_wpa3_hex_ssid_open_and_rejects_enterprise_or_encrypted() {
        let wpa2 = r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>Home &amp; Office</name>
  <SSIDConfig>
    <SSID><name>Home &amp; &quot;5G&quot;</name></SSID>
    <nonBroadcast>true</nonBroadcast>
  </SSIDConfig>
  <MSM><security>
    <authEncryption><authentication>WPA2PSK</authentication></authEncryption>
    <sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>p&lt;ss&amp;word&#33;</keyMaterial></sharedKey>
  </security></MSM>
</WLANProfile>"#;
        let cfg = parse_wlan_profile_xml(wpa2).expect("valid WPA2 profile");
        assert_eq!(cfg.ssid, "Home & \"5G\"");
        assert_eq!(cfg.psk.as_deref(), Some("p<ss&word!"));
        assert_eq!(cfg.security, Some(WifiSecurity::WpaPsk));
        assert!(cfg.hidden);

        let wpa3_hex = r#"<WLANProfile><SSIDConfig><SSID><hex>4D795F3647487A</hex></SSID></SSIDConfig>
<MSM><security><authEncryption><authentication>WPA3SAE</authentication></authEncryption>
<sharedKey><protected>false</protected><keyMaterial>sae-passphrase</keyMaterial></sharedKey></security></MSM></WLANProfile>"#;
        let cfg3 = parse_wlan_profile_xml(wpa3_hex).expect("valid WPA3-SAE hex profile");
        assert_eq!(cfg3.ssid, "My_6GHz");
        assert_eq!(cfg3.security, Some(WifiSecurity::Wpa3Sae));

        let encrypted = wpa2.replace(
            "<protected>false</protected>",
            "<protected>true</protected>",
        );
        assert!(is_wlan_profile_key_protected(&encrypted));
        assert!(parse_wlan_profile_xml(&encrypted).is_none());

        let eduroam = r#"<WLANProfile><SSIDConfig><SSID><name>eduroam</name></SSID></SSIDConfig>
<MSM><security><authEncryption><authentication>WPA2</authentication><useOneX>true</useOneX></authEncryption></security></MSM></WLANProfile>"#;
        assert_eq!(
            classify_wlan_profile_xml(eduroam),
            WlanXmlClassification::EnterpriseUnsupported {
                ssid: "eduroam".into(),
                auth: "WPA2-Enterprise (802.1X)".into(),
            }
        );
    }

    #[test]
    fn volume_label_sanitization_and_alignment_clamping() {
        assert_eq!(sanitize_volume_label("我的U盘"), "GOFORLINUX");
        assert_eq!(
            sanitize_volume_label_or("我的U盘", "USB_DRIVE"),
            "USB_DRIVE"
        );
        assert_eq!(sanitize_volume_label_or("my usb!", "USB_DRIVE"), "MYUSB");

        assert_eq!(clamp_sector_alignment(0), 4096);
        assert_eq!(clamp_sector_alignment(512), 4096);
        assert_eq!(clamp_sector_alignment(6000), 8192);
        assert_eq!(clamp_sector_alignment(1024 * 1024 + 1), 4096);
        assert_eq!(clamp_sector_alignment(u32::MAX as usize), 4096);
    }

    #[test]
    fn logical_sector_guard_fails_closed_on_zero_and_4kn() {
        assert!(ensure_512b_logical_sector("/dev/sdb", 512).is_ok());
        let zero_err = ensure_512b_logical_sector("PhysicalDrive2", 0).unwrap_err();
        assert!(
            zero_err.to_string().contains("reported 0"),
            "0 logical sector size must fail closed, got: {zero_err}"
        );
        let err = ensure_512b_logical_sector("/dev/sdc", 4096).unwrap_err();
        assert!(
            err.to_string()
                .contains("4096-byte native logical sectors (4Kn)"),
            "{err}"
        );
    }

    #[test]
    fn classifies_gpus_wifi_oem_hotkeys_and_preflight_advisories() {
        let nv = classify_gpu_device(
            "NVIDIA GeForce RTX 4070 Laptop GPU",
            r"PCI\VEN_10DE&DEV_2860&SUBSYS_123410DE",
        )
        .expect("NVIDIA GPU");
        assert_eq!(nv.vendor, GpuVendor::Nvidia);
        assert!(
            classify_gpu_device("Microsoft Basic Display Adapter", r"PCI\VEN_1414&DEV_008C")
                .is_none()
        );

        let mt7902 = classify_wifi_device(
            "MediaTek Wi-Fi 6E MT7902 Wireless LAN Card",
            r"PCI\VEN_14C3&DEV_7902",
        )
        .expect("MT7902");
        assert_eq!(mt7902.support, WifiSupportLevel::UnsupportedNoDriver);
        assert!(
            classify_wifi_device(
                "Realtek PCIe GbE Family Controller",
                r"PCI\VEN_10EC&DEV_8168"
            )
            .is_none()
        );

        assert_eq!(
            infer_oem_boot_hotkey("LENOVO", Some("21HM002GUS ThinkPad X1 Carbon Gen 11")),
            Some(("ThinkPad", "F12 (BIOS Setup: F1 / Enter)"))
        );
        assert_eq!(
            infer_oem_boot_hotkey("LENOVO", Some("82Y7 Legion Slim 5")),
            Some(("Lenovo", "F12 / Novo (BIOS Setup: F2 / Fn+F2)"))
        );

        let gib = 1024 * 1024 * 1024u64;
        let free = compute_largest_unallocated_extent(
            MIB,
            512 * gib,
            &[(MIB, 260 * MIB), (261 * MIB, 430 * gib - 261 * MIB)],
        );
        assert_eq!(free, 82 * gib);

        let all = evaluate_preflight_advisories(
            FirmwareMode::LegacyBios,
            Some(true),
            &[DetectedGpu {
                name: "NVIDIA GeForce RTX 4060".into(),
                vendor: GpuVendor::Nvidia,
                pnp_id: Some(r"PCI\VEN_10DE&DEV_2882".into()),
            }],
            true,
            Some(true),
            Some(true),
            &[DetectedWifiAdapter {
                name: "MediaTek Wi-Fi 6E MT7902 Wireless LAN Card".into(),
                pnp_id: Some(r"PCI\VEN_14C3&DEV_7902".into()),
                support: WifiSupportLevel::UnsupportedNoDriver,
            }],
        );
        assert_eq!(all.len(), 6);
        assert!(
            all.iter()
                .any(|a| a.code == AdvisoryCode::LegacyBiosDetected
                    && a.severity == AdvisorySeverity::Blocker)
        );

        // Dynamic dual-boot space formula & ESP 30/40 MiB threshold gates:
        assert_eq!(required_dualboot_free_bytes(0), 30 * gib);
        assert_eq!(required_dualboot_free_bytes(2 * gib), 30 * gib);
        assert_eq!(required_dualboot_free_bytes(5 * gib), 36 * gib);

        let esp_blocker = evaluate_preflight_advisories_from_signals(&PreflightSignals {
            firmware: FirmwareMode::Uefi,
            secure_boot: Some(true),
            gpus: &[],
            intel_rst_vmd_active: false,
            fast_startup_enabled: Some(false),
            bitlocker_active: Some(false),
            wifi_adapters: &[],
            max_internal_unallocated_bytes: Some(100 * gib),
            esp_free_bytes: Some(25 * MIB),
            total_ram_bytes: Some(16 * gib),
            is_apple_silicon_mac: false,
            vault_bytes: 0,
        });
        assert!(
            esp_blocker
                .iter()
                .any(|a| a.code == AdvisoryCode::LowEspFreeSpace
                    && a.severity == AdvisorySeverity::Blocker)
        );
        let esp_warn = evaluate_preflight_advisories_from_signals(&PreflightSignals {
            firmware: FirmwareMode::Uefi,
            secure_boot: Some(true),
            gpus: &[],
            intel_rst_vmd_active: false,
            fast_startup_enabled: Some(false),
            bitlocker_active: Some(false),
            wifi_adapters: &[],
            max_internal_unallocated_bytes: Some(100 * gib),
            esp_free_bytes: Some(35 * MIB),
            total_ram_bytes: Some(16 * gib),
            is_apple_silicon_mac: false,
            vault_bytes: 0,
        });
        assert!(
            esp_warn
                .iter()
                .any(|a| a.code == AdvisoryCode::LowEspFreeSpace
                    && a.severity == AdvisorySeverity::Warning)
        );
    }
}
