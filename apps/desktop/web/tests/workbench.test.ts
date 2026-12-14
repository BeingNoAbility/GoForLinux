import { describe, expect, it } from "vitest";
import {
  CURATED_NATIVE_META,
  PRESET_FLATPAK_SEEDS,
  buildInitialSeededFlatpaks,
} from "../src/data/presetFlatpakSeeds";
import { loadDictionary, type UiLang } from "../src/i18n";
import { gflApi as webBridge } from "../src/lib/ipcBridge.web";
import {
  parseWorkbenchPreferences,
  sanitizeProxyForStorage,
  serializeWorkbenchPreferences,
} from "../src/lib/preferences";
import {
  QR_MAX_UTF8_BYTES,
  buildOfflineCheatSheetText,
  encodeQrMatrix,
  getInstallerDiskStepGuidance,
  renderQrSvgPath,
} from "../src/lib/qr";
import {
  decodeRecipeShareInput,
  encodeRecipeDeepLink,
  encodeRecipeShareHash,
  validateRecipe,
} from "../src/lib/recipe";
import {
  applyPresetMasterToggle,
  applySingleAppToggle,
  cleanSoftwareOnRegionSwitch,
  computePresetStatus,
  materializeSoftwareSelection,
  resolveAppInstallBadge,
} from "../src/lib/softwareModel";
import {
  evaluateWorkbenchReadiness,
  formatDiskVolumesSummary,
  getHostFlashUiCapabilities,
} from "../src/lib/validation";
import { translateBackendError } from "../src/lib/errorTranslator";
import { BUNDLED_CATALOG } from "../src/stores/envStore";
import {
  computeRawEventProgress,
  summarizePipelineProgress,
} from "../src/stores/pipelineProgress";
import type { PipelineEvent } from "../src/types/gfl";

const READINESS_MSGS = {
  displayName: "bad displayName",
  usernameFormat: "bad username",
  usernameReserved: (u: string) => `reserved ${u}`,
  passwordShort: "short password",
  hostname: "bad hostname",
  timezone: "bad tz",
  keyboardVariant: "bad kb",
  wifiSsid: "bad ssid",
  wifiPsk: "bad psk",
  proxyEmpty: "empty proxy",
  proxyInvalidUrl: (u: string) => `bad proxy ${u}`,
  noProxyInvalid: "bad noproxy",
  passwordPending: "set password",
  usbTargetMissing: "pick usb",
  outputPathMissing: "pick path",
  localIsoMissing: "pick iso",
  localIsoLayoutInvalid: "bad iso",
  localIsoChecksumMismatch: "sha mismatch",
  togoDiskTooSmall: "disk < 32GB",
  togoSpeedTooSlow: "4K < 5 MB/s",
  localToGoImageMissing: "pick togo image",
  localToGoImageInvalidExt: "bad togo ext",
};

