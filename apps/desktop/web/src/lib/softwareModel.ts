import type {
  CuratedApp,
  CuratedPreset,
  DistroSpec,
  RegionProfile,
  RemoteCatalog,
  SoftwareSelection,
} from "../types/gfl";

export type PresetSelectionState = "all" | "partial" | "none";

export interface PresetMemberItem {
  kind: "curated" | "flatpak";
  id: string;
  selected: boolean;
}

export interface PresetStatusSummary {
  presetId: string;
  state: PresetSelectionState;
  selectedCount: number;
  totalCount: number;
  members: PresetMemberItem[];
}

/**
 * Tracks how each selected app entered the selection so that:
 * 1. Deselecting one preset never wipes out an app also required by another active preset or manually selected.
 * 2. Switching regions (`cn` -> `global`) automatically cascades cleanup to region-scoped preset Flatpaks
 *    (`com.qq.QQ`, `com.wps.Office`) unless the user explicitly searched & selected them manually.
 */
export interface SoftwareAttribution {
  /** appId -> list of sources (`"manual"` or `preset:${presetId}`) */
  curatedSources: Record<string, string[]>;
  /** flatpakAppId -> list of sources (`"manual"` or `preset:${presetId}`) */
  flatpakSources: Record<string, string[]>;
}

export interface MaterializedSoftwareResult {
  software: SoftwareSelection;
  attribution: SoftwareAttribution;
  gamingReady: boolean;
}

export function isRegionAllowed(
  allowedRegions: string[],
  region: RegionProfile,
): boolean {
  return allowedRegions.includes("*") || allowedRegions.includes(region);
}

function pushUnique(list: string[], item: string): string[] {
  return list.includes(item) ? list : [...list, item];
}

function addSource(
  map: Record<string, string[]>,
  appId: string,
  source: string,
): Record<string, string[]> {
  const existing = map[appId] ?? [];
  if (existing.includes(source)) return map;
  return {
    ...map,
    [appId]: [...existing, source],
  };
}

function removeSource(
  map: Record<string, string[]>,
  appId: string,
  source: string,
): Record<string, string[]> {
  const existing = map[appId];
  if (!existing) return map;
  const next = existing.filter((s) => s !== source);
  const copy = { ...map };
  if (next.length === 0) {
    delete copy[appId];
  } else {
    copy[appId] = next;
  }
  return copy;
}

function clearAllSources(
  map: Record<string, string[]>,
  appId: string,
): Record<string, string[]> {
  if (!(appId in map)) return map;
  const copy = { ...map };
  delete copy[appId];
  return copy;
}

/**
 * Expands any `preset_ids` into concrete `curated_ids` and `flatpak_ids` while keeping
 * `software.preset_ids = []` so partial deselection works natively with zero breaking changes
 * to Rust `gfl-schema`, `gfl-adapter`, CLI, or `#r=` share links.
 */
