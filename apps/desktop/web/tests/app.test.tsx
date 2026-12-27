import { describe, expect, it } from "vitest";
import {
  L2G_MIN_DISK_BYTES,
  needsSlowDriveAck,
} from "../src/components/LinuxToGoFlashPanel";
import { buildOfflineCheatSheetText, renderQrSvgPath } from "../src/lib/qr";
import { validateRecipe } from "../src/lib/recipe";
import { computePipelineProgress } from "../src/store/appTypes";
import { BUNDLED_CATALOG, useAppStore } from "../src/store/appStore";

describe("GoForLinux v2 Clean Store, Security & QR Cheat-Sheet", () => {
  it("generates zero-secret offline QR cheat-sheet <= 220 UTF-8 bytes", () => {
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

  it("applies persona presets and projects secret-free DesktopPreviewModel", () => {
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
    });
    useAppStore.getState().applyPersonaPreset("dark_dev");
    const st = useAppStore.getState();
    expect(st.experience.color_scheme).toBe("dark");
    expect(st.experience.accent_color).toBe("blue");
    expect(st.experience.user_shell).toBe("zsh");
    expect(st.experience.terminal_font).toBe("jetbrains_mono");
    expect(st.experience.terminal_palette).toBe("tokyo_night");
    expect(st.experience.caps_lock_remap).toBe("ctrl");
    expect(st.software.curated_ids).toContain("vscode");

    // Ensure assembleIntent attaches local Git identity while buildPreviewIntent omits secrets
    const intent = st.buildPreviewIntent();
    expect(intent.identity.git_name).toBe("Alex Local");
    expect(intent.identity.git_email).toBe("alex@local.dev");

    // W6-PROD-P2-1: explicit default_browser resets cleanly on browser uncheck, clearAll & persona switch
    useAppStore.getState().setExperience({ default_browser: "chrome" });
    expect(useAppStore.getState().software.curated_ids).toContain("chrome");
    useAppStore.getState().toggleCuratedApp("chrome");
    expect(useAppStore.getState().experience.default_browser).toBe("auto");

    useAppStore.getState().setExperience({ default_browser: "edge" });
    useAppStore.getState().clearSelectedApps();
    expect(useAppStore.getState().experience.default_browser).toBe("auto");

    useAppStore.getState().setExperience({ default_browser: "chrome" });
    useAppStore.getState().applyPersonaPreset("macos_minimal");
    expect(useAppStore.getState().experience.default_browser).toBe("auto");

    // W6-PROD-P1-1: importing a default/light #r= recipe over Dark Developer resets all defaults cleanly
    useAppStore.getState().applyPersonaPreset("dark_dev");
    expect(useAppStore.getState().experience.color_scheme).toBe("dark");
    expect(useAppStore.getState().experience.user_shell).toBe("zsh");
    expect(useAppStore.getState().experience.dev_toolchain).toBe(true);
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

  it("anchors target_disk_serial only for single-disk this_pc full wipe and resets local ISO when leaving raw_iso", () => {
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

  it("handles Linux To Go mode safety clamp, fixed USB SSD discovery, and recipe security", () => {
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
    // In L2G mode, full_wipe_unattended + autoLogin is NOT blocked and target_disk_serial is never attached.
    const intent = st.buildPreviewIntent();
    expect(intent.target.safety_mode).toBe("interactive_storage");
    expect(intent.target.target_disk_serial).toBeUndefined();
    expect(intent.output.togo_shared_exfat_gib).toBe(8);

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

    // Leaving Linux To Go MUST restore prior allowFixedUsb (zero permanent opt-in leak).
    useAppStore.getState().setOutputMode("usb_uefi");
    expect(useAppStore.getState().allowFixedUsb).toBe(false);
    // Applying a recipe with togo_nvidia_open=true auto-selects linux_to_go so toggle stays visible.
    useAppStore.getState().applyRecipe(l2gRecipe);
    expect(useAppStore.getState().output.mode).toBe("linux_to_go");
    expect(useAppStore.getState().allowFixedUsb).toBe(true);
    // If user had opted into allowFixedUsb=true before L2G, leaving L2G preserves true.
    useAppStore.setState({
      output: { ...useAppStore.getState().output, mode: "usb_uefi" },
      allowFixedUsb: true,
      allowFixedUsbBeforeL2g: null,
    });
    useAppStore.getState().setOutputMode("linux_to_go");
    useAppStore.getState().setOutputMode("raw_iso_pass_through");
    expect(useAppStore.getState().allowFixedUsb).toBe(true);

    // Fail-safe slow-drive gate: requires ack on false AND undefined/unverified drives, not verified SSD.
    const baseDisk = {
      id: "disk-1",
      device_path: "\\\\.\\PhysicalDrive2",
      model: "USB Drive",
      size_bytes: L2G_MIN_DISK_BYTES * 2,
      bus: "usb" as const,
      is_removable: true,
      is_system_disk: false,
      mount_points: [],
      safety_reason: null,
    };
    expect(needsSlowDriveAck({ ...baseDisk, is_ssd_like: false })).toBe(true);
    expect(needsSlowDriveAck({ ...baseDisk, is_ssd_like: undefined })).toBe(true);
    expect(needsSlowDriveAck({ ...baseDisk, is_ssd_like: true })).toBe(false);
    expect(needsSlowDriveAck({ ...baseDisk, size_bytes: 32 * 1024 ** 3, is_ssd_like: false })).toBe(
      false,
    );
  });
});
