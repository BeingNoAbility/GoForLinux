import type { UiLang } from "../i18n/index.ts";
import type { ThemePreference, UiModePreference } from "./theme.ts";
import type {
  ExperienceConfig,
  LocalizationConfig,
  ProxyConfig,
  SoftwareSelection,
} from "../types/gfl.ts";
import {
  isRoutableTargetProxyUrl,
  isValidDotfilesRepoUrl,
  isValidGithubMirrorUrl,
} from "./validation.ts";

export const PREFS_STORAGE_KEY = "gfl.workbench.prefs.v2";
export const LEGACY_V1_PREFS_STORAGE_KEY = "gfl.workbench.prefs.v1";

export interface SavedWorkbenchPreferences {
  schema_version: 2;
  uiLang?: UiLang;
  theme?: ThemePreference;
  uiMode?: UiModePreference;
  distroId?: string;
  includeLiveEntry?: boolean;
  bundleOfflinePackages?: boolean;
  displayName?: string;
  username?: string;
  usernameTouched?: boolean;
  hostname?: string;
  hostnameTouched?: boolean;
  preferredAutoLogin?: boolean;
  localization?: LocalizationConfig;
  regionTouched?: boolean;
  localeTouched?: boolean;
  imeTouched?: boolean;
  timezoneTouched?: boolean;
  keyboardTouched?: boolean;
  experience?: ExperienceConfig;
  software?: SoftwareSelection;
  proxy?: ProxyConfig;
  useMirrors?: boolean;
  githubMirror?: string | null;
}

