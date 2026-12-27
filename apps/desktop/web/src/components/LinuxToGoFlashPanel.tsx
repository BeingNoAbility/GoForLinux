import { AlertTriangle, HardDrive, Info, ShieldCheck } from "lucide-react";
import { estimateVaultBytes } from "../store/appTypes";
import { useAppStore } from "../store/appStore";
import type { PhysicalDisk } from "../types/gfl";

const MIB = 1024 ** 2;
const GIB = 1024 ** 3;
export const L2G_MIN_DISK_BYTES = 64 * GIB;
export const L2G_ESP_BYTES = 512 * MIB;
export const L2G_MIN_ROOT_BYTES = 40 * GIB;
export const L2G_MIN_P3_BYTES = 256 * MIB;
const DEFAULT_ISO_BYTES = Math.round(5.9 * GIB);
const SHARE_PRESETS_GIB = [4, 8, 16, 32, 64];

export interface L2gPartitionPlan {
  p1Bytes: number;
  p2Bytes: number;
  p3Bytes: number;
  p4Bytes: number;
  maxP3Bytes: number;
  clamped: boolean;
  expandedForVault: boolean;
}

/** Mirrors Rust `crates/gfl-usb/src/l2g.rs` `plan_gpt4_l2g_partitions` math 1:1. */
export function computeL2gPartitionPlan(
  diskBytes: number,
  requestedShareGib: number,
  isoSizeBytes = DEFAULT_ISO_BYTES,
  minVaultBytes = 0,
): L2gPartitionPlan | null {
  if (diskBytes < L2G_MIN_DISK_BYTES) return null;
  const p1Bytes = L2G_ESP_BYTES;
  const p2Bytes = Math.max(1, Math.ceil(isoSizeBytes / MIB)) * MIB;
  const usableBytes = Math.max(0, diskBytes - 2 * MIB);
  const remaining = usableBytes - p1Bytes - p2Bytes;
  const vaultFloor = Math.ceil(Math.max(minVaultBytes, L2G_MIN_P3_BYTES) / MIB) * MIB;
  if (remaining < vaultFloor + L2G_MIN_ROOT_BYTES) return null;
  const maxP3Bytes = Math.floor((remaining - L2G_MIN_ROOT_BYTES) / MIB) * MIB;
  const userReq = requestedShareGib * GIB;
  const desiredP3 = Math.max(userReq, minVaultBytes > 0 ? vaultFloor + 512 * MIB : vaultFloor);
  const clampedP3 = Math.max(vaultFloor, Math.min(desiredP3, maxP3Bytes));
  const p3Bytes = Math.floor(clampedP3 / MIB) * MIB;
  const p4Bytes = remaining - p3Bytes;
  return {
    p1Bytes,
    p2Bytes,
    p3Bytes,
    p4Bytes,
    maxP3Bytes,
    clamped: userReq > maxP3Bytes,
    expandedForVault: minVaultBytes > 0 && p3Bytes > userReq,
  };
}

/** Fail-safe slow-drive check: requires explicit acknowledgment unless the OS positively verified
 *  that the target disk is an SSD (`is_ssd_like === true`). */
export function needsSlowDriveAck(disk: PhysicalDisk | null): boolean {
  return (
    disk !== null &&
    disk.size_bytes >= L2G_MIN_DISK_BYTES &&
    disk.is_ssd_like !== true
  );
}

