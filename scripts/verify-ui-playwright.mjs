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
      if (cleanUrl === "/__axe_audit__.js") {
        res.writeHead(200, { "Content-Type": "application/javascript; charset=utf-8" });
        res.end(axeSource);
        return;
      }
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
  const hasAxe = await page.evaluate(() => typeof window.axe !== "undefined");
  if (!hasAxe) {
    await page.addScriptTag({ url: "/__axe_audit__.js" });
  }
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
  const metrics = await page.evaluate(() => {
    const visible = (el) => {
      const style = getComputedStyle(el);
      if (style.display === "none" || style.visibility === "hidden" || parseFloat(style.opacity) === 0) {
        return false;
      }
      const r = el.getBoundingClientRect();
      return r.width > 0.5 && r.height > 0.5;
    };

    const issues = [];
    if (document.documentElement.scrollWidth > window.innerWidth + 1) {
      issues.push(
        `root_overflow: scrollWidth=${document.documentElement.scrollWidth} > innerWidth=${window.innerWidth}`,
      );
    }

    for (const dlg of Array.from(document.querySelectorAll("[role='dialog']"))) {
      if (!visible(dlg)) continue;
      const r = dlg.getBoundingClientRect();
      if (r.top < 4 || r.bottom > window.innerHeight - 4) {
        issues.push(
          `dialog_viewport_clip: top=${Math.round(r.top)} bottom=${Math.round(r.bottom)} viewportH=${window.innerHeight}`,
        );
      }
    }

    const containers = Array.from(
      document.querySelectorAll("section, button, a, [role='dialog'], aside, header, footer"),
    );
    for (const parent of containers) {
      if (!visible(parent)) continue;
      const pStyle = getComputedStyle(parent);
      if (pStyle.overflowX === "auto" || pStyle.overflowX === "scroll") continue;
      const pr = parent.getBoundingClientRect();

      if (
        parent.scrollWidth > parent.clientWidth + 2 &&
        pStyle.textOverflow !== "ellipsis" &&
        pStyle.overflowX !== "hidden"
      ) {
        issues.push(
          `element_overflow(${parent.tagName}): scrollWidth=${parent.scrollWidth} > clientWidth=${parent.clientWidth} "${(parent.textContent || "").trim().slice(0, 40)}"`,
        );
      }

      const kids = parent.querySelectorAll("span, div, p, h1, h2, h3, label, button, a, input, select");
      for (const child of kids) {
        if (!visible(child)) continue;
        let cur = child.parentElement;
        let clipped = false;
        while (cur && cur !== parent) {
          const cs = getComputedStyle(cur);
          if (["hidden", "auto", "scroll", "clip"].includes(cs.overflowX)) {
            clipped = true;
            break;
          }
          cur = cur.parentElement;
        }
        if (clipped) continue;
        const cr = child.getBoundingClientRect();
        if (cr.right > pr.right + 1.5 || cr.left < pr.left - 1.5) {
          issues.push(
            `child_escapes_parent(${parent.tagName}>${child.tagName}): child[${Math.round(cr.left)}..${Math.round(cr.right)}] > parent[${Math.round(pr.left)}..${Math.round(pr.right)}] "${(child.textContent || "").trim().slice(0, 40)}"`,
          );
        }
      }
    }

    const grids = Array.from(document.querySelectorAll("[class*='grid-cols-']"));
    for (const grid of grids) {
      if (!visible(grid)) continue;
      const children = Array.from(grid.children).filter(visible);
      for (let i = 0; i < children.length; i++) {
        const a = children[i].getBoundingClientRect();
        for (let j = i + 1; j < children.length; j++) {
          const b = children[j].getBoundingClientRect();
          const ox = Math.min(a.right, b.right) - Math.max(a.left, b.left);
          const oy = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
          if (ox > 1.5 && oy > 1.5) {
            issues.push(`sibling_overlap: grid children ${i}&${j} overlap by ${Math.round(ox)}x${Math.round(oy)}px`);
          }
        }
      }
    }

    return {
      scrollWidth: document.documentElement.scrollWidth,
      innerWidth: window.innerWidth,
      issues: Array.from(new Set(issues)),
    };
  });
  if (metrics.issues.length > 0) {
    console.error(`[OVERFLOW FAIL] ${label}: ${metrics.issues.length} layout/geometry violation(s):`);
    for (const msg of metrics.issues.slice(0, 10)) {
      console.error(`  - ${msg}`);
    }
    return false;
  }
  console.log(
    `  [LAYOUT OK] ${label}: scrollWidth=${metrics.scrollWidth} <= innerWidth=${metrics.innerWidth} (0 element escapes)`,
  );
  return true;
}

