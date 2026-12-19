import { Suspense, lazy, useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Compass,
  Languages,
  Share2,
  ShieldAlert,
  SlidersHorizontal,
  Sparkles,
  Wrench,
  X,
} from "lucide-react";
import { UI_LANG_LABELS, type UiLang } from "../../i18n";
import {
  useBuildPipeline,
  useEnvironment,
  useIntentConfig,
} from "../../state/wizardStore";
import { RecipeModal } from "../RecipeModal";
import { AppUpdateBanner } from "../shared/AppUpdateBanner";
import { EnvironmentBar } from "../shared/EnvironmentBar";
import { ToolsModal } from "../ToolsModal";
import { Button } from "../ui/Button";
import { announceStatus } from "../ui/LiveRegion";
import { PanelSkeleton } from "../ui/PanelSkeleton";
import { ThemeToggle } from "../ui/ThemeToggle";
import { GuidedGoalStep } from "./GuidedGoalStep";
import { GuidedPurposeStep } from "./GuidedPurposeStep";

const GuidedAppsStep = lazy(() =>
  import("./GuidedAppsStep").then((m) => ({ default: m.GuidedAppsStep })),
);
const GuidedSetupAndStartStep = lazy(() =>
  import("./GuidedSetupAndStartStep").then((m) => ({
    default: m.GuidedSetupAndStartStep,
  })),
);
const GuidedWebHandoffStep = lazy(() =>
  import("./GuidedWebHandoffStep").then((m) => ({
    default: m.GuidedWebHandoffStep,
  })),
);

const UI_LANG_ORDER: UiLang[] = ["en", "zh-CN", "ja-JP", "ko-KR"];

/** Environment & download controls hosted inside the Guided `EnvironmentBar` modal. */
const ENV_MODAL_FOCUS_IDS = new Set([
  "gfl-input-locale",
  "gfl-select-ime",
  "gfl-input-keyboard-layout",
  "gfl-input-timezone",
  "gfl-input-keyboard-variant",
  "gfl-select-region",
  "gfl-input-github-mirror",
  "gfl-input-proxy-http",
  "gfl-input-proxy-https",
  "gfl-input-proxy-apply-target",
  "gfl-input-no-proxy",
]);

/** Validation targets that exist only in Expert Workbench (not exposed in simplified Guided steps). */
const EXPERT_ONLY_FOCUS_IDS = new Set([
  "gfl-input-dotfiles-repo",
  "gfl-input-ssh-keys",
]);

