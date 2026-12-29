//! GoForLinux headless CLI (`gfl`).
//!
//! Thin clap dispatcher over `gfl-engine` (shared with the Tauri desktop app) for reproducible
//! developer workflows, CI catalog verification, GPT 3-Partition USB flashing, Tier-2 Raw ISO
//! Pass-Through flashing, and QEMU/OVMF / Hyper-V verification.

mod commands;

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use gfl_catalog::{CatalogStore, DEFAULT_CATALOG_URL, bundled_catalog};
use gfl_engine::default_catalog_cache_dir;
use gfl_mirror::build_client;
use gfl_schema::{ContainerRuntime, OutputMode, RegionProfile};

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
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum InitModeArg {
    /// Ready-to-use GPT 3-Partition UEFI installer USB (default).
    UsbInstaller,
    /// Portable persistent GPT 4-Partition Linux To Go external SSD (>=64 GiB).
    LinuxToGo,
}

impl From<InitModeArg> for OutputMode {
    fn from(m: InitModeArg) -> Self {
        match m {
            InitModeArg::UsbInstaller => OutputMode::UsbUefi,
            InitModeArg::LinuxToGo => OutputMode::LinuxToGo,
        }
    }
}

impl From<RegionArg> for RegionProfile {
    fn from(r: RegionArg) -> Self {
        match r {
            RegionArg::Global => RegionProfile::Global,
            RegionArg::Cn => RegionProfile::Cn,
        }
    }
}