function urlContainsCredentials(url: string | null | undefined): boolean {
  if (!url) return false;
  const afterScheme = url.includes("://") ? url.split("://")[1] : url;
  const authority = (afterScheme ?? "").split(/[/?#]/)[0] ?? "";
  return authority.includes("@");
}

/**
 * Strip any proxy URL carrying `user:pass@host` credentials before persisting to `localStorage`
 * so zero secrets ever touch disk or browser storage, and normalize `apply_to_target` safely
 * (always `false` for legacy entries, `mode !== "manual"`, empty URLs, or host-only proxies).
 */
export function sanitizeProxyForStorage(proxy: ProxyConfig): ProxyConfig {
  const rawHttp =
    typeof proxy.http_url === "string" ? proxy.http_url.trim() : "";
  const rawHttps =
    typeof proxy.https_url === "string" ? proxy.https_url.trim() : "";
  const cleanHttp =
    rawHttp && !urlContainsCredentials(rawHttp) ? rawHttp : null;
  const cleanHttps =
    rawHttps && !urlContainsCredentials(rawHttps) ? rawHttps : null;
  const noProxy =
    typeof proxy.no_proxy === "string" && proxy.no_proxy.length > 0
      ? proxy.no_proxy
      : "localhost,127.0.0.1,::1";
  const cleanUrls = [cleanHttp, cleanHttps].filter((u): u is string =>
    Boolean(u),
  );

  if (proxy.mode === "manual" && cleanUrls.length === 0) {
    return {
      mode: "none",
      http_url: null,
      https_url: null,
      no_proxy: noProxy,
      apply_to_target: false,
    };
  }
  const applyToTarget =
    proxy.mode === "manual" &&
    proxy.apply_to_target === true &&
    cleanUrls.length > 0 &&
    cleanUrls.every((u) => isRoutableTargetProxyUrl(u));
  return {
    mode: proxy.mode,
    http_url: cleanHttp,
    https_url: cleanHttps,
    no_proxy: noProxy,
    apply_to_target: applyToTarget,
  };
}

const VALID_REGION_PROFILES = new Set<string>(["global", "cn", "jp", "kr"]);
const VALID_IME_PRESETS = new Set<string>(["none", "pinyin", "mozc", "hangul"]);
const VALID_CONTAINER_RUNTIMES = new Set<string>([
  "none",
  "podman_rootless",
  "docker",
]);

function sanitizeLocalizationForStorage(
  raw: unknown,
): LocalizationConfig | undefined {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return undefined;
  const obj = raw as Record<string, unknown>;
  if (
    typeof obj.locale !== "string" ||
    obj.locale.trim().length === 0 ||
    obj.locale.length > 64 ||
    typeof obj.timezone !== "string" ||
    obj.timezone.trim().length === 0 ||
    obj.timezone.length > 64 ||
    typeof obj.keyboard_layout !== "string" ||
    obj.keyboard_layout.trim().length === 0 ||
    obj.keyboard_layout.length > 32 ||
    typeof obj.region_profile !== "string" ||
    !VALID_REGION_PROFILES.has(obj.region_profile)
  ) {
    return undefined;
  }
  const kbVar =
    typeof obj.keyboard_variant === "string" && obj.keyboard_variant.length <= 32
      ? obj.keyboard_variant
      : null;
  return {
    locale: obj.locale,
    timezone: obj.timezone,
    keyboard_layout: obj.keyboard_layout,
    keyboard_variant: kbVar,
    region_profile: obj.region_profile as LocalizationConfig["region_profile"],
  };
}

function sanitizeExperienceForStorage(
  raw: unknown,
): ExperienceConfig | undefined {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return undefined;
  const obj = raw as Record<string, unknown>;
  const ime_preset =
    typeof obj.ime_preset === "string" && VALID_IME_PRESETS.has(obj.ime_preset)
      ? (obj.ime_preset as ExperienceConfig["ime_preset"])
      : "none";
  const container_runtime =
    typeof obj.container_runtime === "string" &&
    VALID_CONTAINER_RUNTIMES.has(obj.container_runtime)
      ? (obj.container_runtime as ExperienceConfig["container_runtime"])
      : undefined;
  const base: ExperienceConfig = {
    ime_preset,
    cjk_font_tuning:
      typeof obj.cjk_font_tuning === "boolean" ? obj.cjk_font_tuning : false,
    auto_gpu_driver:
      typeof obj.auto_gpu_driver === "boolean" ? obj.auto_gpu_driver : true,
    multimedia_codecs:
      typeof obj.multimedia_codecs === "boolean" ? obj.multimedia_codecs : true,
    gaming_ready:
      typeof obj.gaming_ready === "boolean" ? obj.gaming_ready : false,
    windows_like_desktop:
      typeof obj.windows_like_desktop === "boolean"
        ? obj.windows_like_desktop
        : false,
    ...(typeof obj.dev_toolchain === "boolean"
      ? { dev_toolchain: obj.dev_toolchain }
      : {}),
    ...(container_runtime && container_runtime !== "none"
      ? { container_runtime }
      : {}),
  };
  const repo = typeof obj.dotfiles_repo === "string" ? obj.dotfiles_repo.trim() : "";
  if (repo && isValidDotfilesRepoUrl(repo)) {
    base.dotfiles_repo = repo;
  }
  return base;
}

function sanitizeGithubMirrorForStorage(
  raw: string | null | undefined,
): string | null | undefined {
  if (raw === undefined) return undefined;
  const trimmedRaw = (raw ?? "").trim();
  const trimmed = trimmedRaw.includes("{url}")
    ? trimmedRaw
    : trimmedRaw.replace(/\/+$/, "");
  if (!trimmed) return null;
  if (urlContainsCredentials(trimmed) || !isValidGithubMirrorUrl(trimmed)) {
    return null;
  }
  return trimmed;
}

export function serializeWorkbenchPreferences(
  prefs: Omit<SavedWorkbenchPreferences, "schema_version">,
): string {
  const payload: SavedWorkbenchPreferences = {
    schema_version: 2,
    uiLang: prefs.uiLang,
    theme: prefs.theme,
    uiMode: prefs.uiMode,
    distroId: prefs.distroId,
    includeLiveEntry: prefs.includeLiveEntry,
    bundleOfflinePackages: prefs.bundleOfflinePackages,
    displayName: prefs.displayName,
    username: prefs.username,
    usernameTouched: prefs.usernameTouched,
    hostname: prefs.hostname,
    hostnameTouched: prefs.hostnameTouched,
    preferredAutoLogin: prefs.preferredAutoLogin,
    localization: prefs.localization,
    regionTouched: prefs.regionTouched,
    localeTouched: prefs.localeTouched,
    imeTouched: prefs.imeTouched,
    timezoneTouched: prefs.timezoneTouched,
    keyboardTouched: prefs.keyboardTouched,
    experience: sanitizeExperienceForStorage(prefs.experience),
    software: prefs.software
      ? {
          preset_ids: [],
          curated_ids: [...prefs.software.curated_ids],
          flatpak_ids: [...prefs.software.flatpak_ids],
        }
      : undefined,
    proxy: prefs.proxy ? sanitizeProxyForStorage(prefs.proxy) : undefined,
    useMirrors: prefs.useMirrors,
    githubMirror: sanitizeGithubMirrorForStorage(prefs.githubMirror),
  };
  return JSON.stringify(payload);
}

const VALID_UI_LANGS = new Set<string>(["en", "zh-CN", "ja-JP", "ko-KR"]);
const VALID_THEMES = new Set<string>(["system", "light", "dark"]);
const VALID_UI_MODES = new Set<string>(["guided", "expert"]);

/**
 * Clean one-way migration from `gfl.workbench.prefs.v1`: retain ONLY UI shell preferences
 * (`uiLang`, `theme`, `uiMode`) and intentionally discard any legacy region-coupled
 * `localization` / `experience` / `software` cache so host defaults re-seed cleanly.
 */
export function parseLegacyV1UiPreferences(
  raw: string | null | undefined,
): SavedWorkbenchPreferences | null {
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== "object" || parsed.schema_version !== 1) {
      return null;
    }
    const uiLang =
      typeof parsed.uiLang === "string" && VALID_UI_LANGS.has(parsed.uiLang)
        ? (parsed.uiLang as UiLang)
        : undefined;
    const theme =
      typeof parsed.theme === "string" && VALID_THEMES.has(parsed.theme)
        ? (parsed.theme as ThemePreference)
        : undefined;
    const uiMode =
      typeof parsed.uiMode === "string" && VALID_UI_MODES.has(parsed.uiMode)
        ? (parsed.uiMode as UiModePreference)
        : undefined;
    if (uiLang === undefined && theme === undefined && uiMode === undefined) {
      return null;
    }
    return {
      schema_version: 2,
      uiLang,
      theme,
      uiMode,
    };
  } catch {
    return null;
  }
}

