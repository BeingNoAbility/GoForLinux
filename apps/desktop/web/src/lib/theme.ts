import { loadSavedPreferences } from "./preferences.ts";

export type ThemePreference = "system" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";
export type UiModePreference = "guided" | "expert";
export type ActiveUiMode = "welcome" | "guided" | "expert";

const VALID_THEMES = new Set<string>(["system", "light", "dark"]);
const VALID_UI_MODES = new Set<string>(["guided", "expert"]);

export function isValidThemePreference(v: unknown): v is ThemePreference {
  return typeof v === "string" && VALID_THEMES.has(v);
}

export function isValidUiModePreference(v: unknown): v is UiModePreference {
  return typeof v === "string" && VALID_UI_MODES.has(v);
}

export function getSystemPrefersDark(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  try {
    return window.matchMedia("(prefers-color-scheme: dark)").matches;
  } catch {
    return false;
  }
}

export function resolveTheme(
  pref: ThemePreference,
  systemPrefersDark: boolean = getSystemPrefersDark(),
): ResolvedTheme {
  if (pref === "light" || pref === "dark") {
    return pref;
  }
  return systemPrefersDark ? "dark" : "light";
}

export function applyThemeToDocument(
  pref: ThemePreference,
  systemPrefersDark: boolean = getSystemPrefersDark(),
): ResolvedTheme {
  const resolved = resolveTheme(pref, systemPrefersDark);
  if (typeof document !== "undefined") {
    const root = document.documentElement;
    root.dataset.theme = resolved;
    root.style.colorScheme = resolved;
  }
  return resolved;
}

export function subscribeSystemTheme(
  onChange: (resolvedDark: boolean) => void,
): () => void {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return () => {};
  }
  try {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = (ev: MediaQueryListEvent) => {
      onChange(ev.matches);
    };
    if (typeof mq.addEventListener === "function") {
      mq.addEventListener("change", listener);
      return () => mq.removeEventListener("change", listener);
    }
    if (typeof mq.addListener === "function") {
      mq.addListener(listener);
      return () => mq.removeListener(listener);
    }
  } catch {
    // Ignore restricted environments where matchMedia listeners fail.
  }
  return () => {};
}

/**
 * Synchronously initialize `data-theme` and `color-scheme` on `<html>` before React mounts
 * so neither Light nor Dark mode ever flashes an inverted frame on startup.
 */
export function initDocumentTheme(): {
  preference: ThemePreference;
  resolved: ResolvedTheme;
} {
  const saved = loadSavedPreferences();
  const preference: ThemePreference = saved?.theme ?? "system";
  const resolved = applyThemeToDocument(preference);
  return { preference, resolved };
}
