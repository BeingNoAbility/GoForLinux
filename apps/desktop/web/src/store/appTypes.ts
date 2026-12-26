import rawCatalog from "../../../../../catalog/catalog.v1.json";
import type { UiLang } from "../i18n";
import type { Dictionary } from "../i18n/en";
import type { DesktopDownloadOs } from "../lib/hostPlatform";
import type { ResolvedTheme, ThemePreference } from "../lib/theme";
import { RESERVED_USERNAMES } from "../lib/validation";
import type {
  AppUpdateInfo,
  BuildResult,
  ExperienceConfig,
  FlathubAppCard,
  GflRecipe,
  HostInfoResponse,
  HostPreflightReport,
  IsoCacheStatus,
  LocalizationConfig,
  MirrorSelection,
  OfflineCacheStatus,
  OutputConfig,
  OutputMode,
  PhysicalDisk,
  PipelineEvent,
  ProxyConfig,
  RemoteCatalog,
  RestoredUsb,
  SafetyMode,
  SoftwareSelection,
  SpeedtestBundle,
  UserIntent,
  WifiConfig,
} from "../types/gfl";

export type StepId = "system" | "apps" | "account" | "flash";

export const BUNDLED_CATALOG = rawCatalog as unknown as RemoteCatalog;
export const DEFAULT_DISTRO_ID =
  BUNDLED_CATALOG.distros[0]?.id ?? "ubuntu-26.04-lts-desktop";

export const PREVIEW_PLACEHOLDER_HASH =
  "$6$rounds=5000$PASSWORD.NOT.SET$" + "0".repeat(86);

export function deriveUsername(displayName: string): string {
  if (!displayName.trim()) return "";
  const ascii = displayName
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "")
    .replace(/^[^a-z]+/, "")
    .slice(0, 20);
  return !ascii || RESERVED_USERNAMES.has(ascii) ? "linuxuser" : ascii;
}

export function defaultIme(locale: string): ExperienceConfig["ime_preset"] {
  const l = locale.toLowerCase();
  if (l.startsWith("zh")) return "pinyin";
  if (l.startsWith("ja")) return "mozc";
  if (l.startsWith("ko")) return "hangul";
  return "none";
}

export function computePipelineProgress(ev: PipelineEvent, prev: number): number {
  switch (ev.phase) {
    case "resolving_checksum":
      return Math.max(prev, 5);
    case "downloading_iso":
      return ev.total_bytes > 0
        ? Math.max(prev, 5 + Math.round((ev.downloaded_bytes / ev.total_bytes) * 45))
        : Math.max(prev, 10);
    case "verifying_checksum":
      if (prev >= 80 && ev.bytes_total && ev.bytes_done != null) {
        return Math.min(99, 90 + Math.round((ev.bytes_done / ev.bytes_total) * 9));
      }
      return Math.max(prev, 55);
    case "checksum_verified":
      return Math.max(prev, 58);
    case "generating_payload":
      return Math.max(prev, 62);
    case "downloading_offline_packages":
      return Math.max(prev, 68);
    case "formatting_usb":
      return Math.max(prev, 72);
    case "writing_files":
      return ev.bytes_total > 0
        ? Math.max(prev, 72 + Math.round((ev.bytes_done / ev.bytes_total) * 23))
        : Math.max(prev, 75);
    case "completed":
      return 100;
    default:
      return prev;
  }
}

export interface AppState {
  appMode: "desktop" | "web";
  isTauri: boolean;
  uiLang: UiLang;
  t: Dictionary;
  themePreference: ThemePreference;
  resolvedTheme: ResolvedTheme;
  catalog: RemoteCatalog;
  catalogSource: string;
  hostInfo: HostInfoResponse | null;
  hostPreflight: HostPreflightReport | null;
  availableUpdate: AppUpdateInfo | null;
  updateDismissed: boolean;
  webDownloadOs: DesktopDownloadOs;
  bootstrapped: boolean;

  step: StepId;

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
  autoLogin: boolean;
  enableSshServer: boolean;
  sshKeysInput: string;
  localization: LocalizationConfig;
  wifi: WifiConfig | null;
  proxy: ProxyConfig;
  useMirrors: boolean;
  mirrors: MirrorSelection;
  experience: ExperienceConfig;
  software: SoftwareSelection;
  output: OutputConfig;
  outputPath: string;
  allowFixedUsb: boolean;
  skipLocalChecksum: boolean;

  usbDisks: PhysicalDisk[];
  isoCache: IsoCacheStatus | null;
  offlineCache: OfflineCacheStatus | null;
  speedtest: SpeedtestBundle | null;
  speedtesting: boolean;
  flathubQuery: string;
  flathubResults: FlathubAppCard[];
  flathubSearching: boolean;
  wifiImporting: boolean;
  wifiMessage: string | null;

  building: boolean;
  cancelling: boolean;
  restoringUsb: boolean;
  pipelineEvents: PipelineEvent[];
  progressPct: number;
  buildError: string | null;
  buildResult: BuildResult | null;
  restoreError: string | null;
  restoreResult: RestoredUsb | null;

  bootstrap: () => Promise<void>;
  setStep: (step: StepId) => void;
  setUiLang: (lang: UiLang) => void;
  setThemePreference: (pref: ThemePreference) => void;
  setResolvedTheme: (resolved: ResolvedTheme) => void;
  setWebDownloadOs: (os: DesktopDownloadOs) => void;
  dismissUpdate: () => void;
  refreshPreflight: () => Promise<void>;
  refreshUsbDisks: (includeFixed?: boolean) => Promise<void>;
  refreshCaches: () => Promise<void>;
  deleteCachedIso: (filename: string) => Promise<void>;
  clearOfflineCache: () => Promise<void>;
  runSpeedtest: () => Promise<void>;
  searchFlathub: (query: string) => Promise<void>;
  importWindowsWifi: () => Promise<void>;

  setSafetyMode: (mode: SafetyMode) => void;
  setDisplayName: (v: string) => void;
  setUsername: (v: string) => void;
  setPlainPassword: (v: string) => void;
  setConfirmPassword: (v: string) => void;
  setHostname: (v: string) => void;
  setAutoLogin: (v: boolean) => void;
  setEnableSshServer: (v: boolean) => void;
  setSshKeysInput: (v: string) => void;
  setLocalization: (patch: Partial<LocalizationConfig>) => void;
  setWifi: (w: WifiConfig | null) => void;
  setProxy: (patch: Partial<ProxyConfig>) => void;
  setUseMirrors: (v: boolean) => void;
  setExperience: (patch: Partial<ExperienceConfig>) => void;
  togglePreset: (presetId: string) => void;
  toggleCuratedApp: (appId: string) => void;
  toggleFlatpakApp: (appId: string) => void;
  clearSelectedApps: () => void;
  setOutputMode: (mode: OutputMode) => void;
  setOutput: (patch: Partial<OutputConfig>) => void;
  setOutputPath: (p: string) => void;
  setAllowFixedUsb: (v: boolean) => void;
  setSkipLocalChecksum: (v: boolean) => void;
  applyRecipe: (recipe: GflRecipe) => void;
  importRecipeText: (raw: string) => Promise<GflRecipe>;

  getAccountErrors: () => Record<string, string>;
  assembleIntent: (passwordSha512: string) => UserIntent;
  buildPreviewIntent: () => UserIntent;
  startBuild: () => Promise<void>;
  cancelBuild: () => Promise<void>;
  restoreUsb: (diskId: string, label: string) => Promise<void>;
}
