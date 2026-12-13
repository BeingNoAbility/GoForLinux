//! GoForLinux headless CLI (`gfl`).
//!
//! Drives the exact same Rust core engine that the Tauri desktop wizard calls, enabling
//! reproducible developer workflows, CI verification, `Linux To Go` portable SSD streaming,
//! and QEMU/OVMF UEFI install testing.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use gfl_adapter::grub::render_grub_cfg;
use gfl_adapter::{
    generate_payload, generate_payload_with_pinned_hashes, generate_togo_seed_files,
};
use gfl_catalog::flathub::FlathubClient;
use gfl_catalog::{
    CatalogStore, DEFAULT_CATALOG_URL, TRUSTED_CATALOG_PUBKEYS, bundled_catalog,
    verify_and_parse_any,
};
use gfl_download::{
    DownloadEvent, DownloadOptions, OfflineCacheEvent, download_iso_with_fallback,
    intent_has_offline_bundle_targets, prefetch_offline_bundle, resolve_expected_sha256,
    sha256_file,
};
use gfl_mirror::{ProbeConfig, build_client, rank_pool};
use gfl_platform_win::{
    MIN_LINUX_TO_GO_DISK_BYTES, native_disk_service, native_host_service, verify_disk_identity,
};
use gfl_schema::{
    AppInstaller, ContainerRuntime, ExperienceConfig, GflRecipe, IdentityConfig, IsoSpec,
    LocalizationConfig, MirrorPool, OutputMode, RegionProfile, RemoteCatalog, SafetyMode,
    SoftwareSelection, TargetConfig, ToGoImageSpec, UserIntent, VOLUME_LABEL, hash_password_sha512,
    region_tags,
};
use gfl_usb::{
    MIN_TOGO_DISK_BYTES, TOGO_ROOT_LABEL, TOGO_SEED_LABEL, ToGoWriteOptions, UsbWriteOptions,
    analyze, build_virtual_usb_with_cache, check_layout, export_offline_cache_to_ventoy,
    export_ventoy_bundle_with_mode, export_vm_seed_iso, inspect_ventoy_recipes, preflight_iso,
    remove_ventoy_recipe, select_usb_layout, verify_usb_image, write_linux_togo_device,
    write_to_directory, write_usb_device_with_options,
};
use thiserror::Error;

/// Maximum single FAT32 partition size (`32_000 MiB`) used in [`UsbLayout::SingleFat32`].
const MAX_WIN_FAT32_PART_BYTES: u64 = 32_000 * 1024 * 1024;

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
    /// Materialize `catalog/builtins.v04.json` into a standalone `catalog.v1.json` ready for cold-key signing.
    ExportEnrichedCatalog {
        /// Base catalog JSON (defaults to the bundled `catalog/catalog.v1.json` when omitted).
        #[arg(long)]
        catalog: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        set_generated_at: Option<String>,
    },
    /// Validate and sign a `catalog.v1.json` file with a Minisign secret key, producing `<catalog>.minisig`.
    SignCatalog {
        #[arg(long)]
        catalog: PathBuf,
        #[arg(long)]
        secret_key: PathBuf,
        #[arg(long)]
        out_sig: Option<PathBuf>,
        #[arg(long)]
        set_generated_at: Option<String>,
        /// Materialize `catalog/builtins.v04.json` (Bazzite, To-Go, 4-locale i18n) into `--catalog` before signing.
        #[arg(long)]
        enrich_builtins: bool,
        #[arg(long)]
        trusted_comment: Option<String>,
        #[arg(long)]
        untrusted_comment: Option<String>,
        #[arg(long)]
        verify_trusted_ring: bool,
    },
    /// Show locale, timezone, keyboard layout and region inferred from this machine.
    HostInfo {
        /// Opt-in: query the currently connected Wi-Fi profile (Windows WLAN API).
        #[arg(long)]
        read_wifi: bool,
        /// Run the read-only hardware & dual-boot pre-flight readiness scan and print JSON.
        #[arg(long)]
        preflight: bool,
    },
    /// List removable USB drives eligible for flashing (Windows, Linux & macOS).
    Disks {
        /// Also list fixed external USB drives (HDD/SSD).
        #[arg(long)]
        include_fixed_usb: bool,
    },
    /// Run a non-destructive 1s cache-bypassed 4 KiB random-write benchmark to qualify a USB SSD for Linux To Go.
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
        #[arg(long)]
        replace_templates: bool,
        #[arg(long)]
        bundle_packages: bool,
        #[arg(long)]
        offline_cache_dir: Option<PathBuf>,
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
    },
    /// Build a rootless `Linux To Go` GPT Portable SSD disk image (`.img`) from a `.raw.zst` / `.raw` golden image for QEMU/OVMF testing.
    BuildVirtualTogo {
        #[arg(long)]
        intent: PathBuf,
        #[arg(long)]
        image: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Target virtual SSD size in GiB (defaults to 32 GiB).
        #[arg(long, default_value_t = 32)]
        size_gib: u64,
        #[arg(long)]
        bundle_packages: bool,
        #[arg(long)]
        offline_cache_dir: Option<PathBuf>,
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
        bundle_packages: bool,
        #[arg(long)]
        offline_cache_dir: Option<PathBuf>,
        /// Required confirmation acknowledging the target USB drive will be erased.
        #[arg(long)]
        yes: bool,
    },
    /// Stream a pre-installed `.raw.zst` Linux To Go Portable SSD Workstation onto a qualified USB 3.2 SSD / NVMe PSSD.
    FlashTogo {
        #[arg(long)]
        intent: PathBuf,
        /// Optional local `.raw.zst` / `.raw` golden image; when omitted, downloads the official catalog golden image.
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
        /// Advanced: bypass the 5.0 MB/s 4K random-write hardware gate (e.g. virtual block loop devices).
        #[arg(long)]
        skip_speed_gate: bool,
        /// Required confirmation acknowledging the target USB SSD will be erased.
        #[arg(long)]
        yes: bool,
    },
    /// Verify a flashed GoForLinux UEFI USB stick or `.img` file against Primary/Backup GPT CRC-32s and `/gfl/flash-manifest.json`.
    VerifyUsb {
        /// Path to a virtual `.img` file or physical USB disk identifier (`PhysicalDrive2`, `/dev/sdb`, `/dev/disk4`).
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

fn cli_catalog_cache_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.trim().is_empty()
        {
            return PathBuf::from(local)
                .join("GoForLinux")
                .join("catalog-cache");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("goforlinux").join("catalog-cache");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home)
            .join(".cache")
            .join("goforlinux")
            .join("catalog-cache");
    }
    std::env::temp_dir()
        .join("goforlinux-cache")
        .join("catalog-cache")
}

fn load_intent(path: &Path) -> Result<UserIntent, CliError> {
    let raw = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&raw)?)
}

fn default_minisig_path(catalog_path: &Path) -> PathBuf {
    let mut os = catalog_path.as_os_str().to_os_string();
    os.push(".minisig");
    PathBuf::from(os)
}

fn togo_as_iso_spec(tg: &ToGoImageSpec) -> IsoSpec {
    IsoSpec {
        filename: tg.filename.clone(),
        size_bytes: 0,
        sha256: tg.sha256.clone(),
        checksum_url: tg.checksum_url.clone(),
        relative_path: tg.relative_path.clone(),
    }
}

fn verify_catalog_offline(
    catalog_path: &Path,
    sig: Option<PathBuf>,
    custom_pubkeys: &[String],
    allow_unsigned: bool,
) -> Result<(RemoteCatalog, Option<PathBuf>), CliError> {
    let json_bytes = std::fs::read(catalog_path)?;
    let effective_sig = match sig {
        Some(explicit) => Some(explicit),
        None => {
            let auto_sig = default_minisig_path(catalog_path);
            auto_sig.exists().then_some(auto_sig)
        }
    };
    if let Some(sig_path) = effective_sig {
        let sig_text = std::fs::read_to_string(&sig_path)?;
        let key_refs: Vec<&str> = if custom_pubkeys.is_empty() {
            TRUSTED_CATALOG_PUBKEYS.to_vec()
        } else {
            custom_pubkeys.iter().map(String::as_str).collect()
        };
        let parsed = verify_and_parse_any(&json_bytes, &sig_text, &key_refs)?;
        Ok((parsed, Some(sig_path)))
    } else if allow_unsigned {
        let mut parsed: RemoteCatalog = serde_json::from_slice(&json_bytes)?;
        gfl_catalog::augment_v04_builtins(&mut parsed);
        parsed.validate()?;
        Ok((parsed, None))
    } else {
        Err(CliError::Msg(format!(
            "missing Minisign signature `{}` (pass `--sig <path>` or `--allow-unsigned`)",
            default_minisig_path(catalog_path).display()
        )))
    }
}

