import { useState, type ReactNode } from "react";
import {
  AlertTriangle,
  Check,
  Eye,
  EyeOff,
  Gauge,
  Info,
  RefreshCw,
  ShieldAlert,
  Wifi,
} from "lucide-react";
import {
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import type { WifiSecurity } from "../types/gfl";

export function PanelNetwork() {
  const { isTauri, uiLang, t, hostInfo, hostPreflight } = useEnvironment();
  const {
    isBusy,
    wifi,
    setWifi,
    proxy,
    setProxy,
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

  const [draftWifiSecurity, setDraftWifiSecurity] =
    useState<WifiSecurity>("wpa_psk");
  const [showWifiPass, setShowWifiPass] = useState(false);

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
        <h1 className="text-[16px] font-semibold text-zinc-100 tracking-tight">
          {t.networkExtras.sectionTitle}
        </h1>
        <p className="text-xs text-zinc-400 mt-1 leading-relaxed">
          {t.networkExtras.sectionSubtitle}
        </p>
      </div>

      {!isTauri && (
        <div className="rounded-lg bg-surface-2 border border-white/[0.1] p-3 flex items-start gap-2.5 text-xs text-zinc-300 leading-relaxed">
          <Info className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
          <span>{t.networkExtras.webMirrorNotice}</span>
        </div>
      )}

      {/* Pre-Seeded Wi-Fi Auto-Connect Card (Desktop App Local-Only Secret) */}
      {isTauri && (
        <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-4 space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
              <Wifi className="w-4 h-4 text-emerald-400 shrink-0" />
              <h2>{t.step2.wifiCard}</h2>
            </div>

            <div className="flex items-center gap-2">
              {Boolean(hostInfo?.supports_wifi_import) && (
                <button
                  type="button"
                  onClick={() => void handleImportWifi()}
                  disabled={wifiImporting}
                  className="h-8 px-3 rounded-md bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/40 text-xs font-medium text-emerald-300 transition cursor-pointer"
                >
                  {wifiImporting ? t.step2.importingWifi : t.step2.importWifi}
                </button>
              )}
              {wifi && (
                <button
                  type="button"
                  onClick={handleClearWifi}
                  className="h-8 px-2.5 rounded-md bg-surface-3 hover:bg-surface-hover border border-white/[0.08] text-xs text-zinc-300 transition cursor-pointer"
                >
                  {t.step2.clearWifi}
                </button>
              )}
            </div>
          </div>

          <p className="text-xs text-zinc-400">{t.step2.wifiDesc}</p>

          {wifiHardwareAdvisory && (
            <div className="rounded-md bg-amber-500/[0.08] border border-amber-500/30 p-3 flex items-start gap-2.5 text-xs text-amber-100">
              <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
              <div className="space-y-0.5">
                <div className="font-semibold">
                  {uiLang === "en" && wifiHardwareAdvisory.title
                    ? wifiHardwareAdvisory.title
                    : t.preflight.advisoryCopy.unsupported_wifi_chipset.title}
                </div>
                <p className="text-zinc-300 leading-relaxed">
                  {uiLang === "en" && wifiHardwareAdvisory.detail
                    ? wifiHardwareAdvisory.detail
                    : t.preflight.advisoryCopy.unsupported_wifi_chipset.detail}
                </p>
              </div>
            </div>
          )}

          {wifiNote && (
            <p className="text-xs text-amber-200 bg-amber-500/[0.08] border border-amber-500/25 rounded-md px-3 py-2">
              {wifiNote}
            </p>
          )}

          <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
            <NetField
              htmlFor="gfl-input-wifi-ssid"
              label={t.step2.ssid}
              error={visibleFieldError("network.wifi.ssid")}
            >
              <input
                id="gfl-input-wifi-ssid"
                type="text"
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
                className="w-full h-9 rounded-md bg-surface-3 border border-white/[0.1] px-3 text-[13px] text-zinc-100 select-text"
              />
            </NetField>

            <NetField htmlFor="gfl-select-wifi-sec" label={t.step2.wifiSecurity}>
              <select
                id="gfl-select-wifi-sec"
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
                className="w-full h-9 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-[13px] text-zinc-100 cursor-pointer"
              >
                <option value="wpa_psk">{t.step2.wifiSecOptions.wpa_psk}</option>
                <option value="wpa3_sae">
                  {t.step2.wifiSecOptions.wpa3_sae}
                </option>
                <option value="open">{t.step2.wifiSecOptions.open}</option>
              </select>
            </NetField>

            {effectiveWifiSecurity !== "open" && (
              <NetField
                htmlFor="gfl-input-wifi-psk"
                label={t.step2.wifiPsk}
                error={visibleFieldError("network.wifi.psk")}
              >
                <div className="relative">
                  <input
                    id="gfl-input-wifi-psk"
                    type={showWifiPass ? "text" : "password"}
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
                    className="w-full h-9 rounded-md bg-surface-3 border border-white/[0.1] pl-3 pr-9 text-[13px] text-zinc-100 select-text"
                  />
                  <button
                    type="button"
                    onClick={() => setShowWifiPass((v) => !v)}
                    aria-label="Toggle Wi-Fi password visibility"
                    className="absolute right-2 top-1/2 -translate-y-1/2 p-1 rounded text-zinc-400 hover:text-zinc-200 cursor-pointer"
                  >
                    {showWifiPass ? (
                      <EyeOff className="w-3.5 h-3.5" />
                    ) : (
                      <Eye className="w-3.5 h-3.5" />
                    )}
                  </button>
                </div>
              </NetField>
            )}
          </div>

          {wifi && (
            <div className="space-y-2.5 pt-1">
              <button
                type="button"
                role="checkbox"
                aria-checked={wifi.hidden}
                onClick={() => setWifi({ ...wifi, hidden: !wifi.hidden })}
                className="inline-flex items-center gap-2 text-xs text-zinc-300 cursor-pointer"
              >
                <span
                  className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                    wifi.hidden
                      ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                      : "bg-surface-3 border-zinc-600 text-transparent"
                  }`}
                >
                  <Check className="w-3 h-3 stroke-[2.75]" />
                </span>
                <span>{t.step2.wifiHidden}</span>
              </button>

              <div className="flex items-start gap-2 rounded-md bg-amber-500/[0.07] border border-amber-500/25 p-2.5 text-xs text-amber-200/95">
                <ShieldAlert className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
                <span>{t.step2.wifiUsbNote}</span>
              </div>
            </div>
          )}
        </section>
      )}

      {/* Concurrent Multi-Pool Mirror Speedtest (Desktop) / Regional Mirror Pool Preview (Web) */}
      <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-4 space-y-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
            <Gauge className="w-4 h-4 text-emerald-400 shrink-0" />
            <h2>{t.step2.mirrorCard}</h2>
          </div>

          {isTauri && (
            <button
              type="button"
              onClick={() => void triggerSpeedtest()}
              disabled={speedtesting}
              className="h-8 px-3 rounded-md bg-surface-3 hover:bg-surface-hover border border-white/[0.1] inline-flex items-center gap-1.5 text-xs font-medium text-zinc-200 transition cursor-pointer"
            >
              <RefreshCw
                className={`w-3.5 h-3.5 text-emerald-400 ${
                  speedtesting ? "animate-spin" : ""
                }`}
              />
              <span>
                {speedtesting ? t.step2.testingMirrors : t.step2.runSpeedtest}
              </span>
            </button>
          )}
        </div>

        <p className="text-xs text-zinc-400">{t.step2.mirrorDesc}</p>

        {speedtestError && (
          <p className="text-xs text-rose-300 bg-rose-500/[0.08] border border-rose-500/30 rounded-md px-3 py-2">
            {speedtestError}
          </p>
        )}

        {speedtest && (
          <div className="rounded-md bg-surface-3 border border-white/[0.07] divide-y divide-white/[0.06] text-xs">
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
                  className="px-3 py-2.5 flex flex-col sm:flex-row sm:items-center justify-between gap-1.5 sm:gap-3"
                >
                  <span className="text-zinc-400 font-medium shrink-0">
                    {label}
                  </span>
                  {top ? (
                    <div className="flex flex-wrap items-center gap-1.5 sm:gap-2 min-w-0">
                      <span className="text-emerald-400 font-medium shrink-0">
                        {hasRealTelemetry
                          ? t.step2.fastestMirror
                          : t.networkExtras.mirrorPoolPreviewBadge}
                      </span>
                      <span className="text-zinc-100 font-medium break-words">
                        {top.name}
                      </span>
                      {hasRealTelemetry && (
                        <span className="font-mono tabular-nums text-[11px] text-zinc-400 bg-surface-2 px-1.5 py-0.5 rounded border border-white/[0.06] shrink-0">
                          {top.ttfb_ms ?? "-"} ms{mbps ? ` · ${mbps}` : ""}
                        </span>
                      )}
                    </div>
                  ) : (
                    <span className="text-amber-300 font-mono text-[11px]">
                      {t.step2.officialFallback}
                    </span>
                  )}
                </div>
              );
            })}
          </div>
        )}

        {isTauri && (
          <div className="pt-2 border-t border-white/[0.06] space-y-3">
            <button
              type="button"
              role="checkbox"
              aria-checked={proxy.mode === "manual"}
              onClick={() =>
                setProxy({ mode: proxy.mode === "manual" ? "none" : "manual" })
              }
              className="text-left inline-flex items-start gap-2 text-xs font-medium text-zinc-200 cursor-pointer"
            >
              <span
                className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                  proxy.mode === "manual"
                    ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                    : "bg-surface-3 border-zinc-600 text-transparent"
                }`}
              >
                <Check className="w-3 h-3 stroke-[2.75]" />
              </span>
              <span className="leading-snug">{t.step2.proxyToggle}</span>
            </button>

            {proxy.mode === "manual" && (
              <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
                <NetField
                  htmlFor="gfl-input-proxy-http"
                  label={t.step2.proxyHttp}
                  error={visibleFieldError("network.proxy")}
                >
                  <input
                    id="gfl-input-proxy-http"
                    type="text"
                    value={proxy.http_url ?? ""}
                    placeholder="http://192.168.1.2:7890"
                    onChange={(e) =>
                      setProxy({ http_url: e.target.value || null })
                    }
                    onBlur={() => markFieldTouched("network.proxy")}
                    className="w-full h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
                  />
                </NetField>

                <NetField
                  htmlFor="gfl-input-proxy-https"
                  label={t.step2.proxyHttps}
                >
                  <input
                    id="gfl-input-proxy-https"
                    type="text"
                    value={proxy.https_url ?? ""}
                    placeholder="http://192.168.1.2:7890"
                    onChange={(e) =>
                      setProxy({ https_url: e.target.value || null })
                    }
                    onBlur={() => markFieldTouched("network.proxy")}
                    className="w-full h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
                  />
                </NetField>

                <NetField
                  htmlFor="gfl-input-no-proxy"
                  label={t.step2.noProxy}
                  error={visibleFieldError("network.proxy.no_proxy")}
                >
                  <input
                    id="gfl-input-no-proxy"
                    type="text"
                    value={proxy.no_proxy}
                    placeholder="localhost,127.0.0.1,::1"
                    onChange={(e) => setProxy({ no_proxy: e.target.value })}
                    onBlur={() => markFieldTouched("network.proxy.no_proxy")}
                    className="w-full h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
                  />
                </NetField>
              </div>
            )}
          </div>
        )}
      </section>
    </fieldset>
  );
}

function NetField({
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
        className="block text-xs font-medium text-zinc-300"
      >
        {label}
      </label>
      {children}
      {error && <p className="text-xs text-rose-400">{error}</p>}
    </div>
  );
}
