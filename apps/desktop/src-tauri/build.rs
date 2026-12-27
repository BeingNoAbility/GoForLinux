fn main() {
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    // Cargo 1.100+ uses `build/<pkg>/<hash>/out` instead of `build/<pkg>-<hash>/out`,
    // whereas `tauri-build` 2.6.x walks 3 parents up from `OUT_DIR` when scanning for
    // `WebView2Loader.dll` on `windows-gnu` cross-builds. Ensure that build subdir exists
    // inside `target/` (never mutating the source tree).
    if target_env == "gnu"
        && let Ok(out_dir) = std::env::var("OUT_DIR")
        && let Some(legacy_target) = std::path::Path::new(&out_dir)
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
    {
        let _ = std::fs::create_dir_all(legacy_target.join("build"));
    }

    // `tauri-plugin-dialog` (`rfd`) imports `comctl32.dll!TaskDialogIndirect`, which only exists
    // in Common Controls v6. `tauri-build` embeds the v6 manifest only into `[[bin]]` targets
    // (`rustc-link-arg-bins`), leaving `cargo test --lib` executables without a manifest and
    // crashing at Windows loader time with `0xC0000139 (STATUS_ENTRYPOINT_NOT_FOUND)`.
    // Emit the v6 manifest via `rustc-link-arg` (and omit the duplicate manifest from `resource.lib`)
    // so both the desktop binary and every Windows unit/integration test binary load ComCtl32 v6.
    if target_os == "windows"
        && let Ok(out_dir) = std::env::var("OUT_DIR")
    {
        let out_path = std::path::PathBuf::from(out_dir);
        let manifest_path = out_path.join("comctl6.manifest");
        let manifest_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <!-- Windows 10 and Windows 11 -->
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}" />
      <!-- Windows 8.1 -->
      <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}" />
      <!-- Windows 8 -->
      <supportedOS Id="{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}" />
      <!-- Windows 7 -->
      <supportedOS Id="{35138b9a-5d96-4fbd-8e2d-a2440225f93a}" />
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
</assembly>
"#;
        std::fs::write(&manifest_path, manifest_xml).expect("write ComCtl32 v6 manifest");

        if target_env == "msvc" {
            println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
            println!(
                "cargo:rustc-link-arg=/MANIFESTINPUT:{}",
                manifest_path.display()
            );
            let attrs = tauri_build::Attributes::new()
                .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
            tauri_build::try_build(attrs).expect("failed to run tauri-build");
            return;
        }

        if target_env == "gnu" {
            let rc_path = out_path.join("comctl6_manifest.rc");
            let obj_path = out_path.join("comctl6_manifest.o");
            std::fs::write(&rc_path, "1 24 \"comctl6.manifest\"\n")
                .expect("write ComCtl32 v6 manifest rc");
            let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
            let windres_candidates: &[&str] = match arch.as_str() {
                "x86_64" => &["x86_64-w64-mingw32-windres", "windres"],
                "x86" => &["i686-w64-mingw32-windres", "windres"],
                _ => &["windres"],
            };
            let compiled = windres_candidates.iter().any(|bin| {
                std::process::Command::new(bin)
                    .current_dir(&out_path)
                    .args(["-i", "comctl6_manifest.rc", "-o", "comctl6_manifest.o"])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            });
            if compiled && obj_path.is_file() {
                println!("cargo:rustc-link-arg={}", obj_path.display());
                let attrs = tauri_build::Attributes::new()
                    .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
                tauri_build::try_build(attrs).expect("failed to run tauri-build");
                return;
            }
        }
    }

    // Icons are materialized cleanly ahead of time via `node apps/desktop/scripts/ensure-icons.mjs`
    // so `build.rs` stays strictly read-only on the source tree.
    tauri_build::build();
}
