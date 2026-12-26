import fs from "node:fs";
import path from "node:path";
import { useState } from "react";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App";
import { PanelAccount } from "../src/components/PanelAccount";
import { PanelApps } from "../src/components/PanelApps";
import { PanelFlash } from "../src/components/PanelFlash";
import { PanelSystem } from "../src/components/PanelSystem";
import { PayloadPreviewModal } from "../src/components/PayloadPreviewModal";
import { ToolsModal } from "../src/components/ToolsModal";
import { GuidedAppsStep } from "../src/components/guided/GuidedAppsStep";
import { GuidedPurposeStep } from "../src/components/guided/GuidedPurposeStep";
import { GuidedSetupAndStartStep } from "../src/components/guided/GuidedSetupAndStartStep";
import { GuidedWebHandoffStep } from "../src/components/guided/GuidedWebHandoffStep";
import { WelcomeChoiceScreen } from "../src/components/guided/WelcomeChoiceScreen";
import { DownloadNetworkCard } from "../src/components/shared/DownloadNetworkCard";
import { EnvironmentBar } from "../src/components/shared/EnvironmentBar";
import { LocalizationInputCard } from "../src/components/shared/LocalizationInputCard";
import { Field, TextInput } from "../src/components/ui/Field";
import { Modal } from "../src/components/ui/Modal";
import { RadioCards } from "../src/components/ui/RadioCards";
import { StatusIndicator } from "../src/components/ui/StatusIndicator";
import { TabPanel, Tabs } from "../src/components/ui/Tabs";
import { en } from "../src/i18n/en";
import { jaJP } from "../src/i18n/ja-JP";
import { koKR } from "../src/i18n/ko-KR";
import { zhCN } from "../src/i18n/zh-CN";
import { encodeRecipeShareHash } from "../src/lib/recipe";
import { gflApi } from "../src/lib/ipc";
import { decodeRecipeShareInput } from "../src/lib/recipe";
import { useBuildStore } from "../src/stores/buildStore";
import { BUNDLED_CATALOG, useEnvStore } from "../src/stores/envStore";
import { useHardwareStore } from "../src/stores/hardwareStore";
import { useIntentStore } from "../src/stores/intentStore";

vi.mock("../src/lib/ipc", () => ({
  APP_MODE: "web",
  isTauriRuntime: () => false,
  isWebRecipeStudio: () => true,
  subscribeDeepLinkRecipe: vi.fn(async () => () => {}),
  gflApi: {
    getCatalog: vi.fn(async () => ({
      catalog: BUNDLED_CATALOG,
      source: "bundled",
      warnings: [],
    })),
    getStartupRecipe: vi.fn(async () => null),
    ackStartupRecipe: vi.fn(async () => {}),
    getHostDefaults: vi.fn(async () => ({
      os_locale: "en-US",
      posix_locale: "en_US.UTF-8",
      timezone: "UTC",
      keyboard_layout: "us",
      keyboard_variant: null,
      region_profile: "global",
      host_os: "web-recipe-studio",
      supports_usb_flashing: false,
      supports_wifi_import: false,
    })),
    getHostPreflight: vi.fn(async () => null),
    readCurrentWifi: vi.fn(async () => null),
    readCurrentWifiDetailed: vi.fn(async () => ({ status: "no_active_wifi" })),
    listUsbDisks: vi.fn(async () => []),
    listIsoCache: vi.fn(async () => ({ cache_dir: "", total_bytes: 0, entries: [] })),
    inspectOfflineCache: vi.fn(async () => ({
      cache_dir: "",
      total_bytes: 0,
      direct_packages: [],
      ostree_objects_count: 0,
      ostree_bytes: 0,
    })),
    scanVentoyTargets: vi.fn(async () => []),
    listVentoyRecipes: vi.fn(async () => []),
    runSpeedtest: vi.fn(async (distroId: string) => ({
      distro_id: distroId,
      iso: { pool_id: "ubuntu-releases", region_tags: ["global"], tested_at: 0, results: [], ordered_fallback_urls: [] },
      pkg: { pool_id: "ubuntu-archive", region_tags: ["global"], tested_at: 0, results: [], ordered_fallback_urls: [] },
      flathub: { pool_id: "flathub", region_tags: ["global"], tested_at: 0, results: [], ordered_fallback_urls: [] },
      rpmfusion: null,
    })),
    flathubSearch: vi.fn(async () => []),
    exportRecipe: vi.fn(async () => ({
      recipe: {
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
          windows_like_desktop: true,
        },
        software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
      },
      json: "{}",
      share_code: "#r=test",
    })),
    importRecipe: vi.fn(),
    previewPayload: vi.fn(async () => ({
      adapter_id: "ubuntu (recipe-preview)",
      distro_id: "ubuntu-26.04-lts-desktop",
      volume_label: "GFL_RECIPE",
      overlay_paths: ["recipe.gfl.json"],
      grub_cfg_preview: "# stub grub",
      primary_manifest_path: "recipe.gfl.json",
      primary_manifest_preview: '{"schema_version": 1}',
    })),
    cancelBuild: vi.fn(async () => true),
    openDiskManagement: vi.fn(async () => {}),
    openPowerOptions: vi.fn(async () => {}),
    openReleasePage: vi.fn(async () => {}),
    pickSavePath: vi.fn(async () => "/tmp/goforlinux-diagnostics.json"),
    getDiagnosticLogInfo: vi.fn(async () => ({
      app_version: "1.0.0-rc.1",
      host_os: "windows",
      host_arch: "x86_64",
      log_path: "C:\\Users\\Test\\AppData\\Local\\GoForLinux\\logs\\goforlinux.log",
      log_tail: "INFO GoForLinux desktop application started\nINFO proxy=http://***:***@127.0.0.1:7890",
    })),
    exportDiagnosticBundle: vi.fn(async (destPath: string) => ({
      dest_path: destPath,
      bytes_written: 1024,
      log_path: "C:\\Users\\Test\\AppData\\Local\\GoForLinux\\logs\\goforlinux.log",
    })),
    checkAppUpdate: vi.fn(async () => null),
  },
}));

