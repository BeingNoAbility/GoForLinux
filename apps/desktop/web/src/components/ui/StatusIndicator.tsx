import { AlertTriangle, CheckCircle2, Info, Loader2, XCircle } from "lucide-react";

export type StatusTone = "success" | "warning" | "danger" | "info" | "loading";

export interface StatusIndicatorProps {
  tone: StatusTone;
  label?: string;
  /** Accessible screen-reader prefix (defaults to capitalized tone). */
  srPrefix?: string;
  size?: "sm" | "md";
  className?: string;
}

const TONE_STYLE: Record<StatusTone, string> = {
  success: "text-emerald-300",
  warning: "text-amber-300",
  danger: "text-rose-300",
  info: "text-sky-300",
  loading: "text-emerald-300",
};

/**
 * Color-blind-safe status indicator combining distinct geometric icon shape + hue + `sr-only` text
 * (replaces bare colored dots that violate WCAG 1.4.1 Use of Color).
 */
export function StatusIndicator({
  tone,
  label,
  srPrefix,
  size = "sm",
  className = "",
}: StatusIndicatorProps) {
  const iconClass =
    size === "md" ? "w-4 h-4 shrink-0" : "w-3.5 h-3.5 shrink-0";
  const prefix = srPrefix ?? tone;

  const icon =
    tone === "success" ? (
      <CheckCircle2 className={iconClass} aria-hidden="true" />
    ) : tone === "warning" ? (
      <AlertTriangle className={iconClass} aria-hidden="true" />
    ) : tone === "danger" ? (
      <XCircle className={iconClass} aria-hidden="true" />
    ) : tone === "loading" ? (
      <Loader2
        className={`${iconClass} animate-spin motion-reduce:animate-none`}
        aria-hidden="true"
      />
    ) : (
      <Info className={iconClass} aria-hidden="true" />
    );

  return (
    <span
      className={`inline-flex items-center gap-1.5 text-xs font-medium ${TONE_STYLE[tone]} ${className}`}
    >
      {icon}
      <span className="sr-only">{prefix}: </span>
      {label && <span>{label}</span>}
    </span>
  );
}
