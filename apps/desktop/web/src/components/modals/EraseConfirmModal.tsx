import { useEffect, useId, useRef, useState } from "react";
import { AlertTriangle, HardDrive, ShieldAlert, X } from "lucide-react";
import { useAppStore } from "../../store/appStore";
import type { InternalDiskAnchor, OutputMode, PhysicalDisk } from "../../types/gfl";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

export function formatDiskLine(disk: PhysicalDisk): string {
  const gib = (disk.size_bytes / 1024 ** 3).toFixed(1);
  const vols = (disk.volumes ?? [])
    .map((v) =>
      `${v.mount_point.replace(/\\+$/, "")} ${v.label ?? ""} (${v.fs_type ?? ""})`.trim(),
    )
    .join(", ");
  return `${disk.model} · ${gib} GiB${vols ? ` · ${vols}` : ""}`;
}

export function EraseConfirmModal({
  open,
  disk,
  outputMode = "usb_uefi",
  lockedInternalDisk = null,
  requireWipePhrase,
  onClose,
  onConfirm,
}: {
  open: boolean;
  disk: PhysicalDisk | null;
  outputMode?: OutputMode;
  lockedInternalDisk?: InternalDiskAnchor | null;
  requireWipePhrase: boolean;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const t = useAppStore((s) => s.t);
  const titleId = useId();
  const descId = useId();
  const cancelBtnRef = useRef<HTMLButtonElement | null>(null);
  const wipeInputRef = useRef<HTMLInputElement | null>(null);
  const [phrase, setPhrase] = useState("");

  useEffect(() => {
    if (!open) setPhrase("");
  }, [open]);

  const ready = !requireWipePhrase || phrase.trim().toUpperCase() === "WIPE";
  const blastDesc =
    outputMode === "linux_to_go"
      ? t.modals.eraseBlastL2g
      : outputMode === "raw_iso_pass_through"
        ? t.modals.eraseBlastRaw
        : t.modals.eraseBlastUsbOnly;

  return (
    <Modal
      open={open}
      onClose={onClose}
      labelledBy={titleId}
      describedBy={descId}
      srTitle={t.modals.eraseTitle}
      initialFocusRef={requireWipePhrase ? wipeInputRef : cancelBtnRef}
    >
      <div className="rounded-2xl bg-surface-2 border border-danger-border shadow-elevated p-5 space-y-4">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2 text-danger-fg">
            <AlertTriangle className="w-5 h-5 shrink-0" aria-hidden="true" />
            <h2 id={titleId} className="font-semibold text-base text-fg-primary">
              {t.modals.eraseTitle}
            </h2>
          </div>
          <button
            type="button"
            aria-label={t.modals.close}
            onClick={onClose}
            className="p-1 rounded-lg hover:bg-surface-hover cursor-pointer"
          >
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        <p id={descId} className="text-xs text-fg-secondary leading-relaxed">
          {t.modals.eraseWarning}
        </p>

        {disk && (
          <div className="p-3 rounded-lg bg-danger-soft border border-danger-border text-xs font-mono text-fg-primary flex items-start gap-2">
            <HardDrive className="w-4 h-4 text-danger-fg shrink-0 mt-0.5" aria-hidden="true" />
            <span className="break-words min-w-0">{formatDiskLine(disk)}</span>
          </div>
        )}

        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle space-y-1 text-xs">
          <div className="font-semibold text-fg-secondary">{t.modals.eraseModeLabel}</div>
          <p className="text-fg-primary leading-relaxed">{blastDesc}</p>
        </div>

        {requireWipePhrase && (
          <div className="space-y-2 p-3 rounded-lg bg-danger-soft border border-danger-border">
            <div className="text-xs font-semibold text-danger-fg flex items-center gap-1.5">
              <ShieldAlert className="w-4 h-4 shrink-0" aria-hidden="true" />
              <span>{t.modals.eraseInternalTarget}</span>
            </div>
            <p className="text-xs text-fg-primary font-mono">
              {lockedInternalDisk
                ? `${lockedInternalDisk.model} · ${(lockedInternalDisk.size_bytes / 1024 ** 3).toFixed(0)} GiB · S/N ${lockedInternalDisk.serial ?? "—"}`
                : t.flash.singleDiskFallback}
            </p>
            <p className="text-xs text-danger-fg font-medium">{t.modals.wipeExtra}</p>
            <input
              ref={wipeInputRef}
              type="text"
              aria-label={t.modals.typeWipePlaceholder}
              placeholder={t.modals.typeWipePlaceholder}
              value={phrase}
              onChange={(e) => setPhrase(e.target.value)}
              className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-danger-border text-sm font-mono text-fg-primary"
            />
          </div>
        )}

        <div className="flex justify-end gap-2 pt-2">
          <Button ref={cancelBtnRef} variant="secondary" onClick={onClose}>
            {t.modals.cancel}
          </Button>
          <Button variant="danger" disabled={!ready} onClick={onConfirm}>
            {t.modals.confirmErase}
          </Button>
        </div>
      </div>
    </Modal>
  );
}
