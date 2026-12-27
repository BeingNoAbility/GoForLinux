import { useEffect, useId, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  FolderOpen,
  RefreshCw,
  ShieldCheck,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import { gflApi } from "../../lib/ipc";
import { useAppStore } from "../../store/appStore";
import type { PhysicalDisk } from "../../types/gfl";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { Toggle } from "../ui/Toggle";
import { formatDiskLine } from "./EraseConfirmModal";

export function ToolsModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const t = useAppStore((s) => s.t);
  const hostInfo = useAppStore((s) => s.hostInfo);
  const hostPreflight = useAppStore((s) => s.hostPreflight);
  const isoCache = useAppStore((s) => s.isoCache);
  const offlineCache = useAppStore((s) => s.offlineCache);
  const restoringUsb = useAppStore((s) => s.restoringUsb);
  const restoreError = useAppStore((s) => s.restoreError);
  const restoreResult = useAppStore((s) => s.restoreResult);
  const restoreUsb = useAppStore((s) => s.restoreUsb);
  const verifyingUsb = useAppStore((s) => s.verifyingUsb);
  const verifyUsbError = useAppStore((s) => s.verifyUsbError);
  const verifyUsbResult = useAppStore((s) => s.verifyUsbResult);
  const verifyUsb = useAppStore((s) => s.verifyUsb);
  const clearVerifyUsbResult = useAppStore((s) => s.clearVerifyUsbResult);
  const deleteCachedIso = useAppStore((s) => s.deleteCachedIso);
  const clearOfflineCache = useAppStore((s) => s.clearOfflineCache);
  const refreshCaches = useAppStore((s) => s.refreshCaches);
  const refreshPreflight = useAppStore((s) => s.refreshPreflight);
  const buildPreviewIntent = useAppStore((s) => s.buildPreviewIntent);

  const titleId = useId();
  // UI-BUG-1 fix: default empty selection (NEVER auto-select usbDisks[0]!)
  const [restoreDiskId, setRestoreDiskId] = useState("");
  const [verifyDiskId, setVerifyDiskId] = useState("");
  const [toolsAllowFixed, setToolsAllowFixed] = useState(() => useAppStore.getState().allowFixedUsb);
  const [toolsDisks, setToolsDisks] = useState<PhysicalDisk[]>(() => useAppStore.getState().usbDisks);
  const [refreshingDisks, setRefreshingDisks] = useState(false);
  const [label, setLabel] = useState("USB_DRIVE");
  const [confirmRestoreOpen, setConfirmRestoreOpen] = useState(false);
  const [pendingUefiTarget, setPendingUefiTarget] = useState<boolean | null>(null);
  const [uefiBusy, setUefiBusy] = useState(false);
  const [uefiMsg, setUefiMsg] = useState<string | null>(null);
  const [cacheErr, setCacheErr] = useState<string | null>(null);
  const [diagMsg, setDiagMsg] = useState<string | null>(null);

  const loadToolsDisks = async (includeFixed: boolean) => {
    setRefreshingDisks(true);
    try {
      const disks = await gflApi.listUsbDisks(includeFixed);
      setToolsDisks(disks);
      setRestoreDiskId((cur) => (disks.some((d) => d.disk_id === cur) ? cur : ""));
      setVerifyDiskId((cur) => (disks.some((d) => d.disk_id === cur) ? cur : ""));
    } catch {
      // Keep current list on transient enumeration error
    } finally {
      setRefreshingDisks(false);
    }
  };

  // Initialize strictly on `open` transitions so background store refreshes (e.g. post-restore)
  // NEVER snap `toolsAllowFixed` back or wipe active `verifyUsbResult`!
  useEffect(() => {
    if (!open) {
      setConfirmRestoreOpen(false);
      setPendingUefiTarget(null);
      setRestoreDiskId("");
      setVerifyDiskId("");
      return;
    }
    const snap = useAppStore.getState();
    setToolsAllowFixed(snap.allowFixedUsb);
    setToolsDisks(snap.usbDisks);
    setRestoreDiskId("");
    setVerifyDiskId("");
    clearVerifyUsbResult();
    void refreshCaches();
    void loadToolsDisks(snap.allowFixedUsb);
  }, [open, refreshCaches, clearVerifyUsbResult]);

  const busy = restoringUsb || verifyingUsb || uefiBusy;
  const isMac = hostInfo?.host_os === "macos";
  const selectedRestoreDisk = toolsDisks.find((d) => d.disk_id === restoreDiskId) ?? null;
  const selectedVerifyDisk = toolsDisks.find((d) => d.disk_id === verifyDiskId) ?? null;
  const cacheFreeGiB =
    hostPreflight?.cache_free_bytes != null
      ? (hostPreflight.cache_free_bytes / 1024 ** 3).toFixed(1)
      : null;

  return (
    <Modal
      open={open}
      onClose={onClose}
      lockClose={busy}
      labelledBy={titleId}
      srTitle={t.modals.toolsTitle}
      maxWidthClass="max-w-lg"
    >
      <div className="rounded-2xl bg-surface-2 border border-border-subtle flex flex-col max-h-[calc(100dvh-3rem)] overflow-hidden">
        <div className="flex items-center justify-between gap-2 px-5 py-4 border-b border-border-subtle shrink-0">
          <h2 id={titleId} className="font-semibold text-base">
            {t.modals.toolsTitle}
          </h2>
          <button
            type="button"
            disabled={busy}
            aria-label={t.modals.close}
            onClick={onClose}
            className="p-1 rounded-lg hover:bg-surface-hover cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
          >
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        <div className="overflow-y-auto p-5 space-y-4">
        {/* Shared USB Disk Discovery Controls (Independent Fixed USB Toggle + Refresh) */}
        <div className="flex flex-wrap items-center justify-between gap-2 px-1">
          <Toggle
            inline
            checked={toolsAllowFixed}
            onChange={(v) => {
              setToolsAllowFixed(v);
              void loadToolsDisks(v);
            }}
            label={t.flash.includeFixedUsb}
          />
          <Button
            variant="secondary"
            size="sm"
            loading={refreshingDisks}
            leftIcon={<RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />}
            onClick={() => void loadToolsDisks(toolsAllowFixed)}
          >
            {t.flash.refreshDisks}
          </Button>
        </div>

        {/* Wave 2: Read-Only Verify Created USB Drive or Local .img */}
        <section className="p-3.5 rounded-xl bg-surface-1 border border-border-subtle space-y-2.5">
          <div className="flex items-center gap-1.5 text-xs font-semibold">
            <ShieldCheck className="w-4 h-4 text-accent-fg shrink-0" aria-hidden="true" />
            <h3>{t.modals.verifyTitle}</h3>
          </div>
          <p className="text-xs text-fg-secondary">{t.modals.verifyDesc}</p>
          <select
            aria-label={t.modals.verifyTitle}
            value={verifyDiskId}
            onChange={(e) => {
              setVerifyDiskId(e.target.value);
              clearVerifyUsbResult();
            }}
            className="w-full h-9 px-2.5 rounded-lg bg-surface-2 border border-border-control text-xs"
          >
            <option value="">{t.modals.verifySelectPlaceholder}</option>
            {toolsDisks.map((d) => (
              <option key={d.disk_id} value={d.disk_id}>
                {formatDiskLine(d)}
              </option>
            ))}
          </select>
          <div className="flex flex-wrap gap-2">
            <Button
              variant="primary"
              size="sm"
              loading={verifyingUsb}
              disabled={!selectedVerifyDisk || busy}
              onClick={() =>
                void verifyUsb(verifyDiskId, toolsAllowFixed, selectedVerifyDisk)
              }
            >
              {t.modals.verifyBtn}
            </Button>
            <Button
              variant="secondary"
              size="sm"
              disabled={busy}
              leftIcon={<FolderOpen className="w-3.5 h-3.5" aria-hidden="true" />}
              onClick={async () => {
                const picked = await gflApi.pickDiskImageFile();
                if (picked) {
                  await verifyUsb(picked, false, null);
                }
              }}
            >
              {t.modals.verifyImgBtn}
            </Button>
          </div>
          {verifyUsbError && <p className="text-xs text-danger-fg">{verifyUsbError}</p>}
          {verifyUsbResult && (
            <div className="p-2.5 rounded-lg bg-success-soft border border-success-border text-xs text-success-fg space-y-1">
              <div className="font-semibold flex items-center gap-1.5">
                <CheckCircle2 className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                <span>
                  {t.modals.verifyPassed} · {verifyUsbResult.layout}
                </span>
              </div>
              <div className="font-mono text-[11px] text-fg-primary break-all">
                {verifyUsbResult.distro_id} · {verifyUsbResult.verified_files_count} files ·
                GPT {verifyUsbResult.gpt_valid ? "OK" : "—"} · Vault{" "}
                {verifyUsbResult.has_offline_cache ? "YES" : "NO"} · SHA-256{" "}
                {verifyUsbResult.iso_sha256.slice(0, 16)}…
              </div>
            </div>
          )}
        </section>

        {/* Restore USB (Forced Explicit Disk Pick + Confirmation Gate) */}
        <section className="p-3.5 rounded-xl bg-surface-1 border border-border-subtle space-y-2.5">
          <h3 className="text-xs font-semibold">{t.modals.restoreTitle}</h3>
          <p className="text-xs text-fg-secondary">{t.modals.restoreDesc}</p>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <select
              aria-label={t.flash.usbTargetTitle}
              value={restoreDiskId}
              onChange={(e) => {
                setRestoreDiskId(e.target.value);
                setConfirmRestoreOpen(false);
              }}
              className="h-9 px-2.5 rounded-lg bg-surface-2 border border-border-control text-xs"
            >
              <option value="">{t.modals.restoreSelectPlaceholder}</option>
              {toolsDisks.map((d) => (
                <option key={d.disk_id} value={d.disk_id}>
                  {formatDiskLine(d)}
                </option>
              ))}
            </select>
            <input
              type="text"
              aria-label={t.modals.restoreLabel}
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              className="h-9 px-2.5 rounded-lg bg-surface-2 border border-border-control text-xs font-mono"
            />
          </div>
          {confirmRestoreOpen && selectedRestoreDisk ? (
            <div className="p-3 rounded-lg bg-danger-soft border border-danger-border space-y-2">
              <div className="text-xs font-semibold text-danger-fg flex items-center gap-1.5">
                <AlertTriangle className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                {t.modals.restoreConfirmTitle}
              </div>
              <p className="text-xs text-fg-secondary">{t.modals.restoreConfirmWarning}</p>
              <div className="p-2 rounded bg-surface-1 border border-danger-border text-xs font-mono text-fg-primary">
                {formatDiskLine(selectedRestoreDisk)}
              </div>
              <div className="flex justify-end gap-2">
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => setConfirmRestoreOpen(false)}
                >
                  {t.modals.cancel}
                </Button>
                <Button
                  variant="danger"
                  size="sm"
                  loading={restoringUsb}
                  onClick={() => {
                    setConfirmRestoreOpen(false);
                    const fixedAtClick = toolsAllowFixed;
                    void restoreUsb(
                      restoreDiskId,
                      label,
                      fixedAtClick,
                      selectedRestoreDisk,
                    ).finally(() => {
                      void loadToolsDisks(fixedAtClick);
                    });
                  }}
                >
                  {t.modals.restoreConfirmBtn}
                </Button>
              </div>
            </div>
          ) : (
            <Button
              variant="danger"
              size="sm"
              loading={restoringUsb}
              disabled={!selectedRestoreDisk || busy}
              onClick={() => setConfirmRestoreOpen(true)}
            >
              {t.modals.restoreBtn}
            </Button>
          )}
          {restoreError && <p className="text-xs text-danger-fg">{restoreError}</p>}
          {restoreResult && (
            <p className="text-xs text-success-fg">
              {restoreResult.disk_id} · {restoreResult.filesystem} ({restoreResult.volume_label})
            </p>
          )}
        </section>

        {/* Bidirectional UEFI Boot Order Repair (Moved from DualBootDoctor) */}
        {!isMac && (
          <section className="p-3.5 rounded-xl bg-surface-1 border border-border-subtle space-y-2">
            <div className="flex items-center gap-1.5 text-xs font-semibold">
              <Wrench className="w-3.5 h-3.5 text-accent-fg shrink-0" aria-hidden="true" />
              <h3>{t.modals.uefiBootTitle}</h3>
            </div>
            <p className="text-xs text-fg-secondary">{t.modals.uefiBootDesc}</p>
            <div className="flex flex-wrap gap-2">
              <Button
                variant="secondary"
                size="sm"
                disabled={busy}
                onClick={() => setPendingUefiTarget(true)}
              >
                {t.modals.uefiUbuntuFirst}
              </Button>
              <Button
                variant="secondary"
                size="sm"
                disabled={busy}
                onClick={() => setPendingUefiTarget(false)}
              >
                {t.modals.uefiWindowsFirst}
              </Button>
            </div>
            {pendingUefiTarget !== null && (
              <div className="p-2.5 rounded-lg bg-warning-soft border border-warning-border text-xs flex flex-wrap items-center justify-between gap-2">
                <span className="text-warning-fg">
                  {t.modals.uefiConfirmPrompt(
                    pendingUefiTarget ? t.modals.uefiUbuntuFirst : t.modals.uefiWindowsFirst,
                  )}
                </span>
                <div className="flex gap-1.5">
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => setPendingUefiTarget(null)}
                  >
                    {t.modals.cancel}
                  </Button>
                  <Button
                    variant="primary"
                    size="sm"
                    loading={uefiBusy}
                    onClick={async () => {
                      const ubuntuFirst = pendingUefiTarget;
                      setPendingUefiTarget(null);
                      setUefiBusy(true);
                      setUefiMsg(null);
                      try {
                        const res = await gflApi.fixUefiBootOrder(ubuntuFirst);
                        setUefiMsg(res.summary);
                        await refreshPreflight();
                      } catch (e) {
                        setUefiMsg(e instanceof Error ? e.message : String(e));
                      } finally {
                        setUefiBusy(false);
                      }
                    }}
                  >
                    {t.flash.fastStartupConfirmBtn}
                  </Button>
                </div>
              </div>
            )}
            {uefiMsg && <p className="text-xs text-fg-secondary">{uefiMsg}</p>}
          </section>
        )}

        {/* ISO & Offline Cache */}
        <section className="p-3.5 rounded-xl bg-surface-1 border border-border-subtle space-y-2">
          <div className="flex items-center justify-between text-xs font-semibold">
            <span>{t.modals.isoCacheTitle}</span>
            <span className="font-mono text-fg-secondary">
              {((isoCache?.total_bytes ?? 0) / 1024 ** 3).toFixed(2)} GiB
            </span>
          </div>
          {cacheFreeGiB && (
            <div className="text-[11px] text-fg-secondary font-mono">
              {t.modals.cacheDirFree}: {cacheFreeGiB} GiB
            </div>
          )}
          {(isoCache?.entries ?? []).map((entry) => (
            <div key={entry.filename} className="flex items-center justify-between gap-2 text-xs">
              <span className="font-mono truncate">{entry.filename}</span>
              <Button
                variant="ghost"
                size="sm"
                leftIcon={<Trash2 className="w-3.5 h-3.5" aria-hidden="true" />}
                onClick={async () => {
                  setCacheErr(null);
                  try {
                    await deleteCachedIso(entry.filename);
                  } catch (e) {
                    setCacheErr(e instanceof Error ? e.message : String(e));
                  }
                }}
              >
                {t.modals.deleteBtn}
              </Button>
            </div>
          ))}
          <div className="flex items-center justify-between pt-2 border-t border-border-subtle text-xs">
            <span>
              {t.modals.offlineCacheTitle}:{" "}
              <strong className="font-mono">
                {((offlineCache?.total_bytes ?? 0) / 1024 ** 2).toFixed(1)} MiB
              </strong>
            </span>
            <Button
              variant="secondary"
              size="sm"
              onClick={async () => {
                setCacheErr(null);
                try {
                  await clearOfflineCache();
                } catch (e) {
                  setCacheErr(e instanceof Error ? e.message : String(e));
                }
              }}
            >
              {t.modals.clearCache}
            </Button>
          </div>
          {cacheErr && <p className="text-xs text-danger-fg">{cacheErr}</p>}
        </section>

        {/* Redacted Diagnostics */}
        <section className="p-3.5 rounded-xl bg-surface-1 border border-border-subtle flex items-center justify-between gap-2">
          <div>
            <h3 className="text-xs font-semibold">{t.modals.diagTitle}</h3>
            {diagMsg && <p className="text-xs text-fg-secondary mt-0.5">{diagMsg}</p>}
          </div>
          <Button
            variant="secondary"
            size="sm"
            onClick={async () => {
              setDiagMsg(null);
              try {
                const dest = await gflApi.pickSavePath("goforlinux-diagnostics.json", "json");
                if (!dest) return;
                const res = await gflApi.exportDiagnosticBundle(dest, buildPreviewIntent());
                setDiagMsg(`${t.modals.diagSaved} (${res.bytes_written} B)`);
              } catch (e) {
                setDiagMsg(e instanceof Error ? e.message : String(e));
              }
            }}
          >
            {t.modals.exportDiag}
          </Button>
        </section>
        </div>
      </div>
    </Modal>
  );
}
