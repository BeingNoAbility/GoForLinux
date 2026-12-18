import { useEffect, useId, useMemo, useState } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Eye,
  EyeOff,
  Gauge,
  Globe2,
  HardDrive,
  Lock,
  Rocket,
  ShieldAlert,
  ShieldCheck,
  Square,
  TerminalSquare,
  Usb,
  UserCheck,
  Wifi,
} from "lucide-react";
import {
  CITY_TIMEZONE_PRESETS,
  COMMON_LOCALES,
  GITHUB_MIRROR_PRESETS,
  getShortLocaleLabel,
} from "../../data/localizationPresets";
import { translateBackendError } from "../../lib/errorTranslator";
import { gflApi } from "../../lib/ipc";
import {
  MIN_LINUX_TO_GO_DISK_BYTES,
  formatDiskVolumesSummary,
  getHostFlashUiCapabilities,
} from "../../lib/validation";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../../state/wizardStore";
import type { RegionProfile, UsbLayout, WifiSecurity } from "../../types/gfl";
import { EmergencyQrCheatSheetCard } from "../flash/EmergencyQrCheatSheetCard";
import { FileOutputCard } from "../flash/FileOutputCard";
import { IsoSourceCard } from "../flash/IsoSourceCard";
import {
  FOUR_GIB,
  formatSize,
  summarizeEvent,
} from "../flash/PartitionBlueprints";
import { UsbTargetCard } from "../flash/UsbTargetCard";
import { Button } from "../ui/Button";
import { Disclosure } from "../ui/Disclosure";
import { Field, SelectInput, TextInput } from "../ui/Field";
import { announceStatus } from "../ui/LiveRegion";
import { Modal } from "../ui/Modal";
import { StatusIndicator } from "../ui/StatusIndicator";

/** Map backend 0..5 pipeline stage index cleanly into 4 plain-language beginner stages (0..3). */
function mapToGuidedStage(backendStageIdx: number): number {
  if (backendStageIdx <= 0) return 0; // Preparing
  if (backendStageIdx <= 2) return 1; // Downloading & Verifying
  if (backendStageIdx <= 4) return 2; // Writing to Drive
  return 3; // Final Checks / Done
}

const NETWORK_DRAWER_FOCUS_IDS = new Set([
  "gfl-input-github-mirror",
  "gfl-input-local-iso",
  "gfl-input-proxy-http",
  "gfl-input-no-proxy",
  "gfl-input-timezone",
]);

