//! Windows host locale, timezone, keyboard layout and language-independent WLAN profile reader.

use gfl_schema::WifiConfig;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
use windows_sys::Win32::NetworkManagement::WiFi::{
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST, WLAN_PROFILE_GET_PLAINTEXT_KEY,
    WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory, WlanGetProfile, WlanOpenHandle,
    WlanQueryInterface, wlan_interface_state_connected, wlan_intf_opcode_current_connection,
};
use windows_sys::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutNameW;

use crate::mapping::{
    klid_to_xkb, parse_wlan_profile_xml, windows_locale_to_posix, windows_tz_to_iana,
};
use crate::{HostDefaults, HostInfoService, PlatformError};

pub struct WindowsHostInfoService;

fn utf16_nul_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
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

        let result = (|| -> Result<Option<WifiConfig>, PlatformError> {
            let count = unsafe { (*list_ptr).dwNumberOfItems } as usize;
            let first = unsafe { (*list_ptr).InterfaceInfo.as_ptr() };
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
                let prc = unsafe {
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
                if prc != ERROR_SUCCESS || xml_ptr.is_null() {
                    continue;
                }
                let xml = unsafe { pwstr_to_string(xml_ptr) };
                unsafe { WlanFreeMemory(xml_ptr.cast()) };
                if let Some(cfg) = parse_wlan_profile_xml(&xml) {
                    return Ok(Some(cfg));
                }
            }
            Ok(None)
        })();

        unsafe { WlanFreeMemory(list_ptr.cast()) };
        result
    }
}
