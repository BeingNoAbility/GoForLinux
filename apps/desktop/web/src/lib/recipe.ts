import type {
  ExperienceConfig,
  RegionProfile,
  RemoteCatalog,
  SoftwareSelection,
} from "../types/gfl";
import {
  getReleaseDownloadProfile,
  type DesktopDownloadOs,
} from "./hostPlatform.ts";
import { normalizeExperienceConfig } from "./personalization.ts";
import { hasControlChars } from "./validation.ts";

export type RecipeErrorCode =
  | "empty_input"
  | "too_large"
  | "invalid_share_code"
  | "invalid_json"
  | "unsupported_schema"
  | "forbidden_field"
  | "unknown_distro"
  | "unknown_app"
  | "invalid_field";

export class RecipeParseError extends Error {
  readonly code: RecipeErrorCode;
  readonly detail?: string;

  constructor(code: RecipeErrorCode, message: string, detail?: string) {
    super(message);
    this.name = "RecipeParseError";
    this.code = code;
    this.detail = detail;
  }
}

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
const SAFE_ID_RE = /^[a-z0-9][a-z0-9._-]{0,63}$/;
const SAFE_TOKEN_RE = /^[A-Za-z0-9_-]{1,64}$/;

const FORBIDDEN_RECIPE_KEYS = new Set([
  "identity",
  "network",
  "mirrors",
  "output",
  "safety_mode",
  "password",
  "password_hash",
  "password_sha512",
  "passphrase",
  "secrets_passphrase",
  "login_passphrase",
  "wifi",
  "psk",
  "wifi_psk",
  "proxy",
  "proxy_http",
  "proxy_https",
  "proxy_url",
  "http_url",
  "https_url",
  "socks_url",
  "no_proxy",
  "secret",
  "secrets",
  "credentials",
  "private_key",
  "token",
  "auth_token",
  "api_key",
  "username",
  "hostname",
  "display_name",
  "auto_login",
  "ssh_authorized_keys",
  "enable_ssh_server",
  "git_name",
  "git_email",
  "git_user",
  "target_disk_id",
  "target_disk_serial",
  "togo_nonce",
  "togo_disk_guid",
  "gpt_seed",
  "l2g_seed",
  "dotfiles_repo",
  "__proto__",
  "constructor",
  "prototype",
]);

function assertNoForbiddenKeysRecursive(node: unknown, depth = 0): void {
  if (depth > 16 || !node || typeof node !== "object") return;
  if (Array.isArray(node)) {
    for (const item of node) assertNoForbiddenKeysRecursive(item, depth + 1);
    return;
  }
  for (const [k, v] of Object.entries(node as Record<string, unknown>)) {
    if (FORBIDDEN_RECIPE_KEYS.has(k.toLowerCase())) {
      throw new RecipeParseError(
        "forbidden_field",
        `Disallowed field \`${k}\` in recipe.`,
        k,
      );
    }
    assertNoForbiddenKeysRecursive(v, depth + 1);
  }
}

export function isValidFlatpakId(id: string): boolean {
  if (!id || id.length > 255) return false;
  const parts = id.split(".");
  if (parts.length < 3) return false;
  return parts.every(
    (p) => p.length > 0 && !/^[0-9]/.test(p) && /^[A-Za-z0-9_-]+$/.test(p),
  );
}

function encodeBase64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
}

