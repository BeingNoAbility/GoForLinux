import { useEffect, useMemo, useState } from "react";
import { gflApi } from "../lib/ipc";
import {
  MIN_LINUX_TO_GO_DISK_BYTES,
  getHostFlashUiCapabilities,
} from "../lib/validation";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import type { UsbLayout } from "../types/gfl";
import { FOUR_GIB } from "../components/flash/PartitionBlueprints";
import { announceStatus } from "../components/ui/LiveRegion";

export function useFlashBuildController(doneAnnouncementText?: string) {
  const { isTauri, catalog, hostInfo, t } = useEnvironment();
  const {
    distroId,
    safetyMode,
    output,
    setOutput,
    outputPath,
    setOutputPath,
    copyIsoToVentoy,
    setGithubMirror,
    readiness,
  } = useIntentConfig();
  const {
    usbDisks,
    usbBenchmarks,
    runUsbBenchmark,
    isoCache,
    ventoyTargets,
    refreshVentoyTargets,
    refreshVentoyRecipes,
    isoInspection,
    inspectLocalIso,
    togoInspection,
    inspectLocalToGoImage,
  } = useDiagnostics();
  const {
    building,
    isBusy,
    pipelineEvents,
    buildResult,
    clearBuildFeedback,
    startBuild,
  } = useBuildPipeline();

  const [usbEraseModalOpen, setUsbEraseModalOpen] = useState(false);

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

  const selectedUsbDisk = useMemo(
    () => usbDisks.find((d) => d.disk_id === output.target_disk_id),
    [output.target_disk_id, usbDisks],
  );
  const selectedUsbIsFixed = selectedUsbDisk?.removable === false;

  const currentDistro = useMemo(
    () =>
      catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0],
    [catalog, distroId],
  );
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

  const activeVentoyTarget = useMemo(() => {
    const clean = outputPath.trim().replace(/[\\/]+$/, "").toLowerCase();
    return (
      ventoyTargets.find(
        (vt) =>
          vt.root_path.trim().replace(/[\\/]+$/, "").toLowerCase() === clean,
      ) ?? null
    );
  }, [outputPath, ventoyTargets]);

  // Auto-switch undersized removable USB to a qualifying removable >=32GB drive in To-Go mode
  // (never auto-selects fixed drives).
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

  const doneMsg = doneAnnouncementText ?? t.step4.doneTitle;
  useEffect(() => {
    if (buildResult && !building) {
      announceStatus(doneMsg, "polite");
    }
  }, [buildResult, building, doneMsg]);

  const isArmed = !isToGo && safetyMode === "full_wipe_unattended";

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

  const needsToGoBenchFirst = Boolean(
    isToGo &&
      readiness.canBuild &&
      selectedUsbDisk &&
      selectedUsbDisk.size_bytes >= MIN_LINUX_TO_GO_DISK_BYTES &&
      !usbBenchmarks[selectedUsbDisk.disk_id],
  );

  const verifiedSha = useMemo(
    () =>
      buildResult?.sha256_verified ??
      pipelineEvents
        .slice()
        .reverse()
        .find((e) => e.phase === "checksum_verified")?.sha256 ??
      (isToGo ? togoInspection?.sha256 : isoInspection?.sha256) ??
      (isToGo ? currentToGoSpec?.sha256 : currentDistro?.iso.sha256) ??
      null,
    [
      buildResult?.sha256_verified,
      currentDistro?.iso.sha256,
      currentToGoSpec?.sha256,
      isToGo,
      isoInspection?.sha256,
      pipelineEvents,
      togoInspection?.sha256,
    ],
  );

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

  const handleQuickGithubMirrorRetry = (preset: string) => {
    setGithubMirror(preset);
    clearBuildFeedback();
    if (!readiness.canBuild) return;
    if (needsToGoBenchFirst && selectedUsbDisk) {
      void runUsbBenchmark(selectedUsbDisk.disk_id);
    } else if (isPhysicalUsbMode && selectedUsbDisk) {
      setUsbEraseModalOpen(true);
    } else {
      void startBuild();
    }
  };

  return {
    isToGo,
    isVmSeed,
    supportsLiveEntry,
    isPhysicalUsbMode,
    needsIso,
    needsOutputPath,
    selectedUsbDisk,
    selectedUsbIsFixed,
    currentDistro,
    currentToGoSpec,
    hostFlashCaps,
    cachedImageEntry,
    activeVentoyTarget,
    expectedIsoBytes,
    effectiveUsbLayout,
    isArmed,
    needsToGoBenchFirst,
    verifiedSha,
    usbEraseModalOpen,
    setUsbEraseModalOpen,
    handleBrowseIso,
    handleBrowseToGoImage,
    handleInspectIso,
    handleInspectToGoImage,
    handleBrowseDestination,
    handlePrimaryStartClick,
    handleQuickGithubMirrorRetry,
  };
}
