import { AlertTriangle, HardDrive, ShieldCheck } from "lucide-react";
import { useAppStore } from "../store/appStore";
import type { PhysicalDisk } from "../types/gfl";

export const L2G_MIN_DISK_BYTES = 64 * 1024 ** 3;
const SHARE_PRESETS_GIB = [4, 8, 16, 32, 64];

/** Fail-safe slow-drive check: requires explicit acknowledgment unless the OS positively verified
 *  that the target disk is an SSD (`is_ssd_like === true`). */
export function needsSlowDriveAck(disk: PhysicalDisk | null): boolean {
  return (
    disk !== null &&
    disk.size_bytes >= L2G_MIN_DISK_BYTES &&
    disk.is_ssd_like !== true
  );
}

export function LinuxToGoFlashOptions({
  selectedDisk,
  slowDriveAck,
  onSlowDriveAckChange,
}: {
  selectedDisk: PhysicalDisk | null;
  slowDriveAck: boolean;
  onSlowDriveAckChange: (checked: boolean) => void;
}) {
  const t = useAppStore((s) => s.t);
  const output = useAppStore((s) => s.output);
  const setOutput = useAppStore((s) => s.setOutput);

  const shareGib = output.togo_shared_exfat_gib ?? 8;
  const tooSmall =
    selectedDisk !== null && selectedDisk.size_bytes < L2G_MIN_DISK_BYTES;
  const isSlowNonSsd = needsSlowDriveAck(selectedDisk);

  return (
    <div className="space-y-3 pt-2 border-t border-border-subtle">
      <div className="space-y-1.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <label
            htmlFor="gfl-select-l2g-share"
            className="text-xs font-medium text-fg-primary inline-flex items-center gap-1.5"
          >
            <HardDrive className="w-3.5 h-3.5 text-accent-fg" aria-hidden="true" />
            {t.flash.l2gShareSizeLabel}
          </label>
          <select
            id="gfl-select-l2g-share"
            value={shareGib}
            onChange={(e) =>
              setOutput({ togo_shared_exfat_gib: Number(e.target.value) || 8 })
            }
            className="h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs font-mono text-fg-primary"
          >
            {SHARE_PRESETS_GIB.map((g) => (
              <option key={g} value={g}>
                {g} GiB
              </option>
            ))}
          </select>
        </div>
        <p className="text-[11px] text-fg-secondary leading-relaxed">
          {t.flash.l2gShareSizeHint}
        </p>
      </div>

      {tooSmall && (
        <div className="p-3 rounded-lg bg-danger-soft border border-danger-border text-xs text-danger-fg flex items-start gap-2">
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
          <div>{t.flash.l2gMinCapacityError}</div>
        </div>
      )}

      {isSlowNonSsd && (
        <div className="p-3 rounded-lg bg-warning-soft border border-warning-border text-xs text-warning-fg space-y-2">
          <div className="flex items-start gap-2">
            <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
            <div className="space-y-0.5">
              <div className="font-semibold">{t.flash.l2gSlowDriveWarnTitle}</div>
              <p className="text-fg-primary leading-relaxed">
                {t.flash.l2gSlowDriveWarnDesc}
              </p>
            </div>
          </div>
          <label className="flex items-start gap-2 pt-1 cursor-pointer select-none text-fg-primary">
            <input
              type="checkbox"
              checked={slowDriveAck}
              onChange={(e) => onSlowDriveAckChange(e.target.checked)}
              className="mt-0.5 accent-accent-solid"
            />
            <span>{t.flash.l2gSlowDriveAck}</span>
          </label>
        </div>
      )}
    </div>
  );
}

export function LinuxToGoDoneGuide({
  detectedBrand,
  detectedBootKey,
}: {
  detectedBrand?: string | null;
  detectedBootKey?: string | null;
}) {
  const t = useAppStore((s) => s.t);
  return (
    <div className="rounded-xl bg-surface-2 border border-border-subtle p-3.5 space-y-2">
      <div className="flex items-center gap-1.5 text-xs font-semibold text-success-fg">
        <ShieldCheck className="w-4 h-4 shrink-0" aria-hidden="true" />
        <span>{t.flash.l2gDoneGuideTitle}</span>
      </div>
      {detectedBrand && detectedBootKey && (
        <div className="text-xs font-medium text-accent-fg bg-accent-soft border border-accent-border rounded-lg px-2.5 py-1.5">
          {t.flash.l2gDoneDetectedKey(detectedBrand, detectedBootKey)}
        </div>
      )}
      <ol className="list-decimal list-inside space-y-1.5 text-xs text-fg-secondary leading-relaxed">
        {t.flash.l2gDoneSteps.map((step, i) => (
          <li key={i}>{step}</li>
        ))}
      </ol>
    </div>
  );
}
