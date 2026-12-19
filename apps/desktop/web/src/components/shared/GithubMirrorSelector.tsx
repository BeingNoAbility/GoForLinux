import { Rocket, ShieldCheck } from "lucide-react";
import { GITHUB_MIRROR_PRESETS } from "../../data/localizationPresets";
import type { Dictionary } from "../../i18n/en";
import { Field, TextInput } from "../ui/Field";

export interface GithubMirrorSelectorProps {
  githubMirror: string | null;
  onChange: (value: string | null) => void;
  onBlur: () => void;
  error?: string;
  showDescription?: boolean;
  t: Dictionary;
  className?: string;
}

export function GithubMirrorSelector({
  githubMirror,
  onChange,
  onBlur,
  error,
  showDescription = false,
  t,
  className = "",
}: GithubMirrorSelectorProps) {
  return (
    <div className={`space-y-2.5 ${className}`}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-fg-primary">
          <Rocket className="w-3.5 h-3.5 text-accent-fg shrink-0" aria-hidden="true" />
          <span>{t.accountExtras.githubMirrorTitle}</span>
        </div>
        <span className="inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
          <ShieldCheck className="w-3 h-3 shrink-0" aria-hidden="true" />
          <span>{t.accountExtras.githubMirrorTrustBadge}</span>
        </span>
      </div>

      {showDescription && (
        <p className="text-xs text-fg-muted leading-relaxed">
          {t.accountExtras.githubMirrorDesc}
        </p>
      )}

      <div className="flex flex-wrap items-center gap-1.5">
        <button
          type="button"
          onClick={() => onChange(null)}
          className={`gfl-touch-target px-2.5 py-1 rounded-md border text-[11.5px] font-medium transition cursor-pointer disabled:cursor-not-allowed ${
            !githubMirror?.trim()
              ? "bg-accent-soft border-accent-solid text-accent-fg"
              : "bg-surface-2 enabled:hover:bg-surface-hover border-border-subtle text-fg-secondary"
          }`}
        >
          {t.accountExtras.githubMirrorDirectPreset}
        </button>
        {GITHUB_MIRROR_PRESETS.map((preset) => {
          const active =
            (githubMirror ?? "").trim().replace(/\/+$/, "") === preset;
          return (
            <button
              key={preset}
              type="button"
              onClick={() => onChange(preset)}
              className={`gfl-touch-target px-2.5 py-1 rounded-md border font-mono text-[11px] transition cursor-pointer disabled:cursor-not-allowed ${
                active
                  ? "bg-accent-soft border-accent-solid text-accent-fg"
                  : "bg-surface-2 enabled:hover:bg-surface-hover border-border-subtle text-fg-secondary"
              }`}
            >
              {preset}
            </button>
          );
        })}
      </div>

      <Field
        htmlFor="gfl-input-github-mirror"
        label={t.accountExtras.githubMirrorTitle}
        error={error}
      >
        {({ inputId, describedBy, invalid }) => (
          <TextInput
            id={inputId}
            type="url"
            invalid={invalid}
            aria-describedby={describedBy}
            value={githubMirror ?? ""}
            placeholder={t.accountExtras.githubMirrorPlaceholder}
            onChange={(e) => onChange(e.target.value || null)}
            onBlur={onBlur}
            className="font-mono text-xs"
          />
        )}
      </Field>
    </div>
  );
}
