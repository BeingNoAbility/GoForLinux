//! GoForLinux Tauri v2 Desktop Application Backend.

pub mod commands;
pub mod elevate;
pub mod logging;
pub mod state;

use state::AppState;
use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    logging::init_logging();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        "GoForLinux desktop application started"
    );

    if let Ok(exe) = std::env::current_exe() {
        let _ = gfl_platform::ensure_url_protocol_registered(&exe);
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // Forward incoming `goforlinux://recipe?r=...` deep links to the running instance
            // and raise the main window to the foreground.
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let st = handle.state::<AppState>();
                let cat = st.catalog.read().await.catalog.clone();
                let parsed = tokio::task::spawn_blocking(move || {
                    commands::catalog::extract_startup_recipe_from_args(argv.iter().skip(1), &cat)
                })
                .await
                .ok()
                .flatten();
                if let Some(recipe) = parsed {
                    *st.pending_deep_link_recipe.lock().await = Some(recipe.clone());
                    let _ = handle.emit("gfl:deep-link-recipe", &recipe);
                }
            });
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::catalog::get_catalog,
            commands::catalog::get_startup_recipe,
            commands::catalog::ack_startup_recipe,
            commands::host::get_host_defaults,
            commands::host::get_host_preflight,
            commands::host::read_current_wifi,
            commands::host::read_current_wifi_detailed,
            commands::disk::list_usb_disks,
            commands::disk::benchmark_usb_disk,
            commands::disk::restore_usb_disk,
            commands::catalog::export_recipe,
            commands::catalog::import_recipe,
            commands::catalog::run_speedtest,
            commands::catalog::flathub_search,
            commands::catalog::hash_password,
            commands::catalog::validate_intent,
            commands::catalog::preview_payload,
            commands::disk::inspect_local_iso,
            commands::disk::inspect_local_togo_image,
            commands::disk::list_iso_cache,
            commands::disk::delete_cached_iso,
            commands::disk::inspect_offline_cache,
            commands::disk::clear_offline_cache,
            commands::ventoy::scan_ventoy_targets,
            commands::ventoy::list_ventoy_recipes,
            commands::ventoy::remove_ventoy_recipe,
            commands::host::open_disk_management,
            commands::host::open_power_options,
            commands::host::open_release_page,
            commands::host::get_diagnostic_log_info,
            commands::host::export_diagnostic_bundle,
            commands::catalog::check_app_update,
            commands::build::cancel_build,
            commands::build::execute_build,
        ])
        .build(tauri::generate_context!())
        .expect("error while building GoForLinux desktop wizard")
        .run(|app_handle, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = event {
                let raw_urls: Vec<String> = urls.into_iter().map(|u| u.to_string()).collect();
                if let Some(window) = app_handle.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
                let handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let st = handle.state::<AppState>();
                    let cat = st.catalog.read().await.catalog.clone();
                    let parsed = tokio::task::spawn_blocking(move || {
                        commands::catalog::extract_startup_recipe_from_args(raw_urls.iter(), &cat)
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some(recipe) = parsed {
                        *st.pending_deep_link_recipe.lock().await = Some(recipe.clone());
                        let _ = handle.emit("gfl:deep-link-recipe", &recipe);
                    }
                });
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app_handle, event);
        });
}
