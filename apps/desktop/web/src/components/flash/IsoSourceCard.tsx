import * as RadioGroup from "@radix-ui/react-radio-group";
import { Check, CheckCircle2, Trash2, XCircle } from "lucide-react";
import type { Dictionary } from "../../i18n/en";
import type {
  CachedIsoEntry,
  IsoInspectResult,
  OutputConfig,
  ToGoImageSpec,
  UsbLayout,
} from "../../types/gfl";
import { Button } from "../ui/Button";
import { TextInput } from "../ui/Field";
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
  if (!isToGo && !needsIso) return null;

  const title = isToGo
    ? t.flashExtras.linuxToGo.imageSourceTitle
    : t.step4.isoSourceTitle;
  const downloadLabel = isToGo
    ? t.flashExtras.linuxToGo.imageDownload
    : t.step4.isoDownload;
  const localLabel = isToGo
    ? t.flashExtras.linuxToGo.imageLocal
    : t.step4.isoLocal;

  return (
    <section className="rounded-lg bg-surface-2 border border-border-subtle p-4 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-[13.5px] font-semibold text-fg-primary">{title}</h2>
        {isToGo && currentToGoSpec && (
          <span className="text-[11px] font-mono text-emerald-300 bg-emerald-500/10 border border-emerald-500/30 rounded px-2 py-0.5">
            {t.flashExtras.linuxToGo.compressedBadge}:{" "}
            {formatSize(currentToGoSpec.compressed_bytes)} →{" "}
            {t.flashExtras.linuxToGo.expandedBadge}
          </span>
        )}
      </div>

      {isToGo && currentToGoSpec && (
        <div className="text-[11.5px] font-mono text-fg-muted truncate">
          {currentToGoSpec.filename} · {currentToGoSpec.root_fs}
        </div>
      )}

      <RadioGroup.Root
        value={output.iso_source.kind}
        onValueChange={(nextKind) => {
          if (nextKind === "download") {
            if (!isToGo) invalidateIsoInspection();
            setOutput({ iso_source: { kind: "download", local_path: null } });
          } else {
            setOutput({
              iso_source: {
                kind: "local",
                local_path: output.iso_source.local_path,
              },
            });
          }
        }}
        aria-label={title}
        className="space-y-2 text-xs"
      >
        <RadioGroup.Item
          value="download"
          className="gfl-touch-target w-full text-left flex items-center gap-2 text-fg-primary cursor-pointer select-none py-1"
        >
          <span
            aria-hidden="true"
            className={`w-4 h-4 rounded-full flex items-center justify-center border shrink-0 ${
              output.iso_source.kind === "download"
                ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                : "border-border-control text-transparent"
            }`}
          >
            <Check className="w-2.5 h-2.5 stroke-[3]" />
          </span>
          <span>{downloadLabel}</span>
        </RadioGroup.Item>

        {output.iso_source.kind === "download" && cachedImageEntry && (
          <div
            className={`ml-6 rounded-md border px-3 py-2 flex flex-wrap items-center justify-between gap-2 text-xs ${
              cachedImageEntry.is_partial
                ? "bg-amber-500/[0.08] border-amber-500/35 text-amber-200"
                : "bg-emerald-500/[0.08] border-emerald-500/35 text-emerald-200"
            }`}
          >
            <span className="inline-flex items-center gap-1.5 min-w-0">
              <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">
                {cachedImageEntry.is_partial
                  ? t.flashExtras.isoCachePartial
                  : t.flashExtras.isoCacheHit}{" "}
                <span className="font-mono tabular-nums opacity-90">
                  ({formatSize(cachedImageEntry.size_bytes)})
                </span>
              </span>
            </span>
            <Button
              variant="secondary"
              size="sm"
              onClick={() =>
                void deleteCachedIsoFile(cachedImageEntry.filename)
              }
              leftIcon={<Trash2 className="w-3 h-3" />}
            >
              {t.flashExtras.isoCacheClear}
            </Button>
          </div>
        )}

        <RadioGroup.Item
          value="local"
          className="gfl-touch-target w-full text-left flex items-center gap-2 text-fg-primary cursor-pointer select-none py-1"
        >
          <span
            aria-hidden="true"
            className={`w-4 h-4 rounded-full flex items-center justify-center border shrink-0 ${
              output.iso_source.kind === "local"
                ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                : "border-border-control text-transparent"
            }`}
          >
            <Check className="w-2.5 h-2.5 stroke-[3]" />
          </span>
          <span>{localLabel}</span>
        </RadioGroup.Item>
      </RadioGroup.Root>

      {output.iso_source.kind === "local" && (
        <div className="space-y-2.5 pt-1">
          <div className="flex flex-col @sm:flex-row gap-2">
            <TextInput
              id="gfl-input-local-iso"
              type="text"
              aria-label={localLabel}
              value={output.iso_source.local_path ?? ""}
              onChange={(e) => {
                if (!isToGo) invalidateIsoInspection();
                setOutput({
                  iso_source: {
                    kind: "local",
                    local_path: e.target.value,
                  },
                });
              }}
              placeholder={localIsoPlaceholder}
              className="flex-1 min-w-0 font-mono text-xs"
            />
            <Button
              variant="secondary"
              size="md"
              onClick={() =>
                void (isToGo ? handleBrowseToGoImage() : handleBrowseIso())
              }
              className="shrink-0"
            >
              {isToGo ? t.flashExtras.linuxToGo.browseImage : t.step4.browseIso}
            </Button>
            {!isToGo && (
              <Button
                variant="secondary"
                size="md"
                loading={inspectingIso}
                disabled={!output.iso_source.local_path?.trim()}
                onClick={() => void handleInspectIso()}
                className="shrink-0"
              >
                {inspectingIso ? t.step4.inspectingIso : t.step4.inspectIso}
              </Button>
            )}
          </div>

          {!isToGo && isoInspectError && (
            <div className="rounded-md bg-rose-500/[0.09] border border-rose-500/40 p-2.5 text-xs text-rose-200">
              {isoInspectError}
            </div>
          )}

          {!isToGo && isoInspection && (
            <div className="rounded-md bg-surface-well border border-border-subtle p-3 text-xs space-y-1">
              <div className="flex items-center justify-between text-fg-primary font-mono tabular-nums">
                <span className="font-semibold">
                  {isoInspection.volume_label}
                </span>
                <span>{formatSize(isoInspection.total_file_bytes)}</span>
              </div>
              <div className="text-fg-muted">
                UEFI x86_64:{" "}
                <strong
                  className={
                    isoInspection.layout_valid
                      ? "text-emerald-300"
                      : "text-rose-300"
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
                    <span className="inline-flex items-center gap-1 text-rose-300 font-medium">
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
            className="gfl-touch-target inline-flex items-center gap-2 text-xs text-fg-muted hover:text-fg-secondary cursor-pointer select-none"
          >
            <span
              className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                skipLocalChecksum
                  ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                  : "bg-surface-well border-border-control text-transparent"
              }`}
            >
              <Check className="w-3 h-3 stroke-[3]" />
            </span>
            <span>{t.step4.skipChecksumLabel}</span>
          </button>
        </div>
      )}
    </section>
  );
}
