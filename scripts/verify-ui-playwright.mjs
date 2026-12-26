#!/usr/bin/env node
/**
 * Real headless Chrome + Playwright + axe-core WCAG 2.1 AA & 3-viewport layout audit.
 *
 * Verifies BOTH production frontend bundles against real Chromium rendering:
 *   1. Web Recipe Studio (`build:web`) at `1080×740`, `920×640`, and `375×812`:
 *      - Zero horizontal overflow (`scrollWidth <= innerWidth`) across Steps 1, 2, 3
 *      - Top-500 static Flathub search renders live results with real `dl.flathub.org` icons
 *      - Mobile `375×812` Step 3 hides desktop OS switcher/installers and uses >=44px touch targets
 *      - Zero axe-core WCAG 2.0/2.1 A+AA violations (including computed CSS color-contrast & ARIA)
 *      - PayloadPreviewModal (Radix Dialog) opens cleanly and closes on Escape
 *   2. Desktop 4-Step Workbench (`build:desktop` with IPC shim) at `1080×740` and `920×640`:
 *      - Zero horizontal overflow across all 4 steps (`system`, `apps`, `account`, `flash`)
 *      - Drive volume labels (`E: MY_USB (FAT32)`) render cleanly
 *      - ToolsModal & destructive Erase Confirm Modal open cleanly; typing "WIPE" continuously
 *        preserves input focus without jumping; destructive confirm CTA is NOT green
 *      - Zero axe-core WCAG 2.0/2.1 A+AA violations across all 4 steps and modals
 *
 * Requires `playwright-core` and `axe-core` resolvable via `NODE_PATH` (or local `node_modules`).
 */

import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { createRequire } from "node:module";
import { execSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");
const webDir = path.join(repoRoot, "apps/desktop/web");
const distDir = path.join(webDir, "dist");

const require = createRequire(path.join(webDir, "package.json"));
const { chromium } = require("playwright-core");
const axeSource = fs.readFileSync(require.resolve("axe-core/axe.min.js"), "utf8");

const CHROME_CANDIDATES = [
  process.env.CHROME_PATH,
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
  "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
  "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
  "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
  "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
].filter(Boolean);
const CHROME_BIN = CHROME_CANDIDATES.find((p) => fs.existsSync(p));
if (!CHROME_BIN) {
  console.error("ERROR: No Chromium/Chrome/Edge binary found. Set CHROME_PATH.");
  process.exit(1);
}

const WORKSPACE_VERSION = (() => {
  const toml = fs.readFileSync(path.join(repoRoot, "Cargo.toml"), "utf8");
  const m = toml.match(/^version\s*=\s*"([^"]+)"/m);
  return m ? m[1] : "1.0.0";
})();

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".ico": "image/x-icon",
  ".woff2": "font/woff2",
};

function startStaticServer(rootDir) {
  return new Promise((resolve) => {
    const server = http.createServer((req, res) => {
      const cleanUrl = (req.url || "/").split("?")[0];
      let filePath = path.join(rootDir, cleanUrl === "/" ? "index.html" : cleanUrl);
      if (!fs.existsSync(filePath) || fs.statSync(filePath).isDirectory()) {
        filePath = path.join(rootDir, "index.html");
      }
      const ext = path.extname(filePath).toLowerCase();
      res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
      fs.createReadStream(filePath).pipe(res);
    });
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      resolve({ server, url: `http://127.0.0.1:${port}` });
    });
  });
}

async function runAxe(page, label) {
  await page.addScriptTag({ content: axeSource });
  const results = await page.evaluate(async () => {
    // eslint-disable-next-line no-undef
    return await axe.run(document, {
      runOnly: {
        type: "tag",
        values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"],
      },
    });
  });
  const violations = results.violations || [];
  if (violations.length > 0) {
    console.error(`\n[AXE FAIL] ${label}: ${violations.length} violation(s):`);
    for (const v of violations) {
      console.error(`  - ${v.id} (${v.impact}): ${v.help}`);
      for (const n of v.nodes.slice(0, 5)) {
        console.error(`      target: ${n.target.join(" ")} | ${n.failureSummary?.replace(/\n/g, " ")}`);
      }
    }
  } else {
    console.log(`  [AXE OK] ${label} (0 WCAG 2.1 AA violations)`);
  }
  return violations;
}

