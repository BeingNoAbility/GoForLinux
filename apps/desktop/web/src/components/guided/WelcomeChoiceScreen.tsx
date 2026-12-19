import { useState } from "react";
import {
  AlertTriangle,
  ArrowRight,
  Check,
  Compass,
  FileUp,
  Languages,
  SlidersHorizontal,
  Sparkles,
} from "lucide-react";
import { UI_LANG_LABELS, type UiLang } from "../../i18n";
import { useEnvironment } from "../../state/wizardStore";
import { RecipeModal } from "../RecipeModal";
import { AppUpdateBanner } from "../shared/AppUpdateBanner";
import { ThemeToggle } from "../ui/ThemeToggle";

const UI_LANG_ORDER: UiLang[] = ["en", "zh-CN", "ja-JP", "ko-KR"];

export function WelcomeChoiceScreen() {
  const { isTauri, uiLang, setUiLang, setUiMode, setGuidedStep, t, hostPreflight } =
    useEnvironment();
  const [importModalOpen, setImportModalOpen] = useState(false);

  const blockerAdvisories =
    isTauri
      ? (hostPreflight?.advisories.filter((a) => a.severity === "blocker") ?? [])
      : [];

  return (
    <div className="h-dvh w-full overflow-y-auto bg-surface-1 gfl-ambient-bg text-fg-primary flex flex-col">
      <AppUpdateBanner maxWidthClass="max-w-4xl" />
      {/* Minimal Top Bar */}
      <header className="w-full max-w-4xl mx-auto px-4 sm:px-6 pt-4 sm:pt-6 pb-2 flex items-center justify-between gap-3 shrink-0">
        <div className="flex items-center gap-2.5 min-w-0">
          <div className="w-8 h-8 rounded-xl bg-accent-solid text-accent-on flex items-center justify-center shadow-card shrink-0">
            <Compass className="w-4.5 h-4.5 stroke-[2.25]" aria-hidden="true" />
          </div>
          <div className="flex items-center gap-2 min-w-0">
            <span className="font-bold text-[15px] tracking-tight text-fg-primary truncate">
              GoForLinux
            </span>
            {!isTauri && (
              <span className="text-[11px] font-medium px-2 py-0.5 rounded-full bg-accent-soft text-accent-fg border border-accent-border shrink-0">
                {t.v05.webBadge}
              </span>
            )}
          </div>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <ThemeToggle />
          <div className="relative">
            <Languages
              className="w-3.5 h-3.5 text-fg-muted absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none"
              aria-hidden="true"
            />
            <select
              aria-label="UI Language"
              value={uiLang}
              onChange={(e) => setUiLang(e.target.value as UiLang)}
              className="gfl-touch-target h-8 pl-7 pr-2.5 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle text-xs font-medium text-fg-primary cursor-pointer shadow-card"
            >
              {UI_LANG_ORDER.map((code) => (
                <option key={code} value={code}>
                  {UI_LANG_LABELS[code].full}
                </option>
              ))}
            </select>
          </div>
        </div>
      </header>

      {/* Main Centered Choice Stage */}
      <main className="flex-1 flex flex-col items-center justify-center w-full max-w-4xl mx-auto px-4 sm:px-6 py-6 sm:py-10">
        <div className="w-full max-w-3xl space-y-7 sm:space-y-8">
          <div className="text-center space-y-2.5 max-w-xl mx-auto">
            <span className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-accent-soft text-accent-fg border border-accent-border text-xs font-semibold">
              <Sparkles className="w-3.5 h-3.5" aria-hidden="true" />
              <span>{t.guided.welcome.badge}</span>
            </span>
            <h1 className="text-2xl sm:text-3xl font-bold tracking-tight text-fg-primary leading-tight">
              {t.guided.welcome.title}
            </h1>
            <p className="text-sm sm:text-[15px] text-fg-secondary leading-relaxed">
              {t.guided.welcome.subtitle}
            </p>
          </div>

          {/* Two Generous Mode Cards */}
          <div className="grid grid-cols-1 md:grid-cols-2 gap-4 sm:gap-5">
            {/* Guided Setup (Recommended) */}
            <button
              type="button"
              data-testid="welcome-choose-guided"
              onClick={() => {
                setGuidedStep(0);
                setUiMode("guided");
              }}
              className="group text-left rounded-2xl bg-surface-2 hover:bg-surface-hover-soft border-2 border-accent-border hover:border-accent-solid p-5 sm:p-6 shadow-card transition flex flex-col justify-between gap-5 cursor-pointer select-none"
            >
              <div className="space-y-4">
                <div className="flex items-start justify-between gap-3">
                  <div className="w-11 h-11 rounded-xl bg-accent-soft border border-accent-border text-accent-fg flex items-center justify-center shrink-0">
                    <Sparkles className="w-5 h-5" aria-hidden="true" />
                  </div>
                  <span className="px-2.5 py-0.5 rounded-full bg-accent-solid text-accent-on text-[11px] font-semibold">
                    {t.guided.welcome.guidedTag}
                  </span>
                </div>

                <div className="space-y-1.5">
                  <h2 className="text-lg font-bold text-fg-primary tracking-tight">
                    {t.guided.welcome.guidedTitle}
                  </h2>
                  <p className="text-xs sm:text-[13px] text-fg-secondary leading-relaxed">
                    {t.guided.welcome.guidedDesc}
                  </p>
                </div>

                <ul className="space-y-2 text-xs text-fg-secondary">
                  {t.guided.welcome.guidedBullets.map((item) => (
                    <li key={item} className="flex items-start gap-2">
                      <Check
                        className="w-3.5 h-3.5 text-accent-fg shrink-0 mt-0.5 stroke-[2.5]"
                        aria-hidden="true"
                      />
                      <span className="leading-snug">{item}</span>
                    </li>
                  ))}
                </ul>
              </div>

              <div className="pt-3 border-t border-border-subtle flex items-center justify-between text-sm font-semibold text-accent-fg">
                <span>{t.guided.welcome.guidedCta}</span>
                <ArrowRight
                  className="w-4 h-4 transition-transform group-hover:translate-x-0.5"
                  aria-hidden="true"
                />
              </div>
            </button>

            {/* Expert Workbench */}
            <button
              type="button"
              data-testid="welcome-choose-expert"
              onClick={() => setUiMode("expert")}
              className="group text-left rounded-2xl bg-surface-2 hover:bg-surface-hover-soft border border-border-subtle hover:border-border-control p-5 sm:p-6 shadow-card transition flex flex-col justify-between gap-5 cursor-pointer select-none"
            >
              <div className="space-y-4">
                <div className="w-11 h-11 rounded-xl bg-surface-well border border-border-subtle text-fg-secondary flex items-center justify-center shrink-0">
                  <SlidersHorizontal className="w-5 h-5" aria-hidden="true" />
                </div>

                <div className="space-y-1.5">
                  <h2 className="text-lg font-bold text-fg-primary tracking-tight">
                    {t.guided.welcome.expertTitle}
                  </h2>
                  <p className="text-xs sm:text-[13px] text-fg-secondary leading-relaxed">
                    {t.guided.welcome.expertDesc}
                  </p>
                </div>

                <ul className="space-y-2 text-xs text-fg-muted">
                  {t.guided.welcome.expertBullets.map((item) => (
                    <li key={item} className="flex items-start gap-2">
                      <Check
                        className="w-3.5 h-3.5 text-fg-muted shrink-0 mt-0.5 stroke-[2.5]"
                        aria-hidden="true"
                      />
                      <span className="leading-snug">{item}</span>
                    </li>
                  ))}
                </ul>
              </div>

              <div className="pt-3 border-t border-border-subtle flex items-center justify-between text-sm font-semibold text-fg-primary group-hover:text-accent-fg transition">
                <span>{t.guided.welcome.expertCta}</span>
                <ArrowRight
                  className="w-4 h-4 transition-transform group-hover:translate-x-0.5"
                  aria-hidden="true"
                />
              </div>
            </button>
          </div>

          <div className="flex flex-col items-center gap-3 text-center">
            <p className="text-xs text-fg-muted">
              {t.guided.welcome.footerNote}
            </p>
            <button
              type="button"
              data-testid="welcome-import-recipe"
              onClick={() => setImportModalOpen(true)}
              className="gfl-touch-target inline-flex items-center gap-2 px-4 h-9 rounded-xl bg-surface-2 hover:bg-surface-hover border border-border-control text-xs font-semibold text-accent-fg shadow-card transition cursor-pointer"
            >
              <FileUp className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <span>{t.guided.welcome.importRecipeBtn}</span>
            </button>
          </div>

          {/* Gentle Desktop-Only Blocker Advisory (e.g. Legacy BIOS) */}
          {blockerAdvisories.length > 0 && (
            <div className="rounded-xl bg-warning-soft border border-warning-border p-4 space-y-2 text-xs">
              <div className="flex items-center gap-2 font-semibold text-warning-fg">
                <AlertTriangle className="w-4 h-4 shrink-0" aria-hidden="true" />
                <span>{t.guided.welcome.blockerWarningTitle}</span>
              </div>
              {blockerAdvisories.map((adv) => {
                const copy = t.preflight.advisoryCopy[adv.code];
                const titleText =
                  uiLang === "en" && adv.title
                    ? adv.title
                    : (copy?.title ?? adv.title);
                const detailText =
                  uiLang === "en" && adv.detail
                    ? adv.detail
                    : (copy?.detail ?? adv.detail);
                return (
                  <div key={adv.code} className="pl-6 space-y-0.5">
                    <div className="font-semibold text-fg-primary">
                      {titleText}
                    </div>
                    {detailText && (
                      <p className="text-fg-secondary leading-relaxed">
                        {detailText}
                      </p>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </main>
      {importModalOpen && (
        <RecipeModal
          initialTab="import"
          onClose={() => setImportModalOpen(false)}
        />
      )}
    </div>
  );
}
