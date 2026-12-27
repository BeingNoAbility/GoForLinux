//! Remote catalog (`catalog.v1.json`): Ubuntu 26.04 LTS flagship, regional mirror pools,
//! paired APT Secure Boot EFI metadata, and 3-tier honest offline/online software catalog.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::SCHEMA_VERSION;
use crate::intent::{RegionProfile, UserIntent};
use crate::plan::{OnlineGuidedAppPlan, VendorAptRepoPlan};
use crate::validation::is_safe_url;

static RFC3339_UTC_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$").expect("valid regex"));
static DISTRO_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9._-]{0,63}$").expect("valid regex"));
static VERSION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,31}$").expect("valid regex"));
static CODENAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9-]{1,31}$").expect("valid regex"));
static APT_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._][A-Za-z0-9._/-]{0,63}$").expect("valid regex"));

fn is_safe_apt_token(s: &str) -> bool {
    !s.is_empty() && !s.contains("..") && !s.ends_with('/') && APT_TOKEN_RE.is_match(s)
}

pub(crate) fn is_safe_distro_id(id: &str) -> bool {
    !id.contains("..") && DISTRO_ID_RE.is_match(id)
}

pub fn is_valid_rfc3339_utc(s: &str) -> bool {
    RFC3339_UTC_RE.is_match(s)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteCatalog {
    pub schema_version: u32,
    pub generated_at: String,
    /// Anti-freeze expiration timestamp (RFC 3339 UTC, strictly `> generated_at`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub distros: Vec<DistroSpec>,
    pub mirror_pools: BTreeMap<String, MirrorPool>,
    #[serde(default)]
    pub curated_presets: Vec<CuratedPreset>,
    #[serde(default)]
    pub curated_apps: Vec<CuratedApp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistroFamily {
    Ubuntu,
}

/// Same-repo paired APT packages providing matching SBAT `shimx64.efi.dualsigned`, `mmx64.efi`,
/// and disk-signed `grubx64.efi.signed` (`[PREFIX]=/EFI/ubuntu`) for `P1 (EF00 CIDATA)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EfiAptPairSpec {
    pub component: String,
    pub shim_package: String,
    pub grub_package: String,
    /// Uppercase 40-hex OpenPGP fingerprint of the Ubuntu Archive signing key (`InRelease`).
    pub archive_gpg_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DistroSpec {
    pub id: String,
    pub family: DistroFamily,
    pub adapter: String,
    pub name: String,
    pub version: String,
    pub codename: String,
    pub arch: String,
    #[serde(default)]
    pub scene_badge_i18n: BTreeMap<String, String>,
    #[serde(default)]
    pub summary_i18n: BTreeMap<String, String>,
    pub iso: IsoSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efi_apt: Option<EfiAptPairSpec>,
    pub pools: DistroPools,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IsoSpec {
    pub filename: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub sha256: Option<String>,
    pub checksum_url: String,
    /// Detached OpenPGP signature for `checksum_url` (e.g. `SHA256SUMS.gpg`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum_sig_url: Option<String>,
    /// Uppercase 40-hex OpenPGP fingerprint of the upstream CD Image signing key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpg_fingerprint: Option<String>,
    pub relative_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DistroPools {
    pub iso: String,
    pub pkg: String,
    pub flathub: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolKind {
    Iso,
    Apt,
    Flathub,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MirrorPool {
    pub kind: PoolKind,
    pub probe_path: String,
    pub mirrors: Vec<MirrorEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MirrorEntry {
    pub id: String,
    pub name: String,
    pub regions: Vec<String>,
    pub base_url: String,
    #[serde(default)]
    pub official: bool,
}

impl MirrorPool {
    pub fn official(&self) -> Option<&MirrorEntry> {
        self.mirrors.iter().find(|m| m.official)
    }

    pub fn default_order(&self, region_tags: &[String]) -> Vec<String> {
        let push_unique = |out: &mut Vec<String>, url: &str| {
            if !out.iter().any(|u| u == url) {
                out.push(url.to_string());
            }
        };
        let mut out: Vec<String> = Vec::new();
        for tag in region_tags {
            for m in self
                .mirrors
                .iter()
                .filter(|m| !m.official && m.regions.iter().any(|r| r == tag))
            {
                push_unique(&mut out, &m.base_url);
            }
        }
        for m in self
            .mirrors
            .iter()
            .filter(|m| !m.official && m.regions.iter().any(|r| r == "global"))
        {
            push_unique(&mut out, &m.base_url);
        }
        if let Some(o) = self.official() {
            push_unique(&mut out, &o.base_url);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CuratedPreset {
    pub id: String,
    #[serde(default)]
    pub name_i18n: BTreeMap<String, String>,
    #[serde(default)]
    pub description_i18n: BTreeMap<String, String>,
    pub regions: Vec<String>,
    #[serde(default)]
    pub enables_gaming_ready: bool,
    #[serde(default)]
    pub curated_ids: Vec<String>,
    #[serde(default)]
    pub flatpak_ids: Vec<String>,
}

/// Honest offline/online trust classification surfaced directly in the Desktop & Web UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfflineTier {
    /// Non-`extra-data` Flathub Flatpak verified via Flathub GPG + OSTree delta SquashFS.
    OfflineFlatpak,
    /// Distro APT (`amd64`/`all`) or official GPG-signed vendor APT repo solved into SquashFS.
    OfflineGpgVendorApt,
    /// Official Ubuntu GPG-signed APT package requiring `:i386` multiarch (e.g. Steam);
    /// installed automatically in Stage 2 once online (excluded from `amd64/all` `apt-local.sqfs`).
    OnlineStage2Apt,
    /// Proprietary/runtime-online app without GPG APT repo; guided cleanly once online.
    OnlineGuided,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CuratedApp {
    pub id: String,
    pub name: String,
    pub category: String,
    pub offline_tier: OfflineTier,
    pub regions: Vec<String>,
    #[serde(default)]
    pub description_i18n: BTreeMap<String, String>,
    pub installers: BTreeMap<DistroFamily, AppInstaller>,
}

/// One cryptographically verifiable installation method for a curated app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AppInstaller {
    /// Packages from Ubuntu's own GPG-verified APT archive.
    Apt {
        packages: Vec<String>,
        /// True when the package closure requires `:i386` multiarch (e.g. `steam-installer`),
        /// keeping `apt-local.sqfs` cleanly `amd64/all` and installing automatically in Stage 2.
        #[serde(default)]
        requires_i386: bool,
    },
    /// Official third-party GPG-signed APT repository (e.g. VS Code, Chrome, Edge).
    AptVendorRepo {
        repo_url: String,
        suite: String,
        component: String,
        gpg_fingerprint: String,
        gpg_key_url: String,
        packages: Vec<String>,
    },
    /// Non-`extra-data` Flathub Flatpak (installed `--system` in Stage 1 via loopback HTTP).
    Flatpak {
        app_id: String,
        #[serde(default)]
        needs_ffmpeg_full: bool,
    },
    /// Honest online-only commercial app (never bypasses GPG or hardcodes floating direct URLs).
    OnlineGuided { official_url: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MirrorProbeResult {
    pub mirror_id: String,
    pub name: String,
    pub base_url: String,
    pub official: bool,
    pub reachable: bool,
    #[serde(default)]
    pub http_status: Option<u16>,
    #[serde(default)]
    pub ttfb_ms: Option<u64>,
    #[serde(default)]
    pub throughput_kbps: Option<u64>,
    pub score: f64,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MirrorSpeedReport {
    pub pool_id: String,
    pub region_tags: Vec<String>,
    pub tested_at: u64,
    pub results: Vec<MirrorProbeResult>,
    pub ordered_fallback_urls: Vec<String>,
}

/// Fully expanded software plan for Ubuntu 26.04 LTS.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedSoftware {
    pub apt_packages: Vec<String>,
    /// Multi-arch (`:i386`) distro APT packages deferred cleanly to online Stage 2.
    pub online_apt_packages: Vec<String>,
    pub vendor_apt_repos: Vec<VendorAptRepoPlan>,
    pub flatpak_ids: Vec<String>,
    pub needs_ffmpeg_full: bool,
    pub online_guided: Vec<OnlineGuidedAppPlan>,
    pub gaming_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CatalogLookupError {
    #[error("unknown distro id `{0}`")]
    UnknownDistro(String),
    #[error("distro `{distro}` references missing mirror pool `{pool}`")]
    MissingPool { distro: String, pool: String },
    #[error("unknown curated preset `{0}`")]
    UnknownPreset(String),
    #[error("unknown curated app `{0}`")]
    UnknownApp(String),
    #[error("curated app `{app}` has no installer for {family:?}")]
    NoInstaller { app: String, family: DistroFamily },
    #[error("invalid flatpak app id `{0}`")]
    InvalidFlatpakId(String),
    #[error("invalid catalog entry: {0}")]
    InvalidEntry(String),
}

pub fn region_tags(profile: RegionProfile, timezone: &str) -> Vec<String> {
    let mut tags: Vec<&str> = Vec::new();
    match profile {
        RegionProfile::Cn => tags.push("cn"),
        RegionProfile::Jp => tags.extend(["jp", "apac"]),
        RegionProfile::Kr => tags.extend(["kr", "apac"]),
        RegionProfile::Global => {
            let continent = timezone.split('/').next().unwrap_or("");
            let tz_tags: &[&str] = match (continent, timezone) {
                (_, "Asia/Shanghai" | "Asia/Chongqing" | "Asia/Harbin" | "Asia/Urumqi") => {
                    &["apac"]
                }
                (_, "Asia/Tokyo") => &["jp", "apac"],
                (_, "Asia/Seoul") => &["kr", "apac"],
                (
                    _,
                    "America/Sao_Paulo"
                    | "America/Buenos_Aires"
                    | "America/Argentina/Buenos_Aires"
                    | "America/Santiago"
                    | "America/Bogota"
                    | "America/Lima",
                ) => &["sa", "na"],
                ("America" | "US" | "Canada", _) => &["na"],
                ("Europe", _) => &["eu"],
                ("Africa", _) => &["af", "eu"],
                ("Australia" | "Pacific", _) => &["oc", "apac"],
                ("Asia", _) => &["apac"],
                _ => &[],
            };
            tags.extend_from_slice(tz_tags);
        }
    }
    tags.push("global");
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        if !out.iter().any(|o| o == t) {
            out.push(t.to_string());
        }
    }
    out
}

pub fn region_matches(regions: &[String], region: RegionProfile) -> bool {
    regions.iter().any(|r| r == "*" || r == region.as_str())
}

pub fn is_valid_flatpak_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    parts.len() >= 3
        && id.len() <= 255
        && parts.iter().all(|p| {
            !p.is_empty()
                && !p.starts_with(|c: char| c.is_ascii_digit())
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

fn is_valid_pkg_name(p: &str) -> bool {
    if p.is_empty() || p.len() > 128 {
        return false;
    }
    let (base, arch) = match p.split_once(':') {
        Some((b, a)) => (b, Some(a)),
        None => (p, None),
    };
    let valid_base = !base.is_empty()
        && base.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !base.ends_with('-')
        && base
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".+_-".contains(c));
    let valid_arch = match arch {
        None => true,
        Some(a) => {
            !a.is_empty()
                && !a.contains(':')
                && a.starts_with(|c: char| c.is_ascii_alphanumeric())
                && !a.ends_with('-')
                && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        }
    };
    valid_base && valid_arch
}

fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_valid_gpg_fpr(s: &str) -> bool {
    s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_safe_iso_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name != "."
        && !name.contains("..")
        && !name.ends_with(['.', ' '])
        && name
            .chars()
            .all(|c| c.is_ascii_graphic() && !"/\\:*?\"<>|".contains(c))
}

fn is_safe_relative_repo_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains("://")
        && !path
            .chars()
            .any(|c| c.is_control() || matches!(c, '?' | '#'))
        && path
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

impl RemoteCatalog {
    pub fn distro(&self, id: &str) -> Result<&DistroSpec, CatalogLookupError> {
        self.distros
            .iter()
            .find(|d| d.id == id)
            .ok_or_else(|| CatalogLookupError::UnknownDistro(id.to_string()))
    }

    pub fn pool(
        &self,
        distro: &DistroSpec,
        pool_id: &str,
    ) -> Result<&MirrorPool, CatalogLookupError> {
        self.mirror_pools
            .get(pool_id)
            .ok_or_else(|| CatalogLookupError::MissingPool {
                distro: distro.id.clone(),
                pool: pool_id.to_string(),
            })
    }

    pub fn preset(&self, id: &str) -> Result<&CuratedPreset, CatalogLookupError> {
        self.curated_presets
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| CatalogLookupError::UnknownPreset(id.to_string()))
    }

    pub fn app(&self, id: &str) -> Result<&CuratedApp, CatalogLookupError> {
        self.curated_apps
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(|| CatalogLookupError::UnknownApp(id.to_string()))
    }

    pub fn presets_for_region(&self, region: RegionProfile) -> Vec<&CuratedPreset> {
        self.curated_presets
            .iter()
            .filter(|p| region_matches(&p.regions, region))
            .collect()
    }

    pub fn apps_for_region(&self, region: RegionProfile) -> Vec<&CuratedApp> {
        self.curated_apps
            .iter()
            .filter(|a| region_matches(&a.regions, region))
            .collect()
    }

    pub fn validate(&self) -> Result<(), CatalogLookupError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(CatalogLookupError::InvalidEntry(format!(
                "unsupported catalog schema_version {}",
                self.schema_version
            )));
        }
        if !is_valid_rfc3339_utc(&self.generated_at) {
            return Err(CatalogLookupError::InvalidEntry(format!(
                "invalid RFC 3339 UTC generated_at `{}`",
                self.generated_at
            )));
        }
        let Some(exp) = &self.expires_at else {
            return Err(CatalogLookupError::InvalidEntry(
                "catalog is missing required anti-freeze `expires_at` timestamp".into(),
            ));
        };
        if !is_valid_rfc3339_utc(exp) || exp <= &self.generated_at {
            return Err(CatalogLookupError::InvalidEntry(format!(
                "expires_at `{exp}` must be a valid RFC 3339 UTC timestamp after generated_at"
            )));
        }

        let mut distro_ids = BTreeSet::new();
        for d in &self.distros {
            if !is_safe_distro_id(&d.id) || !distro_ids.insert(&d.id) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid or duplicate distro id `{}`",
                    d.id
                )));
            }
            if !VERSION_RE.is_match(&d.version)
                || !is_safe_distro_id(&d.adapter)
                || !is_safe_distro_id(&d.arch)
                || !CODENAME_RE.is_match(&d.codename)
            {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid metadata on distro `{}`",
                    d.id
                )));
            }
            if !is_safe_iso_filename(&d.iso.filename)
                || d.iso.size_bytes == 0
                || !is_safe_relative_repo_path(&d.iso.relative_path)
                || !d.iso.checksum_url.starts_with("https://")
                || !is_safe_url(&d.iso.checksum_url)
            {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid ISO metadata on distro `{}`",
                    d.id
                )));
            }
            if let Some(sha) = &d.iso.sha256
                && !is_valid_sha256(sha)
            {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid ISO sha256 on distro `{}`",
                    d.id
                )));
            }
            if let Some(sig) = &d.iso.checksum_sig_url
                && (!sig.starts_with("https://") || !is_safe_url(sig))
            {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid checksum_sig_url on distro `{}`",
                    d.id
                )));
            }
            if let Some(fpr) = &d.iso.gpg_fingerprint
                && !is_valid_gpg_fpr(fpr)
            {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid gpg_fingerprint on distro `{}`",
                    d.id
                )));
            }
            if let Some(efi) = &d.efi_apt
                && (!is_safe_apt_token(&efi.component)
                    || !is_valid_pkg_name(&efi.shim_package)
                    || !is_valid_pkg_name(&efi.grub_package)
                    || !is_valid_gpg_fpr(&efi.archive_gpg_fingerprint))
            {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid efi_apt spec on distro `{}`",
                    d.id
                )));
            }
            self.pool(d, &d.pools.iso)?;
            self.pool(d, &d.pools.pkg)?;
            self.pool(d, &d.pools.flathub)?;
        }

        for (pool_id, pool) in &self.mirror_pools {
            if !is_safe_relative_repo_path(&pool.probe_path) || pool.mirrors.is_empty() {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid mirror pool `{pool_id}`"
                )));
            }
            let official_count = pool.mirrors.iter().filter(|m| m.official).count();
            if official_count != 1 {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "mirror pool `{pool_id}` must include exactly one official mirror"
                )));
            }
            let mut mirror_ids = BTreeSet::new();
            for m in &pool.mirrors {
                if !mirror_ids.insert(&m.id)
                    || m.base_url.ends_with('/')
                    || !is_safe_url(&m.base_url)
                {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "invalid mirror `{}` in pool `{pool_id}`",
                        m.id
                    )));
                }
                if matches!(pool.kind, PoolKind::Flathub) && !m.base_url.starts_with("https://") {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "non-HTTPS base_url `{}` in flathub pool `{pool_id}`",
                        m.base_url
                    )));
                }
            }
        }

        let mut app_ids = BTreeSet::new();
        for a in &self.curated_apps {
            if !is_safe_distro_id(&a.id) || !app_ids.insert(&a.id) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid or duplicate curated app id `{}`",
                    a.id
                )));
            }
            for inst in a.installers.values() {
                let tier_matches = matches!(
                    (a.offline_tier, inst),
                    (OfflineTier::OfflineFlatpak, AppInstaller::Flatpak { .. })
                        | (
                            OfflineTier::OfflineGpgVendorApt,
                            AppInstaller::Apt {
                                requires_i386: false,
                                ..
                            } | AppInstaller::AptVendorRepo { .. }
                        )
                        | (
                            OfflineTier::OnlineStage2Apt,
                            AppInstaller::Apt {
                                requires_i386: true,
                                ..
                            }
                        )
                        | (OfflineTier::OnlineGuided, AppInstaller::OnlineGuided { .. })
                );
                if !tier_matches {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "app `{}` offline_tier {:?} does not match installer variant",
                        a.id, a.offline_tier
                    )));
                }
                match inst {
                    AppInstaller::Flatpak { app_id, .. } => {
                        if !is_valid_flatpak_id(app_id) {
                            return Err(CatalogLookupError::InvalidFlatpakId(app_id.clone()));
                        }
                    }
                    AppInstaller::Apt { packages, .. } => {
                        if packages.is_empty() || !packages.iter().all(|p| is_valid_pkg_name(p)) {
                            return Err(CatalogLookupError::InvalidEntry(format!(
                                "invalid APT package in app `{}`",
                                a.id
                            )));
                        }
                    }
                    AppInstaller::AptVendorRepo {
                        repo_url,
                        suite,
                        component,
                        gpg_fingerprint,
                        gpg_key_url,
                        packages,
                    } => {
                        if !repo_url.starts_with("https://")
                            || !is_safe_url(repo_url)
                            || !gpg_key_url.starts_with("https://")
                            || !is_safe_url(gpg_key_url)
                            || !is_valid_gpg_fpr(gpg_fingerprint)
                            || !is_safe_apt_token(suite)
                            || !is_safe_apt_token(component)
                            || packages.is_empty()
                            || !packages.iter().all(|p| is_valid_pkg_name(p))
                        {
                            return Err(CatalogLookupError::InvalidEntry(format!(
                                "invalid vendor APT repo in app `{}`",
                                a.id
                            )));
                        }
                    }
                    AppInstaller::OnlineGuided { official_url } => {
                        if !official_url.starts_with("https://") || !is_safe_url(official_url) {
                            return Err(CatalogLookupError::InvalidEntry(format!(
                                "invalid OnlineGuided URL in app `{}`",
                                a.id
                            )));
                        }
                    }
                }
            }
        }

        let mut preset_ids = BTreeSet::new();
        for p in &self.curated_presets {
            if !is_safe_distro_id(&p.id) || !preset_ids.insert(&p.id) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid or duplicate preset id `{}`",
                    p.id
                )));
            }
            for id in &p.curated_ids {
                self.app(id)?;
            }
            for id in &p.flatpak_ids {
                if !is_valid_flatpak_id(id) {
                    return Err(CatalogLookupError::InvalidFlatpakId(id.clone()));
                }
            }
        }
        Ok(())
    }

    pub fn resolve_software(
        &self,
        intent: &UserIntent,
        family: DistroFamily,
    ) -> Result<ResolvedSoftware, CatalogLookupError> {
        let mut curated: Vec<String> = Vec::new();
        let mut flatpaks: Vec<String> = Vec::new();
        let mut gaming = intent.experience.gaming_ready;

        for pid in &intent.software.preset_ids {
            let preset = self.preset(pid)?;
            gaming |= preset.enables_gaming_ready;
            curated.extend(preset.curated_ids.iter().cloned());
            flatpaks.extend(preset.flatpak_ids.iter().cloned());
        }
        curated.extend(intent.software.curated_ids.iter().cloned());
        flatpaks.extend(intent.software.flatpak_ids.iter().cloned());

        // Ensure an explicitly selected default browser is always installed so Dock pins and
        // `/etc/xdg/mimeapps.list` never dangle on an uninstalled desktop entry.
        match intent.experience.default_browser {
            crate::personalization::DefaultBrowser::Auto => {}
            crate::personalization::DefaultBrowser::Firefox => {
                if !curated.iter().any(|c| c == "firefox")
                    && !flatpaks.iter().any(|f| f == "org.mozilla.firefox")
                {
                    curated.insert(0, "firefox".to_string());
                }
            }
            crate::personalization::DefaultBrowser::Chrome => {
                if !curated.iter().any(|c| c == "chrome") {
                    curated.insert(0, "chrome".to_string());
                }
            }
            crate::personalization::DefaultBrowser::Edge => {
                if !curated.iter().any(|c| c == "edge") {
                    curated.insert(0, "edge".to_string());
                }
            }
        }

        // Zero-Snap Experience always includes Flathub Firefox (with ffmpeg-full) unless
        // the user explicitly chose another browser — and even then keeps Firefox available.
        if intent.experience.zero_snap_experience
            && !flatpaks.iter().any(|f| f == "org.mozilla.firefox")
            && !curated.iter().any(|c| c == "firefox")
        {
            curated.insert(0, "firefox".to_string());
        }

        let mut out = ResolvedSoftware {
            gaming_ready: gaming,
            ..Default::default()
        };
        let mut seen_curated = BTreeSet::new();
        let mut seen_apt = BTreeSet::new();
        let mut seen_online_apt = BTreeSet::new();
        for id in curated {
            if !seen_curated.insert(id.clone()) {
                continue;
            }
            let app = self.app(&id)?;
            let installer =
                app.installers
                    .get(&family)
                    .ok_or_else(|| CatalogLookupError::NoInstaller {
                        app: id.clone(),
                        family,
                    })?;
            match installer {
                AppInstaller::Flatpak {
                    app_id,
                    needs_ffmpeg_full,
                } => {
                    out.needs_ffmpeg_full |= *needs_ffmpeg_full;
                    flatpaks.push(app_id.clone());
                }
                AppInstaller::Apt {
                    packages,
                    requires_i386,
                } => {
                    if *requires_i386 || app.offline_tier == OfflineTier::OnlineStage2Apt {
                        for pkg in packages {
                            if seen_online_apt.insert(pkg.clone()) {
                                out.online_apt_packages.push(pkg.clone());
                            }
                        }
                    } else {
                        for pkg in packages {
                            if seen_apt.insert(pkg.clone()) {
                                out.apt_packages.push(pkg.clone());
                            }
                        }
                    }
                }
                AppInstaller::AptVendorRepo {
                    repo_url,
                    suite,
                    component,
                    gpg_fingerprint,
                    gpg_key_url,
                    packages,
                } => {
                    out.vendor_apt_repos.push(VendorAptRepoPlan {
                        id: app.id.clone(),
                        name: app.name.clone(),
                        repo_url: repo_url.clone(),
                        suite: suite.clone(),
                        component: component.clone(),
                        gpg_fingerprint: gpg_fingerprint.clone(),
                        gpg_key_url: gpg_key_url.clone(),
                        packages: packages.clone(),
                    });
                }
                AppInstaller::OnlineGuided { official_url } => {
                    out.online_guided.push(OnlineGuidedAppPlan {
                        id: app.id.clone(),
                        name: app.name.clone(),
                        official_url: official_url.clone(),
                    });
                }
            }
        }

        let mut seen_flatpak = BTreeSet::new();
        for id in flatpaks {
            if !is_valid_flatpak_id(&id) {
                return Err(CatalogLookupError::InvalidFlatpakId(id));
            }
            if id == "org.mozilla.firefox" || id == "org.videolan.VLC" {
                out.needs_ffmpeg_full = true;
            }
            if seen_flatpak.insert(id.clone()) {
                out.flatpak_ids.push(id);
            }
        }
        Ok(out)
    }

    pub fn resolve_software_for_distro(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
    ) -> Result<ResolvedSoftware, CatalogLookupError> {
        self.resolve_software(intent, distro.family)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatpak_pkg_and_iso_validation() {
        assert!(is_valid_flatpak_id("org.mozilla.firefox"));
        assert!(!is_valid_flatpak_id("firefox"));
        assert!(!is_valid_flatpak_id("org.mozilla.firefox; rm -rf /"));
        assert!(is_valid_pkg_name("steam-installer"));
        assert!(is_valid_pkg_name("libvulkan1:i386"));
        assert!(!is_valid_pkg_name("-y"));
        assert!(!is_valid_pkg_name("sudo-"));
        assert!(!is_valid_pkg_name("pkg:"));
        assert!(!is_valid_pkg_name("pkg:amd64:extra"));
        assert!(is_safe_iso_filename("ubuntu-26.04.1-desktop-amd64.iso"));
        assert!(!is_safe_iso_filename("../evil.iso"));
    }

    #[test]
    fn region_tags_isolate_explicit_regions_and_global_from_cn_timezone() {
        assert_eq!(
            region_tags(RegionProfile::Global, "Asia/Shanghai"),
            vec!["apac", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Cn, "America/New_York"),
            vec!["cn", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Jp, "Asia/Shanghai"),
            vec!["jp", "apac", "global"]
        );
    }
}
