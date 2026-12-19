import { create } from "zustand";
import rawCatalog from "../../../../../catalog/catalog.v1.json";
import {
  detectBrowserUiLang,
  getCachedDictionary,
  loadDictionary,
  type UiLang,
} from "../i18n";
import type { Dictionary } from "../i18n/en";
import type { GuidedPurposeId } from "../lib/guidedRecommendations";
import {
  detectBrowserDesktopOs,
  type DesktopDownloadOs,
} from "../lib/hostPlatform";
import { APP_MODE, gflApi, isTauriRuntime } from "../lib/ipc";
import { loadSavedPreferences } from "../lib/preferences";
import { hasRecipeParamInLocation } from "../lib/recipe";
import {
  applyThemeToDocument,
  resolveTheme,
  type ResolvedTheme,
  type ThemePreference,
  type UiModePreference,
} from "../lib/theme";
import type {
  AppUpdateInfo,
  HostInfoResponse,
  HostPreflightReport,
  RemoteCatalog,
} from "../types/gfl";

export const BUNDLED_CATALOG = rawCatalog as unknown as RemoteCatalog;

export function hasUrlRecipeInLocation(): boolean {
  if (typeof window === "undefined") return false;
  return hasRecipeParamInLocation(
    window.location.hash,
    window.location.search,
  );
}

function detectInitialEnv(): {
  lang: UiLang;
  langTouched: boolean;
  theme: ThemePreference;
  resolvedTheme: ResolvedTheme;
  uiMode: UiModePreference | null;
  hasStartupLink: boolean;
} {
  const hasUrlRecipe = hasUrlRecipeInLocation();
  const savedAll = loadSavedPreferences();

  let lang: UiLang = "en";
  let langTouched = false;
  if (savedAll?.uiLang) {
    lang = savedAll.uiLang;
    langTouched = true;
  } else if (typeof navigator !== "undefined") {
    lang = detectBrowserUiLang(navigator.language);
  }

  const theme: ThemePreference = savedAll?.theme ?? "system";
  const resolved = resolveTheme(theme);
  const uiMode: UiModePreference | null = savedAll?.uiMode ?? null;

  return {
    lang,
    langTouched,
    theme,
    resolvedTheme: resolved,
    uiMode,
    hasStartupLink: hasUrlRecipe,
  };
}

const INITIAL_ENV = detectInitialEnv();
let langLoadSeq = 0;

export interface EnvState {
  appMode: "desktop" | "web";
  isTauri: boolean;
  uiLang: UiLang;
  uiLangTouched: boolean;
  t: Dictionary;
  themePreference: ThemePreference;
  resolvedTheme: ResolvedTheme;
  uiModePreference: UiModePreference | null;
  hasStartupRecipeLink: boolean;
  guidedStep: number;
  guidedPurpose: GuidedPurposeId | null;
  catalog: RemoteCatalog | null;
  catalogSource: string;
  hostInfo: HostInfoResponse | null;
  hostPreflight: HostPreflightReport | null;
  refreshingPreflight: boolean;
  webDownloadOs: DesktopDownloadOs;
  availableUpdate: AppUpdateInfo | null;
  updateBannerDismissed: boolean;
  envModalOpen: boolean;
  envModalFocusDomId: string | null;

  setUiLang: (lang: UiLang, markTouched?: boolean) => void;
  setThemePreference: (pref: ThemePreference) => void;
  setResolvedTheme: (resolved: ResolvedTheme) => void;
  setUiMode: (mode: UiModePreference) => void;
  setHasStartupRecipeLink: (v: boolean) => void;
  setGuidedStep: (step: number) => void;
  setGuidedPurpose: (purpose: GuidedPurposeId | null) => void;
  setWebDownloadOs: (os: DesktopDownloadOs) => void;
  setCatalog: (catalog: RemoteCatalog, source: string) => void;
  setHostInfo: (info: HostInfoResponse | null) => void;
  setHostPreflight: (pf: HostPreflightReport | null) => void;
  refreshHostPreflight: () => Promise<void>;
  setAvailableUpdate: (update: AppUpdateInfo | null) => void;
  dismissUpdateBanner: () => void;
  openEnvModal: (focusDomId?: string | null) => void;
  closeEnvModal: () => void;
  clearEnvModalFocusDomId: () => void;
  resetEnvForTest?: (overrides?: Partial<EnvState>) => void;
}

export const useEnvStore = create<EnvState>((set) => ({
  appMode: APP_MODE,
  isTauri: APP_MODE === "desktop" && isTauriRuntime(),
  uiLang: INITIAL_ENV.lang,
  uiLangTouched: INITIAL_ENV.langTouched,
  t: getCachedDictionary(INITIAL_ENV.lang),
  themePreference: INITIAL_ENV.theme,
  resolvedTheme: INITIAL_ENV.resolvedTheme,
  uiModePreference: INITIAL_ENV.uiMode,
  hasStartupRecipeLink: INITIAL_ENV.hasStartupLink,
  guidedStep: 0,
  guidedPurpose: null,
  catalog: BUNDLED_CATALOG,
  catalogSource: "bundled",
  hostInfo: null,
  hostPreflight: null,
  refreshingPreflight: false,
  webDownloadOs: detectBrowserDesktopOs(),
  availableUpdate: null,
  updateBannerDismissed: false,
  envModalOpen: false,
  envModalFocusDomId: null,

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

  setThemePreference: (themePreference) => {
    const resolvedTheme = applyThemeToDocument(themePreference);
    set({ themePreference, resolvedTheme });
  },

  setResolvedTheme: (resolvedTheme) => set({ resolvedTheme }),

  setUiMode: (uiModePreference) => set({ uiModePreference }),

  setHasStartupRecipeLink: (hasStartupRecipeLink) =>
    set({ hasStartupRecipeLink }),

  setGuidedStep: (step) =>
    set((prev) => {
      const maxStep = prev.isTauri ? 3 : 2;
      const clamped = Math.max(0, Math.min(maxStep, step));
      return { guidedStep: clamped };
    }),

  setGuidedPurpose: (guidedPurpose) => set({ guidedPurpose }),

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
  setAvailableUpdate: (availableUpdate) => set({ availableUpdate }),
  dismissUpdateBanner: () => set({ updateBannerDismissed: true }),
  openEnvModal: (focusDomId = null) =>
    set({ envModalOpen: true, envModalFocusDomId: focusDomId ?? null }),
  closeEnvModal: () => set({ envModalOpen: false, envModalFocusDomId: null }),
  clearEnvModalFocusDomId: () => set({ envModalFocusDomId: null }),
  resetEnvForTest: (overrides) => set((prev) => ({ ...prev, ...overrides })),
}));
