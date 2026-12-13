import { useMemo, useState } from "react";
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

function AppIconBadge({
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
  const [imgFailed, setImgFailed] = useState(false);

  if (iconUrl && !imgFailed) {
    return (
      <img
        src={iconUrl}
        alt={name}
        loading="lazy"
        onError={() => setImgFailed(true)}
        className={`w-8 h-8 rounded-md bg-surface-3 p-0.5 shrink-0 object-contain border ${
          selected ? "border-emerald-500/40" : "border-white/[0.08]"
        }`}
      />
    );
  }

  return (
    <div
      aria-hidden="true"
      className={`w-8 h-8 rounded-md flex items-center justify-center text-[11px] font-mono font-semibold shrink-0 border ${
        selected
          ? "bg-emerald-500/15 border-emerald-500/40 text-emerald-300"
          : "bg-surface-3 border-white/[0.08] text-zinc-300"
      }`}
    >
      {monogram}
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

    // Merge live Flathub search results first (they carry live `icon_url`s when online)
    const candidateFlatpaks: FlathubAppCard[] = [...flathubResults];

    // Ensure all seeded preset Flatpaks (relevant to current region or already selected) appear in category browsing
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

  return (
    <fieldset
      disabled={isBusy}
      className="space-y-4 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
    >
      {/* Header + Compact Selected App Queue Drawer */}
      <div className="space-y-3">
        <div>
          <h1 className="text-[16px] font-semibold text-zinc-100 tracking-tight">
            {t.step3.title}
          </h1>
          <p className="text-xs text-zinc-400 mt-1 leading-relaxed">
            {t.step3.subtitle}
          </p>
        </div>

        <div className="rounded-lg bg-surface-2 border border-white/[0.08] px-3.5 py-2.5 space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs">
              <span className="font-semibold text-zinc-200">
                {t.step3.selectedTitle}
              </span>
              <span
                className={`font-mono tabular-nums px-1.5 py-0.5 rounded text-[11px] ${
                  selectedAppCount > 0
                    ? "bg-emerald-500/15 text-emerald-300 border border-emerald-500/25"
                    : "bg-surface-3 text-zinc-400"
                }`}
              >
                {selectedAppCount}
              </span>
              {selectedAppCount > 0 ? (
                <span className="text-zinc-400 hidden sm:inline">
                  ({t.bundleExtras.sourceNative} {software.curated_ids.length} ·{" "}
                  {t.bundleExtras.sourceFlatpak} {software.flatpak_ids.length})
                </span>
              ) : (
                <span className="text-zinc-500">{t.step3.noAppsSelected}</span>
              )}
            </div>

            {selectedAppCount > 0 && (
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setQueueOpen((v) => !v)}
                  className="inline-flex items-center gap-1 text-xs font-medium text-emerald-400 hover:text-emerald-300 cursor-pointer"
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
                <button
                  type="button"
                  onClick={clearAllSelectedApps}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded bg-surface-3 hover:bg-surface-hover border border-white/[0.07] text-xs text-zinc-400 hover:text-zinc-200 transition cursor-pointer"
                >
                  <Trash2 className="w-3 h-3" />
                  <span>{t.bundleExtras.clearAll}</span>
                </button>
              </div>
            )}
          </div>

          {queueOpen && selectedAppCount > 0 && (
            <div className="pt-2 border-t border-white/[0.06] flex flex-wrap gap-1.5">
              {software.curated_ids.map((id) => (
                <button
                  key={`sel-cur-${id}`}
                  type="button"
                  onClick={() => toggleCuratedApp(id)}
                  className="min-h-7 py-1 px-2.5 rounded bg-emerald-500/[0.09] hover:bg-emerald-500/15 border border-emerald-500/35 text-xs text-zinc-100 inline-flex items-center gap-1.5 transition cursor-pointer"
                >
                  <span>{getMemberLabel("curated", id)}</span>
                  <X className="w-3 h-3 text-zinc-400 hover:text-zinc-100" />
                </button>
              ))}
              {software.flatpak_ids.map((id) => (
                <button
                  key={`sel-fp-${id}`}
                  type="button"
                  onClick={() => toggleFlatpakApp(id)}
                  className="min-h-7 py-1 px-2.5 rounded bg-emerald-500/[0.09] hover:bg-emerald-500/15 border border-emerald-500/35 text-xs text-zinc-100 inline-flex items-center gap-1.5 transition cursor-pointer"
                >
                  <span>{getMemberLabel("flatpak", id)}</span>
                  <X className="w-3 h-3 text-zinc-400 hover:text-zinc-100" />
                </button>
              ))}
            </div>
          )}
        </div>
      </div>

      {/* Transparent, Customizable Tri-State Scenario Bundles */}
      <section className="space-y-2.5">
        <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
          <Boxes className="w-4 h-4 text-emerald-400" />
          <h2>{t.step3.presetsTitle}</h2>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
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
                className={`rounded-lg p-3.5 border transition flex flex-col justify-between gap-2.5 ${
                  isAll
                    ? "bg-emerald-500/[0.07] border-emerald-500/50"
                    : isPartial
                      ? "bg-surface-2 border-emerald-500/30"
                      : "bg-surface-2 hover:bg-surface-hover border-white/[0.08]"
                }`}
              >
                {/* Upper Master Bundle Toggle */}
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={
                    isAll ? true : isPartial ? "mixed" : false
                  }
                  onClick={() => togglePreset(preset.id)}
                  className="w-full text-left space-y-1 cursor-pointer"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 min-w-0">
                      <span
                        className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 transition ${
                          isAll
                            ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                            : isPartial
                              ? "bg-emerald-500/20 border-emerald-400 text-emerald-300"
                              : "bg-surface-3 border-zinc-600 text-transparent"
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
                      <span className="text-[13.5px] font-semibold text-zinc-100 truncate">
                        {pickI18n(preset.name_i18n, uiLang, preset.id)}
                      </span>
                    </div>

                    <span
                      className={`text-[11px] font-mono tabular-nums px-2 py-0.5 rounded shrink-0 ${
                        isAll
                          ? "bg-emerald-500/15 text-emerald-300 border border-emerald-500/25"
                          : isPartial
                            ? "bg-surface-3 text-emerald-300 border border-emerald-500/25"
                            : "text-zinc-500"
                      }`}
                    >
                      {isAll
                        ? `${t.bundleExtras.stateAll} ${status.selectedCount}/${status.totalCount}`
                        : isPartial
                          ? `${t.bundleExtras.statePartial} ${status.selectedCount}/${status.totalCount}`
                          : `${t.bundleExtras.stateNonePrefix} ${status.totalCount} ${t.bundleExtras.stateNoneSuffix}`}
                    </span>
                  </div>

                  <p className="text-xs text-zinc-400 line-clamp-2 leading-relaxed pl-6">
                    {pickI18n(preset.description_i18n, uiLang, "")}
                  </p>
                </button>

                {/* Lower Inline Checkable App Chips (Zero Nested Card Box) */}
                <div className="pt-2.5 border-t border-white/[0.06] space-y-2">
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
                          className={`min-h-7 py-1 px-2.5 rounded text-xs inline-flex items-center gap-1.5 transition cursor-pointer ${
                            member.selected
                              ? "bg-surface-3 hover:bg-surface-hover-soft border border-emerald-500/35 text-zinc-100"
                              : isPartial
                                ? "bg-transparent hover:bg-white/[0.04] border border-dashed border-white/[0.14] text-zinc-500 line-through"
                                : "bg-surface-3/60 hover:bg-surface-3 border border-white/[0.07] text-zinc-400 hover:text-zinc-200"
                          }`}
                        >
                          <span
                            className={`w-3 h-3 rounded-[3px] flex items-center justify-center shrink-0 ${
                              member.selected
                                ? "bg-emerald-500 text-zinc-950"
                                : "border border-zinc-600 text-transparent"
                            }`}
                          >
                            <Check className="w-2.5 h-2.5 stroke-[3]" />
                          </span>
                          <span>{label}</span>
                        </button>
                      );
                    })}
                  </div>

                  {/* Explicit Linked System Capability Toggle for Gaming Preset */}
                  {preset.enables_gaming_ready && (
                    <button
                      type="button"
                      role="checkbox"
                      aria-checked={experience.gaming_ready}
                      onClick={() => toggleGamingReadyExplicit()}
                      className={`w-full px-2.5 py-1.5 rounded border text-xs flex items-center justify-between gap-2 transition cursor-pointer ${
                        experience.gaming_ready
                          ? "bg-emerald-500/[0.08] border-emerald-500/30 text-emerald-200"
                          : "bg-surface-3/60 border-dashed border-white/[0.1] text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      <span className="inline-flex items-center gap-1.5 truncate">
                        <Gamepad2
                          className={`w-3.5 h-3.5 shrink-0 ${
                            experience.gaming_ready
                              ? "text-emerald-400"
                              : "text-zinc-500"
                          }`}
                        />
                        <span className="truncate">
                          {t.bundleExtras.gamingEnvChip}
                        </span>
                      </span>
                      <span
                        className={`w-3.5 h-3.5 rounded-[3px] flex items-center justify-center shrink-0 ${
                          experience.gaming_ready
                            ? "bg-emerald-500 text-zinc-950"
                            : "border border-zinc-600 text-transparent"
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
          <div className="rounded-md bg-surface-2 border border-white/[0.1] px-3 py-2 flex items-center justify-between gap-2 text-xs text-zinc-300">
            <span className="inline-flex items-center gap-1.5">
              <Info className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
              <span>
                {t.bundleExtras.preservedNotice}
                <strong className="text-zinc-100">
                  {preservedAppsNotice.join(", ")}
                </strong>
              </span>
            </span>
            <button
              type="button"
              onClick={dismissPreservedAppsNotice}
              className="p-0.5 rounded text-zinc-400 hover:text-zinc-100 cursor-pointer"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}
      </section>

      {/* Unified Categorized Software Library (Native + Flathub) */}
      <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-4 space-y-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-[13.5px] font-semibold text-zinc-100">
              {t.bundleExtras.libraryTitle}
            </h2>
            <p className="text-xs text-zinc-400 mt-0.5">
              {t.bundleExtras.librarySubtitle}
            </p>
          </div>
          {flathubSearching && (
            <span className="inline-flex items-center gap-1.5 text-xs text-zinc-400">
              <Loader2 className="w-3.5 h-3.5 animate-spin text-emerald-400" />
              <span>{t.step3.searching}</span>
            </span>
          )}
        </div>

        {/* Category Filter Tabs + Search Input */}
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2.5">
          <div
            role="tablist"
            aria-label={t.bundleExtras.libraryTitle}
            className="flex items-center gap-1.5 overflow-x-auto whitespace-nowrap pb-1 sm:pb-0 sm:flex-wrap sm:overflow-visible"
          >
            {CATEGORY_ORDER.map((cat) => {
              const active = flathubCategory === cat;
              return (
                <button
                  key={cat}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  onClick={() => setFlathubCategory(cat)}
                  className={`h-8 sm:h-7 px-3 sm:px-2.5 rounded-md text-xs font-medium transition cursor-pointer shrink-0 ${
                    active
                      ? "bg-emerald-500 text-zinc-950 font-semibold"
                      : "bg-surface-3 hover:bg-surface-hover-soft text-zinc-400 hover:text-zinc-200 border border-white/[0.06]"
                  }`}
                >
                  {t.bundleExtras.categories[cat]}
                </button>
              );
            })}
          </div>

          <div className="relative sm:w-64 shrink-0">
            <Search className="w-3.5 h-3.5 text-zinc-400 absolute left-2.5 top-1/2 -translate-y-1/2" />
            <input
              type="text"
              aria-label={t.step3.searchPlaceholder}
              value={flathubQuery}
              onChange={(e) => setFlathubQuery(e.target.value)}
              placeholder={t.step3.searchPlaceholder}
              className="w-full h-8 rounded-md bg-surface-3 border border-white/[0.1] pl-8 pr-7 text-xs text-zinc-100 select-text"
            />
            {flathubQuery && (
              <button
                type="button"
                onClick={() => setFlathubQuery("")}
                aria-label="Clear search"
                className="absolute right-2 top-1/2 -translate-y-1/2 text-zinc-400 hover:text-zinc-200 cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </div>

        {unifiedEntries.some((e) => e.id === "com.valvesoftware.Steam") && (
          <div className="rounded-md bg-emerald-500/[0.07] border border-emerald-500/30 px-3 py-2 flex items-start gap-2 text-xs text-emerald-100 leading-relaxed">
            <Info className="w-3.5 h-3.5 text-emerald-400 shrink-0 mt-0.5" />
            <span>{t.bundleExtras.nativeSteamTip}</span>
          </div>
        )}

        {/* Unified App Cards Grid or Clear Empty State */}
        {unifiedEntries.length === 0 ? (
          <div className="rounded-md bg-surface-3 border border-white/[0.07] px-4 py-8 text-center space-y-2.5">
            <p className="text-xs text-zinc-400">{t.studio.emptySearchTitle}</p>
            <button
              type="button"
              onClick={() => {
                setFlathubQuery("");
                setFlathubCategory("all");
              }}
              className="h-8 px-3 rounded-md bg-surface-2 hover:bg-surface-hover border border-white/[0.1] text-xs font-medium text-emerald-300 transition cursor-pointer"
            >
              {t.studio.emptySearchReset}
            </button>
          </div>
        ) : (
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-2.5">
            {unifiedEntries.map((entry) => {
              const handleToggle = () => {
                if (entry.kind === "curated") {
                  toggleCuratedApp(entry.id);
                } else {
                  toggleFlatpakApp(entry.cardRef ?? entry.id);
                }
              };

              return (
                <button
                  key={entry.key}
                  type="button"
                  role="checkbox"
                  aria-checked={entry.selected}
                  onClick={handleToggle}
                  className={`text-left rounded-md p-3 border flex items-start justify-between gap-2.5 transition cursor-pointer ${
                    entry.selected
                      ? "bg-emerald-500/[0.07] border-emerald-500/50"
                      : "bg-surface-3 hover:bg-surface-hover-soft border-white/[0.07]"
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
                        <span className="text-[13px] font-medium text-zinc-100 truncate">
                          {entry.name}
                        </span>
                        {entry.verified && (
                          <span
                            title={t.step3.verified}
                            className="text-emerald-400 shrink-0"
                          >
                            <BadgeCheck className="w-3.5 h-3.5" />
                          </span>
                        )}
                      </div>
                      <p className="text-xs text-zinc-400 line-clamp-2 leading-snug">
                        {entry.summary}
                      </p>
                      <div className="pt-1 flex flex-wrap items-center gap-1.5">
                        <span
                          className={`text-[10px] font-mono px-1.5 py-0.5 rounded border ${
                            entry.badgeKind === "pre_baked"
                              ? "bg-emerald-500/15 border-emerald-500/30 text-emerald-300"
                              : "bg-surface-2 border-white/[0.06] text-zinc-400"
                          }`}
                        >
                          {t.studio.badges[entry.badgeKind]}
                        </span>
                        {entry.kind === "curated" && entry.id === "steam" && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-emerald-500/15 border border-emerald-500/30 text-emerald-300 font-medium">
                            {t.flashExtras.nativeSteamRecommendedBadge}
                          </span>
                        )}
                      </div>
                    </div>
                  </div>

                  <span
                    className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 transition ${
                      entry.selected
                        ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                        : "bg-surface-2 border-zinc-600 text-transparent"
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
