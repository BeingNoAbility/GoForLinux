import rawCatalog from "../../../../../catalog/catalog.v1.json";
import type {
  BuildRequest,
  BuildResult,
  CatalogResponse,
  FieldValidationError,
  FlathubAppCard,
  GflRecipe,
  CachedIsoEntry,
  HostInfoResponse,
  HostPreflightReport,
  IsoCacheStatus,
  IsoInspectResult,
  MirrorPool,
  MirrorSpeedReport,
  PayloadPreview,
  PhysicalDisk,
  PipelineEvent,
  RecipeExportResponse,
  RegionProfile,
  RemoteCatalog,
  RestoreUsbRequest,
  RestoredUsb,
  SpeedtestBundle,
  UsbLayout,
  UserIntent,
  VentoyTargetCandidate,
  WifiConfig,
  WifiImportOutcome,
} from "../types/gfl";
import {
  encodeRecipeShareHash,
  importRecipeTextOrShare,
  serializeRecipeJson,
  validateRecipe,
} from "./recipe";
import {
  RESERVED_USERNAMES,
  hasControlChars,
  isValidHostname,
  isValidKeyboardVariant,
  isValidNoProxy,
  isValidProxyUrl,
  isValidTimezone,
  isValidUsernameFormat,
  isValidWpaPassphrase,
  utf8ByteLength,
} from "./validation";

const BUNDLED_CATALOG = rawCatalog as unknown as RemoteCatalog;
const FOUR_GIB = 4 * 1024 * 1024 * 1024;
const THIRTY_TWO_GIB = 32 * 1024 * 1024 * 1024;

