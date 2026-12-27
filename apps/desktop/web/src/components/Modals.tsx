import { useEffect, useId, useState } from "react";
import { AlertTriangle, Check, Copy, Trash2, X } from "lucide-react";
import { gflApi } from "../lib/ipc";
import { buildDesktopPreviewModel } from "../lib/personalization";
import { useAppStore } from "../store/appStore";
import type { PayloadPreview, PhysicalDisk } from "../types/gfl";
import { DesktopPreviewCard } from "./DesktopPreviewCard";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";

function formatDiskLine(disk: PhysicalDisk): string {
  const gib = (disk.size_bytes / (1024 ** 3)).toFixed(1);
  const vols = (disk.volumes ?? [])
    .map((v) => `${v.mount_point.replace(/\\+$/, "")} ${v.label ?? ""} (${v.fs_type ?? ""})`.trim())
    .join(", ");
  return `${disk.model} · ${gib} GiB${vols ? ` · ${vols}` : ""}`;
}

export function EraseConfirmModal({
  open,
  disk,
  requireWipePhrase,
  onClose,
  onConfirm,
}: {
  open: boolean;
  disk: PhysicalDisk | null;
  requireWipePhrase: boolean;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const t = useAppStore((s) => s.t);
  const titleId = useId();
  const descId = useId();
  const [phrase, setPhrase] = useState("");

  useEffect(() => {
    if (!open) setPhrase("");
  }, [open]);

  const ready = !requireWipePhrase || phrase.trim().toUpperCase() === "WIPE";

  return (
    <Modal
      open={open}
      onClose={onClose}
      labelledBy={titleId}
      describedBy={descId}
      srTitle={t.modals.eraseTitle}
    >
      <div className="rounded-2xl bg-surface-2 border border-danger-border shadow-elevated p-5 space-y-4">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2 text-danger-fg">
            <AlertTriangle className="w-5 h-5 shrink-0" aria-hidden="true" />
            <h2 id={titleId} className="font-semibold text-base text-fg-primary">
              {t.modals.eraseTitle}
            </h2>
          </div>
          <button
            type="button"
            aria-label={t.modals.close}
            onClick={onClose}
            className="p-1 rounded-lg hover:bg-surface-hover cursor-pointer"
          >
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        <p id={descId} className="text-xs text-fg-secondary leading-relaxed">
          {t.modals.eraseWarning}
        </p>

        {disk && (
          <div className="p-3 rounded-lg bg-danger-soft border border-danger-border text-xs font-mono text-fg-primary">
            {formatDiskLine(disk)}
          </div>
        )}

        {requireWipePhrase && (
          <div className="space-y-1.5">
            <p className="text-xs text-danger-fg font-medium">{t.modals.wipeExtra}</p>
            <input
              type="text"
              aria-label={t.modals.typeWipePlaceholder}
              placeholder={t.modals.typeWipePlaceholder}
              value={phrase}
              onChange={(e) => setPhrase(e.target.value)}
              className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-danger-border text-sm font-mono text-fg-primary"
            />
          </div>
        )}

        <div className="flex justify-end gap-2 pt-2">
          <Button variant="secondary" onClick={onClose}>
            {t.modals.cancel}
          </Button>
          <Button variant="danger" disabled={!ready} onClick={onConfirm}>
            {t.modals.confirmErase}
          </Button>
        </div>
      </div>
    </Modal>
  );
}

export function ToolsModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const t = useAppStore((s) => s.t);
  const usbDisks = useAppStore((s) => s.usbDisks);
  const isoCache = useAppStore((s) => s.isoCache);
  const offlineCache = useAppStore((s) => s.offlineCache);
  const restoringUsb = useAppStore((s) => s.restoringUsb);
  const restoreError = useAppStore((s) => s.restoreError);
  const restoreResult = useAppStore((s) => s.restoreResult);
  const restoreUsb = useAppStore((s) => s.restoreUsb);
  const deleteCachedIso = useAppStore((s) => s.deleteCachedIso);
  const clearOfflineCache = useAppStore((s) => s.clearOfflineCache);
  const refreshCaches = useAppStore((s) => s.refreshCaches);
  const buildPreviewIntent = useAppStore((s) => s.buildPreviewIntent);

  const titleId = useId();
  const [diskId, setDiskId] = useState("");
  const [label, setLabel] = useState("USB_DRIVE");
  const [confirmRestoreOpen, setConfirmRestoreOpen] = useState(false);
  const [cacheErr, setCacheErr] = useState<string | null>(null);
  const [diagMsg, setDiagMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!open) {
      setConfirmRestoreOpen(false);
      return;
    }
    void refreshCaches();
    setDiskId((cur) =>
      usbDisks.some((d) => d.disk_id === cur) ? cur : (usbDisks[0]?.disk_id ?? ""),
    );
  }, [open, usbDisks, refreshCaches]);

  const selectedRestoreDisk = usbDisks.find((d) => d.disk_id === diskId) ?? null;

  return (
    <Modal
      open={open}
      onClose={onClose}
      lockClose={restoringUsb}
      labelledBy={titleId}
      srTitle={t.modals.toolsTitle}
      maxWidthClass="max-w-lg"
    >
      <div className="rounded-2xl bg-surface-2 border border-border-subtle shadow-elevated p-5 space-y-4">
        <div className="flex items-center justify-between gap-2">
          <h2 id={titleId} className="font-semibold text-base">
            {t.modals.toolsTitle}
          </h2>
          <button
            type="button"
            disabled={restoringUsb}
            aria-label={t.modals.close}
            onClick={onClose}
            className="p-1 rounded-lg hover:bg-surface-hover cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
          >
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        {/* Restore USB */}
        <section className="p-3.5 rounded-xl bg-surface-1 border border-border-subtle space-y-2.5">
          <h3 className="text-xs font-semibold">{t.modals.restoreTitle}</h3>
          <p className="text-xs text-fg-secondary">{t.modals.restoreDesc}</p>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <select
              aria-label={t.flash.usbTargetTitle}
              value={diskId}
              onChange={(e) => {
                setDiskId(e.target.value);
                setConfirmRestoreOpen(false);
              }}
              className="h-9 px-2.5 rounded-lg bg-surface-2 border border-border-control text-xs"
            >
              {usbDisks.map((d) => (
                <option key={d.disk_id} value={d.disk_id}>
                  {formatDiskLine(d)}
                </option>
              ))}
            </select>
            <input
              type="text"
              aria-label={t.modals.restoreLabel}
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              className="h-9 px-2.5 rounded-lg bg-surface-2 border border-border-control text-xs font-mono"
            />
          </div>
          {confirmRestoreOpen && selectedRestoreDisk ? (
            <div className="p-3 rounded-lg bg-danger-soft border border-danger-border space-y-2">
              <div className="text-xs font-semibold text-danger-fg flex items-center gap-1.5">
                <AlertTriangle className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                {t.modals.restoreConfirmTitle}
              </div>
              <p className="text-xs text-fg-secondary">{t.modals.restoreConfirmWarning}</p>
              <div className="p-2 rounded bg-surface-1 border border-danger-border text-xs font-mono text-fg-primary">
                {formatDiskLine(selectedRestoreDisk)}
              </div>
              <div className="flex justify-end gap-2">
                <Button variant="secondary" size="sm" onClick={() => setConfirmRestoreOpen(false)}>
                  {t.modals.cancel}
                </Button>
                <Button
                  variant="danger"
                  size="sm"
                  loading={restoringUsb}
                  onClick={() => {
                    setConfirmRestoreOpen(false);
                    void restoreUsb(diskId, label);
                  }}
                >
                  {t.modals.restoreConfirmBtn}
                </Button>
              </div>
            </div>
          ) : (
            <Button
              variant="danger"
              size="sm"
              loading={restoringUsb}
              disabled={!selectedRestoreDisk}
              onClick={() => setConfirmRestoreOpen(true)}
            >
              {t.modals.restoreBtn}
            </Button>
          )}
          {restoreError && <p className="text-xs text-danger-fg">{restoreError}</p>}
          {restoreResult && (
            <p className="text-xs text-success-fg">
              {restoreResult.disk_id} · {restoreResult.filesystem} ({restoreResult.volume_label})
            </p>
          )}
        </section>

        {/* ISO & Offline Cache */}
        <section className="p-3.5 rounded-xl bg-surface-1 border border-border-subtle space-y-2">
          <div className="flex items-center justify-between text-xs font-semibold">
            <span>{t.modals.isoCacheTitle}</span>
            <span className="font-mono text-fg-secondary">
              {((isoCache?.total_bytes ?? 0) / (1024 ** 3)).toFixed(2)} GiB
            </span>
          </div>
          {(isoCache?.entries ?? []).map((entry) => (
            <div key={entry.filename} className="flex items-center justify-between gap-2 text-xs">
              <span className="font-mono truncate">{entry.filename}</span>
              <Button
                variant="ghost"
                size="sm"
                leftIcon={<Trash2 className="w-3.5 h-3.5" aria-hidden="true" />}
                onClick={async () => {
                  setCacheErr(null);
                  try {
                    await deleteCachedIso(entry.filename);
                  } catch (e) {
                    setCacheErr(e instanceof Error ? e.message : String(e));
                  }
                }}
              >
                {t.modals.deleteBtn}
              </Button>
            </div>
          ))}
          <div className="flex items-center justify-between pt-2 border-t border-border-subtle text-xs">
            <span>
              {t.modals.offlineCacheTitle}:{" "}
              <strong className="font-mono">
                {((offlineCache?.total_bytes ?? 0) / (1024 ** 2)).toFixed(1)} MiB
              </strong>
            </span>
            <Button
              variant="secondary"
              size="sm"
              onClick={async () => {
                setCacheErr(null);
                try {
                  await clearOfflineCache();
                } catch (e) {
                  setCacheErr(e instanceof Error ? e.message : String(e));
                }
              }}
            >
              {t.modals.clearCache}
            </Button>
          </div>
          {cacheErr && <p className="text-xs text-danger-fg">{cacheErr}</p>}
        </section>

        {/* Redacted Diagnostics */}
        <section className="p-3.5 rounded-xl bg-surface-1 border border-border-subtle flex items-center justify-between gap-2">
          <div>
            <h3 className="text-xs font-semibold">{t.modals.diagTitle}</h3>
            {diagMsg && <p className="text-xs text-fg-secondary mt-0.5">{diagMsg}</p>}
          </div>
          <Button
            variant="secondary"
            size="sm"
            onClick={async () => {
              setDiagMsg(null);
              try {
                const dest = await gflApi.pickSavePath("goforlinux-diagnostics.json", "json");
                if (!dest) return;
                const res = await gflApi.exportDiagnosticBundle(dest, buildPreviewIntent());
                setDiagMsg(`${t.modals.diagSaved} (${res.bytes_written} B)`);
              } catch (e) {
                setDiagMsg(e instanceof Error ? e.message : String(e));
              }
            }}
          >
            {t.modals.exportDiag}
          </Button>
        </section>
      </div>
    </Modal>
  );
}

