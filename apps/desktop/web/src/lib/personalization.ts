import type {
  AccentColor,
  DesktopPreviewModel,
  ExperienceConfig,
  PersonaPresetId,
  ShuangpinSchema,
  TerminalFont,
  TerminalPalette,
  WallpaperPreset,
  WifiConfig,
} from "../types/gfl";

export interface AccentSwatchMeta {
  id: AccentColor;
  hex: string;
  en: string;
  zh: string;
}

/** Exact 10 native GNOME 50 accents matching `crates/gfl-schema/src/personalization.rs`. */
export const ACCENT_SWATCHES: AccentSwatchMeta[] = [
  { id: "orange", hex: "#E95420", en: "Orange", zh: "Ubuntu 橙" },
  { id: "blue", hex: "#0073E5", en: "Blue", zh: "深海蓝" },
  { id: "teal", hex: "#308280", en: "Teal", zh: "青碧绿" },
  { id: "green", hex: "#4B8501", en: "Green", zh: "橄榄绿" },
  { id: "yellow", hex: "#C88800", en: "Yellow", zh: "琥珀黄" },
  { id: "red", hex: "#DA3450", en: "Red", zh: "绯红" },
  { id: "pink", hex: "#B34CB3", en: "Pink", zh: "品红粉" },
  { id: "purple", hex: "#7764D8", en: "Purple", zh: "典雅紫" },
  { id: "slate", hex: "#657B69", en: "Slate", zh: "鼠尾草灰" },
  { id: "brown", hex: "#9F6B43", en: "Brown", zh: "暖棕" },
];

export interface WallpaperPresetMeta {
  id: WallpaperPreset;
  en: string;
  zh: string;
  lightBg: string;
  darkBg: string;
}

/** 6 curated pre-installed Ubuntu 26.04 (`ubuntu-wallpapers-resolute`) light/dark pairs.
 *  Pure CSS gradients sampled directly from Ubuntu 26.04.1 artwork (zero copied CC-BY-SA assets). */
export const WALLPAPER_PRESETS: WallpaperPresetMeta[] = [
  {
    id: "resolute_raccoon",
    en: "Resolute Raccoon",
    zh: "26.04 坚定浣熊",
    lightBg:
      "radial-gradient(circle at 50% 48%, rgba(210,170,192,0.42) 0%, rgba(154,68,112,0.22) 26%, transparent 56%), radial-gradient(circle at 82% 24%, rgba(233,84,32,0.24) 0%, transparent 48%), linear-gradient(135deg, #5f2146 0%, #73294d 52%, #4a1736 100%)",
    darkBg:
      "radial-gradient(circle at 50% 48%, rgba(160,160,160,0.26) 0%, rgba(92,92,92,0.16) 28%, transparent 56%), linear-gradient(135deg, #2d2d2d 0%, #242424 55%, #191919 100%)",
  },
  {
    id: "simple_raccoon",
    en: "Simple Raccoon",
    zh: "极简浣熊",
    lightBg:
      "radial-gradient(circle at 50% 48%, #1693b1 0%, rgba(0,110,143,0.4) 36%, transparent 64%), linear-gradient(135deg, #005f7d 0%, #006e8f 52%, #005672 100%)",
    darkBg:
      "radial-gradient(circle at 50% 48%, #874166 0%, rgba(110,46,81,0.45) 38%, transparent 66%), linear-gradient(135deg, #5d2343 0%, #6e2e51 54%, #4f1c39 100%)",
  },
  {
    id: "low_poly_raccoon",
    en: "Low-Poly Raccoon",
    zh: "低多边形几何",
    lightBg:
      "radial-gradient(circle at 50% 48%, rgba(182,112,148,0.34) 0%, transparent 44%), linear-gradient(125deg, #762c67 0%, #7d2f61 48%, #903a55 100%)",
    darkBg:
      "radial-gradient(circle at 50% 48%, #1f1f1f 0%, #0d0d0d 34%, #000000 68%)",
  },
  {
    id: "snowy_ubuntu",
    en: "Snowy Ubuntu",
    zh: "雪境波纹",
    lightBg:
      "radial-gradient(circle at 50% 50%, rgba(92,92,92,0.28) 0%, transparent 18%), linear-gradient(155deg, #fdfdfd 0%, #ececec 52%, #f8f8f8 100%)",
    darkBg:
      "radial-gradient(circle at 50% 50%, rgba(190,190,190,0.35) 0%, transparent 18%), linear-gradient(155deg, #050505 0%, #1a1a1a 50%, #030303 100%)",
  },
  {
    id: "flying_boxes",
    en: "Flying Boxes",
    zh: "悬浮光立方",
    lightBg:
      "radial-gradient(circle at 76% 32%, rgba(192,130,104,0.45) 0%, transparent 48%), linear-gradient(135deg, #6c3552 0%, #855352 52%, #a86e5a 100%)",
    darkBg:
      "radial-gradient(circle at 74% 34%, rgba(96,96,96,0.36) 0%, transparent 46%), linear-gradient(135deg, #2b2b2b 0%, #3b3b3b 54%, #474747 100%)",
  },
  {
    id: "coffee_mug",
    en: "Ubuntu Coffee Mug",
    zh: "Ubuntu 咖啡杯",
    lightBg:
      "radial-gradient(circle at 50% 52%, #ff6600 0%, rgba(255,102,0,0.55) 18%, transparent 34%), linear-gradient(135deg, #280a22 0%, #550044 55%, #280a22 100%)",
    darkBg:
      "radial-gradient(circle at 50% 52%, #792267 0%, rgba(121,34,103,0.45) 20%, transparent 36%), linear-gradient(135deg, #1a1a1a 0%, #333333 55%, #1a1a1a 100%)",
  },
];

