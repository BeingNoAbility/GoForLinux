import {
  Battery,
  Code2,
  Folder,
  Gamepad2,
  Globe,
  Grid2x2,
  Lock,
  ShoppingBag,
  Terminal,
  Wifi,
} from "lucide-react";
import {
  TERMINAL_FONT_LABELS,
  getAccentSwatch,
  getPtyxisPalette,
  getWallpaperPreset,
} from "../lib/personalization";
import type { DesktopPreviewModel } from "../types/gfl";

function imeBadge(m: DesktopPreviewModel): string {
  if (m.imePreset === "pinyin") return m.shuangpinSchema === "full_pinyin" ? "拼" : "双拼";
  if (m.imePreset === "rime") return "朙";
  if (m.imePreset === "mozc") return "あ";
  if (m.imePreset === "hangul") return "한";
  return "EN";
}

function DockIcon({ id, accent }: { id: string; accent: string }) {
  const cls = "w-3.5 h-3.5";
  const bg = id === "terminal" || id === "firefox" ? { backgroundColor: accent } : undefined;
  const icon =
    id === "firefox" || id === "chrome" || id === "edge" ? <Globe className={cls} /> :
    id === "files" ? <Folder className={cls} /> :
    id === "store" ? <ShoppingBag className={cls} /> :
    id === "vscode" ? <Code2 className={cls} /> :
    id === "steam" ? <Gamepad2 className={cls} /> : <Terminal className={cls} />;
  return (
    <span
      className="w-6 h-6 rounded-md flex items-center justify-center text-white bg-white/15 border border-white/15 shrink-0"
      style={bg}
    >
      {icon}
    </span>
  );
}

