/**
 * Pure non-mutating v0.4 catalog overlay driven directly by the single-source-of-truth
 * `catalog/builtins.v04.json` shared 1:1 with `crates/gfl-catalog/src/builtins.rs`.
 *
 * Matches Rust `gfl_catalog::builtins`:
 * - When `raw.generated_at` is strictly newer than the bundled cold-signed catalog timestamp
 *   (`2026-12-11T08:00:00Z`), the signed remote catalog holds full add/remove authority and
 *   this legacy overlay is skipped.
 * - Otherwise, merges missing mirror pools, distros, i18n copy, To-Go metadata, and
 *   `immutable_installer` definitions for Bazzite / Fedora Atomic.
 */

import rawBuiltinsOverlay from "../../../../../catalog/builtins.v04.json" with { type: "json" };
import type {
  CuratedApp,
  CuratedInstaller,
  DistroSpec,
  MirrorEntry,
  MirrorPool,
  RemoteCatalog,
  ToGoImageSpec,
} from "../types/gfl.ts";

export const BUNDLED_CATALOG_GENERATED_AT = "2026-12-11T08:00:00Z";

interface DistroEnrichment {
  scene_badge_i18n?: Record<string, string>;
  summary_i18n?: Record<string, string>;
  togo?: ToGoImageSpec | null;
}

interface PresetEnrichment {
  name_i18n?: Record<string, string>;
  description_i18n?: Record<string, string>;
}

interface AppEnrichment {
  description_i18n?: Record<string, string>;
  immutable_installer?: CuratedInstaller | null;
}

interface BuiltinsOverlaySpec {
  schema_version: number;
  mirror_pools: Record<string, MirrorPool>;
  extra_pool_mirrors: Record<string, MirrorEntry[]>;
  extra_distros: DistroSpec[];
  distro_enrichments: Record<string, DistroEnrichment>;
  preset_enrichments: Record<string, PresetEnrichment>;
  app_enrichments: Record<string, AppEnrichment>;
  extra_curated_apps: CuratedApp[];
}

const OVERLAY = rawBuiltinsOverlay as unknown as BuiltinsOverlaySpec;

function withMissingI18n(
  map: Record<string, string>,
  extra?: Record<string, string>,
): Record<string, string> {
  if (!extra) return { ...map };
  const out = { ...map };
  for (const [k, v] of Object.entries(extra)) {
    if (!out[k]) out[k] = v;
  }
  return out;
}

function isNewerSignedCatalog(generatedAt: string | undefined): boolean {
  if (!generatedAt) return false;
  const parsed = Date.parse(generatedAt);
  const baseline = Date.parse(BUNDLED_CATALOG_GENERATED_AT);
  return Number.isFinite(parsed) && Number.isFinite(baseline) && parsed > baseline;
}

export function enrichBundledCatalog(raw: RemoteCatalog): RemoteCatalog {
  if (isNewerSignedCatalog(raw.generated_at)) {
    return raw;
  }

  const mirror_pools: Record<string, MirrorPool> = {
    ...raw.mirror_pools,
  };
  for (const [poolId, pool] of Object.entries(OVERLAY.mirror_pools)) {
    if (!mirror_pools[poolId]) {
      mirror_pools[poolId] = structuredClone(pool);
    }
  }
  for (const [poolId, extraMirrors] of Object.entries(
    OVERLAY.extra_pool_mirrors,
  )) {
    const existingPool = mirror_pools[poolId];
    if (!existingPool) continue;
    const mergedMirrors = [...existingPool.mirrors];
    for (const m of extraMirrors) {
      if (!mergedMirrors.some((em) => em.id === m.id)) {
        mergedMirrors.push(structuredClone(m));
      }
    }
    mirror_pools[poolId] = {
      ...existingPool,
      mirrors: mergedMirrors,
    };
  }

  const distros: DistroSpec[] = raw.distros.map((d) => {
    const patch = OVERLAY.distro_enrichments[d.id];
    if (!patch) return d;
    return {
      ...d,
      scene_badge_i18n: withMissingI18n(
        d.scene_badge_i18n,
        patch.scene_badge_i18n,
      ),
      summary_i18n: withMissingI18n(d.summary_i18n, patch.summary_i18n),
      togo: d.togo ?? (patch.togo ? structuredClone(patch.togo) : null),
    };
  });

  for (const extraDistro of OVERLAY.extra_distros) {
    if (!distros.some((d) => d.id === extraDistro.id)) {
      distros.push(structuredClone(extraDistro));
    }
  }

  const curated_presets = raw.curated_presets.map((p) => {
    const patch = OVERLAY.preset_enrichments[p.id];
    if (!patch) return p;
    return {
      ...p,
      name_i18n: withMissingI18n(p.name_i18n, patch.name_i18n),
      description_i18n: withMissingI18n(
        p.description_i18n,
        patch.description_i18n,
      ),
    };
  });

  const curated_apps: CuratedApp[] = raw.curated_apps.map((a) => {
    const patch = OVERLAY.app_enrichments[a.id];
    if (!patch) return a;
    return {
      ...a,
      description_i18n: withMissingI18n(
        a.description_i18n,
        patch.description_i18n,
      ),
      immutable_installer:
        a.immutable_installer ??
        (patch.immutable_installer
          ? structuredClone(patch.immutable_installer)
          : undefined),
    };
  });

  for (const extraApp of OVERLAY.extra_curated_apps) {
    if (!curated_apps.some((a) => a.id === extraApp.id)) {
      curated_apps.push(structuredClone(extraApp));
    }
  }

  return {
    ...raw,
    mirror_pools,
    distros,
    curated_presets,
    curated_apps,
  };
}
