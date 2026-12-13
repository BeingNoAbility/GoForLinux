//! Host OS defaults, hardware pre-flight scan, Wi-Fi import, and OS system utility launchers.

use gfl_platform::{HostDefaults, HostPreflightReport, WifiImportOutcome, native_host_service};
use serde::Serialize;

use crate::elevate::{read_wifi_detailed_privileged, read_wifi_privileged};

#[derive(Debug, Clone, Serialize)]
pub struct HostInfoResponse {
    #[serde(flatten)]
    pub defaults: HostDefaults,
    pub host_os: &'static str,
    pub supports_usb_flashing: bool,
    pub supports_wifi_import: bool,
}

#[tauri::command]
pub fn get_host_defaults() -> HostInfoResponse {
    let defaults = native_host_service().detect_host_defaults();
    HostInfoResponse {
        defaults,
        host_os: std::env::consts::OS,
        supports_usb_flashing: cfg!(any(windows, target_os = "linux", target_os = "macos")),
        supports_wifi_import: cfg!(windows),
    }
}

#[tauri::command]
pub async fn get_host_preflight() -> Result<HostPreflightReport, String> {
    tokio::task::spawn_blocking(|| native_host_service().run_preflight_scan())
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
fn launch_system32_tool(exe: &str, args: &[&str]) -> Result<(), String> {
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let path = std::path::PathBuf::from(sys_root)
        .join("System32")
        .join(exe);
    std::process::Command::new(&path)
        .args(args)
        .spawn()
        .map_err(|e| format!("Failed to open `{}`: {e}", path.display()))?;
    Ok(())
}

#[tauri::command]
pub fn open_disk_management() -> Result<(), String> {
    #[cfg(windows)]
    {
        launch_system32_tool("mmc.exe", &["diskmgmt.msc"])
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .args(["-a", "Disk Utility"])
            .spawn()
            .map_err(|e| format!("Failed to open Disk Utility: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        for tool in [
            "/usr/bin/gnome-disks",
            "/usr/bin/partitionmanager",
            "/usr/bin/gparted",
        ] {
            if std::path::Path::new(tool).is_file() {
                std::process::Command::new(tool)
                    .spawn()
                    .map_err(|e| format!("Failed to launch {tool}: {e}"))?;
                return Ok(());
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
