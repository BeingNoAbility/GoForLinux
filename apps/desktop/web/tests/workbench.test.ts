import { describe, expect, it } from "vitest";
import { formatSafeHost } from "../src/components/shared/DownloadNetworkCard";
import { FEATURED_RECIPE_TEMPLATES } from "../src/data/featuredRecipes";
import {
  CURATED_NATIVE_META,
  PRESET_FLATPAK_SEEDS,
  buildInitialSeededFlatpaks,
} from "../src/data/presetFlatpakSeeds";
import { loadDictionary, type UiLang } from "../src/i18n";
import { translateBackendError } from "../src/lib/errorTranslator";
import {
  inferPurposeFromIntent,
  recommendConfigForPurpose,
} from "../src/lib/guidedRecommendations";
import { gflApi as webBridge } from "../src/lib/ipcBridge.web";
import {
  LEGACY_V1_PREFS_STORAGE_KEY,
  PREFS_STORAGE_KEY,
  clearSavedPreferences,
  loadSavedPreferences,
  parseLegacyV1UiPreferences,
  parseWorkbenchPreferences,
  sanitizeProxyForStorage,
  savePreferences,
  serializeWorkbenchPreferences,
} from "../src/lib/preferences";
import { resolveTheme } from "../src/lib/theme";
import { useBuildStore } from "../src/stores/buildStore";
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
  hasRecipeParamInLocation,
  validateRecipe,
} from "../src/lib/recipe";
import {
  applyPresetMasterToggle,
  applySingleAppToggle,
  computePresetStatus,
  materializeSoftwareSelection,
  resolveAppInstallBadge,
} from "../src/lib/softwareModel";
import {
  evaluateWorkbenchReadiness,
  formatDiskVolumesSummary,
  getHostFlashUiCapabilities,
  isValidGithubMirrorUrl,
  isValidLocalToGoImagePath,
  isValidOfficialReleaseUrl,
  validateStep2Fields,
} from "../src/lib/validation";
import { computeHostDefaultsPatch } from "../src/state/wizardStore";
import { BUNDLED_CATALOG, useEnvStore } from "../src/stores/envStore";
import { useIntentStore } from "../src/stores/intentStore";
import {
  computeOfflinePackageRatio,
  computeRawEventProgress,
  summarizePipelineProgress,
} from "../src/stores/pipelineProgress";
import { summarizeEvent } from "../src/components/flash/PartitionBlueprints";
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

  it("handles tri-state preset materialization, partial toggle, completion, and cross-region software preservation", () => {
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

    // CN preset apps remain available regardless of download mirror region (`jp` / `global`)
    const cnInJp = materializeSoftwareSelection(
      { preset_ids: ["cn_daily"], curated_ids: [], flatpak_ids: [] },
      false,
      "jp",
      BUNDLED_CATALOG,
    );
    expect(cnInJp.software.curated_ids).toContain("wechat");
    expect(cnInJp.software.flatpak_ids).toContain("com.qq.QQ");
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
        apply_to_target: false,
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
      apply_to_target: true,
    });
    expect(sanitized.http_url).toBeNull();
    expect(sanitized.https_url).toBeNull();
    expect(sanitized.mode).toBe("none");
    expect(sanitized.apply_to_target).toBe(false);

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

  it("lazily loads all 4 locale dictionaries with matching studio and parity keys", async () => {
    const langs: UiLang[] = ["en", "zh-CN", "ja-JP", "ko-KR"];
    for (const lang of langs) {
      const dict = await loadDictionary(lang);
      expect(dict.studio.resetModalTitle.length).toBeGreaterThan(0);
      expect(dict.studio.webSteps.system.length).toBeGreaterThan(0);
      expect(dict.studio.badges.pre_baked.length).toBeGreaterThan(0);
      expect(dict.accountExtras.useMirrorsToggle.length).toBeGreaterThan(0);
      expect(dict.accountExtras.githubMirrorInvalid.length).toBeGreaterThan(0);
      expect(dict.accountExtras.nonAsciiUsernameAlertTitle.length).toBeGreaterThan(0);
      expect(dict.step1.atomicPrebakedBadge.length).toBeGreaterThan(0);
      expect(dict.flashExtras.vmSeedModeNote.length).toBeGreaterThan(0);
      expect(dict.guided.welcome.title.length).toBeGreaterThan(0);
      expect(dict.guided.shell.desktopSteps).toHaveLength(4);
      expect(dict.guided.shell.webSteps).toHaveLength(3);
      expect(dict.guided.setupStep.stages).toHaveLength(4);
    }
  });

  it("applies host locale/region defaults even after user clicks a distro during startup", () => {
    const cnHost = {
      os_locale: "zh-CN",
      posix_locale: "zh_CN.UTF-8",
      timezone: "Asia/Shanghai",
      keyboard_layout: "us",
      keyboard_variant: null,
      region_profile: "cn" as const,
      host_os: "windows",
      supports_usb_flashing: true,
      supports_wifi_import: true,
    };

    // Clicking Bazzite AMD before startup finishes MUST NOT drop zh_CN.UTF-8 host defaults!
    const patch = computeHostDefaultsPatch(cnHost, {
      regionTouched: false,
      localeTouched: false,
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
      },
    });
    expect(patch).not.toBeNull();
    expect(patch?.localization.locale).toBe("zh_CN.UTF-8");
    expect(patch?.localization.timezone).toBe("Asia/Shanghai");
    expect(patch?.localization.region_profile).toBe("cn");
    expect(patch?.ime_preset).toBe("pinyin");
    expect(patch?.cjk_font_tuning).toBe(true);

    // Switching download mirror region before host defaults resolve keeps `jp` mirrors
    // while STILL filling untouched host locale, IME, keyboard, and timezone!
    const partialPatch = computeHostDefaultsPatch(cnHost, {
      regionTouched: true,
      localeTouched: false,
      imeTouched: false,
      timezoneTouched: false,
      keyboardTouched: false,
      localization: {
        locale: "en_US.UTF-8",
        timezone: "UTC",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "jp",
      },
      experience: {
        ime_preset: "none",
        cjk_font_tuning: false,
      },
    });
    expect(partialPatch).not.toBeNull();
    expect(partialPatch?.localization.region_profile).toBe("jp");
    expect(partialPatch?.localization.locale).toBe("zh_CN.UTF-8");
    expect(partialPatch?.localization.timezone).toBe("Asia/Shanghai");
    expect(partialPatch?.ime_preset).toBe("pinyin");

    // Explicit user customization of all 5 environment domains is never overwritten
    expect(
      computeHostDefaultsPatch(cnHost, {
        regionTouched: true,
        localeTouched: true,
        imeTouched: true,
        timezoneTouched: true,
        keyboardTouched: true,
        localization: {
          locale: "ja_JP.UTF-8",
          timezone: "Asia/Tokyo",
          keyboard_layout: "jp",
          keyboard_variant: null,
          region_profile: "jp",
        },
        experience: {
          ime_preset: "mozc",
          cjk_font_tuning: true,
        },
      }),
    ).toBeNull();
  });

  it("validates split .raw.zst.partNN To-Go paths, HTTPS GitHub mirrors, and preference persistence", () => {
    expect(isValidLocalToGoImagePath("/tmp/gfl-togo-bazzite-kde-45-x86_64.raw.zst")).toBe(true);
    expect(isValidLocalToGoImagePath("/tmp/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00")).toBe(true);
    expect(isValidLocalToGoImagePath("C:\\Downloads\\gfl-togo-ubuntu.img.zst.part12")).toBe(true);
    expect(isValidLocalToGoImagePath("/tmp/gfl-togo-bazzite.raw.zst.part")).toBe(false);
    expect(isValidLocalToGoImagePath("/tmp/ubuntu.iso")).toBe(false);

    expect(isValidGithubMirrorUrl("https://gh-proxy.org")).toBe(true);
    expect(isValidGithubMirrorUrl("https://mirror.example.com/github")).toBe(true);
    expect(isValidGithubMirrorUrl("https://mirror.example.com/proxy?url={url}")).toBe(true);
    expect(isValidGithubMirrorUrl("https://mirror.example.com/gh/{url}")).toBe(true);
    expect(isValidGithubMirrorUrl("http://gh-proxy.org")).toBe(false);
    expect(isValidGithubMirrorUrl("https://user:pass@gh-proxy.org")).toBe(false);
    expect(isValidGithubMirrorUrl("https://gh-proxy.org?foo=bar")).toBe(false);
    expect(isValidGithubMirrorUrl("https://gh-proxy.org/../escape")).toBe(false);

    const tmplSerialized = serializeWorkbenchPreferences({
      uiLang: "zh-CN",
      distroId: "bazzite-kde",
      includeLiveEntry: true,
      bundleOfflinePackages: false,
      displayName: "",
      username: "",
      usernameTouched: false,
      hostname: "",
      hostnameTouched: false,
      preferredAutoLogin: true,
      localization: {
        locale: "zh_CN.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "cn",
      },
      experience: {
        ime_preset: "pinyin",
        cjk_font_tuning: true,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: true,
        windows_like_desktop: true,
      },
      software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
      proxy: { mode: "none", http_url: null, https_url: null, no_proxy: "localhost", apply_to_target: false },
      useMirrors: true,
      githubMirror: "https://mirror.example.com/proxy?url={url}",
    });
    expect(parseWorkbenchPreferences(tmplSerialized)?.githubMirror).toBe(
      "https://mirror.example.com/proxy?url={url}",
    );

    const ghErr = translateBackendError(
      "checksum resolution failed: https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS.minisig unavailable: operation timed out",
      "zh-CN",
    );
    expect(ghErr.suggestGithubMirror).toBe(true);
    expect(ghErr.headline).toContain("GitHub");

    const serialized = serializeWorkbenchPreferences({
      uiLang: "zh-CN",
      distroId: "bazzite-kde",
      includeLiveEntry: true,
      bundleOfflinePackages: false,
      displayName: "",
      username: "",
      usernameTouched: false,
      hostname: "",
      hostnameTouched: false,
      preferredAutoLogin: true,
      localization: {
        locale: "zh_CN.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "cn",
      },
      experience: {
        ime_preset: "pinyin",
        cjk_font_tuning: true,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: true,
        windows_like_desktop: true,
      },
      software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
      proxy: { mode: "none", http_url: null, https_url: null, no_proxy: "localhost", apply_to_target: false },
      useMirrors: false,
      githubMirror: "https://gh-proxy.org",
    });
    const parsed = parseWorkbenchPreferences(serialized);
    expect(parsed?.useMirrors).toBe(false);
    expect(parsed?.githubMirror).toBe("https://gh-proxy.org");

    // Credential-bearing or non-HTTPS githubMirror stored by tampered prefs is dropped safely
    const tampered = JSON.parse(serialized);
    tampered.githubMirror = "https://user:pw@evil.example";
    expect(parseWorkbenchPreferences(JSON.stringify(tampered))?.githubMirror).toBeNull();
  });

  it("tracks smooth byte-level offline package progress and separates pre-write verify from USB writing", async () => {
    const enDict = await loadDictionary("en");
    const offlineStart: PipelineEvent = {
      phase: "downloading_offline_packages",
      label: "Flathub summary (x86_64)",
      item_index: 0,
      item_total: 4,
      downloaded_bytes: 50 * 1024 * 1024,
      total_bytes: 100 * 1024 * 1024,
    };
    const offlineMid: PipelineEvent = {
      ...offlineStart,
      downloaded_bytes: 90 * 1024 * 1024,
    };
    expect(computeRawEventProgress(offlineMid)).toBeGreaterThan(
      computeRawEventProgress(offlineStart),
    );

    // `item_index === 0` (summary fetch with no prior direct jobs) MUST omit `(0/N)` from labels.
    const summaryZeroSummary = summarizePipelineProgress(
      [offlineStart],
      enDict,
      0,
    )!;
    expect(summaryZeroSummary.label).toBe(
      enDict.step4.phases.downloadingOfflinePackages,
    );
    expect(summaryZeroSummary.label).not.toContain("(0/");
    expect(summaryZeroSummary.telemetry).toBe("Flathub summary (x86_64)");
    const summaryZeroEvent = summarizeEvent(offlineStart, enDict);
    expect(summaryZeroEvent.label).not.toContain("(0/");

    // `item_index === 0` smoothly advances ratio within `[0, 1/N]` without ever jumping ahead.
    expect(computeOfflinePackageRatio(0, 4, 0, 100)).toBe(0);
    expect(computeOfflinePackageRatio(0, 4, 50, 100)).toBeCloseTo(0.125, 5);
    expect(computeOfflinePackageRatio(0, 4, 100, 100)).toBeCloseTo(0.25, 5);

    // With `direct_job_count = 2` and 1 Flatpak app (~4 transitive OSTree refs => `item_total = 6`),
    // fetching the Flathub summary (`3/6`) stays at `0.50` (well below `1.0`) and subsequent real
    // Rust OSTree refs (`r_idx = 0..3` => `item_no = 3..6`) progress smoothly without overshooting.
    expect(computeOfflinePackageRatio(2, 6, 100, 100)).toBeCloseTo(2 / 6, 5);
    expect(computeOfflinePackageRatio(3, 6, 50, 100)).toBeCloseTo(2.5 / 6, 5);
    expect(computeOfflinePackageRatio(3, 6, 100, 100)).toBeCloseTo(3 / 6, 5);
    expect(computeOfflinePackageRatio(4, 6, 100, 100)).toBeCloseTo(4 / 6, 5);
    expect(computeOfflinePackageRatio(6, 6, 100, 100)).toBe(1);

    const mixedEvents: PipelineEvent[] = [
      {
        phase: "downloading_offline_packages",
        label: "direct:chrome.deb",
        item_index: 1,
        item_total: 6,
        downloaded_bytes: 100,
        total_bytes: 100,
      },
      {
        phase: "downloading_offline_packages",
        label: "direct:vscode.deb",
        item_index: 2,
        item_total: 6,
        downloaded_bytes: 100,
        total_bytes: 100,
      },
      {
        phase: "downloading_offline_packages",
        label: "Flathub summary (x86_64)",
        item_index: 3,
        item_total: 6,
        downloaded_bytes: 100,
        total_bytes: 100,
      },
      {
        phase: "downloading_offline_packages",
        label: "app/org.mozilla.firefox/x86_64/stable",
        item_index: 3,
        item_total: 6,
        downloaded_bytes: 100,
        total_bytes: 100,
      },
      {
        phase: "downloading_offline_packages",
        label: "runtime/org.freedesktop.Platform/x86_64/24.08",
        item_index: 4,
        item_total: 6,
        downloaded_bytes: 100,
        total_bytes: 100,
      },
      {
        phase: "downloading_offline_packages",
        label: "runtime/org.freedesktop.Platform.GL.default/x86_64/24.08",
        item_index: 6,
        item_total: 6,
        downloaded_bytes: 100,
        total_bytes: 100,
      },
    ];
    const summaryStep = summarizePipelineProgress(
      mixedEvents.slice(0, 3),
      enDict,
      0,
    )!;
    const firstRef = summarizePipelineProgress(
      mixedEvents.slice(0, 4),
      enDict,
      summaryStep.pct,
    )!;
    const secondRef = summarizePipelineProgress(
      mixedEvents.slice(0, 5),
      enDict,
      firstRef.pct,
    )!;
    const finalRef = summarizePipelineProgress(
      mixedEvents,
      enDict,
      secondRef.pct,
    )!;
    expect(summaryStep.label).toContain("(3/6)");
    expect(summaryStep.pct).toBeLessThan(75);
    expect(firstRef.pct).toBeGreaterThanOrEqual(summaryStep.pct);
    expect(secondRef.pct).toBeGreaterThan(summaryStep.pct);
    expect(finalRef.pct).toBe(75);

    const verifyHalf: PipelineEvent = {
      phase: "verifying_checksum",
      path: "bazzite.raw.zst.part00",
      bytes_done: 2_000_000_000,
      bytes_total: 4_000_000_000,
    };
    const verifyEventSummary = summarizeEvent(verifyHalf, enDict);
    expect(verifyEventSummary.stageIdx).toBe(2);
    expect(verifyEventSummary.pct).toBeGreaterThanOrEqual(61);
    expect(verifyEventSummary.pct).toBeLessThanOrEqual(63);
    const verifySummary = summarizePipelineProgress([verifyHalf], enDict, 0)!;
    expect(verifySummary.pct).toBeGreaterThanOrEqual(61);
    expect(verifySummary.pct).toBeLessThanOrEqual(63);
    expect(verifySummary.telemetry).toContain("50%");

    const writeStart: PipelineEvent = {
      phase: "writing_files",
      current_file: "Streaming Linux To Go image...",
      bytes_done: 200_000_000,
      bytes_total: 4_000_000_000,
    };
    expect(computeRawEventProgress(writeStart)).toBeGreaterThan(
      computeRawEventProgress(verifyHalf),
    );
    expect(computeRawEventProgress(writeStart)).toBeLessThan(85);
  });

  it("keeps Web Recipe Studio bridge strictly zero-secret and hardware-free", async () => {
    const host = await webBridge.getHostDefaults();
    expect(host.supports_usb_flashing).toBe(false);
    expect(host.supports_wifi_import).toBe(false);
    expect(await webBridge.listUsbDisks(true)).toEqual([]);
    expect(await webBridge.getHostPreflight()).toBeNull();
    await expect(webBridge.hashPassword("secret")).rejects.toThrow(/Desktop App/i);
  });

  it("recommends optimal Linux edition, IME, and starter apps by purpose + GPU + Secure Boot", () => {
    const basePreflight = {
      firmware: "uefi" as const,
      secure_boot: false,
      gpus: [{ name: "AMD Radeon RX 7800 XT", vendor: "amd" as const, pnp_id: null }],
      intel_rst_vmd_active: false,
      fast_startup_enabled: false,
      bitlocker_active: false,
      wifi_adapters: [],
      advisories: [],
    };
    const nvidiaPreflight = {
      ...basePreflight,
      secure_boot: true,
      gpus: [{ name: "NVIDIA GeForce RTX 4070", vendor: "nvidia" as const, pnp_id: null }],
    };

    // Everyday + CN -> Ubuntu + cn_daily without overwriting IME / CJK font settings
    const everydayCn = recommendConfigForPurpose("everyday", {
      region: "cn",
      locale: "zh_CN.UTF-8",
      hostPreflight: basePreflight,
      catalog: BUNDLED_CATALOG,
    });
    expect(everydayCn.distroId).toBe("ubuntu-26.04-lts-desktop");
    expect(everydayCn.experiencePatch.ime_preset).toBeUndefined();
    expect(everydayCn.experiencePatch.cjk_font_tuning).toBeUndefined();
    expect(everydayCn.experiencePatch.windows_like_desktop).toBe(true);
    expect(everydayCn.presetIds).toEqual(["everyday", "cn_daily"]);

    // Chinese locale with JP download mirrors STILL recommends cn_daily without forcing Mozc
    const zhInJp = recommendConfigForPurpose("everyday", {
      region: "jp",
      locale: "zh_CN.UTF-8",
      hostPreflight: null,
      catalog: BUNDLED_CATALOG,
    });
    expect(zhInJp.experiencePatch.ime_preset).toBeUndefined();
    expect(zhInJp.presetIds).toEqual(["everyday", "cn_daily"]);

    const everydayGlobal = recommendConfigForPurpose("everyday", {
      region: "global",
      locale: "en_US.UTF-8",
      hostPreflight: null,
      catalog: BUNDLED_CATALOG,
    });
    expect(everydayGlobal.experiencePatch.ime_preset).toBeUndefined();
    expect(everydayGlobal.presetIds).toEqual(["everyday"]);

    // Gaming + AMD/Intel -> bazzite-kde; Gaming + NVIDIA -> bazzite-nvidia
    const gamingAmd = recommendConfigForPurpose("gaming", {
      region: "global",
      hostPreflight: basePreflight,
      catalog: BUNDLED_CATALOG,
    });
    expect(gamingAmd.distroId).toBe("bazzite-kde");
    expect(gamingAmd.reasonKey).toBe("gamingAmdIntel");
    expect(gamingAmd.experiencePatch.gaming_ready).toBe(true);
    expect(gamingAmd.presetIds).toEqual(["everyday", "gaming"]);

    const gamingNvidia = recommendConfigForPurpose("gaming", {
      region: "cn",
      hostPreflight: nvidiaPreflight,
      catalog: BUNDLED_CATALOG,
    });
    expect(gamingNvidia.distroId).toBe("bazzite-nvidia");
    expect(gamingNvidia.reasonKey).toBe("gamingNvidia");
    expect(gamingNvidia.presetIds).toEqual(["everyday", "gaming", "cn_daily"]);

    // Dev + AMD -> fedora-kde-45 + vscode; Dev + NVIDIA + Secure Boot -> ubuntu-26.04-lts-desktop
    const devAmd = recommendConfigForPurpose("dev", {
      region: "global",
      hostPreflight: basePreflight,
      catalog: BUNDLED_CATALOG,
    });
    expect(devAmd.distroId).toBe("fedora-kde-45");
    expect(devAmd.reasonKey).toBe("devDefault");
    expect(devAmd.experiencePatch.dev_toolchain).toBe(true);
    expect(devAmd.extraCuratedIds).toEqual(["vscode"]);

    const devNvidiaSb = recommendConfigForPurpose("dev", {
      region: "global",
      hostPreflight: nvidiaPreflight,
      catalog: BUNDLED_CATALOG,
    });
    expect(devNvidiaSb.distroId).toBe("ubuntu-26.04-lts-desktop");
    expect(devNvidiaSb.reasonKey).toBe("devNvidiaSecureBoot");

    // Custom preserves current distro without clobbering experience/apps
    const custom = recommendConfigForPurpose("custom", {
      region: "global",
      hostPreflight: null,
      catalog: BUNDLED_CATALOG,
      currentDistroId: "fedora-kde-45",
    });
    expect(custom.distroId).toBe("fedora-kde-45");
    expect(custom.experiencePatch).toEqual({});

    // Reverse inference for Expert -> Guided sync
    expect(
      inferPurposeFromIntent("bazzite-nvidia", {
        gaming_ready: true,
        dev_toolchain: false,
      }),
    ).toBe("gaming");
    expect(
      inferPurposeFromIntent("fedora-kde-45", {
        gaming_ready: false,
        dev_toolchain: true,
      }),
    ).toBe("dev");
    expect(
      inferPurposeFromIntent("ubuntu-26.04-lts-desktop", {
        gaming_ready: false,
        dev_toolchain: false,
      }),
    ).toBe("everyday");
  });

  it("resolves system/light/dark theme and preserves backward compatibility for theme & uiMode prefs", () => {
    expect(resolveTheme("light", true)).toBe("light");
    expect(resolveTheme("dark", false)).toBe("dark");
    expect(resolveTheme("system", false)).toBe("light");
    expect(resolveTheme("system", true)).toBe("dark");

    const serialized = serializeWorkbenchPreferences({
      uiLang: "zh-CN",
      theme: "dark",
      uiMode: "guided",
      distroId: "ubuntu-26.04-lts-desktop",
    });
    const parsed = parseWorkbenchPreferences(serialized);
    expect(parsed?.theme).toBe("dark");
    expect(parsed?.uiMode).toBe("guided");

    // Clean v1 -> v2 migration keeps ONLY uiLang/theme/uiMode and discards legacy region-coupled fields
    const legacyV1 = JSON.stringify({
      schema_version: 1,
      uiLang: "zh-CN",
      theme: "dark",
      uiMode: "guided",
      distroId: "fedora-kde-45",
      localization: {
        locale: "ja_JP.UTF-8",
        timezone: "Asia/Tokyo",
        keyboard_layout: "jp",
        keyboard_variant: null,
        region_profile: "jp",
      },
      experience: {
        ime_preset: "mozc",
        cjk_font_tuning: true,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        windows_like_desktop: true,
      },
    });
    expect(parseWorkbenchPreferences(legacyV1)).toBeNull();
    const migrated = parseLegacyV1UiPreferences(legacyV1);
    expect(migrated).toEqual({
      schema_version: 2,
      uiLang: "zh-CN",
      theme: "dark",
      uiMode: "guided",
    });

    // Storage round-trip: loadSavedPreferences reads v1 non-destructively, savePreferences cleans v1
    clearSavedPreferences();
    window.localStorage.setItem(LEGACY_V1_PREFS_STORAGE_KEY, legacyV1);
    const firstRead = loadSavedPreferences();
    const secondRead = loadSavedPreferences();
    expect(firstRead).toEqual(migrated);
    expect(secondRead).toEqual(migrated);
    expect(window.localStorage.getItem(LEGACY_V1_PREFS_STORAGE_KEY)).not.toBeNull();
    savePreferences({ uiLang: "zh-CN", theme: "dark", uiMode: "guided" });
    expect(window.localStorage.getItem(LEGACY_V1_PREFS_STORAGE_KEY)).toBeNull();
    expect(window.localStorage.getItem(PREFS_STORAGE_KEY)).not.toBeNull();
    clearSavedPreferences();

    // Tampered theme/uiMode values are safely dropped
    const tampered = JSON.stringify({
      schema_version: 2,
      theme: "neon-hacker",
      uiMode: "root",
    });
    const parsedTampered = parseWorkbenchPreferences(tampered);
    expect(parsedTampered?.theme).toBeUndefined();
    expect(parsedTampered?.uiMode).toBeUndefined();
  });

  it("detects standalone #r= / ?r= recipe params strictly without false positives on ?user= / ?filter= / #other=", () => {
    expect(hasRecipeParamInLocation("#r=abc123", "")).toBe(true);
    expect(hasRecipeParamInLocation("#foo=1&r=abc123", "")).toBe(true);
    expect(hasRecipeParamInLocation("", "?r=abc123")).toBe(true);
    expect(hasRecipeParamInLocation("", "?utm=1&r=abc123")).toBe(true);

    // Must NEVER false-positive on params ending in `r` or empty `r=`!
    expect(hasRecipeParamInLocation("", "?user=alice")).toBe(false);
    expect(hasRecipeParamInLocation("", "?filter=gaming&order=asc")).toBe(false);
    expect(hasRecipeParamInLocation("#other=1", "")).toBe(false);
    expect(hasRecipeParamInLocation("#r=", "")).toBe(false);
    expect(hasRecipeParamInLocation("", "?r=")).toBe(false);
  });

  it("blocks undersized 8 GB USB drives for 8.08 GB Bazzite usb_uefi and differentiates host vs USB space errors", () => {
    const tiny8GbUsb: PhysicalDisk = {
      disk_number: 1,
      disk_id: "\\\\.\\PhysicalDrive1",
      model: "Generic 8GB Stick",
      serial: "8GB1",
      size_bytes: 8_000_000_000,
      bus: "usb",
      removable: true,
      is_system_disk: false,
      is_ssd_like: false,
    };
    const ok16GbUsb: PhysicalDisk = {
      ...tiny8GbUsb,
      disk_id: "\\\\.\\PhysicalDrive2",
      model: "Generic 16GB Stick",
      size_bytes: 16_000_000_000,
    };
    const baseInput = {
      displayName: "Alex",
      username: "alex",
      plainPassword: "password123",
      confirmPassword: "password123",
      hostname: "alex-pc",
      timezone: "UTC",
      keyboardVariant: null,
      wifi: null,
      proxy: { mode: "none" as const, http_url: null, https_url: null, no_proxy: "", apply_to_target: false },
      output: {
        mode: "usb_uefi" as const,
        iso_source: { kind: "download" as const, local_path: null },
        target_disk_id: tiny8GbUsb.disk_id,
        bundle_offline_packages: false,
      },
      outputPath: "",
      usbDisks: [tiny8GbUsb, ok16GbUsb],
      isoInspection: null,
      expectedIsoBytes: 8_080_000_000,
      skipLocalChecksum: false,
    };
    const msgs = {
      displayName: "name",
      usernameFormat: "u",
      usernameReserved: () => "r",
      passwordShort: "p",
      passwordMismatch: "pm",
      hostname: "h",
      timezone: "tz",
      keyboardVariant: "kv",
      wifiSsid: "ws",
      wifiPsk: "wp",
      proxyEmpty: "pe",
      proxyInvalidUrl: () => "pi",
      noProxyInvalid: "np",
      passwordPending: "pp",
      usbTargetMissing: "utm",
      usbDiskTooSmall: "USB too small for ISO",
      outputPathMissing: "opm",
      localIsoMissing: "lim",
      localIsoLayoutInvalid: "lil",
      localIsoChecksumMismatch: "lic",
    };

    const blocked = evaluateWorkbenchReadiness(baseInput, msgs);
    expect(blocked.canBuild).toBe(false);
    expect(blocked.issues.some((i) => i.message === "USB too small for ISO")).toBe(true);

    const allowed = evaluateWorkbenchReadiness(
      {
        ...baseInput,
        output: { ...baseInput.output, target_disk_id: ok16GbUsb.disk_id },
      },
      msgs,
    );
    expect(allowed.canBuild).toBe(true);

    const hostFull = translateBackendError(
      "failed writing download cache: No space left on device (os error 28)",
      "en",
    );
    expect(hostFull.headline).toContain("this computer");
    const usbSmall = translateBackendError(
      "Target USB drive is too small for image",
      "en",
    );
    expect(usbSmall.headline).toContain("USB");

    const guidedNet = translateBackendError("connection timed out", "zh-CN", "guided");
    expect(guidedNet.suggestion).not.toContain("账号与网络");
    expect(guidedNet.suggestion).toContain("环境与下载");
    const expertNet = translateBackendError("connection timed out", "zh-CN", "expert");
    expect(expertNet.suggestion).toContain("账号与网络");

    const gamerTpl = FEATURED_RECIPE_TEMPLATES.find((r) => r.id === "steam_gamer");
    expect(
      gamerTpl?.build({
        region: "global",
        locale: "en_US.UTF-8",
        imePreset: "none",
        cjkFontTuning: false,
        uiLang: "en",
      }).distro_id,
    ).toBe("bazzite-kde");
  });

  it("decouples switchRegion from locale/IME/keyboard/software and translates OstreeResolution in all 4 languages", () => {
    const cnHost = {
      os_locale: "zh-CN",
      posix_locale: "zh_CN.UTF-8",
      timezone: "Asia/Shanghai",
      keyboard_layout: "us",
      keyboard_variant: null,
      region_profile: "cn" as const,
      host_os: "windows",
      supports_usb_flashing: true,
      supports_wifi_import: true,
    };
    useEnvStore.setState({ catalog: BUNDLED_CATALOG, hostInfo: cnHost });
    const mat = materializeSoftwareSelection(
      { preset_ids: ["everyday", "cn_daily"], curated_ids: [], flatpak_ids: [] },
      false,
      "cn",
      BUNDLED_CATALOG,
    );
    useIntentStore.setState({
      localization: {
        locale: "zh_CN.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "cn",
      },
      experience: {
        ime_preset: "pinyin",
        cjk_font_tuning: true,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        windows_like_desktop: true,
      },
      software: mat.software,
      softwareAttribution: mat.attribution,
      useMirrors: false,
    });

    // Switching mirror region to JP MUST NOT alter locale, IME, keyboard, or WeChat/QQ selection!
    useIntentStore.getState().switchRegion("jp");
    const afterSwitch = useIntentStore.getState();
    expect(afterSwitch.localization.region_profile).toBe("jp");
    expect(afterSwitch.localization.locale).toBe("zh_CN.UTF-8");
    expect(afterSwitch.localization.keyboard_layout).toBe("us");
    expect(afterSwitch.experience.ime_preset).toBe("pinyin");
    expect(afterSwitch.experience.cjk_font_tuning).toBe(true);
    expect(afterSwitch.software.curated_ids).toContain("wechat");
    expect(afterSwitch.software.flatpak_ids).toContain("com.qq.QQ");

    // Restoring host defaults resets the 6 env fields while preserving selected software
    useIntentStore.getState().resetEnvironmentToHostDefaults();
    const afterRestore = useIntentStore.getState();
    expect(afterRestore.localization.region_profile).toBe("cn");
    expect(afterRestore.localization.locale).toBe("zh_CN.UTF-8");
    expect(afterRestore.experience.ime_preset).toBe("pinyin");
    expect(afterRestore.software.curated_ids).toContain("wechat");

    // Real Rust `DownloadError::OstreeResolution` strings (all variants, including missing delta
    // and missing arch in summary.idx) translate cleanly in all 4 languages (never USB fallback)
    const realRustOstreeErrors = [
      "Flatpak OSTree metadata resolution failed: Flatpak `org.fcitx.Fcitx5.Addon.ChineseAddons` (x86_64) not found in Flathub summary",
      "Flatpak OSTree metadata resolution failed: Flathub delta index `delta-indexes/aa/bb.index` has no from-scratch delta for `app/org.fcitx.Fcitx5/x86_64/stable`",
      "Flatpak OSTree metadata resolution failed: arch `aarch64` missing from https://dl.flathub.org/repo/summary.idx",
    ];
    for (const rawOstree of realRustOstreeErrors) {
      for (const lang of ["en", "zh-CN", "ja-JP", "ko-KR"] as UiLang[]) {
        const msg = translateBackendError(rawOstree, lang);
        expect(msg.headline, `lang=${lang}, raw=${rawOstree}`).toMatch(/Flatpak|Flathub/i);
        expect(msg.headline, `lang=${lang}, raw=${rawOstree}`).not.toMatch(
          /creating boot media|制作过程中遇到错误|メディア作成中にエラー|미디어 생성 중 오류/i,
        );
      }
    }

    // Host default CJK locale preserves CJK font tuning even when `imeTouched: true` with `ime_preset: "none"`
    const cjkPatch = computeHostDefaultsPatch(cnHost, {
      regionTouched: false,
      localeTouched: false,
      imeTouched: true,
      timezoneTouched: false,
      keyboardTouched: false,
      localization: {
        locale: "en_US.UTF-8",
        timezone: "UTC",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "global",
      },
      experience: { ime_preset: "none", cjk_font_tuning: false },
    });
    expect(cjkPatch?.localization.locale).toBe("zh_CN.UTF-8");
    expect(cjkPatch?.ime_preset).toBe("none");
    expect(cjkPatch?.cjk_font_tuning).toBe(true);
  });

  it("narrows captive-portal HTML detection without misdiagnosing unrelated errors containing html", () => {
    for (const genuine of [
      "unexpected HTML response (Content-Type: Some(\"text/html\"))",
      "response intercepted by an HTML captive portal or soft 404",
      "https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb: invalid header or HTML response",
      "mirror returned <!doctype html><html><body>Login</body></html>",
      "proxy returned html login page",
      "HTTP 200 Content-Type: text/html; charset=utf-8",
      "HTTP 200 Content-Type: application/xhtml+xml",
    ]) {
      const msg = translateBackendError(genuine, "en");
      expect(msg.headline, `expected captive portal for: ${genuine}`).toContain(
        "Wi-Fi login portal",
      );
    }

    const receiptIo = translateBackendError(
      "failed to write /usr/share/goforlinux/setup-receipt.html: I/O error",
      "en",
    );
    expect(receiptIo.headline).not.toContain("Wi-Fi login portal");

    const receiptDiskFull = translateBackendError(
      "failed writing setup-receipt.html: No space left on device (os error 28)",
      "en",
    );
    expect(receiptDiskFull.headline).not.toContain("Wi-Fi login portal");
    expect(receiptDiskFull.headline).toContain("this computer");

    const htmlFilename = translateBackendError(
      "local ISO path /tmp/html-export/ubuntu.iso does not exist",
      "zh-CN",
    );
    expect(htmlFilename.headline).not.toContain("认证页面");
  });

  it("strictly allowlists official GitHub release URLs and blocks encoded traversal", () => {
    expect(
      isValidOfficialReleaseUrl(
        "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0-rc.1",
      ),
    ).toBe(true);
    expect(
      isValidOfficialReleaseUrl(
        "https://github.com/BeingNoAbility/GoForLinux/releases/latest",
      ),
    ).toBe(true);

    for (const bad of [
      "",
      "https://github.com/BeingNoAbility/GoForLinux/releases/",
      "https://evil.example/BeingNoAbility/GoForLinux/releases/tag/v1.0.0",
      "http://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0",
      "https://github.com/BeingNoAbility/GoForLinux/releases/../../Attacker/Evil",
      "https://github.com/BeingNoAbility/GoForLinux/releases/%2e%2e/%2e%2e/Attacker/Evil",
      "https://github.com/BeingNoAbility/GoForLinux/releases/%2E%2E/evil",
      "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0?next=https://evil.example",
      "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0#frag",
      "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0&calc",
    ]) {
      expect(isValidOfficialReleaseUrl(bad), `expected reject for: ${bad}`).toBe(
        false,
      );
    }
  });

  it("isolates host-only proxies from target OS, preserves apply_to_target mid-typing, and sanitizes legacy/tampered storage", () => {
    useIntentStore.setState({
      proxy: {
        mode: "manual",
        http_url: "http://192.168.1.2:7890",
        https_url: null,
        no_proxy: "localhost,127.0.0.1,::1",
        apply_to_target: true,
      },
    });
    // Mid-typing incomplete URL ("http://") MUST NOT clear user's apply_to_target toggle
    useIntentStore.getState().setProxy({ http_url: "http://" });
    expect(useIntentStore.getState().proxy.apply_to_target).toBe(true);

    // Restoring routable LAN URL keeps apply_to_target=true and assembleIntentWithHash emits true
    useIntentStore.getState().setProxy({ http_url: "http://192.168.1.2:7890" });
    const intentOn = useIntentStore
      .getState()
      .assembleIntentWithHash("$6$salt$hash");
    expect(intentOn.network.proxy.apply_to_target).toBe(true);

    // Entering a loopback URL in https_url auto-resets apply_to_target to false
    useIntentStore
      .getState()
      .setProxy({ https_url: "http://127.0.0.1:7890" });
    expect(useIntentStore.getState().proxy.apply_to_target).toBe(false);
    const intentOff = useIntentStore
      .getState()
      .assembleIntentWithHash("$6$salt$hash");
    expect(intentOff.network.proxy.apply_to_target).toBe(false);

    // Switching mode to "none" clears apply_to_target even when previously true
    useIntentStore.setState({
      proxy: {
        mode: "manual",
        http_url: "http://192.168.1.2:7890",
        https_url: null,
        no_proxy: "localhost",
        apply_to_target: true,
      },
    });
    useIntentStore.getState().setProxy({ mode: "none" });
    expect(useIntentStore.getState().proxy.apply_to_target).toBe(false);

    // Legacy localStorage entry missing `apply_to_target` normalizes safely to false
    const legacyParsed = parseWorkbenchPreferences(
      JSON.stringify({
        schema_version: 2,
        proxy: {
          mode: "manual",
          http_url: "http://192.168.1.2:7890",
          https_url: null,
          no_proxy: "localhost",
        },
      }),
    );
    expect(legacyParsed?.proxy?.apply_to_target).toBe(false);

    // Tampered localStorage entry with apply_to_target=true + loopback or non-string URL is forced safe
    const tamperedLoopback = parseWorkbenchPreferences(
      JSON.stringify({
        schema_version: 2,
        proxy: {
          mode: "manual",
          http_url: "http://127.0.0.1:7890",
          https_url: null,
          no_proxy: "localhost",
          apply_to_target: true,
        },
      }),
    );
    expect(tamperedLoopback?.proxy?.apply_to_target).toBe(false);
    expect(tamperedLoopback?.proxy?.http_url).toBe("http://127.0.0.1:7890");

    const tamperedTypes = parseWorkbenchPreferences(
      JSON.stringify({
        schema_version: 2,
        proxy: {
          mode: "manual",
          http_url: 12345,
          https_url: { bad: true },
          no_proxy: "localhost",
          apply_to_target: true,
        },
      }),
    );
    expect(tamperedTypes?.proxy?.mode).toBe("none");
    expect(tamperedTypes?.proxy?.apply_to_target).toBe(false);

    // Valid routable LAN proxy with apply_to_target=true round-trips cleanly
    const cleanLan = sanitizeProxyForStorage({
      mode: "manual",
      http_url: "http://192.168.1.2:7890",
      https_url: null,
      no_proxy: "localhost",
      apply_to_target: true,
    });
    expect(cleanLan.apply_to_target).toBe(true);

    // Tampered malformed/incomplete URLs with apply_to_target=true MUST normalize apply_to_target to false
    for (const badUrl of ["http://", "http://not-valid:", "ftp://10.0.0.2:21"]) {
      const sanitized = sanitizeProxyForStorage({
        mode: "manual",
        http_url: badUrl,
        https_url: null,
        no_proxy: "localhost",
        apply_to_target: true,
      });
      expect(sanitized.apply_to_target, `badUrl=${badUrl}`).toBe(false);
    }

    // formatSafeHost MUST never leak passwords containing `/`, `?`, `#`, or mid-typing `user:pass`
    expect(
      formatSafeHost("http://alice:SlashSecret/123@192.168.1.2:7890"),
    ).toBe("192.168.1.2");
    expect(
      formatSafeHost("http://alice:QuerySecret?x=1@192.168.1.2:7890"),
    ).toBe("192.168.1.2");
    expect(
      formatSafeHost("http://alice:MidTypingSecret"),
    ).not.toContain("MidTypingSecret");

    // validateStep2Fields MUST redact proxy credentials even on invalid proxy URLs
    const badCredErrs = validateStep2Fields(
      {
        displayName: "Alex",
        username: "alex",
        plainPassword: "password123",
        hostname: "linuxbox",
        timezone: "UTC",
        keyboardVariant: null,
        wifi: null,
        proxy: {
          mode: "manual",
          http_url: "http://alice:SuperSecretInvalid99@127.0.0.1:99999",
          https_url: null,
          no_proxy: "localhost",
          apply_to_target: false,
        },
      },
      READINESS_MSGS,
    );
    expect(badCredErrs["network.proxy"]).toBeDefined();
    expect(badCredErrs["network.proxy"]).not.toContain("SuperSecretInvalid99");
    expect(badCredErrs["network.proxy"]).toContain("***:***@127.0.0.1:99999");
  });

  it("preserves recipient CJK IME on recipe import, supports forward-compatible recipe fields, includes QR vmdTip, and sanitizes corrupted localStorage", () => {
    // 1. P1-24: forward-compatible additive fields accepted; forbidden secret/destructive keys rejected.
    const futureRecipe = validateRecipe(
      {
        schema_version: 1,
        distro_id: "ubuntu-26.04-lts-desktop",
        include_live_entry: true,
        region_profile: "global",
        future_v2_badge: "creator-pack",
        experience: {
          ime_preset: "none",
          cjk_font_tuning: false,
          auto_gpu_driver: true,
          multimedia_codecs: true,
          gaming_ready: true,
          windows_like_desktop: false,
          future_gpu_hint: "auto",
        },
        software: {
          preset_ids: [],
          curated_ids: ["firefox"],
          flatpak_ids: [],
          future_tags: ["gaming"],
        },
      },
      BUNDLED_CATALOG,
    );
    expect(futureRecipe.distro_id).toBe("ubuntu-26.04-lts-desktop");
    expect(() =>
      validateRecipe(
        {
          schema_version: 1,
          distro_id: "ubuntu-26.04-lts-desktop",
          safety_mode: "full_wipe_unattended",
        },
        BUNDLED_CATALOG,
      ),
    ).toThrow(/Disallowed field/i);

    // 2. P1-25: QR cheat-sheet includes vmdTip, adapts Ventoy menu, and respects non-Windows hosts.
    const qrWithVmd = buildOfflineCheatSheetText({
      distroId: "ubuntu-26.04-lts-desktop",
      distroName: "Ubuntu 26.04 LTS",
      username: "alex",
      hostname: "alex-pc",
      safetyMode: "interactive_storage",
      outputMode: "usb_uefi",
      showWindowsFormatPopupWarning: false,
      oemBrand: "ASUS",
      bootHotkey: "F8",
      biosSetupKey: "F2",
      vmdTip: "F2->F7->VMD Off",
      uiLang: "en",
    });
    expect(qrWithVmd).toContain("VMD: F2->F7->VMD Off");
    expect(qrWithVmd).not.toContain("Win Format");
    expect(new TextEncoder().encode(qrWithVmd).length).toBeLessThanOrEqual(
      QR_MAX_UTF8_BYTES,
    );

    const qrVentoy = buildOfflineCheatSheetText({
      distroId: "fedora-kde-45",
      distroName: "Fedora KDE 45",
      username: "alex",
      hostname: "alex-pc",
      safetyMode: "interactive_storage",
      outputMode: "ventoy_bundle",
      showWindowsFormatPopupWarning: true,
      uiLang: "en",
    });
    expect(qrVentoy).toContain("Ventoy -> ISO");
    expect(qrVentoy).not.toContain("Win Format");

    // 3. P2-05: corrupted array/partial localization & experience in localStorage safely sanitize.
    const corruptPrefs = parseWorkbenchPreferences(
      JSON.stringify({
        schema_version: 2,
        localization: ["broken"],
        experience: {
          ime_preset: "evil-ime",
          cjk_font_tuning: "yes",
          dotfiles_repo: "http://evil.example/repo",
        },
      }),
    );
    expect(corruptPrefs?.localization).toBeUndefined();
    expect(corruptPrefs?.experience?.ime_preset).toBe("none");
    expect(corruptPrefs?.experience?.cjk_font_tuning).toBe(false);
    expect(corruptPrefs?.experience?.dotfiles_repo).toBeUndefined();
  });

  it("keeps pipeline stage index strictly monotonic and activates final verification stage after writing (P2-03)", () => {
    const store = useBuildStore.getState();
    store.clearPipelineEvents();

    store.pushPipelineEvent({
      phase: "downloading_iso",
      mirror_url: "https://releases.ubuntu.com",
      downloaded_bytes: 500,
      total_bytes: 1000,
    });
    expect(useBuildStore.getState().maxStageIdx).toBe(1);

    store.pushPipelineEvent({ phase: "checksum_verified", sha256: "a".repeat(64) });
    expect(useBuildStore.getState().maxStageIdx).toBe(2);

    // Offline packages & payload generation after ISO verify MUST NOT regress stageIdx back to 0/1.
    store.pushPipelineEvent({
      phase: "downloading_offline_packages",
      label: "org.mozilla.firefox",
      item_index: 1,
      item_total: 2,
      downloaded_bytes: 10,
      total_bytes: 20,
    });
    expect(useBuildStore.getState().maxStageIdx).toBe(2);

    store.pushPipelineEvent({
      phase: "generating_payload",
      adapter_id: "ubuntu-subiquity-v1",
    });
    expect(useBuildStore.getState().maxStageIdx).toBe(2);

    store.pushPipelineEvent({ phase: "formatting_usb", disk_id: "PhysicalDrive2" });
    expect(useBuildStore.getState().maxStageIdx).toBe(3);

    store.pushPipelineEvent({
      phase: "writing_files",
      current_file: "casper/filesystem.squashfs",
      bytes_done: 1000,
      bytes_total: 1000,
    });
    expect(useBuildStore.getState().maxStageIdx).toBe(4);

    // Post-write read-back verification advances stageIdx to 5 (lighting Guided Step 4).
    store.pushPipelineEvent({
      phase: "verifying_checksum",
      path: "EFI/BOOT/BOOTX64.EFI",
      bytes_done: 50,
      bytes_total: 100,
    });
    expect(useBuildStore.getState().maxStageIdx).toBe(5);
    expect(useBuildStore.getState().maxProgressPct).toBeGreaterThanOrEqual(95);

    store.clearPipelineEvents();
  });
});
