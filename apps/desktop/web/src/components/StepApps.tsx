import { useEffect, useState } from "react";
import {
  BadgeCheck,
  Check,
  ExternalLink,
  Package,
  Search,
  Trash2,
  X,
} from "lucide-react";
import { pickI18n } from "../i18n";
import {
  computePresetProgress,
  isRegionAllowed,
  resolveAppOfflineTier,
  type OfflineTierBadge,
} from "../lib/softwareModel";
import { useAppStore } from "../store/appStore";
import { AppsCapabilitiesCard } from "./AppsCapabilitiesCard";
import { Button } from "./ui/Button";

function resolveHonestBadge(
  tier: OfflineTierBadge,
  vaultEnabled: boolean,
  t: ReturnType<typeof useAppStore.getState>["t"],
): { text: string; className: string } {
  if (tier === "online_stage2_apt") {
    return {
      text: t.apps.badges.online_stage2_apt,
      className: "bg-warning-soft text-warning-fg border-warning-border",
    };
  }
  if (tier === "online_guided") {
    return {
      text: t.apps.badges.online_guided,
      className: "bg-info-soft text-info-fg border-info-border",
    };
  }
  if (vaultEnabled) {
    return {
      text: t.apps.badges[tier],
      className: "bg-success-soft text-success-fg border-success-border",
    };
  }
  // Honest badge when Offline Vault is OFF: app will install online on first boot.
  const onlineKey =
    tier === "offline_apt"
      ? "online_if_vault_off_apt"
      : tier === "offline_vendor_apt"
        ? "online_if_vault_off_vendor"
        : "online_if_vault_off_flatpak";
  return {
    text: t.apps.badges[onlineKey],
    className: "bg-info-soft text-info-fg border-info-border",
  };
}

