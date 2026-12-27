import type { GflRecipe } from "../lib/recipe";
import type {
  AccentColor,
  CapsLockRemap,
  ClockFormat,
  ColorScheme,
  DefaultBrowser,
  DesktopLayout,
  DesktopPreviewModel,
  DualBootDefaultOs,
  PersonaPresetId,
  ShuangpinSchema,
  TerminalFont,
  TerminalPalette,
  TextScale,
  UserShell,
  WallpaperPreset,
} from "./personalization";

export type {
  AccentColor,
  CapsLockRemap,
  ClockFormat,
  ColorScheme,
  DefaultBrowser,
  DesktopLayout,
  DesktopPreviewModel,
  DualBootDefaultOs,
  GflRecipe,
  PersonaPresetId,
  ShuangpinSchema,
  TerminalFont,
  TerminalPalette,
  TextScale,
  UserShell,
  WallpaperPreset,
};

export type SafetyMode = "interactive_storage" | "full_wipe_unattended";
export type RegionProfile = "global" | "cn" | "jp" | "kr";
export type WifiSecurity = "open" | "wpa_psk" | "wpa3_sae";
export type ProxyMode = "none" | "manual";
export type ImePreset = "none" | "pinyin" | "rime" | "mozc" | "hangul";
export type ContainerRuntime = "none" | "podman_rootless" | "docker";
export type OutputMode =
  | "usb_uefi"
  | "linux_to_go"
  | "raw_iso_pass_through"
  | "virtual_usb_image"
  | "vm_seed";
export type IsoSourceKind = "download" | "local";
export type DistroFamily = "ubuntu";
export type UsbLayout =
  | "gpt3_partition"
  | "gpt4_linux_to_go"
  | "raw_iso_pass_through";

export type FirmwareMode = "uefi" | "legacy_bios" | "unknown";
export type GpuVendor = "nvidia" | "amd" | "intel" | "other";

export interface DetectedGpu {
  name: string;
  vendor: GpuVendor;
  pnp_id: string | null;
}

export type WifiSupportLevel =
  | "supported"
  | "needs_tethering_or_dongle"
  | "unsupported_no_driver";

export interface DetectedWifiAdapter {
  name: string;
  pnp_id: string | null;
  support: WifiSupportLevel;
}

export type AdvisorySeverity = "info" | "warning" | "blocker";

export type AdvisoryCode =
  | "legacy_bios_detected"
  | "intel_rst_vmd_active"
  | "nvidia_secure_boot"
  | "fast_startup_enabled"
  | "bit_locker_enabled"
  | "unsupported_wifi_chipset"
  | "low_esp_free_space"
  | "low_unallocated_disk_space"
  | "low_system_ram"
  | "apple_silicon_target_pc_note";

export interface InternalDiskAnchor {
  disk_number: number;
  model: string;
  serial?: string | null;
  size_bytes: number;
  unallocated_bytes: number;
  has_esp: boolean;
}

export interface FastStartupResult {
  enabled: boolean;
  previous: boolean | null;
  summary: string;
}

export interface UefiBootOrderReport {
  repaired: boolean;
  ubuntu_entry_id: string | null;
  windows_entry_id: string | null;
  summary: string;
}

export interface PreflightAdvisory {
  code: AdvisoryCode;
  severity: AdvisorySeverity;
  title: string;
  detail: string;
  recommended_distro_id: string | null;
}

export interface HostPreflightReport {
  firmware: FirmwareMode;
  secure_boot: boolean | null;
  gpus: DetectedGpu[];
  intel_rst_vmd_active: boolean;
  fast_startup_enabled: boolean | null;
  bitlocker_active: boolean | null;
  wifi_adapters: DetectedWifiAdapter[];
  advisories: PreflightAdvisory[];
  system_manufacturer?: string | null;
  boot_menu_hotkey?: string | null;
  max_internal_unallocated_bytes?: number | null;
  esp_free_bytes?: number | null;
  esp_total_bytes?: number | null;
  internal_disks?: InternalDiskAnchor[];
  host_arch?: string | null;
  total_ram_bytes?: number | null;
  cache_free_bytes?: number | null;
}

