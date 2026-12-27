import { Moon, Palette, Sparkles, Sun } from "lucide-react";
import {
  ACCENT_SWATCHES,
  PERSONA_PRESETS,
  PTYXIS_PALETTES,
  WALLPAPER_PRESETS,
  buildDesktopPreviewModel,
} from "../lib/personalization";
import { useAppStore } from "../store/appStore";
import type {
  CapsLockRemap,
  ClockFormat,
  DefaultBrowser,
  DesktopLayout,
  DualBootDefaultOs,
  TerminalFont,
  TerminalPalette,
  TextScale,
  UserShell,
} from "../types/gfl";
import { DesktopPreviewCard } from "./DesktopPreviewCard";
import { Disclosure } from "./ui/Disclosure";
import { Toggle } from "./ui/Toggle";

export function PersonalizeDesktopPanel() {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const safetyMode = useAppStore((s) => s.safetyMode);
  const experience = useAppStore((s) => s.experience);
  const setExperience = useAppStore((s) => s.setExperience);
  const applyPersonaPreset = useAppStore((s) => s.applyPersonaPreset);
  const software = useAppStore((s) => s.software);
  const username = useAppStore((s) => s.username);
  const hostname = useAppStore((s) => s.hostname);
  const wifi = useAppStore((s) => s.wifi);

  const isZh = uiLang === "zh-CN";
  const p = t.personalize;
  const dark = experience.color_scheme === "dark";
  const previewModel = buildDesktopPreviewModel({
    experience,
    curatedIds: software.curated_ids,
    username,
    hostname,
    wifi: wifi ? { ssid: wifi.ssid, security: wifi.security } : null,
  });

  const layouts: { id: DesktopLayout; label: string; hint: string }[] = [
    { id: "windows", label: p.layoutWindows, hint: p.layoutWindowsHint },
    { id: "macos", label: p.layoutMacos, hint: p.layoutMacosHint },
    { id: "ubuntu", label: p.layoutUbuntu, hint: p.layoutUbuntuHint },
  ];

  const browsers: { id: DefaultBrowser; label: string }[] = [
    { id: "auto", label: p.browserAuto },
    { id: "firefox", label: "Firefox" },
    { id: "chrome", label: "Chrome" },
    { id: "edge", label: "Edge" },
  ];

  return (
    <div className="space-y-4">
      {/* One-Click Shareable Persona Presets */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-sm font-semibold inline-flex items-center gap-1.5">
            <Sparkles className="w-4 h-4 text-accent-fg" aria-hidden="true" />
            {p.personasTitle}
          </h2>
          <span className="text-[11px] text-fg-muted">{p.personasHint}</span>
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
          {PERSONA_PRESETS.map((preset) => {
            const active =
              experience.desktop_layout === preset.experience.desktop_layout &&
              (experience.color_scheme ?? "light") === preset.experience.color_scheme &&
              (experience.accent_color ?? "orange") === preset.experience.accent_color &&
              (experience.wallpaper_preset ?? "resolute_raccoon") === preset.experience.wallpaper_preset &&
              (experience.user_shell ?? "bash") === preset.experience.user_shell &&
              (experience.terminal_palette ?? "ubuntu") === preset.experience.terminal_palette;
            return (
              <button
                key={preset.id}
                type="button"
                aria-pressed={active}
                onClick={() => applyPersonaPreset(preset.id)}
                className={`text-left p-2.5 rounded-lg border transition cursor-pointer space-y-0.5 ${
                  active
                    ? "bg-accent-soft border-accent-solid ring-1 ring-accent-solid"
                    : "bg-surface-1 border-border-subtle hover:border-accent-solid"
                }`}
              >
                <div className="text-xs font-semibold text-fg-primary">
                  {isZh ? preset.zhName : preset.enName}
                </div>
                <div className="text-[11px] text-fg-secondary leading-snug">
                  {isZh ? preset.zhDesc : preset.enDesc}
                </div>
              </button>
            );
          })}
        </div>
      </section>

      {/* Personalize Desktop + Live Passive Preview Card */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-sm font-semibold inline-flex items-center gap-1.5">
              <Palette className="w-4 h-4 text-accent-fg" aria-hidden="true" />
              {p.title}
            </h2>
            <p className="text-xs text-fg-secondary mt-0.5">{p.subtitle}</p>
          </div>
          <span className="text-[11px] font-medium px-2 py-0.5 rounded-full bg-success-soft text-success-fg border border-success-border">
            {p.offlineBadge}
          </span>
        </div>

        {/* Strictly read-only Live Passive Visual Preview Card */}
        <DesktopPreviewCard model={previewModel} uiLang={uiLang} />

        {/* Appearance: Light / Dark + Night Light */}
        <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
          <div className="inline-flex rounded-lg bg-surface-1 p-0.5 border border-border-subtle" role="group" aria-label={p.colorScheme}>
            <button
              type="button"
              aria-pressed={!dark}
              onClick={() => setExperience({ color_scheme: "light" })}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md text-xs font-medium transition cursor-pointer ${
                !dark ? "bg-surface-2 text-fg-primary shadow-sm" : "text-fg-secondary hover:text-fg-primary"
              }`}
            >
              <Sun className="w-3.5 h-3.5" aria-hidden="true" />
              {p.light}
            </button>
            <button
              type="button"
              aria-pressed={dark}
              onClick={() => setExperience({ color_scheme: "dark" })}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md text-xs font-medium transition cursor-pointer ${
                dark ? "bg-surface-2 text-fg-primary shadow-sm" : "text-fg-secondary hover:text-fg-primary"
              }`}
            >
              <Moon className="w-3.5 h-3.5" aria-hidden="true" />
              {p.dark}
            </button>
          </div>

          <Toggle
            checked={Boolean(experience.night_light)}
            onChange={(v) => setExperience({ night_light: v })}
            label={p.nightLight}
          />
        </div>

        {/* 10 Native GNOME 50 Accent Swatches */}
        <div className="space-y-1.5">
          <div className="text-xs font-medium text-fg-secondary">{p.accentLabel}</div>
          <div className="flex flex-wrap gap-2" role="group" aria-label={p.accentLabel}>
            {ACCENT_SWATCHES.map((sw) => {
              const active = (experience.accent_color ?? "orange") === sw.id;
              return (
                <button
                  key={sw.id}
                  type="button"
                  aria-label={isZh ? sw.zh : sw.en}
                  aria-pressed={active}
                  title={isZh ? sw.zh : sw.en}
                  onClick={() => setExperience({ accent_color: sw.id })}
                  className={`w-7 h-7 rounded-full border-2 transition cursor-pointer flex items-center justify-center ${
                    active ? "border-fg-primary scale-110 ring-2 ring-accent-soft" : "border-transparent hover:scale-105"
                  }`}
                  style={{ backgroundColor: sw.hex }}
                >
                  {active && <span className="w-2 h-2 rounded-full bg-white shadow" />}
                </button>
              );
            })}
          </div>
        </div>

        {/* 3 Native Ubuntu 26.04 Dock Layouts */}
        <div className="space-y-1.5">
          <div className="text-xs font-medium text-fg-secondary">{p.layoutLabel}</div>
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
            {layouts.map((lay) => {
              const active = experience.desktop_layout === lay.id;
              return (
                <button
                  key={lay.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => setExperience({ desktop_layout: lay.id })}
                  className={`text-left p-2.5 rounded-lg border transition cursor-pointer space-y-0.5 ${
                    active
                      ? "bg-accent-soft border-accent-solid"
                      : "bg-surface-1 border-border-subtle hover:border-border-control"
                  }`}
                >
                  <div className="text-xs font-semibold text-fg-primary">{lay.label}</div>
                  <div className="text-[11px] text-fg-secondary">{lay.hint}</div>
                </button>
              );
            })}
          </div>
        </div>

        {/* 6 Built-In Ubuntu 26.04 Wallpapers */}
        <div className="space-y-1.5">
          <div className="text-xs font-medium text-fg-secondary">{p.wallpaperLabel}</div>
          <div className="grid grid-cols-2 sm:grid-cols-3 gap-2">
            {WALLPAPER_PRESETS.map((wp) => {
              const active = (experience.wallpaper_preset ?? "resolute_raccoon") === wp.id;
              return (
                <button
                  key={wp.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => setExperience({ wallpaper_preset: wp.id })}
                  className={`text-left rounded-lg overflow-hidden border transition cursor-pointer ${
                    active
                      ? "border-accent-solid ring-1 ring-accent-solid"
                      : "border-border-subtle hover:border-border-control"
                  }`}
                >
                  <div
                    aria-hidden="true"
                    className="h-8 w-full"
                    style={{ background: dark ? wp.darkBg : wp.lightBg }}
                  />
                  <div className="px-2 py-1 bg-surface-1 text-[11px] font-medium truncate text-fg-primary">
                    {isZh ? wp.zh : wp.en}
                  </div>
                </button>
              );
            })}
          </div>
        </div>

        {/* Explicit Default Browser */}
        <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-subtle">
          <label htmlFor="gfl-select-browser" className="text-xs font-medium text-fg-primary">
            {p.browserLabel}
          </label>
          <select
            id="gfl-select-browser"
            value={experience.default_browser ?? "auto"}
            onChange={(e) => setExperience({ default_browser: e.target.value as DefaultBrowser })}
            className="h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
          >
            {browsers.map((b) => (
              <option key={b.id} value={b.id}>
                {b.label}
              </option>
            ))}
          </select>
        </div>

        {/* Progressive Disclosure: Ergonomics, Terminal & Dual-Boot Default */}
        <Disclosure title={p.moreTitle}>
          <div className="space-y-3 pt-2">
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <Toggle
                checked={experience.show_battery_percentage ?? true}
                onChange={(v) => setExperience({ show_battery_percentage: v })}
                label={p.batteryPct}
              />
              <Toggle
                checked={experience.touchpad_tap_to_click ?? true}
                onChange={(v) => setExperience({ touchpad_tap_to_click: v })}
                label={p.tapToClick}
              />
              <Toggle
                checked={experience.touchpad_natural_scroll ?? true}
                onChange={(v) => setExperience({ touchpad_natural_scroll: v })}
                label={p.naturalScroll}
              />
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 pt-2 border-t border-border-subtle">
              <div className="space-y-1">
                <label htmlFor="gfl-select-clock" className="text-xs font-medium text-fg-secondary block">
                  {p.clockLabel}
                </label>
                <select
                  id="gfl-select-clock"
                  value={experience.clock_format ?? "h24"}
                  onChange={(e) => setExperience({ clock_format: e.target.value as ClockFormat })}
                  className="w-full h-8 px-2 rounded-lg bg-surface-1 border border-border-control text-xs"
                >
                  <option value="h24">{p.clock24}</option>
                  <option value="h12">{p.clock12}</option>
                </select>
              </div>
              <div className="space-y-1">
                <label htmlFor="gfl-select-text-scale" className="text-xs font-medium text-fg-secondary block">
                  {p.textScaleLabel}
                </label>
                <select
                  id="gfl-select-text-scale"
                  value={experience.text_scale ?? "standard"}
                  onChange={(e) => setExperience({ text_scale: e.target.value as TextScale })}
                  className="w-full h-8 px-2 rounded-lg bg-surface-1 border border-border-control text-xs"
                >
                  <option value="standard">{p.textStandard}</option>
                  <option value="large">{p.textLarge}</option>
                </select>
              </div>
              <div className="space-y-1">
                <label htmlFor="gfl-select-caps" className="text-xs font-medium text-fg-secondary block">
                  {p.capsLabel}
                </label>
                <select
                  id="gfl-select-caps"
                  value={experience.caps_lock_remap ?? "none"}
                  onChange={(e) => setExperience({ caps_lock_remap: e.target.value as CapsLockRemap })}
                  className="w-full h-8 px-2 rounded-lg bg-surface-1 border border-border-control text-xs"
                >
                  <option value="none">{p.capsNone}</option>
                  <option value="ctrl">{p.capsCtrl}</option>
                  <option value="escape">{p.capsEscape}</option>
                </select>
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 pt-2 border-t border-border-subtle">
              <div className="space-y-1">
                <label htmlFor="gfl-select-shell" className="text-xs font-medium text-fg-secondary block">
                  {p.shellLabel}
                </label>
                <select
                  id="gfl-select-shell"
                  value={experience.user_shell ?? "bash"}
                  onChange={(e) => setExperience({ user_shell: e.target.value as UserShell })}
                  className="w-full h-8 px-2 rounded-lg bg-surface-1 border border-border-control text-xs"
                >
                  <option value="bash">Bash (Default)</option>
                  <option value="zsh">Zsh</option>
                  <option value="fish">Fish (Ptyxis)</option>
                </select>
              </div>
              <div className="space-y-1">
                <label htmlFor="gfl-select-font" className="text-xs font-medium text-fg-secondary block">
                  {p.fontLabel}
                </label>
                <select
                  id="gfl-select-font"
                  value={experience.terminal_font ?? "system"}
                  onChange={(e) => setExperience({ terminal_font: e.target.value as TerminalFont })}
                  className="w-full h-8 px-2 rounded-lg bg-surface-1 border border-border-control text-xs"
                >
                  <option value="system">{p.fontSystem}</option>
                  <option value="jetbrains_mono">JetBrains Mono</option>
                  <option value="cascadia_code">Cascadia Code</option>
                </select>
              </div>
              <div className="space-y-1">
                <label htmlFor="gfl-select-palette" className="text-xs font-medium text-fg-secondary block">
                  {p.paletteLabel}
                </label>
                <select
                  id="gfl-select-palette"
                  value={experience.terminal_palette ?? "ubuntu"}
                  onChange={(e) => setExperience({ terminal_palette: e.target.value as TerminalPalette })}
                  className="w-full h-8 px-2 rounded-lg bg-surface-1 border border-border-control text-xs"
                >
                  {PTYXIS_PALETTES.map((pal) => (
                    <option key={pal.id} value={pal.id}>
                      {pal.label}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            {safetyMode === "interactive_storage" && (
              <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-subtle">
                <label htmlFor="gfl-select-dualboot-os" className="text-xs font-medium text-fg-primary">
                  {p.dualbootDefaultLabel}
                </label>
                <select
                  id="gfl-select-dualboot-os"
                  value={experience.dualboot_default_os ?? "ubuntu"}
                  onChange={(e) =>
                    setExperience({ dualboot_default_os: e.target.value as DualBootDefaultOs })
                  }
                  className="h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs"
                >
                  <option value="ubuntu">{p.dualbootUbuntu}</option>
                  <option value="windows">{p.dualbootWindows}</option>
                  <option value="saved">{p.dualbootSaved}</option>
                </select>
              </div>
            )}
          </div>
        </Disclosure>
      </section>
    </div>
  );
}
