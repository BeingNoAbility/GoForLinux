import { useEffect, useState } from "react";
import * as RadioGroup from "@radix-ui/react-radio-group";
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
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { Field, SelectInput, TextInput } from "./ui/Field";
import { announceStatus } from "./ui/LiveRegion";
import { RadioCards } from "./ui/RadioCards";

function formatGiB(bytes: number): string {
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GiB`;
}

const SYSTEM_CRITICAL_ADVISORIES = new Set<AdvisoryCode>([
  "legacy_bios_detected",
  "intel_rst_vmd_active",
  "low_system_ram",
  "apple_silicon_target_pc_note",
]);

const TIER2_ADVANCED_MODES: OutputMode[] = [
  "ventoy_bundle",
  "vm_seed",
  "virtual_usb_image",
];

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
        className={`w-20 sm:w-24 h-[52px] sm:h-[56px] rounded-md bg-surface-well border relative overflow-hidden transition ${
          selected ? "border-accent-solid" : "border-border-subtle"
        }`}
      >
        {family === "ubuntu" && (
          <div className="absolute inset-x-0 top-0 h-1.5 bg-surface-chip flex items-center justify-center">
            <span className="w-3 h-0.5 rounded-full bg-fg-muted/60" />
          </div>
        )}

        <div
          className={`absolute rounded-[3px] bg-surface-2 border border-border-subtle transition-all duration-200 ${
            isBottomTaskbar
              ? "top-2.5 left-3 right-3 bottom-3.5"
              : "top-2.5 left-4 right-2 bottom-2"
          }`}
        >
          <div className="h-1.5 border-b border-border-subtle flex items-center justify-end gap-0.5 px-1">
            <span className="w-1 h-1 rounded-full bg-fg-muted/60" />
            <span className="w-1 h-1 rounded-full bg-accent-solid/80" />
          </div>
        </div>

        <div
          className={`absolute transition-all duration-200 flex items-center ${
            isBottomTaskbar
              ? "left-1.5 right-1.5 bottom-1 h-2 rounded-[3px] bg-accent-soft-strong border border-accent-border px-1 justify-between"
              : "left-1 top-2.5 bottom-1.5 w-2 rounded-[3px] bg-surface-hover-strong border border-border-subtle py-1 flex-col justify-start gap-0.5"
          }`}
        >
          <div className="flex items-center gap-0.5">
            <span className="w-1 h-1 rounded-[1px] bg-accent-solid" />
            {isBottomTaskbar && (
              <>
                <span className="w-1 h-1 rounded-full bg-fg-muted/70" />
                <span className="w-1 h-1 rounded-full bg-fg-muted/70" />
              </>
            )}
          </div>
          {isBottomTaskbar && (
            <span className="w-2 h-0.5 rounded-full bg-fg-muted/65" />
          )}
        </div>
      </div>
      <span className="text-[11px] font-mono text-fg-muted">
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
    recipeToast,
    setRecipeToast,
    applyRecipe,
    markFieldTouched,
    visibleFieldError,
  } = useIntentConfig();

  const isToGoMode = isTauri && output.mode === "linux_to_go";
  const isAdvancedModeSelected = TIER2_ADVANCED_MODES.includes(output.mode);
  const [advancedModesOpen, setAdvancedModesOpen] = useState(
    () => isAdvancedModeSelected,
  );

  useEffect(() => {
    if (isAdvancedModeSelected) {
      setAdvancedModesOpen(true);
    }
  }, [isAdvancedModeSelected]);

  useEffect(() => {
    if (!recipeToast) return;
    const timer = window.setTimeout(() => setRecipeToast(null), 3600);
    return () => window.clearTimeout(timer);
  }, [recipeToast, setRecipeToast]);

  const distros = catalog?.distros ?? [];
  const selectedDistro = distros.find((d) => d.id === distroId);
  const isAtomicDistro = selectedDistro?.adapter === "fedora-atomic-v1";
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
    const msg = `${t.v05.modes.recipeAppliedToast} ${tpl.title[uiLang]}`;
    setRecipeToast(msg);
    announceStatus(msg, "polite");
  };

  return (
    <fieldset
      disabled={isBusy}
      className="space-y-5 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
    >
      <div>
        <h1 className="text-[17px] font-semibold text-fg-primary tracking-tight">
          {t.step1.title}
        </h1>
        <p className="text-xs text-fg-muted mt-1 leading-relaxed">
          {t.step1.subtitle}
        </p>
      </div>

      {/* Desktop Tier 1 Dual-Goal Switcher + Collapsible Tier 2 Advanced Modes (Beta) */}
      {isTauri && (
        <section
          aria-label={t.v05.modes.primaryTitle}
          className="rounded-lg bg-surface-2 border border-border-subtle p-4 space-y-3"
        >
          <div className="space-y-0.5">
            <h2 className="text-[13.5px] font-semibold text-fg-primary">
              {t.v05.modes.primaryTitle}
            </h2>
            <p className="text-xs text-fg-muted">{t.v05.modes.primarySubtitle}</p>
          </div>

          <RadioCards
            value={isAdvancedModeSelected ? "" : output.mode}
            onValueChange={(nextMode) => {
              if (nextMode) setOutput({ mode: nextMode as OutputMode });
            }}
            ariaLabel={t.v05.modes.primaryTitle}
            gridClassName="grid grid-cols-1 @md:grid-cols-2 gap-2.5"
            options={[
              {
                value: "usb_uefi",
                title: t.studio.modeCards.usb_uefi.title,
                description: t.studio.modeCards.usb_uefi.desc,
                icon: (
                  <Usb
                    className="w-4 h-4 text-accent-fg shrink-0"
                    aria-hidden="true"
                  />
                ),
              },
              {
                value: "linux_to_go",
                title: t.studio.modeCards.linux_to_go.title,
                description: t.studio.modeCards.linux_to_go.desc,
                icon: (
                  <HardDrive
                    className="w-4 h-4 text-accent-fg shrink-0"
                    aria-hidden="true"
                  />
                ),
              },
            ]}
          />

          <Disclosure
            open={advancedModesOpen}
            onOpenChange={setAdvancedModesOpen}
            title={t.v05.modes.advancedTitle}
            summary={t.v05.modes.advancedSummary}
            badge={
              <span className="text-[10.5px] font-mono px-1.5 py-0.5 rounded bg-warning-soft text-warning-fg border border-warning-border">
                {t.v05.modes.betaBadge}
              </span>
            }
            className="bg-surface-well"
          >
            <RadioCards
              value={isAdvancedModeSelected ? output.mode : ""}
              onValueChange={(nextMode) => {
                if (nextMode) setOutput({ mode: nextMode as OutputMode });
              }}
              ariaLabel={t.v05.modes.advancedTitle}
              gridClassName="grid grid-cols-1 @lg:grid-cols-3 gap-2"
              options={[
                {
                  value: "ventoy_bundle",
                  title: t.studio.modeCards.ventoy_bundle.title,
                  description: t.studio.modeCards.ventoy_bundle.desc,
                  icon: (
                    <Sparkles
                      className="w-3.5 h-3.5 text-accent-fg shrink-0"
                      aria-hidden="true"
                    />
                  ),
                },
                {
                  value: "vm_seed",
                  title: t.studio.modeCards.vm_seed.title,
                  description: t.studio.modeCards.vm_seed.desc,
                  icon: (
                    <Disc
                      className="w-3.5 h-3.5 text-accent-fg shrink-0"
                      aria-hidden="true"
                    />
                  ),
                },
                {
                  value: "virtual_usb_image",
                  title: t.v05.modes.virtualUsbTitle,
                  description: t.v05.modes.virtualUsbDesc,
                  icon: (
                    <HardDrive
                      className="w-3.5 h-3.5 text-accent-fg shrink-0"
                      aria-hidden="true"
                    />
                  ),
                },
              ]}
            />
          </Disclosure>
        </section>
      )}

      {/* Web Recipe Studio: Inline Region & Mirror Strategy Picker */}
      {!isTauri && (
        <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-3.5 flex flex-col @md:flex-row @md:items-center justify-between gap-2.5">
          <div className="flex items-center gap-2 text-[13px] font-semibold text-fg-primary">
            <Globe2 className="w-4 h-4 text-accent-fg shrink-0" />
            <label htmlFor="gfl-web-select-region">
              {t.studio.webRegionLabel}
            </label>
          </div>
          <SelectInput
            id="gfl-web-select-region"
            value={localization.region_profile}
            onChange={(e) => switchRegion(e.target.value as RegionProfile)}
            className="w-full @md:w-80 text-xs"
          >
            <option value="global">{t.regions.global}</option>
            <option value="cn">{t.regions.cn}</option>
            <option value="jp">{t.regions.jp}</option>
            <option value="kr">{t.regions.kr}</option>
          </SelectInput>
        </section>
      )}

      {/* Linux To Go Active Mode Clarification Banner */}
      {isToGoMode && (
        <div className="rounded-xl p-3 border bg-accent-soft border-accent-border text-xs flex items-start gap-2.5">
          <HardDrive className="w-4 h-4 text-accent-fg shrink-0 mt-0.5" />
          <div className="space-y-0.5 min-w-0">
            <div className="font-semibold text-accent-fg">
              {t.flashExtras.linuxToGo.safetyBypassTitle}
            </div>
            <p className="text-fg-secondary leading-relaxed">
              {t.flashExtras.linuxToGo.safetyBypassDesc}
            </p>
          </div>
        </div>
      )}

      {/* 1-Click Starter Recipes Gallery with instant micro-feedback toast */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-2.5">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div className="space-y-0.5">
            <div className="flex items-center gap-1.5 text-[13.5px] font-semibold text-fg-primary">
              <Sparkles className="w-3.5 h-3.5 text-accent-fg shrink-0" />
              <h2>{t.recipes.galleryTitle}</h2>
            </div>
            <p className="text-xs text-fg-muted leading-relaxed">
              {t.recipes.gallerySubtitle}
            </p>
          </div>
          {recipeToast && (
            <span className="inline-flex items-center gap-1.5 text-xs font-medium px-2.5 py-1 rounded-md bg-accent-soft border border-accent-border text-accent-fg">
              <Check className="w-3.5 h-3.5 shrink-0" />
              <span>{recipeToast}</span>
            </span>
          )}
        </div>

        <div className="grid grid-cols-1 @md:grid-cols-2 gap-2.5">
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
                className={`gfl-touch-target text-left rounded-xl p-3 border transition space-y-1 cursor-pointer select-none ${
                  isActive
                    ? "bg-accent-soft border-accent-solid"
                    : "bg-surface-well hover:bg-surface-hover-soft border-border-subtle"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[11px] font-semibold px-1.5 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
                    {tpl.badge[uiLang]}
                  </span>
                  {isActive && (
                    <Check className="w-3.5 h-3.5 text-accent-fg shrink-0" />
                  )}
                </div>
                <div className="text-[13px] font-semibold text-fg-primary leading-snug">
                  {tpl.title[uiLang]}
                </div>
                <p className="text-xs text-fg-muted leading-relaxed line-clamp-2">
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
                className={`rounded-xl p-3 border text-xs flex flex-col @md:flex-row @md:items-center justify-between gap-3 ${
                  isBlocker
                    ? "bg-danger-soft border-danger-border text-danger-fg"
                    : isInfo
                      ? "bg-accent-soft border-accent-border text-accent-fg"
                      : "bg-warning-soft border-warning-border text-warning-fg"
                }`}
              >
                <div className="flex items-start gap-2.5">
                  {isInfo ? (
                    <Info className="w-4 h-4 shrink-0 mt-0.5 text-accent-fg" />
                  ) : (
                    <AlertTriangle
                      className={`w-4 h-4 shrink-0 mt-0.5 ${
                        isBlocker ? "text-danger-fg" : "text-warning-fg"
                      }`}
                    />
                  )}
                  <div className="space-y-0.5">
                    <div className="font-semibold text-fg-primary">
                      {advTitle}
                    </div>
                    <p className="text-xs text-fg-secondary leading-relaxed">
                      {advDetail}
                    </p>
                  </div>
                </div>
                {showSwitch && recommendedDistro && (
                  <Button
                    variant="primary"
                    size="sm"
                    onClick={() => setDistroId(recommendedDistro.id)}
                    rightIcon={<ArrowRight className="w-3.5 h-3.5" />}
                    className="shrink-0"
                  >
                    {t.preflight.switchToPrefix} {recommendedDistro.name}
                  </Button>
                )}
              </div>
            );
          })}
        </div>
      )}

      {/* Distro Selection Cards with Radix RadioGroup roving focus & Live Desktop Wireframes */}
      <RadioGroup.Root
        value={distroId}
        onValueChange={(id) => setDistroId(id)}
        aria-label={t.step1.title}
        className="grid grid-cols-1 @lg:grid-cols-2 gap-3.5"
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
            <RadioGroup.Item
              key={d.id}
              value={d.id}
              className={`group text-left rounded-xl p-3.5 sm:p-4 border transition flex flex-col justify-between gap-3 cursor-pointer select-none shadow-card ${
                selected
                  ? "bg-accent-soft border-accent-solid"
                  : "bg-surface-2 hover:bg-surface-hover-soft border-border-subtle"
              }`}
            >
              <div className="space-y-2.5">
                <div className="flex items-start justify-between gap-2.5">
                  <div className="space-y-1.5 min-w-0">
                    <div className="flex items-start gap-2">
                      <span
                        aria-hidden="true"
                        className={`mt-0.5 w-4 h-4 rounded-full flex items-center justify-center border shrink-0 ${
                          selected
                            ? "bg-accent-solid border-accent-solid text-accent-on"
                            : "bg-surface-well border-border-control text-transparent"
                        }`}
                      >
                        <Check className="w-2.5 h-2.5 stroke-[3]" />
                      </span>
                      <div className="text-[14.5px] sm:text-[15px] font-semibold text-fg-primary leading-snug">
                        {d.name}
                      </div>
                    </div>
                    <span className="inline-block text-xs px-2 py-0.5 rounded bg-surface-chip text-fg-secondary border border-border-subtle">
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

                <p className="text-xs text-fg-muted leading-relaxed">
                  {summary}
                </p>

                {showNvidiaTag && (
                  <div className="inline-flex items-center gap-1.5 text-xs text-accent-fg bg-accent-soft border border-accent-border rounded px-2 py-1">
                    <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
                    <span>{t.flashExtras.nvidiaAffinity}</span>
                  </div>
                )}
                {showBazziteNvidiaTag && (
                  <div className="inline-flex items-center gap-1.5 text-xs text-accent-fg bg-accent-soft border border-accent-border rounded px-2 py-1">
                    <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
                    <span>{t.flashExtras.bazziteNvidiaAffinity}</span>
                  </div>
                )}
              </div>

              <div className="pt-2.5 border-t border-border-subtle flex flex-wrap items-center justify-between gap-2 text-xs text-fg-muted font-mono tabular-nums">
                {isToGoMode && d.togo ? (
                  <span>
                    To-Go:{" "}
                    <strong className="text-accent-fg font-semibold">
                      {formatGiB(d.togo.compressed_bytes)}
                    </strong>
                  </span>
                ) : (
                  <span>
                    {t.step1.isoSize}:{" "}
                    <strong className="text-fg-secondary font-semibold">
                      {formatGiB(d.iso.size_bytes)}
                    </strong>
                  </span>
                )}
                <span className="font-sans">{t.v05.arch64Label}</span>
              </div>
            </RadioGroup.Item>
          );
        })}
      </RadioGroup.Root>

      {/* Explicit Fedora KDE + NVIDIA + Secure Boot MOK Advisory */}
      {hasNvidiaSecureBoot && distroId.startsWith("fedora") && (
        <div className="rounded-xl p-3.5 border bg-warning-soft border-warning-border text-xs flex flex-col @lg:flex-row @lg:items-center justify-between gap-3">
          <div className="flex items-start gap-2.5 min-w-0">
            <AlertTriangle className="w-4 h-4 text-warning-fg shrink-0 mt-0.5" />
            <div className="space-y-1 min-w-0">
              <div className="font-semibold text-fg-primary">
                {t.flashExtras.fedoraNvidiaTitle}
              </div>
              <p className="text-xs text-fg-secondary leading-relaxed">
                {t.flashExtras.fedoraNvidiaDetail}
              </p>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2 shrink-0">
            {ubuntuDistro && (
              <Button
                variant="primary"
                size="sm"
                onClick={() => setDistroId(ubuntuDistro.id)}
                rightIcon={<ArrowRight className="w-3.5 h-3.5" />}
              >
                {t.preflight.switchToPrefix} {ubuntuDistro.name}
              </Button>
            )}
            {bazziteNvidiaDistro && (
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setDistroId(bazziteNvidiaDistro.id)}
                rightIcon={<ArrowRight className="w-3.5 h-3.5" />}
              >
                {bazziteNvidiaDistro.name}
              </Button>
            )}
          </div>
        </div>
      )}

      {/* Out-of-the-Box Desktop Experience Tweaks */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3">
        <h2 className="text-[13.5px] font-semibold text-fg-primary">
          {t.step1.experienceTitle}
        </h2>

        {pendingRecipeDotfilesRepo && (
          <div className="rounded-lg bg-warning-soft border border-warning-border p-3 space-y-2 text-xs">
            <div className="flex items-start gap-2">
              <ShieldAlert className="w-4 h-4 text-warning-fg shrink-0 mt-0.5" />
              <div className="space-y-1 min-w-0">
                <div className="font-semibold text-fg-primary">
                  {t.step1.pendingDotfilesTitle}
                </div>
                <p className="text-fg-secondary leading-relaxed">
                  {t.step1.pendingDotfilesDetail}
                </p>
                <div className="font-mono text-[11px] text-warning-fg bg-surface-well border border-border-subtle rounded px-2 py-1 break-all">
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
              className="gfl-touch-target inline-flex items-center gap-2 text-xs font-medium text-fg-primary pl-6 cursor-pointer select-none"
            >
              <span
                className={`w-4 h-4 rounded flex items-center justify-center border ${
                  allowPendingRecipeDotfiles
                    ? "bg-accent-solid border-accent-solid text-accent-on"
                    : "bg-surface-well border-border-control text-transparent"
                }`}
              >
                <Check className="w-3 h-3 stroke-[2.75]" />
              </span>
              <span>{t.step1.pendingDotfilesAllow}</span>
            </button>
          </div>
        )}

        <div className="grid grid-cols-1 @lg:grid-cols-2 gap-2.5">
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
            badge={isAtomicDistro ? t.step1.atomicPrebakedBadge : undefined}
            checked={experience.auto_gpu_driver}
            onChange={(v) => setExperience({ auto_gpu_driver: v })}
          />
          <ExperienceToggleCard
            icon={<Film className="w-4 h-4" />}
            title={t.step1.codecs}
            desc={t.step1.codecsDesc}
            badge={isAtomicDistro ? t.step1.atomicPrebakedBadge : undefined}
            checked={experience.multimedia_codecs}
            onChange={(v) => setExperience({ multimedia_codecs: v })}
          />
          <ExperienceToggleCard
            icon={<Gamepad2 className="w-4 h-4" />}
            title={t.step1.gamingReady}
            desc={t.step1.gamingReadyDesc}
            badge={isAtomicDistro ? t.step1.atomicPrebakedBadge : undefined}
            checked={experience.gaming_ready}
            onChange={(v) => setExperience({ gaming_ready: v })}
          />
          <ExperienceToggleCard
            icon={<Type className="w-4 h-4" />}
            title={t.step1.cjkFonts}
            desc={t.step1.cjkFontsDesc}
            badge={isAtomicDistro ? t.step1.atomicPrebakedBadge : undefined}
            checked={experience.cjk_font_tuning}
            onChange={(v) => setExperience({ cjk_font_tuning: v })}
          />

          <div className="@lg:col-span-2 rounded-md bg-surface-well border border-border-subtle p-3 flex flex-col @md:flex-row @md:items-center justify-between gap-2.5">
            <div className="flex items-center gap-2 text-[13px] font-medium text-fg-secondary">
              <Keyboard className="w-4 h-4 text-fg-muted shrink-0" />
              <label htmlFor="gfl-select-ime">{t.step1.imeLabel}</label>
            </div>
            <SelectInput
              id="gfl-select-ime"
              value={experience.ime_preset}
              onChange={(e) =>
                setExperience({ ime_preset: e.target.value as ImePreset })
              }
              className="w-full @md:w-80 text-xs"
            >
              <option value="none">{t.step1.imes.none}</option>
              <option value="pinyin">{t.step1.imes.pinyin}</option>
              <option value="mozc">{t.step1.imes.mozc}</option>
              <option value="hangul">{t.step1.imes.hangul}</option>
            </SelectInput>
          </div>

          <div className="@lg:col-span-2">
            <Disclosure
              open={effectiveDevDrawerOpen}
              onOpenChange={setDevDrawerOpen}
              title={
                <span className="inline-flex items-center gap-2">
                  <Terminal className="w-4 h-4 text-accent-fg shrink-0" />
                  <span>{t.studio.devDrawerTitle}</span>
                </span>
              }
              summary={t.studio.devDrawerSubtitle}
              className="bg-surface-well"
            >
              <ExperienceToggleCard
                icon={<Terminal className="w-4 h-4" />}
                title={t.step1.devToolchain}
                desc={
                  isAtomicDistro
                    ? t.step1.atomicDevToolchainDesc
                    : t.step1.devToolchainDesc
                }
                checked={Boolean(experience.dev_toolchain)}
                onChange={(v) => setExperience({ dev_toolchain: v })}
              />

              <div className="rounded-md bg-surface-2 border border-border-subtle p-3 flex flex-col @md:flex-row @md:items-center justify-between gap-2.5">
                <div className="flex items-center gap-2 text-[13px] font-medium text-fg-secondary">
                  <Terminal className="w-4 h-4 text-accent-fg shrink-0" />
                  <label htmlFor="gfl-select-container">
                    {t.step1.containerRuntimeLabel}
                  </label>
                </div>
                <SelectInput
                  id="gfl-select-container"
                  value={experience.container_runtime ?? "none"}
                  onChange={(e) => {
                    const next = e.target.value as ContainerRuntime;
                    setExperience({
                      container_runtime: next === "none" ? undefined : next,
                    });
                  }}
                  className="w-full @md:w-96 text-xs"
                >
                  <option value="none">{t.step1.containerRuntimes.none}</option>
                  <option value="podman_rootless">
                    {t.step1.containerRuntimes.podman_rootless}
                  </option>
                  <option value="docker">
                    {t.step1.containerRuntimes.docker}
                  </option>
                </SelectInput>
              </div>

              <div className="rounded-md bg-surface-2 border border-border-subtle p-3">
                <Field
                  htmlFor="gfl-input-dotfiles-repo"
                  label={t.step1.dotfilesLabel}
                  error={dotfilesError}
                  hint={!dotfilesError ? t.step1.dotfilesHint : undefined}
                >
                  {({ inputId, describedBy, invalid }) => (
                    <div className="relative">
                      <GitBranch className="w-3.5 h-3.5 text-accent-fg absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none" />
                      <TextInput
                        id={inputId}
                        type="url"
                        invalid={invalid}
                        aria-describedby={describedBy}
                        value={experience.dotfiles_repo ?? ""}
                        onBlur={() => markFieldTouched("experience.dotfiles_repo")}
                        onChange={(e) => {
                          const raw = e.target.value;
                          setExperience({
                            dotfiles_repo: raw.length > 0 ? raw : undefined,
                          });
                        }}
                        placeholder={t.step1.dotfilesPlaceholder}
                        className="pl-8 font-mono text-xs"
                      />
                    </div>
                  )}
                </Field>
              </div>
            </Disclosure>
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
  badge,
  checked,
  onChange,
}: {
  icon: React.ReactNode;
  title: string;
  desc: string;
  badge?: string;
  checked: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      onClick={() => onChange(!checked)}
      className={`gfl-touch-target text-left rounded-lg p-3 border flex items-start gap-2.5 transition cursor-pointer select-none ${
        checked
          ? "bg-accent-soft border-accent-border"
          : "bg-surface-well hover:bg-surface-hover-soft border-border-subtle"
      }`}
    >
      <span
        className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 transition ${
          checked
            ? "bg-accent-solid border-accent-solid text-accent-on"
            : "bg-surface-2 border-border-control text-transparent"
        }`}
      >
        <Check className="w-3 h-3 stroke-[2.75]" />
      </span>
      <div className="space-y-1 min-w-0">
        <div className="flex flex-wrap items-center gap-1.5 text-[13px] font-medium text-fg-primary leading-snug">
          <span className={checked ? "text-accent-fg" : "text-fg-muted"}>
            {icon}
          </span>
          <span>{title}</span>
          {badge && (
            <span className="text-[10.5px] font-mono px-1.5 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
              {badge}
            </span>
          )}
        </div>
        <p className="text-xs text-fg-muted leading-relaxed">{desc}</p>
      </div>
    </button>
  );
}
