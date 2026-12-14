import { create } from "zustand";
import rawCatalog from "../../../../../catalog/catalog.v1.json";
import {
  detectBrowserUiLang,
  getCachedDictionary,
  loadDictionary,
  type UiLang,
} from "../i18n";
import type { Dictionary } from "../i18n/en";
import { enrichBundledCatalog } from "../lib/catalogOverlay";
import {
  detectBrowserDesktopOs,
  type DesktopDownloadOs,
} from "../lib/hostPlatform";
import { APP_MODE, gflApi, isTauriRuntime } from "../lib/ipc";
import { loadSavedPreferences } from "../lib/preferences";
import type {
  HostInfoResponse,
  HostPreflightReport,
  RemoteCatalog,
} from "../types/gfl";

export const BUNDLED_CATALOG = enrichBundledCatalog(
  rawCatalog as unknown as RemoteCatalog,
);

function detectInitialUiLang(): { lang: UiLang; touched: boolean } {
  const hasUrlRecipe =
    typeof window !== "undefined" &&
    (window.location.hash.includes("r=") ||
      window.location.search.includes("r="));
  const saved = hasUrlRecipe ? null : loadSavedPreferences();
  if (saved?.uiLang) {
    return { lang: saved.uiLang, touched: true };
  }
  if (typeof navigator !== "undefined") {
    return { lang: detectBrowserUiLang(navigator.language), touched: false };
  }
  return { lang: "en", touched: false };
}

const INITIAL_LANG = detectInitialUiLang();
let langLoadSeq = 0;

export interface EnvState {
  appMode: "desktop" | "web";
  isTauri: boolean;
  uiLang: UiLang;
  uiLangTouched: boolean;
  t: Dictionary;
  catalog: RemoteCatalog | null;
  catalogSource: string;
  hostInfo: HostInfoResponse | null;
  hostPreflight: HostPreflightReport | null;
  refreshingPreflight: boolean;
  webDownloadOs: DesktopDownloadOs;

  setUiLang: (lang: UiLang, markTouched?: boolean) => void;
  setWebDownloadOs: (os: DesktopDownloadOs) => void;
  setCatalog: (catalog: RemoteCatalog, source: string) => void;
  setHostInfo: (info: HostInfoResponse | null) => void;
  setHostPreflight: (pf: HostPreflightReport | null) => void;
  refreshHostPreflight: () => Promise<void>;
  resetEnvForTest?: (overrides?: Partial<EnvState>) => void;
}

export const useEnvStore = create<EnvState>((set) => ({
  appMode: APP_MODE,
  isTauri: APP_MODE === "desktop" && isTauriRuntime(),
  uiLang: INITIAL_LANG.lang,
  uiLangTouched: INITIAL_LANG.touched,
  t: getCachedDictionary(INITIAL_LANG.lang),
  catalog: BUNDLED_CATALOG,
  catalogSource: "bundled",
  hostInfo: null,
  hostPreflight: null,
  refreshingPreflight: false,
  webDownloadOs: detectBrowserDesktopOs(),

  setUiLang: (lang, markTouched = true) => {
    const seq = ++langLoadSeq;
    if (typeof document !== "undefined") {
      document.documentElement.lang = lang;
    }
    set((prev) => ({
      uiLang: lang,
      uiLangTouched: markTouched ? true : prev.uiLangTouched,
      t: getCachedDictionary(lang),
    }));
    void loadDictionary(lang).then((dict) => {
      if (seq === langLoadSeq) {
        set({ t: dict });
      }
    });
  },

  setWebDownloadOs: (os) => set({ webDownloadOs: os }),
  setCatalog: (catalog, source) => set({ catalog, catalogSource: source }),
  setHostInfo: (hostInfo) => set({ hostInfo }),
  setHostPreflight: (hostPreflight) => set({ hostPreflight }),
  refreshHostPreflight: async () => {
    set({ refreshingPreflight: true });
    try {
      const pf = await gflApi.getHostPreflight();
      set({ hostPreflight: pf });
    } catch {
      // Preserve last known report if transient error occurs
    } finally {
      set({ refreshingPreflight: false });
    }
  },
  resetEnvForTest: (overrides) => set((prev) => ({ ...prev, ...overrides })),
}));
