//! GoForLinux headless CLI (`gfl`).
//!
//! Drives the exact same Rust core engine that the Tauri desktop wizard will call, enabling
//! reproducible developer workflows, CI verification and QEMU/OVMF UEFI install testing.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use gfl_adapter::generate_payload;
use gfl_adapter::grub::render_grub_cfg;
use gfl_catalog::bundled_catalog;
use gfl_catalog::flathub::FlathubClient;
use gfl_download::{
    DownloadEvent, DownloadOptions, download_iso_with_fallback, resolve_expected_sha256,
};
use gfl_mirror::{ProbeConfig, build_client, rank_pool};
use gfl_platform_win::{native_disk_service, native_host_service};
use gfl_schema::{
    RegionProfile, RemoteCatalog, UserIntent, VOLUME_LABEL, hash_password_sha512, region_tags,
};
use gfl_usb::{build_virtual_usb, export_ventoy_bundle, export_vm_seed_iso, write_to_directory};
use thiserror::Error;

#[derive(Debug, Error)]
enum CliError {
    #[error("{0}")]
    Msg(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    CatalogLookup(#[from] gfl_schema::CatalogLookupError),
    #[error(transparent)]
    Catalog(#[from] gfl_catalog::CatalogError),
    #[error(transparent)]
    Adapter(#[from] gfl_adapter::AdapterError),
    #[error(transparent)]
    Download(#[from] gfl_download::DownloadError),
    #[error(transparent)]
    Usb(#[from] gfl_usb::UsbError),
    #[error(transparent)]
    Platform(#[from] gfl_platform_win::PlatformError),
    #[error(transparent)]
    Validation(#[from] gfl_schema::ValidationError),
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum RegionArg {
    Global,
    Cn,
    Jp,
    Kr,
}

impl From<RegionArg> for RegionProfile {
    fn from(r: RegionArg) -> Self {
        match r {
            RegionArg::Global => RegionProfile::Global,
            RegionArg::Cn => RegionProfile::Cn,
            RegionArg::Jp => RegionProfile::Jp,
            RegionArg::Kr => RegionProfile::Kr,
        }
    }
}

#[derive(Parser)]
#[command(
    name = "gfl",
    version,
    about = "GoForLinux — Raspberry Pi Imager for PCs (headless engine CLI)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect distros, presets and curated apps in the bundled catalog.
    Catalog {
        #[arg(long, value_enum, default_value = "global")]
        region: RegionArg,
        #[arg(long)]
        json: bool,
    },
    /// Show locale, timezone, keyboard layout and region inferred from this machine.
    HostInfo {
        /// Opt-in: query the currently connected Wi-Fi profile (Windows WLAN API).
        #[arg(long)]
        read_wifi: bool,
    },
    /// List removable USB drives eligible for flashing (Windows).
    Disks {
        /// Also list fixed external USB drives (HDD/SSD).
        #[arg(long)]
        include_fixed_usb: bool,
    },
    /// Concurrently probe ISO, package, RPM Fusion and Flathub mirror pools.
    Speedtest {
        #[arg(long)]
        distro: String,
        #[arg(long, value_enum, default_value = "global")]
        region: RegionArg,
        #[arg(long, default_value = "UTC")]
        timezone: String,
        #[arg(long, default_value_t = 2500)]
        timeout_ms: u64,
        #[arg(long)]
        json: bool,
    },
    /// Search Flathub's public catalog (`POST /api/v2/search`).
    FlathubSearch {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Hash a plain-text password to Linux SHA-512 crypt (`$6$...`).
    HashPassword {
        /// Plain-text password (omit to read one line from stdin).
        #[arg(long)]
        password: Option<String>,
    },
    /// Validate an intent JSON and render all unattended files + preview grub.cfg into a directory.
    Generate {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Export a tiny CIDATA / OEMDRV seed ISO for VM testing alongside an official ISO.
    ExportVm {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Export a `ventoy/ventoy.json` + template bundle for an existing Ventoy stick.
    ExportVentoy {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Download an official ISO using the fastest mirror with fallback and SHA-256 verification.
    DownloadIso {
        #[arg(long)]
        distro: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, value_enum, default_value = "global")]
        region: RegionArg,
        #[arg(long, default_value = "UTC")]
        timezone: String,
    },
    /// Build a rootless GPT + FAT32 UEFI disk image (`GOFORLINUX`) for QEMU/OVMF or dd.
    BuildVirtualUsb {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        iso: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Extract an official ISO + GoForLinux overlay into an already mounted FAT32 volume directory.
    WriteDir {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        iso: PathBuf,
        #[arg(long)]
        dir: PathBuf,
    },
    /// Format a Windows USB stick (GPT + FAT32) and write the preconfigured installer.
    FlashUsb {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        iso: PathBuf,
        #[arg(long)]
        disk: String,
        #[arg(long)]
        allow_fixed_usb: bool,
        /// Required confirmation acknowledging the target USB drive will be erased.
        #[arg(long)]
        yes: bool,
    },
}

fn load_intent(path: &Path) -> Result<UserIntent, CliError> {
    let raw = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&raw)?)
}

fn print_catalog(
    cat: &RemoteCatalog,
    region: RegionProfile,
    as_json: bool,
) -> Result<(), CliError> {
    if as_json {
        println!("{}", serde_json::to_string_pretty(cat)?);
        return Ok(());
    }
    println!(
        "GoForLinux Catalog (schema v{}, generated {})",
        cat.schema_version, cat.generated_at
    );
    println!("\nDistributions:");
    for d in &cat.distros {
        let badge = d
            .scene_badge_i18n
            .get("en")
            .map(String::as_str)
            .unwrap_or("");
        println!(
            "  - {:<26} {:<28} ({:.2} GiB)  {}",
            d.id,
            d.name,
            d.iso.size_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
            badge
        );
    }
    println!("\nCurated presets for region `{}`:", region.as_str());
    for p in cat.presets_for_region(region) {
        let name = p.name_i18n.get("en").map(String::as_str).unwrap_or(&p.id);
        println!(
            "  - {:<12} {} (native: {:?}, flatpak: {:?})",
            p.id, name, p.curated_ids, p.flatpak_ids
        );
    }
    println!("\nCurated apps for region `{}`:", region.as_str());
    for a in cat.apps_for_region(region) {
        println!("  - {:<12} {:<24} [{}]", a.id, a.name, a.category);
    }
    Ok(())
}

async fn run(cli: Cli) -> Result<(), CliError> {
    let cat = bundled_catalog();
    match cli.cmd {
        Command::Catalog { region, json } => print_catalog(&cat, region.into(), json)?,
        Command::HostInfo { read_wifi } => {
            let host = native_host_service();
            let defaults = host.detect_host_defaults();
            println!("{}", serde_json::to_string_pretty(&defaults)?);
            if read_wifi {
                match host.read_current_wifi()? {
                    Some(w) => println!(
                        "Active Wi-Fi: ssid={:?}, secured={}, hidden={}",
                        w.ssid,
                        w.psk.is_some(),
                        w.hidden
                    ),
                    None => println!("Active Wi-Fi: none detected"),
                }
            }
        }
        Command::Disks { include_fixed_usb } => {
            let disks = native_disk_service().list_usb_disks(include_fixed_usb)?;
            println!("{}", serde_json::to_string_pretty(&disks)?);
        }
        Command::Speedtest {
            distro,
            region,
            timezone,
            timeout_ms,
            json,
        } => {
            let spec = cat.distro(&distro)?;
            let tags = region_tags(region.into(), &timezone);
            let client = build_client();
            let cfg = ProbeConfig {
                timeout: Duration::from_millis(timeout_ms),
                ..Default::default()
            };
            let mut pool_specs: Vec<(&str, &str, Option<&str>)> = vec![
                (
                    "iso",
                    spec.pools.iso.as_str(),
                    Some(spec.iso.relative_path.as_str()),
                ),
                ("pkg", spec.pools.pkg.as_str(), None),
                ("flathub", spec.pools.flathub.as_str(), None),
            ];
            if let Some(rf) = spec.pools.rpmfusion.as_deref() {
                pool_specs.push(("rpmfusion", rf, None));
            }
            let mut reports = Vec::new();
            for (role, pool_id, override_probe) in pool_specs {
                let pool = cat.pool(spec, pool_id)?;
                let report = rank_pool(&client, pool_id, pool, override_probe, &tags, &cfg).await;
                if !json {
                    println!("\n[{role}] pool={pool_id} tags={tags:?}");
                    for r in &report.results {
                        if r.reachable {
                            println!(
                                "  OK   score={:5.1}  ttfb={:4}ms  bw={:>8}  {} ({})",
                                r.score,
                                r.ttfb_ms.unwrap_or(0),
                                r.throughput_kbps
                                    .map(|k| format!("{k} KB/s"))
                                    .unwrap_or_else(|| "-".into()),
                                r.name,
                                r.base_url
                            );
                        } else {
                            println!(
                                "  FAIL {} ({}) — {}",
                                r.name,
                                r.base_url,
                                r.error.as_deref().unwrap_or("unreachable")
                            );
                        }
                    }
                    println!("  Fallback chain: {:?}", report.ordered_fallback_urls);
                }
                reports.push(report);
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&reports)?);
            }
        }
        Command::FlathubSearch { query, limit } => {
            let fh = FlathubClient::new(build_client());
            let cards = fh.search(&query, limit).await?;
            for c in cards {
                let verified = if c.verified { " [verified]" } else { "" };
                println!("{:<36} {}{} — {}", c.app_id, c.name, verified, c.summary);
            }
        }
        Command::HashPassword { password } => {
            let plain = match password {
                Some(p) => p,
                None => {
                    let mut buf = String::new();
                    std::io::stdin().read_to_string(&mut buf)?;
                    buf.trim_end_matches(['\r', '\n']).to_string()
                }
            };
            println!("{}", hash_password_sha512(&plain)?);
        }
        Command::Generate { intent, out } => {
            let intent = load_intent(&intent)?;
            let payload = generate_payload(&intent, &cat)?;
            std::fs::create_dir_all(&out)?;
            for f in &payload.overlay_files {
                let dest = f.path.split('/').fold(out.clone(), |acc, c| acc.join(c));
                if let Some(p) = dest.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::write(&dest, &f.contents)?;
            }
            // Also write a preview grub.cfg (rendered from adapter defaults).
            let grub = render_grub_cfg(&payload.boot_menu, None, None);
            let grub_path = payload.boot_menu.grub_cfg_paths[0]
                .split('/')
                .fold(out.clone(), |acc, c| acc.join(c));
            if let Some(p) = grub_path.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(&grub_path, grub)?;
            println!(
                "Generated {} overlay files + preview {} for {} -> {}",
                payload.overlay_files.len(),
                payload.boot_menu.grub_cfg_paths[0],
                payload.distro_id,
                out.display()
            );
        }
        Command::ExportVm { intent, out } => {
            let intent = load_intent(&intent)?;
            let payload = generate_payload(&intent, &cat)?;
            export_vm_seed_iso(&payload, &out)?;
            println!(
                "Exported VM seed ISO ({}) -> {} (kernel args: {})",
                payload.vm_seed_label,
                out.display(),
                payload.vm_seed_kernel_args.join(" ")
            );
        }
        Command::ExportVentoy { intent, out } => {
            let intent = load_intent(&intent)?;
            let payload = generate_payload(&intent, &cat)?;
            let files = export_ventoy_bundle(&payload, &out)?;
            println!(
                "Exported Ventoy bundle ({} files) -> {}",
                files.len(),
                out.display()
            );
        }
        Command::DownloadIso {
            distro,
            out,
            region,
            timezone,
        } => {
            let spec = cat.distro(&distro)?;
            let client = build_client();
            let tags = region_tags(region.into(), &timezone);
            let iso_pool = cat.pool(spec, &spec.pools.iso)?;
            let report = rank_pool(
                &client,
                &spec.pools.iso,
                iso_pool,
                Some(&spec.iso.relative_path),
                &tags,
                &ProbeConfig::default(),
            )
            .await;
            let expected = resolve_expected_sha256(&client, &spec.iso).await?;
            tracing::info!(mirrors = ?report.ordered_fallback_urls, expected, "starting ISO download");
            let mut last_pct = 101u64;
            let path = download_iso_with_fallback(
                &client,
                &spec.iso,
                &report.ordered_fallback_urls,
                &out,
                &expected,
                &DownloadOptions::default(),
                |ev| match ev {
                    DownloadEvent::MirrorStarted { url, resume_from } => {
                        eprintln!("-> {url} (resume from {resume_from} bytes)");
                    }
                    DownloadEvent::Progress { downloaded, total } if total > 0 => {
                        let pct = (downloaded * 100) / total;
                        if pct != last_pct && pct % 5 == 0 {
                            eprintln!("   {pct}% ({} / {} MiB)", downloaded >> 20, total >> 20);
                            last_pct = pct;
                        }
                    }
                    DownloadEvent::MirrorFailed { url, reason } => {
                        eprintln!("!! {url}: {reason}");
                    }
                    DownloadEvent::Verified { sha256 } => {
                        eprintln!("OK verified SHA-256: {sha256}");
                    }
                    _ => {}
                },
            )
            .await?;
            println!("Saved verified ISO -> {}", path.display());
        }
        Command::BuildVirtualUsb { intent, iso, out } => {
            let intent = load_intent(&intent)?;
            let payload = generate_payload(&intent, &cat)?;
            let report = build_virtual_usb(&iso, &payload, &out, &mut |_| {})?;
            println!(
                "Built UEFI GPT+FAT32 virtual USB ({} files, {} MiB, GRUB: {:?}) -> {}",
                report.files_written,
                report.bytes_written >> 20,
                report.grub_cfgs_written,
                out.display()
            );
        }
        Command::WriteDir { intent, iso, dir } => {
            let intent = load_intent(&intent)?;
            let payload = generate_payload(&intent, &cat)?;
            let report = write_to_directory(&iso, &payload, &dir, &mut |_| {})?;
            println!(
                "Populated {} ({} files, GRUB: {:?})",
                dir.display(),
                report.files_written,
                report.grub_cfgs_written
            );
        }
        Command::FlashUsb {
            intent,
            iso,
            disk,
            allow_fixed_usb,
            yes,
        } => {
            if !yes {
                return Err(CliError::Msg(
                    "refusing to wipe disk without `--yes` confirmation flag".into(),
                ));
            }
            let intent = load_intent(&intent)?;
            let payload = generate_payload(&intent, &cat)?;
            let formatted =
                native_disk_service().format_usb_gpt_fat32(&disk, VOLUME_LABEL, allow_fixed_usb)?;
            let report = write_to_directory(&iso, &payload, &formatted.mount_root, &mut |_| {})?;
            println!(
                "Flashed {} -> {} ({} files, GRUB: {:?})",
                formatted.disk_id,
                formatted.mount_root.display(),
                report.files_written,
                report.grub_cfgs_written
            );
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_target(false)
        .init();
    let cli = Cli::parse();
    if let Err(e) = run(cli).await {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
