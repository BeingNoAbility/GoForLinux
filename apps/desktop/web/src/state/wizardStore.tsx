import { useCallback, useEffect, useMemo, type ReactNode } from "react";
import { detectBrowserUiLang, loadDictionary } from "../i18n";
import { enrichBundledCatalog } from "../lib/catalogOverlay";
import { gflApi, subscribeDeepLinkRecipe } from "../lib/ipc";
import {
  decodeRecipeShareInput,
  hasRecipeParamInLocation,
  validateRecipe,
} from "../lib/recipe";
import {
  computePresetStatus,
  isRegionAllowed,
  materializeSoftwareSelection,
  type PresetStatusSummary,
} from "../lib/softwareModel";
import {
  evaluateWorkbenchReadiness,
  parseSshAuthorizedKeysInput,
  type WorkbenchReadinessSummary,
  type WorkbenchSection,
} from "../lib/validation";
import { announceStatus } from "../components/ui/LiveRegion";
import {
  applyThemeToDocument,
  subscribeSystemTheme,
  type ActiveUiMode,
} from "../lib/theme";
import { useBuildStore } from "../stores/buildStore";
import {
  BUNDLED_CATALOG,
  hasUrlRecipeInLocation,
  useEnvStore,
} from "../stores/envStore";
import { useHardwareStore } from "../stores/hardwareStore";
import {
  DEFAULT_PROXY,
  PREVIEW_UNSET_PASSWORD_SENTINEL,
  defaultImeForRegion,
  schedulePreferencesPersistence,
  useIntentStore,
  type ActiveRecipeBanner,
} from "../stores/intentStore";
import type {
  FieldValidationError,
  HostInfoResponse,
  LocalizationConfig,
  RemoteCatalog,
  WifiConfig,
} from "../types/gfl";

export { PREVIEW_UNSET_PASSWORD_SENTINEL, type ActiveRecipeBanner };

/**
 * Pure helper computing the host-default localization & IME patch to apply on startup.
 *
 * Critically checks ONLY `regionTouched` / `localeTouched` (NEVER `distroTouched` or
 * `outputModeTouched`) so clicking Bazzite or Linux To Go before `getHostDefaults()` resolves
 * NEVER leaves a Chinese/Japanese/Korean user silently stuck on `en_US.UTF-8`!
 */
export function computeHostDefaultsPatch(
  hostRes: HostInfoResponse,
  state: {
    regionTouched: boolean;
    localeTouched: boolean;
    localization: LocalizationConfig;
    experience: {
      ime_preset: "none" | "pinyin" | "mozc" | "hangul";
      cjk_font_tuning: boolean;
    };
  },
): {
  localization: LocalizationConfig;
  ime_preset: "none" | "pinyin" | "mozc" | "hangul";
  cjk_font_tuning: boolean;
} | null {
  if (state.regionTouched || state.localeTouched) {
    return null;
  }
  return {
    localization: {
      locale: hostRes.posix_locale,
      timezone: hostRes.timezone,
      keyboard_layout: hostRes.keyboard_layout,
      keyboard_variant: hostRes.keyboard_variant,
      region_profile: hostRes.region_profile,
    },
    ime_preset: defaultImeForRegion(hostRes.region_profile),
    cjk_font_tuning: hostRes.region_profile !== "global",
  };
}

export function useIsBusy(): boolean {
  const building = useBuildStore((s) => s.building);
  const restoringUsb = useBuildStore((s) => s.restoringUsb);
  const benchmarkingDiskId = useHardwareStore((s) => s.benchmarkingDiskId);
  return building || restoringUsb || benchmarkingDiskId !== null;
}

export function useEnvironment() {
  const appMode = useEnvStore((s) => s.appMode);
  const isTauri = useEnvStore((s) => s.isTauri);
  const uiLang = useEnvStore((s) => s.uiLang);
  const setUiLang = useEnvStore((s) => s.setUiLang);
  const t = useEnvStore((s) => s.t);
  const themePreference = useEnvStore((s) => s.themePreference);
  const resolvedTheme = useEnvStore((s) => s.resolvedTheme);
  const setThemePreference = useEnvStore((s) => s.setThemePreference);
  const uiModePreference = useEnvStore((s) => s.uiModePreference);
  const hasStartupRecipeLink = useEnvStore((s) => s.hasStartupRecipeLink);
  const setUiMode = useEnvStore((s) => s.setUiMode);
  const guidedStep = useEnvStore((s) => s.guidedStep);
  const setGuidedStep = useEnvStore((s) => s.setGuidedStep);
  const guidedPurpose = useEnvStore((s) => s.guidedPurpose);
  const setGuidedPurpose = useEnvStore((s) => s.setGuidedPurpose);
  const catalog = useEnvStore((s) => s.catalog);
  const catalogSource = useEnvStore((s) => s.catalogSource);
  const hostInfo = useEnvStore((s) => s.hostInfo);
  const hostPreflight = useEnvStore((s) => s.hostPreflight);
  const refreshingPreflight = useEnvStore((s) => s.refreshingPreflight);
  const refreshHostPreflight = useEnvStore((s) => s.refreshHostPreflight);
  const webDownloadOs = useEnvStore((s) => s.webDownloadOs);
  const setWebDownloadOs = useEnvStore((s) => s.setWebDownloadOs);
  const activeRecipeBanner = useIntentStore((s) => s.activeRecipeBanner);

  const activeUiMode: ActiveUiMode =
    uiModePreference !== null
      ? uiModePreference
      : hasStartupRecipeLink ||
          hasUrlRecipeInLocation() ||
          activeRecipeBanner !== null
        ? "guided"
        : "welcome";

  return {
    appMode,
    isTauri,
    uiLang,
    setUiLang,
    t,
    themePreference,
    resolvedTheme,
    setThemePreference,
    uiModePreference,
    activeUiMode,
    setUiMode,
    guidedStep,
    setGuidedStep,
    guidedPurpose,
    setGuidedPurpose,
    catalog,
    catalogSource,
    hostInfo,
    hostPreflight,
    refreshingPreflight,
    refreshHostPreflight,
    webDownloadOs,
    setWebDownloadOs,
  };
}

