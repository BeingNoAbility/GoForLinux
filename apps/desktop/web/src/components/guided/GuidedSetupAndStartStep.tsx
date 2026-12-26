import { useEffect, useState } from "react";
import {
  ChevronDown,
  ChevronUp,
  Disc,
  Gauge,
  HardDrive,
  Lock,
  Rocket,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";
import { getShortLocaleLabel } from "../../data/localizationPresets";
import { useDualBootPreflight } from "../../hooks/useDualBootPreflight";
import { useFlashBuildController } from "../../hooks/useFlashBuildController";
import { formatDiskVolumesSummary } from "../../lib/validation";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../../state/wizardStore";
import { FileOutputCard } from "../flash/FileOutputCard";
import { IsoSourceCard } from "../flash/IsoSourceCard";
import { formatSize } from "../flash/PartitionBlueprints";
import { UsbTargetCard } from "../flash/UsbTargetCard";
import { DotfilesTrustBanner } from "../shared/DotfilesTrustBanner";
import { DualBootChecklist } from "../shared/DualBootChecklist";
import { UsbEraseConfirmModal } from "../shared/UsbEraseConfirmModal";
import { Button } from "../ui/Button";
import { StatusIndicator } from "../ui/StatusIndicator";
import { GuidedAccountWifiCards } from "./GuidedAccountWifiCards";
import {
  GuidedCompletionView,
  GuidedProgressView,
} from "./GuidedBuildStatusViews";

export function GuidedSetupAndStartStep() {
  const { uiLang, t, hostPreflight, openEnvModal } = useEnvironment();
  const {
    distroId,
    safetyMode,
    setSafetyMode,
    targetPcScope,
    setTargetPcScope,
    username,
    hostname,
    autoLogin,
    localization,
    githubMirror,
    pendingRecipeDotfilesRepo,
    allowPendingRecipeDotfiles,
    setAllowPendingRecipeDotfiles,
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

  const flash = useFlashBuildController(t.guided.setupStep.doneTitle);
  const preflight = useDualBootPreflight({ includeHardwareExtras: true });

  const [isoBarOpen, setIsoBarOpen] = useState(
    () => output.iso_source.kind === "local" || Boolean(flash.cachedImageEntry),
  );

  const hasLocalIsoError = readiness.issues.some(
    (i) => i.field === "output.local_iso",
  );

  useEffect(() => {
    if (
      pendingFocusDomId === "gfl-input-local-iso" ||
      output.iso_source.kind === "local" ||
      Boolean(flash.cachedImageEntry)
    ) {
      setIsoBarOpen(true);
    }
  }, [flash.cachedImageEntry, output.iso_source.kind, pendingFocusDomId]);

  const effectiveIsoBarOpen = isoBarOpen || hasLocalIsoError;
  const distroName = flash.currentDistro?.name ?? distroId;
  const goalLabel = flash.isToGo
    ? t.guided.goalStep.togoTitle
    : output.mode === "usb_uefi"
      ? t.guided.goalStep.usbTitle
      : t.step4.modes[output.mode];

  const eraseModal = (
    <UsbEraseConfirmModal
      open={flash.usbEraseModalOpen}
      onClose={() => flash.setUsbEraseModalOpen(false)}
      onConfirm={() => void startBuild()}
      selectedUsbDisk={flash.selectedUsbDisk}
      distroName={distroName}
      isToGo={flash.isToGo}
      isArmed={flash.isArmed}
      selectedUsbIsFixed={flash.selectedUsbIsFixed}
      t={t}
    />
  );

  if (buildResult && !building) {
    return (
      <GuidedCompletionView
        buildResult={buildResult}
        distroId={distroId}
        distroName={distroName}
        username={username}
        hostname={hostname}
        targetLocale={localization.locale}
        safetyMode={safetyMode}
        hostPreflight={hostPreflight}
        hostFlashCaps={flash.hostFlashCaps}
        onClearFeedback={clearBuildFeedback}
        uiLang={uiLang}
        t={t}
      />
    );
  }

  if (building || buildError) {
    return (
      <div className="space-y-4">
        <GuidedProgressView
          building={building}
          cancellingBuild={cancellingBuild}
          buildError={buildError}
          pipelineEvents={pipelineEvents}
          maxProgressPct={maxProgressPct}
          maxStageIdx={maxStageIdx}
          distroName={distroName}
          goalLabel={goalLabel}
          isToGo={flash.isToGo}
          isPhysicalUsbMode={flash.isPhysicalUsbMode}
          isArmed={flash.isArmed}
          onCancel={() => void cancelActiveBuild()}
          onBack={() => {
            flash.setUsbEraseModalOpen(false);
            clearBuildFeedback();
          }}
          onRetry={flash.handlePrimaryStartClick}
          onQuickGithubMirrorRetry={flash.handleQuickGithubMirrorRetry}
          onCustomGithubMirror={() => {
            clearBuildFeedback();
            openEnvModal("gfl-input-github-mirror");
          }}
          uiLang={uiLang}
          t={t}
        />
        {eraseModal}
      </div>
    );
  }

  const firstIssue = readiness.issues[0];
  const targetDisplay = flash.isPhysicalUsbMode
    ? flash.selectedUsbDisk
      ? `${flash.selectedUsbDisk.model} (${formatSize(flash.selectedUsbDisk.size_bytes)})${formatDiskVolumesSummary(flash.selectedUsbDisk) ? ` · ${formatDiskVolumesSummary(flash.selectedUsbDisk)}` : ""}`
      : t.guided.setupStep.confirmNotSet
    : outputPath.trim() || t.guided.setupStep.confirmNotSet;

  const primaryCtaLabel =
    !readiness.canBuild && firstIssue
      ? `${t.guided.setupStep.missingCtaPrefix} ${firstIssue.message}`
      : flash.needsToGoBenchFirst
        ? t.flashExtras.linuxToGo.benchBtn
        : flash.isToGo
          ? t.flashExtras.linuxToGo.startToGoBtn
          : flash.isArmed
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

      {/* Host Dual-Boot & Hardware Safety Checklist with This PC / Another PC Scope Toggle */}
      {preflight.advisories.length > 0 && (
        <section className="rounded-2xl bg-surface-2 border border-warning-border shadow-card p-4 sm:p-5 space-y-3">
          {!flash.isToGo && output.mode !== "vm_seed" && (
            <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 pb-2.5 border-b border-border-subtle">
              <span className="text-[13px] font-semibold text-fg-primary">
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
          )}

          {!flash.isToGo &&
          output.mode !== "vm_seed" &&
          targetPcScope === "other_pc" ? (
            <p className="text-xs text-fg-muted leading-relaxed">
              {t.v05.flash.targetScopeOtherPcNote}
            </p>
          ) : (
            <DualBootChecklist
              advisories={preflight.advisories}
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
            />
          )}
        </section>
      )}

      {/* Untrusted Recipe Dotfiles Opt-In Trust Banner */}
      <DotfilesTrustBanner
        pendingRepo={pendingRecipeDotfilesRepo}
        allowed={allowPendingRecipeDotfiles}
        onToggleAllow={setAllowPendingRecipeDotfiles}
        t={t}
      />

      <fieldset
        disabled={isBusy}
        className="space-y-4 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
      >
        <GuidedAccountWifiCards />

        {/* Compact Image Source Bar (only when mode needs an ISO or To-Go image) */}
        {(flash.isToGo || flash.needsIso) && (
          <section
            data-testid="guided-iso-source-bar"
            className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-3.5 sm:p-4 space-y-3"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 min-w-0 text-xs text-fg-secondary">
                <Disc className="w-4 h-4 text-accent-fg shrink-0" aria-hidden="true" />
                <span className="font-medium text-fg-primary truncate">
                  {output.iso_source.kind === "local"
                    ? t.envBar.guidedImageBarLocal
                    : flash.cachedImageEntry && !flash.cachedImageEntry.is_partial
                      ? t.flashExtras.isoCacheHit
                      : t.envBar.guidedImageBarAuto}
                </span>
                {githubMirror?.trim() && (
                  <span className="px-2 py-0.5 rounded-full bg-accent-soft text-accent-fg border border-accent-border text-[11px] font-medium shrink-0">
                    {t.guided.setupStep.regionGithubMirrorTag}
                  </span>
                )}
              </div>

              <div className="flex flex-wrap items-center gap-2 shrink-0">
                {flash.isToGo && (
                  <Button
                    variant="secondary"
                    size="sm"
                    data-testid="guided-togo-github-mirror-btn"
                    onClick={() => openEnvModal("gfl-input-github-mirror")}
                    leftIcon={<Rocket className="w-3.5 h-3.5 text-accent-fg" />}
                  >
                    {t.flashExtras.linuxToGo.configureGithubMirrorBtn}
                  </Button>
                )}
                <Button
                  variant="secondary"
                  size="sm"
                  data-testid="guided-iso-source-toggle"
                  aria-expanded={effectiveIsoBarOpen}
                  onClick={() => setIsoBarOpen((v) => !v)}
                  rightIcon={
                    effectiveIsoBarOpen ? (
                      <ChevronUp className="w-3.5 h-3.5" />
                    ) : (
                      <ChevronDown className="w-3.5 h-3.5" />
                    )
                  }
                >
                  {effectiveIsoBarOpen
                    ? t.guided.setupStep.regionDoneBtn
                    : t.envBar.guidedImageBarToggle}
                </Button>
              </div>
            </div>

            {effectiveIsoBarOpen && (
              <div className="pt-3 border-t border-border-subtle">
                <IsoSourceCard
                  isToGo={flash.isToGo}
                  needsIso={flash.needsIso}
                  currentToGoSpec={flash.currentToGoSpec}
                  output={output}
                  setOutput={setOutput}
                  cachedImageEntry={flash.cachedImageEntry}
                  deleteCachedIsoFile={deleteCachedIsoFile}
                  localIsoPlaceholder={
                    flash.isToGo
                      ? `${flash.hostFlashCaps.localIsoPlaceholder} (.part00)`
                      : flash.hostFlashCaps.localIsoPlaceholder
                  }
                  handleBrowseToGoImage={flash.handleBrowseToGoImage}
                  handleBrowseIso={flash.handleBrowseIso}
                  handleInspectIso={flash.handleInspectIso}
                  inspectingIso={inspectingIso}
                  isoInspectError={isoInspectError}
                  isoInspection={isoInspection}
                  invalidateIsoInspection={invalidateIsoInspection}
                  handleInspectToGoImage={flash.handleInspectToGoImage}
                  inspectingToGo={inspectingToGo}
                  togoInspectError={togoInspectError}
                  togoInspection={togoInspection}
                  invalidateToGoInspection={invalidateToGoInspection}
                  githubMirror={githubMirror}
                  onConfigureGithubMirror={() =>
                    openEnvModal("gfl-input-github-mirror")
                  }
                  hideGithubMirrorRow={flash.isToGo}
                  effectiveUsbLayout={flash.effectiveUsbLayout}
                  skipLocalChecksum={skipLocalChecksum}
                  setSkipLocalChecksum={setSkipLocalChecksum}
                  uiLang={uiLang}
                  t={t}
                />
              </div>
            )}
          </section>
        )}

        {/* 3. Target Device Selection */}
        <div className="space-y-2">
          <div className="flex items-center gap-2 text-sm font-bold text-fg-primary px-1">
            <HardDrive className="w-4 h-4 text-accent-fg shrink-0" />
            <h2>{t.guided.setupStep.driveTitle}</h2>
          </div>

          {flash.isPhysicalUsbMode ? (
            <UsbTargetCard
              isToGo={flash.isToGo}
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
              expectedIsoBytes={flash.expectedIsoBytes}
              effectiveUsbLayout={flash.effectiveUsbLayout}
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
              ventoyRootPlaceholder={flash.hostFlashCaps.ventoyRootPlaceholder}
              handleBrowseDestination={flash.handleBrowseDestination}
              ventoyTargets={ventoyTargets}
              activeVentoyTarget={flash.activeVentoyTarget}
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

      {/* 5. 4-Line Final Confirmation Card + Primary CTA */}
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
            <dt className="text-fg-muted">{t.guided.setupStep.confirmRowSystem}</dt>
            <dd className="font-semibold text-fg-primary">
              {distroName} · {getShortLocaleLabel(localization.locale)} ·{" "}
              {selectedAppCount} {t.guided.appsStep.selectedUnit}
            </dd>
          </div>
          <div className="py-2.5 flex flex-col sm:flex-row sm:items-center justify-between gap-1">
            <dt className="text-fg-muted">{t.guided.setupStep.confirmRowAccount}</dt>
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
            <dt className="text-fg-muted">{t.guided.setupStep.confirmRowTarget}</dt>
            <dd className="font-semibold text-fg-primary truncate">
              {targetDisplay}
            </dd>
          </div>
        </dl>

        {flash.isArmed ? (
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
                : flash.isArmed
                  ? "danger"
                  : "primary"
            }
            size="lg"
            disabled={isBusy}
            onClick={flash.handlePrimaryStartClick}
            leftIcon={
              flash.needsToGoBenchFirst ? (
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

      {eraseModal}
    </div>
  );
}
