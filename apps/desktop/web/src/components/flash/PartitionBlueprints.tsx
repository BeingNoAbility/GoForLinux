import type { Dictionary } from "../../i18n/en";
import type { AdvisoryCode, PipelineEvent, UsbLayout } from "../../types/gfl";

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
      const pct =
        ev.total_bytes > 0
          ? Math.round((ev.downloaded_bytes / ev.total_bytes) * 50) + 12
          : 28;
      return {
        label: `${p.downloadingIso} ${ev.mirror_url} (${formatSize(ev.downloaded_bytes)} / ${formatSize(ev.total_bytes)})`,
        pct: Math.min(62, pct),
        stageIdx: 1,
        telemetry: formatSpeedEtaBadge(ev.speed_bps, ev.eta_secs),
      };
    }
    case "downloading_offline_packages": {
      const ratio =
        ev.item_total > 0 ? ev.item_index / ev.item_total : 0.5;
      return {
        label: `${p.downloadingOfflinePackages}: ${ev.label} (${ev.item_index}/${Math.max(1, ev.item_total)})`,
        pct: Math.min(75, Math.round(ratio * 12) + 63),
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
    case "verifying_checksum":
      return {
        label: `${p.verifyingChecksum} (${ev.path})`,
        pct: 65,
        stageIdx: 2,
        telemetry: null,
      };
    case "checksum_verified":
      return {
        label: `${p.checksumVerified} (SHA256: ${ev.sha256.slice(0, 16)}…)`,
        pct: 70,
        stageIdx: 2,
        telemetry: null,
      };
    case "formatting_usb":
      return {
        label: `${p.formattingUsb} ${ev.disk_id}`,
        pct: 76,
        stageIdx: 3,
        telemetry: null,
      };
    case "writing_files": {
      const pct =
        ev.bytes_total > 0
          ? Math.round((ev.bytes_done / ev.bytes_total) * 23) + 76
          : 88;
      return {
        label: `${p.writingFiles} ${ev.current_file || "grub.cfg"} (${formatSize(ev.bytes_done)} / ${formatSize(ev.bytes_total)})`,
        pct: Math.min(99, pct),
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
  t,
}: {
  diskBytes: number;
  isoBytes: number;
  layout: UsbLayout;
  bundleOffline: boolean;
  t: Dictionary;
}) {
  const isoPct = Math.min(
    bundleOffline ? 52 : 72,
    Math.max(20, Math.round((isoBytes / Math.max(diskBytes, isoBytes)) * 100)),
  );

  return (
    <div className="rounded-md bg-surface-3 border border-white/[0.07] p-2.5 space-y-2">
      <div className="flex items-center justify-between gap-2 text-[11px]">
        <span className="text-zinc-300 font-medium">
          {t.flashExtras.topologyTitle}
        </span>
        <span className="font-mono text-emerald-300">
          {layout === "dual_esp_iso9660"
            ? bundleOffline
              ? "GPT · ESP + ISO9660 + GFLCACHE"
              : "GPT · Dual ESP + ISO9660"
            : bundleOffline
              ? "GPT · UEFI FAT32 + GFLCACHE"
              : "GPT · Single FAT32"}
        </span>
      </div>

      <div className="h-6 w-full rounded overflow-hidden flex gap-0.5 bg-surface-1 p-0.5 border border-white/[0.07] text-[10px] font-mono">
        {layout === "dual_esp_iso9660" ? (
          <>
            <div
              title={t.flashExtras.topologyEsp}
              className="w-[16%] shrink-0 rounded-[2px] gfl-esp-stripes border border-emerald-500/45 flex items-center justify-center text-emerald-200 truncate px-1"
            >
              ESP FAT32
            </div>
            <div
              style={{ width: `${Math.min(bundleOffline ? 46 : 56, isoPct)}%` }}
              title={`${t.flashExtras.topologyIso} (${formatSize(isoBytes)})`}
              className="shrink-0 rounded-[2px] bg-zinc-800 border border-white/[0.15] flex items-center justify-center text-zinc-200 truncate px-1.5 tabular-nums"
            >
              ISO9660 · {formatSize(isoBytes)}
            </div>
          </>
        ) : (
          <div
            style={{
              width: `${Math.min(bundleOffline ? 54 : 72, isoPct + 10)}%`,
            }}
            title={t.flashExtras.topologySingle}
            className="shrink-0 rounded-[2px] gfl-esp-stripes border border-emerald-500/45 flex items-center justify-center text-emerald-200 truncate px-1.5 tabular-nums"
          >
            UEFI FAT32 · {formatSize(isoBytes)}
          </div>
        )}
        {bundleOffline && (
          <div
            title={t.flashExtras.topologyCache}
            className="w-[20%] shrink-0 rounded-[2px] bg-emerald-500/20 border border-emerald-400/45 flex items-center justify-center text-emerald-200 truncate px-1"
          >
            GFLCACHE
          </div>
        )}
        <div
          title={t.flashExtras.topologyFree}
          className="flex-1 rounded-[2px] border border-dashed border-white/[0.1] flex items-center justify-center text-zinc-500 truncate px-1.5"
        >
          {t.flashExtras.topologyFree}
        </div>
      </div>
    </div>
  );
}

export function LinuxToGoPartitionTopologyBlueprint({
  diskBytes,
  bundleOffline,
  t,
}: {
  diskBytes: number;
  bundleOffline: boolean;
  t: Dictionary;
}) {
  return (
    <div className="rounded-md bg-surface-3 border border-emerald-500/25 p-2.5 space-y-2">
      <div className="flex items-center justify-between gap-2 text-[11px]">
        <span className="text-zinc-200 font-medium">
          {t.flashExtras.linuxToGo.topologyTitle}
        </span>
        <span className="font-mono text-emerald-300">
          {bundleOffline
            ? "GPT · BOOTX64 + Btrfs zstd:1 + GFLCACHE + GFLSEED"
            : "GPT · BOOTX64 + Btrfs zstd:1 + GFLSEED"}
        </span>
      </div>

      <div className="h-6 w-full rounded overflow-hidden flex gap-0.5 bg-surface-1 p-0.5 border border-white/[0.07] text-[10px] font-mono">
        <div
          title={t.flashExtras.linuxToGo.topologyEfi}
          className="w-[15%] shrink-0 rounded-[2px] gfl-esp-stripes border border-emerald-500/45 flex items-center justify-center text-emerald-200 truncate px-1"
        >
          {t.flashExtras.linuxToGo.topologyEfi}
        </div>
        <div
          title={`${t.flashExtras.linuxToGo.topologyRoot} (${formatSize(diskBytes)})`}
          className="flex-1 rounded-[2px] bg-emerald-500/15 border border-emerald-400/45 flex items-center justify-center text-emerald-100 truncate px-1.5"
        >
          {t.flashExtras.linuxToGo.topologyRoot} · {formatSize(diskBytes)}
        </div>
        {bundleOffline && (
          <div
            title={t.flashExtras.topologyCache}
            className="w-[17%] shrink-0 rounded-[2px] bg-emerald-500/25 border border-emerald-400/45 flex items-center justify-center text-emerald-200 truncate px-1"
          >
            GFLCACHE
          </div>
        )}
        <div
          title={t.flashExtras.linuxToGo.topologySeed}
          className="w-[14%] shrink-0 rounded-[2px] bg-amber-500/15 border border-amber-400/40 flex items-center justify-center text-amber-200 truncate px-1"
        >
          {t.flashExtras.linuxToGo.topologySeed}
        </div>
      </div>
    </div>
  );
}
