import { useId, useState, type ReactNode } from "react";
import {
  Gauge,
  Globe,
  KeyRound,
  RefreshCw,
  ShieldAlert,
  UserCheck,
  Wifi,
} from "lucide-react";
import { gflApi } from "../lib/ipc";
import { useWizard } from "../state/wizardStore";
import type { WifiSecurity } from "../types/gfl";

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

const COMMON_LAYOUTS = [
  { value: "us", label: "US (QWERTY)" },
  { value: "gb", label: "UK (QWERTY)" },
  { value: "de", label: "German (QWERTZ)" },
  { value: "fr", label: "French (AZERTY)" },
  { value: "es", label: "Spanish" },
  { value: "br", label: "Brazilian ABNT2" },
  { value: "jp", label: "Japanese (JIS)" },
  { value: "kr", label: "Korean" },
];

export function StepSetup() {
  const {
    t,
    safetyMode,
    displayName,
    setDisplayName,
    username,
    setUsername,
    plainPassword,
    setPlainPassword,
    hostname,
    setHostname,
    autoLogin,
    setAutoLogin,
    localization,
    setLocalization,
    wifi,
    setWifi,
    proxy,
    setProxy,
    speedtest,
    speedtesting,
    speedtestError,
    triggerSpeedtest,
    fieldErrors,
    clearFieldError,
  } = useWizard();

  const idPrefix = useId();
  const [importingWifi, setImportingWifi] = useState(false);
  const [wifiNote, setWifiNote] = useState<string | null>(null);
  const [draftWifiSecurity, setDraftWifiSecurity] =
    useState<WifiSecurity>("wpa_psk");

  const effectiveWifiSecurity: WifiSecurity =
    wifi?.security ?? draftWifiSecurity;

  const handleImportWifi = async () => {
    setImportingWifi(true);
    setWifiNote(null);
    try {
      const detected = await gflApi.readCurrentWifi();
      if (detected) {
        setWifi(detected);
        if (detected.security) {
          setDraftWifiSecurity(detected.security);
        }
        clearFieldError("network.wifi.ssid");
        clearFieldError("network.wifi.psk");
      } else {
        setWifiNote(t.step2.noActiveWifi);
      }
    } catch (e: unknown) {
      setWifiNote(e instanceof Error ? e.message : String(e));
    } finally {
      setImportingWifi(false);
    }
  };

  const handleClearWifi = () => {
    setWifi(null);
    setWifiNote(null);
    clearFieldError("network.wifi.ssid");
    clearFieldError("network.wifi.psk");
  };

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-bold text-white tracking-tight">
          {t.step2.title}
        </h1>
        <p className="text-sm text-slate-400 mt-1">{t.step2.subtitle}</p>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-2 gap-5">
        {/* Account Card */}
        <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-4">
          <div className="flex items-center gap-2 text-sm font-semibold text-white">
            <UserCheck className="w-4 h-4 text-emerald-400" />
            <h2>{t.step2.accountCard}</h2>
          </div>

          <div className="space-y-3">
            <Field
              htmlFor={`${idPrefix}-display-name`}
              label={t.step2.displayName}
              error={fieldErrors["identity.display_name"]}
            >
              <input
                id={`${idPrefix}-display-name`}
                type="text"
                value={displayName}
                onChange={(e) => {
                  setDisplayName(e.target.value);
                  clearFieldError("identity.display_name");
                }}
                className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs text-white focus:outline-none focus:border-emerald-500"
              />
            </Field>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <Field
                htmlFor={`${idPrefix}-username`}
                label={t.step2.username}
                error={fieldErrors["identity.username"]}
              >
                <input
                  id={`${idPrefix}-username`}
                  type="text"
                  value={username}
                  onChange={(e) => {
                    setUsername(e.target.value.toLowerCase());
                    clearFieldError("identity.username");
                  }}
                  className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white focus:outline-none focus:border-emerald-500"
                />
              </Field>

              <Field
                htmlFor={`${idPrefix}-hostname`}
                label={t.step2.hostname}
                error={fieldErrors["identity.hostname"]}
              >
                <input
                  id={`${idPrefix}-hostname`}
                  type="text"
                  value={hostname}
                  onChange={(e) => {
                    setHostname(e.target.value);
                    clearFieldError("identity.hostname");
                  }}
                  className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white focus:outline-none focus:border-emerald-500"
                />
              </Field>
            </div>

            <Field
              htmlFor={`${idPrefix}-password`}
              label={t.step2.password}
              error={fieldErrors["password"]}
            >
              <div className="relative">
                <input
                  id={`${idPrefix}-password`}
                  type="password"
                  value={plainPassword}
                  placeholder="••••••••"
                  onChange={(e) => {
                    setPlainPassword(e.target.value);
                    clearFieldError("password");
                  }}
                  className="w-full rounded-lg bg-slate-950 border border-slate-700 pl-3 pr-24 py-2 text-xs text-white focus:outline-none focus:border-emerald-500"
                />
                <span className="absolute right-2.5 top-1/2 -translate-y-1/2 inline-flex items-center gap-1 text-[10px] font-mono text-emerald-400 bg-emerald-500/10 px-1.5 py-0.5 rounded">
                  <KeyRound className="w-2.5 h-2.5" />
                  SHA-512 $6$
                </span>
              </div>
            </Field>

            <label className="flex items-center gap-2.5 pt-1 cursor-pointer">
              <input
                type="checkbox"
                checked={autoLogin}
                disabled={safetyMode === "full_wipe_unattended"}
                onChange={(e) => setAutoLogin(e.target.checked)}
                className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-emerald-500"
              />
              <span className="text-xs text-slate-300">{t.step2.autoLogin}</span>
            </label>
          </div>
        </section>

        {/* Localization Card */}
        <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-4">
          <div className="flex items-center gap-2 text-sm font-semibold text-white">
            <Globe className="w-4 h-4 text-cyan-400" />
            <h2>{t.step2.localeCard}</h2>
          </div>

          <div className="space-y-3">
            <Field htmlFor={`${idPrefix}-locale`} label={t.step2.locale}>
              <select
                id={`${idPrefix}-locale`}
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
                className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs text-white focus:outline-none focus:border-emerald-500"
              >
                {COMMON_LOCALES.map((l) => (
                  <option key={l.value} value={l.value}>
                    {l.label}
                  </option>
                ))}
                {!COMMON_LOCALES.some(
                  (l) => l.value === localization.locale,
                ) && (
                  <option value="__custom__">{localization.locale}</option>
                )}
              </select>
            </Field>

            <Field
              htmlFor={`${idPrefix}-timezone`}
              label={t.step2.timezone}
              error={fieldErrors["localization.timezone"]}
            >
              <input
                id={`${idPrefix}-timezone`}
                type="text"
                value={localization.timezone}
                onChange={(e) => {
                  setLocalization({ timezone: e.target.value });
                  clearFieldError("localization.timezone");
                }}
                placeholder="America/Los_Angeles"
                className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white focus:outline-none focus:border-emerald-500"
              />
            </Field>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <Field htmlFor={`${idPrefix}-keyboard`} label={t.step2.keyboard}>
                <select
                  id={`${idPrefix}-keyboard`}
                  value={
                    COMMON_LAYOUTS.some(
                      (k) => k.value === localization.keyboard_layout,
                    )
                      ? localization.keyboard_layout
                      : "__custom__"
                  }
                  onChange={(e) => {
                    if (e.target.value !== "__custom__") {
                      setLocalization({ keyboard_layout: e.target.value });
                    }
                  }}
                  className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs text-white focus:outline-none focus:border-emerald-500"
                >
                  {COMMON_LAYOUTS.map((k) => (
                    <option key={k.value} value={k.value}>
                      {k.label}
                    </option>
                  ))}
                  {!COMMON_LAYOUTS.some(
                    (k) => k.value === localization.keyboard_layout,
                  ) && (
                    <option value="__custom__">
                      {localization.keyboard_layout}
                    </option>
                  )}
                </select>
              </Field>

              <Field
                htmlFor={`${idPrefix}-kb-variant`}
                label={t.step2.keyboardVariant}
                error={fieldErrors["localization.keyboard_variant"]}
              >
                <input
                  id={`${idPrefix}-kb-variant`}
                  type="text"
                  value={localization.keyboard_variant ?? ""}
                  onChange={(e) => {
                    setLocalization({
                      keyboard_variant: e.target.value || null,
                    });
                    clearFieldError("localization.keyboard_variant");
                  }}
                  placeholder="intl / nodeadkeys"
                  className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white focus:outline-none focus:border-emerald-500"
                />
              </Field>
            </div>
          </div>
        </section>

        {/* Wi-Fi Card */}
        <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-semibold text-white">
              <Wifi className="w-4 h-4 text-emerald-400" />
              <h2>{t.step2.wifiCard}</h2>
            </div>

            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={handleImportWifi}
                disabled={importingWifi}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/40 text-emerald-300 transition cursor-pointer"
              >
                <RefreshCw
                  className={`w-3 h-3 ${importingWifi ? "animate-spin" : ""}`}
                />
                {importingWifi ? t.step2.importingWifi : t.step2.importWifi}
              </button>
              {wifi && (
                <button
                  type="button"
                  onClick={handleClearWifi}
                  className="px-2.5 py-1.5 rounded-lg text-xs text-slate-400 hover:text-white bg-slate-950 border border-slate-800 cursor-pointer"
                >
                  {t.step2.clearWifi}
                </button>
              )}
            </div>
          </div>

          <p className="text-xs text-slate-400">{t.step2.wifiDesc}</p>
          {wifiNote && (
            <p className="text-xs text-amber-300 bg-amber-500/10 border border-amber-500/30 rounded-lg px-3 py-2">
              {wifiNote}
            </p>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
            <div className="sm:col-span-2">
              <Field
                htmlFor={`${idPrefix}-wifi-ssid`}
                label={t.step2.ssid}
                error={fieldErrors["network.wifi.ssid"]}
              >
                <input
                  id={`${idPrefix}-wifi-ssid`}
                  type="text"
                  value={wifi?.ssid ?? ""}
                  placeholder="MyHomeWiFi-5G"
                  onChange={(e) => {
                    const ssid = e.target.value;
                    if (!ssid.trim() && !wifi?.psk) {
                      setWifi(null);
                      clearFieldError("network.wifi.psk");
                    } else {
                      setWifi({
                        ssid,
                        psk:
                          effectiveWifiSecurity === "open"
                            ? null
                            : (wifi?.psk ?? ""),
                        security: effectiveWifiSecurity,
                        hidden: wifi?.hidden ?? false,
                        inherited_from_windows: false,
                      });
                    }
                    clearFieldError("network.wifi.ssid");
                  }}
                  className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs text-white focus:outline-none focus:border-emerald-500"
                />
              </Field>
            </div>

            <Field
              htmlFor={`${idPrefix}-wifi-sec`}
              label={t.step2.wifiSecurity}
            >
              <select
                id={`${idPrefix}-wifi-sec`}
                value={effectiveWifiSecurity}
                onChange={(e) => {
                  const security = e.target.value as WifiSecurity;
                  setDraftWifiSecurity(security);
                  if (security === "open") {
                    clearFieldError("network.wifi.psk");
                  }
                  // Only mutate `wifi` when the user actually has an active SSID configured.
                  if (wifi && wifi.ssid.trim()) {
                    setWifi({
                      ...wifi,
                      psk: security === "open" ? null : (wifi.psk ?? ""),
                      security,
                      inherited_from_windows: false,
                    });
                  }
                }}
                className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs text-white focus:outline-none focus:border-emerald-500"
              >
                <option value="wpa_psk">
                  {t.step2.wifiSecOptions.wpa_psk}
                </option>
                <option value="wpa3_sae">
                  {t.step2.wifiSecOptions.wpa3_sae}
                </option>
                <option value="open">{t.step2.wifiSecOptions.open}</option>
              </select>
            </Field>
          </div>

          {wifi && effectiveWifiSecurity !== "open" && (
            <Field
              htmlFor={`${idPrefix}-wifi-psk`}
              label={t.step2.wifiPsk}
              error={fieldErrors["network.wifi.psk"]}
            >
              <input
                id={`${idPrefix}-wifi-psk`}
                type="password"
                value={wifi.psk ?? ""}
                placeholder="8–63 characters"
                onChange={(e) => {
                  setWifi({
                    ...wifi,
                    psk: e.target.value,
                    inherited_from_windows: false,
                  });
                  clearFieldError("network.wifi.psk");
                }}
                className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs text-white focus:outline-none focus:border-emerald-500"
              />
            </Field>
          )}

          {wifi && (
            <>
              <label className="flex items-center gap-2 cursor-pointer">
                <input
                  type="checkbox"
                  checked={wifi.hidden}
                  onChange={(e) =>
                    setWifi({ ...wifi, hidden: e.target.checked })
                  }
                  className="h-3.5 w-3.5 rounded border-slate-700 bg-slate-950 text-emerald-500"
                />
                <span className="text-xs text-slate-300">
                  {t.step2.wifiHidden}
                </span>
              </label>

              <div className="flex items-start gap-2 rounded-xl bg-amber-500/10 border border-amber-500/25 p-3 text-[11px] text-amber-200/90">
                <ShieldAlert className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
                <span>{t.step2.wifiUsbNote}</span>
              </div>
            </>
          )}
        </section>

        {/* Mirror Speedtest & Proxy Card */}
        <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-semibold text-white">
              <Gauge className="w-4 h-4 text-cyan-400" />
              <h2>{t.step2.mirrorCard}</h2>
            </div>

            <button
              type="button"
              onClick={() => void triggerSpeedtest()}
              disabled={speedtesting}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-cyan-500/15 hover:bg-cyan-500/25 border border-cyan-500/40 text-cyan-300 transition cursor-pointer"
            >
              <RefreshCw
                className={`w-3 h-3 ${speedtesting ? "animate-spin" : ""}`}
              />
              {speedtesting ? t.step2.testingMirrors : t.step2.runSpeedtest}
            </button>
          </div>

          <p className="text-xs text-slate-400">{t.step2.mirrorDesc}</p>

          {speedtestError && (
            <p className="text-xs text-rose-300 bg-rose-500/10 border border-rose-500/30 rounded-lg px-3 py-2">
              {speedtestError}
            </p>
          )}

          {speedtest && (
            <div className="space-y-2 rounded-xl bg-slate-950/80 border border-slate-800 p-3 text-xs">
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
                return (
                  <div
                    key={report.pool_id}
                    className="flex items-center justify-between gap-2 py-1 border-b border-slate-900 last:border-0"
                  >
                    <span className="text-slate-400 font-medium">{label}</span>
                    {top ? (
                      <span className="text-right text-slate-200 truncate">
                        <span className="text-emerald-400 font-semibold mr-1.5">
                          {t.step2.fastestMirror}:
                        </span>
                        {top.name}{" "}
                        <span className="text-[11px] font-mono text-slate-400">
                          ({top.ttfb_ms ?? "-"} ms)
                        </span>
                      </span>
                    ) : (
                      <span className="text-amber-400 text-[11px]">
                        {t.step2.officialFallback}
                      </span>
                    )}
                  </div>
                );
              })}
            </div>
          )}

          <div className="pt-2 border-t border-slate-800/80 space-y-3">
            <label className="flex items-center gap-2.5 cursor-pointer">
              <input
                type="checkbox"
                checked={proxy.mode === "manual"}
                onChange={(e) => {
                  setProxy({ mode: e.target.checked ? "manual" : "none" });
                  clearFieldError("network.proxy");
                  clearFieldError("network.proxy.no_proxy");
                }}
                className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-emerald-500"
              />
              <span className="text-xs font-medium text-slate-200">
                {t.step2.proxyToggle}
              </span>
            </label>

            {proxy.mode === "manual" && (
              <div className="space-y-2.5">
                <Field
                  htmlFor={`${idPrefix}-proxy-http`}
                  label={t.step2.proxyHttp}
                  error={fieldErrors["network.proxy"]}
                >
                  <input
                    id={`${idPrefix}-proxy-http`}
                    type="text"
                    value={proxy.http_url ?? ""}
                    placeholder="http://192.168.1.2:7890"
                    onChange={(e) => {
                      setProxy({ http_url: e.target.value || null });
                      clearFieldError("network.proxy");
                    }}
                    className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white focus:outline-none focus:border-emerald-500"
                  />
                </Field>
                <Field
                  htmlFor={`${idPrefix}-proxy-https`}
                  label={t.step2.proxyHttps}
                >
                  <input
                    id={`${idPrefix}-proxy-https`}
                    type="text"
                    value={proxy.https_url ?? ""}
                    placeholder="http://192.168.1.2:7890"
                    onChange={(e) => {
                      setProxy({ https_url: e.target.value || null });
                      clearFieldError("network.proxy");
                    }}
                    className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white focus:outline-none focus:border-emerald-500"
                  />
                </Field>
                <Field
                  htmlFor={`${idPrefix}-no-proxy`}
                  label={t.step2.noProxy}
                  error={fieldErrors["network.proxy.no_proxy"]}
                >
                  <input
                    id={`${idPrefix}-no-proxy`}
                    type="text"
                    value={proxy.no_proxy}
                    placeholder="localhost,127.0.0.1,::1"
                    onChange={(e) => {
                      setProxy({ no_proxy: e.target.value });
                      clearFieldError("network.proxy.no_proxy");
                    }}
                    className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs font-mono text-white focus:outline-none focus:border-emerald-500"
                  />
                </Field>
              </div>
            )}
          </div>
        </section>
      </div>
    </div>
  );
}

function Field({
  htmlFor,
  label,
  error,
  children,
}: {
  htmlFor: string;
  label: string;
  error?: string;
  children: ReactNode;
}) {
  return (
    <div className="space-y-1">
      <label
        htmlFor={htmlFor}
        className="block text-[11px] font-medium text-slate-300"
      >
        {label}
      </label>
      {children}
      {error && <p className="text-[11px] text-rose-400">{error}</p>}
    </div>
  );
}