export type WifiImportOutcome =
  | { status: "imported"; wifi: WifiConfig }
  | { status: "enterprise_unsupported"; ssid: string; auth: string }
  | { status: "location_permission_required" }
  | { status: "no_active_wifi" };

export interface CachedIsoEntry {
  filename: string;
  distro_id: string | null;
  size_bytes: number;
  expected_bytes: number | null;
  is_partial: boolean;
}

export interface IsoCacheStatus {
  cache_dir: string;
  total_bytes: number;
  entries: CachedIsoEntry[];
}

export interface OfflineCacheStatus {
  cache_dir: string;
  total_bytes: number;
  ostree_objects_count: number;
  ostree_bytes: number;
  vault_sha256?: Record<string, string>;
}

export interface RestoreUsbRequest {
  disk_id: string;
  label?: string | null;
  allow_fixed_usb: boolean;
  expected_disk_size?: number | null;
  expected_disk_serial?: string | null;
}

export interface RestoredUsb {
  disk_id: string;
  mount_root: string;
  filesystem: string;
  volume_label: string;
  size_bytes: number;
}

export interface RecipeExportResponse {
  recipe: GflRecipe;
  json: string;
  share_code: string;
}

export interface TargetConfig {
  distro_id: string;
  safety_mode: SafetyMode;
  include_live_entry: boolean;
  target_disk_serial?: string | null;
}

export interface IdentityConfig {
  display_name: string;
  username: string;
  password_sha512: string;
  hostname: string;
  auto_login: boolean;
  ssh_authorized_keys?: string[];
  enable_ssh_server?: boolean;
  git_name?: string | null;
  git_email?: string | null;
}

export interface LocalizationConfig {
  locale: string;
  timezone: string;
  keyboard_layout: string;
  keyboard_variant: string | null;
  region_profile: RegionProfile;
}

export interface WifiConfig {
  ssid: string;
  psk: string | null;
  security?: WifiSecurity;
  hidden: boolean;
  inherited_from_windows: boolean;
}

export interface ProxyConfig {
  mode: ProxyMode;
  http_url: string | null;
  https_url: string | null;
  no_proxy: string;
  apply_to_target: boolean;
}

export interface NetworkConfig {
  wifi: WifiConfig | null;
  proxy: ProxyConfig;
}

export interface MirrorSelection {
  iso: string[];
  pkg: string[];
  flathub: string[];
  use_mirrors?: boolean;
}

export interface ExperienceConfig {
  ime_preset: ImePreset;
  shuangpin_schema?: ShuangpinSchema;
  cjk_font_tuning: boolean;
  auto_gpu_driver: boolean;
  multimedia_codecs: boolean;
  gaming_ready: boolean;
  desktop_layout: DesktopLayout;
  color_scheme?: ColorScheme;
  accent_color?: AccentColor;
  wallpaper_preset?: WallpaperPreset;
  night_light?: boolean;
  default_browser?: DefaultBrowser;
  show_battery_percentage?: boolean;
  clock_format?: ClockFormat;
  touchpad_tap_to_click?: boolean;
  touchpad_natural_scroll?: boolean;
  caps_lock_remap?: CapsLockRemap;
  text_scale?: TextScale;
  user_shell?: UserShell;
  terminal_font?: TerminalFont;
  terminal_palette?: TerminalPalette;
  dualboot_default_os?: DualBootDefaultOs;
  zero_snap_experience: boolean;
  togo_nvidia_open?: boolean;
  dev_toolchain?: boolean;
  container_runtime?: ContainerRuntime;
}

export interface SoftwareSelection {
  preset_ids: string[];
  curated_ids: string[];
  flatpak_ids: string[];
}

export interface IsoSource {
  kind: IsoSourceKind;
  local_path: string | null;
}

export interface OutputConfig {
  mode: OutputMode;
  iso_source: IsoSource;
  target_disk_id: string | null;
  bundle_offline_packages?: boolean;
  togo_shared_exfat_gib?: number;
}

