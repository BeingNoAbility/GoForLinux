import { useEffect, useId, useMemo, useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  Download,
  Terminal,
  ChevronDown,
  ChevronUp,
  Disc,
  ExternalLink,
  FolderOpen,
  HardDrive,
  Lock,
  QrCode,
  RefreshCw,
  Rocket,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  Square,
  TerminalSquare,
  Trash2,
  Usb,
  XCircle,
} from "lucide-react";
import type { Dictionary } from "../i18n/en";
import { gflApi } from "../lib/ipc";
import {
  buildOfflineCheatSheetText,
  getInstallerDiskStepGuidance,
  renderQrSvgPath,
} from "../lib/qrSvg";
import {
  buildCliInitSnippet,
  encodeRecipeDeepLink,
  encodeRecipeShareHash,
  serializeRecipeJson,
} from "../lib/recipe";
import { getHostFlashUiCapabilities } from "../lib/validation";
import { buildBrowserVentoyBundleZip } from "../lib/ventoyBundleZip";
import { copyTextToClipboard, makeSafeRecipeFilename } from "./RecipeModal";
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

function formatEta(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${String(mins).padStart(2, "0")}:${String(rem).padStart(2, "0")}`;
}

function formatSpeedEtaBadge(
  speedBps?: number | null,
  etaSecs?: number | null,
): string | null {
  const parts: string[] = [];
  if (speedBps && speedBps > 0) {
    parts.push(`${(speedBps / (1024 * 1024)).toFixed(1)} MB/s`);
  }
  if (etaSecs !== null && etaSecs !== undefined && etaSecs >= 0) {
    parts.push(`ETA ${formatEta(etaSecs)}`);
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

const FLASH_DUALBOOT_ADVISORIES = new Set<AdvisoryCode>([
  "intel_rst_vmd_active",
  "legacy_bios_detected",
  "bit_locker_enabled",
  "fast_startup_enabled",
  "low_unallocated_disk_space",
]);

function summarizeEvent(
  ev: PipelineEvent,
  t: Dictionary,
): {
  label: string;
  pct: number | null;
  stageIdx: number;
  telemetry: string | null;
} {
  const p = t.step4.phases;
  switch (ev.phase) {
    case "generating_payload":
      return {
        label: `${p.generatingPayload} (${ev.adapter_id})`,
        pct: 8,
        stageIdx: 0,
        telemetry: null,
      };
    case "resolving_checksum":
      return {
        label: `${p.resolvingChecksum} (${ev.distro_id})`,
        pct: 12,
        stageIdx: 1,
        telemetry: null,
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
        telemetry: formatSpeedEtaBadge(ev.speed_bps, ev.eta_secs),
      };
    }
    case "downloading_offline_packages": {
      const ratio =
        ev.item_total > 0 ? ev.item_index / ev.item_total : 0.5;
      return {
        label: `${p.downloadingOfflinePackages}: ${ev.label} (${ev.item_index}/${Math.max(1, ev.item_total)})`,
        pct: Math.min(75, Math.round(ratio * 12) + 63),
        stageIdx: 1,
        telemetry:
          ev.total_bytes > 0
            ? `${formatSize(ev.downloaded_bytes)} / ${formatSize(ev.total_bytes)}`
            : null,
      };
    }
    case "mirror_switched":
      return {
        label: `${p.mirrorSwitched}: ${ev.failed_url} (${ev.reason})`,
        pct: null,
        stageIdx: 1,
        telemetry: null,
      };
    case "verifying_checksum":
      return {
        label: `${p.verifyingChecksum} (${ev.path})`,
        pct: 65,
        stageIdx: 2,
        telemetry: null,
      };
    case "checksum_verified":
      return {
        label: `${p.checksumVerified} (SHA256: ${ev.sha256.slice(0, 16)}…)`,
        pct: 70,
        stageIdx: 2,
        telemetry: null,
      };
    case "formatting_usb":
      return {
        label: `${p.formattingUsb} ${ev.disk_id}`,
        pct: 76,
        stageIdx: 3,
        telemetry: null,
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
        telemetry: formatSpeedEtaBadge(ev.speed_bps, ev.eta_secs),
      };
    }
    case "completed":
      return {
        label: ev.result.summary,
        pct: 100,
        stageIdx: 5,
        telemetry: null,
      };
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
  bundleOffline,
  t,
}: {
  diskBytes: number;
  isoBytes: number;
  layout: UsbLayout;
  bundleOffline: boolean;
  t: Dictionary;
}) {
  const isoPct = Math.min(
    bundleOffline ? 52 : 72,
    Math.max(20, Math.round((isoBytes / Math.max(diskBytes, isoBytes)) * 100)),
  );

  return (
    <div className="rounded-md bg-surface-3 border border-white/[0.07] p-2.5 space-y-2">
      <div className="flex items-center justify-between gap-2 text-[11px]">
        <span className="text-zinc-300 font-medium">
          {t.flashExtras.topologyTitle}
        </span>
        <span className="font-mono text-emerald-300">
          {layout === "dual_esp_iso9660"
            ? bundleOffline
              ? "GPT · ESP + ISO9660 + GFLCACHE"
              : "GPT · Dual ESP + ISO9660"
            : bundleOffline
              ? "GPT · UEFI FAT32 + GFLCACHE"
              : "GPT · Single FAT32"}
        </span>
      </div>

      <div className="h-6 w-full rounded overflow-hidden flex gap-0.5 bg-surface-1 p-0.5 border border-white/[0.07] text-[10px] font-mono">
        {layout === "dual_esp_iso9660" ? (
          <>
            <div
              title={t.flashExtras.topologyEsp}
              className="w-[16%] shrink-0 rounded-[2px] gfl-esp-stripes border border-emerald-500/45 flex items-center justify-center text-emerald-200 truncate px-1"
            >
              ESP FAT32
            </div>
            <div
              style={{ width: `${Math.min(bundleOffline ? 46 : 56, isoPct)}%` }}
              title={`${t.flashExtras.topologyIso} (${formatSize(isoBytes)})`}
              className="shrink-0 rounded-[2px] bg-zinc-800 border border-white/[0.15] flex items-center justify-center text-zinc-200 truncate px-1.5 tabular-nums"
            >
              ISO9660 · {formatSize(isoBytes)}
            </div>
          </>
        ) : (
          <div
            style={{ width: `${Math.min(bundleOffline ? 54 : 72, isoPct + 10)}%` }}
            title={t.flashExtras.topologySingle}
            className="shrink-0 rounded-[2px] gfl-esp-stripes border border-emerald-500/45 flex items-center justify-center text-emerald-200 truncate px-1.5 tabular-nums"
          >
            UEFI FAT32 · {formatSize(isoBytes)}
          </div>
        )}
        {bundleOffline && (
          <div
            title={t.flashExtras.topologyCache}
            className="w-[20%] shrink-0 rounded-[2px] bg-emerald-500/20 border border-emerald-400/45 flex items-center justify-center text-emerald-200 truncate px-1"
          >
            GFLCACHE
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
  const { isTauri, uiLang, t, catalog, hostInfo, hostPreflight } =
    useEnvironment();
  const {
    distroId,
    safetyMode,
    setSafetyMode,
    includeLiveEntry,
    setIncludeLiveEntry,
    username,
    hostname,
    localization,
    experience,
    software,
    activeRecipeBanner,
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
    displayName,
    setUsername,
    plainPassword,
    setPlainPassword,
    autoLogin,
    readiness,
    jumpToField,
  } = useIntentConfig();
  const {
    includeFixedUsb,
    setIncludeFixedUsb,
    usbDisks,
    refreshUsbDisks,
    isoCache,
    deleteCachedIsoFile,
    ventoyTargets,
    refreshVentoyTargets,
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
    cancellingBuild,
    restoringUsb,
    isBusy,
    pipelineEvents,
    buildError,
    buildResult,
    restoreUsbError,
    restoreUsbResult,
    clearRestoreUsbStatus,
    restoreSelectedUsb,
    cancelActiveBuild,
    startBuild,
  } = useBuildPipeline();

  const wipeTitleId = useId();
  const restoreTitleId = useId();
  const usbEraseTitleId = useId();

  const [wipeModalOpen, setWipeModalOpen] = useState(false);
  const [wipeConfirmText, setWipeConfirmText] = useState("");
  const [restoreModalOpen, setRestoreModalOpen] = useState(false);
  const [restoreLabel, setRestoreLabel] = useState("USB_DRIVE");
  const [usbEraseModalOpen, setUsbEraseModalOpen] = useState(false);
  const [showEventLog, setShowEventLog] = useState(false);
  const [showAdvisories, setShowAdvisories] = useState(true);
  const [diskMgmtError, setDiskMgmtError] = useState<string | null>(null);
  const [webCopiedKind, setWebCopiedKind] = useState<
    "pcDownload" | "mobileLink" | "link" | "cli" | null
  >(null);

  const needsIso =
    output.mode === "usb_uefi" ||
    output.mode === "virtual_usb_image" ||
    (output.mode === "ventoy_bundle" && copyIsoToVentoy);
  const needsOutputPath = output.mode !== "usb_uefi";
  const selectedUsbDisk = usbDisks.find(
    (d) => d.disk_id === output.target_disk_id,
  );
  const currentDistro =
    catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0];
  const hostFlashCaps = useMemo(
    () =>
      getHostFlashUiCapabilities(
        hostInfo?.host_os,
        isTauri,
        currentDistro?.iso.filename ?? "ubuntu-26.04.1-desktop-amd64.iso",
      ),
    [currentDistro?.iso.filename, hostInfo?.host_os, isTauri],
  );

  const cachedIsoEntry = useMemo(() => {
    if (!isoCache) return null;
    const expectedFilename = currentDistro?.iso.filename;
    const fullMatch = isoCache.entries.find(
      (e) =>
        !e.is_partial &&
        (e.distro_id === distroId ||
          (expectedFilename && e.filename === expectedFilename)),
    );
    if (fullMatch) return fullMatch;
    return (
      isoCache.entries.find(
        (e) =>
          e.distro_id === distroId ||
          (expectedFilename && e.filename === `${expectedFilename}.part`),
      ) ?? null
    );
  }, [currentDistro?.iso.filename, distroId, isoCache]);

  const dualBootAdvisories =
    hostPreflight?.advisories.filter((a) =>
      FLASH_DUALBOOT_ADVISORIES.has(a.code),
    ) ?? [];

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

  useEffect(() => {
    if (!usbEraseModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setUsbEraseModalOpen(false);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [usbEraseModalOpen]);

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
      if (dir) {
        setOutputPath(dir);
        await refreshVentoyTargets(dir);
      }
    } else if (output.mode === "vm_seed") {
      const p = await gflApi.pickSavePath(`${distroId}-seed.iso`, "iso");
      if (p) setOutputPath(p);
    } else {
      const p = await gflApi.pickSavePath(`${distroId}-usb.img`, "img");
      if (p) setOutputPath(p);
    }
  };

  const handleOpenDiskMgmt = async () => {
    setDiskMgmtError(null);
    try {
      await gflApi.openDiskManagement();
    } catch (err: unknown) {
      setDiskMgmtError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleOpenPowerCfg = async () => {
    setDiskMgmtError(null);
    try {
      await gflApi.openPowerOptions();
    } catch (err: unknown) {
      setDiskMgmtError(err instanceof Error ? err.message : String(err));
    }
  };

  const handlePrimaryStartClick = () => {
    if (isBusy) return;
    if (!readiness.canBuild) {
      void startBuild();
      return;
    }
    if (output.mode === "usb_uefi" && selectedUsbDisk) {
      setUsbEraseModalOpen(true);
      return;
    }
    void startBuild();
  };

  const lastEvent = pipelineEvents[pipelineEvents.length - 1];
  const progressInfo = lastEvent ? summarizeEvent(lastEvent, t) : null;
  const activeStageIdx = buildResult
    ? 5
    : building
      ? (progressInfo?.stageIdx ?? 0)
      : -1;

  // Allow safe cancellation during payload generation, ISO download, and SHA-256 verification
  // (or file exports), locking only once physical USB GPT sector partitioning/flashing begins.
  const canCancelActiveBuild =
    building && !(output.mode === "usb_uefi" && activeStageIdx >= 3);
  const isPhysicalUsbRawWriting =
    building && output.mode === "usb_uefi" && activeStageIdx >= 3;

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

  const cheatSheetQr = useMemo(() => {
    if (!buildResult) return null;
    const text = buildOfflineCheatSheetText({
      distroId,
      distroName: currentDistro?.name ?? distroId,
      username: username.trim() || "linux",
      hostname: hostname.trim() || "linux-pc",
      safetyMode,
      oemBrand: hostPreflight?.system_manufacturer ?? null,
      bootHotkey: hostPreflight?.boot_menu_hotkey ?? null,
      uiLang,
    });
    return renderQrSvgPath(text);
  }, [
    buildResult,
    currentDistro?.name,
    distroId,
    hostname,
    hostPreflight?.boot_menu_hotkey,
    hostPreflight?.system_manufacturer,
    safetyMode,
    uiLang,
    username,
  ]);

  const bootKeySummary = hostPreflight?.boot_menu_hotkey
    ? `${hostPreflight.system_manufacturer ? `${hostPreflight.system_manufacturer} · ` : ""}${hostPreflight.boot_menu_hotkey}`
    : "F12 / F11 / F8 / F9 / Esc";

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

      {!isTauri ? (
        <WebWorkshopHandoffPanel
          catalog={catalog}
          distroId={distroId}
          distroName={currentDistro?.name ?? distroId}
          includeLiveEntry={includeLiveEntry}
          setIncludeLiveEntry={setIncludeLiveEntry}
          localization={localization}
          experience={experience}
          software={software}
          recipeTitle={activeRecipeBanner?.title}
          displayName={displayName}
          username={username}
          setUsername={setUsername}
          plainPassword={plainPassword}
          setPlainPassword={setPlainPassword}
          hostname={hostname}
          autoLogin={autoLogin}
          webCopiedKind={webCopiedKind}
          setWebCopiedKind={setWebCopiedKind}
          t={t}
        />
      ) : (
        <>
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
            <button
              type="button"
              onClick={() => setShowAdvisories((v) => !v)}
              className="text-xs text-amber-300 hover:text-amber-200 inline-flex items-center gap-1 cursor-pointer"
            >
              <AlertTriangle className="w-3.5 h-3.5" />
              <span>
                {dualBootAdvisories.length} {t.workbench.status.hardwareIssues}
              </span>
              {showAdvisories ? (
                <ChevronUp className="w-3.5 h-3.5" />
              ) : (
                <ChevronDown className="w-3.5 h-3.5" />
              )}
            </button>
          )}
        </div>

        {/* Full Dual-Boot & Unallocated Space Pre-Flight Advisories (title + detail + Disk Management shortcut) */}
        {showAdvisories && dualBootAdvisories.length > 0 && (
          <div className="pt-2 border-t border-white/[0.07] space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-zinc-400">
              <span>{t.preflight.step4Subtitle}</span>
              {typeof hostPreflight?.max_internal_unallocated_bytes ===
                "number" && (
                <span className="font-mono text-zinc-300 tabular-nums">
                  {t.flashExtras.unallocatedBadgePrefix}{" "}
                  {formatSize(hostPreflight.max_internal_unallocated_bytes)}
                </span>
              )}
            </div>

            <div className="space-y-1.5">
              {dualBootAdvisories.map((adv) => {
                const copy = t.preflight.advisoryCopy[adv.code];
                const titleText =
                  uiLang === "en" && adv.title
                    ? adv.title
                    : (copy?.title ?? adv.title);
                const detailText =
                  uiLang === "en" && adv.detail
                    ? adv.detail
                    : (copy?.detail ?? adv.detail);
                const isBlocker = adv.severity === "blocker";
                const showDiskMgmtBtn =
                  adv.code === "low_unallocated_disk_space" &&
                  hostFlashCaps.showWindowsDiskMgmtShortcut;
                const showPowerCfgBtn =
                  adv.code === "fast_startup_enabled" &&
                  hostFlashCaps.showWindowsPowerCfgShortcut;

                return (
                  <div
                    key={adv.code}
                    className={`rounded-md p-2.5 border text-xs space-y-1.5 select-text ${
                      isBlocker
                        ? "bg-rose-500/[0.08] border-rose-500/35 text-rose-100"
                        : "bg-amber-500/[0.06] border-amber-500/25 text-amber-100"
                    }`}
                  >
                    <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2">
                      <div className="font-semibold text-zinc-100 flex items-center gap-1.5">
                        <AlertTriangle
                          className={`w-3.5 h-3.5 shrink-0 ${
                            isBlocker ? "text-rose-400" : "text-amber-400"
                          }`}
                        />
                        <span>{titleText}</span>
                      </div>

                      {showDiskMgmtBtn && (
                        <button
                          type="button"
                          onClick={() => void handleOpenDiskMgmt()}
                          className="h-7 px-2.5 rounded bg-surface-3 hover:bg-[#1e222a] border border-amber-400/35 text-[11px] font-medium text-amber-200 inline-flex items-center gap-1 shrink-0 cursor-pointer"
                        >
                          <ExternalLink className="w-3 h-3" />
                          <span>{t.flashExtras.openDiskMgmtBtn}</span>
                        </button>
                      )}
                      {showPowerCfgBtn && (
                        <button
                          type="button"
                          onClick={() => void handleOpenPowerCfg()}
                          className="h-7 px-2.5 rounded bg-surface-3 hover:bg-[#1e222a] border border-amber-400/35 text-[11px] font-medium text-amber-200 inline-flex items-center gap-1 shrink-0 cursor-pointer"
                        >
                          <ExternalLink className="w-3 h-3" />
                          <span>{t.flashExtras.openPowerCfgBtn}</span>
                        </button>
                      )}
                    </div>
                    {detailText && (
                      <p className="text-xs text-zinc-300 leading-relaxed pl-5">
                        {detailText}
                      </p>
                    )}
                  </div>
                );
              })}
            </div>

            {diskMgmtError && (
              <div className="text-xs text-rose-300 font-mono">
                {diskMgmtError}
              </div>
            )}
          </div>
        )}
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

          <div
            role="radiogroup"
            aria-label={t.step4.outputTitle}
            className="space-y-2"
          >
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

          {output.mode !== "vm_seed" && (
            <div className="pt-2 border-t border-white/[0.07]">
              <button
                type="button"
                role="checkbox"
                aria-checked={Boolean(output.bundle_offline_packages ?? true)}
                onClick={() =>
                  setOutput({
                    bundle_offline_packages: !(
                      output.bundle_offline_packages ?? true
                    ),
                  })
                }
                className={`w-full text-left rounded-md p-2.5 border flex items-start gap-2.5 transition cursor-pointer ${
                  (output.bundle_offline_packages ?? true)
                    ? "bg-emerald-500/[0.07] border-emerald-500/45"
                    : "bg-surface-3 hover:bg-[#161920] border-white/[0.07]"
                }`}
              >
                <span
                  className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                    (output.bundle_offline_packages ?? true)
                      ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                      : "bg-surface-2 border-zinc-600 text-transparent"
                  }`}
                >
                  <Check className="w-3 h-3 stroke-[2.75]" />
                </span>
                <div className="space-y-1 min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5 text-xs font-semibold text-zinc-100 leading-snug">
                    <span>{t.flashExtras.bundleOfflineTitle}</span>
                    <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-300 border border-emerald-500/30">
                      {t.flashExtras.bundleOfflineBadge}
                    </span>
                  </div>
                  <p className="text-[11.5px] text-zinc-400 leading-relaxed">
                    {t.flashExtras.bundleOfflineDesc}
                  </p>
                </div>
              </button>
            </div>
          )}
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

                {output.iso_source.kind === "download" && cachedIsoEntry && (
                  <div
                    className={`ml-5 rounded-md border px-2.5 py-1.5 flex items-center justify-between gap-2 text-xs ${
                      cachedIsoEntry.is_partial
                        ? "bg-amber-500/[0.07] border-amber-500/30 text-amber-200"
                        : "bg-emerald-500/[0.07] border-emerald-500/30 text-emerald-200"
                    }`}
                  >
                    <span className="inline-flex items-center gap-1.5 min-w-0">
                      <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                      <span className="truncate">
                        {cachedIsoEntry.is_partial
                          ? t.flashExtras.isoCachePartial
                          : t.flashExtras.isoCacheHit}{" "}
                        <span className="font-mono tabular-nums opacity-85">
                          ({formatSize(cachedIsoEntry.size_bytes)})
                        </span>
                      </span>
                    </span>
                    <button
                      type="button"
                      onClick={() =>
                        void deleteCachedIsoFile(cachedIsoEntry.filename)
                      }
                      className="h-6 px-2 rounded bg-surface-3 hover:bg-[#1f242d] border border-white/[0.1] text-[11px] text-zinc-300 inline-flex items-center gap-1 shrink-0 cursor-pointer"
                    >
                      <Trash2 className="w-3 h-3" />
                      <span>{t.flashExtras.isoCacheClear}</span>
                    </button>
                  </div>
                )}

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
                  <div className="flex flex-col sm:flex-row gap-2">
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
                      placeholder={hostFlashCaps.localIsoPlaceholder}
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
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
                    <FolderOpen className="w-4 h-4 text-emerald-400" />
                    <h2>{t.step4.outputPathLabel}</h2>
                  </div>
                  {output.mode === "ventoy_bundle" && (
                    <button
                      type="button"
                      onClick={() =>
                        void refreshVentoyTargets(outputPath.trim() || null)
                      }
                      className="h-7 px-2.5 rounded-md bg-surface-3 hover:bg-[#1a1e26] border border-white/[0.1] inline-flex items-center gap-1 text-xs text-zinc-200 cursor-pointer"
                    >
                      <RefreshCw className="w-3 h-3" />
                      <span>{t.flashExtras.ventoyRescanBtn}</span>
                    </button>
                  )}
                </div>

                {output.mode === "ventoy_bundle" && ventoyTargets.length > 0 && (
                  <div className="space-y-1.5">
                    <div className="text-[11px] text-emerald-300 font-medium">
                      {t.flashExtras.ventoyDetectedTitle}:
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {ventoyTargets.map((vt) => {
                        const isSel =
                          activeVentoyTarget?.root_path === vt.root_path;
                        return (
                          <button
                            key={vt.root_path}
                            type="button"
                            onClick={() => {
                              setOutputPath(vt.root_path);
                              setVentoyImagePath(vt.matching_isos[0] ?? null);
                              if (vt.matching_isos.length > 0) {
                                setCopyIsoToVentoy(false);
                              }
                            }}
                            className={`px-2.5 py-1 rounded-md border text-xs font-mono inline-flex items-center gap-1.5 transition cursor-pointer ${
                              isSel
                                ? "bg-emerald-500/15 border-emerald-500/50 text-emerald-200"
                                : "bg-surface-3 hover:bg-[#1b1f27] border-white/[0.08] text-zinc-300"
                            }`}
                          >
                            <Usb className="w-3 h-3 text-emerald-400 shrink-0" />
                            <span>
                              {vt.root_path} ({vt.volume_label} ·{" "}
                              {formatSize(vt.free_bytes)})
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </div>
                )}

                <div className="flex gap-2">
                  <input
                    id="gfl-input-output-path"
                    type="text"
                    aria-label={t.step4.outputPathLabel}
                    value={outputPath}
                    onChange={(e) => setOutputPath(e.target.value)}
                    placeholder={
                      output.mode === "ventoy_bundle"
                        ? hostFlashCaps.ventoyRootPlaceholder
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

                {output.mode === "ventoy_bundle" && (
                  <div className="rounded-md bg-surface-3 border border-white/[0.07] p-2.5 space-y-2 text-xs">
                    {!copyIsoToVentoy &&
                    (ventoyImagePath ||
                      (activeVentoyTarget &&
                        activeVentoyTarget.matching_isos.length > 0)) ? (
                      <div className="flex flex-wrap items-center justify-between gap-2 text-emerald-300">
                        <span className="inline-flex items-center gap-1.5">
                          <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                          <span>
                            {t.flashExtras.ventoyMatchedIso}{" "}
                            <code className="font-mono text-zinc-100">
                              {ventoyImagePath ??
                                activeVentoyTarget?.matching_isos[0]}
                            </code>
                          </span>
                        </span>
                        {activeVentoyTarget &&
                          activeVentoyTarget.matching_isos.length > 1 && (
                            <select
                              value={
                                ventoyImagePath ??
                                activeVentoyTarget.matching_isos[0]
                              }
                              onChange={(e) =>
                                setVentoyImagePath(e.target.value)
                              }
                              className="h-7 rounded bg-surface-2 border border-white/[0.1] px-2 font-mono text-[11px] text-zinc-200"
                            >
                              {activeVentoyTarget.matching_isos.map((iso) => (
                                <option key={iso} value={iso}>
                                  {iso}
                                </option>
                              ))}
                            </select>
                          )}
                      </div>
                    ) : !copyIsoToVentoy ? (
                      <div className="text-zinc-400">
                        {t.flashExtras.ventoyNoIsoFound}
                      </div>
                    ) : null}

                    <button
                      type="button"
                      role="checkbox"
                      aria-checked={copyIsoToVentoy}
                      onClick={() => setCopyIsoToVentoy(!copyIsoToVentoy)}
                      className="inline-flex items-center gap-2 text-xs text-zinc-200 cursor-pointer"
                    >
                      <span
                        className={`w-3.5 h-3.5 rounded flex items-center justify-center border shrink-0 ${
                          copyIsoToVentoy
                            ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                            : "bg-surface-2 border-zinc-600 text-transparent"
                        }`}
                      >
                        <Check className="w-2.5 h-2.5 stroke-[3]" />
                      </span>
                      <span>{t.flashExtras.ventoyCopyIsoLabel}</span>
                    </button>

                    {copyIsoToVentoy && (
                      <div className="text-[11px] text-zinc-400 pl-5">
                        {t.flashExtras.ventoyArchiveIsoTip}
                      </div>
                    )}

                    <div className="pt-1.5 border-t border-white/[0.06] space-y-1.5">
                      <div className="text-[11px] text-zinc-300 leading-relaxed">
                        {t.flashExtras.ventoyCoexistHint}
                      </div>
                      {activeVentoyTarget?.existing_templates &&
                        activeVentoyTarget.existing_templates.length > 0 && (
                          <div className="space-y-1.5">
                            <div className="text-[11px] text-emerald-300 font-mono">
                              {t.flashExtras.ventoyExistingCountPrefix}{" "}
                              {activeVentoyTarget.existing_templates.length} (
                              {activeVentoyTarget.existing_templates
                                .map((p) => p.split("/").pop())
                                .join(", ")}
                              )
                            </div>
                            <button
                              type="button"
                              role="checkbox"
                              aria-checked={replaceVentoyTemplates}
                              onClick={() =>
                                setReplaceVentoyTemplates(!replaceVentoyTemplates)
                              }
                              className="inline-flex items-center gap-2 text-xs text-zinc-300 cursor-pointer"
                            >
                              <span
                                className={`w-3.5 h-3.5 rounded flex items-center justify-center border shrink-0 ${
                                  replaceVentoyTemplates
                                    ? "bg-amber-500 border-amber-500 text-zinc-950"
                                    : "bg-surface-2 border-zinc-600 text-transparent"
                                }`}
                              >
                                <Check className="w-2.5 h-2.5 stroke-[3]" />
                              </span>
                              <span>{t.flashExtras.ventoyReplaceLabel}</span>
                            </button>
                          </div>
                        )}
                    </div>
                  </div>
                )}
              </section>
            )
          )}
        </div>
      </fieldset>

      {/* Signature Moment #1B: 5-Stage Pipeline Telemetry Console */}
      <section className="rounded-lg bg-surface-3 border border-white/[0.09] p-4 space-y-3.5">
        {/* 5-Stage Pipeline Stepper */}
        <div className="grid grid-cols-2 sm:grid-cols-5 gap-1.5">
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
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-xs font-mono text-zinc-200 truncate select-text">
                {progressInfo ? progressInfo.label : t.step4.idleHint}
              </span>
              {progressInfo?.telemetry && building && (
                <span className="text-[11px] font-mono tabular-nums px-2 py-0.5 rounded bg-emerald-500/15 border border-emerald-500/30 text-emerald-300 shrink-0">
                  {progressInfo.telemetry}
                </span>
              )}
            </div>
            {isPhysicalUsbRawWriting ? (
              <div className="text-[11px] font-mono text-amber-300">
                {t.flashExtras.rawWriteLockHint}
              </div>
            ) : (
              verifiedSha && (
                <div className="text-[11px] font-mono tabular-nums text-zinc-500 select-text">
                  SHA-256: {verifiedSha.slice(0, 16)}…{verifiedSha.slice(-8)}
                </div>
              )
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2 w-full sm:w-auto sm:shrink-0">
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

            {canCancelActiveBuild && (
              <button
                type="button"
                onClick={() => void cancelActiveBuild()}
                disabled={cancellingBuild}
                className="h-9 px-3 rounded-md bg-surface-2 hover:bg-rose-500/15 disabled:opacity-40 border border-rose-500/40 inline-flex items-center gap-1.5 text-xs font-medium text-rose-200 transition cursor-pointer"
              >
                <Square className="w-3 h-3 fill-current" />
                <span>
                  {cancellingBuild
                    ? t.flashExtras.cancellingBuildBtn
                    : t.flashExtras.cancelBuildBtn}
                </span>
              </button>
            )}

            <button
              type="button"
              onClick={handlePrimaryStartClick}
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
          <div className="rounded-lg bg-emerald-500/[0.07] border border-emerald-500/40 p-4 space-y-3.5 select-text">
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

            {/* Anti-"Windows Format Disk" Warning Banner for Physical UEFI USB */}
            {buildResult.mode === "usb_uefi" && hostFlashCaps.showWindowsFormatPopupWarning && (
              <div className="rounded-md bg-amber-500/[0.11] border border-amber-500/45 p-3 space-y-1">
                <div className="flex items-start gap-2 text-xs font-semibold text-amber-200">
                  <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
                  <span>{t.flashExtras.antiFormatTitle}</span>
                </div>
                <p className="text-xs text-zinc-200 leading-relaxed pl-6">
                  {t.flashExtras.antiFormatBody}
                </p>
              </div>
            )}

            <p className="text-xs text-zinc-300 leading-relaxed">
              {buildResult.mode === "usb_uefi"
                ? t.step4.nextBootGuide
                : t.step4.nextFileGuide[buildResult.mode]}
            </p>

            {(buildResult.mode === "usb_uefi" ||
              buildResult.mode === "ventoy_bundle") &&
              hostFlashCaps.showWindowsShiftRestartTip && (
              <p className="text-xs text-emerald-200/90 leading-relaxed">
                {t.flashExtras.shiftRestartTip}
              </p>
            )}

            {/* Offline Reboot & BIOS QR Cheat-Sheet Card (Zero Secrets) */}
            {cheatSheetQr && (
              <div className="rounded-md bg-surface-2 border border-white/[0.1] p-3 flex flex-col sm:flex-row items-start sm:items-center gap-3.5">
                <div className="p-1.5 rounded-md bg-white shrink-0">
                  <svg
                    viewBox={`0 0 ${cheatSheetQr.viewBoxSize} ${cheatSheetQr.viewBoxSize}`}
                    width={92}
                    height={92}
                    shapeRendering="crispEdges"
                    role="img"
                    aria-label={t.flashExtras.cheatSheetTitle}
                  >
                    <rect
                      width={cheatSheetQr.viewBoxSize}
                      height={cheatSheetQr.viewBoxSize}
                      fill="#ffffff"
                    />
                    <path d={cheatSheetQr.pathD} fill="#09090b" />
                  </svg>
                </div>

                <div className="min-w-0 flex-1 space-y-2">
                  <div>
                    <div className="flex items-center gap-1.5 text-xs font-semibold text-zinc-100">
                      <QrCode className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                      <span>{t.flashExtras.cheatSheetTitle}</span>
                    </div>
                    <p className="text-[11px] text-zinc-400 mt-0.5">
                      {t.flashExtras.cheatSheetSubtitle}
                    </p>
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5 text-xs">
                    <div className="rounded bg-surface-3 px-2.5 py-1.5 border border-white/[0.06]">
                      <div className="text-[10px] text-zinc-400">
                        {t.flashExtras.cheatSheetBootKeyLabel}
                      </div>
                      <div className="font-mono font-semibold text-emerald-300 truncate">
                        {bootKeySummary}
                      </div>
                    </div>

                    <div className="rounded bg-surface-3 px-2.5 py-1.5 border border-white/[0.06]">
                      <div className="text-[10px] text-zinc-400">
                        {t.flashExtras.cheatSheetAccountLabel}
                      </div>
                      <div className="font-mono font-semibold text-zinc-100 truncate">
                        {username.trim() || "linux"}@
                        {hostname.trim() || "linux-pc"}
                      </div>
                    </div>

                    <div className="rounded bg-surface-3 px-2.5 py-1.5 border border-white/[0.06]">
                      <div className="text-[10px] text-zinc-400">
                        {t.flashExtras.cheatSheetEntryLabel}
                      </div>
                      <div className="font-mono text-zinc-200 truncate">
                        {isArmed
                          ? "Full Unattended Wipe"
                          : "Safe Preconfigured Install"}
                      </div>
                    </div>

                    <div className="rounded bg-surface-3 px-2.5 py-1.5 border border-white/[0.06]">
                      <div className="text-[10px] text-zinc-400">
                        {t.flashExtras.cheatSheetDiskTipLabel}
                      </div>
                      <div className="text-zinc-200 leading-snug break-words">
                        {getInstallerDiskStepGuidance(
                          distroId,
                          safetyMode,
                          uiLang,
                        )}
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            )}
          </div>
        )}
      </section>

        </>
      )}

      {/* Physical USB Erase Confirmation Modal */}
      {usbEraseModalOpen && selectedUsbDisk && (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={usbEraseTitleId}
          className="fixed inset-0 z-50 bg-black/75 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div className="max-w-md w-full rounded-xl bg-surface-elevated border border-amber-500/45 p-5 space-y-3.5 shadow-2xl">
            <div className="flex items-center gap-2 text-amber-300 font-semibold text-[15px]">
              <Usb className="w-5 h-5 shrink-0" />
              <h3 id={usbEraseTitleId}>{t.flashExtras.usbEraseModalTitle}</h3>
            </div>

            <div className="rounded-md bg-surface-3 border border-white/[0.08] p-3 space-y-1.5 text-xs">
              <div className="flex items-center justify-between gap-2">
                <span className="font-semibold text-zinc-100">
                  {selectedUsbDisk.model}
                </span>
                <span className="font-mono tabular-nums font-semibold text-amber-300">
                  {formatSize(selectedUsbDisk.size_bytes)}
                </span>
              </div>
              <div className="text-[11px] text-zinc-400 font-mono">
                {selectedUsbDisk.disk_id}
                {selectedUsbDisk.serial
                  ? ` · SN:${selectedUsbDisk.serial}`
                  : ""}
              </div>
              <div className="pt-1 border-t border-white/[0.06] text-[11px] text-emerald-300 font-medium">
                → {currentDistro?.name ?? distroId}
              </div>
            </div>

            <p className="text-xs text-zinc-300 leading-relaxed">
              {t.flashExtras.usbEraseModalBody}
            </p>

            <div className="flex justify-end gap-2 pt-1">
              <button
                type="button"
                onClick={() => setUsbEraseModalOpen(false)}
                className="h-8 px-3.5 rounded-md text-xs font-medium bg-surface-2 hover:bg-[#22262e] border border-white/[0.08] text-zinc-200 cursor-pointer"
              >
                {t.step4.cancel}
              </button>
              <button
                type="button"
                onClick={() => {
                  setUsbEraseModalOpen(false);
                  void startBuild();
                }}
                className={`h-8 px-3.5 rounded-md text-xs font-semibold cursor-pointer ${
                  isArmed
                    ? "bg-rose-500 hover:bg-rose-400 text-white"
                    : "bg-emerald-500 hover:bg-emerald-400 text-zinc-950"
                }`}
              >
                {t.flashExtras.usbEraseConfirmBtn}
              </button>
            </div>
          </div>
        </div>
      )}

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


