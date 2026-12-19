import {
  AlertTriangle,
  Check,
  Copy,
  ExternalLink,
  RefreshCw,
} from "lucide-react";
import type { UiLang } from "../../i18n";
import type { Dictionary } from "../../i18n/en";
import type { PreflightAdvisory } from "../../types/gfl";
import { Button } from "../ui/Button";

export interface DualBootChecklistProps {
  advisories: PreflightAdvisory[];
  checkedAdvisories: Record<string, boolean>;
  onToggleChecked: (code: string) => void;
  refreshingPreflight: boolean;
  onRefreshPreflight: () => Promise<void>;
  showDiskMgmtShortcut: boolean;
  showPowerCfgShortcut: boolean;
  onOpenDiskMgmt: () => Promise<void>;
  onOpenPowerCfg: () => Promise<void>;
  vmdCopied: boolean;
  onCopyVmdCommand: () => void;
  actionError: string | null;
  uiLang: UiLang;
  t: Dictionary;
  className?: string;
}

export function DualBootChecklist({
  advisories,
  checkedAdvisories,
  onToggleChecked,
  refreshingPreflight,
  onRefreshPreflight,
  showDiskMgmtShortcut,
  showPowerCfgShortcut,
  onOpenDiskMgmt,
  onOpenPowerCfg,
  vmdCopied,
  onCopyVmdCommand,
  actionError,
  uiLang,
  t,
  className = "",
}: DualBootChecklistProps) {
  if (advisories.length === 0) return null;

  return (
    <div
      data-testid="dualboot-preflight-checklist"
      className={`space-y-2.5 ${className}`}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-xs font-semibold text-warning-fg flex items-center gap-1.5">
          <AlertTriangle className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span>{t.v05.flash.prepChecklistTitle}</span>
        </span>
        <Button
          variant="secondary"
          size="sm"
          loading={refreshingPreflight}
          onClick={() => void onRefreshPreflight()}
          leftIcon={
            !refreshingPreflight ? <RefreshCw className="w-3.5 h-3.5" /> : undefined
          }
        >
          {refreshingPreflight
            ? t.v05.flash.prepRecheckingBtn
            : t.v05.flash.prepRecheckBtn}
        </Button>
      </div>

      <div className="space-y-2">
        {advisories.map((adv) => {
          const copy = t.preflight.advisoryCopy[adv.code];
          const titleText =
            uiLang === "en" && adv.title
              ? adv.title
              : (copy?.title ?? adv.title);
          const detailText =
            uiLang === "en" && adv.detail
              ? adv.detail
              : (copy?.detail ?? adv.detail);
          const isBlocker = adv.severity === "blocker";
          const isChecked = Boolean(checkedAdvisories[adv.code]);
          const showDiskMgmtBtn =
            adv.code === "low_unallocated_disk_space" && showDiskMgmtShortcut;
          const showPowerCfgBtn =
            adv.code === "fast_startup_enabled" && showPowerCfgShortcut;
          const isVmd = adv.code === "intel_rst_vmd_active";

          return (
            <div
              key={adv.code}
              className={`rounded-lg p-3 border text-xs space-y-2 ${
                isChecked
                  ? "bg-surface-well border-accent-border opacity-80"
                  : isBlocker
                    ? "bg-danger-soft border-danger-border"
                    : "bg-warning-soft border-warning-border"
              }`}
            >
              <div className="flex flex-col @md:flex-row @md:items-center justify-between gap-2">
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={isChecked}
                  onClick={() => onToggleChecked(adv.code)}
                  className="text-left inline-flex items-start gap-2 font-semibold text-fg-primary cursor-pointer"
                >
                  <span
                    className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                      isChecked
                        ? "bg-accent-solid border-accent-solid text-accent-on"
                        : "bg-surface-2 border-border-control text-transparent"
                    }`}
                  >
                    <Check className="w-3 h-3 stroke-[3]" />
                  </span>
                  <span className={isChecked ? "line-through text-fg-muted" : ""}>
                    {titleText}
                  </span>
                </button>

                <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                  {showDiskMgmtBtn && (
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => void onOpenDiskMgmt()}
                      leftIcon={<ExternalLink className="w-3 h-3" />}
                    >
                      {t.flashExtras.openDiskMgmtBtn}
                    </Button>
                  )}
                  {showPowerCfgBtn && (
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => void onOpenPowerCfg()}
                      leftIcon={<ExternalLink className="w-3 h-3" />}
                    >
                      {t.flashExtras.openPowerCfgBtn}
                    </Button>
                  )}
                </div>
              </div>

              {detailText && (
                <p className="text-fg-secondary leading-relaxed pl-6">
                  {detailText}
                </p>
              )}

              {isVmd && (
                <div className="ml-6 rounded-lg bg-surface-well border border-border-subtle p-3 space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-semibold text-warning-fg">
                      {t.v05.flash.vmdGuideTitle}
                    </span>
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={onCopyVmdCommand}
                      leftIcon={
                        vmdCopied ? (
                          <Check className="w-3 h-3 text-success-fg" />
                        ) : (
                          <Copy className="w-3 h-3" />
                        )
                      }
                    >
                      {vmdCopied
                        ? t.v05.flash.vmdCopiedCmd
                        : t.v05.flash.vmdCopyCmdBtn}
                    </Button>
                  </div>
                  <ol className="space-y-1 text-fg-secondary leading-relaxed">
                    {t.v05.flash.vmdSteps.map((step) => (
                      <li key={step}>{step}</li>
                    ))}
                  </ol>
                </div>
              )}
            </div>
          );
        })}
      </div>

      {actionError && (
        <div className="text-xs text-danger-fg font-mono">{actionError}</div>
      )}
    </div>
  );
}
