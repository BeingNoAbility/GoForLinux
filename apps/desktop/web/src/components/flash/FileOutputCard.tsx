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
    <section className="rounded-lg bg-surface-2 border border-white/[0.08] p-3.5 space-y-2.5">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-[13.5px] font-semibold text-zinc-100">
          <FolderOpen className="w-4 h-4 text-emerald-400" />
          <h2>{t.step4.outputPathLabel}</h2>
        </div>
        {mode === "ventoy_bundle" && (
          <button
            type="button"
            onClick={() => void refreshVentoyTargets(outputPath.trim() || null)}
            className="h-7 px-2.5 rounded-md bg-surface-3 hover:bg-surface-hover border border-white/[0.1] inline-flex items-center gap-1 text-xs text-zinc-200 cursor-pointer"
          >
            <RefreshCw className="w-3 h-3" />
            <span>{t.flashExtras.ventoyRescanBtn}</span>
          </button>
        )}
      </div>

      {mode === "ventoy_bundle" && ventoyTargets.length > 0 && (
        <div className="space-y-1.5">
          <div className="text-[11px] text-emerald-300 font-medium">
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
                  className={`px-2.5 py-1 rounded-md border text-xs font-mono inline-flex items-center gap-1.5 transition cursor-pointer ${
                    isSel
                      ? "bg-emerald-500/15 border-emerald-500/50 text-emerald-200"
                      : "bg-surface-3 hover:bg-surface-hover border-white/[0.08] text-zinc-300"
                  }`}
                >
                  <Usb className="w-3 h-3 text-emerald-400 shrink-0" />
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

      <div className="flex gap-2">
        <input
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
          className="flex-1 h-8 rounded-md bg-surface-3 border border-white/[0.1] px-2.5 text-xs font-mono text-zinc-100 select-text"
        />
        <button
          type="button"
          onClick={() => void handleBrowseDestination()}
          className="h-8 px-3 rounded-md bg-surface-3 hover:bg-surface-hover border border-white/[0.1] text-xs text-zinc-200 cursor-pointer"
        >
          {t.step4.browseOutput}
        </button>
      </div>

      {mode === "ventoy_bundle" && (
        <div className="rounded-md bg-surface-3 border border-white/[0.07] p-2.5 space-y-2.5 text-xs">
          {!copyIsoToVentoy &&
          (ventoyImagePath ||
            (activeVentoyTarget &&
              activeVentoyTarget.matching_isos.length > 0)) ? (
            <div className="flex flex-wrap items-center justify-between gap-2 text-emerald-300">
              <span className="inline-flex items-center gap-1.5">
                <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                <span>
                  {t.flashExtras.ventoyMatchedIso}{" "}
                  <code className="font-mono text-zinc-100">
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
                    className="h-7 rounded bg-surface-2 border border-white/[0.1] px-2 font-mono text-[11px] text-zinc-200"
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
            <div className="text-zinc-400">{t.flashExtras.ventoyNoIsoFound}</div>
          ) : null}

          <button
            type="button"
            role="checkbox"
            aria-checked={copyIsoToVentoy}
            onClick={() => setCopyIsoToVentoy(!copyIsoToVentoy)}
            className="inline-flex items-center gap-2 text-xs text-zinc-200 cursor-pointer"
          >
            <span
              className={`w-3.5 h-3.5 rounded flex items-center justify-center border shrink-0 ${
                copyIsoToVentoy
                  ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                  : "bg-surface-2 border-zinc-600 text-transparent"
              }`}
            >
              <Check className="w-2.5 h-2.5 stroke-[3]" />
            </span>
            <span>{t.flashExtras.ventoyCopyIsoLabel}</span>
          </button>

          {copyIsoToVentoy && (
            <div className="text-[11px] text-zinc-400 pl-5">
              {t.flashExtras.ventoyArchiveIsoTip}
            </div>
          )}

          <div className="pt-1.5 border-t border-white/[0.06] space-y-1.5">
            <div className="text-[11px] text-zinc-300 leading-relaxed">
              {t.flashExtras.ventoyCoexistHint}
            </div>
            {activeVentoyTarget?.existing_templates &&
              activeVentoyTarget.existing_templates.length > 0 && (
                <div className="space-y-1.5">
                  <div className="text-[11px] text-emerald-300 font-mono">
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
                    className="inline-flex items-center gap-2 text-xs text-zinc-300 cursor-pointer"
                  >
                    <span
                      className={`w-3.5 h-3.5 rounded flex items-center justify-center border shrink-0 ${
                        replaceVentoyTemplates
                          ? "bg-amber-500 border-amber-500 text-zinc-950"
                          : "bg-surface-2 border-zinc-600 text-transparent"
                      }`}
                    >
                      <Check className="w-2.5 h-2.5 stroke-[3]" />
                    </span>
                    <span>{t.flashExtras.ventoyReplaceLabel}</span>
                  </button>
                </div>
              )}
          </div>

          <div className="pt-2 border-t border-white/[0.07] space-y-2">
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold text-zinc-200 text-xs">
                {t.flashExtras.ventoyManager.title}
              </span>
              <button
                type="button"
                onClick={() => void refreshVentoyRecipes(outputPath.trim())}
                className="h-6 px-2 rounded bg-surface-2 hover:bg-surface-hover border border-white/[0.08] text-[11px] text-zinc-300 inline-flex items-center gap-1 cursor-pointer"
              >
                {loadingVentoyRecipes ? (
                  <Loader2 className="w-3 h-3 animate-spin" />
                ) : (
                  <RefreshCw className="w-3 h-3" />
                )}
                <span>{t.flashExtras.ventoyManager.refreshBtn}</span>
              </button>
            </div>

            {ventoyRecipes.length === 0 ? (
              <div className="text-[11px] text-zinc-500">
                {t.flashExtras.ventoyManager.empty}
              </div>
            ) : (
              <div className="space-y-1.5">
                {ventoyRecipes.map((rec) => (
                  <div
                    key={`${rec.image}::${rec.template_path}`}
                    className="rounded bg-surface-2 border border-white/[0.07] px-2.5 py-1.5 flex items-center justify-between gap-2"
                  >
                    <div className="min-w-0 space-y-0.5">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="font-semibold text-zinc-100 truncate">
                          {rec.profile_label}
                        </span>
                        <span
                          className={`text-[10px] font-mono px-1.5 py-0.5 rounded ${
                            rec.iso_exists_on_drive
                              ? "bg-emerald-500/15 text-emerald-300 border border-emerald-500/25"
                              : "bg-amber-500/15 text-amber-300 border border-amber-500/25"
                          }`}
                        >
                          {rec.iso_exists_on_drive
                            ? t.flashExtras.ventoyManager.isoPresentBadge
                            : t.flashExtras.ventoyManager.isoMissingBadge}
                        </span>
                      </div>
                      <div className="text-[10.5px] font-mono text-zinc-400 truncate">
                        {rec.template_path} → {rec.image}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() =>
                        void removeVentoyRecipeEntry(
                          outputPath.trim(),
                          rec.template_path,
                        )
                      }
                      className="h-6 px-2 rounded bg-surface-3 hover:bg-rose-500/15 border border-white/[0.1] hover:border-rose-500/35 text-[11px] text-zinc-300 hover:text-rose-200 inline-flex items-center gap-1 shrink-0 cursor-pointer"
                    >
                      <Trash2 className="w-3 h-3" />
                      <span>{t.flashExtras.ventoyManager.removeBtn}</span>
                    </button>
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
