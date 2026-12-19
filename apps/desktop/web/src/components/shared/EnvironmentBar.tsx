import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Globe,
  RotateCcw,
  SlidersHorizontal,
  X,
} from "lucide-react";
import {
  getCompactLocaleLabel,
  getShortLocaleLabel,
} from "../../data/localizationPresets";
import { defaultImeForLocale } from "../../stores/intentStore";
import {
  useEnvironment,
  useIntentConfig,
  useIsBusy,
} from "../../state/wizardStore";
import type { RegionProfile } from "../../types/gfl";
import { DownloadNetworkCard, formatSafeHost } from "./DownloadNetworkCard";
import {
  LocalizationInputCard,
  stripImeTechnicalJargon,
} from "./LocalizationInputCard";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

export interface EnvironmentBarProps {
  mode: "guided" | "expert";
  className?: string;
}

const REGION_OPTIONS: RegionProfile[] = ["global", "cn", "jp", "kr"];

/**
 * Compact `<main>`-top environment visibility & control strip:
 * - Surfaces current Language · IME · Keyboard · Download Route at a glance on step 0 without
 *   shrinking the viewport (scrolls naturally inside `<main>`).
 * - Shows a dual-theme semantic warning badge + 1-click "Restore PC Defaults" whenever Desktop
 *   environment settings differ from the detected host defaults.
 * - Zero duplicate DOM IDs across modes:
 *   - Guided: opens a single dual-section `<Modal>` containing `LocalizationInputCard` & `DownloadNetworkCard`.
 *   - Desktop Expert: acts as a pure status & quick-jump bar to Tab 1 (`system`) / Tab 3 (`account`).
 *   - Web Expert (`!isTauri`): exposes an inline `region_profile` selector since Web has no Tab 3.
 */