export interface PtyxisPaletteMeta {
  id: TerminalPalette;
  label: string;
  bg: string;
  fg: string;
  prompt: string;
  accent: string;
}

/** Curated Ptyxis 50.1 built-in palettes matching `crates/gfl-schema/src/personalization.rs`. */
export const PTYXIS_PALETTES: PtyxisPaletteMeta[] = [
  { id: "ubuntu", label: "Ubuntu", bg: "#300A24", fg: "#EEEEEC", prompt: "#8AE234", accent: "#E95420" },
  { id: "gnome", label: "GNOME", bg: "#1E1E1E", fg: "#D0CFCC", prompt: "#2EC27E", accent: "#3584E4" },
  { id: "dracula", label: "Dracula", bg: "#282A36", fg: "#F8F8F2", prompt: "#50FA7B", accent: "#BD93F9" },
  { id: "catppuccin_mocha", label: "Catppuccin Mocha", bg: "#1E1E2E", fg: "#CDD6F4", prompt: "#A6E3A1", accent: "#89B4FA" },
  { id: "tokyo_night", label: "Tokyo Night", bg: "#1A1B26", fg: "#C0CAF5", prompt: "#9ECE6A", accent: "#7AA2F7" },
  { id: "nord", label: "Nord", bg: "#2E3440", fg: "#D8DEE9", prompt: "#A3BE8C", accent: "#88C0D0" },
  { id: "gruvbox", label: "Gruvbox", bg: "#282828", fg: "#EBDBB2", prompt: "#B8BB26", accent: "#FE8019" },
  { id: "solarized", label: "Solarized", bg: "#002B36", fg: "#93A1A1", prompt: "#859900", accent: "#268BD2" },
];

export const SHUANGPIN_OPTIONS: { id: ShuangpinSchema; en: string; zh: string }[] = [
  { id: "full_pinyin", en: "Full Pinyin (Default)", zh: "全拼（默认）" },
  { id: "xiaohe", en: "Xiaohe Shuangpin", zh: "小鹤双拼" },
  { id: "mspy", en: "Microsoft Shuangpin", zh: "微软双拼" },
  { id: "zrm", en: "Ziranma Shuangpin", zh: "自然码双拼" },
  { id: "abc", en: "Smart ABC Shuangpin", zh: "智能 ABC 双拼" },
  { id: "zgpy", en: "Ziguang Shuangpin", zh: "紫光双拼" },
  { id: "pyjj", en: "Pinyin Jiajia", zh: "拼音加加" },
];

export const TERMINAL_FONT_LABELS: Record<TerminalFont, string> = {
  system: "Ubuntu Sans Mono",
  jetbrains_mono: "JetBrains Mono",
  cascadia_code: "Cascadia Code",
};

export interface PersonaPresetSpec {
  id: PersonaPresetId;
  enName: string;
  zhName: string;
  enDesc: string;
  zhDesc: string;
  experience: Partial<ExperienceConfig>;
  curatedIds: string[];
  flatpakIds: string[];
}

