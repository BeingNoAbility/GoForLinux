import type { StateCreator } from "zustand";
import { announceStatus } from "../../components/ui/LiveRegion";
import { gflApi } from "../../lib/ipc";
import {
  PREVIEW_PLACEHOLDER_HASH,
  computePipelineProgress,
  type AppState,
} from "../appTypes";

export type BuildSlice = Pick<
  AppState,
  | "building"
  | "cancelling"
  | "restoringUsb"
  | "verifyingUsb"
  | "pipelineEvents"
  | "progressPct"
  | "buildError"
  | "buildResult"
  | "restoreError"
  | "restoreResult"
  | "verifyUsbError"
  | "verifyUsbResult"
  | "startBuild"
  | "cancelBuild"
  | "restoreUsb"
  | "verifyUsb"
  | "clearVerifyUsbResult"
>;

export const createBuildSlice: StateCreator<AppState, [], [], BuildSlice> = (set, get) => ({
  building: false,
  cancelling: false,
  restoringUsb: false,
  verifyingUsb: false,
  pipelineEvents: [],
  progressPct: 0,
  buildError: null,
  buildResult: null,
  restoreError: null,
  restoreResult: null,
  verifyUsbError: null,
  verifyUsbResult: null,

  startBuild: async () => {
    const s = get();
    if (s.building) return;
    set({
      building: true,
      cancelling: false,
      buildError: null,
      buildResult: null,
      pipelineEvents: [],
      progressPct: 0,
    });
    try {
      const isRaw = s.output.mode === "raw_iso_pass_through";
      const hash = isRaw
        ? PREVIEW_PLACEHOLDER_HASH
        : await gflApi.hashPassword(s.plainPassword);
      const intent = get().assembleIntent(hash);
      const disk = s.usbDisks.find((d) => d.disk_id === s.output.target_disk_id);
      const needsPath =
        s.output.mode === "virtual_usb_image" || s.output.mode === "vm_seed";
      const rawSha = isRaw ? s.rawIsoExpectedSha256.trim() || null : null;
      const result = await gflApi.executeBuild(
        {
          intent,
          output_path: needsPath ? s.outputPath : null,
          allow_fixed_usb: s.allowFixedUsb,
          expected_disk_size: disk?.size_bytes ?? null,
          expected_disk_serial: disk?.serial ?? null,
          skip_local_checksum: s.skipLocalChecksum,
          expected_iso_sha256: rawSha,
          secrets_passphrase: isRaw ? null : s.plainPassword || null,
        },
        (ev) =>
          set((prev) => ({
            pipelineEvents: [...prev.pipelineEvents.slice(-24), ev],
            progressPct: computePipelineProgress(ev, prev.progressPct),
          })),
      );
      set({ buildResult: result, progressPct: 100 });
      announceStatus(result.summary);
      void get().refreshCaches();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      set({ buildError: msg });
      announceStatus(msg, "assertive");
    } finally {
      set({ building: false, cancelling: false });
    }
  },

  cancelBuild: async () => {
    set({ cancelling: true });
    try {
      await gflApi.cancelBuild();
    } catch {
      // Ignore cancel IPC error
    }
  },

  restoreUsb: async (diskId, label, allowFixedOverride, diskOverride) => {
    const s = get();
    const disk =
      diskOverride ?? s.usbDisks.find((d) => d.disk_id === diskId) ?? null;
    const allowFixed = allowFixedOverride ?? s.allowFixedUsb;
    set({ restoringUsb: true, restoreError: null, restoreResult: null });
    try {
      const res = await gflApi.restoreUsbDisk({
        disk_id: diskId,
        label: label.trim().toUpperCase().slice(0, 11) || "USB_DRIVE",
        allow_fixed_usb: allowFixed,
        expected_disk_size: disk?.size_bytes ?? null,
        expected_disk_serial: disk?.serial ?? null,
      });
      set({ restoreResult: res });
      await get().refreshUsbDisks();
    } catch (e) {
      set({ restoreError: e instanceof Error ? e.message : String(e) });
    } finally {
      set({ restoringUsb: false });
    }
  },

  verifyUsb: async (target, allowFixedOverride, diskOverride) => {
    const s = get();
    const disk =
      diskOverride ?? s.usbDisks.find((d) => d.disk_id === target) ?? null;
    const allowFixed = allowFixedOverride ?? s.allowFixedUsb;
    set({ verifyingUsb: true, verifyUsbError: null, verifyUsbResult: null });
    try {
      const res = await gflApi.verifyUsbDisk({
        target: target.trim(),
        allow_fixed_usb: allowFixed,
        expected_disk_size: disk?.size_bytes ?? null,
        expected_disk_serial: disk?.serial ?? null,
      });
      set({ verifyUsbResult: res });
    } catch (e) {
      set({ verifyUsbError: e instanceof Error ? e.message : String(e) });
    } finally {
      set({ verifyingUsb: false });
    }
  },

  clearVerifyUsbResult: () => set({ verifyUsbError: null, verifyUsbResult: null }),
});
