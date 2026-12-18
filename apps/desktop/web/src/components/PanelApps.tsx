import { useEffect, useMemo, useState } from "react";
import {
  BadgeCheck,
  Boxes,
  Check,
  ChevronDown,
  ChevronUp,
  Gamepad2,
  Info,
  Loader2,
  Minus,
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
} from "../data/presetFlatpakSeeds";
import { pickI18n } from "../i18n";
import {
  isRegionAllowed,
  resolveAppInstallBadge,
  type AppInstallBadgeKind,
} from "../lib/softwareModel";
import {
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import type { FlathubAppCard } from "../types/gfl";
import { Button } from "./ui/Button";
import { TextInput } from "./ui/Field";
import { announceStatus } from "./ui/LiveRegion";
import { Tabs } from "./ui/Tabs";

interface UnifiedCatalogEntry {
  key: string;
  kind: "curated" | "flatpak";
  id: string;
  name: string;
  summary: string;
  category: Exclude<UnifiedAppCategory, "all">;
  iconUrl: string | null;
  monogram: string;
  verified: boolean;
  selected: boolean;
  badgeKind: AppInstallBadgeKind;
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

export function AppIconBadge({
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
      className={`relative w-8 h-8 rounded-lg flex items-center justify-center text-[11px] font-mono font-semibold shrink-0 border overflow-hidden ${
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
          className={`absolute inset-0 w-full h-full bg-surface-well p-0.5 object-contain transition-opacity duration-150 ${
            imgState === "loaded" ? "opacity-100" : "opacity-0"
          }`}
        />
      )}
    </div>
  );
}

export function PanelApps() {
  const { uiLang, t, catalog } = useEnvironment();
  const {
    isBusy,
    distroId,
    localization,
    experience,
    toggleGamingReadyExplicit,
    software,
    selectedAppCount,
    presetStatuses,
    preservedAppsNotice,
    dismissPreservedAppsNotice,
    togglePreset,
    toggleCuratedApp,
    toggleFlatpakApp,
    clearAllSelectedApps,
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

  const [queueOpen, setQueueOpen] = useState(false);
  // Hide DEB/RPM/Flatpak format noise by default for novices; power users can toggle it on.
  const [showPkgFormats, setShowPkgFormats] = useState(false);

  const region = localization.region_profile;
  const currentDistro = useMemo(
    () =>
      catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0],
    [catalog, distroId],
  );

  const visiblePresets = useMemo(
    () =>
      (catalog?.curated_presets ?? []).filter((p) =>
        isRegionAllowed(p.regions, region),
      ),
    [catalog, region],
  );

  const curatedApps = useMemo(
    () =>
      (catalog?.curated_apps ?? []).filter((a) =>
        isRegionAllowed(a.regions, region),
      ),
    [catalog, region],
  );

  const getMemberLabel = (kind: "curated" | "flatpak", id: string): string => {
    if (kind === "curated") {
      const meta = CURATED_NATIVE_META[id];
      if (meta) return resolveSeedText(meta.shortName, uiLang);
      return catalog?.curated_apps.find((a) => a.id === id)?.name ?? id;
    }
    const seed = PRESET_FLATPAK_SEEDS[id];
    if (seed) return resolveSeedText(seed.shortName, uiLang, seed.name);
    return knownFlatpaks[id]?.name ?? id;
  };

  // Build unified, deduplicated app catalog combining native packages, preset Flatpaks, and Flathub search results.
  const unifiedEntries = useMemo<UnifiedCatalogEntry[]>(() => {
    const q = flathubQuery.trim().toLowerCase();
    const out: UnifiedCatalogEntry[] = [];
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
          verified: true,
          selected: software.curated_ids.includes(app.id),
          badgeKind: resolveAppInstallBadge(app, currentDistro),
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
          verified: card.verified,
          selected: software.flatpak_ids.includes(card.app_id),
          badgeKind: "flatpak",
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

  useEffect(() => {
    if (!flathubQuery.trim()) return;
    announceStatus(
      `${t.v05.apps.searchResultCountPrefix} ${unifiedEntries.length} ${t.v05.apps.searchResultCountSuffix}`,
      "polite",
    );
  }, [
    flathubQuery,
    t.v05.apps.searchResultCountPrefix,
    t.v05.apps.searchResultCountSuffix,
    unifiedEntries.length,
  ]);

  return (
    <fieldset
      disabled={isBusy}
      className="space-y-4 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
    >
      {/* Header + Compact Selected App Queue Drawer */}
      <div className="space-y-3">
        <div>
          <h1 className="text-[17px] font-semibold text-fg-primary tracking-tight">
            {t.step3.title}
          </h1>
          <p className="text-xs text-fg-muted mt-1 leading-relaxed">
            {t.step3.subtitle}
          </p>
        </div>

        <div className="rounded-xl bg-surface-2 border border-border-subtle shadow-card px-3.5 py-2.5 space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs">
              <span className="font-semibold text-fg-primary">
                {t.step3.selectedTitle}
              </span>
              <span
                className={`font-mono tabular-nums px-1.5 py-0.5 rounded text-[11px] ${
                  selectedAppCount > 0
                    ? "bg-accent-soft text-accent-fg border border-accent-border"
                    : "bg-surface-well text-fg-muted"
                }`}
              >
                {selectedAppCount}
              </span>
              {selectedAppCount > 0 ? (
                showPkgFormats && (
                  <span className="text-fg-muted hidden @md:inline">
                    ({t.bundleExtras.sourceNative} {software.curated_ids.length}{" "}
                    · {t.bundleExtras.sourceFlatpak}{" "}
                    {software.flatpak_ids.length})
                  </span>
                )
              ) : (
                <span className="text-fg-muted">{t.step3.noAppsSelected}</span>
              )}
            </div>

            {selectedAppCount > 0 && (
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setQueueOpen((v) => !v)}
                  aria-expanded={queueOpen}
                  className="gfl-touch-target inline-flex items-center gap-1 text-xs font-medium text-accent-fg hover:underline cursor-pointer select-none"
                >
                  <span>
                    {queueOpen
                      ? t.bundleExtras.collapseQueue
                      : t.bundleExtras.manageQueue}
                  </span>
                  {queueOpen ? (
                    <ChevronUp className="w-3.5 h-3.5" />
                  ) : (
                    <ChevronDown className="w-3.5 h-3.5" />
                  )}
                </button>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={clearAllSelectedApps}
                  leftIcon={<Trash2 className="w-3 h-3" />}
                >
                  {t.bundleExtras.clearAll}
                </Button>
              </div>
            )}
          </div>

          {queueOpen && selectedAppCount > 0 && (
            <div className="pt-2 border-t border-border-subtle flex flex-wrap gap-1.5">
              {software.curated_ids.map((id) => (
                <button
                  key={`sel-cur-${id}`}
                  type="button"
                  onClick={() => toggleCuratedApp(id)}
                  className="gfl-touch-target min-h-7 py-1 px-2.5 rounded-md bg-accent-soft hover:bg-accent-soft-strong border border-accent-border text-xs text-fg-primary inline-flex items-center gap-1.5 transition cursor-pointer select-none"
                >
                  <span>{getMemberLabel("curated", id)}</span>
                  <X className="w-3 h-3 text-fg-muted hover:text-fg-primary" />
                </button>
              ))}
              {software.flatpak_ids.map((id) => (
                <button
                  key={`sel-fp-${id}`}
                  type="button"
                  onClick={() => toggleFlatpakApp(id)}
                  className="gfl-touch-target min-h-7 py-1 px-2.5 rounded-md bg-accent-soft hover:bg-accent-soft-strong border border-accent-border text-xs text-fg-primary inline-flex items-center gap-1.5 transition cursor-pointer select-none"
                >
                  <span>{getMemberLabel("flatpak", id)}</span>
                  <X className="w-3 h-3 text-fg-muted hover:text-fg-primary" />
                </button>
              ))}
            </div>
          )}
        </div>
      </div>

      {/* Transparent, Customizable Tri-State Scenario Bundles */}
      <section className="space-y-2.5">
        <div className="flex items-center gap-2 text-[13.5px] font-semibold text-fg-primary">
          <Boxes className="w-4 h-4 text-accent-fg" />
          <h2>{t.step3.presetsTitle}</h2>
        </div>

        <div className="grid grid-cols-1 @lg:grid-cols-2 gap-3">
          {visiblePresets.map((preset) => {
            const status = presetStatuses[preset.id] ?? {
              presetId: preset.id,
              state: "none" as const,
              selectedCount: 0,
              totalCount:
                preset.curated_ids.length + preset.flatpak_ids.length,
              members: [],
            };
            const isAll = status.state === "all";
            const isPartial = status.state === "partial";

            return (
              <div
                key={preset.id}
                className={`rounded-xl p-3.5 border transition flex flex-col justify-between gap-2.5 shadow-card ${
                  isAll
                    ? "bg-accent-soft border-accent-solid"
                    : isPartial
                      ? "bg-surface-2 border-accent-border"
                      : "bg-surface-2 hover:bg-surface-hover-soft border-border-subtle"
                }`}
              >
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={isAll ? true : isPartial ? "mixed" : false}
                  onClick={() => togglePreset(preset.id)}
                  className="w-full text-left space-y-1 cursor-pointer select-none"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 min-w-0">
                      <span
                        className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 transition ${
                          isAll
                            ? "bg-accent-solid border-accent-solid text-accent-on"
                            : isPartial
                              ? "bg-accent-soft-strong border-accent-solid text-accent-fg"
                              : "bg-surface-well border-border-control text-transparent"
                        }`}
                      >
                        {isAll ? (
                          <Check className="w-3 h-3 stroke-[2.75]" />
                        ) : isPartial ? (
                          <Minus className="w-3 h-3 stroke-[2.75]" />
                        ) : (
                          <Check className="w-3 h-3" />
                        )}
                      </span>
                      <span className="text-[13.5px] font-semibold text-fg-primary truncate">
                        {pickI18n(preset.name_i18n, uiLang, preset.id)}
                      </span>
                    </div>

                    <span
                      className={`text-[11px] font-mono tabular-nums px-2 py-0.5 rounded shrink-0 ${
                        isAll
                          ? "bg-accent-soft text-accent-fg border border-accent-border"
                          : isPartial
                            ? "bg-surface-well text-accent-fg border border-accent-border"
                            : "text-fg-muted"
                      }`}
                    >
                      {isAll
                        ? `${t.bundleExtras.stateAll} ${status.selectedCount}/${status.totalCount}`
                        : isPartial
                          ? `${t.bundleExtras.statePartial} ${status.selectedCount}/${status.totalCount}`
                          : `${t.bundleExtras.stateNonePrefix} ${status.totalCount} ${t.bundleExtras.stateNoneSuffix}`}
                    </span>
                  </div>

                  <p className="text-xs text-fg-muted line-clamp-2 leading-relaxed pl-6">
                    {pickI18n(preset.description_i18n, uiLang, "")}
                  </p>
                </button>

                <div className="pt-2.5 border-t border-border-subtle space-y-2">
                  <div className="flex flex-wrap gap-1.5">
                    {status.members.map((member) => {
                      const label = getMemberLabel(member.kind, member.id);
                      const handleMemberClick = () => {
                        if (member.kind === "curated") {
                          toggleCuratedApp(member.id, preset.id);
                        } else {
                          toggleFlatpakApp(member.id, preset.id);
                        }
                      };

                      return (
                        <button
                          key={`${preset.id}-${member.kind}-${member.id}`}
                          type="button"
                          role="checkbox"
                          aria-checked={member.selected}
                          onClick={handleMemberClick}
                          className={`gfl-touch-target min-h-7 py-1 px-2.5 rounded-md text-xs inline-flex items-center gap-1.5 transition cursor-pointer select-none ${
                            member.selected
                              ? "bg-surface-2 hover:bg-surface-hover-soft border border-accent-border text-fg-primary"
                              : isPartial
                                ? "bg-transparent hover:bg-surface-chip border border-dashed border-border-control text-fg-muted line-through"
                                : "bg-surface-well hover:bg-surface-hover-soft border border-border-subtle text-fg-secondary hover:text-fg-primary"
                          }`}
                        >
                          <span
                            className={`w-3.5 h-3.5 rounded-[3px] flex items-center justify-center shrink-0 ${
                              member.selected
                                ? "bg-accent-solid text-accent-on"
                                : "border border-border-control text-transparent"
                            }`}
                          >
                            <Check className="w-2.5 h-2.5 stroke-[3]" />
                          </span>
                          <span>{label}</span>
                        </button>
                      );
                    })}
                  </div>

                  {preset.enables_gaming_ready && (
                    <button
                      type="button"
                      role="checkbox"
                      aria-checked={experience.gaming_ready}
                      onClick={() => toggleGamingReadyExplicit()}
                      className={`gfl-touch-target w-full px-2.5 py-1.5 rounded-md border text-xs flex items-center justify-between gap-2 transition cursor-pointer select-none ${
                        experience.gaming_ready
                          ? "bg-accent-soft border-accent-border text-accent-fg"
                          : "bg-surface-well border-dashed border-border-control text-fg-muted hover:text-fg-primary"
                      }`}
                    >
                      <span className="inline-flex items-center gap-1.5 truncate">
                        <Gamepad2
                          className={`w-3.5 h-3.5 shrink-0 ${
                            experience.gaming_ready
                              ? "text-accent-fg"
                              : "text-fg-muted"
                          }`}
                        />
                        <span className="truncate">
                          {t.bundleExtras.gamingEnvChip}
                        </span>
                      </span>
                      <span
                        className={`w-3.5 h-3.5 rounded-[3px] flex items-center justify-center shrink-0 ${
                          experience.gaming_ready
                            ? "bg-accent-solid text-accent-on"
                            : "border border-border-control text-transparent"
                        }`}
                      >
                        <Check className="w-2.5 h-2.5 stroke-[3]" />
                      </span>
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>

        {preservedAppsNotice.length > 0 && (
          <div className="rounded-lg bg-surface-2 border border-border-subtle px-3 py-2 flex items-center justify-between gap-2 text-xs text-fg-secondary">
            <span className="inline-flex items-center gap-1.5">
              <Info className="w-3.5 h-3.5 text-accent-fg shrink-0" />
              <span>
                {t.bundleExtras.preservedNotice}
                <strong className="text-fg-primary">
                  {preservedAppsNotice.join(", ")}
                </strong>
              </span>
            </span>
            <button
              type="button"
              onClick={dismissPreservedAppsNotice}
              aria-label={t.recipes.bannerDismiss}
              className="p-1 rounded text-fg-muted hover:text-fg-primary cursor-pointer"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}
      </section>

      {/* Unified Categorized Software Library (Native + Flathub) */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3.5">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div>
            <h2 className="text-[13.5px] font-semibold text-fg-primary">
              {t.bundleExtras.libraryTitle}
            </h2>
            <p className="text-xs text-fg-muted mt-0.5">
              {t.bundleExtras.librarySubtitle}
            </p>
          </div>
          <div className="flex items-center gap-3">
            {flathubSearching && (
              <span className="inline-flex items-center gap-1.5 text-xs text-fg-muted">
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none text-accent-fg" />
                <span>{t.step3.searching}</span>
              </span>
            )}
            <button
              type="button"
              role="checkbox"
              aria-checked={showPkgFormats}
              onClick={() => setShowPkgFormats((v) => !v)}
              className="gfl-touch-target inline-flex items-center gap-1.5 text-xs text-fg-muted hover:text-fg-primary cursor-pointer select-none"
            >
              <span
                className={`w-3.5 h-3.5 rounded-[3px] flex items-center justify-center border shrink-0 ${
                  showPkgFormats
                    ? "bg-accent-solid border-accent-solid text-accent-on"
                    : "bg-surface-well border-border-control text-transparent"
                }`}
              >
                <Check className="w-2.5 h-2.5 stroke-[3]" />
              </span>
              <span>{t.v05.apps.showPkgFormats}</span>
            </button>
          </div>
        </div>

        {/* Accessible Radix Category Tabs + Search Input */}
        <div className="flex flex-col @lg:flex-row @lg:items-center justify-between gap-2.5">
          <div className="overflow-x-auto pb-1 @lg:pb-0">
            <Tabs
              value={flathubCategory}
              onValueChange={(v) => setFlathubCategory(v as UnifiedAppCategory)}
              ariaLabel={t.bundleExtras.libraryTitle}
              listClassName="flex-nowrap whitespace-nowrap"
              items={CATEGORY_ORDER.map((cat) => ({
                value: cat,
                label: t.bundleExtras.categories[cat],
              }))}
            />
          </div>

          <div className="relative @lg:w-64 shrink-0">
            <Search className="w-3.5 h-3.5 text-fg-muted absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <TextInput
              type="text"
              aria-label={t.step3.searchPlaceholder}
              value={flathubQuery}
              onChange={(e) => setFlathubQuery(e.target.value)}
              placeholder={t.step3.searchPlaceholder}
              className="pl-8 pr-8 text-xs"
            />
            {flathubQuery && (
              <button
                type="button"
                onClick={() => setFlathubQuery("")}
                aria-label={t.v05.apps.clearSearchLabel}
                className="gfl-touch-target absolute right-1.5 top-1/2 -translate-y-1/2 p-1 text-fg-muted hover:text-fg-primary cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </div>

        {unifiedEntries.some((e) => e.id === "com.valvesoftware.Steam") && (
          <div className="rounded-lg bg-accent-soft border border-accent-border px-3 py-2 flex items-start gap-2 text-xs text-fg-secondary leading-relaxed">
            <Info className="w-3.5 h-3.5 text-accent-fg shrink-0 mt-0.5" />
            <span>{t.bundleExtras.nativeSteamTip}</span>
          </div>
        )}

        {/* Unified App Cards Grid or Clear Empty State */}
        {unifiedEntries.length === 0 ? (
          <div className="rounded-md bg-surface-well border border-border-subtle px-4 py-8 text-center space-y-2.5">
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
          <div className="grid grid-cols-1 @md:grid-cols-2 @2xl:grid-cols-3 gap-2.5">
            {unifiedEntries.map((entry) => {
              const handleToggle = () => {
                if (entry.kind === "curated") {
                  toggleCuratedApp(entry.id);
                } else {
                  toggleFlatpakApp(entry.cardRef ?? entry.id);
                }
              };

              const showBadgeRow =
                showPkgFormats ||
                entry.badgeKind === "pre_baked" ||
                (entry.kind === "curated" && entry.id === "steam");

              return (
                <button
                  key={entry.key}
                  type="button"
                  role="checkbox"
                  aria-checked={entry.selected}
                  title={
                    !showPkgFormats
                      ? `${entry.name} (${t.studio.badges[entry.badgeKind]})`
                      : undefined
                  }
                  onClick={handleToggle}
                  className={`gfl-touch-target text-left rounded-lg p-3 border flex items-start justify-between gap-2.5 transition cursor-pointer select-none ${
                    entry.selected
                      ? "bg-accent-soft border-accent-solid"
                      : "bg-surface-well hover:bg-surface-hover-soft border-border-subtle"
                  }`}
                >
                  <div className="flex items-start gap-2.5 min-w-0">
                    <AppIconBadge
                      iconUrl={entry.iconUrl}
                      monogram={entry.monogram}
                      name={entry.name}
                      selected={entry.selected}
                    />
                    <div className="min-w-0 space-y-0.5">
                      <div className="flex items-center gap-1.5">
                        <span className="text-[13px] font-medium text-fg-primary truncate">
                          {entry.name}
                        </span>
                        {entry.verified && (
                          <span
                            title={t.step3.verified}
                            className="text-accent-fg shrink-0"
                          >
                            <BadgeCheck className="w-3.5 h-3.5" />
                          </span>
                        )}
                      </div>
                      <p className="text-xs text-fg-muted line-clamp-2 leading-snug">
                        {entry.summary}
                      </p>
                      {showBadgeRow && (
                        <div className="pt-1 flex flex-wrap items-center gap-1.5">
                          {(showPkgFormats ||
                            entry.badgeKind === "pre_baked") && (
                            <span
                              className={`text-[10.5px] font-mono px-1.5 py-0.5 rounded border ${
                                entry.badgeKind === "pre_baked"
                                  ? "bg-accent-soft border-accent-border text-accent-fg"
                                  : "bg-surface-2 border-border-subtle text-fg-muted"
                              }`}
                            >
                              {t.studio.badges[entry.badgeKind]}
                            </span>
                          )}
                          {entry.kind === "curated" && entry.id === "steam" && (
                            <span className="text-[10.5px] px-1.5 py-0.5 rounded bg-accent-soft border border-accent-border text-accent-fg font-medium">
                              {t.flashExtras.nativeSteamRecommendedBadge}
                            </span>
                          )}
                        </div>
                      )}
                    </div>
                  </div>

                  <span
                    className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 transition ${
                      entry.selected
                        ? "bg-accent-solid border-accent-solid text-accent-on"
                        : "bg-surface-2 border-border-control text-transparent"
                    }`}
                  >
                    <Check className="w-3 h-3 stroke-[2.75]" />
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </section>
    </fieldset>
  );
}
