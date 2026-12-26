use std::path::PathBuf;

use gfl_adapter::generate_payload;
use gfl_engine::download::{
    CatalogDownloadRequest, download_distro_iso, verify_local_iso_detailed,
};
use gfl_engine::usb::{
    UsbFlashSpec, build_virtual_usb_image_cancellable, flash_raw_iso_passthrough,
    flash_usb_direct_cancellable, restore_usb_full_capacity, verify_usb_path_or_device,
};
use gfl_engine::{build_http_client_for_proxy, default_cache_root};
use gfl_platform::native_disk_service;
use gfl_schema::{RemoteCatalog, SEED_VOLUME_LABEL};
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
        "Exported VM seed ISO ({}, args: {}) -> {}",
        payload.vm_seed_label,
        payload.vm_seed_kernel_args.join(" "),
        out.display()
    );
    Ok(())
}

pub async fn cmd_build_virtual_usb(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    iso: PathBuf,
    out: PathBuf,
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
    let resolved =
        resolve_cli_offline_cache(&intent, cat, bundle_packages, offline_cache_dir).await?;
    let payload = generate_payload(&intent, cat)?;
    let (report, vrep) = build_virtual_usb_image_cancellable(
        &iso,
        &payload,
        &out,
        None,
        resolved.stage_dir.clone(),
        None,
        &mut |_| {},
    )?;
    println!(
        "Built & verified UEFI {:?} virtual USB ({} files, {} verified hashes, {} MiB) -> {}",
        report.layout,
        report.files_written,
        vrep.verified_files_count,
        report.bytes_written >> 20,
        out.display()
    );
    Ok(())
}

pub struct FlashUsbCliArgs {
    pub intent_path: PathBuf,
    pub iso: Option<PathBuf>,
    pub disk: String,
    pub allow_fixed_usb: bool,
    pub expected_size: Option<u64>,
    pub expected_serial: Option<String>,
    pub bundle_packages: bool,
    pub offline_cache_dir: Option<PathBuf>,
    pub skip_checksum: bool,
    pub use_mirrors: bool,
    pub yes: bool,
}

pub async fn cmd_flash_usb(cat: &RemoteCatalog, args: FlashUsbCliArgs) -> Result<(), CliError> {
    if !args.yes {
        return Err(CliError::Msg(
            "refusing to wipe disk without `--yes` confirmation flag".into(),
        ));
    }
    let mut intent = load_intent(&args.intent_path)?;
    if !args.use_mirrors {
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
    let iso_path = match args.iso {
        Some(local_p) => {
            if !args.skip_checksum {
                verify_local_iso_detailed(
                    &client,
                    cat,
                    &local_p,
                    Some(&intent.target.distro_id),
                    None,
                    false,
                )
                .await?;
            }
            local_p
        }
        None => {
            let spec = cat.distro(&intent.target.distro_id)?;
            let cache_dest = default_cache_root().join("isos").join(&spec.iso.filename);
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
                    cancel: None,
                },
                make_cli_download_logger(),
            )
            .await?;
            dl_path
        }
    };

    let resolved =
        resolve_cli_offline_cache(&intent, cat, args.bundle_packages, args.offline_cache_dir)
            .await?;
    let payload = generate_payload(&intent, cat)?;

    let svc = native_disk_service();
    let mut last_pct = 101u64;
    let res = flash_usb_direct_cancellable(
        svc.as_ref(),
        UsbFlashSpec {
            disk_id: &args.disk,
            iso: &iso_path,
            payload: &payload,
            allow_fixed_usb: args.allow_fixed_usb,
            expected_size: args.expected_size,
            expected_serial: args.expected_serial.as_deref(),
            efi_binaries: None,
            offline_cache_dir: resolved.stage_dir.clone(),
            cancel: None,
        },
        &mut |p| {
            if let Some(pct) = (p.bytes_done * 100).checked_div(p.bytes_total)
                && pct != last_pct
                && pct.is_multiple_of(10)
            {
                eprintln!("   writing USB: {pct}% ({})", p.current);
                last_pct = pct;
            }
        },
    )?;
    println!(
        "Flashed & verified {} ({}, layout={:?}, {} files, {} verified hashes)",
        res.disk_id,
        SEED_VOLUME_LABEL,
        res.write.layout,
        res.write.files_written,
        res.verified.verified_files_count,
    );
    Ok(())
}

pub fn cmd_flash_raw_iso(
    iso: PathBuf,
    disk: String,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<String>,
    yes: bool,
) -> Result<(), CliError> {
    if !yes {
        return Err(CliError::Msg(
            "refusing to wipe disk without `--yes` confirmation flag".into(),
        ));
    }
    let svc = native_disk_service();
    let mut last_pct = 101u64;
    let (canon_id, rep) = flash_raw_iso_passthrough(
        svc.as_ref(),
        gfl_engine::usb::RawIsoFlashSpec {
            disk_id: &disk,
            iso: &iso,
            allow_fixed_usb,
            expected_size,
            expected_serial: expected_serial.as_deref(),
            cancel: None,
        },
        &mut |p| {
            if let Some(pct) = (p.bytes_done * 100).checked_div(p.bytes_total)
                && pct != last_pct
                && pct.is_multiple_of(10)
            {
                eprintln!("   raw ISO pass-through: {pct}% ({})", p.current);
                last_pct = pct;
            }
        },
    )?;
    println!(
        "Flashed & verified raw ISO pass-through -> {} ({} MiB, sha256={})",
        canon_id,
        rep.iso_size_bytes >> 20,
        rep.iso_sha256
    );
    Ok(())
}

pub fn cmd_verify_usb(disk: String, allow_fixed_usb: bool, json: bool) -> Result<(), CliError> {
    let svc = native_disk_service();
    let r = verify_usb_path_or_device(svc.as_ref(), &disk, allow_fixed_usb)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&r)?);
    } else {
        println!(
            "OK verified GoForLinux GPT 3-Partition USB `{}` (distro={}, iso_sha256={}.., verified_files={}, GFL_VAULT_cache={})",
            disk,
            r.distro_id,
            &r.iso_sha256[..12],
            r.verified_files_count,
            r.has_offline_cache
        );
    }
    Ok(())
}

pub fn cmd_restore_usb(
    disk: String,
    label: String,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<String>,
    yes: bool,
) -> Result<(), CliError> {
    if !yes {
        return Err(CliError::Msg(
            "refusing to wipe disk without `--yes` confirmation flag".into(),
        ));
    }
    let svc = native_disk_service();
    let restored = restore_usb_full_capacity(
        svc.as_ref(),
        &disk,
        &label,
        allow_fixed_usb,
        expected_size,
        expected_serial.as_deref(),
    )?;
    println!(
        "Restored {} -> {} ({}, label={}, {:.2} GiB)",
        restored.disk_id,
        restored.mount_root.display(),
        restored.filesystem,
        restored.volume_label,
        restored.size_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    );
    Ok(())
}
