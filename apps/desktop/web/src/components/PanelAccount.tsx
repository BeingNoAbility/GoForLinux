import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Check,
  Eye,
  EyeOff,
  Gauge,
  Globe2,
  Info,
  RefreshCw,
  Rocket,
  ShieldAlert,
  ShieldCheck,
  TerminalSquare,
  UserCheck,
  Wifi,
  X,
} from "lucide-react";
import {
  CITY_TIMEZONE_PRESETS,
  COMMON_LAYOUT_CODES,
  COMMON_LOCALES,
  GITHUB_MIRROR_PRESETS,
} from "../data/localizationPresets";
import { parseSshAuthorizedKeysInput } from "../lib/validation";
import {
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import type { RegionProfile, WifiSecurity } from "../types/gfl";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { Field, SelectInput, TextArea, TextInput } from "./ui/Field";

export function PanelAccount() {
  const { isTauri, uiLang, t, hostInfo, hostPreflight } = useEnvironment();
  const {
    isBusy,
    pendingFocusDomId,
    safetyMode,
    output,
    displayName,
    setDisplayName,
    username,
    setUsername,
    usernameTouched,
    plainPassword,
    setPlainPassword,
    confirmPassword,
    setConfirmPassword,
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
    wifi,
    setWifi,
    proxy,
    setProxy,
    useMirrors,
    setUseMirrors,
    githubMirror,
    setGithubMirror,
    markFieldTouched,
    visibleFieldError,
  } = useIntentConfig();
  const {
    speedtest,
    speedtesting,
    speedtestError,
    triggerSpeedtest,
    wifiImporting,
    wifiNote,
    setWifiNote,
    importWindowsWifi,
  } = useDiagnostics();

  const hasAdvancedError = Boolean(
    visibleFieldError("identity.username") ||
      visibleFieldError("identity.hostname") ||
      visibleFieldError("identity.ssh_authorized_keys") ||
      visibleFieldError("localization.keyboard_variant"),
  );
  const hasProxyError = Boolean(
    visibleFieldError("network.proxy") ||
      visibleFieldError("network.proxy.no_proxy"),
  );
  const hasGithubMirrorError = Boolean(
    visibleFieldError("network.github_mirror"),
  );
  const pendingMirrorFocus =
    pendingFocusDomId === "gfl-input-github-mirror" ||
    pendingFocusDomId === "gfl-input-proxy-http" ||
    pendingFocusDomId === "gfl-input-no-proxy";

  const [showAdvanced, setShowAdvanced] = useState(
    () =>
      usernameTouched ||
      hostnameTouched ||
      Boolean(localization.keyboard_variant) ||
      Boolean(sshKeysInput.trim()) ||
      enableSshServer,
  );
  const [mirrorDrawerOpen, setMirrorDrawerOpen] = useState(
    () =>
      proxy.mode === "manual" ||
      Boolean(githubMirror?.trim()) ||
      pendingMirrorFocus,
  );

  useEffect(() => {
    if (pendingMirrorFocus) {
      setMirrorDrawerOpen(true);
    }
  }, [pendingMirrorFocus]);
  const [showPassword, setShowPassword] = useState(false);
  const [showWifiPass, setShowWifiPass] = useState(false);
  const [draftWifiSecurity, setDraftWifiSecurity] =
    useState<WifiSecurity>("wpa_psk");

  const isPresetTz = CITY_TIMEZONE_PRESETS.some(
    (p) => p.iana === localization.timezone,
  );
  const [customTzMode, setCustomTzMode] = useState(() => !isPresetTz);
  const [tzSearch, setTzSearch] = useState("");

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

  const effectiveAdvancedOpen = showAdvanced || hasAdvancedError;
  const effectiveMirrorOpen =
    mirrorDrawerOpen ||
    hasProxyError ||
    hasGithubMirrorError ||
    pendingMirrorFocus ||
    Boolean(speedtestError);
  const showNonAsciiUsernameAlert =
    /[^\x20-\x7e]/.test(displayName.trim()) &&
    username === "linuxuser" &&
    !usernameTouched;
  const passwordError = visibleFieldError("password");
  const confirmPasswordError = visibleFieldError("password.confirm");
  const isPasswordReady = [...plainPassword].length >= 4;
  const isConfirmPasswordMatched =
    isPasswordReady && confirmPassword === plainPassword;
  const sshKeyCount = parseSshAuthorizedKeysInput(sshKeysInput).length;
  const autoLoginLocked =
    safetyMode === "full_wipe_unattended" && output.mode !== "linux_to_go";

  const effectiveWifiSecurity: WifiSecurity =
    wifi?.security ?? draftWifiSecurity;
  const wifiHardwareAdvisory = hostPreflight?.advisories.find(
    (a) => a.code === "unsupported_wifi_chipset",
  );
  const topIsoMirror = speedtest?.iso.results.find((r) => r.reachable);

  const handleImportWifi = async () => {
    const detected = await importWindowsWifi();
    if (detected?.security) {
      setDraftWifiSecurity(detected.security);
    }
  };

  const handleClearWifi = () => {
    setWifi(null);
    setWifiNote(null);
  };

  return (
    <fieldset
      disabled={isBusy}
      className="space-y-4 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
    >
      <div>
        <h1 className="text-[17px] font-semibold text-fg-primary tracking-tight">
          {t.accountExtras.sectionTitle}
        </h1>
        <p className="text-xs text-fg-muted mt-1 leading-relaxed">
          {t.accountExtras.sectionSubtitle}
        </p>
      </div>

      {!isTauri && (
        <div className="rounded-xl bg-accent-soft border border-accent-border p-3 flex items-start gap-2.5 text-xs text-fg-secondary leading-relaxed">
          <ShieldCheck className="w-4 h-4 text-accent-fg shrink-0 mt-0.5" />
          <span>{t.accountExtras.webPrivacyNotice}</span>
        </div>
      )}

      {/* Primary Administrator Account Card (Local-Only Secrets, No Fake Prefills) */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3.5">
        <div className="flex items-center gap-2 text-[13.5px] font-semibold text-fg-primary">
          <UserCheck className="w-4 h-4 text-accent-fg shrink-0" />
          <h2>{t.step2.accountCard}</h2>
        </div>

        <div className="grid grid-cols-1 @md:grid-cols-2 gap-3.5">
          <Field
            htmlFor="gfl-input-display-name"
            label={t.step2.displayName}
            required={isTauri}
            error={visibleFieldError("identity.display_name")}
          >
            {({ inputId, describedBy, invalid }) => (
              <TextInput
                id={inputId}
                type="text"
                invalid={invalid}
                aria-describedby={describedBy}
                value={displayName}
                placeholder={t.v05.account.displayNamePlaceholder}
                onChange={(e) => setDisplayName(e.target.value)}
                onBlur={() => markFieldTouched("identity.display_name")}
              />
            )}
          </Field>

          <Field
            htmlFor="gfl-input-password"
            label={t.step2.password}
            required={isTauri}
            error={passwordError}
            hint={
              !passwordError && !isPasswordReady && isTauri
                ? t.accountExtras.passwordHint
                : undefined
            }
          >
            {({ inputId, describedBy, invalid }) => (
              <div className="relative">
                <TextInput
                  id={inputId}
                  type={showPassword ? "text" : "password"}
                  invalid={invalid}
                  aria-describedby={describedBy}
                  value={plainPassword}
                  placeholder={
                    isTauri ? "••••••••" : t.workbench.subtitles.webLocalOnly
                  }
                  onChange={(e) => setPlainPassword(e.target.value)}
                  onBlur={() => markFieldTouched("password")}
                  className={`pr-16 ${
                    isPasswordReady ? "border-accent-solid" : ""
                  }`}
                />
                <div className="absolute right-2 top-1/2 -translate-y-1/2 flex items-center gap-1">
                  {isPasswordReady && (
                    <Check
                      className="w-3.5 h-3.5 text-success-fg"
                      aria-hidden="true"
                    />
                  )}
                  <button
                    type="button"
                    onClick={() => setShowPassword((v) => !v)}
                    aria-label={
                      showPassword
                        ? t.v05.account.hidePassword
                        : t.v05.account.showPassword
                    }
                    className="p-1 rounded text-fg-muted hover:text-fg-primary cursor-pointer"
                  >
                    {showPassword ? (
                      <EyeOff className="w-3.5 h-3.5" />
                    ) : (
                      <Eye className="w-3.5 h-3.5" />
                    )}
                  </button>
                </div>
              </div>
            )}
          </Field>

          {isTauri && (
            <Field
              htmlFor="gfl-input-password-confirm"
              label={t.step2.passwordConfirm}
              required
              error={confirmPasswordError}
              className="@md:col-span-2"
            >
              {({ inputId, describedBy, invalid }) => (
                <div className="relative">
                  <TextInput
                    id={inputId}
                    type={showPassword ? "text" : "password"}
                    invalid={invalid}
                    aria-describedby={describedBy}
                    value={confirmPassword}
                    placeholder="••••••••"
                    onChange={(e) => setConfirmPassword(e.target.value)}
                    onBlur={() => markFieldTouched("password.confirm")}
                    className={`pr-10 ${
                      isConfirmPasswordMatched ? "border-accent-solid" : ""
                    }`}
                  />
                  {isConfirmPasswordMatched && (
                    <div className="absolute right-2.5 top-1/2 -translate-y-1/2 pointer-events-none">
                      <Check
                        className="w-3.5 h-3.5 text-success-fg"
                        aria-hidden="true"
                      />
                    </div>
                  )}
                </div>
              )}
            </Field>
          )}
        </div>

        {showNonAsciiUsernameAlert && (
          <div className="rounded-lg bg-warning-soft border border-warning-border p-3 flex flex-col @md:flex-row @md:items-center justify-between gap-2.5 text-xs">
            <div className="flex items-start gap-2 min-w-0">
              <AlertTriangle className="w-4 h-4 text-warning-fg shrink-0 mt-0.5" />
              <div className="space-y-0.5 min-w-0">
                <div className="font-semibold text-warning-fg">
                  {t.accountExtras.nonAsciiUsernameAlertTitle}
                </div>
                <p className="text-fg-secondary leading-relaxed">
                  {t.accountExtras.nonAsciiUsernameAlertBody}
                </p>
              </div>
            </div>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => {
                setShowAdvanced(true);
                window.requestAnimationFrame(() => {
                  const el = document.getElementById(
                    "gfl-input-username",
                  ) as HTMLInputElement | null;
                  el?.focus();
                  el?.select();
                });
              }}
              className="shrink-0"
            >
              {t.accountExtras.nonAsciiUsernameCustomizeBtn}
            </Button>
          </div>
        )}

        <Disclosure
          open={effectiveAdvancedOpen}
          onOpenChange={setShowAdvanced}
          title={t.accountExtras.derivedSummaryLabel}
          summary={
            <span className="font-mono">
              {username || t.v05.account.usernamePlaceholder}@
              {hostname || t.v05.account.hostnamePlaceholder} ·{" "}
              {localization.keyboard_layout.toUpperCase()}
              {localization.keyboard_variant
                ? ` (${localization.keyboard_variant})`
                : ""}
            </span>
          }
          badge={
            (sshKeyCount > 0 || enableSshServer) && (
              <span className="inline-flex items-center gap-1 font-mono text-[10.5px] px-1.5 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
                <TerminalSquare className="w-3 h-3" />
                SSH{sshKeyCount > 0 ? ` (${sshKeyCount})` : ""}
              </span>
            )
          }
          className="bg-surface-well"
        >
          <div className="grid grid-cols-1 @md:grid-cols-2 gap-3">
            <Field
              htmlFor="gfl-input-username"
              label={t.step2.username}
              error={visibleFieldError("identity.username")}
            >
              {({ inputId, describedBy, invalid }) => (
                <TextInput
                  id={inputId}
                  type="text"
                  invalid={invalid}
                  aria-describedby={describedBy}
                  value={username}
                  placeholder={t.v05.account.usernamePlaceholder}
                  onChange={(e) => setUsername(e.target.value.toLowerCase())}
                  onBlur={() => markFieldTouched("identity.username")}
                  className="font-mono text-xs"
                />
              )}
            </Field>

            <Field
              htmlFor="gfl-input-hostname"
              label={t.step2.hostname}
              error={visibleFieldError("identity.hostname")}
            >
              {({ inputId, describedBy, invalid }) => (
                <TextInput
                  id={inputId}
                  type="text"
                  invalid={invalid}
                  aria-describedby={describedBy}
                  value={hostname}
                  placeholder={t.v05.account.hostnamePlaceholder}
                  onChange={(e) => setHostname(e.target.value)}
                  onBlur={() => markFieldTouched("identity.hostname")}
                  className="font-mono text-xs"
                />
              )}
            </Field>

            <Field htmlFor="gfl-select-keyboard" label={t.step2.keyboard}>
              {({ inputId }) => (
                <SelectInput
                  id={inputId}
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
                  className="text-xs"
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
                </SelectInput>
              )}
            </Field>

            <Field
              htmlFor="gfl-input-keyboard-variant"
              label={t.step2.keyboardVariant}
              error={visibleFieldError("localization.keyboard_variant")}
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
                    setLocalization({
                      keyboard_variant: e.target.value || null,
                    })
                  }
                  onBlur={() =>
                    markFieldTouched("localization.keyboard_variant")
                  }
                  className="font-mono text-xs"
                />
              )}
            </Field>
          </div>

          <div className="pt-2.5 border-t border-border-subtle space-y-2.5">
            <Field
              htmlFor="gfl-input-ssh-keys"
              label={t.accountExtras.sshKeysLabel}
              error={visibleFieldError("identity.ssh_authorized_keys")}
              hint={t.accountExtras.sshKeysHint}
            >
              {({ inputId, describedBy, invalid }) => (
                <TextArea
                  id={inputId}
                  rows={2}
                  invalid={invalid}
                  aria-describedby={describedBy}
                  value={sshKeysInput}
                  placeholder={t.accountExtras.sshKeysPlaceholder}
                  onChange={(e) => setSshKeysInput(e.target.value)}
                  onBlur={() =>
                    markFieldTouched("identity.ssh_authorized_keys")
                  }
                  className="font-mono text-xs"
                />
              )}
            </Field>

            <div className="flex flex-wrap items-start justify-between gap-2">
              <button
                type="button"
                role="checkbox"
                aria-checked={enableSshServer}
                onClick={() => setEnableSshServer(!enableSshServer)}
                className="gfl-touch-target text-left inline-flex items-start gap-2 text-xs text-fg-secondary cursor-pointer select-none"
              >
                <span
                  className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border transition shrink-0 ${
                    enableSshServer
                      ? "bg-accent-solid border-accent-solid text-accent-on"
                      : "bg-surface-2 border-border-control text-transparent"
                  }`}
                >
                  <Check className="w-3 h-3 stroke-[2.75]" />
                </span>
                <span className="leading-snug">
                  {t.accountExtras.sshServerToggle}
                </span>
              </button>

              {enableSshServer && sshKeyCount > 0 && (
                <span className="inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border shrink-0">
                  <ShieldCheck className="w-3 h-3" />
                  <span>{t.accountExtras.sshKeyOnlyBadge}</span>
                </span>
              )}
            </div>
          </div>
        </Disclosure>

        <button
          type="button"
          role="checkbox"
          aria-checked={autoLogin}
          disabled={autoLoginLocked}
          onClick={() => setAutoLogin(!autoLogin)}
          className="gfl-touch-target text-left inline-flex items-start gap-2 text-xs text-fg-secondary disabled:opacity-40 cursor-pointer select-none"
        >
          <span
            className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border transition shrink-0 ${
              autoLogin
                ? "bg-accent-solid border-accent-solid text-accent-on"
                : "bg-surface-well border-border-control text-transparent"
            }`}
          >
            <Check className="w-3 h-3 stroke-[2.75]" />
          </span>
          <span className="leading-snug">{t.step2.autoLogin}</span>
        </button>
      </section>

      {/* Pre-Seeded Wi-Fi Card (Desktop Only, 1-Click Import Prominent) */}
      {isTauri && (
        <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-[13.5px] font-semibold text-fg-primary">
              <Wifi className="w-4 h-4 text-accent-fg shrink-0" />
              <h2>{t.step2.wifiCard}</h2>
            </div>

            <div className="flex items-center gap-2">
              {Boolean(hostInfo?.supports_wifi_import) && (
                <Button
                  variant="primary"
                  size="sm"
                  loading={wifiImporting}
                  onClick={() => void handleImportWifi()}
                >
                  {wifiImporting ? t.step2.importingWifi : t.step2.importWifi}
                </Button>
              )}
              {wifi && (
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={handleClearWifi}
                >
                  {t.step2.clearWifi}
                </Button>
              )}
            </div>
          </div>

          <p className="text-xs text-fg-muted leading-relaxed">
            {t.step2.wifiDesc}
          </p>

          {wifiHardwareAdvisory && (
            <div className="rounded-lg bg-warning-soft border border-warning-border p-3 flex items-start gap-2.5 text-xs text-warning-fg">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <div className="space-y-0.5">
                <div className="font-semibold">
                  {uiLang === "en" && wifiHardwareAdvisory.title
                    ? wifiHardwareAdvisory.title
                    : t.preflight.advisoryCopy.unsupported_wifi_chipset.title}
                </div>
                <p className="text-fg-secondary leading-relaxed">
                  {uiLang === "en" && wifiHardwareAdvisory.detail
                    ? wifiHardwareAdvisory.detail
                    : t.preflight.advisoryCopy.unsupported_wifi_chipset.detail}
                </p>
              </div>
            </div>
          )}

          {wifiNote && (
            <p className="text-xs text-warning-fg bg-warning-soft border border-warning-border rounded-lg px-3 py-2">
              {wifiNote}
            </p>
          )}

          <div className="grid grid-cols-1 @lg:grid-cols-3 gap-3">
            <Field
              htmlFor="gfl-input-wifi-ssid"
              label={t.step2.ssid}
              error={visibleFieldError("network.wifi.ssid")}
            >
              {({ inputId, describedBy, invalid }) => (
                <TextInput
                  id={inputId}
                  type="text"
                  invalid={invalid}
                  aria-describedby={describedBy}
                  value={wifi?.ssid ?? ""}
                  placeholder="Home-5G"
                  onChange={(e) => {
                    const val = e.target.value;
                    if (!val && !wifi?.psk) {
                      setWifi(null);
                    } else {
                      setWifi({
                        ssid: val,
                        psk:
                          effectiveWifiSecurity === "open"
                            ? null
                            : (wifi?.psk ?? null),
                        security: effectiveWifiSecurity,
                        hidden: wifi?.hidden ?? false,
                        inherited_from_windows: false,
                      });
                    }
                  }}
                  onBlur={() => markFieldTouched("network.wifi.ssid")}
                />
              )}
            </Field>

            <Field htmlFor="gfl-select-wifi-sec" label={t.step2.wifiSecurity}>
              {({ inputId }) => (
                <SelectInput
                  id={inputId}
                  value={effectiveWifiSecurity}
                  onChange={(e) => {
                    const nextSec = e.target.value as WifiSecurity;
                    setDraftWifiSecurity(nextSec);
                    if (wifi) {
                      setWifi({
                        ...wifi,
                        security: nextSec,
                        psk: nextSec === "open" ? null : wifi.psk,
                        inherited_from_windows: false,
                      });
                    }
                  }}
                >
                  <option value="wpa_psk">
                    {t.step2.wifiSecOptions.wpa_psk}
                  </option>
                  <option value="wpa3_sae">
                    {t.step2.wifiSecOptions.wpa3_sae}
                  </option>
                  <option value="open">{t.step2.wifiSecOptions.open}</option>
                </SelectInput>
              )}
            </Field>

            {effectiveWifiSecurity !== "open" && (
              <Field
                htmlFor="gfl-input-wifi-psk"
                label={t.step2.wifiPsk}
                error={visibleFieldError("network.wifi.psk")}
              >
                {({ inputId, describedBy, invalid }) => (
                  <div className="relative">
                    <TextInput
                      id={inputId}
                      type={showWifiPass ? "text" : "password"}
                      invalid={invalid}
                      aria-describedby={describedBy}
                      value={wifi?.psk ?? ""}
                      placeholder="••••••••"
                      onChange={(e) => {
                        const val = e.target.value;
                        setWifi({
                          ssid: wifi?.ssid ?? "",
                          psk: val || null,
                          security: effectiveWifiSecurity,
                          hidden: wifi?.hidden ?? false,
                          inherited_from_windows: false,
                        });
                      }}
                      onBlur={() => markFieldTouched("network.wifi.psk")}
                      className="pr-9"
                    />
                    <button
                      type="button"
                      onClick={() => setShowWifiPass((v) => !v)}
                      aria-label={
                        showWifiPass
                          ? t.v05.account.hidePassword
                          : t.v05.account.showPassword
                      }
                      className="absolute right-2 top-1/2 -translate-y-1/2 p-1 rounded text-fg-muted hover:text-fg-primary cursor-pointer"
                    >
                      {showWifiPass ? (
                        <EyeOff className="w-3.5 h-3.5" />
                      ) : (
                        <Eye className="w-3.5 h-3.5" />
                      )}
                    </button>
                  </div>
                )}
              </Field>
            )}
          </div>

          {wifi && (
            <div className="space-y-2.5 pt-1">
              <button
                type="button"
                role="checkbox"
                aria-checked={wifi.hidden}
                onClick={() => setWifi({ ...wifi, hidden: !wifi.hidden })}
                className="gfl-touch-target inline-flex items-center gap-2 text-xs text-fg-secondary cursor-pointer select-none"
              >
                <span
                  className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                    wifi.hidden
                      ? "bg-accent-solid border-accent-solid text-accent-on"
                      : "bg-surface-well border-border-control text-transparent"
                  }`}
                >
                  <Check className="w-3 h-3 stroke-[2.75]" />
                </span>
                <span>{t.step2.wifiHidden}</span>
              </button>

              <div className="flex items-start gap-2 rounded-lg bg-warning-soft border border-warning-border p-2.5 text-xs text-warning-fg">
                <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5" />
                <span>{t.step2.wifiUsbNote}</span>
              </div>
            </div>
          )}
        </section>
      )}

      {/* Region, Language, Searchable City/Timezone & Compact Inline Mirror Summary */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3.5">
        <div className="space-y-0.5">
          <div className="flex items-center gap-2 text-[13.5px] font-semibold text-fg-primary">
            <Globe2 className="w-4 h-4 text-accent-fg shrink-0" />
            <h2>{t.accountExtras.regionCardTitle}</h2>
          </div>
          <p className="text-xs text-fg-muted">
            {t.accountExtras.regionSwitchDesc}
          </p>
        </div>

        {regionPrunedNotice.length > 0 && (
          <div className="rounded-lg bg-warning-soft border border-warning-border px-3 py-2 flex items-center justify-between gap-2 text-xs text-warning-fg">
            <span className="inline-flex items-start gap-1.5">
              <Info className="w-3.5 h-3.5 shrink-0 mt-0.5" />
              <span>
                {t.accountExtras.regionPrunedNotice}
                <strong className="text-fg-primary">
                  {regionPrunedNotice.join(", ")}
                </strong>
              </span>
            </span>
            <button
              type="button"
              onClick={dismissRegionPrunedNotice}
              aria-label={t.recipes.bannerDismiss}
              className="p-0.5 rounded text-fg-muted hover:text-fg-primary cursor-pointer shrink-0"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        <div className="grid grid-cols-1 @md:grid-cols-2 gap-3">
          <Field htmlFor="gfl-select-region" label={t.regionLabel}>
            {({ inputId }) => (
              <SelectInput
                id={inputId}
                value={localization.region_profile}
                onChange={(e) => switchRegion(e.target.value as RegionProfile)}
              >
                <option value="global">{t.regions.global}</option>
                <option value="cn">{t.regions.cn}</option>
                <option value="jp">{t.regions.jp}</option>
                <option value="kr">{t.regions.kr}</option>
              </SelectInput>
            )}
          </Field>

          <Field htmlFor="gfl-select-locale" label={t.step2.locale}>
            {({ inputId }) => (
              <SelectInput
                id={inputId}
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
              >
                {COMMON_LOCALES.map((l) => (
                  <option key={l.value} value={l.value}>
                    {l.label}
                  </option>
                ))}
                {!COMMON_LOCALES.some(
                  (l) => l.value === localization.locale,
                ) && <option value="__custom__">{localization.locale}</option>}
              </SelectInput>
            )}
          </Field>
        </div>

        {/* Searchable City / Timezone Selector with Custom IANA Fallback */}
        <Field
          htmlFor="gfl-input-timezone"
          label={t.v05.account.timezoneLabel}
          error={visibleFieldError("localization.timezone")}
        >
          {({ inputId, describedBy, invalid }) => (
            <div className="space-y-2">
              {!customTzMode ? (
                <div className="grid grid-cols-1 @md:grid-cols-2 gap-2">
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
                    value={
                      CITY_TIMEZONE_PRESETS.some(
                        (p) => p.iana === localization.timezone,
                      )
                        ? localization.timezone
                        : "__custom__"
                    }
                    onChange={(e) => {
                      if (e.target.value === "__custom__") {
                        setCustomTzMode(true);
                      } else {
                        setLocalization({ timezone: e.target.value });
                      }
                    }}
                    className="text-xs"
                  >
                    {filteredTimezones.map((tz) => (
                      <option key={tz.iana} value={tz.iana}>
                        {tz.label}
                      </option>
                    ))}
                    {!filteredTimezones.some(
                      (tz) => tz.iana === localization.timezone,
                    ) &&
                      CITY_TIMEZONE_PRESETS.some(
                        (tz) => tz.iana === localization.timezone,
                      ) && (
                        <option value={localization.timezone}>
                          {localization.timezone}
                        </option>
                      )}
                    <option value="__custom__">
                      {t.v05.account.timezoneCustomOption}
                    </option>
                  </SelectInput>
                </div>
              ) : (
                <div className="flex flex-col @sm:flex-row gap-2">
                  <TextInput
                    id={inputId}
                    type="text"
                    invalid={invalid}
                    aria-describedby={describedBy}
                    value={localization.timezone}
                    placeholder="Asia/Shanghai"
                    onChange={(e) =>
                      setLocalization({ timezone: e.target.value })
                    }
                    onBlur={() => markFieldTouched("localization.timezone")}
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

        {/* Master Mirror Toggle — visible directly under Region / Language / Timezone */}
        <div className="rounded-md bg-surface-well border border-border-subtle p-3 space-y-1.5">
          <button
            id="gfl-toggle-use-mirrors"
            type="button"
            role="checkbox"
            aria-checked={useMirrors}
            onClick={() => setUseMirrors(!useMirrors)}
            className="gfl-touch-target w-full text-left inline-flex items-start gap-2.5 text-xs cursor-pointer select-none"
          >
            <span
              className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border transition shrink-0 ${
                useMirrors
                  ? "bg-accent-solid border-accent-solid text-accent-on"
                  : "bg-surface-2 border-border-control text-transparent"
              }`}
            >
              <Check className="w-3 h-3 stroke-[2.75]" />
            </span>
            <span className="space-y-0.5 min-w-0">
              <span className="block font-semibold text-fg-primary leading-snug">
                {t.accountExtras.useMirrorsToggle}
              </span>
              <span className="block text-fg-muted leading-relaxed">
                {t.accountExtras.useMirrorsDesc}
              </span>
            </span>
          </button>
        </div>

        {/* Compact 1-Line Mirror Auto-Rank Summary + Collapsible Mirror Pool, GitHub Mirror & Proxy */}
        <Disclosure
          open={effectiveMirrorOpen}
          onOpenChange={setMirrorDrawerOpen}
          title={
            <span className="inline-flex items-center gap-2">
              <Gauge className="w-3.5 h-3.5 text-accent-fg shrink-0" />
              <span>{t.v05.account.mirrorProxyTitle}</span>
            </span>
          }
          summary={
            !useMirrors
              ? t.accountExtras.useMirrorsOffSummary
              : topIsoMirror
                ? `${t.v05.account.mirrorSummaryPrefix} ${topIsoMirror.name}${typeof topIsoMirror.ttfb_ms === "number" ? ` (${topIsoMirror.ttfb_ms} ms)` : ""}`
                : t.workbench.subtitles.mirrorDefault
          }
          className="bg-surface-well"
        >
          {!useMirrors ? (
            <div className="rounded-lg bg-surface-2 border border-border-subtle px-3 py-2.5 flex items-start gap-2 text-xs text-fg-secondary leading-relaxed">
              <Info className="w-4 h-4 text-accent-fg shrink-0 mt-0.5" />
              <span>{t.accountExtras.useMirrorsOffNote}</span>
            </div>
          ) : (
            <>
              <div className="flex flex-wrap items-center justify-between gap-2">
                <p className="text-xs text-fg-muted">{t.step2.mirrorDesc}</p>
                {isTauri && (
                  <Button
                    variant="secondary"
                    size="sm"
                    loading={speedtesting}
                    onClick={() => void triggerSpeedtest()}
                    leftIcon={
                      !speedtesting ? (
                        <RefreshCw className="w-3.5 h-3.5 text-accent-fg" />
                      ) : undefined
                    }
                  >
                    {speedtesting
                      ? t.step2.testingMirrors
                      : t.step2.runSpeedtest}
                  </Button>
                )}
              </div>

              {speedtestError && (
                <p className="text-xs text-danger-fg bg-danger-soft border border-danger-border rounded-lg px-3 py-2">
                  {speedtestError}
                </p>
              )}

              {speedtest && (
                <div className="rounded-md bg-surface-2 border border-border-subtle divide-y divide-border-subtle text-xs">
                  {(
                    [
                      [t.step2.poolIso, speedtest.iso],
                      [t.step2.poolPkg, speedtest.pkg],
                      [t.step2.poolFlathub, speedtest.flathub],
                      ...(speedtest.rpmfusion
                        ? [[t.step2.poolRpmfusion, speedtest.rpmfusion] as const]
                        : []),
                    ] as const
                  ).map(([label, report]) => {
                    const top = report.results.find((r) => r.reachable);
                    const hasRealTelemetry =
                      typeof top?.ttfb_ms === "number" ||
                      typeof top?.throughput_kbps === "number";
                    const mbps = top?.throughput_kbps
                      ? `${(top.throughput_kbps / 1024).toFixed(1)} MB/s`
                      : null;
                    return (
                      <div
                        key={report.pool_id}
                        className="px-3 py-2 flex flex-col @md:flex-row @md:items-center justify-between gap-1.5"
                      >
                        <span className="text-fg-muted font-medium shrink-0">
                          {label}
                        </span>
                        {top ? (
                          <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                            <span className="text-accent-fg font-medium shrink-0">
                              {hasRealTelemetry
                                ? t.step2.fastestMirror
                                : t.networkExtras.mirrorPoolPreviewBadge}
                            </span>
                            <span className="text-fg-primary font-medium break-words">
                              {top.name}
                            </span>
                            {hasRealTelemetry && (
                              <span className="font-mono tabular-nums text-[11px] text-fg-muted bg-surface-well px-1.5 py-0.5 rounded border border-border-subtle shrink-0">
                                {top.ttfb_ms ?? "-"} ms
                                {mbps ? ` · ${mbps}` : ""}
                              </span>
                            )}
                          </div>
                        ) : (
                          <span className="text-warning-fg font-mono text-[11px]">
                            {t.step2.officialFallback}
                          </span>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </>
          )}

          {isTauri && (
            <div className="pt-2.5 border-t border-border-subtle space-y-2.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-fg-primary">
                  <Rocket className="w-3.5 h-3.5 text-accent-fg shrink-0" />
                  <span>{t.accountExtras.githubMirrorTitle}</span>
                </div>
                <span className="inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
                  <ShieldCheck className="w-3 h-3 shrink-0" />
                  <span>{t.accountExtras.githubMirrorTrustBadge}</span>
                </span>
              </div>
              <p className="text-xs text-fg-muted leading-relaxed">
                {t.accountExtras.githubMirrorDesc}
              </p>

              <div className="flex flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => setGithubMirror(null)}
                  className={`gfl-touch-target px-2.5 py-1 rounded-md border text-[11.5px] font-medium transition cursor-pointer ${
                    !githubMirror?.trim()
                      ? "bg-accent-soft border-accent-solid text-accent-fg"
                      : "bg-surface-2 hover:bg-surface-hover border-border-subtle text-fg-secondary"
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
                      onClick={() => setGithubMirror(preset)}
                      className={`gfl-touch-target px-2.5 py-1 rounded-md border font-mono text-[11px] transition cursor-pointer ${
                        active
                          ? "bg-accent-soft border-accent-solid text-accent-fg"
                          : "bg-surface-2 hover:bg-surface-hover border-border-subtle text-fg-secondary"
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
                error={visibleFieldError("network.github_mirror")}
              >
                {({ inputId, describedBy, invalid }) => (
                  <TextInput
                    id={inputId}
                    type="url"
                    invalid={invalid}
                    aria-describedby={describedBy}
                    value={githubMirror ?? ""}
                    placeholder={t.accountExtras.githubMirrorPlaceholder}
                    onChange={(e) => setGithubMirror(e.target.value || null)}
                    onBlur={() => markFieldTouched("network.github_mirror")}
                    className="font-mono text-xs"
                  />
                )}
              </Field>
            </div>
          )}

          {isTauri && (
            <div className="pt-2 border-t border-border-subtle space-y-3">
              <button
                type="button"
                role="checkbox"
                aria-checked={proxy.mode === "manual"}
                onClick={() =>
                  setProxy({
                    mode: proxy.mode === "manual" ? "none" : "manual",
                  })
                }
                className="gfl-touch-target text-left inline-flex items-start gap-2 text-xs font-medium text-fg-primary cursor-pointer select-none"
              >
                <span
                  className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                    proxy.mode === "manual"
                      ? "bg-accent-solid border-accent-solid text-accent-on"
                      : "bg-surface-2 border-border-control text-transparent"
                  }`}
                >
                  <Check className="w-3 h-3 stroke-[2.75]" />
                </span>
                <span className="leading-snug">{t.step2.proxyToggle}</span>
              </button>

              {proxy.mode === "manual" && (
                <div className="grid grid-cols-1 @lg:grid-cols-3 gap-3">
                  <Field
                    htmlFor="gfl-input-proxy-http"
                    label={t.step2.proxyHttp}
                    error={visibleFieldError("network.proxy")}
                  >
                    {({ inputId, describedBy, invalid }) => (
                      <TextInput
                        id={inputId}
                        type="text"
                        invalid={invalid}
                        aria-describedby={describedBy}
                        value={proxy.http_url ?? ""}
                        placeholder="http://192.168.1.2:7890"
                        onChange={(e) =>
                          setProxy({ http_url: e.target.value || null })
                        }
                        onBlur={() => markFieldTouched("network.proxy")}
                        className="font-mono text-xs"
                      />
                    )}
                  </Field>

                  <Field
                    htmlFor="gfl-input-proxy-https"
                    label={t.step2.proxyHttps}
                  >
                    {({ inputId }) => (
                      <TextInput
                        id={inputId}
                        type="text"
                        value={proxy.https_url ?? ""}
                        placeholder="http://192.168.1.2:7890"
                        onChange={(e) =>
                          setProxy({ https_url: e.target.value || null })
                        }
                        onBlur={() => markFieldTouched("network.proxy")}
                        className="font-mono text-xs"
                      />
                    )}
                  </Field>

                  <Field
                    htmlFor="gfl-input-no-proxy"
                    label={t.step2.noProxy}
                    error={visibleFieldError("network.proxy.no_proxy")}
                  >
                    {({ inputId, describedBy, invalid }) => (
                      <TextInput
                        id={inputId}
                        type="text"
                        invalid={invalid}
                        aria-describedby={describedBy}
                        value={proxy.no_proxy}
                        placeholder="localhost,127.0.0.1,::1"
                        onChange={(e) =>
                          setProxy({ no_proxy: e.target.value })
                        }
                        onBlur={() =>
                          markFieldTouched("network.proxy.no_proxy")
                        }
                        className="font-mono text-xs"
                      />
                    )}
                  </Field>
                </div>
              )}
            </div>
          )}
        </Disclosure>
      </section>
    </fieldset>
  );
}
