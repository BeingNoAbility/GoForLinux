import * as RadioGroup from "@radix-ui/react-radio-group";
import {
  Check,
  CheckCircle2,
  Rocket,
  Trash2,
  XCircle,
} from "lucide-react";
import type { UiLang } from "../../i18n";
import type { Dictionary } from "../../i18n/en";
import { translateBackendError } from "../../lib/errorTranslator";
import type {
  CachedIsoEntry,
  IsoInspectResult,
  OutputConfig,
  ToGoImageSpec,
  ToGoInspectResult,
  UsbLayout,
} from "../../types/gfl";
import { Button } from "../ui/Button";
import { Disclosure } from "../ui/Disclosure";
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
  handleInspectToGoImage: () => Promise<void>;
  inspectingToGo: boolean;
  togoInspectError: string | null;
  togoInspection: ToGoInspectResult | null;
  invalidateToGoInspection: () => void;
  githubMirror: string | null;
  onConfigureGithubMirror: () => void;
  hideGithubMirrorRow?: boolean;
  effectiveUsbLayout: UsbLayout;
  skipLocalChecksum: boolean;
  setSkipLocalChecksum: (v: boolean) => void;
  uiLang: UiLang;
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
  handleInspectToGoImage,
  inspectingToGo,
  togoInspectError,
  togoInspection,
  invalidateToGoInspection,
  githubMirror,
  onConfigureGithubMirror,
  hideGithubMirrorRow = false,
  effectiveUsbLayout,
  skipLocalChecksum,
  setSkipLocalChecksum,
  uiLang,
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
    <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-[13.5px] font-semibold text-fg-primary">{title}</h2>
        {isToGo && currentToGoSpec && (
          <span className="text-[11px] font-mono text-accent-fg bg-accent-soft border border-accent-border rounded px-2 py-0.5">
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

      {isToGo && !hideGithubMirrorRow && (
        <div className="rounded-lg bg-surface-well border border-border-subtle px-3 py-2 flex flex-wrap items-center justify-between gap-2 text-xs">
          <div className="flex items-center gap-1.5 min-w-0">
            <Rocket className="w-3.5 h-3.5 text-accent-fg shrink-0" />
            <span className="text-fg-muted shrink-0">
              {t.flashExtras.linuxToGo.githubMirrorLabel}
            </span>
            <span className="font-mono text-fg-primary truncate">
              {githubMirror?.trim() || t.flashExtras.linuxToGo.githubMirrorDirect}
            </span>
          </div>
          <Button
            variant="secondary"
            size="sm"
            onClick={onConfigureGithubMirror}
            className="shrink-0"
          >
            {t.flashExtras.linuxToGo.configureGithubMirrorBtn}
          </Button>
        </div>
      )}

      <RadioGroup.Root
        value={output.iso_source.kind}
        onValueChange={(nextKind) => {
          if (nextKind === "download") {
            if (isToGo) {
              invalidateToGoInspection();
            } else {
              invalidateIsoInspection();
            }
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
                ? "bg-accent-solid border-accent-solid text-accent-on"
                : "border-border-control text-transparent"
            }`}
          >
            <Check className="w-2.5 h-2.5 stroke-[3]" />
          </span>
          <span>{downloadLabel}</span>
        </RadioGroup.Item>

        {output.iso_source.kind === "download" && cachedImageEntry && (
          <div
            className={`ml-6 rounded-lg border px-3 py-2 flex flex-wrap items-center justify-between gap-2 text-xs ${
              cachedImageEntry.is_partial
                ? "bg-warning-soft border-warning-border text-warning-fg"
                : "bg-success-soft border-success-border text-success-fg"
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
                ? "bg-accent-solid border-accent-solid text-accent-on"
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
                if (isToGo) {
                  invalidateToGoInspection();
                } else {
                  invalidateIsoInspection();
                }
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
            {isToGo ? (
              <Button
                variant="secondary"
                size="md"
                loading={inspectingToGo}
                disabled={!output.iso_source.local_path?.trim()}
                onClick={() => void handleInspectToGoImage()}
                className="shrink-0"
              >
                {inspectingToGo
                  ? t.flashExtras.linuxToGo.inspectingImage
                  : t.flashExtras.linuxToGo.inspectImage}
              </Button>
            ) : (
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

          {isToGo && togoInspectError && (
            <div className="rounded-lg bg-danger-soft border border-danger-border p-2.5 text-xs text-danger-fg">
              {togoInspectError}
            </div>
          )}

          {isToGo && togoInspection && (
            <div className="rounded-lg bg-surface-well border border-border-subtle p-3 text-xs space-y-1.5">
              <div className="flex flex-wrap items-center justify-between gap-2 text-fg-primary font-mono tabular-nums">
                <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                  <span className="font-semibold truncate">
                    {togoInspection.display_name}
                  </span>
                  {togoInspection.is_multipart && (
                    <span className="text-[10.5px] font-sans px-1.5 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border shrink-0">
                      {togoInspection.part_count}{" "}
                      {t.flashExtras.linuxToGo.multipartBadge}
                    </span>
                  )}
                </div>
                <span className="shrink-0">
                  {formatSize(togoInspection.total_bytes)}
                </span>
              </div>
              <div className="text-fg-muted">
                UEFI GPT:{" "}
                <strong
                  className={
                    togoInspection.layout_valid
                      ? "text-success-fg"
                      : "text-danger-fg"
                  }
                >
                  {togoInspection.layout_valid
                    ? t.flashExtras.linuxToGo.layoutValid
                    : togoInspection.layout_error}
                </strong>
              </div>
              {togoInspection.checksum_matched !== null && (
                <div className="flex items-center gap-1.5 pt-0.5">
                  {togoInspection.checksum_matched ? (
                    <span className="inline-flex items-center gap-1 text-success-fg font-medium">
                      <CheckCircle2 className="w-3.5 h-3.5" />
                      {t.step4.shaVerified}
                    </span>
                  ) : (
                    <span className="inline-flex items-center gap-1 text-danger-fg font-medium">
                      <XCircle className="w-3.5 h-3.5" />
                      {t.step4.shaMismatch}
                    </span>
                  )}
                </div>
              )}
              {togoInspection.checksum_error &&
                (() => {
                  const friendlyErr = translateBackendError(
                    togoInspection.checksum_error,
                    uiLang,
                  );
                  return (
                    <div
                      data-testid="togo-checksum-error"
                      className="rounded-lg bg-warning-soft border border-warning-border p-2.5 space-y-2 text-[11.5px] leading-relaxed"
                    >
                      <div className="font-semibold text-warning-fg">
                        {friendlyErr.headline}
                      </div>
                      <p className="text-fg-secondary">
                        {friendlyErr.suggestion}
                      </p>
                      {friendlyErr.suggestGithubMirror && (
                        <div>
                          <Button
                            variant="secondary"
                            size="sm"
                            onClick={onConfigureGithubMirror}
                            leftIcon={
                              <Rocket className="w-3.5 h-3.5 text-accent-fg" />
                            }
                          >
                            {t.flashExtras.linuxToGo.configureGithubMirrorBtn}
                          </Button>
                        </div>
                      )}
                      <Disclosure
                        title={t.v05.flash.progressTechnicalDetails}
                        className="bg-surface-2"
                      >
                        <pre className="font-mono text-[10.5px] text-warning-fg whitespace-pre-wrap break-all">
                          {friendlyErr.rawDetail}
                        </pre>
                      </Disclosure>
                    </div>
                  );
                })()}
            </div>
          )}

          {!isToGo && isoInspectError && (
            <div className="rounded-lg bg-danger-soft border border-danger-border p-2.5 text-xs text-danger-fg">
              {isoInspectError}
            </div>
          )}

          {!isToGo && isoInspection && (
            <div className="rounded-lg bg-surface-well border border-border-subtle p-3 text-xs space-y-1">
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
                      ? "text-success-fg"
                      : "text-danger-fg"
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
                    <span className="inline-flex items-center gap-1 text-success-fg font-medium">
                      <CheckCircle2 className="w-3.5 h-3.5" />
                      {t.step4.shaVerified}
                    </span>
                  ) : (
                    <span className="inline-flex items-center gap-1 text-danger-fg font-medium">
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
                  ? "bg-accent-solid border-accent-solid text-accent-on"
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
