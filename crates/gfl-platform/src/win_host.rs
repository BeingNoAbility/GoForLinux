//! Windows host locale, timezone, keyboard layout, language-independent WLAN profile reader,
//! and unprivileged Win32 Registry & storage pre-flight hardware scanner.

use std::mem::size_of;

use gfl_schema::WifiConfig;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_PRESENT, HDEVINFO, SP_DEVINFO_DATA, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME,
    SPDRP_HARDWAREID, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceRegistryPropertyW,
};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_MORE_DATA, ERROR_SUCCESS, HANDLE, PROPERTYKEY, RPC_E_CHANGED_MODE,
    S_FALSE, S_OK,
};
use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
use windows_sys::Win32::NetworkManagement::WiFi::{
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST,
    WLAN_PROFILE_GET_PLAINTEXT_KEY, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
    WlanGetProfile, WlanOpenHandle, WlanQueryInterface, wlan_interface_state_connected,
    wlan_intf_opcode_current_connection,
};
use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows_sys::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PropVariantClear, PropVariantToInt32,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows_sys::Win32::System::SystemInformation::{
    FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType, GetSystemDirectoryW, GlobalMemoryStatusEx,
    MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutNameW;
use windows_sys::Win32::UI::Shell::PropertiesSystem::{
    GPS_DEFAULT, PSGetPropertyKeyFromName, SHGetPropertyStoreFromParsingName,
};
use windows_sys::core::{GUID, HRESULT};

use crate::mapping::{
    PreflightSignals, WlanXmlClassification, classify_gpu_device, classify_wifi_device,
    classify_wlan_profile_xml, evaluate_preflight_advisories_from_signals, infer_oem_boot_hotkey,
    klid_to_xkb, windows_locale_to_posix, windows_tz_to_iana,
};
use crate::win_disks::{
    has_locked_bitlocker_fixed_volume, probe_esp_free_bytes, probe_internal_disk_anchors,
    probe_max_internal_unallocated_bytes, query_win_cache_free_bytes,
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

/// Query a UTF-16 `REG_SZ` or `REG_MULTI_SZ` SetupAPI device registry property for a present
/// PnP device (`SPDRP_DEVICEDESC`, `SPDRP_FRIENDLYNAME`, `SPDRP_HARDWAREID`, etc.).
/// For `REG_MULTI_SZ`, joins all non-empty entries with spaces so callers can match any PCI/USB ID.
fn query_dev_reg_property(hdev: HDEVINFO, dev_info: &mut SP_DEVINFO_DATA, prop: u32) -> String {
    let mut needed = 0u32;
    let mut reg_type = 0u32;
    unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            hdev,
            dev_info,
            prop,
            &raw mut reg_type,
            std::ptr::null_mut(),
            0,
            &raw mut needed,
        );
    }
    if needed == 0 || needed > 65_536 {
        return String::new();
    }
    let mut buf = vec![0u8; needed as usize];
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            hdev,
            dev_info,
            prop,
            &raw mut reg_type,
            buf.as_mut_ptr(),
            needed,
            &raw mut needed,
        )
    };
    if ok == 0 {
        return String::new();
    }
    let valid_len = (needed as usize).min(buf.len());
    let u16s: Vec<u16> = buf[..valid_len]
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_ne_bytes)
        .collect();
    // Split on NUL so both `REG_SZ` and `REG_MULTI_SZ` return all non-empty strings cleanly.
    let mut parts = Vec::new();
    for seg in u16s.split(|&c| c == 0) {
        if !seg.is_empty() {
            let s = String::from_utf16_lossy(seg);
            let t = s.trim();
            if !t.is_empty() {
                parts.push(t.to_string());
            }
        }
    }
    parts.join(" ")
}