export function StepApps() {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const isTauri = useAppStore((s) => s.isTauri);
  const catalog = useAppStore((s) => s.catalog);
  const distroId = useAppStore((s) => s.distroId);
  const localization = useAppStore((s) => s.localization);
  const software = useAppStore((s) => s.software);
  const output = useAppStore((s) => s.output);
  const togglePreset = useAppStore((s) => s.togglePreset);
  const toggleCuratedApp = useAppStore((s) => s.toggleCuratedApp);
  const toggleFlatpakApp = useAppStore((s) => s.toggleFlatpakApp);
  const clearSelectedApps = useAppStore((s) => s.clearSelectedApps);
  const flathubQuery = useAppStore((s) => s.flathubQuery);
  const flathubResults = useAppStore((s) => s.flathubResults);
  const flathubSearching = useAppStore((s) => s.flathubSearching);
  const searchFlathub = useAppStore((s) => s.searchFlathub);

  const [localQuery, setLocalQuery] = useState(flathubQuery);
  const [showSelectedOnly, setShowSelectedOnly] = useState(false);
  const [verifiedOnly, setVerifiedOnly] = useState(false);

  useEffect(() => {
    setLocalQuery(flathubQuery);
  }, [flathubQuery]);

  useEffect(() => {
    if (localQuery === flathubQuery) return;
    const handle = window.setTimeout(() => {
      void searchFlathub(localQuery);
    }, 250);
    return () => window.clearTimeout(handle);
  }, [localQuery, flathubQuery, searchFlathub]);

  const distro =
    catalog.distros.find((d) => d.id === distroId) ?? catalog.distros[0];
  const vaultEnabled = Boolean(output.bundle_offline_packages);
  const curatedFlatpakToId = new Map<string, string>();
  for (const app of catalog.curated_apps) {
    const inst = app.installers[distro?.family ?? "ubuntu"];
    if (inst?.kind === "flatpak") {
      curatedFlatpakToId.set(inst.app_id, app.id);
    }
  }
  const visiblePresets = catalog.curated_presets.filter((p) =>
    isRegionAllowed(p.regions, localization.region_profile),
  );
  const regionCuratedApps = catalog.curated_apps.filter(
    (a) =>
      isRegionAllowed(a.regions, localization.region_profile) ||
      software.curated_ids.includes(a.id),
  );
  const visibleCuratedApps = showSelectedOnly
    ? regionCuratedApps.filter((a) => software.curated_ids.includes(a.id))
    : regionCuratedApps;
  const isFlathubCardSelected = (appId: string) => {
    const curatedId = curatedFlatpakToId.get(appId);
    return (
      software.flatpak_ids.includes(appId) ||
      (curatedId ? software.curated_ids.includes(curatedId) : false)
    );
  };
  const visibleFlathubResults = flathubResults.filter((c) => {
    if (verifiedOnly && !c.verified) return false;
    if (showSelectedOnly && !isFlathubCardSelected(c.app_id)) return false;
    return true;
  });
  const totalSelected =
    software.curated_ids.length + software.flatpak_ids.length;

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">{t.apps.title}</h1>
          <p className="text-sm text-fg-secondary mt-1">
            {isTauri ? t.apps.subtitle : t.apps.webSubtitle}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex rounded-lg border border-border-control bg-surface-1 p-0.5 text-xs">
            <button
              type="button"
              aria-pressed={!showSelectedOnly}
              onClick={() => setShowSelectedOnly(false)}
              className={`gfl-touch-target px-2 py-1 rounded-md font-medium cursor-pointer transition ${
                !showSelectedOnly
                  ? "bg-surface-2 text-fg-primary shadow-sm"
                  : "text-fg-secondary hover:text-fg-primary"
              }`}
            >
              {t.apps.filterAll}
            </button>
            <button
              type="button"
              aria-pressed={showSelectedOnly}
              onClick={() => setShowSelectedOnly(true)}
              className={`gfl-touch-target px-2 py-1 rounded-md font-medium cursor-pointer transition ${
                showSelectedOnly
                  ? "bg-surface-2 text-fg-primary shadow-sm"
                  : "text-fg-secondary hover:text-fg-primary"
              }`}
            >
              {t.apps.filterSelected} ({totalSelected})
            </button>
          </div>
          {totalSelected > 0 && (
            <Button
              variant="ghost"
              size="sm"
              leftIcon={<Trash2 className="w-3.5 h-3.5" aria-hidden="true" />}
              onClick={clearSelectedApps}
            >
              {t.apps.clearAll}
            </Button>
          )}
        </div>
      </div>

      {/* System Capabilities, Region/IME, Drivers & Offline/Mirror Delivery */}
      <AppsCapabilitiesCard />

      {/* Additive Starter App Packs */}
      <section className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-sm font-semibold">{t.apps.presetsTitle}</h2>
          <span className="text-[11px] text-fg-muted">{t.apps.presetsHint}</span>
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          {visiblePresets.map((preset) => {
            const prog = computePresetProgress(preset, software);
            return (
              <button
                key={preset.id}
                type="button"
                aria-pressed={prog.state === "all"}
                onClick={() => togglePreset(preset.id)}
                className={`text-left p-3.5 rounded-xl border transition cursor-pointer shadow-card space-y-1 ${
                  prog.state === "all"
                    ? "bg-accent-soft border-accent-solid"
                    : prog.state === "partial"
                      ? "bg-surface-2 border-accent-border"
                      : "bg-surface-2 border-border-subtle hover:border-border-control"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-semibold text-sm">
                    {pickI18n(preset.name_i18n, uiLang, preset.id)}
                  </span>
                  <span className="text-[11px] font-mono text-fg-secondary">
                    {prog.selected}/{prog.total}
                  </span>
                </div>
                <p className="text-xs text-fg-secondary">
                  {t.apps.presetDescOverrides[preset.id] ??
                    pickI18n(preset.description_i18n, uiLang)}
                </p>
              </button>
            );
          })}
        </div>
      </section>

      {/* Curated Software with Dynamic Honest Delivery Badges */}
      <section className="space-y-2.5">
        <h2 className="text-sm font-semibold">{t.apps.curatedTitle}</h2>
        {visibleCuratedApps.length === 0 ? (
          <p className="text-xs text-fg-muted p-3 rounded-lg bg-surface-2 border border-border-subtle">
            {t.apps.curatedEmptySelected}
          </p>
        ) : (
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          {visibleCuratedApps.map((app) => {
            const checked = software.curated_ids.includes(app.id);
            const tier = resolveAppOfflineTier(app, distro);
            const badge = resolveHonestBadge(tier, vaultEnabled, t);
            return (
              <button
                key={app.id}
                type="button"
                aria-pressed={checked}
                onClick={() => toggleCuratedApp(app.id)}
                className={`text-left p-3 rounded-xl border transition cursor-pointer flex items-start justify-between gap-2.5 ${
                  checked
                    ? "bg-accent-soft border-accent-solid"
                    : "bg-surface-2 border-border-subtle hover:border-border-control"
                }`}
              >
                <div className="min-w-0 space-y-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="font-semibold text-sm">
                      {t.apps.appNameOverrides[app.id] ?? app.name}
                    </span>
                    <span
                      className={`inline-flex items-center gap-1 text-[10.5px] font-medium px-1.5 py-0.5 rounded border ${badge.className}`}
                    >
                      {tier === "online_guided" && (
                        <ExternalLink className="w-2.5 h-2.5" aria-hidden="true" />
                      )}
                      {badge.text}
                    </span>
                  </div>
                  <p className="text-xs text-fg-secondary line-clamp-2">
                    {t.apps.appDescOverrides[app.id] ??
                      pickI18n(app.description_i18n, uiLang)}
                  </p>
                </div>
                <span
                  aria-hidden="true"
                  className={`w-5 h-5 rounded-md border flex items-center justify-center shrink-0 mt-0.5 ${
                    checked
                      ? "bg-accent-solid border-accent-solid text-accent-on"
                      : "bg-surface-1 border-border-control"
                  }`}
                >
                  {checked && <Check className="w-3.5 h-3.5" />}
                </span>
              </button>
            );
          })}
        </div>
        )}
      </section>

      {/* Flathub Search + Selected Chips + Verified/Community Filter */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-sm font-semibold">{t.apps.flathubTitle}</h2>
          <div className="flex items-center gap-2">
            {flathubSearching && (
              <span className="text-xs text-fg-muted">{t.apps.searching}</span>
            )}
            <label className="inline-flex items-center gap-1.5 text-xs text-fg-secondary cursor-pointer select-none">
              <input
                type="checkbox"
                checked={verifiedOnly}
                onChange={(e) => setVerifiedOnly(e.target.checked)}
                className="accent-accent-solid"
              />
              <span>{t.apps.flathubVerifiedOnly}</span>
            </label>
          </div>
        </div>

        {/* Removable Selected Flatpak Chips */}
        {software.flatpak_ids.length > 0 && (
          <div className="space-y-1.5">
            <div className="text-[11px] font-medium text-fg-secondary">
              {t.apps.selectedFlatpaksTitle} ({software.flatpak_ids.length})
            </div>
            <div className="flex flex-wrap gap-1.5">
              {software.flatpak_ids.map((id) => (
                <span
                  key={id}
                  className="inline-flex items-center gap-1 pl-2 pr-1 py-0.5 rounded-full bg-accent-soft border border-accent-border text-[11px] font-mono text-accent-fg"
                >
                  <span>{id}</span>
                  <button
                    type="button"
                    aria-label={t.apps.removeFlatpak(id)}
                    onClick={() => toggleFlatpakApp(id)}
                    className="gfl-touch-target p-0.5 rounded-full hover:bg-surface-hover cursor-pointer inline-flex items-center justify-center"
                  >
                    <X className="w-3 h-3" aria-hidden="true" />
                  </button>
                </span>
              ))}
            </div>
          </div>
        )}

        <div className="relative">
          <Search
            className="w-4 h-4 text-fg-muted absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none"
            aria-hidden="true"
          />
          <input
            type="search"
            aria-label={t.apps.flathubTitle}
            placeholder={t.apps.flathubPlaceholder}
            value={localQuery}
            onChange={(e) => setLocalQuery(e.target.value)}
            className="w-full h-9 pl-9 pr-3 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
          />
        </div>

        {!flathubSearching && visibleFlathubResults.length === 0 ? (
          <p className="text-xs text-fg-muted p-3 rounded-lg bg-surface-1 border border-border-subtle">
            {t.apps.flathubEmpty}
          </p>
        ) : (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 max-h-72 overflow-y-auto pr-0.5">
            {visibleFlathubResults.map((card) => {
              const checked = isFlathubCardSelected(card.app_id);
              const safeIcon =
                card.icon_url && /^https:\/\//i.test(card.icon_url)
                  ? card.icon_url
                  : null;
              return (
                <button
                  key={card.app_id}
                  type="button"
                  aria-pressed={checked}
                  onClick={() => toggleFlatpakApp(card.app_id)}
                  className={`text-left p-2.5 rounded-lg border transition cursor-pointer flex items-start justify-between gap-2.5 ${
                    checked
                      ? "bg-accent-soft border-accent-solid"
                      : "bg-surface-1 border-border-subtle hover:border-border-control"
                  }`}
                >
                  <div className="flex items-start gap-2.5 min-w-0">
                    {safeIcon ? (
                      <img
                        src={safeIcon}
                        alt=""
                        width={28}
                        height={28}
                        loading="lazy"
                        className="w-7 h-7 rounded-md shrink-0 object-contain bg-surface-2 p-0.5"
                      />
                    ) : (
                      <span
                        aria-hidden="true"
                        className="w-7 h-7 rounded-md shrink-0 bg-surface-2 border border-border-subtle flex items-center justify-center text-fg-muted"
                      >
                        <Package className="w-3.5 h-3.5" />
                      </span>
                    )}
                    <div className="min-w-0 space-y-0.5">
                      <div className="text-xs font-semibold flex flex-wrap items-center gap-1 min-w-0">
                        <span className="truncate">{card.name}</span>
                        {card.verified ? (
                          <span className="inline-flex items-center gap-0.5 text-[10px] font-medium px-1 py-0.2 rounded bg-accent-soft text-accent-fg border border-accent-border">
                            <BadgeCheck className="w-3 h-3 shrink-0" aria-hidden="true" />
                            {t.apps.flathubVerified}
                          </span>
                        ) : (
                          <span className="inline-flex items-center text-[10px] font-medium px-1 py-0.2 rounded bg-surface-2 text-fg-secondary border border-border-subtle">
                            {t.apps.flathubCommunity}
                          </span>
                        )}
                      </div>
                      {card.summary && (
                        <div className="text-[11px] text-fg-secondary line-clamp-2">
                          {card.summary}
                        </div>
                      )}
                      <div className="text-[10.5px] font-mono text-fg-muted truncate">
                        {card.app_id}
                      </div>
                    </div>
                  </div>
                  <span
                    aria-hidden="true"
                    className={`w-4 h-4 rounded border flex items-center justify-center shrink-0 mt-0.5 ${
                      checked
                        ? "bg-accent-solid border-accent-solid text-accent-on"
                        : "bg-surface-2 border-border-control"
                    }`}
                  >
                    {checked && <Check className="w-3 h-3" />}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
