import type { ImePreset } from "./gfl";

export type DesktopLayout = "ubuntu" | "windows" | "macos";
export type ColorScheme = "light" | "dark";
export type AccentColor =
  | "orange"
  | "blue"
  | "teal"
  | "green"
  | "yellow"
  | "red"
  | "pink"
  | "purple"
  | "slate"
  | "brown";
export type WallpaperPreset =
  | "resolute_raccoon"
  | "simple_raccoon"
  | "low_poly_raccoon"
  | "snowy_ubuntu"
  | "flying_boxes"
  | "coffee_mug";
export type ClockFormat = "h24" | "h12";
export type CapsLockRemap = "none" | "ctrl" | "escape";
export type TextScale = "standard" | "large";
export type DefaultBrowser = "auto" | "firefox" | "chrome" | "edge";
export type ShuangpinSchema =
  | "full_pinyin"
  | "mspy"
  | "zrm"
  | "xiaohe"
  | "abc"
  | "zgpy"
  | "pyjj";
export type UserShell = "bash" | "zsh" | "fish";
export type TerminalFont = "system" | "jetbrains_mono" | "cascadia_code";
export type TerminalPalette =
  | "ubuntu"
  | "gnome"
  | "dracula"
  | "catppuccin_mocha"
  | "tokyo_night"
  | "nord"
  | "gruvbox"
  | "solarized";
export type DualBootDefaultOs = "ubuntu" | "windows" | "saved";
export type PersonaPresetId =
  | "daily_windows"
  | "dark_dev"
  | "macos_minimal"
  | "pc_gamer";

/**
 * Strictly secret-free typed projection consumed by the read-only Passive Live Visual Preview Card.
 * Physically omits passwords, Wi-Fi PSKs, proxy credentials, SSH keys, and Git identity.
 */
export interface DesktopPreviewModel {
  distroLabel: string;
  desktopLayout: DesktopLayout;
  colorScheme: ColorScheme;
  accentColor: AccentColor;
  wallpaperPreset: WallpaperPreset;
  nightLight: boolean;
  defaultBrowser: "firefox" | "chrome" | "edge";
  pinnedApps: string[];
  clockFormat: ClockFormat;
  showBatteryPercentage: boolean;
  textScale: TextScale;
  imePreset: ImePreset;
  shuangpinSchema: ShuangpinSchema;
  userShell: UserShell;
  terminalFont: TerminalFont;
  terminalPalette: TerminalPalette;
  wifiSsid: string | null;
  wifiSecured: boolean;
  usernameLabel: string;
  hostnameLabel: string;
}