export function materializeSoftwareSelection(
  raw: SoftwareSelection,
  baseGamingReady: boolean,
  region: RegionProfile,
  catalog: RemoteCatalog | null,
): MaterializedSoftwareResult {
  let curated: string[] = [];
  let flatpaks: string[] = [];
  let curatedSources: Record<string, string[]> = {};
  let flatpakSources: Record<string, string[]> = {};
  let gamingReady = baseGamingReady;

  const presets = catalog?.curated_presets ?? [];
  const allowedAppIds = catalog
    ? new Set(
        catalog.curated_apps
          .filter((a) => isRegionAllowed(a.regions, region))
          .map((a) => a.id),
      )
    : null;

  for (const pid of raw.preset_ids) {
    const preset = presets.find((p) => p.id === pid);
    if (!preset || !isRegionAllowed(preset.regions, region)) {
      continue;
    }
    const tag = `preset:${preset.id}`;
    if (preset.enables_gaming_ready) {
      gamingReady = true;
    }
    for (const cid of preset.curated_ids) {
      if (!allowedAppIds || allowedAppIds.has(cid)) {
        curated = pushUnique(curated, cid);
        curatedSources = addSource(curatedSources, cid, tag);
      }
    }
    for (const fid of preset.flatpak_ids) {
      flatpaks = pushUnique(flatpaks, fid);
      flatpakSources = addSource(flatpakSources, fid, tag);
    }
  }

  for (const cid of raw.curated_ids) {
    if (!allowedAppIds || allowedAppIds.has(cid)) {
      curated = pushUnique(curated, cid);
      if (!curatedSources[cid]?.length) {
        curatedSources = addSource(curatedSources, cid, "manual");
      }
    }
  }

  for (const fid of raw.flatpak_ids) {
    flatpaks = pushUnique(flatpaks, fid);
    if (!flatpakSources[fid]?.length) {
      flatpakSources = addSource(flatpakSources, fid, "manual");
    }
  }

  // Reconcile implicit full-preset matches when importing flat recipes (e.g. a recipe exported
  // with `preset_ids: []` that actually contains every member of `cn_daily` or `everyday`).
  for (const preset of presets) {
    if (!isRegionAllowed(preset.regions, region)) continue;
    const allCuratedPresent = preset.curated_ids.every((id) =>
      curated.includes(id),
    );
    const allFlatpakPresent = preset.flatpak_ids.every((id) =>
      flatpaks.includes(id),
    );
    const totalMembers = preset.curated_ids.length + preset.flatpak_ids.length;
    if (totalMembers > 0 && allCuratedPresent && allFlatpakPresent) {
      const tag = `preset:${preset.id}`;
      for (const cid of preset.curated_ids) {
        if (
          curatedSources[cid]?.length === 1 &&
          curatedSources[cid][0] === "manual"
        ) {
          curatedSources = { ...curatedSources, [cid]: [tag] };
        } else {
          curatedSources = addSource(curatedSources, cid, tag);
        }
      }
      for (const fid of preset.flatpak_ids) {
        if (
          flatpakSources[fid]?.length === 1 &&
          flatpakSources[fid][0] === "manual"
        ) {
          flatpakSources = { ...flatpakSources, [fid]: [tag] };
        } else {
          flatpakSources = addSource(flatpakSources, fid, tag);
        }
      }
    }
  }

  return {
    software: {
      preset_ids: [],
      curated_ids: curated,
      flatpak_ids: flatpaks,
    },
    attribution: {
      curatedSources,
      flatpakSources,
    },
    gamingReady,
  };
}

export function computePresetStatus(
  preset: CuratedPreset,
  software: SoftwareSelection,
): PresetStatusSummary {
  const curatedSet = new Set(software.curated_ids);
  const flatpakSet = new Set(software.flatpak_ids);

  const members: PresetMemberItem[] = [
    ...preset.curated_ids.map((id) => ({
      kind: "curated" as const,
      id,
      selected: curatedSet.has(id),
    })),
    ...preset.flatpak_ids.map((id) => ({
      kind: "flatpak" as const,
      id,
      selected: flatpakSet.has(id),
    })),
  ];

  const totalCount = members.length;
  const selectedCount = members.filter((m) => m.selected).length;
  const state: PresetSelectionState =
    totalCount > 0 && selectedCount === totalCount
      ? "all"
      : selectedCount > 0
        ? "partial"
        : "none";

  return {
    presetId: preset.id,
    state,
    selectedCount,
    totalCount,
    members,
  };
}

export interface PresetMasterToggleOutput {
  software: SoftwareSelection;
  attribution: SoftwareAttribution;
  gamingReady: boolean;
  preservedAppIds: string[];
}

/**
 * Tri-state master toggle semantics:
 * - `"none"` or `"partial"` -> Completes all apps in the preset (`0/M -> M/M`, `K/M -> M/M`).
 * - `"all"` -> Deselects apps belonging to this preset, while preserving any app still referenced
 *   by `"manual"` or another active preset, and rolling back `gamingReady` if `!gamingReadyTouchedManually`.
 */
