/**
 * Focused browser-mode bridge (`VITE_APP_MODE=web`) for the 3-step Online Recipe Studio.
 *
 * Strictly zero-secret and hardware-free: never mimics USB flashing, never hashes passwords
 * in the browser, and is build-time excluded from Tauri Desktop bundles via Vite alias.
 */

import rawCatalog from "../../../../../catalog/catalog.v1.json" with { type: "json" };
import rawFlathubTop from "../../../../../catalog/flathub-top.json" with { type: "json" };
import { PRESET_FLATPAK_SEEDS } from "../data/presetFlatpakSeeds.ts";
import type {
  AppUpdateInfo,
  BenchmarkUsbRequest,
  BuildRequest,
  BuildResult,
  CatalogResponse,
  DiagnosticBundleResult,
  DiagnosticLogInfo,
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
  ToGoInspectResult,
  UsbSpeedBenchmarkReport,
  UserIntent,
  VentoyInstalledRecipe,
  VentoyTargetCandidate,
  WifiConfig,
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
  const byId = new Map<string, FlathubAppCard>();
  const topApps = Array.isArray(
    (rawFlathubTop as unknown as { apps?: FlathubAppCard[] })?.apps,
  )
    ? ((rawFlathubTop as unknown as { apps: FlathubAppCard[] }).apps)
    : [];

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

  for (const seed of Object.values(PRESET_FLATPAK_SEEDS)) {
    if (!byId.has(seed.app_id)) {
      byId.set(seed.app_id, {
        app_id: seed.app_id,
        name: seed.name,
        summary: seed.summary.en,
        icon_url: null,
        category: seed.flathubCategory,
        developer: seed.developer,
        verified: seed.verified,
        installs_last_month: null,
        is_free_license: null,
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
  const regionTags =
    region === "jp"
      ? ["jp", "apac", "global"]
      : region === "kr"
        ? ["kr", "apac", "global"]
        : region === "cn"
          ? ["cn", "global"]
          : ["global"];
  const results = pool.mirrors
    .map((m, idx) => {
      const matches =
        m.regions.includes(region) ||
        (region === "global" && m.regions.includes("global"));
      return {
        mirror_id: m.id,
        name: m.name,
        base_url: m.base_url,
        official: Boolean(m.official),
        reachable: true,
        http_status: null,
        ttfb_ms: null,
        throughput_kbps: null,
        score: (matches ? 100 : 20) - idx,
        error: null,
      };
    })
    .sort((a, b) => b.score - a.score);
  const ordered = results.map((r) => r.base_url);
  const official = pool.mirrors.find((m) => m.official);
  if (official && !ordered.includes(official.base_url)) {
    ordered.push(official.base_url);
  }
  return {
    pool_id: poolId,
    region_tags: regionTags,
    tested_at: Math.floor(Date.now() / 1000),
    results,
    ordered_fallback_urls: ordered,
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
  async getCatalog(_githubMirror?: string | null): Promise<CatalogResponse> {
    return {
      catalog: BUNDLED_CATALOG,
      source: "bundled",
      warnings: [],
    };
  },

  async getStartupRecipe(): Promise<GflRecipe | null> {
    return null;
  },

  async ackStartupRecipe(): Promise<void> {},

  async getHostDefaults(): Promise<HostInfoResponse> {
    const navLang =
      typeof navigator !== "undefined" ? navigator.language || "en-US" : "en-US";
    const rawTz =
      Intl.DateTimeFormat().resolvedOptions().timeZone || "America/Los_Angeles";
    const tz = isValidTimezone(rawTz) ? rawTz : "UTC";
    const lower = navLang.toLowerCase();
    let region_profile: RegionProfile = "global";
    let posix_locale = "en_US.UTF-8";
    if (lower === "zh-cn" || lower === "zh-hans-cn" || lower === "zh-hans") {
      region_profile = "cn";
      posix_locale = "zh_CN.UTF-8";
    } else if (lower.startsWith("ja")) {
      region_profile = "jp";
      posix_locale = "ja_JP.UTF-8";
    } else if (lower.startsWith("ko")) {
      region_profile = "kr";
      posix_locale = "ko_KR.UTF-8";
    }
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

  async getHostPreflight(): Promise<HostPreflightReport | null> {
    return null;
  },

  async readCurrentWifi(): Promise<WifiConfig | null> {
    return null;
  },

  async readCurrentWifiDetailed(): Promise<WifiImportOutcome> {
    return { status: "no_active_wifi" };
  },

  async listUsbDisks(_includeFixedUsb: boolean): Promise<PhysicalDisk[]> {
    return [];
  },

  async benchmarkUsbForToGo(
    _req: BenchmarkUsbRequest,
  ): Promise<UsbSpeedBenchmarkReport> {
    throw new Error("USB SSD benchmarking requires the GoForLinux Desktop App.");
  },

  async listIsoCache(): Promise<IsoCacheStatus> {
    return { cache_dir: "", total_bytes: 0, entries: [] };
  },

  async deleteCachedIso(_filename: string): Promise<IsoCacheStatus> {
    return { cache_dir: "", total_bytes: 0, entries: [] };
  },

  async inspectOfflineCache(): Promise<OfflineCacheStatus> {
    return {
      cache_dir: "",
      total_bytes: 0,
      direct_packages: [],
      ostree_objects_count: 0,
      ostree_bytes: 0,
    };
  },

  async clearOfflineCache(): Promise<number> {
    return 0;
  },

  async scanVentoyTargets(
    _distroId: string,
    _customDir?: string | null,
  ): Promise<VentoyTargetCandidate[]> {
    return [];
  },

  async listVentoyRecipes(
    _ventoyRoot: string,
  ): Promise<VentoyInstalledRecipe[]> {
    return [];
  },

  async removeVentoyRecipe(
    _ventoyRoot: string,
    _templatePath: string,
  ): Promise<VentoyInstalledRecipe[]> {
    return [];
  },

  async openDiskManagement(): Promise<void> {
    throw new Error("Disk Management requires the Windows Desktop App.");
  },

  async openPowerOptions(): Promise<void> {
    throw new Error("Power Options requires the Windows Desktop App.");
  },

  async openReleasePage(url: string): Promise<void> {
    if (typeof window !== "undefined" && isValidOfficialReleaseUrl(url)) {
      window.open(url.trim(), "_blank", "noopener,noreferrer");
    }
  },

  async getDiagnosticLogInfo(): Promise<DiagnosticLogInfo> {
    return {
      app_version: "web",
      host_os: "browser",
      host_arch: "web",
      log_path: "",
      log_tail: "",
    };
  },

  async exportDiagnosticBundle(
    _destPath: string,
    _frontendContext?: Record<string, unknown> | null,
  ): Promise<DiagnosticBundleResult> {
    throw new Error("Diagnostic bundle export requires the GoForLinux Desktop App.");
  },

  async checkAppUpdate(_proxy?: ProxyConfig): Promise<AppUpdateInfo | null> {
    return null;
  },

  async cancelBuild(): Promise<boolean> {
    return false;
  },

  async restoreUsbDisk(_request: RestoreUsbRequest): Promise<RestoredUsb> {
    throw new Error("Physical USB formatting requires the GoForLinux Desktop App.");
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
      iso: rankRegionMirrors(
        spec.pools.iso,
        BUNDLED_CATALOG.mirror_pools[spec.pools.iso],
        region,
        useMirrors,
      ),
      pkg: rankRegionMirrors(
        spec.pools.pkg,
        BUNDLED_CATALOG.mirror_pools[spec.pools.pkg],
        region,
        useMirrors,
      ),
      flathub: rankRegionMirrors(
        spec.pools.flathub,
        BUNDLED_CATALOG.mirror_pools[spec.pools.flathub],
        region,
        useMirrors,
      ),
      rpmfusion: spec.pools.rpmfusion
        ? rankRegionMirrors(
            spec.pools.rpmfusion,
            BUNDLED_CATALOG.mirror_pools[spec.pools.rpmfusion],
            region,
            useMirrors,
          )
        : null,
    };
  },

  async flathubSearch(
    query: string,
    limit = 24,
    _proxy?: ProxyConfig,
  ): Promise<FlathubAppCard[]> {
    const q = query.trim().toLowerCase();
    if (!q) return WEB_FLATHUB_CATALOG.slice(0, limit);
    const tokens = q.split(/\s+/).filter(Boolean);
    const scored: { card: FlathubAppCard; score: number }[] = [];
    for (const card of WEB_FLATHUB_CATALOG) {
      const nameL = card.name.toLowerCase();
      const idL = card.app_id.toLowerCase();
      const sumL = card.summary.toLowerCase();
      const catL = (card.category ?? "").toLowerCase();
      const devL = (card.developer ?? "").toLowerCase();
      const hay = `${nameL} ${idL} ${sumL} ${catL} ${devL}`;
      if (!tokens.every((tok) => hay.includes(tok))) continue;
      let score = 0;
      if (nameL === q || idL === q) score += 100;
      else if (nameL.startsWith(q)) score += 60;
      else if (nameL.includes(q)) score += 35;
      else if (idL.includes(q)) score += 25;
      else score += 10;
      if (card.verified) score += 5;
      score += Math.min(20, Math.log10(Math.max(10, card.installs_last_month ?? 10)) * 3);
      scored.push({ card, score });
    }
    scored.sort((a, b) => b.score - a.score);
    return scored.slice(0, limit).map((x) => x.card);
  },

  async hashPassword(_plain: string): Promise<string> {
    throw new Error(
      "Password hashing and media flashing are handled locally in the GoForLinux Desktop App or CLI.",
    );
  },

  async validateIntent(_intent: UserIntent): Promise<void> {},

  async previewPayload(intent: UserIntent): Promise<PayloadPreview> {
    const distro =
      BUNDLED_CATALOG.distros.find((d) => d.id === intent.target.distro_id) ??
      BUNDLED_CATALOG.distros[0];
    const resolved = resolveSoftwareForDistro(
      BUNDLED_CATALOG,
      distro,
      intent.software,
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
    const summaryPlan = {
      recipe,
      resolved_packages: resolved,
      note: "Zero-secret Recipe Studio preview. Open in GoForLinux Desktop App or gfl-cli to generate full boot media and gfl-agent provisioning plans.",
    };
    return {
      adapter_id: `${distro.adapter} (recipe-preview)`,
      distro_id: distro.id,
      volume_label: "GFL_RECIPE",
      overlay_paths: [
        "recipe.gfl.json",
        "gfl/payload/gfl-agent (embedded by Desktop App / CLI)",
        "gfl/payload/00-plan-meta.json (generated by Desktop App / CLI)",
      ],
      grub_cfg_preview: [
        `# GoForLinux Recipe Studio — ${distro.name}`,
        "# Download the GoForLinux Desktop App or CLI to materialize signed boot media.",
        `# Share hash: ${encodeRecipeShareHash(recipe)}`,
      ].join("\n"),
      primary_manifest_path: "recipe.gfl.json",
      primary_manifest_preview: `${JSON.stringify(summaryPlan, null, 2)}\n`,
    };
  },

  async exportRecipe(
    intent: UserIntent,
    name?: string | null,
    description?: string | null,
  ): Promise<RecipeExportResponse> {
    const rawPayload: Record<string, unknown> = {
      ...intent,
      ...(name ? { name } : {}),
      ...(description ? { description } : {}),
    };
    const recipe = validateRecipe(rawPayload, BUNDLED_CATALOG);
    return {
      recipe,
      json: serializeRecipeJson(recipe),
      share_code: encodeRecipeShareHash(recipe),
    };
  },

  async importRecipe(input: string): Promise<GflRecipe> {
    return importRecipeTextOrShare(input, BUNDLED_CATALOG);
  },

  async inspectLocalIso(
    _path: string,
    _distroId: string,
    _verifyChecksum = false,
    _proxy?: ProxyConfig,
    _githubMirror?: string | null,
  ): Promise<IsoInspectResult> {
    throw new Error("Local ISO inspection requires the GoForLinux Desktop App.");
  },

  async inspectLocalToGoImage(
    _path: string,
    _distroId: string,
    _verifyChecksum = false,
    _proxy?: ProxyConfig,
    _githubMirror?: string | null,
  ): Promise<ToGoInspectResult> {
    throw new Error(
      "Local Linux To Go image inspection requires the GoForLinux Desktop App.",
    );
  },

  async executeBuild(
    _request: BuildRequest,
    _onEvent: (ev: PipelineEvent) => void,
  ): Promise<BuildResult> {
    throw new Error(
      "Media flashing requires the GoForLinux Desktop App or gfl-cli.",
    );
  },

  async pickIsoFile(): Promise<string | null> {
    return null;
  },

  async pickToGoImageFile(): Promise<string | null> {
    return null;
  },

  async pickSavePath(_defaultName: string, _ext: string): Promise<string | null> {
    return null;
  },

  async pickDirectory(): Promise<string | null> {
    return null;
  },
};
