import { useEffect, useId, useState } from "react";
import { FileCode2, FolderTree, TerminalSquare, X } from "lucide-react";
import { gflApi } from "../lib/ipc";
import { useWizard } from "../state/wizardStore";
import type { PayloadPreview } from "../types/gfl";

export function PayloadPreviewModal({ onClose }: { onClose: () => void }) {
  const { t, buildMaterializedIntent } = useWizard();
  const titleId = useId();
  const [tab, setTab] = useState<"manifest" | "grub" | "files">("manifest");
  const [data, setData] = useState<PayloadPreview | null>(null);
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
        const intent = await buildMaterializedIntent();
        const res = await gflApi.previewPayload(intent);
        if (active) setData(res);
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
  }, [buildMaterializedIntent]);

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      className="fixed inset-0 z-50 bg-slate-950/85 backdrop-blur-sm flex items-center justify-center p-4"
    >
      <div className="max-w-4xl w-full max-h-[85vh] flex flex-col rounded-2xl bg-slate-900 border border-slate-700 shadow-2xl overflow-hidden">
        <div className="px-5 py-4 border-b border-slate-800 flex items-start justify-between gap-4">
          <div>
            <h2 id={titleId} className="text-base font-bold text-white">
              {t.preview.title}
            </h2>
            <p className="text-xs text-slate-400 mt-0.5">{t.preview.subtitle}</p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={t.preview.close}
            className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-slate-800 cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="px-5 pt-3 border-b border-slate-800 flex items-center gap-2 bg-slate-950/40">
          <button
            type="button"
            onClick={() => setTab("manifest")}
            className={`inline-flex items-center gap-1.5 px-3 py-2 text-xs font-medium border-b-2 transition cursor-pointer ${
              tab === "manifest"
                ? "border-emerald-400 text-emerald-300"
                : "border-transparent text-slate-400 hover:text-slate-200"
            }`}
          >
            <FileCode2 className="w-3.5 h-3.5" />
            {t.preview.tabManifest}
            {data && (
              <span className="text-[10px] font-mono text-slate-500">
                ({data.primary_manifest_path})
              </span>
            )}
          </button>

          <button
            type="button"
            onClick={() => setTab("grub")}
            className={`inline-flex items-center gap-1.5 px-3 py-2 text-xs font-medium border-b-2 transition cursor-pointer ${
              tab === "grub"
                ? "border-cyan-400 text-cyan-300"
                : "border-transparent text-slate-400 hover:text-slate-200"
            }`}
          >
            <TerminalSquare className="w-3.5 h-3.5" />
            {t.preview.tabGrub}
          </button>

          <button
            type="button"
            onClick={() => setTab("files")}
            className={`inline-flex items-center gap-1.5 px-3 py-2 text-xs font-medium border-b-2 transition cursor-pointer ${
              tab === "files"
                ? "border-purple-400 text-purple-300"
                : "border-transparent text-slate-400 hover:text-slate-200"
            }`}
          >
            <FolderTree className="w-3.5 h-3.5" />
            {t.preview.tabFiles}
          </button>
        </div>

        <div className="flex-1 overflow-auto p-5 bg-slate-950 font-mono text-xs">
          {error ? (
            <pre className="text-rose-400 whitespace-pre-wrap">{error}</pre>
          ) : !data ? (
            <div className="text-slate-400">{t.preview.rendering}</div>
          ) : tab === "manifest" ? (
            <pre className="text-emerald-200/90 whitespace-pre-wrap leading-relaxed">
              {data.primary_manifest_preview}
            </pre>
          ) : tab === "grub" ? (
            <pre className="text-cyan-200/90 whitespace-pre-wrap leading-relaxed">
              {data.grub_cfg_preview}
            </pre>
          ) : (
            <ul className="space-y-1.5 text-slate-200">
              {data.overlay_paths.map((p) => (
                <li
                  key={p}
                  className="px-3 py-1.5 rounded-lg bg-slate-900 border border-slate-800"
                >
                  [{data.volume_label}]/<span className="text-emerald-300">{p}</span>
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="px-5 py-3 border-t border-slate-800 flex justify-end bg-slate-900">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded-lg text-xs font-semibold bg-slate-800 hover:bg-slate-700 text-slate-100 cursor-pointer"
          >
            {t.preview.close}
          </button>
        </div>
      </div>
    </div>
  );
}