export function GuidedSetupAndStartStep() {
  const { isTauri, uiLang, t, catalog, hostInfo, hostPreflight } =
    useEnvironment();
  const {
    distroId,
    safetyMode,
    setSafetyMode,
    displayName,
    setDisplayName,
    username,
    setUsername,
    usernameTouched,
    plainPassword,
    setPlainPassword,
    confirmPassword,
    setConfirmPassword,
    hostname,
    setHostname,
    autoLogin,
    setAutoLogin,
    localization,
    setLocalization,
    switchRegion,
    wifi,
    setWifi,
    proxy,
    setProxy,
    useMirrors,
    setUseMirrors,
    githubMirror,
    setGithubMirror,
    selectedAppCount,
    output,
    setOutput,
    outputPath,
    setOutputPath,
    ventoyImagePath,
    setVentoyImagePath,
    copyIsoToVentoy,
    setCopyIsoToVentoy,
    replaceVentoyTemplates,
    setReplaceVentoyTemplates,
    pendingFocusDomId,
    markFieldTouched,
    visibleFieldError,
    readiness,
    jumpToField,
  } = useIntentConfig();
  const {
    includeFixedUsb,
    setIncludeFixedUsb,
    usbDisks,
    refreshUsbDisks,
    usbBenchmarks,
    togoSpeedOverrideByDisk,
    setToGoSpeedOverride,
    benchmarkingDiskId,
    benchmarkError,
    runUsbBenchmark,
    isoCache,
    deleteCachedIsoFile,
    ventoyTargets,
    refreshVentoyTargets,
    ventoyRecipes,
    loadingVentoyRecipes,
    refreshVentoyRecipes,
    removeVentoyRecipeEntry,
    isoInspection,
    inspectingIso,
    isoInspectError,
    inspectLocalIso,
    invalidateIsoInspection,
    togoInspection,
    inspectingToGo,
    togoInspectError,
    inspectLocalToGoImage,
    invalidateToGoInspection,
    skipLocalChecksum,
    setSkipLocalChecksum,
    wifiImporting,
    wifiNote,
    setWifiNote,
    importWindowsWifi,
  } = useDiagnostics();
  const {
    building,
    cancellingBuild,
    isBusy,
    pipelineEvents,
    maxProgressPct,
    buildError,
    buildResult,
    clearBuildFeedback,
    cancelActiveBuild,
    startBuild,
  } = useBuildPipeline();

  const usbEraseTitleId = useId();
  const [showPassword, setShowPassword] = useState(false);
  const [showWifiPass, setShowWifiPass] = useState(false);
  const [draftWifiSecurity, setDraftWifiSecurity] =
    useState<WifiSecurity>("wpa_psk");
  const [customUsernameOpen, setCustomUsernameOpen] = useState(false);
  const [wifiManualOpen, setWifiManualOpen] = useState(() =>
    Boolean(wifi?.ssid),
  );
  const [networkDrawerOpen, setNetworkDrawerOpen] = useState(
    () =>
      output.iso_source.kind === "local" ||
      Boolean(githubMirror?.trim()) ||
      proxy.mode === "manual",
  );
  const [tzSearch, setTzSearch] = useState("");
  const [usbEraseModalOpen, setUsbEraseModalOpen] = useState(false);

  const hasNetworkDrawerError = Boolean(
    visibleFieldError("network.github_mirror") ||
      visibleFieldError("network.proxy") ||
      visibleFieldError("network.proxy.no_proxy") ||
      visibleFieldError("localization.timezone") ||
      readiness.issues.some((i) => i.field === "output.local_iso"),
  );
  const hasCustomUsernameError = Boolean(
    visibleFieldError("identity.username") ||
      visibleFieldError("identity.hostname"),
  );

  // Auto-open collapsible drawers when validation or 1-click error shortcut focuses an inner field.
  useEffect(() => {
    if (!pendingFocusDomId) return;
    if (NETWORK_DRAWER_FOCUS_IDS.has(pendingFocusDomId)) {
      setNetworkDrawerOpen(true);
    }
    if (
      pendingFocusDomId === "gfl-input-username" ||
      pendingFocusDomId === "gfl-input-hostname"
    ) {
      setCustomUsernameOpen(true);
    }
    if (
      pendingFocusDomId === "gfl-input-wifi-ssid" ||
      pendingFocusDomId === "gfl-input-wifi-psk"
    ) {
      setWifiManualOpen(true);
    }
  }, [pendingFocusDomId]);

  const effectiveNetworkOpen = networkDrawerOpen || hasNetworkDrawerError;
  const effectiveCustomUsernameOpen =
    customUsernameOpen || hasCustomUsernameError;

  const filteredTimezones = useMemo(() => {
    const q = tzSearch.trim().toLowerCase();
    if (!q) return CITY_TIMEZONE_PRESETS;
    return CITY_TIMEZONE_PRESETS.filter(
      (p) =>
        p.iana.toLowerCase().includes(q) ||
        p.label.toLowerCase().includes(q) ||
        p.searchTokens.toLowerCase().includes(q),
    );
  }, [tzSearch]);

  const isToGo = output.mode === "linux_to_go";
  const isPhysicalUsbMode =
    output.mode === "usb_uefi" || output.mode === "linux_to_go";
  const needsIso =
    output.mode === "usb_uefi" ||
    output.mode === "virtual_usb_image" ||
    (output.mode === "ventoy_bundle" && copyIsoToVentoy);
  const selectedUsbDisk = usbDisks.find(
    (d) => d.disk_id === output.target_disk_id,
  );
  const currentDistro =
    catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0];
  const currentToGoSpec = currentDistro?.togo ?? null;

  const hostFlashCaps = useMemo(
    () =>
      getHostFlashUiCapabilities(
        hostInfo?.host_os,
        isTauri,
        isToGo && currentToGoSpec
          ? currentToGoSpec.filename
          : (currentDistro?.iso.filename ?? "ubuntu-26.04.1-desktop-amd64.iso"),
      ),
    [
      currentDistro?.iso.filename,
      currentToGoSpec,
      hostInfo?.host_os,
      isTauri,
      isToGo,
    ],
  );

  const cachedImageEntry = useMemo(() => {
    if (!isoCache) return null;
    const expectedFilename = isToGo
      ? currentToGoSpec?.filename
      : currentDistro?.iso.filename;
    const fullMatch = isoCache.entries.find(
      (e) =>
        !e.is_partial &&
        ((!isToGo && e.distro_id === distroId) ||
          (expectedFilename && e.filename === expectedFilename)),
    );
    if (fullMatch) return fullMatch;
    return (
      isoCache.entries.find(
        (e) =>
          (!isToGo && e.distro_id === distroId) ||
          (expectedFilename && e.filename === `${expectedFilename}.part`),
      ) ?? null
    );
  }, [
    currentDistro?.iso.filename,
    currentToGoSpec?.filename,
    distroId,
    isToGo,
    isoCache,
  ]);

  const activeVentoyTarget = useMemo(() => {
    const clean = outputPath.trim().replace(/[\\/]+$/, "").toLowerCase();
    return (
      ventoyTargets.find(
        (vt) =>
          vt.root_path.trim().replace(/[\\/]+$/, "").toLowerCase() === clean,
      ) ?? null
    );
  }, [outputPath, ventoyTargets]);

  useEffect(() => {
    if (!isToGo || isBusy) return;
    if (
      selectedUsbDisk &&
      selectedUsbDisk.size_bytes < MIN_LINUX_TO_GO_DISK_BYTES
    ) {
      const qualifiedRemovable = usbDisks.find(
        (d) =>
          d.removable !== false && d.size_bytes >= MIN_LINUX_TO_GO_DISK_BYTES,
      );
      if (qualifiedRemovable) {
        setOutput({ target_disk_id: qualifiedRemovable.disk_id });
      }
    }
  }, [isBusy, isToGo, selectedUsbDisk, setOutput, usbDisks]);

  useEffect(() => {
    if (buildResult && !building) {
      announceStatus(t.guided.setupStep.doneTitle, "polite");
    }
  }, [buildResult, building, t.guided.setupStep.doneTitle]);

  const showNonAsciiUsernameAlert =
    /[^\x20-\x7e]/.test(displayName.trim()) &&
    username === "linuxuser" &&
    !usernameTouched;

  const passwordError = visibleFieldError("password");
  const confirmPasswordError = visibleFieldError("password.confirm");
  const isPasswordReady = [...plainPassword].length >= 4;
  const isConfirmPasswordMatched =
    isPasswordReady && confirmPassword === plainPassword;
  const autoLoginLocked =
    safetyMode === "full_wipe_unattended" && output.mode !== "linux_to_go";
  const effectiveWifiSecurity: WifiSecurity =
    wifi?.security ?? draftWifiSecurity;
  const isArmed = !isToGo && safetyMode === "full_wipe_unattended";
  const selectedUsbIsFixed = selectedUsbDisk?.removable === false;

  const expectedIsoBytes =
    isoInspection?.total_file_bytes ?? currentDistro?.iso.size_bytes ?? FOUR_GIB;
  const effectiveUsbLayout: UsbLayout = isoInspection
    ? (isoInspection.usb_layout ??
      (isoInspection.oversized_files.length > 0
        ? "dual_esp_iso9660"
        : "single_fat32"))
    : expectedIsoBytes >= FOUR_GIB
      ? "dual_esp_iso9660"
      : "single_fat32";

  const needsToGoBenchFirst = Boolean(
    isToGo &&
      readiness.canBuild &&
      selectedUsbDisk &&
      selectedUsbDisk.size_bytes >= MIN_LINUX_TO_GO_DISK_BYTES &&
      !usbBenchmarks[selectedUsbDisk.disk_id],
  );

  const handleImportWifi = async () => {
    const detected = await importWindowsWifi();
    if (detected?.security) {
      setDraftWifiSecurity(detected.security);
    }
  };

  const handleBrowseIso = async () => {
    if (isBusy) return;
    const picked = await gflApi.pickIsoFile();
    if (picked) {
      setOutput({ iso_source: { kind: "local", local_path: picked } });
      await inspectLocalIso(picked, false);
    }
  };

  const handleBrowseToGoImage = async () => {
    if (isBusy) return;
    const picked = await gflApi.pickToGoImageFile();
    if (picked) {
      setOutput({ iso_source: { kind: "local", local_path: picked } });
      await inspectLocalToGoImage(picked, false);
    }
  };

  const handleBrowseDestination = async () => {
    if (isBusy) return;
    if (output.mode === "ventoy_bundle") {
      const dir = await gflApi.pickDirectory();
      if (dir) {
        setOutputPath(dir);
        await refreshVentoyTargets(dir);
        await refreshVentoyRecipes(dir);
      }
    } else if (output.mode === "vm_seed") {
      const p = await gflApi.pickSavePath(`${distroId}-seed.iso`, "iso");
      if (p) setOutputPath(p);
    } else if (output.mode === "virtual_usb_image") {
      const p = await gflApi.pickSavePath(`${distroId}-usb.img`, "img");
      if (p) setOutputPath(p);
    }
  };

  const handlePrimaryStartClick = () => {
    if (isBusy) return;
    if (!readiness.canBuild) {
      void startBuild();
      return;
    }
    if (needsToGoBenchFirst && selectedUsbDisk) {
      void runUsbBenchmark(selectedUsbDisk.disk_id);
      return;
    }
    if (isPhysicalUsbMode && selectedUsbDisk) {
      setUsbEraseModalOpen(true);
      return;
    }
    void startBuild();
  };

  const goalLabel = isToGo
    ? t.guided.goalStep.togoTitle
    : output.mode === "usb_uefi"
      ? t.guided.goalStep.usbTitle
      : t.step4.modes[output.mode];

  const usbEraseConfirmModal = (
    /* Article II Strict Physical Drive Erase Confirmation Modal (NEVER accent/green!) */
    <Modal
      open={Boolean(usbEraseModalOpen && selectedUsbDisk)}
      onClose={() => setUsbEraseModalOpen(false)}
      labelledBy={usbEraseTitleId}
      srTitle={
        isToGo
          ? t.flashExtras.linuxToGo.eraseModalTitle
          : t.flashExtras.usbEraseModalTitle
      }
    >
      {selectedUsbDisk && (
        <div
          className={`rounded-2xl bg-surface-elevated border p-5 space-y-4 shadow-elevated ${
            isArmed || selectedUsbIsFixed
              ? "border-danger-solid"
              : "border-warning-border"
          }`}
        >
          <div
            className={`flex items-center gap-2 font-semibold text-[15px] ${
              isArmed || selectedUsbIsFixed
                ? "text-danger-fg"
                : "text-warning-fg"
            }`}
          >
            <Usb className="w-5 h-5 shrink-0" />
            <h3 id={usbEraseTitleId}>
              {isToGo
                ? t.flashExtras.linuxToGo.eraseModalTitle
                : t.flashExtras.usbEraseModalTitle}
            </h3>
          </div>

          <div className="rounded-xl bg-surface-well border border-border-subtle p-3.5 space-y-1.5 text-xs">
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold text-fg-primary">
                {selectedUsbDisk.model}
              </span>
              <span className="font-mono tabular-nums font-semibold text-warning-fg shrink-0">
                {formatSize(selectedUsbDisk.size_bytes)}
              </span>
            </div>
            {formatDiskVolumesSummary(selectedUsbDisk) && (
              <div className="font-medium text-accent-fg">
                {t.v05.flash.volumesPrefix}{" "}
                {formatDiskVolumesSummary(selectedUsbDisk)}
              </div>
            )}
            <div className="text-[11px] text-fg-muted font-mono">
              {selectedUsbDisk.disk_id}
              {selectedUsbDisk.serial
                ? ` · SN:${selectedUsbDisk.serial}`
                : ""}
            </div>
            <div className="pt-1.5 border-t border-border-subtle text-xs text-fg-secondary font-medium">
              → {currentDistro?.name ?? distroId}
              {isToGo ? ` (${t.v05.toGoBadge})` : ""}
            </div>
          </div>

          <p className="text-xs text-fg-secondary leading-relaxed">
            {isToGo
              ? t.flashExtras.linuxToGo.eraseModalBody
              : t.flashExtras.usbEraseModalBody}
          </p>

          {selectedUsbIsFixed && (
            <div className="rounded-lg bg-danger-soft border border-danger-border p-3 flex items-start gap-2 text-xs text-danger-fg leading-relaxed">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <span>{t.v05.flash.usbEraseWarningFixed}</span>
            </div>
          )}

          {isArmed && (
            <div className="rounded-lg bg-danger-soft border border-danger-border p-3 space-y-1 text-xs">
              <div className="font-semibold text-danger-fg flex items-center gap-1.5">
                <ShieldAlert className="w-4 h-4 shrink-0" />
                <span>{t.v05.flash.usbEraseArmedExtraTitle}</span>
              </div>
              <p className="text-fg-secondary leading-relaxed pl-5">
                {t.v05.flash.usbEraseArmedExtraBody}
              </p>
            </div>
          )}

          <div className="flex justify-end gap-2 pt-1">
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setUsbEraseModalOpen(false)}
            >
              {t.step4.cancel}
            </Button>
            <Button
              variant={isArmed || selectedUsbIsFixed ? "danger" : "warning"}
              size="md"
              onClick={() => {
                setUsbEraseModalOpen(false);
                void startBuild();
              }}
            >
              {t.flashExtras.usbEraseConfirmBtn}
            </Button>
          </div>
        </div>
      )}
    </Modal>
  );

  // ---------------------------------------------------------------------------
  // STATE C: Warm Completion Guide
  // ---------------------------------------------------------------------------
  if (buildResult && !building) {
    return (
      <div className="space-y-5">
        <section className="rounded-2xl bg-surface-2 border-2 border-success-border shadow-card p-5 sm:p-6 space-y-5">
          <div className="space-y-1.5">
            <div className="flex items-center gap-2.5 text-lg sm:text-xl font-bold text-success-fg">
              <CheckCircle2 className="w-6 h-6 shrink-0" />
              <h1>{t.guided.setupStep.doneTitle}</h1>
            </div>
            <p className="text-sm text-fg-secondary leading-relaxed">
              {t.guided.setupStep.doneSubtitle}
            </p>
            <p className="text-xs text-fg-muted font-mono break-all">
              {buildResult.output_location} — {buildResult.summary}
            </p>
          </div>

          {(buildResult.mode === "usb_uefi" ||
            buildResult.mode === "linux_to_go") &&
            hostFlashCaps.showWindowsFormatPopupWarning && (
              <div className="rounded-xl bg-warning-soft border border-warning-border p-4 space-y-1">
                <div className="flex items-start gap-2 text-xs font-bold text-warning-fg">
                  <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
                  <span>{t.flashExtras.antiFormatTitle}</span>
                </div>
                <p className="text-xs text-fg-primary leading-relaxed pl-6">
                  {t.flashExtras.antiFormatBody}
                </p>
              </div>
            )}

          <div className="rounded-xl bg-surface-well border border-border-subtle p-4 space-y-2">
            <h2 className="text-sm font-bold text-fg-primary">
              {t.v05.flash.completionStepsTitle}
            </h2>
            <p className="text-xs sm:text-[13px] text-fg-secondary leading-relaxed">
              {buildResult.mode === "usb_uefi"
                ? t.step4.nextBootGuide
                : buildResult.mode === "linux_to_go"
                  ? t.step4.nextToGoGuide
                  : t.step4.nextFileGuide[buildResult.mode]}
            </p>
            {(buildResult.mode === "usb_uefi" ||
              buildResult.mode === "linux_to_go" ||
              buildResult.mode === "ventoy_bundle") &&
              hostFlashCaps.showWindowsShiftRestartTip && (
                <p className="text-xs text-accent-fg font-medium leading-relaxed pt-1">
                  {t.flashExtras.shiftRestartTip}
                </p>
              )}
          </div>

          <EmergencyQrCheatSheetCard
            distroId={distroId}
            distroName={currentDistro?.name ?? distroId}
            username={username}
            hostname={hostname}
            targetLocale={localization.locale}
            safetyMode={safetyMode}
            isLinuxToGo={buildResult.mode === "linux_to_go"}
            hostPreflight={hostPreflight}
            uiLang={uiLang}
            t={t}
          />

          <div className="flex justify-end pt-1">
            <Button
              variant="secondary"
              size="md"
              onClick={() => clearBuildFeedback()}
              leftIcon={<ArrowLeft className="w-4 h-4" />}
            >
              {t.v05.flash.completionMakeAnotherBtn}
            </Button>
          </div>
        </section>
      </div>
    );
  }

  // ---------------------------------------------------------------------------
  // STATE B: Friendly 4-Stage Progress & 1-Click GitHub Accelerator Recovery
  // ---------------------------------------------------------------------------
  if (building || buildError) {
    const lastEvent = pipelineEvents[pipelineEvents.length - 1];
    const progressInfo = lastEvent ? summarizeEvent(lastEvent, t) : null;
    const monotonicPct = Math.max(maxProgressPct, progressInfo?.pct ?? 0);
    const guidedStageIdx = building
      ? mapToGuidedStage(progressInfo?.stageIdx ?? 0)
      : -1;
    const friendlyError = buildError
      ? translateBackendError(buildError, uiLang)
      : null;

    return (
      <div className="space-y-4">
        <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-5 sm:p-6 space-y-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h1 className="text-lg sm:text-xl font-bold text-fg-primary tracking-tight">
                {building
                  ? t.v05.flash.progressTitle
                  : (friendlyError?.headline ?? t.v05.flash.progressTitle)}
              </h1>
              <p className="text-xs text-fg-muted mt-1">
                {currentDistro?.name ?? distroId} · {goalLabel}
              </p>
            </div>
            {building && (
              <span className="font-mono text-2xl font-bold tabular-nums text-accent-fg">
                {monotonicPct}%
              </span>
            )}
          </div>

          {/* 4 Plain-Language Stages */}
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
            {t.guided.setupStep.stages.map((label, idx) => {
              const done = guidedStageIdx > idx;
              const current = guidedStageIdx === idx && building;
              return (
                <div
                  key={label}
                  className={`px-2 py-2 rounded-xl border text-[11.5px] font-semibold flex items-center justify-center gap-1.5 text-center leading-tight transition ${
                    done
                      ? "bg-accent-soft border-accent-border text-accent-fg"
                      : current
                        ? "bg-surface-well border-accent-solid text-fg-primary"
                        : "bg-surface-well border-border-subtle text-fg-muted"
                  }`}
                >
                  {done ? (
                    <Check className="w-3.5 h-3.5 text-accent-fg shrink-0" />
                  ) : (
                    <span
                      aria-hidden="true"
                      className={`w-2 h-2 rounded-full shrink-0 ${
                        current
                          ? "bg-accent-solid animate-pulse motion-reduce:animate-none"
                          : "bg-border-control"
                      }`}
                    />
                  )}
                  <span>{label}</span>
                </div>
              );
            })}
          </div>

          <div className="space-y-2">
            <div
              role="progressbar"
              aria-label={t.v05.flash.progressTitle}
              aria-valuenow={monotonicPct}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuetext={`${monotonicPct}% — ${progressInfo?.label ?? t.step4.building}`}
              className="w-full h-3 rounded-full bg-surface-well overflow-hidden border border-border-subtle"
            >
              <div
                className={`h-full transition-all duration-200 ${
                  buildError ? "bg-danger-solid" : "bg-accent-solid"
                }`}
                style={{ width: `${Math.max(monotonicPct, 6)}%` }}
              />
            </div>

            {(building || progressInfo) && (
              <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                <span className="text-fg-secondary truncate">
                  {progressInfo ? progressInfo.label : t.step4.building}
                </span>
                {progressInfo?.telemetry && building && (
                  <span className="font-mono tabular-nums px-2.5 py-0.5 rounded-full bg-accent-soft border border-accent-border text-accent-fg shrink-0">
                    {progressInfo.telemetry}
                  </span>
                )}
              </div>
            )}

            {building && isPhysicalUsbMode && guidedStageIdx >= 2 && (
              <div className="text-xs font-medium text-warning-fg">
                {t.flashExtras.rawWriteLockHint}
              </div>
            )}
          </div>

          {/* Friendly Error Card with 1-Click GitHub Accelerator Recovery */}
          {friendlyError && (
            <div className="rounded-xl bg-danger-soft border border-danger-border p-4 space-y-3 text-xs">
              <StatusIndicator
                tone="danger"
                size="md"
                label={friendlyError.headline}
              />
              <p className="text-fg-primary leading-relaxed">
                {friendlyError.suggestion}
              </p>

              {friendlyError.suggestGithubMirror && (
                <div className="rounded-lg bg-surface-2 border border-border-subtle p-3 space-y-2">
                  <div className="font-semibold text-fg-primary">
                    {t.guided.setupStep.githubQuickFixTitle}
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    {GITHUB_MIRROR_PRESETS.map((preset) => (
                      <Button
                        key={preset}
                        variant="primary"
                        size="sm"
                        onClick={() => {
                          setGithubMirror(preset);
                          clearBuildFeedback();
                          if (readiness.canBuild) {
                            if (needsToGoBenchFirst && selectedUsbDisk) {
                              void runUsbBenchmark(selectedUsbDisk.disk_id);
                            } else if (isPhysicalUsbMode && selectedUsbDisk) {
                              setUsbEraseModalOpen(true);
                            } else {
                              void startBuild();
                            }
                          }
                        }}
                        leftIcon={<Rocket className="w-3.5 h-3.5" />}
                      >
                        {t.guided.setupStep.githubQuickFixBtn} {preset}
                      </Button>
                    ))}
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => {
                        clearBuildFeedback();
                        setNetworkDrawerOpen(true);
                        jumpToField("account", "gfl-input-github-mirror");
                      }}
                    >
                      {t.guided.setupStep.githubCustomBtn}
                    </Button>
                  </div>
                  <p className="text-[11px] text-fg-muted">
                    {t.guided.setupStep.githubQuickFixHint}
                  </p>
                </div>
              )}

              <Disclosure
                title={t.v05.flash.progressTechnicalDetails}
                className="bg-surface-well"
              >
                <pre className="font-mono text-[11px] text-danger-fg whitespace-pre-wrap break-all">
                  {friendlyError.rawDetail}
                </pre>
              </Disclosure>
            </div>
          )}

          {pipelineEvents.length > 0 && (
            <Disclosure
              title={
                <span className="inline-flex items-center gap-1.5">
                  <TerminalSquare className="w-3.5 h-3.5 text-fg-muted" />
                  <span>{t.flashExtras.eventLogToggle}</span>
                </span>
              }
              className="bg-surface-well"
            >
              <div className="max-h-40 overflow-y-auto rounded-lg bg-surface-0 border border-border-subtle p-2.5 font-mono text-[11px] text-fg-secondary space-y-1">
                {pipelineEvents.slice(-20).map((ev, i) => (
                  <div key={`${ev.phase}-${i}`} className="break-all">
                    <span className="text-fg-muted mr-2">
                      [{String(i + 1).padStart(2, "0")}]
                    </span>
                    <span>{summarizeEvent(ev, t).label}</span>
                  </div>
                ))}
              </div>
            </Disclosure>
          )}

          <div className="flex flex-wrap items-center justify-end gap-2 pt-2 border-t border-border-subtle">
            {building ? (
              <Button
                variant="danger"
                size="md"
                loading={cancellingBuild}
                onClick={() => void cancelActiveBuild()}
                leftIcon={<Square className="w-3.5 h-3.5 fill-current" />}
              >
                {cancellingBuild
                  ? t.flashExtras.cancellingBuildBtn
                  : t.flashExtras.cancelBuildBtn}
              </Button>
            ) : (
              <>
                <Button
                  variant="secondary"
                  size="md"
                  onClick={() => {
                    setUsbEraseModalOpen(false);
                    clearBuildFeedback();
                  }}
                  leftIcon={<ArrowLeft className="w-4 h-4" />}
                >
                  {t.v05.flash.progressBackBtn}
                </Button>
                <Button
                  variant={isArmed ? "danger" : "primary"}
                  size="md"
                  onClick={handlePrimaryStartClick}
                  leftIcon={<Rocket className="w-4 h-4" />}
                >
                  {isToGo
                    ? t.flashExtras.linuxToGo.startToGoBtn
                    : t.step4.startFlash}
                </Button>
              </>
            )}
          </div>
        </section>
        {usbEraseConfirmModal}
      </div>
    );
  }

  // ---------------------------------------------------------------------------
  // STATE A: Streamlined Account + Wi-Fi + Compact Network Summary + Drive + Confirm
  // ---------------------------------------------------------------------------
  const firstIssue = readiness.issues[0];
  const targetDisplay = isPhysicalUsbMode
    ? selectedUsbDisk
      ? `${selectedUsbDisk.model} (${formatSize(selectedUsbDisk.size_bytes)})${formatDiskVolumesSummary(selectedUsbDisk) ? ` · ${formatDiskVolumesSummary(selectedUsbDisk)}` : ""}`
      : t.guided.setupStep.confirmNotSet
    : outputPath.trim() || t.guided.setupStep.confirmNotSet;

  const primaryCtaLabel =
    !readiness.canBuild && firstIssue
      ? `${t.guided.setupStep.missingCtaPrefix} ${firstIssue.message}`
      : needsToGoBenchFirst
        ? t.flashExtras.linuxToGo.benchBtn
        : isToGo
          ? t.flashExtras.linuxToGo.startToGoBtn
          : isArmed
            ? t.flashExtras.startFlashArmed
            : t.step4.startFlash;

  return (
    <div className="space-y-5">
      <div className="space-y-1.5 text-center sm:text-left">
        <h1 className="text-xl sm:text-2xl font-bold text-fg-primary tracking-tight">
          {t.guided.setupStep.title}
        </h1>
        <p className="text-sm text-fg-secondary leading-relaxed">
          {t.guided.setupStep.subtitle}
        </p>
      </div>

      <fieldset
        disabled={isBusy}
        className="space-y-4 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
      >
        {/* 1. Account Card */}
        <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-5 space-y-4">
          <div className="space-y-0.5">
            <div className="flex items-center gap-2 text-sm font-bold text-fg-primary">
              <UserCheck className="w-4 h-4 text-accent-fg shrink-0" />
              <h2>{t.guided.setupStep.accountTitle}</h2>
            </div>
            <p className="text-xs text-fg-muted pl-6">
              {t.guided.setupStep.accountHint}
            </p>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
            <Field
              htmlFor="gfl-input-display-name"
              label={t.step2.displayName}
              required
              error={visibleFieldError("identity.display_name")}
              className="sm:col-span-2"
            >
              {({ inputId, describedBy, invalid }) => (
                <TextInput
                  id={inputId}
                  type="text"
                  invalid={invalid}
                  aria-describedby={describedBy}
                  value={displayName}
                  placeholder={t.v05.account.displayNamePlaceholder}
                  onChange={(e) => setDisplayName(e.target.value)}
                  onBlur={() => markFieldTouched("identity.display_name")}
                />
              )}
            </Field>

            <Field
              htmlFor="gfl-input-password"
              label={t.step2.password}
              required
              error={passwordError}
              hint={
                !passwordError && !isPasswordReady
                  ? t.guided.setupStep.passwordHint
                  : undefined
              }
            >
              {({ inputId, describedBy, invalid }) => (
                <div className="relative">
                  <TextInput
                    id={inputId}
                    type={showPassword ? "text" : "password"}
                    invalid={invalid}
                    aria-describedby={describedBy}
                    value={plainPassword}
                    placeholder="••••••••"
                    onChange={(e) => setPlainPassword(e.target.value)}
                    onBlur={() => markFieldTouched("password")}
                    className={`pr-16 ${isPasswordReady ? "border-accent-solid" : ""}`}
                  />
                  <div className="absolute right-2 top-1/2 -translate-y-1/2 flex items-center gap-1">
                    {isPasswordReady && (
                      <Check
                        className="w-3.5 h-3.5 text-success-fg"
                        aria-hidden="true"
                      />
                    )}
                    <button
                      type="button"
                      onClick={() => setShowPassword((v) => !v)}
                      aria-label={
                        showPassword
                          ? t.v05.account.hidePassword
                          : t.v05.account.showPassword
                      }
                      className="p-1 rounded text-fg-muted hover:text-fg-primary cursor-pointer"
                    >
                      {showPassword ? (
                        <EyeOff className="w-3.5 h-3.5" />
                      ) : (
                        <Eye className="w-3.5 h-3.5" />
                      )}
                    </button>
                  </div>
                </div>
              )}
            </Field>

            <Field
              htmlFor="gfl-input-password-confirm"
              label={t.step2.passwordConfirm}
              required
              error={confirmPasswordError}
            >
              {({ inputId, describedBy, invalid }) => (
                <div className="relative">
                  <TextInput
                    id={inputId}
                    type={showPassword ? "text" : "password"}
                    invalid={invalid}
                    aria-describedby={describedBy}
                    value={confirmPassword}
                    placeholder="••••••••"
                    onChange={(e) => setConfirmPassword(e.target.value)}
                    onBlur={() => markFieldTouched("password.confirm")}
                    className={`pr-10 ${isConfirmPasswordMatched ? "border-accent-solid" : ""}`}
                  />
                  {isConfirmPasswordMatched && (
                    <div className="absolute right-2.5 top-1/2 -translate-y-1/2 pointer-events-none">
                      <Check
                        className="w-3.5 h-3.5 text-success-fg"
                        aria-hidden="true"
                      />
                    </div>
                  )}
                </div>
              )}
            </Field>
          </div>

          {/* Non-ASCII Display Name -> Prominent Friendly `linuxuser` Notice */}
          {showNonAsciiUsernameAlert && (
            <div
              data-testid="guided-non-ascii-notice"
              className="rounded-xl bg-warning-soft border border-warning-border px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2 text-xs"
            >
              <div className="flex items-center gap-2 text-warning-fg font-medium">
                <AlertTriangle className="w-4 h-4 shrink-0" />
                <span>
                  {t.guided.setupStep.nonAsciiNoticePrefix}{" "}
                  <code className="font-mono font-bold px-1.5 py-0.5 rounded bg-surface-2 text-fg-primary border border-border-subtle">
                    linuxuser
                  </code>
                </span>
              </div>
              <button
                type="button"
                onClick={() => {
                  setCustomUsernameOpen(true);
                  window.requestAnimationFrame(() => {
                    const el = document.getElementById(
                      "gfl-input-username",
                    ) as HTMLInputElement | null;
                    el?.focus();
                    el?.select();
                  });
                }}
                className="font-semibold text-accent-fg hover:underline cursor-pointer"
              >
                {t.guided.setupStep.nonAsciiCustomizeLink}
              </button>
            </div>
          )}

          {effectiveCustomUsernameOpen && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
              <Field
                htmlFor="gfl-input-username"
                label={t.step2.username}
                error={visibleFieldError("identity.username")}
              >
                {({ inputId, describedBy, invalid }) => (
                  <TextInput
                    id={inputId}
                    type="text"
                    invalid={invalid}
                    aria-describedby={describedBy}
                    value={username}
                    placeholder={t.v05.account.usernamePlaceholder}
                    onChange={(e) => setUsername(e.target.value.toLowerCase())}
                    onBlur={() => markFieldTouched("identity.username")}
                    className="font-mono text-xs"
                  />
                )}
              </Field>
              <Field
                htmlFor="gfl-input-hostname"
                label={t.step2.hostname}
                error={visibleFieldError("identity.hostname")}
              >
                {({ inputId, describedBy, invalid }) => (
                  <TextInput
                    id={inputId}
                    type="text"
                    invalid={invalid}
                    aria-describedby={describedBy}
                    value={hostname}
                    placeholder={t.v05.account.hostnamePlaceholder}
                    onChange={(e) => setHostname(e.target.value)}
                    onBlur={() => markFieldTouched("identity.hostname")}
                    className="font-mono text-xs"
                  />
                )}
              </Field>
            </div>
          )}

          <button
            type="button"
            role="checkbox"
            aria-checked={autoLogin}
            disabled={autoLoginLocked}
            onClick={() => setAutoLogin(!autoLogin)}
            className="gfl-touch-target text-left inline-flex items-start gap-2.5 text-xs text-fg-secondary disabled:opacity-40 cursor-pointer select-none"
          >
            <span
              className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border transition shrink-0 ${
                autoLogin
                  ? "bg-accent-solid border-accent-solid text-accent-on"
                  : "bg-surface-well border-border-control text-transparent"
              }`}
            >
              <Check className="w-3 h-3 stroke-[2.75]" />
            </span>
            <span className="leading-snug">
              {t.guided.setupStep.autoLoginLabel}
            </span>
          </button>
        </section>

        {/* 2. Optional Wi-Fi Card (1-Click Sync First) */}
        <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-5 space-y-3.5">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="space-y-0.5 min-w-0">
              <div className="flex items-center gap-2 text-sm font-bold text-fg-primary">
                <Wifi className="w-4 h-4 text-accent-fg shrink-0" />
                <h2>{t.guided.setupStep.wifiTitle}</h2>
              </div>
              <p className="text-xs text-fg-muted pl-6">
                {t.guided.setupStep.wifiSubtitle}
              </p>
            </div>

            <div className="flex items-center gap-2 shrink-0">
              {Boolean(hostInfo?.supports_wifi_import) && (
                <Button
                  variant="secondary"
                  size="sm"
                  loading={wifiImporting}
                  onClick={() => void handleImportWifi()}
                  leftIcon={<Wifi className="w-3.5 h-3.5 text-accent-fg" />}
                >
                  {wifiImporting
                    ? t.step2.importingWifi
                    : t.guided.setupStep.wifiSyncBtn}
                </Button>
              )}
              {wifi && (
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    setWifi(null);
                    setWifiNote(null);
                  }}
                >
                  {t.step2.clearWifi}
                </Button>
              )}
            </div>
          </div>

          {wifi?.ssid && (
            <div className="inline-flex items-center gap-2 px-3 py-1.5 rounded-lg bg-accent-soft border border-accent-border text-xs font-medium text-accent-fg">
              <Check className="w-3.5 h-3.5 stroke-[2.5]" />
              <span>
                {t.guided.setupStep.wifiSyncedBadge} {wifi.ssid}
              </span>
            </div>
          )}

          {wifiNote && (
            <p className="text-xs text-warning-fg bg-warning-soft border border-warning-border rounded-lg px-3 py-2">
              {wifiNote}
            </p>
          )}

          <Disclosure
            open={wifiManualOpen}
            onOpenChange={setWifiManualOpen}
            title={t.guided.setupStep.wifiManualToggle}
            className="bg-surface-well"
          >
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
              <Field
                htmlFor="gfl-input-wifi-ssid"
                label={t.step2.ssid}
                error={visibleFieldError("network.wifi.ssid")}
              >
                {({ inputId, describedBy, invalid }) => (
                  <TextInput
                    id={inputId}
                    type="text"
                    invalid={invalid}
                    aria-describedby={describedBy}
                    value={wifi?.ssid ?? ""}
                    placeholder="Home-5G"
                    onChange={(e) => {
                      const val = e.target.value;
                      if (!val && !wifi?.psk) {
                        setWifi(null);
                      } else {
                        setWifi({
                          ssid: val,
                          psk:
                            effectiveWifiSecurity === "open"
                              ? null
                              : (wifi?.psk ?? null),
                          security: effectiveWifiSecurity,
                          hidden: wifi?.hidden ?? false,
                          inherited_from_windows: false,
                        });
                      }
                    }}
                    onBlur={() => markFieldTouched("network.wifi.ssid")}
                  />
                )}
              </Field>

              <Field htmlFor="gfl-select-wifi-sec" label={t.step2.wifiSecurity}>
                {({ inputId }) => (
                  <SelectInput
                    id={inputId}
                    value={effectiveWifiSecurity}
                    onChange={(e) => {
                      const nextSec = e.target.value as WifiSecurity;
                      setDraftWifiSecurity(nextSec);
                      if (wifi) {
                        setWifi({
                          ...wifi,
                          security: nextSec,
                          psk: nextSec === "open" ? null : wifi.psk,
                          inherited_from_windows: false,
                        });
                      }
                    }}
                  >
                    <option value="wpa_psk">
                      {t.step2.wifiSecOptions.wpa_psk}
                    </option>
                    <option value="wpa3_sae">
                      {t.step2.wifiSecOptions.wpa3_sae}
                    </option>
                    <option value="open">{t.step2.wifiSecOptions.open}</option>
                  </SelectInput>
                )}
              </Field>

              {effectiveWifiSecurity !== "open" && (
                <Field
                  htmlFor="gfl-input-wifi-psk"
                  label={t.step2.wifiPsk}
                  error={visibleFieldError("network.wifi.psk")}
                >
                  {({ inputId, describedBy, invalid }) => (
                    <div className="relative">
                      <TextInput
                        id={inputId}
                        type={showWifiPass ? "text" : "password"}
                        invalid={invalid}
                        aria-describedby={describedBy}
                        value={wifi?.psk ?? ""}
                        placeholder="••••••••"
                        onChange={(e) =>
                          setWifi({
                            ssid: wifi?.ssid ?? "",
                            psk: e.target.value || null,
                            security: effectiveWifiSecurity,
                            hidden: wifi?.hidden ?? false,
                            inherited_from_windows: false,
                          })
                        }
                        onBlur={() => markFieldTouched("network.wifi.psk")}
                        className="pr-9"
                      />
                      <button
                        type="button"
                        onClick={() => setShowWifiPass((v) => !v)}
                        aria-label={
                          showWifiPass
                            ? t.v05.account.hidePassword
                            : t.v05.account.showPassword
                        }
                        className="absolute right-2 top-1/2 -translate-y-1/2 p-1 rounded text-fg-muted hover:text-fg-primary cursor-pointer"
                      >
                        {showWifiPass ? (
                          <EyeOff className="w-3.5 h-3.5" />
                        ) : (
                          <Eye className="w-3.5 h-3.5" />
                        )}
                      </button>
                    </div>
                  )}
                </Field>
              )}
            </div>
          </Disclosure>
        </section>

        {/* 3. Compact 1-Line Region, Download Source & Local Image Summary Row */}
        <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-4 sm:p-5 space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="min-w-0 space-y-1">
              <div className="flex items-center gap-2 text-sm font-bold text-fg-primary">
                <Globe2 className="w-4 h-4 text-accent-fg shrink-0" />
                <h2>{t.guided.setupStep.regionSummaryTitle}</h2>
              </div>
              <div className="flex flex-wrap items-center gap-1.5 text-xs text-fg-secondary pl-6">
                <span>{getShortLocaleLabel(localization.locale)}</span>
                <span aria-hidden="true">·</span>
                <span>{localization.timezone}</span>
                <span aria-hidden="true">·</span>
                <span>
                  {useMirrors
                    ? t.guided.setupStep.regionMirrorsOn
                    : t.guided.setupStep.regionMirrorsOff}
                </span>
                {githubMirror?.trim() && (
                  <span className="px-2 py-0.5 rounded-full bg-accent-soft text-accent-fg border border-accent-border text-[11px] font-medium">
                    {t.guided.setupStep.regionGithubMirrorTag}
                  </span>
                )}
                {output.iso_source.kind === "local" && (
                  <span className="px-2 py-0.5 rounded-full bg-accent-soft text-accent-fg border border-accent-border text-[11px] font-medium">
                    {t.guided.setupStep.regionLocalImageTag}
                  </span>
                )}
              </div>
            </div>

            <Button
              variant="secondary"
              size="sm"
              data-testid="guided-edit-network-btn"
              aria-expanded={effectiveNetworkOpen}
              onClick={() => setNetworkDrawerOpen((v) => !v)}
              rightIcon={
                effectiveNetworkOpen ? (
                  <ChevronUp className="w-3.5 h-3.5" />
                ) : (
                  <ChevronDown className="w-3.5 h-3.5" />
                )
              }
            >
              {effectiveNetworkOpen
                ? t.guided.setupStep.regionDoneBtn
                : t.guided.setupStep.regionEditBtn}
            </Button>
          </div>

          {effectiveNetworkOpen && (
            <div className="pt-3.5 border-t border-border-subtle space-y-4">
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <Field htmlFor="gfl-guided-select-region" label={t.regionLabel}>
                  {({ inputId }) => (
                    <SelectInput
                      id={inputId}
                      value={localization.region_profile}
                      onChange={(e) =>
                        switchRegion(e.target.value as RegionProfile)
                      }
                    >
                      <option value="global">{t.regions.global}</option>
                      <option value="cn">{t.regions.cn}</option>
                      <option value="jp">{t.regions.jp}</option>
                      <option value="kr">{t.regions.kr}</option>
                    </SelectInput>
                  )}
                </Field>

                <Field htmlFor="gfl-guided-select-locale" label={t.step2.locale}>
                  {({ inputId }) => (
                    <SelectInput
                      id={inputId}
                      value={
                        COMMON_LOCALES.some(
                          (l) => l.value === localization.locale,
                        )
                          ? localization.locale
                          : "__custom__"
                      }
                      onChange={(e) => {
                        if (e.target.value !== "__custom__") {
                          setLocalization({ locale: e.target.value });
                        }
                      }}
                    >
                      {COMMON_LOCALES.map((l) => (
                        <option key={l.value} value={l.value}>
                          {l.label}
                        </option>
                      ))}
                      {!COMMON_LOCALES.some(
                        (l) => l.value === localization.locale,
                      ) && (
                        <option value="__custom__">
                          {localization.locale}
                        </option>
                      )}
                    </SelectInput>
                  )}
                </Field>
              </div>

              <Field
                htmlFor="gfl-input-timezone"
                label={t.v05.account.timezoneLabel}
                error={visibleFieldError("localization.timezone")}
              >
                {({ inputId, describedBy, invalid }) => (
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                    <TextInput
                      type="search"
                      aria-label={t.v05.account.timezoneSearchPlaceholder}
                      value={tzSearch}
                      onChange={(e) => setTzSearch(e.target.value)}
                      placeholder={t.v05.account.timezoneSearchPlaceholder}
                      className="text-xs"
                    />
                    <SelectInput
                      id={inputId}
                      invalid={invalid}
                      aria-describedby={describedBy}
                      value={
                        CITY_TIMEZONE_PRESETS.some(
                          (p) => p.iana === localization.timezone,
                        )
                          ? localization.timezone
                          : "__custom__"
                      }
                      onChange={(e) => {
                        if (e.target.value !== "__custom__") {
                          setLocalization({ timezone: e.target.value });
                        }
                      }}
                      className="text-xs"
                    >
                      {filteredTimezones.map((tz) => (
                        <option key={tz.iana} value={tz.iana}>
                          {tz.label}
                        </option>
                      ))}
                      {!CITY_TIMEZONE_PRESETS.some(
                        (p) => p.iana === localization.timezone,
                      ) && (
                        <option value="__custom__">
                          {localization.timezone}
                        </option>
                      )}
                    </SelectInput>
                  </div>
                )}
              </Field>

              {/* Acceleration Mirrors Toggle */}
              <div className="rounded-xl bg-surface-well border border-border-subtle p-3">
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={useMirrors}
                  onClick={() => setUseMirrors(!useMirrors)}
                  className="gfl-touch-target w-full text-left inline-flex items-start gap-2.5 text-xs cursor-pointer select-none"
                >
                  <span
                    className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                      useMirrors
                        ? "bg-accent-solid border-accent-solid text-accent-on"
                        : "bg-surface-2 border-border-control text-transparent"
                    }`}
                  >
                    <Check className="w-3 h-3 stroke-[2.75]" />
                  </span>
                  <span className="space-y-0.5 min-w-0">
                    <span className="block font-semibold text-fg-primary">
                      {t.accountExtras.useMirrorsToggle}
                    </span>
                    <span className="block text-fg-muted leading-relaxed">
                      {t.accountExtras.useMirrorsDesc}
                    </span>
                  </span>
                </button>
              </div>

              {/* GitHub Mirror Acceleration (HTTPS + Minisign verified) */}
              <div className="rounded-xl bg-surface-well border border-border-subtle p-3.5 space-y-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-fg-primary">
                    <Rocket className="w-3.5 h-3.5 text-accent-fg shrink-0" />
                    <span>{t.accountExtras.githubMirrorTitle}</span>
                  </span>
                  <span className="inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
                    <ShieldCheck className="w-3 h-3 shrink-0" />
                    <span>{t.accountExtras.githubMirrorTrustBadge}</span>
                  </span>
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setGithubMirror(null)}
                    className={`gfl-touch-target px-2.5 py-1 rounded-md border text-[11.5px] font-medium transition cursor-pointer ${
                      !githubMirror?.trim()
                        ? "bg-accent-soft border-accent-solid text-accent-fg"
                        : "bg-surface-2 hover:bg-surface-hover border-border-subtle text-fg-secondary"
                    }`}
                  >
                    {t.accountExtras.githubMirrorDirectPreset}
                  </button>
                  {GITHUB_MIRROR_PRESETS.map((preset) => {
                    const active =
                      (githubMirror ?? "").trim().replace(/\/+$/, "") === preset;
                    return (
                      <button
                        key={preset}
                        type="button"
                        onClick={() => setGithubMirror(preset)}
                        className={`gfl-touch-target px-2.5 py-1 rounded-md border font-mono text-[11px] transition cursor-pointer ${
                          active
                            ? "bg-accent-soft border-accent-solid text-accent-fg"
                            : "bg-surface-2 hover:bg-surface-hover border-border-subtle text-fg-secondary"
                        }`}
                      >
                        {preset}
                      </button>
                    );
                  })}
                </div>
                <Field
                  htmlFor="gfl-input-github-mirror"
                  label={t.accountExtras.githubMirrorTitle}
                  error={visibleFieldError("network.github_mirror")}
                >
                  {({ inputId, describedBy, invalid }) => (
                    <TextInput
                      id={inputId}
                      type="url"
                      invalid={invalid}
                      aria-describedby={describedBy}
                      value={githubMirror ?? ""}
                      placeholder={t.accountExtras.githubMirrorPlaceholder}
                      onChange={(e) => setGithubMirror(e.target.value || null)}
                      onBlur={() => markFieldTouched("network.github_mirror")}
                      className="font-mono text-xs"
                    />
                  )}
                </Field>
              </div>

              {/* Manual Proxy */}
              <div className="space-y-2.5">
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={proxy.mode === "manual"}
                  onClick={() =>
                    setProxy({
                      mode: proxy.mode === "manual" ? "none" : "manual",
                    })
                  }
                  className="gfl-touch-target inline-flex items-center gap-2 text-xs font-medium text-fg-primary cursor-pointer select-none"
                >
                  <span
                    className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                      proxy.mode === "manual"
                        ? "bg-accent-solid border-accent-solid text-accent-on"
                        : "bg-surface-well border-border-control text-transparent"
                    }`}
                  >
                    <Check className="w-3 h-3 stroke-[2.75]" />
                  </span>
                  <span>{t.step2.proxyToggle}</span>
                </button>
                {proxy.mode === "manual" && (
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <Field
                      htmlFor="gfl-input-proxy-http"
                      label={t.step2.proxyHttp}
                      error={visibleFieldError("network.proxy")}
                    >
                      {({ inputId, describedBy, invalid }) => (
                        <TextInput
                          id={inputId}
                          type="text"
                          invalid={invalid}
                          aria-describedby={describedBy}
                          value={proxy.http_url ?? ""}
                          placeholder="http://192.168.1.2:7890"
                          onChange={(e) =>
                            setProxy({ http_url: e.target.value || null })
                          }
                          onBlur={() => markFieldTouched("network.proxy")}
                          className="font-mono text-xs"
                        />
                      )}
                    </Field>
                    <Field
                      htmlFor="gfl-input-proxy-https"
                      label={t.step2.proxyHttps}
                    >
                      {({ inputId }) => (
                        <TextInput
                          id={inputId}
                          type="text"
                          value={proxy.https_url ?? ""}
                          placeholder="http://192.168.1.2:7890"
                          onChange={(e) =>
                            setProxy({ https_url: e.target.value || null })
                          }
                          className="font-mono text-xs"
                        />
                      )}
                    </Field>
                  </div>
                )}
              </div>

              {/* Image Source: Auto Download or Local .iso / .raw.zst / .part00 */}
              <IsoSourceCard
                isToGo={isToGo}
                needsIso={needsIso}
                currentToGoSpec={currentToGoSpec}
                output={output}
                setOutput={setOutput}
                cachedImageEntry={cachedImageEntry}
                deleteCachedIsoFile={deleteCachedIsoFile}
                localIsoPlaceholder={
                  isToGo
                    ? `${hostFlashCaps.localIsoPlaceholder} (.part00)`
                    : hostFlashCaps.localIsoPlaceholder
                }
                handleBrowseToGoImage={handleBrowseToGoImage}
                handleBrowseIso={handleBrowseIso}
                handleInspectIso={async () => {
                  const p = output.iso_source.local_path?.trim();
                  if (p) await inspectLocalIso(p, true);
                }}
                inspectingIso={inspectingIso}
                isoInspectError={isoInspectError}
                isoInspection={isoInspection}
                invalidateIsoInspection={invalidateIsoInspection}
                handleInspectToGoImage={async () => {
                  const p = output.iso_source.local_path?.trim();
                  if (p) await inspectLocalToGoImage(p, true);
                }}
                inspectingToGo={inspectingToGo}
                togoInspectError={togoInspectError}
                togoInspection={togoInspection}
                invalidateToGoInspection={invalidateToGoInspection}
                githubMirror={githubMirror}
                onConfigureGithubMirror={() =>
                  jumpToField("account", "gfl-input-github-mirror")
                }
                effectiveUsbLayout={effectiveUsbLayout}
                skipLocalChecksum={skipLocalChecksum}
                setSkipLocalChecksum={setSkipLocalChecksum}
                uiLang={uiLang}
                t={t}
              />
            </div>
          )}
        </section>

        {/* 4. Target Device Selection (Reuses full Article II safety gates) */}
        <div className="space-y-2">
          <div className="flex items-center gap-2 text-sm font-bold text-fg-primary px-1">
            <HardDrive className="w-4 h-4 text-accent-fg shrink-0" />
            <h2>{t.guided.setupStep.driveTitle}</h2>
          </div>

          {isPhysicalUsbMode ? (
            <UsbTargetCard
              isToGo={isToGo}
              isBusy={isBusy}
              usbDisks={usbDisks}
              usbBenchmarks={usbBenchmarks}
              togoSpeedOverrideByDisk={togoSpeedOverrideByDisk}
              setToGoSpeedOverride={setToGoSpeedOverride}
              benchmarkingDiskId={benchmarkingDiskId}
              benchmarkError={benchmarkError}
              runUsbBenchmark={runUsbBenchmark}
              output={output}
              setOutput={setOutput}
              expectedIsoBytes={expectedIsoBytes}
              effectiveUsbLayout={effectiveUsbLayout}
              includeFixedUsb={includeFixedUsb}
              setIncludeFixedUsb={setIncludeFixedUsb}
              refreshUsbDisks={refreshUsbDisks}
              guided
              t={t}
            />
          ) : (
            <FileOutputCard
              mode={output.mode}
              distroId={distroId}
              outputPath={outputPath}
              setOutputPath={setOutputPath}
              ventoyRootPlaceholder={hostFlashCaps.ventoyRootPlaceholder}
              handleBrowseDestination={handleBrowseDestination}
              ventoyTargets={ventoyTargets}
              activeVentoyTarget={activeVentoyTarget}
              refreshVentoyTargets={refreshVentoyTargets}
              ventoyImagePath={ventoyImagePath}
              setVentoyImagePath={setVentoyImagePath}
              copyIsoToVentoy={copyIsoToVentoy}
              setCopyIsoToVentoy={setCopyIsoToVentoy}
              replaceVentoyTemplates={replaceVentoyTemplates}
              setReplaceVentoyTemplates={setReplaceVentoyTemplates}
              ventoyRecipes={ventoyRecipes}
              loadingVentoyRecipes={loadingVentoyRecipes}
              refreshVentoyRecipes={refreshVentoyRecipes}
              removeVentoyRecipeEntry={removeVentoyRecipeEntry}
              t={t}
            />
          )}
        </div>
      </fieldset>

      {/* 5. 4-Line Plain-Language Final Confirmation Card + Primary CTA */}
      <section className="rounded-2xl bg-surface-2 border-2 border-accent-border shadow-card p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-sm font-bold text-fg-primary">
            {t.guided.setupStep.confirmTitle}
          </h2>
          {readiness.canBuild ? (
            <StatusIndicator tone="success" label={t.flashExtras.readinessPass} />
          ) : (
            <StatusIndicator
              tone={firstIssue?.kind === "invalid" ? "danger" : "warning"}
              label={`${readiness.issues.length} ${t.workbench.status.pendingItems}`}
            />
          )}
        </div>

        <dl className="divide-y divide-border-subtle rounded-xl bg-surface-well border border-border-subtle px-4 text-xs sm:text-[13px]">
          <div className="py-2.5 flex flex-col sm:flex-row sm:items-center justify-between gap-1">
            <dt className="text-fg-muted">{t.guided.setupStep.confirmRowGoal}</dt>
            <dd className="font-semibold text-fg-primary">{goalLabel}</dd>
          </div>
          <div className="py-2.5 flex flex-col sm:flex-row sm:items-center justify-between gap-1">
            <dt className="text-fg-muted">
              {t.guided.setupStep.confirmRowSystem}
            </dt>
            <dd className="font-semibold text-fg-primary">
              {currentDistro?.name ?? distroId} ·{" "}
              {getShortLocaleLabel(localization.locale)} · {selectedAppCount}{" "}
              {t.guided.appsStep.selectedUnit}
            </dd>
          </div>
          <div className="py-2.5 flex flex-col sm:flex-row sm:items-center justify-between gap-1">
            <dt className="text-fg-muted">
              {t.guided.setupStep.confirmRowAccount}
            </dt>
            <dd className="font-semibold text-fg-primary">
              {username ? (
                <>
                  <span className="font-mono">{username}</span> ·{" "}
                  {autoLogin
                    ? t.guided.setupStep.confirmAutoLogin
                    : t.guided.setupStep.confirmPasswordLogin}
                </>
              ) : (
                <span className="text-warning-fg">
                  {t.guided.setupStep.confirmNotSet}
                </span>
              )}
            </dd>
          </div>
          <div className="py-2.5 flex flex-col sm:flex-row sm:items-center justify-between gap-1">
            <dt className="text-fg-muted">
              {t.guided.setupStep.confirmRowTarget}
            </dt>
            <dd className="font-semibold text-fg-primary truncate">
              {targetDisplay}
            </dd>
          </div>
        </dl>

        {isArmed ? (
          <div className="rounded-xl bg-danger-soft border border-danger-border p-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-3 text-xs">
            <div className="flex items-start gap-2 text-danger-fg font-medium">
              <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5" />
              <span>{t.guided.setupStep.confirmWipeWarning}</span>
            </div>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setSafetyMode("interactive_storage")}
              leftIcon={<Lock className="w-3.5 h-3.5" />}
              className="shrink-0"
            >
              {t.guided.setupStep.confirmDisarmBtn}
            </Button>
          </div>
        ) : (
          <div className="rounded-xl bg-success-soft border border-success-border px-3.5 py-2.5 flex items-start gap-2.5 text-xs text-success-fg font-medium leading-relaxed">
            <ShieldCheck className="w-4 h-4 shrink-0 mt-0.5" />
            <span>{t.guided.setupStep.confirmSafeBanner}</span>
          </div>
        )}

        {!readiness.canBuild && (
          <div className="flex flex-wrap gap-2">
            {readiness.issues.map((iss) => (
              <button
                key={iss.field}
                type="button"
                disabled={isBusy}
                onClick={() => jumpToField(iss.section, iss.domId)}
                className={`gfl-touch-target px-3 py-1.5 rounded-lg border text-xs inline-flex items-center gap-1.5 transition cursor-pointer ${
                  iss.kind === "invalid"
                    ? "bg-danger-soft border-danger-border text-danger-fg"
                    : "bg-warning-soft border-warning-border text-warning-fg"
                }`}
              >
                <span>{iss.message}</span>
                <span className="font-semibold underline">
                  {t.flashExtras.readinessFixAction}
                </span>
              </button>
            ))}
          </div>
        )}

        <div className="flex justify-end pt-1">
          <Button
            variant={
              !readiness.canBuild
                ? "warning"
                : isArmed
                  ? "danger"
                  : "primary"
            }
            size="lg"
            disabled={isBusy}
            onClick={handlePrimaryStartClick}
            leftIcon={
              needsToGoBenchFirst ? (
                <Gauge className="w-4 h-4 shrink-0" />
              ) : (
                <Rocket className="w-4 h-4 shrink-0" />
              )
            }
            className="w-full sm:w-auto"
          >
            <span className="truncate">{primaryCtaLabel}</span>
          </Button>
        </div>
      </section>

      {usbEraseConfirmModal}
    </div>
  );
}
