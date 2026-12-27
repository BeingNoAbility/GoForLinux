//! Host OS defaults, hardware pre-flight scan, Wi-Fi import, and OS system utility launchers.

use gfl_platform::{
    FastStartupResult, HostDefaults, HostPreflightReport, UefiBootOrderReport, WifiImportOutcome,
    native_disk_service, native_host_service,
};
use serde::Serialize;

use crate::elevate::{
    fix_uefi_boot_order_privileged, read_wifi_detailed_privileged, read_wifi_privileged,
    set_fast_startup_privileged,
};
use crate::logging::{read_redacted_log_tail, redact_json_value};

#[derive(Debug, Clone, Serialize)]
pub struct HostInfoResponse {
    #[serde(flatten)]
    pub defaults: HostDefaults,
    pub host_os: &'static str,
    pub supports_usb_flashing: bool,
    pub supports_wifi_import: bool,
    pub default_output_dir: String,
}

fn resolve_default_output_dir() -> String {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from);
    if let Some(h) = home {
        let downloads = h.join("Downloads");
        if downloads.is_dir() {
            return downloads.to_string_lossy().into_owned();
        }
        if h.is_dir() {
            return h.to_string_lossy().into_owned();
        }
    }
    std::env::temp_dir().to_string_lossy().into_owned()
}

#[tauri::command]
pub fn get_host_defaults() -> HostInfoResponse {
    let defaults = native_host_service().detect_host_defaults();
    HostInfoResponse {
        defaults,
        host_os: std::env::consts::OS,
        supports_usb_flashing: cfg!(any(windows, target_os = "linux", target_os = "macos")),
        supports_wifi_import: cfg!(windows),
        default_output_dir: resolve_default_output_dir(),
    }
}

