#!/usr/bin/env node
/**
 * Merges `catalog/builtins.v04.json` into `catalog/catalog.v1.json` so the offline Minisign
 * cold-key holder can sign a self-contained catalog whose `generated_at` is newer than
 * `LEGACY_CATALOG_CUTOFF` (`2026-12-12T00:00:00Z`), retiring runtime builtin augmentation cleanly.
 *
 * SAFETY DEFAULT:
 *   Does NOT overwrite the existing signed `catalog/catalog.v1.json` unless `--in-place` is
 *   explicitly passed (preserving `catalog/catalog.v1.json.minisig` validity until re-signed).
 *
 * Usage:
 *   node scripts/merge-builtins-to-catalog.mjs
 *   node scripts/merge-builtins-to-catalog.mjs --out /tmp/catalog.v1.candidate.json
 *   node scripts/merge-builtins-to-catalog.mjs --in-place --generated-at 2026-12-14T12:00:00Z
 */

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");

const args = process.argv.slice(2);
function getFlagValue(name) {
  const idx = args.indexOf(name);
  return idx >= 0 && idx + 1 < args.length ? args[idx + 1] : null;
}

const inPlace = args.includes("--in-place");
const basePath = path.resolve(getFlagValue("--catalog") || path.join(repoRoot, "catalog/catalog.v1.json"));
const builtinsPath = path.resolve(getFlagValue("--builtins") || path.join(repoRoot, "catalog/builtins.v04.json"));
const outPath = path.resolve(
  getFlagValue("--out") ||
    (inPlace ? basePath : path.join(repoRoot, "catalog/catalog.v1.merged.candidate.json")),
);
const generatedAt =
  getFlagValue("--generated-at") || new Date().toISOString().replace(/\.\d{3}Z$/, "Z");

const catalog = JSON.parse(fs.readFileSync(basePath, "utf8"));
const builtins = JSON.parse(fs.readFileSync(builtinsPath, "utf8"));

// 1. Merge mirror pools (non-destructive if already defined).
catalog.mirror_pools = catalog.mirror_pools || {};
for (const [poolId, pool] of Object.entries(builtins.mirror_pools || {})) {
  if (!catalog.mirror_pools[poolId]) {
    catalog.mirror_pools[poolId] = pool;
  }
}

// 2. Append extra pool mirrors (deduplicated by id/base_url).
for (const [poolId, extras] of Object.entries(builtins.extra_pool_mirrors || {})) {
  const pool = catalog.mirror_pools[poolId];
  if (!pool || !Array.isArray(pool.mirrors)) continue;
  for (const m of extras) {
    if (!pool.mirrors.some((existing) => existing.id === m.id || existing.base_url === m.base_url)) {
      pool.mirrors.push(m);
    }
  }
}

// 3. Enrich existing distros & append extra distros.
for (const distro of catalog.distros || []) {
  const enrich = (builtins.distro_enrichments || {})[distro.id];
  if (!enrich) continue;
  if (enrich.scene_badge_i18n) {
    distro.scene_badge_i18n = { ...(distro.scene_badge_i18n || {}), ...enrich.scene_badge_i18n };
  }
  if (enrich.summary_i18n) {
    distro.summary_i18n = { ...(distro.summary_i18n || {}), ...enrich.summary_i18n };
  }
  if (enrich.togo && !distro.togo) {
    distro.togo = enrich.togo;
  }
}
for (const extraDistro of builtins.extra_distros || []) {
  if (!catalog.distros.some((d) => d.id === extraDistro.id)) {
    catalog.distros.push(extraDistro);
  }
}

// 4. Enrich presets.
for (const preset of catalog.curated_presets || []) {
  const enrich = (builtins.preset_enrichments || {})[preset.id];
  if (!enrich) continue;
  if (enrich.name_i18n) {
    preset.name_i18n = { ...(preset.name_i18n || {}), ...enrich.name_i18n };
  }
  if (enrich.description_i18n) {
    preset.description_i18n = { ...(preset.description_i18n || {}), ...enrich.description_i18n };
  }
}

// 5. Enrich existing curated apps & append extra curated apps.
for (const app of catalog.curated_apps || []) {
  const enrich = (builtins.app_enrichments || {})[app.id];
  if (!enrich) continue;
  if (enrich.description_i18n) {
    app.description_i18n = { ...(app.description_i18n || {}), ...enrich.description_i18n };
  }
  if (enrich.immutable_installer && !app.immutable_installer) {
    app.immutable_installer = enrich.immutable_installer;
  }
}
for (const extraApp of builtins.extra_curated_apps || []) {
  if (!catalog.curated_apps.some((a) => a.id === extraApp.id)) {
    catalog.curated_apps.push(extraApp);
  }
}

catalog.generated_at = generatedAt;

fs.mkdirSync(path.dirname(outPath), { recursive: true });
fs.writeFileSync(outPath, `${JSON.stringify(catalog, null, 2)}\n`, "utf8");

console.log(
  `OK merged builtins into ${outPath} (${catalog.distros.length} distros, ${Object.keys(catalog.mirror_pools).length} pools, ${catalog.curated_apps.length} apps, generated_at=${catalog.generated_at})`,
);
console.log("");
console.log("Next steps for offline Minisign cold-key holder:");
console.log(
  `  1. Validate schema: cargo run -p gfl-cli -- verify-catalog --catalog "${outPath}" --allow-unsigned`,
);
console.log(
  `  2. Sign & replace : cp "${outPath}" catalog/catalog.v1.json && cargo run -p gfl-cli --features maintainer-tools -- sign-catalog --catalog catalog/catalog.v1.json --secret-key /path/to/offline.key --verify-trusted-ring`,
);
