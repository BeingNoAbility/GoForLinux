import { ADVISORY_MESSAGES, type AdvisoryText } from "../i18n/advisories";
import type { UiLang } from "../i18n";
import type {
  AdvisoryCode,
  HostPreflightReport,
  OutputMode,
  PreflightAdvisory,
} from "../types/gfl";
import type { TargetPcScope } from "../store/appTypes";

export const MIN_CACHE_FREE_WARN_BYTES = 10 * 1024 ** 3;
export const MIN_ESP_FREE_BYTES = 30 * 1024 * 1024;

/** Single source of truth for advisories relevant to portable Linux To Go hosts. */
export const L2G_ADVISORY_CODES: ReadonlySet<AdvisoryCode> = new Set([
  "legacy_bios_detected",
  "apple_silicon_target_pc_note",
  "unsupported_wifi_chipset",
  "low_system_ram",
]);

export function getL2gAdvisories(
  preflight: HostPreflightReport | null,
): PreflightAdvisory[] {
  if (!preflight) return [];
  return preflight.advisories.filter((a) => L2G_ADVISORY_CODES.has(a.code));
}

export function localizeAdvisory(
  adv: PreflightAdvisory,
  preflight: HostPreflightReport,
  uiLang: UiLang,
): AdvisoryText {
  const m = ADVISORY_MESSAGES[uiLang];
  switch (adv.code) {
    case "legacy_bios_detected":
      return m.legacy_bios_detected;
    case "intel_rst_vmd_active":
      return m.intel_rst_vmd_active;
    case "nvidia_secure_boot":
      return m.nvidia_secure_boot;
    case "fast_startup_enabled":
      return m.fast_startup_enabled;
    case "bit_locker_enabled":
      return m.bit_locker_enabled;
    case "apple_silicon_target_pc_note":
      return m.apple_silicon_target_pc_note;
    case "unsupported_wifi_chipset": {
      const bad = preflight.wifi_adapters.filter(
        (w) => w.support !== "supported",
      );
      const names =
        bad.length > 0
          ? bad.map((w) => w.name).join(", ")
          : adv.title.replace(/^Wi-Fi chipset caveat:\s*/i, "") || "Wi-Fi";
      const noDriver = bad.some((w) => w.support === "unsupported_no_driver");
      return m.unsupported_wifi_chipset(names, noDriver);
    }
    case "low_esp_free_space": {
      const espMiB =
        preflight.esp_free_bytes != null
          ? (preflight.esp_free_bytes / (1024 * 1024)).toFixed(1)
          : "0.0";
      return m.low_esp_free_space(espMiB, adv.severity === "blocker");
    }
    case "low_unallocated_disk_space": {
      const freeGiB =
        preflight.max_internal_unallocated_bytes != null
          ? (preflight.max_internal_unallocated_bytes / 1024 ** 3).toFixed(1)
          : "0.0";
      const reqMatch = adv.title.match(/Less than\s+(\d+)\s+GiB/i);
      const reqGiB = reqMatch ? reqMatch[1] : "30";
      return m.low_unallocated_disk_space(reqGiB, freeGiB);
    }
    case "low_system_ram": {
      const ramGiB =
        preflight.total_ram_bytes != null
          ? (preflight.total_ram_bytes / 1024 ** 3).toFixed(1)
          : "0.0";
      return m.low_system_ram(ramGiB);
    }
    default:
      return { title: adv.title, detail: adv.detail };
  }
}

export function hasPreflightWarning(
  preflight: HostPreflightReport | null,
  outputMode: OutputMode,
  targetPcScope: TargetPcScope,
): boolean {
  if (!preflight) return false;
  const lowCache =
    preflight.cache_free_bytes != null &&
    preflight.cache_free_bytes < MIN_CACHE_FREE_WARN_BYTES;
  if (outputMode === "linux_to_go") {
    const hasL2gWarn = getL2gAdvisories(preflight).some((a) => a.severity !== "info");
    return preflight.firmware === "legacy_bios" || hasL2gWarn || lowCache;
  }
  if (outputMode === "usb_uefi") {
    if (targetPcScope !== "this_pc") return lowCache;
    const hasAdv = preflight.advisories.some((a) => a.severity !== "info");
    const lowEsp =
      preflight.esp_free_bytes != null && preflight.esp_free_bytes < MIN_ESP_FREE_BYTES;
    return hasAdv || lowEsp || lowCache;
  }
  return lowCache;
}
