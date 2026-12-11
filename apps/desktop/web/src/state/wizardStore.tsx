import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import rawCatalog from "../../../../../catalog/catalog.v1.json";
import { dictionaries, type UiLang } from "../i18n";
import type { Dictionary } from "../i18n/en";
import { gflApi, isTauriRuntime } from "../lib/ipc";
import { decodeRecipeShareInput, validateRecipe } from "../lib/recipe";
import { RESERVED_USERNAMES, validateStep2Fields } from "../lib/validation";
import type {
  BuildResult,
  ExperienceConfig,
  FieldValidationError,
  FlathubAppCard,
  GflRecipe,
  HostInfoResponse,
  HostPreflightReport,
  ImePreset,
  IsoInspectResult,
  LocalizationConfig,
  MirrorSelection,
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
  UserIntent,
  WifiConfig,
} from "../types/gfl";

export type WizardStep = 0 | 1 | 2 | 3;
type FileOutputMode = Exclude<OutputMode, "usb_uefi">;

export interface ActiveRecipeBanner {
  title: string;
  distroName: string;
  itemCount: number;
}

const BUNDLED_CATALOG = rawCatalog as unknown as RemoteCatalog;

const DEFAULT_PROXY: ProxyConfig = {
  mode: "none",
  http_url: null,
  https_url: null,
  no_proxy: "localhost,127.0.0.1,::1",
};

// Static valid SHA-512 crypt placeholder used strictly for zero-IPC-hash recipe exports
// (`GflRecipe::from_intent` discards `identity` immediately).
const DUMMY_RECIPE_EXPORT_PASSWORD_HASH =
  "$6$rounds=5000$gflrecipeexport$rOSFkZBTX7k4.ssVoQE3FW2fg58Pfc.QY7fbcwIoUOQ35p3vDkb1PnByix4kGGmax3oj7EtbCZ1QKHnlo/oeC0";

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

function filterSoftwareByRegion(
  sw: SoftwareSelection,
  region: RegionProfile,
  cat: RemoteCatalog | null,
): SoftwareSelection {
  if (!cat) return sw;
  const allowedPresets = new Set(
    cat.curated_presets
      .filter((p) => p.regions.includes("*") || p.regions.includes(region))
      .map((p) => p.id),
  );
  const allowedApps = new Set(
    cat.curated_apps
      .filter((a) => a.regions.includes("*") || a.regions.includes(region))
      .map((a) => a.id),
  );
  return {
    preset_ids: sw.preset_ids.filter((id) => allowedPresets.has(id)),
    curated_ids: sw.curated_ids.filter((id) => allowedApps.has(id)),
    flatpak_ids: sw.flatpak_ids,
  };
}

function buildRecipeBanner(
  recipe: GflRecipe,
  cat: RemoteCatalog | null,
): ActiveRecipeBanner {
  const distroName =
    cat?.distros.find((d) => d.id === recipe.distro_id)?.name ??
    recipe.distro_id;
  const itemCount =
    recipe.software.preset_ids.length +
    recipe.software.curated_ids.length +
    recipe.software.flatpak_ids.length;
  return {
    title: recipe.name?.trim() || distroName,
    distroName,
    itemCount,
  };
}

