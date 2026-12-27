import { Check } from "lucide-react";

export interface ToggleProps {
  id?: string;
  checked: boolean;
  disabled?: boolean;
  inline?: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  description?: string;
  className?: string;
}

/**
 * Accessible checkbox-role toggle matching GoForLinux's semantic dual-theme design tokens
 * and `gfl-touch-target` touch ergonomics.
 */
export function Toggle({
  id,
  checked,
  disabled = false,
  inline = false,
  onChange,
  label,
  description,
  className = "",
}: ToggleProps) {
  return (
    <button
      id={id}
      type="button"
      role="checkbox"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`gfl-touch-target text-left gap-2.5 text-xs cursor-pointer select-none disabled:opacity-50 disabled:cursor-not-allowed ${
        inline ? "inline-flex items-center w-auto" : "flex items-start w-full"
      } ${className}`}
    >
      <span
        aria-hidden="true"
        className={`${inline ? "" : "mt-0.5"} w-4 h-4 rounded flex items-center justify-center border transition shrink-0 ${
          checked
            ? "bg-accent-solid border-accent-solid text-accent-on"
            : "bg-surface-well border-border-control text-transparent"
        }`}
      >
        <Check className="w-3 h-3 stroke-[2.75]" />
      </span>
      <span className={`space-y-0.5 min-w-0 ${inline ? "" : "flex-1"}`}>
        <span className="block font-semibold text-fg-primary leading-snug">
          {label}
        </span>
        {description && (
          <span className="block text-fg-muted leading-relaxed">
            {description}
          </span>
        )}
      </span>
    </button>
  );
}
