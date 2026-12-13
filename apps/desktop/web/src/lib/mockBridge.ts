import rawCatalog from "../../../../../catalog/catalog.v1.json" with { type: "json" };
import type {
  BenchmarkUsbRequest,
  BuildRequest,
  BuildResult,
  CatalogResponse,
  FieldValidationError,
  FlathubAppCard,
  GflRecipe,
  HostInfoResponse,
  HostPreflightReport,
  IsoCacheStatus,
  IsoInspectResult,
  MirrorPool,
  MirrorSpeedReport,
  OfflineCacheStatus,
  PayloadPreview,
  PhysicalDisk,
  PipelineEvent,
  RecipeExportResponse,
  RegionProfile,
  RemoteCatalog,
  RestoreUsbRequest,
  RestoredUsb,
  SpeedtestBundle,
  UsbSpeedBenchmarkReport,
  UserIntent,
  VentoyInstalledRecipe,
  VentoyTargetCandidate,
  WifiConfig,
  WifiImportOutcome,
} from "../types/gfl.ts";
import { enrichBundledCatalog } from "./catalogOverlay.ts";
import { collectSelectedSoftware, pickBestMirrorUrl } from "./ventoyBundleZip.ts";
import {
  encodeRecipeShareHash,
  importRecipeTextOrShare,
  serializeRecipeJson,
  validateRecipe,
} from "./recipe.ts";
import { sha512Crypt } from "./sha512Crypt.ts";
import {
  RESERVED_USERNAMES,
  hasControlChars,
  isValidDotfilesRepoUrl,
  isValidHostname,
  isValidKeyboardVariant,
  isValidNoProxy,
  isValidProxyUrl,
  isValidTimezone,
  isValidUsernameFormat,
  isValidWpaPassphrase,
  utf8ByteLength,
} from "./validation.ts";

const BUNDLED_CATALOG = enrichBundledCatalog(
  rawCatalog as unknown as RemoteCatalog,
);