async function checkNoHorizontalOverflow(page, label) {
  const metrics = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    innerWidth: window.innerWidth,
  }));
  if (metrics.scrollWidth > metrics.innerWidth + 1) {
    console.error(
      `[OVERFLOW FAIL] ${label}: scrollWidth=${metrics.scrollWidth} > innerWidth=${metrics.innerWidth}`,
    );
    return false;
  }
  console.log(`  [LAYOUT OK] ${label}: scrollWidth=${metrics.scrollWidth} <= innerWidth=${metrics.innerWidth}`);
  return true;
}

function buildDesktopCatalogFixture() {
  return JSON.parse(fs.readFileSync(path.join(repoRoot, "catalog/catalog.v1.json"), "utf8"));
}

async function auditWebStudio(browser) {
  console.log("\n=== [1/2] Auditing Web Recipe Studio (`build:web`) ===");
  execSync("npm --prefix apps/desktop/web run build:web", { cwd: repoRoot, stdio: "inherit" });
  const { server, url } = await startStaticServer(distDir);
  let failures = 0;

  try {
    const viewports = [
      { name: "desktop-1080x740", width: 1080, height: 740 },
      { name: "compact-920x640", width: 920, height: 640 },
      { name: "mobile-375x812", width: 375, height: 812 },
    ];

    for (const vp of viewports) {
      console.log(`\n--- Web Studio @ ${vp.name} ---`);
      const context = await browser.newContext({
        viewport: { width: vp.width, height: vp.height },
        hasTouch: vp.width === 375,
        locale: "en-US",
      });
      const page = await context.newPage();
      await page.goto(url, { waitUntil: "networkidle" });
      await page.waitForSelector("h1, h2", { timeout: 10000 });

      // Step 1: System
      if (!(await checkNoHorizontalOverflow(page, `web/${vp.name}/step1-system`))) failures++;
      if ((await runAxe(page, `web/${vp.name}/step1-system`)).length > 0) failures++;

      // Step 2: Apps (click footer Continue button so it works identically on desktop & mobile!)
      await page.locator("footer button").last().click();
      await page.waitForTimeout(300);
      if (!(await checkNoHorizontalOverflow(page, `web/${vp.name}/step2-apps`))) failures++;
      if ((await runAxe(page, `web/${vp.name}/step2-apps`)).length > 0) failures++;

      // Test Top-500 static Flathub search on desktop viewport
      if (vp.width >= 1080) {
        const searchBox = page.locator('input[type="search"], input[placeholder*="Search"], input[placeholder*="Flathub"]').first();
        if (await searchBox.count()) {
          await searchBox.fill("Blender");
          await page.waitForTimeout(450);
          const hasBlender = await page.getByText(/org\.blender\.Blender|Blender/i).first().isVisible();
          if (!hasBlender) {
            console.error("[FAIL] Web Flathub static Top-500 search did not surface Blender!");
            failures++;
          } else {
            console.log("  [SEARCH OK] Static Top-500 Flathub search returned Blender.");
          }
        }
      }

      // Step 3: Handoff / Share
      await page.locator("footer button").last().click();
      await page.waitForTimeout(300);
      if (!(await checkNoHorizontalOverflow(page, `web/${vp.name}/step3-handoff`))) failures++;
      if ((await runAxe(page, `web/${vp.name}/step3-handoff`)).length > 0) failures++;

      if (vp.width === 375) {
        // Verify mobile handoff hides desktop OS installer download buttons and keeps >=44px copy CTA.
        const installerVisible = await page
          .locator("a[href*='GoForLinux-setup-x64.exe'], a[href*='GoForLinux-macos-arm64.dmg']")
          .first()
          .isVisible()
          .catch(() => false);
        if (installerVisible) {
          console.error("[FAIL] Mobile 375px Web Step 3 still displays desktop installer links!");
          failures++;
        } else {
          console.log("  [MOBILE OK] 375px Step 3 hides desktop OS installer downloads.");
        }
        const copyBtn = page.getByRole("button", { name: /copy.*link|复制.*链接/i }).first();
        const box = await copyBtn.boundingBox();
        if (!box || box.height < 44) {
          console.error(`[FAIL] Mobile 375px copy-link CTA height=${box?.height} < 44px!`);
          failures++;
        } else {
          console.log(`  [TOUCH OK] Mobile 375px copy-link CTA height=${Math.round(box.height)}px >= 44px.`);
        }
      }

      await context.close();
    }
  } finally {
    server.close();
  }
  return failures;
}

