import { Check, CheckCircle2, Trash2, XCircle } from "lucide-react";
import type { Dictionary } from "../../i18n/en";
import type {
  CachedIsoEntry,
  IsoInspectResult,
  OutputConfig,
  ToGoImageSpec,
  UsbLayout,
} from "../../types/gfl";
import { formatSize } from "./PartitionBlueprints";

export interface IsoSourceCardProps {
  isToGo: boolean;
  needsIso: boolean;
  currentToGoSpec: ToGoImageSpec | null;
  output: OutputConfig;
  setOutput: (patch: Partial<OutputConfig>) => void;
  cachedImageEntry: CachedIsoEntry | null;
  deleteCachedIsoFile: (filename: string) => Promise<void>;
  localIsoPlaceholder: string;
  handleBrowseToGoImage: () => Promise<void>;
  handleBrowseIso: () => Promise<void>;
  handleInspectIso: () => Promise<void>;
  inspectingIso: boolean;
  isoInspectError: string | null;
  isoInspection: IsoInspectResult | null;
  invalidateIsoInspection: () => void;
  effectiveUsbLayout: UsbLayout;
  skipLocalChecksum: boolean;
  setSkipLocalChecksum: (v: boolean) => void;
  t: Dictionary;
}

export function IsoSourceCard({
  isToGo,
  needsIso,
  currentToGoSpec,
  output,
  setOutput,
  cachedImageEntry,
  deleteCachedIsoFile,
  localIsoPlaceholder,
  handleBrowseToGoImage,
  handleBrowseIso,
  handleInspectIso,
  inspectingIso,
  isoInspectError,
  isoInspection,
  invalidateIsoInspection,
  effectiveUsbLayout,
  skipLocalChecksum,
  setSkipLocalChecksum,
  t,
}: IsoSourceCardProps) {
  if (isToGo) {
    return (
      <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-[13.5px] font-semibold text-zinc-100">
            {t.flashExtras.linuxToGo.imageSourceTitle}
          </h2>
          {currentToGoSpec && (
            <span className="text-[11px] font-mono text-emerald-300 bg-emerald-500/10 border border-emerald-500/25 rounded px-2 py-0.5">
              {t.flashExtras.linuxToGo.compressedBadge}:{" "}
              {formatSize(currentToGoSpec.compressed_bytes)} →{" "}
              {t.flashExtras.linuxToGo.expandedBadge}
            </span>
          )}
        </div>

        {currentToGoSpec && (
          <div className="text-[11px] font-mono text-zinc-400 truncate">
            {currentToGoSpec.filename} · {currentToGoSpec.root_fs}
          </div>
        )}

        <div className="space-y-2 text-xs">
          <button
            type="button"
            role="radio"
            aria-checked={output.iso_source.kind === "download"}
            onClick={() =>
              setOutput({
                iso_source: { kind: "download", local_path: null },
              })
            }
            className="w-full text-left flex items-center gap-2 text-zinc-200 cursor-pointer"
          >
            <span
              className={`w-3.5 h-3.5 rounded-full flex items-center justify-center border shrink-0 ${
                output.iso_source.kind === "download"
                  ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                  : "border-zinc-600 text-transparent"
              }`}
            >
              <Check className="w-2.5 h-2.5 stroke-[3]" />
            </span>
            <span>{t.flashExtras.linuxToGo.imageDownload}</span>
          </button>

          {output.iso_source.kind === "download" && cachedImageEntry && (
            <div
              className={`ml-5 rounded-md border px-2.5 py-1.5 flex items-center justify-between gap-2 text-xs ${
                cachedImageEntry.is_partial
                  ? "bg-amber-500/[0.07] border-amber-500/30 text-amber-200"
                  : "bg-emerald-500/[0.07] border-emerald-500/30 text-emerald-200"
              }`}
            >
              <span className="inline-flex items-center gap-1.5 min-w-0">
                <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                <span className="truncate">
                  {cachedImageEntry.is_partial
                    ? t.flashExtras.isoCachePartial
                    : t.flashExtras.isoCacheHit}{" "}
                  <span className="font-mono tabular-nums opacity-85">
                    ({formatSize(cachedImageEntry.size_bytes)})
                  </span>
                </span>
              </span>
              <button
                type="button"
                onClick={() =>
                  void deleteCachedIsoFile(cachedImageEntry.filename)
                }
                className="h-6 px-2 rounded bg-surface-3 hover:bg-surface-hover border border-white/[0.1] text-[11px] text-zinc-300 inline-flex items-center gap-1 shrink-0 cursor-pointer"
              >
                <Trash2 className="w-3 h-3" />
                <span>{t.flashExtras.isoCacheClear}</span>
              </button>
            </div>
          )}

          <button
            type="button"
            role="radio"
            aria-checked={output.iso_source.kind === "local"}
            onClick={() =>
              setOutput({
                iso_source: {
                  kind: "local",
                  local_path: output.iso_source.local_path,
                },
              })
            }
            className="w-full text-left flex items-center gap-2 text-zinc-200 cursor-pointer"
          >
            <span
              className={`w-3.5 h-3.5 rounded-full flex items-center justify-center border shrink-0 ${
                output.iso_source.kind === "local"
                  ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                  : "border-zinc-600 text-transparent"
              }`}
            >
              <Check className="w-2.5 h-2.5 stroke-[3]" />
            </span>
            <span>{t.flashExtras.linuxToGo.imageLocal}</span>
          </button>
        </div>

        {output.iso_source.kind === "local" && (
          <div className="space-y-2 pt-1">
            <div className="flex flex-col sm:flex-row gap-2">
              <input
                id="gfl-input-local-iso"
                type="text"
                aria-label={t.flashExtras.linuxToGo.imageLocal}
                value={output.iso_source.local_path ?? ""}
                onChange={(e) =>
                  setOutput({
                    iso_source: {
                      kind: "local",
                      local_path: e.target.value,
                    },
                  })
                }
                placeholder={localIsoPlaceholder}
                className="flex-1 h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
              />
              <button
                type="button"
                onClick={() => void handleBrowseToGoImage()}
                className="h-8 px-3 rounded-md bg-surface-3 hover:bg-surface-hover border border-white/[0.1] text-xs text-zinc-200 cursor-pointer"
              >
                {t.flashExtras.linuxToGo.browseImage}
              </button>
            </div>

            <button
              type="button"
              role="checkbox"
              aria-checked={skipLocalChecksum}
              onClick={() => setSkipLocalChecksum(!skipLocalChecksum)}
              className="inline-flex items-center gap-2 text-xs text-zinc-400 cursor-pointer"
            >
              <span
                className={`w-3.5 h-3.5 rounded flex items-center justify-center border ${
                  skipLocalChecksum
                    ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                    : "bg-surface-3 border-zinc-600 text-transparent"
                }`}
              >
                <Check className="w-2.5 h-2.5 stroke-[3]" />
              </span>
              <span>{t.step4.skipChecksumLabel}</span>
            </button>
          </div>
        )}
      </section>
    );
  }

  if (!needsIso) return null;

  return (
    <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 space-y-2.5">
      <h2 className="text-[13.5px] font-semibold text-zinc-100">
        {t.step4.isoSourceTitle}
      </h2>

      <div className="space-y-2 text-xs">
        <button
          type="button"
          role="radio"
          aria-checked={output.iso_source.kind === "download"}
          onClick={() => {
            invalidateIsoInspection();
            setOutput({
              iso_source: { kind: "download", local_path: null },
            });
          }}
          className="w-full text-left flex items-center gap-2 text-zinc-200 cursor-pointer"
        >
          <span
            className={`w-3.5 h-3.5 rounded-full flex items-center justify-center border shrink-0 ${
              output.iso_source.kind === "download"
                ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                : "border-zinc-600 text-transparent"
            }`}
          >
            <Check className="w-2.5 h-2.5 stroke-[3]" />
          </span>
          <span>{t.step4.isoDownload}</span>
        </button>

        {output.iso_source.kind === "download" && cachedImageEntry && (
          <div
            className={`ml-5 rounded-md border px-2.5 py-1.5 flex items-center justify-between gap-2 text-xs ${
              cachedImageEntry.is_partial
                ? "bg-amber-500/[0.07] border-amber-500/30 text-amber-200"
                : "bg-emerald-500/[0.07] border-emerald-500/30 text-emerald-200"
            }`}
          >
            <span className="inline-flex items-center gap-1.5 min-w-0">
              <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">
                {cachedImageEntry.is_partial
                  ? t.flashExtras.isoCachePartial
                  : t.flashExtras.isoCacheHit}{" "}
                <span className="font-mono tabular-nums opacity-85">
                  ({formatSize(cachedImageEntry.size_bytes)})
                </span>
              </span>
            </span>
            <button
              type="button"
              onClick={() =>
                void deleteCachedIsoFile(cachedImageEntry.filename)
              }
              className="h-6 px-2 rounded bg-surface-3 hover:bg-surface-hover border border-white/[0.1] text-[11px] text-zinc-300 inline-flex items-center gap-1 shrink-0 cursor-pointer"
            >
              <Trash2 className="w-3 h-3" />
              <span>{t.flashExtras.isoCacheClear}</span>
            </button>
          </div>
        )}

        <button
          type="button"
          role="radio"
          aria-checked={output.iso_source.kind === "local"}
          onClick={() =>
            setOutput({
              iso_source: {
                kind: "local",
                local_path: output.iso_source.local_path,
              },
            })
          }
          className="w-full text-left flex items-center gap-2 text-zinc-200 cursor-pointer"
        >
          <span
            className={`w-3.5 h-3.5 rounded-full flex items-center justify-center border shrink-0 ${
              output.iso_source.kind === "local"
                ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                : "border-zinc-600 text-transparent"
            }`}
          >
            <Check className="w-2.5 h-2.5 stroke-[3]" />
          </span>
          <span>{t.step4.isoLocal}</span>
        </button>
      </div>

      {output.iso_source.kind === "local" && (
        <div className="space-y-2 pt-1">
          <div className="flex flex-col sm:flex-row gap-2">
            <input
              id="gfl-input-local-iso"
              type="text"
              aria-label={t.step4.isoLocal}
              value={output.iso_source.local_path ?? ""}
              onChange={(e) => {
                invalidateIsoInspection();
                setOutput({
                  iso_source: {
                    kind: "local",
                    local_path: e.target.value,
                  },
                });
              }}
              placeholder={localIsoPlaceholder}
              className="flex-1 h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
            />
            <button
              type="button"
              onClick={() => void handleBrowseIso()}
              className="h-8 px-2.5 rounded-md bg-surface-3 hover:bg-surface-hover border border-white/[0.1] text-xs text-zinc-200 cursor-pointer"
            >
              {t.step4.browseIso}
            </button>
            <button
              type="button"
              onClick={() => void handleInspectIso()}
              disabled={!output.iso_source.local_path?.trim() || inspectingIso}
              className="h-8 px-2.5 rounded-md bg-emerald-500/15 hover:bg-emerald-500/25 disabled:opacity-40 border border-emerald-500/40 text-xs font-medium text-emerald-300 cursor-pointer"
            >
              {inspectingIso ? t.step4.inspectingIso : t.step4.inspectIso}
            </button>
          </div>

          {isoInspectError && (
            <div className="rounded-md bg-rose-500/[0.08] border border-rose-500/35 p-2 text-xs text-rose-200">
              {isoInspectError}
            </div>
          )}

          {isoInspection && (
            <div className="rounded-md bg-surface-3 border border-white/[0.07] p-2.5 text-xs space-y-1">
              <div className="flex items-center justify-between text-zinc-200 font-mono tabular-nums">
                <span className="font-semibold">
                  {isoInspection.volume_label}
                </span>
                <span>{formatSize(isoInspection.total_file_bytes)}</span>
              </div>
              <div className="text-zinc-400">
                UEFI x86_64:{" "}
                <strong
                  className={
                    isoInspection.layout_valid
                      ? "text-emerald-400"
                      : "text-rose-400"
                  }
                >
                  {isoInspection.layout_valid
                    ? effectiveUsbLayout === "dual_esp_iso9660"
                      ? t.step4.layoutDualEsp
                      : t.step4.layoutSingleFat32
                    : isoInspection.layout_error}
                </strong>
              </div>
              {isoInspection.checksum_matched !== null && (
                <div className="flex items-center gap-1.5 pt-0.5">
                  {isoInspection.checksum_matched ? (
                    <span className="inline-flex items-center gap-1 text-emerald-300 font-medium">
                      <CheckCircle2 className="w-3.5 h-3.5" />
                      {t.step4.shaVerified}
                    </span>
                  ) : (
                    <span className="inline-flex items-center gap-1 text-rose-400 font-medium">
                      <XCircle className="w-3.5 h-3.5" />
                      {t.step4.shaMismatch}
                    </span>
                  )}
                </div>
              )}
            </div>
          )}

          <button
            type="button"
            role="checkbox"
            aria-checked={skipLocalChecksum}
            onClick={() => setSkipLocalChecksum(!skipLocalChecksum)}
            className="inline-flex items-center gap-2 text-xs text-zinc-400 cursor-pointer"
          >
            <span
              className={`w-3.5 h-3.5 rounded flex items-center justify-center border ${
                skipLocalChecksum
                  ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                  : "bg-surface-3 border-zinc-600 text-transparent"
              }`}
            >
              <Check className="w-2.5 h-2.5 stroke-[3]" />
            </span>
            <span>{t.step4.skipChecksumLabel}</span>
          </button>
        </div>
      )}
    </section>
  );
}