#[tauri::command]
pub async fn get_host_preflight(vault_bytes: Option<u64>) -> Result<HostPreflightReport, String> {
    let vb = vault_bytes.unwrap_or(0);
    tokio::task::spawn_blocking(move || native_host_service().run_preflight_scan_with_vault(vb))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn read_current_wifi() -> Result<Option<gfl_schema::WifiConfig>, String> {
    tokio::task::spawn_blocking(read_wifi_privileged)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_current_wifi_detailed() -> Result<WifiImportOutcome, String> {
    tokio::task::spawn_blocking(read_wifi_detailed_privileged)
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn trusted_windows_system32() -> Result<std::path::PathBuf, String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buf = [0u16; 1024];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return Err("Failed to resolve trusted Windows System32 directory.".into());
    }
    Ok(std::path::PathBuf::from(OsString::from_wide(&buf[..len])))
}

#[cfg(windows)]
fn encode_wide_nul(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn launch_system32_tool(exe: &str, args: &[&str]) -> Result<(), String> {
    let sys32 = trusted_windows_system32()?;
    let path = sys32.join(exe);
    std::process::Command::new(&path)
        .args(args)
        .spawn()
        .map_err(|e| format!("Failed to open `{}`: {e}", path.display()))?;
    Ok(())
}

/// Launch a trusted System32 binary via `ShellExecuteExW("open", ...)` so manifest-elevated tools
/// like `mmc.exe diskmgmt.msc` (`highestAvailable`) trigger a clean UAC prompt instead of failing
/// with `ERROR_ELEVATION_REQUIRED (740)` from `CreateProcessW`.
#[cfg(windows)]
fn shell_execute_system32_tool(exe: &str, params: &str) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let sys32 = trusted_windows_system32()?;
    let exe_path = sys32.join(exe);
    let verb_w = encode_wide_nul("open");
    let file_w = encode_wide_nul(&exe_path.to_string_lossy());
    let params_w = encode_wide_nul(params);
    let dir_w = encode_wide_nul(&sys32.to_string_lossy());

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOASYNC;
    sei.lpVerb = verb_w.as_ptr();
    sei.lpFile = file_w.as_ptr();
    sei.lpParameters = params_w.as_ptr();
    sei.lpDirectory = dir_w.as_ptr();
    sei.nShow = SW_SHOWNORMAL;

    let ok = unsafe { ShellExecuteExW(&raw mut sei) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_CANCELLED {
            return Err("Administrator permission (UAC) was declined.".into());
        }
        return Err(format!(
            "Failed to open `{}` via ShellExecuteExW (Win32 error {err})",
            exe_path.display()
        ));
    }
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn spawn_detached_and_reap(program: &str, args: &[&str], context: &str) -> Result<(), String> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .spawn()
        .map_err(|e| format!("Failed to {context}: {e}"))?;
    // Reap short-lived launchers (`xdg-open` / `open`) asynchronously to avoid zombie processes.
    let _ = std::thread::Builder::new()
        .name("gfl-reap-launcher".into())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

#[tauri::command]
pub fn open_disk_management() -> Result<(), String> {
    #[cfg(windows)]
    {
        let msc = trusted_windows_system32()?.join("diskmgmt.msc");
        let params = format!("\"{}\"", msc.to_string_lossy());
        shell_execute_system32_tool("mmc.exe", &params)
    }
    #[cfg(target_os = "macos")]
    {
        spawn_detached_and_reap(
            "/usr/bin/open",
            &["-a", "Disk Utility"],
            "open Disk Utility",
        )
    }
    #[cfg(target_os = "linux")]
    {
        for tool in [
            "/usr/bin/gnome-disks",
            "/usr/bin/partitionmanager",
            "/usr/bin/gparted",
        ] {
            if std::path::Path::new(tool).is_file() {
                return spawn_detached_and_reap(tool, &[], &format!("launch {tool}"));
            }
        }
        Err(
            "No graphical disk manager (gnome-disks, KDE Partition Manager, or gparted) was found."
                .into(),
        )
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Err("Disk Management shortcut is not supported on this OS.".into())
    }
}

#[tauri::command]
pub async fn set_fast_startup(enabled: bool) -> Result<FastStartupResult, String> {
    tokio::task::spawn_blocking(move || set_fast_startup_privileged(enabled))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn fix_uefi_boot_order(prefer_ubuntu: bool) -> Result<UefiBootOrderReport, String> {
    tokio::task::spawn_blocking(move || fix_uefi_boot_order_privileged(prefer_ubuntu))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn open_power_options() -> Result<(), String> {
    #[cfg(windows)]
    {
        launch_system32_tool(
            "control.exe",
            &[
                "/name",
                "Microsoft.PowerOptions",
                "/page",
                "pageGlobalSettings",
            ],
        )
    }
    #[cfg(not(windows))]
    {
        Err("Windows Power Options (powercfg.cpl) is only available on Windows hosts.".into())
    }
}

/// Open an official GoForLinux GitHub release page in the OS default browser.
///
/// Strictly allowlisted to `https://github.com/BeingNoAbility/GoForLinux/releases/` so the
/// desktop WebView can reliably launch the system browser without permitting arbitrary URLs.
#[tauri::command]
pub fn open_release_page(url: String) -> Result<(), String> {
    let safe_url = crate::commands::catalog::validate_official_release_url(&url)?;

    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::UI::Shell::{
            SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, ShellExecuteExW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let verb_w = encode_wide_nul("open");
        let url_w = encode_wide_nul(&safe_url);
        let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_FLAG_NO_UI;
        sei.lpVerb = verb_w.as_ptr();
        sei.lpFile = url_w.as_ptr();
        sei.nShow = SW_SHOWNORMAL;

        let ok = unsafe { ShellExecuteExW(&raw mut sei) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "Failed to open release page via ShellExecuteExW (Win32 error {err})"
            ));
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        spawn_detached_and_reap("/usr/bin/open", &[&safe_url], "open release page")
    }
    #[cfg(target_os = "linux")]
    {
        let launcher = if std::path::Path::new("/usr/bin/xdg-open").is_file() {
            "/usr/bin/xdg-open"
        } else {
            "xdg-open"
        };
        spawn_detached_and_reap(launcher, &[&safe_url], "open release page via xdg-open")
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = safe_url;
        Err("Opening external release URLs is not supported on this OS.".into())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticLogInfo {
    pub app_version: String,
    pub host_os: String,
    pub host_arch: String,
    pub log_path: String,
    pub log_tail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticBundleResult {
    pub dest_path: String,
    pub bytes_written: u64,
    pub log_path: String,
}

#[derive(Debug, Clone, Serialize)]
struct RedactedDiskSummary {
    disk_number: u32,
    model: String,
    size_bytes: u64,
    bus: String,
    removable: bool,
    is_ssd_like: Option<bool>,
    volume_count: usize,
}

#[tauri::command]
pub async fn get_diagnostic_log_info() -> Result<DiagnosticLogInfo, String> {
    tokio::task::spawn_blocking(|| {
        let (log_path, log_tail) = read_redacted_log_tail(32 * 1024);
        DiagnosticLogInfo {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            host_os: std::env::consts::OS.to_string(),
            host_arch: std::env::consts::ARCH.to_string(),
            log_path,
            log_tail,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

pub(crate) fn build_redacted_diagnostic_report(
    preflight: Option<HostPreflightReport>,
    usb_disks: Vec<gfl_platform::PhysicalDisk>,
    log_path: String,
    log_tail: String,
    frontend_context: Option<serde_json::Value>,
) -> serde_json::Value {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let redacted_disks: Vec<RedactedDiskSummary> = usb_disks
        .into_iter()
        .map(|d| RedactedDiskSummary {
            disk_number: d.disk_number,
            model: d.model,
            size_bytes: d.size_bytes,
            bus: format!("{:?}", d.bus),
            removable: d.removable,
            is_ssd_like: d.is_ssd_like,
            volume_count: d.volumes.len(),
        })
        .collect();

    let mut report = serde_json::json!({
        "schema_version": 1,
        "exported_at_unix_secs": now_secs,
        "app_version": env!("CARGO_PKG_VERSION"),
        "host": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "os_family": std::env::consts::FAMILY,
        },
        "log_path": log_path,
        "log_tail": log_tail,
        "preflight": preflight,
        "usb_disks": redacted_disks,
        "frontend_context": frontend_context.unwrap_or(serde_json::Value::Null),
    });
    redact_json_value(&mut report);
    report
}

#[tauri::command]
pub async fn export_diagnostic_bundle(
    dest_path: String,
    frontend_context: Option<serde_json::Value>,
) -> Result<DiagnosticBundleResult, String> {
    let trimmed = dest_path.trim().to_string();
    if trimmed.is_empty() {
        return Err("Destination path for diagnostic report is empty.".into());
    }
    tokio::task::spawn_blocking(move || {
        let (log_path, log_tail) = read_redacted_log_tail(64 * 1024);
        let preflight = Some(native_host_service().run_preflight_scan());
        let usb_disks = native_disk_service()
            .list_usb_disks(true)
            .unwrap_or_default();

        let report = build_redacted_diagnostic_report(
            preflight,
            usb_disks,
            log_path.clone(),
            log_tail,
            frontend_context,
        );
        let rendered = serde_json::to_string_pretty(&report)
            .map_err(|e| format!("Failed to serialize diagnostic bundle: {e}"))?;
        let dest = std::path::PathBuf::from(&trimmed);
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Failed to create directory `{}` for diagnostic report: {e}",
                    parent.display()
                )
            })?;
        }
        std::fs::write(&dest, format!("{rendered}\n")).map_err(|e| {
            format!(
                "Failed to write diagnostic report to `{}`: {e}",
                dest.display()
            )
        })?;
        let bytes_written = (rendered.len() + 1) as u64;
        tracing::info!(
            dest = %dest.display(),
            bytes = bytes_written,
            "Exported redacted diagnostic bundle"
        );
        Ok(DiagnosticBundleResult {
            dest_path: trimmed,
            bytes_written,
            log_path,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_bundle_redacts_secrets_and_preserves_valid_json_schema() {
        let ctx = serde_json::json!({
            "last_error": "proxy failed http://alice:TopSecret99@10.0.0.1:8080",
            "password": "MyPlainPassword!",
            "wifi_psk": "SuperSecretWifi",
            "password_hash": "$6$rounds=656000$abcdef12$1234567890abcdef1234567890abcdef",
            "auth_header": "Bearer ghp_supersecretvalue",
            "distro_id": "ubuntu-26.04-lts-desktop"
        });
        let report = build_redacted_diagnostic_report(
            None,
            Vec::new(),
            "/tmp/goforlinux.log".into(),
            "INFO started password=\"LeakInLog\" proxy=socks5h://bob:pw@127.0.0.1:1080".into(),
            Some(ctx),
        );
        let serialized = serde_json::to_string_pretty(&report).unwrap();
        let reparsed: serde_json::Value = serde_json::from_str(&serialized).unwrap();

        assert_eq!(reparsed["schema_version"], 1);
        assert_eq!(reparsed["app_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            reparsed["frontend_context"]["distro_id"],
            "ubuntu-26.04-lts-desktop"
        );
        assert_eq!(reparsed["frontend_context"]["password"], "[REDACTED]");
        assert_eq!(reparsed["frontend_context"]["wifi_psk"], "[REDACTED]");
        for secret in [
            "TopSecret99",
            "MyPlainPassword!",
            "SuperSecretWifi",
            "1234567890abcdef",
            "ghp_supersecretvalue",
            "LeakInLog",
            "bob:pw",
        ] {
            assert!(
                !serialized.contains(secret),
                "secret `{secret}` leaked in diagnostic report: {serialized}"
            );
        }
    }

    #[test]
    fn open_release_page_rejects_untrusted_urls() {
        for bad in [
            "",
            "https://evil.example/releases/tag/v1.0.0",
            "http://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0",
            "javascript:alert(1)",
            "file:///C:/Windows/System32/calc.exe",
            "https://github.com/BeingNoAbility/GoForLinux/releases/../../other/repo",
            "https://github.com/BeingNoAbility/GoForLinux/releases/%2e%2e/%2e%2e/other/repo",
            "https://github.com/BeingNoAbility/GoForLinux/releases/%2E%2E/other/repo",
            "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0?redirect=evil",
            "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0#frag",
            "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0&calc.exe",
            "https://github.com/BeingNoAbility/GoForLinux/releases/",
            "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0\" --flag",
            "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0\ncalc",
        ] {
            assert!(
                open_release_page(bad.to_string()).is_err(),
                "expected untrusted URL `{bad}` to be rejected"
            );
        }
    }

    #[test]
    fn export_diagnostic_bundle_writes_valid_redacted_file_with_real_host_probe() {
        let env_out = std::env::var_os("GFL_TEST_DIAG_EXPORT_PATH");
        let tmp_dir = if env_out.is_none() {
            Some(tempfile::tempdir().expect("create tempdir for diagnostic bundle test"))
        } else {
            None
        };
        let dest = match &env_out {
            Some(p) => std::path::PathBuf::from(p),
            None => tmp_dir
                .as_ref()
                .unwrap()
                .path()
                .join("gfl-diagnostic-bundle.json"),
        };

        let ctx = serde_json::json!({
            "last_error": "mirror probe failed via http://diaguser:DiagProxySecret42@10.0.0.1:8080",
            "password": "DiagPlainPassword99!",
            "wifi_psk": "DiagWifiPsk77!",
            "password_hash": "$6$rounds=656000$saltsalt$0123456789abcdef0123456789abcdef",
            "distro_id": "ubuntu-26.04-lts-desktop"
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build current-thread tokio runtime");
        let res = rt
            .block_on(export_diagnostic_bundle(
                dest.to_string_lossy().into_owned(),
                Some(ctx),
            ))
            .expect("export_diagnostic_bundle must succeed on real host");

        assert!(res.bytes_written > 100);
        let raw = std::fs::read_to_string(&dest).expect("read exported diagnostic bundle");
        let parsed: serde_json::Value =
            serde_json::from_str(&raw).expect("exported diagnostic bundle must be valid JSON");

        assert_eq!(parsed["schema_version"], 1);
        assert_eq!(parsed["app_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(parsed["host"]["os"], std::env::consts::OS);
        assert!(parsed["preflight"].is_object());
        assert!(parsed["usb_disks"].is_array());
        assert_eq!(
            parsed["frontend_context"]["distro_id"],
            "ubuntu-26.04-lts-desktop"
        );
        assert_eq!(parsed["frontend_context"]["password"], "[REDACTED]");
        assert_eq!(parsed["frontend_context"]["wifi_psk"], "[REDACTED]");
        for secret in [
            "DiagProxySecret42",
            "DiagPlainPassword99!",
            "DiagWifiPsk77!",
            "0123456789abcdef",
        ] {
            assert!(
                !raw.contains(secret),
                "secret `{secret}` leaked into exported diagnostic bundle"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn interactive_uac_open_disk_management_succeeds_in_medium_il() {
        // Opt-in only for interactive Session 1 Medium-IL Windows KVM verification (W3) so
        // headless CI runners do not spawn `mmc.exe`.
        if std::env::var_os("GFL_RUN_INTERACTIVE_UAC_TEST").is_none() {
            return;
        }
        match open_disk_management() {
            Ok(()) => {}
            Err(err) if err.contains("Administrator permission (UAC) was declined") => {}
            Err(err) => panic!("open_disk_management failed unexpectedly in Medium-IL: {err}"),
        }
    }
}
