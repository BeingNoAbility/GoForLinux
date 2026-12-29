import { useEffect, useId, useMemo, useRef, useState } from "react";
import { AlertTriangle, Check, Copy, Download, ShieldCheck, Upload, X } from "lucide-react";
import { formatRecipeError } from "../../i18n/advisories";
import { gflApi } from "../../lib/ipc";
import { importRecipeTextOrShare } from "../../lib/recipe";
import { useAppStore } from "../../store/appStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

const MAX_RECIPE_UPLOAD_BYTES = 65_536;

export function RecipeModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const isTauri = useAppStore((s) => s.isTauri);
  const catalog = useAppStore((s) => s.catalog);
  const buildPreviewIntent = useAppStore((s) => s.buildPreviewIntent);
  const importRecipeText = useAppStore((s) => s.importRecipeText);
  const titleId = useId();
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [input, setInput] = useState("");
  const [status, setStatus] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!open) {
      setStatus(null);
      setCopied(false);
    }
  }, [open]);

  useEffect(() => {
    setStatus(null);
  }, [uiLang]);

  const parsedPreview = useMemo(() => {
    const trimmed = input.trim();
    if (!trimmed) return null;
    try {
      return { recipe: importRecipeTextOrShare(trimmed, catalog), error: null };
    } catch (e) {
      return {
        recipe: null,
        error: formatRecipeError(e, uiLang),
      };
    }
  }, [input, catalog, uiLang]);

  const handleDownloadJson = async () => {
    setStatus(null);
    try {
      if (isTauri) {
        // Desktop (Linux WebKitGTK / macOS WKWebView / Windows WebView2): use native save dialog
        // and serialize redacted GflRecipe inside Rust (blob:<a download> silently fails on WebKitGTK/WKWebView).
        const dest = await gflApi.pickSavePath("goforlinux-recipe.gfl.json", "json");
        if (!dest) return;
        const bytes = await gflApi.saveRecipeFile(dest, buildPreviewIntent());
        setStatus(t.modals.recipeSaved(bytes));
        return;
      }
      const exp = await gflApi.exportRecipe(buildPreviewIntent());
      const blob = new Blob([exp.json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "goforlinux-recipe.gfl.json";
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
    } catch (e) {
      setStatus(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      labelledBy={titleId}
      srTitle={t.modals.recipeTitle}
      maxWidthClass="max-w-xl"
    >
      <div className="rounded-2xl bg-surface-2 border border-border-subtle shadow-elevated p-5 space-y-4">
        <div className="flex items-center justify-between">
          <h2 id={titleId} className="font-semibold text-base">
            {t.modals.recipeTitle}
          </h2>
          <button
            type="button"
            aria-label={t.modals.close}
            onClick={onClose}
            className="p-1 rounded-lg hover:bg-surface-hover cursor-pointer"
          >
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        <div className="flex flex-wrap gap-2">
          <Button
            variant="primary"
            size="sm"
            leftIcon={
              copied ? (
                <Check className="w-3.5 h-3.5" aria-hidden="true" />
              ) : (
                <Copy className="w-3.5 h-3.5" aria-hidden="true" />
              )
            }
            onClick={async () => {
              setStatus(null);
              try {
                const exp = await gflApi.exportRecipe(buildPreviewIntent());
                await navigator.clipboard?.writeText(exp.share_code);
                setCopied(true);
                window.setTimeout(() => setCopied(false), 1800);
              } catch (e) {
                setStatus(e instanceof Error ? e.message : String(e));
              }
            }}
          >
            {copied ? t.flash.webCopied : t.modals.recipeExport}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            leftIcon={<Download className="w-3.5 h-3.5" aria-hidden="true" />}
            onClick={() => void handleDownloadJson()}
          >
            {t.modals.recipeDownloadJson}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            leftIcon={<Upload className="w-3.5 h-3.5" aria-hidden="true" />}
            onClick={() => fileInputRef.current?.click()}
          >
            {t.modals.recipeUploadJson}
          </Button>
          <input
            ref={fileInputRef}
            type="file"
            accept=".json,.gfl.json,application/json"
            className="sr-only"
            aria-label={t.modals.recipeUploadJson}
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (!file) return;
              if (file.size > MAX_RECIPE_UPLOAD_BYTES) {
                setStatus(t.modals.recipeFileTooLarge);
                e.target.value = "";
                return;
              }
              void file.text().then((txt) => {
                setInput(txt);
                setStatus(null);
              });
              e.target.value = "";
            }}
          />
        </div>

        <textarea
          rows={4}
          aria-label={t.modals.recipeImportPlaceholder}
          placeholder={t.modals.recipeImportPlaceholder}
          value={input}
          onChange={(e) => {
            setInput(e.target.value);
            setStatus(null);
          }}
          className="w-full p-2.5 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
        />

        {/* Pre-Apply Recipe Security & Change Summary */}
        {parsedPreview?.recipe && (
          <div className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle space-y-1.5 text-xs">
            <div className="flex items-center gap-1.5 font-medium text-success-fg">
              <ShieldCheck className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <span>
                {t.modals.recipeSecuritySummary(
                  parsedPreview.recipe.software.curated_ids.length,
                  parsedPreview.recipe.software.flatpak_ids.length,
                  t.system.containers[
                    parsedPreview.recipe.experience.container_runtime ?? "none"
                  ],
                  Boolean(parsedPreview.recipe.experience.dev_toolchain),
                )}
              </span>
            </div>
            {parsedPreview.recipe.software.flatpak_ids.length > 0 && (
              <p className="text-[11px] text-warning-fg flex items-start gap-1.5">
                <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
                <span>{t.modals.recipeFlatpakNotice}</span>
              </p>
            )}
          </div>
        )}
        {parsedPreview?.error && <p className="text-xs text-danger-fg">{parsedPreview.error}</p>}

        {status && <p className="text-xs text-fg-secondary">{status}</p>}
        <div className="flex justify-end gap-2">
          <Button variant="secondary" onClick={onClose}>
            {t.modals.close}
          </Button>
          <Button
            variant="primary"
            disabled={!input.trim() || Boolean(parsedPreview?.error)}
            onClick={async () => {
              try {
                const rec = await importRecipeText(input);
                const distroName =
                  catalog.distros.find((d) => d.id === rec.distro_id)?.name ??
                  rec.distro_id;
                setStatus(t.modals.recipeApplied(rec.name ?? distroName));
                setInput("");
              } catch (e) {
                setStatus(formatRecipeError(e, uiLang));
              }
            }}
          >
            {t.modals.recipeImportBtn}
          </Button>
        </div>
      </div>
    </Modal>
  );
}