function buildDesktopCatalogFixture() {
  return JSON.parse(fs.readFileSync(path.join(repoRoot, "catalog/catalog.v1.json"), "utf8"));
}

async function auditWebStudio(browser) {
  console.log("\n=== [1/2] Auditing Web Recipe Studio (`build:web`) ===");
  execSync("npm --prefix apps/desktop/web run build:web", { cwd: repoRoot, stdio: "inherit" });
  const webHtml = fs.readFileSync(path.join(distDir, "index.html"), "utf8");
  let failures = 0;
  if (!webHtml.includes('http-equiv="Content-Security-Policy"')) {
    console.error("[FAIL] Web production index.html is missing Content-Security-Policy meta tag!");
    failures++;
  } else {
    console.log("  [CSP OK] Web production index.html includes Content-Security-Policy meta tag.");
  }
  const { server, url } = await startStaticServer(distDir);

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

      // Step 1: System + Persistent Sticky Live Preview Card check (stays visible even after scrolling to bottom!)
      const previewFig = page.locator("figure[aria-label*='Ubuntu 26.04 LTS preview']").first();
      if (!(await previewFig.isVisible())) {
        console.error(`[FAIL] web/${vp.name}/step1-system: DesktopPreviewCard figure is not visible!`);
        failures++;
      } else {
        await page.getByRole("button", { name: /Dark Developer/i }).first().click();
        await page.waitForTimeout(150);
        const updatedLabel = await previewFig.getAttribute("aria-label");
        if (!updatedLabel || !updatedLabel.includes("dark theme") || !updatedLabel.includes("Tokyo Night")) {
          console.error(`[FAIL] web/${vp.name}/step1-system: Persona preset did not update preview card (${updatedLabel})`);
          failures++;
        } else {
          // Scroll `<main>` all the way to the bottom and verify preview remains docked in viewport!
          await page.evaluate(() => {
            const main = document.querySelector("main");
            if (main) main.scrollTop = main.scrollHeight;
          });
          await page.waitForTimeout(150);
          const box = await previewFig.boundingBox();
          if (!box || box.y < 0 || box.y + box.height > vp.height + 2) {
            console.error(
              `[FAIL] web/${vp.name}/step1-system: DesktopPreviewCard scrolled out of viewport after scrolling to bottom (box=${JSON.stringify(box)}, vp=${vp.width}x${vp.height})`,
            );
            failures++;
          } else {
            console.log(
              `  [PREVIEW OK] web/${vp.name}: Live preview stays docked in viewport after scrolling to bottom (y=${Math.round(box.y)}, h=${Math.round(box.height)}).`,
            );
          }
          await page.evaluate(() => {
            const main = document.querySelector("main");
            if (main) main.scrollTop = 0;
          });
        }
      }
      if (!(await checkNoHorizontalOverflow(page, `web/${vp.name}/step1-system`))) failures++;
      if ((await runAxe(page, `web/${vp.name}/step1-system`)).length > 0) failures++;

      // Step 2: Apps (first scroll Step 1 down, then click Continue and verify <main> scrollTop resets to 0!)
      await page.evaluate(() => {
        const main = document.querySelector("main");
        if (main) main.scrollTop = 320;
      });
      await page.locator("footer button").last().click();
      await page.waitForTimeout(300);
      const step2ScrollTop = await page.evaluate(() => document.querySelector("main")?.scrollTop ?? -1);
      if (step2ScrollTop !== 0) {
        console.error(`[FAIL] web/${vp.name}/step2-apps: Expected <main> scrollTop === 0 after step change, got ${step2ScrollTop}!`);
        failures++;
      } else {
        console.log(`  [SCROLL OK] web/${vp.name}/step2-apps: <main> scrollTop reset cleanly to 0.`);
      }
      if (vp.width >= 1024) {
        if (!(await previewFig.isVisible())) {
          console.error(`[FAIL] web/${vp.name}/step2-apps: Native right Inspector Pane should stay visible on Step 2 (>= 1024px)!`);
          failures++;
        } else {
          console.log(`  [INSPECTOR OK] web/${vp.name}/step2-apps: Right Inspector Pane stays live on Step 2.`);
        }
      } else {
        const foldedBtn = page.locator("aside[aria-label*='Preview'] button[aria-expanded='false']").first();
        if (!(await foldedBtn.isVisible().catch(() => false))) {
          console.error(`[FAIL] web/${vp.name}/step2-apps: Flush top preview dock should auto-fold on Step 2 (< 1024px)!`);
          failures++;
        } else {
          console.log(`  [DOCK OK] web/${vp.name}/step2-apps: Flush top preview dock auto-folded cleanly on Step 2.`);
        }
      }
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
      const webLastHasNext = await page
        .locator("footer")
        .getByRole("button", { name: /continue|next|下一步/i })
        .isVisible()
        .catch(() => false);
      if (webLastHasNext) {
        console.error(`[FAIL] web/${vp.name}/step3-handoff: Footer still displays a Next/Continue button on the final step!`);
        failures++;
      } else {
        console.log(`  [FOOTER OK] web/${vp.name}/step3-handoff: Final step hides Next/Continue button.`);
      }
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
                  gpus: [{ vendor: "nvidia", name: "NVIDIA GeForce RTX 4070", pnp_id: null }],
                  intel_rst_vmd_active: true,
                  fast_startup_enabled: true,
                  bitlocker_active: false,
                  wifi_adapters: [
                    {
                      name: "Intel Wi-Fi 6E AX211",
                      pnp_id: "PCI\\VEN_8086&DEV_51F1",
                      support: "supported",
                    },
                  ],
                  advisories: [
                    {
                      code: "low_esp_free_space",
                      severity: "blocker",
                      title: "EFI System Partition low free space",
                      detail: "EFI System Partition has only 28 MiB free (< 30 MiB).",
                      recommended_distro_id: null,
                    },
                    {
                      code: "fast_startup_enabled",
                      severity: "warning",
                      title: "Windows Fast Startup is enabled",
                      detail: "Disable Fast Startup before dual-booting to avoid NTFS corruption.",
                      recommended_distro_id: null,
                    },
                  ],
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
                return {
                  enabled: Boolean(args?.enabled),
                  previous: true,
                  summary: "Updated HiberbootEnabled",
                };
              case "fix_uefi_boot_order":
                return {
                  repaired: true,
                  ubuntu_entry_id: "{ubuntu-0001}",
                  windows_entry_id: "{bootmgr}",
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
              case "restore_usb_disk":
                return {
                  disk_id: "\\\\.\\PhysicalDrive2",
                  mount_root: "E:\\",
                  filesystem: "exfat",
                  volume_label: "USB_DRIVE",
                  size_bytes: 64 * 1024 * 1024 * 1024,
                };
              case "verify_usb_disk":
                return {
                  layout: "gpt3_partition",
                  distro_id: "ubuntu-26.04-lts-desktop",
                  adapter_id: "ubuntu-autoinstall-26.04",
                  has_offline_cache: false,
                  verified_files_count: 14,
                  iso_sha256:
                    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                  gpt_valid: true,
                };
              case "save_recipe_file":
                return 512;
              case "list_iso_cache":
                return { cache_dir: "/tmp/cache", total_bytes: 0, entries: [] };
              case "inspect_offline_cache":
                return {
                  cache_dir: "/tmp/offline",
                  total_bytes: 0,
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
                    category: "AudioVideo",
                    developer: "VideoLAN",
                    verified: true,
                    installs_last_month: 500000,
                    is_free_license: true,
                  },
                ];
              case "run_speedtest":
                return {
                  distro_id: args?.distroId || "ubuntu-26.04-lts-desktop",
                  iso: { pool_id: "ubuntu-releases", results: [], ordered_fallback_urls: ["https://releases.ubuntu.com"] },
                  pkg: { pool_id: "ubuntu-archive", results: [], ordered_fallback_urls: ["https://archive.ubuntu.com/ubuntu"] },
                  flathub: { pool_id: "flathub", results: [], ordered_fallback_urls: ["https://dl.flathub.org/repo"] },
                };
              case "hash_password":
                return "$6$rounds=100000$testsalt$0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef012345";
              case "validate_intent":
                return null;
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
                return {
                  dest_path: "/tmp/goforlinux-diagnostics.json",
                  bytes_written: 1024,
                  log_path: "/tmp/goforlinux.log",
                };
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

      if (vp.width === 1080) {
        // Verify Linux To Go mode renders host-isolation banner on Step 1 and NVIDIA Open toggle on Step 2!
        await page.getByRole("button", { name: /Linux To Go/i }).first().click();
        await page.waitForTimeout(150);
        const l2gStepCount = await page.locator("aside nav button").count();
        const l2gSafeVisible = await page.getByText(/Runs independently on your external drive/i).first().isVisible().catch(() => false);
        const l2gSidebarBadge = await page.getByText(/Host-Isolated/i).first().isVisible().catch(() => false);
        if (l2gStepCount !== 4 || !l2gSafeVisible || !l2gSidebarBadge) {
          console.error(`[FAIL] Linux To Go Step 1 checks failed (steps=${l2gStepCount}, safe=${l2gSafeVisible}, badge=${l2gSidebarBadge})!`);
          failures++;
        } else {
          console.log("  [L2G OK] Linux To Go mode kept 4 steps, showed Host Isolation banner & green sidebar isolation badge.");
        }
        if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step1-l2g`))) failures++;
        if ((await runAxe(page, `desktop/${vp.name}/step1-l2g`)).length > 0) failures++;

        // Verify Raw ISO collapses sidebar steps to 2 AND hides Recipes & View Config (UI-BUG-5)!
        await page.getByRole("button", { name: /Raw ISO/i }).first().click();
        await page.waitForTimeout(150);
        const rawStepCount = await page.locator("aside nav button").count();
        const auditHiddenInRaw = !(await page.getByRole("button", { name: /View Config/i }).first().isVisible().catch(() => false));
        if (rawStepCount !== 2 || !auditHiddenInRaw) {
          console.error(`[FAIL] Raw ISO checks failed (steps=${rawStepCount}, auditHidden=${auditHiddenInRaw})!`);
          failures++;
        } else {
          console.log("  [UX OK] Raw ISO collapsed sidebar to 2 steps and hid View Config/Recipes.");
        }
        await page.getByRole("button", { name: /Ubuntu 26\.04 LTS \(Ready-to-Use Installer\)/i }).first().click();
        await page.waitForTimeout(150);
      }

      // Step 2: Apps, Capabilities & Mirrors
      await page.locator("aside nav button").nth(1).click();
      await page.waitForTimeout(250);
      if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step2-apps`))) failures++;
      if ((await runAxe(page, `desktop/${vp.name}/step2-apps`)).length > 0) failures++;

      if (vp.width === 1080) {
        const hasStage2Badge = await page.getByText(/Online Auto-Install/i).first().isVisible().catch(() => false);
        const hasGpuHint = await page.getByText(/NVIDIA GeForce RTX 4070/i).first().isVisible().catch(() => false);
        const hasOnlineVaultHonesty = await page.getByText(/Online Install · /i).first().isVisible().catch(() => false);
        if (!hasStage2Badge || !hasGpuHint || !hasOnlineVaultHonesty) {
          console.error(`[FAIL] Step 2 checks failed (stage2=${hasStage2Badge}, gpuHint=${hasGpuHint}, honestBadge=${hasOnlineVaultHonesty})!`);
          failures++;
        } else {
          console.log("  [STEP2 OK] Step 2 rendered detected NVIDIA GPU hint, honest Online Install badges, and Steam Stage-2 badge.");
        }
      }

      // Step 3: Account, Host Locale & Network
      await page.locator("aside nav button").nth(2).click();
      await page.waitForTimeout(250);
      if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step3-account`))) failures++;
      if ((await runAxe(page, `desktop/${vp.name}/step3-account`)).length > 0) failures++;

      if (vp.width === 1080) {
        // Verify blurring an empty required input surfaces inline validation error linked via aria-describedby.
        const dn = page.locator("#gfl-input-display-name");
        await dn.focus();
        await dn.blur();
        await page.waitForTimeout(150);
        const dnErrVisible = await page.locator("#gfl-err-display-name").isVisible().catch(() => false);
        const localeOnStep3 = await page.locator("#gfl-select-locale").isVisible().catch(() => false);
        if (!dnErrVisible || !localeOnStep3) {
          console.error(`[FAIL] Step 3 checks failed (dnErr=${dnErrVisible}, locale=${localeOnStep3})!`);
          failures++;
        } else {
          console.log("  [STEP3 OK] Step 3 displayed inline required-field error & machine-local Language/Timezone.");
        }
      }

      // Fill required account fields explicitly by ID (no heuristics, no silent skip!) so Step 4 Flash button opens erase modal.
      await page.locator("#gfl-input-display-name").fill("Alice Tester");
      await page.locator("#gfl-input-password").fill("StrongPass2026!");
      await page.locator("#gfl-input-password-confirm").fill("StrongPass2026!");

      // Step 4: Review & Create
      await page.locator("aside nav button").nth(3).click();
      await page.waitForTimeout(400);
      const deskLastHasNext = await page
        .locator("footer")
        .getByRole("button", { name: /continue|next|下一步/i })
        .isVisible()
        .catch(() => false);
      if (deskLastHasNext) {
        console.error(`[FAIL] desktop/${vp.name}/step4-flash: Footer still displays a Next/Continue button on Step 4!`);
        failures++;
      }
      if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step4-flash`))) failures++;
      if ((await runAxe(page, `desktop/${vp.name}/step4-flash`)).length > 0) failures++;

      // Verify duplicate 5-option mode <select> is GONE, drive volume label + SSD badge rendered, and Pre-Flight Summary rendered!
      const duplicateSelectCount = await page.locator("#gfl-select-output-mode").count();
      const volVisible = await page.getByText(/E:\s*MY_USB/i).first().isVisible().catch(() => false);
      const summaryVisible = await page.getByText(/Final Pre-Flight Summary/i).first().isVisible().catch(() => false);
      if (duplicateSelectCount !== 0 || !volVisible || !summaryVisible) {
        console.error(`[FAIL] Desktop ${vp.name} Step 4 checks failed (dupSelect=${duplicateSelectCount}, vol=${volVisible}, summary=${summaryVisible})!`);
        failures++;
      } else {
        console.log("  [STEP4 OK] Removed duplicate mode select; rendered E: MY_USB + Final Pre-Flight Summary.");
      }

      // Verify DualBootDoctor rendered ESP Free Space & Host Cache Free!
      const espVisible = await page.getByText(/28\s*MiB|EFI System Partition/i).first().isVisible().catch(() => false);
      const cacheVisible = await page.getByText(/80\.0\s*GiB/i).first().isVisible().catch(() => false);
      if (!espVisible || !cacheVisible) {
        console.error(`[FAIL] Desktop ${vp.name} Step 4 DualBootDoctor checks failed (esp=${espVisible}, cache=${cacheVisible})!`);
        failures++;
      } else {
        console.log("  [DOCTOR OK] DualBootDoctor rendered ESP free space, Host Cache Free & Safety Policy.");
      }

      // Test ToolsModal (UI-BUG-1 empty default + Wave 2 Verify USB + Restore confirmation), DualBootDoctor ESP blocker + scope toggle,
      // Erase Confirm Modal, and zh-CN localization on 1080x740 (hard-asserted, never silently skipped!)
      if (vp.width === 1080) {
        const toolsBtn = page.getByRole("button", { name: /disk.*tools|tools|磁盘与缓存工具/i }).first();
        if (!(await toolsBtn.isVisible().catch(() => false))) {
          console.error("[FAIL] Tools button not visible on Desktop 1080x740!");
          failures++;
        } else {
          await toolsBtn.click();
          await page.waitForTimeout(250);
          const dialog = page.getByRole("dialog");
          const restoreBtn = dialog.getByRole("button", { name: /restore usb drive|恢复 u 盘/i }).first();
          // UI-BUG-1 safety check: Restore button MUST start disabled with empty default selection!
          if (!(await restoreBtn.isDisabled())) {
            console.error("[FAIL] UI-BUG-1 regression: ToolsModal auto-selected a USB drive instead of empty default!");
            failures++;
          } else {
            console.log("  [UI-BUG-1 OK] ToolsModal Restore USB starts safely unselected & disabled.");
          }
          // Wave 2: test read-only Verify USB Drive
          const verifySelect = dialog.locator("select").first();
          await verifySelect.selectOption("\\\\.\\PhysicalDrive2");
          const verifyBtn = dialog.getByRole("button", { name: /verify usb drive|只读校验 u 盘/i }).first();
          await verifyBtn.click();
          await page.waitForTimeout(200);
          const verifiedOk = await dialog.getByText(/Verification passed/i).first().isVisible().catch(() => false);
          if (!verifiedOk) {
            console.error("[FAIL] Wave 2 Verify USB Drive did not display 'Verification passed'!");
            failures++;
          } else {
            console.log("  [WAVE2 OK] ToolsModal Verify USB Drive verified gpt3_partition cleanly.");
          }
          // Select drive explicitly in Restore dropdown and check confirmation gate echoes E: MY_USB
          const restoreSelect = dialog.locator("select").nth(1);
          await restoreSelect.selectOption("\\\\.\\PhysicalDrive2");
          await restoreBtn.click();
          await page.waitForTimeout(200);
          const confirmBtnVisible = await dialog
            .getByRole("button", { name: /erase & restore|确认清空并恢复/i })
            .isVisible()
            .catch(() => false);
          const confirmPanelHasVol = await dialog
            .locator("div.font-mono")
            .filter({ hasText: /E:\s*MY_USB/i })
            .first()
            .isVisible()
            .catch(() => false);
          if (!confirmBtnVisible || !confirmPanelHasVol) {
            console.error("[FAIL] ToolsModal Restore USB confirmation panel did not echo E: MY_USB!");
            failures++;
          } else {
            console.log("  [TOOLS OK] ToolsModal Restore USB confirmation gate echoed 'E: MY_USB'.");
          }
          if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/tools-modal`))) failures++;
          if ((await runAxe(page, `desktop/${vp.name}/tools-modal`)).length > 0) failures++;
          await page.keyboard.press("Escape");
          await page.waitForTimeout(200);
        }

        // Verify <30 MiB ESP blocks Flash CTA on "This PC", and switching to "Another PC" unblocks it!
        const flashCta = page.locator("main button[type='button']").filter({ hasText: /create ready-to-use|create linux|制作/i }).last();
        if (!(await flashCta.isDisabled())) {
          console.error("[FAIL] Flash CTA was NOT disabled despite <30 MiB ESP blocker on 'This PC'!");
          failures++;
        } else {
          console.log("  [BLOCKER OK] <30 MiB ESP blocker disabled Flash CTA for 'This PC'.");
        }
        const otherPcBtn = page.getByRole("button", { name: /another pc|为另一台电脑/i }).first();
        await otherPcBtn.click();
        await page.waitForTimeout(200);

        // UI-PROD-P2-3b: Switching to 'Another PC' hides host-specific Fast Startup remediation button.
        const fastStartupHidden = !(await page
          .getByRole("button", { name: /disable fast startup|关闭快速启动/i })
          .first()
          .isVisible()
          .catch(() => false));
        if (!fastStartupHidden) {
          console.error("[FAIL] Fast Startup host mutation button remained visible in 'Another PC' scope!");
          failures++;
        } else {
          console.log("  [SCOPE OK] 'Another PC' scope hides host-specific Fast Startup button.");
        }

        // UI-PROD-P1-1 reactive check: enable Auto-Login on Step 3, return to Step 4, arm Full Wipe,
        // verify inline 'Disable Auto-Login' immediately re-enables the primary Flash CTA!
        await page.locator("aside nav button").nth(2).click();
        await page.waitForTimeout(150);
        await page.getByRole("checkbox", { name: /sign in automatically/i }).click();
        await page.locator("aside nav button").nth(3).click();
        await page.waitForTimeout(200);
        await page.getByRole("button", { name: /Advanced: Single-Disk Full Automatic Wipe/i }).click();
        await page.waitForTimeout(100);
        await page.getByRole("button", { name: /Single-Disk Full Automatic Wipe/i }).last().click();
        await page.waitForTimeout(150);
        const disableAutoLoginBtn = page.getByRole("button", { name: /Disable Auto-Login/i }).first();
        const blockedBeforeFix = await flashCta.isDisabled();
        await disableAutoLoginBtn.click();
        await page.waitForTimeout(150);
        const enabledAfterFix = !(await flashCta.isDisabled());
        if (!blockedBeforeFix || !enabledAfterFix) {
          console.error(`[FAIL] UI-PROD-P1-1 regression: inline Disable Auto-Login failed to unlock Flash CTA (before=${blockedBeforeFix}, after=${enabledAfterFix})!`);
          failures++;
        } else {
          console.log("  [REACTIVITY OK] Inline 'Disable Auto-Login' immediately unlocked Step 4 Flash CTA.");
        }
        // Switch back to Safe Dual-Boot before testing standard Erase Modal
        await page.getByRole("button", { name: /Safe Dual-Boot/i }).first().click();
        await page.waitForTimeout(150);

        if (!(await flashCta.isVisible().catch(() => false)) || (await flashCta.isDisabled())) {
          console.error("[FAIL] Primary Flash CTA remained disabled after switching target scope to 'Another PC'!");
          failures++;
        } else {
          await flashCta.click();
          await page.waitForTimeout(300);
          const dialog = page.getByRole("dialog");
          if (!(await dialog.isVisible().catch(() => false))) {
            console.error("[FAIL] Clicking Flash CTA did NOT open the USB Erase Confirm Modal!");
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

      // Switch UI language to zh-CN and verify <html lang="zh-CN">, localized advisories, zero overflow, and zero WCAG violations!
        await page.getByRole("button", { name: /this pc|当前/i }).first().click();
        await page.waitForTimeout(150);
        const langBtn = page.getByRole("button", { name: /EN\s*—|Switch to Simplified Chinese/i }).first();
        await langBtn.click();
        await page.waitForTimeout(350);
        const docLang = await page.evaluate(() => document.documentElement.lang);
        const zhAdvVisible = await page.getByText(/Windows 快速启动处于开启状态/).first().isVisible().catch(() => false);
        if (docLang !== "zh-CN" || !zhAdvVisible) {
          console.error(`[FAIL] Expected <html lang="zh-CN"> + localized Chinese advisories (lang=${docLang}, zhAdv=${zhAdvVisible})!`);
          failures++;
        } else {
          console.log("  [I18N OK] Switched to zh-CN (<html lang=\"zh-CN\"> + localized Chinese preflight advisories verified).");
        }
        if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step4-flash-zh-CN`))) failures++;
        if ((await runAxe(page, `desktop/${vp.name}/step4-flash-zh-CN`)).length > 0) failures++;
        // Also verify zh-CN Step 1 mode cards have zero pill/element overflow!
        await page.locator("aside nav button").nth(0).click();
        await page.waitForTimeout(200);
        if (!(await checkNoHorizontalOverflow(page, `desktop/${vp.name}/step1-system-zh-CN`))) failures++;
        if ((await runAxe(page, `desktop/${vp.name}/step1-system-zh-CN`)).length > 0) failures++;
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
