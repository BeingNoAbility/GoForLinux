import type {
  ContainerRuntime,
  ExperienceConfig,
  ImePreset,
  RegionProfile,
  RemoteCatalog,
  SoftwareSelection,
} from "../types/gfl";
import {
  getReleaseDownloadProfile,
  type DesktopDownloadOs,
} from "./hostPlatform.ts";
import { hasControlChars, isValidDotfilesRepoUrl } from "./validation.ts";

export interface GflRecipe {
  schema_version: number;
  name?: string | null;
  description?: string | null;
  distro_id: string;
  include_live_entry: boolean;
  region_profile: RegionProfile;
  experience: ExperienceConfig;
  software: SoftwareSelection;
}

const MAX_SHARE_CODE_CHARS = 24_576;
const MAX_DECODED_BYTES = 16_384;
const MAX_RAW_JSON_BYTES = 65_536;
const MAX_NAME_CHARS = 80;
const MAX_DESCRIPTION_CHARS = 280;
const MAX_PRESET_IDS = 64;
const MAX_CURATED_IDS = 128;
const MAX_FLATPAK_IDS = 256;

const VALID_REGIONS: RegionProfile[] = ["global", "cn", "jp", "kr"];
const VALID_IMES: ImePreset[] = ["none", "pinyin", "mozc", "hangul"];
const VALID_CONTAINER_RUNTIMES: ContainerRuntime[] = [
  "none",
  "podman_rootless",
  "docker",
];
const SAFE_ID_RE = /^[a-z0-9][a-z0-9._-]{0,63}$/;
const SAFE_TOKEN_RE = /^[A-Za-z0-9_-]{1,64}$/;

const ALLOWED_RECIPE_KEYS = new Set([
  "schema_version",
  "name",
  "description",
  "distro_id",
  "include_live_entry",
  "region_profile",
  "experience",
  "software",
]);

const ALLOWED_EXPERIENCE_KEYS = new Set([
  "ime_preset",
  "cjk_font_tuning",
  "auto_gpu_driver",
  "multimedia_codecs",
  "gaming_ready",
  "windows_like_desktop",
  "dev_toolchain",
  "container_runtime",
  "dotfiles_repo",
]);

const ALLOWED_SOFTWARE_KEYS = new Set([
  "preset_ids",
  "curated_ids",
  "flatpak_ids",
]);

export function isValidFlatpakId(id: string): boolean {
  if (!id || id.length > 255) return false;
  const parts = id.split(".");
  if (parts.length < 3) return false;
  return parts.every(
    (p) =>
      p.length > 0 &&
      !/^[0-9]/.test(p) &&
      /^[A-Za-z0-9_-]+$/.test(p),
  );
}

function encodeBase64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const b of bytes) {
    binary += String.fromCharCode(b);
  }
  return btoa(binary)
    .replace(/\+/g, "-")
    .replace(/\//g, "_")
    .replace(/=+$/g, "");
}

function decodeBase64Url(code: string): Uint8Array {
  if (!code || code.length > MAX_SHARE_CODE_CHARS) {
    throw new Error("Invalid or oversized recipe share code.");
  }
  if (!/^[A-Za-z0-9_-]+={0,2}$/.test(code)) {
    throw new Error("Recipe share code contains invalid base64url characters.");
  }
  const normalized = code.replace(/-/g, "+").replace(/_/g, "/");
  const padLen = (4 - (normalized.length % 4)) % 4;
  if (padLen === 3) {
    throw new Error("Malformed base64url length.");
  }
  const padded = normalized + "=".repeat(padLen);
  const bin = atob(padded);
  if (bin.length > MAX_DECODED_BYTES) {
    throw new Error("Decoded recipe exceeds 16 KiB safety limit.");
  }
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) {
    out[i] = bin.charCodeAt(i);
  }
  return out;
}

function findRParam(params: string): string | null {
  for (const rawPart of params.split("&")) {
    const part = rawPart.trim();
    if (part.startsWith("r=")) {
      const token = part.slice(2).trim();
      if (token) return token;
    }
  }
  return null;
}

