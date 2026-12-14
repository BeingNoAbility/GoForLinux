import { create } from "zustand";
import {
  CURATED_NATIVE_META,
  PRESET_FLATPAK_SEEDS,
  resolveSeedText,
} from "../data/presetFlatpakSeeds";
import { gflApi } from "../lib/ipc";
import {
  clearSavedPreferences,
  loadSavedPreferences,
  savePreferences,
} from "../lib/preferences";
import { validateRecipe } from "../lib/recipe";
import {
  applyPresetMasterToggle,
  applySingleAppToggle,
  cleanSoftwareOnRegionSwitch,
  isRegionAllowed,
  materializeSoftwareSelection,
  type SoftwareAttribution,
} from "../lib/softwareModel";
import {
  RESERVED_USERNAMES,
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
};

export const PREVIEW_UNSET_PASSWORD_SENTINEL =
  "$6$rounds=5000$PASSWORD.NOT.SET$" + "0".repeat(86);

export function defaultImeForRegion(region: RegionProfile): ImePreset {
  switch (region) {
    case "cn":
      return "pinyin";
    case "jp":
      return "mozc";
    case "kr":
      return "hangul";
    default:
      return "none";
  }
}

export function defaultLocaleForRegion(
  region: RegionProfile,
  hostPosixLocale?: string,
): string {
  switch (region) {
    case "cn":
      return "zh_CN.UTF-8";
    case "jp":
      return "ja_JP.UTF-8";
    case "kr":
      return "ko_KR.UTF-8";
    default:
      return hostPosixLocale && hostPosixLocale.startsWith("en_")
        ? hostPosixLocale
        : "en_US.UTF-8";
  }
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
    (window.location.hash.includes("r=") ||
      window.location.search.includes("r="))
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
  regionPrunedNotice: string[];

  wifi: WifiConfig | null;
  proxy: ProxyConfig;

  experience: ExperienceConfig;
  gamingReadyTouchedManually: boolean;
  pendingRecipeDotfilesRepo: string | null;
  allowPendingRecipeDotfiles: boolean;

  software: SoftwareSelection;
  softwareAttribution: SoftwareAttribution;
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
  dismissRegionPrunedNotice: () => void;
  setWifi: (w: WifiConfig | null) => void;
  setProxy: (patch: Partial<ProxyConfig>) => void;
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
  regionTouched: Boolean(INITIAL_SAVED?.localization),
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
  localeTouched: Boolean(INITIAL_SAVED?.localization),
  regionPrunedNotice: [],

  wifi: null,
  proxy: INITIAL_SAVED?.proxy ?? DEFAULT_PROXY,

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
      );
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
    set({
      localization: { ...prev.localization, ...patch },
      localeTouched: patch.locale !== undefined ? true : prev.localeTouched,
      regionTouched:
        patch.region_profile !== undefined ? true : prev.regionTouched,
      backendErrors: nextErrors,
    });
  },

  switchRegion: (region) => {
    if (isAnyBusy()) return;
    const prev = get();
    const { catalog, hostInfo } = useEnvStore.getState();

    useHardwareStore.getState().clearMirrorsAndSpeedtest();

    const cleaned = cleanSoftwareOnRegionSwitch({
      software: prev.software,
      attribution: prev.softwareAttribution,
      nextRegion: region,
      catalog,
    });

    set({
      regionTouched: true,
      localization: {
        ...prev.localization,
        region_profile: region,
        locale: prev.localeTouched
          ? prev.localization.locale
          : defaultLocaleForRegion(region, hostInfo?.posix_locale),
      },
      experience: {
        ...prev.experience,
        ime_preset: defaultImeForRegion(region),
        cjk_font_tuning: region !== "global",
      },
      software: cleaned.software,
      softwareAttribution: cleaned.attribution,
      regionPrunedNotice: cleaned.removedAppIds.map((id) =>
        resolveAppDisplayName(id),
      ),
    });

    void useHardwareStore
      .getState()
      .runSpeedtestFor(prev.distroId, region, prev.localization.timezone, prev.proxy);
  },

  dismissRegionPrunedNotice: () => set({ regionPrunedNotice: [] }),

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
    set({ proxy: { ...prev.proxy, ...patch }, backendErrors: nextErrors });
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
    set({
      experience: { ...prev.experience, ...patch },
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
    const visiblePresets = (catalog?.curated_presets ?? []).filter((p) =>
      isRegionAllowed(p.regions, prev.localization.region_profile),
    );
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
      preservedAppsNotice: [],
    });
  },

  clearAllSelectedApps: () => {
    if (isAnyBusy()) return;
    set((prev) => ({
      software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
      softwareAttribution: { curatedSources: {}, flatpakSources: {} },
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
      const lp = (prev.output.iso_source.local_path ?? "").trim().toLowerCase();
      if (
        (patch.mode === "linux_to_go" && lp.endsWith(".iso")) ||
        (prev.output.mode === "linux_to_go" &&
          (lp.endsWith(".zst") || lp.endsWith(".raw")))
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
      useHardwareStore.getState().setBenchmarkError(null);
    }
    if (modeChanged || diskChanged) {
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
    const { catalog: storeCatalog, hostInfo, isTauri } = useEnvStore.getState();
    const activeCatalog = catalogOverride ?? storeCatalog;
    const distroChanged = recipe.distro_id !== prev.distroId;

    useHardwareStore.getState().clearMirrorsAndSpeedtest();
    useHardwareStore.getState().invalidateIsoInspection();
    if (distroChanged) {
      useHardwareStore.getState().setSkipLocalChecksum(false);
    }
    useBuildStore.getState().clearBuildFeedback();

    const defaults = defaultOutputPathsForDistro(recipe.distro_id);
    const materialized = materializeSoftwareSelection(
      recipe.software,
      recipe.experience.gaming_ready,
      recipe.region_profile,
      activeCatalog,
    );

    // Security invariant: strip external `dotfiles_repo` by default until user explicitly opts in!
    const extDotfiles = recipe.experience.dotfiles_repo?.trim() || null;
    const safeExp: ExperienceConfig = {
      ...recipe.experience,
      gaming_ready: materialized.gamingReady,
    };
    delete safeExp.dotfiles_repo;

    set({
      distroTouched: true,
      regionTouched: true,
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
      localization: {
        ...prev.localization,
        region_profile: recipe.region_profile,
        locale: prev.localeTouched
          ? prev.localization.locale
          : defaultLocaleForRegion(recipe.region_profile, hostInfo?.posix_locale),
      },
      pendingRecipeDotfilesRepo: extDotfiles,
      allowPendingRecipeDotfiles: false,
      experience: safeExp,
      gamingReadyTouchedManually: recipe.experience.gaming_ready,
      software: materialized.software,
      softwareAttribution: materialized.attribution,
      preservedAppsNotice: [],
      regionPrunedNotice: [],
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
        recipe.region_profile,
        prev.localization.timezone,
        prev.proxy,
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
        },
      },
      mirrors,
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
    const { catalog, hostInfo } = useEnvStore.getState();
    const nextRegion = hostInfo?.region_profile ?? "global";
    const nextTz = hostInfo?.timezone ?? "America/Los_Angeles";
    const freshSw = materializeSoftwareSelection(
      { preset_ids: ["everyday"], curated_ids: [], flatpak_ids: [] },
      false,
      nextRegion,
      catalog,
    );

    useHardwareStore.getState().setWifiNote(null);
    useHardwareStore.getState().clearMirrorsAndSpeedtest();
    useBuildStore.getState().clearBuildFeedback();

    set((prev) => ({
      distroId: "ubuntu-26.04-lts-desktop",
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
        locale: hostInfo?.posix_locale ?? "en_US.UTF-8",
        timezone: nextTz,
        keyboard_layout: hostInfo?.keyboard_layout ?? "us",
        keyboard_variant: hostInfo?.keyboard_variant ?? null,
        region_profile: nextRegion,
      },
      localeTouched: false,
      wifi: null,
      proxy: DEFAULT_PROXY,
      experience: {
        ime_preset: defaultImeForRegion(nextRegion),
        cjk_font_tuning: nextRegion !== "global",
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
      activeRecipeBanner: null,
      preservedAppsNotice: [],
      regionPrunedNotice: [],
      touchedFields: {},
      submitAttempted: false,
      backendErrors: {},
    }));

    void useHardwareStore
      .getState()
      .runSpeedtestFor("ubuntu-26.04-lts-desktop", nextRegion, nextTz, DEFAULT_PROXY);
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
      experience: s.experience,
      software: s.software,
      proxy: s.proxy,
    });
  }, 300);
}
