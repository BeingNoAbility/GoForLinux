import { useEffect, useId, useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Disc,
  FolderOpen,
  HardDrive,
  Lock,
  RefreshCw,
  Rocket,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  TerminalSquare,
  Usb,
  XCircle,
} from "lucide-react";
import type { Dictionary } from "../i18n/en";
import { gflApi } from "../lib/ipc";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import type {
  AdvisoryCode,
  OutputMode,
  PipelineEvent,
  UsbLayout,
} from "../types/gfl";

const FOUR_GIB = 4 * 1024 * 1024 * 1024;

function formatSize(bytes: number): string {
  const gib = bytes / (1024 * 1024 * 1024);
  if (gib >= 1) return `${gib.toFixed(2)} GiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

const FLASH_DUALBOOT_ADVISORIES = new Set<AdvisoryCode>([
  "intel_rst_vmd_active",
  "legacy_bios_detected",
  "bit_locker_enabled",
  "fast_startup_enabled",
]);

function summarizeEvent(
  ev: PipelineEvent,
  t: Dictionary,
): { label: string; pct: number | null; stageIdx: number } {
  const p = t.step4.phases;
  switch (ev.phase) {
    case "generating_payload":
      return {
        label: `${p.generatingPayload} (${ev.adapter_id})`,
        pct: 8,
        stageIdx: 0,
      };
    case "resolving_checksum":
      return {
        label: `${p.resolvingChecksum} (${ev.distro_id})`,
        pct: 12,
        stageIdx: 1,
      };
    case "downloading_iso": {
      const pct =
        ev.total_bytes > 0
          ? Math.round((ev.downloaded_bytes / ev.total_bytes) * 50) + 12
          : 28;
      return {
        label: `${p.downloadingIso} ${ev.mirror_url} (${formatSize(ev.downloaded_bytes)} / ${formatSize(ev.total_bytes)})`,
        pct: Math.min(62, pct),
        stageIdx: 1,
      };
    }
    case "mirror_switched":
      return {
        label: `${p.mirrorSwitched}: ${ev.failed_url} (${ev.reason})`,
        pct: null,
        stageIdx: 1,
      };
    case "verifying_checksum":
      return {
        label: `${p.verifyingChecksum} (${ev.path})`,
        pct: 65,
        stageIdx: 2,
      };
    case "checksum_verified":
      return {
        label: `${p.checksumVerified} (SHA256: ${ev.sha256.slice(0, 16)}…)`,
        pct: 70,
        stageIdx: 2,
      };
    case "formatting_usb":
      return {
        label: `${p.formattingUsb} ${ev.disk_id}`,
        pct: 76,
        stageIdx: 3,
      };
    case "writing_files": {
      const pct =
        ev.bytes_total > 0
          ? Math.round((ev.bytes_done / ev.bytes_total) * 23) + 76
          : 88;
      return {
        label: `${p.writingFiles} ${ev.current_file || "grub.cfg"} (${formatSize(ev.bytes_done)} / ${formatSize(ev.bytes_total)})`,
        pct: Math.min(99, pct),
        stageIdx: 4,
      };
    }
    case "completed":
      return { label: ev.result.summary, pct: 100, stageIdx: 5 };
  }
}

/**
 * Signature Moment #1A: Adaptive UEFI Partition Topology Blueprint.
 * Visualizes GoForLinux's Secure-Boot-preserving dual-partition (ESP FAT32 + ISO9660) or single FAT32 layout
 * proportionally on the selected USB drive.
 */
function UsbPartitionTopologyBlueprint({
  diskBytes,
  isoBytes,
  layout,
  t,
}: {
  diskBytes: number;
  isoBytes: number;
  layout: UsbLayout;
  t: Dictionary;
}) {
  const isoPct = Math.min(
    72,
    Math.max(22, Math.round((isoBytes / Math.max(diskBytes, isoBytes)) * 100)),
  );

  return (
    <div className="rounded-md bg-surface-3 border border-white/[0.07] p-2.5 space-y-2">
      <div className="flex items-center justify-between gap-2 text-[11px]">
        <span className="text-zinc-300 font-medium">
          {t.flashExtras.topologyTitle}
        </span>
        <span className="font-mono text-emerald-300">
          {layout === "dual_esp_iso9660"
            ? "GPT · Dual ESP + ISO9660"
            : "GPT · Single FAT32"}
        </span>
      </div>

      <div className="h-6 w-full rounded overflow-hidden flex gap-0.5 bg-surface-1 p-0.5 border border-white/[0.07] text-[10px] font-mono">
        {layout === "dual_esp_iso9660" ? (
          <>
            <div
              title={t.flashExtras.topologyEsp}
              className="w-[18%] shrink-0 rounded-[2px] gfl-esp-stripes border border-emerald-500/45 flex items-center justify-center text-emerald-200 truncate px-1"
            >
              ESP FAT32
            </div>
            <div
              style={{ width: `${Math.min(56, isoPct)}%` }}
              title={`${t.flashExtras.topologyIso} (${formatSize(isoBytes)})`}
              className="shrink-0 rounded-[2px] bg-zinc-800 border border-white/[0.15] flex items-center justify-center text-zinc-200 truncate px-1.5 tabular-nums"
            >
              ISO9660 · {formatSize(isoBytes)}
            </div>
          </>
        ) : (
          <div
            style={{ width: `${Math.min(72, isoPct + 12)}%` }}
            title={t.flashExtras.topologySingle}
            className="shrink-0 rounded-[2px] gfl-esp-stripes border border-emerald-500/45 flex items-center justify-center text-emerald-200 truncate px-1.5 tabular-nums"
          >
            UEFI FAT32 · {formatSize(isoBytes)}
          </div>
        )}
        <div
          title={t.flashExtras.topologyFree}
          className="flex-1 rounded-[2px] border border-dashed border-white/[0.1] flex items-center justify-center text-zinc-500 truncate px-1.5"
        >
          {t.flashExtras.topologyFree}
        </div>
      </div>
    </div>
  );
}

export function PanelFlash() {
  const { t, catalog, hostPreflight } = useEnvironment();
  const {
    distroId,
    safetyMode,
    setSafetyMode,
    includeLiveEntry,
    setIncludeLiveEntry,
    output,
    setOutput,
    outputPath,
    setOutputPath,
    readiness,
    jumpToField,
  } = useIntentConfig();
  const {
    includeFixedUsb,
    setIncludeFixedUsb,
    usbDisks,
    refreshUsbDisks,
    isoInspection,
    inspectingIso,
    isoInspectError,
    inspectLocalIso,
    invalidateIsoInspection,
    skipLocalChecksum,
    setSkipLocalChecksum,
  } = useDiagnostics();
  const {
    building,
    restoringUsb,
    isBusy,
    pipelineEvents,
    buildError,
    buildResult,
    restoreUsbError,
    restoreUsbResult,
    clearRestoreUsbStatus,
    restoreSelectedUsb,
    startBuild,
  } = useBuildPipeline();

  const wipeTitleId = useId();
  const restoreTitleId = useId();

  const [wipeModalOpen, setWipeModalOpen] = useState(false);
  const [wipeConfirmText, setWipeConfirmText] = useState("");
  const [restoreModalOpen, setRestoreModalOpen] = useState(false);
  const [restoreLabel, setRestoreLabel] = useState("USB_DRIVE");
  const [showEventLog, setShowEventLog] = useState(false);

  const needsIso =
    output.mode === "usb_uefi" || output.mode === "virtual_usb_image";
  const needsOutputPath = output.mode !== "usb_uefi";
  const selectedUsbDisk = usbDisks.find(
    (d) => d.disk_id === output.target_disk_id,
  );
  const currentDistro =
    catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0];

  const dualBootAdvisories =
    hostPreflight?.advisories.filter((a) =>
      FLASH_DUALBOOT_ADVISORIES.has(a.code),
    ) ?? [];

  useEffect(() => {
    if (!wipeModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setWipeModalOpen(false);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [wipeModalOpen]);

  useEffect(() => {
    if (!restoreModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !restoringUsb) setRestoreModalOpen(false);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [restoreModalOpen, restoringUsb]);

  const handleOpenWipeModal = () => {
    if (isBusy || safetyMode === "full_wipe_unattended") return;
    setWipeConfirmText("");
    setWipeModalOpen(true);
  };

  const handleConfirmWipe = () => {
    if (wipeConfirmText.trim() === "WIPE") {
      setSafetyMode("full_wipe_unattended");
      setWipeModalOpen(false);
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

  const handleInspectIso = async () => {
    if (isBusy) return;
    const localPath = output.iso_source.local_path?.trim();
    if (!localPath) return;
    await inspectLocalIso(localPath, true);
  };

  const handleBrowseDestination = async () => {
    if (isBusy) return;
    if (output.mode === "ventoy_bundle") {
      const dir = await gflApi.pickDirectory();
      if (dir) setOutputPath(dir);
    } else if (output.mode === "vm_seed") {
      const p = await gflApi.pickSavePath(`${distroId}-seed.iso`, "iso");
      if (p) setOutputPath(p);
    } else {
      const p = await gflApi.pickSavePath(`${distroId}-usb.img`, "img");
      if (p) setOutputPath(p);
    }
  };

  const lastEvent = pipelineEvents[pipelineEvents.length - 1];
  const progressInfo = lastEvent ? summarizeEvent(lastEvent, t) : null;
  const activeStageIdx = buildResult
    ? 5
    : building
      ? (progressInfo?.stageIdx ?? 0)
      : -1;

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

  const verifiedSha =
    buildResult?.sha256_verified ??
    pipelineEvents
      .slice()
      .reverse()
      .find((e) => e.phase === "checksum_verified")?.sha256 ??
    isoInspection?.sha256 ??
    currentDistro?.iso.sha256 ??
    null;

  const isArmed = safetyMode === "full_wipe_unattended";

  const stages = [
    t.flashExtras.stages.payload,
    t.flashExtras.stages.download,
    t.flashExtras.stages.verify,
    t.flashExtras.stages.partition,
    t.flashExtras.stages.write,
  ];

  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-[16px] font-semibold text-zinc-100 tracking-tight">
          {t.step4.title}
        </h1>
        <p className="text-xs text-zinc-400 mt-1 leading-relaxed">
          {t.step4.subtitle}
        </p>
      </div>

      {/* Pre-Build Readiness Checklist with 1-Click Focus Jump */}
      <section className="rounded-lg bg-surface-2 border border-white/[0.08] px-3.5 py-2.5 space-y-2">
        <div className="flex items-center justify-between gap-2 text-xs">
          <span className="font-semibold text-zinc-200">
            {t.flashExtras.readinessTitle}
          </span>
          {readiness.canBuild && (
            <span className="inline-flex items-center gap-1.5 text-emerald-300 font-medium">
              <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
              <span>{t.flashExtras.readinessPass}</span>
            </span>
          )}
        </div>

        {!readiness.canBuild && (
          <div className="flex flex-wrap gap-2">
            {readiness.issues.map((iss) => (
              <button
                key={iss.field}
                type="button"
                disabled={isBusy}
                onClick={() => jumpToField(iss.section, iss.domId)}
                className={`px-2.5 py-1.5 rounded-md border text-xs inline-flex items-center gap-2 transition cursor-pointer ${
                  iss.kind === "invalid"
                    ? "bg-rose-500/[0.08] hover:bg-rose-500/15 border-rose-500/35 text-rose-200"
                    : "bg-amber-500/[0.08] hover:bg-amber-500/15 border-amber-500/30 text-amber-200"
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
      </section>

      {/* Signature Moment #3: Industrial Disk Safety Arming Switch */}
      <section
        className={`rounded-lg p-3.5 border transition space-y-2.5 ${
          isArmed
            ? "gfl-armed-stripes border-rose-500/55"
            : "bg-surface-2 border-emerald-500/30"
        }`}
      >
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div className="flex items-start gap-2.5 min-w-0">
            {isArmed ? (
              <ShieldAlert className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
            ) : (
              <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
            )}
            <div className="space-y-1 min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <span
                  className={`text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded ${
                    isArmed
                      ? "bg-rose-500 text-white"
                      : "bg-emerald-500/15 text-emerald-300 border border-emerald-500/30"
                  }`}
                >
                  {isArmed
                    ? t.flashExtras.armingArmedBadge
                    : t.flashExtras.armingSafeBadge}
                </span>
                <span className="text-[13px] font-semibold text-zinc-100">
                  {isArmed ? t.step4.wipeModeTitle : t.step4.safeModeTitle}
                </span>
              </div>
              <p className="text-xs text-zinc-300 leading-relaxed">
                {isArmed
                  ? t.flashExtras.armingArmedSummary
                  : t.flashExtras.armingSafeSummary}
              </p>
            </div>
          </div>

          {isArmed ? (
            <button
              type="button"
              disabled={isBusy}
              onClick={() => setSafetyMode("interactive_storage")}
              className="h-8 px-3 rounded-md bg-emerald-500 hover:bg-emerald-400 disabled:opacity-40 text-zinc-950 text-xs font-semibold inline-flex items-center gap-1.5 shrink-0 cursor-pointer"
            >
              <Lock className="w-3.5 h-3.5" />
              <span>{t.flashExtras.armingDisarmBtn}</span>
            </button>
          ) : (
            <button
              type="button"
              disabled={isBusy}
              onClick={handleOpenWipeModal}
              className="h-8 px-2.5 rounded-md bg-surface-3 hover:bg-[#1b1f27] disabled:opacity-40 border border-white/[0.08] text-xs text-zinc-400 hover:text-rose-300 shrink-0 transition cursor-pointer"
            >
              {t.flashExtras.armingUnlockBtn}
            </button>
          )}
        </div>

        <div className="pt-2 border-t border-white/[0.07] flex flex-wrap items-center justify-between gap-2">
          <button
            type="button"
            role="checkbox"
            aria-checked={includeLiveEntry}
            disabled={isBusy}
            onClick={() => setIncludeLiveEntry(!includeLiveEntry)}
            className="inline-flex items-center gap-2 text-xs text-zinc-300 disabled:opacity-40 cursor-pointer"
          >
            <span
              className={`w-4 h-4 rounded flex items-center justify-center border ${
                includeLiveEntry
                  ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                  : "bg-surface-3 border-zinc-600 text-transparent"
              }`}
            >
              <Check className="w-3 h-3 stroke-[2.75]" />
            </span>
            <span>{t.step4.includeLive}</span>
          </button>

          {dualBootAdvisories.length > 0 && (
            <span className="text-xs text-amber-300 inline-flex items-center gap-1">
              <AlertTriangle className="w-3.5 h-3.5" />
              <span>
                {dualBootAdvisories
                  .map(
                    (a) =>
                      t.preflight.advisoryCopy[a.code]?.title ?? a.title,
                  )
                  .join(" · ")}
              </span>
            </span>
          )}
        </div>
      </section>

      {/* Output Mode + ISO Source & USB Target */}
      <fieldset
        disabled={isBusy}
        className="grid grid-cols-1 lg:grid-cols-12 gap-3.5 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
      >
        {/* Left 5 cols: Output Destination Mode */}
        <section className="lg:col-span-5 rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 space-y-2.5">
          <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
            <Disc className="w-4 h-4 text-emerald-400" />
            <h2>{t.step4.outputTitle}</h2>
          </div>

          <div role="radiogroup" aria-label={t.step4.outputTitle} className="space-y-2">
            {(
              [
                "usb_uefi",
                "virtual_usb_image",
                "vm_seed",
                "ventoy_bundle",
              ] as OutputMode[]
            ).map((m) => {
              const selected = output.mode === m;
              return (
                <button
                  key={m}
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  onClick={() => setOutput({ mode: m })}
                  className={`w-full text-left rounded-md p-2.5 border flex items-start gap-2.5 text-xs transition cursor-pointer ${
                    selected
                      ? "bg-emerald-500/[0.07] border-emerald-500/50 text-zinc-100"
                      : "bg-surface-3 hover:bg-[#161920] border-white/[0.07] text-zinc-300"
                  }`}
                >
                  <span
                    className={`mt-0.5 w-3.5 h-3.5 rounded-full flex items-center justify-center border shrink-0 ${
                      selected
                        ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                        : "border-zinc-600 text-transparent"
                    }`}
                  >
                    <Check className="w-2.5 h-2.5 stroke-[3]" />
                  </span>
                  <span className="leading-snug">{t.step4.modes[m]}</span>
                </button>
              );
            })}
          </div>
        </section>

        {/* Right 7 cols: ISO Source + USB Drive / File Path */}
        <div className="lg:col-span-7 space-y-3.5">
          {needsIso && (
            <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 space-y-2.5">
              <h2 className="text-[13.5px] font-semibold text-zinc-100">
                {t.step4.isoSourceTitle}
              </h2>

              <div className="space-y-2 text-xs">
                <button
                  type="button"
                  role="radio"
                  aria-checked={output.iso_source.kind === "download"}
                  onClick={() => {
                    invalidateIsoInspection();
                    setOutput({
                      iso_source: { kind: "download", local_path: null },
                    });
                  }}
                  className="w-full text-left flex items-center gap-2 text-zinc-200 cursor-pointer"
                >
                  <span
                    className={`w-3.5 h-3.5 rounded-full flex items-center justify-center border shrink-0 ${
                      output.iso_source.kind === "download"
                        ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                        : "border-zinc-600 text-transparent"
                    }`}
                  >
                    <Check className="w-2.5 h-2.5 stroke-[3]" />
                  </span>
                  <span>{t.step4.isoDownload}</span>
                </button>

                <button
                  type="button"
                  role="radio"
                  aria-checked={output.iso_source.kind === "local"}
                  onClick={() =>
                    setOutput({
                      iso_source: {
                        kind: "local",
                        local_path: output.iso_source.local_path,
                      },
                    })
                  }
                  className="w-full text-left flex items-center gap-2 text-zinc-200 cursor-pointer"
                >
                  <span
                    className={`w-3.5 h-3.5 rounded-full flex items-center justify-center border shrink-0 ${
                      output.iso_source.kind === "local"
                        ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                        : "border-zinc-600 text-transparent"
                    }`}
                  >
                    <Check className="w-2.5 h-2.5 stroke-[3]" />
                  </span>
                  <span>{t.step4.isoLocal}</span>
                </button>
              </div>

              {output.iso_source.kind === "local" && (
                <div className="space-y-2 pt-1">
                  <div className="flex gap-2">
                    <input
                      id="gfl-input-local-iso"
                      type="text"
                      aria-label={t.step4.isoLocal}
                      value={output.iso_source.local_path ?? ""}
                      onChange={(e) => {
                        invalidateIsoInspection();
                        setOutput({
                          iso_source: {
                            kind: "local",
                            local_path: e.target.value,
                          },
                        });
                      }}
                      placeholder="C:\Downloads\ubuntu-26.04.1-desktop-amd64.iso"
                      className="flex-1 h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
                    />
                    <button
                      type="button"
                      onClick={() => void handleBrowseIso()}
                      className="h-8 px-2.5 rounded-md bg-surface-3 hover:bg-[#1a1e25] border border-white/[0.1] text-xs text-zinc-200 cursor-pointer"
                    >
                      {t.step4.browseIso}
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleInspectIso()}
                      disabled={
                        !output.iso_source.local_path?.trim() || inspectingIso
                      }
                      className="h-8 px-2.5 rounded-md bg-emerald-500/15 hover:bg-emerald-500/25 disabled:opacity-40 border border-emerald-500/40 text-xs font-medium text-emerald-300 cursor-pointer"
                    >
                      {inspectingIso
                        ? t.step4.inspectingIso
                        : t.step4.inspectIso}
                    </button>
                  </div>

                  {isoInspectError && (
                    <div className="rounded-md bg-rose-500/[0.08] border border-rose-500/35 p-2 text-xs text-rose-200">
                      {isoInspectError}
                    </div>
                  )}

                  {isoInspection && (
                    <div className="rounded-md bg-surface-3 border border-white/[0.07] p-2.5 text-xs space-y-1">
                      <div className="flex items-center justify-between text-zinc-200 font-mono tabular-nums">
                        <span className="font-semibold">
                          {isoInspection.volume_label}
                        </span>
                        <span>{formatSize(isoInspection.total_file_bytes)}</span>
                      </div>
                      <div className="text-zinc-400">
                        UEFI x86_64:{" "}
                        <strong
                          className={
                            isoInspection.layout_valid
                              ? "text-emerald-400"
                              : "text-rose-400"
                          }
                        >
                          {isoInspection.layout_valid
                            ? effectiveUsbLayout === "dual_esp_iso9660"
                              ? t.step4.layoutDualEsp
                              : t.step4.layoutSingleFat32
                            : isoInspection.layout_error}
                        </strong>
                      </div>
                      {isoInspection.checksum_matched !== null && (
                        <div className="flex items-center gap-1.5 pt-0.5">
                          {isoInspection.checksum_matched ? (
                            <span className="inline-flex items-center gap-1 text-emerald-300 font-medium">
                              <CheckCircle2 className="w-3.5 h-3.5" />
                              {t.step4.shaVerified}
                            </span>
                          ) : (
                            <span className="inline-flex items-center gap-1 text-rose-400 font-medium">
                              <XCircle className="w-3.5 h-3.5" />
                              {t.step4.shaMismatch}
                            </span>
                          )}
                        </div>
                      )}
                    </div>
                  )}

                  <button
                    type="button"
                    role="checkbox"
                    aria-checked={skipLocalChecksum}
                    onClick={() => setSkipLocalChecksum(!skipLocalChecksum)}
                    className="inline-flex items-center gap-2 text-xs text-zinc-400 cursor-pointer"
                  >
                    <span
                      className={`w-3.5 h-3.5 rounded flex items-center justify-center border ${
                        skipLocalChecksum
                          ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                          : "bg-surface-3 border-zinc-600 text-transparent"
                      }`}
                    >
                      <Check className="w-2.5 h-2.5 stroke-[3]" />
                    </span>
                    <span>{t.step4.skipChecksumLabel}</span>
                  </button>
                </div>
              )}
            </section>
          )}

          {/* USB Drive Picker + Partition Topology Blueprint OR File Output Path */}
          {output.mode === "usb_uefi" ? (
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
                    onClick={() => {
                      if (!selectedUsbDisk) return;
                      clearRestoreUsbStatus();
                      setRestoreModalOpen(true);
                    }}
                    disabled={!selectedUsbDisk}
                    className="h-7 px-2.5 rounded-md bg-surface-3 hover:bg-[#1a1e26] disabled:opacity-40 border border-white/[0.1] inline-flex items-center gap-1 text-xs text-zinc-200 cursor-pointer"
                  >
                    <RotateCcw
                      className={`w-3 h-3 text-emerald-400 ${
                        restoringUsb ? "animate-spin" : ""
                      }`}
                    />
                    <span>
                      {restoringUsb
                        ? t.usbRestore.restoring
                        : t.usbRestore.button}
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={() => void refreshUsbDisks()}
                    className="h-7 px-2.5 rounded-md bg-surface-3 hover:bg-[#1a1e26] border border-white/[0.1] inline-flex items-center gap-1 text-xs text-zinc-200 cursor-pointer"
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
                    return (
                      <div
                        key={d.disk_id}
                        className={`rounded-md border transition ${
                          selected
                            ? "bg-emerald-500/[0.06] border-emerald-500/50"
                            : "bg-surface-3 border-white/[0.07]"
                        }`}
                      >
                        <button
                          type="button"
                          role="radio"
                          aria-checked={selected}
                          onClick={() => setOutput({ target_disk_id: d.disk_id })}
                          className="w-full text-left p-2.5 flex items-center justify-between gap-3 cursor-pointer"
                        >
                          <div className="flex items-center gap-2.5 min-w-0">
                            <span
                              className={`w-3.5 h-3.5 rounded-full flex items-center justify-center border shrink-0 ${
                                selected
                                  ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                                  : "border-zinc-600 text-transparent"
                              }`}
                            >
                              <Check className="w-2.5 h-2.5 stroke-[3]" />
                            </span>
                            <div className="min-w-0">
                              <div className="text-[13px] font-medium text-zinc-100 flex items-center gap-1.5 truncate">
                                <HardDrive className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                                <span className="truncate">{d.model}</span>
                                {!d.removable && (
                                  <span className="text-[10px] px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300 shrink-0">
                                    {t.step4.fixedUsbBadge}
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

                        {selected && (
                          <div className="px-2.5 pb-2.5">
                            <UsbPartitionTopologyBlueprint
                              diskBytes={d.size_bytes}
                              isoBytes={expectedIsoBytes}
                              layout={effectiveUsbLayout}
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
                    {restoreUsbResult.mount_root} (
                    {restoreUsbResult.volume_label} ·{" "}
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
          ) : (
            needsOutputPath && (
              <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 space-y-2.5">
                <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
                  <FolderOpen className="w-4 h-4 text-emerald-400" />
                  <h2>{t.step4.outputPathLabel}</h2>
                </div>
                <div className="flex gap-2">
                  <input
                    id="gfl-input-output-path"
                    type="text"
                    aria-label={t.step4.outputPathLabel}
                    value={outputPath}
                    onChange={(e) => setOutputPath(e.target.value)}
                    placeholder={
                      output.mode === "ventoy_bundle"
                        ? "E:\\"
                        : output.mode === "vm_seed"
                          ? `${distroId}-seed.iso`
                          : `${distroId}-usb.img`
                    }
                    className="flex-1 h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
                  />
                  <button
                    type="button"
                    onClick={() => void handleBrowseDestination()}
                    className="h-8 px-3 rounded-md bg-surface-3 hover:bg-[#1a1e26] border border-white/[0.1] text-xs text-zinc-200 cursor-pointer"
                  >
                    {t.step4.browseOutput}
                  </button>
                </div>
              </section>
            )
          )}
        </div>
      </fieldset>

      {/* Signature Moment #1B: 5-Stage Pipeline Telemetry Console */}
      <section className="rounded-lg bg-surface-3 border border-white/[0.09] p-4 space-y-3.5">
        {/* 5-Stage Pipeline Stepper */}
        <div className="grid grid-cols-5 gap-1.5">
          {stages.map((label, idx) => {
            const done = activeStageIdx > idx;
            const current = activeStageIdx === idx;
            return (
              <div
                key={label}
                className={`px-2 py-1.5 rounded border text-[11px] font-mono flex items-center justify-center gap-1.5 transition ${
                  done
                    ? "bg-emerald-500/15 border-emerald-500/35 text-emerald-300"
                    : current
                      ? "bg-surface-2 border-emerald-400/60 text-zinc-100"
                      : "bg-surface-2/50 border-white/[0.06] text-zinc-500"
                }`}
              >
                <span
                  className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                    done
                      ? "bg-emerald-400"
                      : current
                        ? "bg-emerald-400 animate-pulse"
                        : "bg-zinc-600"
                  }`}
                />
                <span className="truncate">{label}</span>
              </div>
            );
          })}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0 space-y-0.5">
            <div className="text-xs font-mono text-zinc-200 truncate select-text">
              {progressInfo ? progressInfo.label : t.step4.idleHint}
            </div>
            {verifiedSha && (
              <div className="text-[11px] font-mono tabular-nums text-zinc-500 select-text">
                SHA-256: {verifiedSha.slice(0, 16)}…{verifiedSha.slice(-8)}
              </div>
            )}
          </div>

          <div className="flex items-center gap-2 shrink-0">
            {pipelineEvents.length > 0 && (
              <button
                type="button"
                onClick={() => setShowEventLog((v) => !v)}
                className="h-9 px-2.5 rounded-md bg-surface-2 hover:bg-[#1c2028] border border-white/[0.08] inline-flex items-center gap-1 text-xs text-zinc-300 cursor-pointer"
              >
                <TerminalSquare className="w-3.5 h-3.5 text-zinc-400" />
                <span>{t.flashExtras.eventLogToggle}</span>
                {showEventLog ? (
                  <ChevronUp className="w-3.5 h-3.5" />
                ) : (
                  <ChevronDown className="w-3.5 h-3.5" />
                )}
              </button>
            )}

            <button
              type="button"
              onClick={() => void startBuild()}
              disabled={isBusy}
              className={`h-9 px-5 rounded-md text-[13px] font-semibold inline-flex items-center gap-2 transition cursor-pointer disabled:opacity-40 disabled:pointer-events-none ${
                isArmed
                  ? "bg-rose-500 hover:bg-rose-400 text-white"
                  : "bg-emerald-500 hover:bg-emerald-400 text-zinc-950"
              }`}
            >
              <Rocket className="w-4 h-4" />
              <span>
                {building
                  ? t.step4.building
                  : isArmed
                    ? t.flashExtras.startFlashArmed
                    : t.step4.startFlash}
              </span>
            </button>
          </div>
        </div>

        {(building || progressInfo) && (
          <div className="space-y-1">
            <div className="w-full h-2 rounded-full bg-surface-2 overflow-hidden">
              <div
                className={`h-full transition-all duration-200 ${
                  isArmed ? "bg-rose-400" : "bg-emerald-400"
                }`}
                style={{ width: `${progressInfo?.pct ?? 20}%` }}
              />
            </div>
          </div>
        )}

        {showEventLog && pipelineEvents.length > 0 && (
          <div className="max-h-32 overflow-y-auto rounded-md bg-surface-0 border border-white/[0.07] p-2.5 font-mono text-[11px] text-zinc-300 space-y-1 select-text">
            {pipelineEvents.slice(-12).map((ev, i) => (
              <div key={`${ev.phase}-${i}`} className="truncate">
                <span className="text-zinc-500 mr-2">
                  [{String(i + 1).padStart(2, "0")}]
                </span>
                <span>{summarizeEvent(ev, t).label}</span>
              </div>
            ))}
          </div>
        )}

        {buildError && (
          <div className="rounded-md bg-rose-500/[0.08] border border-rose-500/40 p-3 text-xs text-rose-200 select-text">
            {buildError}
          </div>
        )}

        {buildResult && (
          <div className="rounded-md bg-emerald-500/[0.08] border border-emerald-500/40 p-3.5 space-y-2 select-text">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-sm font-semibold text-emerald-300">
                <CheckCircle2 className="w-4 h-4" />
                <span>{t.step4.doneTitle}</span>
              </div>
              {buildResult.usb_layout && (
                <span className="text-[11px] font-mono px-2 py-0.5 rounded bg-surface-2 text-emerald-300 border border-emerald-500/30">
                  {buildResult.usb_layout === "dual_esp_iso9660"
                    ? t.step4.layoutDualEsp
                    : t.step4.layoutSingleFat32}
                </span>
              )}
            </div>
            <p className="text-xs text-zinc-200 font-mono">
              {buildResult.output_location} — {buildResult.summary}
            </p>
            <p className="text-xs text-zinc-300 leading-relaxed">
              {buildResult.mode === "usb_uefi"
                ? t.step4.nextBootGuide
                : t.step4.nextFileGuide[buildResult.mode]}
            </p>
          </div>
        )}
      </section>

      {/* Double-Confirmation Modal for Full-Wipe Arming */}
      {wipeModalOpen && (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={wipeTitleId}
          className="fixed inset-0 z-50 bg-black/75 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div className="max-w-md w-full rounded-xl bg-surface-elevated border border-rose-500/50 p-5 space-y-3.5 shadow-2xl">
            <div className="flex items-center gap-2 text-rose-400 font-semibold text-[15px]">
              <AlertTriangle className="w-5 h-5 shrink-0" />
              <h3 id={wipeTitleId}>{t.step4.wipeModalTitle}</h3>
            </div>
            <p className="text-xs text-zinc-300 leading-relaxed">
              {t.step4.wipeModalBody}
            </p>
            <input
              type="text"
              autoFocus
              aria-label={t.step4.wipeConfirmPlaceholder}
              value={wipeConfirmText}
              onChange={(e) => setWipeConfirmText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && wipeConfirmText.trim() === "WIPE") {
                  handleConfirmWipe();
                }
              }}
              placeholder={t.step4.wipeConfirmPlaceholder}
              className="w-full h-9 rounded-md bg-surface-3 border border-rose-500/45 px-3 text-xs font-mono text-zinc-100 select-text"
            />
            <div className="flex justify-end gap-2 pt-1">
              <button
                type="button"
                onClick={() => setWipeModalOpen(false)}
                className="h-8 px-3.5 rounded-md text-xs font-medium bg-surface-2 hover:bg-[#22262e] border border-white/[0.08] text-zinc-200 cursor-pointer"
              >
                {t.step4.cancel}
              </button>
              <button
                type="button"
                disabled={wipeConfirmText.trim() !== "WIPE"}
                onClick={handleConfirmWipe}
                className="h-8 px-3.5 rounded-md text-xs font-semibold bg-rose-500 hover:bg-rose-400 disabled:opacity-40 text-white cursor-pointer"
              >
                {t.step4.confirmWipe}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Confirmation Modal for 1-Click Full-Capacity USB Restore */}
      {restoreModalOpen && selectedUsbDisk && (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={restoreTitleId}
          className="fixed inset-0 z-50 bg-black/75 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div className="max-w-md w-full rounded-xl bg-surface-elevated border border-white/[0.12] p-5 space-y-3.5 shadow-2xl">
            <div className="flex items-center gap-2 text-emerald-300 font-semibold text-[15px]">
              <RotateCcw className="w-4 h-4 shrink-0" />
              <h3 id={restoreTitleId}>{t.usbRestore.modalTitle}</h3>
            </div>

            <div className="rounded-md bg-surface-3 border border-white/[0.08] p-3 flex items-center justify-between text-xs">
              <div>
                <div className="font-semibold text-zinc-100">
                  {selectedUsbDisk.model}
                </div>
                <div className="text-[11px] text-zinc-400 font-mono">
                  {selectedUsbDisk.disk_id}
                  {selectedUsbDisk.serial
                    ? ` · SN:${selectedUsbDisk.serial}`
                    : ""}
                </div>
              </div>
              <span className="font-mono tabular-nums font-semibold text-emerald-300">
                {formatSize(selectedUsbDisk.size_bytes)}
              </span>
            </div>

            <p className="text-xs text-zinc-300 leading-relaxed">
              {t.usbRestore.modalBody}
            </p>

            <div className="space-y-1">
              <label
                htmlFor="restore-usb-label"
                className="block text-xs font-medium text-zinc-300"
              >
                {t.usbRestore.labelInput}
              </label>
              <input
                id="restore-usb-label"
                type="text"
                maxLength={11}
                value={restoreLabel}
                onChange={(e) => {
                  const cleaned = e.target.value
                    .toUpperCase()
                    .replace(/[^A-Z0-9_-]/g, "")
                    .slice(0, 11);
                  setRestoreLabel(cleaned);
                }}
                placeholder="USB_DRIVE"
                className="w-full h-9 rounded-md bg-surface-3 border border-white/[0.1] px-3 text-xs font-mono text-zinc-100 select-text"
              />
            </div>

            <div className="flex justify-end gap-2 pt-1">
              <button
                type="button"
                onClick={() => setRestoreModalOpen(false)}
                className="h-8 px-3.5 rounded-md text-xs font-medium bg-surface-2 hover:bg-[#22262e] border border-white/[0.08] text-zinc-200 cursor-pointer"
              >
                {t.usbRestore.cancelBtn}
              </button>
              <button
                type="button"
                onClick={() => {
                  setRestoreModalOpen(false);
                  void restoreSelectedUsb(restoreLabel || "USB_DRIVE");
                }}
                className="h-8 px-3.5 rounded-md text-xs font-semibold bg-emerald-500 hover:bg-emerald-400 text-zinc-950 cursor-pointer"
              >
                {t.usbRestore.confirmBtn}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
