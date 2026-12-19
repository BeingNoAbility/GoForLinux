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
  isValidDotfilesRepoUrl,
  isValidGithubMirrorUrl,
  isValidHostname,
  isValidProxyUrl,
  isValidSshPublicKey,
  isValidTimezone,
  isValidUsernameFormat,
} from "../src/lib/validation";
import { useIntentStore } from "../src/stores/intentStore";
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
    dotfiles_urls: { input: string; valid: boolean }[];
    github_mirror_urls: { input: string; valid: boolean }[];
  };
  software_resolution_vectors: {
    distro_id: string;
    preset_ids: string[];
    curated_ids: string[];
    flatpak_ids: string[];
    expected_apt_pkgs: string[];
    expected_dnf_pkgs: string[];
    expected_direct_deb_ids: string[];
    expected_direct_rpm_ids: string[];
    expected_needs_rpmfusion: boolean;
    expected_gaming_ready: boolean;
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
    for (const v of vectors.validation_vectors.dotfiles_urls) {
      expect(isValidDotfilesRepoUrl(v.input), `dotfiles=${v.input}`).toBe(v.valid);
    }
    for (const v of vectors.validation_vectors.github_mirror_urls) {
      expect(isValidGithubMirrorUrl(v.input), `github_mirror=${v.input}`).toBe(
        v.valid,
      );
    }
  });

  it("matches every Rust software resolution vector across Ubuntu, Fedora, and Bazzite", () => {
    for (const vec of vectors.software_resolution_vectors) {
      const distro = catalog.distros.find((d) => d.id === vec.distro_id)!;
      expect(distro, `missing distro ${vec.distro_id}`).toBeDefined();
      const resolved = resolveSoftwareForDistro(catalog, distro, {
        preset_ids: vec.preset_ids,
        curated_ids: vec.curated_ids,
        flatpak_ids: vec.flatpak_ids,
      });
      expect(resolved.aptPkgs, vec.distro_id).toEqual(vec.expected_apt_pkgs);
      expect(resolved.dnfPkgs, vec.distro_id).toEqual(vec.expected_dnf_pkgs);
      expect(resolved.directDebIds, vec.distro_id).toEqual(
        vec.expected_direct_deb_ids,
      );
      expect(resolved.directRpmIds, vec.distro_id).toEqual(
        vec.expected_direct_rpm_ids,
      );
      expect(resolved.needsRpmfusion, vec.distro_id).toBe(
        vec.expected_needs_rpmfusion,
      );
      expect(resolved.gamingReady, vec.distro_id).toBe(
        vec.expected_gaming_ready,
      );
      expect(resolved.flatpakIds, vec.distro_id).toEqual(vec.expected_flatpaks);
    }
  });

  it("round-trips the cross-stack recipe fixture identically via #r= share hash", () => {
    const validated = validateRecipe(vectors.recipe_roundtrip, catalog);
    const shareHash = encodeRecipeShareHash(validated);
    expect(shareHash.startsWith("#r=")).toBe(true);
    const decoded = decodeRecipeShareInput(shareHash, catalog);
    expect(decoded).toEqual(validated);
  });

  it("accepts cross-region recipes (e.g. jp mirror + cn_daily/wechat) and preserves recipient region/locale", () => {
    const validated = validateRecipe(
      vectors.cross_region_recipe_roundtrip,
      catalog,
    );
    expect(validated.region_profile).toBe("jp");
    expect(validated.software.preset_ids).toContain("cn_daily");
    expect(validated.software.curated_ids).toContain("wechat");

    const shareHash = encodeRecipeShareHash(validated);
    expect(decodeRecipeShareInput(shareHash, catalog)).toEqual(validated);

    // Applying a foreign-region recipe must preserve the recipient's local region_profile and locale.
    useIntentStore.setState({
      localization: {
        locale: "zh_CN.UTF-8",
        timezone: "Asia/Shanghai",
        keyboard_layout: "us",
        keyboard_variant: null,
        region_profile: "cn",
      },
    });
    useIntentStore.getState().applyRecipe(validated, catalog);
    const after = useIntentStore.getState();
    expect(after.localization.region_profile).toBe("cn");
    expect(after.localization.locale).toBe("zh_CN.UTF-8");
    expect(after.software.curated_ids).toContain("wechat");
  });
});
