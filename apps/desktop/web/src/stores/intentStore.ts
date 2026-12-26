import { create } from "zustand";
import {
  CURATED_NATIVE_META,
  PRESET_FLATPAK_SEEDS,
  resolveSeedText,
} from "../data/presetFlatpakSeeds";
import { gflApi } from "../lib/ipc";
import {
  recommendConfigForPurpose,
  type GuidedPurposeId,
} from "../lib/guidedRecommendations";
import {
  clearSavedPreferences,
  loadSavedPreferences,
  savePreferences,
} from "../lib/preferences";
import { hasRecipeParamInLocation, validateRecipe } from "../lib/recipe";
import {
  applyPresetMasterToggle,
  applySingleAppToggle,
  materializeSoftwareSelection,
  type SoftwareAttribution,
} from "../lib/softwareModel";
import {
  RESERVED_USERNAMES,
  isHostOnlyProxyUrl,
  isValidProxyUrl,
  parseSshAuthorizedKeysInput,
  type WorkbenchSection,
} from "../lib/validation";
import type {
  ExperienceConfig,
  FieldValidationError,
  FlathubAppCard,
  GflRecipe,
  ImePreset,
  LocalizationConfig,
  OutputConfig,
  OutputMode,
  ProxyConfig,
  RecipeExportResponse,
  RegionProfile,
  RemoteCatalog,
  SafetyMode,
  SoftwareSelection,
  UserIntent,
  WifiConfig,
} from "../types/gfl";
import { useBuildStore } from "./buildStore";
import { BUNDLED_CATALOG, useEnvStore } from "./envStore";
import { useHardwareStore } from "./hardwareStore";

export interface ActiveRecipeBanner {
  title: string;
  distroName: string;
  itemCount: number;
}

export type FileOutputMode = Exclude<OutputMode, "usb_uefi" | "linux_to_go">;

export const DEFAULT_PROXY: ProxyConfig = {
  mode: "none",
  http_url: null,
  https_url: null,
  no_proxy: "localhost,127.0.0.1,::1",
  apply_to_target: false,
};

export const PREVIEW_UNSET_PASSWORD_SENTINEL =
  "$6$rounds=5000$PASSWORD.NOT.SET$" + "0".repeat(86);

/** Mirrors Rust `gfl_schema::is_cjk_locale` (`zh_*`, `ja_*`, `ko_*`). */
export function isCjkLocale(posixLocale: string): boolean {
  const lower = posixLocale.trim().toLowerCase();
  return (
    lower.startsWith("zh_") ||
    lower.startsWith("zh-") ||
    lower.startsWith("ja_") ||
    lower.startsWith("ja-") ||
    lower.startsWith("ko_") ||
    lower.startsWith("ko-")
  );
}

/**
 * Mirrors Rust `gfl_schema::ImePreset::default_for_locale`:
 * derives the default input method purely from target system locale, never from download mirrors.
 */
export function defaultImeForLocale(posixLocale: string): ImePreset {
  const lower = posixLocale.trim().toLowerCase();
  if (lower.startsWith("zh_") || lower.startsWith("zh-")) {
    return "pinyin";
  }
  if (lower.startsWith("ja_") || lower.startsWith("ja-")) {
    return "mozc";
  }
  if (lower.startsWith("ko_") || lower.startsWith("ko-")) {
    return "hangul";
  }
  return "none";
}

export function defaultOutputPathsForDistro(
  distroId: string,
): Record<FileOutputMode, string> {
  return {
    virtual_usb_image: `${distroId}-usb.img`,
    vm_seed: `${distroId}-seed.iso`,
    ventoy_bundle: "ventoy-bundle",
  };
}

function deriveUsername(displayName: string): string {
  if (!displayName.trim()) {
    return "";
  }
  const ascii = displayName
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "")
    .replace(/^[^a-z]+/, "")
    .slice(0, 20);
  if (!ascii || RESERVED_USERNAMES.has(ascii)) {
    return "linuxuser";
  }
  return ascii;
}

export function buildRecipeBanner(
  recipe: GflRecipe,
  materializedSw: SoftwareSelection,
  cat: RemoteCatalog | null,
): ActiveRecipeBanner {
  const distroName =
    cat?.distros.find((d) => d.id === recipe.distro_id)?.name ??
    recipe.distro_id;
  const itemCount =
    materializedSw.curated_ids.length + materializedSw.flatpak_ids.length;
  return {
    title: recipe.name?.trim() || distroName,
    distroName,
    itemCount,
  };
}

function isAnyBusy(): boolean {
  const b = useBuildStore.getState();
  const h = useHardwareStore.getState();
  return b.building || b.restoringUsb || h.benchmarkingDiskId !== null;
}

function loadInitialSaved() {
  if (
    typeof window !== "undefined" &&
    hasRecipeParamInLocation(window.location.hash, window.location.search)
  ) {
    return null;
  }
  return loadSavedPreferences();
}

const INITIAL_SAVED = loadInitialSaved();
const INITIAL_DISTRO =
  INITIAL_SAVED?.distroId &&
  BUNDLED_CATALOG.distros.some((d) => d.id === INITIAL_SAVED.distroId)
    ? INITIAL_SAVED.distroId
    : "ubuntu-26.04-lts-desktop";

const INITIAL_SW = materializeSoftwareSelection(
  INITIAL_SAVED?.software ?? {
    preset_ids: ["everyday"],
    curated_ids: [],
    flatpak_ids: [],
  },
  INITIAL_SAVED?.experience?.gaming_ready ?? false,
  INITIAL_SAVED?.localization?.region_profile ?? "global",
  BUNDLED_CATALOG,
);

function resolveAppDisplayName(id: string): string {
  const { uiLang, catalog } = useEnvStore.getState();
  const { knownFlatpaks } = useHardwareStore.getState();
  const nativeMeta = CURATED_NATIVE_META[id];
  if (nativeMeta) {
    return resolveSeedText(nativeMeta.shortName, uiLang);
  }
  const curated = catalog?.curated_apps.find((a) => a.id === id);
  if (curated) return curated.name;
  const seed = PRESET_FLATPAK_SEEDS[id];
  if (seed) {
    return uiLang === "en"
      ? seed.name
      : resolveSeedText(seed.shortName, uiLang, seed.name);
  }
  return knownFlatpaks[id]?.name ?? id;
}

export interface IntentState {
  section: WorkbenchSection;
  pendingFocusDomId: string | null;
  regionTouched: boolean;
  distroTouched: boolean;
  outputModeTouched: boolean;