export function useIntentConfig() {
  const isBusy = useIsBusy();
  const isTauri = useEnvStore((s) => s.isTauri);
  const t = useEnvStore((s) => s.t);
  const catalog = useEnvStore((s) => s.catalog);

  const usbDisks = useHardwareStore((s) => s.usbDisks);
  const usbBenchmarks = useHardwareStore((s) => s.usbBenchmarks);
  const togoSpeedOverrideByDisk = useHardwareStore(
    (s) => s.togoSpeedOverrideByDisk,
  );
  const isoInspection = useHardwareStore((s) => s.isoInspection);
  const togoInspection = useHardwareStore((s) => s.togoInspection);
  const skipLocalChecksum = useHardwareStore((s) => s.skipLocalChecksum);

  const intent = useIntentStore();

  const autoLogin =
    intent.safetyMode === "full_wipe_unattended" &&
    intent.output.mode !== "linux_to_go"
      ? false
      : intent.preferredAutoLogin;

  const outputPath =
    intent.output.mode === "usb_uefi" || intent.output.mode === "linux_to_go"
      ? ""
      : intent.outputPaths[intent.output.mode];

  const visiblePresets = useMemo(
    () =>
      (catalog?.curated_presets ?? []).filter((p) =>
        isRegionAllowed(p.regions, intent.localization.region_profile),
      ),
    [catalog, intent.localization.region_profile],
  );

  const presetStatuses = useMemo(() => {
    const out: Record<string, PresetStatusSummary> = {};
    for (const p of visiblePresets) {
      out[p.id] = computePresetStatus(p, intent.software);
    }
    return out;
  }, [intent.software, visiblePresets]);

  const selectedAppCount =
    intent.software.curated_ids.length + intent.software.flatpak_ids.length;

  const parsedSshKeys = useMemo(
    () => parseSshAuthorizedKeysInput(intent.sshKeysInput),
    [intent.sshKeysInput],
  );

  const readiness: WorkbenchReadinessSummary = useMemo(() => {
    const v = t.step2.validation;
    const rm = t.flashExtras.readinessMsgs;
    const rawSummary = evaluateWorkbenchReadiness(
      {
        displayName: intent.displayName,
        username: intent.username,
        plainPassword: intent.plainPassword,
        confirmPassword: isTauri ? intent.confirmPassword : undefined,
        hostname: intent.hostname,
        timezone: intent.localization.timezone,
        keyboardVariant: intent.localization.keyboard_variant,
        wifi: intent.wifi,
        proxy: intent.proxy,
        githubMirror: intent.githubMirror,
        output: intent.output,
        outputPath,
        usbDisks,
        usbBenchmarks,
        togoSpeedOverrideByDisk,
        isoInspection,
        togoInspection,
        skipLocalChecksum,
        copyIsoToVentoy: intent.copyIsoToVentoy,
        sshAuthorizedKeys: parsedSshKeys,
        dotfilesRepo: intent.experience.dotfiles_repo ?? null,
      },
      {
        displayName: v.displayName,
        usernameFormat: v.usernameFormat,
        usernameReserved: (u) => `${v.usernameReserved}\`${u}\``,
        passwordShort: v.passwordShort,
        passwordMismatch: v.passwordMismatch,
        hostname: v.hostname,
        timezone: v.timezone,
        keyboardVariant: v.keyboardVariant,
        wifiSsid: v.wifiSsid,
        wifiPsk: v.wifiPsk,
        proxyEmpty: v.proxyEmpty,
        proxyInvalidUrl: (u) => `${v.proxyInvalidUrl}\`${u}\``,
        noProxyInvalid: v.noProxyInvalid,
        githubMirrorInvalid: t.accountExtras.githubMirrorInvalid,
        sshKeyInvalid: t.accountExtras.sshKeyInvalid,
        dotfilesInvalid: t.step1.dotfilesInvalid,
        displayNamePending: rm.displayNamePending,
        passwordPending: rm.passwordPending,
        passwordConfirmPending: rm.passwordConfirmPending,
        usbTargetMissing: rm.usbTargetMissing,
        outputPathMissing: rm.outputPathMissing,
        localIsoMissing: rm.localIsoMissing,
        localIsoLayoutInvalid: rm.localIsoLayoutInvalid,
        localIsoChecksumMismatch: rm.localIsoChecksumMismatch,
        togoDiskTooSmall: rm.togoDiskTooSmall,
        togoSpeedTooSlow: rm.togoSpeedTooSlow,
        localToGoImageMissing: rm.localToGoImageMissing,
        localToGoImageInvalidExt: rm.localToGoImageInvalidExt,
      },
    );
    if (isTauri) {
      return rawSummary;
    }
    const webIssues = rawSummary.issues.filter(
      (iss) => iss.section === "system" || iss.section === "apps",
    );
    const webStatus: Record<
      WorkbenchSection,
      "ready" | "incomplete" | "error"
    > = {
      system: "ready",
      apps: "ready",
      account: "ready",
      flash: "ready",
    };
    for (const iss of webIssues) {
      if (iss.kind === "invalid") {
        webStatus[iss.section] = "error";
      } else if (webStatus[iss.section] === "ready") {
        webStatus[iss.section] = "incomplete";
      }
    }
    return {
      ...rawSummary,
      issues: webIssues,
      sectionStatus: webStatus,
      canBuild: webIssues.length === 0,
    };
  }, [
    intent.copyIsoToVentoy,
    intent.displayName,
    intent.experience.dotfiles_repo,
    intent.hostname,
    intent.localization.keyboard_variant,
    intent.localization.timezone,
    intent.output,
    intent.plainPassword,
    intent.confirmPassword,
    intent.proxy,
    intent.githubMirror,
    intent.username,
    intent.wifi,
    isTauri,
    isoInspection,
    togoInspection,
    outputPath,
    parsedSshKeys,
    skipLocalChecksum,
    t.accountExtras.githubMirrorInvalid,
    t.accountExtras.sshKeyInvalid,
    t.flashExtras.readinessMsgs,
    t.step1.dotfilesInvalid,
    t.step2.validation,
    togoSpeedOverrideByDisk,
    usbBenchmarks,
    usbDisks,
  ]);

  const visibleFieldError = useCallback(
    (field: string): string | undefined => {
      if (intent.backendErrors[field]) return intent.backendErrors[field];
      const err = readiness.fieldErrors[field];
      if (!err) return undefined;
      if (
        (field === "password" && intent.plainPassword.length === 0) ||
        (field === "password.confirm" && intent.confirmPassword.length === 0) ||
        (field === "identity.display_name" && !intent.displayName.trim()) ||
        (field === "identity.username" && !intent.username.trim()) ||
        (field === "identity.hostname" && !intent.hostname.trim())
      ) {
        if (!intent.submitAttempted && !intent.touchedFields[field]) {
          return undefined;
        }
      }
      if (intent.submitAttempted || intent.touchedFields[field]) {
        return err;
      }
      return undefined;
    },
    [
      intent.backendErrors,
      intent.confirmPassword.length,
      intent.displayName,
      intent.hostname,
      intent.plainPassword.length,
      intent.submitAttempted,
      intent.touchedFields,
      intent.username,
      readiness.fieldErrors,
    ],
  );

  return {
    isBusy,
    section: intent.section,
    setSection: intent.setSection,
    pendingFocusDomId: intent.pendingFocusDomId,
    clearPendingFocus: intent.clearPendingFocus,
    jumpToField: intent.jumpToField,
    distroId: intent.distroId,
    setDistroId: intent.setDistroId,
    applyGuidedPurpose: intent.applyGuidedPurpose,
    safetyMode: intent.safetyMode,
    setSafetyMode: intent.setSafetyMode,
    includeLiveEntry: intent.includeLiveEntry,
    setIncludeLiveEntry: intent.setIncludeLiveEntry,
    displayName: intent.displayName,
    setDisplayName: intent.setDisplayName,
    username: intent.username,
    setUsername: intent.setUsername,
    usernameTouched: intent.usernameTouched,
    plainPassword: intent.plainPassword,
    setPlainPassword: intent.setPlainPassword,
    confirmPassword: intent.confirmPassword,
    setConfirmPassword: intent.setConfirmPassword,
    hostname: intent.hostname,
    setHostname: intent.setHostname,
    hostnameTouched: intent.hostnameTouched,
    autoLogin,
    setAutoLogin: intent.setAutoLogin,
    sshKeysInput: intent.sshKeysInput,
    setSshKeysInput: intent.setSshKeysInput,
    enableSshServer: intent.enableSshServer,
    setEnableSshServer: intent.setEnableSshServer,
    localization: intent.localization,
    setLocalization: intent.setLocalization,
    switchRegion: intent.switchRegion,
    regionPrunedNotice: intent.regionPrunedNotice,
    dismissRegionPrunedNotice: intent.dismissRegionPrunedNotice,
    wifi: intent.wifi,
    setWifi: intent.setWifi,
    proxy: intent.proxy,
    setProxy: intent.setProxy,
    useMirrors: intent.useMirrors,
    setUseMirrors: intent.setUseMirrors,
    githubMirror: intent.githubMirror,
    setGithubMirror: intent.setGithubMirror,
    experience: intent.experience,
    setExperience: intent.setExperience,
    toggleGamingReadyExplicit: intent.toggleGamingReadyExplicit,
    pendingRecipeDotfilesRepo: intent.pendingRecipeDotfilesRepo,
    allowPendingRecipeDotfiles: intent.allowPendingRecipeDotfiles,
    setAllowPendingRecipeDotfiles: intent.setAllowPendingRecipeDotfiles,
    software: intent.software,
    softwareTouched: intent.softwareTouched,
    selectedAppCount,
    presetStatuses,
    preservedAppsNotice: intent.preservedAppsNotice,
    dismissPreservedAppsNotice: intent.dismissPreservedAppsNotice,
    togglePreset: intent.togglePreset,
    toggleCuratedApp: intent.toggleCuratedApp,
    toggleFlatpakApp: intent.toggleFlatpakApp,
    clearAllSelectedApps: intent.clearAllSelectedApps,
    output: intent.output,
    setOutput: intent.setOutput,
    targetPcScope: intent.targetPcScope,
    setTargetPcScope: intent.setTargetPcScope,
    outputPath,
    setOutputPath: intent.setOutputPath,
    ventoyImagePath: intent.ventoyImagePath,
    setVentoyImagePath: intent.setVentoyImagePath,
    copyIsoToVentoy: intent.copyIsoToVentoy,
    setCopyIsoToVentoy: intent.setCopyIsoToVentoy,
    replaceVentoyTemplates: intent.replaceVentoyTemplates,
    setReplaceVentoyTemplates: intent.setReplaceVentoyTemplates,
    activeRecipeBanner: intent.activeRecipeBanner,
    dismissRecipeBanner: intent.dismissRecipeBanner,
    recipeToast: intent.recipeToast,
    setRecipeToast: intent.setRecipeToast,
    applyRecipe: intent.applyRecipe,
    exportCurrentRecipe: intent.exportCurrentRecipe,
    importRecipeFromInput: intent.importRecipeFromInput,
    resetSavedPreferences: intent.resetSavedPreferences,
    buildMaterializedIntent: intent.buildMaterializedIntent,
    buildPreviewIntent: intent.buildPreviewIntent,
    touchedFields: intent.touchedFields,
    markFieldTouched: intent.markFieldTouched,
    submitAttempted: intent.submitAttempted,
    markSubmitAttempted: intent.markSubmitAttempted,
    readiness,
    visibleFieldError,
  };
}

