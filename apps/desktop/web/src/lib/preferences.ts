import type { UiLang } from "../i18n/index.ts";
import type { ThemePreference } from "./theme.ts";

const STORAGE_KEY = "goforlinux.prefs.v2";

export interface SavedPreferences {
  uiLang?: UiLang;
  theme?: ThemePreference;
  bundleOfflinePackages?: boolean;
}

export function loadSavedPreferences(): SavedPreferences | null {
  if (typeof window === "undefined") return null;
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    const out: SavedPreferences = {};
    if (parsed.uiLang === "en" || parsed.uiLang === "zh-CN") {
      out.uiLang = parsed.uiLang;
    }
    if (
      parsed.theme === "system" ||
      parsed.theme === "light" ||
      parsed.theme === "dark"
    ) {
      out.theme = parsed.theme;
    }
    if (typeof parsed.bundleOfflinePackages === "boolean") {
      out.bundleOfflinePackages = parsed.bundleOfflinePackages;
    }
    return out;
  } catch {
    return null;
  }
}

export function savePreferences(prefs: SavedPreferences): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Ignore storage quota / privacy-mode errors
  }
}
