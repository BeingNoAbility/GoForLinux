import { useId } from "react";
import { AlertTriangle, ShieldAlert, Usb } from "lucide-react";
import type { Dictionary } from "../../i18n/en";
import { formatDiskVolumesSummary } from "../../lib/validation";
import type { PhysicalDisk } from "../../types/gfl";
import { formatSize } from "../flash/PartitionBlueprints";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

export interface UsbEraseConfirmModalProps {
  open: boolean;
  onClose: () => void;
  onConfirm: () => void;
  selectedUsbDisk: PhysicalDisk | undefined;
  distroName: string;
  isToGo: boolean;
  isArmed: boolean;
  selectedUsbIsFixed: boolean;
  t: Dictionary;
}

/**
 * Article II Strict Physical Drive Erase Confirmation Modal (NEVER uses accent/green confirm CTA).
 */
export function UsbEraseConfirmModal({
  open,
  onClose,
  onConfirm,
  selectedUsbDisk,
  distroName,
  isToGo,
  isArmed,
  selectedUsbIsFixed,
  t,
}: UsbEraseConfirmModalProps) {
  const titleId = useId();

  return (
    <Modal
      open={Boolean(open && selectedUsbDisk)}
      onClose={onClose}
      labelledBy={titleId}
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
            <Usb className="w-5 h-5 shrink-0" aria-hidden="true" />
            <h3 id={titleId}>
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
              → {distroName}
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
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
              <span>{t.v05.flash.usbEraseWarningFixed}</span>
            </div>
          )}

          {isArmed && (
            <div className="rounded-lg bg-danger-soft border border-danger-border p-3 space-y-1 text-xs">
              <div className="font-semibold text-danger-fg flex items-center gap-1.5">
                <ShieldAlert className="w-4 h-4 shrink-0" aria-hidden="true" />
                <span>{t.v05.flash.usbEraseArmedExtraTitle}</span>
              </div>
              <p className="text-fg-secondary leading-relaxed pl-5">
                {t.v05.flash.usbEraseArmedExtraBody}
              </p>
            </div>
          )}

          <div className="flex justify-end gap-2 pt-1">
            <Button variant="secondary" size="sm" onClick={onClose}>
              {t.step4.cancel}
            </Button>
            <Button
              variant={isArmed || selectedUsbIsFixed ? "danger" : "warning"}
              size="md"
              onClick={() => {
                onClose();
                onConfirm();
              }}
            >
              {t.flashExtras.usbEraseConfirmBtn}
            </Button>
          </div>
        </div>
      )}
    </Modal>
  );
}
