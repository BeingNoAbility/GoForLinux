import {
  AlertTriangle,
  Check,
  Gauge,
  HardDrive,
  Loader2,
  RefreshCw,
  Usb,
  XCircle,
} from "lucide-react";
import type { Dictionary } from "../../i18n/en";
import {
  MIN_LINUX_TO_GO_DISK_BYTES,
  formatDiskVolumesSummary,
} from "../../lib/validation";
import type {
  OutputConfig,
  PhysicalDisk,
  UsbLayout,
  UsbSpeedBenchmarkReport,
} from "../../types/gfl";
import { Button } from "../ui/Button";
import { Disclosure } from "../ui/Disclosure";
import {
  LinuxToGoPartitionTopologyBlueprint,
  UsbPartitionTopologyBlueprint,
  formatSize,
} from "./PartitionBlueprints";

export interface UsbTargetCardProps {
  isToGo: boolean;
  isBusy: boolean;
  usbDisks: PhysicalDisk[];
  usbBenchmarks: Record<string, UsbSpeedBenchmarkReport>;
  togoSpeedOverrideByDisk?: Record<string, boolean>;
  setToGoSpeedOverride?: (diskId: string, allow: boolean) => void;
  benchmarkingDiskId: string | null;
  benchmarkError: string | null;
  runUsbBenchmark: (diskId: string) => Promise<UsbSpeedBenchmarkReport | null>;
  output: OutputConfig;
  setOutput: (patch: Partial<OutputConfig>) => void;
  expectedIsoBytes: number;
  effectiveUsbLayout: UsbLayout;
  includeFixedUsb: boolean;
  setIncludeFixedUsb: (v: boolean) => void;
  refreshUsbDisks: () => Promise<void>;
  t: Dictionary;
}