  distroId: string;
  safetyMode: SafetyMode;
  includeLiveEntry: boolean;

  displayName: string;
  username: string;
  usernameTouched: boolean;
  plainPassword: string;
  confirmPassword: string;
  hostname: string;
  hostnameTouched: boolean;
  preferredAutoLogin: boolean;
  sshKeysInput: string;
  enableSshServer: boolean;

  localization: LocalizationConfig;
  localeTouched: boolean;
  imeTouched: boolean;
  timezoneTouched: boolean;
  keyboardTouched: boolean;

  wifi: WifiConfig | null;
  proxy: ProxyConfig;
  useMirrors: boolean;
  githubMirror: string | null;

  experience: ExperienceConfig;
  gamingReadyTouchedManually: boolean;
  pendingRecipeDotfilesRepo: string | null;
  allowPendingRecipeDotfiles: boolean;

  software: SoftwareSelection;
  softwareAttribution: SoftwareAttribution;
  softwareTouched: boolean;
  preservedAppsNotice: string[];

  output: OutputConfig;
  targetPcScope: "this_pc" | "other_pc";
  outputPaths: Record<FileOutputMode, string>;
  outputPathsTouched: Record<FileOutputMode, boolean>;
  ventoyImagePath: string | null;
  copyIsoToVentoy: boolean;
  replaceVentoyTemplates: boolean;

  activeRecipeBanner: ActiveRecipeBanner | null;
  recipeToast: string | null;
  touchedFields: Record<string, boolean>;
  submitAttempted: boolean;
  backendErrors: Record<string, string>;

  setSection: (s: WorkbenchSection) => void;
  clearPendingFocus: () => void;
  jumpToField: (section: WorkbenchSection, domId?: string) => void;
  setDistroId: (id: string) => void;
  applyGuidedPurpose: (purpose: GuidedPurposeId) => void;
  setSafetyMode: (mode: SafetyMode) => void;
  setIncludeLiveEntry: (v: boolean) => void;
  setDisplayName: (name: string) => void;
  setUsername: (u: string) => void;
  setPlainPassword: (p: string) => void;
  setConfirmPassword: (p: string) => void;
  setHostname: (h: string) => void;
  setAutoLogin: (v: boolean) => void;
  setSshKeysInput: (v: string) => void;
  setEnableSshServer: (v: boolean) => void;
  setLocalization: (patch: Partial<LocalizationConfig>) => void;
  switchRegion: (region: RegionProfile) => void;
  resetEnvironmentToHostDefaults: () => void;
  setWifi: (w: WifiConfig | null) => void;
  setProxy: (patch: Partial<ProxyConfig>) => void;
  setUseMirrors: (v: boolean) => void;
  setGithubMirror: (v: string | null) => void;
  setExperience: (patch: Partial<ExperienceConfig>) => void;
  toggleGamingReadyExplicit: (next?: boolean) => void;
  setAllowPendingRecipeDotfiles: (allow: boolean) => void;
  dismissPreservedAppsNotice: () => void;
  togglePreset: (presetId: string) => void;
  toggleCuratedApp: (appId: string, viaPresetId?: string) => void;
  toggleFlatpakApp: (
    item: FlathubAppCard | string,
    viaPresetId?: string,
  ) => void;
  clearAllSelectedApps: () => void;
  setOutput: (patch: Partial<OutputConfig>) => void;
  setTargetPcScope: (scope: "this_pc" | "other_pc") => void;
  setOutputPath: (p: string) => void;
  setVentoyImagePath: (p: string | null) => void;
  setCopyIsoToVentoy: (v: boolean) => void;
  setReplaceVentoyTemplates: (v: boolean) => void;
  dismissRecipeBanner: () => void;
  setRecipeToast: (msg: string | null) => void;
  markFieldTouched: (field: string) => void;
  markSubmitAttempted: () => void;
  setBackendErrors: (errors: Record<string, string>) => void;
  clearBackendError: (field: string) => void;
  applyRecipe: (recipe: GflRecipe, catalogOverride?: RemoteCatalog | null) => void;
  assembleIntentWithHash: (passwordSha512: string) => UserIntent;
  buildMaterializedIntent: () => Promise<UserIntent>;
  buildPreviewIntent: () => Promise<{
    intent: UserIntent;
    usedPlaceholderPassword: boolean;
  }>;
  exportCurrentRecipe: (
    name?: string,
    description?: string,
  ) => Promise<RecipeExportResponse>;
  importRecipeFromInput: (rawInput: string) => Promise<GflRecipe>;
  resetSavedPreferences: () => void;
  syncUsbTargetSelection: (disks: { disk_id: string; removable?: boolean }[]) => void;
  syncVentoyTargetDefaults: (
    firstTarget: { root_path: string; matching_isos: string[] } | undefined,
  ) => void;
  applyBackendFieldErrors: (errs: FieldValidationError[]) => string;
}

