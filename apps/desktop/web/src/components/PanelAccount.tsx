import { useState, type ReactNode } from "react";
import {
  Check,
  ChevronDown,
  ChevronUp,
  Eye,
  EyeOff,
  Globe2,
  Info,
  KeyRound,
  ShieldCheck,
  TerminalSquare,
  UserCheck,
  X,
} from "lucide-react";
import type { Dictionary } from "../i18n/en";
import { parseSshAuthorizedKeysInput } from "../lib/validation";
import { useEnvironment, useIntentConfig } from "../state/wizardStore";
import type { RegionProfile } from "../types/gfl";

const COMMON_LOCALES = [
  { value: "en_US.UTF-8", label: "English (United States) — en_US.UTF-8" },
  { value: "en_GB.UTF-8", label: "English (United Kingdom) — en_GB.UTF-8" },
  { value: "de_DE.UTF-8", label: "Deutsch (Deutschland) — de_DE.UTF-8" },
  { value: "fr_FR.UTF-8", label: "Français (France) — fr_FR.UTF-8" },
  { value: "es_ES.UTF-8", label: "Español (España) — es_ES.UTF-8" },
  { value: "pt_BR.UTF-8", label: "Português (Brasil) — pt_BR.UTF-8" },
  { value: "zh_CN.UTF-8", label: "简体中文 (中国大陆) — zh_CN.UTF-8" },
  { value: "zh_TW.UTF-8", label: "繁體中文 — zh_TW.UTF-8" },
  { value: "ja_JP.UTF-8", label: "日本語 — ja_JP.UTF-8" },
  { value: "ko_KR.UTF-8", label: "한국어 — ko_KR.UTF-8" },
];

const COMMON_LAYOUT_CODES: Array<
  keyof Dictionary["accountExtras"]["keyboardLayouts"]
> = ["us", "gb", "de", "fr", "es", "br", "jp", "kr"];

