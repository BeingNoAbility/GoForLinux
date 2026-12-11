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
const catalogPath = path.resolve(
  __dirname,
  "../../../../catalog/catalog.v1.json",
);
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
  assert.equal(computePresetStatus(gaming, withoutDiscord.software).state, "partial");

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

test("declarative readiness separates gentle incomplete password from invalid field errors", () => {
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
});
