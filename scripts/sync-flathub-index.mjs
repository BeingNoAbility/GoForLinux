#!/usr/bin/env node
/**
 * Sync a compact, zero-backend Top-500 Flathub static app index (`catalog/flathub-top.json`)
 * for the Web Recipe Studio so users get instant fuzzy search + real `dl.flathub.org` icons
 * without needing a CORS proxy or backend server.
 */

import { readFileSync, writeFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");
const CATALOG_PATH = resolve(REPO_ROOT, "catalog/catalog.v1.json");
const PRESET_SEEDS_TS_PATH = resolve(REPO_ROOT, "apps/desktop/web/src/data/presetFlatpakSeeds.ts");
const OUT_PATH = resolve(REPO_ROOT, "catalog/flathub-top.json");
const MAX_APPS = 500;
const PER_PAGE = 100;
const MAX_PAGES = 6;

function collectDynamicSeedIds() {
  const seenLower = new Map();
  const addId = (raw) => {
    if (typeof raw !== "string") return;
    const id = raw.trim();
    if (!id.includes(".")) return;
    const key = id.toLowerCase();
    if (!seenLower.has(key)) {
      seenLower.set(key, id);
    }
  };

  // 1. Canonical Flathub app IDs from `catalog/catalog.v1.json` (presets + curated installers + immutable_installer).
  const catalog = JSON.parse(readFileSync(CATALOG_PATH, "utf8"));
  for (const preset of catalog.presets ?? []) {
    for (const id of preset.flatpak_ids ?? []) addId(id);
  }
  for (const app of catalog.curated_apps ?? []) {
    if (app.immutable_installer?.app_id) addId(app.immutable_installer.app_id);
    for (const inst of Object.values(app.installers ?? {})) {
      if (inst?.app_id) addId(inst.app_id);
    }
  }

  // 2. UI frame-0 curated seeds from `apps/desktop/web/src/data/presetFlatpakSeeds.ts`.
  const tsSrc = readFileSync(PRESET_SEEDS_TS_PATH, "utf8");
  for (const match of tsSrc.matchAll(/app_id:\s*"([^"]+)"/g)) {
    addId(match[1]);
  }

  // 3. Explicit baseline essentials (canonical lowercase `org.mozilla.thunderbird`).
  for (const fallback of [
    "org.mozilla.firefox",
    "org.mozilla.thunderbird",
    "org.libreoffice.LibreOffice",
    "org.videolan.VLC",
    "com.bitwarden.desktop",
    "com.github.tchx84.Flatseal",
    "org.localsend.localsend_app",
  ]) {
    addId(fallback);
  }
  return Array.from(seenLower.values());
}

const PRESET_SEED_IDS = collectDynamicSeedIds();

function sanitizeIconUrl(raw) {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed.startsWith("https://")) return null;
  return trimmed;
}

function normalizeCategory(raw) {
  if (Array.isArray(raw)) {
    const first = raw.find((x) => typeof x === "string" && x.trim().length > 0);
    return first ? first.trim() : null;
  }
  if (typeof raw === "string" && raw.trim().length > 0) {
    return raw.trim();
  }
  return null;
}

function normalizeHit(hit) {
  if (!hit || typeof hit.app_id !== "string" || !hit.app_id.includes(".")) {
    return null;
  }
  if (Array.isArray(hit.arches) && hit.arches.length > 0 && !hit.arches.includes("x86_64")) {
    return null;
  }
  const name = typeof hit.name === "string" && hit.name.trim() ? hit.name.trim() : hit.app_id;
  const summary =
    typeof hit.summary === "string" ? hit.summary.trim().slice(0, 140) : "";
  return {
    app_id: hit.app_id.trim(),
    name,
    summary,
    icon_url: sanitizeIconUrl(hit.icon),
    category: normalizeCategory(hit.main_categories ?? hit.categories),
    developer:
      typeof hit.developer_name === "string" && hit.developer_name.trim()
        ? hit.developer_name.trim()
        : null,
    verified: Boolean(hit.verification_verified),
    installs_last_month:
      typeof hit.installs_last_month === "number" ? hit.installs_last_month : null,
    is_free_license:
      typeof hit.is_free_license === "boolean" ? hit.is_free_license : null,
  };
}

