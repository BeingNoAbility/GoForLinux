import type { StateCreator } from "zustand";
import { gflApi } from "../../lib/ipc";
import { estimateVaultBytes, type AppState } from "../appTypes";

let flathubSeq = 0;

export type HostSlice = Pick<
  AppState,
  | "usbDisks"
  | "isoCache"
  | "offlineCache"
  | "speedtest"
  | "speedtesting"
  | "speedtestError"
  | "flathubQuery"
  | "flathubResults"
  | "flathubSearching"
  | "wifiImporting"
  | "wifiMessage"
  | "refreshPreflight"
  | "refreshUsbDisks"
  | "refreshCaches"
  | "deleteCachedIso"
  | "clearOfflineCache"
  | "runSpeedtest"
  | "searchFlathub"
  | "importWindowsWifi"
>;

export const createHostSlice: StateCreator<AppState, [], [], HostSlice> = (set, get) => ({
  usbDisks: [],
  isoCache: null,
  offlineCache: null,
  speedtest: null,
  speedtesting: false,
  speedtestError: null,
  flathubQuery: "",
  flathubResults: [],
  flathubSearching: false,
  wifiImporting: false,
  wifiMessage: null,

  refreshPreflight: async () => {
    try {
      const vaultBytes = estimateVaultBytes(get());
      set({ hostPreflight: await gflApi.getHostPreflight(vaultBytes) });
    } catch {
      // Ignore transient preflight failures
    }
  },

  refreshUsbDisks: async (includeFixed) => {
    const effective = includeFixed ?? get().allowFixedUsb;
    try {
      const disks = await gflApi.listUsbDisks(effective);
      set((s) => {
        const cur = s.output.target_disk_id;
        const nextId = disks.some((d) => d.disk_id === cur)
          ? cur
          : (disks[0]?.disk_id ?? null);
        return { usbDisks: disks, output: { ...s.output, target_disk_id: nextId } };
      });
    } catch {
      set({ usbDisks: [] });
    }
  },

  refreshCaches: async () => {
    try {
      const [isoCache, offlineCache] = await Promise.all([
        gflApi.listIsoCache(),
        gflApi.inspectOfflineCache(),
      ]);
      set({ isoCache, offlineCache });
    } catch {
      // Ignore cache probe errors
    }
  },

  deleteCachedIso: async (filename) => {
    set({ isoCache: await gflApi.deleteCachedIso(filename) });
  },

  clearOfflineCache: async () => {
    await gflApi.clearOfflineCache();
    await get().refreshCaches();
  },

  runSpeedtest: async () => {
    const s = get();
    set({ speedtesting: true, speedtestError: null });
    try {
      const res = await gflApi.runSpeedtest(
        s.distroId,
        s.localization.region_profile,
        s.localization.timezone,
        s.proxy,
        s.useMirrors,
      );
      set({
        speedtest: res,
        mirrors: {
          iso: res.iso.ordered_fallback_urls,
          pkg: res.pkg.ordered_fallback_urls,
          flathub: res.flathub.ordered_fallback_urls,
          use_mirrors: s.useMirrors,
        },
      });
    } catch (e) {
      set({ speedtestError: e instanceof Error ? e.message : String(e) });
    } finally {
      set({ speedtesting: false });
    }
  },

  searchFlathub: async (query) => {
    const seq = ++flathubSeq;
    set({ flathubQuery: query, flathubSearching: true });
    try {
      const results = await gflApi.flathubSearch(query, 18, get().proxy);
      if (seq === flathubSeq) set({ flathubResults: results });
    } catch {
      if (seq === flathubSeq) set({ flathubResults: [] });
    } finally {
      if (seq === flathubSeq) set({ flathubSearching: false });
    }
  },

  importWindowsWifi: async () => {
    set({ wifiImporting: true, wifiMessage: null });
    try {
      const res = await gflApi.readCurrentWifiDetailed();
      const outcomes = get().t.account.wifiOutcomes;
      if (res.status === "imported") {
        set({ wifi: res.wifi, wifiMessage: outcomes.imported(res.wifi.ssid) });
      } else if (res.status === "enterprise_unsupported") {
        set({ wifiMessage: outcomes.enterprise_unsupported(res.ssid, res.auth) });
      } else if (res.status === "location_permission_required") {
        set({ wifiMessage: outcomes.location_permission_required });
      } else {
        set({ wifiMessage: outcomes.no_active_wifi });
      }
    } catch (e) {
      set({ wifiMessage: e instanceof Error ? e.message : String(e) });
    } finally {
      set({ wifiImporting: false });
    }
  },
});
