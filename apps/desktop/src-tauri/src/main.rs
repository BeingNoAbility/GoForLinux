// Prevents an extra console window on Windows in release builds while still
// supporting `--gfl-helper` silent background invocation.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// On Linux Wayland sessions with an NVIDIA GPU, WebKitGTK's DMABUF renderer frequently renders
/// a blank/black window. Guard against this before Tauri initializes WebKitGTK unless the user
/// explicitly configured `WEBKIT_DISABLE_DMABUF_RENDERER`.
#[cfg(target_os = "linux")]
fn apply_linux_webkit_nvidia_wayland_guard() {
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_some()
        || std::env::var_os("WAYLAND_DISPLAY").is_none()
    {
        return;
    }
    let has_nvidia = std::fs::read_dir("/sys/bus/pci/devices")
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|ent| {
            std::fs::read_to_string(ent.path().join("vendor"))
                .ok()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("0x10de"))
        });
    if has_nvidia {
        // SAFETY: invoked at process startup on the main thread before any worker threads spawn.
        unsafe {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    apply_linux_webkit_nvidia_wayland_guard();

    if let Some(code) = goforlinux_desktop_lib::elevate::maybe_run_helper_from_env() {
        std::process::exit(code);
    }
    goforlinux_desktop_lib::run();
}
