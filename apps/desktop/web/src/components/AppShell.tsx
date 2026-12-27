import { useState, type ReactNode } from "react";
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
  const hostPreflight = useAppStore((s) => s.hostPreflight);
  const availableUpdate = useAppStore((s) => s.availableUpdate);
  const updateDismissed = useAppStore((s) => s.updateDismissed);
  const dismissUpdate = useAppStore((s) => s.dismissUpdate);
  const software = useAppStore((s) => s.software);
  const building = useAppStore((s) => s.building);

  const [toolsOpen, setToolsOpen] = useState(false);
  const [recipeOpen, setRecipeOpen] = useState(false);
  const [previewOpen, setPreviewOpen] = useState(false);
  const [updateErr, setUpdateErr] = useState<string | null>(null);

  const steps = !isTauri
    ? WEB_STEPS
    : outputMode === "raw_iso_pass_through"
      ? RAW_ISO_STEPS
      : DESKTOP_STEPS;
  const showLivePreview =
    outputMode !== "raw_iso_pass_through" && step !== "flash";
  const currentIdx = Math.max(0, steps.indexOf(step));
  const selectedAppCount =
    software.curated_ids.length + software.flatpak_ids.length;
  const hasWarn =
    (hostPreflight?.advisories.filter((a) => a.severity !== "info").length ??
      0) > 0;

  const stepNum = (id: StepId) => {
    const i = steps.indexOf(id);
    return i >= 0 ? i + 1 : 1;
  };
  const stepMeta: Record<StepId, { label: string; icon: ReactNode }> = {
    system: {
      label: `${stepNum("system")}. ${t.steps.system}`,
      icon: <MonitorCog className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
    apps: {
      label: `${stepNum("apps")}. ${t.steps.apps}`,
      icon: <Boxes className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
    account: {
      label: `${stepNum("account")}. ${t.steps.account}`,
      icon: <UserCheck className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
    flash: {
      label: isTauri
        ? `${stepNum("flash")}. ${t.steps.flash}`
        : `${stepNum("flash")}. ${t.steps.webFlash}`,
      icon: <Disc className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
  };

  return (
    <div className="h-dvh w-full overflow-hidden flex flex-col md:flex-row bg-surface-1 text-fg-primary">
      {/* Desktop Sidebar */}
      <aside className="hidden md:flex md:w-[220px] xl:w-[244px] shrink-0 h-full bg-surface-0 border-r border-border-subtle flex-col justify-between select-none">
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
                {isTauri ? t.tagline : t.webBadge}
              </div>
            </div>
          </div>

          {isTauri && hostPreflight ? (
            <button
              type="button"
              onClick={() => setStep("flash")}
              className={`w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg border text-xs font-medium cursor-pointer transition ${
                hasWarn
                  ? "bg-warning-soft border-warning-border text-warning-fg"
                  : "bg-surface-2 border-border-subtle text-fg-secondary hover:bg-surface-hover"
              }`}
            >
              {hasWarn ? (
                <AlertTriangle className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              ) : (
                <ShieldCheck className="w-3.5 h-3.5 text-success-fg shrink-0" aria-hidden="true" />
              )}
              <span className="truncate">
                {hasWarn ? t.nav.hardwareWarn : t.nav.hardwareOk}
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
            return (
              <button
                key={id}
                type="button"
                aria-current={active ? "page" : undefined}
                onClick={() => setStep(id)}
                className={`gfl-touch-target w-full text-left px-3 py-2.5 rounded-lg flex items-center justify-between gap-2 transition cursor-pointer ${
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
        {/* Mobile Header */}
        <header className="md:hidden flex items-center justify-between gap-2 px-3 py-2 bg-surface-0 border-b border-border-subtle shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <div className="w-7 h-7 rounded-lg bg-accent-solid text-accent-on flex items-center justify-center shrink-0">
              <Compass className="w-4 h-4" aria-hidden="true" />
            </div>
            <span className="font-semibold text-sm truncate">{t.brand}</span>
          </div>
          <div className="flex items-center gap-1.5">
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
          <main className="flex-1 min-w-0 overflow-y-auto px-4 sm:px-6 py-5 gfl-ambient-bg">
            <div className="max-w-3xl mx-auto">{children}</div>
          </main>
        </div>

        {/* Step Navigation Footer */}
        <footer className="px-4 sm:px-6 py-3 bg-surface-0 border-t border-border-subtle flex items-center justify-between gap-3 shrink-0 gfl-safe-bottom">
          <Button
            variant="secondary"
            disabled={currentIdx === 0}
            leftIcon={<ArrowLeft className="w-4 h-4" aria-hidden="true" />}
            onClick={() => {
              if (currentIdx > 0) setStep(steps[currentIdx - 1]);
            }}
          >
            {t.nav.back}
          </Button>
          <div className="text-xs text-fg-muted font-medium">
            {currentIdx + 1} / {steps.length} · {stepMeta[step].label}
          </div>
          <Button
            variant="primary"
            disabled={currentIdx >= steps.length - 1}
            rightIcon={<ArrowRight className="w-4 h-4" aria-hidden="true" />}
            onClick={() => {
              if (currentIdx < steps.length - 1) setStep(steps[currentIdx + 1]);
            }}
          >
            {t.nav.next}
          </Button>
        </footer>
      </div>

      <ToolsModal open={toolsOpen} onClose={() => setToolsOpen(false)} />
      <RecipeModal open={recipeOpen} onClose={() => setRecipeOpen(false)} />
      <PreviewModal open={previewOpen} onClose={() => setPreviewOpen(false)} />
    </div>
  );
}