fn generate_catalog_keypair_files(
    out_pub: &Path,
    out_key: &Path,
    comment: Option<&str>,
    password: Option<String>,
    force: bool,
) -> Result<String, CliError> {
    if !force && (out_pub.exists() || out_key.exists()) {
        return Err(CliError::Msg(format!(
            "refusing to overwrite existing key file (`{}` or `{}`); pass `--force` to overwrite",
            out_pub.display(),
            out_key.display()
        )));
    }
    let kp = match password {
        Some(pw) if !pw.is_empty() => {
            minisign::KeyPair::generate_encrypted_keypair(minisign::KeyAlgorithm::Ed25519, Some(pw))
                .map_err(|e| CliError::Msg(format!("Minisign keygen failed: {e}")))?
        }
        _ => minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .map_err(|e| CliError::Msg(format!("Minisign keygen failed: {e}")))?,
    };
    let label = comment.unwrap_or("goforlinux-catalog-ed25519");
    let pk_b64 = kp.pk.to_base64();
    let pk_box = kp
        .pk
        .to_box()
        .map_err(|e| CliError::Msg(format!("Minisign public key box error: {e}")))?
        .into_string();
    let sk_box = kp
        .sk
        .to_box(Some(label))
        .map_err(|e| CliError::Msg(format!("Minisign secret key box error: {e}")))?
        .into_string();

    if let Some(parent) = out_pub.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    if let Some(parent) = out_key.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(out_pub, pk_box.as_bytes())?;
    std::fs::write(out_key, sk_box.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(out_key, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(pk_b64)
}

fn export_enriched_catalog_file(
    base_catalog_path: Option<&Path>,
    out_path: &Path,
    set_generated_at: Option<&str>,
) -> Result<RemoteCatalog, CliError> {
    let mut parsed: RemoteCatalog = match base_catalog_path {
        Some(p) => serde_json::from_slice(&std::fs::read(p)?)?,
        None => serde_json::from_str(gfl_catalog::BUNDLED_CATALOG_JSON)?,
    };
    gfl_catalog::augment_v04_builtins(&mut parsed);
    if let Some(ts) = set_generated_at {
        parsed.generated_at = ts.trim().to_string();
    }
    parsed.validate()?;
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut pretty = serde_json::to_string_pretty(&parsed)?;
    pretty.push('\n');
    std::fs::write(out_path, pretty.as_bytes())?;
    Ok(parsed)
}

#[allow(clippy::too_many_arguments)]
fn sign_catalog_file(
    catalog_path: &Path,
    secret_key_path: &Path,
    out_sig: Option<PathBuf>,
    set_generated_at: Option<&str>,
    enrich_builtins: bool,
    trusted_comment: Option<&str>,
    untrusted_comment: Option<&str>,
    password: Option<String>,
    verify_trusted_ring: bool,
) -> Result<(PathBuf, String, RemoteCatalog), CliError> {
    if set_generated_at.is_some() || enrich_builtins {
        let mut parsed: RemoteCatalog = serde_json::from_slice(&std::fs::read(catalog_path)?)?;
        if enrich_builtins {
            gfl_catalog::augment_v04_builtins(&mut parsed);
        }
        if let Some(ts) = set_generated_at {
            parsed.generated_at = ts.trim().to_string();
        }
        parsed.validate()?;
        let mut pretty = serde_json::to_string_pretty(&parsed)?;
        pretty.push('\n');
        std::fs::write(catalog_path, pretty.as_bytes())?;
    }

    let json_bytes = std::fs::read(catalog_path)?;
    let parsed_before: RemoteCatalog = serde_json::from_slice(&json_bytes)?;
    if parsed_before.schema_version != gfl_schema::SCHEMA_VERSION {
        return Err(CliError::Msg(format!(
            "unsupported catalog schema_version {} (expected {})",
            parsed_before.schema_version,
            gfl_schema::SCHEMA_VERSION
        )));
    }
    parsed_before.validate()?;

    let sk_box_str = std::fs::read_to_string(secret_key_path)?;
    let sk_box = minisign::SecretKeyBox::from_string(&sk_box_str)
        .map_err(|e| CliError::Msg(format!("invalid Minisign secret key file: {e}")))?;
    let sk = sk_box
        .into_secret_key(password)
        .or_else(|_| {
            minisign::SecretKeyBox::from_string(&sk_box_str)
                .map_err(|e| CliError::Msg(format!("invalid Minisign secret key: {e}")))?
                .into_unencrypted_secret_key()
                .map_err(|e| {
                    CliError::Msg(format!(
                        "failed to unlock Minisign secret key (set GFL_MINISIGN_PASSWORD if encrypted): {e}"
                    ))
                })
        })?;
    let pk = minisign::PublicKey::from_secret_key(&sk)
        .map_err(|e| CliError::Msg(format!("could not derive Minisign public key: {e}")))?;
    let pk_b64 = pk.to_base64();

    let default_trusted = format!(
        "GoForLinux catalog.v1.json ({})",
        parsed_before.generated_at
    );
    let t_comment = trusted_comment.unwrap_or(&default_trusted);
    let u_comment = untrusted_comment.unwrap_or("goforlinux-catalog-ed25519");

    let sig_box = minisign::sign(
        Some(&pk),
        &sk,
        std::io::Cursor::new(&json_bytes),
        Some(t_comment),
        Some(u_comment),
    )
    .map_err(|e| CliError::Msg(format!("Minisign signing failed: {e}")))?;
    let sig_str = sig_box.into_string();

    let verified = verify_and_parse_any(&json_bytes, &sig_str, &[pk_b64.as_str()])?;
    if verify_trusted_ring {
        verify_and_parse_any(&json_bytes, &sig_str, TRUSTED_CATALOG_PUBKEYS)?;
    }

    let sig_dest = out_sig.unwrap_or_else(|| default_minisig_path(catalog_path));
    if let Some(parent) = sig_dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&sig_dest, sig_str.as_bytes())?;
    Ok((sig_dest, pk_b64, verified))
}

fn parse_recipe_arg(raw_arg: &str, cat: &RemoteCatalog) -> Result<GflRecipe, CliError> {
    let arg = raw_arg.trim();
    if arg.starts_with("#r=")
        || arg.starts_with("r=")
        || arg.starts_with("goforlinux://")
        || arg.contains("#r=")
        || arg.contains("?r=")
    {
        return Ok(GflRecipe::from_share_code(arg, Some(cat))?);
    }
    let candidate_path = Path::new(arg);
    if candidate_path.exists() || arg.ends_with(".json") {
        let content = std::fs::read_to_string(candidate_path)?;
        let trimmed = content.trim_start_matches('\u{feff}').trim();
        if trimmed.starts_with('{') {
            return Ok(GflRecipe::parse_json_or_redacted_intent(
                trimmed,
                Some(cat),
            )?);
        }
        return Ok(GflRecipe::from_share_code(trimmed, Some(cat))?);
    }
    let no_bom = arg.trim_start_matches('\u{feff}').trim();
    if no_bom.starts_with('{') {
        Ok(GflRecipe::parse_json_or_redacted_intent(no_bom, Some(cat))?)
    } else {
        Ok(GflRecipe::from_share_code(no_bom, Some(cat))?)
    }
}

fn looks_like_html_payload(content_type: Option<&str>, prefix: &[u8]) -> bool {
    if let Some(ct) = content_type
        && ct.to_ascii_lowercase().contains("text/html")
    {
        return true;
    }
    let without_bom = prefix.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(prefix);
    let trimmed = without_bom.trim_ascii_start();
    if trimmed.len() >= 14 && trimmed[..14].eq_ignore_ascii_case(b"<!doctype html") {
        return true;
    }
    if trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case(b"<html") {
        let next = trimmed.get(5).copied();
        if next.is_none_or(|b| b.is_ascii_whitespace() || b == b'>') {
            return true;
        }
    }
    if trimmed.len() >= 9 && trimmed[..9].eq_ignore_ascii_case(b"<!doctype") {
        let after = trimmed[9..].trim_ascii_start();
        if after.len() != trimmed.len() - 9
            && after.len() >= 4
            && after[..4].eq_ignore_ascii_case(b"html")
        {
            return true;
        }
    }
    false
}

fn all_pool_tags(pool: &MirrorPool) -> Vec<String> {
    let mut set = BTreeSet::new();
    set.insert("global".to_string());
    for m in &pool.mirrors {
        for r in &m.regions {
            set.insert(r.clone());
        }
    }
    set.into_iter().collect()
}

async fn verify_catalog_live(cat: &RemoteCatalog) -> Result<(), CliError> {
    let client = build_client();
    let probe_cfg = ProbeConfig {
        timeout: Duration::from_secs(10),
        ..ProbeConfig::default()
    };

    println!("\nLive Mirror Pool Health:");
    println!(
        "  {:<18} {:<10} {:<12} {:<10} FASTEST / DETAIL",
        "POOL", "STATUS", "REACHABLE", "OFFICIAL"
    );
    let mut failures: Vec<String> = Vec::new();

    for (pool_id, pool) in &cat.mirror_pools {
        // `gfl-togo-images` artifacts are published by `.github/workflows/build-togo-images.yml`
        // onto `releases/download/togo-images-v1`; skip live probe until that release tag exists.
        if pool_id == "gfl-togo-images" {
            continue;
        }
        let all_tags = all_pool_tags(pool);
        let report = rank_pool(&client, pool_id, pool, None, &all_tags, &probe_cfg).await;
        let reachable_count = report.results.iter().filter(|r| r.reachable).count();
        let total_count = report.results.len();
        let official_ok = report.results.iter().any(|r| r.official && r.reachable);

        if reachable_count > 0 && official_ok {
            let best = report
                .results
                .iter()
                .find(|r| r.reachable)
                .map(|r| format!("{} ({} ms)", r.base_url, r.ttfb_ms.unwrap_or(0)))
                .unwrap_or_default();
            println!(
                "  {:<18} {:<10} {:<12} {:<10} {}",
                pool_id,
                "OK",
                format!("{reachable_count}/{total_count}"),
                "OK",
                best
            );
        } else {
            let official_label = if official_ok { "OK" } else { "FAIL" };
            println!(
                "  {:<18} {:<10} {:<12} {:<10} pool check failed",
                pool_id,
                "FAIL",
                format!("{reachable_count}/{total_count}"),
                official_label
            );
            if reachable_count == 0 {
                failures.push(format!("mirror pool `{pool_id}` has 0 reachable mirrors"));
            }
            if !official_ok {
                failures.push(format!(
                    "mirror pool `{pool_id}` official upstream mirror is unreachable"
                ));
            }
        }
    }

    println!("\nLive Distro ISO Endpoints:");
    println!(
        "  {:<26} {:<10} {:<12} {:<10} RELATIVE PATH",
        "DISTRO", "STATUS", "REACHABLE", "OFFICIAL"
    );
    for distro in &cat.distros {
        let iso_pool = cat.pool(distro, &distro.pools.iso)?;
        let all_tags = all_pool_tags(iso_pool);
        let report = rank_pool(
            &client,
            &distro.pools.iso,
            iso_pool,
            Some(&distro.iso.relative_path),
            &all_tags,
            &probe_cfg,
        )
        .await;
        let reachable_count = report.results.iter().filter(|r| r.reachable).count();
        let total_count = report.results.len();
        let official_ok = report.results.iter().any(|r| r.official && r.reachable);
        if reachable_count > 0 && official_ok {
            println!(
                "  {:<26} {:<10} {:<12} {:<10} {}",
                distro.id,
                "OK",
                format!("{reachable_count}/{total_count}"),
                "OK",
                distro.iso.relative_path
            );
        } else {
            let official_label = if official_ok { "OK" } else { "FAIL" };
            println!(
                "  {:<26} {:<10} {:<12} {:<10} {}",
                distro.id,
                "FAIL",
                format!("{reachable_count}/{total_count}"),
                official_label,
                distro.iso.relative_path
            );
            if reachable_count == 0 {
                failures.push(format!(
                    "distro `{}` ISO `{}` unreachable on all mirrors in pool `{}`",
                    distro.id, distro.iso.relative_path, distro.pools.iso
                ));
            }
            if !official_ok {
                failures.push(format!(
                    "distro `{}` ISO `{}` unreachable on official mirror in pool `{}`",
                    distro.id, distro.iso.relative_path, distro.pools.iso
                ));
            }
        }
    }

    println!("\nLive Direct Installer URLs:");
    println!("  {:<22} {:<10} DETAIL", "APP / FAMILY", "STATUS");
    for app in &cat.curated_apps {
        for (family, installer) in &app.installers {
            let (kind_label, url) = match installer {
                AppInstaller::DirectDeb { url, .. } => ("deb", url.as_str()),
                AppInstaller::DirectRpm { url, .. } => ("rpm", url.as_str()),
                _ => continue,
            };
            let label = format!("{}:{:?}({kind_label})", app.id, family);
            let probe_res: Result<u16, String> = async {
                let try_range = async {
                    let mut resp = client
                        .get(url)
                        .header("Range", "bytes=0-255")
                        .timeout(Duration::from_secs(12))
                        .send()
                        .await
                        .map_err(|e| e.to_string())?;
                    let status = resp.status();
                    if !status.is_success() {
                        return Err(format!("Range GET HTTP {}", status.as_u16()));
                    }
                    let ct = resp
                        .headers()
                        .get("content-type")
                        .and_then(|v| v.to_str().ok())
                        .map(String::from);
                    let mut sample = Vec::with_capacity(256);
                    while sample.len() < 256 {
                        match tokio::time::timeout(Duration::from_secs(12), resp.chunk()).await {
                            Ok(Ok(Some(chunk))) => {
                                let take = (256 - sample.len()).min(chunk.len());
                                sample.extend_from_slice(&chunk[..take]);
                                if take < chunk.len() {
                                    break;
                                }
                            }
                            Ok(Ok(None)) => break,
                            Ok(Err(e)) => return Err(e.to_string()),
                            Err(_) => return Err("Range body read timed out after 12s".into()),
                        }
                    }
                    if looks_like_html_payload(ct.as_deref(), &sample) {
                        return Err(format!(
                            "unexpected HTML response (Content-Type: {:?})",
                            ct.unwrap_or_default()
                        ));
                    }
                    Ok::<u16, String>(status.as_u16())
                };
                let range_err = match try_range.await {
                    Ok(code) => return Ok(code),
                    Err(e) if e.contains("unexpected HTML response") => return Err(e),
                    Err(e) => e,
                };

                let head_err = match client
                    .head(url)
                    .timeout(Duration::from_secs(12))
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        let ct = resp
                            .headers()
                            .get("content-type")
                            .and_then(|v| v.to_str().ok())
                            .map(String::from);
                        if looks_like_html_payload(ct.as_deref(), &[]) {
                            return Err(format!(
                                "unexpected HTML HEAD Content-Type: {:?}",
                                ct.unwrap_or_default()
                            ));
                        }
                        return Ok(resp.status().as_u16());
                    }
                    Ok(resp) => format!("HEAD HTTP {}", resp.status().as_u16()),
                    Err(e) => format!("HEAD {e}"),
                };

                let mut resp = client
                    .get(url)
                    .timeout(Duration::from_secs(12))
                    .send()
                    .await
                    .map_err(|e| format!("{range_err}; {head_err}; GET {e}"))?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(format!(
                        "{range_err}; {head_err}; GET HTTP {}",
                        status.as_u16()
                    ));
                }
                let ct = resp
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .map(String::from);
                let mut sample = Vec::with_capacity(256);
                while sample.len() < 256 {
                    match tokio::time::timeout(Duration::from_secs(12), resp.chunk()).await {
                        Ok(Ok(Some(chunk))) => {
                            let take = (256 - sample.len()).min(chunk.len());
                            sample.extend_from_slice(&chunk[..take]);
                            if take < chunk.len() {
                                break;
                            }
                        }
                        Ok(Ok(None)) => break,
                        Ok(Err(e)) => return Err(e.to_string()),
                        Err(_) => return Err("plain GET body read timed out after 12s".into()),
                    }
                }
                if looks_like_html_payload(ct.as_deref(), &sample) {
                    return Err(format!(
                        "unexpected HTML response (Content-Type: {:?})",
                        ct.unwrap_or_default()
                    ));
                }
                Ok(status.as_u16())
            }
            .await;

            match probe_res {
                Ok(code) => {
                    println!("  {:<22} {:<10} HTTP {code} ({url})", label, "OK");
                }
                Err(reason) => {
                    println!("  {:<22} {:<10} {reason} ({url})", label, "FAIL");
                    failures.push(format!("direct installer `{label}` ({url}): {reason}"));
                }
            }
        }
    }

    if !failures.is_empty() {
        return Err(CliError::Msg(format!(
            "live catalog health verification failed ({} issue(s)):\n  - {}",
            failures.len(),
            failures.join("\n  - ")
        )));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_initialized_intent(
    cat: &RemoteCatalog,
    recipe_arg: Option<&str>,
    allow_recipe_dotfiles: bool,
    distro_override: Option<&str>,
    user: &str,
    display_name: Option<&str>,
    hostname: Option<&str>,
    plain_password: &str,
    ssh_authorized_keys: Vec<String>,
    enable_ssh_server: bool,
    dev_toolchain: bool,
) -> Result<UserIntent, CliError> {
    let host = native_host_service().detect_host_defaults();
    let password_sha512 = hash_password_sha512(plain_password)?;
    let clean_user = user.trim();
    let derived_host = format!(
        "{}-pc",
        clean_user.trim_start_matches('_').replace('_', "-")
    );
    let mut intent = UserIntent {
        schema_version: gfl_schema::SCHEMA_VERSION,
        target: TargetConfig {
            distro_id: "ubuntu-26.04-lts-desktop".to_string(),
            safety_mode: SafetyMode::InteractiveStorage,
            include_live_entry: true,
        },
        identity: IdentityConfig {
            display_name: display_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(clean_user)
                .to_string(),
            username: clean_user.to_string(),
            password_sha512,
            hostname: hostname
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&derived_host)
                .to_string(),
            auto_login: true,
            ssh_authorized_keys,
            enable_ssh_server,
        },
        localization: LocalizationConfig {
            locale: host.posix_locale,
            timezone: host.timezone,
            keyboard_layout: host.keyboard_layout,
            keyboard_variant: host.keyboard_variant,
            region_profile: host.region_profile,
        },
        network: Default::default(),
        mirrors: Default::default(),
        experience: ExperienceConfig {
            windows_like_desktop: true,
            ..ExperienceConfig::for_region(host.region_profile)
        },
        software: SoftwareSelection {
            preset_ids: vec!["everyday".to_string()],
            curated_ids: Vec::new(),
            flatpak_ids: Vec::new(),
        },
        output: Default::default(),
    };

    if let Some(raw_recipe) = recipe_arg {
        let parsed = parse_recipe_arg(raw_recipe, cat)?;
        parsed.apply_to_intent_with_options(&mut intent, allow_recipe_dotfiles);
    }
    if let Some(d) = distro_override {
        cat.distro(d)?;
        intent.target.distro_id = d.to_string();
    }
    if dev_toolchain {
        intent.experience.dev_toolchain = true;
    }
    if let Err(errs) = intent.validate() {
        return Err(CliError::Validation(
            errs.into_iter()
                .next()
                .expect("non-empty validation errors"),
        ));
    }
    Ok(intent)
}

