import { useEffect, useState } from "react";
import { BadgeCheck, Check, ExternalLink, HardDriveDownload, Package, Search, Trash2 } from "lucide-react";
import { pickI18n } from "../i18n";
import {
  computePresetProgress,
  isRegionAllowed,
  resolveAppOfflineTier,
  type OfflineTierBadge,
} from "../lib/softwareModel";
import { useAppStore } from "../store/appStore";
import { Button } from "./ui/Button";
import { Toggle } from "./ui/Toggle";

function badgeClass(tier: OfflineTierBadge): string {
  switch (tier) {
    case "offline_apt":
    case "offline_vendor_apt":
    case "offline_flatpak":
      return "bg-success-soft text-success-fg border-success-border";
    case "online_stage2_apt":
      return "bg-warning-soft text-warning-fg border-warning-border";
    case "online_guided":
      return "bg-info-soft text-info-fg border-info-border";
  }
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
  const setOutput = useAppStore((s) => s.setOutput);
  const togglePreset = useAppStore((s) => s.togglePreset);
  const toggleCuratedApp = useAppStore((s) => s.toggleCuratedApp);
  const toggleFlatpakApp = useAppStore((s) => s.toggleFlatpakApp);
  const clearSelectedApps = useAppStore((s) => s.clearSelectedApps);
  const flathubQuery = useAppStore((s) => s.flathubQuery);
  const flathubResults = useAppStore((s) => s.flathubResults);
  const flathubSearching = useAppStore((s) => s.flathubSearching);
  const searchFlathub = useAppStore((s) => s.searchFlathub);

  const [localQuery, setLocalQuery] = useState(flathubQuery);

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
  const visiblePresets = catalog.curated_presets.filter((p) =>
    isRegionAllowed(p.regions, localization.region_profile),
  );
  const visibleCuratedApps = catalog.curated_apps.filter((a) =>
    isRegionAllowed(a.regions, localization.region_profile),
  );
  const totalSelected =
    software.curated_ids.length + software.flatpak_ids.length;

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">{t.apps.title}</h1>
          <p className="text-sm text-fg-secondary mt-1">{t.apps.subtitle}</p>
        </div>
        <div className="flex items-center gap-2">
          <span className="text-xs font-mono px-2 py-1 rounded-lg bg-accent-soft text-accent-fg border border-accent-border">
            {totalSelected} {t.apps.selectedCount}
          </span>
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

      {/* Starter Presets */}
      <section className="space-y-2.5">
        <h2 className="text-sm font-semibold">{t.apps.presetsTitle}</h2>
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
                  {pickI18n(preset.description_i18n, uiLang)}
                </p>
              </button>
            );
          })}
        </div>
      </section>

      {/* Curated Software with 3-Tier Honest Badges */}
      <section className="space-y-2.5">
        <h2 className="text-sm font-semibold">{t.apps.curatedTitle}</h2>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          {visibleCuratedApps.map((app) => {
            const checked = software.curated_ids.includes(app.id);
            const tier = resolveAppOfflineTier(app, distro);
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
                    <span className="font-semibold text-sm">{app.name}</span>
                    <span
                      className={`inline-flex items-center gap-1 text-[10.5px] font-medium px-1.5 py-0.5 rounded border ${badgeClass(tier)}`}
                    >
                      {tier === "online_guided" && (
                        <ExternalLink className="w-2.5 h-2.5" aria-hidden="true" />
                      )}
                      {t.apps.badges[tier]}
                    </span>
                  </div>
                  <p className="text-xs text-fg-secondary line-clamp-2">
                    {pickI18n(app.description_i18n, uiLang)}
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
      </section>

      {/* Flathub Search */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-sm font-semibold">{t.apps.flathubTitle}</h2>
          {flathubSearching && (
            <span className="text-xs text-fg-muted">{t.apps.searching}</span>
          )}
        </div>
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
        {!flathubSearching && flathubResults.length === 0 ? (
          <p className="text-xs text-fg-muted p-3 rounded-lg bg-surface-1 border border-border-subtle">
            {t.apps.flathubEmpty}
          </p>
        ) : (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 max-h-72 overflow-y-auto pr-0.5">
            {flathubResults.map((card) => {
              const checked = software.flatpak_ids.includes(card.app_id);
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
                    <div className="min-w-0">
                      <div className="text-xs font-semibold flex items-center gap-1 min-w-0">
                        <span className="truncate">{card.name}</span>
                        {card.verified && (
                          <BadgeCheck
                            className="w-3.5 h-3.5 text-accent-fg shrink-0"
                            aria-label={t.apps.flathubVerified}
                          />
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

      {/* Offline Vault Toggle */}
      {isTauri && output.mode !== "vm_seed" && (
        <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card flex items-start gap-3">
          <HardDriveDownload
            className="w-5 h-5 text-accent-fg shrink-0 mt-0.5"
            aria-hidden="true"
          />
          <div className="flex-1 min-w-0">
            <Toggle
              checked={Boolean(output.bundle_offline_packages)}
              onChange={(v) => setOutput({ bundle_offline_packages: v })}
              label={t.apps.offlineVaultTitle}
              description={t.apps.offlineVaultDesc}
            />
          </div>
        </section>
      )}
    </div>
  );
}