export interface UserIntent {
  schema_version: number;
  target: TargetConfig;
  identity: IdentityConfig;
  localization: LocalizationConfig;
  network: NetworkConfig;
  mirrors: MirrorSelection;
  experience: ExperienceConfig;
  software: SoftwareSelection;
  output: OutputConfig;
}

export interface IsoSpec {
  filename: string;
  size_bytes: number;
  sha256?: string | null;
  official_url?: string | null;
  checksum_url: string;
  checksum_sig_url?: string | null;
  gpg_fingerprint?: string | null;
  relative_path: string;
}

export interface EfiAptPairSpec {
  component: string;
  shim_package: string;
  grub_package: string;
  archive_gpg_fingerprint: string;
}

export interface DistroPools {
  iso: string;
  pkg: string;
  flathub: string;
}

export interface DistroSpec {
  id: string;
  family: DistroFamily;
  adapter: string;
  name: string;
  version: string;
  codename?: string | null;
  arch: string;
  scene_badge_i18n: Record<string, string>;
  summary_i18n: Record<string, string>;
  iso: IsoSpec;
  efi_apt?: EfiAptPairSpec | null;
  pools: DistroPools;
}

export interface MirrorEntry {
  id: string;
  name: string;
  regions: string[];
  base_url: string;
  official?: boolean;
}

export interface MirrorPool {
  kind: "iso" | "apt" | "flathub";
  probe_path: string;
  mirrors: MirrorEntry[];
}

export interface CuratedPreset {
  id: string;
  name_i18n: Record<string, string>;
  description_i18n: Record<string, string>;
  regions: string[];
  enables_gaming_ready?: boolean;
  curated_ids: string[];
  flatpak_ids: string[];
}

export type CuratedInstaller =
  | { kind: "apt"; packages: string[]; requires_i386?: boolean }
  | {
      kind: "apt_vendor_repo";
      repo_url: string;
      suite: string;
      component: string;
      gpg_key_url: string;
      gpg_fingerprint: string;
      packages: string[];
    }
  | { kind: "flatpak"; app_id: string; needs_ffmpeg_full?: boolean }
  | { kind: "online_guided"; official_url: string; note_i18n?: Record<string, string> };

export interface CuratedApp {
  id: string;
  name: string;
  category: string;
  offline_tier?:
    | "offline_flatpak"
    | "offline_gpg_vendor_apt"
    | "online_stage2_apt"
    | "online_guided";
  regions: string[];
  description_i18n: Record<string, string>;
  installers: Partial<Record<DistroFamily, CuratedInstaller>>;
}

export interface RemoteCatalog {
  schema_version: number;
  generated_at: string;
  expires_at?: string | null;
  distros: DistroSpec[];
  mirror_pools: Record<string, MirrorPool>;
  curated_presets: CuratedPreset[];
  curated_apps: CuratedApp[];
}

export interface CatalogResponse {
  catalog: RemoteCatalog;
  source: string;
  warnings: string[];
}

export interface HostInfoResponse {
  os_locale: string;
  posix_locale: string;
  timezone: string;
  keyboard_layout: string;
  keyboard_variant: string | null;
  region_profile: RegionProfile;
  host_os: string;
  supports_usb_flashing: boolean;
  supports_wifi_import: boolean;
  default_output_dir?: string;
}

export interface DiskVolumeInfo {
  mount_point: string;
  label?: string | null;
  fs_type?: string | null;
}

export interface PhysicalDisk {
  disk_number: number;
  disk_id: string;
  model: string;
  serial: string | null;
  size_bytes: number;
  bus:
    | "usb"
    | "thunderbolt"
    | "sata"
    | "nvme"
    | "scsi"
    | "virtual"
    | { other: number };
  removable: boolean;
  is_system_disk: boolean;
  is_ssd_like?: boolean | null;
  volumes?: DiskVolumeInfo[];
}

