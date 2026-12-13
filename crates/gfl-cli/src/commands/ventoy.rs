use std::path::PathBuf;

use gfl_adapter::{generate_payload, generate_payload_with_pinned_hashes};
use gfl_engine::ventoy::{delete_ventoy_recipe, export_ventoy_bundle_full, list_ventoy_recipes};
use gfl_schema::RemoteCatalog;
use gfl_usb::export_vm_seed_iso;

use crate::commands::CliError;
use crate::commands::download::resolve_cli_offline_cache;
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

pub async fn cmd_export_ventoy(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    out: PathBuf,
    image_path: Option<String>,
    replace_templates: bool,
    bundle_packages: bool,
    offline_cache_dir: Option<PathBuf>,
) -> Result<(), CliError> {
    let intent = load_intent(&intent_path)?;
    let _ = generate_payload(&intent, cat)?;
    let resolved =
        resolve_cli_offline_cache(&intent, cat, bundle_packages, offline_cache_dir).await?;
    let payload = generate_payload_with_pinned_hashes(&intent, cat, &resolved.pinned_direct_shas)?;
    let summary = export_ventoy_bundle_full(
        &payload,
        &out,
        image_path.as_deref(),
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
