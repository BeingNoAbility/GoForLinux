import { en, type Dictionary } from "./en";
import { zhCN } from "./zh-CN";

export type UiLang = "en" | "zh-CN";

export const dictionaries: Record<UiLang, Dictionary> = {
  en,
  "zh-CN": zhCN,
};

export function pickI18n(
  map: Record<string, string> | undefined,
  lang: UiLang,
  fallback = "",
): string {
  if (!map) return fallback;
  return map[lang] ?? map.en ?? Object.values(map)[0] ?? fallback;
}