/**
 * Strictly checks whether a URL hash (`#r=...`) or query string (`?r=...`) carries a
 * standalone non-empty `r` parameter — avoiding substring false positives on unrelated
 * parameters such as `?user=alice` or `?filter=foo`.
 */
export function hasRecipeParamInLocation(
  hash: string,
  search: string,
): boolean {
  const cleanHash = hash.startsWith("#") ? hash.slice(1) : hash;
  if (cleanHash && findRParam(cleanHash) !== null) {
    return true;
  }
  const cleanSearch = search.startsWith("?") ? search.slice(1) : search;
  if (cleanSearch && findRParam(cleanSearch) !== null) {
    return true;
  }
  return false;
}

export function extractShareToken(input: string): string | null {
  const trimmed = input.trim();
  if (!trimmed) return null;

  const hashIdx = trimmed.indexOf("#");
  const beforeHash = hashIdx >= 0 ? trimmed.slice(0, hashIdx) : trimmed;
  if (hashIdx >= 0) {
    const fromFrag = findRParam(trimmed.slice(hashIdx + 1));
    if (fromFrag) return fromFrag;
  }

  const qIdx = beforeHash.indexOf("?");
  if (qIdx >= 0) {
    const fromQuery = findRParam(beforeHash.slice(qIdx + 1));
    if (fromQuery) return fromQuery;
  }

  if (hashIdx >= 0) {
    return null;
  }

  if (trimmed.startsWith("r=")) {
    const token = trimmed.slice(2).split("&")[0]?.trim() ?? "";
    return token || null;
  }

  if (trimmed.includes("://")) {
    return null;
  }

  return trimmed;
}

function resolveOptionalBoolean(
  val: unknown,
  defaultVal: boolean,
  fieldName: string,
): boolean {
  if (val === undefined) return defaultVal;
  if (typeof val !== "boolean") {
    throw new Error(`Invalid boolean field \`${fieldName}\` in recipe.`);
  }
  return val;
}