describe("GoForLinux UI & A11y Tests (React Testing Library)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useEnvStore.setState({
      appMode: "web",
      isTauri: false,
      uiLang: "en",
      t: en,
      themePreference: "system",
      resolvedTheme: "light",
      uiModePreference: "expert",
      hasStartupRecipeLink: false,
      guidedStep: 0,
      guidedPurpose: null,
      catalog: BUNDLED_CATALOG,
      hostPreflight: null,
      refreshingPreflight: false,
    });
    useIntentStore.setState({
      section: "system",
      activeRecipeBanner: null,
      distroId: "ubuntu-26.04-lts-desktop",
      displayName: "",
      username: "",
      plainPassword: "",
      confirmPassword: "",
      hostname: "",
      safetyMode: "interactive_storage",
      targetPcScope: "this_pc",
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
        bundle_offline_packages: false,
      },
      software: { preset_ids: [], curated_ids: ["chrome"], flatpak_ids: [] },
      softwareAttribution: {
        curatedSources: { chrome: ["preset:everyday"] },
        flatpakSources: {},
      },
      softwareTouched: false,
      sshKeysInput: "",
      enableSshServer: false,
      touchedFields: {},
      submitAttempted: false,
      backendErrors: {},
    });
    useHardwareStore.setState({
      usbDisks: [],
      usbBenchmarks: {},
      benchmarkingDiskId: null,
      includeFixedUsb: false,
      flathubQuery: "",
      flathubCategory: "all",
      flathubResults: [],
      flathubSearching: false,
    });
    useBuildStore.setState({
      building: false,
      cancellingBuild: false,
      restoringUsb: false,
      pipelineEvents: [],
      maxProgressPct: 0,
      buildError: null,
      buildResult: null,
      restoreUsbError: null,
      restoreUsbResult: null,
    });
  });

  afterEach(() => {
    cleanup();
  });

  it("renders focused 3-step Web Recipe Studio with mobile/desktop handoff split and zero password prompts", async () => {
    const user = userEvent.setup();
    render(<App />);

    const nav = screen.getByRole("navigation", { name: en.v05.navAriaLabel });
    expect(nav).toHaveTextContent("1. Distro & Region");
    expect(nav).toHaveTextContent("2. Software");
    expect(nav).toHaveTextContent("3. Share & Handoff");
    expect(nav).not.toHaveTextContent("Account & Network");

    // Navigate to Step 3 Share & Handoff
    await user.click(screen.getByRole("button", { name: /3\. Share & Handoff/i }));
    await waitFor(() => {
      expect(screen.getByTestId("web-mobile-handoff")).toBeInTheDocument();
    });

    // Mobile section hides OS download switchers & CLI binary links; shows copy link + 168px QR
    const mobileSection = screen.getByTestId("web-mobile-handoff");
    expect(
      within(mobileSection).getByRole("button", {
        name: /Copy Recipe Link/i,
      }),
    ).toBeInTheDocument();
    const mobileQr = within(mobileSection).getByRole("img", {
      name: en.studio.webRecipeQrTitle,
    });
    expect(mobileQr).toHaveAttribute("width", "168");
    expect(
      within(mobileSection).queryByText(en.flashExtras.webOsDownload.cliBinaryLabel),
    ).toBeNull();

    // Zero browser password or fake Ventoy ZIP inputs
    expect(screen.queryByPlaceholderText(/Login password/i)).toBeNull();
    expect(screen.queryByText(/GoForLinux-Ventoy-Bundle\.zip/i)).toBeNull();
  });

  it("renders consolidated 4-step Desktop workbench with Tools entry and zero fake Alex Morgan prefill", async () => {
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    render(<App />);

    const nav = screen.getByRole("navigation", { name: en.v05.navAriaLabel });
    expect(nav).toHaveTextContent(`1. ${en.workbench.sections.system}`);
    expect(nav).toHaveTextContent(`2. ${en.workbench.sections.apps}`);
    expect(nav).toHaveTextContent(`3. ${en.workbench.sections.account}`);
    expect(nav).toHaveTextContent(`4. ${en.workbench.sections.flash}`);
    expect(
      screen.getAllByRole("button", { name: en.v05.toolsBtn }).length,
    ).toBeGreaterThanOrEqual(1);

    // Verify PanelAccount has blank defaults (no Alex Morgan), hides SHA-512 $6$ badge, and shows Confirm Password
    cleanup();
    render(<PanelAccount />);
    const displayInput = screen.getByLabelText(/Full Name/i);
    expect(displayInput).toHaveValue("");
    expect(screen.getByLabelText(new RegExp(en.step2.passwordConfirm, "i"))).toHaveValue("");
    expect(screen.queryByText(/Alex Morgan/i)).toBeNull();
    expect(screen.queryByText(/SHA-512 \$6\$/i)).toBeNull();
  });

  it("requires explicit confirmation modal before resetting preferences and closes modal on Escape", async () => {
    const user = userEvent.setup();
    render(<App />);

    useIntentStore.setState({ distroId: "bazzite-kde" });
    expect(useIntentStore.getState().distroId).toBe("bazzite-kde");

    await user.click(
      screen.getByRole("button", { name: en.workbench.status.resetPrefsTitle }),
    );
    expect(
      screen.getByRole("dialog", { name: en.studio.resetModalTitle }),
    ).toBeInTheDocument();

    // Pressing Escape dismisses modal WITHOUT resetting
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useIntentStore.getState().distroId).toBe("bazzite-kde");

    // Re-open and confirm reset
    await user.click(
      screen.getByRole("button", { name: en.workbench.status.resetPrefsTitle }),
    );
    await user.click(
      screen.getByRole("button", { name: en.studio.resetModalConfirm }),
    );
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useIntentStore.getState().distroId).toBe("ubuntu-26.04-lts-desktop");
  });

  it("renders Desktop Dual-Goal Mode Selector, collapsible Tier 2 Beta modes, and 64-bit PC label", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    render(<PanelSystem />);

    expect(screen.getByText(en.v05.modes.primaryTitle)).toBeInTheDocument();
    expect(
      screen.getByRole("radio", { name: /Linux To Go SSD/i }),
    ).toBeInTheDocument();
    // No AMD64/X86_64 jargon on distro cards
    expect(screen.getAllByText(en.v05.arch64Label).length).toBeGreaterThan(0);

    // Tier 2 Advanced Modes start collapsed
    const advModesBtn = screen.getByRole("button", {
      name: /Advanced Media Modes/i,
    });
    expect(advModesBtn).toHaveAttribute("aria-expanded", "false");
    await user.click(advModesBtn);
    expect(advModesBtn).toHaveAttribute("aria-expanded", "true");
    expect(
      screen.getByRole("radio", { name: /Ventoy Multi-ISO/i }),
    ).toBeInTheDocument();

    // Developer drawer starts collapsed for newcomers
    const devBtn = screen.getByRole("button", {
      name: new RegExp(en.studio.devDrawerTitle, "i"),
    });
    expect(devBtn).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByLabelText(en.step1.dotfilesLabel)).toBeNull();

    await user.click(devBtn);
    expect(devBtn).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByLabelText(en.step1.dotfilesLabel)).toBeInTheDocument();
  });

  it("hides package format jargon by default in PanelApps while keeping Included badge and toggle", async () => {
    const user = userEvent.setup();
    useIntentStore.setState({ distroId: "bazzite-kde" });
    render(<PanelApps />);

    // Included (pre_baked) badge stays visible; DEB/RPM/Flatpak hidden by default
    expect(screen.getAllByText(en.studio.badges.pre_baked).length).toBeGreaterThan(0);
    expect(screen.queryByText("Flatpak")).toBeNull();

    // Toggling "Show package formats" reveals Flatpak badge
    await user.click(
      screen.getByRole("checkbox", { name: en.v05.apps.showPkgFormats }),
    );
    expect(screen.getAllByText("Flatpak").length).toBeGreaterThan(0);

    const searchInput = screen.getByLabelText(en.step3.searchPlaceholder);
    await user.type(searchInput, "zzzz-nonexistent-app-xyz");

    expect(screen.getByText(en.studio.emptySearchTitle)).toBeInTheDocument();
    await user.click(
      screen.getByRole("button", { name: en.studio.emptySearchReset }),
    );
    expect(screen.queryByText(en.studio.emptySearchTitle)).toBeNull();
  });

  it("renders drive volumes in PanelFlash and NEVER uses emerald green on destructive erase confirm buttons", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    useIntentStore.setState({
      section: "flash",
      displayName: "Sam",
      username: "sam",
      plainPassword: "password123",
      confirmPassword: "password123",
      hostname: "sam-pc",
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: "\\\\.\\PhysicalDrive2",
        bundle_offline_packages: false,
      },
    });
    useHardwareStore.setState({
      usbDisks: [
        {
          disk_number: 2,
          disk_id: "\\\\.\\PhysicalDrive2",
          model: "SanDisk Extreme Pro",
          serial: "SD1234",
          size_bytes: 64_000_000_000,
          bus: "usb",
          removable: true,
          is_system_disk: false,
          volumes: [{ mount_point: "E:\\", label: "MY_USB", fs_type: "FAT32" }],
        },
      ],
    });

    render(<PanelFlash />);

    // Drive letter & label are prominently visible
    expect(screen.getByText(/E: MY_USB \(FAT32\)/)).toBeInTheDocument();

    // Open USB erase confirmation modal
    await user.click(screen.getByRole("button", { name: en.step4.startFlash }));
    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveTextContent(/E: MY_USB \(FAT32\)/);

    // Destructive confirm button MUST NOT use emerald green (`bg-emerald-`)
    const confirmBtn = within(dialog).getByRole("button", {
      name: en.flashExtras.usbEraseConfirmBtn,
    });
    expect(confirmBtn.className).not.toContain("bg-emerald-");
    expect(confirmBtn.className).toContain("bg-warning-solid");
  });

  it("renders dedicated Completion State C with 168px QR and hides GRUB entry in Linux To Go mode", () => {
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    useIntentStore.setState({
      section: "flash",
      displayName: "Sam",
      username: "sam",
      hostname: "sam-pc",
      output: {
        mode: "linux_to_go",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: "/dev/sdb",
        bundle_offline_packages: true,
      },
    });
    useBuildStore.setState({
      building: false,
      buildResult: {
        mode: "linux_to_go",
        output_location: "/dev/sdb",
        summary: "Linux To Go ready",
        sha256_verified: "abc1234567890def",
      },
    });

    render(<PanelFlash />);
    expect(screen.getByText(en.step4.doneTitle)).toBeInTheDocument();
    const qr = screen.getByRole("img", { name: en.flashExtras.cheatSheetTitle });
    expect(qr).toHaveAttribute("width", "168");
    expect(qr).toHaveAttribute("height", "168");
    expect(screen.queryByText(en.flashExtras.cheatSheetEntryLabel)).toBeNull();
    expect(
      screen.getByText(en.v05.flash.completionToGoBootActionValue),
    ).toBeInTheDocument();
  });

  it("does NOT perform unsolicited clipboard reads on Desktop startup or window focus", async () => {
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    const shareHash = encodeRecipeShareHash({
      schema_version: 1,
      name: "Workstation Blueprint",
      distro_id: "fedora-kde-45",
      include_live_entry: true,
      region_profile: "global",
      experience: {
        ime_preset: "none",
        cjk_font_tuning: false,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        windows_like_desktop: true,
      },
      software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
    });
    const readTextMock = vi.fn(async () => `https://example.com/${shareHash}`);
    Object.defineProperty(navigator, "clipboard", {
      value: { readText: readTextMock, writeText: vi.fn() },
      configurable: true,
    });

    render(<App />);
    window.dispatchEvent(new Event("focus"));
    await new Promise((r) => setTimeout(r, 30));
    expect(readTextMock).not.toHaveBeenCalled();
    expect(screen.queryByText(/Workstation Blueprint/i)).toBeNull();
  });

  it("hides unset-password banner and fake GRUB tab in Web PayloadPreviewModal", async () => {
    useEnvStore.setState({ appMode: "web", isTauri: false });
    render(<PayloadPreviewModal onClose={() => {}} />);

    await waitFor(() => {
      expect(
        screen.getByRole("dialog", {
          name: en.v05.webHandoff.webPreviewTitle,
        }),
      ).toBeInTheDocument();
    });
    expect(screen.queryByText(en.previewExtras.unsetPasswordBanner)).toBeNull();
    expect(screen.queryByRole("tab", { name: en.preview.tabGrub })).toBeNull();
    expect(
      screen.getByRole("tab", { name: new RegExp(en.v05.webHandoff.webPreviewTabRecipe) }),
    ).toBeInTheDocument();
  });

  it("Modal respects lockClose on Escape and restores semantics", async () => {
    const onClose = vi.fn();
    const user = userEvent.setup();
    const { rerender } = render(
      <Modal open={true} onClose={onClose} labelledBy="dlg-title" lockClose={true}>
        <h2 id="dlg-title">Locked Dialog</h2>
        <button type="button">Action</button>
      </Modal>,
    );
    expect(screen.getByRole("dialog")).toHaveAttribute("aria-modal", "true");
    await user.keyboard("{Escape}");
    expect(onClose).not.toHaveBeenCalled();

    rerender(
      <Modal open={true} onClose={onClose} labelledBy="dlg-title" lockClose={false}>
        <h2 id="dlg-title">Unlocked Dialog</h2>
        <button type="button">Action</button>
      </Modal>,
    );
    await user.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("Radix Modal preserves input focus on every keystroke even with unstable inline onClose", async () => {
    const user = userEvent.setup();
    function WipeDialogHarness() {
      const [val, setVal] = useState("");
      const [open, setOpen] = useState(true);
      return (
        <Modal
          open={open}
          onClose={() => setOpen(false)}
          labelledBy="wipe-dlg-title"
        >
          <h2 id="wipe-dlg-title">Confirm Wipe</h2>
          <button type="button">First Focusable Close</button>
          <input
            aria-label="Type WIPE"
            value={val}
            onChange={(e) => setVal(e.target.value)}
          />
        </Modal>
      );
    }

    render(<WipeDialogHarness />);
    const input = screen.getByLabelText("Type WIPE");
    await user.click(input);
    await user.type(input, "WIPE");
    expect(input).toHaveValue("WIPE");
    expect(input).toHaveFocus();
  });

  it("Radix RadioCards, Tabs, Field, and StatusIndicator expose full keyboard & ARIA semantics", async () => {
    const user = userEvent.setup();
    function PrimitivesHarness() {
      const [mode, setMode] = useState<"install" | "togo">("install");
      const [tab, setTab] = useState("a");
      return (
        <div>
          <RadioCards
            value={mode}
            onValueChange={setMode}
            ariaLabel="Install Mode"
            options={[
              { value: "install", title: "Installer USB", description: "Install Linux" },
              { value: "togo", title: "Linux To Go", description: "Portable SSD" },
            ]}
          />
          <Tabs
            value={tab}
            onValueChange={setTab}
            ariaLabel="Preview Tabs"
            items={[
              { value: "a", label: "Tab A" },
              { value: "b", label: "Tab B" },
            ]}
          >
            <TabPanel value="a">Content A</TabPanel>
            <TabPanel value="b">Content B</TabPanel>
          </Tabs>
          <Field label="Username" error="Username is required" hint="Lowercase only">
            {({ inputId, describedBy, invalid }) => (
              <TextInput id={inputId} aria-describedby={describedBy} invalid={invalid} />
            )}
          </Field>
          <StatusIndicator tone="warning" label="Caution" srPrefix="Warning" />
        </div>
      );
    }

    render(<PrimitivesHarness />);
    const installRadio = screen.getByRole("radio", { name: /Installer USB/i });
    await user.click(installRadio);
    expect(installRadio).toBeChecked();
    await user.keyboard("{ArrowDown>}");
    await waitFor(() => {
      expect(screen.getByRole("radio", { name: /Linux To Go/i })).toHaveFocus();
      expect(screen.getByRole("radio", { name: /Linux To Go/i })).toBeChecked();
    });
    await user.keyboard("{/ArrowDown}");

    const tabA = screen.getByRole("tab", { name: "Tab A" });
    await user.click(tabA);
    expect(screen.getByText("Content A")).toBeInTheDocument();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("tab", { name: "Tab B" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByText("Content B")).toBeInTheDocument();

    const userInput = screen.getByLabelText("Username");
    expect(userInput).toHaveAttribute("aria-invalid", "true");
    expect(screen.getByRole("alert")).toHaveTextContent("Username is required");
    expect(screen.getByText(/Warning:/i)).toHaveClass("sr-only");
  });

  it("blocks Desktop readiness when Confirm Password mismatches and clears error once matched", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    render(<PanelAccount />);

    const pwInput = screen.getByLabelText(new RegExp(en.step2.password.replace(/[()]/g, "\\$&"), "i"));
    const confirmInput = screen.getByLabelText(new RegExp(en.step2.passwordConfirm, "i"));

    await user.type(pwInput, "StrongPass2026!");
    await user.type(confirmInput, "WrongPass2026!");
    await user.tab();

    expect(screen.getByRole("alert")).toHaveTextContent(en.step2.validation.passwordMismatch);

    await user.clear(confirmInput);
    await user.type(confirmInput, "StrongPass2026!");
    await user.tab();

    expect(screen.queryByText(en.step2.validation.passwordMismatch)).toBeNull();
  });

  it("alerts when non-ASCII display name defaults to linuxuser, toggles useMirrors, and configures GitHub mirror", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    useIntentStore.setState({
      useMirrors: true,
      githubMirror: null,
      usernameTouched: false,
    });
    render(<PanelAccount />);

    // Non-ASCII display name triggers prominent `linuxuser` alert
    const displayInput = screen.getByLabelText(/Full Name/i);
    await user.type(displayInput, "测试用户");
    expect(
      screen.getByText(en.accountExtras.nonAsciiUsernameAlertTitle),
    ).toBeInTheDocument();

    // Clicking Customize reveals username input
    await user.click(
      screen.getByRole("button", {
        name: en.accountExtras.nonAsciiUsernameCustomizeBtn,
      }),
    );
    expect(screen.getByLabelText(en.step2.username)).toHaveValue("linuxuser");

    // Toggle "Use regional acceleration mirrors" OFF -> disables speedtest & shows official-only summary
    const useMirrorsToggle = screen.getByRole("checkbox", {
      name: new RegExp(en.accountExtras.useMirrorsToggle.slice(0, 24), "i"),
    });
    expect(useMirrorsToggle).toHaveAttribute("aria-checked", "true");
    await user.click(useMirrorsToggle);
    expect(useIntentStore.getState().useMirrors).toBe(false);
    expect(
      screen.getByText(en.accountExtras.useMirrorsOffSummary),
    ).toBeInTheDocument();

    // Open Mirrors & Proxy disclosure -> verify official-only note & GitHub mirror preset + Minisign badge
    await user.click(
      screen.getByRole("button", {
        name: new RegExp(en.v05.account.mirrorProxyTitle.slice(0, 16), "i"),
      }),
    );
    expect(screen.getByText(en.accountExtras.useMirrorsOffNote)).toBeInTheDocument();
    expect(
      screen.getByText(en.accountExtras.githubMirrorTrustBadge),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "https://gh-proxy.org" }));
    expect(useIntentStore.getState().githubMirror).toBe("https://gh-proxy.org");
  });

  it("shows honest Bazzite pre-baked badges in PanelSystem and hides dead mode switches in PanelFlash", async () => {
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    useIntentStore.setState({ distroId: "bazzite-kde" });
    const { unmount } = render(<PanelSystem />);

    expect(
      screen.getAllByText(en.step1.atomicPrebakedBadge).length,
    ).toBeGreaterThanOrEqual(4);
    unmount();

    // VM Seed mode hides includeLiveEntry & host targetScope checklist and shows vmSeedModeNote
    useIntentStore.setState({
      output: {
        mode: "vm_seed",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
        bundle_offline_packages: false,
      },
    });
    const vmRender = render(<PanelFlash />);
    expect(screen.getByText(en.flashExtras.vmSeedModeNote)).toBeInTheDocument();
    expect(screen.queryByText(en.step4.includeLive)).toBeNull();
    expect(screen.queryByText(en.v05.flash.targetScopeTitle)).toBeNull();
    vmRender.unmount();

    // Ventoy mode hides includeLiveEntry too
    useIntentStore.setState({
      output: {
        mode: "ventoy_bundle",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
        bundle_offline_packages: false,
      },
    });
    const ventoyRender = render(<PanelFlash />);
    expect(screen.queryByText(en.step4.includeLive)).toBeNull();
    ventoyRender.unmount();

    // Linux To Go local multipart inspection shows multipart badge + GitHub Download Route bar
    useIntentStore.setState({
      githubMirror: "https://gh-proxy.org",
      output: {
        mode: "linux_to_go",
        iso_source: {
          kind: "local",
          local_path: "/tmp/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00",
        },
        target_disk_id: null,
        bundle_offline_packages: false,
      },
    });
    useHardwareStore.setState({
      togoInspection: {
        path: "/tmp/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00",
        display_name: "gfl-togo-bazzite-kde-45-x86_64.raw.zst (3 parts)",
        is_multipart: true,
        part_count: 3,
        total_bytes: 4_300_000_000,
        is_zstd: true,
        base_partition_count: 3,
        layout_valid: true,
        layout_error: null,
        sha256: "abc123",
        expected_sha256: "abc123",
        checksum_matched: true,
        checksum_error: null,
      },
    });
    render(<PanelFlash />);
    expect(screen.getByText("https://gh-proxy.org")).toBeInTheDocument();
    expect(
      screen.getByText(new RegExp(`3\\s+${en.flashExtras.linuxToGo.multipartBadge}`)),
    ).toBeInTheDocument();
    expect(
      screen.getByText(en.flashExtras.linuxToGo.layoutValid),
    ).toBeInTheDocument();
  });

  it("translates local To-Go checksum_error with localized GitHub timeout guidance and 1-click mirror jump", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({
      appMode: "desktop",
      isTauri: true,
      uiLang: "zh-CN",
      t: zhCN,
    });
    useIntentStore.setState({
      section: "flash",
      pendingFocusDomId: null,
      distroId: "bazzite-kde",
      githubMirror: null,
      output: {
        mode: "linux_to_go",
        iso_source: {
          kind: "local",
          local_path: "/tmp/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00",
        },
        target_disk_id: null,
        bundle_offline_packages: false,
      },
    });
    const rawGithubTimeout =
      "checksum resolution failed: https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS.minisig unavailable: operation timed out";
    useHardwareStore.setState({
      togoInspection: {
        path: "/tmp/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00",
        display_name: "gfl-togo-bazzite-kde-45-x86_64.raw.zst (3 parts)",
        is_multipart: true,
        part_count: 3,
        total_bytes: 4_300_000_000,
        is_zstd: true,
        base_partition_count: 3,
        layout_valid: true,
        layout_error: null,
        sha256: null,
        expected_sha256: null,
        checksum_matched: null,
        checksum_error: rawGithubTimeout,
      },
    });

    render(<PanelFlash />);

    const errBox = screen.getByTestId("togo-checksum-error");
    expect(errBox).toHaveTextContent("无法连接 GitHub 下载镜像或校验文件");
    expect(errBox).toHaveTextContent("GitHub 镜像加速");

    // Raw backend detail is preserved cleanly inside the expandable Disclosure.
    await user.click(
      within(errBox).getByRole("button", {
        name: zhCN.v05.flash.progressTechnicalDetails,
      }),
    );
    expect(errBox).toHaveTextContent(rawGithubTimeout);

    // Clicking the 1-click GitHub mirror shortcut jumps straight to the Account GitHub mirror input.
    await user.click(
      within(errBox).getByRole("button", {
        name: zhCN.flashExtras.linuxToGo.configureGithubMirrorBtn,
      }),
    );
    expect(useIntentStore.getState().section).toBe("account");
    expect(useIntentStore.getState().pendingFocusDomId).toBe(
      "gfl-input-github-mirror",
    );
  });

  it("handles real Rust GitHub 502 checksum_error and omits mirror shortcut on non-GitHub errors", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({
      appMode: "desktop",
      isTauri: true,
      uiLang: "en",
      t: en,
    });
    useIntentStore.setState({
      section: "flash",
      pendingFocusDomId: null,
      distroId: "bazzite-kde",
      githubMirror: null,
      output: {
        mode: "linux_to_go",
        iso_source: {
          kind: "local",
          local_path: "/tmp/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00",
        },
        target_disk_id: null,
        bundle_offline_packages: false,
      },
    });
    const baseInspection = {
      path: "/tmp/gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00",
      display_name: "gfl-togo-bazzite-kde-45-x86_64.raw.zst (3 parts)",
      is_multipart: true,
      part_count: 3,
      total_bytes: 4_300_000_000,
      is_zstd: true,
      base_partition_count: 3,
      layout_valid: true,
      layout_error: null,
      sha256: null,
      expected_sha256: null,
      checksum_matched: null,
    };

    // 1. Real Rust `DownloadError::Checksum` wrapping GitHub HTTP 502 -> GitHub mirror CTA rendered.
    const rawGithub502 =
      "could not obtain the official checksum: https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS: HTTP status server error (502 Bad Gateway) for url (https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS)";
    useHardwareStore.setState({
      togoInspection: {
        ...baseInspection,
        checksum_error: rawGithub502,
      },
    });
    const r1 = render(<PanelFlash />);
    const errBox1 = screen.getByTestId("togo-checksum-error");
    expect(errBox1).toHaveTextContent(
      "Could not reach GitHub to fetch image or checksum files",
    );
    expect(
      within(errBox1).getByRole("button", {
        name: en.flashExtras.linuxToGo.configureGithubMirrorBtn,
      }),
    ).toBeInTheDocument();
    r1.unmount();

    // 2. Non-GitHub checksum_error -> localized message + raw detail, NO redundant mirror button inside box.
    const rawNonGithub = "could not obtain the official checksum: empty checksum_url";
    useHardwareStore.setState({
      togoInspection: {
        ...baseInspection,
        checksum_error: rawNonGithub,
      },
    });
    render(<PanelFlash />);
    const errBox2 = screen.getByTestId("togo-checksum-error");
    expect(errBox2).toHaveTextContent("Image integrity verification failed");
    expect(
      within(errBox2).queryByRole("button", {
        name: en.flashExtras.linuxToGo.configureGithubMirrorBtn,
      }),
    ).toBeNull();
    await user.click(
      within(errBox2).getByRole("button", {
        name: en.v05.flash.progressTechnicalDetails,
      }),
    );
    expect(errBox2).toHaveTextContent(rawNonGithub);
  });
});

