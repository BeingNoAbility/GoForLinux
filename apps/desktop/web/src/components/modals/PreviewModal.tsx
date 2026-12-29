import { useEffect, useId, useMemo, useState } from "react";
import { Check, Copy, Lock, X } from "lucide-react";
import { gflApi } from "../../lib/ipc";
import { buildDesktopPreviewModel } from "../../lib/personalization";
import { useAppStore } from "../../store/appStore";
import type { PayloadPreview } from "../../types/gfl";
import { DesktopPreviewCard } from "../DesktopPreviewCard";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

type AuditTab = "grub" | "manifest" | "meta";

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
  const [tab, setTab] = useState<AuditTab>("grub");
  const [preview, setPreview] = useState<PayloadPreview | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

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
    setCopied(false);
    void gflApi
      .previewPayload(buildPreviewIntent())
      .then(setPreview)
      .catch((e) => setErr(e instanceof Error ? e.message : String(e)));
  }, [open, buildPreviewIntent]);

  const redactedMetaJson = useMemo(() => {
    if (!preview) return "";
    const intent = buildPreviewIntent();
    return JSON.stringify(
      {
        adapter_id: preview.adapter_id,
        distro_id: preview.distro_id,
        volume_label: preview.volume_label,
        primary_manifest_path: preview.primary_manifest_path,
        overlay_paths: preview.overlay_paths,
        target: intent.target,
        identity: {
          display_name: intent.identity.display_name,
          username: intent.identity.username,
          hostname: intent.identity.hostname,
          auto_login: intent.identity.auto_login,
          password_sha512: "[REDACTED — YESCRYPT HASH]",
          enable_ssh_server: Boolean(intent.identity.enable_ssh_server),
          ssh_authorized_keys_count: intent.identity.ssh_authorized_keys?.length ?? 0,
        },
        network: {
          wifi: intent.network.wifi
            ? {
                ssid: intent.network.wifi.ssid,
                security: intent.network.wifi.security ?? "wpa_psk",
                psk: intent.network.wifi.psk ? "[SEALED IN secrets.age]" : null,
              }
            : null,
          proxy: {
            mode: intent.network.proxy.mode,
            apply_to_target: intent.network.proxy.apply_to_target,
            credentials: "[SEALED IN secrets.age]",
          },
        },
        output: {
          mode: intent.output.mode,
          bundle_offline_packages: Boolean(intent.output.bundle_offline_packages),
          togo_shared_exfat_gib: intent.output.togo_shared_exfat_gib ?? null,
        },
      },
      null,
      2,
    );
  }, [preview, buildPreviewIntent]);

  const activeSource = !preview
    ? ""
    : tab === "grub"
      ? preview.grub_cfg_preview
      : tab === "manifest"
        ? preview.primary_manifest_preview
        : redactedMetaJson;

  return (
    <Modal
      open={open}
      onClose={onClose}
      labelledBy={titleId}
      srTitle={t.modals.previewTitle}
      maxWidthClass="max-w-2xl"
    >
      <div className="rounded-2xl bg-surface-2 border border-border-subtle shadow-elevated p-5 space-y-3.5">
        <div className="flex items-center justify-between">
          <h2 id={titleId} className="font-semibold text-base">
            {t.modals.previewTitle}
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

        {/* Hide duplicate visual monitor on lg+ (LivePreviewDock visible) and narrow mobile (< sm) */}
        <div className="hidden sm:block lg:hidden">
          <DesktopPreviewCard model={previewModel} compact uiLang={uiLang} />
        </div>

        <div className="p-2.5 rounded-lg bg-success-soft border border-success-border text-xs text-success-fg flex items-start gap-2">
          <Lock className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
          <span>{t.modals.previewZeroSecretsNote}</span>
        </div>

        {err && <p className="text-xs text-danger-fg">{err}</p>}

        {preview && (
          <div className="space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="inline-flex rounded-lg border border-border-control bg-surface-1 p-0.5 text-xs">
                {(
                  [
                    ["grub", t.modals.previewTabGrub],
                    ["manifest", t.modals.previewTabManifest],
                    ["meta", t.modals.previewTabMeta],
                  ] as [AuditTab, string][]
                ).map(([id, label]) => (
                  <button
                    key={id}
                    type="button"
                    aria-pressed={tab === id}
                    onClick={() => {
                      setTab(id);
                      setCopied(false);
                    }}
                    className={`px-2.5 py-1 rounded-md font-medium cursor-pointer transition ${
                      tab === id
                        ? "bg-surface-2 text-fg-primary shadow-sm"
                        : "text-fg-secondary hover:text-fg-primary"
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <Button
                variant="secondary"
                size="sm"
                leftIcon={
                  copied ? (
                    <Check className="w-3.5 h-3.5" aria-hidden="true" />
                  ) : (
                    <Copy className="w-3.5 h-3.5" aria-hidden="true" />
                  )
                }
                onClick={() => {
                  void navigator.clipboard?.writeText(activeSource);
                  setCopied(true);
                  window.setTimeout(() => setCopied(false), 1800);
                }}
              >
                {copied ? t.flash.webCopied : t.modals.copySource}
              </Button>
            </div>

            <div className="text-[11px] text-fg-secondary font-mono">
              {preview.adapter_id} · {preview.volume_label} ({preview.overlay_paths.length} files)
            </div>
            <pre className="p-3 rounded-lg bg-surface-1 border border-border-subtle text-[11px] font-mono overflow-x-auto whitespace-pre-wrap break-all max-h-80">
              {activeSource}
            </pre>
          </div>
        )}
      </div>
    </Modal>
  );
}