export function applyPresetMasterToggle(params: {
  preset: CuratedPreset;
  allVisiblePresets: CuratedPreset[];
  software: SoftwareSelection;
  attribution: SoftwareAttribution;
  gamingReady: boolean;
  gamingReadyTouchedManually: boolean;
}): PresetMasterToggleOutput {
  const {
    preset,
    allVisiblePresets,
    software,
    attribution,
    gamingReady,
    gamingReadyTouchedManually,
  } = params;
  const status = computePresetStatus(preset, software);
  const sourceTag = `preset:${preset.id}`;

  let nextCurated = [...software.curated_ids];
  let nextFlatpaks = [...software.flatpak_ids];
  let nextCuratedSources = { ...attribution.curatedSources };
  let nextFlatpakSources = { ...attribution.flatpakSources };
  let nextGamingReady = gamingReady;
  const preservedAppIds: string[] = [];

  if (status.state !== "all") {
    // Select / complete every member of the bundle
    for (const cid of preset.curated_ids) {
      nextCurated = pushUnique(nextCurated, cid);
      nextCuratedSources = addSource(nextCuratedSources, cid, sourceTag);
    }
    for (const fid of preset.flatpak_ids) {
      nextFlatpaks = pushUnique(nextFlatpaks, fid);
      nextFlatpakSources = addSource(nextFlatpakSources, fid, sourceTag);
    }
    if (preset.enables_gaming_ready) {
      nextGamingReady = true;
    }
  } else {
    // Determine other presets that currently have at least one selected member
    const otherActivePresetTags = new Set(
      allVisiblePresets
        .filter(
          (p) =>
            p.id !== preset.id &&
            computePresetStatus(p, software).selectedCount > 0,
        )
        .map((p) => `preset:${p.id}`),
    );
    const otherActivePresets = allVisiblePresets.filter(
      (p) =>
        p.id !== preset.id &&
        computePresetStatus(p, software).selectedCount > 0,
    );

    for (const cid of preset.curated_ids) {
      nextCuratedSources = removeSource(nextCuratedSources, cid, sourceTag);
      const remaining = (nextCuratedSources[cid] ?? []).filter(
        (s) => s === "manual" || otherActivePresetTags.has(s),
      );
      const inOtherPresetDef = otherActivePresets.some((p) =>
        p.curated_ids.includes(cid),
      );
      if (remaining.length > 0 || inOtherPresetDef) {
        if (inOtherPresetDef && remaining.length === 0) {
          const owner = otherActivePresets.find((p) =>
            p.curated_ids.includes(cid),
          )!;
          nextCuratedSources = addSource(
            nextCuratedSources,
            cid,
            `preset:${owner.id}`,
          );
        }
        preservedAppIds.push(cid);
      } else {
        nextCuratedSources = clearAllSources(nextCuratedSources, cid);
        nextCurated = nextCurated.filter((id) => id !== cid);
      }
    }

    for (const fid of preset.flatpak_ids) {
      nextFlatpakSources = removeSource(nextFlatpakSources, fid, sourceTag);
      const remaining = (nextFlatpakSources[fid] ?? []).filter(
        (s) => s === "manual" || otherActivePresetTags.has(s),
      );
      const inOtherPresetDef = otherActivePresets.some((p) =>
        p.flatpak_ids.includes(fid),
      );
      if (remaining.length > 0 || inOtherPresetDef) {
        if (inOtherPresetDef && remaining.length === 0) {
          const owner = otherActivePresets.find((p) =>
            p.flatpak_ids.includes(fid),
          )!;
          nextFlatpakSources = addSource(
            nextFlatpakSources,
            fid,
            `preset:${owner.id}`,
          );
        }
        preservedAppIds.push(fid);
      } else {
        nextFlatpakSources = clearAllSources(nextFlatpakSources, fid);
        nextFlatpaks = nextFlatpaks.filter((id) => id !== fid);
      }
    }

    if (preset.enables_gaming_ready && !gamingReadyTouchedManually) {
      const anotherGamingPresetActive = otherActivePresets.some(
        (p) => p.enables_gaming_ready,
      );
      if (!anotherGamingPresetActive) {
        nextGamingReady = false;
      }
    }
  }

  return {
    software: {
      preset_ids: [],
      curated_ids: nextCurated,
      flatpak_ids: nextFlatpaks,
    },
    attribution: {
      curatedSources: nextCuratedSources,
      flatpakSources: nextFlatpakSources,
    },
    gamingReady: nextGamingReady,
    preservedAppIds,
  };
}

export function applySingleAppToggle(params: {
  kind: "curated" | "flatpak";
  appId: string;
  viaPresetId?: string;
  software: SoftwareSelection;
  attribution: SoftwareAttribution;
}): {
  software: SoftwareSelection;
  attribution: SoftwareAttribution;
} {
  const { kind, appId, viaPresetId, software, attribution } = params;
  const sourceTag = viaPresetId ? `preset:${viaPresetId}` : "manual";

  if (kind === "curated") {
    const exists = software.curated_ids.includes(appId);
    if (exists) {
      return {
        software: {
          ...software,
          preset_ids: [],
          curated_ids: software.curated_ids.filter((id) => id !== appId),
        },
        attribution: {
          ...attribution,
          curatedSources: clearAllSources(attribution.curatedSources, appId),
        },
      };
    }
    return {
      software: {
        ...software,
        preset_ids: [],
        curated_ids: [...software.curated_ids, appId],
      },
      attribution: {
        ...attribution,
        curatedSources: addSource(attribution.curatedSources, appId, sourceTag),
      },
    };
  }

  const exists = software.flatpak_ids.includes(appId);
  if (exists) {
    return {
      software: {
        ...software,
        preset_ids: [],
        flatpak_ids: software.flatpak_ids.filter((id) => id !== appId),
      },
      attribution: {
        ...attribution,
        flatpakSources: clearAllSources(attribution.flatpakSources, appId),
      },
    };
  }
  return {
    software: {
      ...software,
      preset_ids: [],
      flatpak_ids: [...software.flatpak_ids, appId],
    },
    attribution: {
      ...attribution,
      flatpakSources: addSource(attribution.flatpakSources, appId, sourceTag),
    },
  };
}

