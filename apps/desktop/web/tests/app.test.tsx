import { describe, expect, it } from "vitest";
import {
  L2G_MIN_DISK_BYTES,
  L2G_MIN_ROOT_BYTES,
  computeL2gPartitionPlan,
  needsSlowDriveAck,
} from "../src/components/LinuxToGoFlashPanel";
import { formatRecipeError } from "../src/i18n/advisories";
import { getReleaseDownloadProfile, resolveReleaseUrls } from "../src/lib/hostPlatform";
import { hasPreflightWarning, localizeAdvisory } from "../src/lib/preflight";
import { buildOfflineCheatSheetText, renderQrSvgPath } from "../src/lib/qr";
import {
  RecipeParseError,
  buildCliInitSnippet,
  encodeRecipeShareHash,
  importRecipeTextOrShare,
  validateRecipe,
} from "../src/lib/recipe";
import { resolveSoftwareForDistro } from "../src/lib/softwareModel";
import { computePipelineProgress } from "../src/store/appTypes";
import { BUNDLED_CATALOG, useAppStore } from "../src/store/appStore";

describe("GoForLinux v2 Clean Store, Security & QR Cheat-Sheet", () => {
  it("generates zero-secret offline QR cheat-sheet <= 220 UTF-8 bytes for Installer and Linux To Go", () => {
    const text = buildOfflineCheatSheetText({
      distroName: "Ubuntu 26.04 LTS",
      username: "alex",
      hostname: "alex-pc",
      safetyMode: "interactive_storage",
      oemBrand: "Lenovo",
      bootHotkey: "F12",
      biosSetupKey: "F2",
      vmdTip: "F2 -> Configuration -> Storage -> AHCI",
      uiLang: "zh-CN",
    });
    expect(new TextEncoder().encode(text).length).toBeLessThanOrEqual(220);
    expect(text).toContain("alex@alex-pc");
    expect(renderQrSvgPath(text, "M")).not.toBeNull();

    const l2gText = buildOfflineCheatSheetText({
      distroName: "Ubuntu 26.04 LTS",
      username: "alex",
      hostname: "alex-pc",
      safetyMode: "interactive_storage",
      isLinuxToGo: true,
      oemBrand: "Dell",
      bootHotkey: "F12",
      biosSetupKey: "F2",
      uiLang: "en",
    });
    expect(new TextEncoder().encode(l2gText).length).toBeLessThanOrEqual(220);
    expect(l2gText).toContain("Linux To Go");
    expect(l2gText).toContain("host disks untouched");
    expect(renderQrSvgPath(l2gText, "M")).not.toBeNull();
  });

  it("derives username & hostname cleanly from display name and toggles presets", () => {
    useAppStore.setState({
      displayName: "",
      username: "",
      usernameTouched: false,
      hostname: "",
      hostnameTouched: false,
    });
    useAppStore.getState().setDisplayName("Alex Chen");
    expect(useAppStore.getState().username).toBe("alexchen");
    expect(useAppStore.getState().hostname).toBe("alexchen-pc");

    useAppStore.getState().clearSelectedApps();
    useAppStore.getState().togglePreset("gaming");
    expect(useAppStore.getState().software.curated_ids).toContain("steam");
    expect(useAppStore.getState().experience.gaming_ready).toBe(true);
  });

  it("rejects recursively nested forbidden secret keys in shared recipes", () => {
    const poisoned = {
      schema_version: 1,
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: "global",
      experience: {
        ime_preset: "none",
        cjk_font_tuning: false,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        desktop_layout: "windows",
        zero_snap_experience: true,
        nested_leak: { psk: "Hunter2!" },
      },
      software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
    };
    expect(() => validateRecipe(poisoned, BUNDLED_CATALOG)).toThrow(/disallowed field `psk`/i);

    const poisonedGit = {
      schema_version: 1,
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: "global",
      experience: {
        ime_preset: "none",
        cjk_font_tuning: false,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        desktop_layout: "windows",
        zero_snap_experience: true,
      },
      git_email: "leak@example.com",
      software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
    };
    expect(() => validateRecipe(poisonedGit, BUNDLED_CATALOG)).toThrow(
      /disallowed field `git_email`/i,
    );
  });

  it("enforces strict pure #r= base64url whitelist in buildCliInitSnippet (zero shell injection)", () => {
    const hash = encodeRecipeShareHash({
      schema_version: 1,
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: "global",
      experience: useAppStore.getState().experience,
      software: { preset_ids: [], curated_ids: ["firefox"], flatpak_ids: [] },
    });
    const snippet = buildCliInitSnippet(
      `https://evil.example/%PATH%/$(whoami)${hash}`,
      "alex",
      "windows",
    );
    expect(snippet).toContain(`--recipe "${hash}"`);
    expect(snippet).not.toContain("evil.example");
    expect(snippet).not.toContain("%PATH%");
    expect(snippet).not.toContain("whoami");

    expect(() => buildCliInitSnippet("#r=abc;rm -rf /", "alex")).toThrow(/Invalid recipe share token/i);
    expect(() => buildCliInitSnippet("#r=abc$(id)", "alex")).toThrow(/Invalid recipe share token/i);
    expect(() => buildCliInitSnippet("#r=abc%TEMP%", "alex")).toThrow(/Invalid recipe share token/i);
    expect(() => buildCliInitSnippet("#r=abc!bang", "alex")).toThrow(/Invalid recipe share token/i);
  });

  it("decouples Look & Feel persona presets from Step 2 apps/capabilities and protects Step 2 IME via imeTouched", () => {
    useAppStore.setState({
      plainPassword: "SuperSecretPassword123!",
      wifi: {
        ssid: "HomeWiFi-6E",
        psk: "UltraSecretWifiPsk!",
        security: "wpa3_sae",
        hidden: false,
        inherited_from_windows: false,
      },
      gitName: "Alex Local",
      gitEmail: "alex@local.dev",
      imeTouched: false,
      localization: {
        locale: "en_US.UTF-8",
        timezone: "UTC",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "global",
      },
      software: {
        preset_ids: [],
        curated_ids: ["firefox", "chrome"],
        flatpak_ids: ["org.videolan.VLC"],
      },
      experience: {
        ...useAppStore.getState().experience,
        default_browser: "chrome",
        dev_toolchain: false,
        ime_preset: "none",
      },
    });

    // Persona preset changes Look & Feel ONLY — NEVER overwrites curated apps, flatpaks, browser, or dev_toolchain!
    useAppStore.getState().applyPersonaPreset("dark_dev");
    const st = useAppStore.getState();
    expect(st.experience.color_scheme).toBe("dark");
    expect(st.experience.accent_color).toBe("blue");
    expect(st.experience.user_shell).toBe("zsh");
    expect(st.experience.terminal_font).toBe("jetbrains_mono");
    expect(st.experience.terminal_palette).toBe("tokyo_night");
    expect(st.experience.caps_lock_remap).toBe("ctrl");
    expect(st.experience.default_browser).toBe("chrome");
    expect(st.experience.dev_toolchain).toBe(false);
    expect(st.software.curated_ids).toEqual(["firefox", "chrome"]);
    expect(st.software.flatpak_ids).toEqual(["org.videolan.VLC"]);

    // Explicit IME choice on Step 2 sets imeTouched so changing Step 3 locale never overwrites IME!
    useAppStore.getState().setExperience({ ime_preset: "rime" });
    expect(useAppStore.getState().imeTouched).toBe(true);
    useAppStore.getState().setLocalization({ locale: "ja_JP.UTF-8" });
    expect(useAppStore.getState().experience.ime_preset).toBe("rime");

    // When imeTouched is false, changing locale updates default IME cleanly.
    useAppStore.setState({ imeTouched: false });
    useAppStore.getState().setLocalization({ locale: "ko_KR.UTF-8" });
    expect(useAppStore.getState().experience.ime_preset).toBe("hangul");

    // Ensure assembleIntent attaches local Git identity while buildPreviewIntent omits secrets
    const intent = useAppStore.getState().buildPreviewIntent();
    expect(intent.identity.git_name).toBe("Alex Local");
    expect(intent.identity.git_email).toBe("alex@local.dev");

    // Explicit default_browser still resets cleanly on browser uncheck & clearAll
    useAppStore.getState().setExperience({ default_browser: "chrome" });
    expect(useAppStore.getState().software.curated_ids).toContain("chrome");
    useAppStore.getState().toggleCuratedApp("chrome");
    expect(useAppStore.getState().experience.default_browser).toBe("auto");

    useAppStore.getState().setExperience({ default_browser: "edge" });
    useAppStore.getState().clearSelectedApps();
    expect(useAppStore.getState().experience.default_browser).toBe("auto");

    // Importing a default/light #r= recipe over Dark Developer resets all defaults cleanly
    useAppStore.getState().applyPersonaPreset("dark_dev");
    useAppStore.getState().setExperience({ dev_toolchain: true });
    useAppStore.setState({
      localization: {
        locale: "en_US.UTF-8",
        timezone: "UTC",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "global",
      },
    });
    const lightRecipe = validateRecipe(
      {
        schema_version: 1,
        distro_id: "ubuntu-26.04-lts-desktop",
        include_live_entry: true,
        region_profile: "global",
        experience: {
          ime_preset: "none",
          cjk_font_tuning: false,
          auto_gpu_driver: true,
          multimedia_codecs: true,
          gaming_ready: false,
          desktop_layout: "ubuntu",
          zero_snap_experience: true,
        },
        software: { preset_ids: [], curated_ids: ["firefox"], flatpak_ids: [] },
      },
      BUNDLED_CATALOG,
    );
    useAppStore.getState().applyRecipe(lightRecipe);
    const afterLight = useAppStore.getState().experience;
    expect(afterLight.color_scheme).toBe("light");
    expect(afterLight.accent_color).toBe("orange");
    expect(afterLight.user_shell).toBe("bash");
    expect(afterLight.terminal_palette).toBe("ubuntu");
    expect(afterLight.caps_lock_remap).toBe("none");
    expect(afterLight.dev_toolchain).toBeFalsy();
    expect(afterLight.container_runtime ?? "none").toBe("none");
  });

  it("preserves CJK IME, clamps safetyMode to interactive_storage, and resets stale mirrors on applyRecipe", () => {
    useAppStore.setState({
      safetyMode: "full_wipe_unattended",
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
        desktop_layout: "windows",
        zero_snap_experience: true,
        dev_toolchain: false,
        container_runtime: "none",
      },
      mirrors: { iso: ["https://stale.example/iso"], pkg: [], flathub: [], use_mirrors: true },
    });
    useAppStore.getState().applyRecipe({
      schema_version: 1,
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: "global",
      experience: {
        ime_preset: "none",
        cjk_font_tuning: false,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: true,
        desktop_layout: "macos",
        color_scheme: "dark",
        accent_color: "teal",
        zero_snap_experience: true,
      },
      software: { preset_ids: [], curated_ids: ["firefox"], flatpak_ids: [] },
    });
    const st = useAppStore.getState();
    expect(st.safetyMode).toBe("interactive_storage");
    expect(st.experience.ime_preset).toBe("pinyin");
    expect(st.experience.cjk_font_tuning).toBe(true);
    expect(st.experience.gaming_ready).toBe(true);
    expect(st.experience.desktop_layout).toBe("macos");
    expect(st.experience.color_scheme).toBe("dark");
    expect(st.experience.accent_color).toBe("teal");
    expect(st.mirrors.iso).toEqual([]);
  });

  it("anchors target_disk_serial only for single-disk this_pc full wipe, tracks lastPrimaryMode, and resets local ISO when leaving raw_iso", () => {
    useAppStore.setState({
      safetyMode: "full_wipe_unattended",
      targetPcScope: "this_pc",
      hostPreflight: {
        firmware: "uefi",
        secure_boot: true,
        gpus: [],
        intel_rst_vmd_active: false,
        fast_startup_enabled: false,
        bitlocker_active: false,
        wifi_adapters: [],
        advisories: [],
        internal_disks: [
          {
            disk_number: 0,
            model: "NVMe SSD",
            serial: "SN-SINGLE-001",
            size_bytes: 512 * 1024 ** 3,
            unallocated_bytes: 200 * 1024 ** 3,
            has_esp: true,
          },
        ],
      },
    });
    expect(useAppStore.getState().buildPreviewIntent().target.target_disk_serial).toBe(
      "SN-SINGLE-001",
    );
    useAppStore.getState().setTargetPcScope("other_pc");
    expect(useAppStore.getState().buildPreviewIntent().target.target_disk_serial).toBeUndefined();

    useAppStore.setState({
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
        bundle_offline_packages: false,
      },
    });
    useAppStore.getState().setOutputMode("linux_to_go");
    useAppStore.getState().setOutputMode("virtual_usb_image");
    expect(useAppStore.getState().lastPrimaryMode).toBe("linux_to_go");

    useAppStore.getState().setOutputMode("raw_iso_pass_through");
    expect(useAppStore.getState().output.iso_source.kind).toBe("local");
    useAppStore.getState().setOutputMode("usb_uefi");
    expect(useAppStore.getState().output.iso_source.kind).toBe("download");
  });

  it("keeps pipeline progress monotonic across post-flash read-back verification", () => {
    let pct = 0;
    pct = computePipelineProgress({ phase: "writing_files", bytes_done: 900, bytes_total: 1000 }, pct);
    expect(pct).toBeGreaterThanOrEqual(90);
    const afterVerify = computePipelineProgress(
      { phase: "verifying_checksum", bytes_done: 500, bytes_total: 1000 },
      pct,
    );
    expect(afterVerify).toBeGreaterThanOrEqual(pct);
    expect(afterVerify).toBeLessThanOrEqual(99);
  });

  it("handles Linux To Go mode safety clamp, GPT-4 live partition math, fixed USB discovery, and recipe security", () => {
    useAppStore.setState({
      safetyMode: "full_wipe_unattended",
      autoLogin: true,
      allowFixedUsb: false,
      targetPcScope: "this_pc",
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
        bundle_offline_packages: false,
        togo_shared_exfat_gib: 8,
      },
    });
    useAppStore.getState().setOutputMode("linux_to_go");
    const st = useAppStore.getState();
    expect(st.output.mode).toBe("linux_to_go");
    expect(st.allowFixedUsb).toBe(true);
    const intent = st.buildPreviewIntent();
    expect(intent.target.safety_mode).toBe("interactive_storage");
    expect(intent.target.target_disk_serial).toBeUndefined();
    expect(intent.output.togo_shared_exfat_gib).toBe(8);

    // Live GPT-4 partition math mirrors Rust l2g.rs: clamps 64 GiB share on a 64 GiB drive to preserve >= 40 GiB P4!
    const plan64 = computeL2gPartitionPlan(64 * 1024 ** 3, 64, 6 * 1024 ** 3);
    expect(plan64).not.toBeNull();
    expect(plan64!.clamped).toBe(true);
    expect(plan64!.p4Bytes).toBeGreaterThanOrEqual(L2G_MIN_ROOT_BYTES);

    const plan128 = computeL2gPartitionPlan(128 * 1024 ** 3, 64, 6 * 1024 ** 3);
    expect(plan128).not.toBeNull();
    expect(plan128!.clamped).toBe(false);
    expect(plan128!.p3Bytes).toBe(64 * 1024 ** 3);
    expect(plan128!.p4Bytes).toBeGreaterThanOrEqual(L2G_MIN_ROOT_BYTES);

    // Offline vault expansion mirrors Rust l2g.rs:110 (`user_req.max(vault_floor + 512 MiB)`).
    const planVault = computeL2gPartitionPlan(128 * 1024 ** 3, 4, 6 * 1024 ** 3, 6 * 1024 ** 3);
    expect(planVault).not.toBeNull();
    expect(planVault!.expandedForVault).toBe(true);
    expect(planVault!.p3Bytes).toBeGreaterThanOrEqual(6.5 * 1024 ** 3);

    // Single source of truth `hasPreflightWarning`: L2G surfaces low_system_ram/wifi warnings
    // while ignoring BitLocker/Fast Startup/ESP dual-boot advisories.
    const dualBootOnlyReport = {
      firmware: "uefi" as const,
      secure_boot: true,
      gpus: [],
      intel_rst_vmd_active: false,
      fast_startup_enabled: true,
      bitlocker_active: true,
      wifi_adapters: [],
      esp_free_bytes: 20 * 1024 * 1024,
      cache_free_bytes: 50 * 1024 ** 3,
      advisories: [
        {
          code: "fast_startup_enabled" as const,
          severity: "warning" as const,
          title: "Fast Startup",
          detail: "Enabled",
          recommended_distro_id: null,
        },
      ],
    };
    expect(hasPreflightWarning(dualBootOnlyReport, "usb_uefi", "this_pc")).toBe(true);
    expect(hasPreflightWarning(dualBootOnlyReport, "usb_uefi", "other_pc")).toBe(false);
    expect(hasPreflightWarning(dualBootOnlyReport, "linux_to_go", "this_pc")).toBe(false);
    expect(
      hasPreflightWarning(
        {
          ...dualBootOnlyReport,
          advisories: [
            {
              code: "low_system_ram" as const,
              severity: "warning" as const,
              title: "Low RAM",
              detail: "< 4 GiB",
              recommended_distro_id: null,
            },
          ],
        },
        "linux_to_go",
        "this_pc",
      ),
    ).toBe(true);

    // Recipe round-trip preserves opt-in togo_nvidia_open and rejects forbidden L2G nonce/seed keys.
    const l2gRecipe = validateRecipe(
      {
        schema_version: 1,
        distro_id: "ubuntu-26.04-lts-desktop",
        include_live_entry: true,
        region_profile: "global",
        experience: {
          ime_preset: "none",
          cjk_font_tuning: false,
          auto_gpu_driver: true,
          multimedia_codecs: true,
          gaming_ready: false,
          desktop_layout: "windows",
          zero_snap_experience: true,
          togo_nvidia_open: true,
        },
        software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
      },
      BUNDLED_CATALOG,
    );
    expect(l2gRecipe.experience.togo_nvidia_open).toBe(true);
    expect(() =>
      validateRecipe({ ...l2gRecipe, togo_nonce: "leaked-nonce" }, BUNDLED_CATALOG),
    ).toThrow(/disallowed field `togo_nonce`/i);

    useAppStore.getState().setOutputMode("usb_uefi");
    expect(useAppStore.getState().allowFixedUsb).toBe(false);
    useAppStore.getState().applyRecipe(l2gRecipe);
    expect(useAppStore.getState().output.mode).toBe("linux_to_go");
    expect(useAppStore.getState().allowFixedUsb).toBe(true);
    useAppStore.setState({
      output: { ...useAppStore.getState().output, mode: "usb_uefi" },
      allowFixedUsb: true,
      allowFixedUsbBeforeL2g: null,
    });
    useAppStore.getState().setOutputMode("linux_to_go");
    useAppStore.getState().setOutputMode("raw_iso_pass_through");
    expect(useAppStore.getState().allowFixedUsb).toBe(true);

    const baseDisk = {
      disk_number: 2,
      disk_id: "\\\\.\\PhysicalDrive2",
      model: "USB Drive",
      serial: null,
      size_bytes: L2G_MIN_DISK_BYTES * 2,
      bus: "usb" as const,
      removable: true,
      is_system_disk: false,
    };
    expect(needsSlowDriveAck({ ...baseDisk, is_ssd_like: false })).toBe(true);
    expect(needsSlowDriveAck({ ...baseDisk, is_ssd_like: undefined })).toBe(true);
    expect(needsSlowDriveAck({ ...baseDisk, is_ssd_like: true })).toBe(false);
    expect(needsSlowDriveAck({ ...baseDisk, size_bytes: 32 * 1024 ** 3, is_ssd_like: false })).toBe(
      false,
    );
  });

  it("ratchets WEB-B01 release URLs, WEB-M01 region_profile restore, WEB-M03 zh-CN errors, WEB-m01/m02, and MINOR #3 advisories", () => {
    // WEB-B01: RC versions route to /releases/download/v<ver>, GA routes to /releases/latest/download
    const rcUrls = resolveReleaseUrls("1.0.0-rc.9");
    expect(rcUrls.downloadBase).toBe(
      "https://github.com/BeingNoAbility/GoForLinux/releases/download/v1.0.0-rc.9",
    );
    expect(rcUrls.pageUrl).toBe(
      "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0-rc.9",
    );
    expect(getReleaseDownloadProfile("windows", "1.0.0-rc.9").primaryUrl).toContain(
      "/releases/download/v1.0.0-rc.9/GoForLinux-setup-x64.exe",
    );
    const gaUrls = resolveReleaseUrls("1.0.0");
    expect(gaUrls.downloadBase).toBe(
      "https://github.com/BeingNoAbility/GoForLinux/releases/latest/download",
    );
    expect(gaUrls.pageUrl).toBe(
      "https://github.com/BeingNoAbility/GoForLinux/releases/latest",
    );

    // WEB-M01: explicit "cn" recipe restores region_profile="cn" onto a "global" default state
    useAppStore.setState({
      localization: {
        locale: "en_US.UTF-8",
        timezone: "UTC",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "global",
      },
    });
    useAppStore.getState().applyRecipe({
      schema_version: 1,
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: "cn",
      experience: useAppStore.getState().experience,
      software: { preset_ids: [], curated_ids: ["wechat"], flatpak_ids: [] },
    });
    expect(useAppStore.getState().localization.region_profile).toBe("cn");

    // WEB-M03: typed RecipeParseError localizes cleanly into zh-CN without English jargon
    try {
      importRecipeTextOrShare("not valid base64!!!", BUNDLED_CATALOG);
      expect.unreachable("should throw");
    } catch (e) {
      expect(e).toBeInstanceOf(RecipeParseError);
      const zh = formatRecipeError(e, "zh-CN");
      expect(zh).toContain("格式无效");
      expect(zh).not.toContain("base64url");
    }
    try {
      importRecipeTextOrShare('{"foo": 1}', BUNDLED_CATALOG);
      expect.unreachable("should throw");
    } catch (e) {
      expect(e).toBeInstanceOf(RecipeParseError);
      const zh = formatRecipeError(e, "zh-CN");
      expect(zh).toContain("版本");
      expect(zh).not.toContain("schema_version");
    }

    // WEB-m01: Linux To Go mode normalizes auto_gpu_driver=false
    useAppStore.setState({
      experience: { ...useAppStore.getState().experience, auto_gpu_driver: true },
    });
    useAppStore.getState().setOutputMode("linux_to_go");
    expect(useAppStore.getState().buildPreviewIntent().experience.auto_gpu_driver).toBe(false);

    // WEB-m02: resolveSoftwareForDistro honors explicit gaming_ready even when preset_ids is empty
    const distro = BUNDLED_CATALOG.distros[0]!;
    const res = resolveSoftwareForDistro(
      BUNDLED_CATALOG,
      distro,
      { preset_ids: [], curated_ids: ["steam"], flatpak_ids: [] },
      true,
      "auto",
      true,
    );
    expect(res.gamingReady).toBe(true);

    // MINOR #3: localizeAdvisory translates preflight advisories into zh-CN
    const zhAdv = localizeAdvisory(
      {
        code: "low_unallocated_disk_space",
        severity: "warning",
        title: "Less than 30 GiB of unallocated space on internal drives (0.0 GiB free)",
        detail: "English fallback",
        recommended_distro_id: null,
      },
      {
        firmware: "uefi",
        secure_boot: true,
        gpus: [],
        intel_rst_vmd_active: false,
        fast_startup_enabled: false,
        bitlocker_active: false,
        wifi_adapters: [],
        advisories: [],
        max_internal_unallocated_bytes: 0,
      },
      "zh-CN",
    );
    expect(zhAdv.title).toContain("内置硬盘未分配空间不足 30 GiB");
    expect(zhAdv.detail).toContain("至少 30 GiB");
  });

  it("normalizes overlapping curated Flatpak IDs (e.g. org.mozilla.firefox) on recipe import and toggle", () => {
    // (a) Recipe containing BOTH curated firefox AND flatpak org.mozilla.firefox deduplicates to 1 firefox
    useAppStore.getState().applyRecipe({
      schema_version: 1,
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: "global",
      experience: useAppStore.getState().experience,
      software: {
        preset_ids: [],
        curated_ids: ["firefox"],
        flatpak_ids: ["org.mozilla.firefox", "org.videolan.VLC"],
      },
    });
    expect(useAppStore.getState().software.curated_ids).toEqual(["firefox"]);
    expect(useAppStore.getState().software.flatpak_ids).toEqual(["org.videolan.VLC"]);

    // Unchecking curated firefox leaves zero firefox entries anywhere
    useAppStore.getState().toggleCuratedApp("firefox");
    expect(useAppStore.getState().software.curated_ids).toEqual([]);
    expect(useAppStore.getState().software.flatpak_ids).toEqual(["org.videolan.VLC"]);

    // (b) Recipe containing ONLY flatpak org.mozilla.firefox promotes cleanly to curated firefox
    useAppStore.getState().applyRecipe({
      schema_version: 1,
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: "global",
      experience: useAppStore.getState().experience,
      software: {
        preset_ids: [],
        curated_ids: [],
        flatpak_ids: ["org.mozilla.firefox", "org.videolan.VLC"],
      },
    });
    expect(useAppStore.getState().software.curated_ids).toEqual(["firefox"]);
    expect(useAppStore.getState().software.flatpak_ids).toEqual(["org.videolan.VLC"]);

    // Toggling via Flathub ID toggles curated firefox cleanly without adding a duplicate flatpak ID
    useAppStore.getState().toggleFlatpakApp("org.mozilla.firefox");
    expect(useAppStore.getState().software.curated_ids).toEqual([]);
    expect(useAppStore.getState().software.flatpak_ids).toEqual(["org.videolan.VLC"]);
    useAppStore.getState().toggleFlatpakApp("org.mozilla.firefox");
    expect(useAppStore.getState().software.curated_ids).toEqual(["firefox"]);
    expect(useAppStore.getState().software.flatpak_ids).toEqual(["org.videolan.VLC"]);
  });
});