export function UsbTargetCard({
  isToGo,
  isBusy,
  usbDisks,
  usbBenchmarks,
  togoSpeedOverrideByDisk = {},
  setToGoSpeedOverride,
  benchmarkingDiskId,
  benchmarkError,
  runUsbBenchmark,
  output,
  setOutput,
  expectedIsoBytes,
  effectiveUsbLayout,
  includeFixedUsb,
  setIncludeFixedUsb,
  refreshUsbDisks,
  t,
}: UsbTargetCardProps) {
  const hasQualifyingToGoDisk = usbDisks.some(
    (d) => d.size_bytes >= MIN_LINUX_TO_GO_DISK_BYTES,
  );
  const showExplicitExternalSsdCta =
    isToGo && !includeFixedUsb && !hasQualifyingToGoDisk;

  return (
    <section
      id="gfl-flash-target-section"
      tabIndex={-1}
      className="rounded-lg bg-surface-2 border border-border-subtle p-4 space-y-3"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-[13.5px] font-semibold text-fg-primary">
          <Usb className="w-4 h-4 text-emerald-400" />
          <h2>{t.step4.usbPickerTitle}</h2>
        </div>
        <Button
          variant="secondary"
          size="sm"
          disabled={isBusy}
          onClick={() => void refreshUsbDisks()}
          leftIcon={<RefreshCw className="w-3.5 h-3.5" />}
        >
          {t.step4.refreshUsb}
        </Button>
      </div>

      {usbDisks.length === 0 ? (
        <div className="rounded-md bg-amber-500/[0.08] border border-amber-500/30 p-3 space-y-2.5 text-xs text-amber-100">
          <p className="leading-relaxed">{t.step4.noUsbFound}</p>
          {showExplicitExternalSsdCta && (
            <Button
              variant="secondary"
              size="sm"
              disabled={isBusy}
              onClick={() => setIncludeFixedUsb(true)}
              leftIcon={<HardDrive className="w-3.5 h-3.5 text-amber-300" />}
            >
              {t.v05.flash.showExternalSsdBtn}
            </Button>
          )}
        </div>
      ) : (
        <div
          className="space-y-2.5"
          role="radiogroup"
          aria-label={t.step4.usbPickerTitle}
        >
          {usbDisks.map((d) => {
            const selected = output.target_disk_id === d.disk_id;
            const tooSmallForToGo =
              isToGo && d.size_bytes < MIN_LINUX_TO_GO_DISK_BYTES;
            const bench = usbBenchmarks[d.disk_id];
            const speedOverridden = Boolean(
              isToGo &&
                bench &&
                bench.passes_capacity_gate &&
                !bench.qualified_for_linux_to_go &&
                togoSpeedOverrideByDisk[d.disk_id],
            );
            const benchFailed =
              isToGo &&
              Boolean(bench) &&
              !bench.qualified_for_linux_to_go &&
              !speedOverridden;
            const benchPassed =
              isToGo && Boolean(bench) && bench.qualified_for_linux_to_go;
            const benchMethodLabel =
              bench?.method === "temp_file_direct_io"
                ? t.v05.flash.benchMethodDirectIo
                : bench?.method === "temp_file_buffered"
                  ? t.v05.flash.benchMethodBuffered
                  : bench?.method === "hardware_bus_probe"
                    ? t.v05.flash.benchMethodHardwareProbe
                    : bench?.method === "post_wipe_raw_device"
                      ? t.v05.flash.benchMethodRawDevice
                      : null;
            const isBenchmarkingThis = benchmarkingDiskId === d.disk_id;
            const volumesSummary = formatDiskVolumesSummary(d);

            return (
              <div
                key={d.disk_id}
                className={`rounded-lg border transition ${
                  tooSmallForToGo || benchFailed
                    ? "bg-rose-500/[0.07] border-rose-500/50"
                    : selected
                      ? "bg-emerald-500/[0.07] border-emerald-400/65"
                      : "bg-surface-well border-border-subtle"
                }`}
              >
                <button
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  disabled={tooSmallForToGo}
                  onClick={() => {
                    if (tooSmallForToGo) return;
                    // Never auto-write benchmark sectors on row selection!
                    setOutput({ target_disk_id: d.disk_id });
                  }}
                  className={`gfl-touch-target w-full text-left p-3 flex items-center justify-between gap-3 ${
                    tooSmallForToGo
                      ? "opacity-80 cursor-not-allowed"
                      : "cursor-pointer"
                  }`}
                >
                  <div className="flex items-start gap-2.5 min-w-0">
                    <span
                      aria-hidden="true"
                      className={`mt-0.5 w-4 h-4 rounded-full flex items-center justify-center border shrink-0 ${
                        tooSmallForToGo || benchFailed
                          ? "border-rose-400/80 text-rose-400"
                          : selected
                            ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                            : "border-border-control text-transparent"
                      }`}
                    >
                      <Check className="w-2.5 h-2.5 stroke-[3]" />
                    </span>
                    <div className="min-w-0 space-y-0.5">
                      <div className="text-[13.5px] font-semibold text-fg-primary flex flex-wrap items-center gap-1.5">
                        <HardDrive className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                        <span className="truncate">{d.model}</span>
                        {!d.removable && (
                          <span className="text-[10.5px] font-medium px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-200 border border-amber-500/35 shrink-0">
                            {t.step4.fixedUsbBadge}
                          </span>
                        )}
                        {tooSmallForToGo && (
                          <span className="text-[10.5px] font-mono font-semibold px-1.5 py-0.5 rounded bg-rose-500/25 text-rose-200 border border-rose-500/45 shrink-0">
                            {t.flashExtras.linuxToGo.capacityBlockedBadge}
                          </span>
                        )}
                        {benchPassed && (
                          <span className="text-[10.5px] font-mono font-semibold px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-300 border border-emerald-500/40 shrink-0">
                            {t.flashExtras.linuxToGo.benchPassBadge}
                          </span>
                        )}
                        {benchFailed && (
                          <span className="text-[10.5px] font-mono font-semibold px-1.5 py-0.5 rounded bg-rose-500/25 text-rose-200 border border-rose-500/45 shrink-0">
                            {t.flashExtras.linuxToGo.benchFailBadge}
                          </span>
                        )}
                        {speedOverridden && (
                          <span className="text-[10.5px] font-mono font-semibold px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-200 border border-amber-500/45 shrink-0">
                            {t.v05.flash.benchOverrideBadge}
                          </span>
                        )}
                      </div>

                      {volumesSummary && (
                        <div className="text-xs font-medium text-emerald-300">
                          {t.v05.flash.volumesPrefix} {volumesSummary}
                        </div>
                      )}

                      <div className="text-[11px] text-fg-muted font-mono truncate select-text">
                        {d.disk_id}
                        {d.serial ? ` · SN:${d.serial}` : ""}
                      </div>
                    </div>
                  </div>
                  <span className="text-xs font-mono tabular-nums font-semibold text-fg-primary shrink-0">
                    {formatSize(d.size_bytes)}
                  </span>
                </button>

                {tooSmallForToGo && (
                  <div className="px-3 pb-3 text-xs text-rose-200 flex flex-wrap items-center justify-between gap-2">
                    <span>{t.flashExtras.linuxToGo.capacityBlockedDesc}</span>
                    {selected && (
                      <Button
                        variant="secondary"
                        size="sm"
                        onClick={() => setOutput({ mode: "usb_uefi" })}
                      >
                        {t.flashExtras.linuxToGo.switchToInstallerBtn}
                      </Button>
                    )}
                  </div>
                )}

                {selected && !tooSmallForToGo && isToGo && (
                  <div className="px-3 pb-3 space-y-2.5">
                    <div className="rounded-md bg-surface-2 border border-border-subtle p-3 space-y-2">
                      {!bench && (
                        <p className="text-xs text-amber-200 leading-relaxed">
                          {t.v05.flash.benchStepPrompt}
                        </p>
                      )}

                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <Button
                          variant={bench ? "secondary" : "primary"}
                          size="sm"
                          disabled={isBusy}
                          loading={isBenchmarkingThis}
                          onClick={() => void runUsbBenchmark(d.disk_id)}
                          leftIcon={
                            !isBenchmarkingThis ? (
                              <Gauge className="w-3.5 h-3.5" />
                            ) : (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            )
                          }
                        >
                          {isBenchmarkingThis
                            ? t.flashExtras.linuxToGo.benchRunning
                            : bench
                              ? t.flashExtras.linuxToGo.benchRetestBtn
                              : t.flashExtras.linuxToGo.benchBtn}
                        </Button>

                        {bench && (
                          <div className="flex flex-wrap items-center gap-2 font-mono text-xs tabular-nums">
                            {bench.method === "hardware_bus_probe" ? (
                              <span
                                className={
                                  bench.qualified_for_linux_to_go
                                    ? "text-emerald-300 font-semibold"
                                    : "text-rose-300 font-semibold"
                                }
                              >
                                {bench.qualified_for_linux_to_go
                                  ? t.v05.flash.benchHardwarePass
                                  : t.v05.flash.benchHardwareFail}
                              </span>
                            ) : (
                              <span
                                className={
                                  bench.qualified_for_linux_to_go
                                    ? "text-emerald-300 font-semibold"
                                    : "text-rose-300 font-semibold"
                                }
                              >
                                {t.v05.flash.benchWriteSpeedLabel}:{" "}
                                {bench.random_4k_write_mbps.toFixed(2)} MB/s ·{" "}
                                {Math.round(bench.iops_4k)} IOPS
                              </span>
                            )}
                            {benchMethodLabel && (
                              <span className="text-[10.5px] px-1.5 py-0.5 rounded bg-surface-well border border-border-subtle text-fg-muted">
                                {benchMethodLabel}
                              </span>
                            )}
                          </div>
                        )}
                      </div>

                      {benchmarkError && (
                        <div className="text-xs text-rose-300 font-mono">
                          {benchmarkError}
                        </div>
                      )}

                      {bench && !bench.qualified_for_linux_to_go && (
                        <div className="rounded bg-rose-500/[0.11] border border-rose-500/45 p-2.5 space-y-2.5 text-xs text-rose-100">
                          <div className="flex items-start gap-2">
                            <XCircle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
                            <div className="space-y-1 min-w-0">
                              <p className="leading-relaxed">
                                {t.flashExtras.linuxToGo.benchFailExplain}
                              </p>
                              {bench.rejection_reason && (
                                <p className="text-[11px] font-mono text-rose-200/90 break-words select-text">
                                  {bench.rejection_reason}
                                </p>
                              )}
                            </div>
                          </div>
                          <div className="pl-6 flex flex-wrap items-center gap-2">
                            <Button
                              variant="secondary"
                              size="sm"
                              onClick={() => setOutput({ mode: "usb_uefi" })}
                            >
                              {t.flashExtras.linuxToGo.switchToInstallerBtn}
                            </Button>
                          </div>

                          {bench.passes_capacity_gate && setToGoSpeedOverride && (
                            <Disclosure
                              title={t.v05.flash.benchOverrideToggleTitle}
                              className="bg-surface-well/90 border-amber-500/35"
                            >
                              <div className="space-y-2 text-xs text-amber-100">
                                <div className="flex items-start gap-2">
                                  <AlertTriangle className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
                                  <p className="leading-relaxed text-fg-secondary">
                                    {t.v05.flash.benchOverrideWarning}
                                  </p>
                                </div>
                                <button
                                  type="button"
                                  role="checkbox"
                                  aria-checked={speedOverridden}
                                  disabled={isBusy}
                                  onClick={() =>
                                    setToGoSpeedOverride(
                                      d.disk_id,
                                      !speedOverridden,
                                    )
                                  }
                                  className="gfl-touch-target inline-flex items-center gap-2 text-xs font-medium text-amber-200 hover:text-amber-100 cursor-pointer select-none"
                                >
                                  <span
                                    className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                                      speedOverridden
                                        ? "bg-amber-400 border-amber-400 text-zinc-950"
                                        : "bg-surface-2 border-border-control text-transparent"
                                    }`}
                                  >
                                    <Check className="w-3 h-3 stroke-[3]" />
                                  </span>
                                  <span>{t.v05.flash.benchOverrideCheckbox}</span>
                                </button>
                              </div>
                            </Disclosure>
                          )}
                        </div>
                      )}
                    </div>

                    <LinuxToGoPartitionTopologyBlueprint
                      diskBytes={d.size_bytes}
                      bundleOffline={Boolean(
                        output.bundle_offline_packages ?? true,
                      )}
                      t={t}
                    />
                  </div>
                )}

                {selected && !isToGo && (
                  <div className="px-3 pb-3">
                    <UsbPartitionTopologyBlueprint
                      diskBytes={d.size_bytes}
                      isoBytes={expectedIsoBytes}
                      layout={effectiveUsbLayout}
                      bundleOffline={Boolean(
                        output.bundle_offline_packages ?? true,
                      )}
                      t={t}
                    />
                  </div>
                )}
              </div>
            );
          })}

          {showExplicitExternalSsdCta && (
            <div className="rounded-md bg-surface-well border border-amber-500/35 p-3 flex flex-wrap items-center justify-between gap-2 text-xs">
              <span className="text-amber-200">
                {t.flashExtras.linuxToGo.capacityBlockedDesc}
              </span>
              <Button
                variant="secondary"
                size="sm"
                disabled={isBusy}
                onClick={() => setIncludeFixedUsb(true)}
                leftIcon={<HardDrive className="w-3.5 h-3.5 text-amber-300" />}
              >
                {t.v05.flash.showExternalSsdBtn}
              </Button>
            </div>
          )}
        </div>
      )}

      <button
        type="button"
        role="checkbox"
        aria-checked={includeFixedUsb}
        disabled={isBusy}
        onClick={() => setIncludeFixedUsb(!includeFixedUsb)}
        className="gfl-touch-target inline-flex items-center gap-2 text-xs text-fg-muted hover:text-fg-secondary cursor-pointer select-none"
      >
        <span
          className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
            includeFixedUsb
              ? "bg-amber-400 border-amber-400 text-zinc-950"
              : "bg-surface-well border-border-control text-transparent"
          }`}
        >
          <Check className="w-3 h-3 stroke-[3]" />
        </span>
        <span>{t.step4.includeFixedUsb}</span>
      </button>
    </section>
  );
}
