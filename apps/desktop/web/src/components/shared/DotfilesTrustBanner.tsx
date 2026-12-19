import { Check, ShieldAlert } from "lucide-react";
import type { Dictionary } from "../../i18n/en";

export interface DotfilesTrustBannerProps {
  pendingRepo: string | null;
  allowed: boolean;
  onToggleAllow: (allow: boolean) => void;
  t: Dictionary;
  className?: string;
}

/**
 * Explicit opt-in trust confirmation banner shown whenever an imported third-party recipe
 * requests cloning an external HTTPS `dotfiles_repo` (prevents silent execution in both Guided & Expert modes).
 */
export function DotfilesTrustBanner({
  pendingRepo,
  allowed,
  onToggleAllow,
  t,
  className = "",
}: DotfilesTrustBannerProps) {
  if (!pendingRepo) return null;

  return (
    <div
      data-testid="dotfiles-trust-banner"
      className={`rounded-lg bg-warning-soft border border-warning-border p-3 space-y-2 text-xs ${className}`}
    >
      <div className="flex items-start gap-2">
        <ShieldAlert
          className="w-4 h-4 text-warning-fg shrink-0 mt-0.5"
          aria-hidden="true"
        />
        <div className="space-y-1 min-w-0">
          <div className="font-semibold text-fg-primary">
            {t.step1.pendingDotfilesTitle}
          </div>
          <p className="text-fg-secondary leading-relaxed">
            {t.step1.pendingDotfilesDetail}
          </p>
          <div className="font-mono text-[11px] text-warning-fg bg-surface-well border border-border-subtle rounded px-2 py-1 break-all">
            {pendingRepo}
          </div>
        </div>
      </div>
      <button
        type="button"
        role="checkbox"
        aria-checked={allowed}
        onClick={() => onToggleAllow(!allowed)}
        className="gfl-touch-target inline-flex items-center gap-2 text-xs font-medium text-fg-primary pl-6 cursor-pointer select-none"
      >
        <span
          className={`w-4 h-4 rounded flex items-center justify-center border ${
            allowed
              ? "bg-accent-solid border-accent-solid text-accent-on"
              : "bg-surface-well border-border-control text-transparent"
          }`}
        >
          <Check className="w-3 h-3 stroke-[2.75]" />
        </span>
        <span>{t.step1.pendingDotfilesAllow}</span>
      </button>
    </div>
  );
}
