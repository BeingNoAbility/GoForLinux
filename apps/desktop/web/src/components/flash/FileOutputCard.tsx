import {
  Check,
  CheckCircle2,
  FolderOpen,
  Loader2,
  RefreshCw,
  Trash2,
  Usb,
} from "lucide-react";
import type { Dictionary } from "../../i18n/en";
import type {
  OutputMode,
  VentoyInstalledRecipe,
  VentoyTargetCandidate,
} from "../../types/gfl";
import { Button } from "../ui/Button";
import { TextInput } from "../ui/Field";
import { formatSize } from "./PartitionBlueprints";

export interface FileOutputCardProps {
  mode: OutputMode;
  distroId: string;
  outputPath: string;
  setOutputPath: (p: string) => void;
  ventoyRootPlaceholder: string;
  handleBrowseDestination: () => Promise<void>;
  ventoyTargets: VentoyTargetCandidate[];
  activeVentoyTarget: VentoyTargetCandidate | null;
  refreshVentoyTargets: (customDir?: string | null) => Promise<void>;
  ventoyImagePath: string | null;
  setVentoyImagePath: (p: string | null) => void;
  copyIsoToVentoy: boolean;
  setCopyIsoToVentoy: (v: boolean) => void;
  replaceVentoyTemplates: boolean;
  setReplaceVentoyTemplates: (v: boolean) => void;
  ventoyRecipes: VentoyInstalledRecipe[];
  loadingVentoyRecipes: boolean;
  refreshVentoyRecipes: (ventoyRoot?: string | null) => Promise<void>;
  removeVentoyRecipeEntry: (
    ventoyRoot: string,
    templatePath: string,
  ) => Promise<void>;
  t: Dictionary;
}