function decodeBase64Url(code: string): Uint8Array {
  if (!code) {
    throw new RecipeParseError(
      "invalid_share_code",
      "Invalid or oversized recipe share code.",
    );
  }
  if (code.length > MAX_SHARE_CODE_CHARS) {
    throw new RecipeParseError(
      "too_large",
      "Invalid or oversized recipe share code.",
    );
  }
  if (!/^[A-Za-z0-9_-]+={0,2}$/.test(code)) {
    throw new RecipeParseError(
      "invalid_share_code",
      "Recipe share code contains invalid base64url characters.",
    );
  }
  const normalized = code.replace(/-/g, "+").replace(/_/g, "/");
  const padLen = (4 - (normalized.length % 4)) % 4;
  if (padLen === 3) {
    throw new RecipeParseError(
      "invalid_share_code",
      "Malformed base64url length.",
    );
  }
  let bin: string;
  try {
    bin = atob(normalized + "=".repeat(padLen));
  } catch {
    throw new RecipeParseError(
      "invalid_share_code",
      "Recipe share code contains invalid base64url characters.",
    );
  }
  if (bin.length > MAX_DECODED_BYTES) {
    throw new RecipeParseError(
      "too_large",
      "Decoded recipe exceeds 16 KiB safety limit.",
    );
  }
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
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

export function hasRecipeParamInLocation(hash: string, search: string): boolean {
  const cleanHash = hash.startsWith("#") ? hash.slice(1) : hash;
  if (cleanHash && findRParam(cleanHash) !== null) return true;
  const cleanSearch = search.startsWith("?") ? search.slice(1) : search;
  return Boolean(cleanSearch && findRParam(cleanSearch) !== null);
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
  if (hashIdx >= 0) return null;
  if (trimmed.startsWith("r=")) {
    const token = trimmed.slice(2).split("&")[0]?.trim() ?? "";
    return token || null;
  }
  if (trimmed.includes("://")) return null;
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
    throw new RecipeParseError("invalid_json", "Recipe must be a JSON object.");
  }
  const obj = raw as Record<string, unknown>;
  const hasTarget = "target" in obj;
  const hasDistroId = "distro_id" in obj;
  if (hasTarget && hasDistroId) {
    throw new RecipeParseError("invalid_field", "Ambiguous recipe payload.");
  }
  const isIntentShape = hasTarget && !hasDistroId;

  if (obj.schema_version !== 1) {
    throw new RecipeParseError(
      "unsupported_schema",
      `Unsupported recipe schema_version: ${String(obj.schema_version)}`,
      obj.schema_version === undefined ? undefined : String(obj.schema_version),
    );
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
    includeLive = resolveOptionalBoolean(
      target.include_live_entry,
      true,
      "target.include_live_entry",
    );
    if (obj.localization && typeof obj.localization === "object" && !Array.isArray(obj.localization)) {
      const loc = obj.localization as Record<string, unknown>;
      if (loc.region_profile !== undefined) regionProfile = loc.region_profile;
    }
  } else {
    assertNoForbiddenKeysRecursive(obj);
    distroId = obj.distro_id;
    includeLive = resolveOptionalBoolean(obj.include_live_entry, true, "include_live_entry");
    if (obj.region_profile !== undefined) regionProfile = obj.region_profile;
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
    if (obj.name.trim().length > 0) name = obj.name;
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
    if (obj.description.trim().length > 0) description = obj.description;
  }

  const rawExp = (obj.experience as Record<string, unknown> | undefined) ?? {};
  const experience = normalizeExperienceConfig(rawExp);

  const rawSw = (obj.software as Record<string, unknown> | undefined) ?? {};
  const toList = (val: unknown, label: string, max: number): string[] => {
    if (val === undefined || val === null) return [];
    if (!Array.isArray(val) || !val.every((x) => typeof x === "string")) {
      throw new Error(`Invalid \`${label}\` array in recipe.`);
    }
    if (val.length > max) throw new Error(`\`${label}\` exceeds maximum of ${max}.`);
    return Array.from(new Set(val as string[]));
  };
  const presetIds = toList(rawSw.preset_ids, "preset_ids", MAX_PRESET_IDS);
  const curatedIds = toList(rawSw.curated_ids, "curated_ids", MAX_CURATED_IDS);
  const flatpakIds = toList(rawSw.flatpak_ids, "flatpak_ids", MAX_FLATPAK_IDS);

  for (const id of [...presetIds, ...curatedIds]) {
    if (!SAFE_TOKEN_RE.test(id)) throw new Error(`Invalid identifier \`${id}\` in recipe.`);
  }
  for (const fp of flatpakIds) {
    if (!isValidFlatpakId(fp)) throw new Error(`Invalid Flatpak ID \`${fp}\` in recipe.`);
  }

  if (catalog) {
    const distro = catalog.distros.find((d) => d.id === distroId);
    if (!distro) {
      throw new RecipeParseError(
        "unknown_distro",
        `Unknown distribution \`${distroId}\` in recipe.`,
        distroId,
      );
    }
    for (const p of presetIds) {
      if (!catalog.curated_presets.some((x) => x.id === p)) {
        throw new RecipeParseError(
          "unknown_app",
          `Unknown starter preset \`${p}\` in recipe.`,
          p,
        );
      }
    }
    for (const a of curatedIds) {
      const app = catalog.curated_apps.find((x) => x.id === a);
      if (!app || !app.installers[distro.family]) {
        throw new RecipeParseError(
          "unknown_app",
          `Unknown or unsupported curated app \`${a}\` in recipe.`,
          a,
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

export function parseRecipeJson(jsonText: string, catalog: RemoteCatalog | null): GflRecipe {
  const cleaned = jsonText.replace(/^\uFEFF/, "").trim();
  const byteLen = new TextEncoder().encode(cleaned).length;
  if (!cleaned) {
    throw new RecipeParseError("empty_input", "Recipe file is empty.");
  }
  if (byteLen > MAX_RAW_JSON_BYTES) {
    throw new RecipeParseError(
      "too_large",
      "Recipe file is empty or exceeds 64 KiB maximum size.",
    );
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(cleaned);
  } catch {
    throw new RecipeParseError("invalid_json", "Invalid recipe JSON syntax.");
  }
  return validateRecipe(parsed, catalog);
}

export function encodeRecipeShareHash(recipe: GflRecipe): string {
  const normalized: GflRecipe = {
    ...recipe,
    experience: normalizeExperienceConfig(recipe.experience as unknown as Record<string, unknown>),
  };
  return `#r=${encodeBase64Url(new TextEncoder().encode(JSON.stringify(normalized)))}`;
}

export function encodeRecipeDeepLink(recipe: GflRecipe): string {
  return `goforlinux://recipe?r=${encodeRecipeShareHash(recipe).slice(3)}`;
}

export function buildCliInitSnippet(
  shareUrlOrHash: string,
  username = "alex",
  os?: DesktopDownloadOs,
): string {
  const safeUser = /^[a-z_][a-z0-9_-]{0,31}$/.test(username) ? username : "alex";
  // Security invariant: emit ONLY a strictly whitelisted pure `#r=<base64url>` token
  // (zero shell metacharacters across Bash, Zsh, Fish, PowerShell, and Windows cmd.exe).
  const token = extractShareToken(shareUrlOrHash);
  if (!token || !/^[A-Za-z0-9_-]+$/.test(token)) {
    throw new Error("Invalid recipe share token for CLI snippet.");
  }
  const safeShare = `#r=${token}`;
  const bin = os ? getReleaseDownloadProfile(os).cliBinary : "gfl";
  return `${bin} init-intent --recipe "${safeShare}" --user ${safeUser} --out intent.json`;
}

export function decodeRecipeShareInput(
  input: string,
  catalog: RemoteCatalog | null,
): GflRecipe {
  const token = extractShareToken(input);
  if (!token) {
    throw new RecipeParseError(
      "invalid_share_code",
      "No recipe `#r=...` token found.",
    );
  }
  const bytes = decodeBase64Url(token);
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw new RecipeParseError(
      "invalid_share_code",
      "Recipe share code is not valid UTF-8.",
    );
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new RecipeParseError("invalid_json", "Invalid recipe JSON payload.");
  }
  return validateRecipe(parsed, catalog);
}

export function importRecipeTextOrShare(
  input: string,
  catalog: RemoteCatalog | null,
): GflRecipe {
  const cleaned = input.replace(/^\uFEFF/, "").trim();
  if (!cleaned) {
    throw new RecipeParseError("empty_input", "Recipe input is empty.");
  }
  return cleaned.startsWith("{")
    ? parseRecipeJson(cleaned, catalog)
    : decodeRecipeShareInput(cleaned, catalog);
}
