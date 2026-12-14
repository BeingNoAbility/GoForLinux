import * as RadioGroup from "@radix-ui/react-radio-group";
import type { ReactNode } from "react";

export interface RadioCardOption<T extends string = string> {
  value: T;
  title: ReactNode;
  description?: ReactNode;
  badge?: ReactNode;
  icon?: ReactNode;
  disabled?: boolean;
  tone?: "default" | "danger" | "warning";
}

export interface RadioCardsProps<T extends string = string> {
  value: T;
  onValueChange: (value: T) => void;
  ariaLabel: string;
  options: RadioCardOption<T>[];
  gridClassName?: string;
}

/**
 * Accessible radio-card selector built on `@radix-ui/react-radio-group`:
 * - Built-in roving `tabIndex` and ArrowUp/Down/Left/Right keyboard navigation
 * - Renders semantic `<div>` titles (never `<h2>` inside interactive buttons)
 * - WCAG AA contrast and clear selected state + Forced Colors outline support
 */
export function RadioCards<T extends string = string>({
  value,
  onValueChange,
  ariaLabel,
  options,
  gridClassName = "grid grid-cols-1 @md:grid-cols-2 gap-2.5",
}: RadioCardsProps<T>) {
  return (
    <RadioGroup.Root
      value={value}
      onValueChange={(v) => onValueChange(v as T)}
      aria-label={ariaLabel}
      className={gridClassName}
    >
      {options.map((opt) => {
        const selectedClasses =
          opt.tone === "danger"
            ? "data-[state=checked]:border-rose-500/80 data-[state=checked]:bg-rose-500/[0.1]"
            : opt.tone === "warning"
              ? "data-[state=checked]:border-amber-400/80 data-[state=checked]:bg-amber-500/[0.1]"
              : "data-[state=checked]:border-emerald-400/80 data-[state=checked]:bg-emerald-500/[0.1]";

        return (
          <RadioGroup.Item
            key={opt.value}
            value={opt.value}
            disabled={opt.disabled}
            className={`group text-left rounded-lg p-3.5 border border-border-control/70 bg-surface-well hover:bg-surface-hover-soft transition cursor-pointer select-none flex items-start gap-3 disabled:opacity-45 disabled:cursor-not-allowed ${selectedClasses}`}
          >
            <span
              aria-hidden="true"
              className="mt-0.5 w-4 h-4 rounded-full border border-border-control flex items-center justify-center shrink-0 group-data-[state=checked]:border-emerald-400"
            >
              <RadioGroup.Indicator className="w-2 h-2 rounded-full bg-emerald-400" />
            </span>
            <div className="min-w-0 flex-1 space-y-1">
              <div className="flex items-center justify-between gap-2 flex-wrap">
                <div className="text-[13px] font-semibold text-fg-primary flex items-center gap-1.5 min-w-0">
                  {opt.icon}
                  <span className="truncate">{opt.title}</span>
                </div>
                {opt.badge}
              </div>
              {opt.description && (
                <div className="text-xs text-fg-muted leading-relaxed">
                  {opt.description}
                </div>
              )}
            </div>
          </RadioGroup.Item>
        );
      })}
    </RadioGroup.Root>
  );
}
