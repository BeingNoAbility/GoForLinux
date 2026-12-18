import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import {
  BUNDLED_CATALOG_GENERATED_AT,
  enrichBundledCatalog,
} from "../src/lib/catalogOverlay";
import {
  decodeRecipeShareInput,
  encodeRecipeShareHash,
  validateRecipe,
} from "../src/lib/recipe";
import { resolveSoftwareForDistro } from "../src/lib/softwareModel";
import {
  RESERVED_USERNAMES,
  isValidDotfilesRepoUrl,
  isValidGithubMirrorUrl,
  isValidHostname,
  isValidProxyUrl,
  isValidSshPublicKey,
  isValidTimezone,
  isValidUsernameFormat,
} from "../src/lib/validation";
import type { RemoteCatalog } from "../src/types/gfl";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "../../../..");
const rawCatalog = JSON.parse(
  fs.readFileSync(path.join(repoRoot, "catalog/catalog.v1.json"), "utf-8"),
) as RemoteCatalog;
const catalog = enrichBundledCatalog(rawCatalog);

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
}

const vectors = JSON.parse(
  fs.readFileSync(
    path.join(repoRoot, "tests/fixtures/cross-stack-vectors.json"),
    "utf-8",
  ),
) as CrossStackVectors;

describe("Cross-Stack Parity with Rust (tests/fixtures/cross-stack-vectors.json)", () => {
  it("matches expected distros, mirror pools, curated apps, and newer-signed-catalog bypass", () => {
    expect(catalog.distros.map((d) => d.id)).toEqual(vectors.expected_distro_ids);
    expect(Object.keys(catalog.mirror_pools).sort()).toEqual(
      [...vectors.expected_mirror_pools].sort(),
    );
    expect(catalog.curated_apps.map((a) => a.id)).toEqual(
      vectors.expected_curated_app_ids,
    );

    // Newer signed remote catalogs hold full add/remove authority (skip legacy builtins overlay)
    const newerCatalog: RemoteCatalog = {
      ...rawCatalog,
      generated_at: "2027-01-01T00:00:00Z",
      distros: [rawCatalog.distros[0]],
    };
    expect(newerCatalog.generated_at > BUNDLED_CATALOG_GENERATED_AT).toBe(true);
    const bypassed = enrichBundledCatalog(newerCatalog);
    expect(bypassed.distros).toHaveLength(1);
    expect(bypassed.distros[0].id).toBe(rawCatalog.distros[0].id);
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
});
