import { create } from "zustand";
import {
  buildInitialSeededFlatpaks,
  localizeFlatpakCard,
  type UnifiedAppCategory,
} from "../data/presetFlatpakSeeds";
import type { UiLang } from "../i18n";
import { gflApi } from "../lib/ipc";
import type {
  FlathubAppCard,
  IsoCacheStatus,
  IsoInspectResult,
  MirrorSelection,
  OfflineCacheStatus,
  PhysicalDisk,
  ProxyConfig,
  RegionProfile,
  SpeedtestBundle,
  ToGoInspectResult,
  UsbSpeedBenchmarkReport,
  VentoyInstalledRecipe,
  VentoyTargetCandidate,
} from "../types/gfl";
import { useEnvStore } from "./envStore";

let speedtestReqId = 0;
let inspectReqId = 0;
let togoInspectReqId = 0;
let flathubReqId = 0;
let usbDisksReqId = 0;

export interface HardwareState {
  mirrors: MirrorSelection;
  speedtest: SpeedtestBundle | null;
  speedtesting: boolean;
  speedtestError: string | null;

  includeFixedUsb: boolean;
  usbDisks: PhysicalDisk[];
  usbBenchmarks: Record<string, UsbSpeedBenchmarkReport>;
  togoSpeedOverrideByDisk: Record<string, boolean>;
  benchmarkingDiskId: string | null;
  benchmarkError: string | null;

  isoCache: IsoCacheStatus | null;
  offlineCache: OfflineCacheStatus | null;
  clearingOfflineCache: boolean;

  ventoyTargets: VentoyTargetCandidate[];
  ventoyRecipes: VentoyInstalledRecipe[];
  loadingVentoyRecipes: boolean;

  isoInspection: IsoInspectResult | null;
  inspectingIso: boolean;
  isoInspectError: string | null;
  togoInspection: ToGoInspectResult | null;
  inspectingToGo: boolean;
  togoInspectError: string | null;
  skipLocalChecksum: boolean;

  knownFlatpaks: Record<string, FlathubAppCard>;
  flathubQuery: string;
  flathubCategory: UnifiedAppCategory;
  flathubResults: FlathubAppCard[];
  flathubSearching: boolean;
  flathubLoadedOnce: boolean;

  wifiImporting: boolean;
  wifiNote: string | null;

  setWifiImporting: (v: boolean) => void;
  setWifiNote: (note: string | null) => void;
  setFlathubQuery: (q: string) => void;
  setFlathubCategory: (cat: UnifiedAppCategory) => void;
  setSkipLocalChecksum: (v: boolean) => void;
  setIsoInspection: (r: IsoInspectResult | null) => void;
  setBenchmarkError: (err: string | null) => void;
  setIncludeFixedUsbFlag: (v: boolean) => void;
  clearMirrorsAndSpeedtest: () => void;
  clearDiskBenchmark: (diskId: string) => void;
  setToGoSpeedOverride: (diskId: string, allow: boolean) => void;
  relocalizeSeededFlatpaks: (lang: UiLang) => void;
  registerFlatpakCards: (cards: FlathubAppCard[]) => void;

  runSpeedtestFor: (
    distroId: string,
    region: RegionProfile,
    timezone: string,
    proxy: ProxyConfig,
    useMirrors?: boolean,
  ) => Promise<void>;
  hasRunSpeedtest: () => boolean;
  refreshUsbDisks: (includeFixed?: boolean) => Promise<PhysicalDisk[]>;
  runUsbBenchmark: (
    diskId: string,
    isBusy: boolean,
  ) => Promise<UsbSpeedBenchmarkReport | null>;
  refreshIsoCache: () => Promise<void>;
  deleteCachedIsoFile: (filename: string, isBusy: boolean) => Promise<void>;
  refreshOfflineCache: () => Promise<void>;
  clearOfflineCacheFiles: (isBusy: boolean) => Promise<void>;
  refreshVentoyRecipes: (ventoyRoot?: string | null) => Promise<void>;
  refreshVentoyTargets: (
    distroId: string,
    customDir?: string | null,
  ) => Promise<VentoyTargetCandidate[]>;
  removeVentoyRecipeEntry: (
    distroId: string,
    ventoyRoot: string,
    templatePath: string,
    isBusy: boolean,
  ) => Promise<void>;
  invalidateIsoInspection: () => void;
  invalidateToGoInspection: () => void;
  inspectLocalIso: (
    path: string,
    distroId: string,
    verifyChecksum: boolean,
    proxy: ProxyConfig,
    isBusy: boolean,
    githubMirror?: string | null,
  ) => Promise<void>;
  inspectLocalToGoImage: (
    path: string,
    distroId: string,
    verifyChecksum: boolean,
    proxy: ProxyConfig,
    isBusy: boolean,
    githubMirror?: string | null,
  ) => Promise<void>;
  searchFlathub: (query: string, proxy: ProxyConfig) => Promise<void>;
}