function fmtSize(bytes: number): string {
  return bytes < GIB
    ? `${Math.round(bytes / MIB)} MiB`
    : `${(bytes / GIB).toFixed(1)} GiB`;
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
  const catalog = useAppStore((s) => s.catalog);
  const distroId = useAppStore((s) => s.distroId);
  const software = useAppStore((s) => s.software);
  const offlineCache = useAppStore((s) => s.offlineCache);
  const output = useAppStore((s) => s.output);
  const setOutput = useAppStore((s) => s.setOutput);

  const distro = catalog.distros.find((d) => d.id === distroId) ?? catalog.distros[0];
  const isoBytes = distro?.iso.size_bytes ?? DEFAULT_ISO_BYTES;
  const minVaultBytes = estimateVaultBytes({ output, software, offlineCache });
  const shareGib = output.togo_shared_exfat_gib ?? 8;
  const tooSmall =
    selectedDisk !== null && selectedDisk.size_bytes < L2G_MIN_DISK_BYTES;
  const isSlowNonSsd = needsSlowDriveAck(selectedDisk);
  const plan = selectedDisk
    ? computeL2gPartitionPlan(selectedDisk.size_bytes, shareGib, isoBytes, minVaultBytes)
    : null;
  const totalPlanned = plan
    ? plan.p1Bytes + plan.p2Bytes + plan.p3Bytes + plan.p4Bytes
    : 0;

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
            {SHARE_PRESETS_GIB.map((g) => {
              const overLimit = plan !== null && g * GIB > plan.maxP3Bytes;
              return (
                <option key={g} value={g} disabled={overLimit}>
                  {g} GiB{overLimit ? ` ${t.flash.l2gPresetClampedHint}` : ""}
                </option>
              );
            })}
          </select>
        </div>
        <p className="text-[11px] text-fg-secondary leading-relaxed">
          {t.flash.l2gShareSizeHint}
        </p>
      </div>

      {/* Live GPT-4 P1-P4 Partition Allocation Bar (UI-BUG-4 fix) */}
      {plan && totalPlanned > 0 && (
        <div className="rounded-lg bg-surface-1 border border-border-subtle p-3 space-y-2">
          <div className="flex items-center justify-between gap-2 text-[11px] font-semibold text-fg-secondary">
            <span>{t.flash.l2gPartitionsTitle}</span>
            <span className="font-mono text-fg-muted">
              {fmtSize(selectedDisk?.size_bytes ?? totalPlanned)}
            </span>
          </div>
          <div
            className="h-2.5 w-full rounded-full overflow-hidden flex bg-surface-well"
            aria-hidden="true"
          >
            <div
              className="bg-info-fg h-full"
              style={{ width: `${Math.max(3, (plan.p1Bytes / totalPlanned) * 100)}%` }}
            />
            <div
              className="bg-warning-solid h-full"
              style={{ width: `${Math.max(8, (plan.p2Bytes / totalPlanned) * 100)}%` }}
            />
            <div
              className="bg-accent-solid h-full"
              style={{ width: `${Math.max(8, (plan.p3Bytes / totalPlanned) * 100)}%` }}
            />
            <div
              className="bg-success-solid h-full flex-1"
            />
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-1.5 text-[11px]">
            <div className="flex items-center gap-1.5">
              <span className="w-2 h-2 rounded-full bg-info-fg shrink-0" aria-hidden="true" />
              <span className="truncate text-fg-secondary">
                {t.flash.l2gPartEfi}: <strong className="font-mono text-fg-primary">{fmtSize(plan.p1Bytes)}</strong>
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <span className="w-2 h-2 rounded-full bg-warning-solid shrink-0" aria-hidden="true" />
              <span className="truncate text-fg-secondary">
                {t.flash.l2gPartIso}: <strong className="font-mono text-fg-primary">{fmtSize(plan.p2Bytes)}</strong>
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <span className="w-2 h-2 rounded-full bg-accent-solid shrink-0" aria-hidden="true" />
              <span className="truncate text-fg-secondary">
                {t.flash.l2gPartShare}: <strong className="font-mono text-fg-primary">{fmtSize(plan.p3Bytes)}</strong>
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <span className="w-2 h-2 rounded-full bg-success-solid shrink-0" aria-hidden="true" />
              <span className="truncate text-fg-secondary">
                {t.flash.l2gPartRoot}: <strong className="font-mono text-fg-primary">{fmtSize(plan.p4Bytes)}</strong>
              </span>
            </div>
          </div>
          {plan.clamped && (
            <p className="text-[11px] text-warning-fg flex items-start gap-1.5 pt-1">
              <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
              <span>{t.flash.l2gClampedWarn(shareGib, fmtSize(plan.p3Bytes))}</span>
            </p>
          )}
          {plan.expandedForVault && !plan.clamped && (
            <p className="text-[11px] text-info-fg flex items-start gap-1.5 pt-1">
              <Info className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
              <span>{t.flash.l2gVaultExpandedNote(fmtSize(plan.p3Bytes))}</span>
            </p>
          )}
        </div>
      )}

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
