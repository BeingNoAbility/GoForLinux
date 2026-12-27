import { FolderOpen, ShieldCheck } from "lucide-react";
import { gflApi } from "../lib/ipc";
import { useAppStore } from "../store/appStore";
import type { CachedIsoEntry, IsoInspectResult } from "../types/gfl";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { Toggle } from "./ui/Toggle";

export function FlashIsoSourceSection({
  isRawIso,
  needsLocalIso,
  cachedIsoEntry,
  isoInspecting,
  isoInspectErr,
  isoInspect,
  invalidRawSha,
}: {
  isRawIso: boolean;
  needsLocalIso: boolean;
  cachedIsoEntry: CachedIsoEntry | null;
  isoInspecting: boolean;
  isoInspectErr: string | null;
  isoInspect: IsoInspectResult | null;
  invalidRawSha: boolean;
}) {
  const t = useAppStore((s) => s.t);
  const output = useAppStore((s) => s.output);
  const setOutput = useAppStore((s) => s.setOutput);
  const skipLocalChecksum = useAppStore((s) => s.skipLocalChecksum);
  const setSkipLocalChecksum = useAppStore((s) => s.setSkipLocalChecksum);
  const rawIsoExpectedSha256 = useAppStore((s) => s.rawIsoExpectedSha256);
  const setRawIsoExpectedSha256 = useAppStore((s) => s.setRawIsoExpectedSha256);

  return (
    <div className="space-y-2.5">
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

      {!needsLocalIso && cachedIsoEntry && (
        <div className="p-2 rounded-lg bg-success-soft border border-success-border text-xs text-success-fg flex items-center gap-1.5">
          <ShieldCheck className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span>
            {t.flash.isoCacheHit((cachedIsoEntry.size_bytes / 1024 ** 3).toFixed(2))}
          </span>
        </div>
      )}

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
          {isoInspecting && <p className="text-xs text-fg-muted">{t.flash.isoInspecting}</p>}
          {isoInspectErr && <p className="text-xs text-danger-fg">{isoInspectErr}</p>}
          {isoInspect && (
            <div
              className={`text-xs p-2 rounded-lg border ${
                isoInspect.layout_valid && isoInspect.has_uefi_x64_loader
                  ? "bg-success-soft border-success-border text-success-fg"
                  : "bg-warning-soft border-warning-border text-warning-fg"
              }`}
            >
              <span className="font-semibold">
                {isoInspect.has_uefi_x64_loader ? t.flash.isoValidUefi : t.flash.isoNoUefi}
              </span>
              {isoInspect.volume_label && (
                <span className="ml-2 font-mono">({isoInspect.volume_label})</span>
              )}
              {isoInspect.layout_error && (
                <div className="mt-0.5 text-danger-fg">{isoInspect.layout_error}</div>
              )}
            </div>
          )}

          {isRawIso && (
            <div className="space-y-1">
              <label
                htmlFor="gfl-input-raw-sha256"
                className="text-xs font-medium text-fg-secondary block"
              >
                {t.flash.rawIsoSha256Label}
              </label>
              <input
                id="gfl-input-raw-sha256"
                type="text"
                aria-invalid={invalidRawSha}
                placeholder={t.flash.rawIsoSha256Placeholder}
                value={rawIsoExpectedSha256}
                onChange={(e) => setRawIsoExpectedSha256(e.target.value)}
                className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
              />
              {invalidRawSha && (
                <p className="text-xs text-danger-fg">{t.flash.rawIsoSha256Invalid}</p>
              )}
            </div>
          )}

          {!isRawIso && (
            <Disclosure title={t.flash.skipChecksumTitle} defaultOpen={skipLocalChecksum}>
              <div className="space-y-2 pt-2">
                <Toggle
                  checked={skipLocalChecksum}
                  onChange={setSkipLocalChecksum}
                  label={t.flash.skipChecksum}
                />
                <p className="text-xs text-warning-fg bg-warning-soft border border-warning-border rounded-lg p-2">
                  {t.flash.skipChecksumWarn}
                </p>
              </div>
            </Disclosure>
          )}
        </div>
      )}
    </div>
  );
}