export function GuidedShell() {
  const {
    isTauri,
    uiLang,
    setUiLang,
    setUiMode,
    guidedStep,
    setGuidedStep,
    openEnvModal,
    t,
  } = useEnvironment();
  const {
    isBusy,
    section,
    pendingFocusDomId,
    clearPendingFocus,
    activeRecipeBanner,
    dismissRecipeBanner,
  } = useIntentConfig();
  const { building, restoringUsb, buildResult } = useBuildPipeline();

  const mainRef = useRef<HTMLElement | null>(null);
  const [recipeModalOpen, setRecipeModalOpen] = useState(false);
  const [toolsModalOpen, setToolsModalOpen] = useState(false);

  const steps = isTauri
    ? t.guided.shell.desktopSteps
    : t.guided.shell.webSteps;
  const maxStep = steps.length - 1;
  const effectiveStep = Math.max(0, Math.min(maxStep, guidedStep));

  // Sync guided step when jumpToField targets a field on a specific section.
  // 1. Environment/network fields open the in-place `EnvironmentBar` modal without kicking the user
  //    back to an earlier step.
  // 2. Expert-only fields (SSH keys, dotfiles repo) seamlessly switch to Expert Workbench with
  //    `pendingFocusDomId` preserved so the user is never stranded.
  useEffect(() => {
    if (!pendingFocusDomId) return;
    if (ENV_MODAL_FOCUS_IDS.has(pendingFocusDomId)) {
      openEnvModal(pendingFocusDomId);
      clearPendingFocus();
      return;
    }
    if (EXPERT_ONLY_FOCUS_IDS.has(pendingFocusDomId)) {
      setUiMode("expert");
      return;
    }

    const targetStep = isTauri
      ? section === "system"
        ? 1
        : section === "apps"
          ? 2
          : 3
      : section === "system"
        ? 0
        : section === "apps"
          ? 1
          : 2;

    if (targetStep !== effectiveStep) {
      setGuidedStep(targetStep);
    }

    let cancelled = false;
    let attempts = 0;
    let timer = 0;
    const tryFocus = () => {
      if (cancelled) return;
      const el = document.getElementById(pendingFocusDomId);
      if (el) {
        el.scrollIntoView({ behavior: "smooth", block: "center" });
        if ("focus" in el && typeof el.focus === "function") {
          (el as HTMLElement).focus();
        }
        clearPendingFocus();
        return;
      }
      attempts += 1;
      if (attempts < 15) {
        timer = window.setTimeout(tryFocus, 40);
      } else {
        clearPendingFocus();
      }
    };
    timer = window.setTimeout(tryFocus, 45);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [
    clearPendingFocus,
    effectiveStep,
    isTauri,
    openEnvModal,
    pendingFocusDomId,
    section,
    setGuidedStep,
    setUiMode,
  ]);

  // Smoothly return scroll position to top when stepping forward/back.
  useEffect(() => {
    if (mainRef.current) {
      mainRef.current.scrollTop = 0;
    }
  }, [effectiveStep]);

  const handleGoStep = (idx: number) => {
    if (isBusy) return;
    setGuidedStep(idx);
    const label = steps[idx];
    if (label) {
      announceStatus(
        `${t.guided.shell.stepProgressLabel} ${idx + 1}: ${label}`,
        "polite",
      );
    }
  };

  const renderStepContent = () => {
    if (isTauri) {
      switch (effectiveStep) {
        case 0:
          return <GuidedGoalStep />;
        case 1:
          return <GuidedPurposeStep />;
        case 2:
          return (
            <Suspense fallback={<PanelSkeleton />}>
              <GuidedAppsStep />
            </Suspense>
          );
        case 3:
        default:
          return (
            <Suspense fallback={<PanelSkeleton />}>
              <GuidedSetupAndStartStep />
            </Suspense>
          );
      }
    }

    // Web 3-step zero-secret guided recipe studio
    switch (effectiveStep) {
      case 0:
        return <GuidedPurposeStep />;
      case 1:
        return (
          <Suspense fallback={<PanelSkeleton />}>
            <GuidedAppsStep />
          </Suspense>
        );
      case 2:
      default:
        return (
          <Suspense fallback={<PanelSkeleton />}>
            <GuidedWebHandoffStep />
          </Suspense>
        );
    }
  };

  const hideFooterNav =
    isTauri && effectiveStep === maxStep && (building || restoringUsb || Boolean(buildResult));

  return (
    <div className="h-dvh w-full overflow-hidden flex flex-col bg-surface-1 gfl-ambient-bg text-fg-primary">
      {/* Clean Minimal Top Bar */}
      <header className="shrink-0 bg-surface-0/95 border-b border-border-subtle select-none">
        <div className="max-w-6xl mx-auto px-3.5 sm:px-6 min-h-14 py-2 flex items-center justify-between gap-2 sm:gap-3">
          {/* Brand */}
          <div className="flex items-center gap-2 min-w-0 shrink-0">
            <div className="w-7 h-7 rounded-lg bg-accent-solid text-accent-on flex items-center justify-center shadow-card shrink-0">
              <Compass className="w-4 h-4 stroke-[2.25]" aria-hidden="true" />
            </div>
            <span className="font-bold text-[14.5px] tracking-tight text-fg-primary">
              GoForLinux
            </span>
            {!isTauri && (
              <span className="hidden sm:inline-block text-[10.5px] font-semibold px-2 py-0.5 rounded-full bg-accent-soft text-accent-fg border border-accent-border">
                {t.v05.webBadge}
              </span>
            )}
          </div>

          {/* Wide Desktop Horizontal Stepper (inline only at xl >= 1280px to prevent 920-1080px header clipping) */}
          <nav
            aria-label={t.v05.navAriaLabel}
            className="hidden xl:flex items-center gap-1"
          >
            {steps.map((label, idx) => {
              const active = idx === effectiveStep;
              const completed = idx < effectiveStep;
              return (
                <div key={label} className="flex items-center">
                  <button
                    type="button"
                    disabled={isBusy}
                    aria-current={active ? "step" : undefined}
                    onClick={() => handleGoStep(idx)}
                    className={`px-2.5 h-8 rounded-full text-xs font-medium inline-flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed ${
                      active
                        ? "bg-accent-solid text-accent-on font-semibold shadow-card"
                        : completed
                          ? "bg-accent-soft text-accent-fg hover:bg-accent-soft-strong"
                          : "text-fg-muted hover:text-fg-primary hover:bg-surface-hover-soft"
                    }`}
                  >
                    <span
                      className={`w-4 h-4 rounded-full text-[10.5px] font-bold inline-flex items-center justify-center shrink-0 ${
                        active
                          ? "bg-accent-on/20 text-accent-on"
                          : completed
                            ? "bg-accent-solid text-accent-on"
                            : "bg-surface-chip text-fg-muted"
                      }`}
                    >
                      {completed ? (
                        <Check className="w-2.5 h-2.5 stroke-[3]" />
                      ) : (
                        idx + 1
                      )}
                    </span>
                    <span className="whitespace-nowrap">{label}</span>
                  </button>
                  {idx < steps.length - 1 && (
                    <span
                      aria-hidden="true"
                      className="w-3 h-[1px] bg-border-subtle mx-0.5"
                    />
                  )}
                </div>
              );
            })}
          </nav>

          {/* Right Controls: Expert Switch, Theme, Language, Subtle Tools/Share */}
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              data-testid="guided-switch-expert"
              disabled={isBusy}
              onClick={() => setUiMode("expert")}
              title={t.guided.modeSwitch.toExpertTitle}
              className="gfl-touch-target h-8 px-2.5 rounded-lg bg-surface-2 hover:bg-surface-hover disabled:opacity-40 disabled:pointer-events-none border border-border-subtle inline-flex items-center gap-1.5 text-xs font-medium text-fg-secondary hover:text-fg-primary transition cursor-pointer shadow-card"
            >
              <SlidersHorizontal
                className="w-3.5 h-3.5 text-accent-fg shrink-0"
                aria-hidden="true"
              />
              <span className="hidden sm:inline">
                {t.guided.modeSwitch.toExpert}
              </span>
            </button>

            <div className="hidden sm:block">
              <ThemeToggle />
            </div>
            <div className="sm:hidden">
              <ThemeToggle compact />
            </div>

            <div className="relative">
              <Languages
                className="w-3.5 h-3.5 text-fg-muted absolute left-2 top-1/2 -translate-y-1/2 pointer-events-none hidden sm:block"
                aria-hidden="true"
              />
              <select
                aria-label="UI Language"
                value={uiLang}
                onChange={(e) => setUiLang(e.target.value as UiLang)}
                className="gfl-touch-target h-8 px-2 sm:pl-6.5 sm:pr-2 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle text-xs font-medium text-fg-primary cursor-pointer"
              >
                {UI_LANG_ORDER.map((code) => (
                  <option key={code} value={code}>
                    {UI_LANG_LABELS[code].short}
                  </option>
                ))}
              </select>
            </div>

            {isTauri && (
              <button
                type="button"
                onClick={() => setToolsModalOpen(true)}
                title={t.v05.toolsBtn}
                aria-label={t.v05.toolsBtn}
                className="gfl-touch-target h-8 w-8 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle inline-flex items-center justify-center text-fg-secondary hover:text-fg-primary transition cursor-pointer"
              >
                <Wrench className="w-3.5 h-3.5" />
              </button>
            )}

            <button
              type="button"
              data-testid="guided-import-recipe-btn"
              disabled={isBusy}
              onClick={() => setRecipeModalOpen(true)}
              title={t.recipes.button}
              aria-label={t.recipes.button}
              className="gfl-touch-target h-8 px-2.5 rounded-lg bg-surface-2 hover:bg-surface-hover disabled:opacity-40 border border-border-subtle inline-flex items-center gap-1.5 text-xs font-medium text-fg-secondary hover:text-fg-primary transition cursor-pointer"
            >
              <Share2 className="w-3.5 h-3.5 text-accent-fg shrink-0" />
              <span className="hidden md:inline">{t.recipes.button}</span>
            </button>
          </div>
        </div>

        {/* Compact Second-Row Stepper Bar (<xl: mobile, tablet, and 920-1080px Tauri windows) */}
        <nav
          aria-label={`${t.v05.navAriaLabel} (compact)`}
          className="xl:hidden max-w-6xl mx-auto px-3.5 sm:px-6 pb-2.5 flex items-center md:justify-center gap-1.5 overflow-x-auto"
        >
          {steps.map((label, idx) => {
            const active = idx === effectiveStep;
            const completed = idx < effectiveStep;
            return (
              <button
                key={label}
                type="button"
                disabled={isBusy}
                aria-current={active ? "step" : undefined}
                onClick={() => handleGoStep(idx)}
                className={`px-2.5 h-7 rounded-full text-[11.5px] font-medium inline-flex items-center gap-1 shrink-0 transition cursor-pointer disabled:opacity-50 ${
                  active
                    ? "bg-accent-solid text-accent-on font-semibold"
                    : completed
                      ? "bg-accent-soft text-accent-fg"
                      : "bg-surface-2 text-fg-muted border border-border-subtle"
                }`}
              >
                <span>{idx + 1}.</span>
                <span>{label}</span>
              </button>
            );
          })}
        </nav>
      </header>

      <AppUpdateBanner />

      {/* Imported Shared Recipe Banner */}
      {activeRecipeBanner && (
        <div
          data-testid="guided-imported-recipe-banner"
          className="shrink-0 bg-accent-soft border-b border-accent-border px-4 py-2"
        >
          <div className="max-w-3xl mx-auto flex items-center justify-between gap-2 text-xs">
            <div className="flex items-center gap-2 min-w-0 text-accent-fg font-medium">
              <Sparkles className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <span className="truncate">
                {t.guided.shell.importedBannerPrefix}{" "}
                <strong>{activeRecipeBanner.title}</strong> (
                {activeRecipeBanner.distroName} · {activeRecipeBanner.itemCount}{" "}
                {t.recipes.bannerAppsSuffix})
              </span>
            </div>
            <button
              type="button"
              onClick={dismissRecipeBanner}
              aria-label={t.recipes.bannerDismiss}
              className="p-1 rounded text-fg-muted hover:text-fg-primary cursor-pointer shrink-0"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      )}

      {/* Busy Lock Banner */}
      {isBusy && (
        <div className="shrink-0 bg-warning-soft border-b border-warning-border px-4 py-1.5">
          <div className="max-w-3xl mx-auto flex items-center gap-2 text-xs text-warning-fg font-medium">
            <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
            <span className="truncate">{t.workbench.status.buildingLocked}</span>
          </div>
        </div>
      )}

      {/* Focused Single-Question Card Stage */}
      <main
        ref={mainRef}
        className="flex-1 overflow-y-auto px-4 sm:px-6 py-5 sm:py-7"
      >
        <div className="@container max-w-3xl mx-auto w-full space-y-5">
          {!hideFooterNav && <EnvironmentBar mode="guided" />}
          {renderStepContent()}
        </div>
      </main>

      {/* Clean Bottom Back / Next Bar */}
      {!hideFooterNav && (
        <footer className="gfl-safe-bottom shrink-0 bg-surface-0/95 border-t border-border-subtle px-4 sm:px-6 py-3 select-none">
          <div className="max-w-3xl mx-auto flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              {effectiveStep > 0 ? (
                <Button
                  variant="secondary"
                  size="md"
                  disabled={isBusy}
                  onClick={() => handleGoStep(effectiveStep - 1)}
                  leftIcon={<ArrowLeft className="w-4 h-4" />}
                >
                  {t.guided.shell.prevBtn}
                </Button>
              ) : (
                <span className="text-xs font-medium text-fg-muted">
                  {t.guided.shell.stepProgressLabel} {effectiveStep + 1} /{" "}
                  {steps.length}
                </span>
              )}
            </div>

            {effectiveStep > 0 && (
              <span className="hidden sm:inline text-xs font-medium text-fg-muted">
                {t.guided.shell.stepProgressLabel} {effectiveStep + 1} /{" "}
                {steps.length} · {steps[effectiveStep]}
              </span>
            )}

            <div>
              {effectiveStep < maxStep && (
                <Button
                  variant="primary"
                  size="md"
                  disabled={isBusy}
                  onClick={() => handleGoStep(effectiveStep + 1)}
                  rightIcon={<ArrowRight className="w-4 h-4" />}
                >
                  {t.guided.shell.nextBtn}
                </Button>
              )}
            </div>
          </div>
        </footer>
      )}

      {recipeModalOpen && (
        <RecipeModal onClose={() => setRecipeModalOpen(false)} />
      )}
      {isTauri && (
        <ToolsModal
          open={toolsModalOpen}
          onClose={() => setToolsModalOpen(false)}
        />
      )}
    </div>
  );
}
