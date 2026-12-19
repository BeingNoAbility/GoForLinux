import type { Dictionary } from "../i18n/en.ts";

export const COMMON_LOCALES = [
  { value: "en_US.UTF-8", label: "English (United States) — en_US.UTF-8" },
  { value: "en_GB.UTF-8", label: "English (United Kingdom) — en_GB.UTF-8" },
  { value: "de_DE.UTF-8", label: "Deutsch (Deutschland) — de_DE.UTF-8" },
  { value: "fr_FR.UTF-8", label: "Français (France) — fr_FR.UTF-8" },
  { value: "es_ES.UTF-8", label: "Español (España) — es_ES.UTF-8" },
  { value: "pt_BR.UTF-8", label: "Português (Brasil) — pt_BR.UTF-8" },
  { value: "zh_CN.UTF-8", label: "简体中文 (中国大陆) — zh_CN.UTF-8" },
  { value: "zh_TW.UTF-8", label: "繁體中文 — zh_TW.UTF-8" },
  { value: "ja_JP.UTF-8", label: "日本語 — ja_JP.UTF-8" },
  { value: "ko_KR.UTF-8", label: "한국어 — ko_KR.UTF-8" },
] as const;

export interface CityTimezonePreset {
  iana: string;
  label: string;
  searchTokens: string;
}

export const CITY_TIMEZONE_PRESETS: CityTimezonePreset[] = [
  {
    iana: "Asia/Shanghai",
    label: "北京 / 上海 / 深圳 (Asia/Shanghai · UTC+8)",
    searchTokens: "beijing shanghai shenzhen china cn utc+8 北京 上海 深圳 中国",
  },
  {
    iana: "Asia/Hong_Kong",
    label: "香港 (Asia/Hong_Kong · UTC+8)",
    searchTokens: "hong kong hk utc+8 香港",
  },
  {
    iana: "Asia/Taipei",
    label: "台北 (Asia/Taipei · UTC+8)",
    searchTokens: "taipei taiwan tw utc+8 台北 台湾",
  },
  {
    iana: "Asia/Tokyo",
    label: "東京 / Tokyo (Asia/Tokyo · UTC+9)",
    searchTokens: "tokyo osaka japan jp utc+9 東京 大阪 日本",
  },
  {
    iana: "Asia/Seoul",
    label: "서울 / Seoul (Asia/Seoul · UTC+9)",
    searchTokens: "seoul korea kr utc+9 서울 한국 首尔",
  },
  {
    iana: "Asia/Singapore",
    label: "Singapore (Asia/Singapore · UTC+8)",
    searchTokens: "singapore sg utc+8 新加坡",
  },
  {
    iana: "Australia/Sydney",
    label: "Sydney (Australia/Sydney · UTC+10)",
    searchTokens: "sydney melbourne australia au 悉尼",
  },
  {
    iana: "America/Los_Angeles",
    label: "Los Angeles / San Francisco (America/Los_Angeles · PT)",
    searchTokens: "los angeles san francisco seattle pacific us pst pdt 洛杉矶 旧金山",
  },
  {
    iana: "America/Denver",
    label: "Denver (America/Denver · MT)",
    searchTokens: "denver mountain us mst mdt",
  },
  {
    iana: "America/Chicago",
    label: "Chicago (America/Chicago · CT)",
    searchTokens: "chicago central us cst cdt 芝加哥",
  },
  {
    iana: "America/New_York",
    label: "New York / Toronto (America/New_York · ET)",
    searchTokens: "new york boston toronto eastern us est edt 纽约 多伦多",
  },
  {
    iana: "America/Sao_Paulo",
    label: "São Paulo (America/Sao_Paulo · UTC-3)",
    searchTokens: "sao paulo brazil br",
  },
  {
    iana: "Europe/London",
    label: "London (Europe/London · GMT/BST)",
    searchTokens: "london uk britain gmt bst 伦敦",
  },
  {
    iana: "Europe/Berlin",
    label: "Berlin / Frankfurt / Paris (Europe/Berlin · CET)",
    searchTokens: "berlin frankfurt munich paris germany cet 柏林 巴黎 德国",
  },
  {
    iana: "Europe/Paris",
    label: "Paris (Europe/Paris · CET)",
    searchTokens: "paris france cet 巴黎",
  },
  {
    iana: "Europe/Amsterdam",
    label: "Amsterdam (Europe/Amsterdam · CET)",
    searchTokens: "amsterdam netherlands cet",
  },
  {
    iana: "Asia/Kolkata",
    label: "Bengaluru / Mumbai (Asia/Kolkata · UTC+5:30)",
    searchTokens: "india kolkata mumbai delhi bengaluru ist",
  },
  {
    iana: "UTC",
    label: "UTC (Coordinated Universal Time)",
    searchTokens: "utc gmt universal zero",
  },
];

export const COMMON_LAYOUT_CODES: Array<
  keyof Dictionary["accountExtras"]["keyboardLayouts"]
> = ["us", "gb", "de", "fr", "es", "br", "jp", "kr"];

export const GITHUB_MIRROR_PRESETS = [
  "https://gh-proxy.org",
  "https://ghfast.top",
] as const;

export function getShortLocaleLabel(locale: string): string {
  const found = COMMON_LOCALES.find((l) => l.value === locale);
  if (!found) return locale;
  return found.label.split(" — ")[0] ?? locale;
}

const COMPACT_LOCALE_LABELS: Record<string, string> = {
  "en_US.UTF-8": "English (US)",
  "en_GB.UTF-8": "English (UK)",
  "de_DE.UTF-8": "Deutsch",
  "fr_FR.UTF-8": "Français",
  "es_ES.UTF-8": "Español",
  "pt_BR.UTF-8": "Português",
  "zh_CN.UTF-8": "简体中文",
  "zh_TW.UTF-8": "繁體中文",
  "ja_JP.UTF-8": "日本語",
  "ko_KR.UTF-8": "한국어",
};

/** Concise capsule label for `EnvironmentBar` (full label goes in `title` tooltip). */
export function getCompactLocaleLabel(locale: string): string {
  return COMPACT_LOCALE_LABELS[locale] ?? getShortLocaleLabel(locale);
}
