import { useEffect, useId, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Disc,
  FolderOpen,
  HardDrive,
  Info,
  RefreshCw,
  Rocket,
  RotateCcw,
  ShieldCheck,
  Usb,
  XCircle,
} from "lucide-react";
import type { Dictionary } from "../i18n/en";
import { gflApi } from "../lib/ipc";
import { useWizard } from "../state/wizardStore";
import type {
  AdvisoryCode,
  OutputMode,
  PipelineEvent,
  UsbLayout,
} from "../types/gfl";

function formatSize(bytes: number): string {
  const gib = bytes / (1024 * 1024 * 1024);
  if (gib >= 1) return `${gib.toFixed(1)} GiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

const STEP4_ADVISORY_CODES = new Set<AdvisoryCode>([
  "intel_rst_vmd_active",
  "legacy_bios_detected",
  "bit_locker_enabled",
  "fast_startup_enabled",
  "unsupported_wifi_chipset",
]);

function summarizeEvent(
  ev: PipelineEvent,
  t: Dictionary,
): { label: string; pct: number | null } {
  const p = t.step4.phases;
  switch (ev.phase) {
    case "generating_payload":
      return {
        label: `${p.generatingPayload} (${ev.adapter_id})...`,
        pct: 8,
      };
    case "resolving_checksum":
      return {
        label: `${p.resolvingChecksum} (${ev.distro_id})...`,
        pct: 12,
      };
    case "downloading_iso": {
      const pct =
        ev.total_bytes > 0
          ? Math.round((ev.downloaded_bytes / ev.total_bytes) * 50) + 12
          : 25;
      return {
        label: `${p.downloadingIso} ${ev.mirror_url} (${formatSize(ev.downloaded_bytes)} / ${formatSize(ev.total_bytes)})`,
        pct: Math.min(62, pct),
      };
    }
    case "mirror_switched":
      return {
        label: `${p.mirrorSwitched} (${ev.failed_url}: ${ev.reason})`,
        pct: null,
      };
    case "verifying_checksum":
      return {
        label: `${p.verifyingChecksum} (${ev.path})...`,
        pct: 64,
      };
    case "checksum_verified":
      return {
        label: `${p.checksumVerified} (${ev.sha256.slice(0, 16)}...)`,
        pct: 68,
      };
    case "formatting_usb":
      return {
        label: `${p.formattingUsb} ${ev.disk_id}...`,
        pct: 74,
      };
    case "writing_files": {
      const pct =
        ev.bytes_total > 0
          ? Math.round((ev.bytes_done / ev.bytes_total) * 24) + 75
          : 88;
      return {
        label: `${p.writingFiles} ${ev.current_file || "grub.cfg"} (${formatSize(ev.bytes_done)} / ${formatSize(ev.bytes_total)})`,
        pct: Math.min(99, pct),
      };
    }
    case "completed":
      return { label: ev.result.summary, pct: 100 };
  }
}

export function StepFlash() {
  const {
    uiLang,
    t,
    hostPreflight,
    distroId,
    safetyMode,
    setSafetyMode,
    includeLiveEntry,
    setIncludeLiveEntry,
    proxy,
    output,
    setOutput,
    outputPath,
    setOutputPath,
    includeFixedUsb,
    setIncludeFixedUsb,
    usbDisks,
    refreshUsbDisks,
    restoringUsb,
    restoreUsbError,
    restoreUsbResult,
    clearRestoreUsbStatus,
    restoreSelectedUsb,
    isoInspection,
    setIsoInspection,
    skipLocalChecksum,
    setSkipLocalChecksum,
    pipelineEvents,
    building,
    buildError,
    buildResult,
    startBuild,
  } = useWizard();

  const wipeTitleId = useId();
  const restoreTitleId = useId();

  const [wipeModalOpen, setWipeModalOpen] = useState(false);
  const [wipeConfirmText, setWipeConfirmText] = useState("");

  const [restoreModalOpen, setRestoreModalOpen] = useState(false);
  const [restoreLabel, setRestoreLabel] = useState("USB_DRIVE");

  const [inspectingIso, setInspectingIso] = useState(false);
  const [isoInspectError, setIsoInspectError] = useState<string | null>(null);
  const inspectReqIdRef = useRef(0);

  const isBusy = building || restoringUsb;

  const needsIso =
    output.mode === "usb_uefi" || output.mode === "virtual_usb_image";
  const needsOutputPath = output.mode !== "usb_uefi";

  const selectedUsbDisk = usbDisks.find(
    (d) => d.disk_id === output.target_disk_id,
  );

  const step4Advisories =
    hostPreflight?.advisories.filter((a) => STEP4_ADVISORY_CODES.has(a.code)) ??
    [];

  useEffect(() => {
    if (!wipeModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setWipeModalOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [wipeModalOpen]);

  useEffect(() => {
    if (!restoreModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !restoringUsb) {
        setRestoreModalOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [restoreModalOpen, restoringUsb]);

  const handleSelectWipeMode = () => {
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

  const handleOpenRestoreModal = () => {
    if (!selectedUsbDisk || isBusy) return;
    clearRestoreUsbStatus();
    setRestoreModalOpen(true);
  };

  const handleConfirmRestoreUsb = async () => {
    setRestoreModalOpen(false);
    await restoreSelectedUsb(restoreLabel || "USB_DRIVE");
  };

  const runIsoInspection = async (path: string, verifyChecksum: boolean) => {
    const reqId = ++inspectReqIdRef.current;
    setInspectingIso(true);
    setIsoInspectError(null);
    try {
      const res = await gflApi.inspectLocalIso(
        path,
        distroId,
        verifyChecksum,
        proxy,
      );
      if (reqId !== inspectReqIdRef.current) return;
      setIsoInspection(res);
    } catch (err: unknown) {
      if (reqId !== inspectReqIdRef.current) return;
      setIsoInspection(null);
      setIsoInspectError(err instanceof Error ? err.message : String(err));
    } finally {
      if (reqId === inspectReqIdRef.current) {
        setInspectingIso(false);
      }
    }
  };

  const handleBrowseIso = async () => {
    if (isBusy) return;
    const picked = await gflApi.pickIsoFile();
    if (picked) {
      setOutput({
        iso_source: { kind: "local", local_path: picked },
      });
      await runIsoInspection(picked, false);
    }
  };

  const handleInspectIso = async () => {
    if (isBusy) return;
    const localPath = output.iso_source.local_path?.trim();
    if (!localPath) return;
    await runIsoInspection(localPath, true);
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

  const inspectedUsbLayout: UsbLayout | null = isoInspection
    ? (isoInspection.usb_layout ??
      (isoInspection.oversized_files.length > 0
        ? "dual_esp_iso9660"
        : "single_fat32"))
    : null;

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-bold text-white tracking-tight">
          {t.step4.title}
        </h1>
        <p className="text-sm text-slate-400 mt-1">{t.step4.subtitle}</p>
      </div>

      {/* Pre-Flight Dual-Boot & Connectivity Checklist */}
      {hostPreflight && (
        <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h2 className="text-sm font-semibold text-white flex items-center gap-2">
                <ShieldCheck className="w-4 h-4 text-cyan-400" />
                <span>{t.preflight.step4Title}</span>
              </h2>
              <p className="text-xs text-slate-400 mt-0.5">
                {t.preflight.step4Subtitle}
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
              <span className="px-2 py-0.5 rounded-full bg-slate-950 border border-slate-800 text-slate-300">
                {hostPreflight.firmware === "uefi"
                  ? t.preflight.firmwareUefi
                  : hostPreflight.firmware === "legacy_bios"
                    ? t.preflight.firmwareLegacy
                    : t.preflight.firmwareUnknown}
              </span>
              {hostPreflight.secure_boot !== null && (
                <span className="px-2 py-0.5 rounded-full bg-slate-950 border border-slate-800 text-cyan-300">
                  {hostPreflight.secure_boot
                    ? t.preflight.secureBootOn
                    : t.preflight.secureBootOff}
                </span>
              )}
            </div>
          </div>

          {step4Advisories.length === 0 ? (
            <div className="rounded-xl bg-emerald-500/10 border border-emerald-500/25 px-3.5 py-2.5 flex items-center gap-2 text-xs text-emerald-200">
              <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
              <span>{t.preflight.allClear}</span>
            </div>
          ) : (
            <div className="space-y-2">
              {step4Advisories.map((adv) => {
                const isBlocker = adv.severity === "blocker";
                const isWarning = adv.severity === "warning";
                const localized = t.preflight.advisoryCopy[adv.code];
                const advTitle =
                  uiLang === "en" && adv.title
                    ? adv.title
                    : (localized?.title ?? adv.title);
                const advDetail =
                  uiLang === "en" && adv.detail
                    ? adv.detail
                    : (localized?.detail ?? adv.detail);

                return (
                  <div
                    key={adv.code}
                    className={`rounded-xl p-3 border text-xs flex items-start gap-2.5 ${
                      isBlocker
                        ? "bg-rose-500/10 border-rose-500/40 text-rose-100"
                        : isWarning
                          ? "bg-amber-500/10 border-amber-500/35 text-amber-100"
                          : "bg-cyan-500/10 border-cyan-500/30 text-slate-200"
                    }`}
                  >
                    {isBlocker || isWarning ? (
                      <AlertTriangle
                        className={`w-4 h-4 shrink-0 mt-0.5 ${
                          isBlocker ? "text-rose-400" : "text-amber-400"
                        }`}
                      />
                    ) : (
                      <Info className="w-4 h-4 text-cyan-400 shrink-0 mt-0.5" />
                    )}
                    <div className="space-y-0.5">
                      <div className="flex flex-wrap items-center gap-2">
                        <span
                          className={`text-[10px] font-bold uppercase tracking-wider px-1.5 py-0.5 rounded ${
                            isBlocker
                              ? "bg-rose-500/25 text-rose-200"
                              : isWarning
                                ? "bg-amber-500/25 text-amber-200"
                                : "bg-cyan-500/20 text-cyan-200"
                          }`}
                        >
                          {t.preflight.severity[adv.severity]}
                        </span>
                        <strong className="font-semibold text-white">
                          {advTitle}
                        </strong>
                      </div>
                      <p className="text-[11px] text-slate-300 leading-relaxed">
                        {advDetail}
                      </p>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>
      )}

      {/* Disk Safety Mode */}
      <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-4">
        <h2 className="text-sm font-semibold text-white">
          {t.step4.safetyTitle}
        </h2>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-3.5">
          <button
            type="button"
            disabled={isBusy}
            onClick={() => setSafetyMode("interactive_storage")}
            className={`text-left rounded-xl p-4 border transition cursor-pointer disabled:opacity-50 disabled:pointer-events-none ${
              safetyMode === "interactive_storage"
                ? "bg-emerald-500/15 border-emerald-500/70"
                : "bg-slate-950/70 hover:bg-slate-950 border-slate-800"
            }`}
          >
            <div className="flex items-center gap-2 text-xs font-bold text-emerald-300">
              <ShieldCheck className="w-4 h-4" />
              <span>{t.step4.safeModeTitle}</span>
            </div>
            <p className="text-[11px] text-slate-300 mt-1.5 leading-relaxed">
              {t.step4.safeModeDesc}
            </p>
          </button>

          <button
            type="button"
            disabled={isBusy}
            onClick={handleSelectWipeMode}
            className={`text-left rounded-xl p-4 border transition cursor-pointer disabled:opacity-50 disabled:pointer-events-none ${
              safetyMode === "full_wipe_unattended"
                ? "bg-rose-500/15 border-rose-500/70"
                : "bg-slate-950/70 hover:bg-slate-950 border-slate-800"
            }`}
          >
            <div className="flex items-center gap-2 text-xs font-bold text-rose-300">
              <AlertTriangle className="w-4 h-4" />
              <span>{t.step4.wipeModeTitle}</span>
            </div>
            <p className="text-[11px] text-slate-300 mt-1.5 leading-relaxed">
              {t.step4.wipeModeDesc}
            </p>
          </button>
        </div>

        <label className="flex items-center gap-2.5 pt-1 cursor-pointer">
          <input
            type="checkbox"
            checked={includeLiveEntry}
            disabled={isBusy}
            onChange={(e) => setIncludeLiveEntry(e.target.checked)}
            className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-emerald-500 disabled:opacity-50"
          />
          <span className="text-xs text-slate-300">{t.step4.includeLive}</span>
        </label>
      </section>

      {/* Output Mode & ISO Source */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-5">
        <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-3.5">
          <h2 className="text-sm font-semibold text-white">
            {t.step4.outputTitle}
          </h2>
          <div className="space-y-2">
            {(
              [
                "usb_uefi",
                "virtual_usb_image",
                "vm_seed",
                "ventoy_bundle",
              ] as OutputMode[]
            ).map((m) => (
              <label
                key={m}
                className={`flex items-center gap-3 rounded-xl p-3 border cursor-pointer transition ${
                  output.mode === m
                    ? "bg-cyan-500/15 border-cyan-500/60 text-white"
                    : "bg-slate-950/60 border-slate-800 text-slate-300 hover:bg-slate-950"
                } ${isBusy ? "opacity-50 pointer-events-none" : ""}`}
              >
                <input
                  type="radio"
                  name="output-mode"
                  checked={output.mode === m}
                  disabled={isBusy}
                  onChange={() => setOutput({ mode: m })}
                  className="text-cyan-500"
                />
                <span className="text-xs font-medium">{t.step4.modes[m]}</span>
              </label>
            ))}
          </div>
        </section>

        {/* ISO Source or Destination */}
        <div className="space-y-5">
          {needsIso && (
            <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-3.5">
              <div className="flex items-center gap-2 text-sm font-semibold text-white">
                <Disc className="w-4 h-4 text-emerald-400" />
                <h2>{t.step4.isoSourceTitle}</h2>
              </div>

              <div className="space-y-2">
                <label
                  className={`flex items-center gap-2.5 text-xs text-slate-200 cursor-pointer ${
                    isBusy ? "opacity-50 pointer-events-none" : ""
                  }`}
                >
                  <input
                    type="radio"
                    name="iso-source"
                    checked={output.iso_source.kind === "download"}
                    disabled={isBusy}
                    onChange={() => {
                      inspectReqIdRef.current += 1;
                      setInspectingIso(false);
                      setIsoInspectError(null);
                      setOutput({
                        iso_source: { kind: "download", local_path: null },
                      });
                    }}
                  />
                  <span>{t.step4.isoDownload}</span>
                </label>

                <label
                  className={`flex items-center gap-2.5 text-xs text-slate-200 cursor-pointer ${
                    isBusy ? "opacity-50 pointer-events-none" : ""
                  }`}
                >
                  <input
                    type="radio"
                    name="iso-source"
                    checked={output.iso_source.kind === "local"}
                    disabled={isBusy}
                    onChange={() =>
                      setOutput({
                        iso_source: {
                          kind: "local",
                          local_path: output.iso_source.local_path,
                        },
                      })
                    }
                  />
                  <span>{t.step4.isoLocal}</span>
                </label>
              </div>

              {output.iso_source.kind === "local" && (
                <div className="space-y-2.5 pt-1">
                  <div className="flex gap-2">
                    <input
                      type="text"
                      aria-label={t.step4.isoLocal}
                      value={output.iso_source.local_path ?? ""}
                      disabled={isBusy}
                      onChange={(e) => {
                        inspectReqIdRef.current += 1;
                        setIsoInspection(null);
                        setIsoInspectError(null);
                        setOutput({
                          iso_source: {
                            kind: "local",
                            local_path: e.target.value,
                          },
                        });
                      }}
                      placeholder="C:\Downloads\ubuntu-26.04.1-desktop-amd64.iso"
                      className="flex-1 rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white disabled:opacity-50"
                    />
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => void handleBrowseIso()}
                      className="px-3 py-2 rounded-lg text-xs font-medium bg-slate-800 hover:bg-slate-700 disabled:opacity-40 disabled:pointer-events-none text-slate-100 cursor-pointer"
                    >
                      {t.step4.browseIso}
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleInspectIso()}
                      disabled={
                        isBusy ||
                        !output.iso_source.local_path?.trim() ||
                        inspectingIso
                      }
                      className="px-3 py-2 rounded-lg text-xs font-medium bg-cyan-500/20 hover:bg-cyan-500/30 disabled:opacity-40 disabled:pointer-events-none border border-cyan-500/40 text-cyan-200 cursor-pointer"
                    >
                      {inspectingIso
                        ? t.step4.inspectingIso
                        : t.step4.inspectIso}
                    </button>
                  </div>

                  {isoInspectError && (
                    <div className="rounded-xl bg-rose-500/10 border border-rose-500/35 p-2.5 text-[11px] text-rose-200">
                      {isoInspectError}
                    </div>
                  )}

                  {isoInspection && (
                    <div className="rounded-xl bg-slate-950 border border-slate-800 p-3 text-[11px] space-y-1.5">
                      <div className="flex items-center justify-between text-slate-200">
                        <span className="font-semibold">
                          {isoInspection.volume_label}
                        </span>
                        <span>{formatSize(isoInspection.total_file_bytes)}</span>
                      </div>
                      <div className="text-slate-400">
                        UEFI x86_64:{" "}
                        <strong
                          className={
                            isoInspection.layout_valid
                              ? "text-emerald-400"
                              : "text-rose-400"
                          }
                        >
                          {isoInspection.layout_valid
                            ? inspectedUsbLayout === "dual_esp_iso9660"
                              ? t.step4.layoutDualEsp
                              : t.step4.layoutSingleFat32
                            : isoInspection.layout_error}
                        </strong>
                      </div>
                      {isoInspection.checksum_matched !== null && (
                        <div className="flex items-center gap-1.5 pt-0.5">
                          {isoInspection.checksum_matched ? (
                            <span className="inline-flex items-center gap-1 text-emerald-300 font-semibold">
                              <CheckCircle2 className="w-3.5 h-3.5" />
                              {t.step4.shaVerified}
                            </span>
                          ) : (
                            <span className="inline-flex items-center gap-1 text-rose-400 font-semibold">
                              <XCircle className="w-3.5 h-3.5" />
                              {t.step4.shaMismatch}
                            </span>
                          )}
                        </div>
                      )}
                    </div>
                  )}

                  <label className="flex items-center gap-2 text-[11px] text-slate-400 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={skipLocalChecksum}
                      disabled={isBusy}
                      onChange={(e) => setSkipLocalChecksum(e.target.checked)}
                    />
                    <span>{t.step4.skipChecksumLabel}</span>
                  </label>
                </div>
              )}
            </section>
          )}

          {/* USB Drive Picker OR File Output Path */}
          {output.mode === "usb_uefi" ? (
            <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-3.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2 text-sm font-semibold text-white">
                  <Usb className="w-4 h-4 text-cyan-400" />
                  <h2>{t.step4.usbPickerTitle}</h2>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    onClick={handleOpenRestoreModal}
                    disabled={
                      isBusy || !output.target_disk_id || usbDisks.length === 0
                    }
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium bg-cyan-500/15 hover:bg-cyan-500/25 disabled:opacity-40 disabled:pointer-events-none border border-cyan-500/35 text-cyan-200 transition cursor-pointer"
                  >
                    <RotateCcw
                      className={`w-3 h-3 ${restoringUsb ? "animate-spin" : ""}`}
                    />
                    {restoringUsb ? t.usbRestore.restoring : t.usbRestore.button}
                  </button>
                  <button
                    type="button"
                    onClick={() => void refreshUsbDisks()}
                    disabled={isBusy}
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs bg-slate-800 hover:bg-slate-700 disabled:opacity-40 disabled:pointer-events-none text-slate-200 cursor-pointer"
                  >
                    <RefreshCw className="w-3 h-3" />
                    {t.step4.refreshUsb}
                  </button>
                </div>
              </div>

              {usbDisks.length === 0 ? (
                <p className="text-xs text-amber-300/90 bg-amber-500/10 border border-amber-500/25 rounded-xl p-3">
                  {t.step4.noUsbFound}
                </p>
              ) : (
                <div className="space-y-2">
                  {usbDisks.map((d) => {
                    const selected = output.target_disk_id === d.disk_id;
                    return (
                      <label
                        key={d.disk_id}
                        className={`flex items-center justify-between gap-3 rounded-xl p-3 border cursor-pointer ${
                          selected
                            ? "bg-emerald-500/15 border-emerald-500/60"
                            : "bg-slate-950/70 border-slate-800"
                        } ${isBusy ? "opacity-50 pointer-events-none" : ""}`}
                      >
                        <div className="flex items-center gap-3">
                          <input
                            type="radio"
                            name="usb-disk"
                            checked={selected}
                            disabled={isBusy}
                            onChange={() =>
                              setOutput({ target_disk_id: d.disk_id })
                            }
                          />
                          <div>
                            <div className="text-xs font-semibold text-white flex items-center gap-2">
                              <HardDrive className="w-3.5 h-3.5 text-emerald-400" />
                              <span>{d.model}</span>
                              {!d.removable && (
                                <span className="text-[10px] px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300">
                                  {t.step4.fixedUsbBadge}
                                </span>
                              )}
                            </div>
                            <div className="text-[11px] text-slate-400 font-mono">
                              {d.disk_id}
                              {d.serial ? ` · SN:${d.serial}` : ""}
                            </div>
                          </div>
                        </div>
                        <span className="text-xs font-bold text-slate-200">
                          {formatSize(d.size_bytes)}
                        </span>
                      </label>
                    );
                  })}
                </div>
              )}

              {restoreUsbError && (
                <div className="rounded-xl bg-rose-500/10 border border-rose-500/35 p-3 text-xs text-rose-200">
                  {restoreUsbError}
                </div>
              )}

              {restoreUsbResult && (
                <div className="rounded-xl bg-emerald-500/10 border border-emerald-500/35 p-3 space-y-1 text-xs">
                  <div className="flex items-center gap-1.5 font-semibold text-emerald-300">
                    <CheckCircle2 className="w-3.5 h-3.5" />
                    <span>{t.usbRestore.successTitle}</span>
                  </div>
                  <div className="text-[11px] font-mono text-slate-200">
                    {restoreUsbResult.mount_root} ({restoreUsbResult.volume_label}{" "}
                    · {restoreUsbResult.filesystem.toUpperCase()} ·{" "}
                    {formatSize(restoreUsbResult.size_bytes)})
                  </div>
                </div>
              )}

              <label className="flex items-center gap-2 pt-1 cursor-pointer">
                <input
                  type="checkbox"
                  checked={includeFixedUsb}
                  disabled={isBusy}
                  onChange={(e) => setIncludeFixedUsb(e.target.checked)}
                  className="h-3.5 w-3.5 rounded border-slate-700 bg-slate-950"
                />
                <span className="text-[11px] text-slate-400">
                  {t.step4.includeFixedUsb}
                </span>
              </label>
            </section>
          ) : (
            needsOutputPath && (
              <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-3">
                <div className="flex items-center gap-2 text-sm font-semibold text-white">
                  <FolderOpen className="w-4 h-4 text-cyan-400" />
                  <h2>{t.step4.outputPathLabel}</h2>
                </div>
                <div className="flex gap-2">
                  <input
                    type="text"
                    aria-label={t.step4.outputPathLabel}
                    value={outputPath}
                    disabled={isBusy}
                    onChange={(e) => setOutputPath(e.target.value)}
                    placeholder={
                      output.mode === "ventoy_bundle"
                        ? "E:\\"
                        : output.mode === "vm_seed"
                          ? `${distroId}-seed.iso`
                          : `${distroId}-usb.img`
                    }
                    className="flex-1 rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white disabled:opacity-50"
                  />
                  <button
                    type="button"
                    disabled={isBusy}
                    onClick={() => void handleBrowseDestination()}
                    className="px-3.5 py-2 rounded-lg text-xs font-medium bg-slate-800 hover:bg-slate-700 disabled:opacity-40 disabled:pointer-events-none text-slate-100 cursor-pointer"
                  >
                    {t.step4.browseOutput}
                  </button>
                </div>
              </section>
            )
          )}
        </div>
      </div>

      {/* Action & Live Progress Section */}
      <section className="rounded-2xl bg-gradient-to-br from-slate-900 to-slate-950 border border-slate-800 p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="text-xs text-slate-300">
            {progressInfo ? (
              <span className="font-medium text-cyan-300">
                {progressInfo.label}
              </span>
            ) : (
              <span>{t.step4.idleHint}</span>
            )}
          </div>

          <button
            type="button"
            onClick={() => void startBuild()}
            disabled={
              isBusy ||
              (output.mode === "usb_uefi" && !output.target_disk_id) ||
              (needsOutputPath && !outputPath.trim())
            }
            className="inline-flex items-center gap-2 px-6 py-3 rounded-xl text-sm font-bold bg-gradient-to-r from-emerald-400 to-cyan-400 hover:from-emerald-300 hover:to-cyan-300 disabled:opacity-40 disabled:pointer-events-none text-slate-950 shadow-xl shadow-emerald-500/20 transition cursor-pointer"
          >
            <Rocket className="w-4 h-4" />
            {building ? t.step4.building : t.step4.startFlash}
          </button>
        </div>

        {(building || progressInfo) && (
          <div className="w-full h-2.5 rounded-full bg-slate-800 overflow-hidden">
            <div
              className="h-full bg-gradient-to-r from-emerald-400 to-cyan-400 transition-all duration-300"
              style={{ width: `${progressInfo?.pct ?? 35}%` }}
            />
          </div>
        )}

        {buildError && (
          <div className="rounded-xl bg-rose-500/10 border border-rose-500/40 p-3.5 text-xs text-rose-200">
            {buildError}
          </div>
        )}

        {buildResult && (
          <div className="rounded-xl bg-emerald-500/10 border border-emerald-500/40 p-4 space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-sm font-bold text-emerald-300">
                <CheckCircle2 className="w-4 h-4" />
                <span>{t.step4.doneTitle}</span>
              </div>
              {buildResult.usb_layout && (
                <span className="text-[11px] font-medium px-2.5 py-0.5 rounded-full bg-cyan-500/15 text-cyan-200 border border-cyan-500/30">
                  {buildResult.usb_layout === "dual_esp_iso9660"
                    ? t.step4.layoutDualEsp
                    : t.step4.layoutSingleFat32}
                </span>
              )}
            </div>
            <p className="text-xs text-slate-200 font-mono">
              {buildResult.output_location} — {buildResult.summary}
            </p>
            <p className="text-xs text-slate-300 leading-relaxed">
              {buildResult.mode === "usb_uefi"
                ? t.step4.nextBootGuide
                : t.step4.nextFileGuide[buildResult.mode]}
            </p>
          </div>
        )}
      </section>

      {/* Double-Confirmation Modal for Full-Wipe Mode */}
      {wipeModalOpen && (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={wipeTitleId}
          className="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-4"
        >
          <div className="max-w-md w-full rounded-2xl bg-slate-900 border border-rose-500/50 p-6 space-y-4 shadow-2xl">
            <div className="flex items-center gap-2.5 text-rose-400 font-bold text-base">
              <AlertTriangle className="w-5 h-5" />
              <h3 id={wipeTitleId}>{t.step4.wipeModalTitle}</h3>
            </div>
            <p className="text-xs text-slate-300 leading-relaxed">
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
              className="w-full rounded-lg bg-slate-950 border border-rose-500/40 px-3 py-2 text-xs font-mono text-white focus:outline-none focus:border-rose-400"
            />
            <div className="flex justify-end gap-2.5 pt-2">
              <button
                type="button"
                onClick={() => setWipeModalOpen(false)}
                className="px-4 py-2 rounded-lg text-xs font-medium bg-slate-800 hover:bg-slate-700 text-slate-200 cursor-pointer"
              >
                {t.step4.cancel}
              </button>
              <button
                type="button"
                disabled={wipeConfirmText.trim() !== "WIPE"}
                onClick={handleConfirmWipe}
                className="px-4 py-2 rounded-lg text-xs font-bold bg-rose-500 hover:bg-rose-400 disabled:opacity-40 text-white cursor-pointer"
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
          className="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-4"
        >
          <div className="max-w-md w-full rounded-2xl bg-slate-900 border border-cyan-500/45 p-6 space-y-4 shadow-2xl">
            <div className="flex items-center gap-2.5 text-cyan-300 font-bold text-base">
              <RotateCcw className="w-5 h-5" />
              <h3 id={restoreTitleId}>{t.usbRestore.modalTitle}</h3>
            </div>

            <div className="rounded-xl bg-slate-950 border border-slate-800 p-3 flex items-center justify-between text-xs">
              <div>
                <div className="font-semibold text-white">
                  {selectedUsbDisk.model}
                </div>
                <div className="text-[11px] text-slate-400 font-mono">
                  {selectedUsbDisk.disk_id}
                  {selectedUsbDisk.serial
                    ? ` · SN:${selectedUsbDisk.serial}`
                    : ""}
                </div>
              </div>
              <span className="font-bold text-cyan-300">
                {formatSize(selectedUsbDisk.size_bytes)}
              </span>
            </div>

            <p className="text-xs text-slate-300 leading-relaxed">
              {t.usbRestore.modalBody}
            </p>

            <div className="space-y-1">
              <label
                htmlFor="restore-usb-label"
                className="block text-xs font-medium text-slate-300"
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
                className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white focus:outline-none focus:border-cyan-400"
              />
            </div>

            <div className="flex justify-end gap-2.5 pt-2">
              <button
                type="button"
                onClick={() => setRestoreModalOpen(false)}
                className="px-4 py-2 rounded-lg text-xs font-medium bg-slate-800 hover:bg-slate-700 text-slate-200 cursor-pointer"
              >
                {t.usbRestore.cancelBtn}
              </button>
              <button
                type="button"
                onClick={() => void handleConfirmRestoreUsb()}
                className="px-4 py-2 rounded-lg text-xs font-bold bg-cyan-500 hover:bg-cyan-400 text-slate-950 cursor-pointer"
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
