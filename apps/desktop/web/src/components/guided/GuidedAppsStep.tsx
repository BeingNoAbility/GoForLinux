import { useEffect, useMemo, useState } from "react";
import {
  Check,
  HardDriveDownload,
  Loader2,
  Search,
  Trash2,
  X,
} from "lucide-react";
import {
  CURATED_NATIVE_META,
  PRESET_FLATPAK_SEEDS,
  deriveMonogram,
  localizeFlatpakCard,
  mapCuratedCategoryToUnified,
  mapFlathubCategoryToUnified,
  resolveSeedText,
  type UnifiedAppCategory,
} from "../../data/presetFlatpakSeeds";
import { pickI18n } from "../../i18n";
import {
  isRegionAllowed,
  resolveAppInstallBadge,
} from "../../lib/softwareModel";
import {
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../../state/wizardStore";
import type { FlathubAppCard } from "../../types/gfl";
import { Button } from "../ui/Button";
import { TextInput } from "../ui/Field";
import { Tabs } from "../ui/Tabs";

interface GuidedAppItem {
  key: string;
  kind: "curated" | "flatpak";
  id: string;
  name: string;
  summary: string;
  category: Exclude<UnifiedAppCategory, "all">;
  iconUrl: string | null;
  monogram: string;
  selected: boolean;
  isBuiltIn: boolean;
  cardRef?: FlathubAppCard;
}

const CATEGORY_ORDER: UnifiedAppCategory[] = [
  "all",
  "browser",
  "social_office",
  "media",
  "gaming",
  "dev_creator",
];

function GuidedAppIcon({
  iconUrl,
  monogram,
  name,
  selected,
}: {
  iconUrl: string | null;
  monogram: string;
  name: string;
  selected: boolean;
}) {
  const [imgState, setImgState] = useState<"loading" | "loaded" | "failed">(
    "loading",
  );

  useEffect(() => {
    setImgState("loading");
  }, [iconUrl]);

  const showImg = Boolean(iconUrl && imgState !== "failed");

  return (
    <div
      className={`relative w-10 h-10 rounded-xl flex items-center justify-center text-xs font-mono font-semibold shrink-0 border overflow-hidden transition ${
        selected
          ? "bg-accent-soft border-accent-border text-accent-fg"
          : "bg-surface-well border-border-subtle text-fg-secondary"
      }`}
    >
      <span aria-hidden="true">{monogram}</span>
      {showImg && (
        <img
          src={iconUrl!}
          alt={name}
          loading="lazy"
          onLoad={() => setImgState("loaded")}
          onError={() => setImgState("failed")}
          className={`absolute inset-0 w-full h-full bg-surface-well p-1 object-contain transition-opacity duration-150 ${
            imgState === "loaded" ? "opacity-100" : "opacity-0"
          }`}
        />
      )}
    </div>
  );
}

export function GuidedAppsStep() {
  const { isTauri, uiLang, t, catalog } = useEnvironment();
  const {
    isBusy,
    distroId,
    localization,
    software,
    selectedAppCount,
    toggleCuratedApp,
    toggleFlatpakApp,
    clearAllSelectedApps,
    output,
    setOutput,
  } = useIntentConfig();
  const {
    knownFlatpaks,
    flathubQuery,
    setFlathubQuery,
    flathubCategory,
    setFlathubCategory,
    flathubResults,
    flathubSearching,
  } = useDiagnostics();

  const region = localization.region_profile;
  const currentDistro = useMemo(
    () =>
      catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0],
    [catalog, distroId],
  );

  const curatedApps = useMemo(
    () =>
      (catalog?.curated_apps ?? []).filter((a) =>
        isRegionAllowed(a.regions, region),
      ),
    [catalog, region],
  );

  const getAppLabel = (kind: "curated" | "flatpak", id: string): string => {
    if (kind === "curated") {
      const meta = CURATED_NATIVE_META[id];
      if (meta) return resolveSeedText(meta.shortName, uiLang);
      return catalog?.curated_apps.find((a) => a.id === id)?.name ?? id;
    }
    const seed = PRESET_FLATPAK_SEEDS[id];
    if (seed) return resolveSeedText(seed.shortName, uiLang, seed.name);
    return knownFlatpaks[id]?.name ?? id;
  };

  const items = useMemo<GuidedAppItem[]>(() => {
    const q = flathubQuery.trim().toLowerCase();
    const out: GuidedAppItem[] = [];
    const seenFlatpaks = new Set<string>();

    for (const app of curatedApps) {
      const meta = CURATED_NATIVE_META[app.id];
      const localizedName = meta
        ? resolveSeedText(meta.shortName, uiLang, app.name)
        : app.name;
      const summary = pickI18n(app.description_i18n, uiLang, app.name);
      const cat = mapCuratedCategoryToUnified(app.id, app.category);
      const delegatedFlatpakId =
        meta?.delegatedFlatpakId ??
        (currentDistro &&
        app.installers[currentDistro.family]?.kind === "flatpak"
          ? (
              app.installers[currentDistro.family] as {
                kind: "flatpak";
                app_id: string;
              }
            ).app_id
          : app.immutable_installer?.kind === "flatpak"
            ? app.immutable_installer.app_id
            : undefined);
      const delegatedIconUrl = delegatedFlatpakId
        ? (knownFlatpaks[delegatedFlatpakId]?.icon_url ?? null)
        : null;

      if (
        delegatedFlatpakId &&
        !software.flatpak_ids.includes(delegatedFlatpakId)
      ) {
        seenFlatpaks.add(delegatedFlatpakId);
      }

      const matchesQuery =
        !q ||
        localizedName.toLowerCase().includes(q) ||
        app.name.toLowerCase().includes(q) ||
        app.id.toLowerCase().includes(q) ||
        summary.toLowerCase().includes(q);
      const matchesCat =
        flathubCategory === "all" || flathubCategory === cat;

      if (matchesQuery && matchesCat) {
        out.push({
          key: `curated:${app.id}`,
          kind: "curated",
          id: app.id,
          name: localizedName,
          summary,
          category: cat,
          iconUrl: delegatedIconUrl,
          monogram: meta?.monogram ?? deriveMonogram(app.name, app.id),
          selected: software.curated_ids.includes(app.id),
          isBuiltIn: resolveAppInstallBadge(app, currentDistro) === "pre_baked",
        });
      }
    }

    const candidateFlatpaks: FlathubAppCard[] = [...flathubResults];

    for (const seed of Object.values(PRESET_FLATPAK_SEEDS)) {
      if (
        seed.cnScoped &&
        region !== "cn" &&
        !software.flatpak_ids.includes(seed.app_id)
      ) {
        continue;
      }
      if (!candidateFlatpaks.some((c) => c.app_id === seed.app_id)) {
        const hydrated = knownFlatpaks[seed.app_id];
        candidateFlatpaks.push(
          hydrated ?? {
            app_id: seed.app_id,
            name:
              uiLang === "en"
                ? seed.name
                : resolveSeedText(seed.shortName, uiLang, seed.name),
            summary: resolveSeedText(seed.summary, uiLang, seed.summary.en),
            icon_url: null,
            category: seed.flathubCategory,
            developer: seed.developer,
            verified: seed.verified,
          },
        );
      }
    }

    for (const card of candidateFlatpaks) {
      if (seenFlatpaks.has(card.app_id)) continue;
      seenFlatpaks.add(card.app_id);

      const localizedCard = localizeFlatpakCard(card, uiLang);
      const seed = PRESET_FLATPAK_SEEDS[card.app_id];
      const displayName = localizedCard.name;
      const displaySummary = localizedCard.summary;
      const cat = mapFlathubCategoryToUnified(card.app_id, card.category);
      const matchesQuery =
        !q ||
        displayName.toLowerCase().includes(q) ||
        card.name.toLowerCase().includes(q) ||
        card.app_id.toLowerCase().includes(q) ||
        displaySummary.toLowerCase().includes(q);
      const matchesCat =
        flathubCategory === "all" || flathubCategory === cat;

      if (matchesQuery && matchesCat) {
        out.push({
          key: `flatpak:${card.app_id}`,
          kind: "flatpak",
          id: card.app_id,
          name: displayName,
          summary: displaySummary,
          category: cat,
          iconUrl:
            localizedCard.icon_url ??
            knownFlatpaks[card.app_id]?.icon_url ??
            null,
          monogram: seed?.monogram ?? deriveMonogram(displayName, card.app_id),
          selected: software.flatpak_ids.includes(card.app_id),
          isBuiltIn: false,
          cardRef: localizedCard,
        });
      }
    }

    return out;
  }, [
    curatedApps,
    currentDistro,
    flathubCategory,
    flathubQuery,
    flathubResults,
    knownFlatpaks,
    region,
    software.curated_ids,
    software.flatpak_ids,
    uiLang,
  ]);

  return (
    <fieldset
      disabled={isBusy}
      className="space-y-5 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
    >
      <div className="space-y-1.5 text-center sm:text-left">
        <h1 className="text-xl sm:text-2xl font-bold text-fg-primary tracking-tight">
          {t.guided.appsStep.title}
        </h1>
        <p className="text-sm text-fg-secondary leading-relaxed">
          {t.guided.appsStep.subtitle}
        </p>
      </div>

      {/* Clean Selected Apps Chip Bar */}
      <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-3.5 sm:p-4 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-xs sm:text-[13px]">
            <span className="font-semibold text-fg-primary">
              {t.guided.appsStep.selectedPrefix}
            </span>
            <span
              className={`font-mono tabular-nums px-2 py-0.5 rounded-full text-xs font-semibold ${
                selectedAppCount > 0
                  ? "bg-accent-soft text-accent-fg border border-accent-border"
                  : "bg-surface-well text-fg-muted"
              }`}
            >
              {selectedAppCount} {t.guided.appsStep.selectedUnit}
            </span>
            {selectedAppCount === 0 && (
              <span className="text-fg-muted">
                {t.guided.appsStep.noneSelected}
              </span>
            )}
          </div>

          {selectedAppCount > 0 && (
            <Button
              variant="ghost"
              size="sm"
              onClick={clearAllSelectedApps}
              leftIcon={<Trash2 className="w-3.5 h-3.5" />}
            >
              {t.guided.appsStep.clearBtn}
            </Button>
          )}
        </div>

        {selectedAppCount > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-1">
            {software.curated_ids.map((id) => (
              <button
                key={`chip-cur-${id}`}
                type="button"
                onClick={() => toggleCuratedApp(id)}
                className="gfl-touch-target min-h-7 py-1 px-2.5 rounded-full bg-accent-soft hover:bg-accent-soft-strong border border-accent-border text-xs font-medium text-fg-primary inline-flex items-center gap-1.5 transition cursor-pointer select-none"
              >
                <span>{getAppLabel("curated", id)}</span>
                <X className="w-3 h-3 text-fg-muted" aria-hidden="true" />
              </button>
            ))}
            {software.flatpak_ids.map((id) => (
              <button
                key={`chip-fp-${id}`}
                type="button"
                onClick={() => toggleFlatpakApp(id)}
                className="gfl-touch-target min-h-7 py-1 px-2.5 rounded-full bg-accent-soft hover:bg-accent-soft-strong border border-accent-border text-xs font-medium text-fg-primary inline-flex items-center gap-1.5 transition cursor-pointer select-none"
              >
                <span>{getAppLabel("flatpak", id)}</span>
                <X className="w-3 h-3 text-fg-muted" aria-hidden="true" />
              </button>
            ))}
          </div>
        )}
      </section>

      {/* Search + Category Filter Pills + Clean Jargon-Free App Grid */}
      <section className="rounded-2xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-4">
        <div className="flex flex-col gap-3">
          <div className="relative w-full">
            <Search
              className="w-4 h-4 text-fg-muted absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none"
              aria-hidden="true"
            />
            <TextInput
              type="text"
              aria-label={t.guided.appsStep.searchPlaceholder}
              value={flathubQuery}
              onChange={(e) => setFlathubQuery(e.target.value)}
              placeholder={t.guided.appsStep.searchPlaceholder}
              className={`gfl-touch-target pl-9 ${
                flathubSearching || flathubQuery
                  ? "pr-9 pointer-coarse:pr-11"
                  : "pr-3"
              }`}
            />
            {flathubSearching ? (
              <Loader2 className="w-4 h-4 text-accent-fg animate-spin motion-reduce:animate-none absolute right-3 top-1/2 -translate-y-1/2 pointer-events-none" />
            ) : (
              flathubQuery && (
                <button
                  type="button"
                  onClick={() => setFlathubQuery("")}
                  aria-label={t.v05.apps.clearSearchLabel}
                  className="gfl-touch-target inline-flex items-center justify-center absolute right-1.5 pointer-coarse:right-0 top-1/2 -translate-y-1/2 p-1 rounded-md text-fg-muted hover:text-fg-primary cursor-pointer"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              )
            )}
          </div>

          <Tabs
            value={flathubCategory}
            onValueChange={(v) => setFlathubCategory(v as UnifiedAppCategory)}
            ariaLabel={t.guided.appsStep.title}
            listClassName="flex-wrap max-w-full"
            items={CATEGORY_ORDER.map((cat) => ({
              value: cat,
              label: t.bundleExtras.categories[cat],
            }))}
          />
        </div>

        {items.length === 0 ? (
          <div className="rounded-xl bg-surface-well border border-border-subtle px-4 py-8 text-center space-y-2.5">
            <p className="text-xs text-fg-muted">{t.studio.emptySearchTitle}</p>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => {
                setFlathubQuery("");
                setFlathubCategory("all");
              }}
            >
              {t.studio.emptySearchReset}
            </Button>
          </div>
        ) : (
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
            {items.map((item) => {
              const handleToggle = () => {
                if (item.kind === "curated") {
                  toggleCuratedApp(item.id);
                } else {
                  toggleFlatpakApp(item.cardRef ?? item.id);
                }
              };
              return (
                <button
                  key={item.key}
                  type="button"
                  role="checkbox"
                  aria-checked={item.selected}
                  onClick={handleToggle}
                  className={`gfl-touch-target text-left rounded-xl p-3 border flex items-start justify-between gap-2.5 transition cursor-pointer select-none ${
                    item.selected
                      ? "bg-accent-soft border-accent-solid"
                      : "bg-surface-well hover:bg-surface-hover-soft border-border-subtle"
                  }`}
                >
                  <div className="flex items-start gap-2.5 min-w-0">
                    <GuidedAppIcon
                      iconUrl={item.iconUrl}
                      monogram={item.monogram}
                      name={item.name}
                      selected={item.selected}
                    />
                    <div className="min-w-0 space-y-0.5">
                      <div className="flex items-center gap-1.5 flex-wrap">
                        <span className="text-[13px] font-semibold text-fg-primary truncate">
                          {item.name}
                        </span>
                        {item.isBuiltIn && (
                          <span className="text-[10px] font-semibold px-1.5 py-0.5 rounded-full bg-accent-soft text-accent-fg border border-accent-border shrink-0">
                            {t.guided.appsStep.includedBadge}
                          </span>
                        )}
                      </div>
                      <p className="text-xs text-fg-muted line-clamp-2 leading-snug">
                        {item.summary}
                      </p>
                    </div>
                  </div>

                  <span
                    aria-hidden="true"
                    className={`mt-0.5 w-5 h-5 rounded-full flex items-center justify-center border shrink-0 transition ${
                      item.selected
                        ? "bg-accent-solid border-accent-solid text-accent-on"
                        : "bg-surface-2 border-border-control text-transparent"
                    }`}
                  >
                    <Check className="w-3 h-3 stroke-[3]" />
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </section>

      {/* Desktop-Only Friendly Offline App Pre-Bundling Card */}
      {isTauri && output.mode !== "vm_seed" && (
        <button
          type="button"
          role="checkbox"
          aria-checked={Boolean(output.bundle_offline_packages)}
          onClick={() =>
            setOutput({
              bundle_offline_packages: !Boolean(output.bundle_offline_packages),
            })
          }
          className={`gfl-touch-target w-full text-left rounded-2xl p-4 border-2 shadow-card flex items-start gap-3.5 transition cursor-pointer select-none ${
            output.bundle_offline_packages
              ? "bg-accent-soft border-accent-solid"
              : "bg-surface-2 hover:bg-surface-hover-soft border-border-subtle"
          }`}
        >
          <div
            className={`w-10 h-10 rounded-xl flex items-center justify-center border shrink-0 transition ${
              output.bundle_offline_packages
                ? "bg-accent-solid border-accent-solid text-accent-on"
                : "bg-surface-well border-border-subtle text-accent-fg"
            }`}
          >
            <HardDriveDownload className="w-5 h-5" aria-hidden="true" />
          </div>
          <div className="min-w-0 flex-1 space-y-1">
            <div className="text-sm font-bold text-fg-primary leading-snug">
              {t.guided.appsStep.offlineTitle}
            </div>
            <p className="text-xs text-fg-secondary leading-relaxed">
              {t.guided.appsStep.offlineDesc}
            </p>
          </div>
          <span
            aria-hidden="true"
            className={`mt-1 w-5 h-5 rounded-md flex items-center justify-center border shrink-0 transition ${
              output.bundle_offline_packages
                ? "bg-accent-solid border-accent-solid text-accent-on"
                : "bg-surface-well border-border-control text-transparent"
            }`}
          >
            <Check className="w-3 h-3 stroke-[3]" />
          </span>
        </button>
      )}
    </fieldset>
  );
}
