import { useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  FolderOpen,
  HardDrive,
  RefreshCw,
  ShieldCheck,
  Usb,
} from "lucide-react";
import {
  DESKTOP_DOWNLOAD_OS_ORDER,
  getReleaseDownloadProfile,
} from "../lib/hostPlatform";
import { gflApi } from "../lib/ipc";
import {
  OEM_BIOS_PROFILES,
  OEM_BRAND_ORDER,
  detectOemBrand,
  type OemBrandId,
} from "../lib/oemBiosProfiles";
import { buildOfflineCheatSheetText, renderQrSvgPath } from "../lib/qr";
import { encodeRecipeDeepLink, encodeRecipeShareHash } from "../lib/recipe";
import { useAppStore } from "../store/appStore";
import type { OutputMode, PhysicalDisk, PipelineEvent } from "../types/gfl";
import { EraseConfirmModal } from "./Modals";
import { Button } from "./ui/Button";
import { Toggle } from "./ui/Toggle";

function formatGiB(bytes: number): string {
  return `${(bytes / (1024 ** 3)).toFixed(1)} GiB`;
}

function formatVolumes(disk: PhysicalDisk): string {
  if (!disk.volumes || disk.volumes.length === 0) return "";
  return disk.volumes
    .map((v) => {
      const mp = v.mount_point.replace(/\\+$/, "");
      const lbl = v.label ? ` ${v.label}` : "";
      const fs = v.fs_type ? ` (${v.fs_type})` : "";
      return `${mp}${lbl}${fs}`.trim();
    })
    .filter(Boolean)
    .join(", ");
}

function phaseLabel(ev: PipelineEvent | undefined, t: ReturnType<typeof useAppStore.getState>["t"]): string {
  if (!ev) return t.flash.phases.writing;
  switch (ev.phase) {
    case "resolving_checksum":
      return t.flash.phases.resolving;
    case "downloading_iso":
      return t.flash.phases.downloading;
    case "verifying_checksum":
    case "checksum_verified":
      return t.flash.phases.verifying;
    case "generating_payload":
      return t.flash.phases.generating;
    case "downloading_offline_packages":
      return t.flash.phases.offline;
    case "formatting_usb":
      return t.flash.phases.formatting;
    default:
      return t.flash.phases.writing;
  }
}

