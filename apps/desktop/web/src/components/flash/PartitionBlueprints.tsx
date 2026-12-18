import type { Dictionary } from "../../i18n/en";
import { computeRawEventProgress } from "../../stores/pipelineProgress";
import type { AdvisoryCode, PipelineEvent, UsbLayout } from "../../types/gfl";
import { Disclosure } from "../ui/Disclosure";

export const FOUR_GIB = 4 * 1024 * 1024 * 1024;

export const FLASH_DUALBOOT_ADVISORIES = new Set<AdvisoryCode>([
  "intel_rst_vmd_active",
  "legacy_bios_detected",
  "bit_locker_enabled",
  "fast_startup_enabled",
  "low_unallocated_disk_space",
  "low_system_ram",
  "apple_silicon_target_pc_note",
]);

export function formatSize(bytes: number): string {
  const gib = bytes / (1024 * 1024 * 1024);
  if (gib >= 1) return `${gib.toFixed(2)} GiB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
  if (bytes > 0) return `${Math.max(1, Math.round(bytes / 1024))} KiB`;
  return "0 B";
}

export function formatEta(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${String(mins).padStart(2, "0")}:${String(rem).padStart(2, "0")}`;
}

export function formatSpeedEtaBadge(
  speedBps?: number | null,
  etaSecs?: number | null,
): string | null {
  const parts: string[] = [];
  if (speedBps && speedBps > 0) {
    parts.push(`${(speedBps / (1024 * 1024)).toFixed(1)} MB/s`);
  }
  if (etaSecs !== null && etaSecs !== undefined && etaSecs >= 0) {
    parts.push(`ETA ${formatEta(etaSecs)}`);
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

export function summarizeEvent(
  ev: PipelineEvent,
  t: Dictionary,
): {
  label: string;
  pct: number | null;
  stageIdx: number;
  telemetry: string | null;
} {
  const p = t.step4.phases;
  switch (ev.phase) {
    case "generating_payload":
      return {
        label: `${p.generatingPayload} (${ev.adapter_id})`,
        pct: 8,
        stageIdx: 0,
        telemetry: null,
      };
    case "resolving_checksum":
      return {
        label: `${p.resolvingChecksum} (${ev.distro_id})`,
        pct: 12,
        stageIdx: 1,
        telemetry: null,
      };
    case "downloading_iso": {
      return {
        label: `${p.downloadingIso} ${ev.mirror_url} (${formatSize(ev.downloaded_bytes)} / ${formatSize(ev.total_bytes)})`,
        pct: computeRawEventProgress(ev),
        stageIdx: 1,
        telemetry: formatSpeedEtaBadge(ev.speed_bps, ev.eta_secs),
      };
    }
    case "downloading_offline_packages": {
      const counter =
        ev.item_index > 0
          ? ` (${ev.item_index}/${Math.max(1, ev.item_total)})`
          : "";
      return {
        label: `${p.downloadingOfflinePackages}: ${ev.label}${counter}`,
        pct: computeRawEventProgress(ev),
        stageIdx: 1,
        telemetry:
          ev.total_bytes > 0
            ? `${formatSize(ev.downloaded_bytes)} / ${formatSize(ev.total_bytes)}`
            : null,
      };
    }
    case "mirror_switched":
      return {
        label: `${p.mirrorSwitched}: ${ev.failed_url} (${ev.reason})`,
        pct: null,
        stageIdx: 1,
        telemetry: null,
      };
    case "verifying_checksum": {
      const hasBytes =
        Boolean(ev.bytes_total && ev.bytes_total > 0) &&
        typeof ev.bytes_done === "number";
      return {
        label: `${p.verifyingChecksum} (${ev.path})`,
        pct: computeRawEventProgress(ev),
        stageIdx: 2,
        telemetry: hasBytes
          ? `${Math.min(100, Math.round(((ev.bytes_done ?? 0) / (ev.bytes_total ?? 1)) * 100))}% · ${formatSize(ev.bytes_done ?? 0)} / ${formatSize(ev.bytes_total ?? 0)}`
          : null,
      };
    }
    case "checksum_verified":
      return {
        label: `${p.checksumVerified} (SHA256: ${ev.sha256.slice(0, 16)}…)`,
        pct: computeRawEventProgress(ev),
        stageIdx: 2,
        telemetry: null,
      };
    case "formatting_usb":
      return {
        label: `${p.formattingUsb} ${ev.disk_id}`,
        pct: computeRawEventProgress(ev),
        stageIdx: 3,
        telemetry: null,
      };
    case "writing_files": {
      return {
        label: `${p.writingFiles} ${ev.current_file || "grub.cfg"} (${formatSize(ev.bytes_done)} / ${formatSize(ev.bytes_total)})`,
        pct: computeRawEventProgress(ev),
        stageIdx: 4,
        telemetry: formatSpeedEtaBadge(ev.speed_bps, ev.eta_secs),
      };
    }
    case "completed":
      return {
        label: ev.result.summary,
        pct: 100,
        stageIdx: 5,
        telemetry: null,
      };
  }
}

export function UsbPartitionTopologyBlueprint({
  diskBytes,
  isoBytes,
  layout,
  bundleOffline,
  hideTechnicalSummary = false,
  t,
}: {
  diskBytes: number;
  isoBytes: number;
  layout: UsbLayout;
  bundleOffline: boolean;
  hideTechnicalSummary?: boolean;
  t: Dictionary;
}) {
  const isoPct = Math.min(
    bundleOffline ? 52 : 72,
    Math.max(20, Math.round((isoBytes / Math.max(diskBytes, isoBytes)) * 100)),
  );

  const legendItems =
    layout === "dual_esp_iso9660"
      ? [
          {
            label: t.v05.flash.topologyLegendEsp,
            swatch: "bg-accent-soft-strong border-accent-solid",
          },
          {
            label: `${t.v05.flash.topologyLegendIso} (${formatSize(isoBytes)})`,
            swatch: "bg-surface-hover-strong border-border-control",
          },
          ...(bundleOffline
            ? [
                {
                  label: t.v05.flash.topologyLegendCache,
                  swatch: "bg-info-soft border-info-border",
                },
              ]
            : []),
          {
            label: t.v05.flash.topologyLegendFree,
            swatch: "bg-transparent border-dashed border-border-control",
          },
        ]
      : [
          {
            label: `${t.v05.flash.topologyLegendSingle} (${formatSize(isoBytes)})`,
            swatch: "bg-accent-soft-strong border-accent-solid",
          },
          ...(bundleOffline
            ? [
                {
                  label: t.v05.flash.topologyLegendCache,
                  swatch: "bg-info-soft border-info-border",
                },
              ]
            : []),
          {
            label: t.v05.flash.topologyLegendFree,
            swatch: "bg-transparent border-dashed border-border-control",
          },
        ];

  return (
    <Disclosure
      title={t.v05.flash.topologyToggleTitle}
      summary={
        hideTechnicalSummary
          ? undefined
          : layout === "dual_esp_iso9660"
            ? t.step4.layoutDualEsp
            : t.step4.layoutSingleFat32
      }
      className="bg-surface-2"
    >
      <div
        aria-label={t.flashExtras.topologyTitle}
        className="h-4 w-full rounded overflow-hidden flex gap-0.5 bg-surface-well p-0.5 border border-border-subtle"
      >
        {layout === "dual_esp_iso9660" ? (
          <>
            <div
              title={t.flashExtras.topologyEsp}
              className="w-[16%] shrink-0 rounded-[2px] gfl-esp-stripes border border-accent-border"
            />
            <div
              style={{ width: `${Math.min(bundleOffline ? 46 : 56, isoPct)}%` }}
              title={`${t.flashExtras.topologyIso} (${formatSize(isoBytes)})`}
              className="shrink-0 rounded-[2px] bg-surface-hover-strong border border-border-control"
            />
          </>
        ) : (
          <div
            style={{
              width: `${Math.min(bundleOffline ? 54 : 72, isoPct + 10)}%`,
            }}
            title={t.flashExtras.topologySingle}
            className="shrink-0 rounded-[2px] gfl-esp-stripes border border-accent-border"
          />
        )}
        {bundleOffline && (
          <div
            title={t.flashExtras.topologyCache}
            className="w-[20%] shrink-0 rounded-[2px] bg-info-soft border border-info-border"
          />
        )}
        <div
          title={t.flashExtras.topologyFree}
          className="flex-1 rounded-[2px] border border-dashed border-border-control"
        />
      </div>

      <div className="flex flex-wrap gap-x-3.5 gap-y-1.5 text-[11.5px] text-fg-secondary">
        {legendItems.map((item) => (
          <span key={item.label} className="inline-flex items-center gap-1.5">
            <span
              aria-hidden="true"
              className={`w-2.5 h-2.5 rounded-[2px] border shrink-0 ${item.swatch}`}
            />
            <span>{item.label}</span>
          </span>
        ))}
      </div>
    </Disclosure>
  );
}

export function LinuxToGoPartitionTopologyBlueprint({
  diskBytes,
  bundleOffline,
  hideTechnicalSummary = false,
  t,
}: {
  diskBytes: number;
  bundleOffline: boolean;
  hideTechnicalSummary?: boolean;
  t: Dictionary;
}) {
  const legendItems = [
    {
      label: t.v05.flash.topologyLegendEsp,
      swatch: "bg-accent-soft-strong border-accent-solid",
    },
    {
      label: `${t.v05.flash.topologyLegendTogoRoot} (${formatSize(diskBytes)})`,
      swatch: "bg-accent-soft border-accent-border",
    },
    ...(bundleOffline
      ? [
          {
            label: t.v05.flash.topologyLegendCache,
            swatch: "bg-info-soft border-info-border",
          },
        ]
      : []),
    {
      label: t.v05.flash.topologyLegendTogoSeed,
      swatch: "bg-warning-soft border-warning-border",
    },
  ];

  return (
    <Disclosure
      title={t.v05.flash.topologyToggleTitle}
      summary={
        hideTechnicalSummary
          ? undefined
          : t.flashExtras.linuxToGo.topologyTitle
      }
      className="bg-surface-2"
    >
      <div
        aria-label={t.flashExtras.linuxToGo.topologyTitle}
        className="h-4 w-full rounded overflow-hidden flex gap-0.5 bg-surface-well p-0.5 border border-border-subtle"
      >
        <div
          title={t.flashExtras.linuxToGo.topologyEfi}
          className="w-[15%] shrink-0 rounded-[2px] gfl-esp-stripes border border-accent-border"
        />
        <div
          title={`${t.flashExtras.linuxToGo.topologyRoot} (${formatSize(diskBytes)})`}
          className="flex-1 rounded-[2px] bg-accent-soft border border-accent-border"
        />
        {bundleOffline && (
          <div
            title={t.flashExtras.topologyCache}
            className="w-[18%] shrink-0 rounded-[2px] bg-info-soft border border-info-border"
          />
        )}
        <div
          title={t.flashExtras.linuxToGo.topologySeed}
          className="w-[14%] shrink-0 rounded-[2px] bg-warning-soft border border-warning-border"
        />
      </div>

      <div className="flex flex-wrap gap-x-3.5 gap-y-1.5 text-[11.5px] text-fg-secondary">
        {legendItems.map((item) => (
          <span key={item.label} className="inline-flex items-center gap-1.5">
            <span
              aria-hidden="true"
              className={`w-2.5 h-2.5 rounded-[2px] border shrink-0 ${item.swatch}`}
            />
            <span>{item.label}</span>
          </span>
        ))}
      </div>
    </Disclosure>
  );
}
