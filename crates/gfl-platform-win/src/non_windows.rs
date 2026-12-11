//! Non-Windows fallback implementation (used on Linux/macOS during development & CI).

use gfl_schema::WifiConfig;

use crate::mapping::windows_locale_to_posix;
use crate::{
    DiskService, FormattedUsb, HostDefaults, HostInfoService, PhysicalDisk, PlatformError,
};

pub struct StubDiskService;

impl DiskService for StubDiskService {
    fn list_usb_disks(&self, _include_fixed_usb: bool) -> Result<Vec<PhysicalDisk>, PlatformError> {
        Err(PlatformError::Unsupported(
            "USB physical disk enumeration is Windows-only; on Linux use `build-virtual-usb` or `write-dir`",
        ))
    }

    fn format_usb_gpt_fat32(
        &self,
        _disk_id: &str,
        _label: &str,
        _allow_fixed_usb: bool,
    ) -> Result<FormattedUsb, PlatformError> {
        Err(PlatformError::Unsupported(
            "USB formatting is Windows-only; on Linux use `build-virtual-usb`",
        ))
    }
}

pub struct UnixHostInfoService;

impl HostInfoService for UnixHostInfoService {
    fn detect_host_defaults(&self) -> HostDefaults {
        let raw_lang = std::env::var("LC_ALL")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("LANG").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "en_US.UTF-8".to_string());
        let bcp = raw_lang
            .split('.')
            .next()
            .unwrap_or("en_US")
            .replace('_', "-");
        let (posix_locale, region_profile) = windows_locale_to_posix(&bcp);

        let timezone = std::env::var("TZ")
            .ok()
            .filter(|s| s.contains('/') && !s.starts_with(':'))
            .or_else(|| {
                std::fs::read_to_string("/etc/timezone")
                    .ok()
                    .map(|s| s.trim().to_string())
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "UTC".to_string());

        HostDefaults {
            os_locale: bcp,
            posix_locale,
            timezone,
            keyboard_layout: "us".to_string(),
            keyboard_variant: None,
            region_profile,
        }
    }

    fn read_current_wifi(&self) -> Result<Option<WifiConfig>, PlatformError> {
        Ok(None)
    }
}