/// Enumerate ONLY currently present PnP devices in a Windows device setup class (unprivileged
/// `SetupDiGetClassDevsW(..., DIGCF_PRESENT)`), eliminating stale historical entries from
/// `Control\Class\{GUID}` (previously removed GPUs, unplugged USB Wi-Fi dongles, etc.).
fn enum_present_pnp_class_devices(class_guid: &GUID) -> Vec<(String, String)> {
    let hdev = unsafe {
        SetupDiGetClassDevsW(
            class_guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT,
        )
    };
    if hdev == -1 || hdev == 0 {
        return Vec::new();
    }
    struct DevInfoGuard(HDEVINFO);
    impl Drop for DevInfoGuard {
        fn drop(&mut self) {
            unsafe {
                SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }
    let _guard = DevInfoGuard(hdev);

    let mut out = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut dev_info: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
        dev_info.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(hdev, idx, &raw mut dev_info) } == 0 {
            break;
        }
        idx += 1;

        let friendly = query_dev_reg_property(hdev, &mut dev_info, SPDRP_FRIENDLYNAME);
        let desc = if !friendly.is_empty() {
            friendly
        } else {
            query_dev_reg_property(hdev, &mut dev_info, SPDRP_DEVICEDESC)
        };
        let hw_ids = query_dev_reg_property(hdev, &mut dev_info, SPDRP_HARDWAREID);
        if !desc.is_empty() || !hw_ids.is_empty() {
            out.push((desc, hw_ids));
        }
    }
    out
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

    // Standard desktop Windows exposes firmware mode via unprivileged `GetFirmwareType`
    // (`PEFirmwareType` in the registry is only populated under WinPE).
    let mut fw_type: i32 = 0;
    if unsafe { GetFirmwareType(&raw mut fw_type) } != 0 {
        if fw_type == FirmwareTypeBios {
            return (FirmwareMode::LegacyBios, None);
        }
        if fw_type == FirmwareTypeUefi {
            return (FirmwareMode::Uefi, None);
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
    // Only report active Intel RST/VMD when Windows PnP actually bound a live storage controller
    // (`Services\<drv>\Enum\Count > 0`). OEM images commonly ship `Start == 0` with no `Enum`
    // subkey even on AHCI/NVMe PCs or after the user disables VMD in BIOS.
    for drv in ["iaStorVD", "iaStorAC", "iaStorAVC", "iaStorV"] {
        let enum_path = format!(r"SYSTEM\CurrentControlSet\Services\{drv}\Enum");
        if let Some(enum_key) = open_reg_subkey(HKEY_LOCAL_MACHINE, &enum_path)
            && let Some(count) = query_reg_dword(&enum_key, "Count")
            && count > 0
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
    // On Windows 8/10/11, `HiberbootEnabled` lives under `Control\Session Manager\Power`
    // (NOT `Control\Power`).
    let session_power_key = open_reg_subkey(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
    )?;
    let hiberboot = query_reg_dword(&session_power_key, "HiberbootEnabled")?;
    Some(hiberboot == 1 && hibernate.unwrap_or(1) == 1)
}

/// Classify Windows Shell `System.Volume.BitLockerProtection` integer status (unprivileged).
///
/// Documented Microsoft Shell values:
/// - `1` = On (encrypted & protected)
/// - `2` = Off (unencrypted)
/// - `3` = Encrypting
/// - `4` = Decrypting
/// - `5` = Suspended (still BitLocker-encrypted on disk)
/// - `6` = Locked
/// - `7` = Waiting for activation (Windows 11 Home / OEM Device Encryption pre-encrypted)
/// - `8` = Waiting for activation + suspended
fn classify_shell_bitlocker_protection(status: i32) -> Option<bool> {
    match status {
        1 | 3 | 4 | 5 | 6 | 7 | 8 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Unprivileged read-only query of Windows Explorer's `System.Volume.BitLockerProtection`
/// property on the OS drive (catches Windows 11 Home / OEM Device Encryption even when unlocked).
fn query_shell_bitlocker_protection(volume_root: &str) -> Option<bool> {
    use std::ffi::c_void;

    // IID_IPropertyStore = {886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99}
    static IID_IPROPERTYSTORE: GUID = GUID {
        data1: 0x886d_8eeb,
        data2: 0x8cf2,
        data3: 0x4446,
        data4: [0x8d, 0x02, 0xcd, 0xba, 0x1d, 0xbd, 0xcf, 0x99],
    };
    // Canonical fallback for `System.Volume.BitLockerProtection`:
    // FMTID {2D15A9A1-A556-4189-91AD-027458F11A07}, pid 1717.
    static FALLBACK_BITLOCKER_PKEY: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID {
            data1: 0x2d15_a9a1,
            data2: 0xa556,
            data3: 0x4189,
            data4: [0x91, 0xad, 0x02, 0x74, 0x58, 0xf1, 0x1a, 0x07],
        },
        pid: 1717,
    };

    #[repr(C)]
    struct IPropertyStoreVtbl {
        query_interface: *const c_void,
        add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_count: *const c_void,
        get_at: *const c_void,
        get_value:
            unsafe extern "system" fn(*mut c_void, *const PROPERTYKEY, *mut PROPVARIANT) -> HRESULT,
    }

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    let co_hr = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    if co_hr == RPC_E_CHANGED_MODE {
        // Caller thread is MTA (e.g. Tokio blocking worker); `SHGetPropertyStoreFromParsingName`
        // requires an STA thread, so hop onto a short-lived dedicated STA thread cleanly.
        let owned = volume_root.to_string();
        return std::thread::spawn(move || query_shell_bitlocker_protection(&owned))
            .join()
            .ok()
            .flatten();
    }
    let should_uninit = co_hr == S_OK || co_hr == S_FALSE;
    if !should_uninit {
        return None;
    }
    let _com_guard = ComGuard(should_uninit);

    let path_w = wide_nul(volume_root);
    let mut store_ptr: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        SHGetPropertyStoreFromParsingName(
            path_w.as_ptr(),
            std::ptr::null_mut(),
            GPS_DEFAULT,
            &raw const IID_IPROPERTYSTORE,
            &raw mut store_ptr,
        )
    };
    if hr < 0 || store_ptr.is_null() {
        return None;
    }

    // Prefer Windows's public canonical property-schema lookup (`PSGetPropertyKeyFromName`)
    // over hardcoded internal GUIDs, falling back to the verified FMTID/PID if unavailable.
    let prop_name_w = wide_nul("System.Volume.BitLockerProtection");
    let mut pkey: PROPERTYKEY = FALLBACK_BITLOCKER_PKEY;
    let _ = unsafe { PSGetPropertyKeyFromName(prop_name_w.as_ptr(), &raw mut pkey) };

    let vtbl = unsafe { *(store_ptr as *const *const IPropertyStoreVtbl) };
    let mut prop: PROPVARIANT = unsafe { std::mem::zeroed() };
    let get_hr = unsafe { ((*vtbl).get_value)(store_ptr, &raw const pkey, &raw mut prop) };
    let mut val = 0i32;
    let conv_hr = if get_hr >= 0 {
        unsafe { PropVariantToInt32(&raw const prop, &raw mut val) }
    } else {
        -1
    };
    unsafe {
        let _ = PropVariantClear(&raw mut prop);
        ((*vtbl).release)(store_ptr);
    }
    if get_hr >= 0 && conv_hr >= 0 {
        classify_shell_bitlocker_protection(val)
    } else {
        None
    }
}

fn system_drive_root() -> String {
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len >= 2 && len <= buf.len() {
        let s = String::from_utf16_lossy(&buf[..len]);
        let bytes = s.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return format!("{}:\\", (bytes[0] as char).to_ascii_uppercase());
        }
    }
    let drive = std::env::var("SystemDrive")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| {
            s.len() == 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':'
        })
        .unwrap_or_else(|| "C:".to_string());
    format!(r"{drive}\")
}

fn fixed_internal_drive_roots() -> Vec<String> {
    const DRIVE_FIXED: u32 = 3;
    let sys_root = system_drive_root();
    let mut roots = vec![sys_root.clone()];
    let mask = unsafe { GetLogicalDrives() };
    for bit in 0..26u32 {
        if (mask & (1u32 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root = format!(r"{letter}:\");
        if root.eq_ignore_ascii_case(&sys_root) {
            continue;
        }
        let root_w = wide_nul(&root);
        if unsafe { GetDriveTypeW(root_w.as_ptr()) } == DRIVE_FIXED {
            roots.push(root);
        }
    }
    roots
}

fn detect_bitlocker_active() -> Option<bool> {
    let mut known = false;

    // 1. Check standard BitLockerStatus and Windows 11 Home / OEM Control\BitLocker\Status keys.
    for subkey in [
        r"SYSTEM\CurrentControlSet\Control\BitLockerStatus",
        r"SYSTEM\CurrentControlSet\Control\BitLocker\Status",
    ] {
        if let Some(bl_key) = open_reg_subkey(HKEY_LOCAL_MACHINE, subkey) {
            if let Some(boot_status) = query_reg_dword(&bl_key, "BootStatus") {
                if boot_status == 1 {
                    return Some(true);
                }
                known = true;
            }
            if let Some(conv) = query_reg_dword(&bl_key, "ConversionStatus") {
                // `ConversionStatus` > 0 indicates encrypting / encrypted / decrypting volume.
                if conv > 0 {
                    return Some(true);
                }
                known = true;
            }
        }
    }

    // 2. Query Windows Explorer's unprivileged `System.Volume.BitLockerProtection` across all
    // fixed internal drives (starting with the OS drive). Catches Windows 11 Home / OEM Automatic
    // Device Encryption ("Waiting for activation"), suspended encryption, and encrypted data drives.
    for root in fixed_internal_drive_roots() {
        match query_shell_bitlocker_protection(&root) {
            Some(true) => return Some(true),
            Some(false) => known = true,
            None => {}
        }
    }

    // 3. Check secondary fixed internal drives for locked BitLocker volumes (`ERROR_FVE_LOCKED_VOLUME`).
    if has_locked_bitlocker_fixed_volume() {
        return Some(true);
    }

    known.then_some(false)
}

/// `GUID_DEVCLASS_DISPLAY`: `{4d36e968-e325-11ce-bfc1-08002be10318}`
const GUID_DEVCLASS_DISPLAY: GUID = GUID {
    data1: 0x4d36_e968,
    data2: 0xe325,
    data3: 0x11ce,
    data4: [0xbf, 0xc1, 0x08, 0x00, 0x2b, 0xe1, 0x03, 0x18],
};

/// `GUID_DEVCLASS_NET`: `{4d36e972-e325-11ce-bfc1-08002be10318}`
const GUID_DEVCLASS_NET: GUID = GUID {
    data1: 0x4d36_e972,
    data2: 0xe325,
    data3: 0x11ce,
    data4: [0xbf, 0xc1, 0x08, 0x00, 0x2b, 0xe1, 0x03, 0x18],
};

fn detect_gpus() -> Vec<DetectedGpu> {
    let mut gpus: Vec<DetectedGpu> = Vec::new();
    for (desc, hw_ids) in enum_present_pnp_class_devices(&GUID_DEVCLASS_DISPLAY) {
        if let Some(gpu) = classify_gpu_device(&desc, &hw_ids)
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
    let mut adapters: Vec<DetectedWifiAdapter> = Vec::new();
    for (desc, hw_ids) in enum_present_pnp_class_devices(&GUID_DEVCLASS_NET) {
        if let Some(wifi) = classify_wifi_device(&desc, &hw_ids)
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
            WifiImportOutcome::EnterpriseUnsupported { .. }
            | WifiImportOutcome::LocationPermissionRequired
            | WifiImportOutcome::NoActiveWifi => Ok(None),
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
            let mut saw_location_denied = false;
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
                if qrc == ERROR_ACCESS_DENIED {
                    // Windows 11 24H2+ denies `wlan_intf_opcode_current_connection` whenever
                    // Windows Location Services for desktop apps are off (even if elevated!).
                    saw_location_denied = true;
                    continue;
                }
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
            if saw_location_denied {
                return Ok(WifiImportOutcome::LocationPermissionRequired);
            }
            Ok(WifiImportOutcome::NoActiveWifi)
        })();

        unsafe { WlanFreeMemory(list_ptr.cast()) };
        result
    }

    fn run_preflight_scan_with_vault(&self, vault_bytes: u64) -> HostPreflightReport {
        let (firmware, secure_boot) = detect_firmware_and_secure_boot();
        let (system_manufacturer, boot_menu_hotkey) = detect_bios_manufacturer_and_hotkey();
        let intel_rst_vmd_active = detect_intel_rst_vmd();
        let fast_startup_enabled = detect_fast_startup();
        let bitlocker_active = detect_bitlocker_active();
        let gpus = detect_gpus();
        let wifi_adapters = detect_wifi_adapters();
        let max_internal_unallocated_bytes = probe_max_internal_unallocated_bytes();
        let (esp_free_bytes, esp_total_bytes) = match probe_esp_free_bytes() {
            Some((f, t)) => (Some(f), Some(t)),
            None => (None, None),
        };
        let internal_disks = probe_internal_disk_anchors();
        let total_ram_bytes = detect_total_ram_bytes();
        let cache_free_bytes = query_win_cache_free_bytes();
        let host_arch = Some(std::env::consts::ARCH.to_string());
        let advisories = evaluate_preflight_advisories_from_signals(&PreflightSignals {
            firmware,
            secure_boot,
            gpus: &gpus,
            intel_rst_vmd_active,
            fast_startup_enabled,
            bitlocker_active,
            wifi_adapters: &wifi_adapters,
            max_internal_unallocated_bytes,
            esp_free_bytes,
            total_ram_bytes,
            is_apple_silicon_mac: false,
            vault_bytes,
        });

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
            esp_free_bytes,
            esp_total_bytes,
            internal_disks,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_bitlocker_protection_classification_catches_oem_device_encryption() {
        assert_eq!(classify_shell_bitlocker_protection(1), Some(true)); // On
        assert_eq!(classify_shell_bitlocker_protection(2), Some(false)); // Off
        assert_eq!(classify_shell_bitlocker_protection(3), Some(true)); // Encrypting
        assert_eq!(classify_shell_bitlocker_protection(5), Some(true)); // Suspended (still encrypted)
        assert_eq!(classify_shell_bitlocker_protection(6), Some(true)); // Locked
        assert_eq!(classify_shell_bitlocker_protection(7), Some(true)); // OEM Device Encryption waiting for activation
        assert_eq!(classify_shell_bitlocker_protection(8), Some(true)); // Waiting + suspended
        assert_eq!(classify_shell_bitlocker_protection(0), None); // Unknown
    }

    #[test]
    fn bitlocker_and_preflight_probe_run_unprivileged_without_panicking() {
        let _ = detect_bitlocker_active();
        let report = WindowsHostInfoService.run_preflight_scan();
        assert!(report.total_ram_bytes.unwrap_or(0) > 0);
    }
}