interface WizardContextValue {
  isTauri: boolean;
  uiLang: UiLang;
  setUiLang: (lang: UiLang) => void;
  t: Dictionary;
  step: WizardStep;
  setStep: (s: WizardStep) => void;
  catalog: RemoteCatalog | null;
  catalogSource: string;
  hostInfo: HostInfoResponse | null;
  hostPreflight: HostPreflightReport | null;
  distroId: string;
  setDistroId: (id: string) => void;
  safetyMode: SafetyMode;
  setSafetyMode: (mode: SafetyMode) => void;
  includeLiveEntry: boolean;
  setIncludeLiveEntry: (v: boolean) => void;
  displayName: string;
  setDisplayName: (name: string) => void;
  username: string;
  setUsername: (u: string) => void;
  plainPassword: string;
  setPlainPassword: (p: string) => void;
  hostname: string;
  setHostname: (h: string) => void;
  autoLogin: boolean;
  setAutoLogin: (v: boolean) => void;
  localization: LocalizationConfig;
  setLocalization: (patch: Partial<LocalizationConfig>) => void;
  switchRegion: (region: RegionProfile) => void;
  wifi: WifiConfig | null;
  setWifi: (w: WifiConfig | null) => void;
  proxy: ProxyConfig;
  setProxy: (patch: Partial<ProxyConfig>) => void;
  mirrors: MirrorSelection;
  speedtest: SpeedtestBundle | null;
  speedtesting: boolean;
  speedtestError: string | null;
  triggerSpeedtest: () => Promise<void>;
  experience: ExperienceConfig;
  setExperience: (patch: Partial<ExperienceConfig>) => void;
  software: SoftwareSelection;
  togglePreset: (presetId: string) => void;
  toggleCuratedApp: (appId: string) => void;
  toggleFlatpakApp: (card: FlathubAppCard | string) => void;
  knownFlatpaks: Record<string, FlathubAppCard>;
  registerFlatpakCards: (cards: FlathubAppCard[]) => void;
  activeRecipeBanner: ActiveRecipeBanner | null;
  dismissRecipeBanner: () => void;
  applyRecipe: (recipe: GflRecipe) => void;
  exportCurrentRecipe: (
    name?: string,
    description?: string,
  ) => Promise<RecipeExportResponse>;
  importRecipeFromInput: (rawInput: string) => Promise<GflRecipe>;
  output: OutputConfig;
  setOutput: (patch: Partial<OutputConfig>) => void;
  outputPath: string;
  setOutputPath: (p: string) => void;
  includeFixedUsb: boolean;
  setIncludeFixedUsb: (v: boolean) => void;
  usbDisks: PhysicalDisk[];
  refreshUsbDisks: (includeFixed?: boolean) => Promise<void>;
  restoringUsb: boolean;
  restoreUsbError: string | null;
  restoreUsbResult: RestoredUsb | null;
  clearRestoreUsbStatus: () => void;
  restoreSelectedUsb: (label?: string) => Promise<void>;
  isoInspection: IsoInspectResult | null;
  setIsoInspection: (r: IsoInspectResult | null) => void;
  skipLocalChecksum: boolean;
  setSkipLocalChecksum: (v: boolean) => void;
  fieldErrors: Record<string, string>;
  clearFieldError: (field: string) => void;
  buildMaterializedIntent: () => Promise<UserIntent>;
  validateStep2BeforeNext: () => boolean;
  pipelineEvents: PipelineEvent[];
  building: boolean;
  buildError: string | null;
  buildResult: BuildResult | null;
  startBuild: () => Promise<void>;
}

const WizardContext = createContext<WizardContextValue | null>(null);

