import { useEffect, useId, useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  Database,
  Download,
  FileText,
  HardDrive,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import { translateBackendError } from "../lib/errorTranslator";
import { gflApi } from "../lib/ipc";
import { formatDiskVolumesSummary } from "../lib/validation";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import { useBuildStore } from "../stores/buildStore";
import type { DiagnosticLogInfo } from "../types/gfl";
import { copyTextToClipboard } from "./RecipeModal";
import { formatSize } from "./flash/PartitionBlueprints";
import { Button } from "./ui/Button";
import { Field, TextInput } from "./ui/Field";
import { announceStatus } from "./ui/LiveRegion";
import { Modal } from "./ui/Modal";
import { TabPanel, Tabs } from "./ui/Tabs";

export function ToolsModal({
  open,
  onClose,
  initialTab = "restore",
}: {
  open: boolean;
  onClose: () => void;
  initialTab?: "restore" | "cache" | "diagnostics";
}) {
  const { uiLang, t, activeUiMode } = useEnvironment();
  const { distroId, output, localization, useMirrors, githubMirror } =
    useIntentConfig();
  const {
    usbDisks,
    includeFixedUsb,
    setIncludeFixedUsb,
    refreshUsbDisks,
    isoCache,
    deleteCachedIsoFile,
    offlineCache,
    clearingOfflineCache,
    refreshIsoCache,
    refreshOfflineCache,
    clearOfflineCacheFiles,
  } = useDiagnostics();
  const {
    isBusy,
    restoringUsb,
    buildError,
    restoreUsbError,
    restoreUsbResult,
    clearRestoreUsbStatus,
    restoreSelectedUsb,
  } = useBuildPipeline();

  const titleId = useId();
  const [activeTab, setActiveTab] = useState<"restore" | "cache" | "diagnostics">(
    initialTab,
  );
  const [selectedDiskId, setSelectedDiskId] = useState<string>(
    () => output.target_disk_id ?? usbDisks[0]?.disk_id ?? "",
  );
  const [restoreLabel, setRestoreLabel] = useState("USB_DRIVE");
  const [confirmStep, setConfirmStep] = useState(false);
  const [diagInfo, setDiagInfo] = useState<DiagnosticLogInfo | null>(null);
  const [loadingDiag, setLoadingDiag] = useState(false);
  const [exportingDiag, setExportingDiag] = useState(false);
  const [diagExportPath, setDiagExportPath] = useState<string | null>(null);
  const [diagError, setDiagError] = useState<string | null>(null);
  const [copiedLogPath, setCopiedLogPath] = useState(false);

  const refreshDiagnostics = async () => {
    setLoadingDiag(true);
    setDiagError(null);
    try {
      const info = await gflApi.getDiagnosticLogInfo();
      setDiagInfo(info);
    } catch (err: unknown) {
      setDiagError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoadingDiag(false);
    }
  };

  const handleExportDiagnostics = async () => {
    setExportingDiag(true);
    setDiagError(null);
    setDiagExportPath(null);
    try {
      const dest = await gflApi.pickSavePath(
        "goforlinux-diagnostics.json",
        "json",
      );
      if (!dest) return;
      const res = await gflApi.exportDiagnosticBundle(dest, {
        ui_mode: activeUiMode,
        ui_lang: uiLang,
        distro_id: distroId,
        output_mode: output.mode,
        region_profile: localization.region_profile,
        use_mirrors: useMirrors,
        github_mirror_configured: Boolean(githubMirror?.trim()),
        last_build_error: buildError ?? null,
        last_restore_error: restoreUsbError ?? null,
      });
      setDiagExportPath(res.dest_path);
      announceStatus(t.v05.tools.diagExportSuccess, "polite");
    } catch (err: unknown) {
      setDiagError(err instanceof Error ? err.message : String(err));
    } finally {
      setExportingDiag(false);
    }
  };

  useEffect(() => {
    if (!open) {
      setConfirmStep(false);
      return;
    }
    setActiveTab(initialTab);
    void refreshUsbDisks();
    void refreshIsoCache();
    void refreshOfflineCache();
    void refreshDiagnostics();
  }, [initialTab, open, refreshIsoCache, refreshOfflineCache, refreshUsbDisks]);

  useEffect(() => {
    if (!open) return;
    if (usbDisks.some((d) => d.disk_id === selectedDiskId)) return;
    const preferred =
      usbDisks.find((d) => d.disk_id === output.target_disk_id) ??
      usbDisks.find((d) => d.removable !== false) ??
      usbDisks[0];
    setSelectedDiskId(preferred?.disk_id ?? "");
  }, [open, output.target_disk_id, selectedDiskId, usbDisks]);

  const selectedDisk = usbDisks.find((d) => d.disk_id === selectedDiskId);
  const isFixedDrive = selectedDisk?.removable === false;
  const friendlyRestoreError = restoreUsbError
    ? translateBackendError(restoreUsbError, uiLang)
    : null;

  const totalCacheBytes =
    (isoCache?.total_bytes ?? 0) + (offlineCache?.total_bytes ?? 0);

  const handleConfirmRestore = async () => {
    if (!selectedDisk) return;
    setConfirmStep(false);
    clearRestoreUsbStatus();
    const ok = await restoreSelectedUsb(restoreLabel, selectedDisk.disk_id);
    if (ok) {
      announceStatus(t.usbRestore.successTitle, "polite");
    } else {
      const errMsg = useBuildStore.getState().restoreUsbError;
      announceStatus(
        errMsg ? translateBackendError(errMsg, uiLang).headline : t.usbRestore.restoring,
        "assertive",
      );
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      labelledBy={titleId}
      srTitle={t.v05.tools.title}
      lockClose={restoringUsb}
      maxWidthClass="max-w-2xl"
    >
      <div className="rounded-2xl bg-surface-elevated border border-border-subtle shadow-elevated overflow-hidden flex flex-col max-h-[88vh]">
        <div className="px-4 sm:px-5 py-3.5 border-b border-border-subtle flex items-start justify-between gap-3">
          <div className="min-w-0 space-y-0.5">
            <div className="flex items-center gap-2 text-[15px] font-semibold text-fg-primary">
              <Wrench className="w-4 h-4 text-accent-fg shrink-0" />
              <h2 id={titleId}>{t.v05.tools.title}</h2>
            </div>
            <p className="text-xs text-fg-muted leading-relaxed">
              {t.v05.tools.subtitle}
            </p>
          </div>
          <button
            type="button"
            disabled={restoringUsb}
            onClick={onClose}
            aria-label={t.v05.preflightModal.closeBtn}
            className="gfl-touch-target p-1.5 rounded-md text-fg-muted hover:text-fg-primary hover:bg-surface-hover disabled:opacity-40 cursor-pointer shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-4 sm:p-5 overflow-y-auto space-y-4">
          <Tabs
            value={activeTab}
            onValueChange={(v) => {
              setActiveTab(v as "restore" | "cache" | "diagnostics");
              setConfirmStep(false);
            }}
            ariaLabel={t.v05.tools.title}
            items={[
              {
                value: "restore",
                label: (
                  <>
                    <RotateCcw className="w-3.5 h-3.5" aria-hidden="true" />
                    <span>{t.v05.tools.restoreTab}</span>
                  </>
                ),
              },
              {
                value: "cache",
                label: (
                  <>
                    <Database className="w-3.5 h-3.5" aria-hidden="true" />
                    <span>{t.v05.tools.cacheTab}</span>
                  </>
                ),
                badge: (
                  <span className="font-mono text-[10.5px] px-1.5 py-0.5 rounded bg-surface-2 text-fg-muted">
                    {formatSize(totalCacheBytes)}
                  </span>
                ),
              },
              {
                value: "diagnostics",
                label: (
                  <>
                    <FileText className="w-3.5 h-3.5" aria-hidden="true" />
                    <span>{t.v05.tools.diagnosticsTab}</span>
                  </>
                ),
              },
            ]}
          >
            <TabPanel value="restore" className="pt-4 space-y-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-xs font-semibold text-fg-secondary">
                  {t.v05.tools.selectDriveLabel}
                </span>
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
                <div className="rounded-lg bg-warning-soft border border-warning-border p-3 text-xs text-warning-fg">
                  {t.v05.tools.noDrivesFound}
                </div>
              ) : (
                <div className="space-y-2" role="radiogroup" aria-label={t.v05.tools.selectDriveLabel}>
                  {usbDisks.map((d) => {
                    const selected = d.disk_id === selectedDiskId;
                    const volumesSummary = formatDiskVolumesSummary(d);
                    return (
                      <button
                        key={d.disk_id}
                        type="button"
                        role="radio"
                        aria-checked={selected}
                        disabled={isBusy}
                        onClick={() => {
                          setSelectedDiskId(d.disk_id);
                          setConfirmStep(false);
                          clearRestoreUsbStatus();
                        }}
                        className={`w-full text-left rounded-lg p-3 border transition cursor-pointer flex items-center justify-between gap-3 ${
                          selected
                            ? "bg-warning-soft border-warning-solid"
                            : "bg-surface-well hover:bg-surface-hover-soft border-border-subtle"
                        }`}
                      >
                        <div className="flex items-start gap-2.5 min-w-0">
                          <span
                            className={`mt-0.5 w-4 h-4 rounded-full border flex items-center justify-center shrink-0 ${
                              selected
                                ? "bg-warning-solid border-warning-solid text-warning-on"
                                : "border-border-control text-transparent"
                            }`}
                          >
                            <Check className="w-2.5 h-2.5 stroke-[3]" />
                          </span>
                          <div className="min-w-0 space-y-0.5">
                            <div className="text-[13px] font-semibold text-fg-primary flex flex-wrap items-center gap-1.5">
                              <HardDrive className="w-3.5 h-3.5 text-warning-fg shrink-0" />
                              <span className="truncate">{d.model}</span>
                              {!d.removable && (
                                <span className="text-[10.5px] px-1.5 py-0.5 rounded bg-danger-soft text-danger-fg border border-danger-border">
                                  {t.step4.fixedUsbBadge}
                                </span>
                              )}
                            </div>
                            {volumesSummary && (
                              <div className="text-xs font-medium text-accent-fg">
                                {t.v05.flash.volumesPrefix} {volumesSummary}
                              </div>
                            )}
                            <div className="text-[11px] font-mono text-fg-muted select-text truncate">
                              {d.disk_id}
                              {d.serial ? ` · SN:${d.serial}` : ""}
                            </div>
                          </div>
                        </div>
                        <span className="text-xs font-mono tabular-nums font-semibold text-fg-primary shrink-0">
                          {formatSize(d.size_bytes)}
                        </span>
                      </button>
                    );
                  })}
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
                      ? "bg-warning-solid border-warning-solid text-warning-on"
                      : "bg-surface-well border-border-control text-transparent"
                  }`}
                >
                  <Check className="w-3 h-3 stroke-[3]" />
                </span>
                <span>{t.step4.includeFixedUsb}</span>
              </button>

              <Field label={t.usbRestore.labelInput}>
                {({ inputId }) => (
                  <TextInput
                    id={inputId}
                    maxLength={11}
                    disabled={isBusy}
                    value={restoreLabel}
                    onChange={(e) => {
                      const cleaned = e.target.value
                        .toUpperCase()
                        .replace(/[^A-Z0-9_-]/g, "")
                        .slice(0, 11);
                      setRestoreLabel(cleaned);
                    }}
                    placeholder="USB_DRIVE"
                    className="font-mono"
                  />
                )}
              </Field>

              <div className="rounded-lg bg-warning-soft border border-warning-border p-3 flex items-start gap-2.5 text-xs text-fg-primary leading-relaxed">
                <AlertTriangle className="w-4 h-4 text-warning-fg shrink-0 mt-0.5" />
                <div className="space-y-1">
                  <p>{t.v05.tools.restoreWarningHint}</p>
                  {isFixedDrive && (
                    <p className="font-semibold text-danger-fg">
                      {t.v05.flash.usbEraseWarningFixed}
                    </p>
                  )}
                </div>
              </div>

              {friendlyRestoreError && (
                <div className="rounded-lg bg-danger-soft border border-danger-border p-3 space-y-1 text-xs">
                  <div className="font-semibold text-danger-fg">
                    {friendlyRestoreError.headline}
                  </div>
                  <p className="text-fg-secondary leading-relaxed">
                    {friendlyRestoreError.suggestion}
                  </p>
                  <div className="font-mono text-[11px] text-fg-muted break-all pt-1 select-text">
                    {friendlyRestoreError.rawDetail}
                  </div>
                </div>
              )}

              {restoreUsbResult && (
                <div className="rounded-lg bg-success-soft border border-success-border p-3 space-y-1 text-xs">
                  <div className="flex items-center gap-1.5 font-semibold text-success-fg">
                    <CheckCircle2 className="w-4 h-4 shrink-0" />
                    <span>{t.usbRestore.successTitle}</span>
                  </div>
                  <div className="font-mono text-fg-primary tabular-nums select-text">
                    {restoreUsbResult.mount_root} ({restoreUsbResult.volume_label} ·{" "}
                    {restoreUsbResult.filesystem.toUpperCase()} ·{" "}
                    {formatSize(restoreUsbResult.size_bytes)})
                  </div>
                </div>
              )}

              <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
                {confirmStep && selectedDisk ? (
                  <>
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={restoringUsb}
                      onClick={() => setConfirmStep(false)}
                    >
                      {t.usbRestore.cancelBtn}
                    </Button>
                    <Button
                      variant={isFixedDrive ? "danger" : "warning"}
                      size="md"
                      loading={restoringUsb}
                      onClick={() => void handleConfirmRestore()}
                      leftIcon={<RotateCcw className="w-3.5 h-3.5" />}
                    >
                      {restoringUsb
                        ? t.usbRestore.restoring
                        : t.usbRestore.confirmBtn}
                    </Button>
                  </>
                ) : (
                  <Button
                    variant={isFixedDrive ? "danger" : "warning"}
                    size="md"
                    disabled={!selectedDisk || isBusy}
                    loading={restoringUsb}
                    onClick={() => setConfirmStep(true)}
                    leftIcon={<RotateCcw className="w-3.5 h-3.5" />}
                  >
                    {restoringUsb ? t.usbRestore.restoring : t.usbRestore.button}
                  </Button>
                )}
              </div>
            </TabPanel>

            <TabPanel value="cache" className="pt-4 space-y-4 text-xs">
              <div className="space-y-2">
                <div className="font-semibold text-fg-primary">
                  {t.flashExtras.cacheDrawer.isoSection}
                </div>
                {!isoCache || isoCache.entries.length === 0 ? (
                  <p className="text-fg-muted">
                    {t.flashExtras.cacheDrawer.isoEmpty}
                  </p>
                ) : (
                  <div className="space-y-1.5">
                    {isoCache.entries.map((entry) => (
                      <div
                        key={entry.filename}
                        className="rounded-md bg-surface-well border border-border-subtle px-3 py-2 flex items-center justify-between gap-2"
                      >
                        <div className="min-w-0 flex items-center gap-2">
                          <span className="font-mono text-fg-primary truncate select-text">
                            {entry.filename}
                          </span>
                          <span className="font-mono tabular-nums text-fg-muted shrink-0">
                            ({formatSize(entry.size_bytes)})
                          </span>
                        </div>
                        <Button
                          variant="secondary"
                          size="sm"
                          disabled={isBusy}
                          onClick={() => void deleteCachedIsoFile(entry.filename)}
                          leftIcon={<Trash2 className="w-3 h-3" />}
                        >
                          {t.flashExtras.isoCacheClear}
                        </Button>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              <div className="pt-3 border-t border-border-subtle space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-semibold text-fg-primary">
                    {t.flashExtras.cacheDrawer.offlineSection}
                  </span>
                  {offlineCache &&
                    (offlineCache.total_bytes > 0 ||
                      offlineCache.direct_packages.length > 0 ||
                      offlineCache.ostree_objects_count > 0) && (
                      <Button
                        variant="secondary"
                        size="sm"
                        disabled={clearingOfflineCache || isBusy}
                        loading={clearingOfflineCache}
                        onClick={() => void clearOfflineCacheFiles()}
                        leftIcon={<Trash2 className="w-3 h-3" />}
                      >
                        {clearingOfflineCache
                          ? t.flashExtras.cacheDrawer.clearingBtn
                          : t.flashExtras.cacheDrawer.clearOfflineBtn}
                      </Button>
                    )}
                </div>

                {!offlineCache ||
                (offlineCache.total_bytes === 0 &&
                  offlineCache.direct_packages.length === 0 &&
                  offlineCache.ostree_objects_count === 0) ? (
                  <p className="text-fg-muted">
                    {t.flashExtras.cacheDrawer.offlineEmpty}
                  </p>
                ) : (
                  <div className="rounded-md bg-surface-well border border-border-subtle px-3 py-2 space-y-1">
                    <div className="font-mono text-accent-fg tabular-nums">
                      {formatSize(offlineCache.total_bytes)} —{" "}
                      {offlineCache.direct_packages.length}{" "}
                      {t.flashExtras.cacheDrawer.offlineDirectUnit} ·{" "}
                      {offlineCache.ostree_objects_count}{" "}
                      {t.flashExtras.cacheDrawer.offlineOstreeUnit}
                    </div>
                    {offlineCache.direct_packages.length > 0 && (
                      <div className="font-mono text-[11px] text-fg-muted break-all select-text">
                        {offlineCache.direct_packages
                          .map((p) => p.filename)
                          .join(", ")}
                      </div>
                    )}
                  </div>
                )}
              </div>
            </TabPanel>

            <TabPanel value="diagnostics" className="pt-4 space-y-4 text-xs">
              <div className="rounded-lg bg-accent-soft border border-accent-border p-3 flex items-start gap-2 text-accent-fg leading-relaxed">
                <ShieldCheck className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
                <span>{t.v05.tools.diagPrivacyNote}</span>
              </div>

              <div className="rounded-lg bg-surface-well border border-border-subtle p-3 space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-semibold text-fg-primary">
                    {t.v05.tools.diagLogPathLabel}
                  </span>
                  <div className="flex items-center gap-1.5">
                    {diagInfo?.log_path && (
                      <Button
                        variant="secondary"
                        size="sm"
                        onClick={() => {
                          void copyTextToClipboard(diagInfo.log_path);
                          setCopiedLogPath(true);
                          window.setTimeout(() => setCopiedLogPath(false), 1800);
                        }}
                        leftIcon={
                          copiedLogPath ? (
                            <Check className="w-3 h-3 text-success-fg" />
                          ) : (
                            <Copy className="w-3 h-3" />
                          )
                        }
                      >
                        {t.v05.tools.diagCopyPathBtn}
                      </Button>
                    )}
                    <Button
                      variant="secondary"
                      size="sm"
                      loading={loadingDiag}
                      onClick={() => void refreshDiagnostics()}
                      leftIcon={
                        !loadingDiag ? <RefreshCw className="w-3 h-3" /> : undefined
                      }
                    >
                      {t.v05.tools.diagRefreshBtn}
                    </Button>
                  </div>
                </div>
                <div className="font-mono text-[11px] text-fg-muted break-all select-text">
                  {diagInfo?.log_path || "—"}
                  {diagInfo?.app_version
                    ? ` · v${diagInfo.app_version} (${diagInfo.host_os}/${diagInfo.host_arch})`
                    : ""}
                </div>
                <pre
                  data-testid="diagnostics-log-tail"
                  className="max-h-48 overflow-y-auto rounded-md bg-surface-0 border border-border-subtle p-2.5 font-mono text-[11px] text-fg-secondary whitespace-pre-wrap break-all select-text"
                >
                  {diagInfo?.log_tail?.trim() || t.v05.tools.diagEmptyLog}
                </pre>
              </div>

              {diagExportPath && (
                <div
                  data-testid="diagnostics-export-success"
                  className="rounded-lg bg-success-soft border border-success-border p-3 flex items-start gap-2 text-success-fg"
                >
                  <CheckCircle2 className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
                  <div className="min-w-0 space-y-0.5">
                    <div className="font-semibold">
                      {t.v05.tools.diagExportSuccess}
                    </div>
                    <div className="font-mono text-[11px] break-all select-text">
                      {diagExportPath}
                    </div>
                  </div>
                </div>
              )}

              {diagError && (
                <div className="rounded-lg bg-danger-soft border border-danger-border p-3 text-danger-fg font-mono break-all">
                  {diagError}
                </div>
              )}

              <div className="flex justify-end">
                <Button
                  variant="primary"
                  size="md"
                  loading={exportingDiag}
                  data-testid="export-diagnostics-btn"
                  onClick={() => void handleExportDiagnostics()}
                  leftIcon={<Download className="w-4 h-4" />}
                >
                  {exportingDiag
                    ? t.v05.tools.diagExporting
                    : t.v05.tools.diagExportBtn}
                </Button>
              </div>
            </TabPanel>
          </Tabs>
        </div>

        <div className="px-4 sm:px-5 py-2.5 border-t border-border-subtle flex justify-end bg-surface-elevated">
          <Button
            variant="secondary"
            size="sm"
            disabled={restoringUsb}
            onClick={onClose}
          >
            {t.v05.preflightModal.closeBtn}
          </Button>
        </div>
      </div>
    </Modal>
  );
}
