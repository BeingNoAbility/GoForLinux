//! Windows host locale, timezone, keyboard layout, language-independent WLAN profile reader,
//! and unprivileged Win32 Registry & storage pre-flight hardware scanner.

use std::mem::size_of;

use gfl_schema::WifiConfig;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE,
};
use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
use windows_sys::Win32::NetworkManagement::WiFi::{
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST,
    WLAN_PROFILE_GET_PLAINTEXT_KEY, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
    WlanGetProfile, WlanOpenHandle, WlanQueryInterface, wlan_interface_state_connected,
    wlan_intf_opcode_current_connection,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegEnumKeyExW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutNameW;

use crate::mapping::{
    WlanXmlClassification, classify_gpu_device, classify_wifi_device, classify_wlan_profile_xml,
    evaluate_preflight_advisories_full, infer_oem_boot_hotkey, klid_to_xkb,
    windows_locale_to_posix, windows_tz_to_iana,
};
use crate::win_disks::{
    has_locked_bitlocker_fixed_volume, probe_max_internal_unallocated_bytes,
    query_win_cache_free_bytes,
};
use crate::{
    DetectedGpu, DetectedWifiAdapter, FirmwareMode, HostDefaults, HostInfoService,
    HostPreflightReport, PlatformError, WifiImportOutcome,
};

pub struct WindowsHostInfoService;

fn utf16_nul_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn pwstr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf16_lossy(slice)
}

fn detect_locale() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if n > 0 {
        utf16_nul_to_string(&buf)
    } else {
        "en-US".to_string()
    }
}

fn detect_timezone() -> &'static str {
    let mut dtzi: DYNAMIC_TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    let res = unsafe { GetDynamicTimeZoneInformation(&raw mut dtzi) };
    if res == u32::MAX {
        return "UTC";
    }
    let key = utf16_nul_to_string(&dtzi.TimeZoneKeyName);
    windows_tz_to_iana(&key)
}

fn detect_keyboard() -> (&'static str, Option<&'static str>) {
    let mut buf = [0u16; 16];
    let ok = unsafe { GetKeyboardLayoutNameW(buf.as_mut_ptr()) };
    if ok != 0 {
        klid_to_xkb(&utf16_nul_to_string(&buf))
    } else {
        ("us", None)
    }
}

fn detect_total_ram_bytes() -> Option<u64> {
    let mut ms: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&raw mut ms) };
    (ok != 0 && ms.ullTotalPhys > 0).then_some(ms.ullTotalPhys)
}

struct RegKey(HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

fn open_reg_subkey(root: HKEY, subkey: &str) -> Option<RegKey> {
    let sub_w = wide_nul(subkey);
    let mut out: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &raw mut out) };
    if rc == ERROR_SUCCESS && !out.is_null() {
        Some(RegKey(out))
    } else {
        None
    }
}

fn query_reg_dword(key: &RegKey, value_name: &str) -> Option<u32> {
    let name_w = wide_nul(value_name);
    let mut val_type = 0u32;
    let mut data = [0u8; 4];
    let mut cb = data.len() as u32;
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            name_w.as_ptr(),
            std::ptr::null(),
            &raw mut val_type,
            data.as_mut_ptr(),
            &raw mut cb,
        )
    };
    if rc == ERROR_SUCCESS && val_type == REG_DWORD && cb == 4 {
        Some(u32::from_ne_bytes(data))
    } else {
        None
    }
}

