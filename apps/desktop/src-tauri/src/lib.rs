//! GoForLinux Tauri v2 Desktop Application Backend.

pub mod commands;
pub mod elevate;
pub mod state;

use state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .try_init();

    if let Ok(exe) = std::env::current_exe() {
        let _ = gfl_platform_win::ensure_url_protocol_registered(&exe);
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::get_catalog,
            commands::get_startup_recipe,
            commands::ack_startup_recipe,
            commands::get_host_defaults,
            commands::get_host_preflight,
            commands::read_current_wifi,
            commands::read_current_wifi_detailed,
            commands::list_usb_disks,
            commands::benchmark_usb_disk,
            commands::restore_usb_disk,
            commands::export_recipe,
            commands::import_recipe,
            commands::run_speedtest,
            commands::flathub_search,
            commands::flathub_popular,
            commands::hash_password,
            commands::validate_intent,
            commands::preview_payload,
            commands::inspect_local_iso,
            commands::list_iso_cache,
            commands::delete_cached_iso,
            commands::inspect_offline_cache,
            commands::clear_offline_cache,
            commands::scan_ventoy_targets,
            commands::list_ventoy_recipes,
            commands::remove_ventoy_recipe,
            commands::open_disk_management,
            commands::open_power_options,
            commands::cancel_build,
            commands::execute_build,
        ])
        .run(tauri::generate_context!())
        .expect("error while running GoForLinux desktop wizard");
}
