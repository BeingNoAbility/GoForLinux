//! GoForLinux headless CLI (`gfl`).
//!
//! Thin clap dispatcher over `gfl-engine` (shared with the Tauri desktop wizard), enabling
//! reproducible developer workflows, CI verification, `Linux To Go` portable SSD streaming,
//! and QEMU/OVMF UEFI install testing.

mod commands;

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use gfl_catalog::{CatalogStore, DEFAULT_CATALOG_URL, bundled_catalog};
use gfl_engine::default_catalog_cache_dir;
use gfl_mirror::build_client;
use gfl_schema::{ContainerRuntime, RegionProfile, is_valid_github_mirror_url};

use crate::commands::CliError;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ContainerRuntimeArg {
    None,
    PodmanRootless,
    Docker,
}

impl From<ContainerRuntimeArg> for ContainerRuntime {
    fn from(v: ContainerRuntimeArg) -> Self {
        match v {
            ContainerRuntimeArg::None => ContainerRuntime::None,
            ContainerRuntimeArg::PodmanRootless => ContainerRuntime::PodmanRootless,
            ContainerRuntimeArg::Docker => ContainerRuntime::Docker,
        }
    }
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
    about = "GoForLinux — Pre-Configured Linux UEFI Installer & Linux To Go Portable SSD Engine"
)]
struct Cli {
    /// Opt-in: refresh the signed catalog over HTTPS via `CatalogStore::default_trusted`
    /// instead of using the offline bundled catalog.
    #[arg(long, global = true)]
    refresh_catalog: bool,