describe("Welcome Choice Screen, Guided Setup Wizard & Dual-Theme Hygiene", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    window.history.replaceState(null, "", "/");
    window.localStorage.clear();
    useEnvStore.setState({
      appMode: "desktop",
      isTauri: true,
      uiLang: "en",
      t: en,
      themePreference: "system",
      resolvedTheme: "light",
      uiModePreference: null,
      hasStartupRecipeLink: false,
      guidedStep: 0,
      guidedPurpose: null,
      envModalOpen: false,
      envModalFocusDomId: null,
      catalog: BUNDLED_CATALOG,
      hostInfo: {
        os_locale: "en-US",
        posix_locale: "en_US.UTF-8",
        timezone: "America/Los_Angeles",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "global",
        host_os: "windows",
        supports_usb_flashing: true,
        supports_wifi_import: true,
      },
      hostPreflight: null,
      refreshingPreflight: false,
    });
    vi.mocked(gflApi.getHostDefaults).mockResolvedValue({
      os_locale: "en-US",
      posix_locale: "en_US.UTF-8",
      timezone: "America/Los_Angeles",
      keyboard_layout: "us",
      keyboard_variant: null,
      region_profile: "global",
      host_os: "windows",
      supports_usb_flashing: true,
      supports_wifi_import: true,
    });
    useIntentStore.setState({
      section: "system",
      pendingFocusDomId: null,
      distroId: "ubuntu-26.04-lts-desktop",
      distroTouched: false,
      outputModeTouched: false,
      regionTouched: false,
      localeTouched: false,
      imeTouched: false,
      timezoneTouched: false,
      keyboardTouched: false,
      proxy: {
        mode: "none",
        http_url: null,
        https_url: null,
        no_proxy: "localhost,127.0.0.1,::1",
        apply_to_target: false,
      },
      displayName: "",
      username: "",
      usernameTouched: false,
      plainPassword: "",
      confirmPassword: "",
      hostname: "",
      hostnameTouched: false,
      localization: {
        locale: "en_US.UTF-8",
        timezone: "America/Los_Angeles",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "global",
      },
      safetyMode: "interactive_storage",
      useMirrors: true,
      githubMirror: null,
      activeRecipeBanner: null,
      experience: {
        ime_preset: "none",
        cjk_font_tuning: false,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        windows_like_desktop: true,
      },
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
        bundle_offline_packages: false,
      },
      software: { preset_ids: [], curated_ids: ["chrome"], flatpak_ids: [] },
      softwareAttribution: {
        curatedSources: { chrome: ["preset:everyday"] },
        flatpakSources: {},
      },
      softwareTouched: false,
      sshKeysInput: "",
      enableSshServer: false,
      touchedFields: {},
      submitAttempted: false,
      backendErrors: {},
    });
    useHardwareStore.setState({
      usbDisks: [],
      usbBenchmarks: {},
      benchmarkingDiskId: null,
      includeFixedUsb: false,
      flathubQuery: "",
      flathubCategory: "all",
      flathubResults: [],
      flathubSearching: false,
      togoInspection: null,
    });
    useBuildStore.setState({
      building: false,
      cancellingBuild: false,
      restoringUsb: false,
      pipelineEvents: [],
      maxProgressPct: 0,
      buildError: null,
      buildResult: null,
      restoreUsbError: null,
      restoreUsbResult: null,
    });
  });

  afterEach(() => {
    window.history.replaceState(null, "", "/");
    cleanup();
  });

  it("shows Welcome choice screen on fresh launch and remembers Guided vs Expert selection", async () => {
    const user = userEvent.setup();
    render(<App />);

    expect(screen.getByText(en.guided.welcome.title)).toBeInTheDocument();
    expect(screen.getByTestId("welcome-choose-guided")).toBeInTheDocument();
    expect(screen.getByTestId("welcome-choose-expert")).toBeInTheDocument();

    // Choosing Guided Setup enters Desktop 4-step guided flow and updates uiModePreference
    await user.click(screen.getByTestId("welcome-choose-guided"));
    expect(useEnvStore.getState().uiModePreference).toBe("guided");
    expect(screen.getByText(en.guided.goalStep.title)).toBeInTheDocument();

    // Switching back to fresh state and picking Expert opens classic WorkbenchShell
    cleanup();
    useEnvStore.setState({ uiModePreference: null });
    render(<App />);
    await user.click(screen.getByTestId("welcome-choose-expert"));
    expect(useEnvStore.getState().uiModePreference).toBe("expert");
    expect(
      screen.getByRole("navigation", { name: en.v05.navAriaLabel }),
    ).toHaveTextContent(`1. ${en.workbench.sections.system}`);
  });

  it("bypasses Welcome screen and opens Guided Setup directly when launched with a #r= share link", async () => {
    const user = userEvent.setup();
    const shareHash = encodeRecipeShareHash({
      schema_version: 1,
      name: "Shared Gaming Setup",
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
      software: { preset_ids: [], curated_ids: ["steam"], flatpak_ids: [] },
    });
    window.history.replaceState(null, "", `/${shareHash}`);
    vi.mocked(gflApi.importRecipe).mockImplementationOnce(async (raw: string) =>
      decodeRecipeShareInput(raw, BUNDLED_CATALOG),
    );
    useEnvStore.setState({ appMode: "web", isTauri: false, uiModePreference: null });

    render(<App />);

    // Welcome screen is skipped immediately
    expect(screen.queryByTestId("welcome-choose-guided")).toBeNull();
    expect(screen.getByText(en.guided.purposeStep.title)).toBeInTheDocument();

    // Shared recipe is decoded and banner displayed
    await waitFor(() => {
      expect(
        screen.getByTestId("guided-imported-recipe-banner"),
      ).toHaveTextContent("Shared Gaming Setup");
    });

    // User can still switch to Expert Mode in 1 click from the top bar
    await user.click(screen.getByTestId("guided-switch-expert"));
    expect(useEnvStore.getState().uiModePreference).toBe("expert");
    expect(screen.getByText(en.step1.title)).toBeInTheDocument();
  });

  it("completes 4-step Desktop guided flow with NVIDIA auto-match, linuxuser notice, .part00/GitHub mirror, and zero-loss mode switching", async () => {
    const user = userEvent.setup();
    const nvidiaPreflight = {
      firmware: "uefi" as const,
      secure_boot: true,
      gpus: [{ name: "NVIDIA GeForce RTX 4080", vendor: "nvidia" as const, pnp_id: null }],
      intel_rst_vmd_active: false,
      fast_startup_enabled: false,
      bitlocker_active: false,
      wifi_adapters: [],
      advisories: [],
    };
    vi.mocked(gflApi.getHostPreflight).mockResolvedValueOnce(nvidiaPreflight);
    useEnvStore.setState({
      uiModePreference: "guided",
      hostPreflight: nvidiaPreflight,
    });
    render(<App />);

    // Step 1: Pick Portable SSD (Linux To Go)
    await user.click(
      screen.getByRole("radio", { name: new RegExp(en.guided.goalStep.togoTitle, "i") }),
    );
    expect(useIntentStore.getState().output.mode).toBe("linux_to_go");
    await user.click(screen.getByRole("button", { name: en.guided.shell.nextBtn }));

    // Step 2: Pick Gaming -> NVIDIA GPU auto-selects bazzite-nvidia with plain-language reason
    await user.click(screen.getByTestId("guided-purpose-gaming"));
    expect(useIntentStore.getState().distroId).toBe("bazzite-nvidia");
    expect(screen.getByTestId("guided-recommendation-card")).toHaveTextContent(
      en.guided.purposeStep.reasons.gamingNvidia,
    );
    await user.click(screen.getByRole("button", { name: en.guided.shell.nextBtn }));

    // Step 3: Guided Apps hides DEB/RPM/Flatpak jargon and toggles offline bundling
    await waitFor(() => {
      expect(screen.getByText(en.guided.appsStep.title)).toBeInTheDocument();
    });
    expect(screen.queryByText("Flatpak")).toBeNull();
    expect(screen.queryByText("RPM")).toBeNull();
    expect(screen.getAllByText(en.guided.appsStep.includedBadge).length).toBeGreaterThan(0);

    await user.click(
      screen.getByRole("checkbox", {
        name: new RegExp(en.guided.appsStep.offlineTitle.slice(0, 24), "i"),
      }),
    );
    expect(useIntentStore.getState().output.bundle_offline_packages).toBe(true);
    await user.click(screen.getByRole("button", { name: en.guided.shell.nextBtn }));

    // Step 4: Chinese display name triggers `linuxuser` notice; top EnvironmentBar configures GitHub mirror;
    // compact IsoSourceCard drawer supports local .part00 split To-Go path
    await waitFor(() => {
      expect(screen.getByText(en.guided.setupStep.title)).toBeInTheDocument();
    });
    await user.type(screen.getByLabelText(/Full Name/i), "测试用户");
    expect(screen.getByTestId("guided-non-ascii-notice")).toHaveTextContent("linuxuser");

    await user.click(screen.getByTestId("env-bar-adjust-btn"));
    const envDialog = screen.getByRole("dialog", { name: en.envBar.modalTitle });
    await user.click(
      within(envDialog).getByRole("button", {
        name: new RegExp(en.v05.account.mirrorProxyTitle.slice(0, 16), "i"),
      }),
    );
    expect(
      within(envDialog).getByText(en.accountExtras.githubMirrorTrustBadge),
    ).toBeInTheDocument();
    await user.click(
      within(envDialog).getByRole("button", { name: "https://gh-proxy.org" }),
    );
    expect(useIntentStore.getState().githubMirror).toBe("https://gh-proxy.org");
    await user.click(
      within(envDialog).getByRole("button", {
        name: en.guided.setupStep.regionDoneBtn,
      }),
    );

    // Local image bar expands to support .part00 split To-Go path
    await user.click(screen.getByTestId("guided-iso-source-toggle"));
    await user.click(
      screen.getByRole("radio", { name: en.flashExtras.linuxToGo.imageLocal }),
    );
    const localInput = screen.getByLabelText(en.flashExtras.linuxToGo.imageLocal);
    await user.type(localInput, "/tmp/bazzite.raw.zst.part00");
    expect(useIntentStore.getState().output.iso_source.local_path).toBe(
      "/tmp/bazzite.raw.zst.part00",
    );

    // Switch to Expert Mode and back -> assert zero state loss
    await user.click(screen.getByTestId("guided-switch-expert"));
    expect(useEnvStore.getState().uiModePreference).toBe("expert");
    expect(useIntentStore.getState().distroId).toBe("bazzite-nvidia");
    expect(useIntentStore.getState().output.mode).toBe("linux_to_go");
    expect(useIntentStore.getState().displayName).toBe("测试用户");
    expect(useIntentStore.getState().githubMirror).toBe("https://gh-proxy.org");
    expect(useIntentStore.getState().output.bundle_offline_packages).toBe(true);

    // Switch back to Guided Setup -> state remains identical
    const guidedBtns = screen.getAllByRole("button", {
      name: en.guided.modeSwitch.toGuided,
    });
    await user.click(guidedBtns[0]);
    expect(useEnvStore.getState().uiModePreference).toBe("guided");
    expect(useIntentStore.getState().distroId).toBe("bazzite-nvidia");
    expect(useIntentStore.getState().displayName).toBe("测试用户");
  });

  it("runs 3-step Web Guided Recipe Studio with zero password prompts and QR handoff", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({
      appMode: "web",
      isTauri: false,
      uiModePreference: "guided",
      guidedStep: 0,
    });

    render(<App />);

    // Step 1: Purpose + top EnvironmentBar (Web exposes ONLY IME & region, zero Desktop-only locale/keyboard)
    expect(screen.getByText(en.guided.purposeStep.title)).toBeInTheDocument();
    expect(screen.getByTestId("environment-bar")).toBeInTheDocument();
    expect(screen.queryByText(en.guided.goalStep.title)).toBeNull();
    await user.click(screen.getByTestId("env-bar-adjust-btn"));
    const webEnvDlg = screen.getByRole("dialog", { name: en.envBar.modalTitle });
    expect(within(webEnvDlg).getByLabelText(en.regionLabel)).toBeInTheDocument();
    expect(
      within(webEnvDlg).getByLabelText(
        en.guided.purposeStep.summaryImePrefix.replace(/[:：]\s*$/, ""),
      ),
    ).toBeInTheDocument();
    expect(webEnvDlg.textContent).not.toMatch(/Wayland|IBus|Fcitx/i);
    expect(within(webEnvDlg).queryByLabelText(en.step2.locale)).toBeNull();
    expect(within(webEnvDlg).queryByLabelText(en.step2.keyboard)).toBeNull();
    await user.click(
      within(webEnvDlg).getByRole("button", {
        name: en.guided.setupStep.regionDoneBtn,
      }),
    );

    // Advance to Step 2: Apps (zero offline-USB toggle on Web)
    await user.click(screen.getByRole("button", { name: en.guided.shell.nextBtn }));
    await waitFor(() => {
      expect(screen.getByText(en.guided.appsStep.title)).toBeInTheDocument();
    });
    expect(screen.queryByText(en.guided.appsStep.offlineTitle)).toBeNull();

    // Advance to Step 3: Take Your Recipe (QR + Copy Link, zero passwords)
    await user.click(screen.getByRole("button", { name: en.guided.shell.nextBtn }));
    await waitFor(() => {
      expect(screen.getByText(en.guided.setupStep.webHandoffTitle)).toBeInTheDocument();
    });
    expect(screen.getByTestId("web-mobile-handoff")).toBeInTheDocument();
    expect(screen.queryByLabelText(/Login password/i)).toBeNull();
  });

  it("toggles Light/Dark theme on document root, preserves theme/lang on reset, and supports 1-click GitHub recovery in Guided Step 4", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({
      uiModePreference: "guided",
      themePreference: "light",
      resolvedTheme: "light",
      uiLang: "zh-CN",
      uiLangTouched: true,
      t: zhCN,
    });
    render(<App />);

    // Switch theme to Dark via ThemeToggle radio button
    await user.click(screen.getByRole("radio", { name: zhCN.guided.theme.dark }));
    expect(useEnvStore.getState().themePreference).toBe("dark");
    expect(document.documentElement.dataset.theme).toBe("dark");

    // Switch back to Light
    await user.click(screen.getByRole("radio", { name: zhCN.guided.theme.light }));
    expect(useEnvStore.getState().themePreference).toBe("light");
    expect(document.documentElement.dataset.theme).toBe("light");

    // Resetting saved preferences preserves language, theme, and uiMode
    useIntentStore.setState({ distroId: "fedora-kde-45" });
    useIntentStore.getState().resetSavedPreferences();
    expect(useIntentStore.getState().distroId).toBe("ubuntu-26.04-lts-desktop");
    expect(useEnvStore.getState().uiLang).toBe("zh-CN");
    expect(useEnvStore.getState().themePreference).toBe("light");
    expect(useEnvStore.getState().uiModePreference).toBe("guided");

    // Guided Step 4 GitHub timeout error renders 1-click GitHub accelerator button
    cleanup();
    useBuildStore.setState({
      building: false,
      buildError:
        "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS.minisig unavailable: operation timed out",
    });
    render(<GuidedSetupAndStartStep />);
    expect(screen.getByText(zhCN.guided.setupStep.githubQuickFixTitle)).toBeInTheDocument();
    await user.click(
      screen.getByRole("button", {
        name: `${zhCN.guided.setupStep.githubQuickFixBtn} https://gh-proxy.org`,
      }),
    );
    expect(useIntentStore.getState().githubMirror).toBe("https://gh-proxy.org");
    expect(useBuildStore.getState().buildError).toBeNull();
  });

  it("enforces Article II physical USB erase confirmation modal with warning/danger styling in Guided Step 4", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({ uiModePreference: "guided", guidedStep: 3 });
    useIntentStore.setState({
      displayName: "Sam",
      username: "sam",
      plainPassword: "password123",
      confirmPassword: "password123",
      hostname: "sam-pc",
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: "\\\\.\\PhysicalDrive2",
        bundle_offline_packages: false,
      },
    });
    useHardwareStore.setState({
      usbDisks: [
        {
          disk_number: 2,
          disk_id: "\\\\.\\PhysicalDrive2",
          model: "Samsung BAR Plus",
          serial: "SB999",
          size_bytes: 64_000_000_000,
          bus: "usb",
          removable: true,
          is_system_disk: false,
          volumes: [{ mount_point: "F:\\", label: "LINUX_USB", fs_type: "FAT32" }],
        },
      ],
    });

    render(<GuidedSetupAndStartStep />);
    await user.click(screen.getByRole("button", { name: en.step4.startFlash }));

    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveTextContent(/F: LINUX_USB \(FAT32\)/);
    const confirmBtn = within(dialog).getByRole("button", {
      name: en.flashExtras.usbEraseConfirmBtn,
    });
    expect(confirmBtn.className).not.toContain("bg-accent-solid");
    expect(confirmBtn.className).not.toContain("bg-emerald-");
    expect(confirmBtn.className).toContain("bg-warning-solid");
  });

  it("enforces zero dark-only hardcoded color classes across all component files (dual-theme static hygiene)", () => {
    const componentsRoot = path.resolve(process.cwd(), "src/components");
    const forbiddenPattern =
      /\b(?:text-(?:emerald|amber|rose|sky|zinc)-[1234]00|bg-(?:emerald|amber|rose|sky|zinc)-|border-(?:emerald|amber|rose|sky|zinc)-|bg-white\/\[|border-white\/\[|bg-black\/)/;

    const collectTsx = (dir: string): string[] => {
      const entries = fs.readdirSync(dir, { withFileTypes: true });
      const files: string[] = [];
      for (const entry of entries) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          files.push(...collectTsx(full));
        } else if (entry.name.endsWith(".tsx")) {
          files.push(full);
        }
      }
      return files;
    };

    const violations: string[] = [];
    for (const file of collectTsx(componentsRoot)) {
      const content = fs.readFileSync(file, "utf8");
      const lines = content.split("\n");
      lines.forEach((line, idx) => {
        const match = line.match(forbiddenPattern);
        if (match) {
          violations.push(
            `${path.relative(componentsRoot, file)}:${idx + 1}: ${match[0]}`,
          );
        }
      });
    }

    expect(violations).toEqual([]);
  });

  it("deduplicates Flathub apps covered by curated immutable_installer, strips IME jargon in Guided Purpose, and avoids duplicate mobile QR-too-large text", () => {
    // 1. Flathub search returns com.google.Chrome -> must deduplicate against curated chrome
    useHardwareStore.setState({
      flathubQuery: "",
      flathubCategory: "all",
      flathubResults: [
        {
          app_id: "com.google.Chrome",
          name: "Google Chrome",
          summary: "The web browser from Google",
          icon_url: "https://dl.flathub.org/repo/appstream/x86_64/icons/128x128/com.google.Chrome.png",
          category: "Network",
          developer: "Google",
          verified: false,
        },
      ],
    });
    render(<GuidedAppsStep />);
    expect(screen.getAllByRole("checkbox", { name: /Google Chrome/i })).toHaveLength(1);
    expect(screen.queryByText("The web browser from Google")).toBeNull();
    cleanup();

    render(<PanelApps />);
    expect(screen.queryByText("The web browser from Google")).toBeNull();
    expect(
      screen.getByText(/Google's web browser/i),
    ).toBeInTheDocument();
    cleanup();

    // 2. Guided Purpose summary chip strips technical "(Ubuntu IBus / Fedora Fcitx 5)" parenthetical
    useEnvStore.setState({
      uiLang: "zh-CN",
      uiLangTouched: true,
      t: zhCN,
    });
    useIntentStore.setState((s) => ({
      experience: { ...s.experience, ime_preset: "pinyin" },
    }));
    render(<GuidedPurposeStep />);
    const summaryCard = screen.getByTestId("guided-recommendation-card");
    expect(summaryCard.textContent).toContain("简体中文 — 拼音输入法");
    expect(summaryCard.textContent).not.toContain("IBus");
    expect(summaryCard.textContent).not.toContain("Fcitx");
    cleanup();

    // 3. Mobile Web Handoff does not duplicate webRecipeQrTooLarge when QR exceeds capacity
    useEnvStore.setState({
      appMode: "web",
      isTauri: false,
      uiLang: "en",
      t: en,
    });
    const hugeFlatpaks = Array.from({ length: 45 }, (_, i) => `org.example.LongAppIdentifier${i}.Desktop`);
    useIntentStore.setState((s) => ({
      software: { ...s.software, flatpak_ids: hugeFlatpaks },
    }));
    render(<GuidedWebHandoffStep />);
    const mobileSection = screen.getByTestId("web-mobile-handoff");
    expect(within(mobileSection).getAllByText(en.studio.webRecipeQrTooLarge)).toHaveLength(1);
  });

  it("does not bypass WelcomeChoiceScreen on unrelated ?user= / ?filter= query parameters", () => {
    window.history.replaceState(null, "", "/?user=alice&filter=gaming");
    useEnvStore.setState({
      appMode: "web",
      isTauri: false,
      uiModePreference: null,
      hasStartupRecipeLink: false,
    });

    render(<App />);
    expect(screen.getByTestId("welcome-choose-guided")).toBeInTheDocument();
  });

  it("opens Article II USB erase modal on State B retry in both Guided and Expert modes, includes isArmed warning, and wires 1-click GitHub recovery retry", async () => {
    const user = userEvent.setup();
    const readyUsb = {
      disk_number: 2,
      disk_id: "\\\\.\\PhysicalDrive2",
      model: "Samsung Portable SSD T7",
      serial: "S7788",
      size_bytes: 500_000_000_000,
      bus: "usb",
      removable: true,
      is_system_disk: false,
      volumes: [{ mount_point: "E:\\", label: "SSD_T7", fs_type: "exFAT" }],
    };
    useEnvStore.setState({ uiModePreference: "guided", guidedStep: 3 });
    useIntentStore.setState({
      displayName: "Sam",
      username: "sam",
      plainPassword: "password123",
      confirmPassword: "password123",
      hostname: "sam-pc",
      safetyMode: "full_wipe_unattended",
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: readyUsb.disk_id,
        bundle_offline_packages: false,
      },
    });
    useHardwareStore.setState({ usbDisks: [readyUsb] });
    useBuildStore.setState({
      building: false,
      pipelineEvents: [],
      buildError:
        "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS.minisig unavailable: operation timed out",
    });

    // 1. Guided Step 4 State B: no misleading "Building Boot Media..." label, no raw FAT32/ISO9660 jargon in header
    render(<GuidedSetupAndStartStep />);
    expect(screen.queryByText(en.step4.building)).toBeNull();
    expect(screen.queryByText(/ISO 9660/i)).toBeNull();

    // Clicking Retry in State B opens the Article II erase confirmation modal WITH isArmed Full-Wipe extra warning
    await user.click(screen.getByRole("button", { name: en.step4.startFlash }));
    const guidedDialog = screen.getByRole("dialog");
    expect(guidedDialog).toHaveTextContent(en.v05.flash.usbEraseArmedExtraTitle);
    await user.click(within(guidedDialog).getByRole("button", { name: en.step4.cancel }));
    expect(screen.queryByRole("dialog")).toBeNull();

    // Clicking 1-click GitHub mirror preset when ready sets mirror, clears error, and opens erase confirmation modal
    await user.click(
      screen.getByRole("button", {
        name: `${en.guided.setupStep.githubQuickFixBtn} https://gh-proxy.org`,
      }),
    );
    expect(useIntentStore.getState().githubMirror).toBe("https://gh-proxy.org");
    expect(useBuildStore.getState().buildError).toBeNull();
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    cleanup();

    // 2. Expert PanelFlash State B: clicking Retry ALSO opens the Article II erase confirmation modal
    useBuildStore.setState({
      building: false,
      pipelineEvents: [],
      buildError: "simulated write timeout",
    });
    render(<PanelFlash />);
    expect(screen.queryByText(en.step4.building)).toBeNull();
    await user.click(
      screen.getByRole("button", { name: en.flashExtras.startFlashArmed }),
    );
    expect(screen.getByRole("dialog")).toHaveTextContent(
      en.v05.flash.usbEraseArmedExtraTitle,
    );
  });

  it("handles GuidedPurposeStep manual distro override, collapsible custom drawer, jargon-free IME dropdown, Web CN region apps, and manual app preservation", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({
      appMode: "web",
      isTauri: false,
      uiModePreference: "guided",
      guidedStep: 0,
      guidedPurpose: null,
    });
    render(<GuidedPurposeStep />);

    // 1. Pick Gaming -> fine-tune to Fedora KDE -> reason switches to customChoice (no contradictory Bazzite copy)
    await user.click(screen.getByTestId("guided-purpose-gaming"));
    expect(screen.getByTestId("guided-recommendation-card")).toHaveTextContent(
      en.guided.purposeStep.reasons.gamingAmdIntel,
    );
    await user.click(
      screen.getByRole("button", { name: en.guided.purposeStep.tuneToggleOpen }),
    );
    await user.click(
      screen.getByRole("radio", { name: /Fedora KDE Plasma Desktop 45/i }),
    );
    expect(screen.getByTestId("guided-recommendation-card")).toHaveTextContent(
      en.guided.purposeStep.reasons.customChoice,
    );

    // 2. Guided LocalizationInputCard IME dropdown strips IBus/Fcitx jargon while preserving "(Latin / European keyboards)"
    const locRender = render(<LocalizationInputCard isTauri={true} guided compact />);
    const imeSelect = within(locRender.container).getByLabelText(
      en.guided.purposeStep.summaryImePrefix.replace(/[:：]\s*$/, ""),
    );
    expect(imeSelect.textContent).not.toContain("IBus");
    expect(imeSelect.textContent).not.toContain("Fcitx");
    expect(imeSelect.textContent).toContain("Latin / European keyboards");
    locRender.unmount();

    // 3. Pick Custom -> toggle button can actually collapse the fine-tune drawer (no dead button)
    await user.click(screen.getByTestId("guided-purpose-custom"));
    const hideBtn = screen.getByRole("button", {
      name: en.guided.purposeStep.tuneToggleClose,
    });
    await user.click(hideBtn);
    expect(
      screen.getByRole("button", { name: en.guided.purposeStep.tuneToggleOpen }),
    ).toBeInTheDocument();

    // 4. Switching region to CN keeps IME untouched, and picking Everyday populates cn_daily apps (WeChat/QQ)
    useIntentStore.getState().switchRegion("cn");
    expect(useIntentStore.getState().experience.ime_preset).toBe("none");
    await user.click(screen.getByTestId("guided-purpose-everyday"));
    expect(useIntentStore.getState().software.curated_ids).toContain("wechat");
    expect(useIntentStore.getState().software.flatpak_ids).toContain("com.qq.QQ");

    // 5. Manually adding an app then switching Purpose preserves the user's manual selection
    useIntentStore.getState().toggleFlatpakApp("md.obsidian.Obsidian");
    await user.click(screen.getByTestId("guided-purpose-gaming"));
    expect(useIntentStore.getState().software.flatpak_ids).toContain(
      "md.obsidian.Obsidian",
    );
    expect(useIntentStore.getState().software.curated_ids).toContain("steam");

    // 6. Applying a recipe clears stale guidedPurpose so GuidedPurposeStep syncs to the imported recipe
    useIntentStore.getState().applyRecipe({
      schema_version: 1,
      distro_id: "fedora-kde-45",
      include_live_entry: true,
      region_profile: "global",
      experience: {
        ime_preset: "none",
        cjk_font_tuning: false,
        auto_gpu_driver: false,
        multimedia_codecs: false,
        gaming_ready: false,
        windows_like_desktop: true,
        dev_toolchain: true,
      },
      software: { preset_ids: [], curated_ids: ["vscode"], flatpak_ids: [] },
    });
    expect(useEnvStore.getState().guidedPurpose).toBeNull();
    await waitFor(() => {
      expect(screen.getByTestId("guided-purpose-dev")).toHaveAttribute(
        "aria-checked",
        "true",
      );
    });
    expect(
      screen.queryByText(en.guided.purposeStep.summaryDriversCodecs),
    ).toBeNull();
  });

  it("redirects Expert-only validation errors from Guided Step 4 to Expert Workbench and hides technical partition summary in Guided Step 4", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({ uiModePreference: "guided", guidedStep: 3 });
    useIntentStore.setState({
      displayName: "Sam",
      username: "sam",
      plainPassword: "password123",
      confirmPassword: "password123",
      hostname: "sam-pc",
      sshKeysInput: "not-a-valid-ssh-key",
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: "\\\\.\\PhysicalDrive2",
        bundle_offline_packages: false,
      },
    });
    const usbList = [
      {
        disk_number: 2,
        disk_id: "\\\\.\\PhysicalDrive2",
        model: "SanDisk Extreme",
        serial: "SD123",
        size_bytes: 64_000_000_000,
        bus: "usb" as const,
        removable: true,
        is_system_disk: false,
      },
    ];
    vi.mocked(gflApi.listUsbDisks).mockResolvedValueOnce(usbList);
    useHardwareStore.setState({ usbDisks: usbList });

    render(<App />);
    await waitFor(() => {
      expect(screen.getByText(en.guided.setupStep.title)).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(
        screen.getByText(en.v05.flash.topologyToggleTitle),
      ).toBeInTheDocument();
    });

    // Collapsed partition disclosure in Guided Step 4 hides raw GPT/ESP/ISO9660 technical summary
    expect(screen.queryByText(en.step4.layoutDualEsp)).toBeNull();

    // Clicking Fix on the Expert-only SSH key issue seamlessly switches to Expert Workbench on Account
    const fixBtn = screen.getByRole("button", {
      name: new RegExp(en.flashExtras.readinessFixAction, "i"),
    });
    await user.click(fixBtn);
    await waitFor(() => {
      expect(useEnvStore.getState().uiModePreference).toBe("expert");
      expect(useIntentStore.getState().section).toBe("account");
    });
  });

  it("stacks Guided Step 3 search & wrapping category tabs cleanly and uses jargon-free Guided Step 4 passwordHint across all 4 locales", async () => {
    const user = userEvent.setup();

    // 1. Guided Step 3: stacked full-width search row + wrapping tablist (no narrow sm:w-60 / overflow-x-auto squeeze)
    render(<GuidedAppsStep />);
    const searchInput = screen.getByPlaceholderText(
      en.guided.appsStep.searchPlaceholder,
    );
    const searchWrapper = searchInput.parentElement!;
    const controlsContainer = searchWrapper.parentElement!;
    const tablist = screen.getByRole("tablist", {
      name: en.guided.appsStep.title,
    });

    expect(controlsContainer.className).toContain("flex-col");
    expect(controlsContainer.className).not.toContain("sm:flex-row");
    expect(searchWrapper.className).toContain("w-full");
    expect(searchWrapper.className).not.toContain("sm:w-60");
    expect(searchInput.className).toContain("gfl-touch-target");
    expect(searchInput.className).toContain("pr-3");
    expect(searchInput.className).not.toContain("pr-9");
    expect(tablist.className).toContain("flex-wrap");
    expect(tablist.className).not.toContain("flex-nowrap");
    expect(tablist.closest(".overflow-x-auto")).toBeNull();
    for (const tab of screen.getAllByRole("tab")) {
      expect(tab.className).toContain("border-transparent");
    }

    // Filtering reserves coarse-pointer space for the clear button and clearing resets padding
    await user.type(searchInput, "Chrome");
    expect(searchInput.className).toContain("pr-9");
    expect(searchInput.className).toContain("pointer-coarse:pr-11");
    const clearBtn = screen.getByRole("button", {
      name: en.v05.apps.clearSearchLabel,
    });
    expect(clearBtn).toBeInTheDocument();
    expect(clearBtn.className).toContain("pointer-coarse:right-0");
    await user.click(clearBtn);
    expect(searchInput).toHaveValue("");
    expect(searchInput.className).toContain("pr-3");
    cleanup();

    // 2. Guided Step 4: plain-language passwordHint across all 4 locales (zero `sudo` jargon)
    const locales = [
      { lang: "en" as const, dict: en },
      { lang: "zh-CN" as const, dict: zhCN },
      { lang: "ja-JP" as const, dict: jaJP },
      { lang: "ko-KR" as const, dict: koKR },
    ];
    for (const { lang, dict } of locales) {
      expect(dict.guided.setupStep.passwordHint.trim().length).toBeGreaterThan(0);
      expect(dict.guided.setupStep.passwordHint).not.toMatch(/sudo/i);

      useEnvStore.setState({ uiLang: lang, uiLangTouched: true, t: dict });
      useIntentStore.setState({
        plainPassword: "",
        confirmPassword: "",
        touchedFields: {},
      });
      render(<GuidedSetupAndStartStep />);

      const pwdInput = screen.getByLabelText(
        new RegExp(dict.step2.password.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")),
      );
      expect(
        screen.getByText(dict.guided.setupStep.passwordHint),
      ).toBeInTheDocument();
      expect(screen.queryByText(/sudo/i)).toBeNull();

      // Short (< 4 char) password error replaces hint and contains zero `sudo` jargon
      await user.type(pwdInput, "ab");
      await user.tab();
      expect(screen.getByRole("alert")).toHaveTextContent(
        dict.step2.validation.passwordShort,
      );
      expect(
        screen.queryByText(dict.guided.setupStep.passwordHint),
      ).toBeNull();
      expect(screen.queryByText(/sudo/i)).toBeNull();

      // Typing a valid 4+ char password clears both error and hint
      await user.type(pwdInput, "cd");
      expect(screen.queryByRole("alert")).toBeNull();
      expect(
        screen.queryByText(dict.guided.setupStep.passwordHint),
      ).toBeNull();
      cleanup();
    }
  });

  it("renders DualBootChecklist, DotfilesTrustBanner, Timezone fallback, 8GB Bazzite USB rejection, and Diagnostics tab", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({
      isTauri: true,
      uiLang: "en",
      uiLangTouched: true,
      t: en,
      catalog: BUNDLED_CATALOG,
      hostInfo: {
        os_locale: "en-US",
        posix_locale: "en_US.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "cn",
        host_os: "windows",
        supports_usb_flashing: true,
        supports_wifi_import: true,
      },
      hostPreflight: {
        firmware: "uefi",
        secure_boot: true,
        gpus: [{ vendor_id: "0x10de", vendor: "nvidia", name: "RTX 4070" }],
        intel_rst_vmd_active: true,
        fast_startup_enabled: true,
        bitlocker_active: true,
        ram_bytes: 16 * 1024 * 1024 * 1024,
        system_disk_free_bytes: 120 * 1024 * 1024 * 1024,
        system_disk_unallocated_bytes: 10 * 1024 * 1024 * 1024,
        advisories: [
          {
            code: "bit_locker_enabled",
            severity: "warning",
            title: "BitLocker Enabled",
            detail: "Back up your recovery key.",
            recommended_distro_id: null,
          },
          {
            code: "intel_rst_vmd_active",
            severity: "warning",
            title: "Intel VMD Active",
            detail: "Switch to AHCI.",
            recommended_distro_id: null,
          },
          {
            code: "fast_startup_enabled",
            severity: "warning",
            title: "Fast Startup Enabled",
            detail: "Turn off fast startup.",
            recommended_distro_id: null,
          },
          {
            code: "low_unallocated_disk_space",
            severity: "warning",
            title: "Low Unallocated Space",
            detail: "Shrink C: drive.",
            recommended_distro_id: null,
          },
          {
            code: "nvidia_secure_boot",
            severity: "warning",
            title: "Fedora NVIDIA Secure Boot MOK",
            detail: "Enroll MOK after install.",
            recommended_distro_id: "ubuntu-26.04-lts-desktop",
          },
        ],
      },
      availableUpdate: {
        current_version: "1.0.0-rc.1",
        latest_version: "1.0.0",
        release_url: "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0",
        published_at: "2026-12-20T00:00:00Z",
        prerelease: false,
      },
      updateBannerDismissed: false,
    });
    useHardwareStore.setState({
      usbDisks: [
        {
          disk_number: 1,
          disk_id: "\\\\.\\PhysicalDrive1",
          model: "Tiny 8GB USB",
          serial: "USB8G",
          size_bytes: 8_000_000_000,
          bus: "usb",
          removable: true,
          is_system_disk: false,
          is_ssd_like: false,
        },
      ],
    });
    useIntentStore.setState({
      distroId: "bazzite-nvidia",
      displayName: "Gamer",
      username: "gamer",
      plainPassword: "password123",
      confirmPassword: "password123",
      hostname: "gamer-pc",
      localization: {
        locale: "zh_CN.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "cn",
      },
      pendingRecipeDotfilesRepo: "https://github.com/example/dotfiles.git",
      allowPendingRecipeDotfiles: false,
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: "\\\\.\\PhysicalDrive1",
        bundle_offline_packages: false,
      },
    });

    // 1. Guided Step 4 shows DualBootChecklist, This PC / Another PC scope toggle, DotfilesTrustBanner, 8GB Bazzite block
    render(<GuidedSetupAndStartStep />);
    expect(screen.getByTestId("dualboot-preflight-checklist")).toBeInTheDocument();
    expect(screen.getByText("BitLocker Enabled")).toBeInTheDocument();
    expect(screen.getByText("Intel VMD Active")).toBeInTheDocument();
    expect(screen.getByText("Fedora NVIDIA Secure Boot MOK")).toBeInTheDocument();
    expect(screen.getByTestId("dotfiles-trust-banner")).toBeInTheDocument();
    expect(screen.getByText("https://github.com/example/dotfiles.git")).toBeInTheDocument();
    expect(
      screen.getAllByText(en.flashExtras.readinessMsgs.usbDiskTooSmall).length,
    ).toBeGreaterThan(0);

    // P1-23: Switching to "Another PC" in Guided Step 4 hides host-only BitLocker/VMD checklist.
    await user.click(
      screen.getByRole("radio", { name: en.v05.flash.targetScopeOtherPc }),
    );
    expect(screen.queryByTestId("dualboot-preflight-checklist")).toBeNull();
    expect(screen.getByText(en.v05.flash.targetScopeOtherPcNote)).toBeInTheDocument();
    await user.click(
      screen.getByRole("radio", { name: en.v05.flash.targetScopeThisPc }),
    );
    expect(screen.getByTestId("dualboot-preflight-checklist")).toBeInTheDocument();

    // P1-22 & P2-05: Importing an English recipe preserves CJK recipient's IME & font tuning,
    // and switching target_disk_id clears stale benchmarkError from the previous drive.
    useIntentStore.setState((s) => ({
      experience: { ...s.experience, ime_preset: "pinyin", cjk_font_tuning: true },
    }));
    useIntentStore.getState().applyRecipe({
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
        windows_like_desktop: false,
      },
      software: { preset_ids: [], curated_ids: ["firefox"], flatpak_ids: [] },
    });
    expect(useIntentStore.getState().experience.ime_preset).toBe("pinyin");
    expect(useIntentStore.getState().experience.cjk_font_tuning).toBe(true);

    useHardwareStore.getState().setBenchmarkError("Disk A failed speed gate");
    useIntentStore.getState().setOutput({ target_disk_id: "\\\\.\\PhysicalDrive2" });
    expect(useHardwareStore.getState().benchmarkError).toBeNull();
    // Restore bazzite-nvidia state for the subsequent GuidedPurposeStep assertions.
    useIntentStore.setState({ distroId: "bazzite-nvidia" });

    // Verify timezone search inside LocalizationInputCard keeps selected timezone option
    cleanup();
    render(<LocalizationInputCard isTauri={true} compact={false} />);
    const tzSearch = screen.getByLabelText(en.v05.account.timezoneSearchPlaceholder);
    await user.type(tzSearch, "Tokyo");
    const tzSelect = document.getElementById("gfl-input-timezone") as HTMLSelectElement;
    expect(tzSelect.value).toBe("Asia/Shanghai");
    cleanup();

    // 2. Guided Purpose hides taskbar toggle on Fedora/Bazzite and shows CN Bazzite mirror hint
    render(<GuidedPurposeStep />);
    expect(screen.getByTestId("guided-bazzite-cn-hint")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: en.guided.purposeStep.tuneToggleOpen }));
    expect(document.getElementById("gfl-guided-desktop-style")).toBeNull();
    cleanup();

    // 3. WelcomeChoiceScreen shows prominent Import Recipe button and AppUpdateBanner
    render(<WelcomeChoiceScreen />);
    expect(screen.getByTestId("welcome-import-recipe")).toBeInTheDocument();
    expect(screen.getByTestId("app-update-banner")).toHaveTextContent("v1.0.0");
    await user.click(
      screen.getByRole("link", { name: en.v05.updateBanner.viewReleaseBtn }),
    );
    expect(gflApi.openReleasePage).toHaveBeenCalledWith(
      "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0",
    );
    await user.click(screen.getByRole("button", { name: en.v05.updateBanner.dismissLabel }));
    expect(screen.queryByTestId("app-update-banner")).toBeNull();
    cleanup();

    // Untrusted release URLs (foreign host or percent-encoded traversal) hide AppUpdateBanner
    for (const badUrl of [
      "https://evil.example/releases/tag/v9.9.9",
      "https://github.com/BeingNoAbility/GoForLinux/releases/%2e%2e/%2e%2e/Attacker/Malware",
    ]) {
      useEnvStore.setState({
        availableUpdate: {
          current_version: "1.0.0-rc.1",
          latest_version: "9.9.9",
          release_url: badUrl,
          published_at: null,
          prerelease: false,
        },
        updateBannerDismissed: false,
      });
      render(<WelcomeChoiceScreen />);
      expect(screen.queryByTestId("app-update-banner")).toBeNull();
      cleanup();
    }

    // 4. WebWorkshopHandoffPanel renders OS trust tip (SmartScreen/xattr) outside collapsed Disclosure
    useEnvStore.setState({ isTauri: false, webDownloadOs: "macos" });
    render(<GuidedWebHandoffStep />);
    expect(screen.getByTestId("web-os-trust-tip")).toHaveTextContent("xattr -cr");
    cleanup();

    // 5. ToolsModal Diagnostics & Logs tab displays redacted tail and exports bundle
    useEnvStore.setState({ isTauri: true });
    render(<ToolsModal open onClose={() => {}} initialTab="diagnostics" />);
    await waitFor(() =>
      expect(screen.getByTestId("diagnostics-log-tail")).toHaveTextContent(
        "http://***:***@127.0.0.1:7890",
      ),
    );
    await user.click(screen.getByTestId("export-diagnostics-btn"));
    await waitFor(() =>
      expect(screen.getByTestId("diagnostics-export-success")).toHaveTextContent(
        "/tmp/goforlinux-diagnostics.json",
      ),
    );
  });

  it("shows EnvironmentBar deviation warning + 1-click host restore, keeps Expert DOM IDs unique, opens in-place modal for env validation errors, and never blocks Web export on Desktop-only fields", async () => {
    const user = userEvent.setup();

    // 1. Desktop Guided: switching region to JP shows semantic deviation badge & restores PC defaults cleanly
    useEnvStore.setState({
      uiModePreference: "guided",
      guidedStep: 0,
      hostInfo: {
        os_locale: "zh-CN",
        posix_locale: "zh_CN.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "cn",
        host_os: "windows",
        supports_usb_flashing: true,
        supports_wifi_import: true,
      },
    });
    vi.mocked(gflApi.getHostDefaults).mockResolvedValue({
      os_locale: "zh-CN",
      posix_locale: "zh_CN.UTF-8",
      timezone: "Asia/Shanghai",
      keyboard_layout: "us",
      keyboard_variant: null,
      region_profile: "cn",
      host_os: "windows",
      supports_usb_flashing: true,
      supports_wifi_import: true,
    });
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
      useMirrors: false,
    });
    render(<App />);
    expect(screen.queryByTestId("env-modified-badge")).toBeNull();

    useIntentStore.getState().switchRegion("jp");
    await waitFor(() => {
      expect(screen.getByTestId("env-modified-badge")).toBeInTheDocument();
    });
    expect(useIntentStore.getState().localization.locale).toBe("zh_CN.UTF-8");
    expect(useIntentStore.getState().experience.ime_preset).toBe("pinyin");
    expect(useIntentStore.getState().localization.keyboard_layout).toBe("us");

    await user.click(screen.getByTestId("env-reset-host-btn"));
    expect(useIntentStore.getState().localization.region_profile).toBe("cn");
    expect(screen.queryByTestId("env-modified-badge")).toBeNull();

    // 2. Guided Step 4: invalid `no_proxy` while `proxy.mode === "none"` opens EnvironmentBar modal IN PLACE without kicking user off Step 4
    useEnvStore.setState({ guidedStep: 3 });
    useIntentStore.setState({
      displayName: "Alex",
      username: "alex",
      plainPassword: "password123",
      confirmPassword: "password123",
      hostname: "alex-pc",
      proxy: {
        mode: "none",
        http_url: null,
        https_url: null,
        no_proxy: "bad host with spaces",
        apply_to_target: false,
      },
      submitAttempted: true,
    });
    await waitFor(() => {
      expect(screen.getByText(en.guided.setupStep.title)).toBeInTheDocument();
    });
    const noProxyFixBtn = screen.getByRole("button", {
      name: new RegExp(
        `${en.step2.validation.noProxyInvalid.slice(0, 14)}.*${en.flashExtras.readinessFixAction}`,
        "i",
      ),
    });
    await user.click(noProxyFixBtn);
    await waitFor(() => {
      expect(
        screen.getByRole("dialog", { name: en.envBar.modalTitle }),
      ).toBeInTheDocument();
    });
    expect(useEnvStore.getState().guidedStep).toBe(3);
    expect(document.getElementById("gfl-input-no-proxy")).toBeInTheDocument();
    // Close modal and verify Linux To Go collapsed image bar still exposes 1-click GitHub mirror shortcut
    useEnvStore.getState().closeEnvModal();
    useIntentStore.setState((s) => ({
      output: { ...s.output, mode: "linux_to_go" },
    }));
    const togoGhBtn = await screen.findByTestId("guided-togo-github-mirror-btn");
    await user.click(togoGhBtn);
    await waitFor(() => {
      expect(
        screen.getByRole("dialog", { name: en.envBar.modalTitle }),
      ).toBeInTheDocument();
      expect(document.getElementById("gfl-input-github-mirror")).toBeInTheDocument();
    });
    cleanup();

    // 3. Desktop Expert mode: zero duplicate DOM IDs across every tab and quick-jump buttons navigate cleanly
    useEnvStore.setState({
      uiModePreference: "expert",
      envModalOpen: false,
    });
    useIntentStore.setState({
      section: "system",
      proxy: { mode: "none", http_url: null, https_url: null, no_proxy: "localhost", apply_to_target: false },
    });
    render(<App />);
    for (const sec of ["system", "apps", "account", "flash"] as const) {
      useIntentStore.setState({ section: sec });
      await waitFor(() => {
        const ids = Array.from(document.querySelectorAll("[id]")).map(
          (el) => el.id,
        );
        const dupes = ids.filter((id, i) => ids.indexOf(id) !== i);
        expect(dupes, `duplicate DOM ids in section=${sec}`).toEqual([]);
      });
    }
    await user.click(screen.getByTestId("env-bar-jump-network"));
    expect(useIntentStore.getState().section).toBe("account");
    expect(useIntentStore.getState().pendingFocusDomId).toBe("gfl-select-region");
    cleanup();

    // 4. Web Expert mode: Desktop-only invalid timezone/keyboard_variant MUST NOT block Web recipe readiness
    useEnvStore.setState({
      appMode: "web",
      isTauri: false,
      uiModePreference: "expert",
    });
    useIntentStore.setState({
      section: "system",
      localization: {
        locale: "en_US.UTF-8",
        timezone: "NOT A VALID TZ",
        keyboard_layout: "us",
        keyboard_variant: "BAD VARIANT!!!",
        region_profile: "global",
      },
      submitAttempted: true,
    });
    render(<App />);
    expect(
      screen.getByText(en.workbench.status.webWorkshopReady),
    ).toBeInTheDocument();
  });

  it("uses non-nested inline reset confirmation in EnvironmentBar, restores modal trigger focus, and atomically locks EnvironmentBar + DownloadNetworkCard controls when isBusy", async () => {
    const user = userEvent.setup();

    // 1. Guided EnvironmentBar: inline two-step reset confirmation (strictly 1 Radix dialog, never nested)
    useEnvStore.setState({
      appMode: "desktop",
      isTauri: true,
      uiModePreference: "guided",
      envModalOpen: false,
      envModalFocusDomId: null,
      hostInfo: {
        os_locale: "zh-CN",
        posix_locale: "zh_CN.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "cn",
        host_os: "windows",
        supports_usb_flashing: true,
        supports_wifi_import: true,
      },
    });
    useIntentStore.setState({
      distroId: "bazzite-kde",
      localization: {
        locale: "zh_CN.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "jp",
      },
    });

    render(<EnvironmentBar mode="guided" />);
    const adjustBtn = screen.getByTestId("env-bar-adjust-btn");
    await user.click(adjustBtn);
    expect(screen.getAllByRole("dialog")).toHaveLength(1);

    // Entering reset confirmation stays inside the single dialog (zero nested Radix modals),
    // links description via aria-describedby, and focuses Cancel
    await user.click(screen.getByTestId("env-reset-all-btn"));
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    const confirmRegion = screen.getByTestId("env-reset-all-confirm");
    expect(confirmRegion).toHaveAttribute(
      "aria-describedby",
      "gfl-env-reset-all-body",
    );
    expect(confirmRegion).toHaveTextContent(en.studio.resetModalTitle);
    expect(confirmRegion).toHaveTextContent(en.studio.resetModalBody);
    const cancelBtn = within(confirmRegion).getByRole("button", {
      name: en.step4.cancel,
    });
    expect(cancelBtn).toHaveFocus();

    // Cancelling keeps the Environment modal open, restores focus to trigger, and preserves preferences
    await user.click(cancelBtn);
    expect(screen.queryByTestId("env-reset-all-confirm")).toBeNull();
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    expect(screen.getByTestId("env-reset-all-btn")).toHaveFocus();
    expect(useIntentStore.getState().distroId).toBe("bazzite-kde");

    // Pressing Escape while confirmation is open dismisses modal WITHOUT resetting, clears stale state,
    // and restores keyboard focus back to the trigger button
    await user.click(screen.getByTestId("env-reset-all-btn"));
    expect(screen.getByTestId("env-reset-all-confirm")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useIntentStore.getState().distroId).toBe("bazzite-kde");
    await waitFor(() => {
      expect(adjustBtn).toHaveFocus();
    });

    // Closing via X while confirmation is open also clears stale state without resetting
    await user.click(adjustBtn);
    expect(screen.queryByTestId("env-reset-all-confirm")).toBeNull();
    await user.click(screen.getByTestId("env-reset-all-btn"));
    await user.click(screen.getByRole("button", { name: en.recipes.close }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useIntentStore.getState().distroId).toBe("bazzite-kde");
    await waitFor(() => {
      expect(adjustBtn).toHaveFocus();
    });

    // While modal is open and isBusy becomes true (via restoringUsb), lockClose blocks Escape and modal controls lock
    await user.click(adjustBtn);
    expect(screen.queryByTestId("env-reset-all-confirm")).toBeNull();
    useBuildStore.setState({ restoringUsb: true });
    await waitFor(() => {
      expect(screen.getByTestId("env-reset-all-btn")).toBeDisabled();
      expect(
        screen.getByRole("button", { name: en.recipes.close }),
      ).toBeDisabled();
      expect(
        screen.getByRole("button", { name: en.guided.setupStep.regionDoneBtn }),
      ).toBeDisabled();
    });
    await user.keyboard("{Escape}");
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    useBuildStore.setState({ restoringUsb: false });
    await waitFor(() => {
      expect(screen.getByTestId("env-reset-all-btn")).not.toBeDisabled();
    });

    // Confirming resets preferences, closes dialog, and restores focus to adjust trigger
    await user.click(screen.getByTestId("env-reset-all-btn"));
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    await user.click(
      within(screen.getByTestId("env-reset-all-confirm")).getByRole("button", {
        name: en.studio.resetModalConfirm,
      }),
    );
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useIntentStore.getState().distroId).toBe("ubuntu-26.04-lts-desktop");
    expect(useIntentStore.getState().localization.region_profile).toBe("cn");
    await waitFor(() => {
      expect(adjustBtn).toHaveFocus();
    });
    cleanup();

    // 1b. Web Guided EnvironmentBar: single-dialog inline reset confirmation works without Desktop hostInfo
    useEnvStore.setState({
      appMode: "web",
      isTauri: false,
      uiModePreference: "guided",
      hostInfo: null,
      envModalOpen: false,
    });
    useIntentStore.setState({
      distroId: "bazzite-kde",
      localization: {
        locale: "en_US.UTF-8",
        timezone: "America/Los_Angeles",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "jp",
      },
    });
    render(<EnvironmentBar mode="guided" />);
    await user.click(screen.getByTestId("env-bar-adjust-btn"));
    await user.click(screen.getByTestId("env-reset-all-btn"));
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    await user.click(
      within(screen.getByTestId("env-reset-all-confirm")).getByRole("button", {
        name: en.studio.resetModalConfirm,
      }),
    );
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useIntentStore.getState().distroId).toBe("ubuntu-26.04-lts-desktop");
    expect(useIntentStore.getState().localization.region_profile).toBe("global");
    cleanup();

    // 2. Web Expert EnvironmentBar: inline region <select> locks when isBusy and ignores interaction
    useEnvStore.setState({
      appMode: "web",
      isTauri: false,
      uiModePreference: "expert",
    });
    useIntentStore.setState({
      localization: {
        locale: "en_US.UTF-8",
        timezone: "America/Los_Angeles",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "global",
      },
    });
    useBuildStore.setState({ building: false });
    render(<EnvironmentBar mode="expert" />);
    const webInlineRegion = document.getElementById(
      "gfl-web-select-region",
    ) as HTMLSelectElement;
    expect(webInlineRegion).not.toBeDisabled();
    useBuildStore.setState({ building: true });
    await waitFor(() => {
      expect(webInlineRegion).toBeDisabled();
    });
    await user.selectOptions(webInlineRegion, "jp");
    expect(useIntentStore.getState().localization.region_profile).toBe("global");
    cleanup();

    // 3. DownloadNetworkCard Web mode: fieldset locks region <select> when isBusy (including benchmarkingDiskId)
    render(<DownloadNetworkCard isTauri={false} />);
    const webCardRegion = document.getElementById(
      "gfl-select-region",
    ) as HTMLSelectElement;
    expect(screen.getByTestId("download-network-card")).toBeDisabled();
    expect(webCardRegion).toBeDisabled();
    await user.selectOptions(webCardRegion, "cn");
    expect(useIntentStore.getState().localization.region_profile).toBe("global");
    useBuildStore.setState({ building: false });
    useHardwareStore.setState({ benchmarkingDiskId: "\\\\.\\PhysicalDrive1" });
    await waitFor(() => {
      expect(webCardRegion).toBeDisabled();
    });
    useHardwareStore.setState({ benchmarkingDiskId: null });
    await waitFor(() => {
      expect(webCardRegion).not.toBeDisabled();
    });
    cleanup();

    // 4. DownloadNetworkCard Desktop mode: fieldset atomically locks region, speedtest, toggles,
    // disclosure, GitHub mirror, and proxy inputs when isBusy with zero store mutations
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    useIntentStore.setState({
      useMirrors: true,
      githubMirror: null,
      localization: {
        locale: "en_US.UTF-8",
        timezone: "America/Los_Angeles",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "global",
      },
      proxy: {
        mode: "manual",
        http_url: "http://127.0.0.1:7890",
        https_url: "http://127.0.0.1:7890",
        no_proxy: "localhost,127.0.0.1",
        apply_to_target: false,
      },
    });
    useBuildStore.setState({ building: true });
    render(<DownloadNetworkCard isTauri={true} compact={false} />);
    const regionSelect = document.getElementById(
      "gfl-select-region",
    ) as HTMLSelectElement;
    const ghInput = document.getElementById(
      "gfl-input-github-mirror",
    ) as HTMLInputElement;
    const ghPresetBtn = screen.getByRole("button", {
      name: "https://gh-proxy.org",
    });
    const proxyHttp = document.getElementById(
      "gfl-input-proxy-http",
    ) as HTMLInputElement;
    const proxyHttps = document.getElementById(
      "gfl-input-proxy-https",
    ) as HTMLInputElement;
    const noProxy = document.getElementById(
      "gfl-input-no-proxy",
    ) as HTMLInputElement;
    const useMirrorsToggle = screen.getByRole("checkbox", {
      name: new RegExp(en.accountExtras.useMirrorsToggle.slice(0, 24), "i"),
    });
    const proxyToggle = screen.getByRole("checkbox", {
      name: en.step2.proxyToggle,
    });
    const disclosureBtn = screen.getByRole("button", {
      name: new RegExp(en.v05.account.mirrorProxyTitle.slice(0, 16), "i"),
    });
    const speedtestBtns = screen.getAllByRole("button", {
      name: en.step2.runSpeedtest,
    });

    expect(screen.getByTestId("download-network-card")).toBeDisabled();
    expect(regionSelect).toBeDisabled();
    expect(useMirrorsToggle).toBeDisabled();
    expect(disclosureBtn).toBeDisabled();
    expect(speedtestBtns.length).toBeGreaterThanOrEqual(2);
    for (const btn of speedtestBtns) {
      expect(btn).toBeDisabled();
    }
    expect(ghInput).toBeDisabled();
    expect(ghPresetBtn).toBeDisabled();
    expect(
      screen.getByRole("button", {
        name: en.accountExtras.githubMirrorDirectPreset,
      }),
    ).toBeDisabled();
    expect(proxyToggle).toBeDisabled();
    expect(proxyHttp).toBeDisabled();
    expect(proxyHttps).toBeDisabled();
    expect(noProxy).toBeDisabled();

    // Attempting interactions while busy must NOT mutate store state
    await user.selectOptions(regionSelect, "cn");
    await user.click(ghPresetBtn);
    await user.click(useMirrorsToggle);
    await user.click(proxyToggle);
    await user.type(ghInput, "https://mirror.example");
    await user.type(proxyHttp, "99");
    await user.type(proxyHttps, "99");
    await user.type(noProxy, ",evil");
    expect(useIntentStore.getState().localization.region_profile).toBe("global");
    expect(useIntentStore.getState().githubMirror).toBeNull();
    expect(useIntentStore.getState().useMirrors).toBe(true);
    expect(useIntentStore.getState().proxy).toEqual({
      mode: "manual",
      http_url: "http://127.0.0.1:7890",
      https_url: "http://127.0.0.1:7890",
      no_proxy: "localhost,127.0.0.1",
      apply_to_target: false,
    });

    useBuildStore.setState({ building: false });
    await waitFor(() => {
      expect(regionSelect).not.toBeDisabled();
      expect(useMirrorsToggle).not.toBeDisabled();
      expect(disclosureBtn).not.toBeDisabled();
      expect(ghInput).not.toBeDisabled();
      expect(ghPresetBtn).not.toBeDisabled();
      expect(proxyHttp).not.toBeDisabled();
      expect(proxyHttps).not.toBeDisabled();
      expect(noProxy).not.toBeDisabled();
    });
  });

  it("renders proxy scope controls, host-only notice, redacted summary, Guided EnvironmentBar badge, and apply_to_target focus jump", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({
      appMode: "desktop",
      isTauri: true,
      uiModePreference: "guided",
      guidedStep: 0,
      envModalOpen: false,
      envModalFocusDomId: null,
    });
    useIntentStore.setState({
      useMirrors: true,
      githubMirror: "https://gh-proxy.org",
      proxy: {
        mode: "manual",
        http_url: "http://alice:TopSecret99@127.0.0.1:7890",
        https_url: null,
        no_proxy: "localhost,127.0.0.1,::1",
        apply_to_target: false,
      },
    });

    // 1. DownloadNetworkCard (collapsed): summary combines GitHub + Proxy host without leaking credentials.
    const { unmount } = render(
      <DownloadNetworkCard isTauri={true} compact={true} />,
    );
    const collapsedText =
      screen.getByTestId("download-network-card").textContent ?? "";
    expect(collapsedText).toContain("GitHub: gh-proxy.org");
    expect(collapsedText).toContain("127.0.0.1");
    expect(collapsedText).toContain(en.step2.proxyScopeHostOnlyShort);
    expect(collapsedText).not.toContain("TopSecret99");

    // Expand details -> loopback proxy shows host-only notice and disables apply_to_target toggle
    await user.click(
      screen.getByRole("button", {
        name: new RegExp(en.v05.account.mirrorProxyTitle.slice(0, 16), "i"),
      }),
    );
    expect(screen.getByTestId("proxy-host-only-notice")).toBeInTheDocument();
    const applyToggle = document.getElementById(
      "gfl-input-proxy-apply-target",
    ) as HTMLButtonElement;
    expect(applyToggle).toBeDisabled();
    expect(applyToggle).toHaveAttribute("aria-checked", "false");

    // Switching to a routable LAN proxy enables the apply_to_target toggle and lets the user opt in
    useIntentStore.getState().setProxy({ http_url: "http://192.168.1.2:7890" });
    await waitFor(() => {
      expect(screen.getByTestId("proxy-lan-scope-notice")).toBeInTheDocument();
      expect(applyToggle).not.toBeDisabled();
    });
    await user.click(applyToggle);
    expect(useIntentStore.getState().proxy.apply_to_target).toBe(true);
    unmount();

    // 2. GuidedShell + EnvironmentBar: shows non-sensitive Proxy badge and opens modal + focuses
    //    `gfl-input-proxy-apply-target` on jumpToField("account", "gfl-input-proxy-apply-target").
    useIntentStore.setState({
      proxy: {
        mode: "manual",
        http_url: "http://alice:TopSecret99@127.0.0.1:7890",
        https_url: null,
        no_proxy: "localhost,127.0.0.1,::1",
        apply_to_target: true, // simulate stale/invalid state to test focus jump & uncheck
      },
      submitAttempted: true,
    });
    render(<App />);
    const proxyBadge = screen.getByTestId("env-proxy-badge");
    expect(proxyBadge).toBeInTheDocument();
    expect(proxyBadge.getAttribute("title")).toContain("127.0.0.1");
    expect(proxyBadge.getAttribute("title")).not.toContain("TopSecret99");

    useIntentStore
      .getState()
      .jumpToField("account", "gfl-input-proxy-apply-target");
    await waitFor(() => {
      const targetEl = document.getElementById("gfl-input-proxy-apply-target");
      expect(targetEl).toBeInTheDocument();
      // Even with a loopback URL, when apply_to_target is true it stays enabled so user can uncheck it!
      expect(targetEl).not.toBeDisabled();
    });
  });
});
