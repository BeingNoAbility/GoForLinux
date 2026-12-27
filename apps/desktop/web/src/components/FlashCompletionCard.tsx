import { useEffect, useState } from "react";
import { CheckCircle2 } from "lucide-react";
import {
  OEM_BIOS_PROFILES,
  OEM_BRAND_ORDER,
  detectOemBrand,
  type OemBrandId,
} from "../lib/oemBiosProfiles";
import { buildOfflineCheatSheetText, renderQrSvgPath } from "../lib/qr";
import { useAppStore } from "../store/appStore";
import type { BuildResult } from "../types/gfl";
import { LinuxToGoDoneGuide } from "./LinuxToGoFlashPanel";

export function FlashCompletionCard({ buildResult }: { buildResult: BuildResult }) {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const catalog = useAppStore((s) => s.catalog);
  const distroId = useAppStore((s) => s.distroId);
  const safetyMode = useAppStore((s) => s.safetyMode);
  const username = useAppStore((s) => s.username);
  const hostname = useAppStore((s) => s.hostname);
  const hostPreflight = useAppStore((s) => s.hostPreflight);

  const [brandTouched, setBrandTouched] = useState(false);
  const [brandId, setBrandId] = useState<OemBrandId>(() => detectOemBrand(hostPreflight));

  useEffect(() => {
    if (!brandTouched && hostPreflight) {
      setBrandId(detectOemBrand(hostPreflight));
    }
  }, [hostPreflight, brandTouched]);

  const distroName =
    catalog.distros.find((d) => d.id === distroId)?.name ?? "Ubuntu 26.04 LTS";
  const oem = OEM_BIOS_PROFILES[brandId];
  const isL2g = buildResult.mode === "linux_to_go";
  const qrText = buildOfflineCheatSheetText({
    distroName,
    username: username || "linuxuser",
    hostname: hostname || "linux-pc",
    safetyMode,
    isLinuxToGo: isL2g,
    oemBrand: oem.brandName,
    bootHotkey: oem.bootMenuKey,
    biosSetupKey: oem.biosSetupKey,
    vmdTip: !isL2g && hostPreflight?.intel_rst_vmd_active ? oem.qrVmdHint[uiLang] : null,
    uiLang,
  });
  const qrSvg = renderQrSvgPath(qrText, "M");

  return (
    <section className="rounded-xl bg-success-soft border border-success-border p-4 space-y-4">
      <div className="flex items-start gap-2.5 text-success-fg">
        <CheckCircle2 className="w-5 h-5 shrink-0 mt-0.5" aria-hidden="true" />
        <div>
          <div className="font-semibold text-sm">{t.flash.doneTitle}</div>
          <div className="text-xs mt-0.5 text-fg-primary">{buildResult.summary}</div>
        </div>
      </div>

      {isL2g && (
        <LinuxToGoDoneGuide detectedBrand={oem.brandName} detectedBootKey={oem.bootMenuKey} />
      )}

      {(buildResult.mode === "usb_uefi" || isL2g) && qrSvg && (
        <div className="rounded-xl bg-surface-2 border border-border-subtle p-3.5 flex flex-col sm:flex-row items-center gap-4">
          <svg
            viewBox={`0 0 ${qrSvg.viewBoxSize} ${qrSvg.viewBoxSize}`}
            className="w-36 h-36 bg-white rounded-lg p-1 shrink-0"
            role="img"
            aria-label={t.flash.qrTitle}
          >
            <rect width="100%" height="100%" fill="#ffffff" />
            <path d={qrSvg.pathD} fill="#0f172a" />
          </svg>
          <div className="space-y-2 min-w-0 flex-1">
            <div className="font-semibold text-xs">{t.flash.qrTitle}</div>
            <p className="text-xs text-fg-secondary">{t.flash.qrSubtitle}</p>
            <div className="flex flex-wrap gap-1">
              {OEM_BRAND_ORDER.map((b) => (
                <button
                  key={b}
                  type="button"
                  onClick={() => {
                    setBrandTouched(true);
                    setBrandId(b);
                  }}
                  className={`px-2 py-0.5 rounded text-[11px] border cursor-pointer ${
                    brandId === b
                      ? "bg-accent-solid text-accent-on border-accent-solid"
                      : "bg-surface-1 text-fg-secondary border-border-subtle"
                  }`}
                >
                  {OEM_BIOS_PROFILES[b].pillLabel[uiLang]}
                </button>
              ))}
            </div>
            <pre className="text-[11px] font-mono bg-surface-1 p-2 rounded border border-border-subtle whitespace-pre-wrap">
              {qrText}
            </pre>
          </div>
        </div>
      )}
    </section>
  );
}
