import * as RadixTabs from "@radix-ui/react-tabs";
import type { ReactNode } from "react";

export interface TabItem {
  value: string;
  label: ReactNode;
  badge?: ReactNode;
  disabled?: boolean;
}

export interface TabsProps {
  value: string;
  onValueChange: (value: string) => void;
  ariaLabel?: string;
  items: TabItem[];
  listClassName?: string;
  children?: ReactNode;
}

/**
 * Accessible Tabs primitive built on `@radix-ui/react-tabs` with arrow-key roving focus,
 * proper `tablist`/`tab`/`tabpanel` roles, and WCAG AA contrast.
 */
export function Tabs({
  value,
  onValueChange,
  ariaLabel,
  items,
  listClassName = "",
  children,
}: TabsProps) {
  return (
    <RadixTabs.Root value={value} onValueChange={onValueChange}>
      <RadixTabs.List
        aria-label={ariaLabel}
        className={`inline-flex items-center gap-1 rounded-lg bg-surface-well p-1 border border-border-subtle ${listClassName}`}
      >
        {items.map((item) => (
          <RadixTabs.Trigger
            key={item.value}
            value={item.value}
            disabled={item.disabled}
            className="gfl-touch-target inline-flex items-center justify-center gap-1.5 px-3 h-8 rounded-md text-xs font-medium text-fg-muted hover:text-fg-primary transition cursor-pointer select-none data-[state=active]:bg-surface-elevated data-[state=active]:text-fg-primary data-[state=active]:shadow-xs data-[state=active]:border data-[state=active]:border-border-control/70 disabled:opacity-40 disabled:cursor-not-allowed"
          >
            {item.label}
            {item.badge}
          </RadixTabs.Trigger>
        ))}
      </RadixTabs.List>
      {children ?? <RadixTabs.Content value={value} className="sr-only" />}
    </RadixTabs.Root>
  );
}

export const TabPanel = RadixTabs.Content;
