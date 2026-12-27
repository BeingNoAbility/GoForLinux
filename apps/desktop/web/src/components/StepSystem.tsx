import { useState } from "react";
import { ChevronDown, ChevronUp, Eye, Gauge, ShieldAlert, ShieldCheck, Sparkles, Usb } from "lucide-react";
import { pickI18n } from "../i18n";
import {
  SHUANGPIN_OPTIONS,
  TERMINAL_FONT_LABELS,
  buildDesktopPreviewModel,
  getAccentSwatch,
  getPtyxisPalette,
  getWallpaperPreset,
} from "../lib/personalization";
import { useAppStore } from "../store/appStore";
import type { ContainerRuntime, ImePreset, RegionProfile, ShuangpinSchema } from "../types/gfl";
import { DesktopPreviewCard } from "./DesktopPreviewCard";
import { PersonalizeDesktopPanel } from "./PersonalizeDesktopPanel";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { Toggle } from "./ui/Toggle";

const LOCALES = [
  { value: "en_US.UTF-8", label: "English (US)" },
  { value: "zh_CN.UTF-8", label: "简体中文 (中国)" },
  { value: "en_GB.UTF-8", label: "English (UK)" },
  { value: "ja_JP.UTF-8", label: "日本語" },
  { value: "ko_KR.UTF-8", label: "한국어" },
];

