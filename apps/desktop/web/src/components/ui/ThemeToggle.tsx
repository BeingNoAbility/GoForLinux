import { Monitor, Moon, Sun } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import type { ThemePreference } from "../../lib/theme";
import { useEnvStore } from "../../stores/envStore";

const THEME_CYCLE: ThemePreference[] = ["system", "light", "dark"];

export function ThemeToggle({
  compact = false,
  className = "",
}: {
  compact?: boolean;
  className?: string;
}) {
  const { themePreference, resolvedTheme, setThemePreference, themeCopy } =
    useEnvStore(
      useShallow((s) => ({
        themePreference: s.themePreference,
        resolvedTheme: s.resolvedTheme,
        setThemePreference: s.setThemePreference,
        themeCopy: s.t.guided.theme,
      })),
    );

  const labels: Record<ThemePreference, string> = {
    system: themeCopy.system,
    light: themeCopy.light,
    dark: themeCopy.dark,
  };

  if (compact) {
    const nextPref =
      THEME_CYCLE[
        (THEME_CYCLE.indexOf(themePreference) + 1) % THEME_CYCLE.length
      ] ?? "system";
    return (
      <button
        type="button"
        onClick={() => setThemePreference(nextPref)}
        title={`${labels[themePreference]} → ${labels[nextPref]}`}
        aria-label={`${themeCopy.cycleLabel}: ${labels[themePreference]}`}
        className={`gfl-touch-target h-8 w-8 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle inline-flex items-center justify-center text-fg-secondary hover:text-fg-primary transition cursor-pointer shrink-0 ${className}`}
      >
        {themePreference === "system" ? (
          <Monitor className="w-3.5 h-3.5" aria-hidden="true" />
        ) : resolvedTheme === "dark" ? (
          <Moon className="w-3.5 h-3.5" aria-hidden="true" />
        ) : (
          <Sun className="w-3.5 h-3.5" aria-hidden="true" />
        )}
      </button>
    );
  }

  return (
    <div
      role="radiogroup"
      aria-label={themeCopy.groupLabel}
      className={`inline-flex items-center rounded-lg bg-surface-well p-0.5 border border-border-subtle shrink-0 ${className}`}
    >
      {(
        [
          { id: "light" as const, icon: Sun, label: labels.light },
          { id: "system" as const, icon: Monitor, label: labels.system },
          { id: "dark" as const, icon: Moon, label: labels.dark },
        ] as const
      ).map(({ id, icon: Icon, label }) => {
        const active = themePreference === id;
        return (
          <button
            key={id}
            type="button"
            role="radio"
            aria-checked={active}
            aria-label={label}
            title={label}
            onClick={() => setThemePreference(id)}
            className={`h-7 w-7 rounded-md inline-flex items-center justify-center transition cursor-pointer ${
              active
                ? "bg-surface-2 text-accent-fg shadow-card border border-border-subtle"
                : "text-fg-muted hover:text-fg-primary border border-transparent"
            }`}
          >
            <Icon className="w-3.5 h-3.5" aria-hidden="true" />
          </button>
        );
      })}
    </div>
  );
}
