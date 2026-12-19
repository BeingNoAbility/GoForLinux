import { useEffect, useState } from "react";
import { Globe2 } from "lucide-react";
import {
  COMMON_LAYOUT_CODES,
  COMMON_LOCALES,
} from "../../data/localizationPresets";
import {
  useEnvironment,
  useIntentConfig,
  useIsBusy,
} from "../../state/wizardStore";
import type { ImePreset } from "../../types/gfl";
import { TimezoneSelectField } from "./TimezoneSelectField";
import { Disclosure } from "../ui/Disclosure";
import { Field, SelectInput, TextInput } from "../ui/Field";

export interface LocalizationInputCardProps {
  isTauri: boolean;
  guided?: boolean;
  compact?: boolean;
  focusDomId?: string | null;
  className?: string;
}

const IME_OPTIONS: ImePreset[] = ["none", "pinyin", "mozc", "hangul"];

export function stripImeTechnicalJargon(label: string): string {
  return label
    .replace(/[（(][^（）()]*?(?:IBus|Fcitx)[^（）()]*?[）)]/gi, "")
    .trim();
}

/**
 * Shared target-system localization & input-method configuration card.
 *
 * - Strictly decoupled from `region_profile` (download mirrors).
 * - Desktop (`isTauri`): exposes language, IME, keyboard layout + timezone & keyboard variant
 *   (optionally folded into a `<Disclosure>` in `compact` mode, auto-expanding on validation error
 *   or programmatic focus jump).
 * - Web (`!isTauri`): exposes ONLY `ime_preset` (which `GflRecipe` actually carries) plus a concise
 *   note that language, timezone, and keyboard layout auto-detect on Desktop.
 */
