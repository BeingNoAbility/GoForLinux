import { createContext, useContext } from "react";
import type { UnifiedAppCategory } from "../data/presetFlatpakSeeds";
import type { UiLang } from "../i18n";
import type { Dictionary } from "../i18n/en";
import type { DesktopDownloadOs } from "../lib/hostPlatform";
import type { PresetStatusSummary } from "../lib/softwareModel";
import type {
  WorkbenchReadinessSummary,
  WorkbenchSection,
} from "../lib/validation";
import type {
  BuildResult,
  ExperienceConfig,
  FlathubAppCard,
  GflRecipe,
  HostInfoResponse,
  HostPreflightReport,
  IsoCacheStatus,
  IsoInspectResult,
  LocalizationConfig,
  MirrorSelection,
  OfflineCacheStatus,
  OutputConfig,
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

export interface ActiveRecipeBanner {
  title: string;
  distroName: string;
  itemCount: number;
}

export interface EnvironmentContextValue {
  isTauri: boolean;
  uiLang: UiLang;
  setUiLang: (lang: UiLang) => void;
  t: Dictionary;
  catalog: RemoteCatalog | null;
  catalogSource: string;
  hostInfo: HostInfoResponse | null;
  hostPreflight: HostPreflightReport | null;
  webDownloadOs: DesktopDownloadOs;
  setWebDownloadOs: (os: DesktopDownloadOs) => void;
}

export interface IntentConfigContextValue {
  isBusy: boolean;
  section: WorkbenchSection;
  setSection: (s: WorkbenchSection) => void;
  pendingFocusDomId: string | null;
  clearPendingFocus: () => void;
  jumpToField: (section: WorkbenchSection, domId?: string) => void;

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
  usernameTouched: boolean;
  plainPassword: string;
  setPlainPassword: (p: string) => void;
  hostname: string;
  setHostname: (h: string) => void;
  hostnameTouched: boolean;
  autoLogin: boolean;
  setAutoLogin: (v: boolean) => void;
  sshKeysInput: string;
  setSshKeysInput: (v: string) => void;
  enableSshServer: boolean;
  setEnableSshServer: (v: boolean) => void;

  localization: LocalizationConfig;
  setLocalization: (patch: Partial<LocalizationConfig>) => void;
  switchRegion: (region: RegionProfile) => void;
  regionPrunedNotice: string[];
  dismissRegionPrunedNotice: () => void;

  wifi: WifiConfig | null;
  setWifi: (w: WifiConfig | null) => void;
  proxy: ProxyConfig;
  setProxy: (patch: Partial<ProxyConfig>) => void;

  experience: ExperienceConfig;
  setExperience: (patch: Partial<ExperienceConfig>) => void;
  toggleGamingReadyExplicit: (next?: boolean) => void;
  pendingRecipeDotfilesRepo: string | null;
  allowPendingRecipeDotfiles: boolean;
  setAllowPendingRecipeDotfiles: (allow: boolean) => void;

  software: SoftwareSelection;
  selectedAppCount: number;
  presetStatuses: Record<string, PresetStatusSummary>;
  preservedAppsNotice: string[];
  dismissPreservedAppsNotice: () => void;
  togglePreset: (presetId: string) => void;
  toggleCuratedApp: (appId: string, viaPresetId?: string) => void;
  toggleFlatpakApp: (
    card: FlathubAppCard | string,
    viaPresetId?: string,
  ) => void;
  clearAllSelectedApps: () => void;

  output: OutputConfig;
  setOutput: (patch: Partial<OutputConfig>) => void;
  outputPath: string;
  setOutputPath: (p: string) => void;
  ventoyImagePath: string | null;
  setVentoyImagePath: (p: string | null) => void;
  copyIsoToVentoy: boolean;
  setCopyIsoToVentoy: (v: boolean) => void;
  replaceVentoyTemplates: boolean;
  setReplaceVentoyTemplates: (v: boolean) => void;

  activeRecipeBanner: ActiveRecipeBanner | null;
  dismissRecipeBanner: () => void;
  applyRecipe: (recipe: GflRecipe) => void;
  exportCurrentRecipe: (
    name?: string,
    description?: string,
  ) => Promise<RecipeExportResponse>;
  importRecipeFromInput: (rawInput: string) => Promise<GflRecipe>;
  resetSavedPreferences: () => void;
  buildMaterializedIntent: () => Promise<UserIntent>;
  buildPreviewIntent: () => Promise<{
    intent: UserIntent;
    usedPlaceholderPassword: boolean;
  }>;

  touchedFields: Record<string, boolean>;
  markFieldTouched: (field: string) => void;
  submitAttempted: boolean;
  markSubmitAttempted: () => void;
  readiness: WorkbenchReadinessSummary;
  visibleFieldError: (field: string) => string | undefined;
}

export interface DiagnosticsContextValue {
  mirrors: MirrorSelection;
  speedtest: SpeedtestBundle | null;
  speedtesting: boolean;
  speedtestError: string | null;
  triggerSpeedtest: () => Promise<void>;

  includeFixedUsb: boolean;
  setIncludeFixedUsb: (v: boolean) => void;
  usbDisks: PhysicalDisk[];
  refreshUsbDisks: (includeFixed?: boolean) => Promise<void>;

  usbBenchmarks: Record<string, UsbSpeedBenchmarkReport>;
  benchmarkingDiskId: string | null;
  benchmarkError: string | null;
  runUsbBenchmark: (diskId: string) => Promise<UsbSpeedBenchmarkReport | null>;

  isoCache: IsoCacheStatus | null;
  refreshIsoCache: () => Promise<void>;
  deleteCachedIsoFile: (filename: string) => Promise<void>;

  offlineCache: OfflineCacheStatus | null;
  clearingOfflineCache: boolean;
  refreshOfflineCache: () => Promise<void>;
  clearOfflineCacheFiles: () => Promise<void>;

  ventoyTargets: VentoyTargetCandidate[];
  refreshVentoyTargets: (customDir?: string | null) => Promise<void>;
  ventoyRecipes: VentoyInstalledRecipe[];
  loadingVentoyRecipes: boolean;
  refreshVentoyRecipes: (ventoyRoot?: string | null) => Promise<void>;
  removeVentoyRecipeEntry: (
    ventoyRoot: string,
    templatePath: string,
  ) => Promise<void>;

  isoInspection: IsoInspectResult | null;
  setIsoInspection: (r: IsoInspectResult | null) => void;
  inspectingIso: boolean;
  isoInspectError: string | null;
  inspectLocalIso: (path: string, verifyChecksum: boolean) => Promise<void>;
  invalidateIsoInspection: () => void;
  skipLocalChecksum: boolean;
  setSkipLocalChecksum: (v: boolean) => void;

  knownFlatpaks: Record<string, FlathubAppCard>;
  registerFlatpakCards: (cards: FlathubAppCard[]) => void;
  flathubQuery: string;
  setFlathubQuery: (q: string) => void;
  flathubCategory: UnifiedAppCategory;
  setFlathubCategory: (cat: UnifiedAppCategory) => void;
  flathubResults: FlathubAppCard[];
  flathubSearching: boolean;

  wifiImporting: boolean;
  wifiNote: string | null;
  setWifiNote: (n: string | null) => void;
  importWindowsWifi: () => Promise<WifiConfig | null>;
}

export interface BuildPipelineContextValue {
  building: boolean;
  cancellingBuild: boolean;
  restoringUsb: boolean;
  isBusy: boolean;
  pipelineEvents: PipelineEvent[];
  buildError: string | null;
  buildResult: BuildResult | null;
  restoreUsbError: string | null;
  restoreUsbResult: RestoredUsb | null;
  clearRestoreUsbStatus: () => void;
  restoreSelectedUsb: (label?: string) => Promise<void>;
  cancelActiveBuild: () => Promise<void>;
  startBuild: () => Promise<void>;
}

export const EnvironmentContext =
  createContext<EnvironmentContextValue | null>(null);
export const IntentConfigContext =
  createContext<IntentConfigContextValue | null>(null);
export const DiagnosticsContext =
  createContext<DiagnosticsContextValue | null>(null);
export const BuildPipelineContext =
  createContext<BuildPipelineContextValue | null>(null);

export function useEnvironment(): EnvironmentContextValue {
  const ctx = useContext(EnvironmentContext);
  if (!ctx) {
    throw new Error("useEnvironment must be used within WizardProvider");
  }
  return ctx;
}

export function useIntentConfig(): IntentConfigContextValue {
  const ctx = useContext(IntentConfigContext);
  if (!ctx) {
    throw new Error("useIntentConfig must be used within WizardProvider");
  }
  return ctx;
}

export function useDiagnostics(): DiagnosticsContextValue {
  const ctx = useContext(DiagnosticsContext);
  if (!ctx) {
    throw new Error("useDiagnostics must be used within WizardProvider");
  }
  return ctx;
}

export function useBuildPipeline(): BuildPipelineContextValue {
  const ctx = useContext(BuildPipelineContext);
  if (!ctx) {
    throw new Error("useBuildPipeline must be used within WizardProvider");
  }
  return ctx;
}
