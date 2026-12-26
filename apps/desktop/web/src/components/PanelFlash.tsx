import { useId, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  Check,
  CheckCircle2,
  Gauge,
  HardDrive,
  Info,
  Lock,
  Rocket,
  ShieldAlert,
  ShieldCheck,
  Square,
  TerminalSquare,
  Zap,
} from "lucide-react";
import { useDualBootPreflight } from "../hooks/useDualBootPreflight";
import { useFlashBuildController } from "../hooks/useFlashBuildController";
import { translateBackendError } from "../lib/errorTranslator";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import { EmergencyQrCheatSheetCard } from "./flash/EmergencyQrCheatSheetCard";
import { FileOutputCard } from "./flash/FileOutputCard";
import { IsoSourceCard } from "./flash/IsoSourceCard";
import { summarizeEvent } from "./flash/PartitionBlueprints";
import { UsbTargetCard } from "./flash/UsbTargetCard";
import { WebWorkshopHandoffPanel } from "./flash/WebWorkshopHandoffPanel";
import { DualBootChecklist } from "./shared/DualBootChecklist";
import { UsbEraseConfirmModal } from "./shared/UsbEraseConfirmModal";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { TextInput } from "./ui/Field";
import { Modal } from "./ui/Modal";
import { StatusIndicator } from "./ui/StatusIndicator";

