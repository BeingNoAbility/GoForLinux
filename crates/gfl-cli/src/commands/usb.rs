use std::collections::BTreeMap;
use std::path::PathBuf;

use gfl_adapter::{PayloadGenOptions, generate_payload_with_options};
use gfl_engine::download::{
    CatalogDownloadRequest, EfiAcquireRequest, acquire_paired_ubuntu_efi_binaries,
    download_distro_iso, verify_local_iso_detailed,
};
use gfl_engine::usb::{
    UsbFlashSpec, build_virtual_usb_image_with_options, flash_raw_iso_passthrough,
    flash_usb_direct_cancellable, restore_usb_full_capacity,
    verify_usb_path_or_device_with_progress,
};
use gfl_engine::{build_http_client_for_proxy, default_cache_root};
use gfl_platform::native_disk_service;
use gfl_schema::{RemoteCatalog, SEED_VOLUME_LABEL};
use gfl_usb::{UsbWriteOptions, export_vm_seed_iso};

use crate::commands::CliError;
use crate::commands::download::{make_cli_download_logger, resolve_cli_offline_cache};
use crate::commands::recipe::{load_intent, resolve_secrets_passphrase};

fn make_cli_write_logger(write_label: &'static str) -> impl FnMut(gfl_usb::WriteProgress) {
    let mut last_pct = 101u64;
    let mut verifying = false;
    move |p| {
        if let Some(pct) = (p.bytes_done * 100).checked_div(p.bytes_total) {
            if !verifying && last_pct <= 100 && pct < last_pct {
                verifying = true;
                last_pct = 101;
            }
            if pct != last_pct && pct.is_multiple_of(10) {
                let phase = if verifying {
                    "verifying readback"
                } else {
                    write_label
                };
                let item = p.current.trim();
                let detail = if item.is_empty() {
                    if pct == 100 { "done" } else { "streaming" }
                } else {
                    item
                };
                eprintln!("   {phase}: {pct}% ({detail})");
                last_pct = pct;
            }
        }
    }
}

pub fn cmd_export_vm(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    out: PathBuf,
    secrets_passphrase_file: Option<PathBuf>,
) -> Result<(), CliError> {
    let intent = load_intent(&intent_path)?;
    let passphrase = resolve_secrets_passphrase(secrets_passphrase_file.as_deref())?;
    let payload = generate_payload_with_options(
        &intent,
        cat,
        &PayloadGenOptions {
            secrets_passphrase: passphrase.as_deref().map(String::as_str),
            vault_sha256: BTreeMap::new(),
            l2g_seed_override: None,
        },
    )?;
    export_vm_seed_iso(&payload, &out)?;
    println!(
        "Exported VM seed ISO ({}, args: {}) -> {}",
        payload.vm_seed_label,
        payload.vm_seed_kernel_args.join(" "),
        out.display()
    );
    Ok(())
}

pub struct BuildVirtualUsbCliArgs {
    pub intent_path: PathBuf,
    pub iso: PathBuf,
    pub out: PathBuf,
    pub bundle_packages: bool,
    pub offline_cache_dir: Option<PathBuf>,
    pub secrets_passphrase_file: Option<PathBuf>,
    pub virtual_disk_gib: Option<u64>,
    pub use_mirrors: bool,
}

