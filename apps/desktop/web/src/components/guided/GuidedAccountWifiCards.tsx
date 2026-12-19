import { useEffect, useState } from "react";
import {
  AlertTriangle,
  Check,
  Eye,
  EyeOff,
  UserCheck,
  Wifi,
} from "lucide-react";
import {
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../../state/wizardStore";
import type { WifiSecurity } from "../../types/gfl";
import { Button } from "../ui/Button";
import { Disclosure } from "../ui/Disclosure";
import { Field, SelectInput, TextInput } from "../ui/Field";

export function GuidedAccountWifiCards() {
  const { t, hostInfo } = useEnvironment();
  const {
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
    autoLogin,
    setAutoLogin,
    wifi,
    setWifi,
    pendingFocusDomId,
    markFieldTouched,
    visibleFieldError,
  } = useIntentConfig();
  const { wifiImporting, wifiNote, setWifiNote, importWindowsWifi } =
    useDiagnostics();

  const [showPassword, setShowPassword] = useState(false);
  const [showWifiPass, setShowWifiPass] = useState(false);
  const [draftWifiSecurity, setDraftWifiSecurity] =
    useState<WifiSecurity>("wpa_psk");
  const [customUsernameOpen, setCustomUsernameOpen] = useState(false);
  const [wifiManualOpen, setWifiManualOpen] = useState(() =>
    Boolean(wifi?.ssid),
  );

  const hasCustomUsernameError = Boolean(
    visibleFieldError("identity.username") ||
      visibleFieldError("identity.hostname"),
  );

  useEffect(() => {
    if (!pendingFocusDomId) return;
    if (
      pendingFocusDomId === "gfl-input-username" ||
      pendingFocusDomId === "gfl-input-hostname"
    ) {
      setCustomUsernameOpen(true);
    }
    if (
      pendingFocusDomId === "gfl-input-wifi-ssid" ||
      pendingFocusDomId === "gfl-input-wifi-psk"
    ) {
      setWifiManualOpen(true);
    }
  }, [pendingFocusDomId]);

  const effectiveCustomUsernameOpen =
    customUsernameOpen || hasCustomUsernameError;
  const showNonAsciiUsernameAlert =
    /[^\x20-\x7e]/.test(displayName.trim()) &&
    username === "linuxuser" &&
    !usernameTouched;

  const passwordError = visibleFieldError("password");
  const confirmPasswordError = visibleFieldError("password.confirm");
  const isPasswordReady = [...plainPassword].length >= 4;
  const isConfirmPasswordMatched =
    isPasswordReady && confirmPassword === plainPassword;
  const autoLoginLocked =
    safetyMode === "full_wipe_unattended" && output.mode !== "linux_to_go";
  const effectiveWifiSecurity: WifiSecurity =
    wifi?.security ?? draftWifiSecurity;

  const handleImportWifi = async () => {
    const detected = await importWindowsWifi();
    if (detected?.security) {
      setDraftWifiSecurity(detected.security);
    }
  };

  return (
    <>
      {/* 1. Account Card */}
      <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-5 space-y-4">
        <div className="space-y-0.5">
          <div className="flex items-center gap-2 text-sm font-bold text-fg-primary">
            <UserCheck className="w-4 h-4 text-accent-fg shrink-0" />
            <h2>{t.guided.setupStep.accountTitle}</h2>
          </div>
          <p className="text-xs text-fg-muted pl-6">
            {t.guided.setupStep.accountHint}
          </p>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
          <Field
            htmlFor="gfl-input-display-name"
            label={t.step2.displayName}
            required
            error={visibleFieldError("identity.display_name")}
            className="sm:col-span-2"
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
            required
            error={passwordError}
            hint={
              !passwordError && !isPasswordReady
                ? t.guided.setupStep.passwordHint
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
                  placeholder="••••••••"
                  onChange={(e) => setPlainPassword(e.target.value)}
                  onBlur={() => markFieldTouched("password")}
                  className={`pr-16 ${isPasswordReady ? "border-accent-solid" : ""}`}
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

          <Field
            htmlFor="gfl-input-password-confirm"
            label={t.step2.passwordConfirm}
            required
            error={confirmPasswordError}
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
                  className={`pr-10 ${isConfirmPasswordMatched ? "border-accent-solid" : ""}`}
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
        </div>

        {showNonAsciiUsernameAlert && (
          <div
            data-testid="guided-non-ascii-notice"
            className="rounded-xl bg-warning-soft border border-warning-border px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2 text-xs"
          >
            <div className="flex items-center gap-2 text-warning-fg font-medium">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span>
                {t.guided.setupStep.nonAsciiNoticePrefix}{" "}
                <code className="font-mono font-bold px-1.5 py-0.5 rounded bg-surface-2 text-fg-primary border border-border-subtle">
                  linuxuser
                </code>
              </span>
            </div>
            <button
              type="button"
              onClick={() => {
                setCustomUsernameOpen(true);
                window.requestAnimationFrame(() => {
                  const el = document.getElementById(
                    "gfl-input-username",
                  ) as HTMLInputElement | null;
                  el?.focus();
                  el?.select();
                });
              }}
              className="font-semibold text-accent-fg hover:underline cursor-pointer"
            >
              {t.guided.setupStep.nonAsciiCustomizeLink}
            </button>
          </div>
        )}

        {effectiveCustomUsernameOpen && (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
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
          </div>
        )}

        <button
          type="button"
          role="checkbox"
          aria-checked={autoLogin}
          disabled={autoLoginLocked}
          onClick={() => setAutoLogin(!autoLogin)}
          className="gfl-touch-target text-left inline-flex items-start gap-2.5 text-xs text-fg-secondary disabled:opacity-40 cursor-pointer select-none"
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
          <span className="leading-snug">
            {t.guided.setupStep.autoLoginLabel}
          </span>
        </button>
      </section>

      {/* 2. Optional Wi-Fi Card (1-Click Sync First) */}
      <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-5 space-y-3.5">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-0.5 min-w-0">
            <div className="flex items-center gap-2 text-sm font-bold text-fg-primary">
              <Wifi className="w-4 h-4 text-accent-fg shrink-0" />
              <h2>{t.guided.setupStep.wifiTitle}</h2>
            </div>
            <p className="text-xs text-fg-muted pl-6">
              {t.guided.setupStep.wifiSubtitle}
            </p>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            {Boolean(hostInfo?.supports_wifi_import) && (
              <Button
                variant="secondary"
                size="sm"
                loading={wifiImporting}
                onClick={() => void handleImportWifi()}
                leftIcon={<Wifi className="w-3.5 h-3.5 text-accent-fg" />}
              >
                {wifiImporting
                  ? t.step2.importingWifi
                  : t.guided.setupStep.wifiSyncBtn}
              </Button>
            )}
            {wifi && (
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  setWifi(null);
                  setWifiNote(null);
                }}
              >
                {t.step2.clearWifi}
              </Button>
            )}
          </div>
        </div>

        {wifi?.ssid && (
          <div className="inline-flex items-center gap-2 px-3 py-1.5 rounded-lg bg-accent-soft border border-accent-border text-xs font-medium text-accent-fg">
            <Check className="w-3.5 h-3.5 stroke-[2.5]" />
            <span>
              {t.guided.setupStep.wifiSyncedBadge} {wifi.ssid}
            </span>
          </div>
        )}

        {wifiNote && (
          <p className="text-xs text-warning-fg bg-warning-soft border border-warning-border rounded-lg px-3 py-2">
            {wifiNote}
          </p>
        )}

        <Disclosure
          open={wifiManualOpen}
          onOpenChange={setWifiManualOpen}
          title={t.guided.setupStep.wifiManualToggle}
          className="bg-surface-well"
        >
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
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
                      onChange={(e) =>
                        setWifi({
                          ssid: wifi?.ssid ?? "",
                          psk: e.target.value || null,
                          security: effectiveWifiSecurity,
                          hidden: wifi?.hidden ?? false,
                          inherited_from_windows: false,
                        })
                      }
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
        </Disclosure>
      </section>
    </>
  );
}
