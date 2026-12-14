#!/usr/bin/env node
/**
 * Sync a compact, zero-backend Top-500 Flathub static app index (`catalog/flathub-top.json`)
 * for the Web Recipe Studio so users get instant fuzzy search + real `dl.flathub.org` icons
 * without needing a CORS proxy or backend server.
 */

import { writeFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const __dirname = dirname(fileURLToPath(import.meta.url));
const OUT_PATH = resolve(__dirname, "../catalog/flathub-top.json");
const MAX_APPS = 500;
const PER_PAGE = 100;
const MAX_PAGES = 6;

const PRESET_SEED_IDS = [
  "org.mozilla.firefox",
  "org.libreoffice.LibreOffice",
  "org.videolan.VLC",
  "com.bitwarden.desktop",
  "com.qq.QQ",
  "com.wps.Office",
  "com.valvesoftware.Steam",
  "net.lutris.Lutris",
  "com.heroicgameslauncher.hgl",
  "com.discordapp.Discord",
  "com.obsproject.Studio",
  "net.davidotek.pupgui2",
  "com.usebottles.bottles",
  "org.kde.krita",
  "org.blender.Blender",
  "org.gimp.GIMP",
  "com.spotify.Client",
  "org.telegram.desktop",
  "md.obsidian.Obsidian",
  "org.kde.kdenlive",
  "org.inkscape.Inkscape",
  "org.audacityteam.Audacity",
  "org.qbittorrent.qBittorrent",
  "org.mozilla.Thunderbird",
  "com.github.tchx84.Flatseal",
  "io.dbeaver.DBeaverCommunity",
  "com.getpostman.Postman",
  "org.localsend.localsend_app",
];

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
  const byId = new Map();

  for (let page = 1; page <= MAX_PAGES; page++) {
    const url = `https://flathub.org/api/v2/collection/popular?page=${page}&per_page=${PER_PAGE}`;
    const data = await fetchJson(url);
    const hits = Array.isArray(data?.hits) ? data.hits : [];
    for (const hit of hits) {
      const card = normalizeHit(hit);
      if (card && !byId.has(card.app_id)) {
        byId.set(card.app_id, card);
      }
    }
    if (hits.length < PER_PAGE) break;
  }

  // Ensure every built-in preset Flatpak seed has a real Flathub entry & icon if available
  const missingSeeds = PRESET_SEED_IDS.filter((id) => !byId.has(id));
  for (const seedId of missingSeeds) {
    try {
      const app = await fetchJson(
        `https://flathub.org/api/v2/appstream/${encodeURIComponent(seedId)}`,
      );
      const card = normalizeHit({
        app_id: seedId,
        name: app?.name,
        summary: app?.summary,
        icon: app?.icon,
        categories: app?.categories,
        developer_name: app?.developer_name,
        verification_verified: app?.metadata?.["flathub::verification::verified"] === "true",
        is_free_license: app?.is_free_license,
      });
      if (card) {
        byId.set(card.app_id, card);
      }
    } catch (err) {
      console.warn(`[sync-flathub-index] skipping seed ${seedId}: ${err.message}`);
    }
  }

  const seedSet = new Set(PRESET_SEED_IDS);
  const all = Array.from(byId.values()).sort((a, b) => {
    const aSeed = seedSet.has(a.app_id) ? 1 : 0;
    const bSeed = seedSet.has(b.app_id) ? 1 : 0;
    const diffInstalls = (b.installs_last_month ?? 0) - (a.installs_last_month ?? 0);
    if (diffInstalls !== 0) return diffInstalls;
    if (aSeed !== bSeed) return bSeed - aSeed;
    return a.app_id.localeCompare(b.app_id);
  });

  // Keep all preset seeds plus top popular entries up to MAX_APPS
  const selected = [];
  const added = new Set();
  for (const app of all) {
    if (seedSet.has(app.app_id)) {
      selected.push(app);
      added.add(app.app_id);
    }
  }
  for (const app of all) {
    if (selected.length >= MAX_APPS) break;
    if (!added.has(app.app_id)) {
      selected.push(app);
      added.add(app.app_id);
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
