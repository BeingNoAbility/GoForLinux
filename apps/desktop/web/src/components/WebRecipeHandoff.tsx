import { useState } from "react";
import { Check, Copy, Download, ExternalLink, HardDrive, Terminal } from "lucide-react";
import {
  DESKTOP_DOWNLOAD_OS_ORDER,
  getReleaseDownloadProfile,
} from "../lib/hostPlatform";
import { buildDesktopPreviewModel } from "../lib/personalization";
import {
  buildCliInitSnippet,
  encodeRecipeDeepLink,
  encodeRecipeShareHash,
} from "../lib/recipe";
import { useAppStore } from "../store/appStore";
import { DesktopPreviewCard } from "./DesktopPreviewCard";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";

export function WebRecipeHandoff() {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const distroId = useAppStore((s) => s.distroId);
  const includeLiveEntry = useAppStore((s) => s.includeLiveEntry);
  const localization = useAppStore((s) => s.localization);
  const experience = useAppStore((s) => s.experience);
  const software = useAppStore((s) => s.software);
  const outputMode = useAppStore((s) => s.output.mode);
  const webDownloadOs = useAppStore((s) => s.webDownloadOs);
  const setWebDownloadOs = useAppStore((s) => s.setWebDownloadOs);

  const [copied, setCopied] = useState(false);
  const [cliCopied, setCliCopied] = useState(false);

  const effectiveExperience =
    outputMode === "linux_to_go"
      ? { ...experience, auto_gpu_driver: false }
      : experience;
  const recipe = {
    schema_version: 1,
    distro_id: distroId,
    include_live_entry: includeLiveEntry,
    region_profile: localization.region_profile,
    experience: effectiveExperience,
    software,
  };
  const shareHash = encodeRecipeShareHash(recipe);
  const shareUrl =
    typeof window !== "undefined" && /^https?:/i.test(window.location.protocol)
      ? `${window.location.origin}${window.location.pathname}${shareHash}`
      : `https://beingnoability.github.io/GoForLinux/${shareHash}`;
  const deepLink = encodeRecipeDeepLink(recipe);
  const cliSnippet = buildCliInitSnippet(shareHash, "alex", webDownloadOs);
  const dlProfile = getReleaseDownloadProfile(webDownloadOs);
  const previewModel = buildDesktopPreviewModel({
    experience,
    curatedIds: software.curated_ids,
    username: "alex",
    hostname: "ubuntu",
    wifi: null,
  });

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-xl font-semibold tracking-tight">
          <span className="md:hidden">{t.flash.webMobileTitle}</span>
          <span className="hidden md:inline">{t.flash.webTitle}</span>
        </h1>
        <p className="text-sm text-fg-secondary mt-1">{t.flash.webMobileTip}</p>
      </div>

      <DesktopPreviewCard model={previewModel} uiLang={uiLang} />

      {outputMode === "linux_to_go" && (
        <div className="rounded-xl bg-accent-soft border border-accent-border p-3.5 text-xs text-fg-primary flex items-start gap-2.5 leading-relaxed">
          <HardDrive className="w-4 h-4 text-accent-fg shrink-0 mt-0.5" aria-hidden="true" />
          <span>{t.flash.webL2gModeNotice}</span>
        </div>
      )}

      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
        <div
          tabIndex={0}
          role="region"
          aria-label={t.flash.webCopyLink}
          className="p-2.5 pb-3 leading-relaxed rounded-lg bg-surface-1 border border-border-subtle font-mono text-xs break-all text-fg-secondary max-h-28 overflow-y-auto select-all"
        >
          {shareUrl}
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="primary"
            size="lg"
            className="min-h-[44px]"
            leftIcon={
              copied ? (
                <Check className="w-4 h-4" aria-hidden="true" />
              ) : (
                <Copy className="w-4 h-4" aria-hidden="true" />
              )
            }
            onClick={() => {
              void navigator.clipboard?.writeText(shareUrl);
              setCopied(true);
              window.setTimeout(() => setCopied(false), 1800);
            }}
          >
            {copied ? t.flash.webCopied : t.flash.webCopyLink}
          </Button>
          <a
            href={deepLink}
            className="hidden md:inline-flex items-center gap-2 h-10 px-4 rounded-xl bg-surface-2 hover:bg-surface-hover border border-border-control text-sm font-medium text-fg-primary"
          >
            <ExternalLink className="w-4 h-4" aria-hidden="true" />
            {t.flash.webOpenDesktop}
          </a>
        </div>
      </section>

      {/* Desktop-only installer downloads (hidden on 375px mobile per WCAG & Playwright contract) */}
      <section className="hidden md:block rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-sm font-semibold">{t.flash.webDownloadDesktop}</h2>
          <div className="inline-flex gap-1">
            {DESKTOP_DOWNLOAD_OS_ORDER.map((os) => (
              <Button
                key={os}
                variant={webDownloadOs === os ? "primary" : "secondary"}
                size="sm"
                onClick={() => setWebDownloadOs(os)}
              >
                {getReleaseDownloadProfile(os).osLabel}
              </Button>
            ))}
          </div>
        </div>
        <a
          href={dlProfile.primaryUrl}
          target="_blank"
          rel="noopener noreferrer"
          className="inline-flex items-center gap-2 h-10 px-4 rounded-xl bg-accent-solid hover:bg-accent-hover text-accent-on text-sm font-semibold"
        >
          <Download className="w-4 h-4" aria-hidden="true" />
          {dlProfile.primaryAsset}
        </a>

        {/* Collapsible Developer CLI Snippet (strict pure #r= base64url whitelist) */}
        <div className="pt-2 border-t border-border-subtle">
          <Disclosure title={t.flash.webCliTitle}>
            <div className="space-y-2 pt-2">
              <p className="text-xs text-fg-secondary flex items-center gap-1.5">
                <Terminal className="w-3.5 h-3.5 text-accent-fg shrink-0" aria-hidden="true" />
                <span>{t.flash.webCliHint}</span>
              </p>
              <pre className="p-2.5 rounded-lg bg-surface-1 border border-border-subtle text-[11px] font-mono overflow-x-auto whitespace-pre-wrap break-all">
                {cliSnippet}
              </pre>
              <Button
                variant="secondary"
                size="sm"
                leftIcon={
                  cliCopied ? (
                    <Check className="w-3.5 h-3.5" aria-hidden="true" />
                  ) : (
                    <Copy className="w-3.5 h-3.5" aria-hidden="true" />
                  )
                }
                onClick={() => {
                  void navigator.clipboard?.writeText(cliSnippet);
                  setCliCopied(true);
                  window.setTimeout(() => setCliCopied(false), 1800);
                }}
              >
                {cliCopied ? t.flash.webCopied : t.modals.copySource}
              </Button>
            </div>
          </Disclosure>
        </div>
      </section>
    </div>
  );
}
