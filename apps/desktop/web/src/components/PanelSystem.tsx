import { useState } from "react";
import type {
  AdvisoryCode,
  ContainerRuntime,
  DistroFamily,
  ImePreset,
  OutputMode,
  RegionProfile,
} from "../types/gfl";
import {
  AlertTriangle,
  ArrowRight,
  Check,
  ChevronDown,
  ChevronUp,
  Cpu,
  Disc,
  Film,
  Gamepad2,
  GitBranch,
  Globe2,
  HardDrive,
  Info,
  Keyboard,
  LayoutPanelTop,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Terminal,
  Type,
  Usb,
} from "lucide-react";
import { FEATURED_RECIPE_TEMPLATES } from "../data/featuredRecipes";
import { pickI18n } from "../i18n";
import { validateRecipe } from "../lib/recipe";
import { useEnvironment, useIntentConfig } from "../state/wizardStore";

const DESKTOP_PRIMARY_MODES: OutputMode[] = [
  "usb_uefi",
  "linux_to_go",
  "ventoy_bundle",
  "vm_seed",
];

function formatGiB(bytes: number): string {
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GiB`;
}

const SYSTEM_CRITICAL_ADVISORIES = new Set<AdvisoryCode>([
  "legacy_bios_detected",
  "intel_rst_vmd_active",
  "low_system_ram",
  "apple_silicon_target_pc_note",
]);

function MiniDesktopWireframe({
  family,
  windowsLike,
  selected,
  bottomLabel,
  sideLabel,
}: {
  family: DistroFamily;
  windowsLike: boolean;
  selected: boolean;
  bottomLabel: string;
  sideLabel: string;
}) {
  const isBottomTaskbar = family === "fedora" || windowsLike;
  return (
    <div className="shrink-0 flex flex-col items-end gap-1">
      <div
        aria-hidden="true"
        className={`w-20 sm:w-24 h-[52px] sm:h-[56px] rounded-md bg-surface-3 border relative overflow-hidden transition ${
          selected ? "border-emerald-500/45" : "border-white/[0.08]"
        }`}
      >
        {family === "ubuntu" && (
          <div className="absolute inset-x-0 top-0 h-1.5 bg-white/[0.08] flex items-center justify-center">
            <span className="w-3 h-0.5 rounded-full bg-zinc-400/60" />
          </div>
        )}

        <div
          className={`absolute rounded-[3px] bg-surface-2 border border-white/[0.09] transition-all duration-200 ${
            isBottomTaskbar
              ? "top-2.5 left-3 right-3 bottom-3.5"
              : "top-2.5 left-4 right-2 bottom-2"
          }`}
        >
          <div className="h-1.5 border-b border-white/[0.06] flex items-center justify-end gap-0.5 px-1">
            <span className="w-1 h-1 rounded-full bg-zinc-500" />
            <span className="w-1 h-1 rounded-full bg-emerald-400/70" />
          </div>
        </div>

        <div
          className={`absolute transition-all duration-200 flex items-center ${
            isBottomTaskbar
              ? "left-1.5 right-1.5 bottom-1 h-2 rounded-[3px] bg-emerald-500/25 border border-emerald-400/45 px-1 justify-between"
              : "left-1 top-2.5 bottom-1.5 w-2 rounded-[3px] bg-zinc-700/60 border border-white/[0.12] py-1 flex-col justify-start gap-0.5"
          }`}
        >
          <div className="flex items-center gap-0.5">
            <span className="w-1 h-1 rounded-[1px] bg-emerald-300" />
            {isBottomTaskbar && (
              <>
                <span className="w-1 h-1 rounded-full bg-zinc-300/80" />
                <span className="w-1 h-1 rounded-full bg-zinc-300/80" />
              </>
            )}
          </div>
          {isBottomTaskbar && (
            <span className="w-2 h-0.5 rounded-full bg-zinc-400/70" />
          )}
        </div>
      </div>
      <span className="text-[10px] sm:text-[11px] font-mono text-zinc-500">
        {isBottomTaskbar ? bottomLabel : sideLabel}
      </span>
    </div>
  );
}

export function PanelSystem() {
  const { isTauri, uiLang, t, catalog, hostPreflight } = useEnvironment();
  const {
    isBusy,
    distroId,
    setDistroId,
    output,
    setOutput,
    localization,
    switchRegion,
    experience,
    setExperience,
    pendingRecipeDotfilesRepo,
    allowPendingRecipeDotfiles,
    setAllowPendingRecipeDotfiles,
    activeRecipeBanner,
    applyRecipe,
    markFieldTouched,
    visibleFieldError,
  } = useIntentConfig();

  const isToGoMode = isTauri && output.mode === "linux_to_go";
  const distros = catalog?.distros ?? [];
  const ubuntuDistro = distros.find((d) => d.family === "ubuntu");
  const bazziteNvidiaDistro = distros.find((d) => d.id === "bazzite-nvidia");
  const criticalAdvisories =
    hostPreflight?.advisories.filter((a) =>
      SYSTEM_CRITICAL_ADVISORIES.has(a.code),
    ) ?? [];
  const hasNvidiaGpu = Boolean(
    hostPreflight?.gpus.some((g) => g.vendor === "nvidia"),
  );
  const hasNvidiaSecureBoot = Boolean(
    hostPreflight?.advisories.some((a) => a.code === "nvidia_secure_boot") ||
      (hostPreflight?.secure_boot && hasNvidiaGpu),
  );
  const dotfilesError = visibleFieldError("experience.dotfiles_repo");
  const [devDrawerOpen, setDevDrawerOpen] = useState(
    () =>
      Boolean(experience.dev_toolchain) ||
      Boolean(
        experience.container_runtime && experience.container_runtime !== "none",
      ) ||
      Boolean(experience.dotfiles_repo?.trim()),
  );
  const effectiveDevDrawerOpen =
    devDrawerOpen || Boolean(dotfilesError) || Boolean(pendingRecipeDotfilesRepo);

  const handleSelectFeaturedRecipe = (
    tpl: (typeof FEATURED_RECIPE_TEMPLATES)[number],
  ) => {
    const built = tpl.build(localization.region_profile, uiLang);
    const validated = validateRecipe(built, catalog);
    applyRecipe(validated);
  };

  return (
    <fieldset
      disabled={isBusy}
      className="space-y-5 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
    >
      <div>
        <h1 className="text-[16px] font-semibold text-zinc-100 tracking-tight">
          {t.step1.title}
        </h1>
        <p className="text-xs text-zinc-400 mt-1 leading-relaxed">
          {t.step1.subtitle}
        </p>
      </div>

      {/* Desktop Step 0: Goal / Output Mode Selector */}
      {isTauri && (
        <section
          aria-label={t.studio.modeSelectorTitle}
          className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 space-y-2.5"
        >
          <div className="space-y-0.5">
            <h2 className="text-[13px] font-semibold text-zinc-100">
              {t.studio.modeSelectorTitle}
            </h2>
            <p className="text-xs text-zinc-400">
              {t.studio.modeSelectorSubtitle}
            </p>
          </div>
          <div
            role="radiogroup"
            aria-label={t.studio.modeSelectorTitle}
            className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2"
          >
            {DESKTOP_PRIMARY_MODES.map((m) => {
              const selected = output.mode === m;
              const card = t.studio.modeCards[m as keyof typeof t.studio.modeCards];
              const ModeIcon =
                m === "usb_uefi"
                  ? Usb
                  : m === "linux_to_go"
                    ? HardDrive
                    : m === "ventoy_bundle"
                      ? Sparkles
                      : Disc;
              return (
                <button
                  key={m}
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  onClick={() => setOutput({ mode: m })}
                  className={`text-left rounded-md p-2.5 border transition space-y-1 cursor-pointer ${
                    selected
                      ? "bg-emerald-500/[0.08] border-emerald-500/50"
                      : "bg-surface-3 hover:bg-surface-hover-soft border-white/[0.07]"
                  }`}
                >
                  <div className="flex items-center gap-1.5 text-xs font-semibold text-zinc-100">
                    <ModeIcon
                      className={`w-3.5 h-3.5 shrink-0 ${
                        selected ? "text-emerald-400" : "text-zinc-400"
                      }`}
                    />
                    <span className="truncate">{card.title}</span>
                  </div>
                  <p className="text-[11px] text-zinc-400 leading-snug line-clamp-2">
                    {card.desc}
                  </p>
                </button>
              );
            })}
          </div>
        </section>
      )}

      {/* Web Recipe Studio: Inline Region & Mirror Strategy Picker */}
      {!isTauri && (
        <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5">
          <div className="flex items-center gap-2 text-[13px] font-semibold text-zinc-100">
            <Globe2 className="w-4 h-4 text-emerald-400 shrink-0" />
            <label htmlFor="gfl-web-select-region">
              {t.studio.webRegionLabel}
            </label>
          </div>
          <select
            id="gfl-web-select-region"
            value={localization.region_profile}
            onChange={(e) => switchRegion(e.target.value as RegionProfile)}
            className="w-full sm:w-80 h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs text-zinc-100 cursor-pointer"
          >
            <option value="global">{t.regions.global}</option>
            <option value="cn">{t.regions.cn}</option>
            <option value="jp">{t.regions.jp}</option>
            <option value="kr">{t.regions.kr}</option>
          </select>
        </section>
      )}

      {/* Linux To Go Active Mode Clarification Banner */}
      {isToGoMode && (
        <div className="rounded-lg p-3 border bg-emerald-500/[0.07] border-emerald-500/35 text-xs flex items-start gap-2.5">
          <HardDrive className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
          <div className="space-y-0.5 min-w-0">
            <div className="font-semibold text-emerald-200">
              {t.flashExtras.linuxToGo.safetyBypassTitle}
            </div>
            <p className="text-zinc-300 leading-relaxed">
              {t.flashExtras.linuxToGo.safetyBypassDesc}
            </p>
          </div>
        </div>
      )}

      {/* 1-Click Starter Recipes Gallery */}
      <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 space-y-2.5">
        <div className="space-y-0.5">
          <div className="flex items-center gap-1.5 text-[13px] font-semibold text-zinc-100">
            <Sparkles className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
            <h2>{t.recipes.galleryTitle}</h2>
          </div>
          <p className="text-xs text-zinc-400 leading-relaxed">
            {t.recipes.gallerySubtitle}
          </p>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
          {FEATURED_RECIPE_TEMPLATES.map((tpl) => {
            const candidateName = tpl.build(
              localization.region_profile,
              uiLang,
            ).name;
            const isActive =
              Boolean(activeRecipeBanner?.title) &&
              activeRecipeBanner?.title === candidateName;
            return (
              <button
                key={tpl.id}
                type="button"
                onClick={() => handleSelectFeaturedRecipe(tpl)}
                className={`text-left rounded-md p-2.5 border transition space-y-1 cursor-pointer ${
                  isActive
                    ? "bg-emerald-500/[0.08] border-emerald-500/50"
                    : "bg-surface-3 hover:bg-surface-hover-soft border-white/[0.07]"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[11px] font-semibold px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 border border-emerald-500/25">
                    {tpl.badge[uiLang]}
                  </span>
                  {isActive && (
                    <Check className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                  )}
                </div>
                <div className="text-[13px] font-semibold text-zinc-100 leading-snug">
                  {tpl.title[uiLang]}
                </div>
                <p className="text-[11.5px] text-zinc-400 leading-relaxed line-clamp-2">
                  {tpl.subtitle[uiLang]}
                </p>
              </button>
            );
          })}
        </div>
      </section>

      {/* Critical Firmware, Storage & Host Architecture Advisories */}
      {criticalAdvisories.length > 0 && (
        <div className="space-y-2">
          {criticalAdvisories.map((adv) => {
            const isBlocker = adv.severity === "blocker";
            const isInfo = adv.severity === "info";
            const recommendedDistro = adv.recommended_distro_id
              ? distros.find((d) => d.id === adv.recommended_distro_id)
              : undefined;
            const showSwitch =
              Boolean(recommendedDistro) &&
              adv.recommended_distro_id !== distroId;
            const localized = t.preflight.advisoryCopy[adv.code];
            const advTitle =
              uiLang === "en" && adv.title
                ? adv.title
                : (localized?.title ?? adv.title);
            const advDetail =
              uiLang === "en" && adv.detail
                ? adv.detail
                : (localized?.detail ?? adv.detail);

            return (
              <div
                key={adv.code}
                className={`rounded-lg p-3 border text-xs flex flex-col sm:flex-row sm:items-center justify-between gap-3 ${
                  isBlocker
                    ? "bg-rose-500/[0.08] border-rose-500/35 text-rose-100"
                    : isInfo
                      ? "bg-emerald-500/[0.06] border-emerald-500/30 text-emerald-100"
                      : "bg-amber-500/[0.07] border-amber-500/30 text-amber-100"
                }`}
              >
                <div className="flex items-start gap-2.5">
                  {isInfo ? (
                    <Info className="w-4 h-4 shrink-0 mt-0.5 text-emerald-400" />
                  ) : (
                    <AlertTriangle
                      className={`w-4 h-4 shrink-0 mt-0.5 ${
                        isBlocker ? "text-rose-400" : "text-amber-400"
                      }`}
                    />
                  )}
                  <div className="space-y-0.5">
                    <div className="font-semibold text-zinc-100">{advTitle}</div>
                    <p className="text-xs text-zinc-300 leading-relaxed">
                      {advDetail}
                    </p>
                  </div>
                </div>
                {showSwitch && recommendedDistro && (
                  <button
                    type="button"
                    onClick={() => setDistroId(recommendedDistro.id)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md text-xs font-semibold bg-emerald-500 hover:bg-emerald-400 text-zinc-950 transition cursor-pointer shrink-0"
                  >
                    <span>
                      {t.preflight.switchToPrefix} {recommendedDistro.name}
                    </span>
                    <ArrowRight className="w-3.5 h-3.5" />
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}

      {/* Distro Selection Cards with Live Desktop Wireframes */}
      <div
        role="radiogroup"
        aria-label={t.step1.title}
        className="grid grid-cols-1 md:grid-cols-2 gap-3.5"
      >
        {distros.map((d) => {
          const selected = d.id === distroId;
          const badge = pickI18n(d.scene_badge_i18n, uiLang, d.name);
          const summary = pickI18n(d.summary_i18n, uiLang, "");
          const showNvidiaTag =
            hasNvidiaSecureBoot && d.family === "ubuntu";
          const showBazziteNvidiaTag =
            hasNvidiaGpu && d.id === "bazzite-nvidia";

          return (
            <button
              key={d.id}
              type="button"
              role="radio"
              aria-checked={selected}
              onClick={() => setDistroId(d.id)}
              className={`text-left rounded-lg p-3.5 sm:p-4 border transition flex flex-col justify-between gap-3 cursor-pointer ${
                selected
                  ? "bg-emerald-500/[0.07] border-emerald-500/55"
                  : "bg-surface-2 hover:bg-surface-hover border-white/[0.08]"
              }`}
            >
              <div className="space-y-2.5">
                <div className="flex items-start justify-between gap-2.5">
                  <div className="space-y-1.5 min-w-0">
                    <div className="flex items-start gap-2">
                      <span
                        className={`mt-0.5 w-4 h-4 rounded-full flex items-center justify-center border shrink-0 ${
                          selected
                            ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                            : "bg-surface-3 border-zinc-600 text-transparent"
                        }`}
                      >
                        <Check className="w-2.5 h-2.5 stroke-[3]" />
                      </span>
                      <h2 className="text-[14.5px] sm:text-[15px] font-semibold text-zinc-100 leading-snug">
                        {d.name}
                      </h2>
                    </div>
                    <span className="inline-block text-xs px-2 py-0.5 rounded bg-white/[0.05] text-zinc-300 border border-white/[0.07]">
                      {badge}
                    </span>
                  </div>

                  <MiniDesktopWireframe
                    family={d.family}
                    windowsLike={experience.windows_like_desktop}
                    selected={selected}
                    bottomLabel={t.flashExtras.wireframeBottomDock}
                    sideLabel={t.flashExtras.wireframeSideDock}
                  />
                </div>

                <p className="text-xs text-zinc-400 leading-relaxed">
                  {summary}
                </p>

                {showNvidiaTag && (
                  <div className="inline-flex items-center gap-1.5 text-xs text-emerald-300 bg-emerald-500/10 border border-emerald-500/25 rounded px-2 py-1">
                    <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
                    <span>{t.flashExtras.nvidiaAffinity}</span>
                  </div>
                )}
                {showBazziteNvidiaTag && (
                  <div className="inline-flex items-center gap-1.5 text-xs text-emerald-300 bg-emerald-500/10 border border-emerald-500/25 rounded px-2 py-1">
                    <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
                    <span>{t.flashExtras.bazziteNvidiaAffinity}</span>
                  </div>
                )}
              </div>

              <div className="pt-2.5 border-t border-white/[0.06] flex flex-wrap items-center justify-between gap-2 text-xs text-zinc-400 font-mono tabular-nums">
                {isToGoMode && d.togo ? (
                  <span>
                    To-Go .raw.zst:{" "}
                    <strong className="text-emerald-300 font-semibold">
                      {formatGiB(d.togo.compressed_bytes)}
                    </strong>
                  </span>
                ) : (
                  <span>
                    {t.step1.isoSize}:{" "}
                    <strong className="text-zinc-200 font-semibold">
                      {formatGiB(d.iso.size_bytes)}
                    </strong>
                  </span>
                )}
                <span>{d.arch.toUpperCase()}</span>
              </div>
            </button>
          );
        })}
      </div>

      {/* Explicit Fedora KDE + NVIDIA + Secure Boot MOK Advisory */}
      {hasNvidiaSecureBoot && distroId.startsWith("fedora") && (
        <div className="rounded-lg p-3.5 border bg-amber-500/[0.07] border-amber-500/30 text-xs flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div className="flex items-start gap-2.5 min-w-0">
            <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
            <div className="space-y-1 min-w-0">
              <div className="font-semibold text-zinc-100">
                {t.flashExtras.fedoraNvidiaTitle}
              </div>
              <p className="text-xs text-zinc-300 leading-relaxed">
                {t.flashExtras.fedoraNvidiaDetail}
              </p>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2 shrink-0">
            {ubuntuDistro && (
              <button
                type="button"
                onClick={() => setDistroId(ubuntuDistro.id)}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md text-xs font-semibold bg-emerald-500 hover:bg-emerald-400 text-zinc-950 transition cursor-pointer"
              >
                <span>
                  {t.preflight.switchToPrefix} {ubuntuDistro.name}
                </span>
                <ArrowRight className="w-3.5 h-3.5" />
              </button>
            )}
            {bazziteNvidiaDistro && (
              <button
                type="button"
                onClick={() => setDistroId(bazziteNvidiaDistro.id)}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md text-xs font-medium bg-surface-3 hover:bg-surface-hover border border-emerald-500/40 text-emerald-300 transition cursor-pointer"
              >
                <span>{bazziteNvidiaDistro.name}</span>
                <ArrowRight className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </div>
      )}

      {/* Out-of-the-Box Desktop Experience Tweaks */}
      <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 sm:p-4 space-y-3">
        <h3 className="text-[13.5px] font-semibold text-zinc-100">
          {t.step1.experienceTitle}
        </h3>

        {pendingRecipeDotfilesRepo && (
          <div className="rounded-md bg-amber-500/[0.08] border border-amber-500/35 p-3 space-y-2 text-xs">
            <div className="flex items-start gap-2">
              <ShieldAlert className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
              <div className="space-y-1 min-w-0">
                <div className="font-semibold text-zinc-100">
                  {t.step1.pendingDotfilesTitle}
                </div>
                <p className="text-zinc-300 leading-relaxed">
                  {t.step1.pendingDotfilesDetail}
                </p>
                <div className="font-mono text-[11px] text-amber-200 bg-surface-3 border border-white/[0.08] rounded px-2 py-1 break-all select-text">
                  {pendingRecipeDotfilesRepo}
                </div>
              </div>
            </div>
            <button
              type="button"
              role="checkbox"
              aria-checked={allowPendingRecipeDotfiles}
              onClick={() =>
                setAllowPendingRecipeDotfiles(!allowPendingRecipeDotfiles)
              }
              className="inline-flex items-center gap-2 text-xs font-medium text-zinc-100 pl-6 cursor-pointer"
            >
              <span
                className={`w-4 h-4 rounded flex items-center justify-center border ${
                  allowPendingRecipeDotfiles
                    ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                    : "bg-surface-3 border-zinc-500 text-transparent"
                }`}
              >
                <Check className="w-3 h-3 stroke-[2.75]" />
              </span>
              <span>{t.step1.pendingDotfilesAllow}</span>
            </button>
          </div>
        )}

        <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
          <ExperienceToggleCard
            icon={<LayoutPanelTop className="w-4 h-4" />}
            title={t.step1.windowsLike}
            desc={t.step1.windowsLikeDesc}
            checked={experience.windows_like_desktop}
            onChange={(v) => setExperience({ windows_like_desktop: v })}
          />
          <ExperienceToggleCard
            icon={<Cpu className="w-4 h-4" />}
            title={t.step1.autoGpu}
            desc={t.step1.autoGpuDesc}
            checked={experience.auto_gpu_driver}
            onChange={(v) => setExperience({ auto_gpu_driver: v })}
          />
          <ExperienceToggleCard
            icon={<Film className="w-4 h-4" />}
            title={t.step1.codecs}
            desc={t.step1.codecsDesc}
            checked={experience.multimedia_codecs}
            onChange={(v) => setExperience({ multimedia_codecs: v })}
          />
          <ExperienceToggleCard
            icon={<Gamepad2 className="w-4 h-4" />}
            title={t.step1.gamingReady}
            desc={t.step1.gamingReadyDesc}
            checked={experience.gaming_ready}
            onChange={(v) => setExperience({ gaming_ready: v })}
          />
          <ExperienceToggleCard
            icon={<Type className="w-4 h-4" />}
            title={t.step1.cjkFonts}
            desc={t.step1.cjkFontsDesc}
            checked={experience.cjk_font_tuning}
            onChange={(v) => setExperience({ cjk_font_tuning: v })}
          />

          <div className="md:col-span-2 rounded-md bg-surface-3 border border-white/[0.07] p-3 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5">
            <div className="flex items-center gap-2 text-[13px] font-medium text-zinc-200">
              <Keyboard className="w-4 h-4 text-zinc-400 shrink-0" />
              <label htmlFor="gfl-select-ime">{t.step1.imeLabel}</label>
            </div>
            <select
              id="gfl-select-ime"
              value={experience.ime_preset}
              onChange={(e) =>
                setExperience({ ime_preset: e.target.value as ImePreset })
              }
              className="w-full sm:w-80 h-8 rounded-md bg-surface-2 border border-white/[0.1] px-2.5 text-xs text-zinc-100 cursor-pointer"
            >
              <option value="none">{t.step1.imes.none}</option>
              <option value="pinyin">{t.step1.imes.pinyin}</option>
              <option value="mozc">{t.step1.imes.mozc}</option>
              <option value="hangul">{t.step1.imes.hangul}</option>
            </select>
          </div>

          {/* Collapsible Developer & Advanced Provisioning Drawer */}
          <div className="md:col-span-2 rounded-md bg-surface-3 border border-white/[0.08] overflow-hidden">
            <button
              type="button"
              aria-expanded={effectiveDevDrawerOpen}
              onClick={() => setDevDrawerOpen((v) => !v)}
              className="w-full px-3 py-2.5 flex items-center justify-between gap-2 text-left hover:bg-surface-hover-soft transition cursor-pointer"
            >
              <div className="min-w-0">
                <div className="flex items-center gap-2 text-[13px] font-medium text-zinc-200">
                  <Terminal className="w-4 h-4 text-emerald-400 shrink-0" />
                  <span>{t.studio.devDrawerTitle}</span>
                </div>
                <p className="text-[11.5px] text-zinc-400 mt-0.5 truncate">
                  {t.studio.devDrawerSubtitle}
                </p>
              </div>
              {effectiveDevDrawerOpen ? (
                <ChevronUp className="w-4 h-4 text-zinc-400 shrink-0" />
              ) : (
                <ChevronDown className="w-4 h-4 text-zinc-400 shrink-0" />
              )}
            </button>

            {effectiveDevDrawerOpen && (
              <div className="p-3 pt-2 border-t border-white/[0.07] space-y-2.5">
                <ExperienceToggleCard
                  icon={<Terminal className="w-4 h-4" />}
                  title={t.step1.devToolchain}
                  desc={t.step1.devToolchainDesc}
                  checked={Boolean(experience.dev_toolchain)}
                  onChange={(v) => setExperience({ dev_toolchain: v })}
                />

                <div className="rounded-md bg-surface-2 border border-white/[0.07] p-3 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5">
                  <div className="flex items-center gap-2 text-[13px] font-medium text-zinc-200">
                    <Terminal className="w-4 h-4 text-emerald-400 shrink-0" />
                    <label htmlFor="gfl-select-container">
                      {t.step1.containerRuntimeLabel}
                    </label>
                  </div>
                  <select
                    id="gfl-select-container"
                    value={experience.container_runtime ?? "none"}
                    onChange={(e) => {
                      const next = e.target.value as ContainerRuntime;
                      setExperience({
                        container_runtime: next === "none" ? undefined : next,
                      });
                    }}
                    className="w-full sm:w-96 h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs text-zinc-100 cursor-pointer"
                  >
                    <option value="none">{t.step1.containerRuntimes.none}</option>
                    <option value="podman_rootless">
                      {t.step1.containerRuntimes.podman_rootless}
                    </option>
                    <option value="docker">
                      {t.step1.containerRuntimes.docker}
                    </option>
                  </select>
                </div>

                <div className="rounded-md bg-surface-2 border border-white/[0.07] p-3 space-y-1.5">
                  <div className="flex items-center gap-2 text-[13px] font-medium text-zinc-200">
                    <GitBranch className="w-4 h-4 text-emerald-400 shrink-0" />
                    <label htmlFor="gfl-input-dotfiles-repo">
                      {t.step1.dotfilesLabel}
                    </label>
                  </div>
                  <input
                    id="gfl-input-dotfiles-repo"
                    type="url"
                    value={experience.dotfiles_repo ?? ""}
                    onBlur={() => markFieldTouched("experience.dotfiles_repo")}
                    onChange={(e) => {
                      const raw = e.target.value;
                      setExperience({
                        dotfiles_repo: raw.length > 0 ? raw : undefined,
                      });
                    }}
                    placeholder={t.step1.dotfilesPlaceholder}
                    className={`w-full h-8 rounded-md bg-surface-3 border px-2.5 text-xs font-mono text-zinc-100 select-text ${
                      dotfilesError
                        ? "border-rose-500/60 focus:outline-rose-400"
                        : "border-white/[0.1]"
                    }`}
                  />
                  {dotfilesError ? (
                    <p className="text-xs text-rose-300 leading-snug">
                      {dotfilesError}
                    </p>
                  ) : (
                    <p className="text-[11.5px] text-zinc-400 leading-relaxed">
                      {t.step1.dotfilesHint}
                    </p>
                  )}
                </div>
              </div>
            )}
          </div>
        </div>
      </section>
    </fieldset>
  );
}

function ExperienceToggleCard({
  icon,
  title,
  desc,
  checked,
  onChange,
}: {
  icon: React.ReactNode;
  title: string;
  desc: string;
  checked: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      onClick={() => onChange(!checked)}
      className={`text-left rounded-md p-3 border flex items-start gap-2.5 transition cursor-pointer ${
        checked
          ? "bg-emerald-500/[0.06] border-emerald-500/40"
          : "bg-surface-3 hover:bg-surface-hover-soft border-white/[0.07]"
      }`}
    >
      <span
        className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 transition ${
          checked
            ? "bg-emerald-500 border-emerald-500 text-zinc-950"
            : "bg-surface-2 border-zinc-600 text-transparent"
        }`}
      >
        <Check className="w-3 h-3 stroke-[2.75]" />
      </span>
      <div className="space-y-1 min-w-0">
        <div className="flex items-center gap-1.5 text-[13px] font-medium text-zinc-100 leading-snug">
          <span
            className={
              checked ? "text-emerald-400 shrink-0" : "text-zinc-400 shrink-0"
            }
          >
            {icon}
          </span>
          <span>{title}</span>
        </div>
        <p className="text-xs text-zinc-400 leading-relaxed">{desc}</p>
      </div>
    </button>
  );
}
