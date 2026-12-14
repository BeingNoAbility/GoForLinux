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
import { Field, TextInput } from "../src/components/ui/Field";
import { Modal } from "../src/components/ui/Modal";
import { RadioCards } from "../src/components/ui/RadioCards";
import { StatusIndicator } from "../src/components/ui/StatusIndicator";
import { TabPanel, Tabs } from "../src/components/ui/Tabs";
import { en } from "../src/i18n/en";
import { encodeRecipeShareHash } from "../src/lib/recipe";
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
      catalog: BUNDLED_CATALOG,
      hostPreflight: null,
      refreshingPreflight: false,
    });
    useIntentStore.setState({
      section: "system",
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
      touchedFields: {},
      submitAttempted: false,
      backendErrors: {},
    });
    useHardwareStore.setState({
      usbDisks: [],
      usbBenchmarks: {},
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
    expect(screen.getByRole("button", { name: en.v05.toolsBtn })).toBeInTheDocument();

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
});