const SAMPLE_FLATHUB_APPS: FlathubAppCard[] = [
  {
    app_id: "org.mozilla.firefox",
    name: "Firefox",
    summary: "Fast, private and open-source web browser",
    icon_url: null,
    category: "Network",
    developer: "Mozilla",
    verified: true,
    installs_last_month: 420000,
    is_free_license: true,
  },
  {
    app_id: "org.videolan.VLC",
    name: "VLC",
    summary: "Universal multimedia player for any audio or video format",
    icon_url: null,
    category: "AudioVideo",
    developer: "VideoLAN",
    verified: true,
    installs_last_month: 310000,
    is_free_license: true,
  },
  {
    app_id: "com.spotify.Client",
    name: "Spotify",
    summary: "Online music streaming service",
    icon_url: null,
    category: "AudioVideo",
    developer: "Spotify",
    verified: false,
    installs_last_month: 290000,
    is_free_license: false,
  },
  {
    app_id: "org.telegram.desktop",
    name: "Telegram Desktop",
    summary: "Fast, secure cloud-synced instant messaging",
    icon_url: null,
    category: "Network",
    developer: "Telegram",
    verified: true,
    installs_last_month: 270000,
    is_free_license: true,
  },
  {
    app_id: "com.discordapp.Discord",
    name: "Discord",
    summary: "Voice, video, and text chat for communities and gaming",
    icon_url: null,
    category: "Network",
    developer: "Discord",
    verified: true,
    installs_last_month: 380000,
    is_free_license: false,
  },
  {
    app_id: "org.libreoffice.LibreOffice",
    name: "LibreOffice",
    summary:
      "Full-featured office productivity suite compatible with Word, Excel & PowerPoint",
    icon_url: null,
    category: "Office",
    developer: "The Document Foundation",
    verified: true,
    installs_last_month: 210000,
    is_free_license: true,
  },
  {
    app_id: "org.onlyoffice.desktopeditors",
    name: "ONLYOFFICE Desktop Editors",
    summary: "Office suite with high OOXML Word, Excel, and PowerPoint fidelity",
    icon_url: null,
    category: "Office",
    developer: "Ascensio System SIA",
    verified: true,
    installs_last_month: 160000,
    is_free_license: true,
  },
  {
    app_id: "com.obsproject.Studio",
    name: "OBS Studio",
    summary: "Live streaming and screen recording studio",
    icon_url: null,
    category: "AudioVideo",
    developer: "OBS Project",
    verified: true,
    installs_last_month: 245000,
    is_free_license: true,
  },
  {
    app_id: "md.obsidian.Obsidian",
    name: "Obsidian",
    summary: "Private Markdown knowledge base that works on local folders",
    icon_url: null,
    category: "Office",
    developer: "Obsidian",
    verified: true,
    installs_last_month: 190000,
    is_free_license: false,
  },
  {
    app_id: "org.kde.krita",
    name: "Krita",
    summary: "Professional digital painting and illustration studio",
    icon_url: null,
    category: "Graphics",
    developer: "KDE",
    verified: true,
    installs_last_month: 165000,
    is_free_license: true,
  },
  {
    app_id: "com.bitwarden.desktop",
    name: "Bitwarden",
    summary: "Open-source cross-platform password and passkey manager",
    icon_url: null,
    category: "Utility",
    developer: "Bitwarden",
    verified: true,
    installs_last_month: 150000,
    is_free_license: true,
  },
  {
    app_id: "com.heroicgameslauncher.hgl",
    name: "Heroic Games Launcher",
    summary:
      "Open-source launcher for Epic Games, GOG, and Amazon Prime Games with Proton",
    icon_url: null,
    category: "Game",
    developer: "Heroic Games",
    verified: true,
    installs_last_month: 185000,
    is_free_license: true,
  },
  {
    app_id: "net.lutris.Lutris",
    name: "Lutris",
    summary:
      "Open gaming platform for Battle.net, EA App, Ubisoft Connect, and Windows games",
    icon_url: null,
    category: "Game",
    developer: "Lutris Team",
    verified: true,
    installs_last_month: 175000,
    is_free_license: true,
  },
  {
    app_id: "com.usebottles.bottles",
    name: "Bottles",
    summary: "Clean sandboxed Wine/Proton environments for Windows software",
    icon_url: null,
    category: "Game",
    developer: "Bottles Developers",
    verified: true,
    installs_last_month: 168000,
    is_free_license: true,
  },
  {
    app_id: "dev.lizardbyte.app.Sunshine",
    name: "Sunshine",
    summary: "Self-hosted low-latency Moonlight game streaming host",
    icon_url: null,
    category: "Game",
    developer: "LizardByte",
    verified: true,
    installs_last_month: 138000,
    is_free_license: true,
  },
  {
    app_id: "io.github.ilya_zlobintsev.LACT",
    name: "LACT",
    summary: "Linux GPU fan curve, power limit, and overclocking control center",
    icon_url: null,
    category: "System",
    developer: "Ilya Zlobintsev",
    verified: true,
    installs_last_month: 115000,
    is_free_license: true,
  },
  {
    app_id: "net.davidotek.pupgui2",
    name: "ProtonUp-Qt",
    summary: "Install and manage GE-Proton and Wine-GE for Steam and Heroic",
    icon_url: null,
    category: "Game",
    developer: "DavidoTek",
    verified: true,
    installs_last_month: 142000,
    is_free_license: true,
  },
  {
    app_id: "com.getpostman.Postman",
    name: "Postman",
    summary: "API development, testing, and HTTP request workspace",
    icon_url: null,
    category: "Development",
    developer: "Postman",
    verified: false,
    installs_last_month: 130000,
    is_free_license: false,
  },
  {
    app_id: "org.gimp.GIMP",
    name: "GIMP",
    summary: "Versatile raster image editor and photo retouching studio",
    icon_url: null,
    category: "Graphics",
    developer: "GIMP Team",
    verified: true,
    installs_last_month: 260000,
    is_free_license: true,
  },
  {
    app_id: "org.blender.Blender",
    name: "Blender",
    summary: "3D modeling, animation, rendering, and VFX creation suite",
    icon_url: null,
    category: "Graphics",
    developer: "Blender Foundation",
    verified: true,
    installs_last_month: 230000,
    is_free_license: true,
  },
  {
    app_id: "com.qq.QQ",
    name: "Tencent QQ",
    summary: "Official Tencent QQ instant messaging client for Linux",
    icon_url: null,
    category: "Network",
    developer: "Tencent",
    verified: false,
    installs_last_month: 95000,
    is_free_license: false,
  },
  {
    app_id: "com.wps.Office",
    name: "WPS Office",
    summary:
      "Office productivity suite with high document layout compatibility",
    icon_url: null,
    category: "Office",
    developer: "Kingsoft",
    verified: false,
    installs_last_month: 120000,
    is_free_license: false,
  },
];

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function mockRankPool(
  poolId: string,
  pool: MirrorPool,
  region: RegionProfile,
): MirrorSpeedReport {
  const regionTags = region === "global" ? ["global"] : [region, "global"];
  const results = pool.mirrors
    .map((m, idx) => {
      const matchesRegion =
        m.regions.includes(region) ||
        (region === "global" && m.regions.includes("global"));
      const score = (matchesRegion ? 100 : 20) - idx;
      return {
        mirror_id: m.id,
        name: m.name,
        base_url: m.base_url,
        official: Boolean(m.official),
        reachable: true,
        http_status: null,
        ttfb_ms: null,
        throughput_kbps: null,
        score,
        error: null,
      };
    })
    .sort((a, b) => b.score - a.score);

  const ordered = results.map((r) => r.base_url);
  const official = pool.mirrors.find((m) => m.official);
  if (official && !ordered.includes(official.base_url)) {
    ordered.push(official.base_url);
  }
  return {
    pool_id: poolId,
    region_tags: regionTags,
    tested_at: Math.floor(Date.now() / 1000),
    results,
    ordered_fallback_urls: ordered,
  };
}

