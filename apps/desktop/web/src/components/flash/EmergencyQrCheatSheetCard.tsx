import { useMemo, useState } from "react";
import { QrCode } from "lucide-react";
import type { UiLang } from "../../i18n";
import type { Dictionary } from "../../i18n/en";
import {
  OEM_BIOS_PROFILES,
  OEM_BRAND_ORDER,
  resolveTargetOemGuidance,
  type OemBrandId,
} from "../../lib/oemBiosProfiles";
import {
  buildOfflineCheatSheetText,
  getInstallerDiskStepGuidance,
  renderQrSvgPath,
} from "../../lib/qr";
import type { HostPreflightReport, SafetyMode } from "../../types/gfl";

export function EmergencyQrCheatSheetCard({
  distroId,
  distroName,
  username,
  hostname,
  safetyMode,
  isLinuxToGo,
  hostPreflight,
  uiLang,
  t,
}: {
  distroId: string;
  distroName: string;
  username: string;
  hostname: string;
  safetyMode: SafetyMode;
  isLinuxToGo: boolean;
  hostPreflight: HostPreflightReport | null;
  uiLang: UiLang;
  t: Dictionary;
}) {
  const [selectedBrand, setSelectedBrand] = useState<OemBrandId>("auto");

  const resolvedOem = useMemo(
    () => resolveTargetOemGuidance(selectedBrand, hostPreflight, uiLang),
    [hostPreflight, selectedBrand, uiLang],
  );

  const cheatSheetQr = useMemo(() => {
    const text = buildOfflineCheatSheetText({
      distroId,
      distroName,
      username: username.trim() || "linux",
      hostname: hostname.trim() || "linux-pc",
      safetyMode,
      isLinuxToGo,
      oemBrand: resolvedOem.brandName,
      bootHotkey: resolvedOem.bootMenuKey,
      biosSetupKey: resolvedOem.biosSetupKey,
      vmdTip: isLinuxToGo ? null : resolvedOem.qrVmdHint,
      uiLang,
    });
    return renderQrSvgPath(text);
  }, [
    distroId,
    distroName,
    hostname,
    isLinuxToGo,
    resolvedOem.biosSetupKey,
    resolvedOem.bootMenuKey,
    resolvedOem.brandName,
    resolvedOem.qrVmdHint,
    safetyMode,
    uiLang,
    username,
  ]);

  const bootKeySummary = resolvedOem.brandName
    ? `${resolvedOem.brandName} · ${resolvedOem.bootMenuKey}`
    : resolvedOem.bootMenuKey;

  const isArmed = !isLinuxToGo && safetyMode === "full_wipe_unattended";

  return (
    <div className="rounded-md bg-surface-2 border border-white/[0.1] p-3.5 space-y-3">
      <div className="space-y-1.5">
        <div className="text-[11px] font-medium text-zinc-300">
          {t.flashExtras.oemQr.brandPickerLabel}
        </div>
        <div
          role="radiogroup"
          aria-label={t.flashExtras.oemQr.brandPickerLabel}
          className="flex flex-wrap gap-1.5"
        >
          {OEM_BRAND_ORDER.map((brandId) => {
            const prof = OEM_BIOS_PROFILES[brandId];
            const active = selectedBrand === brandId;
            return (
              <button
                key={brandId}
                type="button"
                role="radio"
                aria-checked={active}
                onClick={() => setSelectedBrand(brandId)}
                className={`h-6 px-2.5 rounded text-[11px] font-medium border transition cursor-pointer ${
                  active
                    ? "bg-emerald-500/20 border-emerald-500/50 text-emerald-200 font-semibold"
                    : "bg-surface-3 hover:bg-surface-hover border-white/[0.08] text-zinc-400 hover:text-zinc-200"
                }`}
              >
                {prof.pillLabel[uiLang]}
              </button>
            );
          })}
        </div>
      </div>

      <div className="flex flex-col sm:flex-row items-start sm:items-center gap-3.5">
        <div className="p-1.5 rounded-md bg-white shrink-0">
          <svg
            viewBox={`0 0 ${cheatSheetQr.viewBoxSize} ${cheatSheetQr.viewBoxSize}`}
            width={96}
            height={96}
            shapeRendering="crispEdges"
            role="img"
            aria-label={t.flashExtras.cheatSheetTitle}
          >
            <rect
              width={cheatSheetQr.viewBoxSize}
              height={cheatSheetQr.viewBoxSize}
              fill="#ffffff"
            />
            <path d={cheatSheetQr.pathD} fill="#09090b" />
          </svg>
        </div>

        <div className="min-w-0 flex-1 space-y-2 w-full">
          <div>
            <div className="flex items-center gap-1.5 text-xs font-semibold text-zinc-100">
              <QrCode className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
              <span>{t.flashExtras.cheatSheetTitle}</span>
            </div>
            <p className="text-[11px] text-zinc-400 mt-0.5">
              {t.flashExtras.cheatSheetSubtitle}
            </p>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5 text-xs">
            <div className="rounded bg-surface-3 px-2.5 py-1.5 border border-white/[0.06]">
              <div className="text-[10px] text-zinc-400">
                {t.flashExtras.cheatSheetBootKeyLabel} ·{" "}
                {t.flashExtras.oemQr.biosSetupKeyLabel}
              </div>
              <div className="font-mono font-semibold text-emerald-300 truncate">
                {bootKeySummary}{" "}
                <span className="text-zinc-400 font-normal">
                  (BIOS: {resolvedOem.biosSetupKey})
                </span>
              </div>
            </div>

            <div className="rounded bg-surface-3 px-2.5 py-1.5 border border-white/[0.06]">
              <div className="text-[10px] text-zinc-400">
                {t.flashExtras.cheatSheetAccountLabel}
              </div>
              <div className="font-mono font-semibold text-zinc-100 truncate">
                {username.trim() || "linux"}@{hostname.trim() || "linux-pc"}
              </div>
            </div>

            <div className="rounded bg-surface-3 px-2.5 py-1.5 border border-white/[0.06]">
              <div className="text-[10px] text-zinc-400">
                {t.flashExtras.cheatSheetEntryLabel}
              </div>
              <div className="font-mono text-zinc-200 truncate">
                {isLinuxToGo
                  ? "Linux To Go Portable SSD"
                  : isArmed
                    ? "Full Unattended Wipe"
                    : "Safe Preconfigured Install"}
              </div>
            </div>

            <div className="rounded bg-surface-3 px-2.5 py-1.5 border border-white/[0.06]">
              <div className="text-[10px] text-zinc-400">
                {t.flashExtras.cheatSheetDiskTipLabel}
              </div>
              <div className="text-zinc-200 leading-snug break-words">
                {getInstallerDiskStepGuidance(
                  distroId,
                  safetyMode,
                  uiLang,
                  isLinuxToGo,
                )}
              </div>
            </div>
          </div>
        </div>
      </div>

      <div className="rounded bg-surface-3 border border-white/[0.07] px-3 py-2 text-[11.5px] text-zinc-300 leading-relaxed">
        <span className="font-semibold text-emerald-300">
          {t.flashExtras.oemQr.vmdTipLabel}:{" "}
        </span>
        <span>{resolvedOem.vmdTip}</span>
      </div>
    </div>
  );
}
