import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  Check,
  CheckCircle2,
  Copy,
  ExternalLink,
  Gauge,
  HardDrive,
  Info,
  Lock,
  RefreshCw,
  Rocket,
  ShieldAlert,
  ShieldCheck,
  Square,
  TerminalSquare,
  Usb,
  Zap,
} from "lucide-react";
import { translateBackendError } from "../lib/errorTranslator";
import { gflApi } from "../lib/ipc";
import {
  MIN_LINUX_TO_GO_DISK_BYTES,
  formatDiskVolumesSummary,
  getHostFlashUiCapabilities,
} from "../lib/validation";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import type { UsbLayout } from "../types/gfl";
import { copyTextToClipboard } from "./RecipeModal";
import { EmergencyQrCheatSheetCard } from "./flash/EmergencyQrCheatSheetCard";
import { FileOutputCard } from "./flash/FileOutputCard";
import { IsoSourceCard } from "./flash/IsoSourceCard";
import {
  FLASH_DUALBOOT_ADVISORIES,
  FOUR_GIB,
  formatSize,
  summarizeEvent,
} from "./flash/PartitionBlueprints";
import { UsbTargetCard } from "./flash/UsbTargetCard";
import { WebWorkshopHandoffPanel } from "./flash/WebWorkshopHandoffPanel";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { TextInput } from "./ui/Field";
import { announceStatus } from "./ui/LiveRegion";
import { Modal } from "./ui/Modal";
import { StatusIndicator } from "./ui/StatusIndicator";

const VMD_SAFEBOOT_CMD = "bcdedit /set {current} safeboot minimal";