export const PERSONA_PRESETS: PersonaPresetSpec[] = [
  {
    id: "daily_windows",
    enName: "Windows Switcher",
    zhName: "类 Win 经典浅色",
    enDesc: "Bottom taskbar · Light · Orange accent · Ubuntu terminal",
    zhDesc: "底部任务栏 · 浅色主题 · Ubuntu 橙 · 经典终端",
    experience: {
      desktop_layout: "windows",
      color_scheme: "light",
      accent_color: "orange",
      wallpaper_preset: "resolute_raccoon",
      night_light: false,
      user_shell: "bash",
      terminal_font: "system",
      terminal_palette: "ubuntu",
      caps_lock_remap: "none",
    },
    curatedIds: [],
    flatpakIds: [],
  },
  {
    id: "dark_dev",
    enName: "Dark Developer",
    zhName: "深色极客终端",
    enDesc: "Dark Blue · Zsh + JetBrains Mono · Tokyo Night · Caps to Ctrl",
    zhDesc: "深邃蓝 · Zsh + JetBrains 字体 · Tokyo Night · Caps 改 Ctrl",
    experience: {
      desktop_layout: "ubuntu",
      color_scheme: "dark",
      accent_color: "blue",
      wallpaper_preset: "simple_raccoon",
      night_light: false,
      user_shell: "zsh",
      terminal_font: "jetbrains_mono",
      terminal_palette: "tokyo_night",
      caps_lock_remap: "ctrl",
    },
    curatedIds: [],
    flatpakIds: [],
  },
  {
    id: "macos_minimal",
    enName: "macOS Minimal",
    zhName: "类 Mac 极简美学",
    enDesc: "Centered floating dock · Left window buttons · Teal + Night Light",
    zhDesc: "底部居中悬浮坞 · 左侧窗口按钮 · 青碧护眼夜览",
    experience: {
      desktop_layout: "macos",
      color_scheme: "light",
      accent_color: "teal",
      wallpaper_preset: "snowy_ubuntu",
      night_light: true,
      user_shell: "zsh",
      terminal_font: "system",
      terminal_palette: "nord",
      caps_lock_remap: "none",
    },
    curatedIds: [],
    flatpakIds: [],
  },
  {
    id: "pc_gamer",
    enName: "Dark Crimson",
    zhName: "暗夜赤红桌面",
    enDesc: "Dark Red · Bottom taskbar · Dracula terminal · Flying Boxes",
    zhDesc: "暗夜红 · 底部任务栏 · Dracula 终端配色 · 悬浮光立方",
    experience: {
      desktop_layout: "windows",
      color_scheme: "dark",
      accent_color: "red",
      wallpaper_preset: "flying_boxes",
      night_light: false,
      user_shell: "bash",
      terminal_font: "system",
      terminal_palette: "dracula",
      caps_lock_remap: "none",
    },
    curatedIds: [],
    flatpakIds: [],
  },
];

export const DEFAULT_PERSONALIZATION_EXPERIENCE: Pick<
  ExperienceConfig,
  | "desktop_layout"
  | "color_scheme"
  | "accent_color"
  | "wallpaper_preset"
  | "night_light"
  | "default_browser"
  | "shuangpin_schema"
  | "show_battery_percentage"
  | "clock_format"
  | "touchpad_tap_to_click"
  | "touchpad_natural_scroll"
  | "caps_lock_remap"
  | "text_scale"
  | "user_shell"
  | "terminal_font"
  | "terminal_palette"
  | "dualboot_default_os"
> = {
  desktop_layout: "windows",
  color_scheme: "light",
  accent_color: "orange",
  wallpaper_preset: "resolute_raccoon",
  night_light: false,
  default_browser: "auto",
  shuangpin_schema: "full_pinyin",
  show_battery_percentage: true,
  clock_format: "h24",
  touchpad_tap_to_click: true,
  touchpad_natural_scroll: true,
  caps_lock_remap: "none",
  text_scale: "standard",
  user_shell: "bash",
  terminal_font: "system",
  terminal_palette: "ubuntu",
  dualboot_default_os: "ubuntu",
};

export function getAccentSwatch(accent: AccentColor | undefined): AccentSwatchMeta {
  return ACCENT_SWATCHES.find((a) => a.id === accent) ?? ACCENT_SWATCHES[0];
}

export function getWallpaperPreset(wp: WallpaperPreset | undefined): WallpaperPresetMeta {
  return WALLPAPER_PRESETS.find((w) => w.id === wp) ?? WALLPAPER_PRESETS[0];
}

