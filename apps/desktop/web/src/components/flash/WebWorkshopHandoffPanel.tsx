import { useMemo } from "react";
import {
  Check,
  Copy,
  Download,
  QrCode,
  Rocket,
  ShieldCheck,
  Sparkles,
  Terminal,
} from "lucide-react";
import type { Dictionary } from "../../i18n/en";
import {
  DESKTOP_DOWNLOAD_OS_ORDER,
  getReleaseDownloadProfile,
} from "../../lib/hostPlatform";
import { renderQrSvgPath } from "../../lib/qr";
import {
  buildCliInitSnippet,
  encodeRecipeDeepLink,
  encodeRecipeShareHash,
  serializeRecipeJson,
} from "../../lib/recipe";
import { useEnvironment } from "../../state/wizardStore";
import type {
  ExperienceConfig,
  LocalizationConfig,
  SoftwareSelection,
} from "../../types/gfl";
import { copyTextToClipboard, makeSafeRecipeFilename } from "../RecipeModal";
import { Button } from "../ui/Button";
import { Disclosure } from "../ui/Disclosure";
import { announceStatus } from "../ui/LiveRegion";
import { Tabs } from "../ui/Tabs";

export function WebWorkshopHandoffPanel({
  distroId,
  distroName,
  includeLiveEntry,
  setIncludeLiveEntry,
  localization,
  experience,
  software,
  recipeTitle,
  username,
  webCopiedKind,
  setWebCopiedKind,
  t,
}: {
  distroId: string;
  distroName: string;
  includeLiveEntry: boolean;
  setIncludeLiveEntry: (v: boolean) => void;
  localization: LocalizationConfig;
  experience: ExperienceConfig;
  software: SoftwareSelection;
  recipeTitle?: string;
  username: string;
  webCopiedKind: "pcDownload" | "mobileLink" | "link" | "cli" | null;
  setWebCopiedKind: (
    v: "pcDownload" | "mobileLink" | "link" | "cli" | null,
  ) => void;
  t: Dictionary;
}) {
  const { webDownloadOs, setWebDownloadOs } = useEnvironment();
  const downloadProfile = getReleaseDownloadProfile(webDownloadOs);

  const recipe = useMemo(
    () => ({
      schema_version: 1,
      ...(recipeTitle ? { name: recipeTitle } : {}),
      distro_id: distroId,
      include_live_entry: includeLiveEntry,
      region_profile: localization.region_profile,
      experience,
      software,
    }),
    [
      distroId,
      experience,
      includeLiveEntry,
      localization.region_profile,
      recipeTitle,
      software,
    ],
  );

  const shareHash = useMemo(() => encodeRecipeShareHash(recipe), [recipe]);
  const shareUrl = useMemo(() => {
    if (
      typeof window !== "undefined" &&
      /^https?:$/i.test(window.location.protocol)
    ) {
      return `${window.location.origin}${window.location.pathname}${shareHash}`;
    }
    return `https://beingnoability.github.io/GoForLinux/${shareHash}`;
  }, [shareHash]);

  const deepLink = useMemo(() => encodeRecipeDeepLink(recipe), [recipe]);
  const cliSnippet = useMemo(
    () => buildCliInitSnippet(shareUrl, username, webDownloadOs),
    [shareUrl, username, webDownloadOs],
  );

  // Render QR for the full share URL when within Version 12 ECC-L capacity (<= 458 UTF-8 bytes),
  // or fall back to `#r=` hash if that fits; returns `null` (never silently truncates!) if larger.
  const recipeQr = useMemo(() => {
    const encoder = new TextEncoder();
    if (encoder.encode(shareUrl).length <= 458) {
      return renderQrSvgPath(shareUrl, "L");
    }
    return renderQrSvgPath(shareHash, "L");
  }, [shareHash, shareUrl]);

  const selectedAppsCount =
    software.curated_ids.length + software.flatpak_ids.length;
  const tweaksCount = [
    experience.windows_like_desktop,
    experience.auto_gpu_driver,
    experience.multimedia_codecs,
    experience.gaming_ready,
    experience.cjk_font_tuning,
    Boolean(experience.dev_toolchain),
    Boolean(experience.dotfiles_repo?.trim()),
    experience.ime_preset !== "none",
  ].filter(Boolean).length;

  const handleDownloadRecipeJson = () => {
    if (typeof document === "undefined") return;
    const json = serializeRecipeJson(recipe);
    const blob = new Blob([json], { type: "application/json;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = makeSafeRecipeFilename(recipeTitle ?? "", distroId);
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  return (
    <div className="space-y-4">
      {/* 1. Recipe Outcome Summary Card (Visible on Both Mobile & Desktop) */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle shadow-card p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[13.5px] font-semibold text-fg-primary">
            <ShieldCheck className="w-4 h-4 text-accent-fg shrink-0" />
            <h2>{t.v05.webHandoff.summaryTitle}</h2>
          </div>
          <span className="text-[10.5px] font-mono font-semibold px-2 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
            {t.recipes.zeroSecretsBadge}
          </span>
        </div>

        <div className="grid grid-cols-2 @md:grid-cols-4 gap-2 text-xs">
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5 min-w-0">
            <div className="text-[11px] text-fg-muted">
              {t.v05.webHandoff.summaryDistroLabel}
            </div>
            <div className="font-semibold text-fg-primary truncate mt-0.5">
              {distroName}
            </div>
          </div>
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5 min-w-0">
            <div className="text-[11px] text-fg-muted">
              {t.v05.webHandoff.summaryRegionLabel}
            </div>
            <div className="font-semibold text-fg-primary truncate mt-0.5">
              {t.regions[localization.region_profile]}
            </div>
          </div>
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5 min-w-0">
            <div className="text-[11px] text-fg-muted">
              {t.v05.webHandoff.summaryTweaksLabel}
            </div>
            <div className="font-semibold text-fg-primary truncate mt-0.5">
              {tweaksCount} {t.workbench.subtitles.tweaksSuffix}
            </div>
          </div>
          <div className="rounded-md bg-surface-well border border-border-subtle p-2.5 min-w-0">
            <div className="text-[11px] text-fg-muted">
              {t.v05.webHandoff.summaryAppsLabel}
            </div>
            <div className="font-semibold text-fg-primary truncate mt-0.5">
              {selectedAppsCount} {t.workbench.subtitles.appsUnit}
            </div>
          </div>
        </div>

        <div className="pt-2 border-t border-border-subtle">
          <button
            type="button"
            role="checkbox"
            aria-checked={includeLiveEntry}
            onClick={() => setIncludeLiveEntry(!includeLiveEntry)}
            className="gfl-touch-target text-left inline-flex items-start gap-2 text-xs text-fg-secondary cursor-pointer select-none"
          >
            <span
              className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                includeLiveEntry
                  ? "bg-accent-solid border-accent-solid text-accent-on"
                  : "bg-surface-well border-border-control text-transparent"
              }`}
            >
              <Check className="w-3 h-3 stroke-[2.75]" />
            </span>
            <span className="leading-snug">{t.step4.includeLive}</span>
          </button>
        </div>
      </section>

      {/* 2A. MOBILE-ONLY (<md) Zero-Clutter Handoff Card — Hides Desktop Installers, OS Switcher & CLI */}
      <section
        data-testid="web-mobile-handoff"
        className="md:hidden rounded-2xl bg-surface-2 border border-accent-border shadow-card p-4 space-y-4"
      >
        <div className="space-y-1">
          <div className="flex items-center gap-2 text-sm font-semibold text-fg-primary">
            <Sparkles className="w-4 h-4 text-accent-fg shrink-0" />
            <h2>{t.v05.webHandoff.mobileTitle}</h2>
          </div>
          <p className="text-xs text-fg-secondary leading-relaxed">
            {t.v05.webHandoff.mobileSubtitle}
          </p>
        </div>

        <Button
          variant="primary"
          size="lg"
          className="w-full"
          onClick={() => {
            void copyTextToClipboard(shareUrl);
            setWebCopiedKind("mobileLink");
            announceStatus(t.flashExtras.webMobileCopiedLink, "polite");
            window.setTimeout(() => setWebCopiedKind(null), 2400);
          }}
          leftIcon={
            webCopiedKind === "mobileLink" ? (
              <Check className="w-4 h-4 shrink-0" />
            ) : (
              <Copy className="w-4 h-4 shrink-0" />
            )
          }
        >
          <span className="truncate">
            {webCopiedKind === "mobileLink"
              ? t.flashExtras.webMobileCopiedLink
              : t.flashExtras.webMobileCopyLinkBtn}
          </span>
        </Button>

        <div className="rounded-lg bg-surface-well border border-border-subtle p-4 flex flex-col items-center gap-3 text-center">
          {recipeQr ? (
            <div className="p-2 rounded-lg bg-white shrink-0">
              <svg
                viewBox={`0 0 ${recipeQr.viewBoxSize} ${recipeQr.viewBoxSize}`}
                width={168}
                height={168}
                shapeRendering="crispEdges"
                role="img"
                aria-label={t.studio.webRecipeQrTitle}
              >
                <rect
                  width={recipeQr.viewBoxSize}
                  height={recipeQr.viewBoxSize}
                  fill="#ffffff"
                />
                <path d={recipeQr.pathD} fill="#09090b" />
              </svg>
            </div>
          ) : (
            <div className="rounded-lg bg-warning-soft border border-warning-border px-3 py-2.5 text-xs text-warning-fg leading-relaxed">
              {t.studio.webRecipeQrTooLarge}
            </div>
          )}
          <div className="space-y-1">
            <div className="text-xs font-semibold text-fg-primary">
              {t.studio.webRecipeQrTitle}
            </div>
            {recipeQr && (
              <p className="text-xs text-fg-muted leading-relaxed">
                {t.studio.webRecipeQrSubtitle}
              </p>
            )}
          </div>
        </div>

        <Button
          variant="secondary"
          size="md"
          className="w-full"
          onClick={handleDownloadRecipeJson}
          leftIcon={<Download className="w-4 h-4 text-accent-fg shrink-0" />}
        >
          <span className="truncate">
            {t.recipes.downloadJson} ({distroName.split(" ")[0]})
          </span>
        </Button>
      </section>

      {/* 2B. DESKTOP-ONLY (md+) Single Primary Download CTA + Collapsible Alternates / CLI / QR */}
      <section
        data-testid="web-desktop-handoff"
        className="hidden md:block rounded-2xl bg-surface-2 border border-accent-border shadow-card p-5 space-y-4"
      >
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-1 min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <Rocket className="w-4 h-4 text-accent-fg shrink-0" />
              <h2 className="text-[15px] font-semibold text-fg-primary">
                {t.flashExtras.webHandoffTitle}
              </h2>
            </div>
            <p className="text-xs text-fg-secondary leading-relaxed">
              {t.flashExtras.webHandoffBody}
            </p>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <span className="text-xs text-fg-muted">
              {t.flashExtras.webOsDownload.targetOsLabel}
            </span>
            <Tabs
              value={webDownloadOs}
              onValueChange={(osKey) =>
                setWebDownloadOs(osKey as typeof webDownloadOs)
              }
              ariaLabel={t.flashExtras.webOsDownload.targetOsLabel}
              items={DESKTOP_DOWNLOAD_OS_ORDER.map((osKey) => ({
                value: osKey,
                label: getReleaseDownloadProfile(osKey).osLabel,
              }))}
            />
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          <a
            href={downloadProfile.primaryUrl}
            target="_blank"
            rel="noopener noreferrer"
            onClick={() => {
              void copyTextToClipboard(shareUrl);
              setWebCopiedKind("pcDownload");
              announceStatus(t.flashExtras.webCopiedAndDownloading, "polite");
              window.setTimeout(() => setWebCopiedKind(null), 2800);
            }}
            className="gfl-touch-target h-10 px-4 rounded-xl bg-accent-solid hover:bg-accent-hover text-accent-on font-semibold text-[13px] inline-flex items-center gap-2 transition select-none shadow-card"
          >
            {webCopiedKind === "pcDownload" ? (
              <>
                <Check className="w-4 h-4 shrink-0" />
                <span>{t.flashExtras.webCopiedAndDownloading}</span>
              </>
            ) : (
              <>
                <Download className="w-4 h-4 shrink-0" />
                <span>
                  {t.flashExtras.webOsDownload.primaryBtn[webDownloadOs]}
                </span>
              </>
            )}
          </a>

          <a
            href={deepLink}
            className="gfl-touch-target h-10 px-3.5 rounded-xl bg-surface-well hover:bg-surface-hover border border-border-control text-fg-primary font-medium text-xs inline-flex items-center gap-1.5 transition select-none"
          >
            <Rocket className="w-3.5 h-3.5 text-accent-fg shrink-0" />
            <span>{t.recipes.openInDesktopBtn}</span>
          </a>
        </div>

        <p className="text-xs text-fg-muted leading-relaxed">
          {t.flashExtras.webDownloadGuideNote}
        </p>

        {/* Visible First-Run Trust & Installation Tip (SmartScreen / macOS xattr -cr / Linux deb/rpm) */}
        <div
          data-testid="web-os-trust-tip"
          className="rounded-lg bg-warning-soft/70 border border-warning-border p-3 space-y-1"
        >
          <div className="text-xs font-semibold text-warning-fg">
            {t.flashExtras.webOsDownload.trustTipTitle[webDownloadOs]}
          </div>
          <p className="text-xs text-fg-primary leading-relaxed font-mono break-words">
            {t.flashExtras.webOsDownload.trustTipBody[webDownloadOs]}
          </p>
        </div>

        <Disclosure
          title={t.v05.webHandoff.moreOptionsTitle}
          className="bg-surface-well"
        >
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <span className="text-fg-muted">
              {t.flashExtras.webOsDownload.altFormatsLabel}
            </span>
            {downloadProfile.secondaryDownloads.map((sec) => (
              <a
                key={sec.id}
                href={sec.url}
                target="_blank"
                rel="noopener noreferrer"
                className="h-8 px-2.5 rounded bg-surface-2 hover:bg-surface-hover border border-border-subtle font-mono text-xs text-fg-primary inline-flex items-center gap-1.5 transition"
              >
                <Download className="w-3 h-3 text-accent-fg" />
                <span>{sec.label}</span>
              </a>
            ))}
            <span className="text-fg-muted pl-1">
              {t.flashExtras.webOsDownload.cliBinaryLabel}
            </span>
            <a
              href={downloadProfile.cliUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="h-8 px-2.5 rounded bg-surface-2 hover:bg-surface-hover border border-border-subtle font-mono text-xs text-fg-secondary inline-flex items-center gap-1.5 transition"
            >
              <Terminal className="w-3 h-3 text-fg-muted" />
              <span>{downloadProfile.cliAsset}</span>
            </a>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="secondary"
              size="sm"
              onClick={handleDownloadRecipeJson}
              leftIcon={<Download className="w-3.5 h-3.5 text-accent-fg" />}
            >
              {t.recipes.downloadJson} ({distroName.split(" ")[0]})
            </Button>

            <Button
              variant="secondary"
              size="sm"
              onClick={() => {
                void copyTextToClipboard(shareUrl);
                setWebCopiedKind("link");
                announceStatus(t.recipes.copiedShareLink, "polite");
                window.setTimeout(() => setWebCopiedKind(null), 2000);
              }}
              leftIcon={
                webCopiedKind === "link" ? (
                  <Check className="w-3.5 h-3.5 text-success-fg" />
                ) : (
                  <Copy className="w-3.5 h-3.5 text-fg-muted" />
                )
              }
            >
              {webCopiedKind === "link"
                ? t.recipes.copiedShareLink
                : t.recipes.copyShareLink}
            </Button>

            <Button
              variant="secondary"
              size="sm"
              onClick={() => {
                void copyTextToClipboard(cliSnippet);
                setWebCopiedKind("cli");
                announceStatus(t.recipes.copiedCliCmd, "polite");
                window.setTimeout(() => setWebCopiedKind(null), 2000);
              }}
              title={cliSnippet}
              leftIcon={
                webCopiedKind === "cli" ? (
                  <Check className="w-3.5 h-3.5 text-success-fg" />
                ) : (
                  <Terminal className="w-3.5 h-3.5 text-fg-muted" />
                )
              }
            >
              {webCopiedKind === "cli"
                ? t.recipes.copiedCliCmd
                : `${t.recipes.copyCliCmd} (${downloadProfile.cliBinary})`}
            </Button>
          </div>

          {/* Scannable Zero-Secret Recipe QR Card (with `w-full min-w-0` anti-overflow fix) */}
          <div className="rounded-lg bg-surface-2 border border-border-subtle p-3.5 flex flex-col sm:flex-row items-start sm:items-center gap-4">
            {recipeQr && (
              <div className="p-2 rounded-md bg-white border border-border-subtle shrink-0">
                <svg
                  viewBox={`0 0 ${recipeQr.viewBoxSize} ${recipeQr.viewBoxSize}`}
                  width={136}
                  height={136}
                  shapeRendering="crispEdges"
                  role="img"
                  aria-label={t.studio.webRecipeQrTitle}
                >
                  <rect
                    width={recipeQr.viewBoxSize}
                    height={recipeQr.viewBoxSize}
                    fill="#ffffff"
                  />
                  <path d={recipeQr.pathD} fill="#09090b" />
                </svg>
              </div>
            )}
            <div className="w-full min-w-0 flex-1 space-y-1.5">
              <div className="flex items-center gap-1.5 text-xs font-semibold text-fg-primary">
                <QrCode className="w-3.5 h-3.5 text-accent-fg shrink-0" />
                <span>{t.studio.webRecipeQrTitle}</span>
              </div>
              <p className="text-xs text-fg-muted leading-relaxed">
                {recipeQr
                  ? t.studio.webRecipeQrSubtitle
                  : t.studio.webRecipeQrTooLarge}
              </p>
              <code className="block w-full rounded bg-surface-well border border-border-subtle px-2.5 py-1.5 text-[11px] font-mono text-accent-fg truncate">
                {cliSnippet}
              </code>
            </div>
          </div>
        </Disclosure>
      </section>
    </div>
  );
}
