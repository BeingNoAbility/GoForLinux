import { en, type Dictionary } from "./en.ts";
import { jaJP } from "./ja-JP.ts";
import { koKR } from "./ko-KR.ts";
import { zhCN } from "./zh-CN.ts";

export type UiLang = "en" | "zh-CN" | "ja-JP" | "ko-KR";

export const UI_LANG_LABELS: Record<UiLang, { short: string; full: string }> = {
  en: { short: "EN", full: "English" },
  "zh-CN": { short: "简", full: "简体中文" },
  "ja-JP": { short: "日", full: "日本語" },
  "ko-KR": { short: "한", full: "한국어" },
};

export const dictionaries: Record<UiLang, Dictionary> = {
  en,
  "zh-CN": zhCN,
  "ja-JP": jaJP,
  "ko-KR": koKR,
};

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
