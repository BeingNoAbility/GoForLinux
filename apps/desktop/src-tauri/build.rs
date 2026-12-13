fn main() {
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");

    // Cargo 1.100+ uses `build/<pkg>/<hash>/out` instead of `build/<pkg>-<hash>/out`,
    // whereas `tauri-build` 2.6.x walks 3 parents up from `OUT_DIR` when scanning for
    // `WebView2Loader.dll` on `windows-gnu` cross-builds. Ensure that build subdir exists
    // inside `target/` (never mutating the source tree).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
        && let Ok(out_dir) = std::env::var("OUT_DIR")
        && let Some(legacy_target) = std::path::Path::new(&out_dir)
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
    {
        let _ = std::fs::create_dir_all(legacy_target.join("build"));
    }

    // Icons are materialized cleanly ahead of time via `node apps/desktop/scripts/ensure-icons.mjs`
    // so `build.rs` stays strictly read-only on the source tree.
    tauri_build::build();
}