export function getPtyxisPalette(palette: TerminalPalette | undefined): PtyxisPaletteMeta {
  return PTYXIS_PALETTES.find((p) => p.id === palette) ?? PTYXIS_PALETTES[0];
}

/**
 * Pure secret-free projection from store state to `DesktopPreviewModel`.
 * Never reads or returns passwords, Wi-Fi PSKs, proxy URLs, SSH keys, or Git credentials.
 */
export function buildDesktopPreviewModel(input: {
  experience: ExperienceConfig;
  curatedIds: string[];
  username: string;
  hostname: string;
  wifi: Pick<WifiConfig, "ssid" | "security"> | null;
}): DesktopPreviewModel {
  const x = input.experience;
  const resolvedBrowser: "firefox" | "chrome" | "edge" =
    x.default_browser && x.default_browser !== "auto"
      ? x.default_browser
      : input.curatedIds.includes("chrome")
        ? "chrome"
        : input.curatedIds.includes("edge")
          ? "edge"
          : "firefox";

  const pinnedApps = [resolvedBrowser, "files", "store", "terminal"];
  if (input.curatedIds.includes("vscode")) pinnedApps.push("vscode");
  if (input.curatedIds.includes("steam") || x.gaming_ready) pinnedApps.push("steam");

  const cleanUser = input.username.trim() || "alex";
  const cleanHost = input.hostname.trim() || "ubuntu";

  return {
    distroLabel: "Ubuntu 26.04 LTS",
    desktopLayout: x.desktop_layout ?? "windows",
    colorScheme: x.color_scheme ?? "light",
    accentColor: x.accent_color ?? "orange",
    wallpaperPreset: x.wallpaper_preset ?? "resolute_raccoon",
    nightLight: Boolean(x.night_light),
    defaultBrowser: resolvedBrowser,
    pinnedApps,
    clockFormat: x.clock_format ?? "h24",
    showBatteryPercentage: x.show_battery_percentage ?? true,
    textScale: x.text_scale ?? "standard",
    imePreset: x.ime_preset,
    shuangpinSchema: x.shuangpin_schema ?? "full_pinyin",
    userShell: x.user_shell ?? "bash",
    terminalFont: x.terminal_font ?? "system",
    terminalPalette: x.terminal_palette ?? "ubuntu",
    wifiSsid: input.wifi?.ssid?.trim() ? input.wifi.ssid.trim() : null,
    wifiSecured: Boolean(input.wifi && input.wifi.security !== "open"),
    usernameLabel: cleanUser,
    hostnameLabel: cleanHost,
  };
}

const VALID_IMES = ["none", "pinyin", "rime", "mozc", "hangul"] as const;
const VALID_CONTAINERS = ["none", "podman_rootless", "docker"] as const;
const VALID_LAYOUTS = ["ubuntu", "windows", "macos"] as const;
const VALID_SCHEMES = ["light", "dark"] as const;
const VALID_ACCENTS = ACCENT_SWATCHES.map((a) => a.id);
const VALID_WALLPAPERS = WALLPAPER_PRESETS.map((w) => w.id);
const VALID_CLOCKS = ["h24", "h12"] as const;
const VALID_CAPS = ["none", "ctrl", "escape"] as const;
const VALID_SCALES = ["standard", "large"] as const;
const VALID_BROWSERS = ["auto", "firefox", "chrome", "edge"] as const;
const VALID_SHUANGPIN = SHUANGPIN_OPTIONS.map((s) => s.id);
const VALID_SHELLS = ["bash", "zsh", "fish"] as const;
const VALID_FONTS = ["system", "jetbrains_mono", "cascadia_code"] as const;
const VALID_PALETTES = PTYXIS_PALETTES.map((p) => p.id);
const VALID_DUALBOOT = ["ubuntu", "windows", "saved"] as const;

function optBool(val: unknown, fallback: boolean, field: string): boolean {
  if (val === undefined) return fallback;
  if (typeof val !== "boolean") throw new Error(`Invalid boolean field \`${field}\` in recipe.`);
  return val;
}

function optEnum<T extends string>(val: unknown, allowed: readonly T[], fallback: T, field: string): T {
  if (val === undefined) return fallback;
  if (typeof val !== "string" || !allowed.includes(val as T)) {
    throw new Error(`Invalid \`${field}\`: ${String(val)}`);
  }
  return val as T;
}