export function StepFlash() {
  const isTauri = useAppStore((s) => s.isTauri);
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const catalog = useAppStore((s) => s.catalog);
  const distroId = useAppStore((s) => s.distroId);
  const includeLiveEntry = useAppStore((s) => s.includeLiveEntry);
  const safetyMode = useAppStore((s) => s.safetyMode);
  const username = useAppStore((s) => s.username);
  const hostname = useAppStore((s) => s.hostname);
  const localization = useAppStore((s) => s.localization);
  const experience = useAppStore((s) => s.experience);
  const software = useAppStore((s) => s.software);
  const hostPreflight = useAppStore((s) => s.hostPreflight);
  const refreshPreflight = useAppStore((s) => s.refreshPreflight);
  const output = useAppStore((s) => s.output);
  const setOutputMode = useAppStore((s) => s.setOutputMode);
  const setOutput = useAppStore((s) => s.setOutput);
  const outputPath = useAppStore((s) => s.outputPath);
  const setOutputPath = useAppStore((s) => s.setOutputPath);
  const allowFixedUsb = useAppStore((s) => s.allowFixedUsb);
  const setAllowFixedUsb = useAppStore((s) => s.setAllowFixedUsb);
  const skipLocalChecksum = useAppStore((s) => s.skipLocalChecksum);
  const setSkipLocalChecksum = useAppStore((s) => s.setSkipLocalChecksum);
  const usbDisks = useAppStore((s) => s.usbDisks);
  const refreshUsbDisks = useAppStore((s) => s.refreshUsbDisks);
  const building = useAppStore((s) => s.building);
  const cancelling = useAppStore((s) => s.cancelling);
  const progressPct = useAppStore((s) => s.progressPct);
  const pipelineEvents = useAppStore((s) => s.pipelineEvents);
  const buildError = useAppStore((s) => s.buildError);
  const buildResult = useAppStore((s) => s.buildResult);
  const startBuild = useAppStore((s) => s.startBuild);
  const cancelBuild = useAppStore((s) => s.cancelBuild);
  const getAccountErrors = useAppStore((s) => s.getAccountErrors);
  const webDownloadOs = useAppStore((s) => s.webDownloadOs);
  const setWebDownloadOs = useAppStore((s) => s.setWebDownloadOs);

  const [eraseOpen, setEraseOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const [brandId, setBrandId] = useState<OemBrandId>(() =>
    detectOemBrand(hostPreflight),
  );

  // Web Recipe Studio Handoff View
  if (!isTauri) {
    const recipe = {
      schema_version: 1,
      distro_id: distroId,
      include_live_entry: includeLiveEntry,
      region_profile: localization.region_profile,
      experience,
      software,
    };
    const shareHash = encodeRecipeShareHash(recipe);
    const shareUrl =
      typeof window !== "undefined" && /^https?:/i.test(window.location.protocol)
        ? `${window.location.origin}${window.location.pathname}${shareHash}`
        : `https://beingnoability.github.io/GoForLinux/${shareHash}`;
    const deepLink = encodeRecipeDeepLink(recipe);
    const dlProfile = getReleaseDownloadProfile(webDownloadOs);

    return (
      <div className="space-y-5">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">{t.flash.webTitle}</h1>
          <p className="text-sm text-fg-secondary mt-1">{t.flash.webMobileTip}</p>
        </div>

        <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
          <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle font-mono text-xs break-all text-fg-secondary">
            {shareUrl}
          </div>
          <div className="flex flex-wrap gap-2">
            <Button
              variant="primary"
              size="lg"
              className="min-h-[44px]"
              leftIcon={
                copied ? (
                  <Check className="w-4 h-4" aria-hidden="true" />
                ) : (
                  <Copy className="w-4 h-4" aria-hidden="true" />
                )
              }
              onClick={() => {
                void navigator.clipboard?.writeText(shareUrl);
                setCopied(true);
                window.setTimeout(() => setCopied(false), 1800);
              }}
            >
              {copied ? t.flash.webCopied : t.flash.webCopyLink}
            </Button>
            <a
              href={deepLink}
              className="hidden md:inline-flex items-center gap-2 h-10 px-4 rounded-xl bg-surface-2 hover:bg-surface-hover border border-border-control text-sm font-medium text-fg-primary"
            >
              <ExternalLink className="w-4 h-4" aria-hidden="true" />
              {t.flash.webOpenDesktop}
            </a>
          </div>
        </section>

        {/* Desktop-only installer downloads (hidden on 375px mobile per WCAG & Playwright contract) */}
        <section className="hidden md:block rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
          <div className="flex items-center justify-between gap-2">
            <h2 className="text-sm font-semibold">{t.flash.webDownloadDesktop}</h2>
            <div className="inline-flex gap-1">
              {DESKTOP_DOWNLOAD_OS_ORDER.map((os) => (
                <Button
                  key={os}
                  variant={webDownloadOs === os ? "primary" : "secondary"}
                  size="sm"
                  onClick={() => setWebDownloadOs(os)}
                >
                  {getReleaseDownloadProfile(os).osLabel}
                </Button>
              ))}
            </div>
          </div>
          <a
            href={dlProfile.primaryUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex items-center gap-2 h-10 px-4 rounded-xl bg-accent-solid hover:bg-accent-hover text-accent-on text-sm font-semibold"
          >
            <Download className="w-4 h-4" aria-hidden="true" />
            {dlProfile.primaryAsset}
          </a>
        </section>
      </div>
    );
  }

  const isUsbTarget =
    output.mode === "usb_uefi" || output.mode === "raw_iso_pass_through";
  const isRawIso = output.mode === "raw_iso_pass_through";
  const selectedDisk = usbDisks.find((d) => d.disk_id === output.target_disk_id) ?? null;
  const accountErrors = isRawIso ? {} : getAccountErrors();
  const hasAccountErrors = Object.keys(accountErrors).length > 0;
  const needsLocalIso = isRawIso || output.iso_source.kind === "local";
  const missingLocalIso = needsLocalIso && !output.iso_source.local_path?.trim();
  const missingUsb = isUsbTarget && !selectedDisk;
  const canStart = !building && !hasAccountErrors && !missingLocalIso && !missingUsb;

  const distroName =
    catalog.distros.find((d) => d.id === distroId)?.name ?? "Ubuntu 26.04 LTS";
  const oem = OEM_BIOS_PROFILES[brandId];
  const qrText = buildOfflineCheatSheetText({
    distroName,
    username: username || "linuxuser",
    hostname: hostname || "linux-pc",
    safetyMode,
    oemBrand: oem.brandName,
    bootHotkey: oem.bootMenuKey,
    biosSetupKey: oem.biosSetupKey,
    vmdTip: hostPreflight?.intel_rst_vmd_active ? oem.qrVmdHint[uiLang] : null,
    uiLang,
  });
  const qrSvg = renderQrSvgPath(qrText, "M");

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-xl font-semibold tracking-tight">{t.flash.title}</h1>
        <p className="text-sm text-fg-secondary mt-1">{t.flash.subtitle}</p>
      </div>

      {/* Dual-Boot & Hardware Preflight Doctor */}
      {hostPreflight && (
        <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-sm font-semibold inline-flex items-center gap-1.5">
              <ShieldCheck className="w-4 h-4 text-accent-fg" aria-hidden="true" />
              {t.flash.doctorTitle}
            </h2>
            <div className="flex flex-wrap gap-1.5">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void gflApi.openDiskManagement()}
              >
                {t.flash.openDiskMgmt}
              </Button>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void gflApi.openPowerOptions()}
              >
                {t.flash.openPowerOpts}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                leftIcon={<RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />}
                onClick={() => void refreshPreflight()}
              >
                {t.flash.refreshScan}
              </Button>
            </div>
          </div>

          <div className="grid grid-cols-2 sm:grid-cols-3 gap-2 text-xs">
            <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
              <div className="text-fg-muted">{t.flash.firmware}</div>
              <div className="font-semibold mt-0.5 uppercase">{hostPreflight.firmware}</div>
            </div>
            <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
              <div className="text-fg-muted">{t.flash.secureBoot}</div>
              <div className="font-semibold mt-0.5">
                {hostPreflight.secure_boot === null
                  ? "—"
                  : hostPreflight.secure_boot
                    ? "ON"
                    : "OFF"}
              </div>
            </div>
            <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
              <div className="text-fg-muted">{t.flash.fastStartup}</div>
              <div className={`font-semibold mt-0.5 ${hostPreflight.fast_startup_enabled ? "text-warning-fg" : "text-success-fg"}`}>
                {hostPreflight.fast_startup_enabled === null
                  ? "—"
                  : hostPreflight.fast_startup_enabled
                    ? "ON (Warn)"
                    : "OFF"}
              </div>
            </div>
            <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
              <div className="text-fg-muted">{t.flash.bitlocker}</div>
              <div className="font-semibold mt-0.5">
                {hostPreflight.bitlocker_active ? "Active" : "Off"}
              </div>
            </div>
            <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
              <div className="text-fg-muted">{t.flash.vmd}</div>
              <div className={`font-semibold mt-0.5 ${hostPreflight.intel_rst_vmd_active ? "text-warning-fg" : "text-success-fg"}`}>
                {hostPreflight.intel_rst_vmd_active ? "Active (Check BIOS)" : "AHCI / OK"}
              </div>
            </div>
            <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle">
              <div className="text-fg-muted">{t.flash.freeSpace}</div>
              <div className="font-semibold mt-0.5">
                {hostPreflight.max_internal_unallocated_bytes != null
                  ? formatGiB(hostPreflight.max_internal_unallocated_bytes)
                  : "—"}
              </div>
            </div>
          </div>
        </section>
      )}

      {/* Output Mode Selector */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
        <label htmlFor="gfl-select-output-mode" className="text-sm font-semibold block">
          {t.flash.outputModeTitle}
        </label>
        <select
          id="gfl-select-output-mode"
          value={output.mode}
          onChange={(e) => setOutputMode(e.target.value as OutputMode)}
          className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs font-medium text-fg-primary"
        >
          <option value="usb_uefi">{t.flash.modes.usb_uefi}</option>
          <option value="raw_iso_pass_through">{t.flash.modes.raw_iso_pass_through}</option>
          <option value="virtual_usb_image">{t.flash.modes.virtual_usb_image}</option>
          <option value="vm_seed">{t.flash.modes.vm_seed}</option>
        </select>

        {/* ISO Source */}
        {output.mode !== "vm_seed" && (
          <div className="space-y-2 pt-2 border-t border-border-subtle">
            <div className="flex flex-wrap items-center gap-2">
              {!isRawIso && (
                <Button
                  variant={output.iso_source.kind === "download" ? "primary" : "secondary"}
                  size="sm"
                  onClick={() =>
                    setOutput({ iso_source: { kind: "download", local_path: null } })
                  }
                >
                  {t.flash.isoDownload}
                </Button>
              )}
              <Button
                variant={needsLocalIso ? "primary" : "secondary"}
                size="sm"
                leftIcon={<FolderOpen className="w-3.5 h-3.5" aria-hidden="true" />}
                onClick={async () => {
                  const picked = await gflApi.pickIsoFile();
                  setOutput({
                    iso_source: {
                      kind: "local",
                      local_path: picked ?? output.iso_source.local_path,
                    },
                  });
                }}
              >
                {t.flash.pickIso}
              </Button>
            </div>
            {needsLocalIso && (
              <div className="space-y-2">
                <input
                  type="text"
                  aria-label={t.flash.isoLocal}
                  value={output.iso_source.local_path ?? ""}
                  onChange={(e) =>
                    setOutput({
                      iso_source: { kind: "local", local_path: e.target.value || null },
                    })
                  }
                  placeholder="C:\path\to\ubuntu-26.04.1-desktop-amd64.iso"
                  className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
                />
                {!isRawIso && (
                  <Toggle
                    checked={skipLocalChecksum}
                    onChange={setSkipLocalChecksum}
                    label={t.flash.skipChecksum}
                  />
                )}
              </div>
            )}
          </div>
        )}

        {/* USB Disk Picker OR Output File Path */}
        {isUsbTarget ? (
          <div className="space-y-2.5 pt-2 border-t border-border-subtle">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-semibold inline-flex items-center gap-1.5">
                <Usb className="w-4 h-4 text-accent-fg" aria-hidden="true" />
                {t.flash.usbTargetTitle}
              </span>
              <div className="flex items-center gap-2">
                <Toggle
                  checked={allowFixedUsb}
                  onChange={setAllowFixedUsb}
                  label={t.flash.includeFixedUsb}
                />
                <Button
                  variant="secondary"
                  size="sm"
                  leftIcon={<RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />}
                  onClick={() => void refreshUsbDisks()}
                >
                  {t.flash.refreshDisks}
                </Button>
              </div>
            </div>

            {usbDisks.length === 0 ? (
              <p className="text-xs text-fg-muted p-3 rounded-lg bg-surface-1 border border-border-subtle">
                {t.flash.noUsbFound}
              </p>
            ) : (
              <div className="space-y-2">
                {usbDisks.map((disk) => {
                  const active = output.target_disk_id === disk.disk_id;
                  const vols = formatVolumes(disk);
                  return (
                    <button
                      key={disk.disk_id}
                      type="button"
                      aria-pressed={active}
                      onClick={() => setOutput({ target_disk_id: disk.disk_id })}
                      className={`w-full text-left p-3 rounded-lg border transition cursor-pointer flex items-center justify-between gap-3 ${
                        active
                          ? "bg-accent-soft border-accent-solid"
                          : "bg-surface-1 border-border-subtle hover:border-border-control"
                      }`}
                    >
                      <div className="min-w-0">
                        <div className="text-xs font-semibold flex items-center gap-1.5">
                          <HardDrive className="w-3.5 h-3.5 text-accent-fg shrink-0" aria-hidden="true" />
                          <span className="truncate">{disk.model}</span>
                        </div>
                        <div className="text-[11px] text-fg-secondary font-mono mt-0.5 truncate">
                          {disk.disk_id} · {formatGiB(disk.size_bytes)}
                          {vols ? ` · ${vols}` : ""}
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        ) : (
          <div className="space-y-1.5 pt-2 border-t border-border-subtle">
            <label htmlFor="gfl-input-output-path" className="text-xs font-medium block">
              {t.flash.outputPathLabel}
            </label>
            <div className="flex gap-2">
              <input
                id="gfl-input-output-path"
                type="text"
                value={outputPath}
                onChange={(e) => setOutputPath(e.target.value)}
                className="flex-1 h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
              />
              <Button
                variant="secondary"
                size="sm"
                onClick={async () => {
                  const ext = output.mode === "vm_seed" ? "iso" : "img";
                  const p = await gflApi.pickSavePath(outputPath, ext);
                  if (p) setOutputPath(p);
                }}
              >
                {t.flash.browseSave}
              </Button>
            </div>
          </div>
        )}
      </section>

      {/* Validation summary or build error */}
      {hasAccountErrors && (
        <div className="p-3 rounded-xl bg-warning-soft border border-warning-border text-xs text-warning-fg flex items-start gap-2">
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
          <div>{Object.values(accountErrors)[0]}</div>
        </div>
      )}
      {buildError && (
        <div className="p-3 rounded-xl bg-danger-soft border border-danger-border text-xs text-danger-fg">
          {buildError}
        </div>
      )}

      {/* Progress or Primary Action */}
      {building ? (
        <section className="rounded-xl bg-surface-2 border border-accent-border p-4 shadow-card space-y-3">
          <div className="flex items-center justify-between gap-2 text-xs font-semibold">
            <span>{phaseLabel(pipelineEvents[pipelineEvents.length - 1], t)}</span>
            <span className="font-mono">{progressPct}%</span>
          </div>
          <div className="w-full h-2 rounded-full bg-surface-well overflow-hidden">
            <div
              className="h-full bg-accent-solid transition-all duration-200"
              style={{ width: `${progressPct}%` }}
            />
          </div>
          <Button variant="danger" size="sm" loading={cancelling} onClick={() => void cancelBuild()}>
            {cancelling ? t.flash.cancelling : t.flash.cancelBuild}
          </Button>
        </section>
      ) : (
        <div className="flex justify-end">
          <Button
            variant="primary"
            size="lg"
            disabled={!canStart}
            onClick={() => {
              if (isUsbTarget) setEraseOpen(true);
              else void startBuild();
            }}
          >
            {isRawIso
              ? t.flash.createRawCta
              : isUsbTarget
                ? t.flash.createCta
                : t.flash.createFileCta}
          </Button>
        </div>
      )}

      {/* Completion + Offline Emergency QR Cheat-Sheet */}
      {buildResult && (
        <section className="rounded-xl bg-success-soft border border-success-border p-4 space-y-4">
          <div className="flex items-start gap-2.5 text-success-fg">
            <CheckCircle2 className="w-5 h-5 shrink-0 mt-0.5" aria-hidden="true" />
            <div>
              <div className="font-semibold text-sm">{t.flash.doneTitle}</div>
              <div className="text-xs mt-0.5 text-fg-primary">{buildResult.summary}</div>
            </div>
          </div>

          {qrSvg && (
            <div className="rounded-xl bg-surface-2 border border-border-subtle p-3.5 flex flex-col sm:flex-row items-center gap-4">
              <svg
                viewBox={`0 0 ${qrSvg.viewBoxSize} ${qrSvg.viewBoxSize}`}
                className="w-36 h-36 bg-white rounded-lg p-1 shrink-0"
                role="img"
                aria-label={t.flash.qrTitle}
              >
                <rect width="100%" height="100%" fill="#ffffff" />
                <path d={qrSvg.pathD} fill="#0f172a" />
              </svg>
              <div className="space-y-2 min-w-0 flex-1">
                <div className="font-semibold text-xs">{t.flash.qrTitle}</div>
                <p className="text-xs text-fg-secondary">{t.flash.qrSubtitle}</p>
                <div className="flex flex-wrap gap-1">
                  {OEM_BRAND_ORDER.map((b) => (
                    <button
                      key={b}
                      type="button"
                      onClick={() => setBrandId(b)}
                      className={`px-2 py-0.5 rounded text-[11px] border cursor-pointer ${
                        brandId === b
                          ? "bg-accent-solid text-accent-on border-accent-solid"
                          : "bg-surface-1 text-fg-secondary border-border-subtle"
                      }`}
                    >
                      {OEM_BIOS_PROFILES[b].pillLabel[uiLang]}
                    </button>
                  ))}
                </div>
                <pre className="text-[11px] font-mono bg-surface-1 p-2 rounded border border-border-subtle whitespace-pre-wrap">
                  {qrText}
                </pre>
              </div>
            </div>
          )}
        </section>
      )}

      <EraseConfirmModal
        open={eraseOpen}
        disk={selectedDisk}
        requireWipePhrase={!isRawIso && safetyMode === "full_wipe_unattended"}
        onClose={() => setEraseOpen(false)}
        onConfirm={() => {
          setEraseOpen(false);
          void startBuild();
        }}
      />
    </div>
  );
}
