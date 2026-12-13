import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import rawCatalog from "../../../../../catalog/catalog.v1.json";
import {
  CURATED_NATIVE_META,
  PRESET_FLATPAK_SEEDS,
  buildInitialSeededFlatpaks,
  localizeFlatpakCard,
  resolveSeedText,
  type UnifiedAppCategory,
} from "../data/presetFlatpakSeeds";
import { detectBrowserUiLang, dictionaries, type UiLang } from "../i18n";
import { enrichBundledCatalog } from "../lib/catalogOverlay";
import {
  detectBrowserDesktopOs,
  type DesktopDownloadOs,
} from "../lib/hostPlatform";
import { gflApi, isTauriRuntime } from "../lib/ipc";
import {
  clearSavedPreferences,
  loadSavedPreferences,
  savePreferences,
} from "../lib/preferences";
import { decodeRecipeShareInput, validateRecipe } from "../lib/recipe";
import {
  applyPresetMasterToggle,
  applySingleAppToggle,
  cleanSoftwareOnRegionSwitch,
  computePresetStatus,
  isRegionAllowed,
  materializeSoftwareSelection,
  type PresetStatusSummary,
  type SoftwareAttribution,
} from "../lib/softwareModel";
import {
  RESERVED_USERNAMES,
  evaluateWorkbenchReadiness,
  parseSshAuthorizedKeysInput,
  type WorkbenchSection,
} from "../lib/validation";
import type {
  BuildResult,
  ExperienceConfig,
  FieldValidationError,
  FlathubAppCard,
  GflRecipe,
  HostInfoResponse,
  HostPreflightReport,
  ImePreset,
  IsoCacheStatus,
  IsoInspectResult,
  LocalizationConfig,
  MirrorSelection,
  OfflineCacheStatus,
  OutputConfig,
  OutputMode,
  PhysicalDisk,
  PipelineEvent,
  ProxyConfig,
  RecipeExportResponse,
  RegionProfile,
  RemoteCatalog,
  RestoredUsb,
  SafetyMode,
  SoftwareSelection,
  SpeedtestBundle,
  UsbSpeedBenchmarkReport,
  UserIntent,
  VentoyInstalledRecipe,
  VentoyTargetCandidate,
  WifiConfig,
} from "../types/gfl";
import {
  BuildPipelineContext,
  DiagnosticsContext,
  EnvironmentContext,
  IntentConfigContext,
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
  type ActiveRecipeBanner,
  type BuildPipelineContextValue,
  type DiagnosticsContextValue,
  type EnvironmentContextValue,
  type IntentConfigContextValue,
} from "./contexts";

export {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
  type ActiveRecipeBanner,
};

export type WizardStep = 0 | 1 | 2 | 3 | 4;
type FileOutputMode = Exclude<OutputMode, "usb_uefi" | "linux_to_go">;

const BUNDLED_CATALOG = enrichBundledCatalog(
  rawCatalog as unknown as RemoteCatalog,
);

const DEFAULT_PROXY: ProxyConfig = {
  mode: "none",
  http_url: null,
  https_url: null,
  no_proxy: "localhost,127.0.0.1,::1",
};

export const PREVIEW_UNSET_PASSWORD_SENTINEL =
  "$6$rounds=5000$PASSWORD.NOT.SET$" + "0".repeat(86);

const INITIAL_MATERIALIZED = materializeSoftwareSelection(
  { preset_ids: ["everyday"], curated_ids: [], flatpak_ids: [] },
  false,
  "global",
  BUNDLED_CATALOG,
);

