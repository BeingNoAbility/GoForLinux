import rawCatalog from "../../../../../catalog/catalog.v1.json";
import type { UiLang } from "../i18n";
import type { Dictionary } from "../i18n/en";
import type { DesktopDownloadOs } from "../lib/hostPlatform";
import type { ResolvedTheme, ThemePreference } from "../lib/theme";
import { RESERVED_USERNAMES, parseSshAuthorizedKeysInput } from "../lib/validation";
import { DEFAULT_PERSONALIZATION_EXPERIENCE } from "../lib/personalization";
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
  PersonaPresetId,
  PhysicalDisk,
  PipelineEvent,
  ProxyConfig,
  RemoteCatalog,
  RestoredUsb,
  SafetyMode,
  SoftwareSelection,
  SpeedtestBundle,
  UsbVerifyReport,
  UserIntent,
  WifiConfig,
} from "../types/gfl";

export type StepId = "system" | "apps" | "account" | "flash";
export type TargetPcScope = "this_pc" | "other_pc";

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

export function isCjkLocale(locale: string): boolean {
  const l = locale.toLowerCase();
  return l.startsWith("zh") || l.startsWith("ja") || l.startsWith("ko");
}

export function buildDefaultOutputPath(
  defaultDir: string | undefined,
  distroId: string,
  mode: OutputMode,
): string {
  const filename = mode === "vm_seed" ? `${distroId}-seed.iso` : `${distroId}-usb.img`;
  const dir = defaultDir?.trim();
  if (!dir) return filename;
  const sep = dir.includes("\\") ? "\\" : "/";
  const cleanDir = dir.endsWith("\\") || dir.endsWith("/") ? dir.slice(0, -1) : dir;
  return `${cleanDir}${sep}${filename}`;
}

export function estimateVaultBytes(s: Pick<AppState, "output" | "software" | "offlineCache">): number {
  if (!s.output.bundle_offline_packages) return 0;
  const cached = s.offlineCache?.total_bytes ?? 0;
  if (cached > 0) return cached;
  const appCount = s.software.curated_ids.length + s.software.flatpak_ids.length;
  // Conservative estimate (~1.2 GiB base GNOME/Freedesktop runtime + ~250 MiB per selected app)
  return (1200 + appCount * 250) * 1024 * 1024;
}

export function buildCuratedFlatpakMap(
  catalog: RemoteCatalog,
  distroId: string,
): { flatpakToCurated: Map<string, string>; curatedToFlatpak: Map<string, string> } {
  const family =
    catalog.distros.find((d) => d.id === distroId)?.family ??
    catalog.distros[0]?.family ??
    "ubuntu";
  const flatpakToCurated = new Map<string, string>();
  const curatedToFlatpak = new Map<string, string>();
  for (const app of catalog.curated_apps) {
    const inst = app.installers[family];
    if (inst?.kind === "flatpak") {
      flatpakToCurated.set(inst.app_id, app.id);
      curatedToFlatpak.set(app.id, inst.app_id);
    }
  }
  return { flatpakToCurated, curatedToFlatpak };
}

export function normalizeSoftwareOverlap(
  catalog: RemoteCatalog,
  distroId: string,
  curatedIds: string[],
  flatpakIds: string[],
): { curated_ids: string[]; flatpak_ids: string[] } {
  const { flatpakToCurated } = buildCuratedFlatpakMap(catalog, distroId);
  const curated = Array.from(new Set(curatedIds));
  const flatpaks: string[] = [];
  for (const fid of flatpakIds) {
    const mapped = flatpakToCurated.get(fid);
    if (mapped) {
      if (!curated.includes(mapped)) curated.push(mapped);
    } else if (!flatpaks.includes(fid)) {
      flatpaks.push(fid);
    }
  }
  return { curated_ids: curated, flatpak_ids: flatpaks };
}

export function mergeRecipeIntoState(
  s: Pick<AppState, "catalog" | "localization" | "experience" | "useMirrors">,
  recipe: GflRecipe,
) {
  const rawCurated = [...recipe.software.curated_ids];
  const rawFlatpaks = [...recipe.software.flatpak_ids];
  for (const pid of recipe.software.preset_ids) {
    const p = s.catalog.curated_presets.find((x) => x.id === pid);
    if (!p) continue;
    for (const c of p.curated_ids) if (!rawCurated.includes(c)) rawCurated.push(c);
    for (const f of p.flatpak_ids) if (!rawFlatpaks.includes(f)) rawFlatpaks.push(f);
  }
  const normalized = normalizeSoftwareOverlap(
    s.catalog,
    recipe.distro_id,
    rawCurated,
    rawFlatpaks,
  );
  const keepCjk = isCjkLocale(s.localization.locale);
  const experience: ExperienceConfig = {
    ...DEFAULT_PERSONALIZATION_EXPERIENCE,
    ...recipe.experience,
    ...(keepCjk && recipe.experience.ime_preset === "none"
      ? {
          ime_preset: s.experience.ime_preset,
          shuangpin_schema: s.experience.shuangpin_schema,
          cjk_font_tuning: s.experience.cjk_font_tuning,
        }
      : {}),
  };
  const localization =
    recipe.region_profile !== "global"
      ? { ...s.localization, region_profile: recipe.region_profile }
      : s.localization;
  return {
    distroId: recipe.distro_id,
    safetyMode: "interactive_storage" as SafetyMode,
    includeLiveEntry: recipe.include_live_entry,
    localization,
    mirrors: { iso: [], pkg: [], flathub: [], use_mirrors: s.useMirrors },
    speedtest: null,
    experience,
    software: { preset_ids: [], ...normalized },
  };
}