export function WizardProvider({ children }: { children: ReactNode }) {
  const isTauri = useMemo(() => isTauriRuntime(), []);
  const [uiLang, setUiLangState] = useState<UiLang>("en");
  const uiLangTouchedRef = useRef<boolean>(false);
  const regionTouchedRef = useRef<boolean>(false);
  const distroTouchedRef = useRef<boolean>(false);
  const outputModeTouchedRef = useRef<boolean>(false);

  const [step, setStep] = useState<WizardStep>(0);

  // Seed catalog immediately from bundled JSON so Step 1 renders on frame 0 without waiting on network I/O.
  const [catalog, setCatalog] = useState<RemoteCatalog | null>(BUNDLED_CATALOG);
  const [catalogSource, setCatalogSource] = useState<string>("bundled");
  const [hostInfo, setHostInfo] = useState<HostInfoResponse | null>(null);
  const [hostPreflight, setHostPreflight] =
    useState<HostPreflightReport | null>(null);

  const [distroId, setDistroIdState] = useState<string>(
    "ubuntu-26.04-lts-desktop",
  );
  const distroIdRef = useRef<string>("ubuntu-26.04-lts-desktop");

  const [safetyMode, setSafetyModeState] = useState<SafetyMode>(
    "interactive_storage",
  );
  const [includeLiveEntry, setIncludeLiveEntry] = useState<boolean>(true);

  const [displayName, setDisplayNameState] = useState<string>("Alex Morgan");
  const [username, setUsernameState] = useState<string>("alex");
  const [usernameTouched, setUsernameTouched] = useState<boolean>(false);
  const [plainPassword, setPlainPassword] = useState<string>("");
  const [hostname, setHostnameState] = useState<string>("alex-linux-pc");
  const [hostnameTouched, setHostnameTouched] = useState<boolean>(false);
  const [preferredAutoLogin, setPreferredAutoLogin] = useState<boolean>(true);

  const [localization, setLocalizationState] = useState<LocalizationConfig>({
    locale: "en_US.UTF-8",
    timezone: "America/Los_Angeles",
    keyboard_layout: "us",
    keyboard_variant: null,
    region_profile: "global",
  });
  const [localeTouched, setLocaleTouched] = useState<boolean>(false);

  const [wifi, setWifi] = useState<WifiConfig | null>(null);
  const [proxy, setProxyState] = useState<ProxyConfig>(DEFAULT_PROXY);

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

  const [experience, setExperienceState] = useState<ExperienceConfig>({
    ime_preset: "none",
    cjk_font_tuning: false,
    auto_gpu_driver: true,
    multimedia_codecs: true,
    gaming_ready: false,
    windows_like_desktop: true,
  });

  const [software, setSoftware] = useState<SoftwareSelection>({
    preset_ids: ["everyday"],
    curated_ids: [],
    flatpak_ids: [],
  });
  const [knownFlatpaks, setKnownFlatpaks] = useState<
    Record<string, FlathubAppCard>
  >({});

  const [activeRecipeBanner, setActiveRecipeBanner] =
    useState<ActiveRecipeBanner | null>(null);

  const [output, setOutputState] = useState<OutputConfig>({
    mode: "usb_uefi",
    iso_source: { kind: "download", local_path: null },
    target_disk_id: null,
  });
  const [outputPaths, setOutputPaths] = useState<Record<FileOutputMode, string>>(
    () => defaultOutputPathsForDistro("ubuntu-26.04-lts-desktop"),
  );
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
  const [restoringUsb, setRestoringUsb] = useState<boolean>(false);
  const [restoreUsbError, setRestoreUsbError] = useState<string | null>(null);
  const [restoreUsbResult, setRestoreUsbResult] = useState<RestoredUsb | null>(
    null,
  );

  const [isoInspection, setIsoInspection] = useState<IsoInspectResult | null>(
    null,
  );
  const [skipLocalChecksum, setSkipLocalChecksum] = useState<boolean>(false);

  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [pipelineEvents, setPipelineEvents] = useState<PipelineEvent[]>([]);
  const [building, setBuilding] = useState<boolean>(false);
  const [buildError, setBuildError] = useState<string | null>(null);
  const [buildResult, setBuildResult] = useState<BuildResult | null>(null);

  const setUiLang = useCallback((lang: UiLang) => {
    uiLangTouchedRef.current = true;
    setUiLangState(lang);
  }, []);

  useEffect(() => {
    if (typeof document !== "undefined") {
      document.documentElement.lang = uiLang;
    }
  }, [uiLang]);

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

  // Stable identity (`[]` deps) so toggling `includeFixedUsb` in Step 4 never re-runs mount bootstrap.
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

  useEffect(() => {
    let active = true;

    // 1. Fire remote/network refreshes asynchronously so slow or offline networks never block startup.
    void gflApi
      .getCatalog()
      .then((catRes) => {
        if (!active) return;
        setCatalog(catRes.catalog);
        setCatalogSource(catRes.source);
      })
      .catch(() => {
        // Keep BUNDLED_CATALOG on remote fetch failure.
      });

    void gflApi
      .flathubSearch("", 10)
      .then((popularRes) => {
        if (!active) return;
        setKnownFlatpaks((prev) => {
          const next = { ...prev };
          for (const c of popularRes) next[c.app_id] = c;
          return next;
        });
      })
      .catch(() => {});

    // 2. Fire fast local hardware scans independently.
    void gflApi
      .getHostPreflight()
      .then((pf) => {
        if (active) setHostPreflight(pf);
      })
      .catch(() => {});

    void refreshUsbDisks(false);

    // 3. Resolve local host defaults + optional `#r=` URL hash immediately against BUNDLED_CATALOG.
    (async () => {
      let startupRecipe: GflRecipe | null = null;
      if (
        typeof window !== "undefined" &&
        window.location.hash.includes("r=")
      ) {
        try {
          const imported = await gflApi
            .importRecipe(window.location.hash)
            .catch(() =>
              decodeRecipeShareInput(window.location.hash, BUNDLED_CATALOG),
            );
          startupRecipe = validateRecipe(imported, BUNDLED_CATALOG);
        } catch {
          startupRecipe = null;
        }
      }

      const hostRes = await gflApi.getHostDefaults().catch(() => null);
      if (!active || !hostRes) return;

      setHostInfo(hostRes);

      if (
        !uiLangTouchedRef.current &&
        hostRes.os_locale.toLowerCase().startsWith("zh")
      ) {
        setUiLangState("zh-CN");
      }

      if (
        !outputModeTouchedRef.current &&
        !hostRes.supports_usb_flashing &&
        isTauri
      ) {
        setOutputState((prev) => ({ ...prev, mode: "virtual_usb_image" }));
      }

      // Guard against clobbering any manual edits the user made before hostRes settled.
      if (regionTouchedRef.current || distroTouchedRef.current) {
        return;
      }

      let effectiveDistroId = distroIdRef.current;
      let effectiveRegion: RegionProfile = hostRes.region_profile;
      const effectiveTimezone = hostRes.timezone;

      if (startupRecipe) {
        effectiveDistroId = startupRecipe.distro_id;
        effectiveRegion = startupRecipe.region_profile;
        distroIdRef.current = startupRecipe.distro_id;
        setDistroIdState(startupRecipe.distro_id);
        setOutputPaths(defaultOutputPathsForDistro(startupRecipe.distro_id));
        setIncludeLiveEntry(startupRecipe.include_live_entry);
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
        setExperienceState(startupRecipe.experience);
        const filteredSw = filterSoftwareByRegion(
          startupRecipe.software,
          startupRecipe.region_profile,
          BUNDLED_CATALOG,
        );
        setSoftware(filteredSw);
        setActiveRecipeBanner(
          buildRecipeBanner(
            { ...startupRecipe, software: filteredSw },
            BUNDLED_CATALOG,
          ),
        );
      } else {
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
      }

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
  }, [isTauri, refreshUsbDisks, runSpeedtestFor]);

  const switchRegion = useCallback(
    (region: RegionProfile) => {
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

      if (catalog) {
        setSoftware((prev) => filterSoftwareByRegion(prev, region, catalog));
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
      runSpeedtestFor,
    ],
  );

  const setDistroId = useCallback(
    (id: string) => {
      distroTouchedRef.current = true;
      const distroChanged = id !== distroIdRef.current;
      distroIdRef.current = id;

      speedtestReqIdRef.current += 1;
      setSpeedtesting(false);
      setSpeedtestError(null);
      setDistroIdState(id);
      setMirrors({ iso: [], pkg: [], rpmfusion: [], flathub: [] });
      setSpeedtest(null);
      setIsoInspection(null);
      if (distroChanged) {
        setSkipLocalChecksum(false);
      }
      setBuildResult(null);
      setBuildError(null);
      setPipelineEvents([]);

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
      localization.region_profile,
      localization.timezone,
      outputPathsTouched,
      proxy,
      runSpeedtestFor,
    ],
  );

  const setSafetyMode = useCallback((mode: SafetyMode) => {
    setSafetyModeState(mode);
  }, []);

  const autoLogin =
    safetyMode === "full_wipe_unattended" ? false : preferredAutoLogin;

  const setDisplayName = useCallback(
    (name: string) => {
      setDisplayNameState(name);
      const derived = deriveUsername(name);
      if (!usernameTouched) {
        setUsernameState(derived);
      }
      if (!hostnameTouched) {
        setHostnameState(`${derived}-pc`);
      }
    },
    [usernameTouched, hostnameTouched],
  );

  const setUsername = useCallback(
    (u: string) => {
      setUsernameTouched(true);
      setUsernameState(u);
      const cleanHost = u.replace(/_/g, "-").replace(/^-+|-+$/g, "");
      if (!hostnameTouched && cleanHost && /^[a-z0-9-]+$/.test(cleanHost)) {
        setHostnameState(`${cleanHost}-pc`);
      }
    },
    [hostnameTouched],
  );

  const setHostname = useCallback((h: string) => {
    setHostnameTouched(true);
    setHostnameState(h);
  }, []);

  const setLocalization = useCallback((patch: Partial<LocalizationConfig>) => {
    if (patch.locale !== undefined) {
      setLocaleTouched(true);
    }
    if (patch.region_profile !== undefined) {
      regionTouchedRef.current = true;
    }
    setLocalizationState((prev) => ({ ...prev, ...patch }));
  }, []);

  const setProxy = useCallback((patch: Partial<ProxyConfig>) => {
    setProxyState((prev) => ({ ...prev, ...patch }));
  }, []);

  const setExperience = useCallback((patch: Partial<ExperienceConfig>) => {
    setExperienceState((prev) => ({ ...prev, ...patch }));
  }, []);

  const setOutput = useCallback((patch: Partial<OutputConfig>) => {
    if (patch.mode !== undefined) {
      outputModeTouchedRef.current = true;
    }
    setOutputState((prev) => {
      if (patch.mode && patch.mode !== prev.mode) {
        setPipelineEvents([]);
      }
      if (
        (patch.mode && patch.mode !== prev.mode) ||
        (patch.target_disk_id !== undefined &&
          patch.target_disk_id !== prev.target_disk_id)
      ) {
        setRestoreUsbError(null);
        setRestoreUsbResult(null);
      }
      return { ...prev, ...patch };
    });
    setBuildResult(null);
    setBuildError(null);
  }, []);

  const outputPath =
    output.mode === "usb_uefi" ? "" : outputPaths[output.mode];

  const setOutputPath = useCallback(
    (p: string) => {
      if (output.mode === "usb_uefi") return;
      const m: FileOutputMode = output.mode;
      setOutputPaths((prev) => ({ ...prev, [m]: p }));
      setOutputPathsTouched((prev) => ({ ...prev, [m]: true }));
    },
    [output.mode],
  );

  const setIncludeFixedUsb = useCallback(
    (v: boolean) => {
      includeFixedUsbRef.current = v;
      setIncludeFixedUsbState(v);
      void refreshUsbDisks(v);
    },
    [refreshUsbDisks],
  );

  const triggerSpeedtest = useCallback(async () => {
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

  const dismissRecipeBanner = useCallback(() => {
    setActiveRecipeBanner(null);
  }, []);

  const applyRecipe = useCallback(
    (recipe: GflRecipe) => {
      distroTouchedRef.current = true;
      regionTouchedRef.current = true;
      const distroChanged = recipe.distro_id !== distroIdRef.current;
      distroIdRef.current = recipe.distro_id;

      setDistroIdState(recipe.distro_id);
      setIncludeLiveEntry(recipe.include_live_entry);
      // Security rule: imported recipes must ALWAYS reset disk safety mode to Safe Mode!
      setSafetyModeState("interactive_storage");

      setIsoInspection(null);
      if (distroChanged) {
        setSkipLocalChecksum(false);
      }
      setBuildResult(null);
      setBuildError(null);
      setPipelineEvents([]);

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

      setExperienceState(recipe.experience);
      const filteredSw = filterSoftwareByRegion(
        recipe.software,
        recipe.region_profile,
        catalog,
      );
      setSoftware(filteredSw);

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
        buildRecipeBanner({ ...recipe, software: filteredSw }, catalog),
      );
    },
    [
      catalog,
      hostInfo?.posix_locale,
      localeTouched,
      localization.timezone,
      outputPathsTouched,
      proxy,
      runSpeedtestFor,
    ],
  );

  const togglePreset = useCallback((presetId: string) => {
    setSoftware((prev) => {
      const exists = prev.preset_ids.includes(presetId);
      return {
        ...prev,
        preset_ids: exists
          ? prev.preset_ids.filter((id) => id !== presetId)
          : [...prev.preset_ids, presetId],
      };
    });
  }, []);

  const toggleCuratedApp = useCallback((appId: string) => {
    setSoftware((prev) => {
      const exists = prev.curated_ids.includes(appId);
      return {
        ...prev,
        curated_ids: exists
          ? prev.curated_ids.filter((id) => id !== appId)
          : [...prev.curated_ids, appId],
      };
    });
  }, []);

  const registerFlatpakCards = useCallback((cards: FlathubAppCard[]) => {
    setKnownFlatpaks((prev) => {
      const next = { ...prev };
      for (const c of cards) next[c.app_id] = c;
      return next;
    });
  }, []);

  const toggleFlatpakApp = useCallback((item: FlathubAppCard | string) => {
    const id = typeof item === "string" ? item : item.app_id;
    if (typeof item !== "string") {
      setKnownFlatpaks((prev) => ({ ...prev, [item.app_id]: item }));
    }
    setSoftware((prev) => {
      const exists = prev.flatpak_ids.includes(id);
      return {
        ...prev,
        flatpak_ids: exists
          ? prev.flatpak_ids.filter((x) => x !== id)
          : [...prev.flatpak_ids, id],
      };
    });
  }, []);

  const clearFieldError = useCallback((field: string) => {
    setFieldErrors((prev) => {
      if (!(field in prev)) return prev;
      const copy = { ...prev };
      delete copy[field];
      return copy;
    });
  }, []);

  const t = dictionaries[uiLang];

  const validateStep2BeforeNext = useCallback((): boolean => {
    const v = t.step2.validation;
    const errs = validateStep2Fields(
      {
        displayName,
        username,
        plainPassword,
        hostname,
        timezone: localization.timezone,
        keyboardVariant: localization.keyboard_variant,
        wifi,
        proxy,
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
      },
    );
    setFieldErrors(errs);
    return Object.keys(errs).length === 0;
  }, [
    t,
    displayName,
    username,
    plainPassword,
    hostname,
    localization.timezone,
    localization.keyboard_variant,
    wifi,
    proxy,
  ]);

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

      return {
        schema_version: 1,
        target: {
          distro_id: distroId,
          safety_mode: safetyMode,
          include_live_entry: includeLiveEntry,
        },
        identity: {
          display_name: displayName.trim(),
          username: username.trim(),
          password_sha512,
          hostname: hostname.trim(),
          auto_login: autoLogin,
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
        experience,
        software,
        output,
      };
    },
    [
      wifi,
      distroId,
      safetyMode,
      includeLiveEntry,
      displayName,
      username,
      hostname,
      autoLogin,
      localization,
      proxy,
      mirrors,
      experience,
      software,
      output,
    ],
  );

  const buildMaterializedIntent = useCallback(async (): Promise<UserIntent> => {
    const effectivePass =
      [...plainPassword].length >= 4 ? plainPassword : "ChangeMe123!";
    const password_sha512 = await gflApi.hashPassword(effectivePass);
    return assembleIntentWithHash(password_sha512);
  }, [plainPassword, assembleIntentWithHash]);

  const exportCurrentRecipe = useCallback(
    async (
      name?: string,
      description?: string,
    ): Promise<RecipeExportResponse> => {
      const intent = assembleIntentWithHash(DUMMY_RECIPE_EXPORT_PASSWORD_HASH);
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

  const clearRestoreUsbStatus = useCallback(() => {
    setRestoreUsbError(null);
    setRestoreUsbResult(null);
  }, []);

  const restoreSelectedUsb = useCallback(
    async (label?: string) => {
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
        await refreshUsbDisks();
      } catch (err: unknown) {
        setRestoreUsbError(err instanceof Error ? err.message : String(err));
      } finally {
        setRestoringUsb(false);
      }
    },
    [output.target_disk_id, usbDisks, includeFixedUsb, refreshUsbDisks],
  );

  const startBuild = useCallback(async () => {
    if (!validateStep2BeforeNext()) {
      setStep(1);
      return;
    }
    setBuilding(true);
    setBuildError(null);
    setBuildResult(null);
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
        },
        (ev) => {
          setPipelineEvents((prev) => [...prev.slice(-24), ev]);
        },
      );
      setBuildResult(res);
    } catch (err: unknown) {
      if (Array.isArray(err)) {
        const mapped: Record<string, string> = {};
        for (const e of err as FieldValidationError[]) {
          mapped[e.field] = e.reason;
        }
        setFieldErrors(mapped);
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
    }
  }, [
    validateStep2BeforeNext,
    buildMaterializedIntent,
    usbDisks,
    outputPath,
    includeFixedUsb,
    skipLocalChecksum,
  ]);

  const value: WizardContextValue = {
    isTauri,
    uiLang,
    setUiLang,
    t,
    step,
    setStep,
    catalog,
    catalogSource,
    hostInfo,
    hostPreflight,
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
    plainPassword,
    setPlainPassword,
    hostname,
    setHostname,
    autoLogin,
    setAutoLogin: setPreferredAutoLogin,
    localization,
    setLocalization,
    switchRegion,
    wifi,
    setWifi,
    proxy,
    setProxy,
    mirrors,
    speedtest,
    speedtesting,
    speedtestError,
    triggerSpeedtest,
    experience,
    setExperience,
    software,
    togglePreset,
    toggleCuratedApp,
    toggleFlatpakApp,
    knownFlatpaks,
    registerFlatpakCards,
    activeRecipeBanner,
    dismissRecipeBanner,
    applyRecipe,
    exportCurrentRecipe,
    importRecipeFromInput,
    output,
    setOutput,
    outputPath,
    setOutputPath,
    includeFixedUsb,
    setIncludeFixedUsb,
    usbDisks,
    refreshUsbDisks,
    restoringUsb,
    restoreUsbError,
    restoreUsbResult,
    clearRestoreUsbStatus,
    restoreSelectedUsb,
    isoInspection,
    setIsoInspection,
    skipLocalChecksum,
    setSkipLocalChecksum,
    fieldErrors,
    clearFieldError,
    buildMaterializedIntent,
    validateStep2BeforeNext,
    pipelineEvents,
    building,
    buildError,
    buildResult,
    startBuild,
  };

  return (
    <WizardContext.Provider value={value}>{children}</WizardContext.Provider>
  );
}

export function useWizard(): WizardContextValue {
  const ctx = useContext(WizardContext);
  if (!ctx) {
    throw new Error("useWizard must be used within WizardProvider");
  }
  return ctx;
}