fn safe_join_rel(root: &Path, rel: &str) -> Result<PathBuf, CliError> {
    let bad = rel.is_empty()
        || rel.starts_with('/')
        || rel.contains('\\')
        || rel.contains(':')
        || rel
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..");
    if bad {
        return Err(CliError::Msg(format!(
            "refusing unsafe relative output path `{rel}`"
        )));
    }
    Ok(rel
        .split('/')
        .fold(root.to_path_buf(), |acc, c| acc.join(c)))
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
        let togo_tag = if d.togo.is_some() { " [To-Go]" } else { "" };
        println!(
            "  - {:<26} {:<36} ({:.2} GiB){}  {}",
            d.id,
            d.name,
            d.iso.size_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
            togo_tag,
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
        println!("  - {:<12} {:<26} [{}]", a.id, a.name, a.category);
    }
    Ok(())
}

/// Inspect an explicit `--offline-cache-dir` for pre-downloaded direct `.deb`/`.rpm` packages so
/// `SC-01` SHA-256 pinning works identically whether `--bundle-packages` or `--offline-cache-dir`
/// was supplied.
fn collect_pinned_hashes_from_stage_dir(
    dir: &Path,
    intent: &UserIntent,
    cat: &RemoteCatalog,
) -> Result<BTreeMap<String, String>, CliError> {
    let mut map = BTreeMap::new();
    let direct_dir = dir.join("direct");
    if !direct_dir.is_dir() {
        return Ok(map);
    }
    let Ok(distro) = cat.distro(&intent.target.distro_id) else {
        return Ok(map);
    };
    let ext = match distro.family {
        gfl_schema::DistroFamily::Ubuntu => "deb",
        gfl_schema::DistroFamily::Fedora => "rpm",
    };
    for app in &cat.curated_apps {
        let candidate = direct_dir.join(format!("{}.{ext}", app.id));
        if let Ok(meta) = std::fs::symlink_metadata(&candidate)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            map.insert(app.id.clone(), sha256_file(&candidate)?);
        }
    }
    Ok(map)
}