export const useIntentStore = create<IntentState>((set, get) => ({
  section: "system",
  pendingFocusDomId: null,
  regionTouched: INITIAL_SAVED?.regionTouched ?? false,
  distroTouched: Boolean(INITIAL_SAVED?.distroId),
  outputModeTouched: false,

  distroId: INITIAL_DISTRO,
  safetyMode: "interactive_storage",
  includeLiveEntry: INITIAL_SAVED?.includeLiveEntry ?? true,

  displayName: INITIAL_SAVED?.displayName ?? "",
  username: INITIAL_SAVED?.username ?? "",
  usernameTouched: INITIAL_SAVED?.usernameTouched ?? false,
  plainPassword: "",
  confirmPassword: "",
  hostname: INITIAL_SAVED?.hostname ?? "",
  hostnameTouched: INITIAL_SAVED?.hostnameTouched ?? false,
  preferredAutoLogin: INITIAL_SAVED?.preferredAutoLogin ?? true,
  sshKeysInput: "",
  enableSshServer: false,

  localization: INITIAL_SAVED?.localization ?? {
    locale: "en_US.UTF-8",
    timezone: "America/Los_Angeles",
    keyboard_layout: "us",
    keyboard_variant: null,
    region_profile: "global",
  },
  localeTouched: INITIAL_SAVED?.localeTouched ?? false,
  imeTouched: INITIAL_SAVED?.imeTouched ?? false,
  timezoneTouched: INITIAL_SAVED?.timezoneTouched ?? false,
  keyboardTouched: INITIAL_SAVED?.keyboardTouched ?? false,

  wifi: null,
  proxy: INITIAL_SAVED?.proxy ?? DEFAULT_PROXY,
  useMirrors: INITIAL_SAVED?.useMirrors ?? true,
  githubMirror: INITIAL_SAVED?.githubMirror ?? null,

  experience: INITIAL_SAVED?.experience
    ? {
        ...INITIAL_SAVED.experience,
        gaming_ready: INITIAL_SW.gamingReady,
      }
    : {
        ime_preset: "none",
        cjk_font_tuning: false,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: INITIAL_SW.gamingReady,
        windows_like_desktop: true,
      },
  gamingReadyTouchedManually: Boolean(INITIAL_SAVED?.experience?.gaming_ready),
  pendingRecipeDotfilesRepo: null,
  allowPendingRecipeDotfiles: false,

  software: INITIAL_SW.software,
  softwareAttribution: INITIAL_SW.attribution,
  softwareTouched: Boolean(INITIAL_SAVED?.software),
  preservedAppsNotice: [],

  output: {
    mode: "usb_uefi",
    iso_source: { kind: "download", local_path: null },
    target_disk_id: null,
    bundle_offline_packages: INITIAL_SAVED?.bundleOfflinePackages ?? false,
  },
  targetPcScope: "this_pc",
  outputPaths: defaultOutputPathsForDistro(INITIAL_DISTRO),
  outputPathsTouched: {
    virtual_usb_image: false,
    vm_seed: false,
    ventoy_bundle: false,
  },
  ventoyImagePath: null,
  copyIsoToVentoy: false,
  replaceVentoyTemplates: false,

  activeRecipeBanner: null,
  recipeToast: null,
  touchedFields: {},
  submitAttempted: false,
  backendErrors: {},

  setSection: (section) => set({ section }),
  clearPendingFocus: () => set({ pendingFocusDomId: null }),
  jumpToField: (section, domId) =>
    set({ section, pendingFocusDomId: domId ?? null }),

  clearBackendError: (field) =>
    set((prev) => {
      if (!(field in prev.backendErrors)) return prev;
      const copy = { ...prev.backendErrors };
      delete copy[field];
      return { backendErrors: copy };
    }),

  setBackendErrors: (backendErrors) => set({ backendErrors }),

  applyBackendFieldErrors: (errs) => {
    const mapped: Record<string, string> = {};
    for (const e of errs) {
      mapped[e.field] = e.reason;
    }
    set({ backendErrors: mapped });
    return errs.map((e) => `${e.field}: ${e.reason}`).join("; ");
  },

  setDistroId: (id) => {
    if (isAnyBusy()) return;
    const prev = get();
    const distroChanged = id !== prev.distroId;
    const defaults = defaultOutputPathsForDistro(id);

    useHardwareStore.getState().clearMirrorsAndSpeedtest();
    useHardwareStore.getState().invalidateIsoInspection();
    useHardwareStore.getState().invalidateToGoInspection();
    if (distroChanged) {
      useHardwareStore.getState().setSkipLocalChecksum(false);
    }
    useBuildStore.getState().clearBuildFeedback();

    set({
      distroTouched: true,
      distroId: id,
      ...(distroChanged ? { activeRecipeBanner: null } : {}),
      ventoyImagePath: null,
      outputPaths: {
        virtual_usb_image: prev.outputPathsTouched.virtual_usb_image
          ? prev.outputPaths.virtual_usb_image
          : defaults.virtual_usb_image,
        vm_seed: prev.outputPathsTouched.vm_seed
          ? prev.outputPaths.vm_seed
          : defaults.vm_seed,
        ventoy_bundle: prev.outputPathsTouched.ventoy_bundle
          ? prev.outputPaths.ventoy_bundle
          : defaults.ventoy_bundle,
      },
    });

    if (useEnvStore.getState().isTauri) {
      void useHardwareStore
        .getState()
        .refreshVentoyTargets(id, null)
        .then((targets) => get().syncVentoyTargetDefaults(targets[0]));
    }
    void useHardwareStore
      .getState()
      .runSpeedtestFor(
        id,
        prev.localization.region_profile,
        prev.localization.timezone,
        prev.proxy,
        prev.useMirrors,
      );
  },

  applyGuidedPurpose: (purpose) => {
    if (isAnyBusy()) return;
    const prev = get();
    const env = useEnvStore.getState();
    env.setGuidedPurpose(purpose);

    if (purpose === "custom") {
      return;
    }

    const rec = recommendConfigForPurpose(purpose, {
      region: prev.localization.region_profile,
      locale: prev.localization.locale,
      hostPreflight: env.hostPreflight,
      catalog: env.catalog,
      currentDistroId: prev.distroId,
    });

    if (rec.distroId !== prev.distroId) {
      get().setDistroId(rec.distroId);
    }

    const afterDistro = get();
    // Preserve any apps the user explicitly hand-picked while swapping preset recommendations.
    const manualCurated = afterDistro.software.curated_ids.filter((id) =>
      afterDistro.softwareAttribution.curatedSources[id]?.includes("manual"),
    );
    const manualFlatpaks = afterDistro.software.flatpak_ids.filter((id) =>
      afterDistro.softwareAttribution.flatpakSources[id]?.includes("manual"),
    );

    const materialized = materializeSoftwareSelection(
      {
        preset_ids: rec.presetIds,
        curated_ids: Array.from(
          new Set([...rec.extraCuratedIds, ...manualCurated]),
        ),
        flatpak_ids: manualFlatpaks,
      },
      Boolean(rec.experiencePatch.gaming_ready),
      afterDistro.localization.region_profile,
      env.catalog,
    );

    const curatedSources = { ...materialized.attribution.curatedSources };
    const flatpakSources = { ...materialized.attribution.flatpakSources };
    const manualCuratedSet = new Set(manualCurated);
    for (const extraId of rec.extraCuratedIds) {
      if (!manualCuratedSet.has(extraId)) {
        const cur = curatedSources[extraId] ?? [];
        const withoutManual = cur.filter((s) => s !== "manual");
        const guidedTag = `guided:${purpose}`;
        curatedSources[extraId] = withoutManual.includes(guidedTag)
          ? withoutManual
          : [...withoutManual, guidedTag];
      }
    }
    for (const cid of manualCurated) {
      if (materialized.software.curated_ids.includes(cid)) {
        const cur = curatedSources[cid] ?? [];
        if (!cur.includes("manual")) {
          curatedSources[cid] = [...cur, "manual"];
        }
      }
    }
    for (const fid of manualFlatpaks) {
      if (materialized.software.flatpak_ids.includes(fid)) {
        const cur = flatpakSources[fid] ?? [];
        if (!cur.includes("manual")) {
          flatpakSources[fid] = [...cur, "manual"];
        }
      }
    }

    set({
      experience: {
        ...afterDistro.experience,
        ...rec.experiencePatch,
        gaming_ready: materialized.gamingReady,
      },
      gamingReadyTouchedManually: Boolean(rec.experiencePatch.gaming_ready),
      software: materialized.software,
      softwareAttribution: { curatedSources, flatpakSources },
      preservedAppsNotice: [],
    });
  },

  setSafetyMode: (safetyMode) => {
    if (isAnyBusy()) return;
    set({ safetyMode });
  },

  setIncludeLiveEntry: (includeLiveEntry) => {
    if (isAnyBusy()) return;
    set({ includeLiveEntry });
  },

  setDisplayName: (displayName) => {
    if (isAnyBusy()) return;
    const prev = get();
    const derived = deriveUsername(displayName);
    const nextErrors = { ...prev.backendErrors };
    delete nextErrors["identity.display_name"];
    set({
      displayName,
      backendErrors: nextErrors,
      ...(prev.usernameTouched ? {} : { username: derived }),
      ...(prev.hostnameTouched
        ? {}
        : { hostname: derived ? `${derived}-pc` : "" }),
    });
  },

  setUsername: (username) => {
    if (isAnyBusy()) return;
    const prev = get();
    const nextErrors = { ...prev.backendErrors };
    delete nextErrors["identity.username"];
    const cleanHost = username.replace(/_/g, "-").replace(/^-+|-+$/g, "");
    set({
      username,
      usernameTouched: true,
      backendErrors: nextErrors,
      ...(!prev.hostnameTouched &&
      cleanHost &&
      /^[a-z0-9-]+$/.test(cleanHost)
        ? { hostname: `${cleanHost}-pc` }
        : {}),
    });
  },

  setPlainPassword: (plainPassword) => {
    if (isAnyBusy()) return;
    get().clearBackendError("password");
    set({ plainPassword });
  },

  setConfirmPassword: (confirmPassword) => {
    if (isAnyBusy()) return;
    get().clearBackendError("password.confirm");
    set({ confirmPassword });
  },

  setHostname: (hostname) => {
    if (isAnyBusy()) return;
    get().clearBackendError("identity.hostname");
    set({ hostname, hostnameTouched: true });
  },

  setAutoLogin: (preferredAutoLogin) => {
    if (isAnyBusy()) return;
    set({ preferredAutoLogin });
  },

  setSshKeysInput: (sshKeysInput) => {
    if (isAnyBusy()) return;
    get().clearBackendError("identity.ssh_authorized_keys");
    set({ sshKeysInput });
  },

  setEnableSshServer: (enableSshServer) => {
    if (isAnyBusy()) return;
    set({ enableSshServer });
  },

  setLocalization: (patch) => {
    if (isAnyBusy()) return;
    const prev = get();
    const nextErrors = { ...prev.backendErrors };
    if (patch.timezone !== undefined) delete nextErrors["localization.timezone"];
    if (patch.keyboard_variant !== undefined) {
      delete nextErrors["localization.keyboard_variant"];
    }
    const nextLoc = { ...prev.localization, ...patch };
    const localeChanged =
      patch.locale !== undefined && patch.locale !== prev.localization.locale;
    let nextExperience = prev.experience;
    if (localeChanged && !prev.imeTouched) {
      const derivedIme = defaultImeForLocale(nextLoc.locale);
      nextExperience = {
        ...prev.experience,
        ime_preset: derivedIme,
        cjk_font_tuning: isCjkLocale(nextLoc.locale) || derivedIme !== "none",
      };
    } else if (localeChanged && isCjkLocale(nextLoc.locale)) {
      nextExperience = {
        ...prev.experience,
        cjk_font_tuning: true,
      };
    }
    set({
      localization: nextLoc,
      experience: nextExperience,
      localeTouched: patch.locale !== undefined ? true : prev.localeTouched,
      timezoneTouched:
        patch.timezone !== undefined ? true : prev.timezoneTouched,
      keyboardTouched:
        patch.keyboard_layout !== undefined ||
        patch.keyboard_variant !== undefined
          ? true
          : prev.keyboardTouched,
      regionTouched:
        patch.region_profile !== undefined ? true : prev.regionTouched,
      backendErrors: nextErrors,
    });
    if (
      patch.timezone !== undefined &&
      patch.timezone !== prev.localization.timezone &&
      nextLoc.region_profile === "global" &&
      prev.useMirrors
    ) {
      useHardwareStore.getState().clearMirrorsAndSpeedtest();
      void useHardwareStore
        .getState()
        .runSpeedtestFor(
          prev.distroId,
          nextLoc.region_profile,
          nextLoc.timezone,
          prev.proxy,
          true,
        );
    }
  },

  switchRegion: (region) => {
    if (isAnyBusy()) return;
    const prev = get();
    // Download mirror region is strictly decoupled from system language, IME, keyboard, and software!
    set({
      regionTouched: true,
      localization: {
        ...prev.localization,
        region_profile: region,
      },
    });
    if (prev.useMirrors) {
      useHardwareStore.getState().clearMirrorsAndSpeedtest();
      void useHardwareStore
        .getState()
        .runSpeedtestFor(
          prev.distroId,
          region,
          prev.localization.timezone,
          prev.proxy,
          true,
        );
    }
  },

  resetEnvironmentToHostDefaults: () => {
    if (isAnyBusy()) return;
    const prev = get();
    const { hostInfo } = useEnvStore.getState();
    if (!hostInfo) return;
    const nextLocale = hostInfo.posix_locale;
    const nextRegion = hostInfo.region_profile;
    const nextTz = hostInfo.timezone;
    const nextIme = defaultImeForLocale(nextLocale);
    const nextCjk = isCjkLocale(nextLocale) || nextIme !== "none";
    const nextErrors = { ...prev.backendErrors };
    delete nextErrors["localization.timezone"];
    delete nextErrors["localization.keyboard_variant"];

    set({
      localization: {
        locale: nextLocale,
        timezone: nextTz,
        keyboard_layout: hostInfo.keyboard_layout,
        keyboard_variant: hostInfo.keyboard_variant,
        region_profile: nextRegion,
      },
      experience: {
        ...prev.experience,
        ime_preset: nextIme,
        cjk_font_tuning: nextCjk,
      },
      regionTouched: false,
      localeTouched: false,
      imeTouched: false,
      timezoneTouched: false,
      keyboardTouched: false,
      backendErrors: nextErrors,
    });

    if (prev.useMirrors) {
      useHardwareStore.getState().clearMirrorsAndSpeedtest();
      void useHardwareStore
        .getState()
        .runSpeedtestFor(prev.distroId, nextRegion, nextTz, prev.proxy, true);
    }
  },

  setWifi: (wifi) => {
    if (isAnyBusy()) return;
    const prev = get();
    const nextErrors = { ...prev.backendErrors };
    delete nextErrors["network.wifi.ssid"];
    delete nextErrors["network.wifi.psk"];
    set({ wifi, backendErrors: nextErrors });
  },

  setProxy: (patch) => {
    if (isAnyBusy()) return;
    const prev = get();
    const nextErrors = { ...prev.backendErrors };
    delete nextErrors["network.proxy"];
    delete nextErrors["network.proxy.no_proxy"];
    delete nextErrors["network.proxy.apply_to_target"];

    const nextProxy: ProxyConfig = { ...prev.proxy, ...patch };
    if (nextProxy.mode === "none") {
      nextProxy.apply_to_target = false;
    } else {
      const urls = [
        nextProxy.http_url?.trim() || "",
        nextProxy.https_url?.trim() || "",
      ].filter(Boolean);
      if (urls.some((u) => isValidProxyUrl(u) && isHostOnlyProxyUrl(u))) {
        nextProxy.apply_to_target = false;
      }
    }

    if (
      (patch.mode !== undefined ||
        patch.http_url !== undefined ||
        patch.https_url !== undefined ||
        patch.no_proxy !== undefined) &&
      useHardwareStore.getState().speedtestError
    ) {
      useHardwareStore.setState({ speedtestError: null });
    }
    set({ proxy: nextProxy, backendErrors: nextErrors });
  },

  setUseMirrors: (useMirrors) => {
    if (isAnyBusy()) return;
    const prev = get();
    set({ useMirrors });
    if (!useMirrors) {
      useHardwareStore.getState().clearMirrorsAndSpeedtest();
    } else {
      void useHardwareStore
        .getState()
        .runSpeedtestFor(
          prev.distroId,
          prev.localization.region_profile,
          prev.localization.timezone,
          prev.proxy,
          true,
        );
    }
  },

  setGithubMirror: (raw) => {
    if (isAnyBusy()) return;
    const prev = get();
    const nextErrors = { ...prev.backendErrors };
    delete nextErrors["network.github_mirror"];
    const next = raw && raw.trim().length > 0 ? raw : null;
    set({ githubMirror: next, backendErrors: nextErrors });
  },

  setExperience: (patch) => {
    if (isAnyBusy()) return;
    const prev = get();
    const nextErrors = { ...prev.backendErrors };
    let nextAllowPending = prev.allowPendingRecipeDotfiles;
    if (patch.dotfiles_repo !== undefined) {
      delete nextErrors["experience.dotfiles_repo"];
      if (
        prev.pendingRecipeDotfilesRepo &&
        (patch.dotfiles_repo ?? "").trim() !== prev.pendingRecipeDotfilesRepo
      ) {
        nextAllowPending = false;
      }
    }
    const nextExp: ExperienceConfig = { ...prev.experience, ...patch };
    if (
      patch.ime_preset !== undefined &&
      patch.cjk_font_tuning === undefined &&
      (patch.ime_preset !== "none" || isCjkLocale(prev.localization.locale))
    ) {
      nextExp.cjk_font_tuning = true;
    }
    set({
      experience: nextExp,
      imeTouched: patch.ime_preset !== undefined ? true : prev.imeTouched,
      gamingReadyTouchedManually:
        patch.gaming_ready !== undefined
          ? true
          : prev.gamingReadyTouchedManually,
      allowPendingRecipeDotfiles: nextAllowPending,
      backendErrors: nextErrors,
    });
  },

  toggleGamingReadyExplicit: (next) => {
    if (isAnyBusy()) return;
    set((prev) => ({
      gamingReadyTouchedManually: true,
      experience: {
        ...prev.experience,
        gaming_ready: next ?? !prev.experience.gaming_ready,
      },
    }));
  },

  setAllowPendingRecipeDotfiles: (allow) => {
    if (isAnyBusy()) return;
    const prev = get();
    const nextExp = { ...prev.experience };
    if (allow && prev.pendingRecipeDotfilesRepo) {
      nextExp.dotfiles_repo = prev.pendingRecipeDotfilesRepo;
    } else {
      delete nextExp.dotfiles_repo;
    }
    const nextErrors = { ...prev.backendErrors };
    delete nextErrors["experience.dotfiles_repo"];
    set({
      allowPendingRecipeDotfiles: allow,
      experience: nextExp,
      backendErrors: nextErrors,
    });
  },

  dismissPreservedAppsNotice: () => set({ preservedAppsNotice: [] }),

  togglePreset: (presetId) => {
    if (isAnyBusy()) return;
    const prev = get();
    const catalog = useEnvStore.getState().catalog;
    const visiblePresets = catalog?.curated_presets ?? [];
    const preset = visiblePresets.find((p) => p.id === presetId);
    if (!preset) return;

    const res = applyPresetMasterToggle({
      preset,
      allVisiblePresets: visiblePresets,
      software: prev.software,
      attribution: prev.softwareAttribution,
      gamingReady: prev.experience.gaming_ready,
      gamingReadyTouchedManually: prev.gamingReadyTouchedManually,
    });

    set({
      software: res.software,
      softwareAttribution: res.attribution,
      softwareTouched: true,
      experience:
        res.gamingReady !== prev.experience.gaming_ready
          ? { ...prev.experience, gaming_ready: res.gamingReady }
          : prev.experience,
      preservedAppsNotice: res.preservedAppIds.map((id) =>
        resolveAppDisplayName(id),
      ),
    });
  },

  toggleCuratedApp: (appId, viaPresetId) => {
    if (isAnyBusy()) return;
    const prev = get();
    const res = applySingleAppToggle({
      kind: "curated",
      appId,
      viaPresetId,
      software: prev.software,
      attribution: prev.softwareAttribution,
    });
    set({
      software: res.software,
      softwareAttribution: res.attribution,
      softwareTouched: true,
      preservedAppsNotice: [],
    });
  },

  toggleFlatpakApp: (item, viaPresetId) => {
    if (isAnyBusy()) return;
    const id = typeof item === "string" ? item : item.app_id;
    if (typeof item !== "string") {
      useHardwareStore.getState().registerFlatpakCards([item]);
    }
    const prev = get();
    const res = applySingleAppToggle({
      kind: "flatpak",
      appId: id,
      viaPresetId,
      software: prev.software,
      attribution: prev.softwareAttribution,
    });
    set({
      software: res.software,
      softwareAttribution: res.attribution,
      softwareTouched: true,
      preservedAppsNotice: [],
    });
  },

  clearAllSelectedApps: () => {
    if (isAnyBusy()) return;
    set((prev) => ({
      software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
      softwareAttribution: { curatedSources: {}, flatpakSources: {} },
      softwareTouched: true,
      preservedAppsNotice: [],
      experience: prev.gamingReadyTouchedManually
        ? prev.experience
        : { ...prev.experience, gaming_ready: false },
    }));
  },

  setOutput: (patch) => {
    if (isAnyBusy()) return;
    const prev = get();
    const isTauri = useEnvStore.getState().isTauri;
    const modeChanged = Boolean(patch.mode && patch.mode !== prev.output.mode);
    const diskChanged =
      patch.target_disk_id !== undefined &&
      patch.target_disk_id !== prev.output.target_disk_id;

    let nextIsoSource = patch.iso_source ?? prev.output.iso_source;
    if (
      modeChanged &&
      patch.iso_source === undefined &&
      prev.output.iso_source.kind === "local"
    ) {
      const lp = (prev.output.iso_source.local_path ?? "")
        .trim()
        .toLowerCase()
        .replace(/\.part[0-9]+$/, "");
      if (
        (patch.mode === "linux_to_go" && lp.endsWith(".iso")) ||
        (prev.output.mode === "linux_to_go" &&
          (lp.endsWith(".zst") || lp.endsWith(".raw") || lp.endsWith(".img")))
      ) {
        nextIsoSource = { kind: "download", local_path: null };
      }
    }

    // Pure state update first — zero side-effects inside state updater!
    set({
      outputModeTouched:
        patch.mode !== undefined ? true : prev.outputModeTouched,
      output: { ...prev.output, ...patch, iso_source: nextIsoSource },
    });

    // Side effects cleanly sequenced after state update
    if (modeChanged) {
      useBuildStore.getState().clearPipelineEvents();
    }
    if (modeChanged || diskChanged) {
      useHardwareStore.getState().setBenchmarkError(null);
      useBuildStore.getState().clearRestoreUsbStatus();
    }
    useBuildStore.setState({ buildResult: null, buildError: null });

    if (patch.mode === "ventoy_bundle" && isTauri) {
      void useHardwareStore
        .getState()
        .refreshVentoyTargets(prev.distroId, null)
        .then((targets) => get().syncVentoyTargetDefaults(targets[0]));
    }
    // Safety invariant: NEVER silently enable `includeFixedUsb` when switching to `linux_to_go`!
    // Conversely, switching back from `linux_to_go` to standard installer USB auto-relocks fixed drives.
    if (
      modeChanged &&
      prev.output.mode === "linux_to_go" &&
      patch.mode !== "linux_to_go" &&
      useHardwareStore.getState().includeFixedUsb &&
      isTauri
    ) {
      useHardwareStore.getState().setIncludeFixedUsbFlag(false);
      void useHardwareStore
        .getState()
        .refreshUsbDisks(false)
        .then((disks) => get().syncUsbTargetSelection(disks));
    }
  },

  setTargetPcScope: (targetPcScope) => set({ targetPcScope }),

  setOutputPath: (p) => {
    if (isAnyBusy()) return;
    const prev = get();
    if (prev.output.mode === "usb_uefi" || prev.output.mode === "linux_to_go") {
      return;
    }
    const mode: FileOutputMode = prev.output.mode;
    set({
      outputPaths: { ...prev.outputPaths, [mode]: p },
      outputPathsTouched: { ...prev.outputPathsTouched, [mode]: true },
    });
  },

  setVentoyImagePath: (ventoyImagePath) => {
    if (isAnyBusy()) return;
    set({ ventoyImagePath });
  },

  setCopyIsoToVentoy: (copyIsoToVentoy) => {
    if (isAnyBusy()) return;
    set({ copyIsoToVentoy });
  },

  setReplaceVentoyTemplates: (replaceVentoyTemplates) => {
    if (isAnyBusy()) return;
    set({ replaceVentoyTemplates });
  },

  dismissRecipeBanner: () => set({ activeRecipeBanner: null }),
  setRecipeToast: (recipeToast) => set({ recipeToast }),

  markFieldTouched: (field) =>
    set((prev) =>
      prev.touchedFields[field]
        ? prev
        : { touchedFields: { ...prev.touchedFields, [field]: true } },
    ),

  markSubmitAttempted: () => set({ submitAttempted: true }),

  syncUsbTargetSelection: (disks) =>
    set((prev) => {
      const stillExists = disks.some(
        (d) => d.disk_id === prev.output.target_disk_id,
      );
      if (stillExists) return prev;
      // Safety invariant: NEVER auto-select a fixed (non-removable) external disk as default!
      const firstRemovable = disks.find((d) => d.removable !== false);
      return {
        output: {
          ...prev.output,
          target_disk_id: firstRemovable?.disk_id ?? null,
        },
      };
    }),

  syncVentoyTargetDefaults: (first) => {
    if (!first) return;
    set((prev) => ({
      outputPaths: prev.outputPathsTouched.ventoy_bundle
        ? prev.outputPaths
        : { ...prev.outputPaths, ventoy_bundle: first.root_path },
      ventoyImagePath: first.matching_isos[0] ?? null,
      copyIsoToVentoy:
        first.matching_isos.length > 0 ? false : prev.copyIsoToVentoy,
    }));
  },

  applyRecipe: (recipe, catalogOverride) => {
    if (isAnyBusy()) return;
    const prev = get();
    const { catalog: storeCatalog, isTauri } = useEnvStore.getState();
    const activeCatalog = catalogOverride ?? storeCatalog;
    const distroChanged = recipe.distro_id !== prev.distroId;

    useHardwareStore.getState().clearMirrorsAndSpeedtest();
    useHardwareStore.getState().invalidateIsoInspection();
    useHardwareStore.getState().invalidateToGoInspection();
    if (distroChanged) {
      useHardwareStore.getState().setSkipLocalChecksum(false);
    }
    useBuildStore.getState().clearBuildFeedback();

    const defaults = defaultOutputPathsForDistro(recipe.distro_id);
    const materialized = materializeSoftwareSelection(
      recipe.software,
      recipe.experience.gaming_ready,
      prev.localization.region_profile,
      activeCatalog,
    );

    // Security invariant: strip external `dotfiles_repo` by default until user explicitly opts in!
    const extDotfiles = recipe.experience.dotfiles_repo?.trim() || null;
    // Preserve the recipient's local CJK IME & font tuning (matching `region_profile` and
    // `locale` preservation) so importing a recipe authored in English never silently strips
    // Pinyin / Mozc / Hangul from a CJK user's system.
    const preserveRecipientIme =
      prev.experience.ime_preset !== "none" ||
      recipe.experience.ime_preset === "none";
    const safeExp: ExperienceConfig = {
      ...recipe.experience,
      ime_preset: preserveRecipientIme
        ? prev.experience.ime_preset
        : recipe.experience.ime_preset,
      cjk_font_tuning: preserveRecipientIme
        ? prev.experience.cjk_font_tuning
        : recipe.experience.cjk_font_tuning,
      gaming_ready: materialized.gamingReady,
    };
    delete safeExp.dotfiles_repo;

    useEnvStore.getState().setGuidedPurpose(null);

    // Preserve the recipient's local download mirror region (`region_profile`), system locale,
    // and CJK input method so importing a recipe created elsewhere never hijacks local ergonomics.
    set({
      distroTouched: true,
      imeTouched: preserveRecipientIme ? prev.imeTouched : true,
      distroId: recipe.distro_id,
      includeLiveEntry: recipe.include_live_entry,
      // Security invariant: imported recipes ALWAYS enforce Safe Mode.
      safetyMode: "interactive_storage",
      outputPaths: {
        virtual_usb_image: prev.outputPathsTouched.virtual_usb_image
          ? prev.outputPaths.virtual_usb_image
          : defaults.virtual_usb_image,
        vm_seed: prev.outputPathsTouched.vm_seed
          ? prev.outputPaths.vm_seed
          : defaults.vm_seed,
        ventoy_bundle: prev.outputPathsTouched.ventoy_bundle
          ? prev.outputPaths.ventoy_bundle
          : defaults.ventoy_bundle,
      },
      pendingRecipeDotfilesRepo: extDotfiles,
      allowPendingRecipeDotfiles: false,
      experience: safeExp,
      gamingReadyTouchedManually: recipe.experience.gaming_ready,
      software: materialized.software,
      softwareAttribution: materialized.attribution,
      softwareTouched: true,
      preservedAppsNotice: [],
      activeRecipeBanner: buildRecipeBanner(
        recipe,
        materialized.software,
        activeCatalog,
      ),
    });

    if (isTauri) {
      void useHardwareStore
        .getState()
        .refreshVentoyTargets(recipe.distro_id, null)
        .then((targets) => get().syncVentoyTargetDefaults(targets[0]));
    }
    void useHardwareStore
      .getState()
      .runSpeedtestFor(
        recipe.distro_id,
        prev.localization.region_profile,
        prev.localization.timezone,
        prev.proxy,
        prev.useMirrors,
      );
  },

  assembleIntentWithHash: (password_sha512) => {
    const s = get();
    const mirrors = useHardwareStore.getState().mirrors;
    const parsedSshKeys = parseSshAuthorizedKeysInput(s.sshKeysInput);
    const normalizedWifi: WifiConfig | null =
      s.wifi && s.wifi.ssid.trim()
        ? {
            ssid: s.wifi.ssid,
            security: s.wifi.security ?? (s.wifi.psk ? "wpa_psk" : "open"),
            psk:
              (s.wifi.security ?? (s.wifi.psk ? "wpa_psk" : "open")) === "open"
                ? null
                : s.wifi.psk,
            hidden: s.wifi.hidden,
            inherited_from_windows: s.wifi.inherited_from_windows,
          }
        : null;

    const cleanDotfiles = s.experience.dotfiles_repo?.trim() || "";
    const normalizedExperience: ExperienceConfig = { ...s.experience };
    if (cleanDotfiles) {
      normalizedExperience.dotfiles_repo = cleanDotfiles;
    } else {
      delete normalizedExperience.dotfiles_repo;
    }

    const effectiveSafetyMode: SafetyMode =
      s.output.mode === "linux_to_go" ? "interactive_storage" : s.safetyMode;
    const effectiveAutoLogin =
      s.safetyMode === "full_wipe_unattended" && s.output.mode !== "linux_to_go"
        ? false
        : s.preferredAutoLogin;

    return {
      schema_version: 1,
      target: {
        distro_id: s.distroId,
        safety_mode: effectiveSafetyMode,
        include_live_entry: s.includeLiveEntry,
      },
      identity: {
        display_name: s.displayName.trim(),
        username: s.username.trim(),
        password_sha512,
        hostname: s.hostname.trim(),
        auto_login: effectiveAutoLogin,
        ...(parsedSshKeys.length > 0
          ? { ssh_authorized_keys: parsedSshKeys }
          : {}),
        ...(s.enableSshServer ? { enable_ssh_server: true } : {}),
      },
      localization: {
        ...s.localization,
        timezone: s.localization.timezone.trim(),
        keyboard_variant: s.localization.keyboard_variant?.trim() || null,
      },
      network: {
        wifi: normalizedWifi,
        proxy: {
          mode: s.proxy.mode,
          http_url: s.proxy.http_url?.trim() || null,
          https_url: s.proxy.https_url?.trim() || null,
          no_proxy: s.proxy.no_proxy.trim() || "localhost,127.0.0.1,::1",
          apply_to_target:
            s.proxy.mode === "manual" && Boolean(s.proxy.apply_to_target),
        },
        ...(s.githubMirror?.trim()
          ? {
              github_mirror: s.githubMirror.trim().includes("{url}")
                ? s.githubMirror.trim()
                : s.githubMirror.trim().replace(/\/+$/, ""),
            }
          : {}),
      },
      mirrors: s.useMirrors
        ? { ...mirrors, use_mirrors: true }
        : {
            iso: [],
            pkg: [],
            rpmfusion: [],
            flathub: [],
            use_mirrors: false,
          },
      experience: normalizedExperience,
      software: {
        preset_ids: [],
        curated_ids: s.software.curated_ids,
        flatpak_ids: s.software.flatpak_ids,
      },
      output: s.output,
    };
  },

  buildMaterializedIntent: async () => {
    const plain = get().plainPassword;
    const password_sha512 = await gflApi.hashPassword(plain);
    return get().assembleIntentWithHash(password_sha512);
  },

  buildPreviewIntent: async () => {
    const plain = get().plainPassword;
    if (useEnvStore.getState().isTauri && [...plain].length >= 4) {
      const password_sha512 = await gflApi.hashPassword(plain);
      return {
        intent: get().assembleIntentWithHash(password_sha512),
        usedPlaceholderPassword: false,
      };
    }
    return {
      intent: get().assembleIntentWithHash(PREVIEW_UNSET_PASSWORD_SENTINEL),
      usedPlaceholderPassword: true,
    };
  },

  exportCurrentRecipe: async (name, description) => {
    const intent = get().assembleIntentWithHash(PREVIEW_UNSET_PASSWORD_SENTINEL);
    return gflApi.exportRecipe(
      intent,
      name?.trim() ? name : null,
      description?.trim() ? description : null,
    );
  },

  importRecipeFromInput: async (rawInput) => {
    if (isAnyBusy()) {
      throw new Error("Cannot import recipe while a media build is running.");
    }
    const trimmed = rawInput.trim();
    if (!trimmed) {
      throw new Error(
        "Please paste a #r= share link or valid .gfl.json content.",
      );
    }
    const imported = await gflApi.importRecipe(trimmed);
    const validated = validateRecipe(imported, useEnvStore.getState().catalog);
    get().applyRecipe(validated);
    return validated;
  },

  resetSavedPreferences: () => {
    if (isAnyBusy()) return;
    clearSavedPreferences();
    const env = useEnvStore.getState();
    const { catalog, hostInfo } = env;
    // Immediately preserve user's language, theme, and UI mode across preference reset.
    savePreferences({
      uiLang: env.uiLang,
      theme: env.themePreference,
      uiMode: env.uiModePreference ?? undefined,
    });
    useEnvStore.setState({ guidedStep: 0, guidedPurpose: null });
    const nextRegion = hostInfo?.region_profile ?? "global";
    const nextLocale = hostInfo?.posix_locale ?? "en_US.UTF-8";
    const nextTz = hostInfo?.timezone ?? "America/Los_Angeles";
    const nextIme = defaultImeForLocale(nextLocale);
    const preferCnDaily =
      nextLocale.toLowerCase().startsWith("zh_cn") || nextRegion === "cn";
    const freshSw = materializeSoftwareSelection(
      {
        preset_ids: preferCnDaily ? ["everyday", "cn_daily"] : ["everyday"],
        curated_ids: [],
        flatpak_ids: [],
      },
      false,
      nextRegion,
      catalog,
    );

    useHardwareStore.getState().setWifiNote(null);
    useHardwareStore.getState().clearMirrorsAndSpeedtest();
    useBuildStore.getState().clearBuildFeedback();

    set((prev) => ({
      distroId: "ubuntu-26.04-lts-desktop",
      distroTouched: false,
      outputModeTouched: false,
      safetyMode: "interactive_storage",
      includeLiveEntry: true,
      output: { ...prev.output, bundle_offline_packages: false },
      displayName: "",
      username: "",
      usernameTouched: false,
      plainPassword: "",
      confirmPassword: "",
      hostname: "",
      hostnameTouched: false,
      targetPcScope: "this_pc",
      recipeToast: null,
      preferredAutoLogin: true,
      sshKeysInput: "",
      enableSshServer: false,
      localization: {
        locale: nextLocale,
        timezone: nextTz,
        keyboard_layout: hostInfo?.keyboard_layout ?? "us",
        keyboard_variant: hostInfo?.keyboard_variant ?? null,
        region_profile: nextRegion,
      },
      regionTouched: false,
      localeTouched: false,
      imeTouched: false,
      timezoneTouched: false,
      keyboardTouched: false,
      wifi: null,
      proxy: DEFAULT_PROXY,
      useMirrors: true,
      githubMirror: null,
      experience: {
        ime_preset: nextIme,
        cjk_font_tuning: isCjkLocale(nextLocale) || nextIme !== "none",
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: freshSw.gamingReady,
        windows_like_desktop: true,
      },
      gamingReadyTouchedManually: false,
      pendingRecipeDotfilesRepo: null,
      allowPendingRecipeDotfiles: false,
      software: freshSw.software,
      softwareAttribution: freshSw.attribution,
      softwareTouched: false,
      activeRecipeBanner: null,
      preservedAppsNotice: [],
      touchedFields: {},
      submitAttempted: false,
      backendErrors: {},
    }));

    void useHardwareStore
      .getState()
      .runSpeedtestFor(
        "ubuntu-26.04-lts-desktop",
        nextRegion,
        nextTz,
        DEFAULT_PROXY,
        true,
      );
  },
}));