export function LocalizationInputCard({
  isTauri,
  guided = false,
  compact = false,
  focusDomId = null,
  className = "",
}: LocalizationInputCardProps) {
  const { t } = useEnvironment();
  const isBusy = useIsBusy();
  const {
    localization,
    setLocalization,
    experience,
    setExperience,
    pendingFocusDomId,
    markFieldTouched,
    visibleFieldError,
  } = useIntentConfig();

  const tzErr = visibleFieldError("localization.timezone");
  const kbVarErr = visibleFieldError("localization.keyboard_variant");
  const activeFocusId = focusDomId ?? pendingFocusDomId;
  const shouldForceAdvancedOpen =
    Boolean(tzErr) ||
    Boolean(kbVarErr) ||
    activeFocusId === "gfl-input-timezone" ||
    activeFocusId === "gfl-input-keyboard-variant";

  const [advancedOpen, setAdvancedOpen] = useState(
    () => !compact || shouldForceAdvancedOpen,
  );

  useEffect(() => {
    if (shouldForceAdvancedOpen) {
      setAdvancedOpen(true);
    }
  }, [shouldForceAdvancedOpen]);

  const formatImeLabel = (preset: ImePreset): string => {
    const raw = t.step1.imes[preset];
    return guided ? stripImeTechnicalJargon(raw) : raw;
  };

  const imeFieldLabel = guided
    ? t.guided.purposeStep.summaryImePrefix.replace(/[:：]\s*$/, "")
    : t.step1.imeLabel;

  if (!isTauri) {
    return (
      <div
        className={`rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-2.5 ${className}`}
        data-testid="localization-input-card"
      >
        <div className="flex items-center gap-2 text-xs font-semibold text-fg-primary">
          <Globe2 className="w-4 h-4 text-accent-fg shrink-0" aria-hidden="true" />
          <span>{t.envBar.localizationCardTitle}</span>
        </div>
        <Field htmlFor="gfl-select-ime" label={imeFieldLabel}>
          {({ inputId }) => (
            <SelectInput
              id={inputId}
              disabled={isBusy}
              value={experience.ime_preset}
              onChange={(e) =>
                setExperience({ ime_preset: e.target.value as ImePreset })
              }
            >
              {IME_OPTIONS.map((preset) => (
                <option key={preset} value={preset}>
                  {formatImeLabel(preset)}
                </option>
              ))}
            </SelectInput>
          )}
        </Field>
        <p className="text-[11.5px] text-fg-muted leading-relaxed">
          {t.envBar.localizationWebHint}
        </p>
      </div>
    );
  }

  const localeInCommon = COMMON_LOCALES.some(
    (l) => l.value === localization.locale,
  );
  const layoutInCommon = COMMON_LAYOUT_CODES.includes(
    localization.keyboard_layout as (typeof COMMON_LAYOUT_CODES)[number],
  );

  const tzAndVariantFields = (
    <div className="space-y-3">
      <TimezoneSelectField
        timezone={localization.timezone}
        onChange={(tz) => setLocalization({ timezone: tz })}
        onBlur={() => markFieldTouched("localization.timezone")}
        error={tzErr}
        allowCustomInput={!guided}
        t={t}
      />
      <Field
        htmlFor="gfl-input-keyboard-variant"
        label={t.step2.keyboardVariant}
        error={kbVarErr}
      >
        {({ inputId, describedBy, invalid }) => (
          <TextInput
            id={inputId}
            type="text"
            invalid={invalid}
            aria-describedby={describedBy}
            value={localization.keyboard_variant ?? ""}
            placeholder="intl / nodeadkeys"
            onChange={(e) =>
              setLocalization({ keyboard_variant: e.target.value || null })
            }
            onBlur={() => markFieldTouched("localization.keyboard_variant")}
            className="text-xs font-mono"
          />
        )}
      </Field>
    </div>
  );

  const keyboardLabel = guided
    ? t.step2.keyboard.replace(/\s*[（(]XKB[）)]/i, "").trim()
    : t.step2.keyboard;

  return (
    <fieldset
      disabled={isBusy}
      className={`rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3 m-0 min-w-0 disabled:opacity-75 ${className}`}
      data-testid="localization-input-card"
    >
      <div className="flex items-center gap-2 text-xs font-semibold text-fg-primary">
        <Globe2 className="w-4 h-4 text-accent-fg shrink-0" aria-hidden="true" />
        <span>{t.envBar.localizationCardTitle}</span>
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
        <Field htmlFor="gfl-input-locale" label={t.step2.locale}>
          {({ inputId }) => (
            <SelectInput
              id={inputId}
              value={localization.locale}
              onChange={(e) => setLocalization({ locale: e.target.value })}
              className="text-xs"
            >
              {COMMON_LOCALES.map((loc) => (
                <option key={loc.value} value={loc.value}>
                  {loc.label}
                </option>
              ))}
              {!localeInCommon && (
                <option value={localization.locale}>{localization.locale}</option>
              )}
            </SelectInput>
          )}
        </Field>

        <Field htmlFor="gfl-select-ime" label={imeFieldLabel}>
          {({ inputId }) => (
            <SelectInput
              id={inputId}
              value={experience.ime_preset}
              onChange={(e) =>
                setExperience({ ime_preset: e.target.value as ImePreset })
              }
              className="text-xs"
            >
              {IME_OPTIONS.map((preset) => (
                <option key={preset} value={preset}>
                  {formatImeLabel(preset)}
                </option>
              ))}
            </SelectInput>
          )}
        </Field>

        <Field
          htmlFor="gfl-input-keyboard-layout"
          label={keyboardLabel}
          hint={t.envBar.keyboardUsHint}
        >
          {({ inputId, describedBy }) => (
            <SelectInput
              id={inputId}
              aria-describedby={describedBy}
              value={localization.keyboard_layout}
              onChange={(e) =>
                setLocalization({ keyboard_layout: e.target.value })
              }
              className="text-xs"
            >
              {COMMON_LAYOUT_CODES.map((code) => (
                <option key={code} value={code}>
                  {t.accountExtras.keyboardLayouts[code]}
                </option>
              ))}
              {!layoutInCommon && (
                <option value={localization.keyboard_layout}>
                  {localization.keyboard_layout}
                </option>
              )}
            </SelectInput>
          )}
        </Field>
      </div>

      {compact ? (
        <Disclosure
          title={t.envBar.timezoneAndVariantTitle}
          summary={
            localization.keyboard_variant
              ? `${localization.timezone} · ${localization.keyboard_variant}`
              : localization.timezone
          }
          open={advancedOpen}
          onOpenChange={setAdvancedOpen}
        >
          {tzAndVariantFields}
        </Disclosure>
      ) : (
        tzAndVariantFields
      )}
    </fieldset>
  );
}
