import { useEffect, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import {
  AlertTriangle,
  ArrowRight,
  FileOutput,
  HardDrive,
  RefreshCw,
  Usb,
} from "lucide-react";
import { gflApi } from "../lib/ipc";
import { localizeAdvisory } from "../lib/preflight";
import { useAppStore, type StepId } from "../store/appStore";
import type { IsoInspectResult, OutputMode, PhysicalDisk, PipelineEvent } from "../types/gfl";
import { DualBootDoctor } from "./DualBootDoctor";
import { FlashCompletionCard } from "./FlashCompletionCard";
import { FlashIsoSourceSection } from "./FlashIsoSourceSection";
import {
  L2G_MIN_DISK_BYTES,
  LinuxToGoFlashOptions,
  needsSlowDriveAck,
} from "./LinuxToGoFlashPanel";
import { EraseConfirmModal } from "./Modals";
import { WebRecipeHandoff } from "./WebRecipeHandoff";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { Toggle } from "./ui/Toggle";

const HEX64_RE = /^[0-9a-fA-F]{64}$/;

function formatGiB(bytes: number): string {
  return `${(bytes / 1024 ** 3).toFixed(1)} GiB`;
}

function formatVolumes(disk: PhysicalDisk): string {
  if (!disk.volumes || disk.volumes.length === 0) return "";
  return disk.volumes
    .map((v) => {
      const mp = v.mount_point.replace(/\\+$/, "");
      const lbl = v.label ? ` ${v.label}` : "";
      const fs = v.fs_type ? ` (${v.fs_type})` : "";
      return `${mp}${lbl}${fs}`.trim();
    })
    .filter(Boolean)
    .join(", ");
}

function formatBusLabel(bus: PhysicalDisk["bus"]): string {
  if (typeof bus === "string") {
    return bus === "thunderbolt" ? "Thunderbolt" : bus.toUpperCase();
  }
  return "USB";
}

function phaseLabel(
  ev: PipelineEvent | undefined,
  mode: OutputMode,
  progressPct: number,
  t: ReturnType<typeof useAppStore.getState>["t"],
): string {
  if (!ev) return t.flash.phases.writing;
  switch (ev.phase) {
    case "resolving_checksum":
      return t.flash.phases.resolving;
    case "downloading_iso":
      return t.flash.phases.downloading;
    case "mirror_switched":
      return t.flash.phases.mirrorSwitched;
    case "verifying_checksum":
      return progressPct >= 80
        ? t.flash.phases.verifyingReadback
        : t.flash.phases.verifying;
    case "checksum_verified":
      return t.flash.phases.verifying;
    case "generating_payload":
      return t.flash.phases.generating;
    case "downloading_offline_packages":
      return t.flash.phases.offline;
    case "formatting_usb":
      if (mode === "linux_to_go") return t.flash.phases.formattingGpt4;
      if (mode === "raw_iso_pass_through") return t.flash.phases.formattingRaw;
      return t.flash.phases.formatting;
    default:
      return t.flash.phases.writing;
  }
}

function formatTelemetry(ev: PipelineEvent | undefined): string {
  if (!ev) return "";
  const bps = "speed_bps" in ev && typeof ev.speed_bps === "number" ? ev.speed_bps : 0;
  const eta = "eta_secs" in ev && typeof ev.eta_secs === "number" ? ev.eta_secs : null;
  const parts: string[] = [];
  if (bps > 0) parts.push(`${(bps / (1024 * 1024)).toFixed(1)} MB/s`);
  if (eta != null && eta >= 0) {
    const mins = Math.floor(eta / 60);
    const secs = Math.floor(eta % 60);
    parts.push(`${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`);
  }
  return parts.join(" · ");
}

export function StepFlash() {
  const isTauri = useAppStore((s) => s.isTauri);
  const uiLang = useAppStore((s) => s.uiLang);
  const t = useAppStore((s) => s.t);
  const setStep = useAppStore((s) => s.setStep);
  const catalog = useAppStore((s) => s.catalog);
  const distroId = useAppStore((s) => s.distroId);
  const safetyMode = useAppStore((s) => s.safetyMode);
  const software = useAppStore((s) => s.software);
  const proxy = useAppStore((s) => s.proxy);
  const hostPreflight = useAppStore((s) => s.hostPreflight);
  const isoCache = useAppStore((s) => s.isoCache);
  const targetPcScope = useAppStore((s) => s.targetPcScope);
  const output = useAppStore((s) => s.output);
  const lastPrimaryMode = useAppStore((s) => s.lastPrimaryMode);
  const setOutputMode = useAppStore((s) => s.setOutputMode);
  const setOutput = useAppStore((s) => s.setOutput);
  const outputPath = useAppStore((s) => s.outputPath);
  const setOutputPath = useAppStore((s) => s.setOutputPath);
  const allowFixedUsb = useAppStore((s) => s.allowFixedUsb);
  const setAllowFixedUsb = useAppStore((s) => s.setAllowFixedUsb);
  const rawIsoExpectedSha256 = useAppStore((s) => s.rawIsoExpectedSha256);
  const usbDisks = useAppStore((s) => s.usbDisks);
  const refreshUsbDisks = useAppStore((s) => s.refreshUsbDisks);
  const building = useAppStore((s) => s.building);
  const cancelling = useAppStore((s) => s.cancelling);
  const progressPct = useAppStore((s) => s.progressPct);
  const pipelineEvents = useAppStore((s) => s.pipelineEvents);
  const buildError = useAppStore((s) => s.buildError);
  const buildResult = useAppStore((s) => s.buildResult);
  const startBuild = useAppStore((s) => s.startBuild);
  const cancelBuild = useAppStore((s) => s.cancelBuild);
  // Reactive shallow selector so Step 4 immediately re-renders when autoLogin/account fields change!
  const accountErrors = useAppStore(
    useShallow((s) => (s.output.mode === "raw_iso_pass_through" ? {} : s.getAccountErrors())),
  );

  const [eraseOpen, setEraseOpen] = useState(false);
  const [slowDriveAck, setSlowDriveAck] = useState(false);
  const [isoInspect, setIsoInspect] = useState<IsoInspectResult | null>(null);
  const [isoInspectErr, setIsoInspectErr] = useState<string | null>(null);
  const [isoInspecting, setIsoInspecting] = useState(false);

  const localIsoPath = output.iso_source.local_path?.trim() ?? "";
  const isRawIsoMode = output.mode === "raw_iso_pass_through";
  const inspectNeeded =
    isTauri &&
    output.mode !== "vm_seed" &&
    (isRawIsoMode || output.iso_source.kind === "local") &&
    localIsoPath.length > 0;

  useEffect(() => {
    if (!inspectNeeded) {
      setIsoInspect(null);
      setIsoInspectErr(null);
      setIsoInspecting(false);
      return;
    }
    let active = true;
    const timer = window.setTimeout(() => {
      setIsoInspecting(true);
      setIsoInspectErr(null);
      void gflApi
        .inspectLocalIso(localIsoPath, distroId, false, proxy)
        .then((res) => {
          if (active) setIsoInspect(res);
        })
        .catch((e) => {
          if (active) {
            setIsoInspect(null);
            setIsoInspectErr(e instanceof Error ? e.message : String(e));
          }
        })
        .finally(() => {
          if (active) setIsoInspecting(false);
        });
    }, 300);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [inspectNeeded, localIsoPath, distroId, proxy]);

  useEffect(() => {
    setSlowDriveAck(false);
  }, [output.target_disk_id, output.mode]);

  if (!isTauri) {
    return <WebRecipeHandoff />;
  }

  const isLinuxToGo = output.mode === "linux_to_go";
  const isRawIso = output.mode === "raw_iso_pass_through";
  const isFileExport = output.mode === "virtual_usb_image" || output.mode === "vm_seed";
  const isUsbTarget = output.mode === "usb_uefi" || isLinuxToGo || isRawIso;
  const selectedDisk = usbDisks.find((d) => d.disk_id === output.target_disk_id) ?? null;
  const accountErrorEntries = Object.entries(accountErrors);
  const hasAccountErrors = accountErrorEntries.length > 0;
  const needsLocalIso = isRawIso || output.iso_source.kind === "local";
  const missingLocalIso = output.mode !== "vm_seed" && needsLocalIso && !localIsoPath;
  const trimmedSha = rawIsoExpectedSha256.trim();
  const invalidRawSha = isRawIso && trimmedSha.length > 0 && !HEX64_RE.test(trimmedSha);
  const missingUsb = isUsbTarget && !selectedDisk;
  const l2gTooSmall =
    isLinuxToGo && selectedDisk !== null && selectedDisk.size_bytes < L2G_MIN_DISK_BYTES;
  const l2gSlowBlocked =
    isLinuxToGo && needsSlowDriveAck(selectedDisk) && !slowDriveAck;
  const espLow =
    hostPreflight?.esp_free_bytes != null &&
    hostPreflight.esp_free_bytes < 30 * 1024 * 1024;
  const firstBlocker = hostPreflight?.advisories.find((a) => a.severity === "blocker");
  const hasPreflightBlocker =
    targetPcScope === "this_pc" &&
    output.mode === "usb_uefi" &&
    (espLow || Boolean(firstBlocker));
  const canStart =
    !building &&
    !hasAccountErrors &&
    !missingLocalIso &&
    !invalidRawSha &&
    !missingUsb &&
    !l2gTooSmall &&
    !l2gSlowBlocked &&
    !hasPreflightBlocker;

  const latestEvent = pipelineEvents[pipelineEvents.length - 1];
  const currentPhaseText = phaseLabel(latestEvent, output.mode, progressPct, t);
  const telemetryText = formatTelemetry(latestEvent);

  const distro = catalog.distros.find((d) => d.id === distroId) ?? catalog.distros[0];
  const distroName = distro?.name ?? "Ubuntu 26.04 LTS";
  const cachedIsoEntry =
    isoCache?.entries.find(
      (e) => !e.is_partial && (e.filename === distro?.iso.filename || e.distro_id === distroId),
    ) ?? null;

  const internalDisks = hostPreflight?.internal_disks ?? [];
  const lockedInternalDisk =
    !isRawIso &&
    !isLinuxToGo &&
    safetyMode === "full_wipe_unattended" &&
    targetPcScope === "this_pc" &&
    internalDisks.length === 1 &&
    internalDisks[0]?.serial?.trim()
      ? internalDisks[0]
      : null;

  const summarySafetyText = isLinuxToGo
    ? t.nav.hardwareL2gSafe
    : isRawIso
      ? t.system.modeRawIso
      : safetyMode === "full_wipe_unattended"
        ? lockedInternalDisk
          ? t.flash.singleDiskLocked(lockedInternalDisk.model, lockedInternalDisk.serial ?? "")
          : t.system.safetyWipe
        : t.system.safetySafe;

  const selectedAppsCount = software.curated_ids.length + software.flatpak_ids.length;
  const summaryPayloadText = isRawIso
    ? trimmedSha
      ? `${localIsoPath || "—"} · SHA-256 ✓`
      : localIsoPath || "—"
    : `${distroName} · ${selectedAppsCount} ${t.apps.selectedCount} · ${
        output.bundle_offline_packages
          ? t.personalize.offlineVaultReadyBadge
          : t.apps.deliveryOnlineShort
      }`;

  const errorStepForField = (field: string): StepId =>
    field.startsWith("identity.") ||
    field.startsWith("password") ||
    field.startsWith("localization.") ||
    field.startsWith("network.")
      ? "account"
      : "system";

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-xl font-semibold tracking-tight">
          {isRawIso ? t.flash.rawIsoTitle : t.flash.title}
        </h1>
        <p className="text-sm text-fg-secondary mt-1">
          {isRawIso ? t.flash.rawIsoSubtitle : t.flash.subtitle}
        </p>
      </div>

      <DualBootDoctor />

      {isFileExport && (
        <div className="rounded-xl bg-accent-soft border border-accent-border p-3.5 flex flex-wrap items-center justify-between gap-2 text-xs">
          <div className="flex items-center gap-2 font-medium text-accent-fg">
            <FileOutput className="w-4 h-4 shrink-0" aria-hidden="true" />
            <span>{t.flash.advancedExportActiveBanner(t.flash.modes[output.mode])}</span>
          </div>
          <Button variant="secondary" size="sm" onClick={() => setOutputMode(lastPrimaryMode)}>
            {t.flash.switchBackToUsb}
          </Button>
        </div>
      )}

      {/* ISO Source & Target Media Card */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-sm font-semibold">{t.flash.outputModeTitle}</h2>
          <span className="text-[11px] font-medium px-2 py-0.5 rounded-full bg-surface-1 border border-border-subtle text-fg-secondary">
            {t.flash.modes[output.mode]}
          </span>
        </div>

        {output.mode !== "vm_seed" && (
          <FlashIsoSourceSection
            isRawIso={isRawIso}
            needsLocalIso={needsLocalIso}
            cachedIsoEntry={cachedIsoEntry}
            isoInspecting={isoInspecting}
            isoInspectErr={isoInspectErr}
            isoInspect={isoInspect}
            invalidRawSha={invalidRawSha}
          />
        )}

        {isUsbTarget ? (
          <div className="space-y-2.5 pt-2.5 border-t border-border-subtle">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-semibold inline-flex items-center gap-1.5">
                <Usb className="w-4 h-4 text-accent-fg" aria-hidden="true" />
                {t.flash.usbTargetTitle}
              </span>
              <div className="flex flex-wrap items-center gap-2">
                <Toggle
                  inline
                  checked={allowFixedUsb}
                  onChange={setAllowFixedUsb}
                  label={t.flash.includeFixedUsb}
                />
                <Button
                  variant="secondary"
                  size="sm"
                  leftIcon={<RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />}
                  onClick={() => void refreshUsbDisks()}
                >
                  {t.flash.refreshDisks}
                </Button>
              </div>
            </div>

            {usbDisks.length === 0 ? (
              <p className="text-xs text-fg-muted p-3 rounded-lg bg-surface-1 border border-border-subtle">
                {isLinuxToGo ? t.flash.noUsbFoundL2g : t.flash.noUsbFound}
              </p>
            ) : (
              <div className="space-y-2">
                {usbDisks.map((disk) => {
                  const active = output.target_disk_id === disk.disk_id;
                  const vols = formatVolumes(disk);
                  return (
                    <button
                      key={disk.disk_id}
                      type="button"
                      aria-pressed={active}
                      onClick={() => setOutput({ target_disk_id: disk.disk_id })}
                      className={`w-full text-left p-3 rounded-lg border transition cursor-pointer flex items-center justify-between gap-3 ${
                        active
                          ? "bg-accent-soft border-accent-solid"
                          : "bg-surface-1 border-border-subtle hover:border-border-control"
                      }`}
                    >
                      <div className="min-w-0 space-y-0.5">
                        <div className="text-xs font-semibold flex flex-wrap items-center gap-1.5">
                          <HardDrive
                            className="w-3.5 h-3.5 text-accent-fg shrink-0"
                            aria-hidden="true"
                          />
                          <span className="truncate">{disk.model}</span>
                          <span className="text-[10px] font-mono px-1.5 py-0.2 rounded bg-surface-2 border border-border-subtle text-fg-secondary">
                            {formatBusLabel(disk.bus)}
                          </span>
                          <span
                            className={`text-[10px] font-medium px-1.5 py-0.2 rounded border ${
                              disk.is_ssd_like === true
                                ? "bg-success-soft text-success-fg border-success-border"
                                : "bg-warning-soft text-warning-fg border-warning-border"
                            }`}
                          >
                            {disk.is_ssd_like === true
                              ? t.flash.diskSsdVerified
                              : t.flash.diskNonSsd}
                          </span>
                        </div>
                        <div className="text-[11px] text-fg-secondary font-mono truncate">
                          {disk.disk_id} · {formatGiB(disk.size_bytes)}
                          {vols ? ` · ${vols}` : ""}
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
            {isLinuxToGo && (
              <LinuxToGoFlashOptions
                selectedDisk={selectedDisk}
                slowDriveAck={slowDriveAck}
                onSlowDriveAckChange={setSlowDriveAck}
              />
            )}
          </div>
        ) : (
          <div className="space-y-1.5 pt-2.5 border-t border-border-subtle">
            <label htmlFor="gfl-input-output-path" className="text-xs font-medium block">
              {t.flash.outputPathLabel}
            </label>
            <div className="flex gap-2">
              <input
                id="gfl-input-output-path"
                type="text"
                value={outputPath}
                onChange={(e) => setOutputPath(e.target.value)}
                className="flex-1 h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
              />
              <Button
                variant="secondary"
                size="sm"
                onClick={async () => {
                  const ext = output.mode === "vm_seed" ? "iso" : "img";
                  const p = await gflApi.pickSavePath(outputPath, ext);
                  if (p) setOutputPath(p);
                }}
              >
                {t.flash.browseSave}
              </Button>
            </div>
          </div>
        )}

        {/* Advanced Export (.img / VM Seed) builds GPT-3 installer payloads only — hidden in Raw ISO & Linux To Go */}
        {!isRawIso && !isLinuxToGo && (
          <div className="pt-2 border-t border-border-subtle">
            <Disclosure title={t.flash.advancedExportTitle} defaultOpen={isFileExport}>
              <div className="flex flex-wrap gap-2 pt-2">
                <Button
                  variant={output.mode === "virtual_usb_image" ? "primary" : "secondary"}
                  size="sm"
                  onClick={() => setOutputMode("virtual_usb_image")}
                >
                  {t.flash.modes.virtual_usb_image}
                </Button>
                <Button
                  variant={output.mode === "vm_seed" ? "primary" : "secondary"}
                  size="sm"
                  onClick={() => setOutputMode("vm_seed")}
                >
                  {t.flash.modes.vm_seed}
                </Button>
                {isFileExport && (
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => setOutputMode(lastPrimaryMode === "linux_to_go" ? "usb_uefi" : lastPrimaryMode)}
                  >
                    {t.flash.switchBackToUsb}
                  </Button>
                )}
              </div>
            </Disclosure>
          </div>
        )}
      </section>

      {/* Actionable Validation Blockers */}
      {hasPreflightBlocker && (
        <div className="p-3 rounded-xl bg-danger-soft border border-danger-border text-xs text-danger-fg flex items-start gap-2">
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
          <div>
            {espLow
              ? t.flash.espBlockerHint
              : firstBlocker && hostPreflight
                ? localizeAdvisory(firstBlocker, hostPreflight, uiLang).detail
                : firstBlocker?.detail}
          </div>
        </div>
      )}
      {missingLocalIso && (
        <div className="p-3 rounded-xl bg-warning-soft border border-warning-border text-xs text-warning-fg flex items-start gap-2">
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
          <div>{t.flash.localIsoRequiredHint}</div>
        </div>
      )}
      {hasAccountErrors && (
        <div className="p-3 rounded-xl bg-warning-soft border border-warning-border text-xs text-warning-fg space-y-1.5">
          {accountErrorEntries.map(([field, msg]) => (
            <div key={field} className="flex items-center justify-between gap-2">
              <div className="flex items-start gap-2 min-w-0">
                <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
                <span>{msg}</span>
              </div>
              <button
                type="button"
                onClick={() => setStep(errorStepForField(field))}
                className="shrink-0 font-semibold underline hover:opacity-80 cursor-pointer inline-flex items-center gap-0.5"
              >
                {t.flash.fixBlockerLink}
                <ArrowRight className="w-3 h-3" aria-hidden="true" />
              </button>
            </div>
          ))}
        </div>
      )}
      {buildError && (
        <div className="p-3 rounded-xl bg-danger-soft border border-danger-border text-xs text-danger-fg">
          {buildError}
        </div>
      )}

      {/* 4-Line Final Pre-Flight Summary Card */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-3.5 shadow-card space-y-2">
        <div className="text-xs font-semibold text-fg-secondary">
          {t.flash.preflightSummaryTitle}
        </div>
        <dl className="divide-y divide-border-subtle text-xs">
          {[
            [t.flash.summaryMode, t.flash.modes[output.mode], false],
            [
              t.flash.summaryTarget,
              isUsbTarget
                ? selectedDisk
                  ? `${selectedDisk.model} (${formatGiB(selectedDisk.size_bytes)})`
                  : "—"
                : outputPath,
              true,
            ],
            [t.flash.summarySafety, summarySafetyText, false],
            [t.flash.summaryPayload, summaryPayloadText, false],
          ].map(([label, val, mono]) => (
            <div key={String(label)} className="py-1.5 first:pt-0 last:pb-0 flex items-baseline justify-between gap-3">
              <dt className="text-fg-muted shrink-0">{label}</dt>
              <dd className={`${mono ? "font-mono text-[11px]" : "font-medium"} text-right break-words min-w-0`}>
                {val}
              </dd>
            </div>
          ))}
        </dl>
      </section>

      {/* Progress or Primary Action */}
      {building ? (
        <section className="rounded-xl bg-surface-2 border border-accent-border p-4 shadow-card space-y-3">
          <div className="flex items-center justify-between gap-2 text-xs font-semibold">
            <span>{currentPhaseText}</span>
            <span className="font-mono">
              {telemetryText ? `${telemetryText} · ` : ""}
              {progressPct}%
            </span>
          </div>
          <div
            role="progressbar"
            aria-valuenow={progressPct}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-label={currentPhaseText}
            className="w-full h-2 rounded-full bg-surface-well overflow-hidden"
          >
            <div
              className="h-full bg-accent-solid transition-all duration-200"
              style={{ width: `${progressPct}%` }}
            />
          </div>
          <Button variant="danger" size="sm" loading={cancelling} onClick={() => void cancelBuild()}>
            {cancelling ? t.flash.cancelling : t.flash.cancelBuild}
          </Button>
        </section>
      ) : (
        <div className="flex justify-end">
          <Button
            variant="primary"
            size="lg"
            disabled={!canStart}
            onClick={() => {
              if (isUsbTarget) setEraseOpen(true);
              else void startBuild();
            }}
          >
            {isRawIso
              ? t.flash.createRawCta
              : isLinuxToGo
                ? t.flash.createL2gCta
                : isUsbTarget
                  ? t.flash.createCta
                  : t.flash.createFileCta}
          </Button>
        </div>
      )}

      {buildResult && <FlashCompletionCard buildResult={buildResult} />}

      <EraseConfirmModal
        open={eraseOpen}
        disk={selectedDisk}
        outputMode={output.mode}
        lockedInternalDisk={lockedInternalDisk}
        requireWipePhrase={!isRawIso && !isLinuxToGo && safetyMode === "full_wipe_unattended"}
        onClose={() => setEraseOpen(false)}
        onConfirm={() => {
          setEraseOpen(false);
          void startBuild();
        }}
      />
    </div>
  );
}
