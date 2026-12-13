import { Channel, invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  BenchmarkUsbRequest,
  BuildRequest,
  BuildResult,
  CatalogResponse,
  FlathubAppCard,
  GflRecipe,
  HostInfoResponse,
  HostPreflightReport,
  IsoCacheStatus,
  IsoInspectResult,
  OfflineCacheStatus,
  PayloadPreview,
  PhysicalDisk,
  PipelineEvent,
  ProxyConfig,
  RecipeExportResponse,
  RegionProfile,
  RestoreUsbRequest,
  RestoredUsb,
  SpeedtestBundle,
  UsbSpeedBenchmarkReport,
  UserIntent,
  VentoyInstalledRecipe,
  VentoyTargetCandidate,
  WifiConfig,
  WifiImportOutcome,
} from "../types/gfl";
import { mockBridge } from "./mockBridge";

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

export const gflApi = {
  async getCatalog(): Promise<CatalogResponse> {
    if (!isTauriRuntime()) return mockBridge.getCatalog();
    return invoke<CatalogResponse>("get_catalog");
  },

  async getStartupRecipe(): Promise<GflRecipe | null> {
    if (!isTauriRuntime()) return null;
    return invoke<GflRecipe | null>("get_startup_recipe");
  },

  async ackStartupRecipe(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke<void>("ack_startup_recipe");
  },

  async getHostDefaults(): Promise<HostInfoResponse> {
    if (!isTauriRuntime()) return mockBridge.getHostDefaults();
    return invoke<HostInfoResponse>("get_host_defaults");
  },

  async getHostPreflight(): Promise<HostPreflightReport | null> {
    if (!isTauriRuntime()) return mockBridge.getHostPreflight();
    return invoke<HostPreflightReport>("get_host_preflight");
  },

  async readCurrentWifi(): Promise<WifiConfig | null> {
    if (!isTauriRuntime()) return mockBridge.readCurrentWifi();
    return invoke<WifiConfig | null>("read_current_wifi");
  },

  async readCurrentWifiDetailed(): Promise<WifiImportOutcome> {
    if (!isTauriRuntime()) return mockBridge.readCurrentWifiDetailed();
    return invoke<WifiImportOutcome>("read_current_wifi_detailed");
  },

  async listUsbDisks(includeFixedUsb: boolean): Promise<PhysicalDisk[]> {
    if (!isTauriRuntime()) return mockBridge.listUsbDisks(includeFixedUsb);
    return invoke<PhysicalDisk[]>("list_usb_disks", { includeFixedUsb });
  },

  async benchmarkUsbForToGo(
    req: BenchmarkUsbRequest,
  ): Promise<UsbSpeedBenchmarkReport> {
    if (!isTauriRuntime()) return mockBridge.benchmarkUsbForToGo(req);
    return invoke<UsbSpeedBenchmarkReport>("benchmark_usb_disk", {
      request: req,
    });
  },

  async listIsoCache(): Promise<IsoCacheStatus> {
    if (!isTauriRuntime()) return mockBridge.listIsoCache();
    return invoke<IsoCacheStatus>("list_iso_cache");
  },

  async deleteCachedIso(filename: string): Promise<IsoCacheStatus> {
    if (!isTauriRuntime()) return mockBridge.deleteCachedIso(filename);
    return invoke<IsoCacheStatus>("delete_cached_iso", { filename });
  },

  async inspectOfflineCache(): Promise<OfflineCacheStatus> {
    if (!isTauriRuntime()) return mockBridge.inspectOfflineCache();
    try {
      return await invoke<OfflineCacheStatus>("inspect_offline_cache");
    } catch {
      return mockBridge.inspectOfflineCache();
    }
  },

  async clearOfflineCache(): Promise<number> {
    if (!isTauriRuntime()) return mockBridge.clearOfflineCache();
    return invoke<number>("clear_offline_cache");
  },

  async scanVentoyTargets(
    distroId: string,
    customDir?: string | null,
  ): Promise<VentoyTargetCandidate[]> {
    if (!isTauriRuntime()) {
      return mockBridge.scanVentoyTargets(distroId, customDir);
    }
    return invoke<VentoyTargetCandidate[]>("scan_ventoy_targets", {
      distroId,
      customDir: customDir ?? null,
    });
  },

  async listVentoyRecipes(
    ventoyRoot: string,
  ): Promise<VentoyInstalledRecipe[]> {
    if (!isTauriRuntime()) return mockBridge.listVentoyRecipes(ventoyRoot);
    try {
      return await invoke<VentoyInstalledRecipe[]>("list_ventoy_recipes", {
        ventoyRoot,
      });
    } catch {
      return [];
    }
  },

  async removeVentoyRecipe(
    ventoyRoot: string,
    templatePath: string,
  ): Promise<boolean> {
    if (!isTauriRuntime()) {
      return mockBridge.removeVentoyRecipe(ventoyRoot, templatePath);
    }
    return invoke<boolean>("remove_ventoy_recipe", {
      ventoyRoot,
      templatePath,
    });
  },

  async openDiskManagement(): Promise<void> {
    if (!isTauriRuntime()) return mockBridge.openDiskManagement();
    return invoke<void>("open_disk_management");
  },

  async openPowerOptions(): Promise<void> {
    if (!isTauriRuntime()) return mockBridge.openPowerOptions();
    return invoke<void>("open_power_options");
  },

  async cancelBuild(): Promise<boolean> {
    if (!isTauriRuntime()) return mockBridge.cancelBuild();
    return invoke<boolean>("cancel_build");
  },

  async restoreUsbDisk(request: RestoreUsbRequest): Promise<RestoredUsb> {
    if (!isTauriRuntime()) return mockBridge.restoreUsbDisk(request);
    return invoke<RestoredUsb>("restore_usb_disk", { request });
  },

  async runSpeedtest(
    distroId: string,
    region: RegionProfile,
    timezone: string,
    proxy: ProxyConfig,
  ): Promise<SpeedtestBundle> {
    if (!isTauriRuntime()) return mockBridge.runSpeedtest(distroId, region);
    return invoke<SpeedtestBundle>("run_speedtest", {
      distroId,
      region,
      timezone,
      proxy,
    });
  },

  async flathubSearch(
    query: string,
    limit = 12,
    proxy?: ProxyConfig,
  ): Promise<FlathubAppCard[]> {
    if (!isTauriRuntime()) return mockBridge.flathubSearch(query, limit);
    return invoke<FlathubAppCard[]>("flathub_search", {
      query,
      limit,
      proxy: proxy ?? null,
    });
  },

  async hashPassword(plain: string): Promise<string> {
    if (!isTauriRuntime()) return mockBridge.hashPassword(plain);
    return invoke<string>("hash_password", { plain });
  },

  async validateIntent(intent: UserIntent): Promise<void> {
    if (!isTauriRuntime()) return mockBridge.validateIntent(intent);
    return invoke<void>("validate_intent", { intent });
  },

  async previewPayload(intent: UserIntent): Promise<PayloadPreview> {
    if (!isTauriRuntime()) return mockBridge.previewPayload(intent);
    return invoke<PayloadPreview>("preview_payload", { intent });
  },

  async exportRecipe(
    intent: UserIntent,
    name?: string | null,
    description?: string | null,
  ): Promise<RecipeExportResponse> {
    if (!isTauriRuntime()) {
      return mockBridge.exportRecipe(intent, name, description);
    }
    return invoke<RecipeExportResponse>("export_recipe", {
      intent,
      name: name ?? null,
      description: description ?? null,
    });
  },

  async importRecipe(input: string): Promise<GflRecipe> {
    if (!isTauriRuntime()) return mockBridge.importRecipe(input);
    return invoke<GflRecipe>("import_recipe", { input });
  },

  async inspectLocalIso(
    path: string,
    distroId: string,
    verifyChecksum = false,
    proxy?: ProxyConfig,
  ): Promise<IsoInspectResult> {
    if (!isTauriRuntime()) {
      return mockBridge.inspectLocalIso(path, distroId, verifyChecksum);
    }
    return invoke<IsoInspectResult>("inspect_local_iso", {
      path,
      distroId,
      verifyChecksum,
      proxy: proxy ?? null,
    });
  },

  async executeBuild(
    request: BuildRequest,
    onEvent: (ev: PipelineEvent) => void,
  ): Promise<BuildResult> {
    if (!isTauriRuntime()) return mockBridge.executeBuild(request, onEvent);
    const channel = new Channel<PipelineEvent>();
    channel.onmessage = onEvent;
    return invoke<BuildResult>("execute_build", {
      request,
      onEvent: channel,
    });
  },

  async pickIsoFile(): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Linux ISO Image", extensions: ["iso"] }],
    });
    return typeof picked === "string" ? picked : null;
  },

  async pickToGoImageFile(): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [
        {
          name: "Linux To Go Disk Image (.raw.zst, .img.zst, .raw)",
          extensions: ["zst", "raw", "img"],
        },
      ],
    });
    return typeof picked === "string" ? picked : null;
  },

  async pickSavePath(defaultName: string, ext: string): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    const picked = await save({
      defaultPath: defaultName,
      filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
    });
    return typeof picked === "string" ? picked : null;
  },

  async pickDirectory(): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    const picked = await open({
      multiple: false,
      directory: true,
    });
    return typeof picked === "string" ? picked : null;
  },
};
