import type {
  ExperienceConfig,
  HostPreflightReport,
  RegionProfile,
  RemoteCatalog,
} from "../types/gfl.ts";

export type GuidedPurposeId = "everyday" | "gaming" | "dev" | "custom";

export type RecommendationReasonKey =
  | "everydayDefault"
  | "gamingNvidia"
  | "gamingAmdIntel"
  | "devDefault"
  | "devNvidiaSecureBoot"
  | "customChoice";

export interface RecommendationContext {
  region: RegionProfile;
  locale?: string;
  hostPreflight: HostPreflightReport | null;
  catalog: RemoteCatalog | null;
  currentDistroId?: string;
}

export interface PurposeRecommendation {
  purpose: GuidedPurposeId;
  distroId: string;
  reasonKey: RecommendationReasonKey;
  experiencePatch: Partial<ExperienceConfig>;
  presetIds: string[];
  extraCuratedIds: string[];
  hardwareDetectedNvidia: boolean;
  hardwareDetectedSecureBoot: boolean;
}

function pickAvailableDistro(
  preferredId: string,
  fallbackId: string,
  catalog: RemoteCatalog | null,
): string {
  if (!catalog || catalog.distros.length === 0) return preferredId;
  if (catalog.distros.some((d) => d.id === preferredId)) return preferredId;
  if (catalog.distros.some((d) => d.id === fallbackId)) return fallbackId;
  return catalog.distros[0].id;
}

/**
 * Pure, deterministic recommendation engine mapping a beginner's goal ("what do you mainly do?")
 * + host hardware preflight + network region to the best Linux edition, desktop defaults, and starter apps.
 */
export function recommendConfigForPurpose(
  purpose: GuidedPurposeId,
  ctx: RecommendationContext,
): PurposeRecommendation {
  const { region, locale, hostPreflight, catalog, currentDistroId } = ctx;
  const hasNvidia = Boolean(
    hostPreflight?.gpus.some((g) => g.vendor === "nvidia"),
  );
  const hasNvidiaSecureBoot = Boolean(
    hostPreflight?.advisories.some((a) => a.code === "nvidia_secure_boot") ||
      (hostPreflight?.secure_boot && hasNvidia),
  );
  // Purpose selection intentionally leaves `ime_preset` and `cjk_font_tuning` untouched:
  // language & input method are managed independently from download mirror region and usage scenario.
  const commonExperience: Partial<ExperienceConfig> = {
    windows_like_desktop: true,
    multimedia_codecs: true,
    auto_gpu_driver: true,
  };
  const preferCnDaily =
    Boolean(locale?.toLowerCase().startsWith("zh_cn")) || region === "cn";
  const basePresets = preferCnDaily ? ["everyday", "cn_daily"] : ["everyday"];

  switch (purpose) {
    case "everyday":
      return {
        purpose,
        distroId: pickAvailableDistro(
          "ubuntu-26.04-lts-desktop",
          "ubuntu-26.04-lts-desktop",
          catalog,
        ),
        reasonKey: "everydayDefault",
        experiencePatch: {
          ...commonExperience,
          gaming_ready: false,
          dev_toolchain: false,
        },
        presetIds: basePresets,
        extraCuratedIds: [],
        hardwareDetectedNvidia: hasNvidia,
        hardwareDetectedSecureBoot: hasNvidiaSecureBoot,
      };

    case "gaming": {
      const targetId = hasNvidia ? "bazzite-nvidia" : "bazzite-kde";
      return {
        purpose,
        distroId: pickAvailableDistro(targetId, "bazzite-kde", catalog),
        reasonKey: hasNvidia ? "gamingNvidia" : "gamingAmdIntel",
        experiencePatch: {
          ...commonExperience,
          gaming_ready: true,
          dev_toolchain: false,
        },
        presetIds: preferCnDaily
          ? ["everyday", "gaming", "cn_daily"]
          : ["everyday", "gaming"],
        extraCuratedIds: [],
        hardwareDetectedNvidia: hasNvidia,
        hardwareDetectedSecureBoot: hasNvidiaSecureBoot,
      };
    }

    case "dev": {
      const targetId = hasNvidiaSecureBoot
        ? "ubuntu-26.04-lts-desktop"
        : "fedora-kde-45";
      return {
        purpose,
        distroId: pickAvailableDistro(
          targetId,
          "ubuntu-26.04-lts-desktop",
          catalog,
        ),
        reasonKey: hasNvidiaSecureBoot ? "devNvidiaSecureBoot" : "devDefault",
        experiencePatch: {
          ...commonExperience,
          gaming_ready: false,
          dev_toolchain: true,
        },
        presetIds: basePresets,
        extraCuratedIds: ["vscode"],
        hardwareDetectedNvidia: hasNvidia,
        hardwareDetectedSecureBoot: hasNvidiaSecureBoot,
      };
    }

    case "custom":
      return {
        purpose,
        distroId: pickAvailableDistro(
          currentDistroId || "ubuntu-26.04-lts-desktop",
          "ubuntu-26.04-lts-desktop",
          catalog,
        ),
        reasonKey: "customChoice",
        experiencePatch: {},
        presetIds: [],
        extraCuratedIds: [],
        hardwareDetectedNvidia: hasNvidia,
        hardwareDetectedSecureBoot: hasNvidiaSecureBoot,
      };
  }
}

/**
 * Infer the closest beginner scenario card from an existing `UserIntent`
 * so switching back from Expert Workbench to Guided Setup stays naturally synchronized.
 */
export function inferPurposeFromIntent(
  distroId: string,
  experience: Pick<ExperienceConfig, "gaming_ready" | "dev_toolchain">,
): GuidedPurposeId {
  if (distroId === "bazzite-kde" || distroId === "bazzite-nvidia") {
    return "gaming";
  }
  if (experience.dev_toolchain || distroId === "fedora-kde-45") {
    return "dev";
  }
  if (distroId === "ubuntu-26.04-lts-desktop" && !experience.gaming_ready) {
    return "everyday";
  }
  return "custom";
}