export function EnvironmentBar({ mode, className = "" }: EnvironmentBarProps) {
  const {
    isTauri,
    t,
    hostInfo,
    envModalOpen,
    envModalFocusDomId,
    openEnvModal,
    closeEnvModal,
    clearEnvModalFocusDomId,
  } = useEnvironment();
  const isBusy = useIsBusy();
  const {
    localization,
    experience,
    useMirrors,
    proxy,
    switchRegion,
    jumpToField,
    resetEnvironmentToHostDefaults,
    resetSavedPreferences,
  } = useIntentConfig();

  const [confirmingResetAll, setConfirmingResetAll] = useState(false);
  const resetAllBtnRef = useRef<HTMLButtonElement | null>(null);
  const resetCancelBtnRef = useRef<HTMLButtonElement | null>(null);
  const resetConfirmRegionRef = useRef<HTMLDivElement | null>(null);
  const wasConfirmingResetRef = useRef(false);

  const handleCloseEnvModal = () => {
    wasConfirmingResetRef.current = false;
    setConfirmingResetAll(false);
    closeEnvModal();
  };

  // Clear inline reset confirmation whenever the modal closes, and keep keyboard focus
  // predictable when entering or cancelling the inline two-step confirmation.
  useEffect(() => {
    if (!envModalOpen) {
      wasConfirmingResetRef.current = false;
      setConfirmingResetAll(false);
      return;
    }
    if (confirmingResetAll) {
      wasConfirmingResetRef.current = true;
      const confirmRegion = resetConfirmRegionRef.current;
      if (confirmRegion && typeof confirmRegion.scrollIntoView === "function") {
        confirmRegion.scrollIntoView({ block: "nearest" });
      }
      resetCancelBtnRef.current?.focus({ preventScroll: true });
    } else if (wasConfirmingResetRef.current) {
      wasConfirmingResetRef.current = false;
      resetAllBtnRef.current?.focus();
    }
  }, [confirmingResetAll, envModalOpen]);

  const isModifiedFromHost = useMemo(() => {
    if (!isTauri || !hostInfo) return false;
    const hostIme = defaultImeForLocale(hostInfo.posix_locale);
    return (
      localization.locale !== hostInfo.posix_locale ||
      localization.timezone !== hostInfo.timezone ||
      localization.keyboard_layout !== hostInfo.keyboard_layout ||
      (localization.keyboard_variant || null) !==
        (hostInfo.keyboard_variant || null) ||
      localization.region_profile !== hostInfo.region_profile ||
      experience.ime_preset !== hostIme
    );
  }, [
    experience.ime_preset,
    hostInfo,
    isTauri,
    localization.keyboard_layout,
    localization.keyboard_variant,
    localization.locale,
    localization.region_profile,
    localization.timezone,
  ]);

  // Focus the requested field inside the Guided environment modal with bounded retries so
  // slow portal commits or Disclosure auto-expansions never drop focus.
  useEffect(() => {
    if (mode !== "guided" || !envModalOpen || !envModalFocusDomId) return;
    const targetId = envModalFocusDomId;
    let cancelled = false;
    let attempts = 0;
    let timer = 0;
    const tryFocus = () => {
      if (cancelled) return;
      const el = document.getElementById(targetId);
      if (el) {
        if (typeof el.scrollIntoView === "function") {
          el.scrollIntoView({ behavior: "smooth", block: "center" });
        }
        el.focus({ preventScroll: true });
        clearEnvModalFocusDomId();
        return;
      }
      attempts += 1;
      if (attempts < 15) {
        timer = window.setTimeout(tryFocus, 30);
      } else {
        clearEnvModalFocusDomId();
      }
    };
    timer = window.setTimeout(tryFocus, 20);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [clearEnvModalFocusDomId, envModalFocusDomId, envModalOpen, mode]);

  const localeCompact = getCompactLocaleLabel(localization.locale);
  const localeFull = getShortLocaleLabel(localization.locale);
  const imeShort = t.envBar.imeShort[experience.ime_preset];
  const imeTitleValue =
    mode === "guided"
      ? stripImeTechnicalJargon(t.step1.imes[experience.ime_preset])
      : t.step1.imes[experience.ime_preset];
  const kbShort = localization.keyboard_layout.toUpperCase();
  const kbFull =
    t.accountExtras.keyboardLayouts[
      localization.keyboard_layout as keyof typeof t.accountExtras.keyboardLayouts
    ] ?? localization.keyboard_layout;
  const routeShort = !isTauri
    ? t.envBar.regionShort[localization.region_profile]
    : useMirrors
      ? t.envBar.regionShort[localization.region_profile]
      : t.envBar.officialOnlyShort;
  const routeFull = !isTauri
    ? t.regions[localization.region_profile]
    : useMirrors
      ? t.regions[localization.region_profile]
      : t.accountExtras.useMirrorsOffSummary;
  const activeProxyUrl =
    proxy.http_url?.trim() || proxy.https_url?.trim() || "";
  const activeProxyHost =
    isTauri && proxy.mode === "manual" && activeProxyUrl
      ? formatSafeHost(activeProxyUrl)
      : "";
  const activeProxyScope = proxy.apply_to_target
    ? t.step2.proxyScopeBothShort
    : t.step2.proxyScopeHostOnlyShort;

  return (
    <>
      <section
        aria-label={t.envBar.ariaLabel}
        data-testid="environment-bar"
        className={`rounded-xl bg-surface-2 border border-border-subtle shadow-card px-3 py-2 flex flex-wrap items-center justify-between gap-2 ${className}`}
      >
        <div className="flex flex-wrap items-center gap-1.5 min-w-0 text-xs">
          <Globe
            className="w-3.5 h-3.5 text-accent-fg shrink-0"
            aria-hidden="true"
          />

          {isTauri && (
            <span
              title={`${t.step2.locale}: ${localeFull} (${localization.locale})`}
              className="px-2 py-0.5 rounded-md bg-surface-well border border-border-subtle text-fg-primary font-medium truncate max-w-[140px]"
            >
              {localeCompact}
            </span>
          )}

          <span
            title={`${t.step1.imeLabel}: ${imeTitleValue}`}
            className="px-2 py-0.5 rounded-md bg-surface-well border border-border-subtle text-fg-primary font-medium"
          >
            {imeShort}
          </span>

          {isTauri && (
            <span
              title={`${t.step2.keyboard}: ${kbFull}`}
              className="px-2 py-0.5 rounded-md bg-surface-well border border-border-subtle text-fg-secondary font-mono text-[11px]"
            >
              {kbShort}
            </span>
          )}

          {!(mode === "expert" && !isTauri) && (
            <span
              title={`${t.regionLabel}: ${routeFull}`}
              className="px-2 py-0.5 rounded-md bg-accent-soft border border-accent-border text-accent-fg font-medium"
            >
              {routeShort}
            </span>
          )}

          {activeProxyHost && (
            <span
              data-testid="env-proxy-badge"
              title={`${t.envBar.proxyBadge}: ${activeProxyHost} (${activeProxyScope})`}
              className="px-2 py-0.5 rounded-md bg-surface-well border border-border-subtle text-fg-secondary font-medium text-[11px]"
            >
              {t.envBar.proxyBadge}
            </span>
          )}

          {isModifiedFromHost && (
            <span
              data-testid="env-modified-badge"
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-warning-soft text-warning-fg border border-warning-border text-[11px] font-medium"
            >
              <AlertTriangle className="w-3 h-3 shrink-0" aria-hidden="true" />
              <span>{t.envBar.modifiedFromHostBadge}</span>
            </span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-1.5 shrink-0">
          {isModifiedFromHost && (
            <Button
              variant="secondary"
              size="sm"
              disabled={isBusy}
              onClick={resetEnvironmentToHostDefaults}
              data-testid="env-reset-host-btn"
            >
              <RotateCcw className="w-3 h-3" aria-hidden="true" />
              <span>{t.envBar.resetToHostBtn}</span>
            </Button>
          )}

          {mode === "guided" ? (
            <Button
              variant="secondary"
              size="sm"
              disabled={isBusy}
              onClick={() => openEnvModal()}
              data-testid="env-bar-adjust-btn"
            >
              <SlidersHorizontal className="w-3 h-3" aria-hidden="true" />
              <span>{t.envBar.adjustBtn}</span>
            </Button>
          ) : isTauri ? (
            <>
              <Button
                variant="secondary"
                size="sm"
                disabled={isBusy}
                onClick={() => jumpToField("system", "gfl-input-locale")}
                data-testid="env-bar-jump-system"
              >
                {t.envBar.jumpLocalizationBtn}
              </Button>
              <Button
                variant="secondary"
                size="sm"
                disabled={isBusy}
                onClick={() => jumpToField("account", "gfl-select-region")}
                data-testid="env-bar-jump-network"
              >
                {t.envBar.jumpNetworkBtn}
              </Button>
            </>
          ) : (
            <label className="inline-flex items-center gap-1.5 text-xs text-fg-secondary">
              <span className="font-medium">{t.envBar.webRegionInlineLabel}</span>
              <select
                id="gfl-web-select-region"
                aria-label={t.regionLabel}
                disabled={isBusy}
                value={localization.region_profile}
                onChange={(e) => switchRegion(e.target.value as RegionProfile)}
                className="gfl-touch-target rounded-lg bg-surface-well border border-border-control hover:border-fg-muted focus:border-accent-solid px-2 py-1 text-xs text-fg-primary cursor-pointer transition disabled:opacity-50 disabled:cursor-not-allowed"
              >
                {REGION_OPTIONS.map((r) => (
                  <option key={r} value={r}>
                    {t.regions[r]}
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>
      </section>

      {mode === "guided" && (
        <Modal
          open={envModalOpen}
          onClose={handleCloseEnvModal}
          labelledBy="gfl-env-modal-title"
          srTitle={t.envBar.modalTitle}
          lockClose={isBusy}
          maxWidthClass="max-w-2xl"
          onOpenAutoFocus={(event) => {
            if (envModalFocusDomId) {
              // Prevent Radix from stealing focus back to the first focusable control while
              // the effect expands any collapsed Disclosure and focuses `envModalFocusDomId`.
              event.preventDefault();
            }
          }}
        >
          <div className="rounded-2xl bg-surface-1 border border-border-subtle shadow-elevated p-4 sm:p-5 space-y-4">
            <div className="flex items-start justify-between gap-3">
              <div className="space-y-1 min-w-0">
                <h2
                  id="gfl-env-modal-title"
                  className="text-base font-bold text-fg-primary"
                >
                  {t.envBar.modalTitle}
                </h2>
                <p className="text-xs text-fg-muted leading-relaxed">
                  {t.envBar.modalSubtitle}
                </p>
              </div>
              <button
                type="button"
                disabled={isBusy}
                onClick={handleCloseEnvModal}
                aria-label={t.recipes.close}
                className="gfl-touch-target p-1.5 rounded-lg text-fg-muted hover:text-fg-primary hover:bg-surface-hover transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
              >
                <X className="w-4 h-4" aria-hidden="true" />
              </button>
            </div>

            <div className="space-y-3">
              <LocalizationInputCard
                isTauri={isTauri}
                guided
                compact
                focusDomId={envModalFocusDomId}
              />
              <DownloadNetworkCard
                isTauri={isTauri}
                compact
                focusDomId={envModalFocusDomId}
              />
            </div>

            {confirmingResetAll ? (
              <div
                ref={resetConfirmRegionRef}
                role="region"
                aria-labelledby="gfl-env-reset-all-title"
                aria-describedby="gfl-env-reset-all-body"
                data-testid="env-reset-all-confirm"
                className="rounded-xl bg-danger-soft border border-danger-border p-3 space-y-2.5"
              >
                <div className="space-y-1">
                  <h3
                    id="gfl-env-reset-all-title"
                    className="flex items-center gap-1.5 text-xs font-semibold text-danger-fg"
                  >
                    <AlertTriangle
                      className="w-3.5 h-3.5 shrink-0"
                      aria-hidden="true"
                    />
                    <span>{t.studio.resetModalTitle}</span>
                  </h3>
                  <p
                    id="gfl-env-reset-all-body"
                    className="text-xs text-fg-secondary leading-relaxed"
                  >
                    {t.studio.resetModalBody}
                  </p>
                </div>
                <div className="flex flex-wrap items-center justify-end gap-2">
                  <Button
                    ref={resetCancelBtnRef}
                    variant="secondary"
                    size="sm"
                    disabled={isBusy}
                    onClick={() => setConfirmingResetAll(false)}
                  >
                    {t.step4.cancel}
                  </Button>
                  <Button
                    variant="danger"
                    size="sm"
                    disabled={isBusy}
                    onClick={() => {
                      resetSavedPreferences();
                      handleCloseEnvModal();
                    }}
                  >
                    {t.studio.resetModalConfirm}
                  </Button>
                </div>
              </div>
            ) : (
              <div className="flex flex-wrap items-center justify-between gap-2 pt-3 border-t border-border-subtle">
                <div className="flex flex-wrap items-center gap-2">
                  {isTauri && hostInfo && (
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={isBusy}
                      onClick={resetEnvironmentToHostDefaults}
                    >
                      <RotateCcw className="w-3.5 h-3.5" aria-hidden="true" />
                      {t.envBar.resetToHostBtn}
                    </Button>
                  )}
                  <Button
                    ref={resetAllBtnRef}
                    variant="ghost"
                    size="sm"
                    disabled={isBusy}
                    data-testid="env-reset-all-btn"
                    onClick={() => setConfirmingResetAll(true)}
                  >
                    {t.envBar.resetAllPrefsBtn}
                  </Button>
                </div>
                <Button
                  variant="primary"
                  size="sm"
                  disabled={isBusy}
                  onClick={handleCloseEnvModal}
                >
                  {t.guided.setupStep.regionDoneBtn}
                </Button>
              </div>
            )}
          </div>
        </Modal>
      )}
    </>
  );
}
