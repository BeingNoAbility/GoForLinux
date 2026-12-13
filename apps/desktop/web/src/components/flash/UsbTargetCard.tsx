import {
  Check,
  CheckCircle2,
  Gauge,
  HardDrive,
  Loader2,
  RefreshCw,
  RotateCcw,
  Usb,
  XCircle,
} from "lucide-react";
import type { Dictionary } from "../../i18n/en";
import { MIN_LINUX_TO_GO_DISK_BYTES } from "../../lib/validation";
import type {
  OutputConfig,
  PhysicalDisk,
  RestoredUsb,
  UsbLayout,
  UsbSpeedBenchmarkReport,
} from "../../types/gfl";
import {
  LinuxToGoPartitionTopologyBlueprint,
  UsbPartitionTopologyBlueprint,
  formatSize,
} from "./PartitionBlueprints";

export interface UsbTargetCardProps {
  isToGo: boolean;
  isBusy: boolean;
  restoringUsb: boolean;
  usbDisks: PhysicalDisk[];
  selectedUsbDisk: PhysicalDisk | undefined;
  usbBenchmarks: Record<string, UsbSpeedBenchmarkReport>;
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
  restoreUsbError: string | null;
  restoreUsbResult: RestoredUsb | null;
  onOpenRestoreModal: () => void;
  t: Dictionary;
}

