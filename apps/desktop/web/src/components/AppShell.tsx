import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  Boxes,
  Compass,
  Disc,
  Eye,
  MonitorCog,
  Share2,
  ShieldCheck,
  Sparkles,
  UserCheck,
  Wrench,
  X,
} from "lucide-react";
import { UI_LANG_LABELS } from "../i18n";
import { gflApi } from "../lib/ipc";
import { hasPreflightWarning } from "../lib/preflight";
import { useAppStore, type StepId } from "../store/appStore";
import { LivePreviewDock } from "./LivePreviewDock";
import { PreviewModal, RecipeModal, ToolsModal } from "./Modals";
import { Button } from "./ui/Button";
import { ThemeToggle } from "./ui/ThemeToggle";

const DESKTOP_STEPS: StepId[] = ["system", "apps", "account", "flash"];
const RAW_ISO_STEPS: StepId[] = ["system", "flash"];
const WEB_STEPS: StepId[] = ["system", "apps", "flash"];

export function AppShell({ children }: { children: ReactNode }) {
  const isTauri = useAppStore((s) => s.isTauri);
  const uiLang = useAppStore((s) => s.uiLang);
  const setUiLang = useAppStore((s) => s.setUiLang);
  const t = useAppStore((s) => s.t);
  const step = useAppStore((s) => s.step);
  const setStep = useAppStore((s) => s.setStep);
  const outputMode = useAppStore((s) => s.output.mode);
  const targetPcScope = useAppStore((s) => s.targetPcScope);
  const hostPreflight = useAppStore((s) => s.hostPreflight);
  const availableUpdate = useAppStore((s) => s.availableUpdate);
  const updateDismissed = useAppStore((s) => s.updateDismissed);
  const dismissUpdate = useAppStore((s) => s.dismissUpdate);
  const software = useAppStore((s) => s.software);
  const building = useAppStore((s) => s.building);
  // Reactive primitive boolean selector so Step 3 indicator updates live as account fields change.
  const hasAccountErrors = useAppStore(
    (s) =>
      s.isTauri &&
      s.output.mode !== "raw_iso_pass_through" &&
      Object.keys(s.getAccountErrors()).length > 0,
  );

  const [toolsOpen, setToolsOpen] = useState(false);
  const [recipeOpen, setRecipeOpen] = useState(false);
  const [previewOpen, setPreviewOpen] = useState(false);
  const [updateErr, setUpdateErr] = useState<string | null>(null);
  const mainRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    mainRef.current?.scrollTo({ top: 0 });
  }, [step]);

  const isRawIso = outputMode === "raw_iso_pass_through";
  const isLinuxToGo = outputMode === "linux_to_go";
  const steps = !isTauri
    ? WEB_STEPS
    : isRawIso
      ? RAW_ISO_STEPS
      : DESKTOP_STEPS;
  const showLivePreview = !isRawIso && step !== "flash";
  const currentIdx = Math.max(0, steps.indexOf(step));
  const selectedAppCount =
    software.curated_ids.length + software.flatpak_ids.length;

  const hasWarn = hasPreflightWarning(hostPreflight, outputMode, targetPcScope);

  const stepNum = (id: StepId) => {
    const i = steps.indexOf(id);
    return i >= 0 ? i + 1 : 1;
  };
  const stepMeta: Record<
    StepId,
    { label: string; short: string; mobileShort?: string; icon: ReactNode }
  > = {
    system: {
      label: `${stepNum("system")}. ${t.steps.system}`,
      short: t.steps.system,
      icon: <MonitorCog className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
    apps: {
      label: `${stepNum("apps")}. ${t.steps.apps}`,
      short: t.steps.apps,
      icon: <Boxes className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
    account: {
      label: `${stepNum("account")}. ${t.steps.account}`,
      short: t.steps.account,
      icon: <UserCheck className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
    flash: {
      label: isTauri
        ? `${stepNum("flash")}. ${t.steps.flash}`
        : `${stepNum("flash")}. ${t.steps.webFlash}`,
      short: isTauri ? t.steps.flash : t.steps.webFlash,
      mobileShort: isTauri ? t.steps.flash : t.steps.webFlashMobile,
      icon: <Disc className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
  };

  const canSwitchStep = !building;
  const safeSetStep = (id: StepId) => {
    if (canSwitchStep) setStep(id);
  };

  return (
    <div className="h-dvh w-full overflow-hidden flex flex-col md:flex-row bg-surface-1 text-fg-primary">
      {/* Desktop Sidebar */}
      <aside className="hidden md:flex md:w-[228px] xl:w-[244px] shrink-0 h-full bg-surface-0 border-r border-border-subtle flex-col justify-between select-none">
        <div className="p-3.5 border-b border-border-subtle space-y-2.5">
          <div className="flex items-center gap-2">
            <div className="w-8 h-8 rounded-lg bg-accent-solid text-accent-on flex items-center justify-center shadow-card shrink-0">
              <Compass className="w-4 h-4 stroke-[2.25]" aria-hidden="true" />
            </div>
            <div className="min-w-0">
              <div className="font-semibold text-sm leading-tight truncate">
                {t.brand}
              </div>
              <div className="text-[11px] text-fg-muted truncate">
                {t.tagline}
              </div>
            </div>
          </div>

          {isTauri && hostPreflight ? (
            <button
              type="button"
              disabled={!canSwitchStep}
              title={!canSwitchStep ? t.nav.buildingLocked : undefined}
              onClick={() => safeSetStep("flash")}
              className={`w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg border text-xs font-medium cursor-pointer transition disabled:opacity-50 disabled:cursor-not-allowed ${
                hasWarn
                  ? "bg-warning-soft border-warning-border text-warning-fg"
                  : isLinuxToGo
                    ? "bg-success-soft border-success-border text-success-fg"
                    : "bg-surface-2 border-border-subtle text-fg-secondary hover:bg-surface-hover"
              }`}
            >
              {hasWarn ? (
                <AlertTriangle className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              ) : (
                <ShieldCheck className="w-3.5 h-3.5 text-success-fg shrink-0" aria-hidden="true" />
              )}
              <span className="truncate">
                {hasWarn
                  ? t.nav.hardwareWarn
                  : isLinuxToGo
                    ? t.nav.hardwareL2gSafe
                    : t.nav.hardwareOk}
              </span>
            </button>
          ) : !isTauri ? (
            <div className="px-2.5 py-1.5 rounded-lg bg-accent-soft border border-accent-border flex items-center gap-1.5 text-xs font-medium text-accent-fg">
              <Sparkles className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <span className="truncate">{t.webBadge}</span>
            </div>
          ) : null}
        </div>

        <nav aria-label={t.nav.navAria} className="flex-1 overflow-y-auto p-2.5 space-y-1">
          {steps.map((id) => {
            const active = step === id;
            const showIncomplete = id === "account" && hasAccountErrors;
            return (
              <button
                key={id}
                type="button"
                disabled={!canSwitchStep}
                title={
                  !canSwitchStep
                    ? t.nav.buildingLocked
                    : showIncomplete
                      ? t.nav.stepIncomplete
                      : undefined
                }
                aria-current={active ? "page" : undefined}
                onClick={() => safeSetStep(id)}
                className={`gfl-touch-target w-full text-left px-3 py-2.5 rounded-lg flex items-center justify-between gap-2 transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed ${
                  active
                    ? "bg-surface-2 text-fg-primary shadow-card border border-border-subtle font-semibold"
                    : "text-fg-secondary hover:text-fg-primary hover:bg-surface-hover-soft border border-transparent"
                }`}
              >
                <span className="inline-flex items-center gap-2 min-w-0">
                  <span className={active ? "text-accent-fg" : "text-fg-muted"}>
                    {stepMeta[id].icon}
                  </span>
                  <span className="text-[13px] truncate">{stepMeta[id].label}</span>
                </span>
                {id === "apps" && (
                  <span className="text-[11px] font-mono px-1.5 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
                    {selectedAppCount}
                  </span>
                )}
                {showIncomplete && (
                  <span
                    className="w-2 h-2 rounded-full bg-warning-fg shrink-0"
                    aria-label={t.nav.stepIncomplete}
                  />
                )}
              </button>
            );
          })}
        </nav>

        <div className="p-2.5 border-t border-border-subtle space-y-2">
          {isTauri && (
            <Button
              variant="secondary"
              size="sm"
              disabled={building}
              className="w-full justify-start"
              leftIcon={<Wrench className="w-3.5 h-3.5" aria-hidden="true" />}
              onClick={() => setToolsOpen(true)}
            >
              {t.nav.tools}
            </Button>
          )}
          {!isRawIso && (
            <div className="grid grid-cols-2 gap-1.5">
              <Button
                variant="secondary"
                size="sm"
                disabled={building}
                leftIcon={<Share2 className="w-3.5 h-3.5" aria-hidden="true" />}
                onClick={() => setRecipeOpen(true)}
              >
                {t.nav.recipes}
              </Button>
              <Button
                variant="secondary"
                size="sm"
                leftIcon={<Eye className="w-3.5 h-3.5" aria-hidden="true" />}
                onClick={() => setPreviewOpen(true)}
              >
                {t.nav.preview}
              </Button>
            </div>
          )}
          <div className="flex items-center justify-between gap-2 pt-0.5">
            <ThemeToggle />
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setUiLang(uiLang === "en" ? "zh-CN" : "en")}
              aria-label={`${UI_LANG_LABELS[uiLang].short} — ${uiLang === "en" ? "Switch to Simplified Chinese" : "切换为 English"}`}
            >
              {UI_LANG_LABELS[uiLang].short}
            </Button>
          </div>
        </div>
      </aside>

      {/* Main Column */}
      <div className="flex-1 min-w-0 flex flex-col h-full overflow-hidden">
        {/* Mobile / Narrow Header (< 768px) */}
        <header className="md:hidden bg-surface-0 border-b border-border-subtle shrink-0">
          <div className="flex items-center justify-between gap-2 px-3 py-2">
            <div className="flex items-center gap-2 min-w-0">
              <div className="w-7 h-7 rounded-lg bg-accent-solid text-accent-on flex items-center justify-center shrink-0">
                <Compass className="w-4 h-4" aria-hidden="true" />
              </div>
              <span className="font-semibold text-sm truncate">{t.brand}</span>
            </div>
            <div className="flex items-center gap-1.5">
              {isTauri && (
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={building}
                  onClick={() => setToolsOpen(true)}
                  aria-label={t.nav.tools}
                >
                  <Wrench className="w-3.5 h-3.5" aria-hidden="true" />
                </Button>
              )}
              {!isRawIso && (
                <>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={building}
                    onClick={() => setRecipeOpen(true)}
                    aria-label={t.nav.recipes}
                  >
                    <Share2 className="w-3.5 h-3.5" aria-hidden="true" />
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => setPreviewOpen(true)}
                    aria-label={t.nav.preview}
                  >
                    <Eye className="w-3.5 h-3.5" aria-hidden="true" />
                  </Button>
                </>
              )}
              <ThemeToggle compact />
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setUiLang(uiLang === "en" ? "zh-CN" : "en")}
                aria-label={`${UI_LANG_LABELS[uiLang].short} — ${uiLang === "en" ? "Switch to Simplified Chinese" : "切换为 English"}`}
              >
                {UI_LANG_LABELS[uiLang].short}
              </Button>
            </div>
          </div>

          {/* Compact Step Strip for Narrow Viewports */}
          <nav
            aria-label={t.nav.navAria}
            className="flex items-center gap-1 px-3 pb-2 overflow-x-auto"
          >
            {steps.map((id, idx) => {
              const active = step === id;
              return (
                <button
                  key={id}
                  type="button"
                  disabled={!canSwitchStep}
                  aria-current={active ? "page" : undefined}
                  onClick={() => safeSetStep(id)}
                  className={`gfl-touch-target shrink-0 px-2.5 py-1 rounded-full text-[11px] font-medium border transition cursor-pointer disabled:opacity-50 ${
                    active
                      ? "bg-accent-solid text-accent-on border-accent-solid"
                      : "bg-surface-1 text-fg-secondary border-border-subtle"
                  }`}
                >
                  {idx + 1}. {stepMeta[id].mobileShort ?? stepMeta[id].short}
                </button>
              );
            })}
          </nav>
        </header>

        {/* Optional Update Banner */}
        {isTauri && availableUpdate && !updateDismissed && (
          <div className="px-4 py-2 bg-accent-soft border-b border-accent-border flex flex-wrap items-center justify-between gap-2 text-xs text-accent-fg shrink-0">
            <span>
              {t.update.available}: <strong>v{availableUpdate.latest_version}</strong>
              {updateErr ? <span className="ml-2 text-danger-fg">{updateErr}</span> : null}
            </span>
            <div className="flex items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => {
                  setUpdateErr(null);
                  void gflApi.openReleasePage(availableUpdate.release_url).catch((e) => {
                    setUpdateErr(e instanceof Error ? e.message : String(e));
                  });
                }}
              >
                {t.update.download}
              </Button>
              <button
                type="button"
                aria-label={t.update.dismiss}
                onClick={dismissUpdate}
                className="p-1 rounded hover:bg-surface-hover cursor-pointer"
              >
                <X className="w-3.5 h-3.5" aria-hidden="true" />
              </button>
            </div>
          </div>
        )}

        {/* Native Split Workspace: Scrollable Main + Flush Full-Height Right Preview Pane (lg+) / Flush Full-Width Top Dock (< lg) */}
        <div className="flex-1 min-h-0 flex flex-col lg:flex-row overflow-hidden">
          {showLivePreview && (
            <LivePreviewDock onOpenConfigPreview={() => setPreviewOpen(true)} />
          )}
          <main
            ref={mainRef}
            className="@container flex-1 min-w-0 overflow-y-auto px-4 sm:px-6 py-5 gfl-ambient-bg"
          >
            <div className="max-w-3xl mx-auto">{children}</div>
          </main>
        </div>

        {/* Step Navigation Footer */}
        <footer className="px-4 sm:px-6 py-3 bg-surface-0 border-t border-border-subtle grid grid-cols-[1fr_auto_1fr] items-center gap-3 shrink-0 gfl-safe-bottom">
          <div className="justify-self-start">
            {currentIdx > 0 && (
              <Button
                variant="secondary"
                disabled={building}
                leftIcon={<ArrowLeft className="w-4 h-4" aria-hidden="true" />}
                onClick={() => {
                  if (currentIdx > 0 && canSwitchStep) setStep(steps[currentIdx - 1]);
                }}
              >
                {t.nav.back}
              </Button>
            )}
          </div>
          <div className="text-xs text-fg-muted font-medium text-center">
            {currentIdx + 1} / {steps.length} ·{" "}
            <span className="md:hidden">
              {stepMeta[step].mobileShort ?? stepMeta[step].short}
            </span>
            <span className="hidden md:inline">{stepMeta[step].short}</span>
          </div>
          <div className="justify-self-end">
            {currentIdx < steps.length - 1 && (
              <Button
                variant="primary"
                disabled={building}
                rightIcon={<ArrowRight className="w-4 h-4" aria-hidden="true" />}
                onClick={() => {
                  if (currentIdx < steps.length - 1 && canSwitchStep) {
                    setStep(steps[currentIdx + 1]);
                  }
                }}
              >
                {t.nav.next}
              </Button>
            )}
          </div>
        </footer>
      </div>

      <ToolsModal open={toolsOpen} onClose={() => setToolsOpen(false)} />
      <RecipeModal open={recipeOpen && !isRawIso} onClose={() => setRecipeOpen(false)} />
      <PreviewModal open={previewOpen && !isRawIso} onClose={() => setPreviewOpen(false)} />
    </div>
  );
}
