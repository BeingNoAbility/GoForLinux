import { useState } from "react";
import {
  AlertTriangle,
  HardDrive,
  Info,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Wrench,
} from "lucide-react";
import { gflApi } from "../lib/ipc";
import {
  MIN_CACHE_FREE_WARN_BYTES,
  getL2gAdvisories,
  localizeAdvisory,
} from "../lib/preflight";
import { useAppStore } from "../store/appStore";
import type { DualBootDefaultOs, PreflightAdvisory } from "../types/gfl";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";

const MIB = 1024 * 1024;
const GIB = 1024 * 1024 * 1024;

function formatGiB(bytes: number): string {
  return `${(bytes / GIB).toFixed(1)} GiB`;
}

function formatMiB(bytes: number): string {
  return `${(bytes / MIB).toFixed(0)} MiB`;
}

function advisoryStyle(severity: PreflightAdvisory["severity"]): string {
  if (severity === "blocker") return "bg-danger-soft border-danger-border text-danger-fg";
  if (severity === "warning") return "bg-warning-soft border-warning-border text-warning-fg";
  return "bg-info-soft border-info-border text-info-fg";
}

export function DualBootDoctor() {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const hostInfo = useAppStore((s) => s.hostInfo);
  const hostPreflight = useAppStore((s) => s.hostPreflight);
  const outputMode = useAppStore((s) => s.output.mode);
  const safetyMode = useAppStore((s) => s.safetyMode);
  const setSafetyMode = useAppStore((s) => s.setSafetyMode);
  const autoLogin = useAppStore((s) => s.autoLogin);
  const setAutoLogin = useAppStore((s) => s.setAutoLogin);
  const experience = useAppStore((s) => s.experience);
  const setExperience = useAppStore((s) => s.setExperience);
  const targetPcScope = useAppStore((s) => s.targetPcScope);
  const setTargetPcScope = useAppStore((s) => s.setTargetPcScope);
  const refreshPreflight = useAppStore((s) => s.refreshPreflight);

  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [confirmFastStartup, setConfirmFastStartup] = useState(false);
  const [actionMsg, setActionMsg] = useState<string | null>(null);

  if (!hostPreflight) return null;

  const isMac = hostInfo?.host_os === "macos";
  const cacheFree = hostPreflight.cache_free_bytes ?? null;
  const cacheLow = cacheFree !== null && cacheFree < MIN_CACHE_FREE_WARN_BYTES;
  const severityLabel = (sev: PreflightAdvisory["severity"]) =>
    sev === "blocker"
      ? t.flash.advisoryBlocker
      : sev === "warning"
        ? t.flash.advisoryWarning
        : t.flash.advisoryInfo;

  // Compact Cache-Only Bar for Raw ISO & Virtual File Export modes (zero dual-boot noise)
  if (
    outputMode === "raw_iso_pass_through" ||
    outputMode === "virtual_usb_image" ||
    outputMode === "vm_seed"
  ) {
    if (cacheFree === null) return null;
    return (
      <section className="rounded-xl bg-surface-2 border border-border-subtle px-4 py-3 shadow-card space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
          <span className="inline-flex items-center gap-1.5 font-medium text-fg-secondary">
            <HardDrive className="w-3.5 h-3.5 text-accent-fg" aria-hidden="true" />
            {t.flash.hostCacheFree}:{" "}
            <strong className={cacheLow ? "text-warning-fg" : "text-fg-primary"}>
              {formatGiB(cacheFree)}
            </strong>
          </span>
          <Button
            variant="ghost"
            size="sm"
            leftIcon={<RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />}
            onClick={() => void refreshPreflight()}
          >
            {t.flash.refreshScan}
          </Button>
        </div>
        {cacheLow && (
          <p className="text-xs text-warning-fg">{t.flash.hostCacheLowWarn((cacheFree / GIB).toFixed(1))}</p>
        )}
      </section>
    );
  }

  // Compact 6-Layer Isolation & Portable Compatibility Bar for Linux To Go
  if (outputMode === "linux_to_go") {
    const l2gAdvisories = getL2gAdvisories(hostPreflight);
    return (
      <section className="rounded-xl bg-surface-2 border border-success-border p-4 shadow-card space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-sm font-semibold inline-flex items-center gap-1.5 text-success-fg">
            <ShieldCheck className="w-4 h-4 shrink-0" aria-hidden="true" />
            {t.flash.l2gCompatTitle}
          </h2>
          <Button
            variant="ghost"
            size="sm"
            leftIcon={<RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />}
            onClick={() => void refreshPreflight()}
          >
            {t.flash.refreshScan}
          </Button>
        </div>

        <p className="text-xs text-fg-secondary leading-relaxed">{t.system.togoHostSafeDesc}</p>

        <div className="grid grid-cols-2 sm:grid-cols-3 gap-2 text-xs">
          <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
            <div className="text-fg-muted">{t.flash.firmware}</div>
            <div
              className={`font-semibold mt-0.5 uppercase ${hostPreflight.firmware === "legacy_bios" ? "text-danger-fg" : "text-success-fg"}`}
            >
              {hostPreflight.firmware}
              {hostPreflight.host_arch ? ` · ${hostPreflight.host_arch}` : ""}
            </div>
          </div>
          <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
            <div className="text-fg-muted">{t.flash.hostRam}</div>
            <div className="font-semibold mt-0.5">
              {hostPreflight.total_ram_bytes != null
                ? formatGiB(hostPreflight.total_ram_bytes)
                : "—"}
            </div>
          </div>
          <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle col-span-2 sm:col-span-1">
            <div className="text-fg-muted">{t.flash.hostCacheFree}</div>
            <div className={`font-semibold mt-0.5 ${cacheLow ? "text-warning-fg" : "text-success-fg"}`}>
              {cacheFree != null ? formatGiB(cacheFree) : "—"}
            </div>
          </div>
        </div>

        {cacheLow && cacheFree != null && (
          <div className="p-2.5 rounded-lg bg-warning-soft border border-warning-border text-xs text-warning-fg flex items-start gap-2">
            <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
            <span>{t.flash.hostCacheLowWarn((cacheFree / GIB).toFixed(1))}</span>
          </div>
        )}

        {l2gAdvisories.length > 0 && (
          <ul className="space-y-2" aria-label={t.flash.l2gCompatTitle}>
            {l2gAdvisories.map((adv) => {
              const loc = localizeAdvisory(adv, hostPreflight, uiLang);
              return (
                <li
                  key={`${adv.code}-${adv.title}`}
                  className={`p-2.5 rounded-lg border text-xs flex items-start gap-2 ${advisoryStyle(adv.severity)}`}
                >
                  <Info className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
                  <div className="min-w-0 space-y-0.5">
                    <div className="font-semibold">
                      <span className="uppercase text-[10px] mr-1.5 font-bold">
                        [{severityLabel(adv.severity)}]
                      </span>
                      {loc.title}
                    </div>
                    <p className="text-fg-primary leading-relaxed">{loc.detail}</p>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>
    );
  }

  // Full Flagship Dual-Boot Doctor + Installation Safety Policy (`usb_uefi`)
  const espFree = hostPreflight.esp_free_bytes ?? null;
  const espTone =
    espFree === null
      ? ""
      : espFree < 30 * MIB
        ? "text-danger-fg"
        : espFree < 40 * MIB
          ? "text-warning-fg"
          : "text-success-fg";
  const internalDisks = hostPreflight.internal_disks ?? [];
  const lockedSingleDisk =
    targetPcScope === "this_pc" &&
    internalDisks.length === 1 &&
    internalDisks[0]?.serial?.trim()
      ? internalDisks[0]
      : null;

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
    <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3.5">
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

      {/* Host Preflight Actions & Telemetry (This PC only; Other PC keeps host cache only to prevent mutating this host) */}
      {targetPcScope === "this_pc" ? (
        <>
          <div className="flex flex-wrap gap-1.5">
            {hostPreflight.fast_startup_enabled !== null && (
              <Button
                variant="secondary"
                size="sm"
                loading={busyAction === "fast"}
                leftIcon={<Wrench className="w-3.5 h-3.5" aria-hidden="true" />}
                onClick={() => setConfirmFastStartup((v) => !v)}
              >
                {hostPreflight.fast_startup_enabled
                  ? t.flash.disableFastStartup
                  : t.flash.enableFastStartup}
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

          {confirmFastStartup && hostPreflight.fast_startup_enabled !== null && (
            <div className="p-2.5 rounded-lg bg-warning-soft border border-warning-border text-xs flex flex-wrap items-center justify-between gap-2">
              <span className="text-warning-fg">{t.flash.fastStartupConfirmTitle}</span>
              <div className="flex items-center gap-1.5">
                <Button variant="secondary" size="sm" onClick={() => setConfirmFastStartup(false)}>
                  {t.modals.cancel}
                </Button>
                <Button
                  variant="primary"
                  size="sm"
                  loading={busyAction === "fast"}
                  onClick={() => {
                    setConfirmFastStartup(false);
                    const nextEnabled = !hostPreflight.fast_startup_enabled;
                    void runAction(
                      "fast",
                      async () => (await gflApi.setFastStartup(nextEnabled)).summary,
                    );
                  }}
                >
                  {t.flash.fastStartupConfirmBtn}
                </Button>
              </div>
            </div>
          )}

          {/* Hardware Telemetry Grid (including Host Cache Free) */}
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
            <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
              <div className="text-fg-muted">{t.flash.freeSpace}</div>
              <div className="font-semibold mt-0.5">
                {hostPreflight.max_internal_unallocated_bytes != null
                  ? formatGiB(hostPreflight.max_internal_unallocated_bytes)
                  : "—"}
              </div>
            </div>
            <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
              <div className="text-fg-muted">{t.flash.hostCacheFree}</div>
              <div
                className={`font-semibold mt-0.5 ${cacheLow ? "text-warning-fg" : "text-success-fg"}`}
              >
                {cacheFree != null ? formatGiB(cacheFree) : "—"}
              </div>
            </div>
          </div>
        </>
      ) : (
        <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle text-xs flex flex-wrap items-center justify-between gap-2">
          <div className="space-y-0.5 min-w-0">
            <p className="text-fg-secondary">{t.flash.otherPcScopeNotice}</p>
            {cacheFree != null && (
              <div className="text-fg-muted">
                {t.flash.hostCacheFree}:{" "}
                <strong className={cacheLow ? "text-warning-fg" : "text-fg-primary"}>
                  {formatGiB(cacheFree)}
                </strong>
              </div>
            )}
          </div>
          <Button
            variant="ghost"
            size="sm"
            leftIcon={<RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />}
            onClick={() => void refreshPreflight()}
          >
            {t.flash.refreshScan}
          </Button>
        </div>
      )}

      {cacheLow && cacheFree != null && (
        <div className="p-2.5 rounded-lg bg-warning-soft border border-warning-border text-xs text-warning-fg flex items-start gap-2">
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
          <span>{t.flash.hostCacheLowWarn((cacheFree / GIB).toFixed(1))}</span>
        </div>
      )}

      {targetPcScope === "this_pc" && hostPreflight.advisories.length > 0 && (
        <ul className="space-y-2" aria-label={t.flash.doctorTitle}>
          {hostPreflight.advisories.map((adv) => {
            const loc = localizeAdvisory(adv, hostPreflight, uiLang);
            return (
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
                    {loc.title}
                  </div>
                  <p className="text-fg-primary leading-relaxed">{loc.detail}</p>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {/* Installation Safety Policy (Co-located right beside Host Disk Preflight!) */}
      <div className="pt-3 border-t border-border-subtle space-y-2.5">
        <div className="text-xs font-semibold text-fg-primary">{t.system.safetyTitle}</div>
        <button
          type="button"
          aria-pressed={safetyMode === "interactive_storage"}
          onClick={() => setSafetyMode("interactive_storage")}
          className={`w-full text-left p-3 rounded-lg border transition cursor-pointer space-y-1 ${
            safetyMode === "interactive_storage"
              ? "bg-accent-soft border-accent-solid"
              : "bg-surface-1 border-border-subtle hover:border-border-control"
          }`}
        >
          <div className="flex items-center gap-1.5 text-xs font-semibold text-success-fg">
            <ShieldCheck className="w-4 h-4 shrink-0" aria-hidden="true" />
            <span>{t.system.safetySafe}</span>
          </div>
          <p className="text-xs text-fg-secondary">{t.system.safetySafeDesc}</p>
        </button>

        {safetyMode === "interactive_storage" && (
          <div className="flex flex-wrap items-center justify-between gap-2 px-1">
            <label
              htmlFor="gfl-select-dualboot-os"
              className="text-xs font-medium text-fg-secondary"
            >
              {t.personalize.dualbootDefaultLabel}
            </label>
            <select
              id="gfl-select-dualboot-os"
              value={experience.dualboot_default_os ?? "ubuntu"}
              onChange={(e) =>
                setExperience({ dualboot_default_os: e.target.value as DualBootDefaultOs })
              }
              className="h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs"
            >
              <option value="ubuntu">{t.personalize.dualbootUbuntu}</option>
              <option value="windows">{t.personalize.dualbootWindows}</option>
              <option value="saved">{t.personalize.dualbootSaved}</option>
            </select>
          </div>
        )}

        <Disclosure
          title={t.flash.safetyAdvancedWipe}
          defaultOpen={safetyMode === "full_wipe_unattended"}
        >
          <div className="space-y-2.5 pt-2">
            <button
              type="button"
              aria-pressed={safetyMode === "full_wipe_unattended"}
              onClick={() => setSafetyMode("full_wipe_unattended")}
              className={`w-full text-left p-3 rounded-lg border transition cursor-pointer space-y-1 ${
                safetyMode === "full_wipe_unattended"
                  ? "bg-danger-soft border-danger-solid"
                  : "bg-surface-1 border-border-subtle hover:border-border-control"
              }`}
            >
              <div className="flex items-center gap-1.5 text-xs font-semibold text-danger-fg">
                <ShieldAlert className="w-4 h-4 shrink-0" aria-hidden="true" />
                <span>{t.system.safetyWipe}</span>
              </div>
              <p className="text-xs text-fg-secondary">{t.system.safetyWipeDesc}</p>
            </button>

            {safetyMode === "full_wipe_unattended" && (
              <>
                <div
                  className={`p-2.5 rounded-lg border text-xs ${
                    lockedSingleDisk
                      ? "bg-danger-soft border-danger-border text-danger-fg font-medium"
                      : "bg-info-soft border-info-border text-info-fg"
                  }`}
                >
                  {lockedSingleDisk
                    ? t.flash.singleDiskLocked(
                        lockedSingleDisk.model,
                        lockedSingleDisk.serial ?? "",
                      )
                    : t.flash.singleDiskFallback}
                </div>

                {autoLogin && (
                  <div className="p-2.5 rounded-lg bg-danger-soft border border-danger-border text-xs text-danger-fg flex flex-wrap items-center justify-between gap-2">
                    <span>{t.validation.autoLoginFullWipe}</span>
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => setAutoLogin(false)}
                    >
                      {t.flash.fixAutoLoginInline}
                    </Button>
                  </div>
                )}
              </>
            )}
          </div>
        </Disclosure>
      </div>

      {actionMsg && (
        <div className="text-xs px-3 py-2 rounded-lg bg-surface-1 border border-border-subtle text-fg-secondary">
          {actionMsg}
        </div>
      )}
    </section>
  );
}