export const useHardwareStore = create<HardwareState>((set, get) => ({
  mirrors: { iso: [], pkg: [], rpmfusion: [], flathub: [] },
  speedtest: null,
  speedtesting: false,
  speedtestError: null,

  includeFixedUsb: false,
  usbDisks: [],
  usbBenchmarks: {},
  togoSpeedOverrideByDisk: {},
  benchmarkingDiskId: null,
  benchmarkError: null,

  isoCache: null,
  offlineCache: null,
  clearingOfflineCache: false,

  ventoyTargets: [],
  ventoyRecipes: [],
  loadingVentoyRecipes: false,

  isoInspection: null,
  inspectingIso: false,
  isoInspectError: null,
  togoInspection: null,
  inspectingToGo: false,
  togoInspectError: null,
  skipLocalChecksum: false,

  knownFlatpaks: buildInitialSeededFlatpaks(useEnvStore.getState().uiLang),
  flathubQuery: "",
  flathubCategory: "all",
  flathubResults: [],
  flathubSearching: false,
  flathubLoadedOnce: false,

  wifiImporting: false,
  wifiNote: null,

  setWifiImporting: (wifiImporting) => set({ wifiImporting }),
  setWifiNote: (wifiNote) => set({ wifiNote }),
  setFlathubQuery: (flathubQuery) => set({ flathubQuery }),
  setFlathubCategory: (flathubCategory) => set({ flathubCategory }),
  setSkipLocalChecksum: (skipLocalChecksum) => set({ skipLocalChecksum }),
  setIsoInspection: (isoInspection) => set({ isoInspection }),
  setBenchmarkError: (benchmarkError) => set({ benchmarkError }),
  setIncludeFixedUsbFlag: (includeFixedUsb) => set({ includeFixedUsb }),

  clearMirrorsAndSpeedtest: () => {
    speedtestReqId += 1;
    set({
      mirrors: { iso: [], pkg: [], rpmfusion: [], flathub: [] },
      speedtest: null,
      speedtesting: false,
      speedtestError: null,
    });
  },

  clearDiskBenchmark: (diskId) =>
    set((prev) => {
      const nextBench = { ...prev.usbBenchmarks };
      const nextOv = { ...prev.togoSpeedOverrideByDisk };
      const changed = diskId in nextBench || diskId in nextOv;
      if (!changed) return prev;
      delete nextBench[diskId];
      delete nextOv[diskId];
      return { usbBenchmarks: nextBench, togoSpeedOverrideByDisk: nextOv };
    }),

  setToGoSpeedOverride: (diskId, allow) =>
    set((prev) => ({
      togoSpeedOverrideByDisk: {
        ...prev.togoSpeedOverrideByDisk,
        [diskId]: allow,
      },
    })),

  relocalizeSeededFlatpaks: (lang) =>
    set((prev) => {
      const seeded = buildInitialSeededFlatpaks(lang);
      const next = { ...prev.knownFlatpaks };
      for (const [id, card] of Object.entries(seeded)) {
        const existing = next[id];
        next[id] = existing
          ? localizeFlatpakCard(
              { ...existing, name: card.name, summary: card.summary },
              lang,
            )
          : card;
      }
      return { knownFlatpaks: next };
    }),

  registerFlatpakCards: (cards) =>
    set((prev) => {
      let changed = false;
      const next = { ...prev.knownFlatpaks };
      const lang = useEnvStore.getState().uiLang;
      for (const c of cards) {
        const cur = next[c.app_id];
        const rawMerged: FlathubAppCard = cur
          ? { ...cur, ...c, icon_url: c.icon_url ?? cur.icon_url }
          : c;
        const merged = localizeFlatpakCard(rawMerged, lang);
        if (
          !cur ||
          cur.name !== merged.name ||
          cur.summary !== merged.summary ||
          cur.icon_url !== merged.icon_url ||
          cur.verified !== merged.verified
        ) {
          next[c.app_id] = merged;
          changed = true;
        }
      }
      return changed ? { knownFlatpaks: next } : prev;
    }),

  hasRunSpeedtest: () => speedtestReqId > 0,

  runSpeedtestFor: async (
    distroId,
    region,
    timezone,
    proxy,
    useMirrors = true,
  ) => {
    const reqId = ++speedtestReqId;
    if (!useMirrors) {
      set({
        mirrors: {
          iso: [],
          pkg: [],
          rpmfusion: [],
          flathub: [],
          use_mirrors: false,
        },
        speedtest: null,
        speedtesting: false,
        speedtestError: null,
      });
      return;
    }
    set({ speedtesting: true, speedtestError: null });
    try {
      const report = await gflApi.runSpeedtest(
        distroId,
        region,
        timezone,
        proxy,
        true,
      );
      if (reqId !== speedtestReqId) return;
      set({
        speedtest: report,
        mirrors: {
          iso: report.iso.ordered_fallback_urls,
          pkg: report.pkg.ordered_fallback_urls,
          flathub: report.flathub.ordered_fallback_urls,
          rpmfusion: report.rpmfusion?.ordered_fallback_urls ?? [],
          use_mirrors: true,
        },
      });
    } catch (err: unknown) {
      if (reqId !== speedtestReqId) return;
      set({
        speedtestError: err instanceof Error ? err.message : String(err),
      });
    } finally {
      if (reqId === speedtestReqId) {
        set({ speedtesting: false });
      }
    }
  },

  refreshUsbDisks: async (includeFixed) => {
    const reqId = ++usbDisksReqId;
    const effective = includeFixed ?? get().includeFixedUsb;
    try {
      const disks = await gflApi.listUsbDisks(effective);
      if (reqId !== usbDisksReqId) return get().usbDisks;
      set({ usbDisks: disks });
      return disks;
    } catch {
      if (reqId !== usbDisksReqId) return get().usbDisks;
      set({ usbDisks: [] });
      return [];
    }
  },

  runUsbBenchmark: async (diskId, isBusy) => {
    if (isBusy || !diskId) return null;
    const disk = get().usbDisks.find((d) => d.disk_id === diskId);
    set({ benchmarkingDiskId: diskId, benchmarkError: null });
    try {
      const report = await gflApi.benchmarkUsbForToGo({
        disk_id: diskId,
        allow_fixed_usb: get().includeFixedUsb,
        expected_disk_size: disk?.size_bytes ?? null,
        expected_disk_serial: disk?.serial ?? null,
      });
      set((prev) => {
        const nextOv = { ...prev.togoSpeedOverrideByDisk };
        delete nextOv[diskId];
        return {
          usbBenchmarks: { ...prev.usbBenchmarks, [diskId]: report },
          togoSpeedOverrideByDisk: nextOv,
        };
      });
      return report;
    } catch (err: unknown) {
      set({
        benchmarkError: err instanceof Error ? err.message : String(err),
      });
      return null;
    } finally {
      set({ benchmarkingDiskId: null });
    }
  },

  refreshIsoCache: async () => {
    try {
      const status = await gflApi.listIsoCache();
      set({ isoCache: status });
    } catch {
      // Ignore cache listing errors in restricted environments
    }
  },

  deleteCachedIsoFile: async (filename, isBusy) => {
    if (isBusy) return;
    const status = await gflApi.deleteCachedIso(filename);
    set({ isoCache: status });
  },

  refreshOfflineCache: async () => {
    try {
      const status = await gflApi.inspectOfflineCache();
      set({ offlineCache: status });
    } catch {
      // Ignore offline cache inspection errors
    }
  },

  clearOfflineCacheFiles: async (isBusy) => {
    if (isBusy) return;
    set({ clearingOfflineCache: true });
    try {
      await gflApi.clearOfflineCache();
      await get().refreshOfflineCache();
    } finally {
      set({ clearingOfflineCache: false });
    }
  },

  refreshVentoyRecipes: async (ventoyRoot) => {
    const root = (ventoyRoot ?? "").trim();
    if (!useEnvStore.getState().isTauri || !root) {
      set({ ventoyRecipes: [] });
      return;
    }
    set({ loadingVentoyRecipes: true });
    try {
      const items = await gflApi.listVentoyRecipes(root);
      set({ ventoyRecipes: items });
    } catch {
      set({ ventoyRecipes: [] });
    } finally {
      set({ loadingVentoyRecipes: false });
    }
  },

  refreshVentoyTargets: async (distroId, customDir) => {
    try {
      const targets = await gflApi.scanVentoyTargets(distroId, customDir ?? null);
      set({ ventoyTargets: targets });
      if (targets.length > 0) {
        void get().refreshVentoyRecipes(customDir ?? targets[0].root_path);
      } else if (customDir) {
        void get().refreshVentoyRecipes(customDir);
      }
      return targets;
    } catch {
      set({ ventoyTargets: [] });
      return [];
    }
  },

  removeVentoyRecipeEntry: async (distroId, ventoyRoot, templatePath, isBusy) => {
    if (isBusy || !ventoyRoot.trim()) return;
    await gflApi.removeVentoyRecipe(ventoyRoot, templatePath);
    await Promise.all([
      get().refreshVentoyRecipes(ventoyRoot),
      get().refreshVentoyTargets(distroId, ventoyRoot),
    ]);
  },

  invalidateIsoInspection: () => {
    inspectReqId += 1;
    set({
      inspectingIso: false,
      isoInspection: null,
      isoInspectError: null,
    });
  },

  invalidateToGoInspection: () => {
    togoInspectReqId += 1;
    set({
      inspectingToGo: false,
      togoInspection: null,
      togoInspectError: null,
    });
  },

  inspectLocalIso: async (
    path,
    distroId,
    verifyChecksum,
    proxy,
    isBusy,
    githubMirror = null,
  ) => {
    if (isBusy) return;
    const reqId = ++inspectReqId;
    set({ inspectingIso: true, isoInspectError: null });
    try {
      const res = await gflApi.inspectLocalIso(
        path,
        distroId,
        verifyChecksum,
        proxy,
        githubMirror,
      );
      if (reqId !== inspectReqId) return;
      set({ isoInspection: res });
    } catch (err: unknown) {
      if (reqId !== inspectReqId) return;
      set({
        isoInspection: null,
        isoInspectError: err instanceof Error ? err.message : String(err),
      });
    } finally {
      if (reqId === inspectReqId) {
        set({ inspectingIso: false });
      }
    }
  },

  inspectLocalToGoImage: async (
    path,
    distroId,
    verifyChecksum,
    proxy,
    isBusy,
    githubMirror = null,
  ) => {
    if (isBusy) return;
    const reqId = ++togoInspectReqId;
    set({ inspectingToGo: true, togoInspectError: null });
    try {
      const res = await gflApi.inspectLocalToGoImage(
        path,
        distroId,
        verifyChecksum,
        proxy,
        githubMirror,
      );
      if (reqId !== togoInspectReqId) return;
      set({ togoInspection: res });
    } catch (err: unknown) {
      if (reqId !== togoInspectReqId) return;
      set({
        togoInspection: null,
        togoInspectError: err instanceof Error ? err.message : String(err),
      });
    } finally {
      if (reqId === togoInspectReqId) {
        set({ inspectingToGo: false });
      }
    }
  },

  searchFlathub: async (query, proxy) => {
    const reqId = ++flathubReqId;
    set({ flathubSearching: true });
    try {
      const cards = await gflApi.flathubSearch(query, 18, proxy);
      if (reqId !== flathubReqId) return;
      set({ flathubResults: cards, flathubLoadedOnce: true });
      get().registerFlatpakCards(cards);
    } catch {
      if (reqId !== flathubReqId) return;
      set({ flathubResults: [], flathubLoadedOnce: true });
    } finally {
      if (reqId === flathubReqId) {
        set({ flathubSearching: false });
      }
    }
  },
}));
