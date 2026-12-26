import { useState } from "react";
import { RefreshCw, ShieldCheck, Wrench } from "lucide-react";
import { gflApi } from "../lib/ipc";
import { useAppStore } from "../store/appStore";
import { Button } from "./ui/Button";

const MIB = 1024 * 1024;
const GIB = 1024 * 1024 * 1024;

function formatGiB(bytes: number): string {
  return `${(bytes / GIB).toFixed(1)} GiB`;
}

function formatMiB(bytes: number): string {
  return `${(bytes / MIB).toFixed(0)} MiB`;
}

export function DualBootDoctor() {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const hostPreflight = useAppStore((s) => s.hostPreflight);
  const refreshPreflight = useAppStore((s) => s.refreshPreflight);

  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [actionMsg, setActionMsg] = useState<string | null>(null);

  if (!hostPreflight) return null;

  const isZh = uiLang === "zh-CN";
  const espFree = hostPreflight.esp_free_bytes ?? null;
  const espTone =
    espFree === null
      ? ""
      : espFree < 30 * MIB
        ? "text-danger-fg"
        : espFree < 40 * MIB
          ? "text-warning-fg"
          : "text-success-fg";

  const runAction = async (key: string, fn: () => Promise<string>) => {
    setBusyAction(key);
    setActionMsg(null);
    try {
      const msg = await fn();
      setActionMsg(msg);
      await refreshPreflight();
    } catch (e) {
      setActionMsg(e instanceof Error ? e.message : String(e));
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-sm font-semibold inline-flex items-center gap-1.5">
          <ShieldCheck className="w-4 h-4 text-accent-fg" aria-hidden="true" />
          {t.flash.doctorTitle}
        </h2>
        <div className="flex flex-wrap gap-1.5">
          {hostPreflight.fast_startup_enabled && (
            <Button
              variant="secondary"
              size="sm"
              loading={busyAction === "fast"}
              leftIcon={<Wrench className="w-3.5 h-3.5" aria-hidden="true" />}
              onClick={() =>
                void runAction("fast", async () => (await gflApi.setFastStartup(false)).summary)
              }
            >
              {isZh ? "一键关闭快速启动" : "Disable Fast Startup"}
            </Button>
          )}
          <Button
            variant="secondary"
            size="sm"
            loading={busyAction === "uefi"}
            onClick={() =>
              void runAction("uefi", async () => (await gflApi.fixUefiBootOrder(true)).summary)
            }
          >
            {isZh ? "修复 UEFI 引导顺序" : "Repair UEFI Boot Order"}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void gflApi.openDiskManagement()}
          >
            {t.flash.openDiskMgmt}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            leftIcon={<RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />}
            onClick={() => void refreshPreflight()}
          >
            {t.flash.refreshScan}
          </Button>
        </div>
      </div>

      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.firmware}</div>
          <div className="font-semibold mt-0.5 uppercase">{hostPreflight.firmware}</div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.secureBoot}</div>
          <div className="font-semibold mt-0.5">
            {hostPreflight.secure_boot === null
              ? "—"
              : hostPreflight.secure_boot
                ? "ON"
                : "OFF"}
          </div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.fastStartup}</div>
          <div
            className={`font-semibold mt-0.5 ${hostPreflight.fast_startup_enabled ? "text-warning-fg" : "text-success-fg"}`}
          >
            {hostPreflight.fast_startup_enabled === null
              ? "—"
              : hostPreflight.fast_startup_enabled
                ? "ON (Warn)"
                : "OFF"}
          </div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{isZh ? "ESP 剩余空间" : "ESP Free Space"}</div>
          <div className={`font-semibold mt-0.5 ${espTone}`}>
            {espFree != null ? formatMiB(espFree) : "—"}
          </div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.bitlocker}</div>
          <div className="font-semibold mt-0.5">
            {hostPreflight.bitlocker_active ? "Active" : "Off"}
          </div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.vmd}</div>
          <div
            className={`font-semibold mt-0.5 ${hostPreflight.intel_rst_vmd_active ? "text-warning-fg" : "text-success-fg"}`}
          >
            {hostPreflight.intel_rst_vmd_active ? "Active (Check BIOS)" : "AHCI / OK"}
          </div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle col-span-2">
          <div className="text-fg-muted">{t.flash.freeSpace}</div>
          <div className="font-semibold mt-0.5">
            {hostPreflight.max_internal_unallocated_bytes != null
              ? formatGiB(hostPreflight.max_internal_unallocated_bytes)
              : "—"}
          </div>
        </div>
      </div>

      {actionMsg && (
        <div className="text-xs px-3 py-2 rounded-lg bg-surface-1 border border-border-subtle text-fg-secondary">
          {actionMsg}
        </div>
      )}
    </section>
  );
}
