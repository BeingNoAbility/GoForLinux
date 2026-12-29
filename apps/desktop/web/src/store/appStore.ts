import { create } from "zustand";
import {
  detectBrowserUiLang,
  getCachedDictionary,
  loadDictionary,
  type UiLang,
} from "../i18n";
import { detectBrowserDesktopOs } from "../lib/hostPlatform";
import { APP_MODE, gflApi, isTauriRuntime } from "../lib/ipc";
import { loadSavedPreferences, savePreferences } from "../lib/preferences";
import {
  DEFAULT_PERSONALIZATION_EXPERIENCE,
  PERSONA_PRESETS,
} from "../lib/personalization";
import { importRecipeTextOrShare } from "../lib/recipe";
import { applyThemeToDocument, resolveTheme, type ThemePreference } from "../lib/theme";
import { parseSshAuthorizedKeysInput, validateAccountFields } from "../lib/validation";
import { announceStatus } from "../components/ui/LiveRegion";
import {
  BUNDLED_CATALOG,
  DEFAULT_DISTRO_ID,
  PREVIEW_PLACEHOLDER_HASH,
  assembleIntentFromState,
  buildCuratedFlatpakMap,
  buildDefaultOutputPath,
  defaultIme,
  deriveUsername,
  isCjkLocale,
  mergeRecipeIntoState,
  type AppState,
  type StepId,
  type TargetPcScope,
} from "./appTypes";
import { createBuildSlice } from "./slices/buildSlice";
import { createHostSlice } from "./slices/hostSlice";

export { BUNDLED_CATALOG, type AppState, type StepId, type TargetPcScope };

const savedPrefs = loadSavedPreferences();
const initialLang: UiLang =
  savedPrefs?.uiLang ??
  (typeof navigator !== "undefined" ? detectBrowserUiLang(navigator.language) : "en");
const initialTheme: ThemePreference = savedPrefs?.theme ?? "system";
let langSeq = 0;