async fn resolve_cli_offline_cache(
    intent: &UserIntent,
    cat: &RemoteCatalog,
    bundle_flag: bool,
    explicit_dir: Option<PathBuf>,
) -> Result<
    (
        Option<PathBuf>,
        BTreeMap<String, String>,
        Option<tempfile::TempDir>,
    ),
    CliError,
> {
    if let Some(dir) = explicit_dir {
        let pinned = collect_pinned_hashes_from_stage_dir(&dir, intent, cat)?;
        return Ok((Some(dir), pinned, None));
    }
    if !(bundle_flag || intent.output.bundle_offline_packages) {
        return Ok((None, BTreeMap::new(), None));
    }
    if !intent_has_offline_bundle_targets(intent, cat)? {
        return Ok((None, BTreeMap::new(), None));
    }
    let client = build_client();
    let cache_root = cli_catalog_cache_dir()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("offline-packages");
    let temp_guard = tempfile::Builder::new()
        .prefix("gfl-cli-offline-stage-")
        .tempdir()?;
    let stage_dir = temp_guard.path().to_path_buf();
    let manifest = prefetch_offline_bundle(
        &client,
        intent,
        cat,
        &cache_root,
        &stage_dir,
        None,
        |ev| match ev {
            OfflineCacheEvent::ResolvingFlathubIndex { mirror_url } => {
                eprintln!("-> resolving Flathub OSTree index from {mirror_url}");
            }
            OfflineCacheEvent::DownloadingAsset {
                label,
                item_index,
                item_total,
                bytes_done,
                bytes_total,
            } if bytes_done == bytes_total && bytes_total > 0 => {
                eprintln!(
                    "   [{item_index}/{item_total}] cached {label} ({:.1} MiB)",
                    bytes_done as f64 / (1024.0 * 1024.0)
                );
            }
            _ => {}
        },
    )
    .await?;
    eprintln!(
        "OK prefetched GFLCACHE offline bundle ({} direct pkg(s), {} OSTree ref(s), {:.1} MiB)",
        manifest.direct_packages.len(),
        manifest.ostree_refs.len(),
        manifest.total_bytes as f64 / (1024.0 * 1024.0)
    );
    let pinned: BTreeMap<String, String> = manifest
        .direct_packages
        .into_iter()
        .map(|p| (p.app_id, p.sha256))
        .collect();
    Ok((Some(stage_dir), pinned, Some(temp_guard)))
}

