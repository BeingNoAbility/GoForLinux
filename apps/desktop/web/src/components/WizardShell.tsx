import { useState, type ReactNode } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Eye,
  Globe2,
  Languages,
  Share2,
  ShieldCheck,
  Sparkles,
  Terminal,
  X,
} from "lucide-react";
import { useWizard, type WizardStep } from "../state/wizardStore";
import type { RegionProfile } from "../types/gfl";
import { PayloadPreviewModal } from "./PayloadPreviewModal";
import { RecipeModal } from "./RecipeModal";

export function WizardShell({ children }: { children: ReactNode }) {
  const {
    isTauri,
    uiLang,
    setUiLang,
    t,
    step,
    setStep,
    localization,
    switchRegion,
    activeRecipeBanner,
    dismissRecipeBanner,
    validateStep2BeforeNext,
    building,
    restoringUsb,
  } = useWizard();
  const [previewOpen, setPreviewOpen] = useState(false);
  const [recipeModalOpen, setRecipeModalOpen] = useState(false);

  const isBusy = building || restoringUsb;

  const stepLabels: { id: WizardStep; label: string }[] = [
    { id: 0, label: t.steps.system },
    { id: 1, label: t.steps.setup },
    { id: 2, label: t.steps.apps },
    { id: 3, label: t.steps.flash },
  ];

  const handleStepClick = (targetStep: WizardStep) => {
    if (isBusy) return;
    if (targetStep > 1 && !validateStep2BeforeNext()) {
      setStep(1);
      return;
    }
    setStep(targetStep);
  };

  const handleNext = () => {
    if (isBusy) return;
    if (step === 1 && !validateStep2BeforeNext()) {
      return;
    }
    if (step < 3) {
      setStep((step + 1) as WizardStep);
    }
  };

  const handleBack = () => {
    if (step > 0 && !isBusy) {
      setStep((step - 1) as WizardStep);
    }
  };

  return (
    <div className="min-h-screen flex flex-col bg-slate-950 text-slate-100 selection:bg-emerald-500/30">
      {/* Top Bar */}
      <header className="border-b border-slate-800/80 bg-slate-950/90 backdrop-blur sticky top-0 z-30">
        <div className="max-w-6xl mx-auto px-5 py-3.5 flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="w-9 h-9 rounded-xl bg-gradient-to-br from-emerald-400 to-cyan-500 flex items-center justify-center text-slate-950 font-black shadow-lg shadow-emerald-500/20">
              <Terminal className="w-5 h-5 stroke-[2.5]" />
            </div>
            <div>
              <div className="flex items-center gap-2">
                <span className="font-bold tracking-tight text-base text-white">
                  GoForLinux
                </span>
                <span className="inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded-full bg-emerald-500/10 text-emerald-300 border border-emerald-500/25">
                  <ShieldCheck className="w-3 h-3" />
                  UEFI Secure Boot
                </span>
                {!isTauri && (
                  <span className="text-[11px] font-medium px-2 py-0.5 rounded-full bg-cyan-500/10 text-cyan-300 border border-cyan-500/25">
                    {t.demoBadge}
                  </span>
                )}
              </div>
              <p className="text-xs text-slate-400">{t.brandSub}</p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2.5">
            {/* Recipes & Share */}
            <button
              type="button"
              onClick={() => setRecipeModalOpen(true)}
              disabled={isBusy}
              className="inline-flex items-center gap-1.5 bg-emerald-500/10 hover:bg-emerald-500/20 disabled:opacity-40 disabled:pointer-events-none border border-emerald-500/35 rounded-lg px-3 py-1.5 text-xs font-semibold text-emerald-200 transition cursor-pointer"
            >
              <Share2 className="w-3.5 h-3.5 text-emerald-400" />
              {t.recipes.button}
            </button>

            {/* Region Switcher */}
            <div className="flex items-center gap-1.5 bg-slate-900 border border-slate-800 rounded-lg px-2.5 py-1.5">
              <Globe2 className="w-3.5 h-3.5 text-emerald-400" />
              <span className="text-xs text-slate-400 hidden sm:inline">
                {t.regionLabel}:
              </span>
              <select
                aria-label={t.regionLabel}
                value={localization.region_profile}
                onChange={(e) => switchRegion(e.target.value as RegionProfile)}
                disabled={isBusy}
                className="bg-transparent text-xs font-medium text-slate-100 disabled:opacity-40 focus:outline-none cursor-pointer"
              >
                <option value="global" className="bg-slate-900">
                  {t.regions.global}
                </option>
                <option value="cn" className="bg-slate-900">
                  {t.regions.cn}
                </option>
                <option value="jp" className="bg-slate-900">
                  {t.regions.jp}
                </option>
                <option value="kr" className="bg-slate-900">
                  {t.regions.kr}
                </option>
              </select>
            </div>

            {/* UI Language Toggle */}
            <button
              type="button"
              onClick={() => setUiLang(uiLang === "en" ? "zh-CN" : "en")}
              className="inline-flex items-center gap-1.5 bg-slate-900 hover:bg-slate-800 border border-slate-800 rounded-lg px-3 py-1.5 text-xs font-medium text-slate-200 transition cursor-pointer"
            >
              <Languages className="w-3.5 h-3.5 text-cyan-400" />
              {uiLang === "en" ? "简体中文" : "English"}
            </button>
          </div>
        </div>

        {/* Stepper */}
        <div className="max-w-6xl mx-auto px-5 pb-3 space-y-2.5">
          <nav className="grid grid-cols-4 gap-2" aria-label="Wizard progress">
            {stepLabels.map((s) => {
              const active = step === s.id;
              const completed = step > s.id;
              return (
                <button
                  key={s.id}
                  type="button"
                  aria-current={active ? "step" : undefined}
                  onClick={() => handleStepClick(s.id)}
                  disabled={isBusy}
                  className={`flex items-center justify-center sm:justify-start gap-2 px-3 py-2 rounded-lg text-xs font-medium border transition cursor-pointer disabled:opacity-50 disabled:pointer-events-none ${
                    active
                      ? "bg-emerald-500/15 border-emerald-500/50 text-emerald-200 shadow-sm"
                      : completed
                        ? "bg-slate-900/90 border-slate-800 text-slate-200 hover:border-slate-700"
                        : "bg-slate-900/40 border-slate-900 text-slate-500 hover:text-slate-300"
                  }`}
                >
                  <span
                    className={`w-5 h-5 rounded-full flex items-center justify-center text-[11px] font-bold shrink-0 ${
                      active
                        ? "bg-emerald-400 text-slate-950"
                        : completed
                          ? "bg-emerald-500/25 text-emerald-300"
                          : "bg-slate-800 text-slate-400"
                    }`}
                  >
                    {completed ? <Check className="w-3 h-3" /> : s.id + 1}
                  </span>
                  <span className="truncate">{s.label}</span>
                </button>
              );
            })}
          </nav>

          {/* Active Recipe Banner */}
          {activeRecipeBanner && (
            <div className="rounded-xl bg-gradient-to-r from-emerald-500/15 via-cyan-500/10 to-slate-900 border border-emerald-500/35 px-3.5 py-2 flex items-center justify-between gap-3 text-xs">
              <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-slate-200">
                <Sparkles className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                <span>
                  <span className="text-emerald-300 font-semibold">
                    {t.recipes.bannerPrefix}
                  </span>{" "}
                  <strong className="text-white">
                    {activeRecipeBanner.title}
                  </strong>{" "}
                  <span className="text-slate-400">
                    ({activeRecipeBanner.distroName} ·{" "}
                    {activeRecipeBanner.itemCount} {t.recipes.bannerAppsSuffix})
                  </span>
                </span>
                <span className="text-[11px] text-cyan-300/90">
                  — {t.recipes.bannerMeta}
                </span>
              </div>
              <button
                type="button"
                onClick={dismissRecipeBanner}
                aria-label={t.recipes.bannerDismiss}
                className="p-1 rounded-md text-slate-400 hover:text-white hover:bg-slate-800/70 transition cursor-pointer shrink-0"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          )}
        </div>
      </header>

      {/* Main Content */}
      <main className="flex-1 max-w-6xl w-full mx-auto px-5 py-6">
        {children}
      </main>

      {/* Sticky Footer */}
      <footer className="border-t border-slate-800/80 bg-slate-950/95 backdrop-blur sticky bottom-0 z-20">
        <div className="max-w-6xl mx-auto px-5 py-3.5 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={handleBack}
              disabled={step === 0 || isBusy}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-medium bg-slate-900 hover:bg-slate-800 disabled:opacity-40 disabled:pointer-events-none border border-slate-800 text-slate-200 transition cursor-pointer"
            >
              <ArrowLeft className="w-3.5 h-3.5" />
              {t.nav.back}
            </button>

            <button
              type="button"
              onClick={() => setPreviewOpen(true)}
              disabled={isBusy}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-medium bg-slate-900/80 hover:bg-slate-800 disabled:opacity-40 disabled:pointer-events-none border border-slate-800 text-cyan-300 transition cursor-pointer"
            >
              <Eye className="w-3.5 h-3.5" />
              {t.nav.previewConfig}
            </button>
          </div>

          {step < 3 && (
            <button
              type="button"
              onClick={handleNext}
              disabled={isBusy}
              className="inline-flex items-center gap-1.5 px-5 py-2 rounded-lg text-xs font-semibold bg-emerald-500 hover:bg-emerald-400 disabled:opacity-40 disabled:pointer-events-none text-slate-950 shadow-lg shadow-emerald-500/20 transition cursor-pointer"
            >
              {t.nav.next}
              <ArrowRight className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </footer>

      {previewOpen && (
        <PayloadPreviewModal onClose={() => setPreviewOpen(false)} />
      )}
      {recipeModalOpen && (
        <RecipeModal onClose={() => setRecipeModalOpen(false)} />
      )}
    </div>
  );
}
