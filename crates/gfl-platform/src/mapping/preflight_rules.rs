//! Hardware classification (GPU, Wi-Fi chipsets, OEM boot hotkeys) and pre-flight advisory rules.

use crate::mapping::geometry::{
    ESP_BLOCK_FREE_BYTES, ESP_WARN_FREE_BYTES, required_dualboot_free_bytes,
};
use crate::{
    AdvisoryCode, AdvisorySeverity, DetectedGpu, DetectedWifiAdapter, FirmwareMode, GpuVendor,
    PreflightAdvisory, WifiSupportLevel,
};

/// Minimum recommended host RAM (`4 GiB`) below which `AdvisoryCode::LowSystemRam` is emitted.
pub const MIN_RECOMMENDED_RAM_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Map a BIOS/DMI manufacturer and optional product/version string to a canonical PC brand and its
/// standard one-time UEFI Boot Menu + BIOS Setup hotkey hint.
pub fn infer_oem_boot_hotkey(
    manufacturer: &str,
    product: Option<&str>,
) -> Option<(&'static str, &'static str)> {
    let combined =
        format!("{} {}", manufacturer.trim(), product.unwrap_or("").trim()).to_ascii_uppercase();
    if combined.trim().is_empty() {
        return None;
    }
    if combined.contains("THINKPAD") {
        Some(("ThinkPad", "F12 (BIOS Setup: F1 / Enter)"))
    } else if combined.contains("LENOVO")
        || combined.contains("THINKBOOK")
        || combined.contains("LEGION")
        || combined.contains("IDEAPAD")
        || combined.contains("YOGA")
        || combined.contains("LOQ")
    {
        Some(("Lenovo", "F12 / Novo (BIOS Setup: F2 / Fn+F2)"))
    } else if combined.contains("DELL") || combined.contains("ALIENWARE") {
        Some(("Dell", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("HEWLETT-PACKARD")
        || combined.starts_with("HP ")
        || combined == "HP"
        || combined.contains("HP INC")
        || combined.contains("OMEN")
        || combined.contains("VICTUS")
    {
        Some(("HP", "F9 (or Esc -> F9, BIOS Setup: F10)"))
    } else if combined.contains("ASUS")
        || combined.contains("ROG ")
        || combined.contains("TUF GAMING")
    {
        Some(("ASUS", "F8 or Esc (BIOS Setup: F2 / Del)"))
    } else if combined.contains("MICRO-STAR") || combined.contains("MSI") {
        Some(("MSI", "F11 (BIOS Setup: Del)"))
    } else if combined.contains("ASROCK") {
        Some(("ASRock", "F11 (BIOS Setup: F2 / Del)"))
    } else if combined.contains("GIGABYTE") || combined.contains("AORUS") {
        Some(("Gigabyte", "F12 (BIOS Setup: Del)"))
    } else if combined.contains("ACER")
        || combined.contains("PREDATOR")
        || combined.contains("NITRO")
    {
        Some(("Acer", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("SURFACE")
        || (combined.contains("MICROSOFT") && !combined.contains("VIRTUAL"))
    {
        Some((
            "Microsoft Surface",
            "Volume Down + Power (UEFI Setup: Volume Up + Power)",
        ))
    } else if combined.contains("FRAMEWORK") {
        Some(("Framework", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("RAZER") {
        Some(("Razer", "F12 (BIOS Setup: F1 / Del)"))
    } else if combined.contains("HUAWEI") || combined.contains("HONOR") {
        Some(("Huawei / Honor", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("XIAOMI") || combined.contains("TIMI") || combined.contains("REDMI")
    {
        Some(("Xiaomi", "F12 (BIOS Setup: F2)"))
    } else if combined.contains("SAMSUNG") {
        Some(("Samsung", "F10 or Esc (BIOS Setup: F2)"))
    } else if combined.contains("VALVE")
        || combined.contains("JUPITER")
        || combined.contains("GALILEO")
    {
        Some(("Steam Deck", "Volume Down + Power"))
    } else if combined.contains("APPLE")
        || combined.contains("MACBOOK")
        || combined.contains("IMAC")
    {
        Some(("Apple", "Option (Alt)"))
    } else {
        None
    }
}

/// Classify a display device entry (`DriverDesc` + `MatchingDeviceId` / PCI ID) into a physical
/// GPU, ignoring virtual RDP / Hyper-V / Microsoft Basic Display software adapters.
pub fn classify_gpu_device(desc: &str, pnp_id: &str) -> Option<DetectedGpu> {
    let clean_desc = desc.trim();
    let clean_pnp = pnp_id.trim();
    if clean_desc.is_empty() && clean_pnp.is_empty() {
        return None;
    }

    let desc_up = clean_desc.to_ascii_uppercase();
    let pnp_up = clean_pnp.to_ascii_uppercase();

    if pnp_up.contains("VEN_1414")
        || pnp_up.contains("VEN_15AD")
        || pnp_up.contains("VEN_80EE")
        || pnp_up.contains("VEN_1B36")
        || pnp_up.contains("VEN_1AF4")
        || pnp_up.starts_with("ROOT\\BASICDISPLAY")
        || pnp_up.starts_with("ROOT\\BASICRENDER")
        || pnp_up.starts_with("ROOT\\RDP")
        || pnp_up.contains("PARSEC")
        || pnp_up.contains("IDDSAMPLEDRIVER")
        || desc_up.contains("MICROSOFT BASIC DISPLAY")
        || desc_up.contains("MICROSOFT BASIC RENDER")
        || desc_up.contains("MICROSOFT REMOTE DISPLAY")
        || desc_up.contains("HYPER-V VIDEO")
        || desc_up.contains("PARSEC VIRTUAL DISPLAY")
        || desc_up.contains("VIRTUAL DISPLAY DRIVER")
        || desc_up.contains("VMWARE SVGA")
        || desc_up.contains("VIRTUALBOX GRAPHICS")
        || desc_up.contains("RED HAT QXL")
        || desc_up.contains("SPACEDESK")
        || desc_up.contains("CITRIX INDIRECT")
    {
        return None;
    }

    let vendor = if pnp_up.contains("VEN_10DE")
        || desc_up.contains("NVIDIA")
        || desc_up.contains("GEFORCE")
        || desc_up.contains("QUADRO")
    {
        GpuVendor::Nvidia
    } else if pnp_up.contains("VEN_1002") || desc_up.contains("AMD") || desc_up.contains("RADEON") {
        GpuVendor::Amd
    } else if pnp_up.contains("VEN_8086") || desc_up.contains("INTEL") {
        GpuVendor::Intel
    } else if !clean_desc.is_empty() {
        GpuVendor::Other
    } else {
        return None;
    };

    let name = if clean_desc.is_empty() {
        match vendor {
            GpuVendor::Nvidia => "NVIDIA Graphics Adapter".to_string(),
            GpuVendor::Amd => "AMD Graphics Adapter".to_string(),
            GpuVendor::Intel => "Intel Graphics Adapter".to_string(),
            GpuVendor::Other => "Graphics Adapter".to_string(),
        }
    } else {
        clean_desc.to_string()
    };

    Some(DetectedGpu {
        name,
        vendor,
        pnp_id: (!clean_pnp.is_empty()).then(|| clean_pnp.to_string()),
    })
}

/// Classify a network device entry into a physical Wi-Fi adapter and its out-of-the-box Linux
/// kernel driver support level.
pub fn classify_wifi_device(desc: &str, pnp_id: &str) -> Option<DetectedWifiAdapter> {
    let clean_desc = desc.trim();
    let clean_pnp = pnp_id.trim();
    if clean_desc.is_empty() && clean_pnp.is_empty() {
        return None;
    }

    let desc_up = clean_desc.to_ascii_uppercase();
    let pnp_up = clean_pnp.to_ascii_uppercase();

    if desc_up.contains("WAN MINIPORT")
        || desc_up.contains("BLUETOOTH")
        || desc_up.contains("ETHERNET")
        || desc_up.contains("GIGABIT")
        || desc_up.contains("GBE FAMILY")
        || desc_up.contains("WI-FI DIRECT VIRTUAL")
        || desc_up.contains("HOSTED NETWORK VIRTUAL")
        || desc_up.contains("HYPER-V")
        || desc_up.contains("LOOPBACK")
        || desc_up.contains("KERNEL DEBUG")
        || desc_up.contains("TAP-WINDOWS")
        || desc_up.contains("WIREGUARD")
        || pnp_up.contains("VWIFIMP")
        || pnp_up.starts_with("BTH\\")
        || pnp_up.starts_with("MS_")
        || pnp_up.starts_with("SWD\\MSRRAS")
    {
        return None;
    }

    let is_unsupported_no_driver = pnp_up.contains("VEN_14C3&DEV_7902")
        || desc_up.contains("MT7902")
        || pnp_up.contains("VEN_10EC&DEV_B851")
        || desc_up.contains("RTL8851BE")
        || pnp_up.contains("VEN_14E4&DEV_43A0")
        || pnp_up.contains("VEN_14E4&DEV_4360")
        || desc_up.contains("BCM4360");

    let is_caveat_chipset = pnp_up.contains("VEN_10EC&DEV_C821")
        || desc_up.contains("RTL8821CE")
        || pnp_up.contains("VEN_14E4&DEV_4365")
        || desc_up.contains("BCM43142");

    let is_wireless_keyword = desc_up.contains("WI-FI")
        || desc_up.contains("WIFI")
        || desc_up.contains("WIRELESS")
        || desc_up.contains("802.11")
        || desc_up.contains("WLAN")
        || desc_up.contains("CENTRINO")
        || desc_up.contains("FASTCONNECT");

    if !is_wireless_keyword && !is_unsupported_no_driver && !is_caveat_chipset {
        return None;
    }

    let support = if is_unsupported_no_driver {
        WifiSupportLevel::UnsupportedNoDriver
    } else if is_caveat_chipset {
        WifiSupportLevel::NeedsTetheringOrDongle
    } else {
        WifiSupportLevel::Supported
    };

    let name = if clean_desc.is_empty() {
        "Wireless Network Adapter".to_string()
    } else {
        clean_desc.to_string()
    };

    Some(DetectedWifiAdapter {
        name,
        pnp_id: (!clean_pnp.is_empty()).then(|| clean_pnp.to_string()),
        support,
    })
}

/// Hardware & firmware signals consumed by [`evaluate_preflight_advisories_from_signals`].
#[derive(Debug, Clone, Copy)]
pub struct PreflightSignals<'a> {
    pub firmware: FirmwareMode,
    pub secure_boot: Option<bool>,
    pub gpus: &'a [DetectedGpu],
    pub intel_rst_vmd_active: bool,
    pub fast_startup_enabled: Option<bool>,
    pub bitlocker_active: Option<bool>,
    pub wifi_adapters: &'a [DetectedWifiAdapter],
    pub max_internal_unallocated_bytes: Option<u64>,
    pub esp_free_bytes: Option<u64>,
    pub total_ram_bytes: Option<u64>,
    pub is_apple_silicon_mac: bool,
    pub vault_bytes: u64,
}

pub fn evaluate_preflight_advisories(
    firmware: FirmwareMode,
    secure_boot: Option<bool>,
    gpus: &[DetectedGpu],
    intel_rst_vmd_active: bool,
    fast_startup_enabled: Option<bool>,
    bitlocker_active: Option<bool>,
    wifi_adapters: &[DetectedWifiAdapter],
) -> Vec<PreflightAdvisory> {
    evaluate_preflight_advisories_from_signals(&PreflightSignals {
        firmware,
        secure_boot,
        gpus,
        intel_rst_vmd_active,
        fast_startup_enabled,
        bitlocker_active,
        wifi_adapters,
        max_internal_unallocated_bytes: None,
        esp_free_bytes: None,
        total_ram_bytes: None,
        is_apple_silicon_mac: false,
        vault_bytes: 0,
    })
}

pub fn evaluate_preflight_advisories_from_signals(
    signals: &PreflightSignals<'_>,
) -> Vec<PreflightAdvisory> {
    let PreflightSignals {
        firmware,
        secure_boot,
        gpus,
        intel_rst_vmd_active,
        fast_startup_enabled,
        bitlocker_active,
        wifi_adapters,
        max_internal_unallocated_bytes,
        esp_free_bytes,
        total_ram_bytes,
        is_apple_silicon_mac,
        vault_bytes,
    } = *signals;
    let mut advisories = Vec::new();

    if firmware == FirmwareMode::LegacyBios {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::LegacyBiosDetected,
            severity: AdvisorySeverity::Blocker,
            title: "Legacy BIOS (CSM) boot mode detected".to_string(),
            detail: "This PC booted in Legacy BIOS / CSM mode instead of 64-bit UEFI. GoForLinux requires 64-bit UEFI firmware; switch your motherboard firmware from CSM/Legacy to UEFI 64-bit before booting the installer.".to_string(),
            recommended_distro_id: None,
        });
    }

    if intel_rst_vmd_active {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::IntelRstVmdActive,
            severity: AdvisorySeverity::Blocker,
            title: "Intel RST / VMD storage controller active".to_string(),
            detail: "Intel Rapid Storage Technology (RST / VMD RAID) is active and hides internal NVMe SSDs from Linux installers. Switch the storage controller mode to AHCI (or disable Intel VMD) in UEFI settings — if dual-booting Windows, enable Windows Safe Boot once before switching to AHCI so Windows loads its standard NVMe driver.".to_string(),
            recommended_distro_id: None,
        });
    }

    if gpus.iter().any(|g| g.vendor == GpuVendor::Nvidia) && secure_boot == Some(true) {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::NvidiaSecureBoot,
            severity: AdvisorySeverity::Info,
            title: "NVIDIA GPU with UEFI Secure Boot enabled".to_string(),
            detail: "Ubuntu 26.04 LTS installs Canonical/Microsoft pre-signed NVIDIA kernel modules out of the box with Secure Boot ON, or launches a guided one-time MOK enrollment wizard if your GPU requires a newer open driver.".to_string(),
            recommended_distro_id: Some("ubuntu-26.04-lts-desktop".to_string()),
        });
    }

    if bitlocker_active == Some(true) {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::BitLockerEnabled,
            severity: AdvisorySeverity::Warning,
            title: "BitLocker drive encryption is active".to_string(),
            detail: "Save your 48-digit BitLocker recovery key (for example at aka.ms/myrecoverykey) before changing UEFI boot order, Secure Boot settings, or disk partitions.".to_string(),
            recommended_distro_id: None,
        });
    }

    if fast_startup_enabled == Some(true) {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::FastStartupEnabled,
            severity: AdvisorySeverity::Warning,
            title: "Windows Fast Startup is enabled".to_string(),
            detail: "Windows Fast Startup hibernates NTFS volumes and can leave shared Wi-Fi/Bluetooth firmware locked. Hold Shift while clicking Restart to boot the USB cleanly, or run `powercfg /h off` in an elevated Windows terminal if dual-booting.".to_string(),
            recommended_distro_id: None,
        });
    }

    let problematic_wifi: Vec<&DetectedWifiAdapter> = wifi_adapters
        .iter()
        .filter(|w| {
            matches!(
                w.support,
                WifiSupportLevel::UnsupportedNoDriver | WifiSupportLevel::NeedsTetheringOrDongle
            )
        })
        .collect();

    if !problematic_wifi.is_empty() {
        let names: Vec<&str> = problematic_wifi.iter().map(|w| w.name.as_str()).collect();
        let joined_names = names.join(", ");
        let has_no_driver = problematic_wifi
            .iter()
            .any(|w| w.support == WifiSupportLevel::UnsupportedNoDriver);
        let detail = if has_no_driver {
            format!(
                "Detected Wi-Fi adapter `{joined_names}` does not have an in-tree Linux kernel driver yet. Keep USB phone tethering, an Ethernet cable, or a Linux-compatible USB Wi-Fi dongle handy during and after installation."
            )
        } else {
            format!(
                "Detected Wi-Fi adapter `{joined_names}` may require an additional driver download during setup. Keep USB phone tethering or an Ethernet connection handy during installation."
            )
        };
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::UnsupportedWifiChipset,
            severity: AdvisorySeverity::Warning,
            title: format!("Wi-Fi chipset caveat: {joined_names}"),
            detail,
            recommended_distro_id: None,
        });
    }

    if let Some(esp_free) = esp_free_bytes
        && esp_free < ESP_WARN_FREE_BYTES
    {
        let esp_mib = esp_free as f64 / (1024.0 * 1024.0);
        let is_blocker = esp_free < ESP_BLOCK_FREE_BYTES;
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::LowEspFreeSpace,
            severity: if is_blocker {
                AdvisorySeverity::Blocker
            } else {
                AdvisorySeverity::Warning
            },
            title: format!(
                "EFI System Partition (ESP) has low free space ({esp_mib:.1} MiB free)"
            ),
            detail: if is_blocker {
                "Your Windows EFI System Partition has under 30 MiB free — Ubuntu's GRUB + shim bootloader and future kernel updates can fail to install into a nearly-full ESP. Clean unused vendor firmware/font files in the ESP or create a separate >= 300 MiB ESP for Linux during manual partitioning.".to_string()
            } else {
                "Your EFI System Partition has under 40 MiB free. Dual-booting is safest when the ESP has at least 40–100 MiB of free space for Ubuntu's shim/GRUB binaries.".to_string()
            },
            recommended_distro_id: None,
        });
    }

    let required_unalloc = required_dualboot_free_bytes(vault_bytes);
    if let Some(unalloc) = max_internal_unallocated_bytes
        && unalloc < required_unalloc
    {
        let unalloc_gib = unalloc as f64 / (1024.0 * 1024.0 * 1024.0);
        let req_gib = required_unalloc as f64 / (1024.0 * 1024.0 * 1024.0);
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::LowUnallocatedDiskSpace,
            severity: AdvisorySeverity::Warning,
            title: format!(
                "Less than {req_gib:.0} GiB of unallocated space on internal drives ({unalloc_gib:.1} GiB free)"
            ),
            detail: format!(
                "If dual-booting on this PC, shrink an internal partition by at least {:.0} GiB to leave unallocated space for Ubuntu + offline apps (never third-party-resize encrypted BitLocker partitions from outside Windows). Ignore this if you are installing onto a different PC or wiping the whole drive.",
                req_gib.max(40.0)
            ),
            recommended_distro_id: None,
        });
    }

    if let Some(ram) = total_ram_bytes
        && ram > 0
        && ram < MIN_RECOMMENDED_RAM_BYTES
    {
        let ram_gib = ram as f64 / (1024.0 * 1024.0 * 1024.0);
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::LowSystemRam,
            severity: AdvisorySeverity::Warning,
            title: format!("Less than 4 GiB of system memory detected ({ram_gib:.1} GiB RAM)"),
            detail: "Modern desktop Linux live environments (GNOME / KDE Plasma) recommend at least 4 GiB of RAM (8 GiB+ ideal). Close memory-heavy applications while flashing, or target a PC with >= 4 GiB RAM.".to_string(),
            recommended_distro_id: None,
        });
    }

    if is_apple_silicon_mac {
        advisories.push(PreflightAdvisory {
            code: AdvisoryCode::AppleSiliconTargetPcNote,
            severity: AdvisorySeverity::Info,
            title: "Apple Silicon Mac host — flashed USB boots Intel/AMD (x86_64) PCs".to_string(),
            detail: "USB drives flashed on Apple Silicon (M-series) Macs boot Intel and AMD x86_64 UEFI PCs natively (including Secure Boot). Apple Silicon Macs themselves use ARM64 boot firmware and cannot boot x86_64 USB media directly.".to_string(),
            recommended_distro_id: None,
        });
    }

    advisories
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_gpu_device_filters_virtual_display_adapters_and_keeps_physical_gpus() {
        assert!(
            classify_gpu_device("Parsec Virtual Display Adapter", "ROOT\\PARSEC\\0000").is_none()
        );
        assert!(classify_gpu_device("Virtual Display Driver", "ROOT\\IDDSAMPLEDRIVER").is_none());
        assert!(classify_gpu_device("VMware SVGA 3D", "PCI\\VEN_15AD&DEV_0405").is_none());
        assert!(classify_gpu_device("Microsoft Hyper-V Video", "VMBUS\\VEN_1414").is_none());

        let nv = classify_gpu_device("NVIDIA GeForce RTX 4080", "PCI\\VEN_10DE&DEV_2704").unwrap();
        assert_eq!(nv.vendor, GpuVendor::Nvidia);
        let amd = classify_gpu_device("AMD Radeon RX 7900 XTX", "PCI\\VEN_1002&DEV_744C").unwrap();
        assert_eq!(amd.vendor, GpuVendor::Amd);
    }
}