export const mockBridge = {
  async getCatalog(): Promise<CatalogResponse> {
    return {
      catalog: BUNDLED_CATALOG,
      source: "bundled",
      warnings: [],
    };
  },

  async getHostDefaults(): Promise<HostInfoResponse> {
    const navLang =
      typeof navigator !== "undefined" ? navigator.language || "en-US" : "en-US";
    const rawTz =
      Intl.DateTimeFormat().resolvedOptions().timeZone || "America/Los_Angeles";
    const tz = isValidTimezone(rawTz) ? rawTz : "UTC";
    const lower = navLang.toLowerCase();
    let region_profile: RegionProfile = "global";
    let posix_locale = "en_US.UTF-8";
    if (lower === "zh-cn" || lower === "zh-hans-cn" || lower === "zh-hans") {
      region_profile = "cn";
      posix_locale = "zh_CN.UTF-8";
    } else if (lower.startsWith("ja")) {
      region_profile = "jp";
      posix_locale = "ja_JP.UTF-8";
    } else if (lower.startsWith("ko")) {
      region_profile = "kr";
      posix_locale = "ko_KR.UTF-8";
    }
    return {
      os_locale: navLang,
      posix_locale,
      timezone: tz,
      keyboard_layout: "us",
      keyboard_variant: null,
      region_profile,
      host_os: "browser-workshop",
      supports_usb_flashing: false,
      supports_wifi_import: false,
    };
  },

  async getHostPreflight(): Promise<HostPreflightReport | null> {
    return null;
  },

  async readCurrentWifi(): Promise<WifiConfig | null> {
    return null;
  },

  async readCurrentWifiDetailed(): Promise<WifiImportOutcome> {
    return { status: "no_active_wifi" };
  },

  async listIsoCache(): Promise<IsoCacheStatus> {
    return {
      cache_dir: "",
      total_bytes: 0,
      entries: [],
    };
  },

  async deleteCachedIso(_filename: string): Promise<IsoCacheStatus> {
    return mockBridge.listIsoCache();
  },

  async inspectOfflineCache(): Promise<OfflineCacheStatus> {
    return {
      cache_dir: "",
      total_bytes: 0,
      direct_packages: [],
      ostree_objects_count: 0,
      ostree_bytes: 0,
    };
  },

  async clearOfflineCache(): Promise<number> {
    return 0;
  },

  async scanVentoyTargets(
    _distroId: string,
    _customDir?: string | null,
  ): Promise<VentoyTargetCandidate[]> {
    return [];
  },

  async listVentoyRecipes(
    _ventoyRoot: string,
  ): Promise<VentoyInstalledRecipe[]> {
    return [];
  },

  async removeVentoyRecipe(
    _ventoyRoot: string,
    _templatePath: string,
  ): Promise<boolean> {
    return false;
  },

  async benchmarkUsbForToGo(
    _req: BenchmarkUsbRequest,
  ): Promise<UsbSpeedBenchmarkReport> {
    throw new Error(
      "Direct 4K random-write USB SSD benchmarking requires the GoForLinux Desktop App.",
    );
  },

  async openDiskManagement(): Promise<void> {
    throw new Error(
      "Windows Disk Management (diskmgmt.msc) requires the Windows Desktop App.",
    );
  },

  async openPowerOptions(): Promise<void> {
    throw new Error(
      "Windows Power Options (powercfg.cpl) requires the Windows Desktop App.",
    );
  },

  async cancelBuild(): Promise<boolean> {
    return false;
  },

  async listUsbDisks(_includeFixedUsb: boolean): Promise<PhysicalDisk[]> {
    return [];
  },

  async restoreUsbDisk(_request: RestoreUsbRequest): Promise<RestoredUsb> {
    throw new Error(
      "Physical USB disk formatting requires the GoForLinux Desktop App.",
    );
  },

  async exportRecipe(
    intent: UserIntent,
    name?: string | null,
    description?: string | null,
  ): Promise<RecipeExportResponse> {
    const rawPayload: Record<string, unknown> = {
      ...intent,
      ...(name ? { name } : {}),
      ...(description ? { description } : {}),
    };
    const recipe = validateRecipe(rawPayload, BUNDLED_CATALOG);
    return {
      recipe,
      json: serializeRecipeJson(recipe),
      share_code: encodeRecipeShareHash(recipe),
    };
  },

  async importRecipe(input: string): Promise<GflRecipe> {
    return importRecipeTextOrShare(input, BUNDLED_CATALOG);
  },

  async runSpeedtest(
    distroId: string,
    region: RegionProfile,
  ): Promise<SpeedtestBundle> {
    await sleep(60);
    const spec =
      BUNDLED_CATALOG.distros.find((d) => d.id === distroId) ??
      BUNDLED_CATALOG.distros[0];
    const iso = mockRankPool(
      spec.pools.iso,
      BUNDLED_CATALOG.mirror_pools[spec.pools.iso],
      region,
    );
    const pkg = mockRankPool(
      spec.pools.pkg,
      BUNDLED_CATALOG.mirror_pools[spec.pools.pkg],
      region,
    );
    const flathub = mockRankPool(
      spec.pools.flathub,
      BUNDLED_CATALOG.mirror_pools[spec.pools.flathub],
      region,
    );
    const rpmfusion = spec.pools.rpmfusion
      ? mockRankPool(
          spec.pools.rpmfusion,
          BUNDLED_CATALOG.mirror_pools[spec.pools.rpmfusion],
          region,
        )
      : null;
    return { distro_id: spec.id, iso, pkg, flathub, rpmfusion };
  },

  async flathubSearch(query: string, limit: number): Promise<FlathubAppCard[]> {
    const q = query.trim().toLowerCase();
    if (!q) return SAMPLE_FLATHUB_APPS.slice(0, limit);
    return SAMPLE_FLATHUB_APPS.filter(
      (a) =>
        a.name.toLowerCase().includes(q) ||
        a.summary.toLowerCase().includes(q) ||
        a.app_id.toLowerCase().includes(q),
    ).slice(0, limit);
  },

  async hashPassword(plain: string): Promise<string> {
    return sha512Crypt(plain);
  },

  async validateIntent(intent: UserIntent): Promise<void> {
    const errs: FieldValidationError[] = [];
    if (!isValidUsernameFormat(intent.identity.username)) {
      errs.push({
        field: "identity.username",
        reason: "must start with a lowercase letter or `_` (a-z, 0-9, `_`, `-`)",
      });
    } else if (RESERVED_USERNAMES.has(intent.identity.username)) {
      errs.push({
        field: "identity.username",
        reason: `\`${intent.identity.username}\` is a reserved system account name`,
      });
    }
    const dn = intent.identity.display_name;
    if (
      !dn.trim() ||
      [...dn].length > 64 ||
      hasControlChars(dn) ||
      [":", '"', "\\", "$", "`"].some((c) => dn.includes(c))
    ) {
      errs.push({
        field: "identity.display_name",
        reason: "must be 1-64 safe characters",
      });
    }
    if (!isValidHostname(intent.identity.hostname)) {
      errs.push({
        field: "identity.hostname",
        reason: "only RFC 1123 hostname labels (letters, digits, `-`) are allowed",
      });
    }
    if (!isValidTimezone(intent.localization.timezone)) {
      errs.push({
        field: "localization.timezone",
        reason: "expected an IANA timezone, e.g. `Europe/Berlin`",
      });
    }
    if (!isValidKeyboardVariant(intent.localization.keyboard_variant)) {
      errs.push({
        field: "localization.keyboard_variant",
        reason: "invalid XKB variant",
      });
    }
    const dotfiles = intent.experience.dotfiles_repo?.trim() || "";
    if (dotfiles && !isValidDotfilesRepoUrl(dotfiles)) {
      errs.push({
        field: "experience.dotfiles_repo",
        reason:
          "must be an HTTPS public Git URL without credentials, query parameters, or fragments",
      });
    }
    if (
      intent.target.safety_mode === "full_wipe_unattended" &&
      intent.identity.auto_login
    ) {
      errs.push({
        field: "identity.auto_login",
        reason: "auto-login cannot be combined with full_wipe_unattended",
      });
    }
    if (intent.network.wifi) {
      const ssidBytes = utf8ByteLength(intent.network.wifi.ssid);
      if (
        ssidBytes === 0 ||
        ssidBytes > 32 ||
        hasControlChars(intent.network.wifi.ssid)
      ) {
        errs.push({
          field: "network.wifi.ssid",
          reason: "SSID must be 1-32 UTF-8 bytes without control characters",
        });
      }
      const sec =
        intent.network.wifi.security ??
        (intent.network.wifi.psk ? "wpa_psk" : "open");
      if (
        sec !== "open" &&
        (!intent.network.wifi.psk ||
          !isValidWpaPassphrase(intent.network.wifi.psk))
      ) {
        errs.push({
          field: "network.wifi.psk",
          reason: "must be 8-63 printable UTF-8 bytes or 64 hex digits",
        });
      }
    }
    if (intent.network.proxy.mode === "manual") {
      const h1 = intent.network.proxy.http_url ?? "";
      const h2 = intent.network.proxy.https_url ?? "";
      if (!h1 && !h2) {
        errs.push({
          field: "network.proxy",
          reason: "manual mode needs http_url and/or https_url",
        });
      }
      for (const u of [h1, h2].filter(Boolean)) {
        if (!isValidProxyUrl(u)) {
          errs.push({
            field: "network.proxy",
            reason: `invalid proxy URL \`${u}\``,
          });
        }
      }
    }
    if (!isValidNoProxy(intent.network.proxy.no_proxy)) {
      errs.push({
        field: "network.proxy.no_proxy",
        reason: "comma-separated hosts only",
      });
    }
    if (errs.length > 0) {
      throw errs;
    }
  },

  async previewPayload(intent: UserIntent): Promise<PayloadPreview> {
    await mockBridge.validateIntent(intent);
    const distro =
      BUNDLED_CATALOG.distros.find((d) => d.id === intent.target.distro_id) ??
      BUNDLED_CATALOG.distros[0];

    const region = intent.localization.region_profile;
    const kbVariant = intent.localization.keyboard_variant?.trim() || null;
    const pkgMirror =
      intent.mirrors.pkg[0] ??
      pickBestMirrorUrl(BUNDLED_CATALOG, distro.pools.pkg, region);
    const rpmfusionMirror =
      intent.mirrors.rpmfusion[0] ??
      pickBestMirrorUrl(BUNDLED_CATALOG, distro.pools.rpmfusion, region);
    const flathubMirror =
      intent.mirrors.flathub[0] ??
      pickBestMirrorUrl(BUNDLED_CATALOG, distro.pools.flathub, region);
    const resolvedSw = collectSelectedSoftware(
      BUNDLED_CATALOG,
      distro,
      intent.software,
    );
    const sshKeysCount = intent.identity.ssh_authorized_keys?.length ?? 0;
    const enableSsh = Boolean(intent.identity.enable_ssh_server);
    const containerRuntime = intent.experience.container_runtime ?? "none";
    const dotfilesRepo = intent.experience.dotfiles_repo?.trim() || "";
    const hasWifi = Boolean(intent.network.wifi && intent.network.wifi.ssid.trim());
    const hasProxy =
      intent.network.proxy.mode === "manual" &&
      Boolean(
        intent.network.proxy.http_url?.trim() ||
          intent.network.proxy.https_url?.trim(),
      );
    const shQ = (s: string) => `'${s.replace(/'/g, `'\\''`)}'`;
    const bashArr = (items: string[]) =>
      `(${items.map(shQ).join(" ")})`;

    const summaryComments = [
      ...(pkgMirror ? [`# Package Mirror: ${pkgMirror}`] : []),
      ...(flathubMirror ? [`# Flathub Mirror: ${flathubMirror}`] : []),
      ...(resolvedSw.aptPkgs.length > 0
        ? [`# Selected APT Packages: ${resolvedSw.aptPkgs.join(", ")}`]
        : []),
      ...(resolvedSw.dnfPkgs.length > 0
        ? [`# Selected DNF Packages: ${resolvedSw.dnfPkgs.join(", ")}${resolvedSw.dnfNeedsRpmfusion && rpmfusionMirror ? ` (RPM Fusion: ${rpmfusionMirror})` : ""}`]
        : []),
      ...(resolvedSw.directDebUrls.length > 0
        ? [`# Official .deb Packages: ${resolvedSw.directDebUrls.map((d) => d.id).join(", ")}`]
        : []),
      ...(resolvedSw.directRpmUrls.length > 0
        ? [`# Official .rpm Packages: ${resolvedSw.directRpmUrls.map((d) => d.id).join(", ")}`]
        : []),
      ...(resolvedSw.flatpakIds.length > 0
        ? [`# Selected Flatpaks (${resolvedSw.flatpakIds.length}): ${resolvedSw.flatpakIds.join(", ")}`]
        : []),
      `# Experience: ime=${intent.experience.ime_preset}, cjk_fonts=${intent.experience.cjk_font_tuning}, auto_gpu=${intent.experience.auto_gpu_driver}, codecs=${intent.experience.multimedia_codecs}, gaming=${intent.experience.gaming_ready}, windows_like=${intent.experience.windows_like_desktop}, dev_toolchain=${Boolean(intent.experience.dev_toolchain)}, container=${containerRuntime}`,
      ...(dotfilesRepo ? [`# Sandboxed Dotfiles: ${dotfilesRepo}`] : []),
      ...(sshKeysCount > 0 || enableSsh
        ? [`# OpenSSH: authorized_keys=${sshKeysCount}, sshd_enabled=${enableSsh}`]
        : []),
      ...(hasWifi
        ? [`# Pre-seeded Wi-Fi (0600 .nmconnection): SSID=${JSON.stringify(intent.network.wifi!.ssid)} (<redacted-psk>)`]
        : []),
      ...(hasProxy
        ? [`# Manual Proxy (0600 isolated drop-in): mode=manual, no_proxy=${intent.network.proxy.no_proxy}`]
        : []),
    ];

    if (intent.output.mode === "linux_to_go") {
      const togoOverlays = [
        "gfl/togo/gfl.env",
        "gfl/togo/password.sha512",
        "gfl/togo/gfl-togo-init.sh",
        "gfl/togo/gfl-togo-early.service",
        "gfl/togo/provision.sh",
        "gfl/togo/gfl-firstboot.service",
        ...(hasWifi ? ["gfl/togo/goforlinux-wifi.nmconnection"] : []),
        "gfl/togo/intent.redacted.json",
      ];
      return {
        adapter_id: `${distro.adapter}+togo-v1`,
        distro_id: distro.id,
        volume_label: "GFLSEED",
        overlay_paths: togoOverlays,
        grub_cfg_preview: [
          `# Linux To Go Portable SSD Workstation (${distro.name})`,
          "# UEFI Removable Media Path: /EFI/BOOT/BOOTX64.EFI",
          "set default=0",
          "set timeout=2",
          `menuentry "${distro.name} — GoForLinux Portable SSD Workstation" {`,
          "    # Rootfs: btrfs (compress=zstd:1, noatime, ssd) + zram + journald SystemMaxUse=64M",
          "    # First boot (<3s): gfl-togo-early.service auto-expands rootfs, applies account/locale/Wi-Fi, arms gfl-firstboot.service, and wipes GFLSEED",
          "}",
        ].join("\n"),
        primary_manifest_path: "gfl/togo/gfl.env",
        primary_manifest_preview: [
          "# Generated by GoForLinux 0.4.0 — Linux To Go Portable SSD Seed (GFLSEED)",
          "GFL_TOGO='1'",
          "GFL_DUALBOOT_SAFE='0'",
          `GFL_DISTRO_ID=${shQ(distro.id)}`,
          `GFL_FAMILY=${shQ(distro.adapter === "fedora-atomic-v1" ? "fedora-atomic" : distro.family)}`,
          `GFL_ATOMIC=${shQ(distro.adapter === "fedora-atomic-v1" ? "1" : "0")}`,
          `GFL_REGION=${shQ(region)}`,
          `GFL_USERNAME=${shQ(intent.identity.username)}`,
          `GFL_DISPLAY_NAME=${shQ(intent.identity.display_name)}`,
          `GFL_HOSTNAME=${shQ(intent.identity.hostname)}`,
          `GFL_AUTOLOGIN=${shQ(intent.identity.auto_login ? "1" : "0")}`,
          `GFL_PASSWORD_SHA512=${shQ(intent.identity.password_sha512)}`,
          `GFL_LOCALE=${shQ(intent.localization.locale)}`,
          `GFL_TIMEZONE=${shQ(intent.localization.timezone)}`,
          `GFL_KEYBOARD_LAYOUT=${shQ(intent.localization.keyboard_layout)}`,
          `GFL_KEYBOARD_VARIANT=${shQ(kbVariant ?? "")}`,
          `GFL_IME=${shQ(intent.experience.ime_preset)}`,
          `GFL_CJK_FONTS=${shQ(intent.experience.cjk_font_tuning ? "1" : "0")}`,
          `GFL_AUTO_GPU=${shQ(intent.experience.auto_gpu_driver ? "1" : "0")}`,
          `GFL_CODECS=${shQ(intent.experience.multimedia_codecs ? "1" : "0")}`,
          `GFL_GAMING=${shQ(intent.experience.gaming_ready ? "1" : "0")}`,
          `GFL_WINDOWS_LIKE=${shQ(intent.experience.windows_like_desktop ? "1" : "0")}`,
          `GFL_DEV_TOOLCHAIN=${shQ(intent.experience.dev_toolchain ? "1" : "0")}`,
          `GFL_CONTAINER_RUNTIME=${shQ(containerRuntime)}`,
          `GFL_DOTFILES_REPO=${shQ(dotfilesRepo)}`,
          `GFL_SSH_SERVER=${shQ(enableSsh ? "1" : "0")}`,
          `GFL_APT_PACKAGES=${bashArr(resolvedSw.aptPkgs)}`,
          `GFL_DNF_PACKAGES=${bashArr(resolvedSw.dnfPkgs)}`,
          `GFL_DIRECT_IDS=${bashArr([...resolvedSw.directDebUrls, ...resolvedSw.directRpmUrls].map((d) => d.id))}`,
          `GFL_FLATPAKS=${bashArr(resolvedSw.flatpakIds)}`,
          ...summaryComments,
        ].join("\n"),
      };
    }

    const isFedora = distro.family === "fedora";
    const isAtomic = distro.adapter === "fedora-atomic-v1";
    const wipe = intent.target.safety_mode === "full_wipe_unattended";

    const primary_manifest_path = isFedora
      ? wipe
        ? "gfl/ks-wipe.cfg"
        : "gfl/ks-safe.cfg"
      : wipe
        ? "gfl/seed-wipe/user-data"
        : "gfl/seed/user-data";

    const ksXlayout = kbVariant
      ? `${intent.localization.keyboard_layout} (${kbVariant})`
      : intent.localization.keyboard_layout;

    const primary_manifest_preview = isFedora
      ? [
          `# Generated by GoForLinux 0.4.0 for ${distro.id} (${distro.adapter})`,
          ...summaryComments,
          ...(isAtomic
            ? [
                "# Immutable Fedora Atomic (bootc / OSTree): preserves upstream ostreecontainer & post-scripts, zero dnf calls",
              ]
            : []),
          "%include /tmp/gfl-upstream-defaults.ks",
          "graphical",
          `lang ${intent.localization.locale}`,
          `keyboard --xlayouts='${ksXlayout}'`,
          `timezone ${intent.localization.timezone}`,
          "rootpw --lock",
          `user --name=${intent.identity.username} --gecos="${intent.identity.display_name}" --groups=wheel --iscrypted --password=${intent.identity.password_sha512}`,
          `network --hostname=${intent.identity.hostname}`,
          "firstboot --disable",
          ...(intent.identity.auto_login
            ? [`# Auto-login enabled for ${intent.identity.username} (SDDM / Plasma Login Manager)`]
            : []),
          ...(wipe
            ? [
                "# Single-Internal-Disk Wipe Guard: %pre verifies 1 internal non-USB disk (excludes GOFORLINUX + GFLCACHE)",
                "%include /tmp/gfl-storage.ks",
              ]
            : [
                "# SAFE MODE: stops ONLY at Installation Destination so you confirm the disk.",
              ]),
          "reboot",
          "",
          "%post --nochroot --log=/tmp/goforlinux-ks-cache-mount.log",
          "# Auto-mounts LABEL=GFLCACHE read-only to /mnt/sysroot/run/gfl-offline-cache for zero-network offline sideloading",
          "%end",
          "",
          "%post --log=/var/log/goforlinux-ks-post.log",
          "/usr/bin/bash /usr/local/lib/goforlinux/provision.sh install || true",
          "/usr/bin/bash /usr/local/lib/goforlinux/provision.sh register-firstboot || true",
          "%end",
        ].join("\n")
      : [
          "#cloud-config",
          "# Generated by GoForLinux 0.4.0 (Staged Payload + GFLCACHE Offline Sideload Architecture)",
          ...summaryComments,
          "autoinstall:",
          "  version: 1",
          "  refresh-installer: { update: false }",
          `  locale: ${intent.localization.locale}`,
          `  timezone: ${intent.localization.timezone}`,
          `  keyboard: { layout: ${intent.localization.keyboard_layout}${kbVariant ? `, variant: ${kbVariant}` : ""} }`,
          ...(wipe
            ? [
                "  # Single-Internal-Disk Wipe Guard: verifies 1 internal non-USB drive in early-commands;",
                "  # multi-disk PCs automatically fall back to interactive-sections: [storage].",
                "  early-commands:",
                "    - /bin/bash /cdrom/gfl/payload/ubuntu-storage-guard.sh",
              ]
            : ["  interactive-sections: [storage]"]),
          "  identity:",
          `    realname: "${intent.identity.display_name}"`,
          `    username: ${intent.identity.username}`,
          `    hostname: ${intent.identity.hostname}`,
          `    password: "${intent.identity.password_sha512}"`,
          ...(pkgMirror && region !== "global"
            ? [
                "  apt:",
                "    geoip: false",
                "    fallback: offline-install",
                "    primary:",
                "      - arches: [amd64, i386]",
                `        uri: ${JSON.stringify(pkgMirror)}`,
              ]
            : ["  apt:", "    geoip: false", "    fallback: offline-install"]),
          "  drivers: { install: false }",
          "  oem: { install: false }",
          "  codecs: { install: false }",
          "  source: { search_drivers: false }",
          "  late-commands:",
          "    - mkdir -p /target/usr/local/lib/goforlinux && cp -a /cdrom/gfl/payload/. /target/usr/local/lib/goforlinux/",
          "    - curtin in-target --target=/target -- /bin/bash /usr/local/lib/goforlinux/provision.sh install",
          "    - curtin in-target --target=/target -- /bin/bash /usr/local/lib/goforlinux/provision.sh register-firstboot",
          "  shutdown: reboot",
        ].join("\n");

    const linuxBootLine = isAtomic
      ? "/images/pxeboot/vmlinuz inst.stage2=hd:LABEL=GOFORLINUX inst.updates=hd:LABEL=GOFORLINUX:/gfl/updates-safe.img quiet"
      : isFedora
        ? "/boot/x86_64/loader/linux root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb inst.updates=file:///run/initramfs/live/gfl/updates-safe.img liveinst"
        : '/casper/vmlinuz autoinstall "ds=nocloud;s=/cdrom/gfl/seed/" --- quiet splash';
    const initrdPath = isAtomic
      ? "/images/pxeboot/initrd.img"
      : isFedora
        ? "/boot/x86_64/loader/initrd"
        : "/casper/initrd";

    const grubEntries = [
      `menuentry "GoForLinux: Safe Preconfigured Install of ${distro.name} (Confirm Disk Only)" --id gfl-safe-install-0 {\n    set gfxpayload=keep\n    linux ${linuxBootLine}\n    initrd ${initrdPath}\n}`,
    ];
    if (intent.target.include_live_entry) {
      grubEntries.push(
        isAtomic
          ? `menuentry "Original ${distro.name} Installer / Rescue Menu" --id gfl-try-live-1 {\n    set gfxpayload=keep\n    linux /images/pxeboot/vmlinuz inst.stage2=hd:LABEL=GOFORLINUX quiet\n    initrd ${initrdPath}\n}`
          : `menuentry "Try ${distro.name} Live Desktop (No Changes to This PC)" --id gfl-try-live-1 {\n    set gfxpayload=keep\n    linux ${isFedora ? "/boot/x86_64/loader/linux root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb" : "/casper/vmlinuz --- quiet splash"}\n    initrd ${initrdPath}\n}`,
      );
    }
    if (wipe) {
      const wipeBootLine = isAtomic
        ? "/images/pxeboot/vmlinuz inst.stage2=hd:LABEL=GOFORLINUX inst.updates=hd:LABEL=GOFORLINUX:/gfl/updates-wipe.img quiet"
        : isFedora
          ? "/boot/x86_64/loader/linux root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb inst.updates=file:///run/initramfs/live/gfl/updates-wipe.img liveinst"
          : '/casper/vmlinuz autoinstall "ds=nocloud;s=/cdrom/gfl/seed-wipe/" --- quiet splash';
      grubEntries.push(
        `menuentry "GoForLinux: Full Unattended Install of ${distro.name} (ERASES ENTIRE DISK)" --id gfl-full-wipe-2 {\n    set gfxpayload=keep\n    linux ${wipeBootLine}\n    initrd ${initrdPath}\n}`,
      );
    }

    const overlay_paths = isFedora
      ? [
          "gfl/ks-safe.cfg",
          "gfl/updates-safe.img",
          ...(wipe ? ["gfl/ks-wipe.cfg", "gfl/updates-wipe.img"] : []),
          ...(isAtomic ? ["gfl/payload/distro-fedora-atomic.sh"] : []),
          ...(hasWifi ? ["gfl/payload/goforlinux-wifi.nmconnection"] : []),
          "gfl/README.txt",
          "gfl/intent.redacted.json",
          "EFI/BOOT/grub.cfg",
          "boot/grub2/grub.cfg",
        ]
      : [
          "gfl/seed/user-data",
          "gfl/seed/meta-data",
          ...(wipe
            ? ["gfl/seed-wipe/user-data", "gfl/seed-wipe/meta-data"]
            : []),
          "gfl/payload/00-gfl.env",
          "gfl/payload/provision.sh",
          ...(hasWifi ? ["gfl/payload/08-goforlinux-wifi.nmconnection"] : []),
          ...(wipe ? ["gfl/payload/ubuntu-storage-guard.sh"] : []),
          "gfl/README.txt",
          "gfl/intent.redacted.json",
          "boot/grub/grub.cfg",
        ];

    return {
      adapter_id: distro.adapter,
      distro_id: distro.id,
      volume_label: "GOFORLINUX",
      overlay_paths,
      grub_cfg_preview: [
        "# Generated by GoForLinux (https://github.com/BeingNoAbility/GoForLinux).",
        "search --no-floppy --set=root --label GOFORLINUX",
        "insmod all_video",
        "set default=0",
        "set timeout=15",
        "set timeout_style=menu",
        "",
        ...grubEntries,
      ].join("\n\n"),
      primary_manifest_path,
      primary_manifest_preview,
    };
  },

  async inspectLocalIso(
    _path: string,
    _distroId: string,
    _verifyChecksum = false,
  ): Promise<IsoInspectResult> {
    throw new Error(
      "Local ISO SHA-256 inspection requires the GoForLinux Desktop App.",
    );
  },

  async executeBuild(
    _request: BuildRequest,
    _onEvent: (ev: PipelineEvent) => void,
  ): Promise<BuildResult> {
    throw new Error(
      "Direct USB flashing and disk image creation require the GoForLinux Desktop App or CLI.",
    );
  },
};