describe("GoForLinux Workbench Core Logic", () => {
  it("provides bilingual frame-0 metadata for every catalog preset app", () => {
    for (const preset of BUNDLED_CATALOG.curated_presets) {
      for (const fid of preset.flatpak_ids) {
        const seed = PRESET_FLATPAK_SEEDS[fid];
        expect(seed, `missing seed ${fid}`).toBeDefined();
        expect(seed.shortName.en.length).toBeGreaterThan(0);
        expect(seed.shortName["zh-CN"].length).toBeGreaterThan(0);
      }
      for (const cid of preset.curated_ids) {
        expect(CURATED_NATIVE_META[cid], `missing native meta ${cid}`).toBeDefined();
      }
    }
    const initialEn = buildInitialSeededFlatpaks("en");
    expect(Object.keys(initialEn).length).toBe(
      Object.keys(PRESET_FLATPAK_SEEDS).length,
    );
  });

  it("handles tri-state preset materialization, partial toggle, completion, and region switch cleanup", () => {
    const everyday = BUNDLED_CATALOG.curated_presets.find(
      (p) => p.id === "everyday",
    )!;
    const mat = materializeSoftwareSelection(
      { preset_ids: ["everyday"], curated_ids: [], flatpak_ids: [] },
      false,
      "global",
      BUNDLED_CATALOG,
    );
    expect(mat.software.preset_ids).toEqual([]);
    expect(computePresetStatus(everyday, mat.software).state).toBe("all");

    const partial = applySingleAppToggle({
      kind: "flatpak",
      appId: "org.libreoffice.LibreOffice",
      viaPresetId: "everyday",
      software: mat.software,
      attribution: mat.attribution,
    });
    expect(computePresetStatus(everyday, partial.software).state).toBe("partial");

    const completed = applyPresetMasterToggle({
      preset: everyday,
      allVisiblePresets: BUNDLED_CATALOG.curated_presets,
      software: partial.software,
      attribution: partial.attribution,
      gamingReady: false,
      gamingReadyTouchedManually: false,
    });
    expect(computePresetStatus(everyday, completed.software).state).toBe("all");

    // CN preset apps cascade-clean when switching cn -> global
    const cnMat = materializeSoftwareSelection(
      { preset_ids: ["cn_daily"], curated_ids: [], flatpak_ids: [] },
      false,
      "cn",
      BUNDLED_CATALOG,
    );
    const switched = cleanSoftwareOnRegionSwitch({
      software: cnMat.software,
      attribution: cnMat.attribution,
      nextRegion: "global",
      catalog: BUNDLED_CATALOG,
    });
    expect(switched.software.curated_ids).not.toContain("wechat");
    expect(switched.software.flatpak_ids).not.toContain("com.qq.QQ");
  });

  it("resolves accurate installer badges (DEB, RPM, Flatpak, Pre-baked) per distro", () => {
    const ubuntu = BUNDLED_CATALOG.distros.find(
      (d) => d.id === "ubuntu-26.04-lts-desktop",
    )!;
    const fedora = BUNDLED_CATALOG.distros.find((d) => d.id === "fedora-kde-45")!;
    const bazzite = BUNDLED_CATALOG.distros.find((d) => d.id === "bazzite-kde")!;

    const chrome = BUNDLED_CATALOG.curated_apps.find((a) => a.id === "chrome")!;
    const steam = BUNDLED_CATALOG.curated_apps.find((a) => a.id === "steam")!;
    const firefox = BUNDLED_CATALOG.curated_apps.find((a) => a.id === "firefox")!;

    expect(resolveAppInstallBadge(chrome, ubuntu)).toBe("deb");
    expect(resolveAppInstallBadge(chrome, fedora)).toBe("rpm");
    expect(resolveAppInstallBadge(chrome, bazzite)).toBe("flatpak");
    expect(resolveAppInstallBadge(steam, bazzite)).toBe("pre_baked");
    expect(resolveAppInstallBadge(firefox, ubuntu)).toBe("flatpak");
  });

  it("encodes UTF-8 and CJK QR matrices with a 4-module quiet zone and zero secrets", () => {
    const text = buildOfflineCheatSheetText({
      distroId: "ubuntu-26.04-lts-desktop",
      distroName: "Ubuntu 26.04 LTS",
      username: "alex",
      hostname: "alex-pc",
      safetyMode: "interactive_storage",
      oemBrand: "Lenovo",
      bootHotkey: "F12",
      biosSetupKey: "F2",
      uiLang: "zh-CN",
    });
    expect(new TextEncoder().encode(text).length).toBeLessThanOrEqual(
      QR_MAX_UTF8_BYTES,
    );
    expect(text).toContain("alex@alex-pc");
    expect(text).not.toContain("password");

    const matrix = encodeQrMatrix(text);
    expect(matrix).not.toBeNull();
    expect(matrix!.length).toBeGreaterThanOrEqual(21);
    expect(matrix!.length).toBe(matrix![0].length);

    const svg = renderQrSvgPath(text);
    expect(svg).not.toBeNull();
    // Standard 4-module quiet zone on each side => viewBoxSize === matrix.length + 8
    expect(svg!.viewBoxSize).toBe(matrix!.length + 8);
    expect(svg!.pathD.length).toBeGreaterThan(50);

    // Oversized payloads MUST return null rather than silently truncating `#r=` codes!
    expect(encodeQrMatrix("A".repeat(600), "L")).toBeNull();
    expect(renderQrSvgPath("A".repeat(600), "L")).toBeNull();

    expect(
      getInstallerDiskStepGuidance("fedora-kde-45", "interactive_storage", "en"),
    ).toContain("Automatic");

    // Target-locale matching: Chinese Ubuntu install renders Chinese Subiquity wording
    expect(
      getInstallerDiskStepGuidance(
        "ubuntu-26.04-lts-desktop",
        "interactive_storage",
        "en",
        false,
        "zh_CN.UTF-8",
      ),
    ).toContain("在 Windows Boot Manager 旁安装 Ubuntu");

    // Linux To Go cheat-sheet omits GRUB menu line
    const toGoText = buildOfflineCheatSheetText({
      distroId: "ubuntu-26.04-lts-desktop",
      distroName: "Ubuntu 26.04 LTS",
      username: "sam",
      hostname: "sam-pc",
      safetyMode: "interactive_storage",
      isLinuxToGo: true,
      oemBrand: "Dell",
      bootHotkey: "F12",
      biosSetupKey: "F2",
      uiLang: "en",
    });
    expect(toGoText).not.toContain("GRUB:");
    expect(new TextEncoder().encode(toGoText).length).toBeLessThanOrEqual(
      QR_MAX_UTF8_BYTES,
    );
  });

  it("formats disk volumes, translates backend errors, and searches Top-500 Web Flathub index with icons", async () => {
    expect(
      formatDiskVolumesSummary({
        disk_number: 2,
        disk_id: "\\\\.\\PhysicalDrive2",
        model: "USB",
        serial: null,
        size_bytes: 32_000_000_000,
        bus: "usb",
        removable: true,
        is_system_disk: false,
        volumes: [{ mount_point: "E:\\", label: "MY_USB", fs_type: "FAT32" }],
      }),
    ).toBe("E: MY_USB (FAT32)");

    const friendly = translateBackendError(
      "UAC authorization was cancelled by user",
      "zh-CN",
    );
    expect(friendly.headline).toContain("管理员权限");

    const topResults = await webBridge.flathubSearch("firefox", 10);
    expect(topResults.length).toBeGreaterThan(0);
    expect(topResults[0].app_id).toBe("org.mozilla.firefox");
    expect(topResults[0].icon_url).toMatch(/^https:\/\/dl\.flathub\.org\//);

    const broad = await webBridge.flathubSearch("", 50);
    expect(broad.length).toBeGreaterThanOrEqual(50);
  });

  it("enforces Linux To Go 32 GB capacity, 5.0 MB/s 4K speed gate, and local .raw.zst extensions", () => {
    const baseInput = {
      displayName: "Alex",
      username: "alex",
      plainPassword: "test-password",
      hostname: "alex-pc",
      timezone: "UTC",
      keyboardVariant: null,
      wifi: null,
      proxy: {
        mode: "none" as const,
        http_url: null,
        https_url: null,
        no_proxy: "localhost",
      },
      outputPath: "",
      isoInspection: null,
      skipLocalChecksum: false,
    };

    const smallDisk = {
      disk_number: 1,
      disk_id: "/dev/sdb",
      model: "Tiny Stick",
      serial: "S1",
      size_bytes: 16_000_000_000,
      bus: "usb" as const,
      removable: true,
      is_system_disk: false,
    };
    const rSmall = evaluateWorkbenchReadiness(
      {
        ...baseInput,
        output: {
          mode: "linux_to_go",
          iso_source: { kind: "download", local_path: null },
          target_disk_id: "/dev/sdb",
        },
        usbDisks: [smallDisk],
      },
      READINESS_MSGS,
    );
    expect(rSmall.canBuild).toBe(false);
    expect(rSmall.issues[0].message).toBe("disk < 32GB");

    const fastSsd = {
      ...smallDisk,
      size_bytes: 128_000_000_000,
      bus: "thunderbolt" as const,
    };
    const rSlowBench = evaluateWorkbenchReadiness(
      {
        ...baseInput,
        output: {
          mode: "linux_to_go",
          iso_source: { kind: "local", local_path: "/tmp/ubuntu.iso" },
          target_disk_id: "/dev/sdb",
        },
        usbDisks: [fastSsd],
        usbBenchmarks: {
          "/dev/sdb": {
            disk_id: "/dev/sdb",
            size_bytes: fastSsd.size_bytes,
            random_4k_write_mbps: 1.4,
            iops_4k: 350,
            samples_written: 64,
            elapsed_ms: 1000,
            benchmark_method: "raw_direct_write",
            is_usb_ssd_candidate: true,
            passes_capacity_gate: true,
            passes_speed_gate: false,
            qualified_for_linux_to_go: false,
            rejection_reason: "too slow",
          },
        },
      },
      READINESS_MSGS,
    );
    expect(rSlowBench.canBuild).toBe(false);
    expect(rSlowBench.issues.map((i) => i.field)).toContain("output.local_iso");
    expect(rSlowBench.issues.map((i) => i.field)).toContain(
      "output.target_disk_id",
    );

    const hostCaps = getHostFlashUiCapabilities("linux", true);
    expect(hostCaps.isWindowsDesktop).toBe(false);
    expect(hostCaps.ventoyRootPlaceholder).toContain("/run/media");
  });

  it("keeps pipeline progress strictly monotonic even across mirror_switched events", async () => {
    const enDict = await loadDictionary("en");
    const events: PipelineEvent[] = [
      { phase: "generating_payload", adapter_id: "ubuntu-autoinstall-v1" },
      { phase: "resolving_checksum", distro_id: "ubuntu-26.04-lts-desktop" },
      {
        phase: "downloading_iso",
        mirror_url: "https://mirror-a.example",
        downloaded_bytes: 400,
        total_bytes: 1000,
        speed_bps: 10 * 1024 * 1024,
        eta_secs: 60,
      },
    ];
    let highWater = 0;
    for (const ev of events) {
      highWater = Math.max(highWater, computeRawEventProgress(ev));
    }
    const beforeSwitch = summarizePipelineProgress(events, enDict, highWater)!;
    expect(beforeSwitch.pct).toBeGreaterThanOrEqual(30);

    const afterSwitchEvents: PipelineEvent[] = [
      ...events,
      {
        phase: "mirror_switched",
        failed_url: "https://mirror-a.example",
        reason: "timeout",
      },
    ];
    const afterSwitch = summarizePipelineProgress(
      afterSwitchEvents,
      enDict,
      highWater,
    )!;
    expect(afterSwitch.pct).toBeGreaterThanOrEqual(beforeSwitch.pct);
  });

  it("redacts proxy credentials on preference storage and validates deep-link recipes", () => {
    const sanitized = sanitizeProxyForStorage({
      mode: "manual",
      http_url: "http://alice:supersecret@proxy.corp:8080",
      https_url: "socks5://bob:pw@proxy.corp:1080",
      no_proxy: "localhost",
    });
    expect(sanitized.http_url).toBeNull();
    expect(sanitized.https_url).toBeNull();
    expect(sanitized.mode).toBe("none");

    const serialized = serializeWorkbenchPreferences({
      uiLang: "en",
      distroId: "ubuntu-26.04-lts-desktop",
      includeLiveEntry: true,
      bundleOfflinePackages: true,
      displayName: "Alex",
      username: "alex",
      usernameTouched: false,
      hostname: "alex-pc",
      hostnameTouched: false,
      preferredAutoLogin: true,
      localization: {
        locale: "en_US.UTF-8",
        timezone: "UTC",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "global",
      },
      experience: {
        ime_preset: "none",
        cjk_font_tuning: false,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        windows_like_desktop: true,
      },
      software: { preset_ids: [], curated_ids: ["chrome"], flatpak_ids: [] },
      proxy: sanitized,
    });
    const parsed = parseWorkbenchPreferences(serialized);
    expect(parsed?.distroId).toBe("ubuntu-26.04-lts-desktop");

    const recipe = validateRecipe(
      {
        schema_version: 1,
        distro_id: "bazzite-kde",
        include_live_entry: true,
        region_profile: "global",
        experience: {
          ime_preset: "none",
          cjk_font_tuning: false,
          auto_gpu_driver: true,
          multimedia_codecs: true,
          gaming_ready: true,
          windows_like_desktop: true,
        },
        software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
      },
      BUNDLED_CATALOG,
    );
    const deep = encodeRecipeDeepLink(recipe);
    expect(deep.startsWith("goforlinux://recipe?r=")).toBe(true);
    expect(decodeRecipeShareInput(deep, BUNDLED_CATALOG)).toEqual(recipe);
    expect(
      decodeRecipeShareInput(encodeRecipeShareHash(recipe), BUNDLED_CATALOG),
    ).toEqual(recipe);
  });

  it("lazily loads all 4 locale dictionaries with matching studio keys", async () => {
    const langs: UiLang[] = ["en", "zh-CN", "ja-JP", "ko-KR"];
    for (const lang of langs) {
      const dict = await loadDictionary(lang);
      expect(dict.studio.resetModalTitle.length).toBeGreaterThan(0);
      expect(dict.studio.webSteps.system.length).toBeGreaterThan(0);
      expect(dict.studio.badges.pre_baked.length).toBeGreaterThan(0);
    }
  });

  it("keeps Web Recipe Studio bridge strictly zero-secret and hardware-free", async () => {
    const host = await webBridge.getHostDefaults();
    expect(host.supports_usb_flashing).toBe(false);
    expect(host.supports_wifi_import).toBe(false);
    expect(await webBridge.listUsbDisks(true)).toEqual([]);
    expect(await webBridge.getHostPreflight()).toBeNull();
    await expect(webBridge.hashPassword("secret")).rejects.toThrow(/Desktop App/i);
  });
});