function defaultImeForRegion(region: RegionProfile): ImePreset {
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

function defaultLocaleForRegion(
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

function defaultOutputPathsForDistro(
  distroId: string,
): Record<FileOutputMode, string> {
  return {
    virtual_usb_image: `${distroId}-usb.img`,
    vm_seed: `${distroId}-seed.iso`,
    ventoy_bundle: "ventoy-bundle",
  };
}

function deriveUsername(displayName: string): string {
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

function buildRecipeBanner(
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

const SECTION_ORDER: WorkbenchSection[] = [
  "system",
  "account",
  "network",
  "apps",
  "flash",
];

export function WizardProvider({ children }: { children: ReactNode }) {
  const isTauri = useMemo(() => isTauriRuntime(), []);
  const initialSaved = useMemo(() => {
    if (
      typeof window !== "undefined" &&
      (window.location.hash.includes("r=") ||
        window.location.search.includes("r="))
    ) {
      return null;
    }
    return loadSavedPreferences();
  }, []);

  const [uiLang, setUiLangState] = useState<UiLang>(() => {
    if (initialSaved?.uiLang) return initialSaved.uiLang;
    if (typeof navigator !== "undefined") {
      return detectBrowserUiLang(navigator.language);
    }
    return "en";
  });
  const uiLangRef = useRef<UiLang>(uiLang);
  uiLangRef.current = uiLang;

  const [webDownloadOs, setWebDownloadOs] = useState<DesktopDownloadOs>(() =>
    detectBrowserDesktopOs(),
  );

  const uiLangTouchedRef = useRef<boolean>(Boolean(initialSaved?.uiLang));
  const regionTouchedRef = useRef<boolean>(Boolean(initialSaved?.localization));
  const distroTouchedRef = useRef<boolean>(Boolean(initialSaved?.distroId));
  const outputModeTouchedRef = useRef<boolean>(false);

  const [section, setSection] = useState<WorkbenchSection>("system");
  const [pendingFocusDomId, setPendingFocusDomId] = useState<string | null>(
    null,
  );

  const [catalog, setCatalog] = useState<RemoteCatalog | null>(BUNDLED_CATALOG);
  const [catalogSource, setCatalogSource] = useState<string>("bundled");
  const [hostInfo, setHostInfo] = useState<HostInfoResponse | null>(null);
  const [hostPreflight, setHostPreflight] =
    useState<HostPreflightReport | null>(null);

  const initialDistroId =
    initialSaved?.distroId &&
    BUNDLED_CATALOG.distros.some((d) => d.id === initialSaved.distroId)
      ? initialSaved.distroId
      : "ubuntu-26.04-lts-desktop";

  const [distroId, setDistroIdState] = useState<string>(initialDistroId);
  const distroIdRef = useRef<string>(initialDistroId);

  const [safetyMode, setSafetyModeState] = useState<SafetyMode>(
    "interactive_storage",
  );
  const [includeLiveEntry, setIncludeLiveEntryState] = useState<boolean>(
    initialSaved?.includeLiveEntry ?? true,
  );

  const [displayName, setDisplayNameState] = useState<string>(
    initialSaved?.displayName ?? "Alex Morgan",
  );
  const [username, setUsernameState] = useState<string>(
    initialSaved?.username ?? "alex",
  );
  const [usernameTouched, setUsernameTouched] = useState<boolean>(
    initialSaved?.usernameTouched ?? false,
  );
  const [plainPassword, setPlainPasswordState] = useState<string>("");
  const [hostname, setHostnameState] = useState<string>(
    initialSaved?.hostname ?? "alex-pc",
  );
  const [hostnameTouched, setHostnameTouched] = useState<boolean>(
    initialSaved?.hostnameTouched ?? false,
  );
  const [preferredAutoLogin, setPreferredAutoLogin] = useState<boolean>(
    initialSaved?.preferredAutoLogin ?? true,
  );
  const [sshKeysInput, setSshKeysInputState] = useState<string>("");
  const [enableSshServer, setEnableSshServerState] = useState<boolean>(false);

  const [localization, setLocalizationState] = useState<LocalizationConfig>(
    initialSaved?.localization ?? {
      locale: "en_US.UTF-8",
      timezone: "America/Los_Angeles",
      keyboard_layout: "us",
      keyboard_variant: null,
      region_profile: "global",
    },
  );
  const [localeTouched, setLocaleTouched] = useState<boolean>(
    Boolean(initialSaved?.localization),
  );
  const [regionPrunedNotice, setRegionPrunedNotice] = useState<string[]>([]);

  const [wifi, setWifiState] = useState<WifiConfig | null>(null);
  const [proxy, setProxyState] = useState<ProxyConfig>(
    initialSaved?.proxy ?? DEFAULT_PROXY,
  );
  const [wifiImporting, setWifiImporting] = useState<boolean>(false);
  const [wifiNote, setWifiNote] = useState<string | null>(null);

  const [mirrors, setMirrors] = useState<MirrorSelection>({
    iso: [],
    pkg: [],
    rpmfusion: [],
    flathub: [],
  });
  const [speedtest, setSpeedtest] = useState<SpeedtestBundle | null>(null);
  const [speedtesting, setSpeedtesting] = useState<boolean>(false);
  const [speedtestError, setSpeedtestError] = useState<string | null>(null);
  const speedtestReqIdRef = useRef<number>(0);

  const initialMaterializedSw = useMemo(() => {
    if (initialSaved?.software) {
      return materializeSoftwareSelection(
        initialSaved.software,
        initialSaved.experience?.gaming_ready ?? false,
        initialSaved.localization?.region_profile ?? "global",
        BUNDLED_CATALOG,
      );
    }
    return INITIAL_MATERIALIZED;
  }, [initialSaved]);

  const [experience, setExperienceState] = useState<ExperienceConfig>(
    initialSaved?.experience
      ? {
          ...initialSaved.experience,
          gaming_ready: initialMaterializedSw.gamingReady,
        }
      : {
          ime_preset: "none",
          cjk_font_tuning: false,
          auto_gpu_driver: true,
          multimedia_codecs: true,
          gaming_ready: initialMaterializedSw.gamingReady,
          windows_like_desktop: true,
        },
  );
  const [gamingReadyTouchedManually, setGamingReadyTouchedManually] =
    useState<boolean>(Boolean(initialSaved?.experience?.gaming_ready));
  const [pendingRecipeDotfilesRepo, setPendingRecipeDotfilesRepo] = useState<
    string | null
  >(null);
  const [allowPendingRecipeDotfiles, setAllowPendingRecipeDotfilesState] =
    useState<boolean>(false);

  const [software, setSoftware] = useState<SoftwareSelection>(
    initialMaterializedSw.software,
  );
  const [softwareAttribution, setSoftwareAttribution] =
    useState<SoftwareAttribution>(initialMaterializedSw.attribution);
  const [preservedAppsNotice, setPreservedAppsNotice] = useState<string[]>([]);

  const [knownFlatpaks, setKnownFlatpaks] = useState<
    Record<string, FlathubAppCard>
  >(() => buildInitialSeededFlatpaks(uiLang));
  const [flathubQuery, setFlathubQuery] = useState<string>("");
  const [flathubCategory, setFlathubCategory] =
    useState<UnifiedAppCategory>("all");
  const [flathubResults, setFlathubResults] = useState<FlathubAppCard[]>([]);
  const [flathubSearching, setFlathubSearching] = useState<boolean>(false);

  const [activeRecipeBanner, setActiveRecipeBanner] =
    useState<ActiveRecipeBanner | null>(null);

  const [output, setOutputState] = useState<OutputConfig>({
    mode: "usb_uefi",
    iso_source: { kind: "download", local_path: null },
    target_disk_id: null,
    bundle_offline_packages: initialSaved?.bundleOfflinePackages ?? true,
  });
  const [outputPaths, setOutputPaths] = useState<Record<FileOutputMode, string>>(
    () => defaultOutputPathsForDistro(initialDistroId),
  );
  const [ventoyImagePath, setVentoyImagePathState] = useState<string | null>(
    null,
  );
  const [copyIsoToVentoy, setCopyIsoToVentoyState] = useState<boolean>(false);
  const [replaceVentoyTemplates, setReplaceVentoyTemplatesState] =
    useState(false);
  const [outputPathsTouched, setOutputPathsTouched] = useState<
    Record<FileOutputMode, boolean>
  >({
    virtual_usb_image: false,
    vm_seed: false,
    ventoy_bundle: false,
  });

  const [includeFixedUsb, setIncludeFixedUsbState] = useState<boolean>(false);
  const includeFixedUsbRef = useRef<boolean>(false);
  const [usbDisks, setUsbDisks] = useState<PhysicalDisk[]>([]);
  const [usbBenchmarks, setUsbBenchmarks] = useState<
    Record<string, UsbSpeedBenchmarkReport>
  >({});
  const [benchmarkingDiskId, setBenchmarkingDiskId] = useState<string | null>(
    null,
  );
  const [benchmarkError, setBenchmarkError] = useState<string | null>(null);

  const [restoringUsb, setRestoringUsb] = useState<boolean>(false);
  const [restoreUsbError, setRestoreUsbError] = useState<string | null>(null);
  const [restoreUsbResult, setRestoreUsbResult] = useState<RestoredUsb | null>(
    null,
  );

  const [isoInspection, setIsoInspection] = useState<IsoInspectResult | null>(
    null,
  );
  const [inspectingIso, setInspectingIso] = useState<boolean>(false);
  const [isoInspectError, setIsoInspectError] = useState<string | null>(null);
  const inspectReqIdRef = useRef<number>(0);
  const [skipLocalChecksum, setSkipLocalChecksumState] =
    useState<boolean>(false);

  const [touchedFields, setTouchedFields] = useState<Record<string, boolean>>(
    {},
  );
  const [submitAttempted, setSubmitAttempted] = useState<boolean>(false);
  const [backendErrors, setBackendErrors] = useState<Record<string, string>>(
    {},
  );

  const [isoCache, setIsoCache] = useState<IsoCacheStatus | null>(null);
  const [offlineCache, setOfflineCache] = useState<OfflineCacheStatus | null>(
    null,
  );
  const [clearingOfflineCache, setClearingOfflineCache] =
    useState<boolean>(false);
  const [ventoyTargets, setVentoyTargets] = useState<VentoyTargetCandidate[]>(
    [],
  );
  const [ventoyRecipes, setVentoyRecipes] = useState<VentoyInstalledRecipe[]>(
    [],
  );
  const [loadingVentoyRecipes, setLoadingVentoyRecipes] =
    useState<boolean>(false);

  const [pipelineEvents, setPipelineEvents] = useState<PipelineEvent[]>([]);
  const [building, setBuilding] = useState<boolean>(false);
  const [cancellingBuild, setCancellingBuild] = useState<boolean>(false);
  const [buildError, setBuildError] = useState<string | null>(null);
  const [buildResult, setBuildResult] = useState<BuildResult | null>(null);

  const isBusy = building || restoringUsb || benchmarkingDiskId !== null;
  const isBusyRef = useRef<boolean>(false);
  isBusyRef.current = isBusy;

  const setUiLang = useCallback((lang: UiLang) => {
    uiLangTouchedRef.current = true;
    uiLangRef.current = lang;
    setUiLangState(lang);
  }, []);

  useEffect(() => {
    if (typeof document !== "undefined") {
      document.documentElement.lang = uiLang;
    }
    setKnownFlatpaks((prev) => {
      const seeded = buildInitialSeededFlatpaks(uiLang);
      const next = { ...prev };
      for (const [id, card] of Object.entries(seeded)) {
        const existing = next[id];
        next[id] = existing
          ? localizeFlatpakCard(
              {
                ...existing,
                name: card.name,
                summary: card.summary,
              },
              uiLang,
            )
          : card;
      }
      return next;
    });
  }, [uiLang]);

  const registerFlatpakCards = useCallback((cards: FlathubAppCard[]) => {
    setKnownFlatpaks((prev) => {
      let changed = false;
      const next = { ...prev };
      const lang = uiLangRef.current;
      for (const c of cards) {
        const cur = next[c.app_id];
        const rawMerged: FlathubAppCard = cur
          ? {
              ...cur,
              ...c,
              icon_url: c.icon_url ?? cur.icon_url,
            }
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
      return changed ? next : prev;
    });
  }, []);

  const runSpeedtestFor = useCallback(
    async (
      targetDistroId: string,
      targetRegion: RegionProfile,
      targetTimezone: string,
      targetProxy: ProxyConfig,
    ) => {
      const reqId = ++speedtestReqIdRef.current;
      setSpeedtesting(true);
      setSpeedtestError(null);
      try {
        const report = await gflApi.runSpeedtest(
          targetDistroId,
          targetRegion,
          targetTimezone,
          targetProxy,
        );
        if (reqId !== speedtestReqIdRef.current) return;
        setSpeedtest(report);
        setMirrors({
          iso: report.iso.ordered_fallback_urls,
          pkg: report.pkg.ordered_fallback_urls,
          flathub: report.flathub.ordered_fallback_urls,
          rpmfusion: report.rpmfusion?.ordered_fallback_urls ?? [],
        });
      } catch (err: unknown) {
        if (reqId !== speedtestReqIdRef.current) return;
        setSpeedtestError(err instanceof Error ? err.message : String(err));
      } finally {
        if (reqId === speedtestReqIdRef.current) {
          setSpeedtesting(false);
        }
      }
    },
    [],
  );

  const refreshIsoCache = useCallback(async () => {
    try {
      const status = await gflApi.listIsoCache();
      setIsoCache(status);
    } catch {
      // Ignore cache listing errors in browser preview / restricted fs
    }
  }, []);

  const deleteCachedIsoFile = useCallback(async (filename: string) => {
    if (isBusyRef.current) return;
    const status = await gflApi.deleteCachedIso(filename);
    setIsoCache(status);
  }, []);

  const refreshOfflineCache = useCallback(async () => {
    try {
      const status = await gflApi.inspectOfflineCache();
      setOfflineCache(status);
    } catch {
      // Ignore offline cache inspection errors in browser preview
    }
  }, []);

  const clearOfflineCacheFiles = useCallback(async () => {
    if (isBusyRef.current) return;
    setClearingOfflineCache(true);
    try {
      await gflApi.clearOfflineCache();
      await refreshOfflineCache();
    } finally {
      setClearingOfflineCache(false);
    }
  }, [refreshOfflineCache]);

  const refreshVentoyRecipes = useCallback(
    async (ventoyRoot?: string | null) => {
      const root = (ventoyRoot ?? "").trim();
      if (!isTauri || !root) {
        setVentoyRecipes([]);
        return;
      }
      setLoadingVentoyRecipes(true);
      try {
        const items = await gflApi.listVentoyRecipes(root);
        setVentoyRecipes(items);
      } catch {
        setVentoyRecipes([]);
      } finally {
        setLoadingVentoyRecipes(false);
      }
    },
    [isTauri],
  );

  const refreshVentoyTargets = useCallback(
    async (customDir?: string | null) => {
      try {
        const targets = await gflApi.scanVentoyTargets(
          distroIdRef.current,
          customDir ?? null,
        );
        setVentoyTargets(targets);
        if (targets.length > 0) {
          const first = targets[0];
          setOutputPaths((prev) =>
            outputPathsTouched.ventoy_bundle
              ? prev
              : { ...prev, ventoy_bundle: first.root_path },
          );
          setVentoyImagePathState(first.matching_isos[0] ?? null);
          if (first.matching_isos.length > 0) {
            setCopyIsoToVentoyState(false);
          }
          void refreshVentoyRecipes(customDir ?? first.root_path);
        } else if (customDir) {
          void refreshVentoyRecipes(customDir);
        }
      } catch {
        setVentoyTargets([]);
      }
    },
    [outputPathsTouched.ventoy_bundle, refreshVentoyRecipes],
  );

  const removeVentoyRecipeEntry = useCallback(
    async (ventoyRoot: string, templatePath: string) => {
      if (isBusyRef.current || !ventoyRoot.trim()) return;
      await gflApi.removeVentoyRecipe(ventoyRoot, templatePath);
      await Promise.all([
        refreshVentoyRecipes(ventoyRoot),
        refreshVentoyTargets(ventoyRoot),
      ]);
    },
    [refreshVentoyRecipes, refreshVentoyTargets],
  );

  // Persist non-secret preferences automatically whenever configuration changes.
  useEffect(() => {
    savePreferences({
      uiLang,
      distroId,
      includeLiveEntry,
      bundleOfflinePackages: Boolean(output.bundle_offline_packages),
      displayName,
      username,
      usernameTouched,
      hostname,
      hostnameTouched,
      preferredAutoLogin,
      localization,
      experience,
      software,
      proxy,
    });
  }, [
    displayName,
    distroId,
    experience,
    hostname,
    hostnameTouched,
    includeLiveEntry,
    localization,
    output.bundle_offline_packages,
    preferredAutoLogin,
    proxy,
    software,
    uiLang,
    username,
    usernameTouched,
  ]);

  const refreshUsbDisks = useCallback(async (incFixed?: boolean) => {
    const effective = incFixed ?? includeFixedUsbRef.current;
    try {
      const disks = await gflApi.listUsbDisks(effective);
      setUsbDisks(disks);
      setOutputState((prev) => {
        const stillExists = disks.some(
          (d) => d.disk_id === prev.target_disk_id,
        );
        if (stillExists) return prev;
        return {
          ...prev,
          target_disk_id: disks[0]?.disk_id ?? null,
        };
      });
    } catch {
      setUsbDisks([]);
    }
  }, []);

  const runUsbBenchmark = useCallback(
    async (diskId: string): Promise<UsbSpeedBenchmarkReport | null> => {
      if (isBusyRef.current || !diskId) return null;
      const disk = usbDisks.find((d) => d.disk_id === diskId);
      setBenchmarkingDiskId(diskId);
      setBenchmarkError(null);
      try {
        const report = await gflApi.benchmarkUsbForToGo({
          disk_id: diskId,
          allow_fixed_usb: includeFixedUsbRef.current,
          expected_disk_size: disk?.size_bytes ?? null,
          expected_disk_serial: disk?.serial ?? null,
        });
        setUsbBenchmarks((prev) => ({ ...prev, [diskId]: report }));
        return report;
      } catch (err: unknown) {
        setBenchmarkError(err instanceof Error ? err.message : String(err));
        return null;
      } finally {
        setBenchmarkingDiskId(null);
      }
    },
    [usbDisks],
  );

  useEffect(() => {
    let cancelled = false;
    const timer = window.setTimeout(async () => {
      setFlathubSearching(true);
      try {
        const cards = await gflApi.flathubSearch(flathubQuery, 18, proxy);
        if (!cancelled) {
          setFlathubResults(cards);
          registerFlatpakCards(cards);
        }
      } catch {
        if (!cancelled) {
          setFlathubResults([]);
        }
      } finally {
        if (!cancelled) {
          setFlathubSearching(false);
        }
      }
    }, 200);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [flathubQuery, proxy, registerFlatpakCards]);

  useEffect(() => {
    let active = true;

    if (isTauri) {
      void gflApi
        .getHostPreflight()
        .then((pf) => {
          if (active) setHostPreflight(pf);
        })
        .catch(() => {});

      void refreshUsbDisks(false);
      void refreshIsoCache();
      void refreshOfflineCache();
      void refreshVentoyTargets(null);
    }

    (async () => {
      let activeCatalog: RemoteCatalog = BUNDLED_CATALOG;
      try {
        const catRes = await gflApi.getCatalog();
        const enriched = enrichBundledCatalog(catRes.catalog);
        if (active) {
          setCatalog(enriched);
          setCatalogSource(catRes.source);
        }
        activeCatalog = enriched;
      } catch {
        activeCatalog = BUNDLED_CATALOG;
      }

      let startupRecipe: GflRecipe | null = null;
      let cameFromTauriStartupArg = false;
      if (
        typeof window !== "undefined" &&
        (window.location.hash.includes("r=") ||
          window.location.search.includes("r="))
      ) {
        const rawUrlToken = window.location.hash.includes("r=")
          ? window.location.hash
          : window.location.href;
        try {
          const imported = await gflApi
            .importRecipe(rawUrlToken)
            .catch(() => decodeRecipeShareInput(rawUrlToken, activeCatalog));
          startupRecipe = validateRecipe(imported, activeCatalog);
        } catch {
          startupRecipe = null;
        }
      }
      if (!startupRecipe && isTauri) {
        try {
          const fromCliOrProtocol = await gflApi.getStartupRecipe();
          if (fromCliOrProtocol) {
            startupRecipe = validateRecipe(fromCliOrProtocol, activeCatalog);
            cameFromTauriStartupArg = true;
          }
        } catch {
          startupRecipe = null;
        }
      }

      const hostRes = await gflApi.getHostDefaults().catch(() => null);
      if (!active || !hostRes) return;

      setHostInfo(hostRes);

      if (!uiLangTouchedRef.current) {
        const detected = detectBrowserUiLang(hostRes.os_locale);
        if (detected !== "en") {
          uiLangRef.current = detected;
          setUiLangState(detected);
        }
      }

      if (
        !outputModeTouchedRef.current &&
        !hostRes.supports_usb_flashing &&
        isTauri
      ) {
        setOutputState((prev) => ({ ...prev, mode: "virtual_usb_image" }));
      }

      if (startupRecipe) {
        if (cameFromTauriStartupArg) {
          void gflApi.ackStartupRecipe().catch(() => {});
        }
        regionTouchedRef.current = true;
        distroTouchedRef.current = true;
        distroIdRef.current = startupRecipe.distro_id;
        setDistroIdState(startupRecipe.distro_id);
        setOutputPaths(defaultOutputPathsForDistro(startupRecipe.distro_id));
        setIncludeLiveEntryState(startupRecipe.include_live_entry);
        setSafetyModeState("interactive_storage");
        setLocalizationState({
          locale: defaultLocaleForRegion(
            startupRecipe.region_profile,
            hostRes.posix_locale,
          ),
          timezone: hostRes.timezone,
          keyboard_layout: hostRes.keyboard_layout,
          keyboard_variant: hostRes.keyboard_variant,
          region_profile: startupRecipe.region_profile,
        });
        const materialized = materializeSoftwareSelection(
          startupRecipe.software,
          startupRecipe.experience.gaming_ready,
          startupRecipe.region_profile,
          activeCatalog,
        );
        // Security contract: strip external `dotfiles_repo` by default until user opts in!
        const extDotfiles =
          startupRecipe.experience.dotfiles_repo?.trim() || null;
        setPendingRecipeDotfilesRepo(extDotfiles);
        setAllowPendingRecipeDotfilesState(false);
        const safeExp: ExperienceConfig = {
          ...startupRecipe.experience,
          gaming_ready: materialized.gamingReady,
        };
        delete safeExp.dotfiles_repo;
        setExperienceState(safeExp);
        setGamingReadyTouchedManually(startupRecipe.experience.gaming_ready);
        setSoftware(materialized.software);
        setSoftwareAttribution(materialized.attribution);
        setActiveRecipeBanner(
          buildRecipeBanner(
            startupRecipe,
            materialized.software,
            activeCatalog,
          ),
        );
        void runSpeedtestFor(
          startupRecipe.distro_id,
          startupRecipe.region_profile,
          hostRes.timezone,
          proxy,
        );
        return;
      }

      if (regionTouchedRef.current || distroTouchedRef.current) {
        if (speedtestReqIdRef.current === 0) {
          void runSpeedtestFor(
            distroIdRef.current,
            localization.region_profile,
            localization.timezone,
            proxy,
          );
        }
        return;
      }

      const effectiveDistroId = distroIdRef.current;
      const effectiveRegion: RegionProfile = hostRes.region_profile;
      const effectiveTimezone = hostRes.timezone;

      setLocalizationState({
        locale: hostRes.posix_locale,
        timezone: hostRes.timezone,
        keyboard_layout: hostRes.keyboard_layout,
        keyboard_variant: hostRes.keyboard_variant,
        region_profile: hostRes.region_profile,
      });
      setExperienceState((prev) => ({
        ...prev,
        ime_preset: defaultImeForRegion(hostRes.region_profile),
        cjk_font_tuning: hostRes.region_profile !== "global",
      }));

      if (speedtestReqIdRef.current === 0) {
        void runSpeedtestFor(
          effectiveDistroId,
          effectiveRegion,
          effectiveTimezone,
          DEFAULT_PROXY,
        );
      }
    })();

    return () => {
      active = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isTauri]);

  const resolveAppDisplayName = useCallback(
    (id: string): string => {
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
    },
    [catalog, knownFlatpaks, uiLang],
  );

  const switchRegion = useCallback(
    (region: RegionProfile) => {
      if (isBusyRef.current) return;
      regionTouchedRef.current = true;
      speedtestReqIdRef.current += 1;
      setSpeedtesting(false);
      setSpeedtestError(null);
      setLocalizationState((prev) => ({
        ...prev,
        region_profile: region,
        locale: localeTouched
          ? prev.locale
          : defaultLocaleForRegion(region, hostInfo?.posix_locale),
      }));
      setExperienceState((prev) => ({
        ...prev,
        ime_preset: defaultImeForRegion(region),
        cjk_font_tuning: region !== "global",
      }));
      setMirrors({ iso: [], pkg: [], rpmfusion: [], flathub: [] });
      setSpeedtest(null);

      const cleaned = cleanSoftwareOnRegionSwitch({
        software,
        attribution: softwareAttribution,
        nextRegion: region,
        catalog,
      });
      setSoftware(cleaned.software);
      setSoftwareAttribution(cleaned.attribution);
      if (cleaned.removedAppIds.length > 0) {
        setRegionPrunedNotice(
          cleaned.removedAppIds.map((id) => resolveAppDisplayName(id)),
        );
      } else {
        setRegionPrunedNotice([]);
      }

      void runSpeedtestFor(distroId, region, localization.timezone, proxy);
    },
    [
      catalog,
      distroId,
      hostInfo?.posix_locale,
      localeTouched,
      localization.timezone,
      proxy,
      resolveAppDisplayName,
      runSpeedtestFor,
      software,
      softwareAttribution,
    ],
  );

  const dismissRegionPrunedNotice = useCallback(() => {
    setRegionPrunedNotice([]);
  }, []);

  const invalidateIsoInspection = useCallback(() => {
    inspectReqIdRef.current += 1;
    setInspectingIso(false);
    setIsoInspection(null);
    setIsoInspectError(null);
  }, []);

  const inspectLocalIso = useCallback(
    async (path: string, verifyChecksum: boolean) => {
      if (isBusyRef.current) return;
      const reqId = ++inspectReqIdRef.current;
      setInspectingIso(true);
      setIsoInspectError(null);
      try {
        const res = await gflApi.inspectLocalIso(
          path,
          distroId,
          verifyChecksum,
          proxy,
        );
        if (reqId !== inspectReqIdRef.current) return;
        setIsoInspection(res);
      } catch (err: unknown) {
        if (reqId !== inspectReqIdRef.current) return;
        setIsoInspection(null);
        setIsoInspectError(err instanceof Error ? err.message : String(err));
      } finally {
        if (reqId === inspectReqIdRef.current) {
          setInspectingIso(false);
        }
      }
    },
    [distroId, proxy],
  );

  const setDistroId = useCallback(
    (id: string) => {
      if (isBusyRef.current) return;
      distroTouchedRef.current = true;
      const distroChanged = id !== distroIdRef.current;
      distroIdRef.current = id;

      speedtestReqIdRef.current += 1;
      setSpeedtesting(false);
      setSpeedtestError(null);
      setDistroIdState(id);
      setMirrors({ iso: [], pkg: [], rpmfusion: [], flathub: [] });
      setSpeedtest(null);
      invalidateIsoInspection();
      if (distroChanged) {
        setSkipLocalChecksumState(false);
      }
      setBuildResult(null);
      setBuildError(null);
      setPipelineEvents([]);
      setVentoyImagePathState(null);
      void refreshVentoyTargets(null);

      const defaults = defaultOutputPathsForDistro(id);
      setOutputPaths((prev) => ({
        virtual_usb_image: outputPathsTouched.virtual_usb_image
          ? prev.virtual_usb_image
          : defaults.virtual_usb_image,
        vm_seed: outputPathsTouched.vm_seed ? prev.vm_seed : defaults.vm_seed,
        ventoy_bundle: outputPathsTouched.ventoy_bundle
          ? prev.ventoy_bundle
          : defaults.ventoy_bundle,
      }));
      void runSpeedtestFor(
        id,
        localization.region_profile,
        localization.timezone,
        proxy,
      );
    },
    [
      invalidateIsoInspection,
      localization.region_profile,
      localization.timezone,
      outputPathsTouched,
      proxy,
      refreshVentoyTargets,
      runSpeedtestFor,
    ],
  );

  const setSafetyMode = useCallback((mode: SafetyMode) => {
    if (isBusyRef.current) return;
    setSafetyModeState(mode);
  }, []);

  const setIncludeLiveEntry = useCallback((v: boolean) => {
    if (isBusyRef.current) return;
    setIncludeLiveEntryState(v);
  }, []);

  const autoLogin =
    safetyMode === "full_wipe_unattended" && output.mode !== "linux_to_go"
      ? false
      : preferredAutoLogin;

  const setAutoLogin = useCallback((v: boolean) => {
    if (isBusyRef.current) return;
    setPreferredAutoLogin(v);
  }, []);

  const setSshKeysInput = useCallback((v: string) => {
    if (isBusyRef.current) return;
    setSshKeysInputState(v);
    setBackendErrors((prev) => {
      if (!("identity.ssh_authorized_keys" in prev)) return prev;
      const copy = { ...prev };
      delete copy["identity.ssh_authorized_keys"];
      return copy;
    });
  }, []);

  const setEnableSshServer = useCallback((v: boolean) => {
    if (isBusyRef.current) return;
    setEnableSshServerState(v);
  }, []);

  const clearBackendError = useCallback((field: string) => {
    setBackendErrors((prev) => {
      if (!(field in prev)) return prev;
      const copy = { ...prev };
      delete copy[field];
      return copy;
    });
  }, []);

  const setDisplayName = useCallback(
    (name: string) => {
      if (isBusyRef.current) return;
      setDisplayNameState(name);
      clearBackendError("identity.display_name");
      const derived = deriveUsername(name);
      if (!usernameTouched) {
        setUsernameState(derived);
      }
      if (!hostnameTouched) {
        setHostnameState(`${derived}-pc`);
      }
    },
    [clearBackendError, hostnameTouched, usernameTouched],
  );

  const setUsername = useCallback(
    (u: string) => {
      if (isBusyRef.current) return;
      setUsernameTouched(true);
      setUsernameState(u);
      clearBackendError("identity.username");
      const cleanHost = u.replace(/_/g, "-").replace(/^-+|-+$/g, "");
      if (!hostnameTouched && cleanHost && /^[a-z0-9-]+$/.test(cleanHost)) {
        setHostnameState(`${cleanHost}-pc`);
      }
    },
    [clearBackendError, hostnameTouched],
  );

  const setPlainPassword = useCallback(
    (p: string) => {
      if (isBusyRef.current) return;
      setPlainPasswordState(p);
      clearBackendError("password");
    },
    [clearBackendError],
  );

  const setHostname = useCallback(
    (h: string) => {
      if (isBusyRef.current) return;
      setHostnameTouched(true);
      setHostnameState(h);
      clearBackendError("identity.hostname");
    },
    [clearBackendError],
  );

  const setLocalization = useCallback(
    (patch: Partial<LocalizationConfig>) => {
      if (isBusyRef.current) return;
      if (patch.locale !== undefined) {
        setLocaleTouched(true);
      }
      if (patch.region_profile !== undefined) {
        regionTouchedRef.current = true;
      }
      if (patch.timezone !== undefined) {
        clearBackendError("localization.timezone");
      }
      if (patch.keyboard_variant !== undefined) {
        clearBackendError("localization.keyboard_variant");
      }
      setLocalizationState((prev) => ({ ...prev, ...patch }));
    },
    [clearBackendError],
  );

  const setWifi = useCallback(
    (w: WifiConfig | null) => {
      if (isBusyRef.current) return;
      setWifiState(w);
      clearBackendError("network.wifi.ssid");
      clearBackendError("network.wifi.psk");
    },
    [clearBackendError],
  );

  const setProxy = useCallback(
    (patch: Partial<ProxyConfig>) => {
      if (isBusyRef.current) return;
      setProxyState((prev) => ({ ...prev, ...patch }));
      clearBackendError("network.proxy");
      clearBackendError("network.proxy.no_proxy");
    },
    [clearBackendError],
  );

  const setExperience = useCallback(
    (patch: Partial<ExperienceConfig>) => {
      if (isBusyRef.current) return;
      if (patch.gaming_ready !== undefined) {
        setGamingReadyTouchedManually(true);
      }
      if (patch.dotfiles_repo !== undefined) {
        clearBackendError("experience.dotfiles_repo");
        if (
          pendingRecipeDotfilesRepo &&
          (patch.dotfiles_repo ?? "").trim() !== pendingRecipeDotfilesRepo
        ) {
          setAllowPendingRecipeDotfilesState(false);
        }
      }
      setExperienceState((prev) => ({ ...prev, ...patch }));
    },
    [clearBackendError, pendingRecipeDotfilesRepo],
  );

  const setAllowPendingRecipeDotfiles = useCallback(
    (allow: boolean) => {
      if (isBusyRef.current) return;
      setAllowPendingRecipeDotfilesState(allow);
      clearBackendError("experience.dotfiles_repo");
      setExperienceState((prev) => {
        const next = { ...prev };
        if (allow && pendingRecipeDotfilesRepo) {
          next.dotfiles_repo = pendingRecipeDotfilesRepo;
        } else {
          delete next.dotfiles_repo;
        }
        return next;
      });
    },
    [clearBackendError, pendingRecipeDotfilesRepo],
  );

  const toggleGamingReadyExplicit = useCallback((next?: boolean) => {
    if (isBusyRef.current) return;
    setGamingReadyTouchedManually(true);
    setExperienceState((prev) => ({
      ...prev,
      gaming_ready: next ?? !prev.gaming_ready,
    }));
  }, []);

  const setOutput = useCallback(
    (patch: Partial<OutputConfig>) => {
      if (isBusyRef.current) return;
      if (patch.mode !== undefined) {
        outputModeTouchedRef.current = true;
      }
      if (patch.mode === "ventoy_bundle") {
        void refreshVentoyTargets(null);
      }
      // Auto-reveal external NVMe Portable SSD enclosures when entering Linux To Go mode
      if (
        patch.mode === "linux_to_go" &&
        !includeFixedUsbRef.current &&
        isTauri
      ) {
        includeFixedUsbRef.current = true;
        setIncludeFixedUsbState(true);
        void refreshUsbDisks(true);
      }
      setOutputState((prev) => {
        if (patch.mode && patch.mode !== prev.mode) {
          setPipelineEvents([]);
          setBenchmarkError(null);
        }
        if (
          (patch.mode && patch.mode !== prev.mode) ||
          (patch.target_disk_id !== undefined &&
            patch.target_disk_id !== prev.target_disk_id)
        ) {
          setRestoreUsbError(null);
          setRestoreUsbResult(null);
        }
        let nextIsoSource = patch.iso_source ?? prev.iso_source;
        if (
          patch.mode &&
          patch.mode !== prev.mode &&
          patch.iso_source === undefined &&
          prev.iso_source.kind === "local"
        ) {
          const lp = (prev.iso_source.local_path ?? "").trim().toLowerCase();
          if (patch.mode === "linux_to_go" && lp.endsWith(".iso")) {
            nextIsoSource = { kind: "download", local_path: null };
          } else if (
            prev.mode === "linux_to_go" &&
            (lp.endsWith(".zst") || lp.endsWith(".raw"))
          ) {
            nextIsoSource = { kind: "download", local_path: null };
          }
        }
        return { ...prev, ...patch, iso_source: nextIsoSource };
      });
      setBuildResult(null);
      setBuildError(null);
    },
    [isTauri, refreshUsbDisks, refreshVentoyTargets],
  );

  const setVentoyImagePath = useCallback((p: string | null) => {
    if (isBusyRef.current) return;
    setVentoyImagePathState(p);
  }, []);

  const setCopyIsoToVentoy = useCallback((v: boolean) => {
    if (isBusyRef.current) return;
    setCopyIsoToVentoyState(v);
  }, []);

  const setReplaceVentoyTemplates = useCallback((v: boolean) => {
    if (isBusyRef.current) return;
    setReplaceVentoyTemplatesState(v);
  }, []);

  const outputPath =
    output.mode === "usb_uefi" || output.mode === "linux_to_go"
      ? ""
      : outputPaths[output.mode];

  useEffect(() => {
    if (!isTauri || output.mode !== "ventoy_bundle") return;
    const trimmed = outputPaths.ventoy_bundle.trim();
    if (!trimmed) {
      setVentoyRecipes([]);
      return;
    }
    void refreshVentoyRecipes(trimmed);
  }, [isTauri, output.mode, outputPaths.ventoy_bundle, refreshVentoyRecipes]);

  const setOutputPath = useCallback(
    (p: string) => {
      if (isBusyRef.current) return;
      if (output.mode === "usb_uefi" || output.mode === "linux_to_go") return;
      const m: FileOutputMode = output.mode;
      setOutputPaths((prev) => ({ ...prev, [m]: p }));
      setOutputPathsTouched((prev) => ({ ...prev, [m]: true }));
    },
    [output.mode],
  );

  const setIncludeFixedUsb = useCallback(
    (v: boolean) => {
      if (isBusyRef.current) return;
      includeFixedUsbRef.current = v;
      setIncludeFixedUsbState(v);
      void refreshUsbDisks(v);
    },
    [refreshUsbDisks],
  );

  const setSkipLocalChecksum = useCallback((v: boolean) => {
    if (isBusyRef.current) return;
    setSkipLocalChecksumState(v);
  }, []);

  const triggerSpeedtest = useCallback(async () => {
    if (isBusyRef.current) return;
    await runSpeedtestFor(
      distroId,
      localization.region_profile,
      localization.timezone,
      proxy,
    );
  }, [
    distroId,
    localization.region_profile,
    localization.timezone,
    proxy,
    runSpeedtestFor,
  ]);

  const t = dictionaries[uiLang];

  const importWindowsWifi = useCallback(async (): Promise<WifiConfig | null> => {
    if (isBusyRef.current) return null;
    setWifiImporting(true);
    setWifiNote(null);
    try {
      const outcome = await gflApi.readCurrentWifiDetailed();
      if (outcome.status === "imported") {
        setWifiState(outcome.wifi);
        clearBackendError("network.wifi.ssid");
        clearBackendError("network.wifi.psk");
        return outcome.wifi;
      }
      if (outcome.status === "enterprise_unsupported") {
        setWifiNote(
          `${t.flashExtras.enterpriseWifiPrefix} "${outcome.ssid}" (${outcome.auth}) — ${t.flashExtras.enterpriseWifiDetail}`,
        );
        return null;
      }
      setWifiNote(t.step2.noActiveWifi);
      return null;
    } catch (e: unknown) {
      setWifiNote(e instanceof Error ? e.message : String(e));
      return null;
    } finally {
      setWifiImporting(false);
    }
  }, [
    clearBackendError,
    t.flashExtras.enterpriseWifiDetail,
    t.flashExtras.enterpriseWifiPrefix,
    t.step2.noActiveWifi,
  ]);

  const dismissRecipeBanner = useCallback(() => {
    setActiveRecipeBanner(null);
  }, []);

  const applyRecipe = useCallback(
    (recipe: GflRecipe) => {
      if (isBusyRef.current) return;
      distroTouchedRef.current = true;
      regionTouchedRef.current = true;
      const distroChanged = recipe.distro_id !== distroIdRef.current;
      distroIdRef.current = recipe.distro_id;

      setDistroIdState(recipe.distro_id);
      setIncludeLiveEntryState(recipe.include_live_entry);
      // Security invariant: imported recipes ALWAYS enforce Safe Mode.
      setSafetyModeState("interactive_storage");

      invalidateIsoInspection();
      if (distroChanged) {
        setSkipLocalChecksumState(false);
      }
      setBuildResult(null);
      setBuildError(null);
      setPipelineEvents([]);
      void refreshVentoyTargets(null);

      const defaults = defaultOutputPathsForDistro(recipe.distro_id);
      setOutputPaths((prev) => ({
        virtual_usb_image: outputPathsTouched.virtual_usb_image
          ? prev.virtual_usb_image
          : defaults.virtual_usb_image,
        vm_seed: outputPathsTouched.vm_seed ? prev.vm_seed : defaults.vm_seed,
        ventoy_bundle: outputPathsTouched.ventoy_bundle
          ? prev.ventoy_bundle
          : defaults.ventoy_bundle,
      }));

      setLocalizationState((prev) => ({
        ...prev,
        region_profile: recipe.region_profile,
        locale: localeTouched
          ? prev.locale
          : defaultLocaleForRegion(
              recipe.region_profile,
              hostInfo?.posix_locale,
            ),
      }));

      const materialized = materializeSoftwareSelection(
        recipe.software,
        recipe.experience.gaming_ready,
        recipe.region_profile,
        catalog,
      );
      // Security invariant: external `dotfiles_repo` is stripped by default until user checks opt-in!
      const extDotfiles = recipe.experience.dotfiles_repo?.trim() || null;
      setPendingRecipeDotfilesRepo(extDotfiles);
      setAllowPendingRecipeDotfilesState(false);
      const safeExp: ExperienceConfig = {
        ...recipe.experience,
        gaming_ready: materialized.gamingReady,
      };
      delete safeExp.dotfiles_repo;
      setExperienceState(safeExp);
      setGamingReadyTouchedManually(recipe.experience.gaming_ready);
      setSoftware(materialized.software);
      setSoftwareAttribution(materialized.attribution);
      setPreservedAppsNotice([]);
      setRegionPrunedNotice([]);

      setMirrors({ iso: [], pkg: [], rpmfusion: [], flathub: [] });
      setSpeedtest(null);
      setSpeedtestError(null);
      void runSpeedtestFor(
        recipe.distro_id,
        recipe.region_profile,
        localization.timezone,
        proxy,
      );

      setActiveRecipeBanner(
        buildRecipeBanner(recipe, materialized.software, catalog),
      );
    },
    [
      catalog,
      hostInfo?.posix_locale,
      invalidateIsoInspection,
      localeTouched,
      localization.timezone,
      outputPathsTouched,
      proxy,
      refreshVentoyTargets,
      runSpeedtestFor,
    ],
  );

  const visiblePresets = useMemo(
    () =>
      (catalog?.curated_presets ?? []).filter((p) =>
        isRegionAllowed(p.regions, localization.region_profile),
      ),
    [catalog, localization.region_profile],
  );

  const presetStatuses = useMemo(() => {
    const out: Record<string, PresetStatusSummary> = {};
    for (const p of visiblePresets) {
      out[p.id] = computePresetStatus(p, software);
    }
    return out;
  }, [software, visiblePresets]);

  const dismissPreservedAppsNotice = useCallback(() => {
    setPreservedAppsNotice([]);
  }, []);

  const togglePreset = useCallback(
    (presetId: string) => {
      if (isBusyRef.current) return;
      const preset = visiblePresets.find((p) => p.id === presetId);
      if (!preset) return;
      const res = applyPresetMasterToggle({
        preset,
        allVisiblePresets: visiblePresets,
        software,
        attribution: softwareAttribution,
        gamingReady: experience.gaming_ready,
        gamingReadyTouchedManually,
      });
      setSoftware(res.software);
      setSoftwareAttribution(res.attribution);
      if (res.gamingReady !== experience.gaming_ready) {
        setExperienceState((prev) => ({
          ...prev,
          gaming_ready: res.gamingReady,
        }));
      }
      if (res.preservedAppIds.length > 0) {
        setPreservedAppsNotice(
          res.preservedAppIds.map((id) => resolveAppDisplayName(id)),
        );
      } else {
        setPreservedAppsNotice([]);
      }
    },
    [
      experience.gaming_ready,
      gamingReadyTouchedManually,
      resolveAppDisplayName,
      software,
      softwareAttribution,
      visiblePresets,
    ],
  );

  const toggleCuratedApp = useCallback(
    (appId: string, viaPresetId?: string) => {
      if (isBusyRef.current) return;
      const res = applySingleAppToggle({
        kind: "curated",
        appId,
        viaPresetId,
        software,
        attribution: softwareAttribution,
      });
      setSoftware(res.software);
      setSoftwareAttribution(res.attribution);
      setPreservedAppsNotice([]);
    },
    [software, softwareAttribution],
  );

  const toggleFlatpakApp = useCallback(
    (item: FlathubAppCard | string, viaPresetId?: string) => {
      if (isBusyRef.current) return;
      const id = typeof item === "string" ? item : item.app_id;
      if (typeof item !== "string") {
        registerFlatpakCards([item]);
      }
      const res = applySingleAppToggle({
        kind: "flatpak",
        appId: id,
        viaPresetId,
        software,
        attribution: softwareAttribution,
      });
      setSoftware(res.software);
      setSoftwareAttribution(res.attribution);
      setPreservedAppsNotice([]);
    },
    [registerFlatpakCards, software, softwareAttribution],
  );

  const clearAllSelectedApps = useCallback(() => {
    if (isBusyRef.current) return;
    setSoftware({ preset_ids: [], curated_ids: [], flatpak_ids: [] });
    setSoftwareAttribution({ curatedSources: {}, flatpakSources: {} });
    setPreservedAppsNotice([]);
    if (!gamingReadyTouchedManually) {
      setExperienceState((prev) => ({ ...prev, gaming_ready: false }));
    }
  }, [gamingReadyTouchedManually]);

  const selectedAppCount =
    software.curated_ids.length + software.flatpak_ids.length;

  const markFieldTouched = useCallback((field: string) => {
    setTouchedFields((prev) =>
      prev[field] ? prev : { ...prev, [field]: true },
    );
  }, []);

  const markSubmitAttempted = useCallback(() => {
    setSubmitAttempted(true);
  }, []);

  const clearPendingFocus = useCallback(() => {
    setPendingFocusDomId(null);
  }, []);

  const jumpToField = useCallback(
    (targetSection: WorkbenchSection, domId?: string) => {
      setSection(targetSection);
      if (domId) {
        setPendingFocusDomId(domId);
      }
    },
    [],
  );

  const parsedSshKeys = useMemo(
    () => parseSshAuthorizedKeysInput(sshKeysInput),
    [sshKeysInput],
  );

  const readiness = useMemo(() => {
    const v = t.step2.validation;
    const rm = t.flashExtras.readinessMsgs;
    const rawSummary = evaluateWorkbenchReadiness(
      {
        displayName,
        username,
        plainPassword,
        hostname,
        timezone: localization.timezone,
        keyboardVariant: localization.keyboard_variant,
        wifi,
        proxy,
        output,
        outputPath,
        usbDisks,
        usbBenchmarks,
        isoInspection,
        skipLocalChecksum,
        copyIsoToVentoy,
        sshAuthorizedKeys: parsedSshKeys,
        dotfilesRepo: experience.dotfiles_repo ?? null,
      },
      {
        displayName: v.displayName,
        usernameFormat: v.usernameFormat,
        usernameReserved: (u) => `${v.usernameReserved}\`${u}\``,
        passwordShort: v.passwordShort,
        hostname: v.hostname,
        timezone: v.timezone,
        keyboardVariant: v.keyboardVariant,
        wifiSsid: v.wifiSsid,
        wifiPsk: v.wifiPsk,
        proxyEmpty: v.proxyEmpty,
        proxyInvalidUrl: (u) => `${v.proxyInvalidUrl}\`${u}\``,
        noProxyInvalid: v.noProxyInvalid,
        sshKeyInvalid: t.accountExtras.sshKeyInvalid,
        dotfilesInvalid: t.step1.dotfilesInvalid,
        passwordPending: rm.passwordPending,
        usbTargetMissing: rm.usbTargetMissing,
        outputPathMissing: rm.outputPathMissing,
        localIsoMissing: rm.localIsoMissing,
        localIsoLayoutInvalid: rm.localIsoLayoutInvalid,
        localIsoChecksumMismatch: rm.localIsoChecksumMismatch,
        togoDiskTooSmall: rm.togoDiskTooSmall,
        togoSpeedTooSlow: rm.togoSpeedTooSlow,
        localToGoImageMissing: rm.localToGoImageMissing,
        localToGoImageInvalidExt: rm.localToGoImageInvalidExt,
      },
    );
    if (isTauri) {
      return rawSummary;
    }
    const webIssues = rawSummary.issues.filter(
      (iss) =>
        !(iss.field === "password" && iss.kind === "incomplete") &&
        iss.field !== "output.target_disk_id",
    );
    const webStatus: Record<
      WorkbenchSection,
      "ready" | "incomplete" | "error"
    > = {
      system: "ready",
      account: "ready",
      network: "ready",
      apps: "ready",
      flash: "ready",
    };
    for (const iss of webIssues) {
      if (iss.kind === "invalid") {
        webStatus[iss.section] = "error";
      } else if (webStatus[iss.section] === "ready") {
        webStatus[iss.section] = "incomplete";
      }
    }
    return {
      ...rawSummary,
      issues: webIssues,
      sectionStatus: webStatus,
      canBuild: webIssues.length === 0,
    };
  }, [
    isTauri,
    copyIsoToVentoy,
    displayName,
    experience.dotfiles_repo,
    hostname,
    isoInspection,
    localization.keyboard_variant,
    localization.timezone,
    output,
    outputPath,
    parsedSshKeys,
    plainPassword,
    proxy,
    skipLocalChecksum,
    t.accountExtras.sshKeyInvalid,
    t.flashExtras.readinessMsgs,
    t.step1.dotfilesInvalid,
    t.step2.validation,
    usbBenchmarks,
    usbDisks,
    username,
    wifi,
  ]);

  const visibleFieldError = useCallback(
    (field: string): string | undefined => {
      if (backendErrors[field]) return backendErrors[field];
      const err = readiness.fieldErrors[field];
      if (!err) return undefined;
      if (
        field === "password" &&
        plainPassword.length === 0 &&
        !submitAttempted
      ) {
        return undefined;
      }
      if (submitAttempted || touchedFields[field]) {
        return err;
      }
      return undefined;
    },
    [
      backendErrors,
      plainPassword.length,
      readiness.fieldErrors,
      submitAttempted,
      touchedFields,
    ],
  );

  const assembleIntentWithHash = useCallback(
    (password_sha512: string): UserIntent => {
      const normalizedWifi: WifiConfig | null =
        wifi && wifi.ssid.trim()
          ? {
              ssid: wifi.ssid,
              security: wifi.security ?? (wifi.psk ? "wpa_psk" : "open"),
              psk:
                (wifi.security ?? (wifi.psk ? "wpa_psk" : "open")) === "open"
                  ? null
                  : wifi.psk,
              hidden: wifi.hidden,
              inherited_from_windows: wifi.inherited_from_windows,
            }
          : null;

      const cleanDotfiles = experience.dotfiles_repo?.trim() || "";
      const normalizedExperience: ExperienceConfig = {
        ...experience,
      };
      if (cleanDotfiles) {
        normalizedExperience.dotfiles_repo = cleanDotfiles;
      } else {
        delete normalizedExperience.dotfiles_repo;
      }

      const effectiveSafetyMode: SafetyMode =
        output.mode === "linux_to_go" ? "interactive_storage" : safetyMode;

      return {
        schema_version: 1,
        target: {
          distro_id: distroId,
          safety_mode: effectiveSafetyMode,
          include_live_entry: includeLiveEntry,
        },
        identity: {
          display_name: displayName.trim(),
          username: username.trim(),
          password_sha512,
          hostname: hostname.trim(),
          auto_login: autoLogin,
          ...(parsedSshKeys.length > 0
            ? { ssh_authorized_keys: parsedSshKeys }
            : {}),
          ...(enableSshServer ? { enable_ssh_server: true } : {}),
        },
        localization: {
          ...localization,
          timezone: localization.timezone.trim(),
          keyboard_variant: localization.keyboard_variant?.trim() || null,
        },
        network: {
          wifi: normalizedWifi,
          proxy: {
            mode: proxy.mode,
            http_url: proxy.http_url?.trim() || null,
            https_url: proxy.https_url?.trim() || null,
            no_proxy: proxy.no_proxy.trim() || "localhost,127.0.0.1,::1",
          },
        },
        mirrors,
        experience: normalizedExperience,
        software: {
          preset_ids: [],
          curated_ids: software.curated_ids,
          flatpak_ids: software.flatpak_ids,
        },
        output,
      };
    },
    [
      autoLogin,
      displayName,
      distroId,
      enableSshServer,
      experience,
      hostname,
      includeLiveEntry,
      localization,
      mirrors,
      output,
      parsedSshKeys,
      proxy,
      safetyMode,
      software.curated_ids,
      software.flatpak_ids,
      username,
      wifi,
    ],
  );

  const buildMaterializedIntent = useCallback(async (): Promise<UserIntent> => {
    const password_sha512 = await gflApi.hashPassword(plainPassword);
    return assembleIntentWithHash(password_sha512);
  }, [assembleIntentWithHash, plainPassword]);

  const buildPreviewIntent = useCallback(async (): Promise<{
    intent: UserIntent;
    usedPlaceholderPassword: boolean;
  }> => {
    if ([...plainPassword].length >= 4) {
      const password_sha512 = await gflApi.hashPassword(plainPassword);
      return {
        intent: assembleIntentWithHash(password_sha512),
        usedPlaceholderPassword: false,
      };
    }
    return {
      intent: assembleIntentWithHash(PREVIEW_UNSET_PASSWORD_SENTINEL),
      usedPlaceholderPassword: true,
    };
  }, [assembleIntentWithHash, plainPassword]);

  const exportCurrentRecipe = useCallback(
    async (
      name?: string,
      description?: string,
    ): Promise<RecipeExportResponse> => {
      const intent = assembleIntentWithHash(PREVIEW_UNSET_PASSWORD_SENTINEL);
      return gflApi.exportRecipe(
        intent,
        name?.trim() ? name : null,
        description?.trim() ? description : null,
      );
    },
    [assembleIntentWithHash],
  );

  const importRecipeFromInput = useCallback(
    async (rawInput: string): Promise<GflRecipe> => {
      if (isBusyRef.current) {
        throw new Error("Cannot import recipe while a media build is running.");
      }
      const trimmed = rawInput.trim();
      if (!trimmed) {
        throw new Error(
          "Please paste a #r= share link or valid .gfl.json content.",
        );
      }
      const imported = await gflApi.importRecipe(trimmed);
      const validated = validateRecipe(imported, catalog);
      applyRecipe(validated);
      return validated;
    },
    [applyRecipe, catalog],
  );

  const resetSavedPreferences = useCallback(() => {
    if (isBusyRef.current) return;
    clearSavedPreferences();
    distroIdRef.current = "ubuntu-26.04-lts-desktop";
    setDistroIdState("ubuntu-26.04-lts-desktop");
    setSafetyModeState("interactive_storage");
    setIncludeLiveEntryState(true);
    setOutputState((prev) => ({
      ...prev,
      bundle_offline_packages: true,
    }));
    setDisplayNameState("Alex Morgan");
    setUsernameState("alex");
    setUsernameTouched(false);
    setPlainPasswordState("");
    setHostnameState("alex-pc");
    setHostnameTouched(false);
    setPreferredAutoLogin(true);
    setSshKeysInputState("");
    setEnableSshServerState(false);
    const nextRegion = hostInfo?.region_profile ?? "global";
    const nextTz = hostInfo?.timezone ?? "America/Los_Angeles";
    setLocalizationState({
      locale: hostInfo?.posix_locale ?? "en_US.UTF-8",
      timezone: nextTz,
      keyboard_layout: hostInfo?.keyboard_layout ?? "us",
      keyboard_variant: hostInfo?.keyboard_variant ?? null,
      region_profile: nextRegion,
    });
    setLocaleTouched(false);
    setWifiState(null);
    setWifiNote(null);
    setProxyState(DEFAULT_PROXY);
    const freshSw = materializeSoftwareSelection(
      { preset_ids: ["everyday"], curated_ids: [], flatpak_ids: [] },
      false,
      nextRegion,
      catalog,
    );
    setExperienceState({
      ime_preset: defaultImeForRegion(nextRegion),
      cjk_font_tuning: nextRegion !== "global",
      auto_gpu_driver: true,
      multimedia_codecs: true,
      gaming_ready: freshSw.gamingReady,
      windows_like_desktop: true,
    });
    setGamingReadyTouchedManually(false);
    setPendingRecipeDotfilesRepo(null);
    setAllowPendingRecipeDotfilesState(false);
    setSoftware(freshSw.software);
    setSoftwareAttribution(freshSw.attribution);
    setActiveRecipeBanner(null);
    setPreservedAppsNotice([]);
    setRegionPrunedNotice([]);
    setTouchedFields({});
    setSubmitAttempted(false);
    setBackendErrors({});
    setBuildError(null);
    setBuildResult(null);
    setPipelineEvents([]);
    void runSpeedtestFor(
      "ubuntu-26.04-lts-desktop",
      nextRegion,
      nextTz,
      DEFAULT_PROXY,
    );
  }, [catalog, hostInfo, runSpeedtestFor]);

  const cancelActiveBuild = useCallback(async () => {
    if (!building || cancellingBuild) return;
    setCancellingBuild(true);
    try {
      await gflApi.cancelBuild();
    } catch {
      // Ignore IPC error
    }
  }, [building, cancellingBuild]);

  const clearRestoreUsbStatus = useCallback(() => {
    setRestoreUsbError(null);
    setRestoreUsbResult(null);
  }, []);

  const restoreSelectedUsb = useCallback(
    async (label?: string) => {
      if (isBusyRef.current) return;
      const targetId = output.target_disk_id;
      if (!targetId) return;
      const selectedDisk = usbDisks.find((d) => d.disk_id === targetId);
      setRestoringUsb(true);
      setRestoreUsbError(null);
      setRestoreUsbResult(null);
      try {
        const sanitizedLabel = (label ?? "")
          .trim()
          .replace(/[^A-Za-z0-9_-]/g, "")
          .slice(0, 11)
          .toUpperCase();
        const res = await gflApi.restoreUsbDisk({
          disk_id: targetId,
          label: sanitizedLabel || "USB_DRIVE",
          allow_fixed_usb: includeFixedUsb,
          expected_disk_size: selectedDisk?.size_bytes ?? null,
          expected_disk_serial: selectedDisk?.serial ?? null,
        });
        setRestoreUsbResult(res);
        setUsbBenchmarks((prev) => {
          if (!(targetId in prev)) return prev;
          const copy = { ...prev };
          delete copy[targetId];
          return copy;
        });
        await refreshUsbDisks();
      } catch (err: unknown) {
        setRestoreUsbError(err instanceof Error ? err.message : String(err));
      } finally {
        setRestoringUsb(false);
      }
    },
    [includeFixedUsb, output.target_disk_id, refreshUsbDisks, usbDisks],
  );

  const startBuild = useCallback(async () => {
    if (isBusyRef.current) return;
    setSubmitAttempted(true);
    if (!readiness.canBuild) {
      const firstIssue = readiness.issues[0];
      if (firstIssue && firstIssue.section !== "flash") {
        setSection(firstIssue.section);
        setPendingFocusDomId(firstIssue.domId);
      }
      return;
    }

    setBuilding(true);
    setCancellingBuild(false);
    setBuildError(null);
    setBuildResult(null);
    setBackendErrors({});
    setRestoreUsbError(null);
    setRestoreUsbResult(null);
    setPipelineEvents([]);

    try {
      const intent = await buildMaterializedIntent();
      await gflApi.validateIntent(intent);

      const selectedDisk = usbDisks.find(
        (d) => d.disk_id === intent.output.target_disk_id,
      );
      const res = await gflApi.executeBuild(
        {
          intent,
          output_path: outputPath.trim() || null,
          allow_fixed_usb: includeFixedUsb,
          expected_disk_size: selectedDisk?.size_bytes ?? null,
          expected_disk_serial: selectedDisk?.serial ?? null,
          skip_local_checksum: skipLocalChecksum,
          ventoy_image_path:
            intent.output.mode === "ventoy_bundle" ? ventoyImagePath : null,
          copy_iso_to_ventoy:
            intent.output.mode === "ventoy_bundle" ? copyIsoToVentoy : false,
          replace_ventoy_templates:
            intent.output.mode === "ventoy_bundle"
              ? replaceVentoyTemplates
              : false,
        },
        (ev) => {
          setPipelineEvents((prev) => [...prev.slice(-29), ev]);
        },
      );
      setBuildResult(res);
    } catch (err: unknown) {
      if (Array.isArray(err)) {
        const mapped: Record<string, string> = {};
        for (const e of err as FieldValidationError[]) {
          mapped[e.field] = e.reason;
        }
        setBackendErrors(mapped);
        setBuildError(
          (err as FieldValidationError[])
            .map((e) => `${e.field}: ${e.reason}`)
            .join("; "),
        );
      } else if (err instanceof Error) {
        setBuildError(err.message);
      } else {
        setBuildError(String(err));
      }
    } finally {
      setBuilding(false);
      setCancellingBuild(false);
      void refreshIsoCache();
      void refreshOfflineCache();
      if (output.mode === "ventoy_bundle" && outputPath.trim()) {
        void refreshVentoyTargets(outputPath.trim());
        void refreshVentoyRecipes(outputPath.trim());
      }
    }
  }, [
    buildMaterializedIntent,
    copyIsoToVentoy,
    includeFixedUsb,
    output.mode,
    outputPath,
    readiness.canBuild,
    readiness.issues,
    refreshIsoCache,
    refreshOfflineCache,
    refreshVentoyRecipes,
    refreshVentoyTargets,
    replaceVentoyTemplates,
    skipLocalChecksum,
    usbDisks,
    ventoyImagePath,
  ]);

  const envValue = useMemo<EnvironmentContextValue>(
    () => ({
      isTauri,
      uiLang,
      setUiLang,
      t,
      catalog,
      catalogSource,
      hostInfo,
      hostPreflight,
      webDownloadOs,
      setWebDownloadOs,
    }),
    [
      catalog,
      catalogSource,
      hostInfo,
      hostPreflight,
      isTauri,
      setUiLang,
      t,
      uiLang,
      webDownloadOs,
    ],
  );

  const intentValue = useMemo<IntentConfigContextValue>(
    () => ({
      isBusy,
      section,
      setSection,
      pendingFocusDomId,
      clearPendingFocus,
      jumpToField,
      distroId,
      setDistroId,
      safetyMode,
      setSafetyMode,
      includeLiveEntry,
      setIncludeLiveEntry,
      displayName,
      setDisplayName,
      username,
      setUsername,
      usernameTouched,
      plainPassword,
      setPlainPassword,
      hostname,
      setHostname,
      hostnameTouched,
      autoLogin,
      setAutoLogin,
      sshKeysInput,
      setSshKeysInput,
      enableSshServer,
      setEnableSshServer,
      localization,
      setLocalization,
      switchRegion,
      regionPrunedNotice,
      dismissRegionPrunedNotice,
      wifi,
      setWifi,
      proxy,
      setProxy,
      experience,
      setExperience,
      toggleGamingReadyExplicit,
      pendingRecipeDotfilesRepo,
      allowPendingRecipeDotfiles,
      setAllowPendingRecipeDotfiles,
      software,
      selectedAppCount,
      presetStatuses,
      preservedAppsNotice,
      dismissPreservedAppsNotice,
      togglePreset,
      toggleCuratedApp,
      toggleFlatpakApp,
      clearAllSelectedApps,
      output,
      setOutput,
      outputPath,
      setOutputPath,
      ventoyImagePath,
      setVentoyImagePath,
      copyIsoToVentoy,
      setCopyIsoToVentoy,
      replaceVentoyTemplates,
      setReplaceVentoyTemplates,
      activeRecipeBanner,
      dismissRecipeBanner,
      applyRecipe,
      exportCurrentRecipe,
      importRecipeFromInput,
      resetSavedPreferences,
      buildMaterializedIntent,
      buildPreviewIntent,
      touchedFields,
      markFieldTouched,
      submitAttempted,
      markSubmitAttempted,
      readiness,
      visibleFieldError,
    }),
    [
      activeRecipeBanner,
      allowPendingRecipeDotfiles,
      applyRecipe,
      autoLogin,
      buildMaterializedIntent,
      buildPreviewIntent,
      clearAllSelectedApps,
      clearPendingFocus,
      copyIsoToVentoy,
      dismissPreservedAppsNotice,
      dismissRecipeBanner,
      dismissRegionPrunedNotice,
      displayName,
      distroId,
      enableSshServer,
      experience,
      exportCurrentRecipe,
      hostname,
      hostnameTouched,
      importRecipeFromInput,
      includeLiveEntry,
      isBusy,
      jumpToField,
      localization,
      markFieldTouched,
      markSubmitAttempted,
      output,
      outputPath,
      pendingFocusDomId,
      pendingRecipeDotfilesRepo,
      plainPassword,
      preservedAppsNotice,
      presetStatuses,
      proxy,
      readiness,
      regionPrunedNotice,
      replaceVentoyTemplates,
      resetSavedPreferences,
      safetyMode,
      section,
      selectedAppCount,
      setAllowPendingRecipeDotfiles,
      setAutoLogin,
      setCopyIsoToVentoy,
      setDisplayName,
      setDistroId,
      setEnableSshServer,
      setExperience,
      setHostname,
      setIncludeLiveEntry,
      setLocalization,
      setOutput,
      setOutputPath,
      setPlainPassword,
      setProxy,
      setReplaceVentoyTemplates,
      setSafetyMode,
      setSshKeysInput,
      setUsername,
      setVentoyImagePath,
      setWifi,
      software,
      sshKeysInput,
      submitAttempted,
      switchRegion,
      toggleCuratedApp,
      toggleFlatpakApp,
      toggleGamingReadyExplicit,
      togglePreset,
      touchedFields,
      username,
      usernameTouched,
      ventoyImagePath,
      visibleFieldError,
      wifi,
    ],
  );

  const diagnosticsValue = useMemo<DiagnosticsContextValue>(
    () => ({
      mirrors,
      speedtest,
      speedtesting,
      speedtestError,
      triggerSpeedtest,
      includeFixedUsb,
      setIncludeFixedUsb,
      usbDisks,
      refreshUsbDisks,
      usbBenchmarks,
      benchmarkingDiskId,
      benchmarkError,
      runUsbBenchmark,
      isoCache,
      refreshIsoCache,
      deleteCachedIsoFile,
      offlineCache,
      clearingOfflineCache,
      refreshOfflineCache,
      clearOfflineCacheFiles,
      ventoyTargets,
      refreshVentoyTargets,
      ventoyRecipes,
      loadingVentoyRecipes,
      refreshVentoyRecipes,
      removeVentoyRecipeEntry,
      isoInspection,
      setIsoInspection,
      inspectingIso,
      isoInspectError,
      inspectLocalIso,
      invalidateIsoInspection,
      skipLocalChecksum,
      setSkipLocalChecksum,
      knownFlatpaks,
      registerFlatpakCards,
      flathubQuery,
      setFlathubQuery,
      flathubCategory,
      setFlathubCategory,
      flathubResults,
      flathubSearching,
      wifiImporting,
      wifiNote,
      setWifiNote,
      importWindowsWifi,
    }),
    [
      benchmarkError,
      benchmarkingDiskId,
      clearOfflineCacheFiles,
      clearingOfflineCache,
      deleteCachedIsoFile,
      flathubCategory,
      flathubQuery,
      flathubResults,
      flathubSearching,
      importWindowsWifi,
      includeFixedUsb,
      inspectLocalIso,
      inspectingIso,
      invalidateIsoInspection,
      isoCache,
      isoInspectError,
      isoInspection,
      knownFlatpaks,
      loadingVentoyRecipes,
      mirrors,
      offlineCache,
      refreshIsoCache,
      refreshOfflineCache,
      refreshUsbDisks,
      refreshVentoyRecipes,
      refreshVentoyTargets,
      registerFlatpakCards,
      removeVentoyRecipeEntry,
      runUsbBenchmark,
      setIncludeFixedUsb,
      setSkipLocalChecksum,
      skipLocalChecksum,
      speedtest,
      speedtestError,
      speedtesting,
      triggerSpeedtest,
      usbBenchmarks,
      usbDisks,
      ventoyRecipes,
      ventoyTargets,
      wifiImporting,
      wifiNote,
    ],
  );

  const buildValue = useMemo<BuildPipelineContextValue>(
    () => ({
      building,
      cancellingBuild,
      restoringUsb,
      isBusy,
      pipelineEvents,
      buildError,
      buildResult,
      restoreUsbError,
      restoreUsbResult,
      clearRestoreUsbStatus,
      restoreSelectedUsb,
      cancelActiveBuild,
      startBuild,
    }),
    [
      buildError,
      buildResult,
      building,
      cancelActiveBuild,
      cancellingBuild,
      clearRestoreUsbStatus,
      isBusy,
      pipelineEvents,
      restoreSelectedUsb,
      restoreUsbError,
      restoreUsbResult,
      restoringUsb,
      startBuild,
    ],
  );

  return (
    <EnvironmentContext.Provider value={envValue}>
      <IntentConfigContext.Provider value={intentValue}>
        <DiagnosticsContext.Provider value={diagnosticsValue}>
          <BuildPipelineContext.Provider value={buildValue}>
            {children}
          </BuildPipelineContext.Provider>
        </DiagnosticsContext.Provider>
      </IntentConfigContext.Provider>
    </EnvironmentContext.Provider>
  );
}

/** Combined compatibility facade for modals or callers needing cross-slice access. */
export function useWizard() {
  const env = useEnvironment();
  const intent = useIntentConfig();
  const diag = useDiagnostics();
  const build = useBuildPipeline();

  const step = SECTION_ORDER.indexOf(intent.section) as WizardStep;
  const setStep = (s: WizardStep) => {
    const target = SECTION_ORDER[s] ?? "system";
    intent.setSection(target);
  };

  return {
    ...env,
    ...intent,
    ...diag,
    ...build,
    step,
    setStep,
    fieldErrors: intent.readiness.fieldErrors,
    clearFieldError: intent.markFieldTouched,
    validateStep2BeforeNext: () => {
      intent.markSubmitAttempted();
      return Object.keys(intent.readiness.fieldErrors).length === 0;
    },
  };
}