export function parseWorkbenchPreferences(
  raw: string | null | undefined,
): SavedWorkbenchPreferences | null {
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== "object" || parsed.schema_version !== 2) {
      return null;
    }
    const uiLang =
      typeof parsed.uiLang === "string" && VALID_UI_LANGS.has(parsed.uiLang)
        ? (parsed.uiLang as UiLang)
        : undefined;
    const theme =
      typeof parsed.theme === "string" && VALID_THEMES.has(parsed.theme)
        ? (parsed.theme as ThemePreference)
        : undefined;
    const uiMode =
      typeof parsed.uiMode === "string" && VALID_UI_MODES.has(parsed.uiMode)
        ? (parsed.uiMode as UiModePreference)
        : undefined;
    const distroId =
      typeof parsed.distroId === "string" && parsed.distroId.length <= 64
        ? parsed.distroId
        : undefined;
    const displayName =
      typeof parsed.displayName === "string" && parsed.displayName.length <= 64
        ? parsed.displayName
        : undefined;
    const username =
      typeof parsed.username === "string" && parsed.username.length <= 32
        ? parsed.username
        : undefined;
    const hostname =
      typeof parsed.hostname === "string" && parsed.hostname.length <= 64
        ? parsed.hostname
        : undefined;

    const swRaw = parsed.software as Record<string, unknown> | undefined;
    const software: SoftwareSelection | undefined =
      swRaw &&
      Array.isArray(swRaw.curated_ids) &&
      Array.isArray(swRaw.flatpak_ids)
        ? {
            preset_ids: [],
            curated_ids: swRaw.curated_ids
              .filter((x): x is string => typeof x === "string")
              .slice(0, 64),
            flatpak_ids: swRaw.flatpak_ids
              .filter((x): x is string => typeof x === "string")
              .slice(0, 64),
          }
        : undefined;

    const proxyRaw = parsed.proxy as ProxyConfig | undefined;
    const proxy =
      proxyRaw &&
      (proxyRaw.mode === "none" || proxyRaw.mode === "manual") &&
      typeof proxyRaw.no_proxy === "string"
        ? sanitizeProxyForStorage(proxyRaw)
        : undefined;

    return {
      schema_version: 2,
      uiLang,
      theme,
      uiMode,
      distroId,
      includeLiveEntry:
        typeof parsed.includeLiveEntry === "boolean"
          ? parsed.includeLiveEntry
          : undefined,
      bundleOfflinePackages:
        typeof parsed.bundleOfflinePackages === "boolean"
          ? parsed.bundleOfflinePackages
          : undefined,
      displayName,
      username,
      usernameTouched:
        typeof parsed.usernameTouched === "boolean"
          ? parsed.usernameTouched
          : undefined,
      hostname,
      hostnameTouched:
        typeof parsed.hostnameTouched === "boolean"
          ? parsed.hostnameTouched
          : undefined,
      preferredAutoLogin:
        typeof parsed.preferredAutoLogin === "boolean"
          ? parsed.preferredAutoLogin
          : undefined,
      localization: sanitizeLocalizationForStorage(parsed.localization),
      regionTouched:
        typeof parsed.regionTouched === "boolean"
          ? parsed.regionTouched
          : undefined,
      localeTouched:
        typeof parsed.localeTouched === "boolean"
          ? parsed.localeTouched
          : undefined,
      imeTouched:
        typeof parsed.imeTouched === "boolean" ? parsed.imeTouched : undefined,
      timezoneTouched:
        typeof parsed.timezoneTouched === "boolean"
          ? parsed.timezoneTouched
          : undefined,
      keyboardTouched:
        typeof parsed.keyboardTouched === "boolean"
          ? parsed.keyboardTouched
          : undefined,
      experience: sanitizeExperienceForStorage(parsed.experience),
      software,
      proxy,
      useMirrors:
        typeof parsed.useMirrors === "boolean" ? parsed.useMirrors : undefined,
      githubMirror:
        typeof parsed.githubMirror === "string"
          ? (sanitizeGithubMirrorForStorage(parsed.githubMirror) ?? null)
          : parsed.githubMirror === null
            ? null
            : undefined,
    };
  } catch {
    return null;
  }
}

