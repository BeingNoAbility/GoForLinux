// Prevents an extra console window on Windows in release builds while still
// supporting `--gfl-helper` silent background invocation.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Some(code) = goforlinux_desktop_lib::elevate::maybe_run_helper_from_env() {
        std::process::exit(code);
    }
    goforlinux_desktop_lib::run();
}
