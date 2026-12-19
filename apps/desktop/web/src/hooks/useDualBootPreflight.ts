import { useCallback, useMemo, useState } from "react";
import { gflApi } from "../lib/ipc";
import { getHostFlashUiCapabilities } from "../lib/validation";
import { useEnvironment, useIntentConfig } from "../state/wizardStore";
import type { AdvisoryCode, PreflightAdvisory } from "../types/gfl";
import { FLASH_DUALBOOT_ADVISORIES } from "../components/flash/PartitionBlueprints";
import { copyTextToClipboard } from "../components/RecipeModal";
import { announceStatus } from "../components/ui/LiveRegion";

export const VMD_SAFEBOOT_CMD = "bcdedit /set {current} safeboot minimal";

const ALWAYS_RELEVANT_GUIDED_CODES = new Set<AdvisoryCode>([
  "legacy_bios_detected",
  "unsupported_wifi_chipset",
  "low_system_ram",
  "apple_silicon_target_pc_note",
]);

export function useDualBootPreflight(options?: {
  includeHardwareExtras?: boolean;
}) {
  const includeHardwareExtras = options?.includeHardwareExtras ?? false;
  const {
    isTauri,
    uiLang,
    t,
    catalog,
    hostInfo,
    hostPreflight,
    refreshingPreflight,
    refreshHostPreflight,
  } = useEnvironment();
  const { distroId, output } = useIntentConfig();

  const [checkedAdvisories, setCheckedAdvisories] = useState<
    Record<string, boolean>
  >({});
  const [vmdCopied, setVmdCopied] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);

  const isToGo = output.mode === "linux_to_go";
  const currentDistro = useMemo(
    () =>
      catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0],
    [catalog, distroId],
  );
  const isFedoraFamily = currentDistro?.family === "fedora";

  const hostFlashCaps = useMemo(
    () => getHostFlashUiCapabilities(hostInfo?.host_os, isTauri),
    [hostInfo?.host_os, isTauri],
  );

  const advisories = useMemo<PreflightAdvisory[]>(() => {
    const all = hostPreflight?.advisories ?? [];
    if (all.length === 0) return [];
    return all.filter((a) => {
      if (isToGo) {
        if (!includeHardwareExtras) return false;
        if (ALWAYS_RELEVANT_GUIDED_CODES.has(a.code)) return true;
        return a.code === "nvidia_secure_boot" && isFedoraFamily;
      }
      if (FLASH_DUALBOOT_ADVISORIES.has(a.code)) return true;
      if (includeHardwareExtras) {
        if (a.code === "unsupported_wifi_chipset") return true;
        if (a.code === "nvidia_secure_boot" && isFedoraFamily) return true;
      }
      return false;
    });
  }, [hostPreflight?.advisories, includeHardwareExtras, isFedoraFamily, isToGo]);

  const toggleChecked = useCallback((code: string) => {
    setCheckedAdvisories((prev) => ({ ...prev, [code]: !prev[code] }));
  }, []);

  const handleOpenDiskMgmt = useCallback(async () => {
    setActionError(null);
    try {
      await gflApi.openDiskManagement();
    } catch (err: unknown) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleOpenPowerCfg = useCallback(async () => {
    setActionError(null);
    try {
      await gflApi.openPowerOptions();
    } catch (err: unknown) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleCopyVmdCommand = useCallback(() => {
    void copyTextToClipboard(VMD_SAFEBOOT_CMD);
    setVmdCopied(true);
    announceStatus(t.v05.flash.vmdCopiedCmd, "polite");
    window.setTimeout(() => setVmdCopied(false), 2000);
  }, [t.v05.flash.vmdCopiedCmd]);

  return {
    uiLang,
    t,
    advisories,
    checkedAdvisories,
    toggleChecked,
    refreshingPreflight,
    refreshHostPreflight,
    showDiskMgmtShortcut: hostFlashCaps.showWindowsDiskMgmtShortcut,
    showPowerCfgShortcut: hostFlashCaps.showWindowsPowerCfgShortcut,
    handleOpenDiskMgmt,
    handleOpenPowerCfg,
    vmdCopied,
    handleCopyVmdCommand,
    actionError,
  };
}