export function FileOutputCard({
  mode,
  distroId,
  outputPath,
  setOutputPath,
  ventoyRootPlaceholder,
  handleBrowseDestination,
  ventoyTargets,
  activeVentoyTarget,
  refreshVentoyTargets,
  ventoyImagePath,
  setVentoyImagePath,
  copyIsoToVentoy,
  setCopyIsoToVentoy,
  replaceVentoyTemplates,
  setReplaceVentoyTemplates,
  ventoyRecipes,
  loadingVentoyRecipes,
  refreshVentoyRecipes,
  removeVentoyRecipeEntry,
  t,
}: FileOutputCardProps) {
  return (
    <section
      id="gfl-flash-target-section"
      tabIndex={-1}
      className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-[13.5px] font-semibold text-fg-primary">
          <FolderOpen className="w-4 h-4 text-accent-fg" />
          <h2>{t.step4.outputPathLabel}</h2>
        </div>
        {mode === "ventoy_bundle" && (
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void refreshVentoyTargets(outputPath.trim() || null)}
            leftIcon={<RefreshCw className="w-3.5 h-3.5" />}
          >
            {t.flashExtras.ventoyRescanBtn}
          </Button>
        )}
      </div>

      {mode === "ventoy_bundle" && ventoyTargets.length > 0 && (
        <div className="space-y-1.5">
          <div className="text-xs text-accent-fg font-medium">
            {t.flashExtras.ventoyDetectedTitle}:
          </div>
          <div className="flex flex-wrap gap-1.5">
            {ventoyTargets.map((vt) => {
              const isSel = activeVentoyTarget?.root_path === vt.root_path;
              return (
                <button
                  key={vt.root_path}
                  type="button"
                  onClick={() => {
                    setOutputPath(vt.root_path);
                    setVentoyImagePath(vt.matching_isos[0] ?? null);
                    if (vt.matching_isos.length > 0) {
                      setCopyIsoToVentoy(false);
                    }
                    void refreshVentoyRecipes(vt.root_path);
                  }}
                  className={`gfl-touch-target px-2.5 py-1.5 rounded-lg border text-xs font-mono inline-flex items-center gap-1.5 transition cursor-pointer select-none ${
                    isSel
                      ? "bg-accent-soft border-accent-solid text-accent-fg"
                      : "bg-surface-well hover:bg-surface-hover border-border-subtle text-fg-secondary"
                  }`}
                >
                  <Usb className="w-3.5 h-3.5 text-accent-fg shrink-0" />
                  <span>
                    {vt.root_path} ({vt.volume_label} ·{" "}
                    {formatSize(vt.free_bytes)})
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      )}

      <div className="flex flex-col @sm:flex-row gap-2">
        <TextInput
          id="gfl-input-output-path"
          type="text"
          aria-label={t.step4.outputPathLabel}
          value={outputPath}
          onChange={(e) => setOutputPath(e.target.value)}
          placeholder={
            mode === "ventoy_bundle"
              ? ventoyRootPlaceholder
              : mode === "vm_seed"
                ? `${distroId}-seed.iso`
                : `${distroId}-usb.img`
          }
          className="flex-1 min-w-0 font-mono text-xs"
        />
        <Button
          variant="secondary"
          size="md"
          onClick={() => void handleBrowseDestination()}
          className="shrink-0"
        >
          {t.step4.browseOutput}
        </Button>
      </div>

      {mode === "ventoy_bundle" && (
        <div className="rounded-md bg-surface-well border border-border-subtle p-3 space-y-2.5 text-xs">
          {!copyIsoToVentoy &&
          (ventoyImagePath ||
            (activeVentoyTarget &&
              activeVentoyTarget.matching_isos.length > 0)) ? (
            <div className="flex flex-wrap items-center justify-between gap-2 text-success-fg">
              <span className="inline-flex items-center gap-1.5">
                <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                <span>
                  {t.flashExtras.ventoyMatchedIso}{" "}
                  <code className="font-mono text-fg-primary">
                    {ventoyImagePath ?? activeVentoyTarget?.matching_isos[0]}
                  </code>
                </span>
              </span>
              {activeVentoyTarget &&
                activeVentoyTarget.matching_isos.length > 1 && (
                  <select
                    value={
                      ventoyImagePath ?? activeVentoyTarget.matching_isos[0]
                    }
                    onChange={(e) => setVentoyImagePath(e.target.value)}
                    className="h-8 rounded bg-surface-2 border border-border-control px-2 font-mono text-xs text-fg-primary"
                  >
                    {activeVentoyTarget.matching_isos.map((iso) => (
                      <option key={iso} value={iso}>
                        {iso}
                      </option>
                    ))}
                  </select>
                )}
            </div>
          ) : !copyIsoToVentoy ? (
            <div className="text-fg-muted">{t.flashExtras.ventoyNoIsoFound}</div>
          ) : null}

          <button
            type="button"
            role="checkbox"
            aria-checked={copyIsoToVentoy}
            onClick={() => setCopyIsoToVentoy(!copyIsoToVentoy)}
            className="gfl-touch-target inline-flex items-center gap-2 text-xs text-fg-primary cursor-pointer select-none"
          >
            <span
              className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                copyIsoToVentoy
                  ? "bg-accent-solid border-accent-solid text-accent-on"
                  : "bg-surface-2 border-border-control text-transparent"
              }`}
            >
              <Check className="w-3 h-3 stroke-[3]" />
            </span>
            <span>{t.flashExtras.ventoyCopyIsoLabel}</span>
          </button>

          {copyIsoToVentoy && (
            <div className="text-xs text-fg-muted pl-6">
              {t.flashExtras.ventoyArchiveIsoTip}
            </div>
          )}

          <div className="pt-2 border-t border-border-subtle space-y-2">
            <div className="text-xs text-fg-secondary leading-relaxed">
              {t.flashExtras.ventoyCoexistHint}
            </div>
            {activeVentoyTarget?.existing_templates &&
              activeVentoyTarget.existing_templates.length > 0 && (
                <div className="space-y-1.5">
                  <div className="text-xs text-accent-fg font-mono">
                    {t.flashExtras.ventoyExistingCountPrefix}{" "}
                    {activeVentoyTarget.existing_templates.length} (
                    {activeVentoyTarget.existing_templates
                      .map((p) => p.split("/").pop())
                      .join(", ")}
                    )
                  </div>
                  <button
                    type="button"
                    role="checkbox"
                    aria-checked={replaceVentoyTemplates}
                    onClick={() =>
                      setReplaceVentoyTemplates(!replaceVentoyTemplates)
                    }
                    className="gfl-touch-target inline-flex items-center gap-2 text-xs text-fg-secondary cursor-pointer select-none"
                  >
                    <span
                      className={`w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                        replaceVentoyTemplates
                          ? "bg-warning-solid border-warning-solid text-warning-on"
                          : "bg-surface-2 border-border-control text-transparent"
                      }`}
                    >
                      <Check className="w-3 h-3 stroke-[3]" />
                    </span>
                    <span>{t.flashExtras.ventoyReplaceLabel}</span>
                  </button>
                </div>
              )}
          </div>

          <div className="pt-2 border-t border-border-subtle space-y-2">
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold text-fg-primary text-xs">
                {t.flashExtras.ventoyManager.title}
              </span>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void refreshVentoyRecipes(outputPath.trim())}
                leftIcon={
                  loadingVentoyRecipes ? (
                    <Loader2 className="w-3 h-3 animate-spin" />
                  ) : (
                    <RefreshCw className="w-3 h-3" />
                  )
                }
              >
                {t.flashExtras.ventoyManager.refreshBtn}
              </Button>
            </div>

            {ventoyRecipes.length === 0 ? (
              <div className="text-xs text-fg-muted">
                {t.flashExtras.ventoyManager.empty}
              </div>
            ) : (
              <div className="space-y-1.5">
                {ventoyRecipes.map((rec) => (
                  <div
                    key={`${rec.image}::${rec.template_path}`}
                    className="rounded bg-surface-2 border border-border-subtle px-2.5 py-2 flex items-center justify-between gap-2"
                  >
                    <div className="min-w-0 space-y-0.5">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="font-semibold text-fg-primary truncate">
                          {rec.profile_label}
                        </span>
                        <span
                          className={`text-[10.5px] font-mono px-1.5 py-0.5 rounded ${
                            rec.iso_exists_on_drive
                              ? "bg-success-soft text-success-fg border border-success-border"
                              : "bg-warning-soft text-warning-fg border border-warning-border"
                          }`}
                        >
                          {rec.iso_exists_on_drive
                            ? t.flashExtras.ventoyManager.isoPresentBadge
                            : t.flashExtras.ventoyManager.isoMissingBadge}
                        </span>
                      </div>
                      <div className="text-[11px] font-mono text-fg-muted truncate">
                        {rec.template_path} → {rec.image}
                      </div>
                    </div>
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() =>
                        void removeVentoyRecipeEntry(
                          outputPath.trim(),
                          rec.template_path,
                        )
                      }
                      leftIcon={<Trash2 className="w-3 h-3" />}
                    >
                      {t.flashExtras.ventoyManager.removeBtn}
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      )}
    </section>
  );
}
