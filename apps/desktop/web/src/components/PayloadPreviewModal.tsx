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
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";
import { TabPanel, Tabs, type TabItem } from "./ui/Tabs";

export function PayloadPreviewModal({ onClose }: { onClose: () => void }) {
  const { isTauri, t } = useEnvironment();
  const { buildPreviewIntent, jumpToField } = useIntentConfig();
  const titleId = useId();
  const [tab, setTab] = useState<"manifest" | "grub" | "files">("manifest");
  const [data, setData] = useState<PayloadPreview | null>(null);
  const [usedPlaceholder, setUsedPlaceholder] = useState(false);
  const [error, setError] = useState<string | null>(null);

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
        setUsedPlaceholder(isTauri && usedPlaceholderPassword);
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
  }, [buildPreviewIntent, isTauri]);

  const modalTitle = isTauri
    ? t.preview.title
    : t.v05.webHandoff.webPreviewTitle;
  const modalSubtitle = isTauri
    ? t.preview.subtitle
    : t.v05.webHandoff.webPreviewSubtitle;

  const tabItems: TabItem[] = [
    {
      value: "manifest",
      label: (
        <>
          <FileCode2 className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span>
            {isTauri
              ? t.preview.tabManifest
              : t.v05.webHandoff.webPreviewTabRecipe}
          </span>
        </>
      ),
      badge: data ? (
        <span className="hidden sm:inline text-[11px] font-mono text-fg-muted">
          ({data.primary_manifest_path})
        </span>
      ) : undefined,
    },
    ...(isTauri
      ? [
          {
            value: "grub",
            label: (
              <>
                <TerminalSquare
                  className="w-3.5 h-3.5 shrink-0"
                  aria-hidden="true"
                />
                <span>{t.preview.tabGrub}</span>
              </>
            ),
          },
        ]
      : []),
    {
      value: "files",
      label: (
        <>
          <FolderTree className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span>{t.preview.tabFiles}</span>
        </>
      ),
    },
  ];

  const effectiveTab = !isTauri && tab === "grub" ? "manifest" : tab;

  return (
    <Modal
      open={true}
      onClose={onClose}
      labelledBy={titleId}
      srTitle={modalTitle}
      maxWidthClass="max-w-4xl"
    >
      <div className="w-full max-h-[88vh] flex flex-col rounded-xl bg-surface-elevated border border-border-control/70 shadow-2xl overflow-hidden">
        <div className="px-4 sm:px-5 py-3.5 border-b border-border-subtle flex items-start justify-between gap-3">
          <div className="min-w-0">
            <h2
              id={titleId}
              className="text-[15px] font-semibold text-fg-primary"
            >
              {modalTitle}
            </h2>
            <p className="text-xs text-fg-muted mt-0.5">{modalSubtitle}</p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={t.preview.close}
            className="gfl-touch-target p-1.5 rounded-md text-fg-muted hover:text-fg-primary hover:bg-surface-hover cursor-pointer shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Desktop-only placeholder password reminder (never shown in Web zero-secret mode) */}
        {isTauri && usedPlaceholder && !error && (
          <div className="px-4 sm:px-5 py-2 bg-amber-500/[0.09] border-b border-amber-500/30 flex flex-wrap items-center justify-between gap-2 text-xs text-amber-200">
            <span className="inline-flex items-start gap-1.5">
              <AlertTriangle className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
              <span>{t.previewExtras.unsetPasswordBanner}</span>
            </span>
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
          </div>
        )}

        <div className="p-3 sm:p-4 bg-surface-0 border-b border-border-subtle overflow-x-auto">
          <Tabs
            value={effectiveTab}
            onValueChange={(v) =>
              setTab(v as "manifest" | "grub" | "files")
            }
            ariaLabel={modalTitle}
            items={tabItems}
          >
            <div className="mt-3 max-h-[55vh] overflow-auto rounded-lg bg-surface-well border border-border-subtle p-3.5 sm:p-4 font-mono text-xs">
              {error ? (
                <pre className="text-rose-300 whitespace-pre-wrap break-words">
                  {error}
                </pre>
              ) : !data ? (
                <div className="text-fg-muted">{t.preview.rendering}</div>
              ) : (
                <>
                  <TabPanel value="manifest">
                    <pre className="text-fg-primary whitespace-pre-wrap break-all sm:break-words leading-relaxed">
                      {data.primary_manifest_preview}
                    </pre>
                  </TabPanel>
                  {isTauri && (
                    <TabPanel value="grub">
                      <pre className="text-fg-primary whitespace-pre-wrap break-words leading-relaxed">
                        {data.grub_cfg_preview}
                      </pre>
                    </TabPanel>
                  )}
                  <TabPanel value="files">
                    <ul className="space-y-1.5 text-fg-primary">
                      {data.overlay_paths.map((p) => (
                        <li
                          key={p}
                          className="px-3 py-1.5 rounded-md bg-surface-2 border border-border-subtle break-all"
                        >
                          [{data.volume_label}]/
                          <span className="text-emerald-300">{p}</span>
                        </li>
                      ))}
                    </ul>
                  </TabPanel>
                </>
              )}
            </div>
          </Tabs>
        </div>

        <div className="px-4 sm:px-5 py-2.5 border-t border-border-subtle flex justify-end bg-surface-elevated">
          <Button variant="secondary" size="sm" onClick={onClose}>
            {t.preview.close}
          </Button>
        </div>
      </div>
    </Modal>
  );
}
