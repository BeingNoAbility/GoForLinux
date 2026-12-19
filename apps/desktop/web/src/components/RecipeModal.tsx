import { useEffect, useId, useRef, useState } from "react";
import {
  ArrowRight,
  Check,
  CheckCircle2,
  ClipboardPaste,
  Copy,
  Download,
  FileUp,
  Rocket,
  Share2,
  ShieldCheck,
  Terminal,
  X,
} from "lucide-react";
import type { DesktopDownloadOs } from "../lib/hostPlatform";
import {
  buildCliInitSnippet,
  encodeRecipeDeepLink,
} from "../lib/recipe";
import { useEnvironment, useIntentConfig } from "../state/wizardStore";
import type { RecipeExportResponse } from "../types/gfl";
import { Modal } from "./ui/Modal";

const CANONICAL_RECIPE_WEB_BASE = "https://beingnoability.github.io/GoForLinux/";

export async function copyTextToClipboard(text: string): Promise<void> {
  if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // Fallback for restricted WebView permissions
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

export function makeSafeRecipeFilename(
  rawName: string,
  distroId: string,
): string {
  const base = (rawName.trim() || distroId || "goforlinux-setup")
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 48);
  return `${base || "goforlinux-setup"}.gfl.json`;
}

export function RecipeModal({
  onClose,
  initialTab = "export",
}: {
  onClose: () => void;
  initialTab?: "export" | "import";
}) {
  const { isTauri, t, hostInfo, webDownloadOs } = useEnvironment();
  const {
    distroId,
    username,
    plainPassword,
    jumpToField,
    exportCurrentRecipe,
    importRecipeFromInput,
  } = useIntentConfig();

  const effectiveCliOs: DesktopDownloadOs | undefined = isTauri
    ? hostInfo?.host_os === "macos"
      ? "macos"
      : hostInfo?.host_os === "linux"
        ? "linux"
        : hostInfo?.host_os === "windows"
          ? "windows"
          : undefined
    : webDownloadOs;

  const titleId = useId();
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const [tab, setTab] = useState<"export" | "import">(initialTab);
  const [recipeName, setRecipeName] = useState("");
  const [recipeDesc, setRecipeDesc] = useState("");
  const [exportData, setExportData] = useState<RecipeExportResponse | null>(
    null,
  );
  const [exportError, setExportError] = useState<string | null>(null);
  const [copiedKind, setCopiedKind] = useState<
    "link" | "raw" | "deep" | "cli" | "json" | null
  >(null);

  const [importText, setImportText] = useState("");
  const [importing, setImporting] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);
  const [importSuccessMsg, setImportSuccessMsg] = useState<string | null>(null);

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
    return `${CANONICAL_RECIPE_WEB_BASE}${shareCode}`;
  };

  const handleCopyLink = async () => {
    if (!exportData) return;
    await copyTextToClipboard(buildCopyableShareValue(exportData.share_code));
    setCopiedKind("link");
    window.setTimeout(() => setCopiedKind(null), 2000);
  };

  const handleCopyRawCode = async () => {
    if (!exportData) return;
    await copyTextToClipboard(exportData.share_code);
    setCopiedKind("raw");
    window.setTimeout(() => setCopiedKind(null), 2000);
  };

  const handleCopyDeepLink = async () => {
    if (!exportData) return;
    await copyTextToClipboard(encodeRecipeDeepLink(exportData.recipe));
    setCopiedKind("deep");
    window.setTimeout(() => setCopiedKind(null), 2000);
  };

  const handleCopyCli = async () => {
    if (!exportData) return;
    const shareUrl = buildCopyableShareValue(exportData.share_code);
    await copyTextToClipboard(
      buildCliInitSnippet(shareUrl, username, effectiveCliOs),
    );
    setCopiedKind("cli");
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
    link.download = makeSafeRecipeFilename(recipeName, distroId);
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

  const handlePasteFromClipboardExplicit = async () => {
    setImportError(null);
    setImportSuccessMsg(null);
    if (typeof navigator === "undefined" || !navigator.clipboard?.readText) {
      setImportError(t.recipes.clipboardEmptyError);
      return;
    }
    try {
      const clip = (await navigator.clipboard.readText()).trim();
      if (!clip) {
        setImportError(t.recipes.clipboardEmptyError);
        return;
      }
      setImportText(clip);
      await applyImportPayload(clip);
    } catch {
      setImportError(t.recipes.clipboardEmptyError);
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
    <Modal
      open={true}
      onClose={onClose}
      labelledBy={titleId}
      maxWidthClass="max-w-2xl"
    >
      <div className="w-full max-h-[88vh] flex flex-col rounded-2xl bg-surface-elevated border border-border-subtle shadow-elevated overflow-hidden">
        {/* Header */}
        <div className="px-4 sm:px-5 py-3.5 border-b border-border-subtle flex items-start justify-between gap-3">
          <div className="space-y-1 min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <h2
                id={titleId}
                className="text-[15px] font-semibold text-fg-primary"
              >
                {t.recipes.modalTitle}
              </h2>
              <span className="inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
                <ShieldCheck className="w-3 h-3" />
                {t.recipes.zeroSecretsBadge}
              </span>
            </div>
            <p className="text-xs text-fg-muted leading-relaxed">
              {t.recipes.modalSubtitle}
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={t.recipes.close}
            className="p-1.5 rounded-md text-fg-muted hover:text-fg-primary hover:bg-surface-hover cursor-pointer shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Tabs */}
        <div className="px-4 sm:px-5 pt-2 border-b border-border-subtle flex items-center gap-3 bg-surface-0">
          <button
            type="button"
            onClick={() => setTab("export")}
            className={`inline-flex items-center gap-1.5 px-3 py-2 text-xs font-semibold border-b-2 transition cursor-pointer ${
              tab === "export"
                ? "border-accent-solid text-accent-fg"
                : "border-transparent text-fg-muted hover:text-fg-primary"
            }`}
          >
            <Share2 className="w-3.5 h-3.5" />
            <span>{t.recipes.tabExport}</span>
          </button>

          <button
            type="button"
            onClick={() => setTab("import")}
            className={`inline-flex items-center gap-1.5 px-3 py-2 text-xs font-semibold border-b-2 transition cursor-pointer ${
              tab === "import"
                ? "border-accent-solid text-accent-fg"
                : "border-transparent text-fg-muted hover:text-fg-primary"
            }`}
          >
            <FileUp className="w-3.5 h-3.5" />
            <span>{t.recipes.tabImport}</span>
          </button>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-auto p-4 sm:p-5 space-y-4">
          {tab === "export" ? (
            <>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <div className="space-y-1">
                  <label
                    htmlFor="recipe-name-input"
                    className="block text-xs font-medium text-fg-secondary"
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
                    className="w-full h-9 rounded-lg bg-surface-well border border-border-control px-3 text-xs text-fg-primary placeholder:text-fg-muted/80 select-text"
                  />
                </div>
                <div className="space-y-1">
                  <label
                    htmlFor="recipe-desc-input"
                    className="block text-xs font-medium text-fg-secondary"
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
                    className="w-full h-9 rounded-lg bg-surface-well border border-border-control px-3 text-xs text-fg-primary placeholder:text-fg-muted/80 select-text"
                  />
                </div>
              </div>

              {exportError && (
                <div className="rounded-lg bg-danger-soft border border-danger-border p-3 text-xs text-danger-fg">
                  {exportError}
                </div>
              )}

              <div className="space-y-2">
                <label
                  htmlFor="recipe-share-code"
                  className="block text-xs font-medium text-fg-secondary"
                >
                  {t.recipes.shareCodeLabel}
                </label>
                <div className="flex flex-col sm:flex-row gap-2">
                  <input
                    id="recipe-share-code"
                    type="text"
                    readOnly
                    value={
                      exportData
                        ? buildCopyableShareValue(exportData.share_code)
                        : ""
                    }
                    onFocus={(e) => e.currentTarget.select()}
                    className="flex-1 min-w-0 h-9 rounded-lg bg-surface-well border border-border-subtle px-3 text-xs font-mono text-accent-fg select-text"
                  />
                  <button
                    type="button"
                    disabled={!exportData}
                    onClick={() => void handleCopyLink()}
                    className="h-9 px-3.5 rounded-lg text-xs font-semibold bg-accent-solid hover:bg-accent-hover disabled:opacity-40 text-accent-on inline-flex items-center justify-center gap-1.5 transition cursor-pointer shrink-0"
                  >
                    {copiedKind === "link" ? (
                      <>
                        <Check className="w-3.5 h-3.5" />
                        <span>{t.recipes.copiedShareLink}</span>
                      </>
                    ) : (
                      <>
                        <Copy className="w-3.5 h-3.5" />
                        <span>{t.recipes.copyShareLink}</span>
                      </>
                    )}
                  </button>
                </div>

                <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                  <button
                    type="button"
                    disabled={!exportData}
                    onClick={() => void handleCopyRawCode()}
                    className="h-8 px-2.5 rounded-lg text-xs font-medium bg-surface-2 hover:bg-surface-hover disabled:opacity-40 border border-border-subtle text-fg-secondary inline-flex items-center gap-1.5 transition cursor-pointer"
                  >
                    {copiedKind === "raw" ? (
                      <>
                        <Check className="w-3.5 h-3.5 text-success-fg" />
                        <span>{t.recipes.copiedRawCode}</span>
                      </>
                    ) : (
                      <span>{t.recipes.copyRawCode}</span>
                    )}
                  </button>
                  <button
                    type="button"
                    disabled={!exportData}
                    onClick={() => void handleCopyDeepLink()}
                    className="h-8 px-2.5 rounded-lg text-xs font-medium bg-surface-2 hover:bg-surface-hover disabled:opacity-40 border border-border-subtle text-fg-secondary inline-flex items-center gap-1.5 transition cursor-pointer"
                  >
                    {copiedKind === "deep" ? (
                      <>
                        <Check className="w-3.5 h-3.5 text-success-fg" />
                        <span>{t.recipes.copiedDeepLink}</span>
                      </>
                    ) : (
                      <>
                        <Rocket className="w-3.5 h-3.5 text-accent-fg" />
                        <span>{t.recipes.copyDeepLink}</span>
                      </>
                    )}
                  </button>
                  <button
                    type="button"
                    disabled={!exportData}
                    onClick={() => void handleCopyCli()}
                    className="h-8 px-2.5 rounded-lg text-xs font-medium bg-surface-2 hover:bg-surface-hover disabled:opacity-40 border border-border-subtle text-fg-secondary inline-flex items-center gap-1.5 transition cursor-pointer"
                  >
                    {copiedKind === "cli" ? (
                      <>
                        <Check className="w-3.5 h-3.5 text-success-fg" />
                        <span>{t.recipes.copiedCliCmd}</span>
                      </>
                    ) : (
                      <>
                        <Terminal className="w-3.5 h-3.5 text-fg-muted" />
                        <span>{t.recipes.copyCliCmd}</span>
                      </>
                    )}
                  </button>
                </div>
              </div>

              <div className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-xs font-medium text-fg-secondary font-mono truncate">
                    {makeSafeRecipeFilename(recipeName, distroId)}
                  </span>
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      disabled={!exportData}
                      onClick={() => void handleCopyJson()}
                      className="h-8 px-3 rounded-lg text-xs font-medium bg-surface-2 hover:bg-surface-hover border border-border-subtle disabled:opacity-40 text-fg-primary inline-flex items-center gap-1.5 transition cursor-pointer"
                    >
                      {copiedKind === "json" ? (
                        <>
                          <Check className="w-3.5 h-3.5 text-success-fg" />
                          <span>{t.recipes.copiedJson}</span>
                        </>
                      ) : (
                        <>
                          <Copy className="w-3.5 h-3.5" />
                          <span>{t.recipes.copyJson}</span>
                        </>
                      )}
                    </button>
                    <button
                      type="button"
                      disabled={!exportData}
                      onClick={handleDownloadJson}
                      className="h-8 px-3.5 rounded-lg text-xs font-semibold bg-accent-soft hover:bg-accent-soft-strong disabled:opacity-40 border border-accent-border text-accent-fg inline-flex items-center gap-1.5 transition cursor-pointer"
                    >
                      <Download className="w-3.5 h-3.5" />
                      <span>{t.recipes.downloadJson}</span>
                    </button>
                  </div>
                </div>
                <pre className="max-h-48 overflow-auto rounded-lg bg-surface-well border border-border-subtle p-3 text-[11px] font-mono text-fg-primary leading-relaxed whitespace-pre-wrap select-text">
                  {exportData?.json ?? ""}
                </pre>
              </div>
            </>
          ) : (
            <div className="space-y-4">
              <div className="flex flex-wrap items-center gap-2">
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
                  onClick={() => void handlePasteFromClipboardExplicit()}
                  className="h-9 px-3.5 rounded-lg text-xs font-semibold bg-accent-soft hover:bg-accent-soft-strong border border-accent-border text-accent-fg inline-flex items-center gap-2 transition cursor-pointer"
                >
                  <ClipboardPaste className="w-4 h-4" />
                  <span>{t.recipes.pasteClipboardBtn}</span>
                </button>
                <button
                  type="button"
                  disabled={importing}
                  onClick={() => fileInputRef.current?.click()}
                  className="h-9 px-3.5 rounded-lg text-xs font-medium bg-surface-2 hover:bg-surface-hover border border-border-control text-fg-primary inline-flex items-center gap-2 transition cursor-pointer"
                >
                  <FileUp className="w-4 h-4 text-accent-fg" />
                  <span>{t.recipes.uploadFileBtn}</span>
                </button>
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor="recipe-import-textarea"
                  className="block text-xs font-medium text-fg-secondary"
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
                  className="w-full rounded-lg bg-surface-well border border-border-control p-3 text-xs font-mono text-fg-primary select-text"
                />
              </div>

              {importError && (
                <div className="rounded-lg bg-danger-soft border border-danger-border p-3 text-xs text-danger-fg">
                  {importError}
                </div>
              )}

              {importSuccessMsg && (
                <div className="rounded-lg bg-success-soft border border-success-border p-3 flex flex-col sm:flex-row sm:items-center justify-between gap-3 text-xs text-success-fg">
                  <div className="flex items-start gap-2">
                    <CheckCircle2 className="w-4 h-4 shrink-0 mt-0.5" />
                    <span>{importSuccessMsg}</span>
                  </div>
                  {isTauri && [...plainPassword].length < 4 && (
                    <button
                      type="button"
                      onClick={() => {
                        jumpToField("account", "gfl-input-password");
                        onClose();
                      }}
                      className="h-8 px-3 rounded-lg bg-accent-solid hover:bg-accent-hover text-accent-on font-semibold inline-flex items-center gap-1 shrink-0 cursor-pointer"
                    >
                      <span>{t.recipes.jumpToPasswordBtn}</span>
                      <ArrowRight className="w-3.5 h-3.5" />
                    </button>
                  )}
                </div>
              )}

              <div className="flex justify-end">
                <button
                  type="button"
                  disabled={importing || !importText.trim()}
                  onClick={() => void applyImportPayload(importText)}
                  className="h-9 px-4 rounded-lg text-xs font-semibold bg-accent-solid hover:bg-accent-hover disabled:opacity-40 text-accent-on inline-flex items-center gap-1.5 transition cursor-pointer"
                >
                  <CheckCircle2 className="w-4 h-4" />
                  <span>
                    {importing ? t.recipes.applying : t.recipes.applyBtn}
                  </span>
                </button>
              </div>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="px-4 sm:px-5 py-2.5 border-t border-border-subtle flex justify-end bg-surface-elevated">
          <button
            type="button"
            onClick={onClose}
            className="h-8 px-4 rounded-lg text-xs font-medium bg-surface-2 hover:bg-surface-hover border border-border-control text-fg-primary cursor-pointer"
          >
            {t.recipes.close}
          </button>
        </div>
      </div>
    </Modal>
  );
}
