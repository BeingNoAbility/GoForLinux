//! Remote catalog (`catalog.v1.json`): distros, regional mirror pools, curated presets & apps.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::SCHEMA_VERSION;
use crate::intent::{RegionProfile, UserIntent};
use crate::validation::is_safe_url;

static GENERATED_AT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$").expect("valid regex"));
static DISTRO_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9._-]{0,63}$").expect("valid regex"));
static VERSION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,31}$").expect("valid regex"));
static CODENAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9-]{1,31}$").expect("valid regex"));

pub(crate) fn is_safe_distro_id(id: &str) -> bool {
    !id.contains("..") && DISTRO_ID_RE.is_match(id)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteCatalog {
    pub schema_version: u32,
    pub generated_at: String,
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
    Fedora,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DistroSpec {
    pub id: String,
    pub family: DistroFamily,
    /// Adapter id, e.g. `ubuntu-subiquity-v1` or `fedora-anaconda-live-v1`.
    pub adapter: String,
    pub name: String,
    pub version: String,
    /// Ubuntu series codename (e.g. `resolute`); `None` for Fedora.
    #[serde(default)]
    pub codename: Option<String>,
    pub arch: String,
    #[serde(default)]
    pub scene_badge_i18n: BTreeMap<String, String>,
    #[serde(default)]
    pub summary_i18n: BTreeMap<String, String>,
    pub iso: IsoSpec,
    /// Optional pre-installed `.raw.zst` Golden Portable SSD image for `OutputMode::LinuxToGo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub togo: Option<ToGoImageSpec>,
    pub pools: DistroPools,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToGoImageSpec {
    pub filename: String,
    pub compressed_bytes: u64,
    pub uncompressed_bytes: u64,
    /// Optional pinned SHA-256 of the `.raw.zst` stream; when `None`, resolved via `checksum_url`.
    #[serde(default)]
    pub sha256: Option<String>,
    pub checksum_url: String,
    pub relative_path: String,
    pub pool: String,
    pub root_fs: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IsoSpec {
    pub filename: String,
    pub size_bytes: u64,
    /// Pinned SHA-256. When `None`, the downloader fetches `checksum_url` from the
    /// **official** host (never from a mirror) and extracts the hash for `filename`.
    #[serde(default)]
    pub sha256: Option<String>,
    /// Official checksum file (`SHA256SUMS` or Fedora `CHECKSUM`).
    pub checksum_url: String,
    /// Path of the ISO relative to every base URL of the ISO mirror pool.
    pub relative_path: String,
}

/// Which mirror pool to use for each kind of traffic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DistroPools {
    pub iso: String,
    pub pkg: String,
    #[serde(default)]
    pub rpmfusion: Option<String>,
    pub flathub: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolKind {
    Iso,
    Apt,
    Dnf,
    Rpmfusion,
    Flathub,
}

/// A set of equivalent mirrors. Every `base_url` points at the *same* directory root,
/// so any relative path (e.g. `probe_path`, `IsoSpec::relative_path`) works on all of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MirrorPool {
    pub kind: PoolKind,
    /// Small, always-present file used for reachability / latency probes.
    pub probe_path: String,
    pub mirrors: Vec<MirrorEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MirrorEntry {
    pub id: String,
    pub name: String,
    /// Region tags: `global`, `na`, `sa`, `eu`, `apac`, `cn`, `jp`, `kr`, `oc`, `af`.
    pub regions: Vec<String>,
    /// No trailing slash.
    pub base_url: String,
    /// The upstream/official endpoint. Always kept as the final fallback.
    #[serde(default)]
    pub official: bool,
}

impl MirrorPool {
    pub fn official(&self) -> Option<&MirrorEntry> {
        self.mirrors.iter().find(|m| m.official)
    }

    /// Default fallback order for a set of region tags without probing:
    /// most-specific region matches first, then `global`-tagged non-official mirrors,
    /// and the official upstream endpoint last.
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
    /// Regional recommendation affinity tags (`*` = universal). Represents UI recommendation
    /// priority only — presets remain selectable and valid across all download mirror regions.
    pub regions: Vec<String>,
    #[serde(default)]
    pub enables_gaming_ready: bool,
    #[serde(default)]
    pub curated_ids: Vec<String>,
    #[serde(default)]
    pub flatpak_ids: Vec<String>,
}

/// How a curated app is provisioned on immutable / atomic distros (e.g. `fedora-atomic-v1` / Bazzite).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImmutableAppInstaller {
    /// Already pre-baked inside the base immutable OS image (zero post-boot package installs).
    PreBaked {
        #[serde(default)]
        enables_gaming_ready: bool,
    },
    /// Installed via Flatpak on immutable distros (eligible for `GFLCACHE` offline sideloading).
    Flatpak { app_id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CuratedApp {
    pub id: String,
    pub name: String,
    pub category: String,
    /// Regional recommendation affinity tags (`*` = universal). Represents UI recommendation
    /// priority only — apps remain searchable, selectable, and valid across all mirror regions.
    pub regions: Vec<String>,
    #[serde(default)]
    pub description_i18n: BTreeMap<String, String>,
    /// How to install this app on each mutable distro family.
    pub installers: BTreeMap<DistroFamily, AppInstaller>,
    /// Optional override for immutable / atomic distros (`fedora-atomic-v1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub immutable_installer: Option<ImmutableAppInstaller>,
}

/// One installation method for a curated app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AppInstaller {
    /// Packages from the distro's own (speed-tested) APT mirrors.
    Apt { packages: Vec<String> },
    /// Packages from Fedora repos (optionally requiring RPM Fusion).
    Dnf {
        packages: Vec<String>,
        #[serde(default)]
        needs_rpmfusion: bool,
    },
    /// Vendor `.deb` downloaded from an official URL (vendor repos get registered by the package).
    DirectDeb {
        url: String,
        #[serde(default)]
        sha256: Option<String>,
    },
    /// Vendor `.rpm` downloaded from an official URL.
    DirectRpm {
        url: String,
        #[serde(default)]
        sha256: Option<String>,
    },
    /// Delegate to Flathub (installed in the pre-desktop phase).
    Flatpak { app_id: String },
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
    /// Unix timestamp (seconds).
    pub tested_at: u64,
    pub results: Vec<MirrorProbeResult>,
    /// Fastest reachable mirrors first; the official endpoint is always included
    /// (appended last if it did not rank among the fastest).
    pub ordered_fallback_urls: Vec<String>,
}

/// Fully expanded software plan for one distro family.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedSoftware {
    pub native: Vec<ResolvedNativeApp>,
    pub flatpak_ids: Vec<String>,
    pub gaming_ready: bool,
    pub needs_rpmfusion: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedNativeApp {
    pub id: String,
    pub name: String,
    pub installer: AppInstaller,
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

/// Map a region profile + IANA timezone to mirror region tags (most specific first).
///
/// Explicit regional profiles (`cn`, `jp`, `kr`) strictly isolate mirror selection to that region
/// (plus `global` fallback) without leaking host timezone tags from another country.
/// Under `RegionProfile::Global`, timezone hints refine geographic affinity (`na`, `eu`, `apac`,
/// etc.) while deliberately mapping Mainland China timezones (`Asia/Shanghai`, etc.) to `apac`
/// rather than `cn` so switching to `Global` genuinely leaves China mirrors.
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

/// Canonical Flathub Flatpak IDs providing Fcitx5 + language addon on immutable KDE Atomic
/// systems (e.g. Bazzite KDE 45+, which ships without native `fcitx5` RPMs).
///
/// Single source of truth shared by `RemoteCatalog::resolve_software_for_distro`, `GFLCACHE`
/// offline prefetching, `TargetPlanMeta`, `setup-receipt.html`, and `gfl-agent`.
pub fn atomic_ime_flatpak_ids(ime: crate::intent::ImePreset) -> &'static [&'static str] {
    match ime {
        crate::intent::ImePreset::None => &[],
        crate::intent::ImePreset::Pinyin => {
            &["org.fcitx.Fcitx5", "org.fcitx.Fcitx5.Addon.ChineseAddons"]
        }
        crate::intent::ImePreset::Mozc => &["org.fcitx.Fcitx5", "org.fcitx.Fcitx5.Addon.Mozc"],
        crate::intent::ImePreset::Hangul => &["org.fcitx.Fcitx5", "org.fcitx.Fcitx5.Addon.Hangul"],
    }
}

/// `true` if a region list (`*`, `global`, `cn`, ...) applies to `region`.
pub fn region_matches(regions: &[String], region: RegionProfile) -> bool {
    regions.iter().any(|r| r == "*" || r == region.as_str())
}

/// Reverse-DNS Flatpak id check (`org.videolan.VLC`): >= 3 segments, safe chars only.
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
    !p.is_empty()
        && p.len() <= 128
        && p.starts_with(|c: char| c.is_ascii_alphanumeric())
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".+_-:".contains(c))
}

fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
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

/// Safe non-empty forward-slash relative path within a mirror pool (no leading `/`, `\`, `..`,
/// empty segments, scheme injections, or control characters).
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

    /// Presets with regional recommendation affinity for `region` (UI ordering / CLI display).
    pub fn presets_for_region(&self, region: RegionProfile) -> Vec<&CuratedPreset> {
        self.curated_presets
            .iter()
            .filter(|p| region_matches(&p.regions, region))
            .collect()
    }

    /// Curated apps with regional recommendation affinity for `region` (UI ordering / CLI display).
    pub fn apps_for_region(&self, region: RegionProfile) -> Vec<&CuratedApp> {
        self.curated_apps
            .iter()
            .filter(|a| region_matches(&a.regions, region))
            .collect()
    }

    /// Check internal consistency, uniqueness, and URL/package safety across all catalog entries.
    pub fn validate(&self) -> Result<(), CatalogLookupError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(CatalogLookupError::InvalidEntry(format!(
                "unsupported catalog schema_version {}",
                self.schema_version
            )));
        }
        if !GENERATED_AT_RE.is_match(&self.generated_at) {
            return Err(CatalogLookupError::InvalidEntry(format!(
                "invalid RFC 3339 UTC generated_at `{}`",
                self.generated_at
            )));
        }

        let mut distro_ids = BTreeSet::new();
        for d in &self.distros {
            if !is_safe_distro_id(&d.id) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid distro id `{}`",
                    d.id
                )));
            }
            if !distro_ids.insert(&d.id) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "duplicate distro id `{}`",
                    d.id
                )));
            }
            if !VERSION_RE.is_match(&d.version) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid version `{}` on distro `{}`",
                    d.version, d.id
                )));
            }
            if !is_safe_distro_id(&d.adapter) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid adapter `{}` on distro `{}`",
                    d.adapter, d.id
                )));
            }
            if !is_safe_distro_id(&d.arch) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid arch `{}` on distro `{}`",
                    d.arch, d.id
                )));
            }
            if matches!(d.family, DistroFamily::Ubuntu)
                && !d
                    .codename
                    .as_deref()
                    .is_some_and(|c| CODENAME_RE.is_match(c))
            {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "APT distro `{}` must define a valid ASCII codename",
                    d.id
                )));
            }
            if !is_safe_iso_filename(&d.iso.filename) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "unsafe ISO filename `{}` on distro `{}`",
                    d.iso.filename, d.id
                )));
            }
            if d.iso.size_bytes == 0 {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "ISO size_bytes must be > 0 on distro `{}`",
                    d.id
                )));
            }
            if !is_safe_relative_repo_path(&d.iso.relative_path) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "unsafe ISO relative_path `{}` on distro `{}`",
                    d.iso.relative_path, d.id
                )));
            }
            if !d.iso.checksum_url.starts_with("https://") || !is_safe_url(&d.iso.checksum_url) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "unsafe or non-HTTPS checksum_url on distro `{}`",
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
            self.pool(d, &d.pools.iso)?;
            self.pool(d, &d.pools.pkg)?;
            self.pool(d, &d.pools.flathub)?;
            if let Some(rf) = &d.pools.rpmfusion {
                self.pool(d, rf)?;
            }
            if let Some(tg) = &d.togo {
                if !is_safe_iso_filename(&tg.filename)
                    || !(tg.filename.ends_with(".raw.zst") || tg.filename.ends_with(".img.zst"))
                {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "unsafe or non-.zst Linux To Go filename `{}` on distro `{}`",
                        tg.filename, d.id
                    )));
                }
                if tg.compressed_bytes == 0 || tg.uncompressed_bytes < tg.compressed_bytes {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "invalid Linux To Go byte sizes on distro `{}`",
                        d.id
                    )));
                }
                if tg.root_fs.trim().is_empty() {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "empty Linux To Go root_fs on distro `{}`",
                        d.id
                    )));
                }
                if !is_safe_relative_repo_path(&tg.relative_path) {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "unsafe Linux To Go relative_path `{}` on distro `{}`",
                        tg.relative_path, d.id
                    )));
                }
                if !tg.checksum_url.starts_with("https://") || !is_safe_url(&tg.checksum_url) {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "unsafe or non-HTTPS Linux To Go checksum_url on distro `{}`",
                        d.id
                    )));
                }
                if let Some(sha) = &tg.sha256
                    && !is_valid_sha256(sha)
                {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "invalid Linux To Go sha256 on distro `{}`",
                        d.id
                    )));
                }
                self.pool(d, &tg.pool)?;
            }
        }

        for (pool_id, pool) in &self.mirror_pools {
            if !is_safe_relative_repo_path(&pool.probe_path) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "unsafe probe_path `{}` in pool `{pool_id}`",
                    pool.probe_path
                )));
            }
            if pool.mirrors.is_empty() {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "mirror pool `{pool_id}` must not be empty"
                )));
            }
            let official_count = pool.mirrors.iter().filter(|m| m.official).count();
            if official_count != 1 {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "mirror pool `{pool_id}` must include exactly one official fallback mirror (found {official_count})"
                )));
            }
            let mut mirror_ids = BTreeSet::new();
            for m in &pool.mirrors {
                if !mirror_ids.insert(&m.id) {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "duplicate mirror id `{}` in pool `{pool_id}`",
                        m.id
                    )));
                }
                if m.base_url.ends_with('/') || !is_safe_url(&m.base_url) {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "unsafe or trailing-slash base_url `{}` in pool `{pool_id}`",
                        m.base_url
                    )));
                }
                if matches!(pool.kind, PoolKind::Rpmfusion | PoolKind::Flathub)
                    && !m.base_url.starts_with("https://")
                {
                    return Err(CatalogLookupError::InvalidEntry(format!(
                        "non-HTTPS base_url `{}` in {:?} pool `{pool_id}`",
                        m.base_url, pool.kind
                    )));
                }
            }
        }

        let mut app_ids = BTreeSet::new();
        for a in &self.curated_apps {
            if !is_safe_distro_id(&a.id) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid curated app id `{}`",
                    a.id
                )));
            }
            if !app_ids.insert(&a.id) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "duplicate curated app id `{}`",
                    a.id
                )));
            }
            if let Some(ImmutableAppInstaller::Flatpak { app_id }) = &a.immutable_installer
                && !is_valid_flatpak_id(app_id)
            {
                return Err(CatalogLookupError::InvalidFlatpakId(app_id.clone()));
            }
            for inst in a.installers.values() {
                match inst {
                    AppInstaller::Flatpak { app_id } => {
                        if !is_valid_flatpak_id(app_id) {
                            return Err(CatalogLookupError::InvalidFlatpakId(app_id.clone()));
                        }
                    }
                    AppInstaller::Apt { packages } | AppInstaller::Dnf { packages, .. } => {
                        if packages.is_empty() || !packages.iter().all(|p| is_valid_pkg_name(p)) {
                            return Err(CatalogLookupError::InvalidEntry(format!(
                                "invalid package name in app `{}`",
                                a.id
                            )));
                        }
                    }
                    AppInstaller::DirectDeb { url, sha256 }
                    | AppInstaller::DirectRpm { url, sha256 } => {
                        if !(url.starts_with("https://") && is_safe_url(url)) {
                            return Err(CatalogLookupError::InvalidEntry(format!(
                                "unsafe or non-HTTPS direct download URL `{url}` in app `{}`",
                                a.id
                            )));
                        }
                        if let Some(h) = sha256
                            && !is_valid_sha256(h)
                        {
                            return Err(CatalogLookupError::InvalidEntry(format!(
                                "invalid sha256 in app `{}`",
                                a.id
                            )));
                        }
                    }
                }
            }
        }

        let mut preset_ids = BTreeSet::new();
        for p in &self.curated_presets {
            if !is_safe_distro_id(&p.id) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "invalid preset id `{}`",
                    p.id
                )));
            }
            if !preset_ids.insert(&p.id) {
                return Err(CatalogLookupError::InvalidEntry(format!(
                    "duplicate preset id `{}`",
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

    /// Expand presets + explicit selections into a de-duplicated install plan.
    ///
    /// Curated apps whose installer for this family is `Flatpak` are moved into the
    /// Flatpak list, so every Flatpak goes through the pre-desktop phase.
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

        let mut out = ResolvedSoftware {
            gaming_ready: gaming,
            ..Default::default()
        };
        let mut seen_native = BTreeSet::new();
        for id in curated {
            if !seen_native.insert(id.clone()) {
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
                AppInstaller::Flatpak { app_id } => flatpaks.push(app_id.clone()),
                other => {
                    if matches!(
                        other,
                        AppInstaller::Dnf {
                            needs_rpmfusion: true,
                            ..
                        }
                    ) {
                        out.needs_rpmfusion = true;
                    }
                    out.native.push(ResolvedNativeApp {
                        id: app.id.clone(),
                        name: app.name.clone(),
                        installer: other.clone(),
                    });
                }
            }
        }

        let mut seen_flatpak = BTreeSet::new();
        for id in flatpaks {
            if !is_valid_flatpak_id(&id) {
                return Err(CatalogLookupError::InvalidFlatpakId(id));
            }
            if seen_flatpak.insert(id.clone()) {
                out.flatpak_ids.push(id);
            }
        }
        Ok(out)
    }

    /// Distro-aware software plan: delegates to [`Self::resolve_software`] on mutable package-managed
    /// distros, and adapts curated native apps cleanly onto immutable `fedora-atomic-v1` (Bazzite)
    /// systems where Steam & gaming drivers are pre-baked in `/usr` and desktop apps install as
    /// Flatpaks (eligible for `GFLCACHE` offline sideloading, zero `dnf` invocation).
    pub fn resolve_software_for_distro(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
    ) -> Result<ResolvedSoftware, CatalogLookupError> {
        if distro.adapter != "fedora-atomic-v1" {
            return self.resolve_software(intent, distro.family);
        }

        let mut curated: Vec<String> = Vec::new();
        let mut raw_flatpaks: Vec<String> = Vec::new();
        let mut gaming = intent.experience.gaming_ready;

        for pid in &intent.software.preset_ids {
            let preset = self.preset(pid)?;
            gaming |= preset.enables_gaming_ready;
            curated.extend(preset.curated_ids.iter().cloned());
            raw_flatpaks.extend(preset.flatpak_ids.iter().cloned());
        }
        curated.extend(intent.software.curated_ids.iter().cloned());
        raw_flatpaks.extend(intent.software.flatpak_ids.iter().cloned());

        let mut flatpaks = Vec::new();
        let mut seen_fp = BTreeSet::new();
        let mut push_fp = |fp_id: &str| {
            if seen_fp.insert(fp_id.to_string()) {
                flatpaks.push(fp_id.to_string());
            }
        };

        // On immutable `fedora-atomic-v1` targets, consult `immutable_installer` FIRST so
        // curated apps that only define `immutable_installer` (or `PreBaked`) succeed without
        // requiring a mutable `installers[Fedora]` entry.
        let mut seen_curated = BTreeSet::new();
        for id in curated {
            if !seen_curated.insert(id.clone()) {
                continue;
            }
            let app = self.app(&id)?;
            match &app.immutable_installer {
                Some(ImmutableAppInstaller::PreBaked {
                    enables_gaming_ready,
                }) => {
                    gaming |= *enables_gaming_ready;
                }
                Some(ImmutableAppInstaller::Flatpak { app_id }) => {
                    push_fp(app_id);
                }
                None => {
                    if let Some(AppInstaller::Flatpak { app_id }) =
                        app.installers.get(&distro.family)
                    {
                        raw_flatpaks.push(app_id.clone());
                    }
                }
            }
        }
        for id in &raw_flatpaks {
            if !is_valid_flatpak_id(id) {
                return Err(CatalogLookupError::InvalidFlatpakId(id.clone()));
            }
            push_fp(id);
        }
        for &ime_fp in atomic_ime_flatpak_ids(intent.experience.ime_preset) {
            push_fp(ime_fp);
        }

        Ok(ResolvedSoftware {
            native: Vec::new(),
            flatpak_ids: flatpaks,
            gaming_ready: gaming,
            needs_rpmfusion: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_catalog_with_direct_urls(deb_url: &str, rpm_url: &str) -> RemoteCatalog {
        let mut installers = BTreeMap::new();
        installers.insert(
            DistroFamily::Ubuntu,
            AppInstaller::DirectDeb {
                url: deb_url.to_string(),
                sha256: None,
            },
        );
        installers.insert(
            DistroFamily::Fedora,
            AppInstaller::DirectRpm {
                url: rpm_url.to_string(),
                sha256: None,
            },
        );

        let mut mirror_pools = BTreeMap::new();
        for (id, kind) in [
            ("iso-pool", PoolKind::Iso),
            ("pkg-pool", PoolKind::Apt),
            ("flathub", PoolKind::Flathub),
        ] {
            mirror_pools.insert(
                id.to_string(),
                MirrorPool {
                    kind,
                    probe_path: "probe".to_string(),
                    mirrors: vec![MirrorEntry {
                        id: "official".to_string(),
                        name: "Official".to_string(),
                        regions: vec!["global".to_string()],
                        base_url: "https://example.org/repo".to_string(),
                        official: true,
                    }],
                },
            );
        }

        RemoteCatalog {
            schema_version: SCHEMA_VERSION,
            generated_at: "2026-12-11T08:00:00Z".to_string(),
            distros: vec![DistroSpec {
                id: "ubuntu-26.04-lts-desktop".to_string(),
                family: DistroFamily::Ubuntu,
                adapter: "ubuntu-subiquity-v1".to_string(),
                name: "Ubuntu 26.04 LTS".to_string(),
                version: "26.04.1".to_string(),
                codename: Some("resolute".to_string()),
                arch: "amd64".to_string(),
                scene_badge_i18n: BTreeMap::new(),
                summary_i18n: BTreeMap::new(),
                iso: IsoSpec {
                    filename: "ubuntu-26.04.1-desktop-amd64.iso".to_string(),
                    size_bytes: 1024,
                    sha256: None,
                    checksum_url: "https://releases.ubuntu.com/26.04/SHA256SUMS".to_string(),
                    relative_path: "26.04/ubuntu-26.04.1-desktop-amd64.iso".to_string(),
                },
                togo: None,
                pools: DistroPools {
                    iso: "iso-pool".to_string(),
                    pkg: "pkg-pool".to_string(),
                    rpmfusion: None,
                    flathub: "flathub".to_string(),
                },
            }],
            mirror_pools,
            curated_presets: Vec::new(),
            curated_apps: vec![CuratedApp {
                id: "vendor-app".to_string(),
                name: "Vendor App".to_string(),
                category: "browser".to_string(),
                regions: vec!["*".to_string()],
                description_i18n: BTreeMap::new(),
                installers,
                immutable_installer: None,
            }],
        }
    }

    #[test]
    fn direct_deb_and_rpm_enforce_https() {
        let ok = sample_catalog_with_direct_urls(
            "https://vendor.example.com/pkg/app_amd64.deb",
            "https://vendor.example.com/pkg/app_x86_64.rpm",
        );
        assert!(ok.validate().is_ok());

        let http_deb = sample_catalog_with_direct_urls(
            "http://vendor.example.com/pkg/app_amd64.deb",
            "https://vendor.example.com/pkg/app_x86_64.rpm",
        );
        let err_deb = http_deb.validate().unwrap_err();
        assert!(
            matches!(&err_deb, CatalogLookupError::InvalidEntry(msg) if msg.contains("non-HTTPS")),
            "expected non-HTTPS InvalidEntry for DirectDeb, got {err_deb:?}"
        );

        let http_rpm = sample_catalog_with_direct_urls(
            "https://vendor.example.com/pkg/app_amd64.deb",
            "http://vendor.example.com/pkg/app_x86_64.rpm",
        );
        let err_rpm = http_rpm.validate().unwrap_err();
        assert!(
            matches!(&err_rpm, CatalogLookupError::InvalidEntry(msg) if msg.contains("non-HTTPS")),
            "expected non-HTTPS InvalidEntry for DirectRpm, got {err_rpm:?}"
        );
    }

    #[test]
    fn catalog_validate_enforces_relative_paths_official_mirror_and_https_pools() {
        let base = sample_catalog_with_direct_urls(
            "https://vendor.example.com/pkg/app_amd64.deb",
            "https://vendor.example.com/pkg/app_x86_64.rpm",
        );

        for bad_path in [
            "",
            "/abs/path.iso",
            "a\\b.iso",
            "../escape.iso",
            "bad\n.iso",
        ] {
            let mut c = base.clone();
            c.distros[0].iso.relative_path = bad_path.to_string();
            assert!(c.validate().is_err(), "expected rejection for `{bad_path}`");

            let mut c_probe = base.clone();
            c_probe.mirror_pools.get_mut("iso-pool").unwrap().probe_path = bad_path.to_string();
            assert!(
                c_probe.validate().is_err(),
                "expected probe_path rejection for `{bad_path}`"
            );
        }

        let mut empty_pool = base.clone();
        empty_pool
            .mirror_pools
            .get_mut("iso-pool")
            .unwrap()
            .mirrors
            .clear();
        assert!(empty_pool.validate().is_err());

        let mut no_official = base.clone();
        no_official
            .mirror_pools
            .get_mut("iso-pool")
            .unwrap()
            .mirrors[0]
            .official = false;
        assert!(no_official.validate().is_err());

        let mut http_flathub = base.clone();
        http_flathub
            .mirror_pools
            .get_mut("flathub")
            .unwrap()
            .mirrors[0]
            .base_url = "http://mirror.example.org/flathub".to_string();
        assert!(http_flathub.validate().is_err());

        let mut http_rpmfusion = base;
        http_rpmfusion.mirror_pools.insert(
            "rpmfusion".to_string(),
            MirrorPool {
                kind: PoolKind::Rpmfusion,
                probe_path: "free/fedora/rpmfusion-free-release-45.noarch.rpm".to_string(),
                mirrors: vec![MirrorEntry {
                    id: "official".to_string(),
                    name: "Official".to_string(),
                    regions: vec!["global".to_string()],
                    base_url: "http://download1.rpmfusion.org".to_string(),
                    official: true,
                }],
            },
        );
        assert!(http_rpmfusion.validate().is_err());
    }

    #[test]
    fn flatpak_id_validation() {
        assert!(is_valid_flatpak_id("org.videolan.VLC"));
        assert!(is_valid_flatpak_id("com.heroicgameslauncher.hgl"));
        assert!(is_valid_flatpak_id("io.github.some_user.App-Name"));
        assert!(!is_valid_flatpak_id("vlc"));
        assert!(!is_valid_flatpak_id("org.videolan"));
        assert!(!is_valid_flatpak_id("org.video lan.VLC"));
        assert!(!is_valid_flatpak_id("org.videolan.VLC; rm -rf /"));
        assert!(!is_valid_flatpak_id("org..VLC"));
    }

    #[test]
    fn pkg_name_validation() {
        assert!(is_valid_pkg_name("steam-installer"));
        assert!(is_valid_pkg_name("libvulkan1:i386"));
        assert!(is_valid_pkg_name("g++"));
        assert!(!is_valid_pkg_name("-y"));
        assert!(!is_valid_pkg_name("foo;rm"));
    }

    #[test]
    fn iso_filename_validation() {
        assert!(is_safe_iso_filename("ubuntu-26.04.1-desktop-amd64.iso"));
        assert!(is_safe_iso_filename(
            "Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso"
        ));
        assert!(!is_safe_iso_filename("../evil.iso"));
        assert!(!is_safe_iso_filename("sub/evil.iso"));
        assert!(!is_safe_iso_filename("C:evil.iso"));
    }

    #[test]
    fn region_matching() {
        let all = vec!["*".to_string()];
        let cn = vec!["cn".to_string()];
        assert!(region_matches(&all, RegionProfile::Global));
        assert!(region_matches(&cn, RegionProfile::Cn));
        assert!(!region_matches(&cn, RegionProfile::Global));
    }

    #[test]
    fn region_tags_strictly_isolate_explicit_regions_and_global_from_china_timezone() {
        assert_eq!(
            region_tags(RegionProfile::Jp, "Asia/Shanghai"),
            vec!["jp", "apac", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Kr, "Asia/Shanghai"),
            vec!["kr", "apac", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Global, "Asia/Shanghai"),
            vec!["apac", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Cn, "America/New_York"),
            vec!["cn", "global"]
        );
        assert_eq!(
            region_tags(RegionProfile::Global, "Asia/Tokyo"),
            vec!["jp", "apac", "global"]
        );
    }

    #[test]
    fn atomic_ime_flatpaks_are_included_in_resolve_software_for_distro() {
        let mut cat = sample_catalog_with_direct_urls(
            "https://vendor.example.com/pkg/app_amd64.deb",
            "https://vendor.example.com/pkg/app_x86_64.rpm",
        );
        cat.distros[0].id = "bazzite-kde".into();
        cat.distros[0].family = DistroFamily::Fedora;
        cat.distros[0].adapter = "fedora-atomic-v1".into();

        let mut intent = UserIntent {
            schema_version: SCHEMA_VERSION,
            target: crate::TargetConfig {
                distro_id: "bazzite-kde".into(),
                safety_mode: crate::SafetyMode::InteractiveStorage,
                include_live_entry: true,
            },
            identity: crate::IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: crate::hash_password_sha512("secret123").unwrap(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
            },
            localization: crate::LocalizationConfig {
                locale: "zh_CN.UTF-8".into(),
                timezone: "Asia/Shanghai".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: RegionProfile::Cn,
            },
            network: Default::default(),
            mirrors: Default::default(),
            experience: crate::ExperienceConfig::for_locale("zh_CN.UTF-8"),
            software: Default::default(),
            output: Default::default(),
        };
        let resolved = cat
            .resolve_software_for_distro(&intent, &cat.distros[0])
            .unwrap();
        assert_eq!(
            resolved.flatpak_ids,
            vec![
                "org.fcitx.Fcitx5".to_string(),
                "org.fcitx.Fcitx5.Addon.ChineseAddons".to_string(),
            ]
        );

        intent.experience.ime_preset = crate::ImePreset::Mozc;
        let resolved_jp = cat
            .resolve_software_for_distro(&intent, &cat.distros[0])
            .unwrap();
        assert_eq!(
            resolved_jp.flatpak_ids,
            vec![
                "org.fcitx.Fcitx5".to_string(),
                "org.fcitx.Fcitx5.Addon.Mozc".to_string(),
            ]
        );

        intent.experience.ime_preset = crate::ImePreset::None;
        let resolved_none = cat
            .resolve_software_for_distro(&intent, &cat.distros[0])
            .unwrap();
        assert!(resolved_none.flatpak_ids.is_empty());
    }
}
