import type {
  CuratedApp,
  CuratedPreset,
  DefaultBrowser,
  DistroSpec,
  RegionProfile,
  RemoteCatalog,
  SoftwareSelection,
} from "../types/gfl";

export type OfflineTierBadge =
  | "offline_apt"
  | "offline_vendor_apt"
  | "offline_flatpak"
  | "online_stage2_apt"
  | "online_guided";

export interface ResolvedDistroSoftware {
  aptPkgs: string[];
  onlineAptPkgs: string[];
  vendorAptIds: string[];
  flatpakIds: string[];
  needsFfmpegFull: boolean;
  onlineGuidedIds: string[];
  gamingReady: boolean;
}

export function isRegionAllowed(
  allowedRegions: string[],
  region: RegionProfile,
): boolean {
  return allowedRegions.includes("*") || allowedRegions.includes(region);
}

export function resolveAppOfflineTier(
  app: CuratedApp,
  distro?: DistroSpec,
): OfflineTierBadge {
  if (app.offline_tier === "online_stage2_apt") return "online_stage2_apt";
  const inst = app.installers[distro?.family ?? "ubuntu"];
  if (!inst) return "online_guided";
  switch (inst.kind) {
    case "apt":
      return inst.requires_i386 ? "online_stage2_apt" : "offline_apt";
    case "apt_vendor_repo":
      return "offline_vendor_apt";
    case "flatpak":
      return "offline_flatpak";
    case "online_guided":
      return "online_guided";
  }
}

export function computePresetProgress(
  preset: CuratedPreset,
  software: SoftwareSelection,
): { selected: number; total: number; state: "none" | "partial" | "all" } {
  const total = preset.curated_ids.length + preset.flatpak_ids.length;
  const selected =
    preset.curated_ids.filter((id) => software.curated_ids.includes(id)).length +
    preset.flatpak_ids.filter((id) => software.flatpak_ids.includes(id)).length;
  const state =
    total > 0 && selected === total ? "all" : selected > 0 ? "partial" : "none";
  return { selected, total, state };
}

/**
 * Resolve `SoftwareSelection` for a `DistroSpec` — mirrors Rust `gfl_schema::resolve_software_for_distro` 1:1.
 */
export function resolveSoftwareForDistro(
  catalog: RemoteCatalog,
  distro: DistroSpec,
  selection: SoftwareSelection,
  zeroSnapExperience = true,
  defaultBrowser: DefaultBrowser = "auto",
  explicitGamingReady = false,
): ResolvedDistroSoftware {
  const curatedIds: string[] = [];
  const flatpakIds: string[] = [];
  let gamingReady = Boolean(explicitGamingReady);
  let needsFfmpegFull = false;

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

  if (defaultBrowser === "chrome") pushUniq(curatedIds, "chrome");
  else if (defaultBrowser === "edge") pushUniq(curatedIds, "edge");
  else if (defaultBrowser === "firefox") pushUniq(curatedIds, "firefox");

  const aptPkgs: string[] = [];
  const onlineAptPkgs: string[] = [];
  const vendorAptIds: string[] = [];
  const onlineGuidedIds: string[] = [];

  for (const cid of curatedIds) {
    const app = catalog.curated_apps.find((a) => a.id === cid);
    if (!app) continue;
    const inst = app.installers[distro.family];
    if (!inst) continue;
    switch (inst.kind) {
      case "apt":
        if (inst.requires_i386 || app.offline_tier === "online_stage2_apt") {
          for (const p of inst.packages) pushUniq(onlineAptPkgs, p);
        } else {
          for (const p of inst.packages) pushUniq(aptPkgs, p);
        }
        break;
      case "apt_vendor_repo":
        pushUniq(vendorAptIds, app.id);
        break;
      case "flatpak":
        pushUniq(flatpakIds, inst.app_id);
        if (inst.needs_ffmpeg_full) needsFfmpegFull = true;
        break;
      case "online_guided":
        pushUniq(onlineGuidedIds, app.id);
        break;
    }
  }

  if (zeroSnapExperience) {
    pushUniq(flatpakIds, "org.mozilla.firefox");
    needsFfmpegFull = true;
  }

  return {
    aptPkgs,
    onlineAptPkgs,
    vendorAptIds,
    flatpakIds,
    needsFfmpegFull,
    onlineGuidedIds,
    gamingReady,
  };
}