export function UsbTargetCard({
  isToGo,
  isBusy,
  restoringUsb,
  usbDisks,
  selectedUsbDisk,
  usbBenchmarks,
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
  restoreUsbError,
  restoreUsbResult,
  onOpenRestoreModal,
  t,
}: UsbTargetCardProps) {
  return (
    <section
      id="gfl-flash-target-section"
      tabIndex={-1}
      className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 space-y-3"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
          <Usb className="w-4 h-4 text-emerald-400" />
          <h2>{t.step4.usbPickerTitle}</h2>
        </div>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={onOpenRestoreModal}
            disabled={!selectedUsbDisk}
            className="h-7 px-2.5 rounded-md bg-surface-3 hover:bg-surface-hover disabled:opacity-40 border border-white/[0.1] inline-flex items-center gap-1 text-xs text-zinc-200 cursor-pointer"
          >
            <RotateCcw
              className={`w-3 h-3 text-emerald-400 ${
                restoringUsb ? "animate-spin" : ""
              }`}
            />
            <span>
              {restoringUsb ? t.usbRestore.restoring : t.usbRestore.button}
            </span>
          </button>
          <button
            type="button"
            onClick={() => void refreshUsbDisks()}
            className="h-7 px-2.5 rounded-md bg-surface-3 hover:bg-surface-hover border border-white/[0.1] inline-flex items-center gap-1 text-xs text-zinc-200 cursor-pointer"
          >
            <RefreshCw className="w-3 h-3" />
            <span>{t.step4.refreshUsb}</span>
          </button>
        </div>
      </div>

      {usbDisks.length === 0 ? (
        <p className="text-xs text-amber-200 bg-amber-500/[0.08] border border-amber-500/25 rounded-md p-2.5">
          {t.step4.noUsbFound}
        </p>
      ) : (
        <div className="space-y-2">
          {usbDisks.map((d) => {
            const selected = output.target_disk_id === d.disk_id;
            const tooSmallForToGo =
              isToGo && d.size_bytes < MIN_LINUX_TO_GO_DISK_BYTES;
            const bench = usbBenchmarks[d.disk_id];
            const benchFailed =
              isToGo && Boolean(bench) && !bench.qualified_for_linux_to_go;
            const benchPassed =
              isToGo && Boolean(bench) && bench.qualified_for_linux_to_go;
            const isBenchmarkingThis = benchmarkingDiskId === d.disk_id;

            return (
              <div
                key={d.disk_id}
                className={`rounded-md border transition ${
                  tooSmallForToGo || benchFailed
                    ? "bg-rose-500/[0.06] border-rose-500/45"
                    : selected
                      ? "bg-emerald-500/[0.06] border-emerald-500/50"
                      : "bg-surface-3 border-white/[0.07]"
                }`}
              >
                <button
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  disabled={tooSmallForToGo}
                  onClick={() => {
                    if (tooSmallForToGo) return;
                    setOutput({ target_disk_id: d.disk_id });
                  }}
                  className={`w-full text-left p-2.5 flex items-center justify-between gap-3 ${
                    tooSmallForToGo
                      ? "opacity-80 cursor-not-allowed"
                      : "cursor-pointer"
                  }`}
                >
                  <div className="flex items-center gap-2.5 min-w-0">
                    <span
                      className={`w-3.5 h-3.5 rounded-full flex items-center justify-center border shrink-0 ${
                        tooSmallForToGo || benchFailed
                          ? "border-rose-400/70 text-rose-400"
                          : selected
                            ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                            : "border-zinc-600 text-transparent"
                      }`}
                    >
                      <Check className="w-2.5 h-2.5 stroke-[3]" />
                    </span>
                    <div className="min-w-0">
                      <div className="text-[13px] font-medium text-zinc-100 flex flex-wrap items-center gap-1.5">
                        <HardDrive className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                        <span className="truncate">{d.model}</span>
                        {!d.removable && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300 shrink-0">
                            {t.step4.fixedUsbBadge}
                          </span>
                        )}
                        {tooSmallForToGo && (
                          <span className="text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-rose-500/25 text-rose-200 border border-rose-500/40 shrink-0">
                            {t.flashExtras.linuxToGo.capacityBlockedBadge}
                          </span>
                        )}
                        {benchPassed && (
                          <span className="text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-300 border border-emerald-500/35 shrink-0">
                            {t.flashExtras.linuxToGo.benchPassBadge}
                          </span>
                        )}
                        {benchFailed && (
                          <span className="text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-rose-500/25 text-rose-200 border border-rose-500/40 shrink-0">
                            {t.flashExtras.linuxToGo.benchFailBadge}
                          </span>
                        )}
                      </div>
                      <div className="text-[11px] text-zinc-400 font-mono truncate">
                        {d.disk_id}
                        {d.serial ? ` · SN:${d.serial}` : ""}
                      </div>
                    </div>
                  </div>
                  <span className="text-xs font-mono tabular-nums font-semibold text-zinc-200 shrink-0">
                    {formatSize(d.size_bytes)}
                  </span>
                </button>

                {tooSmallForToGo && (
                  <div className="px-2.5 pb-2.5 text-[11.5px] text-rose-200 flex flex-wrap items-center justify-between gap-2">
                    <span>{t.flashExtras.linuxToGo.capacityBlockedDesc}</span>
                    {selected && (
                      <button
                        type="button"
                        onClick={() => setOutput({ mode: "usb_uefi" })}
                        className="h-6 px-2 rounded bg-surface-2 hover:bg-surface-hover border border-white/[0.12] text-[11px] text-zinc-200 cursor-pointer shrink-0"
                      >
                        {t.flashExtras.linuxToGo.switchToInstallerBtn}
                      </button>
                    )}
                  </div>
                )}

                {selected && !tooSmallForToGo && isToGo && (
                  <div className="px-2.5 pb-2.5 space-y-2.5">
                    <div className="rounded-md bg-surface-2 border border-white/[0.08] p-2.5 space-y-2">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <button
                          type="button"
                          disabled={isBusy}
                          onClick={() => void runUsbBenchmark(d.disk_id)}
                          className="h-7 px-2.5 rounded-md bg-emerald-500/15 hover:bg-emerald-500/25 disabled:opacity-45 border border-emerald-500/40 text-xs font-semibold text-emerald-300 inline-flex items-center gap-1.5 transition cursor-pointer"
                        >
                          {isBenchmarkingThis ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          ) : (
                            <Gauge className="w-3.5 h-3.5" />
                          )}
                          <span>
                            {isBenchmarkingThis
                              ? t.flashExtras.linuxToGo.benchRunning
                              : bench
                                ? t.flashExtras.linuxToGo.benchRetestBtn
                                : t.flashExtras.linuxToGo.benchBtn}
                          </span>
                        </button>

                        {bench && (
                          <div className="flex items-center gap-2 font-mono text-xs tabular-nums">
                            <span
                              className={
                                bench.qualified_for_linux_to_go
                                  ? "text-emerald-300 font-semibold"
                                  : "text-rose-300 font-semibold"
                              }
                            >
                              4K Write: {bench.random_4k_write_mbps.toFixed(2)}{" "}
                              MB/s · {Math.round(bench.iops_4k)} IOPS
                            </span>
                          </div>
                        )}
                      </div>

                      {benchmarkError && (
                        <div className="text-xs text-rose-300 font-mono">
                          {benchmarkError}
                        </div>
                      )}

                      {bench && !bench.qualified_for_linux_to_go && (
                        <div className="rounded bg-rose-500/[0.11] border border-rose-500/45 p-2.5 space-y-2 text-xs text-rose-100">
                          <div className="flex items-start gap-2">
                            <XCircle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
                            <p className="leading-relaxed">
                              {t.flashExtras.linuxToGo.benchFailExplain}
                            </p>
                          </div>
                          <div className="pl-6">
                            <button
                              type="button"
                              onClick={() => setOutput({ mode: "usb_uefi" })}
                              className="h-7 px-2.5 rounded bg-surface-3 hover:bg-surface-hover border border-white/[0.14] text-xs font-medium text-zinc-100 cursor-pointer"
                            >
                              {t.flashExtras.linuxToGo.switchToInstallerBtn}
                            </button>
                          </div>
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
                  <div className="px-2.5 pb-2.5">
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
        </div>
      )}

      {restoreUsbError && (
        <div className="rounded-md bg-rose-500/[0.08] border border-rose-500/35 p-2.5 text-xs text-rose-200">
          {restoreUsbError}
        </div>
      )}

      {restoreUsbResult && (
        <div className="rounded-md bg-emerald-500/[0.08] border border-emerald-500/35 p-2.5 space-y-1 text-xs">
          <div className="flex items-center gap-1.5 font-semibold text-emerald-300">
            <CheckCircle2 className="w-3.5 h-3.5" />
            <span>{t.usbRestore.successTitle}</span>
          </div>
          <div className="font-mono text-zinc-200 tabular-nums">
            {restoreUsbResult.mount_root} ({restoreUsbResult.volume_label} ·{" "}
            {restoreUsbResult.filesystem.toUpperCase()} ·{" "}
            {formatSize(restoreUsbResult.size_bytes)})
          </div>
        </div>
      )}

      <button
        type="button"
        role="checkbox"
        aria-checked={includeFixedUsb}
        onClick={() => setIncludeFixedUsb(!includeFixedUsb)}
        className="inline-flex items-center gap-2 text-xs text-zinc-400 cursor-pointer"
      >
        <span
          className={`w-3.5 h-3.5 rounded flex items-center justify-center border ${
            includeFixedUsb
              ? "bg-emerald-500 border-emerald-500 text-zinc-950"
              : "bg-surface-3 border-zinc-600 text-transparent"
          }`}
        >
          <Check className="w-2.5 h-2.5 stroke-[3]" />
        </span>
        <span>{t.step4.includeFixedUsb}</span>
      </button>
    </section>
  );
}
