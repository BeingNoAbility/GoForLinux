import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import {
  decodeRecipeShareInput,
  encodeRecipeShareHash,
  validateRecipe,
} from "../src/lib/recipe";
import { resolveSoftwareForDistro } from "../src/lib/softwareModel";
import {
  RESERVED_USERNAMES,
  isHostOnlyProxyUrl,
  isValidGitEmail,
  isValidGitName,
  isValidHostname,
  isValidNoProxy,
  isValidProxyUrl,
  isValidSshPublicKey,
  isValidTimezone,
  isValidUsernameFormat,
} from "../src/lib/validation";
import { useAppStore } from "../src/store/appStore";
import type { RemoteCatalog } from "../src/types/gfl";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "../../../..");
const catalog = JSON.parse(
  fs.readFileSync(path.join(repoRoot, "catalog/catalog.v1.json"), "utf-8"),
) as RemoteCatalog;

interface CrossStackVectors {
  expected_distro_ids: string[];
  expected_mirror_pools: string[];
  expected_curated_app_ids: string[];
  validation_vectors: {
    usernames: { input: string; valid: boolean }[];
    hostnames: { input: string; valid: boolean }[];
    timezones: { input: string; valid: boolean }[];
    ssh_keys: { input: string; valid: boolean }[];
    proxy_urls: { input: string; valid: boolean }[];
    host_only_proxy_urls: { input: string; host_only: boolean }[];
    no_proxy_values: { input: string; valid: boolean }[];
    git_names?: { input: string; valid: boolean }[];
    git_emails?: { input: string; valid: boolean }[];
  };
  software_resolution_vectors: {
    distro_id: string;
    preset_ids: string[];
    curated_ids: string[];
    flatpak_ids: string[];
    expected_apt_pkgs: string[];
    expected_online_apt_pkgs?: string[];
    expected_vendor_apt_ids: string[];
    expected_online_guided_ids: string[];
    expected_gaming_ready: boolean;
    expected_needs_ffmpeg_full: boolean;
    expected_flatpaks: string[];
  }[];
  recipe_roundtrip: Record<string, unknown>;
  cross_region_recipe_roundtrip: Record<string, unknown>;
}

const vectors = JSON.parse(
  fs.readFileSync(
    path.join(repoRoot, "tests/fixtures/cross-stack-vectors.json"),
    "utf-8",
  ),
) as CrossStackVectors;

describe("Cross-Stack Parity with Rust (tests/fixtures/cross-stack-vectors.json)", () => {
  it("matches expected distros, mirror pools, and curated apps", () => {
    expect(catalog.distros.map((d) => d.id)).toEqual(vectors.expected_distro_ids);
    expect(Object.keys(catalog.mirror_pools).sort()).toEqual(
      [...vectors.expected_mirror_pools].sort(),
    );
    expect(catalog.curated_apps.map((a) => a.id)).toEqual(
      vectors.expected_curated_app_ids,
    );
  });

  it("matches every Rust validation vector 1:1", () => {
    for (const v of vectors.validation_vectors.usernames) {
      const ok = isValidUsernameFormat(v.input) && !RESERVED_USERNAMES.has(v.input);
      expect(ok, `username=${v.input}`).toBe(v.valid);
    }
    for (const v of vectors.validation_vectors.hostnames) {
      expect(isValidHostname(v.input), `hostname=${v.input}`).toBe(v.valid);
    }
    for (const v of vectors.validation_vectors.timezones) {
      expect(isValidTimezone(v.input), `timezone=${v.input}`).toBe(v.valid);
    }
    for (const v of vectors.validation_vectors.ssh_keys) {
      expect(isValidSshPublicKey(v.input), `ssh_key=${v.input}`).toBe(v.valid);
    }
    for (const v of vectors.validation_vectors.proxy_urls) {
      expect(isValidProxyUrl(v.input), `proxy=${v.input}`).toBe(v.valid);
    }
    for (const v of vectors.validation_vectors.host_only_proxy_urls) {
      expect(isHostOnlyProxyUrl(v.input), `host_only_proxy=${v.input}`).toBe(
        v.host_only,
      );
    }
    for (const v of vectors.validation_vectors.no_proxy_values) {
      expect(isValidNoProxy(v.input), `no_proxy=${v.input}`).toBe(v.valid);
    }
    for (const v of vectors.validation_vectors.git_names ?? []) {
      expect(isValidGitName(v.input), `git_name=${v.input}`).toBe(v.valid);
    }
    for (const v of vectors.validation_vectors.git_emails ?? []) {
      expect(isValidGitEmail(v.input), `git_email=${v.input}`).toBe(v.valid);
    }
  });

  it("matches every Rust 3-tier software resolution vector", () => {
    for (const vec of vectors.software_resolution_vectors) {
      const distro = catalog.distros.find((d) => d.id === vec.distro_id)!;
      expect(distro, `missing distro ${vec.distro_id}`).toBeDefined();
      const resolved = resolveSoftwareForDistro(
        catalog,
        distro,
        {
          preset_ids: vec.preset_ids,
          curated_ids: vec.curated_ids,
          flatpak_ids: vec.flatpak_ids,
        },
        true,
      );
      expect(resolved.aptPkgs).toEqual(vec.expected_apt_pkgs);
      expect(resolved.onlineAptPkgs).toEqual(vec.expected_online_apt_pkgs ?? []);
      expect(resolved.vendorAptIds).toEqual(vec.expected_vendor_apt_ids);
      expect(resolved.onlineGuidedIds).toEqual(vec.expected_online_guided_ids);
      expect(resolved.gamingReady).toBe(vec.expected_gaming_ready);
      expect(resolved.needsFfmpegFull).toBe(vec.expected_needs_ffmpeg_full);
      expect(resolved.flatpakIds).toEqual(vec.expected_flatpaks);
    }
  });

  it("round-trips recipe fixtures identically via #r= share hash and preserves local region on apply", () => {
    const validated = validateRecipe(vectors.recipe_roundtrip, catalog);
    const shareHash = encodeRecipeShareHash(validated);
    expect(shareHash.startsWith("#r=")).toBe(true);
    expect(decodeRecipeShareInput(shareHash, catalog)).toEqual(validated);

    const cross = validateRecipe(vectors.cross_region_recipe_roundtrip, catalog);
    useAppStore.setState({
      localization: {
        locale: "zh_CN.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "cn",
      },
    });
    useAppStore.getState().applyRecipe(cross);
    const after = useAppStore.getState();
    expect(after.localization.region_profile).toBe("cn");
    expect(after.localization.locale).toBe("zh_CN.UTF-8");
    expect(after.software.curated_ids).toContain("wechat");
  });
});