    /// Optional HTTPS GitHub mirror/accelerator prefix (e.g. `https://gh-proxy.org`) for
    /// GitHub Releases / Pages fetches (or via `GFL_GITHUB_MIRROR` env var; Ed25519 Minisign &
    /// SHA-256 verification stay strictly enforced).
    #[arg(long, global = true)]
    github_mirror: Option<String>,

    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect distros, presets and curated apps in the catalog.
    Catalog {
        #[arg(long, value_enum, default_value = "global")]
        region: RegionArg,
        #[arg(long)]
        json: bool,
    },
    /// Verify a catalog JSON file's schema, Minisign signature, and optional live mirror/package URLs.
    VerifyCatalog {
        #[arg(long)]
        catalog: PathBuf,
        #[arg(long)]
        sig: Option<PathBuf>,
        /// Explicit Minisign public key(s) (`RW...` base64); defaults to the bundled trusted key ring when omitted.
        #[arg(long = "pubkey")]
        pubkeys: Vec<String>,
        /// Allow schema-only verification when no `.minisig` signature file is provided or present.
        #[arg(long)]
        allow_unsigned: bool,
        #[arg(long)]
        live: bool,
    },
    /// Generate an Ed25519 Minisign keypair (`.pub` + `0600` `.key`) for signing `catalog.v1.json`.
    #[cfg(feature = "maintainer-tools")]
    KeygenCatalog {
        #[arg(long)]
        out_pub: PathBuf,
        #[arg(long)]
        out_key: PathBuf,
        #[arg(long)]
        comment: Option<String>,
        #[arg(long)]
        force: bool,
    },
    /// Validate and sign a `catalog.v1.json` file with a Minisign secret key, producing `<catalog>.minisig`.
    #[cfg(feature = "maintainer-tools")]
    SignCatalog {
        #[arg(long)]
        catalog: PathBuf,
        #[arg(long)]
        secret_key: PathBuf,
        #[arg(long)]
        out_sig: Option<PathBuf>,
        #[arg(long)]
        set_generated_at: Option<String>,
        #[arg(long)]
        trusted_comment: Option<String>,
        #[arg(long)]
        untrusted_comment: Option<String>,
        #[arg(long)]
        verify_trusted_ring: bool,
    },
    /// Show locale, timezone, keyboard layout and region inferred from this machine.
    HostInfo {
        /// Opt-in: query the currently connected Wi-Fi profile.
        #[arg(long)]
        read_wifi: bool,
        /// Run the read-only hardware & dual-boot pre-flight readiness scan and print JSON.
        #[arg(long)]
        preflight: bool,
    },
    /// List removable USB/Thunderbolt drives eligible for flashing (Windows, Linux & macOS).
    Disks {
        /// Also list fixed external USB/Thunderbolt drives (HDD/SSD).
        #[arg(long)]
        include_fixed_usb: bool,
    },
    /// Run a non-destructive 4 KiB random-write qualification benchmark for Linux To Go.
    BenchmarkDisk {
        #[arg(long)]
        disk: String,
        #[arg(long)]
        allow_fixed_usb: bool,
        #[arg(long)]
        expected_size: Option<u64>,
        #[arg(long)]
        expected_serial: Option<String>,
        #[arg(long)]
        json: bool,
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
        /// Probe ONLY official upstream endpoints (skip third-party regional mirrors).
        #[arg(long)]
        no_mirrors: bool,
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
        #[arg(long)]
        password: Option<String>,
    },
    /// Initialize a valid `UserIntent` JSON from host defaults and an optional `.gfl.json` / `#r=` recipe.
    InitIntent {
        #[arg(long)]
        recipe: Option<String>,
        #[arg(long)]
        distro: Option<String>,
        #[arg(long, default_value = "linux")]
        user: String,
        #[arg(long)]
        display_name: Option<String>,
        #[arg(long)]
        hostname: Option<String>,
        #[arg(long)]
        password: Option<String>,
        #[arg(long = "ssh-key")]
        ssh_keys: Vec<PathBuf>,
        #[arg(long)]
        enable_ssh_server: bool,
        #[arg(long)]
        dev_toolchain: bool,
        #[arg(long, value_enum)]
        container_runtime: Option<ContainerRuntimeArg>,
        #[arg(long)]
        dotfiles_repo: Option<String>,
        #[arg(long)]
        allow_recipe_dotfiles: bool,
        #[arg(long, value_enum)]
        region: Option<RegionArg>,
        #[arg(long)]
        locale: Option<String>,
        #[arg(long)]
        timezone: Option<String>,
        #[arg(long)]
        keyboard: Option<String>,
        /// Use ONLY official upstream package/Flathub/ISO sources (disable third-party mirrors).
        #[arg(long)]
        no_mirrors: bool,
        #[arg(long)]
        out: PathBuf,
    },
    /// Validate an intent JSON and render all unattended files (or `GFLSEED` files in `linux_to_go` mode) into a directory.
    Generate {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Export a secret-free shareable setup recipe (`.gfl.json` or `#r=<base64url>`) from an intent JSON.
    RecipeExport {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        share_code: bool,
    },
    /// Import a `.gfl.json` recipe file or `#r=<base64url>` share code onto a base intent JSON.
    RecipeImport {
        #[arg(long)]
        recipe: String,
        #[arg(long)]
        base_intent: PathBuf,
        #[arg(long)]
        allow_dotfiles: bool,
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
        #[arg(long)]
        image_path: Option<String>,
        /// Copy the distro ISO (from `--iso` or auto-downloaded verified official ISO) onto the Ventoy drive.
        #[arg(long)]
        copy_iso: bool,
        /// Optional local ISO path used with `--copy-iso`.
        #[arg(long)]
        iso: Option<PathBuf>,
        #[arg(long)]
        replace_templates: bool,
        #[arg(long)]
        bundle_packages: bool,
        #[arg(long)]
        offline_cache_dir: Option<PathBuf>,
        /// Force official upstream sources only (ignore third-party mirrors).
        #[arg(long)]
        no_mirrors: bool,
    },
    /// List GoForLinux auto-install recipes registered in `<dir>/ventoy/ventoy.json`.
    VentoyList {
        #[arg(long)]
        dir: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Remove a registered GoForLinux auto-install recipe from `<dir>/ventoy/ventoy.json` and delete its template file.
    VentoyRemove {
        #[arg(long)]
        dir: PathBuf,
        #[arg(long)]
        template: String,
    },
    /// Pre-download direct `.deb`/`.rpm` packages and Flathub OSTree static deltas into a reusable `GFLCACHE` folder.
    PrefetchPackages {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Force official upstream Flathub/package sources only (ignore third-party mirrors).
        #[arg(long)]
        no_mirrors: bool,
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
        /// Download directly from the official upstream endpoint only.
        #[arg(long)]
        no_mirrors: bool,
    },
    /// Download an official `.raw.zst` Linux To Go Golden Portable SSD image with SHA-256 verification.
    DownloadTogo {
        #[arg(long)]
        distro: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, value_enum, default_value = "global")]
        region: RegionArg,
        #[arg(long, default_value = "UTC")]
        timezone: String,
        /// Download directly from the official upstream endpoint only.
        #[arg(long)]
        no_mirrors: bool,
    },
    /// Verify a local Linux ISO's UEFI x86_64 layout and optional official or pinned SHA-256 checksum.
    VerifyIso {
        #[arg(long)]
        iso: PathBuf,
        #[arg(long)]
        distro: Option<String>,
        #[arg(long)]
        sha256: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Build a rootless GPT UEFI disk image (`SingleFat32` or `DualEspIso9660`) for QEMU/OVMF or dd.
    BuildVirtualUsb {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        iso: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        bundle_packages: bool,
        #[arg(long)]
        offline_cache_dir: Option<PathBuf>,
        #[arg(long)]
        no_mirrors: bool,
    },
    /// Build a rootless `Linux To Go` GPT Portable SSD disk image (`.img`) from a `.raw.zst` / `.raw` / `.part00` golden image.
    BuildVirtualTogo {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        image: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 32)]
        size_gib: u64,
        #[arg(long)]
        bundle_packages: bool,
        #[arg(long)]
        offline_cache_dir: Option<PathBuf>,
        #[arg(long)]
        no_mirrors: bool,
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
    /// Stream a bootable GPT UEFI installer (`SingleFat32` or `DualEspIso9660` >= 4 GiB) onto a USB stick.
    FlashUsb {
        #[arg(long)]
        intent: PathBuf,
        /// Optional local official ISO; auto-downloads and SHA-256 verifies when omitted.
        #[arg(long)]
        iso: Option<PathBuf>,
        #[arg(long)]
        disk: String,
        #[arg(long)]
        allow_fixed_usb: bool,
        #[arg(long)]
        expected_size: Option<u64>,
        #[arg(long)]
        expected_serial: Option<String>,
        #[arg(long)]
        bundle_packages: bool,
        #[arg(long)]
        offline_cache_dir: Option<PathBuf>,
        /// Skip catalog SHA-256 verification for an explicitly supplied local `--iso` file.
        #[arg(long)]
        skip_checksum: bool,
        #[arg(long)]
        no_mirrors: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Stream a pre-installed `.raw.zst` Linux To Go Portable SSD Workstation onto a qualified USB 3.2 SSD / NVMe PSSD.
    FlashTogo {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        image: Option<PathBuf>,
        #[arg(long)]
        disk: String,
        #[arg(long)]
        allow_fixed_usb: bool,
        #[arg(long)]
        expected_size: Option<u64>,
        #[arg(long)]
        expected_serial: Option<String>,
        #[arg(long)]
        bundle_packages: bool,
        #[arg(long)]
        offline_cache_dir: Option<PathBuf>,
        /// Skip signed catalog SHA-256 verification for an explicitly supplied local `--image` archive.
        #[arg(long)]
        skip_checksum: bool,
        #[arg(long)]
        skip_speed_gate: bool,
        #[arg(long)]
        no_mirrors: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Verify a flashed GoForLinux UEFI USB stick or `.img` file against Primary/Backup GPT CRC-32s and `/gfl/flash-manifest.json`.
    VerifyUsb {
        #[arg(long)]
        disk: String,
        #[arg(long)]
        allow_fixed_usb: bool,
        #[arg(long)]
        json: bool,
    },
    /// Reclaim 100% of a USB drive's capacity as a single clean GPT partition (`FAT32` or `exFAT`).
    RestoreUsb {
        #[arg(long)]
        disk: String,
        #[arg(long, default_value = "USB_DRIVE")]
        label: String,
        #[arg(long)]
        allow_fixed_usb: bool,
        #[arg(long)]
        expected_size: Option<u64>,
        #[arg(long)]
        expected_serial: Option<String>,
        #[arg(long)]
        yes: bool,
    },
}

async fn run(cli: Cli) -> Result<(), CliError> {
    let raw_gm = cli
        .github_mirror
        .or_else(|| std::env::var("GFL_GITHUB_MIRROR").ok());
    let github_mirror = raw_gm
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.contains("{url}") {
                s.to_string()
            } else {
                s.trim_end_matches('/').to_string()
            }
        });
    if let Some(ref gm) = github_mirror
        && !is_valid_github_mirror_url(gm)
    {
        return Err(CliError::Msg(format!(
            "invalid `--github-mirror` URL `{}` (must be an HTTPS prefix e.g. `https://gh-proxy.org` or `{{url}}` template without credentials)",
            gfl_schema::redact_proxy_url_credentials(gm)
        )));
    }
    let cat = if cli.refresh_catalog {
        let loaded = CatalogStore::default_trusted(default_catalog_cache_dir())
            .load_with_mirror(
                &build_client(),
                Some(DEFAULT_CATALOG_URL),
                github_mirror.as_deref(),
            )
            .await;
        for w in &loaded.warnings {
            tracing::warn!("{w}");
        }
        loaded.catalog
    } else {
        bundled_catalog()
    };

