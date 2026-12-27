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