export function normalizeExperienceConfig(raw: Record<string, unknown>): ExperienceConfig {
  const ime = optEnum(raw.ime_preset, VALID_IMES, "none", "experience.ime_preset");
  const shuangpin = optEnum(raw.shuangpin_schema, VALID_SHUANGPIN, "full_pinyin", "experience.shuangpin_schema");
  const layout = optEnum(raw.desktop_layout, VALID_LAYOUTS, "ubuntu", "experience.desktop_layout");
  const scheme = optEnum(raw.color_scheme, VALID_SCHEMES, "light", "experience.color_scheme");
  const accent = optEnum(raw.accent_color, VALID_ACCENTS, "orange", "experience.accent_color");
  const wp = optEnum(raw.wallpaper_preset, VALID_WALLPAPERS, "resolute_raccoon", "experience.wallpaper_preset");
  const nightLight = optBool(raw.night_light, false, "experience.night_light");
  const browser = optEnum(raw.default_browser, VALID_BROWSERS, "auto", "experience.default_browser");
  const battery = optBool(raw.show_battery_percentage, true, "experience.show_battery_percentage");
  const clock = optEnum(raw.clock_format, VALID_CLOCKS, "h24", "experience.clock_format");
  const tap = optBool(raw.touchpad_tap_to_click, true, "experience.touchpad_tap_to_click");
  const natural = optBool(raw.touchpad_natural_scroll, true, "experience.touchpad_natural_scroll");
  const caps = optEnum(raw.caps_lock_remap, VALID_CAPS, "none", "experience.caps_lock_remap");
  const scale = optEnum(raw.text_scale, VALID_SCALES, "standard", "experience.text_scale");
  const shell = optEnum(raw.user_shell, VALID_SHELLS, "bash", "experience.user_shell");
  const font = optEnum(raw.terminal_font, VALID_FONTS, "system", "experience.terminal_font");
  const palette = optEnum(raw.terminal_palette, VALID_PALETTES, "ubuntu", "experience.terminal_palette");
  const dualboot = optEnum(raw.dualboot_default_os, VALID_DUALBOOT, "ubuntu", "experience.dualboot_default_os");
  const devToolchain = optBool(raw.dev_toolchain, false, "experience.dev_toolchain");
  const container = optEnum(raw.container_runtime, VALID_CONTAINERS, "none", "experience.container_runtime");
  const togoNvidiaOpen = optBool(raw.togo_nvidia_open, false, "experience.togo_nvidia_open");

  return {
    ime_preset: ime,
    ...(shuangpin !== "full_pinyin" ? { shuangpin_schema: shuangpin } : {}),
    cjk_font_tuning: optBool(raw.cjk_font_tuning, false, "experience.cjk_font_tuning"),
    auto_gpu_driver: optBool(raw.auto_gpu_driver, true, "experience.auto_gpu_driver"),
    multimedia_codecs: optBool(raw.multimedia_codecs, true, "experience.multimedia_codecs"),
    gaming_ready: optBool(raw.gaming_ready, false, "experience.gaming_ready"),
    desktop_layout: layout,
    ...(scheme !== "light" ? { color_scheme: scheme } : {}),
    ...(accent !== "orange" ? { accent_color: accent } : {}),
    ...(wp !== "resolute_raccoon" ? { wallpaper_preset: wp } : {}),
    ...(nightLight ? { night_light: true } : {}),
    ...(browser !== "auto" ? { default_browser: browser } : {}),
    ...(!battery ? { show_battery_percentage: false } : {}),
    ...(clock !== "h24" ? { clock_format: clock } : {}),
    ...(!tap ? { touchpad_tap_to_click: false } : {}),
    ...(!natural ? { touchpad_natural_scroll: false } : {}),
    ...(caps !== "none" ? { caps_lock_remap: caps } : {}),
    ...(scale !== "standard" ? { text_scale: scale } : {}),
    ...(shell !== "bash" ? { user_shell: shell } : {}),
    ...(font !== "system" ? { terminal_font: font } : {}),
    ...(palette !== "ubuntu" ? { terminal_palette: palette } : {}),
    ...(dualboot !== "ubuntu" ? { dualboot_default_os: dualboot } : {}),
    zero_snap_experience: optBool(raw.zero_snap_experience, true, "experience.zero_snap_experience"),
    ...(togoNvidiaOpen ? { togo_nvidia_open: true } : {}),
    ...(devToolchain ? { dev_toolchain: true } : {}),
    ...(container !== "none" ? { container_runtime: container } : {}),
  };
}