/**
 * Cascades region filtering across BOTH `curated_ids` and preset-attributed `flatpak_ids`
 * so switching `cn` -> `global` never leaves behind ghost `com.qq.QQ` / `com.wps.Office`
 * entries from `cn_daily`, while preserving any Flatpak the user manually searched & added.
 */
export function cleanSoftwareOnRegionSwitch(params: {
  software: SoftwareSelection;
  attribution: SoftwareAttribution;
  nextRegion: RegionProfile;
  catalog: RemoteCatalog | null;
}): {
  software: SoftwareSelection;
  attribution: SoftwareAttribution;
  removedAppIds: string[];
} {
  const { software, attribution, nextRegion, catalog } = params;
  if (!catalog) {
    return { software, attribution, removedAppIds: [] };
  }

  const allowedPresets = new Set(
    catalog.curated_presets
      .filter((p) => isRegionAllowed(p.regions, nextRegion))
      .map((p) => p.id),
  );
  const disallowedPresetTags = new Set(
    catalog.curated_presets
      .filter((p) => !allowedPresets.has(p.id))
      .map((p) => `preset:${p.id}`),
  );
  const disallowedPresetFlatpakIds = new Set(
    catalog.curated_presets
      .filter((p) => !allowedPresets.has(p.id))
      .flatMap((p) => p.flatpak_ids),
  );

  const allowedCuratedApps = new Set(
    catalog.curated_apps
      .filter((a) => isRegionAllowed(a.regions, nextRegion))
      .map((a) => a.id),
  );

  const removedAppIds: string[] = [];
  const nextCurated: string[] = [];
  const nextCuratedSources: Record<string, string[]> = {};

  for (const cid of software.curated_ids) {
    if (!allowedCuratedApps.has(cid)) {
      removedAppIds.push(cid);
      continue;
    }
    nextCurated.push(cid);
    const cleanedSources = (attribution.curatedSources[cid] ?? ["manual"]).filter(
      (s) => !disallowedPresetTags.has(s),
    );
    nextCuratedSources[cid] =
      cleanedSources.length > 0 ? cleanedSources : ["manual"];
  }

  const nextFlatpaks: string[] = [];
  const nextFlatpakSources: Record<string, string[]> = {};

  for (const fid of software.flatpak_ids) {
    const rawSources = attribution.flatpakSources[fid] ?? [];
    const remainingSources = rawSources.filter(
      (s) => !disallowedPresetTags.has(s),
    );
    const wasExclusivelyFromDisallowedPreset =
      disallowedPresetFlatpakIds.has(fid) &&
      (rawSources.length === 0 ||
        (rawSources.some((s) => disallowedPresetTags.has(s)) &&
          remainingSources.length === 0));

    if (wasExclusivelyFromDisallowedPreset) {
      removedAppIds.push(fid);
      continue;
    }
    nextFlatpaks.push(fid);
    nextFlatpakSources[fid] =
      remainingSources.length > 0 ? remainingSources : ["manual"];
  }

  return {
    software: {
      preset_ids: [],
      curated_ids: nextCurated,
      flatpak_ids: nextFlatpaks,
    },
    attribution: {
      curatedSources: nextCuratedSources,
      flatpakSources: nextFlatpakSources,
    },
    removedAppIds,
  };
}

export type AppInstallBadgeKind = "deb" | "rpm" | "flatpak" | "pre_baked" | "native";

/**
 * Determine the exact delivery format badge for a curated app on the currently selected distro
 * (preventing Flatpak-delivered curated apps or immutable Bazzite apps from being mislabeled as DEB/RPM).
 */
