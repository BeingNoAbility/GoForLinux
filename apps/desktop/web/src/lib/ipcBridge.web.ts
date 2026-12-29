/**
 * Focused browser-mode bridge (`VITE_APP_MODE=web`) for the 3-step Online Recipe Studio.
 * Zero secrets, zero hardware calls, build-time excluded from Tauri Desktop bundles via Vite alias.
 */

import rawCatalog from "../../../../../catalog/catalog.v1.json" with { type: "json" };
import rawFlathubTop from "../../../../../catalog/flathub-top.json" with { type: "json" };
import type {
  AppUpdateInfo,
  BuildRequest,
  BuildResult,
  CatalogResponse,
  DiagnosticBundleResult,
  DiagnosticLogInfo,
  FastStartupResult,
  FlathubAppCard,
  GflRecipe,
  HostInfoResponse,
  HostPreflightReport,
  IsoCacheStatus,
  IsoInspectResult,
  MirrorPool,
  MirrorSpeedReport,
  OfflineCacheStatus,
  PayloadPreview,
  PhysicalDisk,
  PipelineEvent,
  ProxyConfig,
  RecipeExportResponse,
  RegionProfile,
  RemoteCatalog,
  RestoreUsbRequest,
  RestoredUsb,
  SpeedtestBundle,
  UefiBootOrderReport,
  UsbVerifyReport,
  UserIntent,
  VerifyUsbRequest,
  WifiImportOutcome,
} from "../types/gfl.ts";
import {
  encodeRecipeShareHash,
  importRecipeTextOrShare,
  serializeRecipeJson,
  validateRecipe,
} from "./recipe.ts";
import { resolveSoftwareForDistro } from "./softwareModel.ts";
import { isValidOfficialReleaseUrl, isValidTimezone } from "./validation.ts";

export const APP_MODE: "desktop" | "web" = "web";

const BUNDLED_CATALOG = rawCatalog as unknown as RemoteCatalog;

const WEB_FLATHUB_CATALOG: FlathubAppCard[] = (() => {
  const topApps = Array.isArray(
    (rawFlathubTop as unknown as { apps?: FlathubAppCard[] })?.apps,
  )
    ? (rawFlathubTop as unknown as { apps: FlathubAppCard[] }).apps
    : [];
  const byId = new Map<string, FlathubAppCard>();
  for (const app of topApps) {
    if (app && typeof app.app_id === "string" && !byId.has(app.app_id)) {
      byId.set(app.app_id, {
        app_id: app.app_id,
        name: app.name,
        summary: app.summary ?? "",
        icon_url: app.icon_url ?? null,
        category: app.category ?? null,
        developer: app.developer ?? null,
        verified: Boolean(app.verified),
        installs_last_month: app.installs_last_month ?? null,
        is_free_license: app.is_free_license ?? null,
      });
    }
  }
  return Array.from(byId.values());
})();

function rankRegionMirrors(
  poolId: string,
  pool: MirrorPool,
  region: RegionProfile,
  useMirrors = true,
): MirrorSpeedReport {
  if (!useMirrors) {
    const official = pool.mirrors.find((m) => m.official) ?? pool.mirrors[0];
    return {
      pool_id: poolId,
      region_tags: ["official"],
      tested_at: Math.floor(Date.now() / 1000),
      results: official
        ? [
            {
              mirror_id: official.id,
              name: official.name,
              base_url: official.base_url,
              official: true,
              reachable: true,
              http_status: null,
              ttfb_ms: null,
              throughput_kbps: null,
              score: 100,
              error: null,
            },
          ]
        : [],
      ordered_fallback_urls: official ? [official.base_url] : [],
    };
  }
  const results = pool.mirrors
    .map((m, idx) => ({
      mirror_id: m.id,
      name: m.name,
      base_url: m.base_url,
      official: Boolean(m.official),
      reachable: true,
      http_status: null,
      ttfb_ms: null,
      throughput_kbps: null,
      score: (m.regions.includes(region) ? 100 : 20) - idx,
      error: null,
    }))
    .sort((a, b) => b.score - a.score);
  return {
    pool_id: poolId,
    region_tags: [region],
    tested_at: Math.floor(Date.now() / 1000),
    results,
    ordered_fallback_urls: results.map((r) => r.base_url),
  };
}

export function isTauriRuntime(): boolean {
  return false;
}

export async function subscribeDeepLinkRecipe(
  _handler: (recipe: GflRecipe) => void,
): Promise<() => void> {
  return () => {};
}