/**
 * Persist non-secret preferences with a 300ms debounce so rapid typing never thrashes localStorage.
 */
let persistTimer: ReturnType<typeof setTimeout> | null = null;

export function schedulePreferencesPersistence(): void {
  if (typeof window === "undefined") return;
  if (persistTimer !== null) {
    window.clearTimeout(persistTimer);
  }
  persistTimer = window.setTimeout(() => {
    persistTimer = null;
    const env = useEnvStore.getState();
    const s = useIntentStore.getState();
    savePreferences({
      uiLang: env.uiLang,
      theme: env.themePreference,
      uiMode: env.uiModePreference ?? undefined,
      distroId: s.distroId,
      includeLiveEntry: s.includeLiveEntry,
      bundleOfflinePackages: Boolean(s.output.bundle_offline_packages),
      displayName: s.displayName,
      username: s.username,
      usernameTouched: s.usernameTouched,
      hostname: s.hostname,
      hostnameTouched: s.hostnameTouched,
      preferredAutoLogin: s.preferredAutoLogin,
      localization: s.localization,
      regionTouched: s.regionTouched,
      localeTouched: s.localeTouched,
      imeTouched: s.imeTouched,
      timezoneTouched: s.timezoneTouched,
      keyboardTouched: s.keyboardTouched,
      experience: s.experience,
      software: s.software,
      proxy: s.proxy,
      useMirrors: s.useMirrors,
      githubMirror: s.githubMirror,
    });
  }, 300);
}