export function loadSavedPreferences(): SavedWorkbenchPreferences | null {
  if (typeof window === "undefined" || !window.localStorage) return null;
  try {
    const v2 = parseWorkbenchPreferences(
      window.localStorage.getItem(PREFS_STORAGE_KEY),
    );
    if (v2) return v2;
    // Read-only fallback to legacy v1 UI preferences (`uiLang`/`theme`/`uiMode` only) without
    // mutating storage during module initialization so both `envStore` and `intentStore` see the
    // exact same migration snapshot. Legacy v1 is removed on the next `savePreferences()`.
    return parseLegacyV1UiPreferences(
      window.localStorage.getItem(LEGACY_V1_PREFS_STORAGE_KEY),
    );
  } catch {
    return null;
  }
}

export function savePreferences(
  prefs: Omit<SavedWorkbenchPreferences, "schema_version">,
): void {
  if (typeof window === "undefined" || !window.localStorage) return;
  try {
    window.localStorage.setItem(
      PREFS_STORAGE_KEY,
      serializeWorkbenchPreferences(prefs),
    );
    window.localStorage.removeItem(LEGACY_V1_PREFS_STORAGE_KEY);
  } catch {
    // Ignore storage quota / private-mode errors silently.
  }
}

export function clearSavedPreferences(): void {
  if (typeof window === "undefined" || !window.localStorage) return;
  try {
    window.localStorage.removeItem(PREFS_STORAGE_KEY);
    window.localStorage.removeItem(LEGACY_V1_PREFS_STORAGE_KEY);
  } catch {
    // Ignore storage errors silently.
  }
}