export function PanelAccount() {
  const { isTauri, t } = useEnvironment();
  const {
    isBusy,
    safetyMode,
    output,
    displayName,
    setDisplayName,
    username,
    setUsername,
    usernameTouched,
    plainPassword,
    setPlainPassword,
    hostname,
    setHostname,
    hostnameTouched,
    autoLogin,
    setAutoLogin,
    sshKeysInput,
    setSshKeysInput,
    enableSshServer,
    setEnableSshServer,
    localization,
    setLocalization,
    switchRegion,
    regionPrunedNotice,
    dismissRegionPrunedNotice,
    markFieldTouched,
    visibleFieldError,
  } = useIntentConfig();

  const hasAdvancedError = Boolean(
    visibleFieldError("identity.username") ||
      visibleFieldError("identity.hostname") ||
      visibleFieldError("identity.ssh_authorized_keys") ||
      visibleFieldError("localization.keyboard_variant"),
  );

  const [showAdvanced, setShowAdvanced] = useState(
    () =>
      usernameTouched ||
      hostnameTouched ||
      Boolean(localization.keyboard_variant) ||
      Boolean(sshKeysInput.trim()) ||
      enableSshServer,
  );
  const [showPassword, setShowPassword] = useState(false);

  const effectiveAdvancedOpen = showAdvanced || hasAdvancedError;
  const passwordError = visibleFieldError("password");
  const isPasswordReady = [...plainPassword].length >= 4;
  const sshKeyCount = parseSshAuthorizedKeysInput(sshKeysInput).length;
  const autoLoginLocked =
    safetyMode === "full_wipe_unattended" && output.mode !== "linux_to_go";

  return (
    <fieldset
      disabled={isBusy}
      className="space-y-4 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
    >
      <div>
        <h1 className="text-[16px] font-semibold text-zinc-100 tracking-tight">
          {t.accountExtras.sectionTitle}
        </h1>
        <p className="text-xs text-zinc-400 mt-1 leading-relaxed">
          {t.accountExtras.sectionSubtitle}
        </p>
      </div>

      {!isTauri && (
        <div className="rounded-lg bg-emerald-500/[0.07] border border-emerald-500/30 p-3 flex items-start gap-2.5 text-xs text-emerald-100 leading-relaxed">
          <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
          <span>{t.accountExtras.webPrivacyNotice}</span>
        </div>
      )}

      {/* Network Region, System Language & Timezone Card */}
      <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-4 space-y-3.5">
        <div className="space-y-0.5">
          <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
            <Globe2 className="w-4 h-4 text-emerald-400 shrink-0" />
            <h2>{t.accountExtras.regionCardTitle}</h2>
          </div>
          <p className="text-xs text-zinc-400">
            {t.accountExtras.regionSwitchDesc}
          </p>
        </div>

        {regionPrunedNotice.length > 0 && (
          <div className="rounded-md bg-amber-500/[0.08] border border-amber-500/25 px-3 py-2 flex items-center justify-between gap-2 text-xs text-amber-200">
            <span className="inline-flex items-start gap-1.5">
              <Info className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
              <span>
                {t.accountExtras.regionPrunedNotice}
                <strong className="text-zinc-100">
                  {regionPrunedNotice.join(", ")}
                </strong>
              </span>
            </span>
            <button
              type="button"
              onClick={dismissRegionPrunedNotice}
              className="p-0.5 rounded text-zinc-400 hover:text-zinc-100 cursor-pointer shrink-0"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
          <FormField htmlFor="gfl-select-region" label={t.regionLabel}>
            <select
              id="gfl-select-region"
              value={localization.region_profile}
              onChange={(e) => switchRegion(e.target.value as RegionProfile)}
              className="w-full h-9 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-[13px] text-zinc-100 cursor-pointer"
            >
              <option value="global">{t.regions.global}</option>
              <option value="cn">{t.regions.cn}</option>
              <option value="jp">{t.regions.jp}</option>
              <option value="kr">{t.regions.kr}</option>
            </select>
          </FormField>

          <FormField htmlFor="gfl-select-locale" label={t.step2.locale}>
            <select
              id="gfl-select-locale"
              value={
                COMMON_LOCALES.some((l) => l.value === localization.locale)
                  ? localization.locale
                  : "__custom__"
              }
              onChange={(e) => {
                if (e.target.value !== "__custom__") {
                  setLocalization({ locale: e.target.value });
                }
              }}
              className="w-full h-9 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-[13px] text-zinc-100 cursor-pointer"
            >
              {COMMON_LOCALES.map((l) => (
                <option key={l.value} value={l.value}>
                  {l.label}
                </option>
              ))}
              {!COMMON_LOCALES.some((l) => l.value === localization.locale) && (
                <option value="__custom__">{localization.locale}</option>
              )}
            </select>
          </FormField>

          <FormField
            htmlFor="gfl-input-timezone"
            label={t.step2.timezone}
            error={visibleFieldError("localization.timezone")}
          >
            <input
              id="gfl-input-timezone"
              type="text"
              value={localization.timezone}
              placeholder="Asia/Shanghai"
              onChange={(e) => setLocalization({ timezone: e.target.value })}
              onBlur={() => markFieldTouched("localization.timezone")}
              className="w-full h-9 rounded-md bg-surface-3 border border-white/[0.1] px-3 text-[13px] font-mono text-zinc-100 select-text"
            />
          </FormField>
        </div>
      </section>

      {/* Primary Administrator Account Card (Local-Only Secrets) */}
      <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-4 space-y-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
            <UserCheck className="w-4 h-4 text-emerald-400 shrink-0" />
            <h2>{t.step2.accountCard}</h2>
          </div>
          <span className="inline-flex items-center gap-1 text-[11px] font-mono px-2 py-0.5 rounded bg-surface-3 border border-white/[0.07] text-zinc-400">
            <KeyRound className="w-3 h-3 text-emerald-400" />
            SHA-512 $6$
          </span>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-3.5">
          <FormField
            htmlFor="gfl-input-display-name"
            label={t.step2.displayName}
            error={visibleFieldError("identity.display_name")}
          >
            <input
              id="gfl-input-display-name"
              type="text"
              value={displayName}
              onChange={(e) => setDisplayName(e.target.value)}
              onBlur={() => markFieldTouched("identity.display_name")}
              className="w-full h-9 rounded-md bg-surface-3 border border-white/[0.1] px-3 text-[13px] text-zinc-100 select-text"
            />
          </FormField>

          <FormField
            htmlFor="gfl-input-password"
            label={t.step2.password}
            error={passwordError}
            hint={
              !passwordError && !isPasswordReady && isTauri
                ? t.accountExtras.passwordHint
                : undefined
            }
          >
            <div className="relative">
              <input
                id="gfl-input-password"
                type={showPassword ? "text" : "password"}
                value={plainPassword}
                placeholder={
                  isTauri ? "••••••••" : t.workbench.subtitles.webLocalOnly
                }
                onChange={(e) => setPlainPassword(e.target.value)}
                onBlur={() => markFieldTouched("password")}
                className={`w-full h-9 rounded-md bg-surface-3 border pl-3 pr-16 text-[13px] text-zinc-100 select-text ${
                  passwordError
                    ? "border-rose-500/60"
                    : isPasswordReady
                      ? "border-emerald-500/50"
                      : isTauri
                        ? "border-amber-500/35"
                        : "border-white/[0.1]"
                }`}
              />
              <div className="absolute right-2 top-1/2 -translate-y-1/2 flex items-center gap-1">
                {isPasswordReady && (
                  <Check className="w-3.5 h-3.5 text-emerald-400" />
                )}
                <button
                  type="button"
                  onClick={() => setShowPassword((v) => !v)}
                  aria-label={showPassword ? "Hide password" : "Show password"}
                  className="p-1 rounded text-zinc-400 hover:text-zinc-200 cursor-pointer"
                >
                  {showPassword ? (
                    <EyeOff className="w-3.5 h-3.5" />
                  ) : (
                    <Eye className="w-3.5 h-3.5" />
                  )}
                </button>
              </div>
            </div>
          </FormField>
        </div>

        <div className="rounded-md bg-surface-3 border border-white/[0.07] px-3 py-2 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
            <div className="flex flex-wrap items-center gap-2 min-w-0">
              <span className="text-zinc-400">
                {t.accountExtras.derivedSummaryLabel}:
              </span>
              <code className="font-mono text-zinc-200 bg-surface-2 px-2 py-0.5 rounded border border-white/[0.06]">
                {username || "linux"}@{hostname || "linux-pc"}
              </code>
              <span className="font-mono text-zinc-400">
                · {localization.keyboard_layout.toUpperCase()}
                {localization.keyboard_variant
                  ? ` (${localization.keyboard_variant})`
                  : ""}
              </span>
              {(sshKeyCount > 0 || enableSshServer) && (
                <span className="inline-flex items-center gap-1 font-mono text-[11px] px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 border border-emerald-500/25">
                  <TerminalSquare className="w-3 h-3" />
                  SSH{sshKeyCount > 0 ? ` (${sshKeyCount})` : ""}
                </span>
              )}
            </div>
            <button
              type="button"
              onClick={() => setShowAdvanced((v) => !v)}
              className="inline-flex items-center gap-1 text-xs font-medium text-emerald-400 hover:text-emerald-300 cursor-pointer"
            >
              <span>
                {effectiveAdvancedOpen
                  ? t.accountExtras.collapseAdvanced
                  : t.accountExtras.editAdvanced}
              </span>
              {effectiveAdvancedOpen ? (
                <ChevronUp className="w-3.5 h-3.5" />
              ) : (
                <ChevronDown className="w-3.5 h-3.5" />
              )}
            </button>
          </div>

          {effectiveAdvancedOpen && (
            <div className="pt-2.5 border-t border-white/[0.06] space-y-3">
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <FormField
                  htmlFor="gfl-input-username"
                  label={t.step2.username}
                  error={visibleFieldError("identity.username")}
                >
                  <input
                    id="gfl-input-username"
                    type="text"
                    value={username}
                    onChange={(e) => setUsername(e.target.value.toLowerCase())}
                    onBlur={() => markFieldTouched("identity.username")}
                    className="w-full h-8 rounded-md bg-surface-2 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
                  />
                </FormField>

                <FormField
                  htmlFor="gfl-input-hostname"
                  label={t.step2.hostname}
                  error={visibleFieldError("identity.hostname")}
                >
                  <input
                    id="gfl-input-hostname"
                    type="text"
                    value={hostname}
                    onChange={(e) => setHostname(e.target.value)}
                    onBlur={() => markFieldTouched("identity.hostname")}
                    className="w-full h-8 rounded-md bg-surface-2 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
                  />
                </FormField>

                <FormField
                  htmlFor="gfl-select-keyboard"
                  label={t.step2.keyboard}
                >
                  <select
                    id="gfl-select-keyboard"
                    value={
                      COMMON_LAYOUT_CODES.includes(
                        localization.keyboard_layout as (typeof COMMON_LAYOUT_CODES)[number],
                      )
                        ? localization.keyboard_layout
                        : "__custom__"
                    }
                    onChange={(e) => {
                      if (e.target.value !== "__custom__") {
                        setLocalization({ keyboard_layout: e.target.value });
                      }
                    }}
                    className="w-full h-8 rounded-md bg-surface-2 border border-white/[0.1] px-2.5 text-xs text-zinc-100 cursor-pointer"
                  >
                    {COMMON_LAYOUT_CODES.map((code) => (
                      <option key={code} value={code}>
                        {t.accountExtras.keyboardLayouts[code]}
                      </option>
                    ))}
                    {!COMMON_LAYOUT_CODES.includes(
                      localization.keyboard_layout as (typeof COMMON_LAYOUT_CODES)[number],
                    ) && (
                      <option value="__custom__">
                        {localization.keyboard_layout}
                      </option>
                    )}
                  </select>
                </FormField>

                <FormField
                  htmlFor="gfl-input-keyboard-variant"
                  label={t.step2.keyboardVariant}
                  error={visibleFieldError("localization.keyboard_variant")}
                >
                  <input
                    id="gfl-input-keyboard-variant"
                    type="text"
                    value={localization.keyboard_variant ?? ""}
                    placeholder="intl / nodeadkeys"
                    onChange={(e) =>
                      setLocalization({
                        keyboard_variant: e.target.value || null,
                      })
                    }
                    onBlur={() =>
                      markFieldTouched("localization.keyboard_variant")
                    }
                    className="w-full h-8 rounded-md bg-surface-2 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
                  />
                </FormField>
              </div>

              <div className="pt-2.5 border-t border-white/[0.06] space-y-2">
                <FormField
                  htmlFor="gfl-input-ssh-keys"
                  label={t.accountExtras.sshKeysLabel}
                  error={visibleFieldError("identity.ssh_authorized_keys")}
                >
                  <textarea
                    id="gfl-input-ssh-keys"
                    rows={2}
                    value={sshKeysInput}
                    placeholder={t.accountExtras.sshKeysPlaceholder}
                    onChange={(e) => setSshKeysInput(e.target.value)}
                    onBlur={() =>
                      markFieldTouched("identity.ssh_authorized_keys")
                    }
                    className="w-full rounded-md bg-surface-2 border border-white/[0.1] p-2.5 text-xs font-mono text-zinc-100 select-text"
                  />
                </FormField>
                <p className="text-[11px] text-zinc-400">
                  {t.accountExtras.sshKeysHint}
                </p>

                <div className="flex flex-wrap items-start justify-between gap-2 pt-0.5">
                  <button
                    type="button"
                    role="checkbox"
                    aria-checked={enableSshServer}
                    onClick={() => setEnableSshServer(!enableSshServer)}
                    className="text-left inline-flex items-start gap-2 text-xs text-zinc-200 cursor-pointer"
                  >
                    <span
                      className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border transition shrink-0 ${
                        enableSshServer
                          ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                          : "bg-surface-2 border-zinc-600 text-transparent"
                      }`}
                    >
                      <Check className="w-3 h-3 stroke-[2.75]" />
                    </span>
                    <span className="leading-snug">
                      {t.accountExtras.sshServerToggle}
                    </span>
                  </button>

                  {enableSshServer && sshKeyCount > 0 && (
                    <span className="inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 shrink-0">
                      <ShieldCheck className="w-3 h-3" />
                      <span>{t.accountExtras.sshKeyOnlyBadge}</span>
                    </span>
                  )}
                </div>
              </div>
            </div>
          )}
        </div>

        <button
          type="button"
          role="checkbox"
          aria-checked={autoLogin}
          disabled={autoLoginLocked}
          onClick={() => setAutoLogin(!autoLogin)}
          className="text-left inline-flex items-start gap-2 text-xs text-zinc-300 disabled:opacity-40 cursor-pointer"
        >
          <span
            className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border transition shrink-0 ${
              autoLogin
                ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                : "bg-surface-3 border-zinc-600 text-transparent"
            }`}
          >
            <Check className="w-3 h-3 stroke-[2.75]" />
          </span>
          <span className="leading-snug">{t.step2.autoLogin}</span>
        </button>
      </section>
    </fieldset>
  );
}

function FormField({
  htmlFor,
  label,
  hint,
  error,
  children,
}: {
  htmlFor: string;
  label: string;
  hint?: string;
  error?: string;
  children: ReactNode;
}) {
  return (
    <div className="space-y-1">
      <label
        htmlFor={htmlFor}
        className="block text-xs font-medium text-zinc-300"
      >
        {label}
      </label>
      {children}
      {error ? (
        <p className="text-xs text-rose-400">{error}</p>
      ) : (
        hint && <p className="text-[11px] text-zinc-400">{hint}</p>
      )}
    </div>
  );
}
