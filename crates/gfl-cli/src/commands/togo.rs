use std::path::PathBuf;

use gfl_adapter::generate_togo_seed_files;
use gfl_engine::default_cache_root;
use gfl_engine::download::download_togo_image;
use gfl_engine::usb::{build_virtual_togo_image, flash_togo_direct};
use gfl_mirror::build_client;
use gfl_platform::native_disk_service;
use gfl_schema::RemoteCatalog;
use gfl_usb::TOGO_ROOT_LABEL;

use crate::commands::CliError;
use crate::commands::download::{make_cli_download_logger, resolve_cli_offline_cache};
use crate::commands::recipe::load_intent;

#[allow(clippy::too_many_arguments)]
pub async fn cmd_build_virtual_togo(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    image: PathBuf,
    out: PathBuf,
    size_gib: u64,
    bundle_packages: bool,
    offline_cache_dir: Option<PathBuf>,
    use_mirrors: bool,
) -> Result<(), CliError> {
    let mut intent = load_intent(&intent_path)?;
    if !use_mirrors {
        intent.mirrors.use_mirrors = false;
    }
    if let Err(errs) = intent.validate() {
        return Err(CliError::Msg(
            errs.into_iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }
    let spec = cat.distro(&intent.target.distro_id)?;
    let resolved =
        resolve_cli_offline_cache(&intent, cat, bundle_packages, offline_cache_dir).await?;
    let seed_files = generate_togo_seed_files(&intent, spec, cat, &resolved.pinned_direct_shas)?;
    let report = build_virtual_togo_image(
        &image,
        &seed_files,
        &out,
        size_gib,
        resolved.stage_dir.clone(),
        None,
        &mut |_| {},
    )?;
    println!(
        "Built virtual Linux To Go Portable SSD ({:.1} GiB expanded {}, {} seed files, GFLCACHE={}) -> {}",
        report.expanded_root_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
        TOGO_ROOT_LABEL,
        seed_files.len(),
        report.has_offline_cache,
        out.display()
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn cmd_flash_togo(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    image: Option<PathBuf>,
    disk: String,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<String>,
    bundle_packages: bool,
    offline_cache_dir: Option<PathBuf>,
    skip_speed_gate: bool,
    use_mirrors: bool,
    github_mirror: Option<&str>,
    yes: bool,
) -> Result<(), CliError> {
    if !yes {
        return Err(CliError::Msg(
            "refusing to wipe USB SSD without `--yes` confirmation flag".into(),
        ));
    }
    let mut intent = load_intent(&intent_path)?;
    if !use_mirrors {
        intent.mirrors.use_mirrors = false;
    }
    if let Err(errs) = intent.validate() {
        return Err(CliError::Msg(
            errs.into_iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }
    let spec = cat.distro(&intent.target.distro_id)?.clone();
    let effective_gm = github_mirror.or(intent.network.github_mirror.as_deref());

    let (image_path, expected_zst_sha) = match image {
        Some(local_p) => {
            if !local_p.exists() {
                return Err(CliError::Msg(format!(
                    "Linux To Go image `{}` does not exist",
                    local_p.display()
                )));
            }
            (local_p, None)
        }
        None => {
            let tg = spec.togo.as_ref().ok_or_else(|| {
                CliError::Msg(format!(
                    "distro `{}` has no catalog To-Go image; pass `--image <local.raw.zst>`",
                    spec.id
                ))
            })?;
            let cache_dest = default_cache_root().join("isos").join(&tg.filename);
            let client = build_client();
            let (dl_path, sha) = download_togo_image(
                &client,
                cat,
                &spec.id,
                &cache_dest,
                intent.localization.region_profile,
                &intent.localization.timezone,
                intent.mirrors.use_mirrors,
                effective_gm,
                None,
                make_cli_download_logger(),
            )
            .await?;
            (dl_path, Some(sha))
        }
    };

    let resolved =
        resolve_cli_offline_cache(&intent, cat, bundle_packages, offline_cache_dir).await?;
    let seed_files = generate_togo_seed_files(&intent, &spec, cat, &resolved.pinned_direct_shas)?;

    let svc = native_disk_service();
    let mut last_pct = 101u64;
    let res = flash_togo_direct(
        svc.as_ref(),
        &disk,
        &image_path,
        &seed_files,
        expected_zst_sha,
        allow_fixed_usb,
        expected_size,
        expected_serial.as_deref(),
        resolved.stage_dir.clone(),
        skip_speed_gate,
        None,
        &mut |p| {
            if let Some(pct) = (p.bytes_done * 100).checked_div(p.bytes_total)
                && pct != last_pct
                && pct.is_multiple_of(10)
            {
                eprintln!("   streaming Linux To Go: {pct}% ({})", p.current);
                last_pct = pct;
            }
        },
    )?;
    println!(
        "Streamed Linux To Go Portable SSD on {} ({:.1} GiB expanded {}, {} seed files, GFLCACHE={})",
        res.disk_id,
        res.write.expanded_root_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
        TOGO_ROOT_LABEL,
        seed_files.len(),
        res.write.has_offline_cache
    );
    Ok(())
}