export function RecipeModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const t = useAppStore((s) => s.t);
  const buildPreviewIntent = useAppStore((s) => s.buildPreviewIntent);
  const importRecipeText = useAppStore((s) => s.importRecipeText);
  const titleId = useId();
  const [input, setInput] = useState("");
  const [status, setStatus] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  return (
    <Modal open={open} onClose={onClose} labelledBy={titleId} srTitle={t.modals.recipeTitle}>
      <div className="rounded-2xl bg-surface-2 border border-border-subtle shadow-elevated p-5 space-y-4">
        <div className="flex items-center justify-between">
          <h2 id={titleId} className="font-semibold text-base">
            {t.modals.recipeTitle}
          </h2>
          <button type="button" aria-label={t.modals.close} onClick={onClose} className="p-1 rounded-lg hover:bg-surface-hover cursor-pointer">
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        <Button
          variant="primary"
          size="sm"
          leftIcon={copied ? <Check className="w-3.5 h-3.5" aria-hidden="true" /> : <Copy className="w-3.5 h-3.5" aria-hidden="true" />}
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

        <textarea
          rows={4}
          aria-label={t.modals.recipeImportPlaceholder}
          placeholder={t.modals.recipeImportPlaceholder}
          value={input}
          onChange={(e) => setInput(e.target.value)}
          className="w-full p-2.5 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
        />
        {status && <p className="text-xs text-fg-secondary">{status}</p>}
        <div className="flex justify-end gap-2">
          <Button variant="secondary" onClick={onClose}>
            {t.modals.close}
          </Button>
          <Button
            variant="primary"
            disabled={!input.trim()}
            onClick={async () => {
              try {
                const rec = await importRecipeText(input);
                setStatus(`Applied: ${rec.name ?? rec.distro_id}`);
                setInput("");
              } catch (e) {
                setStatus(e instanceof Error ? e.message : String(e));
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

export function PreviewModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const buildPreviewIntent = useAppStore((s) => s.buildPreviewIntent);
  const experience = useAppStore((s) => s.experience);
  const software = useAppStore((s) => s.software);
  const username = useAppStore((s) => s.username);
  const hostname = useAppStore((s) => s.hostname);
  const wifi = useAppStore((s) => s.wifi);
  const titleId = useId();
  const [preview, setPreview] = useState<PayloadPreview | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const previewModel = buildDesktopPreviewModel({
    experience,
    curatedIds: software.curated_ids,
    username,
    hostname,
    wifi: wifi ? { ssid: wifi.ssid, security: wifi.security } : null,
  });

  useEffect(() => {
    if (!open) return;
    setErr(null);
    void gflApi
      .previewPayload(buildPreviewIntent())
      .then(setPreview)
      .catch((e) => setErr(e instanceof Error ? e.message : String(e)));
  }, [open, buildPreviewIntent]);

  return (
    <Modal open={open} onClose={onClose} labelledBy={titleId} srTitle={t.modals.previewTitle} maxWidthClass="max-w-2xl">
      <div className="rounded-2xl bg-surface-2 border border-border-subtle shadow-elevated p-5 space-y-3">
        <div className="flex items-center justify-between">
          <h2 id={titleId} className="font-semibold text-base">
            {t.modals.previewTitle}
          </h2>
          <button type="button" aria-label={t.modals.close} onClick={onClose} className="p-1 rounded-lg hover:bg-surface-hover cursor-pointer">
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>
        <DesktopPreviewCard model={previewModel} uiLang={uiLang} />
        {err && <p className="text-xs text-danger-fg">{err}</p>}
        {preview && (
          <div className="space-y-3">
            <div className="text-xs text-fg-secondary font-mono">
              {preview.adapter_id} · {preview.volume_label} ({preview.overlay_paths.length} files)
            </div>
            <pre className="p-3 rounded-lg bg-surface-1 border border-border-subtle text-[11px] font-mono overflow-x-auto max-h-48">
              {preview.grub_cfg_preview}
            </pre>
            <pre className="p-3 rounded-lg bg-surface-1 border border-border-subtle text-[11px] font-mono overflow-x-auto max-h-60">
              {preview.primary_manifest_preview}
            </pre>
          </div>
        )}
      </div>
    </Modal>
  );
}