async function fetchJson(url) {
  const res = await fetch(url, {
    headers: {
      Accept: "application/json",
      "User-Agent": "GoForLinux-CatalogSync/0.5 (+https://github.com/BeingNoAbility/GoForLinux)",
    },
    signal: AbortSignal.timeout(20_000),
  });
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} for ${url}`);
  }
  return res.json();
}

async function main() {
  // Key by lowercase app_id so case-mismatched duplicates (e.g. Thunderbird vs thunderbird)
  // can never sneak into `catalog/flathub-top.json`.
  const byId = new Map();

  for (let page = 1; page <= MAX_PAGES; page++) {
    const url = `https://flathub.org/api/v2/collection/popular?page=${page}&per_page=${PER_PAGE}`;
    const data = await fetchJson(url);
    const hits = Array.isArray(data?.hits) ? data.hits : [];
    for (const hit of hits) {
      const card = normalizeHit(hit);
      if (card && !byId.has(card.app_id.toLowerCase())) {
        byId.set(card.app_id.toLowerCase(), card);
      }
    }
    if (hits.length < PER_PAGE) break;
  }

  // Ensure every built-in preset Flatpak seed has a real Flathub entry & icon if available
  const missingSeeds = PRESET_SEED_IDS.filter((id) => !byId.has(id.toLowerCase()));
  for (const seedId of missingSeeds) {
    try {
      const app = await fetchJson(
        `https://flathub.org/api/v2/appstream/${encodeURIComponent(seedId)}`,
      );
      const canonicalId =
        typeof app?.id === "string" && app.id.trim().includes(".") ? app.id.trim() : seedId;
      const card = normalizeHit({
        app_id: canonicalId,
        name: app?.name,
        summary: app?.summary,
        icon: app?.icon,
        categories: app?.categories,
        developer_name: app?.developer_name,
        verification_verified: app?.metadata?.["flathub::verification::verified"] === "true",
        is_free_license: app?.is_free_license,
      });
      if (card && !byId.has(card.app_id.toLowerCase())) {
        byId.set(card.app_id.toLowerCase(), card);
      }
    } catch (err) {
      console.warn(`[sync-flathub-index] skipping seed ${seedId}: ${err.message}`);
    }
  }

  const seedSet = new Set(PRESET_SEED_IDS.map((id) => id.toLowerCase()));
  const all = Array.from(byId.values()).sort((a, b) => {
    const aSeed = seedSet.has(a.app_id.toLowerCase()) ? 1 : 0;
    const bSeed = seedSet.has(b.app_id.toLowerCase()) ? 1 : 0;
    const diffInstalls = (b.installs_last_month ?? 0) - (a.installs_last_month ?? 0);
    if (diffInstalls !== 0) return diffInstalls;
    if (aSeed !== bSeed) return bSeed - aSeed;
    return a.app_id.localeCompare(b.app_id);
  });

  // Keep all preset seeds plus top popular entries up to MAX_APPS
  const selected = [];
  const added = new Set();
  for (const app of all) {
    if (seedSet.has(app.app_id.toLowerCase())) {
      selected.push(app);
      added.add(app.app_id.toLowerCase());
    }
  }
  for (const app of all) {
    if (selected.length >= MAX_APPS) break;
    if (!added.has(app.app_id.toLowerCase())) {
      selected.push(app);
      added.add(app.app_id.toLowerCase());
    }
  }
  selected.sort(
    (a, b) =>
      (b.installs_last_month ?? 0) - (a.installs_last_month ?? 0) ||
      a.app_id.localeCompare(b.app_id),
  );

  const payload = {
    schema_version: 1,
    generated_at: new Date().toISOString().slice(0, 10),
    source: "https://flathub.org/api/v2/collection/popular",
    count: selected.length,
    apps: selected,
  };

  const json = `${JSON.stringify(payload)}\n`;
  writeFileSync(OUT_PATH, json, "utf8");
  const gzBytes = gzipSync(Buffer.from(json, "utf8")).length;
  console.log(
    `[sync-flathub-index] wrote ${selected.length} apps to ${OUT_PATH} (${(Buffer.byteLength(json) / 1024).toFixed(1)} KiB raw, ${(gzBytes / 1024).toFixed(1)} KiB gzip)`,
  );
}

main().catch((err) => {
  console.error(`[sync-flathub-index] failed: ${err.message}`);
  process.exit(1);
});