export function useDiagnostics() {
  const isBusy = useIsBusy();
  const hw = useHardwareStore();

  const triggerSpeedtest = useCallback(async () => {
    if (isBusy) return;
    const s = useIntentStore.getState();
    await useHardwareStore
      .getState()
      .runSpeedtestFor(
        s.distroId,
        s.localization.region_profile,
        s.localization.timezone,
        s.proxy,
        s.useMirrors,
      );
  }, [isBusy]);

  const setIncludeFixedUsb = useCallback(
    (v: boolean) => {
      if (isBusy) return;
      useHardwareStore.getState().setIncludeFixedUsbFlag(v);
      void useHardwareStore
        .getState()
        .refreshUsbDisks(v)
        .then((disks) => useIntentStore.getState().syncUsbTargetSelection(disks));
    },
    [isBusy],
  );

  const refreshUsbDisks = useCallback(async (includeFixed?: boolean) => {
    const disks = await useHardwareStore.getState().refreshUsbDisks(includeFixed);
    useIntentStore.getState().syncUsbTargetSelection(disks);
  }, []);

  const runUsbBenchmark = useCallback(
    async (diskId: string) =>
      useHardwareStore.getState().runUsbBenchmark(diskId, isBusy),
    [isBusy],
  );

  const deleteCachedIsoFile = useCallback(
    async (filename: string) =>
      useHardwareStore.getState().deleteCachedIsoFile(filename, isBusy),
    [isBusy],
  );

  const clearOfflineCacheFiles = useCallback(
    async () => useHardwareStore.getState().clearOfflineCacheFiles(isBusy),
    [isBusy],
  );

  const refreshVentoyTargets = useCallback(async (customDir?: string | null) => {
    const distroId = useIntentStore.getState().distroId;
    const targets = await useHardwareStore
      .getState()
      .refreshVentoyTargets(distroId, customDir);
    useIntentStore.getState().syncVentoyTargetDefaults(targets[0]);
  }, []);

  const removeVentoyRecipeEntry = useCallback(
    async (ventoyRoot: string, templatePath: string) => {
      const distroId = useIntentStore.getState().distroId;
      await useHardwareStore
        .getState()
        .removeVentoyRecipeEntry(distroId, ventoyRoot, templatePath, isBusy);
    },
    [isBusy],
  );

  const inspectLocalIso = useCallback(
    async (path: string, verifyChecksum: boolean) => {
      const s = useIntentStore.getState();
      await useHardwareStore
        .getState()
        .inspectLocalIso(
          path,
          s.distroId,
          verifyChecksum,
          s.proxy,
          isBusy,
          s.githubMirror,
        );
    },
    [isBusy],
  );

  const inspectLocalToGoImage = useCallback(
    async (path: string, verifyChecksum: boolean) => {
      const s = useIntentStore.getState();
      await useHardwareStore
        .getState()
        .inspectLocalToGoImage(
          path,
          s.distroId,
          verifyChecksum,
          s.proxy,
          isBusy,
          s.githubMirror,
        );
    },
    [isBusy],
  );

  const setSkipLocalChecksum = useCallback(
    (v: boolean) => {
      if (isBusy) return;
      useHardwareStore.getState().setSkipLocalChecksum(v);
    },
    [isBusy],
  );

  const importWindowsWifi = useCallback(async (): Promise<WifiConfig | null> => {
    if (isBusy) return null;
    const t = useEnvStore.getState().t;
    useHardwareStore.getState().setWifiImporting(true);
    useHardwareStore.getState().setWifiNote(null);
    try {
      const outcome = await gflApi.readCurrentWifiDetailed();
      if (outcome.status === "imported") {
        useIntentStore.getState().setWifi(outcome.wifi);
        return outcome.wifi;
      }
      if (outcome.status === "enterprise_unsupported") {
        useHardwareStore
          .getState()
          .setWifiNote(
            `${t.flashExtras.enterpriseWifiPrefix} "${outcome.ssid}" (${outcome.auth}) — ${t.flashExtras.enterpriseWifiDetail}`,
          );
        return null;
      }
      useHardwareStore.getState().setWifiNote(t.step2.noActiveWifi);
      return null;
    } catch (e: unknown) {
      useHardwareStore
        .getState()
        .setWifiNote(e instanceof Error ? e.message : String(e));
      return null;
    } finally {
      useHardwareStore.getState().setWifiImporting(false);
    }
  }, [isBusy]);

  return {
    mirrors: hw.mirrors,
    speedtest: hw.speedtest,
    speedtesting: hw.speedtesting,
    speedtestError: hw.speedtestError,
    triggerSpeedtest,
    includeFixedUsb: hw.includeFixedUsb,
    setIncludeFixedUsb,
    usbDisks: hw.usbDisks,
    refreshUsbDisks,
    usbBenchmarks: hw.usbBenchmarks,
    togoSpeedOverrideByDisk: hw.togoSpeedOverrideByDisk,
    setToGoSpeedOverride: hw.setToGoSpeedOverride,
    benchmarkingDiskId: hw.benchmarkingDiskId,
    benchmarkError: hw.benchmarkError,
    runUsbBenchmark,
    isoCache: hw.isoCache,
    refreshIsoCache: hw.refreshIsoCache,
    deleteCachedIsoFile,
    offlineCache: hw.offlineCache,
    clearingOfflineCache: hw.clearingOfflineCache,
    refreshOfflineCache: hw.refreshOfflineCache,
    clearOfflineCacheFiles,
    ventoyTargets: hw.ventoyTargets,
    refreshVentoyTargets,
    ventoyRecipes: hw.ventoyRecipes,
    loadingVentoyRecipes: hw.loadingVentoyRecipes,
    refreshVentoyRecipes: hw.refreshVentoyRecipes,
    removeVentoyRecipeEntry,
    isoInspection: hw.isoInspection,
    setIsoInspection: hw.setIsoInspection,
    inspectingIso: hw.inspectingIso,
    isoInspectError: hw.isoInspectError,
    inspectLocalIso,
    invalidateIsoInspection: hw.invalidateIsoInspection,
    togoInspection: hw.togoInspection,
    inspectingToGo: hw.inspectingToGo,
    togoInspectError: hw.togoInspectError,
    inspectLocalToGoImage,
    invalidateToGoInspection: hw.invalidateToGoInspection,
    skipLocalChecksum: hw.skipLocalChecksum,
    setSkipLocalChecksum,
    knownFlatpaks: hw.knownFlatpaks,
    registerFlatpakCards: hw.registerFlatpakCards,
    flathubQuery: hw.flathubQuery,
    setFlathubQuery: hw.setFlathubQuery,
    flathubCategory: hw.flathubCategory,
    setFlathubCategory: hw.setFlathubCategory,
    flathubResults: hw.flathubResults,
    flathubSearching: hw.flathubSearching,
    wifiImporting: hw.wifiImporting,
    wifiNote: hw.wifiNote,
    setWifiNote: hw.setWifiNote,
    importWindowsWifi,
  };
}

