import { useCallback, useMemo } from "react";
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

export const UNIFIED_APP_CATEGORIES: UnifiedAppCategory[] = [
  "all",
  "browser",
  "social_office",
  "media",
  "gaming",
  "dev_creator",
];

export interface UnifiedCatalogEntry {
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
  isBuiltIn: boolean;
  cardRef?: FlathubAppCard;
}

export function useUnifiedAppCatalog() {
  const { uiLang, catalog } = useEnvironment();
  const {
    distroId,
    localization,
    software,
    toggleCuratedApp,
    toggleFlatpakApp,
  } = useIntentConfig();
  const {
    knownFlatpaks,
    flathubQuery,
    flathubCategory,
    flathubResults,
  } = useDiagnostics();

  const region = localization.region_profile;
  const locale = localization.locale;
  const preferCnAffinity =
    locale.toLowerCase().startsWith("zh_cn") || region === "cn";

  const currentDistro = useMemo(
    () =>
      catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0],
    [catalog, distroId],
  );

  // Catalog presets and curated apps are globally selectable regardless of download mirror region.
  // `regions` acts solely as recommendation/sorting affinity so switching mirrors never hides apps.
  const visiblePresets = useMemo(() => {
    const all = [...(catalog?.curated_presets ?? [])];
    return all.sort((a, b) => {
      const aMatch =
        isRegionAllowed(a.regions, region) ||
        (preferCnAffinity && a.regions.includes("cn"))
          ? 0
          : 1;
      const bMatch =
        isRegionAllowed(b.regions, region) ||
        (preferCnAffinity && b.regions.includes("cn"))
          ? 0
          : 1;
      return aMatch - bMatch;
    });
  }, [catalog, preferCnAffinity, region]);

  const curatedApps = useMemo(() => {
    const all = [...(catalog?.curated_apps ?? [])];
    return all.sort((a, b) => {
      const aMatch =
        isRegionAllowed(a.regions, region) ||
        (preferCnAffinity && a.regions.includes("cn"))
          ? 0
          : 1;
      const bMatch =
        isRegionAllowed(b.regions, region) ||
        (preferCnAffinity && b.regions.includes("cn"))
          ? 0
          : 1;
      return aMatch - bMatch;
    });
  }, [catalog, preferCnAffinity, region]);

  const getAppLabel = useCallback(
    (kind: "curated" | "flatpak", id: string): string => {
      if (kind === "curated") {
        const meta = CURATED_NATIVE_META[id];
        if (meta) return resolveSeedText(meta.shortName, uiLang);
        return catalog?.curated_apps.find((a) => a.id === id)?.name ?? id;
      }
      const seed = PRESET_FLATPAK_SEEDS[id];
      if (seed) return resolveSeedText(seed.shortName, uiLang, seed.name);
      return knownFlatpaks[id]?.name ?? id;
    },
    [catalog?.curated_apps, knownFlatpaks, uiLang],
  );

  const entries = useMemo<UnifiedCatalogEntry[]>(() => {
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
        const badgeKind = resolveAppInstallBadge(app, currentDistro);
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
          badgeKind,
          isBuiltIn: badgeKind === "pre_baked",
        });
      }
    }

    const candidateFlatpaks: FlathubAppCard[] = [...flathubResults];

    for (const seed of Object.values(PRESET_FLATPAK_SEEDS)) {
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

    // Apply gentle regional/locale affinity sorting ONLY when not actively searching
    // so live Flathub search relevance order is never distorted.
    if (!q) {
      candidateFlatpaks.sort((a, b) => {
        const aCn = Boolean(PRESET_FLATPAK_SEEDS[a.app_id]?.cnScoped);
        const bCn = Boolean(PRESET_FLATPAK_SEEDS[b.app_id]?.cnScoped);
        const aDemote = aCn && !preferCnAffinity ? 1 : 0;
        const bDemote = bCn && !preferCnAffinity ? 1 : 0;
        return aDemote - bDemote;
      });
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
          verified: Boolean(localizedCard.verified),
          selected: software.flatpak_ids.includes(card.app_id),
          badgeKind: "flatpak",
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
    preferCnAffinity,
    region,
    software.curated_ids,
    software.flatpak_ids,
    uiLang,
  ]);

  const toggleEntry = useCallback(
    (entry: UnifiedCatalogEntry) => {
      if (entry.kind === "curated") {
        toggleCuratedApp(entry.id);
      } else {
        toggleFlatpakApp(entry.cardRef ?? entry.id);
      }
    },
    [toggleCuratedApp, toggleFlatpakApp],
  );

  return {
    region,
    currentDistro,
    visiblePresets,
    curatedApps,
    entries,
    getAppLabel,
    toggleEntry,
  };
}