export interface MirrorProbeResult {
  mirror_id: string;
  name: string;
  base_url: string;
  official: boolean;
  reachable: boolean;
  http_status?: number | null;
  ttfb_ms: number | null;
  throughput_kbps: number | null;
  score: number;
  error: string | null;
}

export interface MirrorSpeedReport {
  pool_id: string;
  region_tags: string[];
  tested_at: number;
  results: MirrorProbeResult[];
  ordered_fallback_urls: string[];
}

export interface SpeedtestBundle {
  distro_id: string;
  iso: MirrorSpeedReport;
  pkg: MirrorSpeedReport;
  flathub: MirrorSpeedReport;
}

export interface FlathubAppCard {
  app_id: string;
  name: string;
  summary: string;
  icon_url: string | null;
  category?: string | null;
  developer?: string | null;
  verified: boolean;
  installs_last_month?: number | null;
  is_free_license?: boolean | null;
}

export interface FieldValidationError {
  field: string;
  reason: string;
}

export interface PayloadPreview {
  adapter_id: string;
  distro_id: string;
  volume_label: string;
  overlay_paths: string[];
  grub_cfg_preview: string;
  primary_manifest_path: string;
  primary_manifest_preview: string;
}

export interface IsoInspectResult {
  path: string;
  volume_label: string;
  file_count: number;
  total_file_bytes: number;
  has_uefi_x64_loader: boolean;
  usb_layout?: UsbLayout | null;
  layout_valid: boolean;
  layout_error: string | null;
  sha256: string | null;
  expected_sha256: string | null;
  checksum_matched: boolean | null;
}

export interface BuildRequest {
  intent: UserIntent;
  output_path?: string | null;
  allow_fixed_usb: boolean;
  expected_disk_size?: number | null;
  expected_disk_serial?: string | null;
  skip_local_checksum: boolean;
  expected_iso_sha256?: string | null;
  secrets_passphrase?: string | null;
}

export interface VerifyUsbRequest {
  target: string;
  allow_fixed_usb: boolean;
  expected_disk_size?: number | null;
  expected_disk_serial?: string | null;
}

export interface UsbVerifyReport {
  layout: UsbLayout;
  distro_id: string;
  adapter_id: string;
  has_offline_cache: boolean;
  verified_files_count: number;
  iso_sha256: string;
  gpt_valid: boolean;
}

export interface BuildResult {
  mode: OutputMode;
  output_location: string;
  files_written: number;
  bytes_written: number;
  sha256_verified: string | null;
  usb_layout?: UsbLayout | null;
  summary: string;
}

export type PipelineEvent =
  | { phase: "resolving_checksum"; distro_id: string }
  | {
      phase: "downloading_iso";
      mirror_url: string;
      downloaded_bytes: number;
      total_bytes: number;
      speed_bps?: number | null;
      eta_secs?: number | null;
    }
  | { phase: "mirror_switched"; failed_url: string; reason: string }
  | {
      phase: "verifying_checksum";
      path: string;
      bytes_done?: number | null;
      bytes_total?: number | null;
    }
  | { phase: "checksum_verified"; sha256: string }
  | { phase: "generating_payload"; adapter_id: string }
  | {
      phase: "downloading_offline_packages";
      label: string;
      item_index: number;
      item_total: number;
      downloaded_bytes: number;
      total_bytes: number;
    }
  | { phase: "formatting_usb"; disk_id: string }
  | {
      phase: "writing_files";
      current_file: string;
      bytes_done: number;
      bytes_total: number;
      speed_bps?: number | null;
      eta_secs?: number | null;
    }
  | { phase: "completed"; result: BuildResult };

export interface DiagnosticLogInfo {
  app_version: string;
  host_os: string;
  host_arch: string;
  log_path: string;
  log_tail: string;
}

export interface DiagnosticBundleResult {
  dest_path: string;
  bytes_written: number;
  log_path: string;
}

export interface AppUpdateInfo {
  current_version: string;
  latest_version: string;
  release_url: string;
  published_at: string | null;
  prerelease: boolean;
}
