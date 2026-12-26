import { useState } from "react";
import {
  AlertTriangle,
  Check,
  Eye,
  EyeOff,
  ShieldAlert,
  ShieldCheck,
  TerminalSquare,
  UserCheck,
  Wifi,
} from "lucide-react";
import { parseSshAuthorizedKeysInput } from "../lib/validation";
import {
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import type { WifiSecurity } from "../types/gfl";
import { DownloadNetworkCard } from "./shared/DownloadNetworkCard";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { Field, SelectInput, TextArea, TextInput } from "./ui/Field";

export function PanelAccount() {
  const { isTauri, uiLang, t, hostInfo, hostPreflight } = useEnvironment();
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
    wifi,
    setWifi,
    markFieldTouched,
    visibleFieldError,
  } = useIntentConfig();
  const {
    wifiImporting,
    wifiNote,
    setWifiNote,
    importWindowsWifi,
  } = useDiagnostics();

  const hasAdvancedError = Boolean(
    visibleFieldError("identity.username") ||
      visibleFieldError("identity.hostname") ||
      visibleFieldError("identity.ssh_authorized_keys"),
  );

  const [showAdvanced, setShowAdvanced] = useState(
    () =>
      usernameTouched ||
      hostnameTouched ||
      Boolean(sshKeysInput.trim()) ||
      enableSshServer,
  );
  const [showPassword, setShowPassword] = useState(false);
  const [showWifiPass, setShowWifiPass] = useState(false);
  const [draftWifiSecurity, setDraftWifiSecurity] =
    useState<WifiSecurity>("wpa_psk");

  const effectiveAdvancedOpen = showAdvanced || hasAdvancedError;
  const trimmedDisplayName = displayName.trim();
  const showNonAsciiUsernameAlert =
    trimmedDisplayName.length > 0 &&
    !/^linuxuser$/i.test(trimmedDisplayName) &&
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
              {hostname || t.v05.account.hostnamePlaceholder}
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

      {/* Pure Download Mirrors, Speedtest, GitHub Mirror & Manual Proxy Card */}
      <DownloadNetworkCard isTauri={isTauri} compact />
    </fieldset>
  );
}
