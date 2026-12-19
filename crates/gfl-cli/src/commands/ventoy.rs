use std::path::PathBuf;

use gfl_adapter::{generate_payload, generate_payload_with_pinned_hashes};
use gfl_engine::default_cache_root;
use gfl_engine::download::{CatalogDownloadRequest, download_distro_iso};
use gfl_engine::usb::copy_file_cancellable;
use gfl_engine::ventoy::{delete_ventoy_recipe, export_ventoy_bundle_full, list_ventoy_recipes};
use gfl_mirror::build_client;
use gfl_schema::RemoteCatalog;
use gfl_usb::export_vm_seed_iso;

use crate::commands::CliError;
use crate::commands::download::{make_cli_download_logger, resolve_cli_offline_cache};
use crate::commands::recipe::load_intent;

pub fn cmd_export_vm(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    out: PathBuf,
) -> Result<(), CliError> {
    let intent = load_intent(&intent_path)?;
    let payload = generate_payload(&intent, cat)?;
    export_vm_seed_iso(&payload, &out)?;
    println!(
        "Exported VM seed ISO ({}) -> {} (kernel args: {})",
        payload.vm_seed_label,
        out.display(),
        payload.vm_seed_kernel_args.join(" ")
    );
    Ok(())
}

pub struct ExportVentoyCliArgs<'a> {
    pub intent_path: PathBuf,
    pub out: PathBuf,
    pub image_path: Option<String>,
    pub copy_iso: bool,
    pub iso: Option<PathBuf>,
    pub replace_templates: bool,
    pub bundle_packages: bool,
    pub offline_cache_dir: Option<PathBuf>,
    pub use_mirrors: bool,
    pub github_mirror: Option<&'a str>,
}

pub async fn cmd_export_ventoy(
    cat: &RemoteCatalog,
    args: ExportVentoyCliArgs<'_>,
) -> Result<(), CliError> {
    let ExportVentoyCliArgs {
        intent_path,
        out,
        image_path,
        copy_iso,
        iso,
        replace_templates,
        bundle_packages,
        offline_cache_dir,
        use_mirrors,
        github_mirror,
    } = args;
    let mut intent = load_intent(&intent_path)?;
    if !use_mirrors {
        intent.mirrors.use_mirrors = false;
    }
    let _ = generate_payload(&intent, cat)?;
    let spec = cat.distro(&intent.target.distro_id)?;

    let mut effective_image_path = image_path;
    if copy_iso || iso.is_some() {
        let effective_gm = github_mirror.or(intent.network.github_mirror.as_deref());
        let src_iso = match iso {
            Some(local_p) => local_p,
            None => {
                let cache_dest = default_cache_root().join("isos").join(&spec.iso.filename);
                let client = build_client();
                let (dl_path, _sha) = download_distro_iso(
                    &client,
                    &CatalogDownloadRequest {
                        cat,
                        distro_id: &spec.id,
                        out: &cache_dest,
                        region: intent.localization.region_profile,
                        timezone: &intent.localization.timezone,
                        preferred_mirrors: &intent.mirrors.iso,
                        use_mirrors: intent.mirrors.use_mirrors,
                        github_mirror: effective_gm,
                        cancel: None,
                    },
                    make_cli_download_logger(),
                )
                .await?;
                dl_path
            }
        };
        let iso_name = src_iso
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&spec.iso.filename)
            .to_string();
        let dest_iso = out.join(&iso_name);
        let mut last_pct = 101u64;
        copy_file_cancellable(&src_iso, &dest_iso, None, |done, total| {
            if let Some(pct) = (done * 100).checked_div(total)
                && pct != last_pct
                && pct.is_multiple_of(10)
            {
                eprintln!("   copying ISO to Ventoy drive: {pct}%");
                last_pct = pct;
            }
        })?;
        if effective_image_path.is_none() {
            effective_image_path = Some(format!("/{iso_name}"));
        }
    }

    let resolved =
        resolve_cli_offline_cache(&intent, cat, bundle_packages, offline_cache_dir).await?;
    let payload = generate_payload_with_pinned_hashes(&intent, cat, &resolved.pinned_direct_shas)?;
    let summary = export_ventoy_bundle_full(
        &payload,
        &out,
        effective_image_path.as_deref(),
        replace_templates,
        resolved.stage_dir.as_deref(),
    )?;
    println!(
        "Exported Ventoy bundle ({} files, +{} offline cached files) -> {}",
        summary.bundle_files_written.len(),
        summary.offline_cache_files_written,
        out.display()
    );
    Ok(())
}

pub fn cmd_ventoy_list(dir: PathBuf, json: bool) -> Result<(), CliError> {
    let recipes = list_ventoy_recipes(&dir)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&recipes)?);
    } else if recipes.is_empty() {
        println!(
            "No GoForLinux auto-install recipes registered in {}/ventoy/ventoy.json",
            dir.display()
        );
    } else {
        for r in recipes {
            let iso_state = if r.iso_exists_on_drive {
                "ISO OK"
            } else {
                "ISO MISSING"
            };
            println!(
                "  - {:<36} [{}] image={} profile={}",
                r.template_path, iso_state, r.image, r.profile_label
            );
        }
    }
    Ok(())
}

pub fn cmd_ventoy_remove(dir: PathBuf, template: String) -> Result<(), CliError> {
    let removed = delete_ventoy_recipe(&dir, &template)?;
    if removed {
        println!("Removed Ventoy recipe `{template}` from {}", dir.display());
        Ok(())
    } else {
        Err(CliError::Msg(format!(
            "Ventoy recipe `{template}` not found under {}",
            dir.display()
        )))
    }
}