export function useBuildPipeline() {
  const isBusy = useIsBusy();
  const b = useBuildStore();
  const { readiness, outputPath } = useIntentConfig();

  const restoreSelectedUsb = useCallback(
    async (label?: string, overrideDiskId?: string): Promise<boolean> => {
      if (isBusy) return false;
      const targetId =
        overrideDiskId ?? useIntentStore.getState().output.target_disk_id;
      if (!targetId) return false;
      const hw = useHardwareStore.getState();
      const selectedDisk = hw.usbDisks.find((d) => d.disk_id === targetId);
      return await useBuildStore.getState().runRestoreUsb({
        diskId: targetId,
        label,
        allowFixedUsb: hw.includeFixedUsb,
        expectedDiskSize: selectedDisk?.size_bytes ?? null,
        expectedDiskSerial: selectedDisk?.serial ?? null,
        onSuccess: async () => {
          useHardwareStore.getState().clearDiskBenchmark(targetId);
          const disks = await useHardwareStore.getState().refreshUsbDisks();
          useIntentStore.getState().syncUsbTargetSelection(disks);
        },
      });
    },
    [isBusy],
  );

  const startBuild = useCallback(async () => {
    if (isBusy) return;
    const intentState = useIntentStore.getState();
    intentState.markSubmitAttempted();
    if (!readiness.canBuild) {
      const firstIssue = readiness.issues[0];
      if (firstIssue) {
        intentState.jumpToField(firstIssue.section, firstIssue.domId);
        announceStatus(firstIssue.message, "assertive");
      }
      return;
    }

    intentState.setBackendErrors({});
    try {
      const materialized = await intentState.buildMaterializedIntent();
      await gflApi.validateIntent(materialized);

      const hw = useHardwareStore.getState();
      const selectedDisk = hw.usbDisks.find(
        (d) => d.disk_id === materialized.output.target_disk_id,
      );
      await useBuildStore.getState().runBuildRequest(
        {
          intent: materialized,
          output_path: outputPath.trim() || null,
          allow_fixed_usb: hw.includeFixedUsb,
          expected_disk_size: selectedDisk?.size_bytes ?? null,
          expected_disk_serial: selectedDisk?.serial ?? null,
          skip_local_checksum: hw.skipLocalChecksum,
          ventoy_image_path:
            materialized.output.mode === "ventoy_bundle"
              ? intentState.ventoyImagePath
              : null,
          copy_iso_to_ventoy:
            materialized.output.mode === "ventoy_bundle"
              ? intentState.copyIsoToVentoy
              : false,
          replace_ventoy_templates:
            materialized.output.mode === "ventoy_bundle"
              ? intentState.replaceVentoyTemplates
              : false,
          allow_slow_togo_override:
            materialized.output.mode === "linux_to_go" &&
            selectedDisk !== undefined &&
            Boolean(hw.togoSpeedOverrideByDisk[selectedDisk.disk_id]),
        },
        () => {
          void useHardwareStore.getState().refreshIsoCache();
          void useHardwareStore.getState().refreshOfflineCache();
          if (
            materialized.output.mode === "ventoy_bundle" &&
            outputPath.trim()
          ) {
            void useHardwareStore
              .getState()
              .refreshVentoyTargets(materialized.target.distro_id, outputPath.trim())
              .then((targets) =>
                useIntentStore.getState().syncVentoyTargetDefaults(targets[0]),
              );
            void useHardwareStore
              .getState()
              .refreshVentoyRecipes(outputPath.trim());
          }
        },
      );
    } catch (err: unknown) {
      if (Array.isArray(err)) {
        const msg = useIntentStore
          .getState()
          .applyBackendFieldErrors(err as FieldValidationError[]);
        useBuildStore.setState({ buildError: msg });
      }
    }
  }, [isBusy, outputPath, readiness.canBuild, readiness.issues]);

  return {
    building: b.building,
    cancellingBuild: b.cancellingBuild,
    restoringUsb: b.restoringUsb,
    isBusy,
    pipelineEvents: b.pipelineEvents,
    maxProgressPct: b.maxProgressPct,
    buildError: b.buildError,
    buildResult: b.buildResult,
    restoreUsbError: b.restoreUsbError,
    restoreUsbResult: b.restoreUsbResult,
    clearBuildFeedback: b.clearBuildFeedback,
    clearRestoreUsbStatus: b.clearRestoreUsbStatus,
    restoreSelectedUsb,
    cancelActiveBuild: b.cancelActiveBuild,
    startBuild,
  };
}

