import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App";
import { PanelApps } from "../src/components/PanelApps";
import { PanelSystem } from "../src/components/PanelSystem";
import { Modal } from "../src/components/ui/Modal";
import { en } from "../src/i18n/en";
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
    previewPayload: vi.fn(),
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
    });
    useIntentStore.setState({
      section: "system",
      distroId: "ubuntu-26.04-lts-desktop",
      output: {
        mode: "usb_uefi",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
        bundle_offline_packages: true,
      },
      software: { preset_ids: [], curated_ids: ["chrome"], flatpak_ids: [] },
    });
    useHardwareStore.setState({
      flathubQuery: "",
      flathubCategory: "all",
      flathubResults: [],
      flathubSearching: false,
    });
  });

  afterEach(() => {
    cleanup();
  });

  it("renders focused 3-step Web Recipe Studio without fake Account/Network tabs or browser password prompts", async () => {
    const user = userEvent.setup();
    render(<App />);

    const nav = screen.getByRole("navigation", { name: "Workbench navigation" });
    expect(nav).toHaveTextContent("1. Distro & Region");
    expect(nav).toHaveTextContent("2. Software");
    expect(nav).toHaveTextContent("3. Share & Handoff");
    expect(nav).not.toHaveTextContent("Account & Locale");
    expect(nav).not.toHaveTextContent("Network & Mirrors");

    // Navigate to Step 3 Share & Handoff
    await user.click(screen.getByRole("button", { name: /3\. Share & Handoff/i }));
    await waitFor(() => {
      expect(
        screen.getByRole("img", { name: en.studio.webRecipeQrTitle }),
      ).toBeInTheDocument();
    });
    // Zero browser password or fake Ventoy ZIP inputs
    expect(screen.queryByPlaceholderText(/Login password/i)).toBeNull();
    expect(screen.queryByText(/GoForLinux-Ventoy-Bundle\.zip/i)).toBeNull();
  });

  it("requires explicit confirmation modal before resetting preferences and closes modal on Escape", async () => {
    const user = userEvent.setup();
    render(<App />);

    useIntentStore.setState({ distroId: "bazzite-kde" });
    expect(useIntentStore.getState().distroId).toBe("bazzite-kde");

    await user.click(
      screen.getByRole("button", { name: en.workbench.status.resetPrefsTitle }),
    );
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    expect(screen.getByText(en.studio.resetModalTitle)).toBeInTheDocument();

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

  it("renders Desktop Step 0 Mode Selector and collapsible Developer/Advanced drawer", async () => {
    const user = userEvent.setup();
    useEnvStore.setState({ appMode: "desktop", isTauri: true });
    render(<PanelSystem />);

    expect(screen.getByText(en.studio.modeSelectorTitle)).toBeInTheDocument();
    expect(
      screen.getByRole("radio", { name: /Linux To Go SSD/i }),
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

  it("shows accurate Pre-baked / Flatpak / DEB badges and empty-search reset in PanelApps", async () => {
    const user = userEvent.setup();
    useIntentStore.setState({ distroId: "bazzite-kde" });
    render(<PanelApps />);

    // On Bazzite, Steam is Pre-baked rather than mislabeled as DEB/RPM
    expect(screen.getAllByText(en.studio.badges.pre_baked).length).toBeGreaterThan(
      0,
    );

    const searchInput = screen.getByLabelText(en.step3.searchPlaceholder);
    await user.type(searchInput, "zzzz-nonexistent-app-xyz");

    expect(screen.getByText(en.studio.emptySearchTitle)).toBeInTheDocument();
    await user.click(
      screen.getByRole("button", { name: en.studio.emptySearchReset }),
    );
    expect(screen.queryByText(en.studio.emptySearchTitle)).toBeNull();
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
});
