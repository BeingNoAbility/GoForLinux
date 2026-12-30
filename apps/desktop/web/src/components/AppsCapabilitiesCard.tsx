import { Cpu, Gauge, HardDriveDownload, Info } from "lucide-react";
import { SHUANGPIN_OPTIONS } from "../lib/personalization";
import { resolveAppOfflineTier } from "../lib/softwareModel";
import { estimateVaultBytes } from "../store/appTypes";
import { useAppStore } from "../store/appStore";
import type {
  ContainerRuntime,
  ImePreset,
  RegionProfile,
  ShuangpinSchema,
} from "../types/gfl";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { Toggle } from "./ui/Toggle";

export function AppsCapabilitiesCard() {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const isTauri = useAppStore((s) => s.isTauri);
  const hostPreflight = useAppStore((s) => s.hostPreflight);
  const output = useAppStore((s) => s.output);
  const setOutput = useAppStore((s) => s.setOutput);
  const experience = useAppStore((s) => s.experience);
  const setExperience = useAppStore((s) => s.setExperience);
  const localization = useAppStore((s) => s.localization);
  const setLocalization = useAppStore((s) => s.setLocalization);
  const software = useAppStore((s) => s.software);
  const catalog = useAppStore((s) => s.catalog);
  const distroId = useAppStore((s) => s.distroId);
  const offlineCache = useAppStore((s) => s.offlineCache);
  const useMirrors = useAppStore((s) => s.useMirrors);
  const setUseMirrors = useAppStore((s) => s.setUseMirrors);
  const speedtesting = useAppStore((s) => s.speedtesting);
  const speedtest = useAppStore((s) => s.speedtest);
  const speedtestError = useAppStore((s) => s.speedtestError);
  const runSpeedtest = useAppStore((s) => s.runSpeedtest);

  const isLinuxToGo = output.mode === "linux_to_go";
  const distro = catalog.distros.find((d) => d.id === distroId) ?? catalog.distros[0];
  const hasOnlineOnlySelected = software.curated_ids.some((id) => {
    const app = catalog.curated_apps.find((a) => a.id === id);
    if (!app) return false;
    const tier = resolveAppOfflineTier(app, distro);
    return tier === "online_stage2_apt" || tier === "online_guided";
  });
  const detectedNvidia = hostPreflight?.gpus.find((g) => g.vendor === "nvidia") ?? null;

  const optionalStackActiveCount =
    (experience.multimedia_codecs ? 1 : 0) +
    (experience.gaming_ready ? 1 : 0) +
    (experience.dev_toolchain ? 1 : 0) +
    (experience.container_runtime && experience.container_runtime !== "none" ? 1 : 0);

  const estVaultGiB = (
    estimateVaultBytes({
      output: { ...output, bundle_offline_packages: true },
      software,
      offlineCache,
    }) /
    1024 ** 3
  ).toFixed(1);
  const freeCacheGiB =
    hostPreflight?.cache_free_bytes != null
      ? (hostPreflight.cache_free_bytes / 1024 ** 3).toFixed(1)
      : null;

  const winningMirror =
    speedtest?.iso.results.find((r) => r.reachable) ??
    speedtest?.pkg.results.find((r) => r.reachable) ??
    null;

  return (
    <div className="space-y-4">
      {/* Card 1: System Capabilities, Drivers & Input (100% Portable Recipe Domain) */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-4">
        <h2 className="text-sm font-semibold inline-flex items-center gap-1.5">
          <Cpu className="w-4 h-4 text-accent-fg" aria-hidden="true" />
          {t.system.experienceTitle}
        </h2>

        {/* Portable Region + IME + Shuangpin row */}
        <div className="grid grid-cols-1 @md:grid-cols-2 @2xl:grid-cols-3 gap-2.5">
          <div className="space-y-1">
            <label
              htmlFor="gfl-select-region"
              className="text-xs font-medium text-fg-secondary block"
            >
              {t.system.regionLabel}
            </label>
            <select
              id="gfl-select-region"
              value={localization.region_profile}
              onChange={(e) =>
                setLocalization({ region_profile: e.target.value as RegionProfile })
              }
              className="w-full h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
            >
              <option value="global">{t.system.regions.global}</option>
              <option value="cn">{t.system.regions.cn}</option>
              <option value="jp">{t.system.regions.jp}</option>
              <option value="kr">{t.system.regions.kr}</option>
            </select>
          </div>

          <div className="space-y-1">
            <label
              htmlFor="gfl-select-ime"
              className="text-xs font-medium text-fg-secondary block"
            >
              {t.system.imeLabel}
            </label>
            <select
              id="gfl-select-ime"
              value={experience.ime_preset}
              onChange={(e) => setExperience({ ime_preset: e.target.value as ImePreset })}
              className="w-full h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
            >
              <option value="none">{t.system.imes.none}</option>
              <option value="pinyin">{t.system.imes.pinyin}</option>
              <option value="rime">{t.system.imes.rime}</option>
              <option value="mozc">{t.system.imes.mozc}</option>
              <option value="hangul">{t.system.imes.hangul}</option>
            </select>
          </div>

          {experience.ime_preset === "pinyin" && (
            <div className="space-y-1">
              <label
                htmlFor="gfl-select-shuangpin"
                className="text-xs font-medium text-fg-secondary block"
              >
                {t.system.shuangpinLabel}
              </label>
              <select
                id="gfl-select-shuangpin"
                value={experience.shuangpin_schema ?? "full_pinyin"}
                onChange={(e) =>
                  setExperience({ shuangpin_schema: e.target.value as ShuangpinSchema })
                }
                className="w-full h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
              >
                {SHUANGPIN_OPTIONS.map((opt) => (
                  <option key={opt.id} value={opt.id}>
                    {uiLang === "zh-CN" ? opt.zh : opt.en}
                  </option>
                ))}
              </select>
            </div>
          )}
        </div>

        {/* Core Platform Toggles: Zero-Snap & GPU / NVIDIA Open */}
        <div className="space-y-3 pt-2 border-t border-border-subtle">
          <Toggle
            checked={experience.zero_snap_experience}
            onChange={(v) => setExperience({ zero_snap_experience: v })}
            label={t.system.zeroSnap}
            description={t.system.zeroSnapDesc}
          />
          <div className="space-y-1.5">
            {isLinuxToGo ? (
              <Toggle
                checked={Boolean(experience.togo_nvidia_open)}
                onChange={(v) => setExperience({ togo_nvidia_open: v })}
                label={t.system.togoNvidiaOpen}
                description={t.system.togoNvidiaOpenDesc}
              />
            ) : (
              <Toggle
                checked={experience.auto_gpu_driver}
                onChange={(v) => setExperience({ auto_gpu_driver: v })}
                label={t.system.autoGpu}
                description={t.system.autoGpuDesc}
              />
            )}
            {detectedNvidia && (
              <p className="text-[11px] text-accent-fg font-medium pl-0.5">
                {t.system.gpuDetectedHint(detectedNvidia.name)}
              </p>
            )}
          </div>
        </div>

        {/* Compact Disclosure for Gaming, Media, Dev Toolchain & Container Runtime */}
        <Disclosure
          title={`${t.system.stackDisclosureTitle} (${t.system.stackActiveCount(optionalStackActiveCount)})`}
        >
          <div className="space-y-2.5 pt-2">
            <Toggle
              checked={experience.multimedia_codecs}
              onChange={(v) => setExperience({ multimedia_codecs: v })}
              label={t.system.codecs}
            />
            <Toggle
              checked={experience.gaming_ready}
              onChange={(v) => setExperience({ gaming_ready: v })}
              label={t.system.gaming}
            />
            <Toggle
              checked={Boolean(experience.dev_toolchain)}
              onChange={(v) => setExperience({ dev_toolchain: v })}
              label={t.system.devToolchain}
            />
            <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-subtle">
              <label
                htmlFor="gfl-select-container"
                className="text-xs font-medium text-fg-primary"
              >
                {t.system.containerLabel}
              </label>
              <select
                id="gfl-select-container"
                value={experience.container_runtime ?? "none"}
                onChange={(e) =>
                  setExperience({ container_runtime: e.target.value as ContainerRuntime })
                }
                className="h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
              >
                <option value="none">{t.system.containers.none}</option>
                <option value="podman_rootless">{t.system.containers.podman_rootless}</option>
                <option value="docker">{t.system.containers.docker}</option>
              </select>
            </div>
          </div>
        </Disclosure>
      </section>

      {/* Card 2: Offline Vault & Download Mirror Acceleration */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
        <h2 className="text-sm font-semibold inline-flex items-center gap-1.5">
          <HardDriveDownload className="w-4 h-4 text-accent-fg" aria-hidden="true" />
          {isTauri ? t.system.advancedTitle : t.system.webAdvancedTitle}
        </h2>

        {!isTauri && (
          <p className="text-xs text-fg-secondary">{t.system.webOfflineDesktopHint}</p>
        )}

        {isTauri && output.mode !== "vm_seed" && (
          <div className="space-y-2">
            <Toggle
              checked={Boolean(output.bundle_offline_packages)}
              onChange={(v) => setOutput({ bundle_offline_packages: v })}
              label={t.apps.offlineVaultTitle}
              description={t.apps.offlineVaultDesc}
            />
            <p className="text-[11px] text-fg-secondary font-mono">
              {t.apps.offlineVaultEstimate(estVaultGiB, freeCacheGiB)}
            </p>
            {output.bundle_offline_packages && hasOnlineOnlySelected && (
              <p className="text-xs text-info-fg bg-info-soft border border-info-border rounded-lg p-2.5 flex items-start gap-2">
                <Info className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
                <span>{t.apps.offlineVaultOnlineAppsNote}</span>
              </p>
            )}
            {isLinuxToGo &&
              experience.togo_nvidia_open &&
              !output.bundle_offline_packages && (
                <p className="text-xs text-info-fg bg-info-soft border border-info-border rounded-lg p-2.5 flex items-start gap-2">
                  <Info className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
                  <span>{t.apps.offlineVaultL2gNvidiaHint}</span>
                </p>
              )}
          </div>
        )}

        <div className="pt-2 border-t border-border-subtle space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <Toggle
              inline
              checked={useMirrors}
              onChange={setUseMirrors}
              label={t.system.useMirrors}
            />
            {isTauri && (
              <Button
                variant="secondary"
                size="sm"
                loading={speedtesting}
                leftIcon={<Gauge className="w-3.5 h-3.5" aria-hidden="true" />}
                onClick={() => void runSpeedtest()}
              >
                {speedtesting
                  ? t.system.speedtesting
                  : speedtest
                    ? `${t.system.speedtestReady} (${speedtest.iso.results.length})`
                    : t.system.runSpeedtest}
              </Button>
            )}
          </div>
          {winningMirror && (
            <p className="text-xs text-success-fg font-medium">
              {t.system.speedtestWinner(
                winningMirror.name,
                winningMirror.ttfb_ms,
                winningMirror.throughput_kbps,
              )}
            </p>
          )}
          {speedtestError && <p className="text-xs text-danger-fg">{speedtestError}</p>}
        </div>
      </section>
    </div>
  );
}