/** Passive Live Visual Preview Card (strictly read-only, secret-free, <= 250 LOC). */
export function DesktopPreviewCard({
  model,
  compact = false,
  uiLang = "en",
}: {
  model: DesktopPreviewModel;
  compact?: boolean;
  uiLang?: "en" | "zh-CN";
}) {
  const dark = model.colorScheme === "dark";
  const accent = getAccentSwatch(model.accentColor);
  const wp = getWallpaperPreset(model.wallpaperPreset);
  const ptyxis = getPtyxisPalette(model.terminalPalette);
  const isLeftDock = model.desktopLayout === "ubuntu";
  const isMac = model.desktopLayout === "macos";
  const clockText = model.clockFormat === "h12" ? "2:30 PM" : "14:30";
  const fontLabel = TERMINAL_FONT_LABELS[model.terminalFont];
  const promptChar = model.userShell === "fish" ? ">" : model.userShell === "zsh" ? "%" : "$";
  const winSurface = dark ? "#242424" : "#f7f7f7";
  const winHeader = dark ? "#303030" : "#ebebeb";
  const winText = dark ? "#f3f4f6" : "#1f2937";
  const winSub = dark ? "#9ca3af" : "#4b5563";

  const summary =
    uiLang === "zh-CN"
      ? `${model.distroLabel} 预览：${model.desktopLayout} 布局、${dark ? "深色" : "浅色"}主题、` +
        `${accent.zh}强调色、${wp.zh}壁纸、${model.defaultBrowser} 浏览器、` +
        `${model.userShell} Shell、${ptyxis.label} 终端配色` +
        (model.nightLight ? "、护眼夜览开启" : "") +
        (model.wifiSsid ? `、Wi-Fi ${model.wifiSsid}` : "")
      : `${model.distroLabel} preview: ${model.desktopLayout} layout, ${model.colorScheme} theme, ` +
        `${accent.en} accent, ${wp.en} wallpaper, ${model.defaultBrowser} browser, ` +
        `${model.userShell} shell, ${ptyxis.label} terminal palette` +
        (model.nightLight ? ", Night Light enabled" : "") +
        (model.wifiSsid ? `, Wi-Fi ${model.wifiSsid}` : "");

  const winBtns = (
    <span className="inline-flex items-center gap-1 shrink-0">
      <span className="w-2 h-2 rounded-full bg-rose-500/90" />
      <span className="w-2 h-2 rounded-full bg-amber-400/90" />
      <span className="w-2 h-2 rounded-full bg-emerald-500/90" />
    </span>
  );

  return (
    <figure
      aria-label={summary}
      className="rounded-xl overflow-hidden border border-border-subtle shadow-card select-none"
    >
      <p className="sr-only">{summary}</p>
      <div
        aria-hidden="true"
        className={`relative w-full overflow-hidden flex flex-col ${compact ? "h-48 lg:h-56" : "h-56 sm:h-64"}`}
        style={{ background: dark ? wp.darkBg : wp.lightBg }}
      >
        {model.nightLight && (
          <div className="pointer-events-none absolute inset-0 z-20" style={{ backgroundColor: "rgba(255, 166, 77, 0.16)" }} />
        )}

        {/* GNOME 50 Top Bar */}
        <div className="relative z-10 h-6 px-2.5 bg-black/75 text-white/95 text-[10px] font-medium flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-1.5 min-w-0">
            <span className="w-3 h-1.5 rounded-full inline-block shrink-0" style={{ backgroundColor: accent.hex }} />
            <span className="truncate opacity-85">{model.distroLabel}</span>
          </div>
          <span className="font-mono tracking-tight shrink-0">{clockText}</span>
          <div className="flex items-center gap-1.5 shrink-0">
            <span className="px-1 rounded bg-white/15 text-[9px]">{imeBadge(model)}</span>
            {model.wifiSsid && (
              <span className="inline-flex items-center gap-0.5 opacity-90 max-w-[68px] truncate">
                <Wifi className="w-2.5 h-2.5 shrink-0" />
                {model.wifiSecured && <Lock className="w-2 h-2 shrink-0" />}
                <span className="truncate text-[9px]">{model.wifiSsid}</span>
              </span>
            )}
            <span className="inline-flex items-center gap-0.5 opacity-90">
              <Battery className="w-3 h-3" />
              {model.showBatteryPercentage && <span className="text-[9px]">92%</span>}
            </span>
          </div>
        </div>

        {/* Workspace Canvas */}
        <div className="relative z-10 flex-1 flex min-h-0">
          {isLeftDock && (
            <div className="w-9 bg-black/60 backdrop-blur-sm border-r border-white/10 py-1.5 flex flex-col items-center justify-between shrink-0">
              <div className="flex flex-col items-center gap-1">
                {model.pinnedApps.slice(0, compact ? 4 : 5).map((app) => (
                  <DockIcon key={app} id={app} accent={accent.hex} />
                ))}
              </div>
              <Grid2x2 className="w-3.5 h-3.5 text-white/75" />
            </div>
          )}

          <div
            className={`flex-1 p-2 flex items-center justify-center gap-2 min-w-0 ${
              compact ? "flex-col" : "sm:p-3 flex-row gap-2.5"
            }`}
          >
            {/* Mini GNOME Settings Card */}
            <div
              className={`rounded-lg overflow-hidden border border-black/25 shadow-lg shrink-0 ${
                compact ? "w-full max-w-[260px]" : "hidden sm:flex flex-col w-40"
              }`}
              style={{ backgroundColor: winSurface, color: winText }}
            >
              <div className="h-4.5 px-2 flex items-center justify-between text-[9px] font-semibold" style={{ backgroundColor: winHeader }}>
                {isMac ? winBtns : <span>Appearance</span>}
                {isMac ? <span>Appearance</span> : winBtns}
              </div>
              <div
                className={`px-2 py-1.5 ${
                  compact ? "flex items-center justify-between gap-2" : "space-y-1.5"
                } ${model.textScale === "large" ? "text-[11px]" : "text-[9px]"}`}
              >
                <div className="flex items-center gap-1.5 min-w-0">
                  <span style={{ color: winSub }}>Accent</span>
                  <span
                    className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full border text-[8px] font-semibold truncate"
                    style={{
                      borderColor: accent.hex,
                      backgroundColor: dark ? "#18181b" : "#ffffff",
                      color: winText,
                    }}
                  >
                    <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: accent.hex }} />
                    {accent.en}
                  </span>
                </div>
                <div className="flex items-center gap-1 shrink-0">
                  {!compact && <span style={{ color: winSub }}>Browser</span>}
                  <span className="font-medium capitalize">{model.defaultBrowser}</span>
                </div>
                {!compact && (
                  <div className="h-1.5 rounded-full bg-black/15 overflow-hidden">
                    <div className="h-full w-2/3 rounded-full" style={{ backgroundColor: accent.hex }} />
                  </div>
                )}
              </div>
            </div>

            {/* Ptyxis 50.1 Terminal Window */}
            <div
              className={`rounded-lg overflow-hidden border border-black/35 shadow-xl min-w-0 ${
                compact ? "w-full max-w-[260px]" : "flex-1 max-w-xs"
              }`}
              style={{ backgroundColor: ptyxis.bg, color: ptyxis.fg }}
            >
              <div className="h-4.5 px-2 bg-black/30 flex items-center justify-between text-[9px] text-white/80">
                {isMac ? winBtns : <span className="truncate">Ptyxis · {model.userShell}</span>}
                {isMac ? <span className="truncate">Ptyxis · {model.userShell}</span> : winBtns}
              </div>
              <div className={`px-2 py-1.5 font-mono leading-snug truncate ${model.textScale === "large" ? "text-[11px]" : "text-[10px]"}`}>
                <div className="truncate">
                  <span style={{ color: ptyxis.prompt }}>{model.usernameLabel}@{model.hostnameLabel}</span>
                  <span>:~{promptChar} </span>
                  <span style={{ color: ptyxis.accent }}>gfl-doctor</span>
                </div>
                <div className="opacity-80 truncate">✓ GNOME 50 · {ptyxis.label}</div>
                {!compact && <div className="opacity-65 truncate text-[9px]">{fontLabel} · Secure Boot OK</div>}
              </div>
            </div>
          </div>
        </div>

        {/* Bottom Dock: Windows Full-Width Taskbar OR macOS Centered Floating Pill */}
        {!isLeftDock && (
          <div className={`relative z-10 flex items-center shrink-0 ${isMac ? "justify-center pb-1.5 px-3" : "justify-between px-2.5 h-8 bg-black/65 border-t border-white/10"}`}>
            {isMac ? (
              <div className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-2xl bg-black/60 backdrop-blur-md border border-white/15 shadow-lg">
                {model.pinnedApps.slice(0, 6).map((app) => (
                  <DockIcon key={app} id={app} accent={accent.hex} />
                ))}
                <span className="w-px h-4 bg-white/20 mx-0.5" />
                <Grid2x2 className="w-3.5 h-3.5 text-white/80" />
              </div>
            ) : (
              <>
                <div className="flex items-center gap-1.5">
                  <span className="w-6 h-6 rounded-md flex items-center justify-center text-white" style={{ backgroundColor: accent.hex }}>
                    <Grid2x2 className="w-3.5 h-3.5" />
                  </span>
                  {model.pinnedApps.slice(0, 5).map((app) => (
                    <DockIcon key={app} id={app} accent={accent.hex} />
                  ))}
                </div>
                <span className="text-[9px] text-white/75 font-mono">{clockText}</span>
              </>
            )}
          </div>
        )}
      </div>
    </figure>
  );
}