#[derive(Parser)]
#[command(
    name = "gfl",
    version,
    about = "GoForLinux — Pre-Configured Ubuntu 26.04 LTS UEFI Installer & Verified Flasher"
)]
struct Cli {
    /// Opt-in: refresh the signed catalog over HTTPS via `CatalogStore::default_trusted`
    /// instead of using the offline bundled catalog.
    #[arg(long, global = true)]
    refresh_catalog: bool,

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
    /// Verify a catalog JSON file's schema, Minisign signature, and optional live mirror/ISO/Flathub health.
    VerifyCatalog {
        #[arg(long)]
        catalog: PathBuf,
        #[arg(long)]
        sig: Option<PathBuf>,
        #[arg(long = "pubkey")]
        pubkeys: Vec<String>,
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
        #[arg(long)]
        read_wifi: bool,
        #[arg(long)]
        preflight: bool,
    },
    /// List removable USB/Thunderbolt drives eligible for flashing.
    Disks {
        #[arg(long)]
        include_fixed_usb: bool,
    },
    /// Concurrently probe ISO, APT, and Flathub mirror pools.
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
    /// Hash a plain-text password read from stdin into Ubuntu 26.04 yescrypt (`$y$j9T$...`).
    HashPassword,
    /// Initialize a valid `UserIntent` JSON from host defaults and an optional recipe (reads password from stdin).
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
        #[arg(long = "ssh-key")]
        ssh_keys: Vec<PathBuf>,
        #[arg(long)]
        enable_ssh_server: bool,
        #[arg(long)]
        dev_toolchain: bool,
        #[arg(long, value_enum)]
        container_runtime: Option<ContainerRuntimeArg>,
        #[arg(long, value_enum)]
        region: Option<RegionArg>,
        #[arg(long)]
        locale: Option<String>,
        #[arg(long)]
        timezone: Option<String>,
        #[arg(long)]
        keyboard: Option<String>,
        #[arg(long)]
        no_mirrors: bool,
        /// Target media mode (`usb-installer` or `linux-to-go`).
        #[arg(long, value_enum, default_value = "usb-installer")]
        mode: InitModeArg,
        /// Shared cross-OS exFAT partition size in GiB for `--mode linux-to-go` (default: 8).
        #[arg(long)]
        shared_gib: Option<u16>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Validate an intent JSON and render all unattended Ubuntu Subiquity & GRUB files into a directory.
    Generate {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Optional path to a file containing the login passphrase for sealing Wi-Fi/proxy into `secrets.age`
        /// (falls back to `GFL_SECRETS_PASSPHRASE` env var if omitted).
        #[arg(long)]
        secrets_passphrase_file: Option<PathBuf>,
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
        out: PathBuf,
    },
    /// Export a tiny `CIDATA` seed ISO for VM testing alongside an official ISO.
    ExportVm {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        secrets_passphrase_file: Option<PathBuf>,
    },
    /// Pre-download offline APT `.sqfs` and Flathub OSTree `.sqfs` into a reusable `GFL_VAULT` staging folder.
    PrefetchPackages {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        iso: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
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
    /// Build a rootless GPT-3 Installer or GPT-4 Linux To Go UEFI disk image for QEMU/OVMF / Hyper-V.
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
        secrets_passphrase_file: Option<PathBuf>,
        /// Optional virtual disk size in GiB for Linux To Go images (defaults to 64 GiB).
        #[arg(long)]
        virtual_disk_gib: Option<u64>,
        #[arg(long)]
        no_mirrors: bool,
    },
    /// Stream a bootable GPT-3 Installer or GPT-4 Linux To Go UEFI drive onto USB and verify SHA-256.
    FlashUsb {
        #[arg(long)]
        intent: PathBuf,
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
        #[arg(long)]
        secrets_passphrase_file: Option<PathBuf>,
        #[arg(long)]
        skip_checksum: bool,
        #[arg(long)]
        no_mirrors: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Tier-2 verified raw ISO pass-through flash directly to LBA 0 of a USB stick.
    FlashRawIso {
        #[arg(long)]
        iso: PathBuf,
        #[arg(long)]
        disk: String,
        #[arg(long)]
        allow_fixed_usb: bool,
        #[arg(long)]
        expected_size: Option<u64>,
        #[arg(long)]
        expected_serial: Option<String>,
        #[arg(long)]
        yes: bool,
    },
    /// Verify a flashed GoForLinux GPT-3 Installer or GPT-4 Linux To Go USB drive or `.img` file.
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
    let cat = if cli.refresh_catalog {
        let loaded = CatalogStore::default_trusted(default_catalog_cache_dir())
            .load(&build_client(), Some(DEFAULT_CATALOG_URL))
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
        Command::HashPassword => commands::recipe::cmd_hash_password(),
        Command::InitIntent {
            recipe,
            distro,
            user,
            display_name,
            hostname,
            ssh_keys,
            enable_ssh_server,
            dev_toolchain,
            container_runtime,
            region,
            locale,
            timezone,
            keyboard,
            no_mirrors,
            mode,
            shared_gib,
            out,
        } => commands::recipe::cmd_init_intent(
            &cat,
            commands::recipe::InitIntentCliArgs {
                recipe,
                distro,
                user,
                display_name,
                hostname,
                ssh_keys,
                enable_ssh_server,
                dev_toolchain,
                container_runtime: container_runtime.map(Into::into),
                region: region.map(Into::into),
                locale,
                timezone,
                keyboard,
                use_mirrors: !no_mirrors,
                mode: mode.into(),
                shared_gib,
                out,
            },
        ),
        Command::Generate {
            intent,
            out,
            secrets_passphrase_file,
        } => commands::recipe::cmd_generate(&cat, intent, out, secrets_passphrase_file),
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
            out,
        } => commands::recipe::cmd_recipe_import(&cat, recipe, base_intent, out),
        Command::ExportVm {
            intent,
            out,
            secrets_passphrase_file,
        } => commands::usb::cmd_export_vm(&cat, intent, out, secrets_passphrase_file),
        Command::PrefetchPackages {
            intent,
            iso,
            out,
            no_mirrors,
        } => commands::download::cmd_prefetch_packages(&cat, intent, iso, out, !no_mirrors).await,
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
            )
            .await
        }
        Command::VerifyIso {
            iso,
            distro,
            sha256,
            json,
        } => commands::download::cmd_verify_iso(&cat, iso, distro, sha256, json).await,
        Command::BuildVirtualUsb {
            intent,
            iso,
            out,
            bundle_packages,
            offline_cache_dir,
            secrets_passphrase_file,
            virtual_disk_gib,
            no_mirrors,
        } => {
            commands::usb::cmd_build_virtual_usb(
                &cat,
                commands::usb::BuildVirtualUsbCliArgs {
                    intent_path: intent,
                    iso,
                    out,
                    bundle_packages,
                    offline_cache_dir,
                    secrets_passphrase_file,
                    virtual_disk_gib,
                    use_mirrors: !no_mirrors,
                },
            )
            .await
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
            secrets_passphrase_file,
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
                    secrets_passphrase_file,
                    skip_checksum,
                    use_mirrors: !no_mirrors,
                    yes,
                },
            )
            .await
        }
        Command::FlashRawIso {
            iso,
            disk,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            yes,
        } => commands::usb::cmd_flash_raw_iso(
            iso,
            disk,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            yes,
        ),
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
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,gfl=info".into()),
        )
        .with_target(false)
        .init();

    let cli = Cli::parse();
    if let Err(e) = run(cli).await {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