export function validateRecipe(
  raw: unknown,
  catalog: RemoteCatalog | null,
): GflRecipe {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error("Recipe must be a JSON object.");
  }
  const obj = raw as Record<string, unknown>;

  const hasTarget = "target" in obj;
  const hasDistroId = "distro_id" in obj;
  if (hasTarget && hasDistroId) {
    throw new Error(
      "Ambiguous recipe payload: cannot contain both `target` and top-level `distro_id`.",
    );
  }
  const isIntentShape = hasTarget && !hasDistroId;

  const schemaVersion = obj.schema_version;
  if (schemaVersion !== 1) {
    throw new Error(`Unsupported recipe schema_version: ${String(schemaVersion)}`);
  }

  let distroId: unknown;
  let includeLive = true;
  let regionProfile: unknown = "global";

  if (isIntentShape) {
    if (!obj.target || typeof obj.target !== "object" || Array.isArray(obj.target)) {
      throw new Error("Invalid `target` object in intent payload.");
    }
    const target = obj.target as Record<string, unknown>;
    distroId = target.distro_id;
    if (target.include_live_entry !== undefined) {
      if (typeof target.include_live_entry !== "boolean") {
        throw new Error("Invalid `target.include_live_entry` boolean.");
      }
      includeLive = target.include_live_entry;
    }
    if (obj.localization !== undefined && obj.localization !== null) {
      if (typeof obj.localization !== "object" || Array.isArray(obj.localization)) {
        throw new Error("Invalid `localization` object in intent payload.");
      }
      const loc = obj.localization as Record<string, unknown>;
      if (loc.region_profile !== undefined) {
        regionProfile = loc.region_profile;
      }
    }
  } else {
    for (const key of Object.keys(obj)) {
      if (!ALLOWED_RECIPE_KEYS.has(key)) {
        throw new Error(`Unknown or disallowed field \`${key}\` in recipe.`);
      }
    }
    distroId = obj.distro_id;
    if (obj.include_live_entry !== undefined) {
      if (typeof obj.include_live_entry !== "boolean") {
        throw new Error("Invalid `include_live_entry` boolean in recipe.");
      }
      includeLive = obj.include_live_entry;
    }
    if (obj.region_profile !== undefined) {
      regionProfile = obj.region_profile;
    }
  }

  if (typeof distroId !== "string" || !SAFE_ID_RE.test(distroId)) {
    throw new Error("Invalid distro_id in recipe.");
  }
  if (
    typeof regionProfile !== "string" ||
    !VALID_REGIONS.includes(regionProfile as RegionProfile)
  ) {
    throw new Error(`Invalid region_profile: ${String(regionProfile)}`);
  }
  const validRegion = regionProfile as RegionProfile;

  let name: string | undefined;
  if (obj.name !== undefined && obj.name !== null) {
    if (
      typeof obj.name !== "string" ||
      [...obj.name].length > MAX_NAME_CHARS ||
      hasControlChars(obj.name)
    ) {
      throw new Error("Recipe name must be <= 80 printable characters.");
    }
    if (obj.name.trim().length > 0) {
      name = obj.name;
    }
  }

  let description: string | undefined;
  if (obj.description !== undefined && obj.description !== null) {
    if (
      typeof obj.description !== "string" ||
      [...obj.description].length > MAX_DESCRIPTION_CHARS ||
      hasControlChars(obj.description)
    ) {
      throw new Error("Recipe description must be <= 280 printable characters.");
    }
    if (obj.description.trim().length > 0) {
      description = obj.description;
    }
  }

  if (
    obj.experience !== undefined &&
    (typeof obj.experience !== "object" ||
      obj.experience === null ||
      Array.isArray(obj.experience))
  ) {
    throw new Error("Invalid `experience` object in recipe.");
  }
  const rawExp = (obj.experience as Record<string, unknown> | undefined) ?? {};
  if (!isIntentShape) {
    for (const key of Object.keys(rawExp)) {
      if (!ALLOWED_EXPERIENCE_KEYS.has(key)) {
        throw new Error(`Unknown field \`experience.${key}\` in recipe.`);
      }
    }
  }
  const imeRaw = rawExp.ime_preset ?? "none";
  if (typeof imeRaw !== "string" || !VALID_IMES.includes(imeRaw as ImePreset)) {
    throw new Error(`Invalid ime_preset: ${String(imeRaw)}`);
  }
  const devToolchain = resolveOptionalBoolean(
    rawExp.dev_toolchain,
    false,
    "experience.dev_toolchain",
  );
  const ctRaw = rawExp.container_runtime ?? "none";
  if (
    typeof ctRaw !== "string" ||
    !VALID_CONTAINER_RUNTIMES.includes(ctRaw as ContainerRuntime)
  ) {
    throw new Error(`Invalid container_runtime: ${String(ctRaw)}`);
  }
  const containerRuntime = ctRaw as ContainerRuntime;

  let dotfilesRepo: string | undefined;
  if (rawExp.dotfiles_repo !== undefined && rawExp.dotfiles_repo !== null) {
    if (typeof rawExp.dotfiles_repo !== "string") {
      throw new Error("Invalid string field `experience.dotfiles_repo` in recipe.");
    }
    const trimmedRepo = rawExp.dotfiles_repo.trim();
    if (trimmedRepo.length > 0) {
      if (!isValidDotfilesRepoUrl(trimmedRepo)) {
        throw new Error(
          `Invalid HTTPS dotfiles repository URL \`${trimmedRepo}\` in recipe.`,
        );
      }
      dotfilesRepo = trimmedRepo;
    }
  }

  const experience: ExperienceConfig = {
    ime_preset: imeRaw as ImePreset,
    cjk_font_tuning: resolveOptionalBoolean(
      rawExp.cjk_font_tuning,
      false,
      "experience.cjk_font_tuning",
    ),
    auto_gpu_driver: resolveOptionalBoolean(
      rawExp.auto_gpu_driver,
      true,
      "experience.auto_gpu_driver",
    ),
    multimedia_codecs: resolveOptionalBoolean(
      rawExp.multimedia_codecs,
      true,
      "experience.multimedia_codecs",
    ),
    gaming_ready: resolveOptionalBoolean(
      rawExp.gaming_ready,
      false,
      "experience.gaming_ready",
    ),
    windows_like_desktop: resolveOptionalBoolean(
      rawExp.windows_like_desktop,
      false,
      "experience.windows_like_desktop",
    ),
    ...(devToolchain ? { dev_toolchain: true } : {}),
    ...(containerRuntime !== "none"
      ? { container_runtime: containerRuntime }
      : {}),
    ...(dotfilesRepo ? { dotfiles_repo: dotfilesRepo } : {}),
  };

  if (
    obj.software !== undefined &&
    (typeof obj.software !== "object" ||
      obj.software === null ||
      Array.isArray(obj.software))
  ) {
    throw new Error("Invalid `software` object in recipe.");
  }
  const rawSw = (obj.software as Record<string, unknown> | undefined) ?? {};
  if (!isIntentShape) {
    for (const key of Object.keys(rawSw)) {
      if (!ALLOWED_SOFTWARE_KEYS.has(key)) {
        throw new Error(`Unknown field \`software.${key}\` in recipe.`);
      }
    }
  }
  const toStringList = (
    val: unknown,
    label: string,
    maxItems: number,
  ): string[] => {
    if (val === undefined || val === null) return [];
    if (!Array.isArray(val) || !val.every((x) => typeof x === "string")) {
      throw new Error(`Invalid \`${label}\` array in recipe.`);
    }
    if (val.length > maxItems) {
      throw new Error(`\`${label}\` exceeds maximum of ${maxItems} entries.`);
    }
    return Array.from(new Set(val as string[]));
  };

  const presetIds = toStringList(rawSw.preset_ids, "preset_ids", MAX_PRESET_IDS);
  const curatedIds = toStringList(
    rawSw.curated_ids,
    "curated_ids",
    MAX_CURATED_IDS,
  );
  const flatpakIds = toStringList(
    rawSw.flatpak_ids,
    "flatpak_ids",
    MAX_FLATPAK_IDS,
  );

  for (const id of [...presetIds, ...curatedIds]) {
    if (!SAFE_TOKEN_RE.test(id)) {
      throw new Error(`Invalid software identifier \`${id}\` in recipe.`);
    }
  }
  for (const fp of flatpakIds) {
    if (!isValidFlatpakId(fp)) {
      throw new Error(`Invalid Flatpak ID \`${fp}\` in recipe.`);
    }
  }

  if (catalog) {
    const distro = catalog.distros.find((d) => d.id === distroId);
    if (!distro) {
      throw new Error(`Unknown distribution \`${distroId}\` in recipe.`);
    }
    for (const p of presetIds) {
      const preset = catalog.curated_presets.find((x) => x.id === p);
      if (!preset) {
        throw new Error(`Unknown starter preset \`${p}\` in recipe.`);
      }
      if (
        !preset.regions.includes("*") &&
        !preset.regions.includes(validRegion)
      ) {
        throw new Error(
          `Starter preset \`${p}\` is not available in region \`${validRegion}\`.`,
        );
      }
    }
    for (const a of curatedIds) {
      const app = catalog.curated_apps.find((x) => x.id === a);
      if (!app) {
        throw new Error(`Unknown curated app \`${a}\` in recipe.`);
      }
      if (
        !app.regions.includes("*") &&
        !app.regions.includes(validRegion)
      ) {
        throw new Error(
          `Curated app \`${a}\` is not available in region \`${validRegion}\`.`,
        );
      }
      const hasInstaller =
        Boolean(app.installers[distro.family]) ||
        (distro.adapter === "fedora-atomic-v1" &&
          Boolean(app.immutable_installer));
      if (!hasInstaller) {
        throw new Error(
          `Curated app \`${a}\` has no installer for \`${distro.family}\`.`,
        );
      }
    }
  }

  return {
    schema_version: 1,
    ...(name !== undefined ? { name } : {}),
    ...(description !== undefined ? { description } : {}),
    distro_id: distroId,
    include_live_entry: includeLive,
    region_profile: validRegion,
    experience,
    software: {
      preset_ids: presetIds,
      curated_ids: curatedIds,
      flatpak_ids: flatpakIds,
    },
  };
}