async fn download_togo_golden_image(
    cat: &RemoteCatalog,
    distro_id: &str,
    out: &Path,
    region: RegionProfile,
    timezone: &str,
) -> Result<(PathBuf, String), CliError> {
    let spec = cat.distro(distro_id)?;
    let tg = spec.togo.as_ref().ok_or_else(|| {
        CliError::Msg(format!(
            "distro `{distro_id}` does not define a `.raw.zst` Linux To Go golden image in the catalog"
        ))
    })?;
    let dl_spec = togo_as_iso_spec(tg);
    let client = build_client();
    let tags = region_tags(region, timezone);
    let pool = cat.pool(spec, &tg.pool)?;
    let report = rank_pool(
        &client,
        &tg.pool,
        pool,
        Some(&tg.relative_path),
        &tags,
        &ProbeConfig::default(),
    )
    .await;
    let expected = resolve_expected_sha256(&client, &dl_spec).await?;
    let mut last_pct = 101u64;
    let path = download_iso_with_fallback(
        &client,
        &dl_spec,
        &report.ordered_fallback_urls,
        out,
        &expected,
        &DownloadOptions::default(),
        |ev| match ev {
            DownloadEvent::MirrorStarted { url, resume_from } => {
                eprintln!("-> {url} (resume from {resume_from} bytes)");
            }
            DownloadEvent::Progress {
                downloaded,
                total,
                speed_bps,
                eta_secs,
            } if total > 0 => {
                let pct = (downloaded * 100) / total;
                if pct != last_pct && pct.is_multiple_of(5) {
                    let speed_note = speed_bps
                        .map(|b| format!(" · {:.1} MB/s", b as f64 / (1024.0 * 1024.0)))
                        .unwrap_or_default();
                    let eta_note = eta_secs
                        .filter(|&s| s > 0)
                        .map(|s| format!(" · ETA {s}s"))
                        .unwrap_or_default();
                    eprintln!(
                        "   {pct}% ({} / {} MiB{speed_note}{eta_note})",
                        downloaded >> 20,
                        total >> 20
                    );
                    last_pct = pct;
                }
            }
            DownloadEvent::MirrorFailed { url, reason } => {
                eprintln!("!! {url}: {reason}");
            }
            DownloadEvent::Verified { sha256 } => {
                eprintln!("OK verified Linux To Go SHA-256: {sha256}");
            }
            _ => {}
        },
    )
    .await?;
    Ok((path, expected))
}

