use std::path::PathBuf;

use gfl_adapter::{generate_payload, generate_payload_with_pinned_hashes};
use gfl_engine::usb::{
    build_virtual_usb_image, flash_usb_direct, restore_usb_full_capacity, verify_usb_path_or_device,
};
use gfl_platform::native_disk_service;
use gfl_schema::{RemoteCatalog, VOLUME_LABEL};
use gfl_usb::write_to_directory;

use crate::commands::CliError;
use crate::commands::download::resolve_cli_offline_cache;
use crate::commands::recipe::load_intent;

pub async fn cmd_build_virtual_usb(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    iso: PathBuf,
    out: PathBuf,
    bundle_packages: bool,
    offline_cache_dir: Option<PathBuf>,
) -> Result<(), CliError> {
    let intent = load_intent(&intent_path)?;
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
    let payload = generate_payload_with_pinned_hashes(&intent, cat, &resolved.pinned_direct_shas)?;
    let (report, vrep) = build_virtual_usb_image(
        &iso,
        &payload,
        &out,
        resolved.stage_dir.as_deref(),
        &mut |_| {},
    )?;
    println!(
        "Built & verified UEFI {:?} virtual USB ({} files, {} verified hashes, {} MiB, GRUB: {:?}) -> {}",
        report.layout,
        report.files_written,
        vrep.verified_files_count,
        report.bytes_written >> 20,
        report.grub_cfgs_written,
        out.display()
    );
    Ok(())
}

pub fn cmd_write_dir(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    iso: PathBuf,
    dir: PathBuf,
) -> Result<(), CliError> {
    let intent = load_intent(&intent_path)?;
    let payload = generate_payload(&intent, cat)?;
    let report = write_to_directory(&iso, &payload, &dir, &mut |_| {})?;
    println!(
        "Populated {} ({} files, GRUB: {:?})",
        dir.display(),
        report.files_written,
        report.grub_cfgs_written
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn cmd_flash_usb(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    iso: PathBuf,
    disk: String,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<String>,
    bundle_packages: bool,
    offline_cache_dir: Option<PathBuf>,
    yes: bool,
) -> Result<(), CliError> {
    if !yes {
        return Err(CliError::Msg(
            "refusing to wipe disk without `--yes` confirmation flag".into(),
        ));
    }
    let intent = load_intent(&intent_path)?;
    let pre_payload = generate_payload(&intent, cat)?;
    gfl_usb::preflight_iso(&iso, &pre_payload, None)?;

    let resolved =
        resolve_cli_offline_cache(&intent, cat, bundle_packages, offline_cache_dir).await?;
    let payload = generate_payload_with_pinned_hashes(&intent, cat, &resolved.pinned_direct_shas)?;

    let svc = native_disk_service();
    let mut last_pct = 101u64;
    let res = flash_usb_direct(
        svc.as_ref(),
        &disk,
        &iso,
        &payload,
        allow_fixed_usb,
        expected_size,
        expected_serial.as_deref(),
        resolved.stage_dir.clone(),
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
        "Flashed & verified {} ({}, layout={:?}, {} files, {} verified hashes, GRUB: {:?})",
        res.disk_id,
        VOLUME_LABEL,
        res.write.layout,
        res.write.files_written,
        res.verified.verified_files_count,
        res.write.grub_cfgs_written
    );
    Ok(())
}

pub fn cmd_verify_usb(disk: String, allow_fixed_usb: bool, json: bool) -> Result<(), CliError> {
    let svc = native_disk_service();
    let report = verify_usb_path_or_device(svc.as_ref(), &disk, allow_fixed_usb)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "OK verified GoForLinux UEFI media `{}` (distro={}, layout={:?}, verified_files={}, GFLCACHE={})",
            disk,
            report.distro_id,
            report.layout,
            report.verified_files_count,
            report.has_offline_cache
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