export function serializeRecipeJson(recipe: GflRecipe): string {
  return `${JSON.stringify(recipe, null, 2)}\n`;
}

export function parseRecipeJson(
  jsonText: string,
  catalog: RemoteCatalog | null,
): GflRecipe {
  const cleaned = jsonText.replace(/^\uFEFF/, "").trim();
  const byteLen = new TextEncoder().encode(cleaned).length;
  if (!cleaned || byteLen > MAX_RAW_JSON_BYTES) {
    throw new Error("Recipe file is empty or exceeds 64 KiB maximum size.");
  }
  const parsed: unknown = JSON.parse(cleaned);
  return validateRecipe(parsed, catalog);
}

export function encodeRecipeShareHash(recipe: GflRecipe): string {
  const cleanDotfiles = recipe.experience.dotfiles_repo?.trim() || "";
  const normalized: GflRecipe = {
    ...recipe,
    experience: {
      ime_preset: recipe.experience.ime_preset,
      cjk_font_tuning: recipe.experience.cjk_font_tuning,
      auto_gpu_driver: recipe.experience.auto_gpu_driver,
      multimedia_codecs: recipe.experience.multimedia_codecs,
      gaming_ready: recipe.experience.gaming_ready,
      windows_like_desktop: recipe.experience.windows_like_desktop,
      ...(recipe.experience.dev_toolchain ? { dev_toolchain: true } : {}),
      ...(recipe.experience.container_runtime &&
      recipe.experience.container_runtime !== "none"
        ? { container_runtime: recipe.experience.container_runtime }
        : {}),
      ...(cleanDotfiles && isValidDotfilesRepoUrl(cleanDotfiles)
        ? { dotfiles_repo: cleanDotfiles }
        : {}),
    },
  };
  const bytes = new TextEncoder().encode(JSON.stringify(normalized));
  return `#r=${encodeBase64Url(bytes)}`;
}