fn query_reg_string(key: &RegKey, value_name: &str) -> Option<String> {
    let name_w = wide_nul(value_name);
    let mut val_type = 0u32;
    let mut buf = vec![0u8; 512];
    let mut cb = buf.len() as u32;
    let mut rc = unsafe {
        RegQueryValueExW(
            key.0,
            name_w.as_ptr(),
            std::ptr::null(),
            &raw mut val_type,
            buf.as_mut_ptr(),
            &raw mut cb,
        )
    };
    if rc == ERROR_MORE_DATA && cb > 0 && cb <= 65_536 {
        buf.resize(cb as usize, 0);
        rc = unsafe {
            RegQueryValueExW(
                key.0,
                name_w.as_ptr(),
                std::ptr::null(),
                &raw mut val_type,
                buf.as_mut_ptr(),
                &raw mut cb,
            )
        };
    }
    if rc != ERROR_SUCCESS || (val_type != REG_SZ && val_type != REG_EXPAND_SZ) || cb < 2 {
        return None;
    }
    let valid_len = (cb as usize).min(buf.len());
    let u16s: Vec<u16> = buf[..valid_len]
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_ne_bytes)
        .collect();
    let s = utf16_nul_to_string(&u16s).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn reg_key_has_any_subkey(key: &RegKey) -> bool {
    let mut name_buf = [0u16; 64];
    let mut cch_name = name_buf.len() as u32;
    let rc = unsafe {
        RegEnumKeyExW(
            key.0,
            0,
            name_buf.as_mut_ptr(),
            &raw mut cch_name,
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    rc == ERROR_SUCCESS || rc == ERROR_MORE_DATA
}

fn enum_numeric_class_subkeys(class_key: &RegKey, max_items: u32) -> Vec<String> {
    let mut subkeys = Vec::new();
    for idx in 0..256u32 {
        if subkeys.len() >= max_items as usize {
            break;
        }
        let mut name_buf = [0u16; 64];
        let mut cch_name = name_buf.len() as u32;
        let rc = unsafe {
            RegEnumKeyExW(
                class_key.0,
                idx,
                name_buf.as_mut_ptr(),
                &raw mut cch_name,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if rc == ERROR_NO_MORE_ITEMS {
            break;
        }
        if rc != ERROR_SUCCESS {
            continue;
        }
        let name = String::from_utf16_lossy(&name_buf[..(cch_name as usize).min(name_buf.len())]);
        if name.len() == 4 && name.bytes().all(|b| b.is_ascii_digit()) {
            subkeys.push(name);
        }
    }
    subkeys
}

fn detect_firmware_and_secure_boot() -> (FirmwareMode, Option<bool>) {
    if let Some(sb_key) = open_reg_subkey(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\SecureBoot\State",
    ) {
        match query_reg_dword(&sb_key, "UEFISecureBootEnabled") {
            Some(1) => return (FirmwareMode::Uefi, Some(true)),
            Some(0) => return (FirmwareMode::Uefi, Some(false)),
            _ => {}
        }
    }

    if let Some(ctrl_key) = open_reg_subkey(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control")
    {
        match query_reg_dword(&ctrl_key, "PEFirmwareType") {
            Some(1) => return (FirmwareMode::LegacyBios, None),
            Some(2) => return (FirmwareMode::Uefi, None),
            _ => {}
        }
    }

    (FirmwareMode::Unknown, None)
}

fn detect_bios_manufacturer_and_hotkey() -> (Option<String>, Option<String>) {
    let Some(bios_key) = open_reg_subkey(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\BIOS")
    else {
        return (None, None);
    };
    let vendor = query_reg_string(&bios_key, "SystemManufacturer")
        .or_else(|| query_reg_string(&bios_key, "BaseBoardManufacturer"));
    let mut prod_parts = Vec::new();
    for key_name in [
        "SystemProductName",
        "SystemVersion",
        "SystemFamily",
        "BaseBoardProduct",
    ] {
        if let Some(v) = query_reg_string(&bios_key, key_name)
            && !prod_parts.contains(&v)
        {
            prod_parts.push(v);
        }
    }
    let product = (!prod_parts.is_empty()).then(|| prod_parts.join(" "));
    let Some(raw_vendor) = vendor else {
        return (None, None);
    };
    if let Some((brand, key)) = infer_oem_boot_hotkey(&raw_vendor, product.as_deref()) {
        (Some(brand.to_string()), Some(key.to_string()))
    } else {
        (Some(raw_vendor), None)
    }
}

fn detect_intel_rst_vmd() -> bool {
    for drv in ["iaStorVD", "iaStorAC", "iaStorV"] {
        let svc_path = format!(r"SYSTEM\CurrentControlSet\Services\{drv}");
        let enum_path = format!(r"{svc_path}\Enum");
        if let Some(enum_key) = open_reg_subkey(HKEY_LOCAL_MACHINE, &enum_path)
            && let Some(count) = query_reg_dword(&enum_key, "Count")
        {
            if count > 0 {
                return true;
            }
            // `Enum\Count == 0` authoritatively confirms Windows PnP did not bind this driver
            // to any live storage controller on this boot.
            continue;
        }
        if matches!(drv, "iaStorVD" | "iaStorAC")
            && let Some(svc_key) = open_reg_subkey(HKEY_LOCAL_MACHINE, &svc_path)
            && query_reg_dword(&svc_key, "Start") == Some(0)
        {
            return true;
        }
    }
    false
}

fn detect_fast_startup() -> Option<bool> {
    let power_key = open_reg_subkey(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\Power",
    )?;
    let hibernate = query_reg_dword(&power_key, "HibernateEnabled")
        .or_else(|| query_reg_dword(&power_key, "HibernateEnabledDefault"));
    if hibernate == Some(0) {
        return Some(false);
    }
    let hiberboot = query_reg_dword(&power_key, "HiberbootEnabled")?;
    Some(hiberboot == 1 && hibernate.unwrap_or(1) == 1)
}

fn detect_bitlocker_active() -> Option<bool> {
    let mut known = false;
    if let Some(bl_key) = open_reg_subkey(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\BitLockerStatus",
    ) && let Some(boot_status) = query_reg_dword(&bl_key, "BootStatus")
    {
        if boot_status > 0 {
            return Some(true);
        }
        known = true;
    }

    // Check secondary fixed data drives: locked BitLocker volumes (`ERROR_FVE_LOCKED_VOLUME`)
    // or registered BitLocker Auto-Unlock data volumes (`FVEAutoUnlock`).
    if has_locked_bitlocker_fixed_volume() {
        return Some(true);
    }
    if let Some(auto_key) = open_reg_subkey(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\FVEAutoUnlock",
    ) && reg_key_has_any_subkey(&auto_key)
    {
        return Some(true);
    }

    known.then_some(false)
}

fn detect_gpus() -> Vec<DetectedGpu> {
    const DISPLAY_CLASS_PATH: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let Some(class_key) = open_reg_subkey(HKEY_LOCAL_MACHINE, DISPLAY_CLASS_PATH) else {
        return Vec::new();
    };
    let mut gpus: Vec<DetectedGpu> = Vec::new();
    for sub in enum_numeric_class_subkeys(&class_key, 32) {
        let Some(dev_key) = open_reg_subkey(class_key.0, &sub) else {
            continue;
        };
        let desc = query_reg_string(&dev_key, "DriverDesc").unwrap_or_default();
        let pnp_id = query_reg_string(&dev_key, "MatchingDeviceId").unwrap_or_default();
        if let Some(gpu) = classify_gpu_device(&desc, &pnp_id)
            && !gpus
                .iter()
                .any(|existing| existing.vendor == gpu.vendor && existing.name == gpu.name)
        {
            gpus.push(gpu);
        }
    }
    gpus
}

fn detect_wifi_adapters() -> Vec<DetectedWifiAdapter> {
    const NET_CLASS_PATH: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
    let Some(class_key) = open_reg_subkey(HKEY_LOCAL_MACHINE, NET_CLASS_PATH) else {
        return Vec::new();
    };
    let mut adapters: Vec<DetectedWifiAdapter> = Vec::new();
    for sub in enum_numeric_class_subkeys(&class_key, 64) {
        let Some(dev_key) = open_reg_subkey(class_key.0, &sub) else {
            continue;
        };
        let desc = query_reg_string(&dev_key, "DriverDesc").unwrap_or_default();
        let pnp_id = query_reg_string(&dev_key, "MatchingDeviceId").unwrap_or_default();
        if let Some(wifi) = classify_wifi_device(&desc, &pnp_id)
            && !adapters.iter().any(|existing| existing.name == wifi.name)
        {
            adapters.push(wifi);
        }
    }
    adapters
}

struct WlanClient(HANDLE);

impl Drop for WlanClient {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WlanCloseHandle(self.0, std::ptr::null());
            }
        }
    }
}

impl HostInfoService for WindowsHostInfoService {
    fn detect_host_defaults(&self) -> HostDefaults {
        let os_locale = detect_locale();
        let (posix_locale, region_profile) = windows_locale_to_posix(&os_locale);
        let timezone = detect_timezone().to_string();
        let (kb_layout, kb_variant) = detect_keyboard();
        HostDefaults {
            os_locale,
            posix_locale,
            timezone,
            keyboard_layout: kb_layout.to_string(),
            keyboard_variant: kb_variant.map(str::to_string),
            region_profile,
        }
    }

    fn read_current_wifi(&self) -> Result<Option<WifiConfig>, PlatformError> {
        match self.read_current_wifi_detailed()? {
            WifiImportOutcome::Imported { wifi } => Ok(Some(wifi)),
            WifiImportOutcome::EnterpriseUnsupported { .. } | WifiImportOutcome::NoActiveWifi => {
                Ok(None)
            }
        }
    }

    fn read_current_wifi_detailed(&self) -> Result<WifiImportOutcome, PlatformError> {
        let mut negotiated = 0u32;
        let mut raw_handle: HANDLE = std::ptr::null_mut();
        let rc = unsafe {
            WlanOpenHandle(
                2,
                std::ptr::null(),
                &raw mut negotiated,
                &raw mut raw_handle,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(PlatformError::Win32 {
                api: "WlanOpenHandle",
                code: rc,
            });
        }
        let client = WlanClient(raw_handle);

        let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        let rc = unsafe { WlanEnumInterfaces(client.0, std::ptr::null(), &raw mut list_ptr) };
        if rc != ERROR_SUCCESS || list_ptr.is_null() {
            return Err(PlatformError::Win32 {
                api: "WlanEnumInterfaces",
                code: rc,
            });
        }

        let result = (|| -> Result<WifiImportOutcome, PlatformError> {
            let count = unsafe { (*list_ptr).dwNumberOfItems } as usize;
            // Raw pointer projection avoids creating a `&[WLAN_INTERFACE_INFO; 1]` reference
            // whose Stacked Borrows provenance would forbid indexing `i >= 1` on multi-adapter PCs.
            let first =
                unsafe { (&raw const (*list_ptr).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>() };
            let mut saw_access_denied = false;
            let mut saw_enterprise: Option<(String, String)> = None;

            for i in 0..count {
                let info = unsafe { &*first.add(i) };
                if info.isState != wlan_interface_state_connected {
                    continue;
                }
                let mut data_size = 0u32;
                let mut data_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
                let qrc = unsafe {
                    WlanQueryInterface(
                        client.0,
                        &raw const info.InterfaceGuid,
                        wlan_intf_opcode_current_connection,
                        std::ptr::null(),
                        &raw mut data_size,
                        &raw mut data_ptr,
                        std::ptr::null_mut(),
                    )
                };
                if qrc != ERROR_SUCCESS || data_ptr.is_null() {
                    continue;
                }
                if (data_size as usize) < size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
                    unsafe { WlanFreeMemory(data_ptr) };
                    continue;
                }
                let profile_name_w: Vec<u16> = {
                    let attrs = unsafe { &*(data_ptr as *const WLAN_CONNECTION_ATTRIBUTES) };
                    let len = attrs
                        .strProfileName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(attrs.strProfileName.len());
                    attrs.strProfileName[..len]
                        .iter()
                        .copied()
                        .chain(std::iter::once(0))
                        .collect()
                };
                unsafe { WlanFreeMemory(data_ptr) };

                let mut xml_ptr: *mut u16 = std::ptr::null_mut();
                let mut flags = WLAN_PROFILE_GET_PLAINTEXT_KEY;
                let mut prc = unsafe {
                    WlanGetProfile(
                        client.0,
                        &raw const info.InterfaceGuid,
                        profile_name_w.as_ptr(),
                        std::ptr::null(),
                        &raw mut xml_ptr,
                        &raw mut flags,
                        std::ptr::null_mut(),
                    )
                };
                // If unprivileged plaintext read is denied, query metadata without plaintext flag first
                // so 802.1X Enterprise profiles (e.g. `eduroam`) are identified immediately without UAC!
                if prc == ERROR_ACCESS_DENIED {
                    let mut meta_flags = 0u32;
                    let meta_rc = unsafe {
                        WlanGetProfile(
                            client.0,
                            &raw const info.InterfaceGuid,
                            profile_name_w.as_ptr(),
                            std::ptr::null(),
                            &raw mut xml_ptr,
                            &raw mut meta_flags,
                            std::ptr::null_mut(),
                        )
                    };
                    if meta_rc == ERROR_SUCCESS && !xml_ptr.is_null() {
                        prc = ERROR_SUCCESS;
                    } else {
                        saw_access_denied = true;
                        continue;
                    }
                }
                if prc != ERROR_SUCCESS || xml_ptr.is_null() {
                    continue;
                }
                let xml = unsafe { pwstr_to_string(xml_ptr) };
                unsafe { WlanFreeMemory(xml_ptr.cast()) };

                match classify_wlan_profile_xml(&xml) {
                    WlanXmlClassification::Imported(wifi) => {
                        return Ok(WifiImportOutcome::Imported { wifi });
                    }
                    WlanXmlClassification::ProtectedKey => {
                        // Non-elevated calls on Windows 10/11 strip `WLAN_PROFILE_GET_PLAINTEXT_KEY`
                        // and return `<protected>true</protected>`; surface ERROR_ACCESS_DENIED so
                        // the desktop app triggers on-demand UAC elevation to decrypt the passphrase.
                        saw_access_denied = true;
                    }
                    WlanXmlClassification::EnterpriseUnsupported { ssid, auth } => {
                        saw_enterprise = Some((ssid, auth));
                    }
                    WlanXmlClassification::Unsupported => {}
                }
            }
            if saw_access_denied {
                return Err(PlatformError::Win32 {
                    api: "WlanGetProfile(WLAN_PROFILE_GET_PLAINTEXT_KEY)",
                    code: ERROR_ACCESS_DENIED,
                });
            }
            if let Some((ssid, auth)) = saw_enterprise {
                return Ok(WifiImportOutcome::EnterpriseUnsupported { ssid, auth });
            }
            Ok(WifiImportOutcome::NoActiveWifi)
        })();

        unsafe { WlanFreeMemory(list_ptr.cast()) };
        result
    }

    fn run_preflight_scan(&self) -> HostPreflightReport {
        let (firmware, secure_boot) = detect_firmware_and_secure_boot();
        let (system_manufacturer, boot_menu_hotkey) = detect_bios_manufacturer_and_hotkey();
        let intel_rst_vmd_active = detect_intel_rst_vmd();
        let fast_startup_enabled = detect_fast_startup();
        let bitlocker_active = detect_bitlocker_active();
        let gpus = detect_gpus();
        let wifi_adapters = detect_wifi_adapters();
        let max_internal_unallocated_bytes = probe_max_internal_unallocated_bytes();
        let total_ram_bytes = detect_total_ram_bytes();
        let cache_free_bytes = query_win_cache_free_bytes();
        let host_arch = Some(std::env::consts::ARCH.to_string());
        let advisories = evaluate_preflight_advisories_full(
            firmware,
            secure_boot,
            &gpus,
            intel_rst_vmd_active,
            fast_startup_enabled,
            bitlocker_active,
            &wifi_adapters,
            max_internal_unallocated_bytes,
            total_ram_bytes,
            false,
        );

        HostPreflightReport {
            firmware,
            secure_boot,
            gpus,
            intel_rst_vmd_active,
            fast_startup_enabled,
            bitlocker_active,
            wifi_adapters,
            advisories,
            system_manufacturer,
            boot_menu_hotkey,
            max_internal_unallocated_bytes,
            host_arch,
            total_ram_bytes,
            cache_free_bytes,
        }
    }
}

fn create_hkcu_subkey_writable(subkey: &str) -> Result<RegKey, PlatformError> {
    let sub_w = wide_nul(subkey);
    let mut out: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sub_w.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &raw mut out,
            std::ptr::null_mut(),
        )
    };
    if rc == ERROR_SUCCESS && !out.is_null() {
        Ok(RegKey(out))
    } else {
        Err(PlatformError::Win32 {
            api: r"RegCreateKeyExW(HKCU\Software\Classes\goforlinux)",
            code: rc,
        })
    }
}

fn set_reg_sz_value(
    key: &RegKey,
    value_name: Option<&str>,
    data: &str,
) -> Result<(), PlatformError> {
    let name_w = value_name.map(wide_nul);
    let data_w = wide_nul(data);
    let cb = (data_w.len() * size_of::<u16>()) as u32;
    let rc = unsafe {
        RegSetValueExW(
            key.0,
            name_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            0,
            REG_SZ,
            data_w.as_ptr().cast(),
            cb,
        )
    };
    if rc == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(PlatformError::Win32 {
            api: r"RegSetValueExW(HKCU\Software\Classes\goforlinux)",
            code: rc,
        })
    }
}

pub(crate) fn register_hkcu_url_protocol(open_command: &str) -> Result<(), PlatformError> {
    let root_key = create_hkcu_subkey_writable(r"Software\Classes\goforlinux")?;
    set_reg_sz_value(&root_key, None, "URL:GoForLinux Recipe Protocol")?;
    set_reg_sz_value(&root_key, Some("URL Protocol"), "")?;

    let cmd_key = create_hkcu_subkey_writable(r"Software\Classes\goforlinux\shell\open\command")?;
    set_reg_sz_value(&cmd_key, None, open_command)?;
    Ok(())
}
