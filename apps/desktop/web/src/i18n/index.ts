import { en, type Dictionary } from "./en.ts";

export type UiLang = "en" | "zh-CN";

export const UI_LANG_LABELS: Record<UiLang, { short: string; full: string }> = {
  en: { short: "EN", full: "English" },
  "zh-CN": { short: "简", full: "简体中文" },
};

const dictionaryCache: Partial<Record<UiLang, Dictionary>> = {
  en,
};

export function getCachedDictionary(lang: UiLang): Dictionary {
  return dictionaryCache[lang] ?? en;
}

export async function loadDictionary(lang: UiLang): Promise<Dictionary> {
  const cached = dictionaryCache[lang];
  if (cached) return cached;
  let loaded: Dictionary;
  if (lang === "zh-CN") {
    const mod = await import("./zh-CN.ts");
    loaded = mod.zhCN;
  } else {
    loaded = en;
  }
  dictionaryCache[lang] = loaded;
  return loaded;
}

export function detectBrowserUiLang(rawLocale: string | undefined): UiLang {
  const lower = (rawLocale ?? "").trim().toLowerCase();
  return lower.startsWith("zh") ? "zh-CN" : "en";
}

export function pickI18n(
  map: Record<string, string> | undefined,
  lang: UiLang,
  fallback = "",
): string {
  if (!map) return fallback;
  return map[lang] ?? map.en ?? Object.values(map)[0] ?? fallback;
}
