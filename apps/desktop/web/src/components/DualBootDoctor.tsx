import { useState } from "react";
import { AlertTriangle, Info, RefreshCw, ShieldAlert, ShieldCheck, Wrench } from "lucide-react";
import { gflApi } from "../lib/ipc";
import { useAppStore } from "../store/appStore";
import type { PreflightAdvisory } from "../types/gfl";
import { Button } from "./ui/Button";

const MIB = 1024 * 1024;
const GIB = 1024 * 1024 * 1024;

function formatGiB(bytes: number): string {
  return `${(bytes / GIB).toFixed(1)} GiB`;
}

function formatMiB(bytes: number): string {
  return `${(bytes / MIB).toFixed(0)} MiB`;
}

function advisoryStyle(severity: PreflightAdvisory["severity"]): string {
  if (severity === "blocker") {
    return "bg-danger-soft border-danger-border text-danger-fg";
  }
  if (severity === "warning") {
    return "bg-warning-soft border-warning-border text-warning-fg";
  }
  return "bg-info-soft border-info-border text-info-fg";
}

export function DualBootDoctor() {
  const t = useAppStore((s) => s.t);
  const hostInfo = useAppStore((s) => s.hostInfo);
  const hostPreflight = useAppStore((s) => s.hostPreflight);
  const targetPcScope = useAppStore((s) => s.targetPcScope);
  const setTargetPcScope = useAppStore((s) => s.setTargetPcScope);
  const refreshPreflight = useAppStore((s) => s.refreshPreflight);

  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [actionMsg, setActionMsg] = useState<string | null>(null);

  if (!hostPreflight) return null;

  const isMac = hostInfo?.host_os === "macos";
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

  const severityLabel = (sev: PreflightAdvisory["severity"]) =>
    sev === "blocker"
      ? t.flash.advisoryBlocker
      : sev === "warning"
        ? t.flash.advisoryWarning
        : t.flash.advisoryInfo;

  return (
    <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-sm font-semibold inline-flex items-center gap-1.5">
          <ShieldCheck className="w-4 h-4 text-accent-fg" aria-hidden="true" />
          {t.flash.doctorTitle}
        </h2>
        <div className="inline-flex rounded-lg border border-border-control bg-surface-1 p-0.5 text-xs">
          <button
            type="button"
            aria-pressed={targetPcScope === "this_pc"}
            onClick={() => setTargetPcScope("this_pc")}
            className={`px-2.5 py-1 rounded-md font-medium transition cursor-pointer ${
              targetPcScope === "this_pc"
                ? "bg-accent-solid text-accent-on"
                : "text-fg-secondary hover:text-fg-primary"
            }`}
          >
            {t.flash.targetThisPc}
          </button>
          <button
            type="button"
            aria-pressed={targetPcScope === "other_pc"}
            onClick={() => setTargetPcScope("other_pc")}
            className={`px-2.5 py-1 rounded-md font-medium transition cursor-pointer ${
              targetPcScope === "other_pc"
                ? "bg-accent-solid text-accent-on"
                : "text-fg-secondary hover:text-fg-primary"
            }`}
          >
            {t.flash.targetOtherPc}
          </button>
        </div>
      </div>

      <div className="flex flex-wrap gap-1.5">
        {hostPreflight.fast_startup_enabled !== null && (
          <Button
            variant="secondary"
            size="sm"
            loading={busyAction === "fast"}
            leftIcon={<Wrench className="w-3.5 h-3.5" aria-hidden="true" />}
            onClick={() => {
              const nextEnabled = !hostPreflight.fast_startup_enabled;
              void runAction(
                "fast",
                async () => (await gflApi.setFastStartup(nextEnabled)).summary,
              );
            }}
          >
            {hostPreflight.fast_startup_enabled
              ? t.flash.disableFastStartup
              : t.flash.enableFastStartup}
          </Button>
        )}
        {!isMac && (
          <Button
            variant="secondary"
            size="sm"
            loading={busyAction === "uefi"}
            onClick={() =>
              void runAction("uefi", async () => (await gflApi.fixUefiBootOrder(true)).summary)
            }
          >
            {t.flash.fixUefiBootOrder}
          </Button>
        )}
        <Button
          variant="secondary"
          size="sm"
          loading={busyAction === "diskmgmt"}
          onClick={() => {
            setBusyAction("diskmgmt");
            setActionMsg(null);
            void gflApi
              .openDiskManagement()
              .catch((e) => setActionMsg(e instanceof Error ? e.message : String(e)))
              .finally(() => setBusyAction(null));
          }}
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

      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.firmware}</div>
          <div className="font-semibold mt-0.5 uppercase">{hostPreflight.firmware}</div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.secureBoot}</div>
          <div className="font-semibold mt-0.5">
            {hostPreflight.secure_boot === null
              ? t.flash.statusUnknown
              : hostPreflight.secure_boot
                ? t.flash.statusOn
                : t.flash.statusOff}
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
                ? t.flash.statusOnWarn
                : t.flash.statusOff}
          </div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.espFreeSpace}</div>
          <div className={`font-semibold mt-0.5 ${espTone}`}>
            {espFree != null ? formatMiB(espFree) : "—"}
          </div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.bitlocker}</div>
          <div className="font-semibold mt-0.5">
            {hostPreflight.bitlocker_active === null
              ? "—"
              : hostPreflight.bitlocker_active
                ? t.flash.statusActive
                : t.flash.statusOff}
          </div>
        </div>
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
          <div className="text-fg-muted">{t.flash.vmd}</div>
          <div
            className={`font-semibold mt-0.5 ${isMac ? "" : hostPreflight.intel_rst_vmd_active ? "text-warning-fg" : "text-success-fg"}`}
          >
            {isMac
              ? "—"
              : hostPreflight.intel_rst_vmd_active
                ? t.flash.statusVmdActive
                : t.flash.statusVmdOk}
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

      {targetPcScope === "this_pc" && hostPreflight.advisories.length > 0 && (
        <ul className="space-y-2" aria-label={t.flash.doctorTitle}>
          {hostPreflight.advisories.map((adv) => (
            <li
              key={`${adv.code}-${adv.title}`}
              className={`p-2.5 rounded-lg border text-xs flex items-start gap-2 ${advisoryStyle(adv.severity)}`}
            >
              {adv.severity === "blocker" ? (
                <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
              ) : adv.severity === "warning" ? (
                <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
              ) : (
                <Info className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
              )}
              <div className="min-w-0 space-y-0.5">
                <div className="font-semibold">
                  <span className="uppercase text-[10px] mr-1.5 font-bold">
                    [{severityLabel(adv.severity)}]
                  </span>
                  {adv.title}
                </div>
                <p className="text-fg-primary leading-relaxed">{adv.detail}</p>
              </div>
            </li>
          ))}
        </ul>
      )}

      {actionMsg && (
        <div className="text-xs px-3 py-2 rounded-lg bg-surface-1 border border-border-subtle text-fg-secondary">
          {actionMsg}
        </div>
      )}
    </section>
  );
}