export function StepSystem() {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const isTauri = useAppStore((s) => s.isTauri);
  const catalog = useAppStore((s) => s.catalog);
  const distroId = useAppStore((s) => s.distroId);
  const output = useAppStore((s) => s.output);
  const setOutputMode = useAppStore((s) => s.setOutputMode);
  const safetyMode = useAppStore((s) => s.safetyMode);
  const setSafetyMode = useAppStore((s) => s.setSafetyMode);
  const experience = useAppStore((s) => s.experience);
  const setExperience = useAppStore((s) => s.setExperience);
  const localization = useAppStore((s) => s.localization);
  const setLocalization = useAppStore((s) => s.setLocalization);
  const useMirrors = useAppStore((s) => s.useMirrors);
  const setUseMirrors = useAppStore((s) => s.setUseMirrors);
  const speedtesting = useAppStore((s) => s.speedtesting);
  const speedtest = useAppStore((s) => s.speedtest);
  const speedtestError = useAppStore((s) => s.speedtestError);
  const runSpeedtest = useAppStore((s) => s.runSpeedtest);
  const getAccountErrors = useAppStore((s) => s.getAccountErrors);
  const software = useAppStore((s) => s.software);
  const username = useAppStore((s) => s.username);
  const hostname = useAppStore((s) => s.hostname);
  const wifi = useAppStore((s) => s.wifi);

  const [mobilePreviewOpen, setMobilePreviewOpen] = useState(true);

  const distro =
    catalog.distros.find((d) => d.id === distroId) ?? catalog.distros[0];
  const isRawIso = output.mode === "raw_iso_pass_through";
  const errors = getAccountErrors();
  const isZh = uiLang === "zh-CN";
  const previewModel = buildDesktopPreviewModel({
    experience,
    curatedIds: software.curated_ids,
    username,
    hostname,
    wifi: wifi ? { ssid: wifi.ssid, security: wifi.security } : null,
  });
  const accentMeta = getAccentSwatch(previewModel.accentColor);
  const wpMeta = getWallpaperPreset(previewModel.wallpaperPreset);
  const paletteMeta = getPtyxisPalette(previewModel.terminalPalette);

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-xl font-semibold tracking-tight">{t.system.title}</h1>
        <p className="text-sm text-fg-secondary mt-1">{t.system.subtitle}</p>
      </div>

      {/* Mode & Flagship Distro Card */}
      <section className="grid grid-cols-1 sm:grid-cols-2 gap-3">
        <button
          type="button"
          onClick={() => setOutputMode("usb_uefi")}
          aria-pressed={!isRawIso}
          className={`text-left p-4 rounded-xl border transition cursor-pointer shadow-card space-y-2 ${
            !isRawIso
              ? "bg-surface-2 border-accent-solid ring-1 ring-accent-solid"
              : "bg-surface-2 border-border-subtle hover:border-border-control"
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-xs font-semibold px-2 py-0.5 rounded-full bg-accent-soft text-accent-fg border border-accent-border">
              <Sparkles className="w-3 h-3" aria-hidden="true" />
              {pickI18n(distro?.scene_badge_i18n, uiLang, t.system.flagshipBadge)}
            </span>
          </div>
          <div className="font-semibold text-sm">{t.system.modeFlagship}</div>
          <p className="text-xs text-fg-secondary leading-relaxed">
            {t.system.modeFlagshipDesc}
          </p>
        </button>

        {isTauri && (
          <button
            type="button"
            onClick={() => setOutputMode("raw_iso_pass_through")}
            aria-pressed={isRawIso}
            className={`text-left p-4 rounded-xl border transition cursor-pointer shadow-card space-y-2 ${
              isRawIso
                ? "bg-surface-2 border-accent-solid ring-1 ring-accent-solid"
                : "bg-surface-2 border-border-subtle hover:border-border-control"
            }`}
          >
            <div className="flex items-center gap-1.5 text-xs font-semibold text-fg-secondary">
              <Usb className="w-3.5 h-3.5 text-accent-fg" aria-hidden="true" />
              <span>Tier 2</span>
            </div>
            <div className="font-semibold text-sm">{t.system.modeRawIso}</div>
            <p className="text-xs text-fg-secondary leading-relaxed">
              {t.system.modeRawIsoDesc}
            </p>
          </button>
        )}
      </section>

      {!isRawIso && (
        <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_320px] xl:grid-cols-[minmax(0,1fr)_360px] gap-4 lg:gap-5 items-start">
          {/* Persistent Live Desktop Preview: sticky top (collapsible) on < lg, sticky right rail on >= lg */}
          <aside className="order-first lg:order-last sticky top-0 z-20 lg:z-10 -mx-1 px-1 py-1.5 lg:m-0 lg:p-0 bg-surface-1/95 backdrop-blur-sm lg:bg-transparent lg:backdrop-blur-none">
            <div className="rounded-xl bg-surface-2 border border-border-subtle p-3 shadow-card space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 min-w-0">
                  <Eye className="w-3.5 h-3.5 text-accent-fg shrink-0" aria-hidden="true" />
                  <span className="text-xs font-semibold truncate">{t.personalize.livePreview}</span>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <span className="text-[10px] font-medium px-1.5 py-0.5 rounded-full bg-success-soft text-success-fg border border-success-border">
                    {t.personalize.offlineBadge}
                  </span>
                  <button
                    type="button"
                    aria-expanded={mobilePreviewOpen}
                    onClick={() => setMobilePreviewOpen((v) => !v)}
                    className="lg:hidden inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-surface-1 border border-border-control text-[11px] font-medium text-fg-secondary hover:text-fg-primary cursor-pointer"
                  >
                    {mobilePreviewOpen ? (
                      <>
                        <span>{t.personalize.collapsePreview}</span>
                        <ChevronUp className="w-3 h-3" aria-hidden="true" />
                      </>
                    ) : (
                      <>
                        <span>{t.personalize.expandPreview}</span>
                        <ChevronDown className="w-3 h-3" aria-hidden="true" />
                      </>
                    )}
                  </button>
                </div>
              </div>

              <div className={mobilePreviewOpen ? "block" : "hidden lg:block"}>
                <DesktopPreviewCard model={previewModel} compact uiLang={uiLang} />
              </div>

              <div className="hidden lg:flex flex-wrap gap-1.5 pt-0.5 text-[11px]">
                <span className="px-2 py-0.5 rounded-md bg-surface-1 border border-border-subtle text-fg-secondary">
                  {previewModel.colorScheme === "dark" ? t.personalize.dark : t.personalize.light} ·{" "}
                  {isZh ? accentMeta.zh : accentMeta.en}
                </span>
                <span className="px-2 py-0.5 rounded-md bg-surface-1 border border-border-subtle text-fg-secondary">
                  {isZh ? wpMeta.zh : wpMeta.en}
                </span>
                <span className="px-2 py-0.5 rounded-md bg-surface-1 border border-border-subtle text-fg-secondary font-mono">
                  {previewModel.userShell} · {paletteMeta.label}
                </span>
                <span className="px-2 py-0.5 rounded-md bg-surface-1 border border-border-subtle text-fg-secondary">
                  {TERMINAL_FONT_LABELS[previewModel.terminalFont]}
                </span>
              </div>
            </div>
          </aside>

          {/* Scrollable Configuration Controls */}
          <div className="min-w-0 space-y-4">
            {/* Safety Mode */}
          {isTauri && (
            <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
              <h2 className="text-sm font-semibold">{t.system.safetyTitle}</h2>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                <button
                  type="button"
                  aria-pressed={safetyMode === "interactive_storage"}
                  onClick={() => setSafetyMode("interactive_storage")}
                  className={`text-left p-3 rounded-lg border transition cursor-pointer space-y-1 ${
                    safetyMode === "interactive_storage"
                      ? "bg-accent-soft border-accent-solid"
                      : "bg-surface-1 border-border-subtle hover:border-border-control"
                  }`}
                >
                  <div className="flex items-center gap-1.5 text-xs font-semibold text-success-fg">
                    <ShieldCheck className="w-4 h-4 shrink-0" aria-hidden="true" />
                    <span>{t.system.safetySafe}</span>
                  </div>
                  <p className="text-xs text-fg-secondary">{t.system.safetySafeDesc}</p>
                </button>

                <button
                  type="button"
                  aria-pressed={safetyMode === "full_wipe_unattended"}
                  onClick={() => setSafetyMode("full_wipe_unattended")}
                  className={`text-left p-3 rounded-lg border transition cursor-pointer space-y-1 ${
                    safetyMode === "full_wipe_unattended"
                      ? "bg-danger-soft border-danger-solid"
                      : "bg-surface-1 border-border-subtle hover:border-border-control"
                  }`}
                >
                  <div className="flex items-center gap-1.5 text-xs font-semibold text-danger-fg">
                    <ShieldAlert className="w-4 h-4 shrink-0" aria-hidden="true" />
                    <span>{t.system.safetyWipe}</span>
                  </div>
                  <p className="text-xs text-fg-secondary">{t.system.safetyWipeDesc}</p>
                </button>
              </div>
            </section>
          )}

          {/* Personalize Desktop, Persona Presets & Passive Live Preview */}
          <PersonalizeDesktopPanel />

          {/* Out-of-the-Box Experience */}
          <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
            <h2 className="text-sm font-semibold">{t.system.experienceTitle}</h2>
            <div className="space-y-3">
              <Toggle
                checked={experience.zero_snap_experience}
                onChange={(v) => setExperience({ zero_snap_experience: v })}
                label={t.system.zeroSnap}
                description={t.system.zeroSnapDesc}
              />
              <Toggle
                checked={experience.auto_gpu_driver}
                onChange={(v) => setExperience({ auto_gpu_driver: v })}
                label={t.system.autoGpu}
                description={t.system.autoGpuDesc}
              />
              <Toggle
                checked={experience.multimedia_codecs}
                onChange={(v) => setExperience({ multimedia_codecs: v })}
                label={t.system.codecs}
              />
              <Toggle
                checked={experience.gaming_ready}
                onChange={(v) => setExperience({ gaming_ready: v })}
                label={t.system.gaming}
              />
              <Toggle
                checked={Boolean(experience.dev_toolchain)}
                onChange={(v) => setExperience({ dev_toolchain: v })}
                label={t.system.devToolchain}
              />

              <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-subtle">
                <label htmlFor="gfl-select-container" className="text-xs font-medium text-fg-primary">
                  {t.system.containerLabel}
                </label>
                <select
                  id="gfl-select-container"
                  value={experience.container_runtime ?? "none"}
                  onChange={(e) =>
                    setExperience({ container_runtime: e.target.value as ContainerRuntime })
                  }
                  className="h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
                >
                  <option value="none">{t.system.containers.none}</option>
                  <option value="podman_rootless">{t.system.containers.podman_rootless}</option>
                  <option value="docker">{t.system.containers.docker}</option>
                </select>
              </div>
            </div>
          </section>

          {/* Progressive Disclosure: Language, Timezone & Mirrors */}
          <Disclosure title={t.system.advancedTitle}>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-2">
              <div className="space-y-1">
                <label htmlFor="gfl-select-locale" className="text-xs font-medium text-fg-secondary block">
                  {t.system.localeLabel}
                </label>
                <select
                  id="gfl-select-locale"
                  value={localization.locale}
                  onChange={(e) => setLocalization({ locale: e.target.value })}
                  className="w-full h-9 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
                >
                  {LOCALES.map((l) => (
                    <option key={l.value} value={l.value}>
                      {l.label}
                    </option>
                  ))}
                </select>
              </div>

              <div className="space-y-1">
                <label htmlFor="gfl-input-timezone" className="text-xs font-medium text-fg-secondary block">
                  {t.system.timezoneLabel}
                </label>
                <input
                  id="gfl-input-timezone"
                  type="text"
                  aria-invalid={Boolean(errors["localization.timezone"])}
                  aria-describedby={
                    errors["localization.timezone"] ? "gfl-err-timezone" : undefined
                  }
                  value={localization.timezone}
                  onChange={(e) => setLocalization({ timezone: e.target.value })}
                  className="w-full h-9 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
                />
                {errors["localization.timezone"] && (
                  <p id="gfl-err-timezone" className="text-xs text-danger-fg">
                    {errors["localization.timezone"]}
                  </p>
                )}
              </div>

              <div className="space-y-1">
                <label htmlFor="gfl-select-ime" className="text-xs font-medium text-fg-secondary block">
                  {t.system.imeLabel}
                </label>
                <select
                  id="gfl-select-ime"
                  value={experience.ime_preset}
                  onChange={(e) => setExperience({ ime_preset: e.target.value as ImePreset })}
                  className="w-full h-9 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
                >
                  <option value="none">{t.system.imes.none}</option>
                  <option value="pinyin">{t.system.imes.pinyin}</option>
                  <option value="rime">{t.system.imes.rime}</option>
                  <option value="mozc">{t.system.imes.mozc}</option>
                  <option value="hangul">{t.system.imes.hangul}</option>
                </select>
              </div>

              {experience.ime_preset === "pinyin" && (
                <div className="space-y-1">
                  <label htmlFor="gfl-select-shuangpin" className="text-xs font-medium text-fg-secondary block">
                    {t.system.shuangpinLabel}
                  </label>
                  <select
                    id="gfl-select-shuangpin"
                    value={experience.shuangpin_schema ?? "full_pinyin"}
                    onChange={(e) =>
                      setExperience({ shuangpin_schema: e.target.value as ShuangpinSchema })
                    }
                    className="w-full h-9 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
                  >
                    {SHUANGPIN_OPTIONS.map((opt) => (
                      <option key={opt.id} value={opt.id}>
                        {uiLang === "zh-CN" ? opt.zh : opt.en}
                      </option>
                    ))}
                  </select>
                </div>
              )}

              <div className="space-y-1">
                <label htmlFor="gfl-select-region" className="text-xs font-medium text-fg-secondary block">
                  {t.system.regionLabel}
                </label>
                <select
                  id="gfl-select-region"
                  value={localization.region_profile}
                  onChange={(e) =>
                    setLocalization({ region_profile: e.target.value as RegionProfile })
                  }
                  className="w-full h-9 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
                >
                  <option value="global">{t.system.regions.global}</option>
                  <option value="cn">{t.system.regions.cn}</option>
                  <option value="jp">{t.system.regions.jp}</option>
                  <option value="kr">{t.system.regions.kr}</option>
                </select>
              </div>
            </div>

            <div className="pt-3 mt-3 border-t border-border-subtle space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <Toggle
                  checked={useMirrors}
                  onChange={setUseMirrors}
                  label={t.system.useMirrors}
                />
                <Button
                  variant="secondary"
                  size="sm"
                  loading={speedtesting}
                  leftIcon={<Gauge className="w-3.5 h-3.5" aria-hidden="true" />}
                  onClick={() => void runSpeedtest()}
                >
                  {speedtesting
                    ? t.system.speedtesting
                    : speedtest
                      ? `${t.system.speedtestReady} (${speedtest.iso.results.length})`
                      : t.system.runSpeedtest}
                </Button>
              </div>
              {speedtestError && (
                <p className="text-xs text-danger-fg">{speedtestError}</p>
              )}
            </div>
          </Disclosure>
          </div>
        </div>
      )}
    </div>
  );
}
