use std::path::PathBuf;

use gfl_adapter::generate_togo_seed_files;
use gfl_catalog::TRUSTED_CHECKSUM_PUBKEYS;
use gfl_download::resolve_expected_sha256_verified_with_mirror;
use gfl_engine::download::{
    CatalogDownloadRequest, download_togo_image, should_require_checksum_signature,
    togo_as_iso_spec,
};
use gfl_engine::usb::{ToGoFlashSpec, build_virtual_togo_image, flash_togo_direct};
use gfl_engine::{build_http_client_for_proxy, default_cache_root};
use gfl_platform::native_disk_service;
use gfl_schema::RemoteCatalog;
use gfl_usb::TOGO_ROOT_LABEL;

use crate::commands::CliError;
use crate::commands::download::{make_cli_download_logger, resolve_cli_offline_cache};
use crate::commands::recipe::load_intent;

pub struct BuildVirtualTogoCliArgs {
    pub intent_path: PathBuf,
    pub image: PathBuf,
    pub out: PathBuf,
    pub size_gib: u64,
    pub bundle_packages: bool,
    pub offline_cache_dir: Option<PathBuf>,
    pub use_mirrors: bool,
}

pub struct FlashTogoCliArgs<'a> {
    pub intent_path: PathBuf,
    pub image: Option<PathBuf>,
    pub disk: String,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<String>,
    pub bundle_packages: bool,
    pub offline_cache_dir: Option<PathBuf>,
    pub skip_checksum: bool,
    pub skip_speed_gate: bool,
    pub use_mirrors: bool,
    pub github_mirror: Option<&'a str>,
    pub yes: bool,
}

pub async fn cmd_build_virtual_togo(
    cat: &RemoteCatalog,
    args: BuildVirtualTogoCliArgs,
) -> Result<(), CliError> {
    let BuildVirtualTogoCliArgs {
        intent_path,
        image,
        out,
        size_gib,
        bundle_packages,
        offline_cache_dir,
        use_mirrors,
    } = args;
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

pub async fn cmd_flash_togo(
    cat: &RemoteCatalog,
    args: FlashTogoCliArgs<'_>,
) -> Result<(), CliError> {
    let FlashTogoCliArgs {
        intent_path,
        image,
        disk,
        allow_fixed_usb,
        expected_size,
        expected_serial,
        bundle_packages,
        offline_cache_dir,
        skip_checksum,
        skip_speed_gate,
        use_mirrors,
        github_mirror,
        yes,
    } = args;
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
    let client = build_http_client_for_proxy(&intent.network.proxy)?;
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
            let expected = if !skip_checksum
                && let Some(tg) = spec.togo.as_ref()
                && local_p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(".zst") || n.contains(".raw.zst.part"))
            {
                let iso_spec = togo_as_iso_spec(tg);
                let require_sig = should_require_checksum_signature(&iso_spec);
                Some(
                    resolve_expected_sha256_verified_with_mirror(
                        &client,
                        &iso_spec,
                        TRUSTED_CHECKSUM_PUBKEYS,
                        require_sig,
                        effective_gm,
                    )
                    .await?,
                )
            } else {
                None
            };
            (local_p, expected)
        }
        None => {
            let tg = spec.togo.as_ref().ok_or_else(|| {
                CliError::Msg(format!(
                    "distro `{}` has no catalog To-Go image; pass `--image <local.raw.zst>`",
                    spec.id
                ))
            })?;
            let cache_dest = default_cache_root().join("isos").join(&tg.filename);
            let (dl_path, sha) = download_togo_image(
                &client,
                &CatalogDownloadRequest {
                    cat,
                    distro_id: &spec.id,
                    out: &cache_dest,
                    region: intent.localization.region_profile,
                    timezone: &intent.localization.timezone,
                    preferred_mirrors: &[],
                    use_mirrors: intent.mirrors.use_mirrors,
                    github_mirror: effective_gm,
                    cancel: None,
                },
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
        ToGoFlashSpec {
            disk_id: &disk,
            image_path: &image_path,
            seed_files: &seed_files,
            expected_compressed_sha256: expected_zst_sha,
            allow_fixed_usb,
            expected_size,
            expected_serial: expected_serial.as_deref(),
            offline_cache_dir: resolved.stage_dir.clone(),
            skip_speed_gate,
            cancel: None,
        },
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
