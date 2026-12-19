import { useId, useState, type ReactNode } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";

export interface DisclosureProps {
  title: ReactNode;
  summary?: ReactNode;
  badge?: ReactNode;
  defaultOpen?: boolean;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  className?: string;
  bodyClassName?: string;
  children: ReactNode;
}

/**
 * Accessible disclosure / collapsible panel with `aria-expanded`, `aria-controls`,
 * and >= 44px touch target sizing on touchscreens.
 */
export function Disclosure({
  title,
  summary,
  badge,
  defaultOpen = false,
  open: controlledOpen,
  onOpenChange,
  className = "",
  bodyClassName = "pt-3 space-y-3",
  children,
}: DisclosureProps) {
  const [uncontrolledOpen, setUncontrolledOpen] = useState(defaultOpen);
  const isControlled = controlledOpen !== undefined;
  const isOpen = isControlled ? controlledOpen : uncontrolledOpen;
  const contentId = useId();

  const toggle = () => {
    const next = !isOpen;
    if (!isControlled) setUncontrolledOpen(next);
    onOpenChange?.(next);
  };

  return (
    <div
      className={`rounded-xl border border-border-subtle bg-surface-2 shadow-card ${className}`}
    >
      <button
        type="button"
        aria-expanded={isOpen}
        aria-controls={contentId}
        onClick={toggle}
        className="gfl-touch-target w-full px-3.5 py-2.5 flex items-center justify-between gap-2 text-left rounded-xl enabled:hover:bg-surface-hover-soft transition cursor-pointer select-none disabled:cursor-not-allowed"
      >
        <div className="min-w-0 flex items-center gap-2">
          {isOpen ? (
            <ChevronDown
              className="w-4 h-4 text-fg-muted shrink-0"
              aria-hidden="true"
            />
          ) : (
            <ChevronRight
              className="w-4 h-4 text-fg-muted shrink-0"
              aria-hidden="true"
            />
          )}
          <div className="min-w-0">
            <div className="text-xs font-semibold text-fg-primary flex items-center gap-2 flex-wrap">
              {title}
              {badge}
            </div>
            {summary && !isOpen && (
              <div className="text-[11.5px] text-fg-muted truncate mt-0.5">
                {summary}
              </div>
            )}
          </div>
        </div>
      </button>
      {isOpen && (
        <div
          id={contentId}
          className={`px-3.5 pb-3.5 border-t border-border-subtle ${bodyClassName}`}
        >
          {children}
        </div>
      )}
    </div>
  );
}