/**
 * Lightweight lifecycle coordinator for Zustand stores:
 * - Lazily loads the initial UI locale bundle & syncs `<html lang>` + seeded Flatpak labels
 * - Debounces `localStorage` preference persistence (300ms)
 * - Runs Flathub search ONLY when the Apps panel is open (debounced 300ms, never on proxy edits)
 * - Bootstraps catalog, host defaults, preflight, startup recipes, and live Tauri deep links
 */
export function WizardProvider({ children }: { children: ReactNode }) {
  const isTauri = useEnvStore((s) => s.isTauri);
  const uiLang = useEnvStore((s) => s.uiLang);
  const themePreference = useEnvStore((s) => s.themePreference);
  const uiModePreference = useEnvStore((s) => s.uiModePreference);
  const hasStartupRecipeLink = useEnvStore((s) => s.hasStartupRecipeLink);
  const guidedStep = useEnvStore((s) => s.guidedStep);
  const section = useIntentStore((s) => s.section);
  const activeRecipeBanner = useIntentStore((s) => s.activeRecipeBanner);
  const outputMode = useIntentStore((s) => s.output.mode);
  const ventoyBundlePath = useIntentStore((s) => s.outputPaths.ventoy_bundle);
  const flathubQuery = useHardwareStore((s) => s.flathubQuery);
  const building = useBuildStore((s) => s.building);
  const restoringUsb = useBuildStore((s) => s.restoringUsb);

  // Sync light/dark theme attribute on <html> and react to OS theme changes when set to "system".
  useEffect(() => {
    const resolved = applyThemeToDocument(themePreference);
    useEnvStore.getState().setResolvedTheme(resolved);
    if (themePreference !== "system") return;
    return subscribeSystemTheme((isDark) => {
      const next = applyThemeToDocument("system", isDark);
      useEnvStore.getState().setResolvedTheme(next);
    });
  }, [themePreference]);

  // While a build or USB restore is running on Desktop, keep Guided mode pinned to Step 4 progress view
  // and keep Expert mode focused on the Flash progress panel when a build is active.
  useEffect(() => {
    if (isTauri && (building || restoringUsb)) {
      if (useEnvStore.getState().guidedStep !== 3) {
        useEnvStore.getState().setGuidedStep(3);
      }
    }
    if (isTauri && building && useIntentStore.getState().section !== "flash") {
      useIntentStore.getState().setSection("flash");
    }
  }, [building, isTauri, restoringUsb]);

  // Sync <html lang>, lazily load active locale bundle, and relocalize seeded Flatpak labels.
  useEffect(() => {
    let active = true;
    if (typeof document !== "undefined") {
      document.documentElement.lang = uiLang;
    }
    useHardwareStore.getState().relocalizeSeededFlatpaks(uiLang);
    void loadDictionary(uiLang).then((dict) => {
      if (active && useEnvStore.getState().uiLang === uiLang) {
        useEnvStore.setState({ t: dict });
      }
    });
    return () => {
      active = false;
    };
  }, [uiLang]);

  // Subscribe to debounced non-secret preference persistence (300ms).
  useEffect(() => {
    const unsubIntent = useIntentStore.subscribe(() => {
      schedulePreferencesPersistence();
    });
    const unsubEnv = useEnvStore.subscribe((state, prev) => {
      if (
        state.uiLang !== prev.uiLang ||
        state.themePreference !== prev.themePreference ||
        state.uiModePreference !== prev.uiModePreference
      ) {
        schedulePreferencesPersistence();
      }
    });
    return () => {
      unsubIntent();
      unsubEnv();
    };
  }, []);

  // Only query Flathub when either the Expert Apps panel or the Guided Apps step is active.
  const effectiveMode =
    uiModePreference ??
    (hasStartupRecipeLink || hasUrlRecipeInLocation() || activeRecipeBanner !== null
      ? "guided"
      : "welcome");
  const isAppsViewActive =
    (effectiveMode === "expert" && section === "apps") ||
    (effectiveMode === "guided" &&
      ((isTauri && guidedStep === 2) || (!isTauri && guidedStep === 1)));

  useEffect(() => {
    if (!isAppsViewActive) return;
    const timer = window.setTimeout(() => {
      const proxy = useIntentStore.getState().proxy;
      void useHardwareStore.getState().searchFlathub(flathubQuery, proxy);
    }, 300);
    return () => {
      window.clearTimeout(timer);
    };
  }, [isAppsViewActive, flathubQuery]);

  // Refresh Ventoy installed recipes when Ventoy path changes in Desktop mode.
  useEffect(() => {
    if (!isTauri || outputMode !== "ventoy_bundle") return;
    const trimmed = ventoyBundlePath.trim();
    if (!trimmed) {
      useHardwareStore.setState({ ventoyRecipes: [] });
      return;
    }
    void useHardwareStore.getState().refreshVentoyRecipes(trimmed);
  }, [isTauri, outputMode, ventoyBundlePath]);

  // Listen for live `goforlinux://recipe?r=...` single-instance deep links in Desktop mode.
  useEffect(() => {
    if (!isTauri) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void subscribeDeepLinkRecipe((recipe) => {
      if (!active) return;
      try {
        const cat = useEnvStore.getState().catalog;
        const validated = validateRecipe(recipe, cat);
        useEnvStore.getState().setHasStartupRecipeLink(true);
        useIntentStore.getState().applyRecipe(validated, cat);
      } catch {
        // Ignore malformed deep link payloads
      }
    }).then((fn) => {
      if (active) {
        unlisten = fn;
      } else {
        fn();
      }
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [isTauri]);

  // One-time bootstrap: catalog, preflight, host defaults, startup recipe, initial speedtest.
  useEffect(() => {
    let active = true;

    if (isTauri) {
      void gflApi
        .getHostPreflight()
        .then((pf) => {
          if (active) useEnvStore.getState().setHostPreflight(pf);
        })
        .catch(() => {});

      void useHardwareStore
        .getState()
        .refreshUsbDisks(false)
        .then((disks) => {
          if (active) useIntentStore.getState().syncUsbTargetSelection(disks);
        });
      void useHardwareStore.getState().refreshIsoCache();
      void useHardwareStore.getState().refreshOfflineCache();
      void useHardwareStore
        .getState()
        .refreshVentoyTargets(useIntentStore.getState().distroId, null)
        .then((targets) => {
          if (active) {
            useIntentStore.getState().syncVentoyTargetDefaults(targets[0]);
          }
        });
    }

    // 1. Immediately detect & apply host defaults IN PARALLEL (never blocked behind the remote
    //    catalog fetch, which can take up to 10s to fall back on restricted networks).
    const hostDefaultsPromise = gflApi
      .getHostDefaults()
      .then((hostRes) => {
        if (!active || !hostRes) return null;
        useEnvStore.getState().setHostInfo(hostRes);

        if (!useEnvStore.getState().uiLangTouched) {
          const detected = detectBrowserUiLang(hostRes.os_locale);
          if (detected !== useEnvStore.getState().uiLang) {
            useEnvStore.getState().setUiLang(detected, false);
          }
        }

        const intentNow = useIntentStore.getState();
        if (
          !intentNow.outputModeTouched &&
          !hostRes.supports_usb_flashing &&
          isTauri
        ) {
          useIntentStore.setState((prev) => ({
            output: { ...prev.output, mode: "virtual_usb_image" },
          }));
        }

        const patch = computeHostDefaultsPatch(hostRes, intentNow);
        if (patch) {
          const catNow = useEnvStore.getState().catalog;
          const cnStarterSw =
            !intentNow.softwareTouched &&
            patch.localization.region_profile === "cn"
              ? materializeSoftwareSelection(
                  {
                    preset_ids: ["everyday", "cn_daily"],
                    curated_ids: [],
                    flatpak_ids: [],
                  },
                  intentNow.experience.gaming_ready,
                  "cn",
                  catNow,
                )
              : null;
          useIntentStore.setState((prev) => ({
            localization: patch.localization,
            experience: {
              ...prev.experience,
              ime_preset: patch.ime_preset,
              cjk_font_tuning: patch.cjk_font_tuning,
            },
            ...(cnStarterSw
              ? {
                  software: cnStarterSw.software,
                  softwareAttribution: cnStarterSw.attribution,
                }
              : {}),
          }));
        }

        const refreshed = useIntentStore.getState();
        if (refreshed.useMirrors && !useHardwareStore.getState().hasRunSpeedtest()) {
          void useHardwareStore
            .getState()
            .runSpeedtestFor(
              refreshed.distroId,
              refreshed.localization.region_profile,
              refreshed.localization.timezone,
              refreshed.proxy ?? DEFAULT_PROXY,
              true,
            );
        }
        return hostRes;
      })
      .catch(() => null);

    // 2. Refresh signed catalog & apply any startup/URL recipe independently of host defaults.
    (async () => {
      let activeCatalog: RemoteCatalog = BUNDLED_CATALOG;
      try {
        const catRes = await gflApi.getCatalog(
          useIntentStore.getState().githubMirror,
        );
        const enriched = enrichBundledCatalog(catRes.catalog);
        if (active) {
          useEnvStore.getState().setCatalog(enriched, catRes.source);
        }
        activeCatalog = enriched;
      } catch {
        activeCatalog = BUNDLED_CATALOG;
      }

      let startupRecipe = null;
      let cameFromTauriStartupArg = false;
      if (
        typeof window !== "undefined" &&
        hasRecipeParamInLocation(window.location.hash, window.location.search)
      ) {
        const rawUrlToken = hasRecipeParamInLocation(window.location.hash, "")
          ? window.location.hash
          : window.location.href;
        try {
          const imported = await gflApi
            .importRecipe(rawUrlToken)
            .catch(() => decodeRecipeShareInput(rawUrlToken, activeCatalog));
          startupRecipe = validateRecipe(imported, activeCatalog);
        } catch {
          startupRecipe = null;
        }
      }
      if (!startupRecipe && isTauri) {
        try {
          const fromCliOrProtocol = await gflApi.getStartupRecipe();
          if (fromCliOrProtocol) {
            startupRecipe = validateRecipe(fromCliOrProtocol, activeCatalog);
            cameFromTauriStartupArg = true;
          }
        } catch {
          startupRecipe = null;
        }
      }

      const hostRes = await hostDefaultsPromise;
      if (!active) return;

      if (startupRecipe) {
        useEnvStore.getState().setHasStartupRecipeLink(true);
        if (cameFromTauriStartupArg) {
          void gflApi.ackStartupRecipe().catch(() => {});
        }
        if (hostRes) {
          useIntentStore.setState((prev) => ({
            localization: {
              ...prev.localization,
              timezone: hostRes.timezone,
              keyboard_layout: hostRes.keyboard_layout,
              keyboard_variant: hostRes.keyboard_variant,
            },
          }));
        }
        useIntentStore.getState().applyRecipe(startupRecipe, activeCatalog);
      }
    })();

    return () => {
      active = false;
    };
  }, [isTauri]);

  return <>{children}</>;
}
