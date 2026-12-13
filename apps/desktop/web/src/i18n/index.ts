import { en, type Dictionary } from "./en.ts";

export type UiLang = "en" | "zh-CN" | "ja-JP" | "ko-KR";

export const UI_LANG_LABELS: Record<UiLang, { short: string; full: string }> = {
  en: { short: "EN", full: "English" },
  "zh-CN": { short: "简", full: "简体中文" },
  "ja-JP": { short: "日", full: "日本語" },
  "ko-KR": { short: "한", full: "한국어" },
};

const dictionaryCache: Partial<Record<UiLang, Dictionary>> = {
  en,
};

/** Synchronous lookup returning the cached locale dictionary (falls back to `en` until loaded). */
export function getCachedDictionary(lang: UiLang): Dictionary {
  return dictionaryCache[lang] ?? en;
}

/** Lazily load and cache non-English locale dictionaries so Vite code-splits each language bundle. */
export async function loadDictionary(lang: UiLang): Promise<Dictionary> {
  const cached = dictionaryCache[lang];
  if (cached) return cached;
  let loaded: Dictionary;
  switch (lang) {
    case "zh-CN": {
      const mod = await import("./zh-CN.ts");
      loaded = mod.zhCN;
      break;
    }
    case "ja-JP": {
      const mod = await import("./ja-JP.ts");
      loaded = mod.jaJP;
      break;
    }
    case "ko-KR": {
      const mod = await import("./ko-KR.ts");
      loaded = mod.koKR;
      break;
    }
    default:
      loaded = en;
      break;
  }
  dictionaryCache[lang] = loaded;
  return loaded;
}

export function detectBrowserUiLang(rawLocale: string | undefined): UiLang {
  const lower = (rawLocale ?? "").trim().toLowerCase();
  if (lower.startsWith("zh")) return "zh-CN";
  if (lower.startsWith("ja")) return "ja-JP";
  if (lower.startsWith("ko")) return "ko-KR";
  return "en";
}

export function pickI18n(
  map: Record<string, string> | undefined,
  lang: UiLang,
  fallback = "",
): string {
  if (!map) return fallback;
  return map[lang] ?? map.en ?? Object.values(map)[0] ?? fallback;
}
