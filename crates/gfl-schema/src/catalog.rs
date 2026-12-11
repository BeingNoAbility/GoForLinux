//! Remote catalog (`catalog.v1.json`): distros, regional mirror pools, curated presets & apps.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::intent::{RegionProfile, UserIntent};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
    pub pools: DistroPools,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
pub struct MirrorPool {
    pub kind: PoolKind,
    /// Small, always-present file used for reachability / latency probes.
    pub probe_path: String,
    pub mirrors: Vec<MirrorEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
    /// region matches first (catalog order), then other non-official, official last.
    pub fn default_order(&self, region_tags: &[String]) -> Vec<String> {
        let matches = |m: &MirrorEntry| m.regions.iter().any(|r| region_tags.contains(r));
        let mut out: Vec<String> = Vec::new();
        for m in self.mirrors.iter().filter(|m| !m.official && matches(m)) {
            out.push(m.base_url.clone());
        }
        if let Some(o) = self.official() {
            out.push(o.base_url.clone());
        }
        out.dedup();
        out
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CuratedPreset {
    pub id: String,
    #[serde(default)]
    pub name_i18n: BTreeMap<String, String>,
    #[serde(default)]
    pub description_i18n: BTreeMap<String, String>,
    /// Region profiles this preset is offered for (`*` = everywhere).
    pub regions: Vec<String>,
    #[serde(default)]
    pub enables_gaming_ready: bool,
    #[serde(default)]
    pub curated_ids: Vec<String>,
    #[serde(default)]
    pub flatpak_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CuratedApp {
    pub id: String,
    pub name: String,
    pub category: String,
    pub regions: Vec<String>,
    #[serde(default)]
    pub description_i18n: BTreeMap<String, String>,
    /// How to install this app on each distro family.
    pub installers: BTreeMap<DistroFamily, AppInstaller>,
}

/// One installation method for a curated app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
}

/// Map a region profile + IANA timezone to mirror region tags (most specific first).
///
/// `global` is always included so international mirrors stay candidates everywhere.
pub fn region_tags(profile: RegionProfile, timezone: &str) -> Vec<String> {
    let mut tags: Vec<&str> = Vec::new();
    match profile {
        RegionProfile::Cn => tags.push("cn"),
        RegionProfile::Jp => tags.extend(["jp", "apac"]),
        RegionProfile::Kr => tags.extend(["kr", "apac"]),
        RegionProfile::Global => {}
    }
    let continent = timezone.split('/').next().unwrap_or("");
    let tz_tags: &[&str] = match (continent, timezone) {
        (_, "Asia/Shanghai" | "Asia/Chongqing" | "Asia/Harbin" | "Asia/Urumqi") => &["cn"],
        (_, "Asia/Tokyo") => &["jp", "apac"],
        (_, "Asia/Seoul") => &["kr", "apac"],
        (
            _,
            "America/Sao_Paulo"
            | "America/Buenos_Aires"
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
    tags.push("global");
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        if !out.iter().any(|o| o == t) {
            out.push(t.to_string());
        }
    }
    out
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

    /// Presets offered to a region (for the wizard's "app store" page).
    pub fn presets_for_region(&self, region: RegionProfile) -> Vec<&CuratedPreset> {
        self.curated_presets
            .iter()
            .filter(|p| region_matches(&p.regions, region))
            .collect()
    }

    /// Curated apps offered to a region.
    pub fn apps_for_region(&self, region: RegionProfile) -> Vec<&CuratedApp> {
        self.curated_apps
            .iter()
            .filter(|a| region_matches(&a.regions, region))
            .collect()
    }

    /// Check internal consistency (pool references, preset/app references, flatpak ids).
    pub fn validate(&self) -> Result<(), CatalogLookupError> {
        for d in &self.distros {
            self.pool(d, &d.pools.iso)?;
            self.pool(d, &d.pools.pkg)?;
            self.pool(d, &d.pools.flathub)?;
            if let Some(rf) = &d.pools.rpmfusion {
                self.pool(d, rf)?;
            }
        }
        for p in &self.curated_presets {
            for id in &p.curated_ids {
                self.app(id)?;
            }
            for id in &p.flatpak_ids {
                if !is_valid_flatpak_id(id) {
                    return Err(CatalogLookupError::InvalidFlatpakId(id.clone()));
                }
            }
        }
        for a in &self.curated_apps {
            for inst in a.installers.values() {
                if let AppInstaller::Flatpak { app_id } = inst
                    && !is_valid_flatpak_id(app_id)
                {
                    return Err(CatalogLookupError::InvalidFlatpakId(app_id.clone()));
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn region_matching() {
        let all = vec!["*".to_string()];
        let cn = vec!["cn".to_string()];
        assert!(region_matches(&all, RegionProfile::Global));
        assert!(region_matches(&cn, RegionProfile::Cn));
        assert!(!region_matches(&cn, RegionProfile::Global));
    }
}
