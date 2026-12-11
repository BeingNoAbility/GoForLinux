import { useEffect, useId, useRef, useState } from "react";
import {
  Check,
  CheckCircle2,
  Copy,
  Download,
  FileUp,
  Share2,
  ShieldCheck,
  X,
} from "lucide-react";
import { useWizard } from "../state/wizardStore";
import type { RecipeExportResponse } from "../types/gfl";

async function copyTextToClipboard(text: string): Promise<void> {
  if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // Fall back to execCommand copy below if WebView clipboard permission is restricted.
    }
  }
  if (typeof document !== "undefined") {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    document.body.removeChild(ta);
  }
}

function makeSafeFilename(rawName: string, distroId: string): string {
  const base = (rawName.trim() || distroId || "goforlinux-setup")
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 48);
  return `${base || "goforlinux-setup"}.gfl.json`;
}

export function RecipeModal({ onClose }: { onClose: () => void }) {
  const {
    isTauri,
    t,
    distroId,
    exportCurrentRecipe,
    importRecipeFromInput,
  } = useWizard();

  const titleId = useId();
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const [tab, setTab] = useState<"export" | "import">("export");
  const [recipeName, setRecipeName] = useState("");
  const [recipeDesc, setRecipeDesc] = useState("");
  const [exportData, setExportData] = useState<RecipeExportResponse | null>(
    null,
  );
  const [exportError, setExportError] = useState<string | null>(null);
  const [copiedKind, setCopiedKind] = useState<"link" | "json" | null>(null);

  const [importText, setImportText] = useState("");
  const [importing, setImporting] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);
  const [importSuccessMsg, setImportSuccessMsg] = useState<string | null>(null);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  useEffect(() => {
    if (tab !== "export") return;
    let active = true;
    const timer = window.setTimeout(() => {
      (async () => {
        try {
          setExportError(null);
          const res = await exportCurrentRecipe(recipeName, recipeDesc);
          if (active) {
            setExportData(res);
          }
        } catch (err: unknown) {
          if (active) {
            setExportError(err instanceof Error ? err.message : String(err));
          }
        }
      })();
    }, 120);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [tab, recipeName, recipeDesc, exportCurrentRecipe]);

  const buildCopyableShareValue = (shareCode: string): string => {
    if (
      !isTauri &&
      typeof window !== "undefined" &&
      /^https?:$/i.test(window.location.protocol)
    ) {
      return `${window.location.origin}${window.location.pathname}${shareCode}`;
    }
    return shareCode;
  };

  const handleCopyLink = async () => {
    if (!exportData) return;
    await copyTextToClipboard(buildCopyableShareValue(exportData.share_code));
    setCopiedKind("link");
    window.setTimeout(() => setCopiedKind(null), 2000);
  };

  const handleCopyJson = async () => {
    if (!exportData) return;
    await copyTextToClipboard(exportData.json);
    setCopiedKind("json");
    window.setTimeout(() => setCopiedKind(null), 2000);
  };

  const handleDownloadJson = () => {
    if (!exportData || typeof document === "undefined") return;
    const blob = new Blob([exportData.json], {
      type: "application/json;charset=utf-8",
    });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = makeSafeFilename(recipeName, distroId);
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  const applyImportPayload = async (raw: string) => {
    setImporting(true);
    setImportError(null);
    setImportSuccessMsg(null);
    try {
      await importRecipeFromInput(raw);
      setImportSuccessMsg(t.recipes.importSuccess);
    } catch (err: unknown) {
      setImportError(err instanceof Error ? err.message : String(err));
    } finally {
      setImporting(false);
    }
  };

  const handleFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    try {
      const text = await file.text();
      setImportText(text);
      await applyImportPayload(text);
    } catch (err: unknown) {
      setImportError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      className="fixed inset-0 z-50 bg-slate-950/85 backdrop-blur-sm flex items-center justify-center p-4"
    >
      <div className="max-w-2xl w-full max-h-[88vh] flex flex-col rounded-2xl bg-slate-900 border border-slate-700 shadow-2xl overflow-hidden">
        {/* Header */}
        <div className="px-5 py-4 border-b border-slate-800 flex items-start justify-between gap-4">
          <div className="space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2 id={titleId} className="text-base font-bold text-white">
                {t.recipes.modalTitle}
              </h2>
              <span className="inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30">
                <ShieldCheck className="w-3 h-3" />
                {t.recipes.zeroSecretsBadge}
              </span>
            </div>
            <p className="text-xs text-slate-400 leading-relaxed">
              {t.recipes.modalSubtitle}
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={t.recipes.close}
            className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-slate-800 cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Tabs */}
        <div className="px-5 pt-2.5 border-b border-slate-800 flex items-center gap-3 bg-slate-950/40">
          <button
            type="button"
            onClick={() => setTab("export")}
            className={`inline-flex items-center gap-1.5 px-3 py-2 text-xs font-semibold border-b-2 transition cursor-pointer ${
              tab === "export"
                ? "border-emerald-400 text-emerald-300"
                : "border-transparent text-slate-400 hover:text-slate-200"
            }`}
          >
            <Share2 className="w-3.5 h-3.5" />
            {t.recipes.tabExport}
          </button>

          <button
            type="button"
            onClick={() => setTab("import")}
            className={`inline-flex items-center gap-1.5 px-3 py-2 text-xs font-semibold border-b-2 transition cursor-pointer ${
              tab === "import"
                ? "border-cyan-400 text-cyan-300"
                : "border-transparent text-slate-400 hover:text-slate-200"
            }`}
          >
            <FileUp className="w-3.5 h-3.5" />
            {t.recipes.tabImport}
          </button>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-auto p-5 space-y-4">
          {tab === "export" ? (
            <>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <div className="space-y-1">
                  <label
                    htmlFor="recipe-name-input"
                    className="block text-xs font-medium text-slate-300"
                  >
                    {t.recipes.nameLabel}
                  </label>
                  <input
                    id="recipe-name-input"
                    type="text"
                    maxLength={80}
                    value={recipeName}
                    onChange={(e) => setRecipeName(e.target.value)}
                    placeholder={t.recipes.namePlaceholder}
                    className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs text-white focus:outline-none focus:border-emerald-500"
                  />
                </div>
                <div className="space-y-1">
                  <label
                    htmlFor="recipe-desc-input"
                    className="block text-xs font-medium text-slate-300"
                  >
                    {t.recipes.descLabel}
                  </label>
                  <input
                    id="recipe-desc-input"
                    type="text"
                    maxLength={280}
                    value={recipeDesc}
                    onChange={(e) => setRecipeDesc(e.target.value)}
                    placeholder={t.recipes.descPlaceholder}
                    className="w-full rounded-lg bg-slate-950 border border-slate-700 px-3 py-2 text-xs text-white focus:outline-none focus:border-emerald-500"
                  />
                </div>
              </div>

              {exportError && (
                <div className="rounded-xl bg-rose-500/10 border border-rose-500/35 p-3 text-xs text-rose-200">
                  {exportError}
                </div>
              )}

              <div className="space-y-1.5">
                <label
                  htmlFor="recipe-share-code"
                  className="block text-xs font-medium text-slate-300"
                >
                  {t.recipes.shareCodeLabel}
                </label>
                <div className="flex flex-wrap sm:flex-nowrap gap-2">
                  <input
                    id="recipe-share-code"
                    type="text"
                    readOnly
                    value={exportData?.share_code ?? ""}
                    onFocus={(e) => e.currentTarget.select()}
                    className="flex-1 min-w-0 rounded-lg bg-slate-950 border border-slate-800 px-3 py-2 text-xs font-mono text-cyan-300"
                  />
                  <button
                    type="button"
                    disabled={!exportData}
                    onClick={() => void handleCopyLink()}
                    className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-semibold bg-emerald-500 hover:bg-emerald-400 disabled:opacity-40 text-slate-950 transition cursor-pointer shrink-0"
                  >
                    {copiedKind === "link" ? (
                      <>
                        <Check className="w-3.5 h-3.5" />
                        {t.recipes.copiedShareLink}
                      </>
                    ) : (
                      <>
                        <Copy className="w-3.5 h-3.5" />
                        {t.recipes.copyShareLink}
                      </>
                    )}
                  </button>
                </div>
              </div>

              <div className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-xs font-medium text-slate-300 font-mono">
                    {makeSafeFilename(recipeName, distroId)}
                  </span>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      disabled={!exportData}
                      onClick={() => void handleCopyJson()}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-slate-800 hover:bg-slate-700 disabled:opacity-40 text-slate-200 transition cursor-pointer"
                    >
                      {copiedKind === "json" ? (
                        <>
                          <Check className="w-3.5 h-3.5 text-emerald-400" />
                          {t.recipes.copiedJson}
                        </>
                      ) : (
                        <>
                          <Copy className="w-3.5 h-3.5" />
                          {t.recipes.copyJson}
                        </>
                      )}
                    </button>
                    <button
                      type="button"
                      disabled={!exportData}
                      onClick={handleDownloadJson}
                      className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg text-xs font-semibold bg-cyan-500/20 hover:bg-cyan-500/30 disabled:opacity-40 border border-cyan-500/40 text-cyan-200 transition cursor-pointer"
                    >
                      <Download className="w-3.5 h-3.5" />
                      {t.recipes.downloadJson}
                    </button>
                  </div>
                </div>
                <pre className="max-h-48 overflow-auto rounded-xl bg-slate-950 border border-slate-800 p-3.5 text-[11px] font-mono text-emerald-200/90 leading-relaxed whitespace-pre-wrap">
                  {exportData?.json ?? ""}
                </pre>
              </div>
            </>
          ) : (
            <div className="space-y-4">
              <div>
                <input
                  ref={fileInputRef}
                  type="file"
                  accept=".json,.gfl.json,application/json"
                  onChange={(e) => void handleFileChange(e)}
                  className="hidden"
                />
                <button
                  type="button"
                  disabled={importing}
                  onClick={() => fileInputRef.current?.click()}
                  className="inline-flex items-center gap-2 px-4 py-2.5 rounded-xl text-xs font-semibold bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-100 transition cursor-pointer"
                >
                  <FileUp className="w-4 h-4 text-cyan-400" />
                  {t.recipes.uploadFileBtn}
                </button>
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor="recipe-import-textarea"
                  className="block text-xs font-medium text-slate-300"
                >
                  {t.recipes.importInputLabel}
                </label>
                <textarea
                  id="recipe-import-textarea"
                  rows={6}
                  value={importText}
                  onChange={(e) => {
                    setImportText(e.target.value);
                    setImportError(null);
                    setImportSuccessMsg(null);
                  }}
                  placeholder={t.recipes.importPlaceholder}
                  className="w-full rounded-xl bg-slate-950 border border-slate-700 p-3 text-xs font-mono text-slate-100 focus:outline-none focus:border-cyan-500"
                />
              </div>

              {importError && (
                <div className="rounded-xl bg-rose-500/10 border border-rose-500/35 p-3 text-xs text-rose-200">
                  {importError}
                </div>
              )}

              {importSuccessMsg && (
                <div className="rounded-xl bg-emerald-500/10 border border-emerald-500/35 p-3 flex items-start gap-2 text-xs text-emerald-200">
                  <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
                  <span>{importSuccessMsg}</span>
                </div>
              )}

              <div className="flex justify-end">
                <button
                  type="button"
                  disabled={importing || !importText.trim()}
                  onClick={() => void applyImportPayload(importText)}
                  className="inline-flex items-center gap-2 px-5 py-2.5 rounded-xl text-xs font-bold bg-gradient-to-r from-emerald-400 to-cyan-400 hover:from-emerald-300 hover:to-cyan-300 disabled:opacity-40 text-slate-950 transition cursor-pointer"
                >
                  <CheckCircle2 className="w-4 h-4" />
                  {importing ? t.recipes.applying : t.recipes.applyBtn}
                </button>
              </div>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="px-5 py-3 border-t border-slate-800 flex justify-end bg-slate-900">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded-lg text-xs font-semibold bg-slate-800 hover:bg-slate-700 text-slate-100 cursor-pointer"
          >
            {t.recipes.close}
          </button>
        </div>
      </div>
    </div>
  );
}
