import { useMemo, useState } from "react";
import { CITY_TIMEZONE_PRESETS } from "../../data/localizationPresets";
import type { Dictionary } from "../../i18n/en";
import { Button } from "../ui/Button";
import { Field, SelectInput, TextInput } from "../ui/Field";

export interface TimezoneSelectFieldProps {
  timezone: string;
  onChange: (nextTimezone: string) => void;
  onBlur?: () => void;
  error?: string;
  allowCustomInput?: boolean;
  t: Dictionary;
}

/**
 * Searchable IANA timezone field that ALWAYS keeps the currently selected timezone present
 * as a fallback `<option>` when search filtering hides it, preventing visual/state desync.
 */
export function TimezoneSelectField({
  timezone,
  onChange,
  onBlur,
  error,
  allowCustomInput = false,
  t,
}: TimezoneSelectFieldProps) {
  const isPresetTz = CITY_TIMEZONE_PRESETS.some((p) => p.iana === timezone);
  const [tzSearch, setTzSearch] = useState("");
  const [customTzMode, setCustomTzMode] = useState(
    () => allowCustomInput && !isPresetTz && Boolean(timezone),
  );

  const filteredTimezones = useMemo(() => {
    const q = tzSearch.trim().toLowerCase();
    if (!q) return CITY_TIMEZONE_PRESETS;
    return CITY_TIMEZONE_PRESETS.filter(
      (p) =>
        p.iana.toLowerCase().includes(q) ||
        p.label.toLowerCase().includes(q) ||
        p.searchTokens.toLowerCase().includes(q),
    );
  }, [tzSearch]);

  const selectedPreset = CITY_TIMEZONE_PRESETS.find((p) => p.iana === timezone);
  const needsSelectedFallbackOption =
    Boolean(timezone) &&
    !filteredTimezones.some((tz) => tz.iana === timezone);

  return (
    <Field
      htmlFor="gfl-input-timezone"
      label={t.v05.account.timezoneLabel}
      error={error}
    >
      {({ inputId, describedBy, invalid }) => (
        <div className="space-y-2">
          {!customTzMode ? (
            <div className="grid grid-cols-1 @md:grid-cols-2 sm:grid-cols-2 gap-2">
              <TextInput
                type="search"
                aria-label={t.v05.account.timezoneSearchPlaceholder}
                value={tzSearch}
                onChange={(e) => setTzSearch(e.target.value)}
                placeholder={t.v05.account.timezoneSearchPlaceholder}
                className="text-xs"
              />
              <SelectInput
                id={inputId}
                invalid={invalid}
                aria-describedby={describedBy}
                value={isPresetTz || !allowCustomInput ? timezone : "__custom__"}
                onChange={(e) => {
                  if (e.target.value === "__custom__") {
                    if (allowCustomInput) setCustomTzMode(true);
                  } else {
                    onChange(e.target.value);
                  }
                }}
                onBlur={onBlur}
                className="text-xs"
              >
                {filteredTimezones.map((tz) => (
                  <option key={tz.iana} value={tz.iana}>
                    {tz.label}
                  </option>
                ))}
                {needsSelectedFallbackOption && (
                  <option value={timezone}>
                    {selectedPreset?.label ?? timezone}
                  </option>
                )}
                {allowCustomInput && (
                  <option value="__custom__">
                    {t.v05.account.timezoneCustomOption}
                  </option>
                )}
              </SelectInput>
            </div>
          ) : (
            <div className="flex flex-col @sm:flex-row gap-2">
              <TextInput
                id={inputId}
                type="text"
                invalid={invalid}
                aria-describedby={describedBy}
                value={timezone}
                placeholder="Asia/Shanghai"
                onChange={(e) => onChange(e.target.value)}
                onBlur={onBlur}
                className="flex-1 min-w-0 font-mono text-xs"
              />
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setCustomTzMode(false)}
              >
                {t.v05.account.timezoneLabel}
              </Button>
            </div>
          )}
        </div>
      )}
    </Field>
  );
}