export function encodeRecipeDeepLink(recipe: GflRecipe): string {
  const hash = encodeRecipeShareHash(recipe);
  return `goforlinux://recipe?r=${hash.slice(3)}`;
}

export function buildCliInitSnippet(
  shareUrlOrHash: string,
  username = "alex",
  os?: DesktopDownloadOs,
): string {
  const safeUser = /^[a-z_][a-z0-9_-]{0,31}$/.test(username) ? username : "alex";
  const safeShare = shareUrlOrHash.replace(/["`\\$\n\r]/g, "");
  const bin = os ? getReleaseDownloadProfile(os).cliBinary : "gfl";
  return `${bin} init-intent --recipe "${safeShare}" --user ${safeUser} --out intent.json`;
}

export function decodeRecipeShareInput(
  input: string,
  catalog: RemoteCatalog | null,
): GflRecipe {
  const token = extractShareToken(input);
  if (!token) {
    throw new Error("No recipe `#r=...` token found.");
  }
  const bytes = decodeBase64Url(token);
  const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  return validateRecipe(JSON.parse(text), catalog);
}

export function importRecipeTextOrShare(
  input: string,
  catalog: RemoteCatalog | null,
): GflRecipe {
  const cleaned = input.replace(/^\uFEFF/, "").trim();
  if (!cleaned) {
    throw new Error("Recipe input is empty.");
  }
  if (cleaned.startsWith("{")) {
    return parseRecipeJson(cleaned, catalog);
  }
  return decodeRecipeShareInput(cleaned, catalog);
}