export function PanelFlash() {
  const {
    isTauri,
    uiLang,
    t,
    catalog,
    hostInfo,
    hostPreflight,
    refreshingPreflight,
    refreshHostPreflight,
  } = useEnvironment();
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
    isoCache,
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
    inspectLocalIso,
    invalidateIsoInspection,
    togoInspection,
    inspectingToGo,
    togoInspectError,
    inspectLocalToGoImage,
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

  const wipeTitleId = useId();
  const usbEraseTitleId = useId();
  const wipeInputRef = useRef<HTMLInputElement | null>(null);

  const [wipeModalOpen, setWipeModalOpen] = useState(false);
  const [wipeConfirmText, setWipeConfirmText] = useState("");
  const [usbEraseModalOpen, setUsbEraseModalOpen] = useState(false);
  const [checkedAdvisories, setCheckedAdvisories] = useState<
    Record<string, boolean>
  >({});
  const [vmdCopied, setVmdCopied] = useState(false);
  const [diskMgmtError, setDiskMgmtError] = useState<string | null>(null);
  const [webCopiedKind, setWebCopiedKind] = useState<
    "pcDownload" | "mobileLink" | "link" | "cli" | null
  >(null);

  const isToGo = output.mode === "linux_to_go";
  const isVmSeed = output.mode === "vm_seed";
  const supportsLiveEntry =
    output.mode === "usb_uefi" || output.mode === "virtual_usb_image";
  const isPhysicalUsbMode =
    output.mode === "usb_uefi" || output.mode === "linux_to_go";
  const needsIso =
    output.mode === "usb_uefi" ||
    output.mode === "virtual_usb_image" ||
    (output.mode === "ventoy_bundle" && copyIsoToVentoy);
  const needsOutputPath = !isPhysicalUsbMode;
  const selectedUsbDisk = usbDisks.find(
    (d) => d.disk_id === output.target_disk_id,
  );
  const currentDistro =
    catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0];
  const currentToGoSpec = currentDistro?.togo ?? null;

  const hostFlashCaps = useMemo(
    () =>
      getHostFlashUiCapabilities(
        hostInfo?.host_os,
        isTauri,
        isToGo && currentToGoSpec
          ? currentToGoSpec.filename
          : (currentDistro?.iso.filename ?? "ubuntu-26.04.1-desktop-amd64.iso"),
      ),
    [
      currentDistro?.iso.filename,
      currentToGoSpec,
      hostInfo?.host_os,
      isTauri,
      isToGo,
    ],
  );

  const cachedImageEntry = useMemo(() => {
    if (!isoCache) return null;
    const expectedFilename = isToGo
      ? currentToGoSpec?.filename
      : currentDistro?.iso.filename;
    const fullMatch = isoCache.entries.find(
      (e) =>
        !e.is_partial &&
        ((!isToGo && e.distro_id === distroId) ||
          (expectedFilename && e.filename === expectedFilename)),
    );
    if (fullMatch) return fullMatch;
    return (
      isoCache.entries.find(
        (e) =>
          (!isToGo && e.distro_id === distroId) ||
          (expectedFilename && e.filename === `${expectedFilename}.part`),
      ) ?? null
    );
  }, [
    currentDistro?.iso.filename,
    currentToGoSpec?.filename,
    distroId,
    isToGo,
    isoCache,
  ]);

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

  // Never auto-select fixed disks, only switch between already-listed removable drives if needed
  useEffect(() => {
    if (!isToGo || isBusy) return;
    if (
      selectedUsbDisk &&
      selectedUsbDisk.size_bytes < MIN_LINUX_TO_GO_DISK_BYTES
    ) {
      const qualifiedRemovable = usbDisks.find(
        (d) =>
          d.removable !== false && d.size_bytes >= MIN_LINUX_TO_GO_DISK_BYTES,
      );
      if (qualifiedRemovable) {
        setOutput({ target_disk_id: qualifiedRemovable.disk_id });
      }
    }
  }, [isBusy, isToGo, selectedUsbDisk, setOutput, usbDisks]);

  useEffect(() => {
    if (buildResult && !building) {
      announceStatus(t.step4.doneTitle, "polite");
    }
  }, [buildResult, building, t.step4.doneTitle]);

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

  const handleBrowseIso = async () => {
    if (isBusy) return;
    const picked = await gflApi.pickIsoFile();
    if (picked) {
      setOutput({ iso_source: { kind: "local", local_path: picked } });
      await inspectLocalIso(picked, false);
    }
  };

  const handleBrowseToGoImage = async () => {
    if (isBusy) return;
    const picked = await gflApi.pickToGoImageFile();
    if (picked) {
      setOutput({ iso_source: { kind: "local", local_path: picked } });
      await inspectLocalToGoImage(picked, false);
    }
  };

  const handleInspectIso = async () => {
    const p = output.iso_source.local_path?.trim();
    if (!p || isBusy) return;
    await inspectLocalIso(p, true);
  };

  const handleInspectToGoImage = async () => {
    const p = output.iso_source.local_path?.trim();
    if (!p || isBusy) return;
    await inspectLocalToGoImage(p, true);
  };

  const handleBrowseDestination = async () => {
    if (isBusy) return;
    if (output.mode === "ventoy_bundle") {
      const dir = await gflApi.pickDirectory();
      if (dir) {
        setOutputPath(dir);
        await refreshVentoyTargets(dir);
        await refreshVentoyRecipes(dir);
      }
    } else if (output.mode === "vm_seed") {
      const p = await gflApi.pickSavePath(`${distroId}-seed.iso`, "iso");
      if (p) setOutputPath(p);
    } else if (output.mode === "virtual_usb_image") {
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

  const needsToGoBenchFirst = Boolean(
    isToGo &&
      readiness.canBuild &&
      selectedUsbDisk &&
      selectedUsbDisk.size_bytes >= MIN_LINUX_TO_GO_DISK_BYTES &&
      !usbBenchmarks[selectedUsbDisk.disk_id],
  );

  const handlePrimaryStartClick = () => {
    if (isBusy) return;
    if (!readiness.canBuild) {
      void startBuild();
      return;
    }
    if (needsToGoBenchFirst && selectedUsbDisk) {
      void runUsbBenchmark(selectedUsbDisk.disk_id);
      return;
    }
    if (isPhysicalUsbMode && selectedUsbDisk) {
      setUsbEraseModalOpen(true);
      return;
    }
    void startBuild();
  };

  const lastEvent = pipelineEvents[pipelineEvents.length - 1];
  const progressInfo = lastEvent ? summarizeEvent(lastEvent, t) : null;
  const monotonicPct = buildResult
    ? 100
    : Math.max(maxProgressPct, progressInfo?.pct ?? 0);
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
    (isToGo ? togoInspection?.sha256 : isoInspection?.sha256) ??
    (isToGo ? currentToGoSpec?.sha256 : currentDistro?.iso.sha256) ??
    null;

  const isArmed = !isToGo && safetyMode === "full_wipe_unattended";
  const selectedUsbIsFixed = selectedUsbDisk?.removable === false;

  const stages = [
    t.flashExtras.stages.payload,
    t.flashExtras.stages.download,
    t.flashExtras.stages.verify,
    t.flashExtras.stages.partition,
    t.flashExtras.stages.write,
  ];

  const usbEraseConfirmModal = (
    /* Physical USB / Portable SSD Erase Confirmation Modal (NEVER green confirm button!) */
    <Modal
      open={Boolean(usbEraseModalOpen && selectedUsbDisk)}
      onClose={() => setUsbEraseModalOpen(false)}
      labelledBy={usbEraseTitleId}
      srTitle={
        isToGo
          ? t.flashExtras.linuxToGo.eraseModalTitle
          : t.flashExtras.usbEraseModalTitle
      }
    >
      {selectedUsbDisk && (
        <div
          className={`rounded-2xl bg-surface-elevated border p-5 space-y-4 shadow-elevated ${
            isArmed || selectedUsbIsFixed
              ? "border-danger-solid"
              : "border-warning-border"
          }`}
        >
          <div
            className={`flex items-center gap-2 font-semibold text-[15px] ${
              isArmed || selectedUsbIsFixed
                ? "text-danger-fg"
                : "text-warning-fg"
            }`}
          >
            <Usb className="w-5 h-5 shrink-0" />
            <h3 id={usbEraseTitleId}>
              {isToGo
                ? t.flashExtras.linuxToGo.eraseModalTitle
                : t.flashExtras.usbEraseModalTitle}
            </h3>
          </div>

          <div className="rounded-xl bg-surface-well border border-border-subtle p-3.5 space-y-1.5 text-xs">
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold text-fg-primary">
                {selectedUsbDisk.model}
              </span>
              <span className="font-mono tabular-nums font-semibold text-warning-fg shrink-0">
                {formatSize(selectedUsbDisk.size_bytes)}
              </span>
            </div>
            {formatDiskVolumesSummary(selectedUsbDisk) && (
              <div className="font-medium text-accent-fg">
                {t.v05.flash.volumesPrefix}{" "}
                {formatDiskVolumesSummary(selectedUsbDisk)}
              </div>
            )}
            <div className="text-[11px] text-fg-muted font-mono">
              {selectedUsbDisk.disk_id}
              {selectedUsbDisk.serial
                ? ` · SN:${selectedUsbDisk.serial}`
                : ""}
            </div>
            <div className="pt-1.5 border-t border-border-subtle text-xs text-fg-secondary font-medium">
              → {currentDistro?.name ?? distroId}
              {isToGo ? ` (${t.v05.toGoBadge})` : ""}
            </div>
          </div>

          <p className="text-xs text-fg-secondary leading-relaxed">
            {isToGo
              ? t.flashExtras.linuxToGo.eraseModalBody
              : t.flashExtras.usbEraseModalBody}
          </p>

          {selectedUsbIsFixed && (
            <div className="rounded-lg bg-danger-soft border border-danger-border p-3 flex items-start gap-2 text-xs text-danger-fg leading-relaxed">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <span>{t.v05.flash.usbEraseWarningFixed}</span>
            </div>
          )}

          {isArmed && (
            <div className="rounded-lg bg-danger-soft border border-danger-border p-3 space-y-1 text-xs">
              <div className="font-semibold text-danger-fg flex items-center gap-1.5">
                <ShieldAlert className="w-4 h-4 shrink-0" />
                <span>{t.v05.flash.usbEraseArmedExtraTitle}</span>
              </div>
              <p className="text-fg-secondary leading-relaxed pl-5">
                {t.v05.flash.usbEraseArmedExtraBody}
              </p>
            </div>
          )}

          <div className="flex justify-end gap-2 pt-1">
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setUsbEraseModalOpen(false)}
            >
              {t.step4.cancel}
            </Button>
            <Button
              variant={isArmed || selectedUsbIsFixed ? "danger" : "warning"}
              size="md"
              onClick={() => {
                setUsbEraseModalOpen(false);
                void startBuild();
              }}
            >
              {t.flashExtras.usbEraseConfirmBtn}
            </Button>
          </div>
        </div>
      )}
    </Modal>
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

          <EmergencyQrCheatSheetCard
            distroId={distroId}
            distroName={currentDistro?.name ?? distroId}
            username={username}
            hostname={hostname}
            targetLocale={localization.locale}
            safetyMode={safetyMode}
            isLinuxToGo={buildResult.mode === "linux_to_go"}
            hostPreflight={hostPreflight}
            uiLang={uiLang}
            t={t}
          />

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

        <div className="grid grid-cols-2 @lg:grid-cols-4 gap-2 text-xs">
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
          <button
            type="button"
            role="checkbox"
            aria-checked={Boolean(output.bundle_offline_packages)}
            onClick={() =>
              setOutput({
                bundle_offline_packages: !Boolean(
                  output.bundle_offline_packages,
                ),
              })
            }
            className={`gfl-touch-target w-full text-left rounded-lg p-3 border flex items-start gap-2.5 transition cursor-pointer select-none ${
              output.bundle_offline_packages
                ? "bg-accent-soft border-accent-border"
                : "bg-surface-well hover:bg-surface-hover-soft border-border-subtle"
            }`}
          >
            <span
              className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                output.bundle_offline_packages
                  ? "bg-accent-solid border-accent-solid text-accent-on"
                  : "bg-surface-2 border-border-control text-transparent"
              }`}
            >
              <Check className="w-3 h-3 stroke-[2.75]" />
            </span>
            <div className="space-y-1 min-w-0">
              <div className="flex flex-wrap items-center gap-1.5 text-xs font-semibold text-fg-primary leading-snug">
                <span>{t.flashExtras.bundleOfflineTitle}</span>
                <span className="text-[10.5px] font-mono px-1.5 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
                  {t.flashExtras.bundleOfflineBadge}
                </span>
              </div>
              <p className="text-xs text-fg-muted leading-relaxed">
                {t.flashExtras.bundleOfflineDesc}
              </p>
            </div>
          </button>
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
            dualBootAdvisories.length > 0 && (
              <div className="space-y-2.5 pt-2 border-t border-border-subtle">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-xs font-semibold text-warning-fg flex items-center gap-1.5">
                    <AlertTriangle className="w-3.5 h-3.5" />
                    <span>{t.v05.flash.prepChecklistTitle}</span>
                  </span>
                  <Button
                    variant="secondary"
                    size="sm"
                    loading={refreshingPreflight}
                    onClick={() => void refreshHostPreflight()}
                    leftIcon={
                      !refreshingPreflight ? (
                        <RefreshCw className="w-3.5 h-3.5" />
                      ) : undefined
                    }
                  >
                    {refreshingPreflight
                      ? t.v05.flash.prepRecheckingBtn
                      : t.v05.flash.prepRecheckBtn}
                  </Button>
                </div>

                <div className="space-y-2">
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
                    const isChecked = Boolean(checkedAdvisories[adv.code]);
                    const showDiskMgmtBtn =
                      adv.code === "low_unallocated_disk_space" &&
                      hostFlashCaps.showWindowsDiskMgmtShortcut;
                    const showPowerCfgBtn =
                      adv.code === "fast_startup_enabled" &&
                      hostFlashCaps.showWindowsPowerCfgShortcut;
                    const isVmd = adv.code === "intel_rst_vmd_active";

                    return (
                      <div
                        key={adv.code}
                        className={`rounded-lg p-3 border text-xs space-y-2 ${
                          isChecked
                            ? "bg-surface-well border-accent-border opacity-80"
                            : isBlocker
                              ? "bg-danger-soft border-danger-border"
                              : "bg-warning-soft border-warning-border"
                        }`}
                      >
                        <div className="flex flex-col @md:flex-row @md:items-center justify-between gap-2">
                          <button
                            type="button"
                            role="checkbox"
                            aria-checked={isChecked}
                            onClick={() =>
                              setCheckedAdvisories((prev) => ({
                                ...prev,
                                [adv.code]: !prev[adv.code],
                              }))
                            }
                            className="text-left inline-flex items-start gap-2 font-semibold text-fg-primary cursor-pointer"
                          >
                            <span
                              className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                                isChecked
                                  ? "bg-accent-solid border-accent-solid text-accent-on"
                                  : "bg-surface-2 border-border-control text-transparent"
                              }`}
                            >
                              <Check className="w-3 h-3 stroke-[3]" />
                            </span>
                            <span className={isChecked ? "line-through text-fg-muted" : ""}>
                              {titleText}
                            </span>
                          </button>

                          <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                            {showDiskMgmtBtn && (
                              <Button
                                variant="secondary"
                                size="sm"
                                onClick={() => void handleOpenDiskMgmt()}
                                leftIcon={<ExternalLink className="w-3 h-3" />}
                              >
                                {t.flashExtras.openDiskMgmtBtn}
                              </Button>
                            )}
                            {showPowerCfgBtn && (
                              <Button
                                variant="secondary"
                                size="sm"
                                onClick={() => void handleOpenPowerCfg()}
                                leftIcon={<ExternalLink className="w-3 h-3" />}
                              >
                                {t.flashExtras.openPowerCfgBtn}
                              </Button>
                            )}
                          </div>
                        </div>

                        {detailText && (
                          <p className="text-fg-secondary leading-relaxed pl-6">
                            {detailText}
                          </p>
                        )}

                        {isVmd && (
                          <div className="ml-6 rounded-lg bg-surface-well border border-border-subtle p-3 space-y-2">
                            <div className="flex flex-wrap items-center justify-between gap-2">
                              <span className="font-semibold text-warning-fg">
                                {t.v05.flash.vmdGuideTitle}
                              </span>
                              <Button
                                variant="secondary"
                                size="sm"
                                onClick={() => {
                                  void copyTextToClipboard(VMD_SAFEBOOT_CMD);
                                  setVmdCopied(true);
                                  announceStatus(
                                    t.v05.flash.vmdCopiedCmd,
                                    "polite",
                                  );
                                  window.setTimeout(
                                    () => setVmdCopied(false),
                                    2000,
                                  );
                                }}
                                leftIcon={
                                  vmdCopied ? (
                                    <Check className="w-3 h-3 text-success-fg" />
                                  ) : (
                                    <Copy className="w-3 h-3" />
                                  )
                                }
                              >
                                {vmdCopied
                                  ? t.v05.flash.vmdCopiedCmd
                                  : t.v05.flash.vmdCopyCmdBtn}
                              </Button>
                            </div>
                            <ol className="space-y-1 text-fg-secondary leading-relaxed">
                              {t.v05.flash.vmdSteps.map((step) => (
                                <li key={step}>{step}</li>
                              ))}
                            </ol>
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>

                {diskMgmtError && (
                  <div className="text-xs text-danger-fg font-mono">
                    {diskMgmtError}
                  </div>
                )}
              </div>
            )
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
