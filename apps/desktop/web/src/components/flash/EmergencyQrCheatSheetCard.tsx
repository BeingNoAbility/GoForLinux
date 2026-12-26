import { useMemo, useState } from "react";
import * as RadioGroup from "@radix-ui/react-radio-group";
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
import type {
  HostPreflightReport,
  OutputMode,
  SafetyMode,
} from "../../types/gfl";

export function EmergencyQrCheatSheetCard({
  distroId,
  distroName,
  username,
  hostname,
  targetLocale,
  safetyMode,
  isLinuxToGo,
  outputMode,
  showWindowsFormatPopupWarning,
  hostPreflight,
  uiLang,
  t,
}: {
  distroId: string;
  distroName: string;
  username: string;
  hostname: string;
  targetLocale?: string;
  safetyMode: SafetyMode;
  isLinuxToGo: boolean;
  outputMode?: OutputMode;
  showWindowsFormatPopupWarning?: boolean;
  hostPreflight: HostPreflightReport | null;
  uiLang: UiLang;
  t: Dictionary;
}) {
  const [selectedBrand, setSelectedBrand] = useState<OemBrandId>("auto");
  const effectiveMode: OutputMode =
    outputMode ?? (isLinuxToGo ? "linux_to_go" : "usb_uefi");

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
      targetLocale,
      safetyMode,
      isLinuxToGo,
      outputMode: effectiveMode,
      showWindowsFormatPopupWarning,
      oemBrand: resolvedOem.brandName,
      bootHotkey: resolvedOem.bootMenuKey,
      biosSetupKey: resolvedOem.biosSetupKey,
      vmdTip: isLinuxToGo ? null : resolvedOem.qrVmdHint,
      uiLang,
    });
    // ECC Level M with <=220 byte compact payload for ultra-crisp 168px monitor scanning
    return renderQrSvgPath(text, "M");
  }, [
    distroId,
    distroName,
    effectiveMode,
    hostname,
    isLinuxToGo,
    resolvedOem.biosSetupKey,
    resolvedOem.bootMenuKey,
    resolvedOem.brandName,
    resolvedOem.qrVmdHint,
    safetyMode,
    showWindowsFormatPopupWarning,
    targetLocale,
    uiLang,
    username,
  ]);

  const bootKeySummary = resolvedOem.brandName
    ? `${resolvedOem.brandName} · ${resolvedOem.bootMenuKey}`
    : resolvedOem.bootMenuKey;

  const isArmed = !isLinuxToGo && safetyMode === "full_wipe_unattended";

  return (
    <div className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3.5">
      <div className="space-y-1.5">
        <div className="text-xs font-medium text-fg-secondary">
          {t.flashExtras.oemQr.brandPickerLabel}
        </div>
        <RadioGroup.Root
          value={selectedBrand}
          onValueChange={(v) => setSelectedBrand(v as OemBrandId)}
          aria-label={t.flashExtras.oemQr.brandPickerLabel}
          className="flex flex-wrap gap-1.5"
        >
          {OEM_BRAND_ORDER.map((brandId) => {
            const prof = OEM_BIOS_PROFILES[brandId];
            return (
              <RadioGroup.Item
                key={brandId}
                value={brandId}
                className="gfl-touch-target h-7 px-2.5 rounded-md text-xs font-medium border transition cursor-pointer select-none bg-surface-well hover:bg-surface-hover border-border-subtle text-fg-muted hover:text-fg-primary data-[state=checked]:bg-accent-soft data-[state=checked]:border-accent-solid data-[state=checked]:text-accent-fg data-[state=checked]:font-semibold"
              >
                {prof.pillLabel[uiLang]}
              </RadioGroup.Item>
            );
          })}
        </RadioGroup.Root>
      </div>

      <div className="flex flex-col @md:flex-row items-center @md:items-start gap-4">
        {cheatSheetQr && (
          <div className="p-2 rounded-lg bg-white border border-border-subtle shrink-0 shadow-card">
            <svg
              viewBox={`0 0 ${cheatSheetQr.viewBoxSize} ${cheatSheetQr.viewBoxSize}`}
              width={168}
              height={168}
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
        )}

        <div className="min-w-0 flex-1 space-y-2.5 w-full">
          <div>
            <div className="flex items-center gap-1.5 text-xs font-semibold text-fg-primary">
              <QrCode className="w-4 h-4 text-accent-fg shrink-0" />
              <span>{t.flashExtras.cheatSheetTitle}</span>
            </div>
            <p className="text-xs text-fg-muted mt-0.5 leading-relaxed">
              {t.flashExtras.cheatSheetSubtitle}
            </p>
          </div>

          <div className="grid grid-cols-1 @sm:grid-cols-2 gap-2 text-xs">
            <div className="rounded-md bg-surface-well px-3 py-2 border border-border-subtle">
              <div className="text-[11px] text-fg-muted">
                {t.flashExtras.cheatSheetBootKeyLabel} ·{" "}
                {t.flashExtras.oemQr.biosSetupKeyLabel}
              </div>
              <div className="font-mono font-semibold text-accent-fg break-words mt-0.5">
                {bootKeySummary}{" "}
                <span className="text-fg-muted font-normal">
                  (BIOS: {resolvedOem.biosSetupKey})
                </span>
              </div>
            </div>

            <div className="rounded-md bg-surface-well px-3 py-2 border border-border-subtle">
              <div className="text-[11px] text-fg-muted">
                {t.flashExtras.cheatSheetAccountLabel}
              </div>
              <div className="font-mono font-semibold text-fg-primary truncate mt-0.5">
                {username.trim() || "linux"}@{hostname.trim() || "linux-pc"}
              </div>
            </div>

            {isLinuxToGo ? (
              <div className="@sm:col-span-2 rounded-md bg-surface-well px-3 py-2 border border-border-subtle">
                <div className="text-[11px] text-fg-muted">
                  {t.v05.flash.completionToGoBootActionLabel}
                </div>
                <div className="text-fg-primary font-medium mt-0.5">
                  {t.v05.flash.completionToGoBootActionValue}
                </div>
              </div>
            ) : (
              <>
                <div className="rounded-md bg-surface-well px-3 py-2 border border-border-subtle">
                  <div className="text-[11px] text-fg-muted">
                    {t.flashExtras.cheatSheetEntryLabel}
                  </div>
                  <div className="text-fg-primary font-medium mt-0.5 break-words">
                    {effectiveMode === "ventoy_bundle"
                      ? isArmed
                        ? "Ventoy → ISO → Full Wipe YAML"
                        : "Ventoy → ISO → Safe Install YAML"
                      : isArmed
                        ? t.v05.flash.completionEntryWipe
                        : t.v05.flash.completionEntrySafe}
                  </div>
                </div>

                <div className="rounded-md bg-surface-well px-3 py-2 border border-border-subtle">
                  <div className="text-[11px] text-fg-muted">
                    {t.flashExtras.cheatSheetDiskTipLabel}
                  </div>
                  <div className="text-fg-primary leading-snug break-words mt-0.5">
                    {getInstallerDiskStepGuidance(
                      distroId,
                      safetyMode,
                      uiLang,
                      false,
                      targetLocale,
                    )}
                  </div>
                </div>
              </>
            )}
          </div>
        </div>
      </div>

      {!isLinuxToGo && (
        <div className="rounded-md bg-surface-well border border-border-subtle px-3 py-2 text-xs text-fg-secondary leading-relaxed">
          <span className="font-semibold text-accent-fg">
            {t.flashExtras.oemQr.vmdTipLabel}:{" "}
          </span>
          <span>{resolvedOem.vmdTip}</span>
        </div>
      )}
    </div>
  );
}
