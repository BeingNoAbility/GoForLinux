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

function formatCompactSize(bytes: number): string {
  const gib = bytes / (1024 * 1024 * 1024);
  if (gib >= 1) return `${gib.toFixed(2)} GiB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
  if (bytes > 0) return `${Math.max(1, Math.round(bytes / 1024))} KiB`;
  return "0 B";
}

/**
 * Compute smooth byte-level offline-package progress ratio in `[0, 1]`.
 */
export function computeOfflinePackageRatio(
  itemIndex: number,
  itemTotal: number,
  downloadedBytes: number,
  totalBytes: number,
): number {
  const safeTotalItems = Math.max(1, itemTotal);
  const subRatio =
    totalBytes > 0
      ? Math.max(0, Math.min(1, downloadedBytes / totalBytes))
      : 0;
  if (itemIndex <= 0) {
    // Summary/index fetch phase (`item_index === 0`) smoothly advances up to the first item slot.
    return Math.min(1, subRatio / safeTotalItems);
  }
  const completedItems = Math.min(safeTotalItems, Math.max(0, itemIndex - 1));
  return Math.max(0, Math.min(1, (completedItems + subRatio) / safeTotalItems));
}

/**
 * Compute monotonic stage index (`0..5`) for a `PipelineEvent`, recognizing post-write
 * verification (`verifying_checksum` emitted after `writing_files`) as final verification stage `5`.
 */
export function computeRawEventStageIdx(
  ev: PipelineEvent,
  prevStageIdx = 0,
): number {
  switch (ev.phase) {
    case "generating_payload":
      return 0;
    case "resolving_checksum":
    case "downloading_iso":
    case "downloading_offline_packages":
    case "mirror_switched":
      return 1;
    case "verifying_checksum":
      return prevStageIdx >= 4 ? 5 : 2;
    case "checksum_verified":
      return 2;
    case "formatting_usb":
      return 3;
    case "writing_files":
      return 4;
    case "completed":
      return 5;
  }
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
        ? Math.min(
            60,
            Math.round(
              (Math.min(ev.downloaded_bytes, ev.total_bytes) / ev.total_bytes) *
                48,
            ) + 12,
          )
        : 28;
    case "mirror_switched":
      return 12;
    case "verifying_checksum": {
      if (
        ev.bytes_total &&
        ev.bytes_total > 0 &&
        typeof ev.bytes_done === "number"
      ) {
        const ratio = Math.max(
          0,
          Math.min(1, ev.bytes_done / ev.bytes_total),
        );
        return Math.min(63, Math.round(ratio * 2) + 61);
      }
      return 61;
    }
    case "checksum_verified":
      return 63;
    case "downloading_offline_packages": {
      const ratio = computeOfflinePackageRatio(
        ev.item_index,
        ev.item_total,
        ev.downloaded_bytes,
        ev.total_bytes,
      );
      return Math.min(75, Math.round(ratio * 12) + 63);
    }
    case "formatting_usb":
      return 77;
    case "writing_files":
      return ev.bytes_total > 0
        ? Math.min(
            99,
            Math.round(
              (Math.min(ev.bytes_done, ev.bytes_total) / ev.bytes_total) * 22,
            ) + 77,
          )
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
        label:
          last.item_index > 0
            ? `${p.downloadingOfflinePackages} (${last.item_index}/${Math.max(1, last.item_total)})`
            : p.downloadingOfflinePackages,
        pct,
        telemetry: last.label || null,
      };
    case "mirror_switched":
      return {
        label: p.mirrorSwitched,
        pct,
        telemetry: last.reason || null,
      };
    case "verifying_checksum": {
      const telemetry =
        last.bytes_total &&
        last.bytes_total > 0 &&
        typeof last.bytes_done === "number"
          ? `${Math.min(100, Math.round((last.bytes_done / last.bytes_total) * 100))}% · ${formatCompactSize(last.bytes_done)} / ${formatCompactSize(last.bytes_total)}`
          : null;
      return { label: p.verifyingChecksum, pct, telemetry };
    }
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