    match cli.cmd {
        Command::Catalog { region, json } => {
            commands::catalog::cmd_catalog(&cat, region.into(), json)
        }
        Command::VerifyCatalog {
            catalog,
            sig,
            pubkeys,
            allow_unsigned,
            live,
        } => {
            commands::catalog::cmd_verify_catalog(catalog, sig, pubkeys, allow_unsigned, live).await
        }
        #[cfg(feature = "maintainer-tools")]
        Command::KeygenCatalog {
            out_pub,
            out_key,
            comment,
            force,
        } => commands::catalog::cmd_keygen_catalog(out_pub, out_key, comment, force),
        #[cfg(feature = "maintainer-tools")]
        Command::SignCatalog {
            catalog,
            secret_key,
            out_sig,
            set_generated_at,
            trusted_comment,
            untrusted_comment,
            verify_trusted_ring,
        } => commands::catalog::cmd_sign_catalog(
            catalog,
            secret_key,
            out_sig,
            set_generated_at,
            trusted_comment,
            untrusted_comment,
            verify_trusted_ring,
        ),
        Command::HostInfo {
            read_wifi,
            preflight,
        } => commands::system::cmd_host_info(read_wifi, preflight),
        Command::Disks { include_fixed_usb } => commands::system::cmd_disks(include_fixed_usb),
        Command::BenchmarkDisk {
            disk,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            json,
        } => commands::system::cmd_benchmark_disk(
            disk,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            json,
        ),
        Command::Speedtest {
            distro,
            region,
            timezone,
            timeout_ms,
            no_mirrors,
            json,
        } => {
            commands::download::cmd_speedtest(
                &cat,
                distro,
                region.into(),
                timezone,
                timeout_ms,
                !no_mirrors,
                json,
            )
            .await
        }
        Command::FlathubSearch { query, limit } => {
            commands::download::cmd_flathub_search(query, limit).await
        }
        Command::HashPassword { password } => commands::recipe::cmd_hash_password(password),
        Command::InitIntent {
            recipe,
            distro,
            user,
            display_name,
            hostname,
            password,
            ssh_keys,
            enable_ssh_server,
            dev_toolchain,
            container_runtime,
            dotfiles_repo,
            allow_recipe_dotfiles,
            region,
            locale,
            timezone,
            keyboard,
            no_mirrors,
            out,
        } => commands::recipe::cmd_init_intent(
            &cat,
            commands::recipe::InitIntentCliArgs {
                recipe,
                distro,
                user,
                display_name,
                hostname,
                password,
                ssh_keys,
                enable_ssh_server,
                dev_toolchain,
                container_runtime: container_runtime.map(Into::into),
                dotfiles_repo,
                allow_recipe_dotfiles,
                region: region.map(Into::into),
                locale,
                timezone,
                keyboard,
                use_mirrors: !no_mirrors,
                github_mirror,
                out,
            },
        ),
        Command::Generate { intent, out } => commands::recipe::cmd_generate(&cat, intent, out),
        Command::RecipeExport {
            intent,
            name,
            description,
            out,
            share_code,
        } => commands::recipe::cmd_recipe_export(&cat, intent, name, description, out, share_code),
        Command::RecipeImport {
            recipe,
            base_intent,
            allow_dotfiles,
            out,
        } => commands::recipe::cmd_recipe_import(&cat, recipe, base_intent, allow_dotfiles, out),
        Command::ExportVm { intent, out } => commands::ventoy::cmd_export_vm(&cat, intent, out),
        Command::ExportVentoy {
            intent,
            out,
            image_path,
            copy_iso,
            iso,
            replace_templates,
            bundle_packages,
            offline_cache_dir,
            no_mirrors,
        } => {
            commands::ventoy::cmd_export_ventoy(
                &cat,
                commands::ventoy::ExportVentoyCliArgs {
                    intent_path: intent,
                    out,
                    image_path,
                    copy_iso,
                    iso,
                    replace_templates,
                    bundle_packages,
                    offline_cache_dir,
                    use_mirrors: !no_mirrors,
                    github_mirror: github_mirror.as_deref(),
                },
            )
            .await
        }
        Command::VentoyList { dir, json } => commands::ventoy::cmd_ventoy_list(dir, json),
        Command::VentoyRemove { dir, template } => {
            commands::ventoy::cmd_ventoy_remove(dir, template)
        }
        Command::PrefetchPackages {
            intent,
            out,
            no_mirrors,
        } => commands::download::cmd_prefetch_packages(&cat, intent, out, !no_mirrors).await,
        Command::DownloadIso {
            distro,
            out,
            region,
            timezone,
            no_mirrors,
        } => {
            commands::download::cmd_download_iso(
                &cat,
                distro,
                out,
                region.into(),
                timezone,
                !no_mirrors,
                github_mirror.as_deref(),
            )
            .await
        }
        Command::DownloadTogo {
            distro,
            out,
            region,
            timezone,
            no_mirrors,
        } => {
            commands::download::cmd_download_togo(
                &cat,
                distro,
                out,
                region.into(),
                timezone,
                !no_mirrors,
                github_mirror.as_deref(),
            )
            .await
        }
        Command::VerifyIso {
            iso,
            distro,
            sha256,
            json,
        } => {
            commands::download::cmd_verify_iso(
                &cat,
                iso,
                distro,
                sha256,
                github_mirror.as_deref(),
                json,
            )
            .await
        }
        Command::BuildVirtualUsb {
            intent,
            iso,
            out,
            bundle_packages,
            offline_cache_dir,
            no_mirrors,
        } => {
            commands::usb::cmd_build_virtual_usb(
                &cat,
                intent,
                iso,
                out,
                bundle_packages,
                offline_cache_dir,
                !no_mirrors,
            )
            .await
        }
        Command::BuildVirtualTogo {
            intent,
            image,
            out,
            size_gib,
            bundle_packages,
            offline_cache_dir,
            no_mirrors,
        } => {
            commands::togo::cmd_build_virtual_togo(
                &cat,
                commands::togo::BuildVirtualTogoCliArgs {
                    intent_path: intent,
                    image,
                    out,
                    size_gib,
                    bundle_packages,
                    offline_cache_dir,
                    use_mirrors: !no_mirrors,
                },
            )
            .await
        }
        Command::WriteDir { intent, iso, dir } => {
            commands::usb::cmd_write_dir(&cat, intent, iso, dir)
        }
        Command::FlashUsb {
            intent,
            iso,
            disk,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            bundle_packages,
            offline_cache_dir,
            skip_checksum,
            no_mirrors,
            yes,
        } => {
            commands::usb::cmd_flash_usb(
                &cat,
                commands::usb::FlashUsbCliArgs {
                    intent_path: intent,
                    iso,
                    disk,
                    allow_fixed_usb,
                    expected_size,
                    expected_serial,
                    bundle_packages,
                    offline_cache_dir,
                    skip_checksum,
                    use_mirrors: !no_mirrors,
                    github_mirror: github_mirror.as_deref(),
                    yes,
                },
            )
            .await
        }
        Command::FlashTogo {
            intent,
            image,
            disk,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            bundle_packages,
            offline_cache_dir,
            skip_checksum,
            skip_speed_gate,
            no_mirrors,
            yes,
        } => {
            commands::togo::cmd_flash_togo(
                &cat,
                commands::togo::FlashTogoCliArgs {
                    intent_path: intent,
                    image,
                    disk,
                    allow_fixed_usb,
                    expected_size,
                    expected_serial,
                    bundle_packages,
                    offline_cache_dir,
                    skip_checksum,
                    skip_speed_gate,
                    use_mirrors: !no_mirrors,
                    github_mirror: github_mirror.as_deref(),
                    yes,
                },
            )
            .await
        }
        Command::VerifyUsb {
            disk,
            allow_fixed_usb,
            json,
        } => commands::usb::cmd_verify_usb(disk, allow_fixed_usb, json),
        Command::RestoreUsb {
            disk,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            yes,
        } => commands::usb::cmd_restore_usb(
            disk,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            yes,
        ),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use gfl_catalog::BUNDLED_CATALOG_JSON;
    use gfl_engine::catalog::{looks_like_html_payload, verify_catalog_offline};
    use gfl_engine::offline::collect_pinned_hashes_from_stage_dir;
    use gfl_engine::recipe::{InitIntentParams, build_initialized_intent, parse_recipe_arg};
    use gfl_schema::{
        ExperienceConfig, GflRecipe, IdentityConfig, LocalizationConfig, MirrorSelection,
        SafetyMode, SoftwareSelection, TargetConfig, UserIntent, hash_password_sha512,
    };

    fn sample_intent() -> UserIntent {
        UserIntent {
            schema_version: 1,
            target: TargetConfig {
                distro_id: "fedora-kde-45".to_string(),
                safety_mode: SafetyMode::FullWipeUnattended,
                include_live_entry: true,
            },
            identity: IdentityConfig {
                display_name: "Alex".to_string(),
                username: "alex".to_string(),
                password_sha512: hash_password_sha512("correct-horse-battery").unwrap(),
                hostname: "alex-linux".to_string(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
            },
            localization: LocalizationConfig {
                locale: "en_US.UTF-8".to_string(),
                timezone: "UTC".to_string(),
                keyboard_layout: "us".to_string(),
                keyboard_variant: None,
                region_profile: RegionProfile::Global,
            },
            network: Default::default(),
            mirrors: MirrorSelection {
                iso: vec!["https://mirrors.mit.edu/fedora/linux".to_string()],
                ..Default::default()
            },
            experience: ExperienceConfig::default(),
            software: SoftwareSelection {
                preset_ids: vec!["gaming".to_string()],
                curated_ids: vec!["vscode".to_string()],
                flatpak_ids: vec!["org.videolan.VLC".to_string()],
            },
            output: Default::default(),
        }
    }

    #[test]
    fn clap_cli_schema_is_valid_and_parses_subcommands() {
        Cli::command().debug_assert();

        let parsed = Cli::try_parse_from([
            "gfl",
            "verify-catalog",
            "--catalog",
            "catalog/catalog.v1.json",
            "--sig",
            "catalog/catalog.v1.json.minisig",
            "--live",
        ])
        .unwrap();
        assert!(matches!(
            parsed.cmd,
            Command::VerifyCatalog {
                live: true,
                allow_unsigned: false,
                ..
            }
        ));

        let restore = Cli::try_parse_from([
            "gfl",
            "--refresh-catalog",
            "restore-usb",
            "--disk",
            "PhysicalDrive2",
            "--yes",
        ])
        .unwrap();
        assert!(restore.refresh_catalog);
        assert!(matches!(restore.cmd, Command::RestoreUsb { yes: true, .. }));
    }

    #[test]
    fn collect_pinned_hashes_from_stage_dir_hashes_regular_direct_packages() {
        let cat = bundled_catalog();
        let intent = sample_intent();
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("direct")).unwrap();
        std::fs::write(tmp.path().join("direct/vscode.rpm"), b"RPM_PAYLOAD").unwrap();

        let pinned = collect_pinned_hashes_from_stage_dir(tmp.path(), &intent, &cat).unwrap();
        assert_eq!(pinned.get("vscode").map(String::len), Some(64));
    }

    #[test]
    fn verify_catalog_requires_signature_unless_allow_unsigned_is_set() {
        let tmp = tempfile::tempdir().unwrap();
        let tmp_json = tmp.path().join("catalog.json");
        std::fs::write(&tmp_json, BUNDLED_CATALOG_JSON).unwrap();

        assert!(verify_catalog_offline(&tmp_json, None, &[], false).is_err());
        let (parsed, sig_used) = verify_catalog_offline(&tmp_json, None, &[], true).unwrap();
        assert!(sig_used.is_none());
        assert_eq!(parsed.distros.len(), bundled_catalog().distros.len());
    }

    #[test]
    fn parse_recipe_arg_handles_share_codes_and_inline_json_and_clamps_safety() {
        let cat = bundled_catalog();
        let mut base = sample_intent();
        let exported = GflRecipe::from_intent(&base, Some("Gaming Deck".into()), None);
        let code = format!("#r={}", exported.to_share_code().unwrap());

        let from_code = parse_recipe_arg(&code, &cat).unwrap();
        assert_eq!(from_code, exported);

        from_code.apply_to_intent(&mut base);
        assert_eq!(base.target.safety_mode, SafetyMode::InteractiveStorage);
        assert_eq!(base.mirrors, MirrorSelection::default());
    }

    #[test]
    fn html_payload_detector_catches_html_headers_and_soft_404_bodies() {
        assert!(looks_like_html_payload(
            Some("text/html; charset=utf-8"),
            b"binary"
        ));
        assert!(looks_like_html_payload(
            Some("application/octet-stream"),
            b"  <!DOCTYPE html><html>"
        ));
        assert!(!looks_like_html_payload(
            Some("application/vnd.debian.binary-package"),
            b"!<arch>\ndebian-binary"
        ));
    }

    #[test]
    fn init_intent_overlays_recipe_and_validates_ssh_keys_and_dev_toolchain() {
        let cat = bundled_catalog();
        let base = sample_intent();
        let exported = GflRecipe::from_intent(&base, Some("Lab Workstation".into()), None);
        let share = format!("#r={}", exported.to_share_code().unwrap());

        let intent = build_initialized_intent(
            &cat,
            InitIntentParams {
                recipe_arg: Some(&share),
                allow_recipe_dotfiles: false,
                distro_override: None,
                user: "student",
                display_name: Some("Lab Student"),
                hostname: Some("lab-node-01"),
                plain_password: "cs101-password",
                ssh_authorized_keys: vec![
                    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl ta@lab"
                        .to_string(),
                ],
                enable_ssh_server: true,
                dev_toolchain: true,
                container_runtime: None,
                dotfiles_repo: None,
                region: None,
                locale: None,
                timezone: None,
                keyboard: None,
                use_mirrors: true,
                github_mirror: None,
            },
        )
        .unwrap();
        assert_eq!(intent.target.distro_id, "fedora-kde-45");
        assert_eq!(intent.target.safety_mode, SafetyMode::InteractiveStorage);
        assert_eq!(intent.identity.username, "student");
        assert!(intent.experience.dev_toolchain);
    }

    #[cfg(feature = "maintainer-tools")]
    #[test]
    fn keygen_sign_and_verify_catalog_roundtrip_and_atomic_0600_secret_key() {
        use crate::commands::catalog::{
            SignCatalogRequest, generate_catalog_keypair_files, sign_catalog_file,
        };
        use gfl_schema::RemoteCatalog;

        let dir = tempfile::tempdir().unwrap();
        let pub_path = dir.path().join("catalog.pub");
        let key_path = dir.path().join("catalog.key");
        let cat_path = dir.path().join("catalog.v1.json");
        std::fs::write(&cat_path, BUNDLED_CATALOG_JSON).unwrap();

        let pk_b64 = generate_catalog_keypair_files(
            &pub_path,
            &key_path,
            Some("test-rotation-key"),
            None,
            false,
        )
        .unwrap();
        assert!(pk_b64.starts_with("RW"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "secret key must be created with 0o600");
        }
        assert!(generate_catalog_keypair_files(&pub_path, &key_path, None, None, false).is_err());

        let (sig_path, signed_pk, verified) = sign_catalog_file(SignCatalogRequest {
            catalog_path: &cat_path,
            secret_key_path: &key_path,
            out_sig: None,
            set_generated_at: Some("2027-01-15T12:00:00Z"),
            trusted_comment: None,
            untrusted_comment: None,
            password: None,
            verify_trusted_ring: false,
        })
        .unwrap();
        let on_disk_cat: RemoteCatalog =
            serde_json::from_slice(&std::fs::read(&cat_path).unwrap()).unwrap();
        assert_eq!(on_disk_cat.distros.len(), 4);
        assert_eq!(signed_pk, pk_b64);
        assert_eq!(verified.generated_at, "2027-01-15T12:00:00Z");

        let (re_verified, used_sig) =
            verify_catalog_offline(&cat_path, Some(sig_path.clone()), &[pk_b64], false).unwrap();
        assert_eq!(re_verified.generated_at, "2027-01-15T12:00:00Z");
        assert_eq!(used_sig.as_deref(), Some(sig_path.as_path()));
        assert!(verify_catalog_offline(&cat_path, Some(sig_path), &[], false).is_err());
    }
}