export function assembleIntentFromState(
  s: AppState,
  passwordSha512: string,
): UserIntent {
  const isL2g = s.output.mode === "linux_to_go";
  const effectiveSafetyMode: SafetyMode = isL2g
    ? "interactive_storage"
    : s.safetyMode;
  const internalDisks = s.hostPreflight?.internal_disks ?? [];
  const targetDiskSerial =
    !isL2g &&
    s.safetyMode === "full_wipe_unattended" &&
    s.targetPcScope === "this_pc" &&
    internalDisks.length === 1 &&
    internalDisks[0]?.serial?.trim()
      ? internalDisks[0].serial.trim()
      : null;
  return {
    schema_version: 1,
    target: {
      distro_id: s.distroId,
      safety_mode: effectiveSafetyMode,
      include_live_entry: s.includeLiveEntry,
      ...(targetDiskSerial ? { target_disk_serial: targetDiskSerial } : {}),
    },
    identity: {
      display_name: s.displayName.trim() || "Linux User",
      username: s.username.trim() || "linuxuser",
      password_sha512: passwordSha512,
      hostname: s.hostname.trim() || "linux-pc",
      auto_login: s.autoLogin,
      ssh_authorized_keys: parseSshAuthorizedKeysInput(s.sshKeysInput),
      enable_ssh_server: s.enableSshServer,
      ...(s.gitName.trim() ? { git_name: s.gitName.trim() } : {}),
      ...(s.gitEmail.trim() ? { git_email: s.gitEmail.trim() } : {}),
    },
    localization: s.localization,
    network: { wifi: s.wifi, proxy: s.proxy },
    mirrors: s.mirrors,
    experience: isL2g
      ? { ...s.experience, auto_gpu_driver: false }
      : s.experience,
    software: s.software,
    output: s.output,
  };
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
        return Math.max(prev, Math.min(99, 90 + Math.round((ev.bytes_done / ev.bytes_total) * 9)));
      }
      return Math.max(prev, 55);
    case "checksum_verified":
      return Math.max(prev, 58);
    case "generating_payload":
      return Math.max(prev, 62);
    case "downloading_offline_packages": {
      const frac =
        ev.item_total > 0
          ? (ev.item_index + (ev.total_bytes > 0 ? ev.downloaded_bytes / ev.total_bytes : 0)) /
            ev.item_total
          : 0.5;
      return Math.max(prev, Math.min(71, 63 + Math.round(frac * 8)));
    }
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
  targetPcScope: TargetPcScope;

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
  gitName: string;
  gitEmail: string;
  localization: LocalizationConfig;
  wifi: WifiConfig | null;
  proxy: ProxyConfig;
  useMirrors: boolean;
  mirrors: MirrorSelection;
  experience: ExperienceConfig;
  software: SoftwareSelection;
  output: OutputConfig;
  lastPrimaryMode: "usb_uefi" | "linux_to_go" | "raw_iso_pass_through";
  outputPath: string;
  allowFixedUsb: boolean;
  allowFixedUsbBeforeL2g: boolean | null;
  skipLocalChecksum: boolean;
  rawIsoExpectedSha256: string;
  imeTouched: boolean;

  usbDisks: PhysicalDisk[];
  isoCache: IsoCacheStatus | null;
  offlineCache: OfflineCacheStatus | null;
  speedtest: SpeedtestBundle | null;
  speedtesting: boolean;
  speedtestError: string | null;
  flathubQuery: string;
  flathubResults: FlathubAppCard[];
  flathubSearching: boolean;
  wifiImporting: boolean;
  wifiMessage: string | null;

  building: boolean;
  cancelling: boolean;
  restoringUsb: boolean;
  verifyingUsb: boolean;
  pipelineEvents: PipelineEvent[];
  progressPct: number;
  buildError: string | null;
  buildResult: BuildResult | null;
  restoreError: string | null;
  restoreResult: RestoredUsb | null;
  verifyUsbError: string | null;
  verifyUsbResult: UsbVerifyReport | null;

  bootstrap: () => Promise<void>;
  setStep: (step: StepId) => void;
  setTargetPcScope: (scope: TargetPcScope) => void;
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
  setGitName: (v: string) => void;
  setGitEmail: (v: string) => void;
  setLocalization: (patch: Partial<LocalizationConfig>) => void;
  setWifi: (w: WifiConfig | null) => void;
  setProxy: (patch: Partial<ProxyConfig>) => void;
  setUseMirrors: (v: boolean) => void;
  setExperience: (patch: Partial<ExperienceConfig>) => void;
  applyPersonaPreset: (presetId: PersonaPresetId) => void;
  togglePreset: (presetId: string) => void;
  toggleCuratedApp: (appId: string) => void;
  toggleFlatpakApp: (appId: string) => void;
  clearSelectedApps: () => void;
  setOutputMode: (mode: OutputMode) => void;
  setOutput: (patch: Partial<OutputConfig>) => void;
  setOutputPath: (p: string) => void;
  setAllowFixedUsb: (v: boolean) => void;
  setSkipLocalChecksum: (v: boolean) => void;
  setRawIsoExpectedSha256: (v: string) => void;
  applyRecipe: (recipe: GflRecipe) => void;
  importRecipeText: (raw: string) => Promise<GflRecipe>;

  getAccountErrors: () => Record<string, string>;
  assembleIntent: (passwordSha512: string) => UserIntent;
  buildPreviewIntent: () => UserIntent;
  startBuild: () => Promise<void>;
  cancelBuild: () => Promise<void>;
  restoreUsb: (
    diskId: string,
    label: string,
    allowFixedOverride?: boolean,
    diskOverride?: PhysicalDisk | null,
  ) => Promise<void>;
  verifyUsb: (
    target: string,
    allowFixedOverride?: boolean,
    diskOverride?: PhysicalDisk | null,
  ) => Promise<void>;
  clearVerifyUsbResult: () => void;
}