export const gflApi = {
  async getCatalog(): Promise<CatalogResponse> {
    return { catalog: BUNDLED_CATALOG, source: "bundled", warnings: [] };
  },
  async getStartupRecipe(): Promise<GflRecipe | null> {
    return null;
  },
  async ackStartupRecipe(): Promise<void> {},
  async getHostDefaults(): Promise<HostInfoResponse> {
    const navLang =
      typeof navigator !== "undefined" ? navigator.language || "en-US" : "en-US";
    const rawTz = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
    const tz = isValidTimezone(rawTz) ? rawTz : "UTC";
    const lower = navLang.toLowerCase();
    const posix_locale = lower.startsWith("zh")
      ? "zh_CN.UTF-8"
      : lower.startsWith("ja")
        ? "ja_JP.UTF-8"
        : lower.startsWith("ko")
          ? "ko_KR.UTF-8"
          : "en_US.UTF-8";
    const region_profile: RegionProfile = lower.startsWith("zh")
      ? "cn"
      : lower.startsWith("ja")
        ? "jp"
        : lower.startsWith("ko")
          ? "kr"
          : "global";
    return {
      os_locale: navLang,
      posix_locale,
      timezone: tz,
      keyboard_layout: "us",
      keyboard_variant: null,
      region_profile,
      host_os: "web-recipe-studio",
      supports_usb_flashing: false,
      supports_wifi_import: false,
    };
  },
  async getHostPreflight(_vaultBytes?: number): Promise<HostPreflightReport | null> {
    return null;
  },
  async readCurrentWifiDetailed(): Promise<WifiImportOutcome> {
    return { status: "no_active_wifi" };
  },
  async listUsbDisks(_includeFixedUsb: boolean): Promise<PhysicalDisk[]> {
    return [];
  },
  async listIsoCache(): Promise<IsoCacheStatus> {
    return { cache_dir: "", total_bytes: 0, entries: [] };
  },
  async deleteCachedIso(_filename: string): Promise<IsoCacheStatus> {
    return { cache_dir: "", total_bytes: 0, entries: [] };
  },
  async inspectOfflineCache(): Promise<OfflineCacheStatus> {
    return { cache_dir: "", total_bytes: 0, ostree_objects_count: 0, ostree_bytes: 0 };
  },
  async clearOfflineCache(): Promise<number> {
    return 0;
  },
  async openDiskManagement(): Promise<void> {},
  async openPowerOptions(): Promise<void> {},
  async setFastStartup(_enabled: boolean): Promise<FastStartupResult> {
    throw new Error("Requires GoForLinux Desktop App.");
  },
  async fixUefiBootOrder(_preferUbuntu: boolean): Promise<UefiBootOrderReport> {
    throw new Error("Requires GoForLinux Desktop App.");
  },
  async openReleasePage(url: string): Promise<void> {
    if (typeof window !== "undefined" && isValidOfficialReleaseUrl(url)) {
      window.open(url.trim(), "_blank", "noopener,noreferrer");
    }
  },
  async getDiagnosticLogInfo(): Promise<DiagnosticLogInfo> {
    return { app_version: "web", host_os: "browser", host_arch: "web", log_path: "", log_tail: "" };
  },
  async exportDiagnosticBundle(
    _destPath: string,
    _frontendContext?: UserIntent | Record<string, unknown> | null,
  ): Promise<DiagnosticBundleResult> {
    throw new Error("Requires GoForLinux Desktop App.");
  },
  async checkAppUpdate(): Promise<AppUpdateInfo | null> {
    return null;
  },
  async cancelBuild(): Promise<boolean> {
    return false;
  },
  async restoreUsbDisk(_req: RestoreUsbRequest): Promise<RestoredUsb> {
    throw new Error("Requires GoForLinux Desktop App.");
  },
  async verifyUsbDisk(_req: VerifyUsbRequest): Promise<UsbVerifyReport> {
    throw new Error("Requires GoForLinux Desktop App.");
  },
  async runSpeedtest(
    distroId: string,
    region: RegionProfile,
    _timezone: string,
    _proxy: ProxyConfig,
    useMirrors = true,
  ): Promise<SpeedtestBundle> {
    const spec =
      BUNDLED_CATALOG.distros.find((d) => d.id === distroId) ??
      BUNDLED_CATALOG.distros[0];
    return {
      distro_id: spec.id,
      iso: rankRegionMirrors(spec.pools.iso, BUNDLED_CATALOG.mirror_pools[spec.pools.iso], region, useMirrors),
      pkg: rankRegionMirrors(spec.pools.pkg, BUNDLED_CATALOG.mirror_pools[spec.pools.pkg], region, useMirrors),
      flathub: rankRegionMirrors(spec.pools.flathub, BUNDLED_CATALOG.mirror_pools[spec.pools.flathub], region, useMirrors),
    };
  },
  async flathubSearch(query: string, limit = 20): Promise<FlathubAppCard[]> {
    const q = query.trim().toLowerCase();
    if (!q) return WEB_FLATHUB_CATALOG.slice(0, limit);
    const tokens = q.split(/\s+/).filter(Boolean);
    const scored: { card: FlathubAppCard; score: number }[] = [];
    for (const card of WEB_FLATHUB_CATALOG) {
      const hay = `${card.name} ${card.app_id} ${card.summary} ${card.category ?? ""}`.toLowerCase();
      if (!tokens.every((tok) => hay.includes(tok))) continue;
      let score = card.name.toLowerCase().startsWith(q) ? 60 : 20;
      if (card.verified) score += 10;
      scored.push({ card, score });
    }
    scored.sort((a, b) => b.score - a.score);
    return scored.slice(0, limit).map((x) => x.card);
  },
  async hashPassword(): Promise<string> {
    throw new Error("Password hashing requires GoForLinux Desktop App.");
  },
  async validateIntent(): Promise<void> {},
  async previewPayload(intent: UserIntent): Promise<PayloadPreview> {
    const distro =
      BUNDLED_CATALOG.distros.find((d) => d.id === intent.target.distro_id) ??
      BUNDLED_CATALOG.distros[0];
    const resolved = resolveSoftwareForDistro(
      BUNDLED_CATALOG,
      distro,
      intent.software,
      intent.experience.zero_snap_experience,
      intent.experience.default_browser ?? "auto",
      Boolean(intent.experience.gaming_ready),
    );
    const recipe = validateRecipe(
      {
        schema_version: 1,
        distro_id: distro.id,
        include_live_entry: intent.target.include_live_entry,
        region_profile: intent.localization.region_profile,
        experience: intent.experience,
        software: intent.software,
      },
      BUNDLED_CATALOG,
    );
    const shareHash = encodeRecipeShareHash(recipe);
    const modeLabel =
      intent.output.mode === "linux_to_go"
        ? "Linux To Go (GPT-4 Portable SSD)"
        : "Ubuntu 26.04 LTS Installer (GPT-3 USB)";
    return {
      adapter_id: `${distro.adapter} (recipe-preview)`,
      distro_id: distro.id,
      volume_label: "CIDATA",
      overlay_paths: ["user-data", "meta-data", "gfl/payload/00-plan-meta.json", "gfl/payload/gfl-agent"],
      grub_cfg_preview: [
        `# GoForLinux Recipe Studio — ${distro.name}`,
        `# Target Mode: ${modeLabel}`,
        `# Region Profile: ${recipe.region_profile}`,
        `# Live Entry: ${recipe.include_live_entry ? "enabled" : "disabled"}`,
        "#",
        "# Share Hash (#r=...):",
        shareHash,
      ].join("\n"),
      primary_manifest_path: "recipe.gfl.json",
      primary_manifest_preview: `${JSON.stringify({ recipe, resolved }, null, 2)}\n`,
    };
  },
  async exportRecipe(
    intent: UserIntent,
    name?: string | null,
    description?: string | null,
  ): Promise<RecipeExportResponse> {
    const recipe = validateRecipe(
      {
        schema_version: 1,
        ...(name ? { name } : {}),
        ...(description ? { description } : {}),
        distro_id: intent.target.distro_id,
        include_live_entry: intent.target.include_live_entry,
        region_profile: intent.localization.region_profile,
        experience: intent.experience,
        software: intent.software,
      },
      BUNDLED_CATALOG,
    );
    return {
      recipe,
      json: serializeRecipeJson(recipe),
      share_code: encodeRecipeShareHash(recipe),
    };
  },
  async saveRecipeFile(): Promise<number> {
    throw new Error("Saving local recipe files directly requires GoForLinux Desktop App.");
  },
  async importRecipe(input: string): Promise<GflRecipe> {
    return importRecipeTextOrShare(input, BUNDLED_CATALOG);
  },
  async inspectLocalIso(): Promise<IsoInspectResult> {
    throw new Error("Local ISO inspection requires GoForLinux Desktop App.");
  },
  async executeBuild(_req: BuildRequest, _onEvent: (ev: PipelineEvent) => void): Promise<BuildResult> {
    throw new Error("Media flashing requires GoForLinux Desktop App.");
  },
  async pickIsoFile(): Promise<string | null> {
    return null;
  },
  async pickDiskImageFile(): Promise<string | null> {
    return null;
  },
  async pickSavePath(): Promise<string | null> {
    return null;
  },
};
