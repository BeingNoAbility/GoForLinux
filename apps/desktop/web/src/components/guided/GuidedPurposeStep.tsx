import { useMemo, useState } from "react";
import * as RadioGroup from "@radix-ui/react-radio-group";
import {
  Check,
  Code2,
  Gamepad2,
  Globe2,
  Laptop,
  LayoutGrid,
  SlidersHorizontal,
  Sparkles,
} from "lucide-react";
import { pickI18n } from "../../i18n";
import {
  inferPurposeFromIntent,
  recommendConfigForPurpose,
  type GuidedPurposeId,
} from "../../lib/guidedRecommendations";
import { useEnvironment, useIntentConfig } from "../../state/wizardStore";
import type { ImePreset, RegionProfile } from "../../types/gfl";
import { SelectInput } from "../ui/Field";

function stripImeEngineJargon(label: string): string {
  return label.replace(/\s*[（(][^）)]*(?:IBus|Fcitx)[^）)]*[）)]\s*$/i, "");
}

export function GuidedPurposeStep() {
  const { isTauri, uiLang, t, catalog, hostPreflight, guidedPurpose } =
    useEnvironment();
  const {
    isBusy,
    distroId,
    setDistroId,
    applyGuidedPurpose,
    localization,
    switchRegion,
    experience,
    setExperience,
    softwareTouched,
  } = useIntentConfig();

  const activePurpose: GuidedPurposeId =
    guidedPurpose ?? inferPurposeFromIntent(distroId, experience);

  const [tuneOpen, setTuneOpen] = useState(() => activePurpose === "custom");

  const distros = catalog?.distros ?? [];
  const currentDistro =
    distros.find((d) => d.id === distroId) ?? distros[0];

  const recommendation = useMemo(
    () =>
      recommendConfigForPurpose(activePurpose, {
        region: localization.region_profile,
        hostPreflight,
        catalog,
        currentDistroId: distroId,
      }),
    [activePurpose, catalog, distroId, hostPreflight, localization.region_profile],
  );

  const isManuallyOverridden =
    activePurpose !== "custom" && distroId !== recommendation.distroId;
  const reasonText = isManuallyOverridden
    ? t.guided.purposeStep.reasons.customChoice
    : t.guided.purposeStep.reasons[recommendation.reasonKey];
  const isManualExpanded = tuneOpen;

  const isFedoraFamily = currentDistro?.family === "fedora";
  const showCnBazziteMirrorHint =
    localization.region_profile === "cn" && distroId.startsWith("bazzite");

  const imeDisplayName = stripImeEngineJargon(
    t.step1.imes[experience.ime_preset],
  );
  const guidedImeLabel = t.guided.purposeStep.summaryImePrefix.replace(
    /[:：]\s*$/,
    "",
  );

  return (
    <fieldset
      disabled={isBusy}
      className="space-y-6 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
    >
      <div className="space-y-1.5 text-center sm:text-left">
        <h1 className="text-xl sm:text-2xl font-bold text-fg-primary tracking-tight">
          {t.guided.purposeStep.title}
        </h1>
        <p className="text-sm text-fg-secondary leading-relaxed">
          {t.guided.purposeStep.subtitle}
        </p>
      </div>

      {/* 2x2 Everyday Purpose Cards */}
      <RadioGroup.Root
        value={activePurpose}
        onValueChange={(val) => {
          const next = val as GuidedPurposeId;
          applyGuidedPurpose(next);
          if (next === "custom") {
            setTuneOpen(true);
          }
        }}
        aria-label={t.guided.purposeStep.title}
        className="grid grid-cols-1 sm:grid-cols-2 gap-3.5"
      >
        {(
          [
            {
              id: "everyday" as const,
              icon: Laptop,
              copy: t.guided.purposeStep.cards.everyday,
            },
            {
              id: "gaming" as const,
              icon: Gamepad2,
              copy: t.guided.purposeStep.cards.gaming,
            },
            {
              id: "dev" as const,
              icon: Code2,
              copy: t.guided.purposeStep.cards.dev,
            },
            {
              id: "custom" as const,
              icon: LayoutGrid,
              copy: t.guided.purposeStep.cards.custom,
            },
          ] as const
        ).map(({ id, icon: Icon, copy }) => {
          const selected = activePurpose === id;
          return (
            <RadioGroup.Item
              key={id}
              value={id}
              data-testid={`guided-purpose-${id}`}
              onClick={() => {
                if (guidedPurpose === null && id === activePurpose) {
                  applyGuidedPurpose(id);
                  if (id === "custom") setTuneOpen(true);
                }
              }}
              className={`group text-left rounded-2xl p-4 sm:p-5 border-2 transition flex flex-col justify-between gap-3 cursor-pointer select-none shadow-card ${
                selected
                  ? "bg-accent-soft border-accent-solid"
                  : "bg-surface-2 hover:bg-surface-hover-soft border-border-subtle hover:border-border-control"
              }`}
            >
              <div className="space-y-3">
                <div className="flex items-start justify-between gap-2">
                  <div className="flex items-center gap-2.5">
                    <div
                      className={`w-9 h-9 rounded-xl flex items-center justify-center border shrink-0 transition ${
                        selected
                          ? "bg-accent-solid border-accent-solid text-accent-on"
                          : "bg-surface-well border-border-subtle text-accent-fg"
                      }`}
                    >
                      <Icon className="w-4.5 h-4.5" aria-hidden="true" />
                    </div>
                    <span className="text-[11px] font-semibold px-2 py-0.5 rounded-full bg-surface-chip text-fg-secondary border border-border-subtle">
                      {copy.badge}
                    </span>
                  </div>
                  <span
                    aria-hidden="true"
                    className={`mt-0.5 w-5 h-5 rounded-full border flex items-center justify-center shrink-0 transition ${
                      selected
                        ? "bg-accent-solid border-accent-solid text-accent-on"
                        : "bg-surface-well border-border-control text-transparent"
                    }`}
                  >
                    <Check className="w-3 h-3 stroke-[3]" />
                  </span>
                </div>

                <div className="space-y-1">
                  <div className="text-[14.5px] font-bold text-fg-primary leading-snug">
                    {copy.title}
                  </div>
                  <p className="text-xs text-fg-secondary leading-relaxed">
                    {copy.desc}
                  </p>
                </div>
              </div>
            </RadioGroup.Item>
          );
        })}
      </RadioGroup.Root>

      {/* Live Plain-Language Recommendation Summary Card */}
      <section
        data-testid="guided-recommendation-card"
        className="rounded-2xl bg-surface-2 border border-accent-border shadow-card p-4 sm:p-5 space-y-3.5"
      >
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-1 min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2 text-sm font-bold text-fg-primary">
              <Sparkles
                className="w-4 h-4 text-accent-fg shrink-0"
                aria-hidden="true"
              />
              <span>{t.guided.purposeStep.recommendationTitle}</span>
              <span className="text-accent-fg">
                {currentDistro?.name ?? distroId}
              </span>
            </div>
            <p className="text-xs sm:text-[13px] text-fg-secondary leading-relaxed">
              {reasonText}
            </p>
          </div>

          <button
            type="button"
            onClick={() => setTuneOpen((v) => !v)}
            aria-expanded={isManualExpanded}
            className="gfl-touch-target inline-flex items-center gap-1.5 px-3 h-8 rounded-lg bg-surface-well hover:bg-surface-hover border border-border-subtle text-xs font-medium text-fg-secondary hover:text-fg-primary transition cursor-pointer shrink-0"
          >
            <SlidersHorizontal className="w-3.5 h-3.5 text-accent-fg" />
            <span>
              {isManualExpanded
                ? t.guided.purposeStep.tuneToggleClose
                : t.guided.purposeStep.tuneToggleOpen}
            </span>
          </button>
        </div>

        {/* Friendly Matched Highlights */}
        <div className="flex flex-wrap gap-2 text-xs">
          <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-accent-soft text-accent-fg border border-accent-border font-medium">
            <Check className="w-3 h-3 stroke-[2.5]" aria-hidden="true" />
            <span>
              {experience.windows_like_desktop ||
              currentDistro?.family === "fedora"
                ? t.guided.purposeStep.summaryTaskbarBottom
                : t.guided.purposeStep.summaryTaskbarSide}
            </span>
          </span>
          {(experience.auto_gpu_driver || experience.multimedia_codecs) && (
            <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-surface-well text-fg-secondary border border-border-subtle">
              <Check className="w-3 h-3 text-accent-fg stroke-[2.5]" aria-hidden="true" />
              <span>{t.guided.purposeStep.summaryDriversCodecs}</span>
            </span>
          )}
          {experience.ime_preset !== "none" && (
            <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-surface-well text-fg-secondary border border-border-subtle">
              <Check className="w-3 h-3 text-accent-fg stroke-[2.5]" aria-hidden="true" />
              <span>
                {t.guided.purposeStep.summaryImePrefix} {imeDisplayName}
              </span>
            </span>
          )}
        </div>

        {showCnBazziteMirrorHint && (
          <p
            data-testid="guided-bazzite-cn-hint"
            className="rounded-xl bg-accent-soft/70 border border-accent-border px-3 py-2 text-xs text-fg-secondary leading-relaxed"
          >
            {t.guided.purposeStep.bazziteCnMirrorHint}
          </p>
        )}

        {/* Optional Inline Fine-Tuning (4 Clean Distro Cards + Desktop Style + IME) */}
        {isManualExpanded && (
          <div className="pt-3.5 border-t border-border-subtle space-y-4">
            <div className="space-y-2">
              <div className="text-xs font-semibold text-fg-secondary">
                {t.guided.purposeStep.chooseDistroLabel}
              </div>
              <RadioGroup.Root
                value={distroId}
                onValueChange={(id) => setDistroId(id)}
                aria-label={t.guided.purposeStep.chooseDistroLabel}
                className="grid grid-cols-1 sm:grid-cols-2 gap-2.5"
              >
                {distros.map((d) => {
                  const selected = d.id === distroId;
                  const badge = pickI18n(d.scene_badge_i18n, uiLang, d.name);
                  const summary = pickI18n(d.summary_i18n, uiLang, "");
                  return (
                    <RadioGroup.Item
                      key={d.id}
                      value={d.id}
                      className={`text-left rounded-xl p-3 border transition cursor-pointer select-none space-y-1.5 ${
                        selected
                          ? "bg-accent-soft border-accent-solid"
                          : "bg-surface-well hover:bg-surface-hover-soft border-border-subtle"
                      }`}
                    >
                      <div className="flex items-start justify-between gap-2">
                        <span className="text-[13px] font-semibold text-fg-primary leading-snug">
                          {d.name}
                        </span>
                        <span
                          aria-hidden="true"
                          className={`mt-0.5 w-4 h-4 rounded-full border flex items-center justify-center shrink-0 ${
                            selected
                              ? "bg-accent-solid border-accent-solid text-accent-on"
                              : "bg-surface-2 border-border-control text-transparent"
                          }`}
                        >
                          <Check className="w-2.5 h-2.5 stroke-[3]" />
                        </span>
                      </div>
                      <span className="inline-block text-[11px] px-2 py-0.5 rounded bg-surface-2 text-fg-secondary border border-border-subtle">
                        {badge}
                      </span>
                      <p className="text-xs text-fg-muted leading-relaxed line-clamp-2">
                        {summary}
                      </p>
                    </RadioGroup.Item>
                  );
                })}
              </RadioGroup.Root>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              {!isFedoraFamily && (
                <div className="space-y-1.5">
                  <label
                    htmlFor="gfl-guided-desktop-style"
                    className="block text-xs font-medium text-fg-secondary"
                  >
                    {t.guided.purposeStep.desktopStyleLabel}
                  </label>
                  <SelectInput
                    id="gfl-guided-desktop-style"
                    value={experience.windows_like_desktop ? "bottom" : "default"}
                    onChange={(e) =>
                      setExperience({
                        windows_like_desktop: e.target.value === "bottom",
                      })
                    }
                    className="text-xs"
                  >
                    <option value="bottom">
                      {t.guided.purposeStep.desktopStyleBottom}
                    </option>
                    <option value="default">
                      {t.guided.purposeStep.desktopStyleDefault}
                    </option>
                  </SelectInput>
                </div>
              )}

              <div className="space-y-1.5">
                <label
                  htmlFor="gfl-guided-ime"
                  className="block text-xs font-medium text-fg-secondary"
                >
                  {guidedImeLabel}
                </label>
                <SelectInput
                  id="gfl-guided-ime"
                  value={experience.ime_preset}
                  onChange={(e) =>
                    setExperience({
                      ime_preset: e.target.value as ImePreset,
                      cjk_font_tuning: e.target.value !== "none",
                    })
                  }
                  className="text-xs"
                >
                  <option value="none">
                    {stripImeEngineJargon(t.step1.imes.none)}
                  </option>
                  <option value="pinyin">
                    {stripImeEngineJargon(t.step1.imes.pinyin)}
                  </option>
                  <option value="mozc">
                    {stripImeEngineJargon(t.step1.imes.mozc)}
                  </option>
                  <option value="hangul">
                    {stripImeEngineJargon(t.step1.imes.hangul)}
                  </option>
                </SelectInput>
              </div>
            </div>
          </div>
        )}
      </section>

      {/* Web-Only Clean Single-Row Region Picker */}
      {!isTauri && (
        <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div className="space-y-0.5 min-w-0">
            <label
              htmlFor="gfl-guided-web-region"
              className="flex items-center gap-2 text-sm font-semibold text-fg-primary"
            >
              <Globe2
                className="w-4 h-4 text-accent-fg shrink-0"
                aria-hidden="true"
              />
              <span>{t.guided.purposeStep.webRegionTitle}</span>
            </label>
            <p className="text-xs text-fg-muted leading-relaxed pl-6">
              {t.guided.purposeStep.webRegionHint}
            </p>
          </div>
          <SelectInput
            id="gfl-guided-web-region"
            value={localization.region_profile}
            onChange={(e) => {
              const nextRegion = e.target.value as RegionProfile;
              switchRegion(nextRegion);
              if (!softwareTouched && activePurpose !== "custom") {
                applyGuidedPurpose(activePurpose);
              }
            }}
            className="w-full sm:w-64 text-xs shrink-0"
          >
            <option value="global">{t.regions.global}</option>
            <option value="cn">{t.regions.cn}</option>
            <option value="jp">{t.regions.jp}</option>
            <option value="kr">{t.regions.kr}</option>
          </SelectInput>
        </section>
      )}
    </fieldset>
  );
}
