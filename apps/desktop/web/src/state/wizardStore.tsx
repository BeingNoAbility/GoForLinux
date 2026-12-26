import { useCallback, useEffect, useMemo, type ReactNode } from "react";
import { useShallow } from "zustand/react/shallow";
import { detectBrowserUiLang, loadDictionary } from "../i18n";
import { gflApi, subscribeDeepLinkRecipe } from "../lib/ipc";
import {
  decodeRecipeShareInput,
  hasRecipeParamInLocation,
  validateRecipe,
} from "../lib/recipe";
import {
  computePresetStatus,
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
  defaultImeForLocale,
  isCjkLocale,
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
 * Evaluates each of the 5 environment domains (`region_profile`, `locale`, `ime_preset`,
 * `timezone`, `keyboard`) independently against its own touched flag (and NEVER checks
 * `distroTouched` / `outputModeTouched`), so switching mirrors before startup completes
 * never breaks host locale/IME/keyboard detection, and customizing one field never lets
 * host detection clobber it on relaunch.
 */
export function computeHostDefaultsPatch(
  hostRes: HostInfoResponse,
  state: {
    regionTouched: boolean;
    localeTouched: boolean;
    imeTouched?: boolean;
    timezoneTouched?: boolean;
    keyboardTouched?: boolean;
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
  const imeTouched = state.imeTouched ?? false;
  const timezoneTouched = state.timezoneTouched ?? false;
  const keyboardTouched = state.keyboardTouched ?? false;

  if (
    state.regionTouched &&
    state.localeTouched &&
    imeTouched &&
    timezoneTouched &&
    keyboardTouched
  ) {
    return null;
  }

  const nextLocale = state.localeTouched
    ? state.localization.locale
    : hostRes.posix_locale;
  const nextTimezone = timezoneTouched
    ? state.localization.timezone
    : hostRes.timezone;
  const nextKeyboardLayout = keyboardTouched
    ? state.localization.keyboard_layout
    : hostRes.keyboard_layout;
  const nextKeyboardVariant = keyboardTouched
    ? state.localization.keyboard_variant
    : hostRes.keyboard_variant;
  const nextRegion = state.regionTouched
    ? state.localization.region_profile
    : hostRes.region_profile;

  const nextIme = imeTouched
    ? state.experience.ime_preset
    : defaultImeForLocale(nextLocale);
  const nextCjk = imeTouched
    ? state.experience.cjk_font_tuning || isCjkLocale(nextLocale)
    : isCjkLocale(nextLocale) || nextIme !== "none";

  const locChanged =
    nextLocale !== state.localization.locale ||
    nextTimezone !== state.localization.timezone ||
    nextKeyboardLayout !== state.localization.keyboard_layout ||
    nextKeyboardVariant !== state.localization.keyboard_variant ||
    nextRegion !== state.localization.region_profile;
  const expChanged =
    nextIme !== state.experience.ime_preset ||
    nextCjk !== state.experience.cjk_font_tuning;

  if (!locChanged && !expChanged) {
    return null;
  }

  return {
    localization: {
      locale: nextLocale,
      timezone: nextTimezone,
      keyboard_layout: nextKeyboardLayout,
      keyboard_variant: nextKeyboardVariant,
      region_profile: nextRegion,
    },
    ime_preset: nextIme,
    cjk_font_tuning: nextCjk,
  };
}

export function useIsBusy(): boolean {
  const building = useBuildStore((s) => s.building);
  const restoringUsb = useBuildStore((s) => s.restoringUsb);
  const benchmarkingDiskId = useHardwareStore((s) => s.benchmarkingDiskId);
  return building || restoringUsb || benchmarkingDiskId !== null;
}

export function useEnvironment() {
  const env = useEnvStore(
    useShallow((s) => ({
      appMode: s.appMode,
      isTauri: s.isTauri,
      uiLang: s.uiLang,
      setUiLang: s.setUiLang,
      t: s.t,
      themePreference: s.themePreference,
      resolvedTheme: s.resolvedTheme,
      setThemePreference: s.setThemePreference,
      uiModePreference: s.uiModePreference,
      hasStartupRecipeLink: s.hasStartupRecipeLink,
      setUiMode: s.setUiMode,
      guidedStep: s.guidedStep,
      setGuidedStep: s.setGuidedStep,
      guidedPurpose: s.guidedPurpose,
      setGuidedPurpose: s.setGuidedPurpose,
      catalog: s.catalog,
      catalogSource: s.catalogSource,
      hostInfo: s.hostInfo,
      hostPreflight: s.hostPreflight,
      refreshingPreflight: s.refreshingPreflight,
      refreshHostPreflight: s.refreshHostPreflight,
      webDownloadOs: s.webDownloadOs,
      setWebDownloadOs: s.setWebDownloadOs,
      availableUpdate: s.availableUpdate,
      updateBannerDismissed: s.updateBannerDismissed,
      dismissUpdateBanner: s.dismissUpdateBanner,
      envModalOpen: s.envModalOpen,
      envModalFocusDomId: s.envModalFocusDomId,
      openEnvModal: s.openEnvModal,
      closeEnvModal: s.closeEnvModal,
      clearEnvModalFocusDomId: s.clearEnvModalFocusDomId,
    })),
  );
  const activeRecipeBanner = useIntentStore((s) => s.activeRecipeBanner);

  const activeUiMode: ActiveUiMode =
    env.uiModePreference !== null
      ? env.uiModePreference
      : env.hasStartupRecipeLink ||
          hasUrlRecipeInLocation() ||
          activeRecipeBanner !== null
        ? "guided"
        : "welcome";

  return {
    ...env,
    activeUiMode,
  };
}

/** Pure snapshot readiness helper used by `useBuildPipeline` without subscribing to `useIntentStore`. */
function evaluateCurrentReadinessSnapshot(): {
  readiness: WorkbenchReadinessSummary;
  outputPath: string;
} {
  const env = useEnvStore.getState();
  const intent = useIntentStore.getState();
  const hw = useHardwareStore.getState();
  const outputPath =
    intent.output.mode === "usb_uefi" || intent.output.mode === "linux_to_go"
      ? ""
      : intent.outputPaths[intent.output.mode];
  const currentDistro =
    env.catalog?.distros.find((d) => d.id === intent.distroId) ??
    env.catalog?.distros[0];
  const expectedIsoBytes =
    hw.isoInspection?.total_file_bytes ?? currentDistro?.iso.size_bytes ?? null;
  const parsedSshKeys = parseSshAuthorizedKeysInput(intent.sshKeysInput);
  const v = env.t.step2.validation;
  const rm = env.t.flashExtras.readinessMsgs;
  const rawSummary = evaluateWorkbenchReadiness(
    {
      displayName: intent.displayName,
      username: intent.username,
      plainPassword: intent.plainPassword,
      confirmPassword: env.isTauri ? intent.confirmPassword : undefined,
      hostname: intent.hostname,
      timezone: intent.localization.timezone,
      keyboardVariant: intent.localization.keyboard_variant,
      wifi: intent.wifi,
      proxy: intent.proxy,
      githubMirror: intent.githubMirror,
      output: intent.output,
      outputPath,
      usbDisks: hw.usbDisks,
      usbBenchmarks: hw.usbBenchmarks,
      togoSpeedOverrideByDisk: hw.togoSpeedOverrideByDisk,
      isoInspection: hw.isoInspection,
      togoInspection: hw.togoInspection,
      expectedIsoBytes,
      skipLocalChecksum: hw.skipLocalChecksum,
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
      proxyApplyTargetHostOnly: v.proxyApplyTargetHostOnly,
      noProxyInvalid: v.noProxyInvalid,
      githubMirrorInvalid: env.t.accountExtras.githubMirrorInvalid,
      sshKeyInvalid: env.t.accountExtras.sshKeyInvalid,
      dotfilesInvalid: env.t.step1.dotfilesInvalid,
      displayNamePending: rm.displayNamePending,
      passwordPending: rm.passwordPending,
      passwordConfirmPending: rm.passwordConfirmPending,
      usbTargetMissing: rm.usbTargetMissing,
      usbDiskTooSmall: rm.usbDiskTooSmall,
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
  if (env.isTauri) {
    return { readiness: rawSummary, outputPath };
  }
  // Web Recipe Studio only exports `GflRecipe` fields — Desktop-only system fields
  // (`localization.timezone`, `localization.keyboard_variant`, account, proxy) must NEVER block Web export.
  const webIssues = rawSummary.issues.filter(
    (iss) => iss.field === "experience.dotfiles_repo",
  );
  const webStatus: Record<WorkbenchSection, "ready" | "incomplete" | "error"> = {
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
    readiness: {
      ...rawSummary,
      issues: webIssues,
      sectionStatus: webStatus,
      canBuild: webIssues.length === 0,
    },
    outputPath,
  };
}

export function useIntentConfig() {
  const isBusy = useIsBusy();
  const { isTauri, t, catalog } = useEnvStore(
    useShallow((s) => ({
      isTauri: s.isTauri,
      t: s.t,
      catalog: s.catalog,
    })),
  );

  const {
    usbDisks,
    usbBenchmarks,
    togoSpeedOverrideByDisk,
    isoInspection,
    togoInspection,
    skipLocalChecksum,
  } = useHardwareStore(
    useShallow((s) => ({
      usbDisks: s.usbDisks,
      usbBenchmarks: s.usbBenchmarks,
      togoSpeedOverrideByDisk: s.togoSpeedOverrideByDisk,
      isoInspection: s.isoInspection,
      togoInspection: s.togoInspection,
      skipLocalChecksum: s.skipLocalChecksum,
    })),
  );

  const intent = useIntentStore(
    useShallow((s) => ({
      section: s.section,
      setSection: s.setSection,
      pendingFocusDomId: s.pendingFocusDomId,
      clearPendingFocus: s.clearPendingFocus,
      jumpToField: s.jumpToField,
      distroId: s.distroId,
      setDistroId: s.setDistroId,
      applyGuidedPurpose: s.applyGuidedPurpose,
      safetyMode: s.safetyMode,
      setSafetyMode: s.setSafetyMode,
      includeLiveEntry: s.includeLiveEntry,
      setIncludeLiveEntry: s.setIncludeLiveEntry,
      displayName: s.displayName,
      setDisplayName: s.setDisplayName,
      username: s.username,
      setUsername: s.setUsername,
      usernameTouched: s.usernameTouched,
      plainPassword: s.plainPassword,
      setPlainPassword: s.setPlainPassword,
      confirmPassword: s.confirmPassword,
      setConfirmPassword: s.setConfirmPassword,
      hostname: s.hostname,
      setHostname: s.setHostname,
      hostnameTouched: s.hostnameTouched,
      preferredAutoLogin: s.preferredAutoLogin,
      setAutoLogin: s.setAutoLogin,
      sshKeysInput: s.sshKeysInput,
      setSshKeysInput: s.setSshKeysInput,
      enableSshServer: s.enableSshServer,
      setEnableSshServer: s.setEnableSshServer,
      localization: s.localization,
      setLocalization: s.setLocalization,
      switchRegion: s.switchRegion,
      resetEnvironmentToHostDefaults: s.resetEnvironmentToHostDefaults,
      wifi: s.wifi,
      setWifi: s.setWifi,
      proxy: s.proxy,
      setProxy: s.setProxy,
      useMirrors: s.useMirrors,
      setUseMirrors: s.setUseMirrors,
      githubMirror: s.githubMirror,
      setGithubMirror: s.setGithubMirror,
      experience: s.experience,
      setExperience: s.setExperience,
      toggleGamingReadyExplicit: s.toggleGamingReadyExplicit,
      pendingRecipeDotfilesRepo: s.pendingRecipeDotfilesRepo,
      allowPendingRecipeDotfiles: s.allowPendingRecipeDotfiles,
      setAllowPendingRecipeDotfiles: s.setAllowPendingRecipeDotfiles,
      software: s.software,
      softwareTouched: s.softwareTouched,
      preservedAppsNotice: s.preservedAppsNotice,
      dismissPreservedAppsNotice: s.dismissPreservedAppsNotice,
      togglePreset: s.togglePreset,
      toggleCuratedApp: s.toggleCuratedApp,
      toggleFlatpakApp: s.toggleFlatpakApp,
      clearAllSelectedApps: s.clearAllSelectedApps,
      output: s.output,
      setOutput: s.setOutput,
      targetPcScope: s.targetPcScope,
      setTargetPcScope: s.setTargetPcScope,
      outputPaths: s.outputPaths,
      setOutputPath: s.setOutputPath,
      ventoyImagePath: s.ventoyImagePath,
      setVentoyImagePath: s.setVentoyImagePath,
      copyIsoToVentoy: s.copyIsoToVentoy,
      setCopyIsoToVentoy: s.setCopyIsoToVentoy,
      replaceVentoyTemplates: s.replaceVentoyTemplates,
      setReplaceVentoyTemplates: s.setReplaceVentoyTemplates,
      activeRecipeBanner: s.activeRecipeBanner,
      dismissRecipeBanner: s.dismissRecipeBanner,
      recipeToast: s.recipeToast,
      setRecipeToast: s.setRecipeToast,
      applyRecipe: s.applyRecipe,
      exportCurrentRecipe: s.exportCurrentRecipe,
      importRecipeFromInput: s.importRecipeFromInput,
      resetSavedPreferences: s.resetSavedPreferences,
      buildMaterializedIntent: s.buildMaterializedIntent,
      buildPreviewIntent: s.buildPreviewIntent,
      touchedFields: s.touchedFields,
      markFieldTouched: s.markFieldTouched,
      submitAttempted: s.submitAttempted,
      markSubmitAttempted: s.markSubmitAttempted,
      backendErrors: s.backendErrors,
    })),
  );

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
    () => catalog?.curated_presets ?? [],
    [catalog],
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

  const currentDistroIsoBytes = useMemo(() => {
    const d =
      catalog?.distros.find((item) => item.id === intent.distroId) ??
      catalog?.distros[0];
    return isoInspection?.total_file_bytes ?? d?.iso.size_bytes ?? null;
  }, [catalog, intent.distroId, isoInspection?.total_file_bytes]);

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
        expectedIsoBytes: currentDistroIsoBytes,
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
        proxyApplyTargetHostOnly: v.proxyApplyTargetHostOnly,
        noProxyInvalid: v.noProxyInvalid,
        githubMirrorInvalid: t.accountExtras.githubMirrorInvalid,
        sshKeyInvalid: t.accountExtras.sshKeyInvalid,
        dotfilesInvalid: t.step1.dotfilesInvalid,
        displayNamePending: rm.displayNamePending,
        passwordPending: rm.passwordPending,
        passwordConfirmPending: rm.passwordConfirmPending,
        usbTargetMissing: rm.usbTargetMissing,
        usbDiskTooSmall: rm.usbDiskTooSmall,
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
    // Web Recipe Studio only exports `GflRecipe` fields — Desktop-only system fields
    // (`localization.timezone`, `localization.keyboard_variant`, account, proxy) must NEVER block Web export.
    const webIssues = rawSummary.issues.filter(
      (iss) => iss.field === "experience.dotfiles_repo",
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
    currentDistroIsoBytes,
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
    resetEnvironmentToHostDefaults: intent.resetEnvironmentToHostDefaults,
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
  const hw = useHardwareStore(
    useShallow((s) => ({
      mirrors: s.mirrors,
      speedtest: s.speedtest,
      speedtesting: s.speedtesting,
      speedtestError: s.speedtestError,
      includeFixedUsb: s.includeFixedUsb,
      usbDisks: s.usbDisks,
      usbBenchmarks: s.usbBenchmarks,
      togoSpeedOverrideByDisk: s.togoSpeedOverrideByDisk,
      setToGoSpeedOverride: s.setToGoSpeedOverride,
      benchmarkingDiskId: s.benchmarkingDiskId,
      benchmarkError: s.benchmarkError,
      isoCache: s.isoCache,
      refreshIsoCache: s.refreshIsoCache,
      offlineCache: s.offlineCache,
      clearingOfflineCache: s.clearingOfflineCache,
      refreshOfflineCache: s.refreshOfflineCache,
      ventoyTargets: s.ventoyTargets,
      ventoyRecipes: s.ventoyRecipes,
      loadingVentoyRecipes: s.loadingVentoyRecipes,
      refreshVentoyRecipes: s.refreshVentoyRecipes,
      isoInspection: s.isoInspection,
      setIsoInspection: s.setIsoInspection,
      inspectingIso: s.inspectingIso,
      isoInspectError: s.isoInspectError,
      invalidateIsoInspection: s.invalidateIsoInspection,
      togoInspection: s.togoInspection,
      inspectingToGo: s.inspectingToGo,
      togoInspectError: s.togoInspectError,
      invalidateToGoInspection: s.invalidateToGoInspection,
      skipLocalChecksum: s.skipLocalChecksum,
      knownFlatpaks: s.knownFlatpaks,
      registerFlatpakCards: s.registerFlatpakCards,
      flathubQuery: s.flathubQuery,
      setFlathubQuery: s.setFlathubQuery,
      flathubCategory: s.flathubCategory,
      setFlathubCategory: s.setFlathubCategory,
      flathubResults: s.flathubResults,
      flathubSearching: s.flathubSearching,
      wifiImporting: s.wifiImporting,
      wifiNote: s.wifiNote,
      setWifiNote: s.setWifiNote,
    })),
  );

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
      if (outcome.status === "location_permission_required") {
        useHardwareStore
          .getState()
          .setWifiNote(t.step2.wifiLocationPermissionRequired);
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
  const b = useBuildStore(
    useShallow((s) => ({
      building: s.building,
      cancellingBuild: s.cancellingBuild,
      restoringUsb: s.restoringUsb,
      pipelineEvents: s.pipelineEvents,
      maxProgressPct: s.maxProgressPct,
      maxStageIdx: s.maxStageIdx,
      buildError: s.buildError,
      buildResult: s.buildResult,
      restoreUsbError: s.restoreUsbError,
      restoreUsbResult: s.restoreUsbResult,
      clearBuildFeedback: s.clearBuildFeedback,
      clearRestoreUsbStatus: s.clearRestoreUsbStatus,
      cancelActiveBuild: s.cancelActiveBuild,
    })),
  );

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
    const { readiness, outputPath } = evaluateCurrentReadinessSnapshot();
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
  }, [isBusy]);

  return {
    building: b.building,
    cancellingBuild: b.cancellingBuild,
    restoringUsb: b.restoringUsb,
    isBusy,
    pipelineEvents: b.pipelineEvents,
    maxProgressPct: b.maxProgressPct,
    maxStageIdx: b.maxStageIdx,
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
      const busy =
        useBuildStore.getState().building ||
        useBuildStore.getState().restoringUsb ||
        useHardwareStore.getState().speedtesting ||
        useHardwareStore.getState().benchmarkingDiskId !== null;
      if (busy) {
        // Never mutate recipe flags or silently drop an incoming deep link while a build is active.
        void gflApi.ackStartupRecipe().catch(() => {});
        useBuildStore.setState({
          buildError:
            "Busy: finish or cancel the current operation before importing a recipe link.",
        });
        return;
      }
      try {
        const cat = useEnvStore.getState().catalog;
        const validated = validateRecipe(recipe, cat);
        useEnvStore.getState().setHasStartupRecipeLink(true);
        useIntentStore.getState().applyRecipe(validated, cat);
        void gflApi.ackStartupRecipe().catch(() => {});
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

      if (typeof gflApi.checkAppUpdate === "function") {
        void gflApi
          .checkAppUpdate(useIntentStore.getState().proxy)
          .then((upd) => {
            if (active && upd) useEnvStore.getState().setAvailableUpdate(upd);
          })
          .catch(() => {});
      }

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
          const preferCnStarter =
            patch.localization.locale.toLowerCase().startsWith("zh_cn") ||
            patch.localization.region_profile === "cn";
          const cnStarterSw =
            !intentNow.softwareTouched && preferCnStarter
              ? materializeSoftwareSelection(
                  {
                    preset_ids: ["everyday", "cn_daily"],
                    curated_ids: [],
                    flatpak_ids: [],
                  },
                  intentNow.experience.gaming_ready,
                  patch.localization.region_profile,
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
        if (active) {
          useEnvStore.getState().setCatalog(catRes.catalog, catRes.source);
        }
        activeCatalog = catRes.catalog;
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

      await hostDefaultsPromise;
      if (!active) return;

      if (startupRecipe) {
        useEnvStore.getState().setHasStartupRecipeLink(true);
        if (cameFromTauriStartupArg) {
          void gflApi.ackStartupRecipe().catch(() => {});
        }
        useIntentStore.getState().applyRecipe(startupRecipe, activeCatalog);
      }

      // Run initial mirror speedtest ONCE after any startup recipe has already selected
      // its final distroId & region_profile (avoiding duplicate launch speedtests).
      const refreshed = useIntentStore.getState();
      if (
        refreshed.useMirrors &&
        !useHardwareStore.getState().hasRunSpeedtest()
      ) {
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
    })();

    return () => {
      active = false;
    };
  }, [isTauri]);

  return <>{children}</>;
}