async fn run(cli: Cli) -> Result<(), CliError> {
    let cat = if cli.refresh_catalog {
        let loaded = CatalogStore::default_trusted(cli_catalog_cache_dir())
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
        Command::Catalog { region, json } => print_catalog(&cat, region.into(), json)?,
        Command::VerifyCatalog {
            catalog,
            sig,
            pubkeys,
            allow_unsigned,
            live,
        } => {
            let (verified_cat, used_sig) =
                verify_catalog_offline(&catalog, sig, &pubkeys, allow_unsigned)?;
            if let Some(sig_path) = used_sig {
                println!(
                    "OK verified Minisign signature ({}) & schema v{} (generated {}, {} distros, {} pools, {} apps)",
                    sig_path.display(),
                    verified_cat.schema_version,
                    verified_cat.generated_at,
                    verified_cat.distros.len(),
                    verified_cat.mirror_pools.len(),
                    verified_cat.curated_apps.len()
                );
            } else {
                println!(
                    "OK verified unsigned schema v{} (--allow-unsigned; generated {}, {} distros, {} pools, {} apps)",
                    verified_cat.schema_version,
                    verified_cat.generated_at,
                    verified_cat.distros.len(),
                    verified_cat.mirror_pools.len(),
                    verified_cat.curated_apps.len()
                );
            }

            if live {
                verify_catalog_live(&verified_cat).await?;
            }
        }
        Command::KeygenCatalog {
            out_pub,
            out_key,
            comment,
            force,
        } => {
            let pw = std::env::var("GFL_MINISIGN_PASSWORD")
                .ok()
                .filter(|s| !s.is_empty());
            let pk_b64 =
                generate_catalog_keypair_files(&out_pub, &out_key, comment.as_deref(), pw, force)?;
            println!("Generated Minisign Ed25519 catalog keypair:");
            println!("  Public key (base64): {pk_b64}");
            println!("  Public key file    : {}", out_pub.display());
            println!("  Secret key file    : {}", out_key.display());
        }
        Command::ExportEnrichedCatalog {
            catalog,
            out,
            set_generated_at,
        } => {
            let enriched = export_enriched_catalog_file(
                catalog.as_deref(),
                &out,
                set_generated_at.as_deref(),
            )?;
            println!(
                "OK exported enriched catalog -> `{}` ({} distros, {} pools, {} apps, generated {})",
                out.display(),
                enriched.distros.len(),
                enriched.mirror_pools.len(),
                enriched.curated_apps.len(),
                enriched.generated_at
            );
        }
        Command::SignCatalog {
            catalog,
            secret_key,
            out_sig,
            set_generated_at,
            enrich_builtins,
            trusted_comment,
            untrusted_comment,
            verify_trusted_ring,
        } => {
            let pw = std::env::var("GFL_MINISIGN_PASSWORD")
                .ok()
                .filter(|s| !s.is_empty());
            let (sig_path, pk_b64, verified) = sign_catalog_file(
                &catalog,
                &secret_key,
                out_sig,
                set_generated_at.as_deref(),
                enrich_builtins,
                trusted_comment.as_deref(),
                untrusted_comment.as_deref(),
                pw,
                verify_trusted_ring,
            )?;
            println!(
                "OK signed & verified `{}` -> `{}` (pubkey `{}`, generated {})",
                catalog.display(),
                sig_path.display(),
                pk_b64,
                verified.generated_at
            );
        }
        Command::HostInfo {
            read_wifi,
            preflight,
        } => {
            let host = native_host_service();
            if preflight {
                let report = host.run_preflight_scan();
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                let defaults = host.detect_host_defaults();
                println!("{}", serde_json::to_string_pretty(&defaults)?);
            }
            if read_wifi {
                match host.read_current_wifi()? {
                    Some(w) => println!(
                        "Active Wi-Fi: ssid={:?}, security={:?}, hidden={}",
                        w.ssid,
                        w.effective_security(),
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
        Command::BenchmarkDisk {
            disk,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            json,
        } => {
            let report = native_disk_service().benchmark_usb_for_togo(
                &disk,
                allow_fixed_usb,
                expected_size,
                expected_serial.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Linux To Go 4K Random-Write Benchmark ({}, {:.1} GB):",
                    report.disk_id,
                    report.size_bytes as f64 / 1_000_000_000.0
                );
                println!(
                    "  4K Random Write : {:.2} MB/s ({:.0} IOPS, {} samples in {} ms)",
                    report.random_4k_write_mbps,
                    report.iops_4k,
                    report.samples_written,
                    report.elapsed_ms
                );
                println!(
                    "  Capacity Gate   : {}",
                    if report.passes_capacity_gate {
                        "PASS (>= 32 GB)"
                    } else {
                        "FAIL (< 32 GB)"
                    }
                );
                println!(
                    "  4K Speed Gate   : {}",
                    if report.passes_speed_gate {
                        "PASS (>= 5.0 MB/s)"
                    } else {
                        "FAIL (< 5.0 MB/s)"
                    }
                );
                if !report.qualified_for_linux_to_go {
                    return Err(CliError::Msg(report.rejection_reason.unwrap_or_else(
                        || "USB drive failed Linux To Go hardware qualification".into(),
                    )));
                }
                println!("  Verdict         : QUALIFIED for Linux To Go Portable SSD");
            }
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
            out,
        } => {
            let plain = match password {
                Some(p) => p,
                None => {
                    let mut buf = String::new();
                    std::io::stdin().read_to_string(&mut buf)?;
                    buf.trim_end_matches(['\r', '\n']).to_string()
                }
            };
            let mut ssh_authorized_keys = Vec::new();
            for kp in ssh_keys {
                let raw = std::fs::read_to_string(&kp)?;
                for line in raw.lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with('#') {
                        ssh_authorized_keys.push(trimmed.to_string());
                    }
                }
            }
            let mut intent = build_initialized_intent(
                &cat,
                recipe.as_deref(),
                allow_recipe_dotfiles,
                distro.as_deref(),
                &user,
                display_name.as_deref(),
                hostname.as_deref(),
                &plain,
                ssh_authorized_keys,
                enable_ssh_server,
                dev_toolchain,
            )?;
            if let Some(r) = region {
                let rp = RegionProfile::from(r);
                intent.localization.region_profile = rp;
                if recipe.is_none() {
                    let keep_dev = intent.experience.dev_toolchain;
                    let keep_ct = intent.experience.container_runtime;
                    intent.experience = ExperienceConfig {
                        dev_toolchain: keep_dev,
                        container_runtime: keep_ct,
                        windows_like_desktop: true,
                        ..ExperienceConfig::for_region(rp)
                    };
                }
            }
            if let Some(ct) = container_runtime {
                intent.experience.container_runtime = ContainerRuntime::from(ct);
            }
            if let Some(df) = dotfiles_repo
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                intent.experience.dotfiles_repo = Some(df);
            }
            if let Some(loc) = locale
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                intent.localization.locale = loc;
            }
            if let Some(tz) = timezone
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                intent.localization.timezone = tz;
            }
            if let Some(kb) = keyboard
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                intent.localization.keyboard_layout = kb;
            }
            if let Err(errs) = intent.validate() {
                return Err(CliError::Validation(
                    errs.into_iter()
                        .next()
                        .expect("non-empty validation errors"),
                ));
            }
            if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            let rendered = serde_json::to_string_pretty(&intent)?;
            std::fs::write(&out, format!("{rendered}\n"))?;
            println!(
                "Initialized intent (distro={}, user={}@{}, ssh_keys={}) -> {}",
                intent.target.distro_id,
                intent.identity.username,
                intent.identity.hostname,
                intent.identity.ssh_authorized_keys.len(),
                out.display()
            );
        }
        Command::Generate { intent, out } => {
            let intent = load_intent(&intent)?;
            std::fs::create_dir_all(&out)?;
            if intent.output.mode == OutputMode::LinuxToGo {
                let spec = cat.distro(&intent.target.distro_id)?;
                let seed_files = generate_togo_seed_files(&intent, spec, &cat, &BTreeMap::new())?;
                for f in &seed_files {
                    let dest = safe_join_rel(&out, &f.path)?;
                    if let Some(p) = dest.parent() {
                        std::fs::create_dir_all(p)?;
                    }
                    std::fs::write(&dest, &f.contents)?;
                }
                println!(
                    "Generated {} Linux To Go ({}) seed files for {} -> {}",
                    seed_files.len(),
                    TOGO_SEED_LABEL,
                    spec.id,
                    out.display()
                );
            } else {
                let payload = generate_payload(&intent, &cat)?;
                for f in &payload.overlay_files {
                    let dest = safe_join_rel(&out, &f.path)?;
                    if let Some(p) = dest.parent() {
                        std::fs::create_dir_all(p)?;
                    }
                    std::fs::write(&dest, &f.contents)?;
                }
                let grub = render_grub_cfg(&payload.boot_menu, None, None);
                let grub_path = safe_join_rel(&out, &payload.boot_menu.grub_cfg_paths[0])?;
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
        }
        Command::RecipeExport {
            intent,
            name,
            description,
            out,
            share_code,
        } => {
            let intent = load_intent(&intent)?;
            let clean_name = name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let clean_desc = description
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let recipe = GflRecipe::from_intent(&intent, clean_name, clean_desc);
            recipe.validate(Some(&cat))?;
            let rendered = if share_code {
                format!("#r={}", recipe.to_share_code()?)
            } else {
                serde_json::to_string_pretty(&recipe)?
            };
            if let Some(out_path) = out {
                if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&out_path, format!("{rendered}\n"))?;
                println!("Exported recipe -> {}", out_path.display());
            } else {
                println!("{rendered}");
            }
        }
        Command::RecipeImport {
            recipe,
            base_intent,
            allow_dotfiles,
            out,
        } => {
            let parsed_recipe = parse_recipe_arg(&recipe, &cat)?;
            let mut intent = load_intent(&base_intent)?;
            parsed_recipe.apply_to_intent_with_options(&mut intent, allow_dotfiles);
            if let Err(errs) = intent.validate() {
                return Err(CliError::Validation(
                    errs.into_iter()
                        .next()
                        .expect("non-empty validation errors"),
                ));
            }
            if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            let rendered = serde_json::to_string_pretty(&intent)?;
            std::fs::write(&out, format!("{rendered}\n"))?;
            println!(
                "Imported recipe (distro={}, safety_mode=interactive_storage) -> {}",
                intent.target.distro_id,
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
        Command::ExportVentoy {
            intent,
            out,
            image_path,
            replace_templates,
            bundle_packages,
            offline_cache_dir,
        } => {
            let intent = load_intent(&intent)?;
            let _ = generate_payload(&intent, &cat)?;
            let (cache_dir, pinned_shas, _temp_guard) =
                resolve_cli_offline_cache(&intent, &cat, bundle_packages, offline_cache_dir)
                    .await?;
            let payload = generate_payload_with_pinned_hashes(&intent, &cat, &pinned_shas)?;
            let files = export_ventoy_bundle_with_mode(
                &payload,
                &out,
                image_path.as_deref(),
                replace_templates,
            )?;
            let mut extra_files = 0usize;
            if let Some(ref cdir) = cache_dir {
                let (cf, _) = export_offline_cache_to_ventoy(cdir, &out)?;
                extra_files = cf;
            }
            println!(
                "Exported Ventoy bundle ({} files, +{} offline cached files) -> {}",
                files.len(),
                extra_files,
                out.display()
            );
        }
        Command::VentoyList { dir, json } => {
            let recipes = inspect_ventoy_recipes(&dir)?;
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
        }
        Command::VentoyRemove { dir, template } => {
            let removed = remove_ventoy_recipe(&dir, &template)?;
            if removed {
                println!("Removed Ventoy recipe `{template}` from {}", dir.display());
            } else {
                return Err(CliError::Msg(format!(
                    "Ventoy recipe `{template}` not found under {}",
                    dir.display()
                )));
            }
        }
        Command::PrefetchPackages { intent, out } => {
            let intent = load_intent(&intent)?;
            let _ = generate_payload(&intent, &cat)?;
            let client = build_client();
            let cache_root = cli_catalog_cache_dir()
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join("offline-packages");
            let manifest =
                prefetch_offline_bundle(&client, &intent, &cat, &cache_root, &out, None, |ev| {
                    if let OfflineCacheEvent::DownloadingAsset {
                        label,
                        item_index,
                        item_total,
                        bytes_done,
                        bytes_total,
                    } = ev
                        && bytes_done == bytes_total
                        && bytes_total > 0
                    {
                        eprintln!("   [{item_index}/{item_total}] {label}");
                    }
                })
                .await?;
            println!(
                "Prefetched offline GFLCACHE ({} direct packages, {} OSTree refs, {:.1} MiB) -> {}",
                manifest.direct_packages.len(),
                manifest.ostree_refs.len(),
                manifest.total_bytes as f64 / (1024.0 * 1024.0),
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
                    DownloadEvent::Progress {
                        downloaded,
                        total,
                        speed_bps,
                        eta_secs,
                    } if total > 0 => {
                        let pct = (downloaded * 100) / total;
                        if pct != last_pct && pct.is_multiple_of(5) {
                            let speed_note = speed_bps
                                .map(|b| format!(" · {:.1} MB/s", b as f64 / (1024.0 * 1024.0)))
                                .unwrap_or_default();
                            let eta_note = eta_secs
                                .filter(|&s| s > 0)
                                .map(|s| format!(" · ETA {s}s"))
                                .unwrap_or_default();
                            eprintln!(
                                "   {pct}% ({} / {} MiB{speed_note}{eta_note})",
                                downloaded >> 20,
                                total >> 20
                            );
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
        Command::DownloadTogo {
            distro,
            out,
            region,
            timezone,
        } => {
            let (path, sha) =
                download_togo_golden_image(&cat, &distro, &out, region.into(), &timezone).await?;
            println!(
                "Saved verified Linux To Go golden image (sha256={}) -> {}",
                sha,
                path.display()
            );
        }
        Command::VerifyIso {
            iso,
            distro,
            sha256,
            json,
        } => {
            let (analysis, _) = analyze(&iso)?;
            check_layout(&analysis)?;
            let layout = select_usb_layout(&analysis)?;
            let expected = match (sha256, distro) {
                (Some(explicit), _) => Some(explicit.trim().to_ascii_lowercase()),
                (None, Some(d_id)) => {
                    let spec = cat.distro(&d_id)?;
                    Some(resolve_expected_sha256(&build_client(), &spec.iso).await?)
                }
                (None, None) => None,
            };
            let actual = if expected.is_some() || json {
                Some(sha256_file(&iso)?)
            } else {
                None
            };
            if let (Some(exp), Some(act)) = (&expected, &actual)
                && !act.eq_ignore_ascii_case(exp)
            {
                return Err(CliError::Msg(format!(
                    "ISO SHA-256 mismatch (expected {exp}, got {act})"
                )));
            }
            if json {
                let out_val = serde_json::json!({
                    "iso": iso,
                    "volume_label": analysis.volume_label,
                    "file_count": analysis.file_count,
                    "total_file_bytes": analysis.total_file_bytes,
                    "has_uefi_x64_loader": analysis.has_uefi_x64_loader,
                    "usb_layout": layout,
                    "sha256": actual,
                    "expected_sha256": expected,
                });
                println!("{}", serde_json::to_string_pretty(&out_val)?);
            } else {
                println!(
                    "OK verified ISO `{}` (label={}, layout={:?}, files={}, sha256={})",
                    iso.display(),
                    analysis.volume_label,
                    layout,
                    analysis.file_count,
                    actual.as_deref().unwrap_or("skipped")
                );
            }
        }
        Command::BuildVirtualUsb {
            intent,
            iso,
            out,
            bundle_packages,
            offline_cache_dir,
        } => {
            let intent = load_intent(&intent)?;
            let _ = generate_payload(&intent, &cat)?;
            let (cache_dir, pinned_shas, _temp_guard) =
                resolve_cli_offline_cache(&intent, &cat, bundle_packages, offline_cache_dir)
                    .await?;
            let payload = generate_payload_with_pinned_hashes(&intent, &cat, &pinned_shas)?;
            let report = build_virtual_usb_with_cache(
                &iso,
                &payload,
                &out,
                cache_dir.as_deref(),
                &mut |_| {},
            )?;
            let mut vf = std::fs::File::open(&out)?;
            let vlen = vf.metadata()?.len();
            let vrep = verify_usb_image(&mut vf, vlen)?;
            println!(
                "Built & verified UEFI {:?} virtual USB ({} files, {} verified hashes, {} MiB, GRUB: {:?}) -> {}",
                report.layout,
                report.files_written,
                vrep.verified_files_count,
                report.bytes_written >> 20,
                report.grub_cfgs_written,
                out.display()
            );
        }
        Command::BuildVirtualTogo {
            intent,
            image,
            out,
            size_gib,
            bundle_packages,
            offline_cache_dir,
        } => {
            let intent = load_intent(&intent)?;
            let spec = cat.distro(&intent.target.distro_id)?;
            let _ = generate_togo_seed_files(&intent, spec, &cat, &BTreeMap::new())?;
            let target_bytes =
                (size_gib.saturating_mul(1024 * 1024 * 1024)).max(MIN_TOGO_DISK_BYTES);
            let (cache_dir, pinned_shas, _temp_guard) =
                resolve_cli_offline_cache(&intent, &cat, bundle_packages, offline_cache_dir)
                    .await?;
            let seed_files = generate_togo_seed_files(&intent, spec, &cat, &pinned_shas)?;
            if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .open(&out)?;
            file.set_len(target_bytes)?;
            let report = write_linux_togo_device(
                &file,
                target_bytes,
                512,
                &image,
                &seed_files,
                ToGoWriteOptions {
                    min_target_bytes: MIN_TOGO_DISK_BYTES,
                    offline_cache_dir: cache_dir,
                    ..ToGoWriteOptions::default()
                },
                None,
                &mut |_| {},
            )?;
            file.sync_all()?;
            println!(
                "Built virtual Linux To Go Portable SSD ({:.1} GiB expanded {}, {} seed files, GFLCACHE={}) -> {}",
                report.expanded_root_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
                TOGO_ROOT_LABEL,
                seed_files.len(),
                report.has_offline_cache,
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
            expected_size,
            expected_serial,
            bundle_packages,
            offline_cache_dir,
            yes,
        } => {
            if !yes {
                return Err(CliError::Msg(
                    "refusing to wipe disk without `--yes` confirmation flag".into(),
                ));
            }
            let intent = load_intent(&intent)?;
            let pre_payload = generate_payload(&intent, &cat)?;
            let _ = gfl_platform_win::normalize_disk_id(&disk)?;
            let svc = native_disk_service();
            let disks = svc.list_usb_disks(allow_fixed_usb)?;
            let found = disks
                .iter()
                .find(|d| gfl_platform_win::disk_ids_match(&d.disk_id, &disk))
                .ok_or_else(|| gfl_platform_win::PlatformError::DiskNotFound(disk.clone()))?;
            verify_disk_identity(found, expected_size, expected_serial.as_deref())?;

            preflight_iso(&iso, &pre_payload, None)?;

            let (cache_dir, pinned_shas, _temp_guard) =
                resolve_cli_offline_cache(&intent, &cat, bundle_packages, offline_cache_dir)
                    .await?;
            let payload = generate_payload_with_pinned_hashes(&intent, &cat, &pinned_shas)?;
            gfl_usb::preflight_iso_with_options(
                &iso,
                &payload,
                Some(found.size_bytes),
                &UsbWriteOptions {
                    max_single_fat32_bytes: Some(MAX_WIN_FAT32_PART_BYTES),
                    force_layout: None,
                    iso9660_max_extent_bytes: None,
                    offline_cache_dir: cache_dir.clone(),
                },
            )?;

            let pinned_serial = expected_serial.as_deref().or(found.serial.as_deref());
            let mut raw = svc.open_raw_usb_verified(
                &disk,
                allow_fixed_usb,
                Some(found.size_bytes),
                pinned_serial,
            )?;
            let disk_id = raw.disk_id.clone();
            let mut last_pct = 101u64;
            let report = write_usb_device_with_options(
                &mut raw.file,
                raw.size_bytes,
                raw.sector_align,
                &iso,
                &payload,
                UsbWriteOptions {
                    max_single_fat32_bytes: Some(MAX_WIN_FAT32_PART_BYTES),
                    force_layout: None,
                    iso9660_max_extent_bytes: None,
                    offline_cache_dir: cache_dir,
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
            let verified =
                gfl_usb::verify_usb_image_aligned(&mut raw.file, raw.size_bytes, raw.sector_align)?;
            raw.finish()?;
            println!(
                "Flashed & verified {} ({}, layout={:?}, {} files, {} verified hashes, GRUB: {:?})",
                disk_id,
                VOLUME_LABEL,
                report.layout,
                report.files_written,
                verified.verified_files_count,
                report.grub_cfgs_written
            );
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
            skip_speed_gate,
            yes,
        } => {
            if !yes {
                return Err(CliError::Msg(
                    "refusing to wipe USB SSD without `--yes` confirmation flag".into(),
                ));
            }
            let intent = load_intent(&intent)?;
            let spec = cat.distro(&intent.target.distro_id)?.clone();
            let _ = generate_togo_seed_files(&intent, &spec, &cat, &BTreeMap::new())?;

            let _ = gfl_platform_win::normalize_disk_id(&disk)?;
            let svc = native_disk_service();
            let disks = svc.list_usb_disks(allow_fixed_usb)?;
            let found = disks
                .iter()
                .find(|d| gfl_platform_win::disk_ids_match(&d.disk_id, &disk))
                .ok_or_else(|| gfl_platform_win::PlatformError::DiskNotFound(disk.clone()))?;
            verify_disk_identity(found, expected_size, expected_serial.as_deref())?;
            if found.size_bytes < MIN_LINUX_TO_GO_DISK_BYTES {
                return Err(CliError::Msg(format!(
                    "Linux To Go requires a >= 32 GB USB SSD (selected drive `{}` is {:.1} GB)",
                    found.disk_id,
                    found.size_bytes as f64 / 1_000_000_000.0
                )));
            }

            let pinned_serial = expected_serial.clone().or_else(|| found.serial.clone());
            if !skip_speed_gate {
                eprintln!(
                    "-> benchmarking 4K random-write throughput on {}...",
                    found.disk_id
                );
                let bench = svc.benchmark_usb_for_togo(
                    &disk,
                    allow_fixed_usb,
                    Some(found.size_bytes),
                    pinned_serial.as_deref(),
                )?;
                eprintln!(
                    "   measured {:.2} MB/s ({:.0} IOPS)",
                    bench.random_4k_write_mbps, bench.iops_4k
                );
                if !bench.qualified_for_linux_to_go {
                    return Err(CliError::Msg(bench.rejection_reason.unwrap_or_else(|| {
                        format!(
                            "drive `{}` failed Linux To Go 5.0 MB/s 4K random-write gate ({:.2} MB/s)",
                            found.disk_id, bench.random_4k_write_mbps
                        )
                    })));
                }
            }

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
                    let cache_dest = cli_catalog_cache_dir()
                        .parent()
                        .unwrap_or_else(|| Path::new("."))
                        .join("isos")
                        .join(&tg.filename);
                    let (dl_path, sha) = download_togo_golden_image(
                        &cat,
                        &spec.id,
                        &cache_dest,
                        intent.localization.region_profile,
                        &intent.localization.timezone,
                    )
                    .await?;
                    (dl_path, Some(sha))
                }
            };

            let (cache_dir, pinned_shas, _temp_guard) =
                resolve_cli_offline_cache(&intent, &cat, bundle_packages, offline_cache_dir)
                    .await?;
            let seed_files = generate_togo_seed_files(&intent, &spec, &cat, &pinned_shas)?;
            let togo_opts = ToGoWriteOptions {
                expected_compressed_sha256: expected_zst_sha,
                offline_cache_dir: cache_dir,
                ..ToGoWriteOptions::default()
            };
            gfl_usb::preflight_linux_togo_image(
                &image_path,
                &seed_files,
                &togo_opts,
                Some(found.size_bytes),
                None,
                &mut |_| {},
            )?;

            let mut raw = svc.open_raw_usb_verified(
                &disk,
                allow_fixed_usb,
                Some(found.size_bytes),
                pinned_serial.as_deref(),
            )?;
            let disk_id = raw.disk_id.clone();
            let mut last_pct = 101u64;
            let report = write_linux_togo_device(
                &mut raw.file,
                raw.size_bytes,
                raw.sector_align,
                &image_path,
                &seed_files,
                togo_opts,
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
            gfl_usb::verify_linux_togo_device(
                &mut raw.file,
                raw.size_bytes,
                raw.sector_align,
                &seed_files,
                report.has_offline_cache,
            )?;
            raw.finish()?;
            println!(
                "Streamed Linux To Go Portable SSD on {} ({:.1} GiB expanded {}, {} seed files, GFLCACHE={})",
                disk_id,
                report.expanded_root_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
                TOGO_ROOT_LABEL,
                seed_files.len(),
                report.has_offline_cache
            );
        }
        Command::VerifyUsb {
            disk,
            allow_fixed_usb,
            json,
        } => {
            let as_path = Path::new(&disk);
            let report = if let Ok(meta) = std::fs::metadata(as_path)
                && meta.is_file()
            {
                let mut f = std::fs::File::open(as_path)?;
                verify_usb_image(&mut f, meta.len())?
            } else {
                let mut raw = native_disk_service().open_raw_usb_verified(
                    &disk,
                    allow_fixed_usb,
                    None,
                    None,
                )?;
                let rep = verify_usb_image(&mut raw.file, raw.size_bytes)?;
                raw.finish()?;
                rep
            };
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
        }
        Command::RestoreUsb {
            disk,
            label,
            allow_fixed_usb,
            expected_size,
            expected_serial,
            yes,
        } => {
            if !yes {
                return Err(CliError::Msg(
                    "refusing to wipe disk without `--yes` confirmation flag".into(),
                ));
            }
            let restored = native_disk_service().restore_usb_full_capacity(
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

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use gfl_catalog::BUNDLED_CATALOG_JSON;
    use gfl_schema::MirrorSelection;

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
    fn clap_cli_schema_is_valid_and_parses_phase6_subcommands() {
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

        let bench = Cli::try_parse_from([
            "gfl",
            "benchmark-disk",
            "--disk",
            "PhysicalDrive2",
            "--allow-fixed-usb",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            bench.cmd,
            Command::BenchmarkDisk {
                allow_fixed_usb: true,
                json: true,
                ..
            }
        ));

        let flash_togo = Cli::try_parse_from([
            "gfl",
            "flash-togo",
            "--intent",
            "intent.json",
            "--image",
            "gfl-togo-ubuntu-26.04-amd64.raw.zst",
            "--disk",
            "/dev/sdb",
            "--allow-fixed-usb",
            "--bundle-packages",
            "--yes",
        ])
        .unwrap();
        assert!(matches!(
            flash_togo.cmd,
            Command::FlashTogo {
                allow_fixed_usb: true,
                bundle_packages: true,
                skip_speed_gate: false,
                yes: true,
                ..
            }
        ));

        let virt_togo = Cli::try_parse_from([
            "gfl",
            "build-virtual-togo",
            "--intent",
            "intent.json",
            "--image",
            "base.raw.zst",
            "--out",
            "portable-ssd.img",
            "--size-gib",
            "64",
        ])
        .unwrap();
        assert!(matches!(
            virt_togo.cmd,
            Command::BuildVirtualTogo { size_gib: 64, .. }
        ));

        let verify_usb =
            Cli::try_parse_from(["gfl", "verify-usb", "--disk", "usb.img", "--json"]).unwrap();
        assert!(matches!(
            verify_usb.cmd,
            Command::VerifyUsb { json: true, .. }
        ));

        let ventoy_rm = Cli::try_parse_from([
            "gfl",
            "ventoy-remove",
            "--dir",
            "/Volumes/Ventoy",
            "--template",
            "/gfl/ventoy/ubuntu-26.04-lts-desktop--alex.yaml",
        ])
        .unwrap();
        assert!(matches!(ventoy_rm.cmd, Command::VentoyRemove { .. }));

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

        let host = Cli::try_parse_from(["gfl", "host-info", "--preflight"]).unwrap();
        assert!(matches!(
            host.cmd,
            Command::HostInfo {
                preflight: true,
                read_wifi: false
            }
        ));
    }

    #[test]
    fn collect_pinned_hashes_from_stage_dir_hashes_regular_direct_packages() {
        let cat = bundled_catalog();
        let intent = sample_intent();
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("direct")).unwrap();
        std::fs::write(tmp.path().join("direct/vscode.rpm"), b"RPM_PAYLOAD").unwrap();

        let pinned = collect_pinned_hashes_from_stage_dir(tmp.path(), &intent, &cat).unwrap();
        assert_eq!(
            pinned.get("vscode").map(String::len),
            Some(64),
            "expected SHA-256 hex digest for staged vscode.rpm"
        );
    }

    #[test]
    fn verify_catalog_requires_signature_unless_allow_unsigned_is_set() {
        let tmp = tempfile::tempdir().unwrap();
        let tmp_json = tmp.path().join("catalog.json");
        std::fs::write(&tmp_json, BUNDLED_CATALOG_JSON).unwrap();

        assert!(
            verify_catalog_offline(&tmp_json, None, &[], false).is_err(),
            "unsigned catalog without .minisig must be rejected by default"
        );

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

        let inline_json = serde_json::to_string(&exported).unwrap();
        let from_json = parse_recipe_arg(&inline_json, &cat).unwrap();
        assert_eq!(from_json, exported);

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
            Some(&share),
            false,
            None,
            "student",
            Some("Lab Student"),
            Some("lab-node-01"),
            "cs101-password",
            vec![
                "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl ta@lab"
                    .to_string(),
            ],
            true,
            true,
        )
        .unwrap();
        assert_eq!(intent.target.distro_id, "fedora-kde-45");
        assert_eq!(intent.target.safety_mode, SafetyMode::InteractiveStorage);
        assert_eq!(intent.identity.username, "student");
        assert_eq!(intent.identity.hostname, "lab-node-01");
        assert!(intent.identity.enable_ssh_server);
        assert_eq!(intent.identity.ssh_authorized_keys.len(), 1);
        assert!(intent.experience.dev_toolchain);

        let deep_link = exported.to_deep_link().unwrap();
        let parsed_deep = parse_recipe_arg(&deep_link, &cat).unwrap();
        assert_eq!(parsed_deep, exported);
    }

    #[test]
    fn keygen_sign_and_verify_catalog_roundtrip_and_rejects_invalid_schema() {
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
        assert!(generate_catalog_keypair_files(&pub_path, &key_path, None, None, false).is_err());

        let (sig_path, signed_pk, verified) = sign_catalog_file(
            &cat_path,
            &key_path,
            None,
            Some("2027-01-15T12:00:00Z"),
            true,
            None,
            None,
            None,
            false,
        )
        .unwrap();
        let on_disk_cat: RemoteCatalog =
            serde_json::from_slice(&std::fs::read(&cat_path).unwrap()).unwrap();
        assert_eq!(
            on_disk_cat.distros.len(),
            4,
            "--enrich-builtins must materialize all 4 distros into signed JSON"
        );
        assert_eq!(signed_pk, pk_b64);
        assert_eq!(verified.generated_at, "2027-01-15T12:00:00Z");

        let (re_verified, used_sig) =
            verify_catalog_offline(&cat_path, Some(sig_path.clone()), &[pk_b64], false).unwrap();
        assert_eq!(re_verified.generated_at, "2027-01-15T12:00:00Z");
        assert_eq!(used_sig.as_deref(), Some(sig_path.as_path()));
        assert!(verify_catalog_offline(&cat_path, Some(sig_path), &[], false).is_err());

        let bad_cat = dir.path().join("bad-catalog.json");
        std::fs::write(&bad_cat, br#"{"schema_version":1,"generated_at":"not-a-timestamp","distros":[],"mirror_pools":{}}"#).unwrap();
        assert!(
            sign_catalog_file(
                &bad_cat, &key_path, None, None, false, None, None, None, false
            )
            .is_err()
        );
    }
}