let mockCancelRequested = false;
let mockCachedEntries: CachedIsoEntry[] = [
  {
    filename: BUNDLED_CATALOG.distros[0].iso.filename,
    distro_id: BUNDLED_CATALOG.distros[0].id,
    size_bytes: BUNDLED_CATALOG.distros[0].iso.size_bytes,
    expected_bytes: BUNDLED_CATALOG.distros[0].iso.size_bytes,
    is_partial: false,
  },
];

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
    summary: "Open-source launcher for Epic Games, GOG, and Amazon Prime Games with Proton",
    icon_url: null,
    category: "Game",
    developer: "Heroic Games",
    verified: true,
    installs_last_month: 185000,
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
    summary: "Office productivity suite with high document layout compatibility",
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
  const regionTags =
    region === "global" ? ["global"] : [region, "global"];
  const results = pool.mirrors
    .map((m) => {
      const matchesRegion =
        m.regions.includes(region) ||
        (region === "global" && m.regions.includes("global"));
      const ttfb = matchesRegion
        ? 24 + ((m.id.length * 7) % 35)
        : 145 + ((m.id.length * 13) % 90);
      const bw = matchesRegion
        ? 46_000 - ((m.id.length * 1900) % 12_000)
        : 11_500;
      const score = Number(((bw / 1024) * 2.2 - ttfb * 0.12).toFixed(1));
      return {
        mirror_id: m.id,
        name: m.name,
        base_url: m.base_url,
        official: Boolean(m.official),
        reachable: true,
        http_status: 206,
        ttfb_ms: ttfb,
        throughput_kbps: bw,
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
    if (lower === "zh-cn" || lower === "zh-hans-cn") {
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
      host_os: "browser-preview",
      supports_usb_flashing: true,
      supports_wifi_import: true,
    };
  },

  async getHostPreflight(): Promise<HostPreflightReport> {
    return {
      firmware: "uefi",
      secure_boot: true,
      gpus: [
        {
          name: "NVIDIA GeForce RTX 4060 Laptop GPU",
          vendor: "nvidia",
          pnp_id: "PCI\\VEN_10DE&DEV_28E0",
        },
      ],
      intel_rst_vmd_active: false,
      fast_startup_enabled: true,
      bitlocker_active: false,
      wifi_adapters: [
        {
          name: "Intel(R) Wi-Fi 6E AX211 160MHz",
          pnp_id: "PCI\\VEN_8086&DEV_51F0",
          support: "supported",
        },
      ],
      system_manufacturer: "Lenovo",
      boot_menu_hotkey: "F12",
      max_internal_unallocated_bytes: 64 * 1024 * 1024 * 1024,
      advisories: [
        {
          code: "nvidia_secure_boot",
          severity: "info",
          title: "NVIDIA GPU + UEFI Secure Boot Enabled",
          detail:
            "Ubuntu 26.04 LTS ships Canonical-signed NVIDIA kernel modules that load smoothly under Secure Boot without BIOS changes. Fedora KDE skips unsigned NVIDIA modules while Secure Boot is active unless you enroll a MOK key.",
          recommended_distro_id: "ubuntu-26.04-lts-desktop",
        },
        {
          code: "fast_startup_enabled",
          severity: "warning",
          title: "Windows Fast Startup (Hybrid Hibernation) Is Active",
          detail:
            "Before dual-booting alongside Windows, disable Fast Startup in Control Panel -> Power Options (or hold Shift while clicking Shut down) so Windows unlocks shared NTFS partitions and Wi-Fi/Bluetooth firmware.",
          recommended_distro_id: null,
        },
      ],
    };
  },

  async readCurrentWifi(): Promise<WifiConfig | null> {
    await sleep(180);
    return {
      ssid: "Home-Fiber-5G",
      psk: "GoForLinux2026!",
      security: "wpa_psk",
      hidden: false,
      inherited_from_windows: true,
    };
  },

  async readCurrentWifiDetailed(): Promise<WifiImportOutcome> {
    const wifi = await mockBridge.readCurrentWifi();
    return wifi ? { status: "imported", wifi } : { status: "no_active_wifi" };
  },

  async listIsoCache(): Promise<IsoCacheStatus> {
    const total_bytes = mockCachedEntries.reduce((acc, e) => acc + e.size_bytes, 0);
    return {
      cache_dir: "C:\\Users\\Alex\\AppData\\Local\\GoForLinux\\isos",
      total_bytes,
      entries: [...mockCachedEntries],
    };
  },

  async deleteCachedIso(filename: string): Promise<IsoCacheStatus> {
    mockCachedEntries = mockCachedEntries.filter((e) => e.filename !== filename);
    return mockBridge.listIsoCache();
  },

  async scanVentoyTargets(
    distroId: string,
    _customDir?: string | null,
  ): Promise<VentoyTargetCandidate[]> {
    const spec =
      BUNDLED_CATALOG.distros.find((d) => d.id === distroId) ??
      BUNDLED_CATALOG.distros[0];
    return [
      {
        root_path: "E:\\",
        volume_label: "Ventoy",
        free_bytes: 58 * 1024 * 1024 * 1024,
        total_bytes: 128 * 1024 * 1024 * 1024,
        matching_isos: [`/ISO/${spec.iso.filename}`],
      },
    ];
  },

  async openDiskManagement(): Promise<void> {
    await sleep(40);
  },

  async cancelBuild(): Promise<boolean> {
    mockCancelRequested = true;
    return true;
  },

  async listUsbDisks(includeFixedUsb: boolean): Promise<PhysicalDisk[]> {
    const sticks: PhysicalDisk[] = [
      {
        disk_number: 2,
        disk_id: "PhysicalDrive2",
        model: "SanDisk Extreme Pro USB 3.2",
        serial: "4C530001290815114293",
        size_bytes: 128 * 1024 * 1024 * 1024,
        bus: "usb",
        removable: true,
        is_system_disk: false,
      },
      {
        disk_number: 4,
        disk_id: "PhysicalDrive4",
        model: "Kingston DataTraveler USB 3.2",
        serial: "001A4D5E9982F1042718",
        size_bytes: 32 * 1024 * 1024 * 1024,
        bus: "usb",
        removable: true,
        is_system_disk: false,
      },
    ];
    if (includeFixedUsb) {
      sticks.push({
        disk_number: 3,
        disk_id: "PhysicalDrive3",
        model: "Samsung PSSD T7 Shield",
        serial: "S6XPNJ0W408921",
        size_bytes: 1000 * 1024 * 1024 * 1024,
        bus: "usb",
        removable: false,
        is_system_disk: false,
      });
    }
    return sticks;
  },

  async restoreUsbDisk(request: RestoreUsbRequest): Promise<RestoredUsb> {
    await sleep(320);
    const disks = await mockBridge.listUsbDisks(request.allow_fixed_usb);
    const matched = disks.find((d) => d.disk_id === request.disk_id);
    if (!matched) {
      throw new Error(`USB disk \`${request.disk_id}\` is no longer attached.`);
    }
    const cleanLabel = (request.label ?? "")
      .trim()
      .replace(/[^A-Za-z0-9_-]/g, "")
      .slice(0, 11)
      .toUpperCase();
    const filesystem = matched.size_bytes > THIRTY_TWO_GIB ? "exfat" : "fat32";
    return {
      disk_id: matched.disk_id,
      mount_root: "E:\\",
      filesystem,
      volume_label: cleanLabel || "USB_DRIVE",
      size_bytes: matched.size_bytes,
    };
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
    await sleep(260);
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
    if ([...plain].length < 4) {
      throw new Error("field `password`: must be at least 4 characters");
    }
    if (utf8ByteLength(plain) > 1024) {
      throw new Error("field `password`: is unreasonably long");
    }
    // Deterministic 86-char `./A-Za-z0-9` SHA-512 crypt format compatible with schema regex in preview mode.
    const alphabet =
      "./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let body = "";
    let h = 2166136261;
    for (let i = 0; i < 86; i++) {
      const ch = plain.charCodeAt(i % plain.length) ^ (i * 37);
      h = Math.imul(h ^ ch, 16777619) >>> 0;
      body += alphabet[h % 64];
    }
    return `$6$gflpreview123456$${body}`;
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
          reason:
            "must be 8-63 printable UTF-8 bytes or 64 hex digits",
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
    const isFedora = distro.family === "fedora";
    const wipe = intent.target.safety_mode === "full_wipe_unattended";

    const primary_manifest_path = isFedora
      ? wipe
        ? "gfl/ks-wipe.cfg"
        : "gfl/ks-safe.cfg"
      : wipe
        ? "gfl/seed-wipe/user-data"
        : "gfl/seed/user-data";

    const primary_manifest_preview = isFedora
      ? [
          `# Generated by GoForLinux 0.2.0 for ${distro.id}`,
          "graphical",
          `lang ${intent.localization.locale}`,
          `keyboard --xlayouts='${intent.localization.keyboard_layout}'`,
          `timezone ${intent.localization.timezone}`,
          "rootpw --lock",
          `user --name=${intent.identity.username} --gecos="${intent.identity.display_name}" --groups=wheel --iscrypted --password=${intent.identity.password_sha512}`,
          `network --hostname=${intent.identity.hostname}`,
          "firstboot --disable",
          ...(wipe
            ? [
                "# Single-Internal-Disk Wipe Guard: %pre verifies exactly 1 non-USB internal disk",
                "%include /tmp/gfl-storage.ks",
              ]
            : [
                "# SAFE MODE: stops ONLY at Installation Destination so you confirm the disk.",
              ]),
          "reboot",
          "",
          "%post --log=/var/log/goforlinux-ks-post.log",
          "/usr/bin/bash /usr/local/lib/goforlinux/provision.sh install || true",
          "/usr/bin/bash /usr/local/lib/goforlinux/provision.sh register-firstboot || true",
          "%end",
        ].join("\n")
      : [
          "#cloud-config",
          "# Generated by GoForLinux 0.2.0 (Staged Payload Architecture)",
          "autoinstall:",
          "  version: 1",
          "  refresh-installer: { update: false }",
          `  locale: ${intent.localization.locale}`,
          `  timezone: ${intent.localization.timezone}`,
          `  keyboard: { layout: ${intent.localization.keyboard_layout} }`,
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

    const grubEntries = [
      isFedora
        ? `menuentry "GoForLinux: Safe Preconfigured Install of ${distro.name} (Confirm Disk Only)" --id gfl-safe-install-0 {\n    set gfxpayload=keep\n    linux /boot/x86_64/loader/linux root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb inst.updates=file:///run/initramfs/live/gfl/updates-safe.img liveinst\n    initrd /boot/x86_64/loader/initrd\n}`
        : `menuentry "GoForLinux: Safe Preconfigured Install of ${distro.name} (Confirm Disk Only)" --id gfl-safe-install-0 {\n    set gfxpayload=keep\n    linux /casper/vmlinuz autoinstall "ds=nocloud;s=/cdrom/gfl/seed/" --- quiet splash\n    initrd /casper/initrd\n}`,
    ];
    if (intent.target.include_live_entry) {
      grubEntries.push(
        `menuentry "Try ${distro.name} Live Desktop (No Changes to This PC)" --id gfl-try-live-1 {\n    set gfxpayload=keep\n    linux ${isFedora ? "/boot/x86_64/loader/linux root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb" : "/casper/vmlinuz --- quiet splash"}\n    initrd ${isFedora ? "/boot/x86_64/loader/initrd" : "/casper/initrd"}\n}`,
      );
    }
    if (wipe) {
      grubEntries.push(
        `menuentry "GoForLinux: Full Unattended Install of ${distro.name} (ERASES ENTIRE DISK)" --id gfl-full-wipe-2 {\n    set gfxpayload=keep\n    linux ${isFedora ? "/boot/x86_64/loader/linux root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb inst.updates=file:///run/initramfs/live/gfl/updates-wipe.img liveinst" : '/casper/vmlinuz autoinstall "ds=nocloud;s=/cdrom/gfl/seed-wipe/" --- quiet splash'}\n    initrd ${isFedora ? "/boot/x86_64/loader/initrd" : "/casper/initrd"}\n}`,
      );
    }

    const overlay_paths = isFedora
      ? [
          "gfl/ks-safe.cfg",
          "gfl/updates-safe.img",
          ...(wipe ? ["gfl/ks-wipe.cfg", "gfl/updates-wipe.img"] : []),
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
    path: string,
    distroId: string,
    verifyChecksum = false,
  ): Promise<IsoInspectResult> {
    await sleep(200);
    const distro =
      BUNDLED_CATALOG.distros.find((d) => d.id === distroId) ??
      BUNDLED_CATALOG.distros[0];
    const hasOversized = distro.iso.size_bytes >= FOUR_GIB;
    const usb_layout: UsbLayout = hasOversized
      ? "dual_esp_iso9660"
      : "single_fat32";
    return {
      path,
      volume_label: distro.name,
      file_count: 412,
      total_file_bytes: distro.iso.size_bytes,
      has_uefi_x64_loader: true,
      oversized_files: hasOversized
        ? ["casper/minimal.standard.live.squashfs"]
        : [],
      usb_layout,
      layout_valid: true,
      layout_error: null,
      sha256: verifyChecksum ? (distro.iso.sha256 ?? null) : null,
      expected_sha256: distro.iso.sha256 ?? null,
      checksum_matched: verifyChecksum ? true : null,
    };
  },

  async executeBuild(
    request: BuildRequest,
    onEvent: (ev: PipelineEvent) => void,
  ): Promise<BuildResult> {
    mockCancelRequested = false;
    await mockBridge.validateIntent(request.intent);
    const distro =
      BUNDLED_CATALOG.distros.find(
        (d) => d.id === request.intent.target.distro_id,
      ) ?? BUNDLED_CATALOG.distros[0];
    onEvent({ phase: "generating_payload", adapter_id: distro.adapter });
    await sleep(140);

    const mode = request.intent.output.mode;
    const usb_layout: UsbLayout | null =
      mode === "usb_uefi" || mode === "virtual_usb_image"
        ? distro.iso.size_bytes >= FOUR_GIB
          ? "dual_esp_iso9660"
          : "single_fat32"
        : null;

    if (mode === "usb_uefi" || mode === "virtual_usb_image") {
      onEvent({ phase: "resolving_checksum", distro_id: distro.id });
      await sleep(120);
      if (request.intent.output.iso_source.kind === "download") {
        const mirror =
          request.intent.mirrors.iso[0] ?? "https://releases.ubuntu.com";
        for (const frac of [0.25, 0.6, 1.0]) {
          if (mockCancelRequested) {
            throw new Error("Build cancelled.");
          }
          const dl = Math.round(distro.iso.size_bytes * frac);
          const speed = 54 * 1024 * 1024;
          const eta = Math.max(0, Math.round((distro.iso.size_bytes - dl) / speed));
          onEvent({
            phase: "downloading_iso",
            mirror_url: mirror,
            downloaded_bytes: dl,
            total_bytes: distro.iso.size_bytes,
            speed_bps: speed,
            eta_secs: eta,
          });
          await sleep(140);
        }
      }
      onEvent({
        phase: "checksum_verified",
        sha256:
          distro.iso.sha256 ??
          "601e30fbf5d97759367c632e2c33630665039b7e2158fd068403da3ccf1bda1f",
      });
      await sleep(120);
      if (mode === "usb_uefi") {
        onEvent({
          phase: "formatting_usb",
          disk_id: request.intent.output.target_disk_id ?? "PhysicalDrive2",
        });
        await sleep(160);
      }
      for (const [frac, file] of [
        [0.35, "EFI/BOOT/BOOTX64.EFI"],
        [
          0.75,
          usb_layout === "dual_esp_iso9660"
            ? "Partition 2 (ISO 9660 + gfl/payload)"
            : "LiveOS/squashfs.img",
        ],
        [1.0, "boot/grub/grub.cfg"],
      ] as const) {
        const done = Math.round(distro.iso.size_bytes * frac);
        const wrSpeed = 78 * 1024 * 1024;
        onEvent({
          phase: "writing_files",
          current_file: file,
          bytes_done: done,
          bytes_total: distro.iso.size_bytes,
          speed_bps: wrSpeed,
          eta_secs: Math.max(0, Math.round((distro.iso.size_bytes - done) / wrSpeed)),
        });
        await sleep(140);
      }
    }

    const result: BuildResult = {
      mode,
      output_location:
        mode === "usb_uefi"
          ? "E:\\ (GOFORLINUX)"
          : request.output_path || "goforlinux-output.img",
      files_written: mode === "vm_seed" ? 2 : 418,
      bytes_written: mode === "vm_seed" ? 524_288 : distro.iso.size_bytes,
      sha256_verified: distro.iso.sha256 ?? null,
      usb_layout,
      summary: `Ready (${distro.name} · ${mode}${usb_layout === "dual_esp_iso9660" ? " · Dual ESP+ISO9660" : ""})`,
    };
    onEvent({ phase: "completed", result });
    return result;
  },
};
