import { useEffect, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronUp,
  Gauge,
  Globe2,
  HardDrive,
  Lock,
  Rocket,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";
import {
  COMMON_LOCALES,
  getShortLocaleLabel,
} from "../../data/localizationPresets";
import { useDualBootPreflight } from "../../hooks/useDualBootPreflight";
import { useFlashBuildController } from "../../hooks/useFlashBuildController";
import { formatDiskVolumesSummary } from "../../lib/validation";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../../state/wizardStore";
import type { RegionProfile } from "../../types/gfl";
import { FileOutputCard } from "../flash/FileOutputCard";
import { IsoSourceCard } from "../flash/IsoSourceCard";
import { formatSize } from "../flash/PartitionBlueprints";
import { UsbTargetCard } from "../flash/UsbTargetCard";
import { DotfilesTrustBanner } from "../shared/DotfilesTrustBanner";
import { DualBootChecklist } from "../shared/DualBootChecklist";
import { GithubMirrorSelector } from "../shared/GithubMirrorSelector";
import { TimezoneSelectField } from "../shared/TimezoneSelectField";
import { UsbEraseConfirmModal } from "../shared/UsbEraseConfirmModal";
import { Button } from "../ui/Button";
import { Field, SelectInput, TextInput } from "../ui/Field";
import { StatusIndicator } from "../ui/StatusIndicator";
import { GuidedAccountWifiCards } from "./GuidedAccountWifiCards";
import {
  GuidedCompletionView,
  GuidedProgressView,
} from "./GuidedBuildStatusViews";

const NETWORK_DRAWER_FOCUS_IDS = new Set([
  "gfl-input-github-mirror",
  "gfl-input-local-iso",
  "gfl-input-proxy-http",
  "gfl-input-proxy-https",
  "gfl-input-no-proxy",
  "gfl-input-timezone",
]);

export function GuidedSetupAndStartStep() {
  const { uiLang, t, hostPreflight } = useEnvironment();
  const {
    distroId,
    safetyMode,
    setSafetyMode,
    username,
    hostname,
    autoLogin,
    localization,
    setLocalization,
    switchRegion,
    proxy,
    setProxy,
    useMirrors,
    setUseMirrors,
    githubMirror,
    setGithubMirror,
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
    buildError,
    buildResult,
    clearBuildFeedback,
    cancelActiveBuild,
    startBuild,
  } = useBuildPipeline();

  const flash = useFlashBuildController(t.guided.setupStep.doneTitle);
  const preflight = useDualBootPreflight({ includeHardwareExtras: true });

  const [networkDrawerOpen, setNetworkDrawerOpen] = useState(
    () =>
      output.iso_source.kind === "local" ||
      Boolean(githubMirror?.trim()) ||
      proxy.mode === "manual",
  );

  const hasNetworkDrawerError = Boolean(
    visibleFieldError("network.github_mirror") ||
      visibleFieldError("network.proxy") ||
      visibleFieldError("network.proxy.no_proxy") ||
      visibleFieldError("localization.timezone") ||
      readiness.issues.some((i) => i.field === "output.local_iso"),
  );

  useEffect(() => {
    if (pendingFocusDomId && NETWORK_DRAWER_FOCUS_IDS.has(pendingFocusDomId)) {
      setNetworkDrawerOpen(true);
    }
  }, [pendingFocusDomId]);

  const effectiveNetworkOpen = networkDrawerOpen || hasNetworkDrawerError;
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
            setNetworkDrawerOpen(true);
            jumpToField("account", "gfl-input-github-mirror");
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

      {/* Host Dual-Boot & Hardware Safety Checklist (BitLocker, Intel VMD, Fast Startup, Unallocated Space, NVIDIA MOK, Wi-Fi) */}
      {preflight.advisories.length > 0 && (
        <section className="rounded-2xl bg-surface-2 border border-warning-border shadow-card p-4 sm:p-5">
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

        {/* 3. Compact Region, Download Speed & Local Image Drawer */}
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

              <TimezoneSelectField
                timezone={localization.timezone}
                onChange={(tz) => setLocalization({ timezone: tz })}
                onBlur={() => markFieldTouched("localization.timezone")}
                error={visibleFieldError("localization.timezone")}
                t={t}
              />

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

              <GithubMirrorSelector
                githubMirror={githubMirror}
                onChange={setGithubMirror}
                onBlur={() => markFieldTouched("network.github_mirror")}
                error={visibleFieldError("network.github_mirror")}
                t={t}
                className="rounded-xl bg-surface-well border border-border-subtle p-3.5"
              />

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
                          onBlur={() => markFieldTouched("network.proxy")}
                          className="font-mono text-xs"
                        />
                      )}
                    </Field>
                  </div>
                )}
              </div>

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
                  jumpToField("account", "gfl-input-github-mirror")
                }
                hideGithubMirrorRow
                effectiveUsbLayout={flash.effectiveUsbLayout}
                skipLocalChecksum={skipLocalChecksum}
                setSkipLocalChecksum={setSkipLocalChecksum}
                uiLang={uiLang}
                t={t}
              />
            </div>
          )}
        </section>

        {/* 4. Target Device Selection */}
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