export function PanelFlash() {
  const { isTauri, uiLang, t, hostPreflight } = useEnvironment();
  const {
    distroId,
    safetyMode,
    setSafetyMode,
    includeLiveEntry,
    setIncludeLiveEntry,
    username,
    hostname,
    localization,
    useMirrors,
    experience,
    software,
    selectedAppCount,
    activeRecipeBanner,
    output,
    setOutput,
    githubMirror,
    targetPcScope,
    setTargetPcScope,
    outputPath,
    setOutputPath,
    ventoyImagePath,
    setVentoyImagePath,
    copyIsoToVentoy,
    setCopyIsoToVentoy,
    replaceVentoyTemplates,
    setReplaceVentoyTemplates,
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
    invalidateIsoInspection,
    togoInspection,
    inspectingToGo,
    togoInspectError,
    invalidateToGoInspection,
    skipLocalChecksum,
    setSkipLocalChecksum,
  } = useDiagnostics();
  const {
    building,
    cancellingBuild,
    isBusy,
    pipelineEvents,
    maxProgressPct,
    maxStageIdx,
    buildError,
    buildResult,
    clearBuildFeedback,
    cancelActiveBuild,
    startBuild,
  } = useBuildPipeline();

  const flash = useFlashBuildController(t.step4.doneTitle);
  const preflight = useDualBootPreflight();
  const {
    isToGo,
    isVmSeed,
    supportsLiveEntry,
    isPhysicalUsbMode,
    needsIso,
    needsOutputPath,
    selectedUsbDisk,
    selectedUsbIsFixed,
    currentDistro,
    currentToGoSpec,
    hostFlashCaps,
    cachedImageEntry,
    activeVentoyTarget,
    expectedIsoBytes,
    effectiveUsbLayout,
    isArmed,
    needsToGoBenchFirst,
    verifiedSha,
    usbEraseModalOpen,
    setUsbEraseModalOpen,
    handleBrowseIso,
    handleBrowseToGoImage,
    handleInspectIso,
    handleInspectToGoImage,
    handleBrowseDestination,
    handlePrimaryStartClick,
  } = flash;
  const dualBootAdvisories = preflight.advisories;

  const wipeTitleId = useId();
  const wipeInputRef = useRef<HTMLInputElement | null>(null);

  const [wipeModalOpen, setWipeModalOpen] = useState(false);
  const [wipeConfirmText, setWipeConfirmText] = useState("");
  const [webCopiedKind, setWebCopiedKind] = useState<
    "pcDownload" | "mobileLink" | "link" | "cli" | null
  >(null);

  const handleOpenWipeModal = () => {
    if (isBusy || isToGo || safetyMode === "full_wipe_unattended") return;
    setWipeConfirmText("");
    setWipeModalOpen(true);
  };

  const handleConfirmWipe = () => {
    if (wipeConfirmText.trim() === "WIPE") {
      setSafetyMode("full_wipe_unattended");
      setWipeModalOpen(false);
    }
  };

  const lastEvent = pipelineEvents[pipelineEvents.length - 1];
  const progressInfo = lastEvent ? summarizeEvent(lastEvent, t) : null;
  const monotonicPct = buildResult
    ? 100
    : Math.max(maxProgressPct, progressInfo?.pct ?? 0);
  const activeStageIdx = buildResult
    ? 5
    : building
      ? Math.max(maxStageIdx, progressInfo?.stageIdx ?? 0)
      : -1;

  const stages = [
    t.flashExtras.stages.payload,
    t.flashExtras.stages.download,
    t.flashExtras.stages.verify,
    t.flashExtras.stages.partition,
    t.flashExtras.stages.write,
  ];

  const usbEraseConfirmModal = (
    <UsbEraseConfirmModal
      open={usbEraseModalOpen}
      onClose={() => setUsbEraseModalOpen(false)}
      onConfirm={() => void startBuild()}
      selectedUsbDisk={selectedUsbDisk}
      distroName={currentDistro?.name ?? distroId}
      isToGo={isToGo}
      isArmed={isArmed}
      selectedUsbIsFixed={selectedUsbIsFixed}
      t={t}
    />
  );

  // Web Recipe Studio delegates directly to Step 3 handoff panel
  if (!isTauri) {
    return (
      <div className="space-y-4">
        <div>
          <h1 className="text-[17px] font-semibold text-fg-primary tracking-tight">
            {t.studio.webSteps.flash}
          </h1>
          <p className="text-xs text-fg-muted mt-1 leading-relaxed">
            {t.flashExtras.webHandoffBody}
          </p>
        </div>
        <WebWorkshopHandoffPanel
          distroId={distroId}
          distroName={currentDistro?.name ?? distroId}
          includeLiveEntry={includeLiveEntry}
          setIncludeLiveEntry={setIncludeLiveEntry}
          localization={localization}
          experience={experience}
          software={software}
          recipeTitle={activeRecipeBanner?.title}
          username={username}
          webCopiedKind={webCopiedKind}
          setWebCopiedKind={setWebCopiedKind}
          t={t}
        />
      </div>
    );
  }

  // ---------------------------------------------------------------------------
  // STATE C: Dedicated Completion Guide
  // ---------------------------------------------------------------------------
  if (buildResult && !building) {
    return (
      <div className="space-y-4">
        <section className="rounded-2xl bg-success-soft border border-success-border p-5 space-y-4 shadow-card">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="space-y-1">
              <div className="flex items-center gap-2 text-base font-semibold text-success-fg">
                <CheckCircle2 className="w-5 h-5 shrink-0" />
                <h1>{t.step4.doneTitle}</h1>
              </div>
              <p className="text-xs text-fg-secondary font-mono break-all">
                {buildResult.output_location} — {buildResult.summary}
              </p>
            </div>
            {buildResult.mode === "linux_to_go" ? (
              <span className="text-xs font-mono px-2.5 py-1 rounded bg-surface-2 text-accent-fg border border-accent-border shrink-0">
                Linux To Go · Btrfs zstd:1
              </span>
            ) : (
              buildResult.usb_layout && (
                <span className="text-xs font-mono px-2.5 py-1 rounded bg-surface-2 text-accent-fg border border-accent-border shrink-0">
                  {buildResult.usb_layout === "dual_esp_iso9660"
                    ? t.step4.layoutDualEsp
                    : t.step4.layoutSingleFat32}
                </span>
              )
            )}
          </div>

          {(buildResult.mode === "usb_uefi" ||
            buildResult.mode === "linux_to_go") &&
            hostFlashCaps.showWindowsFormatPopupWarning && (
              <div className="rounded-xl bg-warning-soft border border-warning-border p-3.5 space-y-1">
                <div className="flex items-start gap-2 text-xs font-semibold text-warning-fg">
                  <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
                  <span>{t.flashExtras.antiFormatTitle}</span>
                </div>
                <p className="text-xs text-fg-primary leading-relaxed pl-6">
                  {t.flashExtras.antiFormatBody}
                </p>
              </div>
            )}

          <div className="rounded-xl bg-surface-2 border border-border-subtle p-4 space-y-2">
            <h2 className="text-[13.5px] font-semibold text-fg-primary">
              {t.v05.flash.completionStepsTitle}
            </h2>
            <p className="text-xs text-fg-secondary leading-relaxed">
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
                <p className="text-xs text-accent-fg leading-relaxed pt-1">
                  {t.flashExtras.shiftRestartTip}
                </p>
              )}
          </div>

          {(buildResult.mode === "usb_uefi" ||
            buildResult.mode === "linux_to_go" ||
            buildResult.mode === "ventoy_bundle") && (
            <EmergencyQrCheatSheetCard
              distroId={distroId}
              distroName={currentDistro?.name ?? distroId}
              username={username}
              hostname={hostname}
              targetLocale={localization.locale}
              safetyMode={safetyMode}
              isLinuxToGo={buildResult.mode === "linux_to_go"}
              outputMode={buildResult.mode}
              showWindowsFormatPopupWarning={
                hostFlashCaps.showWindowsFormatPopupWarning
              }
              hostPreflight={hostPreflight}
              uiLang={uiLang}
              t={t}
            />
          )}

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
  // STATE B: Focused Progress / Error View
  // ---------------------------------------------------------------------------
  if (building || buildError) {
    const friendlyError = buildError
      ? translateBackendError(buildError, uiLang)
      : null;

    return (
      <div className="space-y-4">
        <section className="rounded-xl bg-surface-2 border border-border-subtle p-5 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h1 className="text-[17px] font-semibold text-fg-primary tracking-tight">
                {building
                  ? t.v05.flash.progressTitle
                  : (friendlyError?.headline ?? t.v05.flash.progressTitle)}
              </h1>
              <p className="text-xs text-fg-muted mt-0.5">
                {currentDistro?.name ?? distroId} ·{" "}
                {isToGo
                  ? t.studio.modeCards.linux_to_go.title
                  : t.step4.modes[output.mode]}
              </p>
            </div>
            {building && (
              <span className="font-mono text-lg font-semibold tabular-nums text-accent-fg">
                {monotonicPct}%
              </span>
            )}
          </div>

          <div className="grid grid-cols-2 @md:grid-cols-5 gap-2">
            {stages.map((label, idx) => {
              const done = activeStageIdx > idx;
              const current = activeStageIdx === idx && building;
              return (
                <div
                  key={label}
                  className={`px-2.5 py-2 rounded-lg border text-xs font-medium flex items-center justify-center gap-1.5 transition ${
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
                  <span className="truncate">{label}</span>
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
              className="w-full h-2.5 rounded-full bg-surface-well overflow-hidden border border-border-subtle"
            >
              <div
                className={`h-full transition-all duration-200 ${
                  buildError
                    ? "bg-danger-solid"
                    : isArmed
                      ? "bg-danger-solid"
                      : "bg-accent-solid"
                }`}
                style={{ width: `${Math.max(monotonicPct, 6)}%` }}
              />
            </div>

            {(building || progressInfo) && (
              <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                <span className="font-mono text-fg-secondary truncate">
                  {progressInfo ? progressInfo.label : t.step4.building}
                </span>
                {progressInfo?.telemetry && building && (
                  <span className="font-mono tabular-nums px-2 py-0.5 rounded bg-accent-soft border border-accent-border text-accent-fg shrink-0">
                    {progressInfo.telemetry}
                  </span>
                )}
              </div>
            )}

            {building && isPhysicalUsbMode && activeStageIdx >= 3 && (
              <div className="text-xs font-medium text-warning-fg">
                {t.flashExtras.rawWriteLockHint}
              </div>
            )}

            {verifiedSha && (
              <div className="text-[11px] font-mono tabular-nums text-fg-muted">
                SHA-256: {verifiedSha.slice(0, 16)}…{verifiedSha.slice(-8)}
              </div>
            )}
          </div>

          {friendlyError && (
            <div className="rounded-xl bg-danger-soft border border-danger-border p-4 space-y-2.5 text-xs">
              <StatusIndicator
                tone="danger"
                size="md"
                label={friendlyError.headline}
              />
              <p className="text-fg-primary leading-relaxed">
                {friendlyError.suggestion}
              </p>
              {isTauri && friendlyError.suggestGithubMirror && (
                <div className="pt-0.5">
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => {
                      clearBuildFeedback();
                      jumpToField("account", "gfl-input-github-mirror");
                    }}
                    leftIcon={<Rocket className="w-3.5 h-3.5 text-accent-fg" />}
                  >
                    {t.flashExtras.linuxToGo.configureGithubMirrorBtn}
                  </Button>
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
              <div className="max-h-40 overflow-y-auto rounded-md bg-surface-0 border border-border-subtle p-2.5 font-mono text-[11px] text-fg-secondary space-y-1">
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
                    : isArmed
                      ? t.flashExtras.startFlashArmed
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
  // STATE A: Review & Prepare (Clean Single-Column Flow)
  // ---------------------------------------------------------------------------
  const firstIssue = readiness.issues[0];
  const primaryCtaLabel = !readiness.canBuild && firstIssue
    ? `${t.v05.flash.ctaMissingPrefix} ${firstIssue.message}`
    : needsToGoBenchFirst
      ? t.flashExtras.linuxToGo.benchBtn
      : isToGo
        ? t.flashExtras.linuxToGo.startToGoBtn
        : isArmed
          ? t.flashExtras.startFlashArmed
          : t.step4.startFlash;

  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-[17px] font-semibold text-fg-primary tracking-tight">
          {t.step4.title}
        </h1>
        <p className="text-xs text-fg-muted mt-1 leading-relaxed">
          {t.step4.subtitle}
        </p>
      </div>

      {/* 1. Concise Build Configuration Summary + Offline Bundle Toggle */}
      <section className="rounded-lg bg-surface-2 border border-border-subtle p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-[13.5px] font-semibold text-fg-primary">
            {t.v05.flash.summaryTitle}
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

        <div className="grid grid-cols-2 @md:grid-cols-3 gap-2 text-xs">
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
            <div className="text-[11px] text-fg-muted">
              {t.v05.flash.summaryDistro}
            </div>
            <div className="font-semibold text-fg-primary truncate mt-0.5">
              {currentDistro?.name ?? distroId}
            </div>
          </div>
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
            <div className="text-[11px] text-fg-muted">
              {t.v05.flash.summaryMode}
            </div>
            <div className="font-semibold text-fg-primary truncate mt-0.5">
              {isToGo
                ? t.studio.modeCards.linux_to_go.title
                : output.mode === "usb_uefi"
                  ? t.studio.modeCards.usb_uefi.title
                  : t.step4.modes[output.mode]}
            </div>
          </div>
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
            <div className="text-[11px] text-fg-muted">
              {t.v05.flash.summaryAccount}
            </div>
            <div className="font-mono text-fg-primary truncate mt-0.5">
              {username || t.v05.account.usernamePlaceholder}
            </div>
          </div>
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
            <div className="text-[11px] text-fg-muted">
              {t.v05.flash.summaryApps}
            </div>
            <div className="font-semibold text-fg-primary truncate mt-0.5">
              {selectedAppCount} {t.workbench.subtitles.appsUnit}
            </div>
          </div>
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
            <div className="text-[11px] text-fg-muted">
              {t.envBar.summaryKeyboardLabel}
            </div>
            <div className="font-mono font-semibold text-fg-primary truncate mt-0.5">
              {localization.keyboard_layout.toUpperCase()}
              {localization.keyboard_variant
                ? ` (${localization.keyboard_variant})`
                : ""}
            </div>
          </div>
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
            <div className="text-[11px] text-fg-muted">
              {t.envBar.summaryRouteLabel}
            </div>
            <div className="font-semibold text-fg-primary truncate mt-0.5">
              {useMirrors
                ? t.envBar.regionShort[localization.region_profile]
                : t.envBar.officialOnlyShort}
            </div>
          </div>
        </div>

        {!readiness.canBuild && (
          <div className="flex flex-wrap gap-2 pt-1">
            {readiness.issues.map((iss) => (
              <button
                key={iss.field}
                type="button"
                disabled={isBusy}
                onClick={() => jumpToField(iss.section, iss.domId)}
                className={`gfl-touch-target px-2.5 py-1.5 rounded-lg border text-xs inline-flex items-center gap-2 transition cursor-pointer ${
                  iss.kind === "invalid"
                    ? "bg-danger-soft hover:opacity-90 border-danger-border text-danger-fg"
                    : "bg-warning-soft hover:opacity-90 border-warning-border text-warning-fg"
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

        {output.mode !== "vm_seed" && (
          <div
            data-testid="panel-flash-offline-summary"
            className="rounded-lg bg-surface-well border border-border-subtle px-3 py-2 flex flex-wrap items-center justify-between gap-2 text-xs"
          >
            <span className="inline-flex items-center gap-2 text-fg-secondary min-w-0">
              <span
                className={`w-2 h-2 rounded-full shrink-0 ${
                  output.bundle_offline_packages
                    ? "bg-accent-solid"
                    : "bg-border-control"
                }`}
                aria-hidden="true"
              />
              <span className="truncate font-medium text-fg-primary">
                {output.bundle_offline_packages
                  ? t.envBar.offlineSummaryOn
                  : t.envBar.offlineSummaryOff}
              </span>
            </span>
            <Button
              variant="secondary"
              size="sm"
              disabled={isBusy}
              onClick={() => jumpToField("apps")}
            >
              {t.envBar.offlineChangeInAppsBtn}
            </Button>
          </div>
        )}
      </section>

      {/* 2. Target PC Scope Toggle & Interactive Prep Checklist (Physical/Ventoy/Virtual USB Installer Modes Only) */}
      {isVmSeed ? (
        <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-3.5 flex items-start gap-2.5 text-xs text-fg-secondary leading-relaxed">
          <Info className="w-4 h-4 text-accent-fg shrink-0 mt-0.5" />
          <span>{t.flashExtras.vmSeedModeNote}</span>
        </section>
      ) : (
        !isToGo && (
        <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3">
          <div className="flex flex-col @md:flex-row @md:items-center justify-between gap-2.5">
            <span className="text-[13.5px] font-semibold text-fg-primary">
              {t.v05.flash.targetScopeTitle}
            </span>
            <div
              role="radiogroup"
              aria-label={t.v05.flash.targetScopeTitle}
              className="inline-flex rounded-lg bg-surface-well p-1 border border-border-subtle self-start"
            >
              {(["this_pc", "other_pc"] as const).map((scope) => {
                const active = targetPcScope === scope;
                return (
                  <button
                    key={scope}
                    type="button"
                    role="radio"
                    aria-checked={active}
                    onClick={() => setTargetPcScope(scope)}
                    className={`gfl-touch-target px-3 h-8 rounded-md text-xs font-medium transition cursor-pointer select-none ${
                      active
                        ? "bg-accent-solid text-accent-on font-semibold"
                        : "text-fg-muted hover:text-fg-primary"
                    }`}
                  >
                    {scope === "this_pc"
                      ? t.v05.flash.targetScopeThisPc
                      : t.v05.flash.targetScopeOtherPc}
                  </button>
                );
              })}
            </div>
          </div>

          {targetPcScope === "other_pc" ? (
            <p className="text-xs text-fg-muted leading-relaxed">
              {t.v05.flash.targetScopeOtherPcNote}
            </p>
          ) : (
            <DualBootChecklist
              advisories={dualBootAdvisories}
              checkedAdvisories={preflight.checkedAdvisories}
              onToggleChecked={preflight.toggleChecked}
              refreshingPreflight={preflight.refreshingPreflight}
              onRefreshPreflight={preflight.refreshHostPreflight}
              showDiskMgmtShortcut={preflight.showDiskMgmtShortcut}
              showPowerCfgShortcut={preflight.showPowerCfgShortcut}
              onOpenDiskMgmt={preflight.handleOpenDiskMgmt}
              onOpenPowerCfg={preflight.handleOpenPowerCfg}
              vmdCopied={preflight.vmdCopied}
              onCopyVmdCommand={preflight.handleCopyVmdCommand}
              actionError={preflight.actionError}
              uiLang={uiLang}
              t={t}
              className="pt-2 border-t border-border-subtle"
            />
          )}
        </section>
        )
      )}

      {/* 3. Disk Safety Policy OR Linux To Go Engineering Overview */}
      {isToGo ? (
        <section className="rounded-xl p-4 border bg-surface-2 border-accent-border shadow-card space-y-3">
          <div className="space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-[10.5px] font-mono font-semibold px-1.5 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
                {t.flashExtras.linuxToGo.safetyBypassBadge}
              </span>
              <h2 className="text-[13.5px] font-semibold text-fg-primary">
                {t.flashExtras.linuxToGo.panelTitle}
              </h2>
            </div>
            <p className="text-xs text-fg-secondary leading-relaxed">
              {t.flashExtras.linuxToGo.panelSubtitle}
            </p>
          </div>

          <div className="grid grid-cols-1 @md:grid-cols-2 gap-2 text-xs">
            {[
              {
                icon: Gauge,
                title: t.flashExtras.linuxToGo.ironLaw1Title,
                desc: t.flashExtras.linuxToGo.ironLaw1Desc,
              },
              {
                icon: ShieldCheck,
                title: t.flashExtras.linuxToGo.ironLaw2Title,
                desc: t.flashExtras.linuxToGo.ironLaw2Desc,
              },
              {
                icon: Zap,
                title: t.flashExtras.linuxToGo.ironLaw3Title,
                desc: t.flashExtras.linuxToGo.ironLaw3Desc,
              },
              {
                icon: HardDrive,
                title: t.flashExtras.linuxToGo.ironLaw4Title,
                desc: t.flashExtras.linuxToGo.ironLaw4Desc,
              },
            ].map(({ icon: Icon, title, desc }) => (
              <div
                key={title}
                className="rounded-lg bg-surface-well border border-border-subtle p-2.5 space-y-1"
              >
                <div className="font-semibold text-accent-fg flex items-center gap-1.5">
                  <Icon className="w-3.5 h-3.5 shrink-0" />
                  <span>{title}</span>
                </div>
                <p className="text-xs text-fg-secondary leading-relaxed">
                  {desc}
                </p>
              </div>
            ))}
          </div>
        </section>
      ) : (
        <section
          className={`rounded-xl p-4 border transition space-y-3 shadow-card ${
            isArmed
              ? "gfl-armed-stripes border-danger-solid"
              : "bg-surface-2 border-accent-border"
          }`}
        >
          <div className="flex flex-col @md:flex-row @md:items-center justify-between gap-3">
            <div className="flex items-start gap-2.5 min-w-0">
              {isArmed ? (
                <ShieldAlert className="w-4 h-4 text-danger-fg shrink-0 mt-0.5" />
              ) : (
                <ShieldCheck className="w-4 h-4 text-accent-fg shrink-0 mt-0.5" />
              )}
              <div className="space-y-1 min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <span
                    className={`text-[10.5px] font-semibold px-1.5 py-0.5 rounded ${
                      isArmed
                        ? "bg-danger-solid text-danger-on"
                        : "bg-accent-soft text-accent-fg border border-accent-border"
                    }`}
                  >
                    {isArmed
                      ? t.flashExtras.armingArmedBadge
                      : t.flashExtras.armingSafeBadge}
                  </span>
                  <span className="text-[13px] font-semibold text-fg-primary">
                    {isArmed ? t.step4.wipeModeTitle : t.step4.safeModeTitle}
                  </span>
                </div>
                <p className="text-xs text-fg-secondary leading-relaxed">
                  {isArmed
                    ? t.flashExtras.armingArmedSummary
                    : t.flashExtras.armingSafeSummary}
                </p>
              </div>
            </div>

            {isArmed ? (
              <Button
                variant="primary"
                size="sm"
                disabled={isBusy}
                onClick={() => setSafetyMode("interactive_storage")}
                leftIcon={<Lock className="w-3.5 h-3.5" />}
                className="shrink-0"
              >
                {t.flashExtras.armingDisarmBtn}
              </Button>
            ) : (
              <Button
                variant="secondary"
                size="sm"
                disabled={isBusy}
                onClick={handleOpenWipeModal}
                className="shrink-0"
              >
                {t.flashExtras.armingUnlockBtn}
              </Button>
            )}
          </div>

          {supportsLiveEntry && (
            <div className="pt-2.5 border-t border-border-subtle">
              <button
                type="button"
                role="checkbox"
                aria-checked={includeLiveEntry}
                disabled={isBusy}
                onClick={() => setIncludeLiveEntry(!includeLiveEntry)}
                className="gfl-touch-target inline-flex items-center gap-2 text-xs text-fg-secondary disabled:opacity-40 cursor-pointer select-none"
              >
                <span
                  className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                    includeLiveEntry
                      ? "bg-accent-solid border-accent-solid text-accent-on"
                      : "bg-surface-well border-border-control text-transparent"
                  }`}
                >
                  <Check className="w-3 h-3 stroke-[2.75]" />
                </span>
                <span>{t.step4.includeLive}</span>
              </button>
            </div>
          )}
        </section>
      )}

      {/* 4. Single-Column Image Source & Target Drive / Output File */}
      <fieldset
        disabled={isBusy}
        className="space-y-4 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
      >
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
          handleInspectIso={handleInspectIso}
          inspectingIso={inspectingIso}
          isoInspectError={isoInspectError}
          isoInspection={isoInspection}
          invalidateIsoInspection={invalidateIsoInspection}
          handleInspectToGoImage={handleInspectToGoImage}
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
            t={t}
          />
        ) : (
          needsOutputPath && (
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
          )
        )}
      </fieldset>

      {/* 5. Single Primary Launch Bar */}
      <section className="rounded-lg bg-surface-well border border-border-control p-4 flex flex-col @md:flex-row @md:items-center justify-between gap-3">
        <div className="min-w-0 space-y-0.5 text-xs">
          <div className="text-fg-secondary font-medium">{t.step4.idleHint}</div>
          {verifiedSha && (
            <div className="text-[11px] font-mono tabular-nums text-fg-muted">
              SHA-256: {verifiedSha.slice(0, 16)}…{verifiedSha.slice(-8)}
            </div>
          )}
        </div>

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
          className="shrink-0 max-w-full"
        >
          <span className="truncate">{primaryCtaLabel}</span>
        </Button>
      </section>

      {usbEraseConfirmModal}

      {/* Double-Confirmation Modal for Full-Wipe Arming */}
      <Modal
        open={wipeModalOpen}
        onClose={() => setWipeModalOpen(false)}
        labelledBy={wipeTitleId}
        srTitle={t.step4.wipeModalTitle}
        initialFocusRef={wipeInputRef}
      >
        <div className="rounded-2xl bg-surface-elevated border border-danger-solid p-5 space-y-3.5 shadow-elevated">
          <div className="flex items-center gap-2 text-danger-fg font-semibold text-[15px]">
            <AlertTriangle className="w-5 h-5 shrink-0" />
            <h3 id={wipeTitleId}>{t.step4.wipeModalTitle}</h3>
          </div>
          <p className="text-xs text-fg-secondary leading-relaxed">
            {t.step4.wipeModalBody}
          </p>
          <TextInput
            ref={wipeInputRef}
            type="text"
            aria-label={t.step4.wipeConfirmPlaceholder}
            value={wipeConfirmText}
            onChange={(e) => setWipeConfirmText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && wipeConfirmText.trim() === "WIPE") {
                handleConfirmWipe();
              }
            }}
            placeholder={t.step4.wipeConfirmPlaceholder}
            className="font-mono text-xs border-danger-border"
          />
          <div className="flex justify-end gap-2 pt-1">
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setWipeModalOpen(false)}
            >
              {t.step4.cancel}
            </Button>
            <Button
              variant="danger"
              size="md"
              disabled={wipeConfirmText.trim() !== "WIPE"}
              onClick={handleConfirmWipe}
            >
              {t.step4.confirmWipe}
            </Button>
          </div>
        </div>
      </Modal>
    </div>
  );
}
