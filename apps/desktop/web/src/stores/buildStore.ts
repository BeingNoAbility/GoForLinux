import { create } from "zustand";
import { gflApi } from "../lib/ipc";
import type {
  BuildRequest,
  BuildResult,
  PipelineEvent,
  RestoredUsb,
} from "../types/gfl";
import { computeRawEventProgress, computeRawEventStageIdx } from "./pipelineProgress";

export interface BuildState {
  building: boolean;
  cancellingBuild: boolean;
  restoringUsb: boolean;
  pipelineEvents: PipelineEvent[];
  maxProgressPct: number;
  maxStageIdx: number;
  buildError: string | null;
  buildResult: BuildResult | null;
  restoreUsbError: string | null;
  restoreUsbResult: RestoredUsb | null;

  clearBuildFeedback: () => void;
  clearPipelineEvents: () => void;
  clearRestoreUsbStatus: () => void;
  pushPipelineEvent: (ev: PipelineEvent) => void;
  cancelActiveBuild: () => Promise<void>;
  runBuildRequest: (
    request: BuildRequest,
    onDone?: () => void,
  ) => Promise<BuildResult>;
  runRestoreUsb: (params: {
    diskId: string;
    label?: string;
    allowFixedUsb: boolean;
    expectedDiskSize?: number | null;
    expectedDiskSerial?: string | null;
    onSuccess?: () => Promise<void>;
  }) => Promise<boolean>;
}

export const useBuildStore = create<BuildState>((set, get) => ({
  building: false,
  cancellingBuild: false,
  restoringUsb: false,
  pipelineEvents: [],
  maxProgressPct: 0,
  maxStageIdx: 0,
  buildError: null,
  buildResult: null,
  restoreUsbError: null,
  restoreUsbResult: null,

  clearBuildFeedback: () =>
    set({
      buildResult: null,
      buildError: null,
      pipelineEvents: [],
      maxProgressPct: 0,
      maxStageIdx: 0,
    }),

  clearPipelineEvents: () =>
    set({ pipelineEvents: [], maxProgressPct: 0, maxStageIdx: 0 }),

  clearRestoreUsbStatus: () =>
    set({ restoreUsbError: null, restoreUsbResult: null }),

  pushPipelineEvent: (ev) =>
    set((prev) => {
      const nextStage = computeRawEventStageIdx(ev, prev.maxStageIdx);
      const rawPct = computeRawEventProgress(ev);
      const postWriteVerifyPct =
        ev.phase === "verifying_checksum" && prev.maxStageIdx >= 4
          ? ev.bytes_total && ev.bytes_total > 0 && typeof ev.bytes_done === "number"
            ? Math.min(99, 95 + Math.round((ev.bytes_done / ev.bytes_total) * 4))
            : 96
          : rawPct;
      return {
        pipelineEvents: [...prev.pipelineEvents.slice(-29), ev],
        maxProgressPct: Math.max(prev.maxProgressPct, postWriteVerifyPct),
        maxStageIdx: Math.max(prev.maxStageIdx, nextStage),
      };
    }),

  cancelActiveBuild: async () => {
    const { building, cancellingBuild } = get();
    if (!building || cancellingBuild) return;
    set({ cancellingBuild: true });
    try {
      await gflApi.cancelBuild();
    } catch {
      // Ignore IPC error
    }
  },

  runBuildRequest: async (request, onDone) => {
    set({
      building: true,
      cancellingBuild: false,
      buildError: null,
      buildResult: null,
      restoreUsbError: null,
      restoreUsbResult: null,
      pipelineEvents: [],
      maxProgressPct: 0,
      maxStageIdx: 0,
    });
    try {
      const res = await gflApi.executeBuild(request, (ev) => {
        get().pushPipelineEvent(ev);
      });
      set({ buildResult: res, maxProgressPct: 100, maxStageIdx: 5 });
      return res;
    } catch (err: unknown) {
      if (err instanceof Error) {
        set({ buildError: err.message });
      } else if (!Array.isArray(err)) {
        set({ buildError: String(err) });
      }
      throw err;
    } finally {
      set({ building: false, cancellingBuild: false });
      onDone?.();
    }
  },

  runRestoreUsb: async ({
    diskId,
    label,
    allowFixedUsb,
    expectedDiskSize,
    expectedDiskSerial,
    onSuccess,
  }) => {
    set({
      restoringUsb: true,
      restoreUsbError: null,
      restoreUsbResult: null,
    });
    try {
      const sanitizedLabel = (label ?? "")
        .trim()
        .replace(/[^A-Za-z0-9_-]/g, "")
        .slice(0, 11)
        .toUpperCase();
      const res = await gflApi.restoreUsbDisk({
        disk_id: diskId,
        label: sanitizedLabel || "USB_DRIVE",
        allow_fixed_usb: allowFixedUsb,
        expected_disk_size: expectedDiskSize ?? null,
        expected_disk_serial: expectedDiskSerial ?? null,
      });
      set({ restoreUsbResult: res });
      await onSuccess?.();
      return true;
    } catch (err: unknown) {
      set({
        restoreUsbError: err instanceof Error ? err.message : String(err),
      });
      return false;
    } finally {
      set({ restoringUsb: false });
    }
  },
}));
