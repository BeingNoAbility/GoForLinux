import { useEffect, useState } from "react";
import { Gauge, Globe, RefreshCw } from "lucide-react";
import {
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
  useIsBusy,
} from "../../state/wizardStore";
import {
  isHostOnlyProxyUrl,
  isRoutableTargetProxyUrl,
  isValidProxyUrl,
} from "../../lib/validation";
import type { MirrorSpeedReport, RegionProfile } from "../../types/gfl";
import { GithubMirrorSelector } from "./GithubMirrorSelector";
import { Button } from "../ui/Button";
import { Disclosure } from "../ui/Disclosure";
import { Field, SelectInput, TextInput } from "../ui/Field";
import { Toggle } from "../ui/Toggle";

export interface DownloadNetworkCardProps {
  isTauri: boolean;
  compact?: boolean;
  focusDomId?: string | null;
  className?: string;
}

const REGION_OPTIONS: RegionProfile[] = ["global", "cn", "jp", "kr"];

const NETWORK_DETAIL_FOCUS_IDS = new Set([
  "gfl-input-github-mirror",
  "gfl-input-proxy-http",
  "gfl-input-proxy-https",
  "gfl-input-proxy-apply-target",
  "gfl-input-no-proxy",
]);

export function formatSafeHost(url: string | undefined): string {
  if (!url) return "";
  const trimmed = url.trim();
  if (!trimmed) return "";
  try {
    const normalized = trimmed.replace(/^socks5h?:\/\//i, "http://");
    return new URL(normalized).hostname;
  } catch {
    const noScheme = trimmed.includes("://")
      ? trimmed.slice(trimmed.indexOf("://") + 3)
      : trimmed;
    const atIdx = noScheme.lastIndexOf("@");
    const afterAuth = atIdx !== -1 ? noScheme.slice(atIdx + 1) : noScheme;
    const hostPort = afterAuth.split(/[/?#]/)[0] ?? "";
    if (hostPort.startsWith("[")) {
      const closeIdx = hostPort.indexOf("]");
      return closeIdx !== -1 ? hostPort.slice(0, closeIdx + 1) : hostPort;
    }
    const colonIdx = hostPort.indexOf(":");
    return colonIdx !== -1 ? hostPort.slice(0, colonIdx) : hostPort;
  }
}

/**
 * Shared download-mirror region, mirror speedtest, GitHub release mirror, and HTTP/SOCKS5 proxy card.
 *
 * - Strictly decoupled from system language, IME, keyboard layout, and selected apps.
 * - Desktop (`isTauri`): exposes region profile, `useMirrors`, speedtest status, GitHub mirror, and proxy.
 * - Web (`!isTauri`): exposes ONLY `region_profile` (the only network field stored in `GflRecipe`).
 */
export function DownloadNetworkCard({
  isTauri,
  compact = false,
  focusDomId = null,
  className = "",
}: DownloadNetworkCardProps) {
  const { t } = useEnvironment();
  const isBusy = useIsBusy();
  const {
    localization,
    switchRegion,
    useMirrors,
    setUseMirrors,
    githubMirror,
    setGithubMirror,
    proxy,
    setProxy,
    pendingFocusDomId,
    markFieldTouched,
    visibleFieldError,
  } = useIntentConfig();
  const { speedtest, speedtesting, speedtestError, triggerSpeedtest } =
    useDiagnostics();

  const ghErr = visibleFieldError("network.github_mirror");
  const proxyErr = visibleFieldError("network.proxy");
  const applyTargetErr = visibleFieldError("network.proxy.apply_to_target");
  const noProxyErr = visibleFieldError("network.proxy.no_proxy");
  const activeFocusId = focusDomId ?? pendingFocusDomId;
  const shouldForceDetailsOpen =
    Boolean(ghErr) ||
    Boolean(proxyErr) ||
    Boolean(applyTargetErr) ||
    Boolean(noProxyErr) ||
    Boolean(activeFocusId && NETWORK_DETAIL_FOCUS_IDS.has(activeFocusId));

  const [detailsOpen, setDetailsOpen] = useState(
    () => !compact || shouldForceDetailsOpen,
  );
  const [noProxyRevealed, setNoProxyRevealed] = useState(
    () => activeFocusId === "gfl-input-no-proxy",
  );

  useEffect(() => {
    if (shouldForceDetailsOpen) {
      setDetailsOpen(true);
    }
    if (activeFocusId === "gfl-input-no-proxy") {
      setNoProxyRevealed(true);
    }
  }, [activeFocusId, shouldForceDetailsOpen]);

  if (!isTauri) {
    return (
      <fieldset
        disabled={isBusy}
        className={`rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-2.5 m-0 min-w-0 disabled:opacity-75 ${className}`}
        data-testid="download-network-card"
      >
        <div className="flex items-center gap-2 text-xs font-semibold text-fg-primary">
          <Globe className="w-4 h-4 text-accent-fg shrink-0" aria-hidden="true" />
          <span>{t.regionLabel}</span>
        </div>
        <Field htmlFor="gfl-select-region" label={t.regionLabel}>
          {({ inputId }) => (
            <SelectInput
              id={inputId}
              value={localization.region_profile}
              onChange={(e) => switchRegion(e.target.value as RegionProfile)}
            >
              {REGION_OPTIONS.map((r) => (
                <option key={r} value={r}>
                  {t.regions[r]}
                </option>
              ))}
            </SelectInput>
          )}
        </Field>
        <p className="text-[11.5px] text-fg-muted leading-relaxed">
          {t.accountExtras.regionSwitchDesc}
        </p>
      </fieldset>
    );
  }

  const renderPoolRow = (label: string, pool: MirrorSpeedReport | null) => {
    if (!pool) return null;
    const best = pool.results.find((r) => r.reachable);
    const hasTelemetry =
      typeof best?.ttfb_ms === "number" ||
      typeof best?.throughput_kbps === "number";
    return (
      <div
        key={pool.pool_id}
        className="flex items-center justify-between gap-2 text-[11.5px] py-1 border-b border-border-subtle last:border-b-0"
      >
        <span className="text-fg-secondary font-medium shrink-0">{label}</span>
        <span className="font-mono text-fg-primary truncate">
          {best
            ? hasTelemetry
              ? `${best.name || formatSafeHost(best.base_url)} (${best.ttfb_ms ?? "-"} ms)`
              : best.name || formatSafeHost(best.base_url)
            : t.step2.officialFallback}
        </span>
      </div>
    );
  };

  const fastestIso = speedtest?.iso.results.find((r) => r.reachable);
  const mirrorSummary = !useMirrors
    ? t.accountExtras.useMirrorsOffSummary
    : speedtesting
      ? t.step2.testingMirrors
      : fastestIso
        ? `${t.v05.account.mirrorSummaryPrefix}${fastestIso.name || formatSafeHost(fastestIso.base_url)}${typeof fastestIso.ttfb_ms === "number" ? ` (${fastestIso.ttfb_ms} ms)` : ""}`
        : t.step2.officialFallback;

  const trimmedProxyUrls = [
    proxy.http_url?.trim() || "",
    proxy.https_url?.trim() || "",
  ].filter(Boolean);
  const hasAnyValidUrl = trimmedProxyUrls.some((u) => isValidProxyUrl(u));
  const hasHostOnlyProxy = trimmedProxyUrls.some(
    (u) => isValidProxyUrl(u) && isHostOnlyProxyUrl(u),
  );
  const hasRoutableProxy = trimmedProxyUrls.some((u) =>
    isRoutableTargetProxyUrl(u),
  );
  const httpsInvalid =
    Boolean(proxyErr) &&
    (trimmedProxyUrls.length === 0 ||
      (Boolean(proxy.https_url?.trim()) &&
        !isValidProxyUrl(proxy.https_url!.trim())));

  const activeProxyUrl =
    proxy.http_url?.trim() || proxy.https_url?.trim() || "";
  const proxySummaryHost =
    proxy.mode === "manual" && activeProxyUrl
      ? formatSafeHost(activeProxyUrl)
      : "";
  const proxyScopeShort = proxy.apply_to_target
    ? t.step2.proxyScopeBothShort
    : t.step2.proxyScopeHostOnlyShort;
  const disclosureSummaryParts = [
    githubMirror ? `GitHub: ${formatSafeHost(githubMirror)}` : "",
    proxySummaryHost
      ? `${t.step2.proxySummaryPrefix}${proxySummaryHost} (${proxyScopeShort})`
      : "",
  ].filter(Boolean);
  const disclosureSummary =
    disclosureSummaryParts.length > 0
      ? disclosureSummaryParts.join(" · ")
      : undefined;

  const showNoProxyField =
    proxy.mode === "manual" ||
    Boolean(noProxyErr) ||
    noProxyRevealed ||
    activeFocusId === "gfl-input-no-proxy";

  const advancedNetworkDetails = (
    <div className="space-y-4">
      {!useMirrors ? (
        <p className="text-xs text-fg-secondary bg-surface-well border border-border-subtle rounded-lg px-3 py-2 leading-relaxed">
          {t.accountExtras.useMirrorsOffNote}
        </p>
      ) : (
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="text-[11.5px] text-fg-muted leading-relaxed">
              {t.step2.mirrorDesc}
            </p>
            <Button
              variant="secondary"
              size="sm"
              disabled={speedtesting || isBusy}
              onClick={() => void triggerSpeedtest()}
            >
              <RefreshCw
                className={`w-3.5 h-3.5 ${speedtesting ? "animate-spin" : ""}`}
                aria-hidden="true"
              />
              {speedtesting ? t.step2.testingMirrors : t.step2.runSpeedtest}
            </Button>
          </div>
          {speedtestError && (
            <p className="text-xs text-danger-fg" role="alert">
              {speedtestError}
            </p>
          )}
          {speedtest && (
            <div className="rounded-lg bg-surface-well border border-border-subtle px-3 py-1.5">
              {renderPoolRow(t.step2.poolIso, speedtest.iso)}
              {renderPoolRow(t.step2.poolPkg, speedtest.pkg)}
              {renderPoolRow(t.step2.poolFlathub, speedtest.flathub)}
              {renderPoolRow(t.step2.poolRpmfusion, speedtest.rpmfusion)}
            </div>
          )}
        </div>
      )}

      <div className="pt-2 border-t border-border-subtle">
        <GithubMirrorSelector
          githubMirror={githubMirror}
          onChange={setGithubMirror}
          onBlur={() => markFieldTouched("network.github_mirror")}
          error={ghErr}
          showDescription
          t={t}
        />
      </div>

      <div className="pt-2 border-t border-border-subtle space-y-3">
        <Toggle
          checked={proxy.mode === "manual"}
          disabled={isBusy}
          onChange={(checked) =>
            setProxy({ mode: checked ? "manual" : "none" })
          }
          label={t.step2.proxyToggle}
        />

        {proxy.mode === "manual" && (
          <div className="space-y-3">
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <Field
                htmlFor="gfl-input-proxy-http"
                label={t.step2.proxyHttp}
                error={proxyErr}
              >
                {({ inputId, describedBy, invalid }) => (
                  <TextInput
                    id={inputId}
                    type="url"
                    invalid={invalid}
                    aria-describedby={describedBy}
                    value={proxy.http_url ?? ""}
                    placeholder="http://127.0.0.1:7890"
                    onChange={(e) =>
                      setProxy({ http_url: e.target.value || null })
                    }
                    onBlur={() => markFieldTouched("network.proxy")}
                    className="font-mono text-xs"
                  />
                )}
              </Field>

              <Field htmlFor="gfl-input-proxy-https" label={t.step2.proxyHttps}>
                {({ inputId }) => (
                  <TextInput
                    id={inputId}
                    type="url"
                    invalid={httpsInvalid}
                    value={proxy.https_url ?? ""}
                    placeholder="http://127.0.0.1:7890"
                    onChange={(e) =>
                      setProxy({ https_url: e.target.value || null })
                    }
                    onBlur={() => markFieldTouched("network.proxy")}
                    className="font-mono text-xs"
                  />
                )}
              </Field>
            </div>

            <div className="space-y-2 rounded-lg bg-surface-well border border-border-subtle px-3 py-2.5">
              <Toggle
                id="gfl-input-proxy-apply-target"
                checked={Boolean(proxy.apply_to_target)}
                disabled={
                  isBusy ||
                  (!proxy.apply_to_target &&
                    (!hasAnyValidUrl || hasHostOnlyProxy))
                }
                onChange={(checked) => {
                  markFieldTouched("network.proxy.apply_to_target");
                  setProxy({ apply_to_target: checked });
                }}
                label={t.step2.proxyApplyToTargetToggle}
              />
              {applyTargetErr && (
                <p className="text-xs text-danger-fg" role="alert">
                  {applyTargetErr}
                </p>
              )}
              {hasHostOnlyProxy ? (
                <p
                  data-testid="proxy-host-only-notice"
                  className="text-[11.5px] text-fg-secondary leading-relaxed"
                >
                  {t.step2.proxyHostOnlyNotice}
                </p>
              ) : hasRoutableProxy ? (
                <p
                  data-testid="proxy-lan-scope-notice"
                  className="text-[11.5px] text-fg-muted leading-relaxed"
                >
                  {t.step2.proxyLanScopeNotice}
                </p>
              ) : (
                <p className="text-[11.5px] text-fg-muted leading-relaxed">
                  {t.step2.proxyDefaultScopeHint}
                </p>
              )}
            </div>
          </div>
        )}

        {showNoProxyField && (
          <Field
            htmlFor="gfl-input-no-proxy"
            label={t.step2.noProxy}
            hint={
              proxy.apply_to_target
                ? t.step2.noProxyHintBoth
                : t.step2.noProxyHintHostOnly
            }
            error={noProxyErr}
          >
            {({ inputId, describedBy, invalid }) => (
              <TextInput
                id={inputId}
                type="text"
                invalid={invalid}
                aria-describedby={describedBy}
                value={proxy.no_proxy}
                onChange={(e) => setProxy({ no_proxy: e.target.value })}
                onBlur={() => markFieldTouched("network.proxy.no_proxy")}
                className="font-mono text-xs"
              />
            )}
          </Field>
        )}
      </div>
    </div>
  );

  return (
    <fieldset
      disabled={isBusy}
      className={`rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3 m-0 min-w-0 disabled:opacity-75 ${className}`}
      data-testid="download-network-card"
    >
      <div className="space-y-1">
        <div className="flex items-center gap-2 text-xs font-semibold text-fg-primary">
          <Globe className="w-4 h-4 text-accent-fg shrink-0" aria-hidden="true" />
          <span>{t.accountExtras.regionCardTitle}</span>
        </div>
        <p className="text-[11.5px] text-fg-muted leading-relaxed">
          {t.accountExtras.regionSwitchDesc}
        </p>
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 items-end">
        <Field htmlFor="gfl-select-region" label={t.regionLabel}>
          {({ inputId }) => (
            <SelectInput
              id={inputId}
              disabled={isBusy}
              value={localization.region_profile}
              onChange={(e) => switchRegion(e.target.value as RegionProfile)}
              className="text-xs"
            >
              {REGION_OPTIONS.map((r) => (
                <option key={r} value={r}>
                  {t.regions[r]}
                </option>
              ))}
            </SelectInput>
          )}
        </Field>

        <div className="rounded-lg bg-surface-well border border-border-subtle px-3 py-1.5 flex items-center justify-between gap-2 min-h-[38px]">
          <div className="flex items-center gap-1.5 min-w-0 text-[11.5px] text-fg-secondary">
            <Gauge className="w-3.5 h-3.5 text-accent-fg shrink-0" aria-hidden="true" />
            <span className="truncate">{mirrorSummary}</span>
          </div>
          {useMirrors && (
            <button
              type="button"
              disabled={speedtesting || isBusy}
              onClick={() => void triggerSpeedtest()}
              aria-label={t.step2.runSpeedtest}
              className="text-[11px] font-medium text-accent-fg hover:underline shrink-0 cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
            >
              <RefreshCw
                className={`w-3.5 h-3.5 ${speedtesting ? "animate-spin" : ""}`}
                aria-hidden="true"
              />
            </button>
          )}
        </div>
      </div>

      <Toggle
        checked={useMirrors}
        disabled={isBusy}
        onChange={setUseMirrors}
        label={t.accountExtras.useMirrorsToggle}
        description={t.accountExtras.useMirrorsDesc}
      />

      <Disclosure
        title={t.v05.account.mirrorProxyTitle}
        summary={disclosureSummary}
        open={detailsOpen}
        onOpenChange={setDetailsOpen}
      >
        {advancedNetworkDetails}
      </Disclosure>
    </fieldset>
  );
}
