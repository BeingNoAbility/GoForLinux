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
import { importRecipeTextOrShare } from "../lib/recipe";
import { applyThemeToDocument, resolveTheme, type ThemePreference } from "../lib/theme";
import { parseSshAuthorizedKeysInput, validateAccountFields } from "../lib/validation";
import { announceStatus } from "../components/ui/LiveRegion";
import {
  BUNDLED_CATALOG,
  DEFAULT_DISTRO_ID,
  PREVIEW_PLACEHOLDER_HASH,
  assembleIntentFromState,
  buildDefaultOutputPath,
  computePipelineProgress,
  defaultIme,
  deriveUsername,
  estimateVaultBytes,
  isCjkLocale,
  mergeRecipeIntoState,
  type AppState,
  type StepId,
  type TargetPcScope,
} from "./appTypes";

export { BUNDLED_CATALOG, type AppState, type StepId, type TargetPcScope };

const savedPrefs = loadSavedPreferences();
const initialLang: UiLang =
  savedPrefs?.uiLang ??
  (typeof navigator !== "undefined" ? detectBrowserUiLang(navigator.language) : "en");
const initialTheme: ThemePreference = savedPrefs?.theme ?? "system";
let langSeq = 0;
let flathubSeq = 0;

export const useAppStore = create<AppState>((set, get) => ({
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
    ime_preset: initialLang === "zh-CN" ? "pinyin" : "none",
    cjk_font_tuning: initialLang === "zh-CN",
    auto_gpu_driver: true,
    multimedia_codecs: true,
    gaming_ready: false,
    windows_like_desktop: true,
    zero_snap_experience: true,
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
  },
  outputPath: `${DEFAULT_DISTRO_ID}-usb.img`,
  allowFixedUsb: false,
  skipLocalChecksum: false,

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

  building: false,
  cancelling: false,
  restoringUsb: false,
  pipelineEvents: [],
  progressPct: 0,
  buildError: null,
  buildResult: null,
  restoreError: null,
  restoreResult: null,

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
  setLocalization: (patch) =>
    set((s) => {
      const localization = { ...s.localization, ...patch };
      const experience =
        patch.locale !== undefined
          ? {
              ...s.experience,
              ime_preset: defaultIme(localization.locale),
              cjk_font_tuning: isCjkLocale(localization.locale),
            }
          : s.experience;
      return { localization, experience };
    }),
  setWifi: (wifi) => set({ wifi }),
  setProxy: (patch) => set((s) => ({ proxy: { ...s.proxy, ...patch } })),
  setUseMirrors: (useMirrors) =>
    set((s) => ({ useMirrors, mirrors: { ...s.mirrors, use_mirrors: useMirrors } })),
  setExperience: (patch) => set((s) => ({ experience: { ...s.experience, ...patch } })),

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
    set((s) => ({
      software: {
        ...s.software,
        preset_ids: [],
        curated_ids: s.software.curated_ids.includes(appId)
          ? s.software.curated_ids.filter((id) => id !== appId)
          : [...s.software.curated_ids, appId],
      },
    })),

  toggleFlatpakApp: (appId) =>
    set((s) => ({
      software: {
        ...s.software,
        preset_ids: [],
        flatpak_ids: s.software.flatpak_ids.includes(appId)
          ? s.software.flatpak_ids.filter((id) => id !== appId)
          : [...s.software.flatpak_ids, appId],
      },
    })),

  clearSelectedApps: () =>
    set({ software: { preset_ids: [], curated_ids: [], flatpak_ids: [] } }),

  setOutputMode: (mode) =>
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
    })),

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

  applyRecipe: (recipe) => {
    set((s) => mergeRecipeIntoState(s, recipe));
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
        safetyMode: s.safetyMode,
        timezone: s.localization.timezone,
        keyboardVariant: s.localization.keyboard_variant,
        wifi: s.wifi,
        proxy: s.proxy,
        sshAuthorizedKeys: parseSshAuthorizedKeysInput(s.sshKeysInput),
      },
      s.t.validation,
    );
  },

  assembleIntent: (passwordSha512) => assembleIntentFromState(get(), passwordSha512),

  buildPreviewIntent: () => get().assembleIntent(PREVIEW_PLACEHOLDER_HASH),

  startBuild: async () => {
    const s = get();
    if (s.building) return;
    set({
      building: true,
      cancelling: false,
      buildError: null,
      buildResult: null,
      pipelineEvents: [],
      progressPct: 0,
    });
    try {
      const isRaw = s.output.mode === "raw_iso_pass_through";
      const hash = isRaw
        ? PREVIEW_PLACEHOLDER_HASH
        : await gflApi.hashPassword(s.plainPassword);
      const intent = get().assembleIntent(hash);
      const disk = s.usbDisks.find((d) => d.disk_id === s.output.target_disk_id);
      const needsPath =
        s.output.mode === "virtual_usb_image" || s.output.mode === "vm_seed";
      const result = await gflApi.executeBuild(
        {
          intent,
          output_path: needsPath ? s.outputPath : null,
          allow_fixed_usb: s.allowFixedUsb,
          expected_disk_size: disk?.size_bytes ?? null,
          expected_disk_serial: disk?.serial ?? null,
          skip_local_checksum: s.skipLocalChecksum,
          secrets_passphrase: isRaw ? null : s.plainPassword || null,
        },
        (ev) =>
          set((prev) => ({
            pipelineEvents: [...prev.pipelineEvents.slice(-24), ev],
            progressPct: computePipelineProgress(ev, prev.progressPct),
          })),
      );
      set({ buildResult: result, progressPct: 100 });
      announceStatus(result.summary);
      void get().refreshCaches();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      set({ buildError: msg });
      announceStatus(msg, "assertive");
    } finally {
      set({ building: false, cancelling: false });
    }
  },

  cancelBuild: async () => {
    set({ cancelling: true });
    try {
      await gflApi.cancelBuild();
    } catch {
      // Ignore cancel IPC error
    }
  },

  restoreUsb: async (diskId, label) => {
    const s = get();
    const disk = s.usbDisks.find((d) => d.disk_id === diskId);
    set({ restoringUsb: true, restoreError: null, restoreResult: null });
    try {
      const res = await gflApi.restoreUsbDisk({
        disk_id: diskId,
        label: label.trim().toUpperCase().slice(0, 11) || "USB_DRIVE",
        allow_fixed_usb: s.allowFixedUsb,
        expected_disk_size: disk?.size_bytes ?? null,
        expected_disk_serial: disk?.serial ?? null,
      });
      set({ restoreResult: res });
      await get().refreshUsbDisks();
    } catch (e) {
      set({ restoreError: e instanceof Error ? e.message : String(e) });
    } finally {
      set({ restoringUsb: false });
    }
  },
}));
