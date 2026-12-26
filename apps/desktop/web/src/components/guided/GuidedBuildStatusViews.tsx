import {
  AlertTriangle,
  ArrowLeft,
  Check,
  CheckCircle2,
  Rocket,
  Square,
  TerminalSquare,
} from "lucide-react";
import { GITHUB_MIRROR_PRESETS } from "../../data/localizationPresets";
import type { UiLang } from "../../i18n";
import type { Dictionary } from "../../i18n/en";
import { translateBackendError } from "../../lib/errorTranslator";
import type { HostFlashUiCapabilities } from "../../lib/validation";
import type {
  BuildResult,
  HostPreflightReport,
  PipelineEvent,
  SafetyMode,
} from "../../types/gfl";
import { EmergencyQrCheatSheetCard } from "../flash/EmergencyQrCheatSheetCard";
import { summarizeEvent } from "../flash/PartitionBlueprints";
import { Button } from "../ui/Button";
import { Disclosure } from "../ui/Disclosure";
import { StatusIndicator } from "../ui/StatusIndicator";

/** Map backend 0..5 pipeline stage index cleanly into 4 plain-language beginner stages (0..3). */
function mapToGuidedStage(backendStageIdx: number): number {
  if (backendStageIdx <= 0) return 0;
  if (backendStageIdx <= 2) return 1;
  if (backendStageIdx <= 4) return 2;
  return 3;
}

export function GuidedCompletionView({
  buildResult,
  distroId,
  distroName,
  username,
  hostname,
  targetLocale,
  safetyMode,
  hostPreflight,
  hostFlashCaps,
  onClearFeedback,
  uiLang,
  t,
}: {
  buildResult: BuildResult;
  distroId: string;
  distroName: string;
  username: string;
  hostname: string;
  targetLocale: string;
  safetyMode: SafetyMode;
  hostPreflight: HostPreflightReport | null;
  hostFlashCaps: HostFlashUiCapabilities;
  onClearFeedback: () => void;
  uiLang: UiLang;
  t: Dictionary;
}) {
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

        {(buildResult.mode === "usb_uefi" ||
          buildResult.mode === "linux_to_go" ||
          buildResult.mode === "ventoy_bundle") && (
          <EmergencyQrCheatSheetCard
            distroId={distroId}
            distroName={distroName}
            username={username}
            hostname={hostname}
            targetLocale={targetLocale}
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
            onClick={onClearFeedback}
            leftIcon={<ArrowLeft className="w-4 h-4" />}
          >
            {t.v05.flash.completionMakeAnotherBtn}
          </Button>
        </div>
      </section>
    </div>
  );
}

export function GuidedProgressView({
  building,
  cancellingBuild,
  buildError,
  pipelineEvents,
  maxProgressPct,
  maxStageIdx,
  distroName,
  goalLabel,
  isToGo,
  isPhysicalUsbMode,
  isArmed,
  onCancel,
  onBack,
  onRetry,
  onQuickGithubMirrorRetry,
  onCustomGithubMirror,
  uiLang,
  t,
}: {
  building: boolean;
  cancellingBuild: boolean;
  buildError: string | null;
  pipelineEvents: PipelineEvent[];
  maxProgressPct: number;
  maxStageIdx: number;
  distroName: string;
  goalLabel: string;
  isToGo: boolean;
  isPhysicalUsbMode: boolean;
  isArmed: boolean;
  onCancel: () => void;
  onBack: () => void;
  onRetry: () => void;
  onQuickGithubMirrorRetry: (preset: string) => void;
  onCustomGithubMirror: () => void;
  uiLang: UiLang;
  t: Dictionary;
}) {
  const lastEvent = pipelineEvents[pipelineEvents.length - 1];
  const progressInfo = lastEvent ? summarizeEvent(lastEvent, t) : null;
  const monotonicPct = Math.max(maxProgressPct, progressInfo?.pct ?? 0);
  const guidedStageIdx = building
    ? mapToGuidedStage(Math.max(maxStageIdx, progressInfo?.stageIdx ?? 0))
    : -1;
  const friendlyError = buildError
    ? translateBackendError(buildError, uiLang, "guided")
    : null;

  return (
    <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-5 sm:p-6 space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-lg sm:text-xl font-bold text-fg-primary tracking-tight">
            {building
              ? t.v05.flash.progressTitle
              : (friendlyError?.headline ?? t.v05.flash.progressTitle)}
          </h1>
          <p className="text-xs text-fg-muted mt-1">
            {distroName} · {goalLabel}
          </p>
        </div>
        {building && (
          <span className="font-mono text-2xl font-bold tabular-nums text-accent-fg">
            {monotonicPct}%
          </span>
        )}
      </div>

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

      {friendlyError && (
        <div className="rounded-xl bg-danger-soft border border-danger-border p-4 space-y-3 text-xs">
          <StatusIndicator tone="danger" size="md" label={friendlyError.headline} />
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
                    onClick={() => onQuickGithubMirrorRetry(preset)}
                    leftIcon={<Rocket className="w-3.5 h-3.5" />}
                  >
                    {t.guided.setupStep.githubQuickFixBtn} {preset}
                  </Button>
                ))}
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={onCustomGithubMirror}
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
            onClick={onCancel}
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
              onClick={onBack}
              leftIcon={<ArrowLeft className="w-4 h-4" />}
            >
              {t.v05.flash.progressBackBtn}
            </Button>
            <Button
              variant={isArmed ? "danger" : "primary"}
              size="md"
              onClick={onRetry}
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
  );
}