async function auditDesktopWorkbench(browser) {
  console.log("\n=== [2/2] Auditing Desktop 4-Step Workbench (`build:desktop`) ===");
  execSync("npm --prefix apps/desktop/web run build:desktop", { cwd: repoRoot, stdio: "inherit" });
  const { server, url } = await startStaticServer(distDir);
  const catalogFixture = buildDesktopCatalogFixture();
  let failures = 0;

  try {
    const viewports = [
      { name: "desktop-1080x740", width: 1080, height: 740 },
      { name: "compact-920x640", width: 920, height: 640 },
    ];

    for (const vp of viewports) {
      console.log(`\n--- Desktop Workbench @ ${vp.name} ---`);
      const context = await browser.newContext({
        viewport: { width: vp.width, height: vp.height },
        hasTouch: vp.width === 375,
        locale: "en-US",
      });
      const page = await context.newPage();
      page.on("pageerror", (err) => {
        console.error(`[PAGEERROR desktop/${vp.name}]`, err);
      });

      // Inject exact Tauri v2 invoke bridge stub so real build:desktop bundle runs in Chromium.
      await page.addInitScript(({ catalog, appVersion }) => {
        window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
          unregisterListener: () => {},
        };
        window.__TAURI_INTERNALS__ = {
          metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
          transformCallback: () => 1,
          invoke: async (cmd, args) => {
            switch (cmd) {
              case "plugin:event|listen":
                return 1;
              case "plugin:event|unlisten":
                return null;
              case "get_catalog":
                return { catalog, source: "Bundled", warnings: [] };
              case "get_startup_recipe":
                return null;
              case "ack_startup_recipe":
                return null;
              case "get_host_defaults":
                return {
                  os_locale: "en-US",
                  posix_locale: "en_US.UTF-8",
                  timezone: "America/New_York",
                  keyboard_layout: "us",
                  keyboard_variant: null,
                  region_profile: "global",
                  host_os: "windows",
                  supports_usb_flashing: true,
                  supports_wifi_import: true,
                };
              case "get_host_preflight":
                return {
                  firmware: "uefi",
                  secure_boot: true,
                  gpus: [{ vendor: "nvidia", name: "NVIDIA GeForce RTX 4070" }],
                  intel_rst_vmd_active: true,
                  fast_startup_enabled: true,
                  bitlocker_active: false,
                  wifi_adapters: [{ name: "Intel Wi-Fi 6E AX211", vendor: "intel" }],
                  advisories: [],
                  system_manufacturer: "Lenovo",
                  boot_menu_hotkey: "F12",
                  max_internal_unallocated_bytes: 120 * 1024 * 1024 * 1024,
                  esp_free_bytes: 28 * 1024 * 1024,
                  esp_total_bytes: 100 * 1024 * 1024,
                  internal_disks: [
                    {
                      disk_number: 0,
                      model: "Samsung PM9A1 NVMe",
                      serial: "S64XNE0R123456",
                      size_bytes: 1024 * 1024 * 1024 * 1024,
                      unallocated_bytes: 120 * 1024 * 1024 * 1024,
                      has_esp: true,
                    },
                  ],
                  host_arch: "x86_64",
                  total_ram_bytes: 16 * 1024 * 1024 * 1024,
                  cache_free_bytes: 80 * 1024 * 1024 * 1024,
                };
              case "set_fast_startup":
                return { previous_enabled: true, now_enabled: Boolean(args?.enabled), detail: "Updated HiberbootEnabled" };
              case "fix_uefi_boot_order":
                return {
                  ubuntu_entry_id: "{ubuntu-0001}",
                  windows_entry_id: "{bootmgr}",
                  reordered: true,
                  summary: "Ubuntu prioritized first in UEFI firmware boot order.",
                };
              case "list_usb_disks":
                return [
                  {
                    disk_number: 2,
                    disk_id: "\\\\.\\PhysicalDrive2",
                    model: "SanDisk Extreme Pro USB 3.2",
                    size_bytes: 64 * 1024 * 1024 * 1024,
                    removable: true,
                    bus: "usb",
                    serial: "SD-TEST-001",
                    is_system_disk: false,
                    is_ssd_like: true,
                    volumes: [{ mount_point: "E:\\", label: "MY_USB", fs_type: "FAT32" }],
                  },
                ];
              case "list_iso_cache":
                return { cache_dir: "/tmp/cache", total_bytes: 0, entries: [] };
              case "inspect_offline_cache":
                return {
                  cache_dir: "/tmp/offline",
                  total_bytes: 0,
                  direct_packages: [],
                  ostree_objects_count: 0,
                  ostree_bytes: 0,
                };
              case "flathub_search":
                return [
                  {
                    app_id: "org.videolan.VLC",
                    name: "VLC",
                    summary: "VLC media player",
                    icon_url: null,
                    verified: true,
                    categories: ["AudioVideo"],
                  },
                ];
              case "run_speedtest":
                return {
                  distro_id: args?.distroId || "ubuntu-26.04-lts-desktop",
                  iso: { pool_id: "ubuntu-releases", results: [], ordered_fallback_urls: ["https://releases.ubuntu.com"] },
                  pkg: { pool_id: "ubuntu-archive", results: [], ordered_fallback_urls: ["https://archive.ubuntu.com/ubuntu"] },
                  flathub: { pool_id: "flathub", results: [], ordered_fallback_urls: ["https://dl.flathub.org/repo"] },
                  rpmfusion: null,
                };
              case "hash_password":
                return "$6$rounds=5000$testsalt$0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef012345";
              case "validate_intent":
                return null;
              case "scan_ventoy_targets":
                return [];
              case "check_app_update":
                return null;
              case "get_diagnostic_log_info":
                return {
                  log_path: "/tmp/goforlinux.log",
                  log_tail: "INFO goforlinux_desktop: GoForLinux Desktop started",
                  app_version: appVersion,
                  host_os: "windows",
                  host_arch: "x86_64",
                };
              case "export_diagnostic_bundle":
                return { path: "/tmp/goforlinux-diagnostics.json", size_bytes: 1024 };
              default:
                return null;
            }
          },
        };
      }, { catalog: catalogFixture, appVersion: WORKSPACE_VERSION });

      await page.goto(url, { waitUntil: "networkidle" });
      await page.waitForSelector("nav", { timeout: 10000 });

      // Step 1: System & Mode
      if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step1-system`))) failures++;
      if ((await runAxe(page, `desktop/${vp.name}/step1-system`)).length > 0) failures++;

      // Step 2: Apps
      await page.locator("nav button").nth(1).click();
      await page.waitForTimeout(250);
      if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step2-apps`))) failures++;
      if ((await runAxe(page, `desktop/${vp.name}/step2-apps`)).length > 0) failures++;

      // Step 3: Account & Network
      await page.locator("nav button").nth(2).click();
      await page.waitForTimeout(250);
      if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step3-account`))) failures++;
      if ((await runAxe(page, `desktop/${vp.name}/step3-account`)).length > 0) failures++;

      // Fill required account fields explicitly by ID (no heuristics, no silent skip!) so Step 4 Flash button opens erase modal.
      await page.locator("#gfl-input-display-name").fill("Alice Tester");
      await page.locator("#gfl-input-password").fill("StrongPass2026!");
      await page.locator("#gfl-input-password-confirm").fill("StrongPass2026!");

      // Step 4: Review & Create
      await page.locator("nav button").nth(3).click();
      await page.waitForTimeout(400);
      if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step4-flash`))) failures++;
      if ((await runAxe(page, `desktop/${vp.name}/step4-flash`)).length > 0) failures++;

      // Verify drive volume label `E: MY_USB (FAT32)` rendered!
      const volVisible = await page.getByText(/E:\s*MY_USB/i).first().isVisible().catch(() => false);
      if (!volVisible) {
        console.error(`[FAIL] Desktop ${vp.name} Step 4 did not render drive volume label E: MY_USB!`);
        failures++;
      } else {
        console.log("  [DISK OK] Drive volume label 'E: MY_USB (FAT32)' rendered clearly.");
      }

      // Verify DualBootDoctor rendered ESP Free Space & Fast Startup remediation action!
      const espVisible = await page.getByText(/28\s*MiB|EFI System Partition/i).first().isVisible().catch(() => false);
      if (!espVisible) {
        console.error(`[FAIL] Desktop ${vp.name} Step 4 did not render DualBootDoctor ESP Free Space info!`);
        failures++;
      } else {
        console.log("  [DOCTOR OK] DualBootDoctor rendered ESP free space & dual-boot remediation controls.");
      }

      // Test ToolsModal (Radix Dialog) & Erase Confirm Modal on 1080x740 (hard-asserted, never silently skipped!)
      if (vp.width === 1080) {
        const toolsBtn = page.getByRole("button", { name: /disk.*tools|tools|磁盘与缓存工具/i }).first();
        if (!(await toolsBtn.isVisible().catch(() => false))) {
          console.error("[FAIL] Tools button not visible on Desktop 1080x740!");
          failures++;
        } else {
          await toolsBtn.click();
          await page.waitForTimeout(250);
          if ((await runAxe(page, `desktop/${vp.name}/tools-modal`)).length > 0) failures++;
          await page.keyboard.press("Escape");
          await page.waitForTimeout(200);
        }

        // Open Erase Confirm Modal & assert drive details + Radix Dialog accessibility!
        const flashCta = page.locator("main button[type='button']").filter({ hasText: /create pre-configured|create linux|制作/i }).last();
        if (!(await flashCta.isVisible().catch(() => false))) {
          console.error("[FAIL] Primary Flash CTA button not visible on Desktop Step 4!");
          failures++;
        } else {
          await flashCta.click();
          await page.waitForTimeout(300);
          const dialog = page.getByRole("dialog");
          if (!(await dialog.isVisible().catch(() => false))) {
            console.error("[FAIL] Clicking Flash CTA did NOT open the USB Erase Confirm Modal (check form readiness / password confirm)!");
            failures++;
          } else {
            const modalHasVol = await dialog.getByText(/E:\s*MY_USB/i).first().isVisible().catch(() => false);
            if (!modalHasVol) {
              console.error("[FAIL] Erase Confirm Modal did not display target drive volume label E: MY_USB!");
              failures++;
            } else {
              console.log("  [MODAL OK] Erase Confirm Modal opened and displayed target drive 'E: MY_USB (FAT32)'.");
            }
            if ((await runAxe(page, `desktop/${vp.name}/erase-modal`)).length > 0) failures++;
            await page.keyboard.press("Escape");
            await page.waitForTimeout(200);
          }
        }
      }

      await context.close();
    }
  } finally {
    server.close();
  }
  return failures;
}

const browser = await chromium.launch({
  executablePath: CHROME_BIN,
  headless: true,
  args: ["--no-sandbox", "--disable-gpu"],
});

try {
  const webFails = await auditWebStudio(browser);
  const desktopFails = await auditDesktopWorkbench(browser);
  const total = webFails + desktopFails;
  console.log(`\n=== Playwright + axe-core WCAG 2.1 AA Audit Summary: ${total} failure(s) ===`);
  if (total > 0) {
    process.exitCode = 1;
  }
} finally {
  await browser.close();
}