function WebWorkshopHandoffPanel({
  catalog,
  distroId,
  distroName,
  includeLiveEntry,
  setIncludeLiveEntry,
  localization,
  experience,
  software,
  recipeTitle,
  displayName,
  username,
  setUsername,
  plainPassword,
  setPlainPassword,
  hostname,
  autoLogin,
  webCopiedKind,
  setWebCopiedKind,
  t,
}: {
  catalog: import("../types/gfl").RemoteCatalog | null;
  distroId: string;
  distroName: string;
  includeLiveEntry: boolean;
  setIncludeLiveEntry: (v: boolean) => void;
  localization: import("../types/gfl").LocalizationConfig;
  experience: import("../types/gfl").ExperienceConfig;
  software: import("../types/gfl").SoftwareSelection;
  recipeTitle?: string;
  displayName: string;
  username: string;
  setUsername: (u: string) => void;
  plainPassword: string;
  setPlainPassword: (p: string) => void;
  hostname: string;
  autoLogin: boolean;
  webCopiedKind: "pcDownload" | "mobileLink" | "link" | "cli" | null;
  setWebCopiedKind: (
    v: "pcDownload" | "mobileLink" | "link" | "cli" | null,
  ) => void;
  t: Dictionary;
}) {
  const [buildingZip, setBuildingZip] = useState(false);
  const [zipError, setZipError] = useState<string | null>(null);
  const [lastZipInfo, setLastZipInfo] = useState<{
    filename: string;
    isoFilename: string;
  } | null>(null);

  const regionProfile = localization.region_profile;
  const recipe = {
    schema_version: 1,
    ...(recipeTitle ? { name: recipeTitle } : {}),
    distro_id: distroId,
    include_live_entry: includeLiveEntry,
    region_profile: regionProfile,
    experience,
    software,
  };

  const handleDownloadVentoyZip = async () => {
    if (!catalog || buildingZip || typeof document === "undefined") return;
    setZipError(null);
    setBuildingZip(true);
    try {
      const built = await buildBrowserVentoyBundleZip({
        catalog,
        distroId,
        includeLiveEntry,
        displayName,
        username,
        plainPassword,
        hostname,
        autoLogin,
        localization,
        experience,
        software,
        recipeName: recipeTitle ?? null,
      });
      const blob = new Blob([built.zipBytes as unknown as BlobPart], {
        type: "application/zip",
      });
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = built.filename;
      document.body.appendChild(link);
      link.click();
      document.body.removeChild(link);
      window.setTimeout(() => URL.revokeObjectURL(url), 1500);
      setLastZipInfo({
        filename: built.filename,
        isoFilename: built.isoFilename,
      });
    } catch (err: unknown) {
      setZipError(err instanceof Error ? err.message : String(err));
    } finally {
      setBuildingZip(false);
    }
  };
  const shareHash = encodeRecipeShareHash(recipe);
  const shareUrl =
    typeof window !== "undefined" && /^https?:$/i.test(window.location.protocol)
      ? `${window.location.origin}${window.location.pathname}${shareHash}`
      : `https://beingnoability.github.io/GoForLinux/${shareHash}`;
  const deepLink = encodeRecipeDeepLink(recipe);
  const cliSnippet = buildCliInitSnippet(shareUrl, username);

  const handleDownloadRecipeJson = () => {
    if (typeof document === "undefined") return;
    const json = serializeRecipeJson(recipe);
    const blob = new Blob([json], { type: "application/json;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = makeSafeRecipeFilename(recipeTitle ?? "", distroId);
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  return (
    <div className="space-y-4">
      {/* Safe Disk Policy Summary (Always enforced on shared recipes) */}
      <section className="rounded-lg p-3.5 border bg-surface-2 border-emerald-500/30 space-y-2.5">
        <div className="flex items-start gap-2.5">
          <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
          <div className="space-y-1 min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 border border-emerald-500/30">
                {t.flashExtras.armingSafeBadge}
              </span>
              <span className="text-[13px] font-semibold text-zinc-100">
                {t.step4.safeModeTitle}
              </span>
            </div>
            <p className="text-xs text-zinc-300 leading-relaxed">
              {t.flashExtras.armingSafeSummary}
            </p>
          </div>
        </div>

        <div className="pt-2 border-t border-white/[0.07]">
          <button
            type="button"
            role="checkbox"
            aria-checked={includeLiveEntry}
            onClick={() => setIncludeLiveEntry(!includeLiveEntry)}
            className="text-left inline-flex items-start gap-2 text-xs text-zinc-300 cursor-pointer"
          >
            <span
              className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                includeLiveEntry
                  ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                  : "bg-surface-3 border-zinc-600 text-transparent"
              }`}
            >
              <Check className="w-3 h-3 stroke-[2.75]" />
            </span>
            <span className="leading-snug">{t.step4.includeLive}</span>
          </button>
        </div>
      </section>

      {/* Honest Device-Aware Web Recipe Handoff Card */}
      <section className="rounded-lg bg-surface-2 border border-emerald-500/40 p-4 sm:p-5 space-y-4">
        <div className="space-y-1.5">
          <div className="flex flex-wrap items-center gap-2">
            <Rocket className="w-4 h-4 text-emerald-400 shrink-0" />
            <h2 className="text-[14.5px] font-semibold text-zinc-100">
              {t.flashExtras.webHandoffTitle}
            </h2>
          </div>
          <p className="text-xs text-zinc-300 leading-relaxed">
            {t.flashExtras.webHandoffBody}
          </p>
        </div>

        {/* Mobile Primary CTA (< md) */}
        <div className="md:hidden">
          <button
            type="button"
            onClick={() => {
              void copyTextToClipboard(shareUrl);
              setWebCopiedKind("mobileLink");
              window.setTimeout(() => setWebCopiedKind(null), 2400);
            }}
            className="w-full h-10 px-4 rounded-md bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-semibold text-xs inline-flex items-center justify-center gap-2 transition cursor-pointer"
          >
            {webCopiedKind === "mobileLink" ? (
              <>
                <Check className="w-4 h-4 shrink-0" />
                <span>{t.flashExtras.webMobileCopiedLink}</span>
              </>
            ) : (
              <>
                <Copy className="w-4 h-4 shrink-0" />
                <span>{t.flashExtras.webMobileCopyLinkBtn}</span>
              </>
            )}
          </button>
        </div>

        {/* Desktop Primary CTA (>= md) */}
        <div className="hidden md:flex flex-wrap items-center gap-2.5">
          <a
            href="https://github.com/BeingNoAbility/GoForLinux/releases/latest"
            target="_blank"
            rel="noopener noreferrer"
            onClick={() => {
              void copyTextToClipboard(shareUrl);
              setWebCopiedKind("pcDownload");
              window.setTimeout(() => setWebCopiedKind(null), 2800);
            }}
            className="h-10 px-4 rounded-md bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-semibold text-[13px] inline-flex items-center gap-2 transition"
          >
            {webCopiedKind === "pcDownload" ? (
              <>
                <Check className="w-4 h-4" />
                <span>{t.flashExtras.webCopiedAndDownloading}</span>
              </>
            ) : (
              <>
                <Download className="w-4 h-4" />
                <span>{t.flashExtras.webCopyAndDownloadBtn}</span>
              </>
            )}
          </a>

          <a
            href={deepLink}
            className="h-10 px-3.5 rounded-md bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.12] text-zinc-100 font-medium text-xs inline-flex items-center gap-1.5 transition"
          >
            <Rocket className="w-3.5 h-3.5 text-emerald-400" />
            <span>{t.recipes.openInDesktopBtn}</span>
          </a>
        </div>

        {/* Universal Secondary Export Actions (.gfl.json / #r= Link / Headless CLI) */}
        <div className="flex flex-wrap items-center gap-2 pt-1">
          <button
            type="button"
            onClick={handleDownloadRecipeJson}
            className="h-8 px-3 rounded-md bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.1] text-xs text-zinc-200 inline-flex items-center gap-1.5 transition cursor-pointer"
          >
            <Download className="w-3.5 h-3.5 text-emerald-400" />
            <span>
              {t.recipes.downloadJson} ({distroName.split(" ")[0]})
            </span>
          </button>

          <button
            type="button"
            onClick={() => {
              void copyTextToClipboard(shareUrl);
              setWebCopiedKind("link");
              window.setTimeout(() => setWebCopiedKind(null), 2000);
            }}
            className="h-8 px-3 rounded-md bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.1] text-xs text-zinc-200 inline-flex items-center gap-1.5 transition cursor-pointer"
          >
            {webCopiedKind === "link" ? (
              <>
                <Check className="w-3.5 h-3.5 text-emerald-400" />
                <span>{t.recipes.copiedShareLink}</span>
              </>
            ) : (
              <>
                <Copy className="w-3.5 h-3.5 text-zinc-400" />
                <span>{t.recipes.copyShareLink}</span>
              </>
            )}
          </button>

          <button
            type="button"
            onClick={() => {
              void copyTextToClipboard(cliSnippet);
              setWebCopiedKind("cli");
              window.setTimeout(() => setWebCopiedKind(null), 2000);
            }}
            className="h-8 px-3 rounded-md bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.1] text-xs text-zinc-200 inline-flex items-center gap-1.5 transition cursor-pointer"
          >
            {webCopiedKind === "cli" ? (
              <>
                <Check className="w-3.5 h-3.5 text-emerald-400" />
                <span>{t.recipes.copiedCliCmd}</span>
              </>
            ) : (
              <>
                <Terminal className="w-3.5 h-3.5 text-zinc-400" />
                <span>{t.recipes.copyCliCmd}</span>
              </>
            )}
          </button>
        </div>

        <p className="text-[11.5px] text-zinc-400 leading-relaxed pt-2 border-t border-white/[0.07] select-text">
          {t.flashExtras.webDownloadGuideNote}
        </p>
      </section>

      {/* Pure-Frontend Offline Ventoy-Bundle.zip Generator (Linux / macOS / Existing Ventoy Stick) */}
      {catalog && (
        <section className="rounded-lg bg-surface-2 border border-white/[0.1] p-4 sm:p-5 space-y-3.5">
          <div className="space-y-1">
            <div className="flex items-center gap-2">
              <Usb className="w-4 h-4 text-emerald-400 shrink-0" />
              <h2 className="text-[13.5px] sm:text-[14px] font-semibold text-zinc-100">
                {t.flashExtras.webVentoyZipTitle}
              </h2>
            </div>
            <p className="text-xs text-zinc-300 leading-relaxed">
              {t.flashExtras.webVentoyZipBody}
            </p>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            <input
              type="text"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              placeholder={t.flashExtras.webVentoyUsernamePlaceholder}
              aria-label={t.flashExtras.webVentoyUsernamePlaceholder}
              className="h-9 rounded-md bg-surface-3 border border-white/[0.12] px-3 text-xs font-mono text-zinc-100 select-text"
            />
            <input
              type="password"
              value={plainPassword}
              onChange={(e) => setPlainPassword(e.target.value)}
              placeholder={t.flashExtras.webVentoyPasswordPlaceholder}
              aria-label={t.flashExtras.webVentoyPasswordPlaceholder}
              className="h-9 rounded-md bg-surface-3 border border-white/[0.12] px-3 text-xs text-zinc-100 select-text"
            />
          </div>

          <div className="flex flex-wrap items-center gap-2.5">
            <button
              type="button"
              disabled={buildingZip || [...plainPassword].length < 4}
              onClick={() => void handleDownloadVentoyZip()}
              className="h-9 px-4 rounded-md bg-emerald-500/15 hover:bg-emerald-500/25 disabled:opacity-45 border border-emerald-500/45 text-emerald-200 font-semibold text-xs inline-flex items-center gap-2 transition cursor-pointer disabled:cursor-not-allowed"
            >
              <Download className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
              <span>
                {buildingZip
                  ? t.flashExtras.webVentoyBuildingBtn
                  : t.flashExtras.webVentoyDownloadBtn}
              </span>
            </button>
          </div>

          {zipError && (
            <div className="rounded-md bg-rose-500/[0.08] border border-rose-500/35 px-3 py-2 text-xs text-rose-200">
              {zipError}
            </div>
          )}

          {lastZipInfo && (
            <div className="rounded-md bg-emerald-500/[0.08] border border-emerald-500/30 px-3 py-2.5 space-y-1 text-xs">
              <div className="font-mono font-semibold text-emerald-300 break-all">
                {t.flashExtras.webVentoyReadyPrefix} {lastZipInfo.filename}
              </div>
              <div className="text-zinc-300 leading-relaxed">
                {t.flashExtras.webVentoyUnzipHint} (
                <code className="font-mono text-zinc-100">
                  /ISO/{lastZipInfo.isoFilename}
                </code>
                )
              </div>
            </div>
          )}
        </section>
      )}
    </div>
  );
}