pub async fn cmd_build_virtual_usb(
    cat: &RemoteCatalog,
    args: BuildVirtualUsbCliArgs,
) -> Result<(), CliError> {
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
    let passphrase = resolve_secrets_passphrase(args.secrets_passphrase_file.as_deref())?;
    let client = build_http_client_for_proxy(&intent.network.proxy)?;
    let spec = cat.distro(&intent.target.distro_id)?;
    let efi_cache_dir = default_cache_root().join("isos");
    let paired_efi = acquire_paired_ubuntu_efi_binaries(
        &client,
        &EfiAcquireRequest {
            cat,
            spec,
            cache_dir: Some(&efi_cache_dir),
            region: intent.localization.region_profile,
            timezone: &intent.localization.timezone,
            preferred_pkg_mirrors: &intent.mirrors.pkg,
            use_mirrors: intent.mirrors.use_mirrors,
        },
    )
    .await?;
    let resolved = resolve_cli_offline_cache(
        &intent,
        cat,
        Some(&args.iso),
        args.bundle_packages,
        args.offline_cache_dir,
    )
    .await?;
    let vault_sha256 = resolved
        .manifest
        .as_ref()
        .map(|m| m.vault_sha256.clone())
        .unwrap_or_default();
    let payload = generate_payload_with_options(
        &intent,
        cat,
        &PayloadGenOptions {
            secrets_passphrase: passphrase.as_deref().map(String::as_str),
            vault_sha256,
            l2g_seed_override: None,
        },
    )?;
    let virtual_bytes = args
        .virtual_disk_gib
        .map(|g| g.saturating_mul(1024 * 1024 * 1024));
    let opts = UsbWriteOptions {
        efi_binaries: Some(paired_efi),
        offline_cache_dir: resolved.stage_dir.clone(),
        cancel: None,
        l2g_min_disk_bytes_override: virtual_bytes,
        l2g_virtual_disk_bytes: virtual_bytes,
    };
    let mut progress = make_cli_write_logger("building virtual USB");
    let (report, vrep) =
        build_virtual_usb_image_with_options(&args.iso, &payload, &args.out, opts, &mut progress)?;
    println!(
        "Built & verified UEFI {:?} virtual USB ({} files, {} verified hashes, {} MiB) -> {}",
        report.layout,
        report.files_written,
        vrep.verified_files_count,
        report.bytes_written >> 20,
        args.out.display()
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
    pub secrets_passphrase_file: Option<PathBuf>,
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

    let spec = cat.distro(&intent.target.distro_id)?;
    let efi_cache_dir = default_cache_root().join("isos");
    let paired_efi = acquire_paired_ubuntu_efi_binaries(
        &client,
        &EfiAcquireRequest {
            cat,
            spec,
            cache_dir: Some(&efi_cache_dir),
            region: intent.localization.region_profile,
            timezone: &intent.localization.timezone,
            preferred_pkg_mirrors: &intent.mirrors.pkg,
            use_mirrors: intent.mirrors.use_mirrors,
        },
    )
    .await?;
    let resolved = resolve_cli_offline_cache(
        &intent,
        cat,
        Some(&iso_path),
        args.bundle_packages,
        args.offline_cache_dir,
    )
    .await?;
    let passphrase = resolve_secrets_passphrase(args.secrets_passphrase_file.as_deref())?;
    let vault_sha256 = resolved
        .manifest
        .as_ref()
        .map(|m| m.vault_sha256.clone())
        .unwrap_or_default();
    let payload = generate_payload_with_options(
        &intent,
        cat,
        &PayloadGenOptions {
            secrets_passphrase: passphrase.as_deref().map(String::as_str),
            vault_sha256,
            l2g_seed_override: None,
        },
    )?;

    let svc = native_disk_service();
    let mut progress = make_cli_write_logger("writing USB");
    let res = flash_usb_direct_cancellable(
        svc.as_ref(),
        UsbFlashSpec {
            disk_id: &args.disk,
            iso: &iso_path,
            payload: &payload,
            allow_fixed_usb: args.allow_fixed_usb,
            expected_size: args.expected_size,
            expected_serial: args.expected_serial.as_deref(),
            efi_binaries: Some(paired_efi),
            offline_cache_dir: resolved.stage_dir.clone(),
            cancel: None,
        },
        &mut progress,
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
    let mut progress = make_cli_write_logger("raw ISO pass-through");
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
        &mut progress,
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
    let r = if json {
        verify_usb_path_or_device_with_progress(svc.as_ref(), &disk, allow_fixed_usb, &mut |_| {})?
    } else {
        eprintln!("Verifying `{disk}` (read-only GPT + SHA-256 check)...");
        let mut progress = make_cli_write_logger("verifying readback");
        verify_usb_path_or_device_with_progress(
            svc.as_ref(),
            &disk,
            allow_fixed_usb,
            &mut progress,
        )?
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&r)?);
    } else {
        println!(
            "OK verified GoForLinux {:?} USB `{}` (distro={}, iso_sha256={}.., verified_files={}, GFL_VAULT_cache={})",
            r.layout,
            disk,
            r.distro_id,
            r.iso_sha256.get(..12).unwrap_or(&r.iso_sha256),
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
