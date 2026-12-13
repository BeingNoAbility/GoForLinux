import type { Dictionary } from "../i18n/en.ts";
import type { PipelineEvent } from "../types/gfl.ts";

export interface PipelineProgressSummary {
  label: string;
  pct: number;
  telemetry: string | null;
}

export function formatEta(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${String(mins).padStart(2, "0")}:${String(rem).padStart(2, "0")}`;
}

export function formatThroughputTelemetry(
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

/**
 * Compute raw progress percentage for a single `PipelineEvent`.
 */
export function computeRawEventProgress(ev: PipelineEvent): number {
  switch (ev.phase) {
    case "generating_payload":
      return 8;
    case "resolving_checksum":
      return 12;
    case "downloading_iso":
      return ev.total_bytes > 0
        ? Math.min(60, Math.round((ev.downloaded_bytes / ev.total_bytes) * 48) + 12)
        : 28;
    case "mirror_switched":
      return 12;
    case "verifying_checksum":
      return 61;
    case "checksum_verified":
      return 63;
    case "downloading_offline_packages": {
      const ratio = ev.item_total > 0 ? ev.item_index / ev.item_total : 0.5;
      return Math.min(75, Math.round(ratio * 12) + 63);
    }
    case "formatting_usb":
      return 77;
    case "writing_files":
      return ev.bytes_total > 0
        ? Math.min(99, Math.round((ev.bytes_done / ev.bytes_total) * 22) + 77)
        : 88;
    case "completed":
      return 100;
  }
}

/**
 * Summarize pipeline progress with a strictly monotonic percentage ceiling across the event
 * stream so events like `mirror_switched` never make the progress bar jump backward.
 */
export function summarizePipelineProgress(
  events: PipelineEvent[],
  t: Dictionary,
  highWaterPct = 0,
): PipelineProgressSummary | null {
  const last = events[events.length - 1];
  if (!last) return null;

  let pct = highWaterPct;
  for (const ev of events) {
    pct = Math.max(pct, computeRawEventProgress(ev));
  }

  const p = t.step4.phases;
  switch (last.phase) {
    case "generating_payload":
      return { label: p.generatingPayload, pct, telemetry: null };
    case "resolving_checksum":
      return { label: p.resolvingChecksum, pct, telemetry: null };
    case "downloading_iso":
      return {
        label: p.downloadingIso.replace(/[:：]\s*$/, ""),
        pct,
        telemetry: formatThroughputTelemetry(last.speed_bps, last.eta_secs),
      };
    case "downloading_offline_packages":
      return {
        label: `${p.downloadingOfflinePackages} (${last.item_index}/${Math.max(1, last.item_total)})`,
        pct,
        telemetry: last.label || null,
      };
    case "mirror_switched":
      return {
        label: p.mirrorSwitched,
        pct,
        telemetry: last.reason || null,
      };
    case "verifying_checksum":
      return { label: p.verifyingChecksum, pct, telemetry: null };
    case "checksum_verified":
      return { label: p.checksumVerified, pct, telemetry: null };
    case "formatting_usb":
      return {
        label: p.formattingUsb.replace(/[:：]\s*$/, ""),
        pct,
        telemetry: null,
      };
    case "writing_files":
      return {
        label: `${p.writingFiles} ${last.current_file || "grub.cfg"}`,
        pct,
        telemetry: formatThroughputTelemetry(last.speed_bps, last.eta_secs),
      };
    case "completed":
      return { label: t.step4.doneTitle, pct: 100, telemetry: null };
  }
}
