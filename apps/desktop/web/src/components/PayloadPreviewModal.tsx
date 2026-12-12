import { useEffect, useId, useState } from "react";
import {
  AlertTriangle,
  FileCode2,
  FolderTree,
  TerminalSquare,
  X,
} from "lucide-react";
import { gflApi } from "../lib/ipc";
import {
  PREVIEW_UNSET_PASSWORD_SENTINEL,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import type { PayloadPreview } from "../types/gfl";

export function PayloadPreviewModal({ onClose }: { onClose: () => void }) {
  const { isTauri, t } = useEnvironment();
  const { buildPreviewIntent, jumpToField } = useIntentConfig();
  const titleId = useId();
  const [tab, setTab] = useState<"manifest" | "grub" | "files">("manifest");
  const [data, setData] = useState<PayloadPreview | null>(null);
  const [usedPlaceholder, setUsedPlaceholder] = useState(false);
  const [error, setError] = useState<string | null>(null);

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
    let active = true;
    setError(null);
    (async () => {
      try {
        const { intent, usedPlaceholderPassword } = await buildPreviewIntent();
        const res = await gflApi.previewPayload(intent);
        if (!active) return;
        const sanitizedManifest = usedPlaceholderPassword
          ? res.primary_manifest_preview
              .split(PREVIEW_UNSET_PASSWORD_SENTINEL)
              .join("<PASSWORD_NOT_SET_YET>")
          : res.primary_manifest_preview;
        setUsedPlaceholder(usedPlaceholderPassword);
        setData({
          ...res,
          primary_manifest_preview: sanitizedManifest,
        });
      } catch (err: unknown) {
        if (!active) return;
        if (Array.isArray(err)) {
          setError(
            err
              .map(
                (e: { field?: string; reason?: string }) =>
                  `${e.field ?? "field"}: ${e.reason ?? ""}`,
              )
              .join("\n"),
          );
        } else {
          setError(err instanceof Error ? err.message : String(err));
        }
      }
    })();
    return () => {
      active = false;
    };
  }, [buildPreviewIntent]);

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      className="fixed inset-0 z-50 bg-black/80 backdrop-blur-xs flex items-center justify-center p-3 sm:p-4"
    >
      <div className="max-w-4xl w-full max-h-[88vh] flex flex-col rounded-xl bg-surface-elevated border border-white/[0.12] shadow-2xl overflow-hidden">
        <div className="px-4 sm:px-5 py-3.5 border-b border-white/[0.07] flex items-start justify-between gap-3">
          <div className="min-w-0">
            <h2 id={titleId} className="text-[15px] font-semibold text-zinc-100">
              {t.preview.title}
            </h2>
            <p className="text-xs text-zinc-400 mt-0.5">{t.preview.subtitle}</p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={t.preview.close}
            className="p-1.5 rounded-md text-zinc-400 hover:text-zinc-100 hover:bg-white/[0.06] cursor-pointer shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {usedPlaceholder && !error && (
          <div className="px-4 sm:px-5 py-2 bg-amber-500/[0.08] border-b border-amber-500/25 flex flex-wrap items-center justify-between gap-2 text-xs text-amber-200">
            <span className="inline-flex items-start gap-1.5">
              <AlertTriangle className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
              <span>{t.previewExtras.unsetPasswordBanner}</span>
            </span>
            {isTauri && (
              <button
                type="button"
                onClick={() => {
                  onClose();
                  jumpToField("account", "gfl-input-password");
                }}
                className="font-semibold text-emerald-300 hover:text-emerald-200 underline cursor-pointer shrink-0"
              >
                {t.flashExtras.readinessFixAction}
              </button>
            )}
          </div>
        )}

        <div className="px-3 sm:px-5 pt-2 border-b border-white/[0.07] flex items-center gap-1 sm:gap-2 bg-surface-0 overflow-x-auto whitespace-nowrap">
          <button
            type="button"
            onClick={() => setTab("manifest")}
            className={`inline-flex items-center gap-1.5 px-2.5 sm:px-3 py-2 text-xs font-medium border-b-2 transition cursor-pointer shrink-0 ${
              tab === "manifest"
                ? "border-emerald-400 text-emerald-300"
                : "border-transparent text-zinc-400 hover:text-zinc-200"
            }`}
          >
            <FileCode2 className="w-3.5 h-3.5 shrink-0" />
            <span>{t.preview.tabManifest}</span>
            {data && (
              <span className="hidden sm:inline text-[11px] font-mono text-zinc-500">
                ({data.primary_manifest_path})
              </span>
            )}
          </button>

          <button
            type="button"
            onClick={() => setTab("grub")}
            className={`inline-flex items-center gap-1.5 px-2.5 sm:px-3 py-2 text-xs font-medium border-b-2 transition cursor-pointer shrink-0 ${
              tab === "grub"
                ? "border-emerald-400 text-emerald-300"
                : "border-transparent text-zinc-400 hover:text-zinc-200"
            }`}
          >
            <TerminalSquare className="w-3.5 h-3.5 shrink-0" />
            <span>{t.preview.tabGrub}</span>
          </button>

          <button
            type="button"
            onClick={() => setTab("files")}
            className={`inline-flex items-center gap-1.5 px-2.5 sm:px-3 py-2 text-xs font-medium border-b-2 transition cursor-pointer shrink-0 ${
              tab === "files"
                ? "border-emerald-400 text-emerald-300"
                : "border-transparent text-zinc-400 hover:text-zinc-200"
            }`}
          >
            <FolderTree className="w-3.5 h-3.5 shrink-0" />
            <span>{t.preview.tabFiles}</span>
          </button>
        </div>

        <div className="flex-1 overflow-auto p-3.5 sm:p-4 bg-surface-3 font-mono text-xs select-text">
          {error ? (
            <pre className="text-rose-400 whitespace-pre-wrap break-words">
              {error}
            </pre>
          ) : !data ? (
            <div className="text-zinc-400">{t.preview.rendering}</div>
          ) : tab === "manifest" ? (
            <pre className="text-zinc-200 whitespace-pre-wrap break-all sm:break-words leading-relaxed">
              {data.primary_manifest_preview}
            </pre>
          ) : tab === "grub" ? (
            <pre className="text-zinc-200 whitespace-pre-wrap break-words leading-relaxed">
              {data.grub_cfg_preview}
            </pre>
          ) : (
            <ul className="space-y-1.5 text-zinc-200">
              {data.overlay_paths.map((p) => (
                <li
                  key={p}
                  className="px-3 py-1.5 rounded-md bg-surface-2 border border-white/[0.07] break-all"
                >
                  [{data.volume_label}]/
                  <span className="text-emerald-300">{p}</span>
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="px-4 sm:px-5 py-2.5 border-t border-white/[0.07] flex justify-end bg-surface-elevated">
          <button
            type="button"
            onClick={onClose}
            className="h-8 px-4 rounded-md text-xs font-medium bg-surface-2 hover:bg-[#22262e] border border-white/[0.09] text-zinc-100 cursor-pointer"
          >
            {t.preview.close}
          </button>
        </div>
      </div>
    </div>
  );
}