export function resolveAppInstallBadge(
  app: CuratedApp,
  distro: DistroSpec | undefined,
): AppInstallBadgeKind {
  const isImmutable = distro?.adapter === "fedora-atomic-v1";
  const installer =
    isImmutable && app.immutable_installer
      ? app.immutable_installer
      : distro
        ? app.installers[distro.family]
        : (app.installers.ubuntu ?? app.installers.fedora);

  if (!installer) return "native";
  switch (installer.kind) {
    case "pre_baked":
      return "pre_baked";
    case "flatpak":
      return "flatpak";
    case "apt":
    case "direct_deb":
      return "deb";
    case "dnf":
    case "direct_rpm":
      return "rpm";
  }
}

export interface ResolvedDistroSoftware {
  aptPkgs: string[];
  dnfPkgs: string[];
  directDebIds: string[];
  directRpmIds: string[];
  needsRpmfusion: boolean;
  gamingReady: boolean;
  flatpakIds: string[];
}

/**
 * Resolve a `SoftwareSelection` (with or without unexpanded `preset_ids`) for a specific `DistroSpec`,
 * mirroring Rust `gfl_adapter::resolve_software` 1:1 for cross-stack parity verification.
 */
export function resolveSoftwareForDistro(
  catalog: RemoteCatalog,
  distro: DistroSpec,
  selection: SoftwareSelection,
): ResolvedDistroSoftware {
  const curatedIds: string[] = [];
  const flatpakIds: string[] = [];
  let gamingReady = false;

  const pushUniq = (arr: string[], v: string) => {
    if (!arr.includes(v)) arr.push(v);
  };

  for (const pid of selection.preset_ids) {
    const preset = catalog.curated_presets.find((p) => p.id === pid);
    if (!preset) continue;
    if (preset.enables_gaming_ready) gamingReady = true;
    for (const cid of preset.curated_ids) pushUniq(curatedIds, cid);
    for (const fid of preset.flatpak_ids) pushUniq(flatpakIds, fid);
  }
  for (const cid of selection.curated_ids) pushUniq(curatedIds, cid);
  for (const fid of selection.flatpak_ids) pushUniq(flatpakIds, fid);

  const isImmutable = distro.adapter === "fedora-atomic-v1";
  const aptPkgs: string[] = [];
  const dnfPkgs: string[] = [];
  const directDebIds: string[] = [];
  const directRpmIds: string[] = [];
  const nativeCuratedApps: CuratedApp[] = [];
  let needsRpmfusion = false;

  for (const cid of curatedIds) {
    const app = catalog.curated_apps.find((a) => a.id === cid);
    if (!app) continue;
    const baseInstaller = app.installers[distro.family];
    if (!baseInstaller) continue;
    if (baseInstaller.kind === "flatpak") {
      pushUniq(flatpakIds, baseInstaller.app_id);
    } else {
      nativeCuratedApps.push(app);
      switch (baseInstaller.kind) {
        case "apt":
          for (const p of baseInstaller.packages) pushUniq(aptPkgs, p);
          break;
        case "dnf":
          for (const p of baseInstaller.packages) pushUniq(dnfPkgs, p);
          if (baseInstaller.needs_rpmfusion) needsRpmfusion = true;
          break;
        case "direct_deb":
          pushUniq(directDebIds, app.id);
          break;
        case "direct_rpm":
          pushUniq(directRpmIds, app.id);
          break;
        case "pre_baked":
          if (baseInstaller.enables_gaming_ready) gamingReady = true;
          break;
      }
    }
  }

  if (isImmutable) {
    const immutableFlatpaks: string[] = [];
    for (const app of nativeCuratedApps) {
      const imm = app.immutable_installer;
      if (!imm) continue;
      if (imm.kind === "pre_baked" && imm.enables_gaming_ready) {
        gamingReady = true;
      } else if (imm.kind === "flatpak") {
        pushUniq(immutableFlatpaks, imm.app_id);
      }
    }
    for (const fid of flatpakIds) pushUniq(immutableFlatpaks, fid);
    return {
      aptPkgs: [],
      dnfPkgs: [],
      directDebIds: [],
      directRpmIds: [],
      needsRpmfusion: false,
      gamingReady,
      flatpakIds: immutableFlatpaks,
    };
  }

  return {
    aptPkgs,
    dnfPkgs,
    directDebIds,
    directRpmIds,
    needsRpmfusion,
    gamingReady,
    flatpakIds,
  };
}