export const useAppStore = create<AppState>((set, get, api) => ({
  ...createHostSlice(set, get, api),
  ...createBuildSlice(set, get, api),

  appMode: APP_MODE,
  isTauri: APP_MODE === "desktop" && isTauriRuntime(),
  uiLang: initialLang,
  t: getCachedDictionary(initialLang),
  themePreference: initialTheme,
  resolvedTheme: resolveTheme(initialTheme),
  catalog: BUNDLED_CATALOG,
  catalogSource: "bundled",
  hostInfo: null,
  hostPreflight: null,
  availableUpdate: null,
  updateDismissed: false,
  webDownloadOs: detectBrowserDesktopOs(),
  bootstrapped: false,

  step: "system",
  targetPcScope: "this_pc",
  distroId: DEFAULT_DISTRO_ID,
  safetyMode: "interactive_storage",
  includeLiveEntry: true,
  displayName: "",
  username: "",
  usernameTouched: false,
  plainPassword: "",
  confirmPassword: "",
  hostname: "",
  hostnameTouched: false,
  autoLogin: false,
  enableSshServer: false,
  sshKeysInput: "",
  gitName: "",
  gitEmail: "",
  localization: {
    locale: initialLang === "zh-CN" ? "zh_CN.UTF-8" : "en_US.UTF-8",
    timezone: "UTC",
    keyboard_layout: "us",
    keyboard_variant: null,
    region_profile: initialLang === "zh-CN" ? "cn" : "global",
  },
  wifi: null,
  proxy: {
    mode: "none",
    http_url: null,
    https_url: null,
    no_proxy: "localhost,127.0.0.1,::1",
    apply_to_target: false,
  },
  useMirrors: true,
  mirrors: { iso: [], pkg: [], flathub: [], use_mirrors: true },
  experience: {
    ...DEFAULT_PERSONALIZATION_EXPERIENCE,
    ime_preset: initialLang === "zh-CN" ? "pinyin" : "none",
    cjk_font_tuning: initialLang === "zh-CN",
    auto_gpu_driver: true,
    multimedia_codecs: true,
    gaming_ready: false,
    zero_snap_experience: true,
    togo_nvidia_open: false,
    dev_toolchain: false,
    container_runtime: "none",
  },
  software: {
    preset_ids: [],
    curated_ids: ["firefox"],
    flatpak_ids: ["org.videolan.VLC", "org.libreoffice.LibreOffice", "com.bitwarden.desktop"],
  },
  output: {
    mode: "usb_uefi",
    iso_source: { kind: "download", local_path: null },
    target_disk_id: null,
    bundle_offline_packages: savedPrefs?.bundleOfflinePackages ?? false,
    togo_shared_exfat_gib: 8,
  },
  lastPrimaryMode: "usb_uefi",
  outputPath: `${DEFAULT_DISTRO_ID}-usb.img`,
  allowFixedUsb: false,
  allowFixedUsbBeforeL2g: null,
  skipLocalChecksum: false,
  rawIsoExpectedSha256: "",
  imeTouched: false,

  bootstrap: async () => {
    if (get().bootstrapped) return;
    set({ bootstrapped: true });
    if (typeof document !== "undefined") {
      document.documentElement.lang = get().uiLang;
    }
    if (get().uiLang !== "en") {
      void loadDictionary(get().uiLang).then((dict) => set({ t: dict }));
    }
    const isTauri = APP_MODE === "desktop" && isTauriRuntime();
    set({ isTauri });

    try {
      const [catRes, hostDefaults] = await Promise.all([
        gflApi.getCatalog(),
        gflApi.getHostDefaults(),
      ]);
      const loc = {
        locale: hostDefaults.posix_locale,
        timezone: hostDefaults.timezone,
        keyboard_layout: hostDefaults.keyboard_layout,
        keyboard_variant: hostDefaults.keyboard_variant,
        region_profile: hostDefaults.region_profile,
      };
      set((s) => ({
        catalog: catRes.catalog,
        catalogSource: catRes.source,
        hostInfo: hostDefaults,
        localization: loc,
        outputPath: buildDefaultOutputPath(
          hostDefaults.default_output_dir,
          s.distroId,
          s.output.mode,
        ),
        experience: {
          ...s.experience,
          ime_preset: defaultIme(loc.locale),
          cjk_font_tuning: isCjkLocale(loc.locale),
        },
      }));
    } catch {
      // Keep bundled defaults
    }

    if (typeof window !== "undefined") {
      const hashOrQuery = window.location.hash || window.location.search;
      if (hashOrQuery.includes("r=")) {
        try {
          get().applyRecipe(importRecipeTextOrShare(hashOrQuery, get().catalog));
        } catch {
          // Ignore invalid URL share hash
        }
      }
    }

    void get().searchFlathub("");

    if (isTauri) {
      void Promise.all([
        get().refreshPreflight(),
        get().refreshUsbDisks(),
        get().refreshCaches(),
        gflApi.checkAppUpdate().then((u) => set({ availableUpdate: u })),
        gflApi.getStartupRecipe().then((rec) => {
          if (rec) {
            get().applyRecipe(rec);
            void gflApi.ackStartupRecipe();
          }
        }),
      ]);
    }
  },

  setStep: (step) => set({ step }),
  setTargetPcScope: (targetPcScope) => set({ targetPcScope }),

  setUiLang: (uiLang) => {
    const seq = ++langSeq;
    if (typeof document !== "undefined") document.documentElement.lang = uiLang;
    set({ uiLang, t: getCachedDictionary(uiLang) });
    savePreferences({
      uiLang,
      theme: get().themePreference,
      bundleOfflinePackages: get().output.bundle_offline_packages,
    });
    void loadDictionary(uiLang).then((dict) => {
      if (seq === langSeq) set({ t: dict });
    });
  },

  setThemePreference: (themePreference) => {
    const resolvedTheme = applyThemeToDocument(themePreference);
    set({ themePreference, resolvedTheme });
    savePreferences({
      uiLang: get().uiLang,
      theme: themePreference,
      bundleOfflinePackages: get().output.bundle_offline_packages,
    });
  },

  setResolvedTheme: (resolvedTheme) => set({ resolvedTheme }),
  setWebDownloadOs: (webDownloadOs) => set({ webDownloadOs }),
  dismissUpdate: () => set({ updateDismissed: true }),

  setSafetyMode: (safetyMode) => set({ safetyMode }),
  setDisplayName: (displayName) =>
    set((s) => {
      const derived = deriveUsername(displayName);
      return {
        displayName,
        ...(s.usernameTouched ? {} : { username: derived }),
        ...(s.hostnameTouched ? {} : { hostname: derived ? `${derived}-pc` : "" }),
      };
    }),
  setUsername: (username) =>
    set((s) => ({
      username,
      usernameTouched: true,
      ...(!s.hostnameTouched && username ? { hostname: `${username.replace(/_/g, "-")}-pc` } : {}),
    })),
  setPlainPassword: (plainPassword) => set({ plainPassword }),
  setConfirmPassword: (confirmPassword) => set({ confirmPassword }),
  setHostname: (hostname) => set({ hostname, hostnameTouched: true }),
  setAutoLogin: (autoLogin) => set({ autoLogin }),
  setEnableSshServer: (enableSshServer) => set({ enableSshServer }),
  setSshKeysInput: (sshKeysInput) => set({ sshKeysInput }),
  setGitName: (gitName) => set({ gitName }),
  setGitEmail: (gitEmail) => set({ gitEmail }),
  setLocalization: (patch) =>
    set((s) => {
      const localization = { ...s.localization, ...patch };
      // Honor `imeTouched`: changing Step 3 `locale` NEVER clobbers an IME/Shuangpin explicitly chosen on Step 2!
      const experience =
        patch.locale !== undefined
          ? {
              ...s.experience,
              ...(s.imeTouched ? {} : { ime_preset: defaultIme(localization.locale) }),
              cjk_font_tuning: isCjkLocale(localization.locale),
            }
          : s.experience;
      return { localization, experience };
    }),
  setWifi: (wifi) => set({ wifi }),
  setProxy: (patch) => set((s) => ({ proxy: { ...s.proxy, ...patch } })),
  setUseMirrors: (useMirrors) =>
    set((s) => ({ useMirrors, mirrors: { ...s.mirrors, use_mirrors: useMirrors } })),
  setExperience: (patch) =>
    set((s) => {
      const experience = { ...s.experience, ...patch };
      const imeTouched =
        s.imeTouched ||
        patch.ime_preset !== undefined ||
        patch.shuangpin_schema !== undefined;
      let software = s.software;
      if (patch.default_browser && patch.default_browser !== "auto") {
        const browserApp = patch.default_browser;
        if (!s.software.curated_ids.includes(browserApp)) {
          software = {
            ...s.software,
            preset_ids: [],
            curated_ids: [...s.software.curated_ids, browserApp],
          };
        }
      }
      return { experience, software, imeTouched };
    }),

  applyPersonaPreset: (presetId) => {
    const preset = PERSONA_PRESETS.find((p) => p.id === presetId);
    if (!preset) return;
    // Strictly decoupled Look & Feel preset: NEVER overwrites Step 2 apps, browser, or capability stack!
    set((s) => ({
      experience: {
        ...s.experience,
        ...preset.experience,
      },
    }));
    announceStatus(`Applied look & feel preset: ${preset.enName}`);
  },

  togglePreset: (presetId) =>
    set((s) => {
      const preset = s.catalog.curated_presets.find((p) => p.id === presetId);
      if (!preset) return s;
      const allSelected =
        preset.curated_ids.every((id) => s.software.curated_ids.includes(id)) &&
        preset.flatpak_ids.every((id) => s.software.flatpak_ids.includes(id));
      const curated = allSelected
        ? s.software.curated_ids.filter((id) => !preset.curated_ids.includes(id))
        : Array.from(new Set([...s.software.curated_ids, ...preset.curated_ids]));
      const flatpaks = allSelected
        ? s.software.flatpak_ids.filter((id) => !preset.flatpak_ids.includes(id))
        : Array.from(new Set([...s.software.flatpak_ids, ...preset.flatpak_ids]));
      return {
        software: { preset_ids: [], curated_ids: curated, flatpak_ids: flatpaks },
        experience:
          !allSelected && preset.enables_gaming_ready
            ? { ...s.experience, gaming_ready: true }
            : s.experience,
      };
    }),

  toggleCuratedApp: (appId) =>
    set((s) => {
      const { curatedToFlatpak } = buildCuratedFlatpakMap(s.catalog, s.distroId);
      const mappedFlatpak = curatedToFlatpak.get(appId);
      const removing =
        s.software.curated_ids.includes(appId) ||
        (mappedFlatpak ? s.software.flatpak_ids.includes(mappedFlatpak) : false);
      const resetBrowser = removing && s.experience.default_browser === appId;
      return {
        software: {
          ...s.software,
          preset_ids: [],
          curated_ids: removing
            ? s.software.curated_ids.filter((id) => id !== appId)
            : [...s.software.curated_ids, appId],
          flatpak_ids: mappedFlatpak
            ? s.software.flatpak_ids.filter((id) => id !== mappedFlatpak)
            : s.software.flatpak_ids,
        },
        ...(resetBrowser
          ? { experience: { ...s.experience, default_browser: "auto" } }
          : {}),
      };
    }),

  toggleFlatpakApp: (appId) =>
    set((s) => {
      const { flatpakToCurated } = buildCuratedFlatpakMap(s.catalog, s.distroId);
      const mappedCurated = flatpakToCurated.get(appId);
      if (mappedCurated) {
        const removing =
          s.software.flatpak_ids.includes(appId) ||
          s.software.curated_ids.includes(mappedCurated);
        const resetBrowser = removing && s.experience.default_browser === mappedCurated;
        return {
          software: {
            ...s.software,
            preset_ids: [],
            curated_ids: removing
              ? s.software.curated_ids.filter((id) => id !== mappedCurated)
              : [...s.software.curated_ids, mappedCurated],
            flatpak_ids: s.software.flatpak_ids.filter((id) => id !== appId),
          },
          ...(resetBrowser
            ? { experience: { ...s.experience, default_browser: "auto" } }
            : {}),
        };
      }
      return {
        software: {
          ...s.software,
          preset_ids: [],
          flatpak_ids: s.software.flatpak_ids.includes(appId)
            ? s.software.flatpak_ids.filter((id) => id !== appId)
            : [...s.software.flatpak_ids, appId],
        },
      };
    }),

  clearSelectedApps: () =>
    set((s) => ({
      software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
      experience:
        s.experience.default_browser && s.experience.default_browser !== "auto"
          ? { ...s.experience, default_browser: "auto" }
          : s.experience,
    })),

  setOutputMode: (mode) => {
    const prev = get();
    const wasL2g = prev.output.mode === "linux_to_go";
    const switchingToL2g = mode === "linux_to_go";
    let nextAllowFixed = prev.allowFixedUsb;
    let nextAllowFixedBefore = prev.allowFixedUsbBeforeL2g;
    if (switchingToL2g && !wasL2g) {
      nextAllowFixedBefore = prev.allowFixedUsb;
      nextAllowFixed = true;
    } else if (!switchingToL2g && wasL2g) {
      nextAllowFixed = prev.allowFixedUsbBeforeL2g ?? false;
      nextAllowFixedBefore = null;
    }
    const fixedChanged = nextAllowFixed !== prev.allowFixedUsb;
    const isPrimary =
      mode === "usb_uefi" || mode === "linux_to_go" || mode === "raw_iso_pass_through";
    set((s) => ({
      output: {
        ...s.output,
        mode,
        iso_source:
          mode === "raw_iso_pass_through"
            ? { ...s.output.iso_source, kind: "local" }
            : s.output.mode === "raw_iso_pass_through" && !s.output.iso_source.local_path?.trim()
              ? { kind: "download", local_path: null }
              : s.output.iso_source,
      },
      ...(isPrimary ? { lastPrimaryMode: mode } : {}),
      allowFixedUsb: nextAllowFixed,
      allowFixedUsbBeforeL2g: nextAllowFixedBefore,
      outputPath: buildDefaultOutputPath(
        s.hostInfo?.default_output_dir,
        s.distroId,
        mode,
      ),
      step:
        mode === "raw_iso_pass_through" && (s.step === "apps" || s.step === "account")
          ? "flash"
          : s.step,
      buildError: null,
      buildResult: null,
    }));
    if (fixedChanged && prev.isTauri) {
      void get().refreshUsbDisks(nextAllowFixed);
    }
  },

  setOutput: (patch) => {
    set((s) => {
      const output = { ...s.output, ...patch };
      if (patch.bundle_offline_packages !== undefined) {
        savePreferences({
          uiLang: s.uiLang,
          theme: s.themePreference,
          bundleOfflinePackages: output.bundle_offline_packages,
        });
      }
      return { output };
    });
    if (patch.bundle_offline_packages !== undefined && get().isTauri) {
      void get().refreshPreflight();
    }
  },

  setOutputPath: (outputPath) => set({ outputPath }),
  setAllowFixedUsb: (allowFixedUsb) => {
    set({ allowFixedUsb });
    void get().refreshUsbDisks(allowFixedUsb);
  },
  setSkipLocalChecksum: (skipLocalChecksum) => set({ skipLocalChecksum }),
  setRawIsoExpectedSha256: (rawIsoExpectedSha256) => set({ rawIsoExpectedSha256 }),

  applyRecipe: (recipe) => {
    set((s) => ({
      ...mergeRecipeIntoState(s, recipe),
      ...(recipe.experience.ime_preset && recipe.experience.ime_preset !== "none"
        ? { imeTouched: true }
        : {}),
    }));
    if (recipe.experience.togo_nvidia_open && get().output.mode !== "linux_to_go") {
      get().setOutputMode("linux_to_go");
    }
    announceStatus(`Applied recipe: ${recipe.name ?? recipe.distro_id}`);
  },

  importRecipeText: async (raw) => {
    const rec = await gflApi.importRecipe(raw);
    get().applyRecipe(rec);
    return rec;
  },

  getAccountErrors: () => {
    const s = get();
    return validateAccountFields(
      {
        displayName: s.displayName,
        username: s.username,
        plainPassword: s.plainPassword,
        confirmPassword: s.confirmPassword,
        hostname: s.hostname,
        autoLogin: s.autoLogin,
        safetyMode: s.output.mode === "linux_to_go" ? "interactive_storage" : s.safetyMode,
        timezone: s.localization.timezone,
        keyboardVariant: s.localization.keyboard_variant,
        wifi: s.wifi,
        proxy: s.proxy,
        sshAuthorizedKeys: parseSshAuthorizedKeysInput(s.sshKeysInput),
        gitName: s.gitName,
        gitEmail: s.gitEmail,
      },
      s.t.validation,
    );
  },

  assembleIntent: (passwordSha512) => assembleIntentFromState(get(), passwordSha512),

  buildPreviewIntent: () => get().assembleIntent(PREVIEW_PLACEHOLDER_HASH),
}));
