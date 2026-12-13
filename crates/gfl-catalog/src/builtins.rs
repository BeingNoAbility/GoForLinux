//! Built-in v0.3 & v0.4 catalog enrichments loaded from the single-source-of-truth
//! `catalog/builtins.v04.json` overlay and applied idempotently after cryptographic
//! verification of `catalog/catalog.v1.json` + `catalog/catalog.v1.json.minisig`.
//!
//! Sharing `catalog/builtins.v04.json` 1:1 between Rust (`gfl-catalog`) and the Web Recipe
//! Workshop (`catalogOverlay.ts`) eliminates dual-stack drift while preserving byte-for-byte
//! Minisign validity of cold-key-signed `catalog.v1.json` against [`crate::TRUSTED_CATALOG_PUBKEYS`].
//! Whenever a hot-updated signed `catalog.v1.json` defines any pool, distro, `togo` spec, or
//! localized string directly, the signed `catalog.v1.json` takes strict precedence.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use gfl_schema::{
    CuratedApp, DistroSpec, ImmutableAppInstaller, MirrorEntry, MirrorPool, RemoteCatalog,
    SCHEMA_VERSION, ToGoImageSpec,
};
use serde::Deserialize;

/// Raw JSON text of the single-source-of-truth v0.4 catalog overlay.
pub const BUILTINS_V04_JSON: &str = include_str!("../../../catalog/builtins.v04.json");

/// Legacy baseline timestamp (`catalog/catalog.v1.json`).
///
/// Only the bundled catalog and legacy signed catalogs with `generated_at <= LEGACY_CATALOG_CUTOFF`
/// are augmented with [`BUILTINS_V04_JSON`]. Newer signed remote catalogs (`generated_at >` cutoff)
/// are authoritative and may freely add, modify, or revoke distros, mirrors, and curated apps.
pub const LEGACY_CATALOG_CUTOFF: &str = "2026-12-11T08:00:00Z";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DistroEnrichment {
    #[serde(default)]
    scene_badge_i18n: BTreeMap<String, String>,
    #[serde(default)]
    summary_i18n: BTreeMap<String, String>,
    #[serde(default)]
    togo: Option<ToGoImageSpec>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct PresetEnrichment {
    #[serde(default)]
    name_i18n: BTreeMap<String, String>,
    #[serde(default)]
    description_i18n: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct AppEnrichment {
    #[serde(default)]
    description_i18n: BTreeMap<String, String>,
    #[serde(default)]
    immutable_installer: Option<ImmutableAppInstaller>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct BuiltinsOverlaySpec {
    schema_version: u32,
    #[serde(default)]
    mirror_pools: BTreeMap<String, MirrorPool>,
    #[serde(default)]
    extra_pool_mirrors: BTreeMap<String, Vec<MirrorEntry>>,
    #[serde(default)]
    extra_distros: Vec<DistroSpec>,
    #[serde(default)]
    distro_enrichments: BTreeMap<String, DistroEnrichment>,
    #[serde(default)]
    preset_enrichments: BTreeMap<String, PresetEnrichment>,
    #[serde(default)]
    app_enrichments: BTreeMap<String, AppEnrichment>,
    #[serde(default)]
    extra_curated_apps: Vec<CuratedApp>,
}

static OVERLAY: LazyLock<BuiltinsOverlaySpec> = LazyLock::new(|| {
    let spec: BuiltinsOverlaySpec = serde_json::from_str(BUILTINS_V04_JSON)
        .expect("catalog/builtins.v04.json must be valid BuiltinsOverlaySpec JSON");
    assert_eq!(
        spec.schema_version, SCHEMA_VERSION,
        "catalog/builtins.v04.json schema_version mismatch"
    );
    spec
});

fn fill_missing_i18n(target: &mut BTreeMap<String, String>, extra: &BTreeMap<String, String>) {
    for (k, v) in extra {
        if !target.contains_key(k) {
            target.insert(k.clone(), v.clone());
        }
    }
}

/// Idempotently enrich a parsed [`RemoteCatalog`] with built-in v0.3 + v0.4 entries.
pub fn augment_v03_builtins(cat: &mut RemoteCatalog) {
    augment_v04_builtins(cat);
}

/// Idempotently enrich a parsed [`RemoteCatalog`] from `catalog/builtins.v04.json`.
///
/// Precedence contract: any entry or localized string already defined in the verified
/// `catalog.v1.json` is preserved untouched.
pub fn augment_v04_builtins(cat: &mut RemoteCatalog) {
    let spec = &*OVERLAY;

    for (pool_id, pool) in &spec.mirror_pools {
        cat.mirror_pools
            .entry(pool_id.clone())
            .or_insert_with(|| pool.clone());
    }

    for (pool_id, extra_mirrors) in &spec.extra_pool_mirrors {
        if let Some(pool) = cat.mirror_pools.get_mut(pool_id) {
            for m in extra_mirrors {
                if !pool.mirrors.iter().any(|existing| existing.id == m.id) {
                    pool.mirrors.push(m.clone());
                }
            }
        }
    }

    for d in &mut cat.distros {
        if let Some(patch) = spec.distro_enrichments.get(&d.id) {
            fill_missing_i18n(&mut d.scene_badge_i18n, &patch.scene_badge_i18n);
            fill_missing_i18n(&mut d.summary_i18n, &patch.summary_i18n);
            if d.togo.is_none() {
                d.togo = patch.togo.clone();
            }
        }
    }

    for extra_distro in &spec.extra_distros {
        if !cat.distros.iter().any(|d| d.id == extra_distro.id) {
            cat.distros.push(extra_distro.clone());
        }
    }

    for p in &mut cat.curated_presets {
        if let Some(patch) = spec.preset_enrichments.get(&p.id) {
            fill_missing_i18n(&mut p.name_i18n, &patch.name_i18n);
            fill_missing_i18n(&mut p.description_i18n, &patch.description_i18n);
        }
    }

    for a in &mut cat.curated_apps {
        if let Some(patch) = spec.app_enrichments.get(&a.id) {
            fill_missing_i18n(&mut a.description_i18n, &patch.description_i18n);
            if a.immutable_installer.is_none() {
                a.immutable_installer = patch.immutable_installer.clone();
            }
        }
    }

    for extra_app in &spec.extra_curated_apps {
        if !cat.curated_apps.iter().any(|a| a.id == extra_app.id) {
            cat.curated_apps.push(extra_app.clone());
        }
    }
}
