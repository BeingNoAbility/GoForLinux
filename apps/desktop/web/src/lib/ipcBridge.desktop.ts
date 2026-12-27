import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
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
  UefiBootOrderReport,
  UsbVerifyReport,
  UserIntent,
  VerifyUsbRequest,
  WifiImportOutcome,
} from "../types/gfl";

export const APP_MODE: "desktop" | "web" = "desktop";

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

export async function subscribeDeepLinkRecipe(
  handler: (recipe: GflRecipe) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  return listen<GflRecipe>("gfl:deep-link-recipe", (ev) => {
    if (ev.payload) handler(ev.payload);
  });
}

export const gflApi = {
  async getCatalog(): Promise<CatalogResponse> {
    return invoke<CatalogResponse>("get_catalog");
  },

  async getStartupRecipe(): Promise<GflRecipe | null> {
    return invoke<GflRecipe | null>("get_startup_recipe");
  },

  async ackStartupRecipe(): Promise<void> {
    await invoke<void>("ack_startup_recipe");
  },

  async getHostDefaults(): Promise<HostInfoResponse> {
    return invoke<HostInfoResponse>("get_host_defaults");
  },

  async getHostPreflight(vaultBytes?: number): Promise<HostPreflightReport | null> {
    return invoke<HostPreflightReport>("get_host_preflight", {
      vaultBytes: vaultBytes ?? null,
    });
  },

  async readCurrentWifiDetailed(): Promise<WifiImportOutcome> {
    return invoke<WifiImportOutcome>("read_current_wifi_detailed");
  },

  async listUsbDisks(includeFixedUsb: boolean): Promise<PhysicalDisk[]> {
    return invoke<PhysicalDisk[]>("list_usb_disks", { includeFixedUsb });
  },

  async listIsoCache(): Promise<IsoCacheStatus> {
    return invoke<IsoCacheStatus>("list_iso_cache");
  },

  async deleteCachedIso(filename: string): Promise<IsoCacheStatus> {
    return invoke<IsoCacheStatus>("delete_cached_iso", { filename });
  },

  async inspectOfflineCache(): Promise<OfflineCacheStatus> {
    try {
      return await invoke<OfflineCacheStatus>("inspect_offline_cache");
    } catch {
      return {
        cache_dir: "",
        total_bytes: 0,
        ostree_objects_count: 0,
        ostree_bytes: 0,
      };
    }
  },

  async clearOfflineCache(): Promise<number> {
    return invoke<number>("clear_offline_cache");
  },

  async openDiskManagement(): Promise<void> {
    return invoke<void>("open_disk_management");
  },

  async openPowerOptions(): Promise<void> {
    return invoke<void>("open_power_options");
  },

  async setFastStartup(enabled: boolean): Promise<FastStartupResult> {
    return invoke<FastStartupResult>("set_fast_startup", { enabled });
  },

  async fixUefiBootOrder(preferUbuntu: boolean): Promise<UefiBootOrderReport> {
    return invoke<UefiBootOrderReport>("fix_uefi_boot_order", { preferUbuntu });
  },

  async openReleasePage(url: string): Promise<void> {
    return invoke<void>("open_release_page", { url });
  },

  async getDiagnosticLogInfo(): Promise<DiagnosticLogInfo> {
    return invoke<DiagnosticLogInfo>("get_diagnostic_log_info");
  },

  async exportDiagnosticBundle(
    destPath: string,
    frontendContext?: UserIntent | Record<string, unknown> | null,
  ): Promise<DiagnosticBundleResult> {
    return invoke<DiagnosticBundleResult>("export_diagnostic_bundle", {
      destPath,
      frontendContext: frontendContext ?? null,
    });
  },

  async checkAppUpdate(proxy?: ProxyConfig): Promise<AppUpdateInfo | null> {
    try {
      return await invoke<AppUpdateInfo | null>("check_app_update", {
        proxy: proxy ?? null,
      });
    } catch {
      return null;
    }
  },

  async cancelBuild(): Promise<boolean> {
    return invoke<boolean>("cancel_build");
  },

  async restoreUsbDisk(request: RestoreUsbRequest): Promise<RestoredUsb> {
    return invoke<RestoredUsb>("restore_usb_disk", { request });
  },

  async verifyUsbDisk(request: VerifyUsbRequest): Promise<UsbVerifyReport> {
    return invoke<UsbVerifyReport>("verify_usb_disk", { request });
  },

  async runSpeedtest(
    distroId: string,
    region: RegionProfile,
    timezone: string,
    proxy: ProxyConfig,
    useMirrors = true,
  ): Promise<SpeedtestBundle> {
    return invoke<SpeedtestBundle>("run_speedtest", {
      distroId,
      region,
      timezone,
      useMirrors,
      proxy,
    });
  },

  async flathubSearch(
    query: string,
    limit = 16,
    proxy?: ProxyConfig,
  ): Promise<FlathubAppCard[]> {
    return invoke<FlathubAppCard[]>("flathub_search", {
      query,
      limit,
      proxy: proxy ?? null,
    });
  },

  async hashPassword(plain: string): Promise<string> {
    return invoke<string>("hash_password", { plain });
  },

  async validateIntent(intent: UserIntent): Promise<void> {
    return invoke<void>("validate_intent", { intent });
  },

  async previewPayload(intent: UserIntent): Promise<PayloadPreview> {
    return invoke<PayloadPreview>("preview_payload", { intent });
  },

  async exportRecipe(
    intent: UserIntent,
    name?: string | null,
    description?: string | null,
  ): Promise<RecipeExportResponse> {
    return invoke<RecipeExportResponse>("export_recipe", {
      intent,
      name: name ?? null,
      description: description ?? null,
    });
  },

  async saveRecipeFile(
    destPath: string,
    intent: UserIntent,
    name?: string | null,
    description?: string | null,
  ): Promise<number> {
    return invoke<number>("save_recipe_file", {
      destPath,
      intent,
      name: name ?? null,
      description: description ?? null,
    });
  },

  async importRecipe(input: string): Promise<GflRecipe> {
    return invoke<GflRecipe>("import_recipe", { input });
  },

  async inspectLocalIso(
    path: string,
    distroId: string,
    verifyChecksum = false,
    proxy?: ProxyConfig,
  ): Promise<IsoInspectResult> {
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
    const channel = new Channel<PipelineEvent>();
    channel.onmessage = onEvent;
    return invoke<BuildResult>("execute_build", { request, onEvent: channel });
  },

  async pickIsoFile(): Promise<string | null> {
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Linux ISO Image", extensions: ["iso"] }],
    });
    return typeof picked === "string" ? picked : null;
  },

  async pickDiskImageFile(): Promise<string | null> {
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Virtual USB Disk Image", extensions: ["img"] }],
    });
    return typeof picked === "string" ? picked : null;
  },

  async pickSavePath(defaultName: string, ext: string): Promise<string | null> {
    const picked = await save({
      defaultPath: defaultName,
      filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
    });
    return typeof picked === "string" ? picked : null;
  },
};
