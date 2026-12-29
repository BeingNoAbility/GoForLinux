import { useEffect, useState } from "react";
import {
  ChevronDown,
  ChevronUp,
  Eye,
  PanelRightClose,
  PanelRightOpen,
} from "lucide-react";
import {
  SHUANGPIN_OPTIONS,
  TERMINAL_FONT_LABELS,
  buildDesktopPreviewModel,
  getAccentSwatch,
  getPtyxisPalette,
  getWallpaperPreset,
} from "../lib/personalization";
import { useAppStore } from "../store/appStore";
import { DesktopPreviewCard } from "./DesktopPreviewCard";

export function LivePreviewDock({ onOpenConfigPreview }: { onOpenConfigPreview: () => void }) {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const isTauri = useAppStore((s) => s.isTauri);
  const step = useAppStore((s) => s.step);
  const output = useAppStore((s) => s.output);
  const experience = useAppStore((s) => s.experience);
  const software = useAppStore((s) => s.software);
  const username = useAppStore((s) => s.username);
  const hostname = useAppStore((s) => s.hostname);
  const wifi = useAppStore((s) => s.wifi);

  const [desktopPaneOpen, setDesktopPaneOpen] = useState(true);
  const [mobileOpen, setMobileOpen] = useState(true);

  // On narrow viewports (< lg), keep preview open by default on Step 1 and fold cleanly on Steps 2/3.
  useEffect(() => {
    setMobileOpen(step === "system");
  }, [step]);

  const isZh = uiLang === "zh-CN";
  const p = t.personalize;
  const outputMode = output.mode;
  const vaultEnabled = Boolean(output.bundle_offline_packages);
  const previewModel = buildDesktopPreviewModel({
    experience,
    curatedIds: software.curated_ids,
    username,
    hostname,
    wifi: wifi ? { ssid: wifi.ssid, security: wifi.security } : null,
  });

  const accent = getAccentSwatch(previewModel.accentColor);
  const wp = getWallpaperPreset(previewModel.wallpaperPreset);
  const palette = getPtyxisPalette(previewModel.terminalPalette);
  const shuangpin = SHUANGPIN_OPTIONS.find((s) => s.id === previewModel.shuangpinSchema);
  const selectedApps = software.curated_ids.length + software.flatpak_ids.length;

  const layoutName =
    previewModel.desktopLayout === "windows"
      ? p.layoutWindows
      : previewModel.desktopLayout === "macos"
        ? p.layoutMacos
        : p.layoutUbuntu;
  const imeSummary =
    previewModel.imePreset === "pinyin"
      ? `${t.system.imes.pinyin.split("（")[0].split(" (")[0]} · ${isZh ? (shuangpin?.zh ?? "") : (shuangpin?.en ?? "")}`
      : t.system.imes[previewModel.imePreset];

  const stackParts: string[] = [];
  if (experience.zero_snap_experience) stackParts.push(isZh ? "Flatpak 桌面" : "Flatpak");
  if (outputMode === "linux_to_go") {
    if (experience.togo_nvidia_open) stackParts.push("NVIDIA Open");
  } else if (experience.auto_gpu_driver) {
    stackParts.push(isZh ? "显卡驱动" : "GPU");
  }
  if (experience.container_runtime && experience.container_runtime !== "none") {
    stackParts.push(experience.container_runtime === "docker" ? "Docker" : "Podman");
  }
  if (experience.dev_toolchain) stackParts.push(isZh ? "开发工具" : "Dev");
  if (experience.gaming_ready) stackParts.push(isZh ? "游戏套件" : "Gaming");
  if (vaultEnabled) stackParts.push(isZh ? "离线打包" : "Offline");
  const stackSummary = stackParts.length > 0 ? stackParts.join(" · ") : p.summaryStackBase;

  const statusBadgeText =
    outputMode === "linux_to_go"
      ? p.modePortableBadge
      : vaultEnabled
        ? p.offlineVaultReadyBadge
        : p.offlineBadge;
  const statusBadgeClass =
    outputMode === "linux_to_go" || vaultEnabled
      ? "bg-success-soft text-success-fg border-success-border"
      : "bg-info-soft text-info-fg border-info-border";

  const compactSummaryText =
    `${previewModel.colorScheme === "dark" ? p.dark : p.light} · ` +
    `${isZh ? accent.zh : accent.en} · ${layoutName} · ${previewModel.userShell}`;

  return (
    <aside
      aria-label={p.livePreview}
      className={`order-first lg:order-last shrink-0 bg-surface-0 border-b border-border-subtle lg:border-b-0 lg:border-l flex flex-col transition-all ${
        desktopPaneOpen ? "lg:w-[320px] xl:w-[368px]" : "lg:w-11"
      }`}
    >
      {/* Collapsed Desktop Vertical Strip (lg+ only when user explicitly folds the right pane) */}
      {!desktopPaneOpen && (
        <div className="hidden lg:flex flex-col items-center py-3 gap-3 h-full">
          <button
            type="button"
            aria-label={p.showPane}
            title={p.showPane}
            onClick={() => setDesktopPaneOpen(true)}
            className="w-8 h-8 rounded-lg hover:bg-surface-hover flex items-center justify-center text-fg-secondary hover:text-fg-primary cursor-pointer"
          >
            <PanelRightOpen className="w-4 h-4" aria-hidden="true" />
          </button>
          <span
            className="w-2.5 h-2.5 rounded-full border border-border-subtle"
            style={{ backgroundColor: accent.hex }}
            aria-hidden="true"
          />
          <span className="text-[11px] font-medium text-fg-muted [writing-mode:vertical-rl] tracking-wide select-none">
            {p.livePreview}
          </span>
        </div>
      )}

      {/* Full-Width Flush Top Dock (< lg) & Full-Height Native Right Inspector Pane (>= lg) */}
      <div
        className={`flex flex-col min-h-0 flex-1 ${
          desktopPaneOpen ? "flex" : "flex lg:hidden"
        }`}
      >
        {/* Seamless Flush Header Row */}
        <div className="px-4 py-2.5 border-b border-border-subtle flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <span
              className="w-2.5 h-2.5 rounded-full shrink-0"
              style={{ backgroundColor: accent.hex }}
              aria-hidden="true"
            />
            <span className="text-xs font-semibold truncate">{p.livePreview}</span>
            {!mobileOpen && (
              <span className="lg:hidden text-[11px] text-fg-muted truncate">
                · {compactSummaryText}
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <span
              className={`hidden sm:inline-flex text-[10px] font-medium px-1.5 py-0.5 rounded-full border ${statusBadgeClass}`}
            >
              {statusBadgeText}
            </span>

            {/* Narrow (< lg): Flush Collapse / Expand */}
            <button
              type="button"
              aria-expanded={mobileOpen}
              onClick={() => setMobileOpen((v) => !v)}
              className="lg:hidden inline-flex items-center gap-1 px-2 py-1 rounded-md bg-surface-2 border border-border-control text-[11px] font-medium text-fg-secondary hover:text-fg-primary cursor-pointer"
            >
              {mobileOpen ? (
                <>
                  <span>{p.collapsePreview}</span>
                  <ChevronUp className="w-3 h-3" aria-hidden="true" />
                </>
              ) : (
                <>
                  <span>{p.expandPreview}</span>
                  <ChevronDown className="w-3 h-3" aria-hidden="true" />
                </>
              )}
            </button>

            {/* Wide (>= lg): Fold Right Inspector Pane */}
            <button
              type="button"
              aria-label={p.hidePane}
              title={p.hidePane}
              onClick={() => setDesktopPaneOpen(false)}
              className="hidden lg:inline-flex p-1 rounded-md hover:bg-surface-hover text-fg-muted hover:text-fg-primary cursor-pointer"
            >
              <PanelRightClose className="w-4 h-4" aria-hidden="true" />
            </button>
          </div>
        </div>

        {/* Preview Body */}
        <div
          className={`${
            mobileOpen
              ? "flex flex-col sm:flex-row sm:items-center lg:flex-col lg:items-stretch"
              : "hidden lg:flex lg:flex-col"
          } flex-1 min-h-0 overflow-y-auto px-4 py-3 gap-3.5`}
        >
          <div className="sm:w-[308px] lg:w-full shrink-0">
            <DesktopPreviewCard model={previewModel} compact uiLang={uiLang} />
          </div>

          {/* Native Inspector Spec Sheet */}
          <div className="hidden sm:block flex-1 min-w-0 space-y-2.5">
            <div className="hidden lg:block text-[11px] font-semibold uppercase tracking-wider text-fg-muted">
              {p.summaryTitle}
            </div>
            <dl className="divide-y divide-border-subtle rounded-xl bg-surface-1 border border-border-subtle px-3 text-xs">
              <div className="py-1.5 lg:py-2 flex items-center justify-between gap-2">
                <dt className="text-fg-secondary shrink-0">{p.summaryAppearance}</dt>
                <dd className="font-medium text-right flex items-center justify-end gap-1.5 min-w-0">
                  <span
                    className="w-2.5 h-2.5 rounded-full shrink-0"
                    style={{ backgroundColor: accent.hex }}
                    aria-hidden="true"
                  />
                  <span className="leading-snug">
                    {previewModel.colorScheme === "dark" ? p.dark : p.light} ·{" "}
                    {isZh ? accent.zh : accent.en}
                  </span>
                </dd>
              </div>
              <div className="py-1.5 lg:py-2 flex items-baseline justify-between gap-2">
                <dt className="text-fg-secondary shrink-0">{p.summaryDesktop}</dt>
                <dd className="font-medium text-right leading-snug min-w-0 break-words">
                  {layoutName} · {isZh ? wp.zh : wp.en}
                </dd>
              </div>
              <div className="py-1.5 lg:py-2 flex items-baseline justify-between gap-2">
                <dt className="text-fg-secondary shrink-0">{p.summaryBrowser}</dt>
                <dd className="font-medium capitalize text-right leading-snug min-w-0">
                  {previewModel.defaultBrowser}
                </dd>
              </div>
              <div className="py-1.5 lg:py-2 flex items-baseline justify-between gap-2">
                <dt className="text-fg-secondary shrink-0">{p.summaryTerminal}</dt>
                <dd className="font-mono text-[11px] text-right leading-snug min-w-0 break-words">
                  {previewModel.userShell} · {palette.label} ·{" "}
                  {TERMINAL_FONT_LABELS[previewModel.terminalFont]}
                </dd>
              </div>
              <div className="py-1.5 lg:py-2 flex items-baseline justify-between gap-2">
                <dt className="text-fg-secondary shrink-0">{p.summaryIme}</dt>
                <dd className="font-medium text-right leading-snug min-w-0 break-words">
                  {imeSummary}
                </dd>
              </div>
              <div className="py-1.5 lg:py-2 flex items-baseline justify-between gap-2">
                <dt className="text-fg-secondary shrink-0">{p.summaryStack}</dt>
                <dd className="text-[11px] text-fg-primary font-medium text-right leading-snug min-w-0 break-words">
                  {stackSummary}
                </dd>
              </div>
              <div className="py-1.5 lg:py-2 flex items-baseline justify-between gap-2">
                <dt className="text-fg-secondary shrink-0">{p.summaryApps}</dt>
                <dd className="font-mono text-right">
                  {selectedApps} {t.apps.selectedCount}
                </dd>
              </div>
              {isTauri && (
                <div className="hidden lg:flex py-2 items-baseline justify-between gap-2">
                  <dt className="text-fg-secondary shrink-0">{p.summaryHost}</dt>
                  <dd className="font-mono text-[11px] text-right leading-snug min-w-0 break-words">
                    {!username.trim() && !hostname.trim()
                      ? p.summaryHostNotSet(
                          `${previewModel.usernameLabel}@${previewModel.hostnameLabel}`,
                        )
                      : `${previewModel.usernameLabel}@${previewModel.hostnameLabel}`}
                    {previewModel.wifiSsid ? ` · ${previewModel.wifiSsid}` : ""}
                  </dd>
                </div>
              )}
            </dl>

            <button
              type="button"
              onClick={onOpenConfigPreview}
              className="hidden lg:inline-flex w-full h-8 px-3 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-control text-xs font-medium text-fg-secondary hover:text-fg-primary items-center justify-center gap-1.5 transition cursor-pointer"
            >
              <Eye className="w-3.5 h-3.5" aria-hidden="true" />
              <span className="truncate">{p.auditConfigCta}</span>
            </button>
          </div>
        </div>
      </div>
    </aside>
  );
}
